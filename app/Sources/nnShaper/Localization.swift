import Foundation

enum ResolvedLanguage: Equatable {
    case en
    case zhHans
}

enum AppLanguage: String, CaseIterable, Identifiable {
    case system = "system"
    case en = "en"
    case zhHans = "zh-Hans"

    var id: String { rawValue }

    var resolved: ResolvedLanguage {
        switch self {
        case .en:
            return .en
        case .zhHans:
            return .zhHans
        case .system:
            let preferred = Locale.preferredLanguages.first?.lowercased() ?? "en"
            return preferred.hasPrefix("zh") ? .zhHans : .en
        }
    }

    func displayLabel(in lang: ResolvedLanguage) -> String {
        switch self {
        case .system:
            return lang == .zhHans ? "跟随系统" : "System"
        case .en:
            return "English"
        case .zhHans:
            return "简体中文"
        }
    }
}

enum DaemonActionMessage: Equatable {
    case requiresDaemon
    case scriptNotFound(String)
    case daemonInstalled
    case daemonUninstalled
    case canceledOrFailed
    case raw(String)

    func localized(in lang: ResolvedLanguage) -> String {
        switch self {
        case .requiresDaemon:
            return L10n.daemonRequiresInstall(lang)
        case .scriptNotFound(let scriptName):
            return L10n.scriptNotFound(scriptName, lang)
        case .daemonInstalled:
            return L10n.daemonInstalledSuccess(lang)
        case .daemonUninstalled:
            return L10n.daemonUninstalledSuccess(lang)
        case .canceledOrFailed:
            return L10n.canceledOrFailed(lang)
        case .raw(let text):
            return text
        }
    }
}

enum L10n {
    private static func t(_ en: String, _ zh: String, _ lang: ResolvedLanguage) -> String {
        switch lang {
        case .en: return en
        case .zhHans: return zh
        }
    }

    // MARK: - Menu & Window (nnShaperApp.swift)

    static func quitMenuTitle(_ lang: ResolvedLanguage) -> String {
        t("Quit nnShaper", "退出 nnShaper", lang)
    }

    static func editMenuTitle(_ lang: ResolvedLanguage) -> String {
        t("Edit", "编辑", lang)
    }

    static func cut(_ lang: ResolvedLanguage) -> String {
        t("Cut", "剪切", lang)
    }

    static func copy(_ lang: ResolvedLanguage) -> String {
        t("Copy", "拷贝", lang)
    }

    static func paste(_ lang: ResolvedLanguage) -> String {
        t("Paste", "粘贴", lang)
    }

    static func selectAll(_ lang: ResolvedLanguage) -> String {
        t("Select All", "全选", lang)
    }

    static func settingsWindowTitle(_ lang: ResolvedLanguage) -> String {
        t("nnShaper Settings", "nnShaper 设置", lang)
    }

    static func addAppPanelTitle(_ lang: ResolvedLanguage) -> String {
        t("Add App Rule", "添加应用规则", lang)
    }

    static func addAppPanelMessage(_ lang: ResolvedLanguage) -> String {
        t(
            "Choose one or more applications to configure speed limits or block network access.",
            "选择一个或多个应用以配置限速或禁止联网规则。",
            lang
        )
    }

    static func addAppPanelPrompt(_ lang: ResolvedLanguage) -> String {
        t("Add", "添加", lang)
    }

    // MARK: - Popover Header & Status (PopoverView.swift)

    static func helpToggleShaper(_ lang: ResolvedLanguage) -> String {
        t("Enable / Pause Kernel Shaper", "启用 / 暂停内核限速", lang)
    }

    static func helpInstallDaemonForShaping(_ lang: ResolvedLanguage) -> String {
        t("Install nnshaperd to enable shaping", "安装 nnshaperd 以启用限速", lang)
    }

    static func helpUnpinPanel(_ lang: ResolvedLanguage) -> String {
        t("Unpin Panel (Auto-hide on outside click)", "取消固定面板（点击外部自动收起）", lang)
    }

    static func helpPinPanel(_ lang: ResolvedLanguage) -> String {
        t("Pin Panel (Keep open)", "固定面板（保持显示）", lang)
    }

