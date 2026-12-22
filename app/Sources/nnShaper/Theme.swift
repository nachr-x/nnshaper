import AppKit
import SwiftUI

extension Color {
    init(hex: UInt32, opacity: Double = 1.0) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: opacity)
    }

    static func adaptive(dark: UInt32, light: UInt32, darkAlpha: Double = 1.0, lightAlpha: Double = 1.0) -> Color {
        let ns = NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let hex = isDark ? dark : light
            let alpha = isDark ? darkAlpha : lightAlpha
            let r = CGFloat((hex >> 16) & 0xFF) / 255.0
            let g = CGFloat((hex >> 8) & 0xFF) / 255.0
            let b = CGFloat(hex & 0xFF) / 255.0
            return NSColor(srgbRed: r, green: g, blue: b, alpha: alpha)
        }
        return Color(nsColor: ns)
    }
}

enum Theme {
    // Brand & Semantic Accents (adaptive for WCAG AA contrast on Light frosted glass)
    static let electricBlue = Color.adaptive(dark: 0x3B82F6, light: 0x2563EB)
    static let emeraldGreen = Color.adaptive(dark: 0x10B981, light: 0x047857)
    static let amberThrottle = Color.adaptive(dark: 0xF59E0B, light: 0xB45309)
    static let coralRed = Color.adaptive(dark: 0xFB7185, light: 0xE11D48)

    // Menu Bar Compact Tokens
    static let menuDownload = Color.adaptive(dark: 0xADC6FF, light: 0x005AC2)
    static let menuUpload = Color.adaptive(dark: 0x4EDEA3, light: 0x006C49)

    // Surfaces & Containers
    static let surfaceBase = Color.adaptive(dark: 0x1B1B1D, light: 0xF6F3F5, darkAlpha: 0.78, lightAlpha: 0.85)
    static let surfaceContainer = Color.adaptive(dark: 0x1F1F21, light: 0xFFFFFF, darkAlpha: 0.88, lightAlpha: 0.92)
    static let surfaceContainerHigh = Color.adaptive(dark: 0x2A2A2C, light: 0xEAE7EA)
    static let surfaceContainerHighest = Color.adaptive(dark: 0x353437, light: 0xE4E2E4)
    static let surfaceLowest = Color.adaptive(dark: 0x0E0E10, light: 0xF0EDEF, darkAlpha: 0.75, lightAlpha: 0.9)

    // Text & Borders
    static let onSurface = Color.adaptive(dark: 0xE4E2E4, light: 0x1B1B1D)
    static let onSurfaceVariant = Color.adaptive(dark: 0xC2C6D6, light: 0x424754)
    static let outline = Color.adaptive(dark: 0x8C909F, light: 0x727785)
    static let outlineVariant = Color.adaptive(dark: 0x424754, light: 0xC2C6D6)

    // Badges
    static let throttledContainer = Color.adaptive(dark: 0x653E00, light: 0xFFDDB8)
    static let onThrottledContainer = Color.adaptive(dark: 0xFFDDB8, light: 0x2A1700)
    static let blockedContainer = Color.adaptive(dark: 0x891933, light: 0xFFDADC)
    static let onBlockedContainer = Color.adaptive(dark: 0xFFDADC, light: 0x400010)

    // Geometry
    static let panelWidth: CGFloat = 380
    static let radiusCard: CGFloat = 10
    static let radiusSm: CGFloat = 6

    @MainActor
    static let bundledAppIcon: NSImage? = {
        if let url = Bundle.main.url(forResource: "AppIcon", withExtension: "icns"),
           let image = NSImage(contentsOf: url) {
            return image
        }
        if Bundle.main.bundleURL.pathExtension == "app" {
            return NSApp.applicationIconImage
        }
        return nil
    }()
}

struct VisualEffectBackground: NSViewRepresentable {
    var material: NSVisualEffectView.Material = .popover
    var blendingMode: NSVisualEffectView.BlendingMode = .behindWindow

    func makeNSView(context: Context) -> NSVisualEffectView {
        let view = NSVisualEffectView()
        view.material = material
        view.blendingMode = blendingMode
        view.state = .active
        return view
    }

    func updateNSView(_ nsView: NSVisualEffectView, context: Context) {
        nsView.material = material
        nsView.blendingMode = blendingMode
    }
}
