import SwiftUI

struct SettingsWindowView: View {
    @ObservedObject var store: AppStore

    var body: some View {
        let lang = store.lang
        VStack(alignment: .leading, spacing: 16) {
            // Title Header
            HStack(spacing: 10) {
                if let appIcon = Theme.bundledAppIcon {
                    Image(nsImage: appIcon)
                        .resizable()
                        .interpolation(.high)
                        .antialiased(true)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: 36, height: 36)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                } else {
                    ZStack {
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(Theme.surfaceContainerHigh)
                        DualArrowMark(upColor: Theme.emeraldGreen, downColor: Theme.electricBlue, showDivider: true)
                            .frame(width: 18, height: 18)
                    }
                    .frame(width: 36, height: 36)
                }

                VStack(alignment: .leading, spacing: 2) {
                    Text(L10n.settingsWindowTitle(lang))
                        .font(.system(size: 16, weight: .semibold))
                    Text(L10n.settingsSubtitle(lang))
                        .font(.system(size: 11))
                        .foregroundColor(.secondary)
                }
            }

            Divider()

            // Daemon Card
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Label(L10n.daemonCardTitle(lang), systemImage: "shield.lefthalf.filled")
                        .font(.system(size: 13, weight: .semibold))
                    Spacer()
                    HStack(spacing: 5) {
                        Circle()
                            .fill(store.isDaemonConnected ? Theme.emeraldGreen : Theme.amberThrottle)
                            .frame(width: 7, height: 7)
                        Text(store.isDaemonConnected ? L10n.daemonRunning(lang) : L10n.daemonNotRunning(lang))
                            .font(.system(size: 11, weight: .medium))
                            .foregroundColor(store.isDaemonConnected ? Theme.emeraldGreen : Theme.amberThrottle)
                    }
                }

                Text(L10n.daemonDescription(lang))
                    .font(.system(size: 11))
                    .lineSpacing(2)
                    .foregroundColor(.secondary)
                    .fixedSize(horizontal: false, vertical: true)

                HStack(spacing: 10) {
                    Button {
                        store.installDaemon()
                    } label: {
                        Text(store.isDaemonConnected ? L10n.reinstallDaemon(lang) : L10n.installAndStartDaemon(lang))
                            .frame(minWidth: 140)
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(store.isManagingDaemon)

                    Button(role: .destructive) {
                        store.uninstallDaemon()
                    } label: {
                        Text(L10n.uninstallDaemon(lang))
                    }
                    .disabled(store.isManagingDaemon)

                    if store.isManagingDaemon {
                        ProgressView()
                            .controlSize(.small)
                    }
                }

                if let msg = store.daemonActionMessage?.localized(in: lang), !msg.isEmpty {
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
                    Text(L10n.languageTitle(lang))
                        .font(.system(size: 13))
                    Spacer()
                    Picker("", selection: $store.appLanguage) {
                        ForEach(AppLanguage.allCases) { option in
                            Text(option.displayLabel(in: lang)).tag(option)
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.menu)
                    .frame(width: 130)
                }

                Divider()

                HStack {
                    Text(L10n.speedDisplayUnit(lang))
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

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L10n.idleNoiseFilter(lang))
                            .font(.system(size: 13))
                        Text(L10n.idleNoiseFilterDesc(lang))
                            .font(.system(size: 11))
                            .foregroundColor(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer()
                    Picker("", selection: $store.menuBarNoiseThreshold) {
                        ForEach(MenuBarNoiseThreshold.allCases) { threshold in
                            Text(threshold.label(in: lang)).tag(threshold)
                        }
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 140)
                }

                Divider()

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L10n.launchAtLogin(lang))
                            .font(.system(size: 13))
                        Text(L10n.launchAtLoginDesc(lang))
                            .font(.system(size: 11))
                            .foregroundColor(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        if let err = store.launchAtLoginError, !err.isEmpty {
                            Text(L10n.launchAtLoginFailed(err, lang))
                                .font(.system(size: 11))
                                .foregroundColor(Theme.coralRed)
                                .fixedSize(horizontal: false, vertical: true)
                        }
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
            }
            .padding(12)
            .background(Color(nsColor: .controlBackgroundColor))
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(Color.primary.opacity(0.08), lineWidth: 1)
            )

            Text(L10n.settingsFooterNote(lang))
                .font(.system(size: 11))
                .foregroundColor(.secondary.opacity(0.8))
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .center)
        }
        .padding(18)
        .frame(width: 490)
    }
}
