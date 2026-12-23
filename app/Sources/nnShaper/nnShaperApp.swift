import AppKit
import Combine
import SwiftUI
import UniformTypeIdentifiers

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
final class AppDelegate: NSObject, NSApplicationDelegate, NSPopoverDelegate, NSWindowDelegate {
    private let store = AppStore()
    private let statsStore = StatsStore()
    private var statusItem: NSStatusItem?
    private var popover: NSPopover?
    private var settingsWindow: NSWindow?
    private var statsWindow: NSWindow?
    private var eventMonitor: Any?
    private var isPresentingOpenPanel = false
    private var statusCancellables: Set<AnyCancellable> = []
    private var lastMenuBarKey: MenuBarImageRenderer.RenderKey?

    func applicationDidFinishLaunching(_ notification: Notification) {
        store.onOpenSettings = { [weak self] in
            self?.openSettingsWindow()
        }
        store.onPinStateChanged = { [weak self] pinned in
            self?.applyPopoverPinState(pinned)
        }
        store.start()

        updateLocalizedChrome(lang: store.lang)
        setupStatusItem()
        setupPopover()

        store.$appLanguage
            .dropFirst()
            .sink { [weak self] newLanguage in
                self?.updateLocalizedChrome(lang: newLanguage.resolved)
            }
            .store(in: &statusCancellables)
    }

    func applicationWillTerminate(_ notification: Notification) {
        stopOutsideClickMonitor()
        store.stop()
    }

    private func updateLocalizedChrome(lang: ResolvedLanguage) {
        setupMainMenu(lang: lang)
        settingsWindow?.title = L10n.settingsWindowTitle(lang)
        statsWindow?.title = L10n.statsWindowTitle(lang)
    }

    private func setupMainMenu(lang: ResolvedLanguage) {
        let mainMenu = NSMenu()

        let appMenuItem = NSMenuItem()
        mainMenu.addItem(appMenuItem)
        let appMenu = NSMenu()
        let quitItem = NSMenuItem(
            title: L10n.quitMenuTitle(lang),
            action: #selector(quitApp(_:)),
            keyEquivalent: "q"
        )
        quitItem.keyEquivalentModifierMask = [.command]
        quitItem.target = self
        appMenu.addItem(quitItem)
        appMenuItem.submenu = appMenu

        let editMenuItem = NSMenuItem()
        mainMenu.addItem(editMenuItem)
        let editMenu = NSMenu(title: L10n.editMenuTitle(lang))
        editMenu.addItem(withTitle: L10n.cut(lang), action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: L10n.copy(lang), action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: L10n.paste(lang), action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: L10n.selectAll(lang), action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editMenuItem.submenu = editMenu

        NSApp.mainMenu = mainMenu
    }

    private func setupStatusItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        guard let button = item.button else { return }

        button.imagePosition = .imageOnly
        button.action = #selector(togglePopover(_:))
        button.target = self
        statusItem = item

        updateStatusItemImage(
            txBps: store.menuBarTxBps,
            rxBps: store.menuBarRxBps,
            unit: store.speedUnit,
            threshold: store.menuBarNoiseThreshold,
            force: true
        )

        Publishers.CombineLatest4(
            store.$menuBarTxBps,
            store.$menuBarRxBps,
            store.$speedUnit,
            store.$menuBarNoiseThreshold
        )
        .sink { [weak self] txBps, rxBps, unit, threshold in
            self?.updateStatusItemImage(
                txBps: txBps,
                rxBps: rxBps,
                unit: unit,
                threshold: threshold,
                force: false
            )
        }
        .store(in: &statusCancellables)
    }

    private func updateStatusItemImage(
        txBps: UInt64,
        rxBps: UInt64,
        unit: SpeedUnit,
        threshold: MenuBarNoiseThreshold,
        force: Bool
    ) {
        let key = MenuBarImageRenderer.RenderKey(
            txText: SpeedFormatter.formatMenuBarRate(txBps, unit: unit, threshold: threshold),
            rxText: SpeedFormatter.formatMenuBarRate(rxBps, unit: unit, threshold: threshold),
            txIdle: txBps == 0,
            rxIdle: rxBps == 0
        )
        if !force && key == lastMenuBarKey {
            return
        }
        lastMenuBarKey = key
        statusItem?.button?.image = MenuBarImageRenderer.render(key: key)
    }

    private func setupPopover() {
        let pop = NSPopover()
        pop.behavior = store.isPopoverPinned ? .applicationDefined : .transient
        pop.animates = true
        pop.delegate = self

        let root = PopoverView(
            store: store,
            onAddApp: { [weak self] in
                self?.presentAddAppPanel()
            },
            onOpenStats: { [weak self] in
                self?.closePopover()
                self?.openStatsWindow()
            },
            onOpenSettings: { [weak self] in
                self?.closePopover()
                self?.openSettingsWindow()
            },
            onQuit: { [weak self] in
                self?.quitApp(nil)
            }
        )
        let hosting = NSHostingController(rootView: root)
        hosting.sizingOptions = [.preferredContentSize]
        pop.contentViewController = hosting
        popover = pop
        updatePopoverMaxHeight(for: statusItem?.button)
    }

