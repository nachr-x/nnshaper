import SwiftUI

struct SettingsWindowView: View {
    @ObservedObject var store: AppStore

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            // Title Header
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(Theme.surfaceContainerHigh)
                    DualArrowMark(upColor: Theme.emeraldGreen, downColor: Theme.electricBlue, showDivider: true)
                        .frame(width: 18, height: 18)
                }
                .frame(width: 34, height: 34)

                VStack(alignment: .leading, spacing: 2) {
                    Text("nnShaper Settings")
                        .font(.system(size: 16, weight: .semibold))
                    Text("Native Network Shaper · SIP-Friendly Kernel Mode")
                        .font(.system(size: 11.5))
                        .foregroundColor(.secondary)
                }
            }

            Divider()

            // Daemon Card
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Label("Privileged Shaper Daemon (nnshaperd)", systemImage: "shield.lefthalf.filled")
                        .font(.system(size: 13, weight: .semibold))
                    Spacer()
                    HStack(spacing: 5) {
                        Circle()
                            .fill(store.isDaemonConnected ? Theme.emeraldGreen : Theme.amberThrottle)
                            .frame(width: 7, height: 7)
                        Text(store.isDaemonConnected ? "Installed & Running" : "Not Running")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundColor(store.isDaemonConnected ? Theme.emeraldGreen : Theme.amberThrottle)
                    }
                }

                Text("Installs /usr/local/bin/nnshaperd as a LaunchDaemon so per-app pf/dummynet throttling & blocking work silently without prompting for your password again.")
                    .font(.system(size: 11.5))
                    .foregroundColor(.secondary)
                    .fixedSize(horizontal: false, vertical: true)

                HStack(spacing: 10) {
                    Button {
                        store.installDaemon()
                    } label: {
                        Text(store.isDaemonConnected ? "Reinstall Daemon" : "Install & Start Daemon")
                            .frame(minWidth: 140)
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(store.isManagingDaemon)

                    Button(role: .destructive) {
                        store.uninstallDaemon()
                    } label: {
                        Text("Uninstall")
                    }
                    .disabled(store.isManagingDaemon)

                    if store.isManagingDaemon {
                        ProgressView()
                            .controlSize(.small)
                    }
                }

                if let msg = store.daemonActionMessage, !msg.isEmpty {
                    Text(msg)
                        .font(.system(size: 11))
                        .foregroundColor(.secondary)
                        .textSelection(.enabled)
                }
            }
            .padding(12)
            .background(Color(nsColor: .controlBackgroundColor))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(Color.primary.opacity(0.08), lineWidth: 1)
            )

            // Preferences
            VStack(spacing: 12) {
                HStack {
                    Text("Speed Display Unit")
                        .font(.system(size: 13))
                    Spacer()
                    Picker("", selection: $store.speedUnit) {
                        ForEach(SpeedUnit.allCases) { unit in
                            Text(unit.rawValue).tag(unit)
                        }
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 140)
                }

                Divider()

                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Idle Noise Filter")
                            .font(.system(size: 13))
                        Text("Suppress background chatter below threshold in menu bar & app list")
                            .font(.system(size: 11))
                            .foregroundColor(.secondary)
                    }
                    Spacer()
                    Picker("", selection: $store.menuBarNoiseThreshold) {
                        ForEach(MenuBarNoiseThreshold.allCases) { threshold in
                            Text(threshold.label).tag(threshold)
                        }
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 215)
                }

                Divider()

                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Launch at Login")
                            .font(.system(size: 13))
                        Text("Automatically start menu bar monitor on sign in")
                            .font(.system(size: 11))
                            .foregroundColor(.secondary)
                    }
                    Spacer()
                    Toggle(
                        "",
                        isOn: Binding(
                            get: { store.launchAtLogin },
                            set: { _ in store.toggleLaunchAtLogin() }
                        )
                    )
                    .toggleStyle(.switch)
                    .labelsHidden()
                }

                Divider()

                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("VPN & Proxy Coexistence")
                            .font(.system(size: 13))
                        Text("Uses isolated pf sub-anchor (com.apple/nnshaper) — never alters routing tables")
                            .font(.system(size: 11))
                            .foregroundColor(.secondary)
                    }
                    Spacer()
                    Text("Zero Route Conflict")
                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        .foregroundColor(Theme.emeraldGreen)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(Theme.emeraldGreen.opacity(0.14))
                        .clipShape(Capsule())
                }
            }
            .padding(12)
            .background(Color(nsColor: .controlBackgroundColor))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(Color.primary.opacity(0.08), lineWidth: 1)
            )
        }
        .padding(18)
        .frame(width: 490)
    }
}