    static func helpOpenSettings(_ lang: ResolvedLanguage) -> String {
        t("Preferences & Daemon Setup", "偏好设置与守护进程管理", lang)
    }

    static func statusShaperActive(_ lang: ResolvedLanguage) -> String {
        t("Kernel Shaper Active", "内核限速运行中", lang)
    }

    static func statusShaperPaused(_ lang: ResolvedLanguage) -> String {
        t("Shaper Paused", "限速已暂停", lang)
    }

    static func statusMonitorOnly(_ lang: ResolvedLanguage) -> String {
        t("Monitor Only · Enable Shaper", "仅监控 · 启用限速引擎", lang)
    }

    static func helpInstallDaemonDetail(_ lang: ResolvedLanguage) -> String {
        t(
            "Click to install nnshaperd for per-app throttling & blocking",
            "点击安装 nnshaperd 以启用单应用限速与断网",
            lang
        )
    }

    // MARK: - Global Speed Card & Sparkline

    static func download(_ lang: ResolvedLanguage) -> String {
        t("Download", "下载", lang)
    }

    static func upload(_ lang: ResolvedLanguage) -> String {
        t("Upload", "上传", lang)
    }

    static func sparklineMinus60s(_ lang: ResolvedLanguage) -> String {
        t("-60s", "-60秒", lang)
    }

    static func sparklineMinus30s(_ lang: ResolvedLanguage) -> String {
        t("-30s", "-30秒", lang)
    }

    static func sparklineNow(_ lang: ResolvedLanguage) -> String {
        t("now", "现在", lang)
    }

    static func globalLimit(_ lang: ResolvedLanguage) -> String {
        t("Global Limit", "整机限速", lang)
    }

    static func clearGlobalLimit(_ lang: ResolvedLanguage) -> String {
        t("Clear Limit", "清除限速", lang)
    }

    static func helpGlobalLimit(_ lang: ResolvedLanguage) -> String {
        t("Configure system-wide bandwidth limit", "配置整机总带宽上限", lang)
    }

    // MARK: - Filter Row, Empty States & Footer

    static func tabActive(_ lang: ResolvedLanguage) -> String {
        t("Active", "活跃", lang)
    }

    static func tabLimited(_ lang: ResolvedLanguage) -> String {
        t("Limited", "已限速", lang)
    }

    static func tabBlocked(_ lang: ResolvedLanguage) -> String {
        t("Blocked", "已拦截", lang)
    }

    static func searchPlaceholder(_ lang: ResolvedLanguage) -> String {
        t("Filter apps...", "搜索应用...", lang)
    }

    static func helpAddAppRule(_ lang: ResolvedLanguage) -> String {
        t("Add app rule from Applications...", "从应用程序添加预设规则...", lang)
    }

    static func helpInstallDaemonToAdd(_ lang: ResolvedLanguage) -> String {
        t("Install nnshaperd to add app rules", "安装 nnshaperd 以添加应用规则", lang)
    }

    static func addAppButton(_ lang: ResolvedLanguage) -> String {
        t("Add App...", "添加应用...", lang)
    }

    static func noMatchingApps(_ query: String, _ lang: ResolvedLanguage) -> String {
        t("No apps matching \"\(query)\"", "未找到匹配“\(query)”的应用", lang)
    }

    static func emptyActive(_ lang: ResolvedLanguage) -> String {
        t("Waiting for active network traffic...", "等待网络流量...", lang)
    }

    static func emptyLimited(_ lang: ResolvedLanguage) -> String {
        t("No throttled apps", "暂无已限速应用", lang)
    }

    static func emptyBlocked(_ lang: ResolvedLanguage) -> String {
        t("No blocked apps", "暂无已拦截应用", lang)
    }

    static func sessionPrefix(_ lang: ResolvedLanguage) -> String {
        t("Session:", "本次:", lang)
    }

    static func resetAllRules(_ lang: ResolvedLanguage) -> String {
        t("Reset All Rules", "重置全部规则", lang)
    }

