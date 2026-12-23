import { AppLanguage, ResolvedLanguage } from "./types";

export function resolveLanguage(pref: AppLanguage): ResolvedLanguage {
  if (pref === "en") return "en";
  if (pref === "zh-Hans") return "zh-Hans";
  const nav = (navigator.language || "en").toLowerCase();
  return nav.startsWith("zh") ? "zh-Hans" : "en";
}

export function t(en: string, zh: string, lang: ResolvedLanguage): string {
  return lang === "zh-Hans" ? zh : en;
}

export const strings = {
  settingsTitle: (l: ResolvedLanguage) => t("nnShaper Settings", "nnShaper 设置", l),
  settingsSubtitle: (l: ResolvedLanguage) =>
    t(
      "Windows Native Network Shaper · WFP + WinDivert",
      "Windows 原生网络限速器 · WFP + WinDivert",
      l
    ),
  statusActive: (l: ResolvedLanguage) => t("Kernel Shaper Active", "内核限速运行中", l),
  statusPaused: (l: ResolvedLanguage) => t("Shaper Paused", "限速已暂停", l),
  statusMonitorOnly: (l: ResolvedLanguage) =>
    t("Monitor Only · Enable Shaper", "仅监控 · 启用限速引擎", l),
  download: (l: ResolvedLanguage) => t("Download", "下载", l),
  upload: (l: ResolvedLanguage) => t("Upload", "上传", l),
  tabActive: (l: ResolvedLanguage) => t("Active", "活跃", l),
  tabLimited: (l: ResolvedLanguage) => t("Limited", "已限速", l),
  tabBlocked: (l: ResolvedLanguage) => t("Blocked", "已拦截", l),
  searchPlaceholder: (l: ResolvedLanguage) => t("Filter apps...", "搜索应用...", l),
  addAppTitle: (l: ResolvedLanguage) => t("Add App Rule...", "添加应用规则...", l),
  badgeBlocked: (l: ResolvedLanguage) => t("Blocked", "已拦截", l),
  badgePreset: (l: ResolvedLanguage) => t("Preset", "预设", l),
  presetHint: (l: ResolvedLanguage) =>
    t("Set a speed limit or block access", "设置限速或禁止联网", l),
  downloadLimit: (l: ResolvedLanguage) => t("Download Limit", "下载限速", l),
  uploadLimit: (l: ResolvedLanguage) => t("Upload Limit", "上传限速", l),
  globalLimit: (l: ResolvedLanguage) => t("Global Limit", "整机限速", l),
  clearGlobalLimit: (l: ResolvedLanguage) => t("Clear Limit", "清除限速", l),
  globalLimitHelp: (l: ResolvedLanguage) =>
    t("Configure system-wide bandwidth limit", "配置整机总带宽上限", l),
  unlimited: (l: ResolvedLanguage) => t("Unlimited", "无限制", l),
  maxLimitWarning: (maxLabel: string, l: ResolvedLanguage) =>
    t(`Max limit: ${maxLabel}`, `速率上限：最大 ${maxLabel}`, l),
  blockNetwork: (l: ResolvedLanguage) => t("Block Network", "禁止联网", l),
  blockNetworkDesc: (l: ResolvedLanguage) =>
    t("Block all network traffic", "阻断该应用的全部网络流量", l),
  blockSelfDisabled: (l: ResolvedLanguage) =>
    t("nnShaper cannot block itself", "无法阻断 nnShaper 自身", l),
  criticalBlockWarn: (name: string, l: ResolvedLanguage) =>
    t(
      `Blocking ${name} may disrupt DNS, DHCP, or core system networking and disconnect this machine.`,
      `阻断 ${name} 可能影响 DNS、DHCP 等系统核心网络服务，导致整机断网。`,
      l
    ),
  blockAnyway: (l: ResolvedLanguage) => t("Block Anyway", "仍要拦截", l),
  cancel: (l: ResolvedLanguage) => t("Cancel", "取消", l),
  clearRule: (l: ResolvedLanguage) => t("Clear Rule", "清除规则", l),
  emptyActive: (l: ResolvedLanguage) =>
    t("Waiting for active network traffic...", "等待网络流量...", l),
  emptyActiveMonitorOnly: (l: ResolvedLanguage) =>
    t(
      "Install nnshaperd service to view per-app traffic & limits.",
      "安装 nnshaperd 服务以查看单应用流量与限速。",
      l
    ),
  emptyLimited: (l: ResolvedLanguage) => t("No throttled apps", "暂无已限速应用", l),
  emptyBlocked: (l: ResolvedLanguage) => t("No blocked apps", "暂无已拦截应用", l),
  noMatchingApps: (q: string, l: ResolvedLanguage) =>
    t(`No apps matching "${q}"`, `未找到匹配“${q}”的应用`, l),
  sessionPrefix: (l: ResolvedLanguage) => t("Session:", "本次:", l),
  resetAll: (l: ResolvedLanguage) => t("Reset All Rules", "重置全部规则", l),
  quit: (l: ResolvedLanguage) => t("Quit nnShaper", "退出 nnShaper", l),
  pinHelp: (pinned: boolean, l: ResolvedLanguage) =>
    pinned
      ? t("Unpin Panel (auto-hide)", "取消固定面板（自动收起）", l)
      : t("Pin Panel (keep open)", "固定面板（保持显示）", l),
  settingsHelp: (l: ResolvedLanguage) => t("Preferences & Service Setup", "偏好设置与服务管理", l),
  openSettings: (l: ResolvedLanguage) => t("Open Settings", "打开设置", l),
  hidePill: (l: ResolvedLanguage) => t("Hide Speed Pill", "隐藏悬浮网速条", l),
  openPanel: (l: ResolvedLanguage) => t("Show Panel", "显示主面板", l),
  minus60s: (l: ResolvedLanguage) => t("-60s", "-60秒", l),
  minus30s: (l: ResolvedLanguage) => t("-30s", "-30秒", l),
  now: (l: ResolvedLanguage) => t("now", "现在", l),
  serviceCardTitle: (l: ResolvedLanguage) =>
    t("Privileged Shaper Service (nnshaperd)", "特权限速服务 (nnshaperd)", l),
  serviceRunning: (l: ResolvedLanguage) => t("Installed & Running", "已安装并运行", l),
  serviceNotRunning: (l: ResolvedLanguage) => t("Not Installed / Stopped", "未安装或未运行", l),
  serviceDesc: (l: ResolvedLanguage) =>
    t(
      "Installs nnshaperd.exe as a Windows Service (LocalSystem) so ETW monitoring, WFP blocking, and WinDivert shaping run silently without repeated UAC prompts.",
      "将 nnshaperd.exe 安装为 Windows 系统服务（LocalSystem），使 ETW 监控、WFP 断网与 WinDivert 限速静默生效，无需反复触发 UAC 弹窗。",
      l
    ),
  installService: (l: ResolvedLanguage) => t("Install & Start Service", "安装并启动服务", l),
  reinstallService: (l: ResolvedLanguage) => t("Reinstall Service", "重新安装服务", l),
  uninstallService: (l: ResolvedLanguage) => t("Uninstall", "卸载", l),
  serviceInstalledOk: (l: ResolvedLanguage) =>
    t("Service installed and started successfully.", "服务已安装并成功启动。", l),
  serviceUninstalledOk: (l: ResolvedLanguage) =>
    t("Service stopped and removed.", "服务已停止并卸载。", l),
  languageTitle: (l: ResolvedLanguage) => t("Language", "界面语言", l),
  langSystem: (l: ResolvedLanguage) => t("System", "跟随系统", l),
  speedUnitTitle: (l: ResolvedLanguage) => t("Speed Display Unit", "速率显示单位", l),
  noiseFilterTitle: (l: ResolvedLanguage) => t("Idle Noise Filter", "静默流量过滤", l),
  noiseFilterDesc: (l: ResolvedLanguage) =>
    t("Zero out floating speed pill below threshold", "悬浮网速条低于阈值时显示为 0", l),
  noiseOff: (l: ResolvedLanguage) => t("Off", "关闭", l),
  showPillTitle: (l: ResolvedLanguage) => t("Floating Speed Pill", "桌面悬浮网速条", l),
  showPillDesc: (l: ResolvedLanguage) =>
    t("Draggable always-on-top mini speed monitor", "可拖动置顶的迷你实时网速胶囊", l),
  pillMutedTitle: (l: ResolvedLanguage) => t("Muted Gray Style", "低调单色灰", l),
  pillMutedDesc: (l: ResolvedLanguage) =>
    t("Neutral translucent gray with monochrome text", "中性半透明灰底与单色文字，降低视觉干扰", l),
  hidePillFullscreenTitle: (l: ResolvedLanguage) =>
    t("Auto-Hide in Fullscreen", "全屏时自动隐藏", l),
  hidePillFullscreenDesc: (l: ResolvedLanguage) =>
    t("Hide automatically during fullscreen games or video", "运行全屏游戏或视频时自动隐藏悬浮条", l),
  launchAtLoginTitle: (l: ResolvedLanguage) => t("Launch at Login", "开机自动启动", l),
  launchAtLoginDesc: (l: ResolvedLanguage) =>
    t("Automatically start nnShaper on Windows sign-in", "登录 Windows 时自动启动网速监控", l),
  settingsFooter: (l: ResolvedLanguage) =>
    t(
      "Windows Service (nnshaperd) · WFP + WinDivert targeted shaping · Zero routing conflict with VPN & proxies",
      "Windows 服务 (nnshaperd) · WFP + WinDivert 靶向限速 · 不修改系统路由表，兼容 VPN 与代理",
      l
    ),
  openStatsHelp: (l: ResolvedLanguage) => t("Open Traffic Statistics", "打开流量统计", l),
  statsRangeToday: (l: ResolvedLanguage) => t("Today", "今天", l),
  statsRangeDays7: (l: ResolvedLanguage) => t("7D", "7天", l),
  statsRangeDays30: (l: ResolvedLanguage) => t("30D", "30天", l),
  statsRangeThisMonth: (l: ResolvedLanguage) => t("Month", "本月", l),
  statsRangeMonths12: (l: ResolvedLanguage) => t("12M", "近1年", l),
  statsRangeAllTime: (l: ResolvedLanguage) => t("All", "全部", l),
  statsExportCsv: (l: ResolvedLanguage) => t("Export CSV", "导出 CSV", l),
  statsExportSuccess: (l: ResolvedLanguage) => t("CSV exported", "已导出 CSV", l),
  statsExportFailed: (l: ResolvedLanguage) => t("Failed to export CSV", "导出 CSV 失败", l),
  statsTotalTraffic: (l: ResolvedLanguage) => t("Total Traffic", "总流量", l),
  statsTrendTitle: (l: ResolvedLanguage) => t("Traffic Trend", "流量趋势", l),
  statsAllApps: (l: ResolvedLanguage) => t("All Apps", "全部应用", l),
  statsAppsHeading: (n: number, l: ResolvedLanguage) =>
    t(`Applications (${n})`, `应用排行 (${n})`, l),
  statsColApp: (l: ResolvedLanguage) => t("App", "应用", l),
  statsColShare: (l: ResolvedLanguage) => t("Share", "占比", l),
  statsSortTotal: (l: ResolvedLanguage) => t("Total", "合计", l),
  statsOtherProcesses: (l: ResolvedLanguage) => t("Other Processes", "其他进程", l),
  statsSearchPlaceholder: (l: ResolvedLanguage) => t("Filter apps...", "搜索应用...", l),
  statsRefresh: (l: ResolvedLanguage) => t("Refresh", "刷新", l),
  statsClearHistory: (l: ResolvedLanguage) => t("Clear History", "清除历史", l),
  statsClearConfirmAll: (l: ResolvedLanguage) =>
    t("Clear all recorded traffic history?", "确定清空所有历史流量记录吗？", l),
  statsClearConfirmApp: (name: string, l: ResolvedLanguage) =>
    t(`Clear recorded traffic history for ${name}?`, `确定清除 ${name} 的历史流量记录吗？`, l),
  confirmClear: (l: ResolvedLanguage) => t("Confirm", "确认清除", l),
  statsNoData: (l: ResolvedLanguage) =>
    t("No traffic history recorded for this period yet.", "该时间段暂无流量记录。", l),
  statsDaemonRequiredTitle: (l: ResolvedLanguage) =>
    t("Background Service Required", "需要启用后台服务", l),
  statsDaemonRequiredDesc: (l: ResolvedLanguage) =>
    t(
      "Install and start nnshaperd in Settings to record persistent per-app traffic history.",
      "请在设置中安装并启动 nnshaperd 服务，以开启跨会话按应用流量历史统计。",
      l
    ),
  statsOpenSettings: (l: ResolvedLanguage) => t("Open Settings", "打开设置", l),
  statsDrillDownHint: (l: ResolvedLanguage) =>
    t("Click an app to view its trend", "点击应用可查看独立趋势", l),
  statsResetView: (l: ResolvedLanguage) => t("Show All", "返回全部", l),
  statsLoadError: (l: ResolvedLanguage) =>
    t("Failed to load traffic statistics.", "读取流量统计失败。", l),
};