    private func updatePopoverMaxHeight(for button: NSStatusBarButton?) {
        let screen = button?.window?.screen ?? NSScreen.main ?? NSScreen.screens.first
        let visibleHeight = screen?.visibleFrame.height ?? 900
        store.updateMaxAppListHeight(forScreenVisibleHeight: visibleHeight)
    }

    @objc private func togglePopover(_ sender: AnyObject?) {
        guard let pop = popover, let button = statusItem?.button else { return }
        if pop.isShown {
            closePopover()
        } else {
            updatePopoverMaxHeight(for: button)
            pop.behavior = store.isPopoverPinned ? .applicationDefined : .transient
            store.handlePopoverWillOpen()
            pop.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
            NSApp.activate(ignoringOtherApps: true)
            pop.contentViewController?.view.window?.makeKey()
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

    @objc private func quitApp(_ sender: Any?) {
        closePopover()
        NSApp.terminate(nil)
    }

    func popoverDidShow(_ notification: Notification) {
        if let win = popover?.contentViewController?.view.window {
            win.makeKey()
            if store.isPopoverPinned {
                win.hidesOnDeactivate = false
            }
        }
    }

    func popoverDidClose(_ notification: Notification) {
        stopOutsideClickMonitor()
        if !isPresentingOpenPanel {
            store.handlePopoverDidClose()
        }
    }

    private func applyPopoverPinState(_ pinned: Bool) {
        popover?.behavior = (pinned || isPresentingOpenPanel) ? .applicationDefined : .transient
        if pinned || isPresentingOpenPanel {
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
                guard let self, !self.store.isPopoverPinned, !self.isPresentingOpenPanel else { return }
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

    private func presentAddAppPanel() {
        guard !isPresentingOpenPanel else { return }
        let wasShown = (popover?.isShown == true)
        isPresentingOpenPanel = true
        stopOutsideClickMonitor()
        popover?.behavior = .applicationDefined

        let panel = NSOpenPanel()
        let lang = store.lang
        panel.title = L10n.addAppPanelTitle(lang)
        panel.message = L10n.addAppPanelMessage(lang)
        panel.prompt = L10n.addAppPanelPrompt(lang)
        panel.directoryURL = URL(fileURLWithPath: "/Applications", isDirectory: true)
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        panel.treatsFilePackagesAsDirectories = false
        panel.resolvesAliases = true
        panel.allowedContentTypes = [.applicationBundle, .unixExecutable]

        NSApp.activate(ignoringOtherApps: true)
        panel.begin { [weak self] response in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.isPresentingOpenPanel = false

                if wasShown,
                   let pop = self.popover,
                   !pop.isShown,
                   let button = self.statusItem?.button {
                    pop.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
                }

                if response == .OK, !panel.urls.isEmpty {
                    self.store.addManualApps(from: panel.urls)
                }

                self.popover?.behavior = self.store.isPopoverPinned ? .applicationDefined : .transient
                if self.popover?.isShown == true {
                    NSApp.activate(ignoringOtherApps: true)
                    if let win = self.popover?.contentViewController?.view.window {
                        win.makeKey()
                        if self.store.isPopoverPinned {
                            win.hidesOnDeactivate = false
                        }
                    }
                    if !self.store.isPopoverPinned {
                        self.startOutsideClickMonitor()
                    }
                }
            }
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
        win.title = L10n.settingsWindowTitle(store.lang)
        win.styleMask = [.titled, .closable, .miniaturizable]
        win.isReleasedWhenClosed = false
        win.center()
        win.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        settingsWindow = win
    }

    private func openStatsWindow() {
        if let win = statsWindow {
            win.title = L10n.statsWindowTitle(store.lang)
            win.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            statsStore.startAutoRefresh()
            return
        }

        let controller = NSHostingController(
            rootView: StatsWindowView(
                statsStore: statsStore,
                appStore: store,
                onOpenSettings: { [weak self] in
                    self?.openSettingsWindow()
                }
            )
        )
        let win = NSWindow(contentViewController: controller)
        win.title = L10n.statsWindowTitle(store.lang)
        win.styleMask = [.titled, .closable, .miniaturizable, .resizable]
        win.minSize = NSSize(width: 680, height: 500)
        win.setContentSize(NSSize(width: 760, height: 580))
        win.isReleasedWhenClosed = false
        win.delegate = self
        win.center()
        win.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        statsWindow = win
        statsStore.startAutoRefresh()
    }

    func windowWillClose(_ notification: Notification) {
        if let win = notification.object as? NSWindow, win === statsWindow {
            statsStore.stopAutoRefresh()
        }
    }
}