    static func helpResetAllRules(_ lang: ResolvedLanguage) -> String {
        t("Clear all speed limits and blocked apps", "清除全部限速与禁止联网规则", lang)
    }

    static func helpQuit(_ lang: ResolvedLanguage) -> String {
        t("Quit nnShaper (⌘Q)", "退出 nnShaper (⌘Q)", lang)
    }

    // MARK: - AppRowView

    static func badgeBlocked(_ lang: ResolvedLanguage) -> String {
        t("Blocked", "已拦截", lang)
    }

    static func badgePreset(_ lang: ResolvedLanguage) -> String {
        t("Preset", "预设", lang)
    }

    static func presetHint(_ lang: ResolvedLanguage) -> String {
        t("Set a speed limit or block access", "设置限速或禁止联网", lang)
    }

    static func downloadLimit(_ lang: ResolvedLanguage) -> String {
        t("Download Limit", "下载限速", lang)
    }

    static func uploadLimit(_ lang: ResolvedLanguage) -> String {
        t("Upload Limit", "上传限速", lang)
    }

    static func unlimited(_ lang: ResolvedLanguage) -> String {
        t("Unlimited", "无限制", lang)
    }

    static func helpCustomLimit(isDownload: Bool, _ lang: ResolvedLanguage) -> String {
        if isDownload {
            return t("Click to enter custom download limit", "点击输入自定义下载限速", lang)
        } else {
            return t("Click to enter custom upload limit", "点击输入自定义上传限速", lang)
        }
    }

    static func dummynetMaxLimit(_ maxLabel: String, _ lang: ResolvedLanguage) -> String {
        t("Max limit: \(maxLabel)", "速率上限：最大 \(maxLabel)", lang)
    }

    static func clearRule(_ lang: ResolvedLanguage) -> String {
        t("Clear Rule", "清除规则", lang)
    }

    static func blockNetwork(_ lang: ResolvedLanguage) -> String {
        t("Block Network", "禁止联网", lang)
    }

    static func blockNetworkDesc(_ lang: ResolvedLanguage) -> String {
        t("Block all network traffic", "阻断该应用的全部网络流量", lang)
    }

    static func blockSelfDisabled(_ lang: ResolvedLanguage) -> String {
        t("nnShaper cannot block itself", "无法阻断 nnShaper 自身", lang)
    }

    static func criticalBlockWarn(_ name: String, _ lang: ResolvedLanguage) -> String {
        t(
            "Blocking \(name) may disrupt DNS or core system networking and disconnect this Mac.",
            "阻断 \(name) 可能影响 DNS 等系统核心网络服务，导致整机断网。",
            lang
        )
    }

    static func blockAnyway(_ lang: ResolvedLanguage) -> String {
        t("Block Anyway", "仍要拦截", lang)
    }

    static func requiresDaemonInSettings(_ lang: ResolvedLanguage) -> String {
        t("Requires nnshaperd in Settings", "请先在设置中安装 nnshaperd", lang)
    }

    // MARK: - Settings

    static func settingsSubtitle(_ lang: ResolvedLanguage) -> String {
        t(
            "macOS Native Network Shaper · SIP-Friendly Kernel Mode",
            "macOS 原生网络限速器 · 兼容 SIP 内核模式",
            lang
        )
    }

    static func daemonCardTitle(_ lang: ResolvedLanguage) -> String {
        t("Privileged Shaper Daemon (nnshaperd)", "特权限速守护进程 (nnshaperd)", lang)
    }

    static func daemonRunning(_ lang: ResolvedLanguage) -> String {
        t("Installed & Running", "已安装并运行", lang)
    }

    static func daemonNotRunning(_ lang: ResolvedLanguage) -> String {
        t("Not Running", "未运行", lang)
    }

    static func daemonDescription(_ lang: ResolvedLanguage) -> String {
        t(
            "Installs the background helper so per-app throttling and blocking work silently without prompting for your password again.",
            "在后台安装特权服务，使单应用限速与断网静默生效，无需反复输入管理员密码。",
            lang
        )
    }

    static func reinstallDaemon(_ lang: ResolvedLanguage) -> String {
        t("Reinstall Daemon", "重新安装守护进程", lang)
    }

