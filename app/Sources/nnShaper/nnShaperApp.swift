import AppKit
import SwiftUI

@main
enum NNShaperLauncher {
    static func main() {
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        app.setActivationPolicy(.accessory)
        app.run()
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    private let store = AppStore()
    private var statusItem: NSStatusItem?
    private var popover: NSPopover?
    private var settingsWindow: NSWindow?
    private var eventMonitor: Any?

    func applicationDidFinishLaunching(_ notification: Notification) {
        store.onOpenSettings = { [weak self] in
            self?.openSettingsWindow()
        }
        store.onPinStateChanged = { [weak self] pinned in
            self?.applyPopoverPinState(pinned)
        }
        store.start()

        setupStatusItem()
        setupPopover()
    }

    func applicationWillTerminate(_ notification: Notification) {
        stopOutsideClickMonitor()
        store.stop()
    }

    private func setupStatusItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        guard let button = item.button else { return }

        let hosting = NSHostingView(rootView: MenuBarView(store: store))
        hosting.translatesAutoresizingMaskIntoConstraints = false
        button.addSubview(hosting)

        NSLayoutConstraint.activate([
            hosting.leadingAnchor.constraint(equalTo: button.leadingAnchor),
            hosting.trailingAnchor.constraint(equalTo: button.trailingAnchor),
            hosting.topAnchor.constraint(equalTo: button.topAnchor),
            hosting.bottomAnchor.constraint(equalTo: button.bottomAnchor),
            hosting.widthAnchor.constraint(greaterThanOrEqualToConstant: 86),
            hosting.heightAnchor.constraint(equalToConstant: 22),
        ])

        button.action = #selector(togglePopover(_:))
        button.target = self
        statusItem = item
    }

    private func setupPopover() {
        let pop = NSPopover()
        pop.behavior = store.isPopoverPinned ? .applicationDefined : .transient
        pop.animates = true
        pop.delegate = self
        pop.contentSize = NSSize(width: Theme.panelWidth, height: 520)

        let root = PopoverView(
            store: store,
            onOpenSettings: { [weak self] in
                self?.closePopover()
                self?.openSettingsWindow()
            },
            onQuit: {
                NSApp.terminate(nil)
            }
        )
        pop.contentViewController = NSHostingController(rootView: root)
        popover = pop
    }

    @objc private func togglePopover(_ sender: AnyObject?) {
        guard let pop = popover, let button = statusItem?.button else { return }
        if pop.isShown {
            closePopover()
        } else {
            pop.behavior = store.isPopoverPinned ? .applicationDefined : .transient
            store.handlePopoverWillOpen()
            pop.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
            NSApp.activate(ignoringOtherApps: true)
            if store.isPopoverPinned {
                stopOutsideClickMonitor()
                pop.contentViewController?.view.window?.hidesOnDeactivate = false
            } else {
                startOutsideClickMonitor()
            }
        }
    }

    private func closePopover() {
        popover?.performClose(nil)
        stopOutsideClickMonitor()
        store.handlePopoverDidClose()
    }

    func popoverDidShow(_ notification: Notification) {
        if store.isPopoverPinned {
            popover?.contentViewController?.view.window?.hidesOnDeactivate = false
        }
    }

    func popoverDidClose(_ notification: Notification) {
        stopOutsideClickMonitor()
        store.handlePopoverDidClose()
    }

    private func applyPopoverPinState(_ pinned: Bool) {
        popover?.behavior = pinned ? .applicationDefined : .transient
        if pinned {
            stopOutsideClickMonitor()
            popover?.contentViewController?.view.window?.hidesOnDeactivate = false
        } else if popover?.isShown == true {
            startOutsideClickMonitor()
        }
    }

    private func startOutsideClickMonitor() {
        stopOutsideClickMonitor()
        eventMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, !self.store.isPopoverPinned else { return }
                self.closePopover()
            }
        }
    }

    private func stopOutsideClickMonitor() {
        if let monitor = eventMonitor {
            NSEvent.removeMonitor(monitor)
            eventMonitor = nil
        }
    }

    private func openSettingsWindow() {
        if let win = settingsWindow {
            win.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            return
        }

        let controller = NSHostingController(rootView: SettingsWindowView(store: store))
        let win = NSWindow(contentViewController: controller)
        win.title = "nnShaper Settings"
        win.styleMask = [.titled, .closable, .miniaturizable]
        win.isReleasedWhenClosed = false
        win.center()
        win.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        settingsWindow = win
    }
}