    static func installAndStartDaemon(_ lang: ResolvedLanguage) -> String {
        t("Install & Start Daemon", "安装并启动守护进程", lang)
    }

    static func uninstallDaemon(_ lang: ResolvedLanguage) -> String {
        t("Uninstall", "卸载", lang)
    }

    static func languageTitle(_ lang: ResolvedLanguage) -> String {
        t("Language", "界面语言", lang)
    }

    static func speedDisplayUnit(_ lang: ResolvedLanguage) -> String {
        t("Speed Display Unit", "速率显示单位", lang)
    }

    static func idleNoiseFilter(_ lang: ResolvedLanguage) -> String {
        t("Idle Noise Filter", "静默流量过滤", lang)
    }

    static func idleNoiseFilterDesc(_ lang: ResolvedLanguage) -> String {
        t(
            "Zero out menu bar speed below threshold",
            "菜单栏网速低于阈值时显示为 0",
            lang
        )
    }

    static func noiseOff(_ lang: ResolvedLanguage) -> String {
        t("Off", "关闭", lang)
    }

    static func launchAtLogin(_ lang: ResolvedLanguage) -> String {
        t("Launch at Login", "开机自动启动", lang)
    }

    static func launchAtLoginDesc(_ lang: ResolvedLanguage) -> String {
        t(
            "Automatically start menu bar monitor on sign in",
            "登录 macOS 时自动启动菜单栏监控",
            lang
        )
    }

    static func settingsFooterNote(_ lang: ResolvedLanguage) -> String {
        t(
            "Isolated pf anchor (com.apple/nnshaper) · Compatible with VPN & proxies",
            "独立 pf 子锚点 (com.apple/nnshaper) · 不修改路由表，兼容 VPN 与代理",
            lang
        )
    }

    // MARK: - Daemon Action Messages

    static func daemonRequiresInstall(_ lang: ResolvedLanguage) -> String {
        t(
            "Install the background kernel shaper daemon in Settings to apply throttling or blocking.",
            "请先在设置中安装后台内核限速守护进程，以启用限速或断网。",
            lang
        )
    }

    static func launchAtLoginFailed(_ error: String, _ lang: ResolvedLanguage) -> String {
        t(
            "Launch at Login update failed: \(error)",
            "更新开机自启失败：\(error)",
            lang
        )
    }

    static func scriptNotFound(_ scriptName: String, _ lang: ResolvedLanguage) -> String {
        t(
            "Could not locate \(scriptName). Run via bundled nnShaper.app or project directory.",
            "未找到 \(scriptName)，请通过打包后的 nnShaper.app 或项目目录运行。",
            lang
        )
    }

    static func daemonInstalledSuccess(_ lang: ResolvedLanguage) -> String {
        t(
            "nnshaperd installed & started successfully.",
            "nnshaperd 已成功安装并启动。",
            lang
        )
    }

    static func daemonUninstalledSuccess(_ lang: ResolvedLanguage) -> String {
        t(
            "nnshaperd uninstalled successfully.",
            "nnshaperd 已成功卸载。",
            lang
        )
    }

    static func canceledOrFailed(_ lang: ResolvedLanguage) -> String {
        t("Canceled or failed", "已取消或执行失败", lang)
    }

    // MARK: - Traffic Statistics Window

    static func statsWindowTitle(_ lang: ResolvedLanguage) -> String {
        t("nnShaper Traffic Statistics", "nnShaper 流量统计", lang)
    }

    static func helpOpenStats(_ lang: ResolvedLanguage) -> String {
        t("Open Traffic Statistics", "打开流量统计", lang)
    }

    static func statsRangeToday(_ lang: ResolvedLanguage) -> String {
        t("Today", "今天", lang)
    }

    static func statsRangeDays7(_ lang: ResolvedLanguage) -> String {
        t("7D", "7天", lang)
    }

    static func statsRangeDays30(_ lang: ResolvedLanguage) -> String {
        t("30D", "30天", lang)
    }

    static func statsRangeThisMonth(_ lang: ResolvedLanguage) -> String {
        t("Month", "本月", lang)
    }

    static func statsRangeMonths12(_ lang: ResolvedLanguage) -> String {
        t("12M", "近1年", lang)
    }

    static func statsRangeAllTime(_ lang: ResolvedLanguage) -> String {
        t("All", "全部", lang)
    }

    static func statsExportCsv(_ lang: ResolvedLanguage) -> String {
        t("Export CSV", "导出 CSV", lang)
    }

    static func statsExportSuccess(_ lang: ResolvedLanguage) -> String {
        t("CSV exported", "已导出 CSV", lang)
    }

    static func statsExportFailed(_ lang: ResolvedLanguage) -> String {
        t("Failed to export CSV", "导出 CSV 失败", lang)
    }

    static func statsTotalTraffic(_ lang: ResolvedLanguage) -> String {
        t("Total Traffic", "总流量", lang)
    }

    static func statsTrendTitle(_ lang: ResolvedLanguage) -> String {
        t("Traffic Trend", "流量趋势", lang)
    }

    static func statsAllApps(_ lang: ResolvedLanguage) -> String {
        t("All Apps", "全部应用", lang)
    }

    static func statsAppsHeading(_ count: Int, _ lang: ResolvedLanguage) -> String {
        t("Applications (\(count))", "应用排行 (\(count))", lang)
    }

    static func statsColApp(_ lang: ResolvedLanguage) -> String {
        t("App", "应用", lang)
    }

    static func statsColShare(_ lang: ResolvedLanguage) -> String {
        t("Share", "占比", lang)
    }

    static func statsSortTotal(_ lang: ResolvedLanguage) -> String {
        t("Total", "合计", lang)
    }

    static func statsOtherProcesses(_ lang: ResolvedLanguage) -> String {
        t("Other Processes", "其他进程", lang)
    }

    static func statsSearchPlaceholder(_ lang: ResolvedLanguage) -> String {
        t("Filter apps...", "搜索应用...", lang)
    }

    static func statsRefresh(_ lang: ResolvedLanguage) -> String {
        t("Refresh", "刷新", lang)
    }

    static func statsClearHistory(_ lang: ResolvedLanguage) -> String {
        t("Clear History", "清除历史", lang)
    }

    static func statsClearConfirmMessage(_ lang: ResolvedLanguage) -> String {
        t("Clear all recorded traffic history?", "确定清空所有历史流量记录吗？", lang)
    }

    static func statsClearConfirmAppMessage(_ name: String, _ lang: ResolvedLanguage) -> String {
        t("Clear recorded traffic history for \(name)?", "确定清除 \(name) 的历史流量记录吗？", lang)
    }

    static func confirm(_ lang: ResolvedLanguage) -> String {
        t("Confirm", "确认清除", lang)
    }

    static func cancel(_ lang: ResolvedLanguage) -> String {
        t("Cancel", "取消", lang)
    }

    static func statsNoData(_ lang: ResolvedLanguage) -> String {
        t("No traffic history recorded for this period yet.", "该时间段暂无流量记录。", lang)
    }

    static func statsDaemonRequiredTitle(_ lang: ResolvedLanguage) -> String {
        t("Background Service Required", "需要启用后台服务", lang)
    }

    static func statsDaemonRequiredDesc(_ lang: ResolvedLanguage) -> String {
        t(
            "Install and start nnshaperd in Settings to record persistent per-app traffic history.",
            "请在设置中安装并启动 nnshaperd 服务，以开启跨会话按应用流量历史统计。",
            lang
        )
    }

    static func statsOpenSettings(_ lang: ResolvedLanguage) -> String {
        t("Open Settings", "打开设置", lang)
    }

    static func statsDrillDownHint(_ lang: ResolvedLanguage) -> String {
        t("Click an app to view its trend", "点击应用可查看独立趋势", lang)
    }

    static func statsResetView(_ lang: ResolvedLanguage) -> String {
        t("Show All", "返回全部", lang)
    }

    static func statsLoadError(_ lang: ResolvedLanguage) -> String {
        t("Failed to load traffic statistics.", "读取流量统计失败。", lang)
    }
}
