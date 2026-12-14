//! lang-allow: 内置中英双语设置文案
//! 模块化设置系统内置中英双语（`en-US` / `zh-CN`）静态文案表。
//!
//! 覆盖全部七大内置模块（外观、背景、显示与字体、语言、动效、网络、更新）的标题、
//! 简介、选项标签、操作按钮与搜索占位符，零堆分配，供渲染层与宿主设置壳直接消费。

use unbound_app::i18n::Locale;

/// 设置系统静态本地化文案集。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SettingsStrings {
    /// 设置页面总标题。
    pub settings_title: &'static str,
    /// 全局搜索框占位提示文本。
    pub search_placeholder: &'static str,
    /// 搜索无命中结果时的空态文案。
    pub search_no_results: &'static str,
    /// 重置当前模块按钮标签。
    pub reset_module: &'static str,
    /// 重置全部设置按钮标签。
    pub reset_all: &'static str,
    /// 返回上一级按钮标签。
    pub back: &'static str,
    /// 通用「跟随系统默认」选项标签。
    pub system_default: &'static str,
    /// 开关开启状态文案（`"On"` / `"开"`）。
    pub toggle_on: &'static str,
    /// 开关关闭状态文案（`"Off"` / `"关"`）。
    pub toggle_off: &'static str,

    // ── 七大内置模块标题与描述 ──
    /// 外观模块标题。
    pub appearance_title: &'static str,
    /// 外观模块简介。
    pub appearance_description: &'static str,
    /// 背景模块标题。
    pub background_title: &'static str,
    /// 背景模块简介。
    pub background_description: &'static str,
    /// 显示模块标题。
    pub display_title: &'static str,
    /// 显示模块简介。
    pub display_description: &'static str,
    /// 语言模块标题。
    pub language_title: &'static str,
    /// 语言模块简介。
    pub language_description: &'static str,
    /// 动效模块标题。
    pub motion_title: &'static str,
    /// 动效模块简介。
    pub motion_description: &'static str,
    /// 网络模块标题。
    pub network_title: &'static str,
    /// 网络模块简介。
    pub network_description: &'static str,
    /// 更新模块标题。
    pub updates_title: &'static str,
    /// 更新模块简介。
    pub updates_description: &'static str,
    /// 提示与行为模块标题。
    pub prompts_behavior_title: &'static str,
    /// 提示与行为模块简介。
    pub prompts_behavior_description: &'static str,

    // ── 外观模块选项标签 ──
    /// 主题模式行标题。
    pub theme_label: &'static str,
    /// 主题模式行说明副标题。
    pub theme_description: &'static str,
    /// 主题：跟随系统。
    pub theme_system: &'static str,
    /// 主题：浅色。
    pub theme_light: &'static str,
    /// 主题：深色。
    pub theme_dark: &'static str,
    /// 主题：高对比度。
    pub theme_high_contrast: &'static str,
    /// 表面材质行标题。
    pub surface_style_label: &'static str,
    /// 表面材质行说明副标题。
    pub surface_style_description: &'static str,
    /// 表面材质：毛玻璃（Acrylic）。
    pub surface_style_acrylic: &'static str,
    /// 表面材质：不透明纯色（Solid）。
    pub surface_style_solid: &'static str,
    /// 表面材质：半透明薄纱（Translucent）。
    pub surface_style_translucent: &'static str,
    /// 表面材质：极简扁平（Flat）。
    pub surface_style_flat: &'static str,
    /// 强调色区块标题。
    pub accent_label: &'static str,
    /// 强调色：跟随系统。
    pub accent_system: &'static str,
    /// 强调色：手动选择。
    pub accent_manual: &'static str,
    /// 强调色：品牌预设。
    pub accent_brand: &'static str,
    /// 强调色：自定义颜色。
    pub accent_custom: &'static str,
    /// 最近使用颜色标题。
    pub accent_recent: &'static str,
    /// 在标题栏显示强调色开关标题。
    pub accent_title_bar_label: &'static str,
    /// 后景材质标题。
    pub backdrop_label: &'static str,
    /// 后景材质行说明副标题。
    pub backdrop_description: &'static str,
    /// 后景材质：Mica。
    pub backdrop_mica: &'static str,
    /// 后景材质：Tabbed。
    pub backdrop_tabbed: &'static str,
    /// 后景材质：Acrylic。
    pub backdrop_acrylic: &'static str,
    /// 后景材质：无。
    pub backdrop_none: &'static str,
    /// 后景效果强度行标题。
    pub backdrop_strength_label: &'static str,
    /// 后景效果强度行说明副标题。
    pub backdrop_strength_description: &'static str,
    /// 圆角系统折叠卡标题。
    pub corner_label: &'static str,
    /// 圆角系统折叠卡说明。
    pub corner_description: &'static str,
    /// 圆角预设：无圆角（直角）。
    pub corner_preset_sharp: &'static str,
    /// 圆角预设：标准圆角（CSS n=2）。
    pub corner_preset_css_round: &'static str,
    /// 圆角预设：小米超椭圆（n=3）。
    pub corner_preset_xiaomi: &'static str,
    /// 圆角预设：iOS 连续圆角（n=4.5）。
    pub corner_preset_ios: &'static str,
    /// 圆角预设：自定义。
    pub corner_preset_custom: &'static str,
    /// 圆角尺度行标题。
    pub corner_radius_scale_label: &'static str,
    /// 圆角尺度行说明。
    pub corner_radius_scale_description: &'static str,
    /// 圆角尺度：无。
    pub corner_scale_none: &'static str,
    /// 圆角尺度：紧凑。
    pub corner_scale_compact: &'static str,
    /// 圆角尺度：标准。
    pub corner_scale_standard: &'static str,
    /// 圆角尺度：宽松。
    pub corner_scale_generous: &'static str,
    /// 连续曲率滑块标题。
    pub corner_curvature_label: &'static str,
    /// 超椭圆与 OS 窗口 DWM 离散档位说明文案。
    pub corner_curvature_note: &'static str,
    /// 圆角实时预览区标题。
    pub corner_preview_title: &'static str,
    /// 圆角实时预览直角状态读数。
    pub corner_preview_sharp_readout: &'static str,
    /// 圆角实时预览叠加 CSS n=2 参考轮廓线图例。
    pub corner_preview_reference_legend: &'static str,
    /// 圆角实时预览与 CSS n=2 标准圆弧重合时的图例。
    pub corner_preview_reference_exact: &'static str,
    /// 圆角实时预览直角模式下正圆胶囊控件豁免提示。
    pub corner_preview_pill_exempt_note: &'static str,
    /// 圆角实时预览无障碍描述名称。
    pub corner_preview_a11y_label: &'static str,

    // ── 背景模块选项标签 ──
    /// 背景模式标题。
    pub background_mode_label: &'static str,
    /// 背景模式：跟随桌面。
    pub background_follow_desktop: &'static str,
    /// 背景模式：跟随桌面说明副标题。
    pub background_follow_desktop_description: &'static str,
    /// 未选择图片时的占位提示。
    pub background_no_picture_selected: &'static str,
    /// 未选择幻灯片相册目录时的占位提示。
    pub background_no_album_folder_selected: &'static str,
    /// 未选择动态背景视频时的占位提示。
    pub background_no_video_selected: &'static str,
    /// 通用「应用」按钮标签。
    pub action_apply: &'static str,
    /// 背景模式：图片。
    pub background_picture: &'static str,
    /// 背景模式：纯色。
    pub background_solid_color: &'static str,
    /// 背景模式：幻灯片放映。
    pub background_slideshow: &'static str,
    /// 背景模式：动态视频。
    pub background_video: &'static str,
    /// 浏览背景图片按钮标签。
    pub background_browse_picture: &'static str,
    /// 浏览幻灯片目录按钮标签。
    pub background_browse_folder: &'static str,
    /// 浏览背景视频按钮标签。
    pub background_browse_video: &'static str,
    /// 背景契合方式标题。
    pub background_fit_label: &'static str,
    /// 契合方式：填充。
    pub background_fit_fill: &'static str,
    /// 契合方式：适应。
    pub background_fit_fit: &'static str,
    /// 契合方式：拉伸。
    pub background_fit_stretch: &'static str,
    /// 契合方式：平铺。
    pub background_fit_tile: &'static str,
    /// 契合方式：居中。
    pub background_fit_center: &'static str,
    /// 契合方式：跨区。
    pub background_fit_span: &'static str,
    /// 背景模糊强度标题。
    pub background_blur_label: &'static str,
    /// 背景不透明度标题。
    pub background_opacity_label: &'static str,
    /// 可读性薄纱强度标题。
    pub background_scrim_label: &'static str,
    /// 幻灯片切换间隔标题。
    pub background_slideshow_interval_label: &'static str,
    /// 幻灯片无序播放开关标题。
    pub background_slideshow_shuffle_label: &'static str,

    // ── 显示与字体选项标签 ──
    /// UI 缩放标题。
    pub ui_scale_label: &'static str,
    /// 界面字体标题。
    pub ui_font_label: &'static str,
    /// 等宽字体标题。
    pub mono_font_label: &'static str,
    /// 文字缩放标题。
    pub font_scale_label: &'static str,

    // ── 语言模块选项标签 ──
    /// 显示语言标题。
    pub display_language_label: &'static str,

    // ── 动效模块选项标签 ──
    /// 动画速度标题。
    pub animation_speed_label: &'static str,
    /// 减弱动态效果标题。
    pub reduced_motion_label: &'static str,
    /// 减弱动态效果：跟随系统。
    pub reduced_motion_system: &'static str,
    /// 减弱动态效果：始终开启。
    pub reduced_motion_on: &'static str,
    /// 减弱动态效果：始终关闭。
    pub reduced_motion_off: &'static str,
    /// 平滑滚动开关标题。
    pub smooth_scrolling_label: &'static str,

    // ── 网络模块选项标签 ──
    /// 未保存修改提示条文案。
    pub network_unsaved_banner: &'static str,
    /// 保存并生效按钮。
    pub network_btn_save: &'static str,
    /// 放弃修改按钮。
    pub network_btn_discard: &'static str,
    /// 网络档案来源标题。
    pub network_profile_label: &'static str,
    /// 共享网络档案选项。
    pub network_profile_shared: &'static str,
    /// 本应用独立覆盖选项。
    pub network_profile_override: &'static str,
    /// 导入配置按钮。
    pub network_btn_import: &'static str,
    /// 导出配置按钮。
    pub network_btn_export: &'static str,
    /// 代理配置区块标题。
    pub network_proxy_section: &'static str,
    /// 代理模式行标题。
    pub network_proxy_mode_label: &'static str,
    /// 代理模式：自动探测系统代理。
    pub network_proxy_auto: &'static str,
    /// 代理模式：手动配置。
    pub network_proxy_manual: &'static str,
    /// 代理模式：直连。
    pub network_proxy_direct: &'static str,
    /// 已探测系统代理标题。
    pub network_proxy_detected_label: &'static str,
    /// 未检测到系统代理提示。
    pub network_proxy_none_detected: &'static str,
    /// 重新探测系统代理按钮。
    pub network_proxy_redetect: &'static str,
    /// 代理协议标题。
    pub network_proxy_protocol_label: &'static str,
    /// 代理主机标题。
    pub network_proxy_host_label: &'static str,
    /// 代理端口标题。
    pub network_proxy_port_label: &'static str,
    /// 代理绕过列表标题。
    pub network_proxy_bypass_label: &'static str,
    /// 请求超时标题。
    pub network_proxy_timeout_label: &'static str,
    /// 连通性自检按钮。
    pub network_btn_test_connectivity: &'static str,
    /// URL 镜像重写规则区块标题。
    pub network_mirrors_section: &'static str,
    /// 镜像路由策略行标题。
    pub network_mirror_routing_label: &'static str,
    /// 镜像路由策略行说明。
    pub network_mirror_routing_desc: &'static str,
    /// 镜像路由策略：自动（区域与测速）。
    pub network_mirror_routing_auto: &'static str,
    /// 镜像路由策略：仅直连原站。
    pub network_mirror_routing_direct: &'static str,
    /// 镜像路由策略：镜像优先。
    pub network_mirror_routing_mirror_first: &'static str,
    /// 空镜像规则提示。
    pub network_mirrors_empty: &'static str,
    /// 添加常见源骨架按钮。
    pub network_mirrors_add_skeleton: &'static str,
    /// 手动测速按钮。
    pub network_mirrors_probe_all: &'static str,
    /// 按延迟排序按钮。
    pub network_mirrors_sort_latency: &'static str,
    /// 镜像模式：前缀包裹。
    pub network_mirror_mode_prefix: &'static str,
    /// 镜像模式：域名替换。
    pub network_mirror_mode_host: &'static str,
    /// 镜像绕过代理开关。
    pub network_mirror_bypass_proxy: &'static str,
    /// 镜像失败回退原站开关。
    pub network_mirror_fallback: &'static str,
    /// 单条规则测速按钮。
    pub network_mirror_probe_one: &'static str,
    /// 目标镜像地址留空提示。
    pub network_mirror_target_empty: &'static str,
    /// 上移优先级按钮。
    pub network_mirror_move_up: &'static str,
    /// 下移优先级按钮。
    pub network_mirror_move_down: &'static str,
    /// 删除规则按钮。
    pub network_mirror_remove: &'static str,
    /// 恢复内置镜像预设按钮。
    pub network_mirrors_restore_builtin: &'static str,
    /// 内置镜像规则徽标文案。
    pub network_mirror_builtin_badge: &'static str,
    /// 自定义镜像规则徽标文案。
    pub network_mirror_custom_badge: &'static str,
    /// 镜像头卡精简状态徽标：不可达。
    pub network_mirror_status_unreachable: &'static str,
    /// 镜像头卡精简状态徽标：测速中。
    pub network_mirror_status_probing: &'static str,
    /// 镜像展开子行：规则概览标题。
    pub network_mirror_overview_label: &'static str,
    /// 镜像展开子行：未限定域名时的兜底描述。
    pub network_mirror_hosts_any: &'static str,
    /// 镜像展开子行：探测失败原因前缀。
    pub network_mirror_probe_detail_failed: &'static str,
    /// 镜像展开子行：重写模式标题。
    pub network_mirror_mode_label: &'static str,
    /// 镜像展开子行：排序与操作标题。
    pub network_mirror_actions_label: &'static str,

    // ── 更新模块选项标签 ──
    /// 更新状态：初始空闲。
    pub updates_status_idle: &'static str,
    /// 更新状态：正在检查。
    pub updates_status_checking: &'static str,
    /// 更新状态：已是最新。
    pub updates_status_up_to_date: &'static str,
    /// 更新状态：发现可用更新。
    pub updates_status_available: &'static str,
    /// 更新状态：正在下载。
    pub updates_status_downloading: &'static str,
    /// 更新状态：正在校验。
    pub updates_status_verifying: &'static str,
    /// 更新状态：正在暂存。
    pub updates_status_staging: &'static str,
    /// 更新状态：已就绪等待重启。
    pub updates_status_ready_restart: &'static str,
    /// 更新状态：失败。
    pub updates_status_failed: &'static str,
    /// 更新状态：已取消。
    pub updates_status_cancelled: &'static str,
    /// 更新状态：外部包管理器托管。
    pub updates_status_managed: &'static str,
    /// 主按钮：检查更新。
    pub updates_btn_check: &'static str,
    /// 主按钮：下载并安装。
    pub updates_btn_download: &'static str,
    /// 次按钮：取消。
    pub updates_btn_cancel: &'static str,
    /// 主按钮：立即重启并更新。
    pub updates_btn_restart_now: &'static str,
    /// 主按钮：重试。
    pub updates_btn_retry: &'static str,
    /// 跳转网络设置按钮。
    pub updates_btn_open_network: &'static str,
    /// 当前版本标签。
    pub updates_current_version_label: &'static str,
    /// 上次检查标签。
    pub updates_last_checked_label: &'static str,
    /// 从未检查文案。
    pub updates_never_checked: &'static str,
    /// 增量差分更新标题。
    pub updates_delta_title: &'static str,
    /// 完整安装包更新标题。
    pub updates_delta_full_title: &'static str,
    /// 变更日志折叠卡标题。
    pub updates_release_notes_title: &'static str,
    /// 变更日志折叠卡副标题。
    pub updates_release_notes_subtitle: &'static str,
    /// 变更日志净化为空时的回退文案。
    pub updates_release_notes_empty: &'static str,
    /// Windows 受保护目录 UAC 提权提示。
    pub updates_uac_hint: &'static str,
    /// 只读/外部受管目录阻断提示。
    pub updates_readonly_hint: &'static str,
    /// Win11 更新页「更多选项」分节标题。
    pub updates_more_options_section: &'static str,
    /// 发布通道行标题。
    pub updates_channel_label: &'static str,
    /// 发布通道：稳定版。
    pub updates_channel_stable: &'static str,
    /// 发布通道：测试版。
    pub updates_channel_beta: &'static str,
    /// 发布通道：每日构建。
    pub updates_channel_nightly: &'static str,
    /// 自动检查更新开关标题。
    pub updates_auto_check_label: &'static str,
    /// 退出时自动应用更新开关标题。
    pub updates_apply_on_exit_label: &'static str,
    /// 更新状态：下载已暂停。
    pub updates_status_paused: &'static str,
    /// 更新状态：下载暂停说明。
    pub updates_status_paused_hint: &'static str,
    /// 主按钮：暂停下载。
    pub updates_btn_pause: &'static str,
    /// 主按钮：继续下载。
    pub updates_btn_resume: &'static str,
    /// 主按钮：继续/重试下载（可续传失败态）。
    pub updates_btn_retry_download: &'static str,
    /// 按钮：重试检查。
    pub updates_btn_retry_check: &'static str,
    /// 独立下载进度卡标题（下载中）。
    pub updates_progress_title: &'static str,
    /// 独立下载进度卡标题（已暂停）。
    pub updates_progress_paused_title: &'static str,
    /// 进度卡指标：实时速率。
    pub updates_metric_speed: &'static str,
    /// 进度卡指标：预计剩余时间。
    pub updates_metric_eta: &'static str,
    /// 进度卡/诊断指标：当前生效镜像。
    pub updates_metric_mirror: &'static str,
    /// 直连原站徽标文案。
    pub updates_mirror_direct: &'static str,
    /// 失败态诊断：已重试次数标签。
    pub updates_failed_retry_count: &'static str,
    /// 失败态诊断：可从断点续传提示。
    pub updates_failed_can_resume_hint: &'static str,
    /// 手动下载引导折叠卡标题。
    pub updates_manual_download_title: &'static str,
    /// 手动下载引导折叠卡副标题。
    pub updates_manual_download_subtitle: &'static str,
    /// 暂无手动下载链接时的提示文案。
    pub updates_manual_download_empty: &'static str,
    /// 手动下载行标签：镜像直链。
    pub updates_link_mirror_label: &'static str,
    /// 手动下载行标签：原始直链。
    pub updates_link_direct_label: &'static str,
    /// 手动下载行标签：发布页链接。
    pub updates_link_release_page_label: &'static str,
    /// 手动下载行按钮：复制链接。
    pub updates_btn_copy_link: &'static str,
    /// 手动下载行按钮：浏览器打开。
    pub updates_btn_open_link: &'static str,
    /// 从本地安装包更新卡片标题。
    pub updates_local_package_title: &'static str,
    /// 从本地安装包更新卡片副标题。
    pub updates_local_package_subtitle: &'static str,
    /// 本地安装包路径选择器占位文本。
    pub updates_local_package_path_placeholder: &'static str,
    /// 本地安装包浏览按钮提示文案。
    pub updates_local_package_browse_tooltip: &'static str,
    /// 本地安装包可选 SHA-256 输入框占位文本。
    pub updates_local_package_sha256_placeholder: &'static str,
    /// 本地安装包主按钮：校验并安装。
    pub updates_btn_verify_install: &'static str,
    /// 本地手动导入未校验远端哈希提示标题。
    pub updates_local_unverified_title: &'static str,
    /// 本地手动导入未校验远端哈希提示正文。
    pub updates_local_unverified_desc: &'static str,

    // ── 提示与行为模块选项标签 ──
    /// 分节 1：已记忆弹窗决策标题。
    pub prompts_section_remembered_title: &'static str,
    /// 分节 1：已记忆弹窗决策说明副标题。
    pub prompts_section_remembered_subtitle: &'static str,
    /// 分节 1：无已记忆弹窗决策时的空态文案。
    pub prompts_empty_state: &'static str,
    /// 分节 1：通用下拉菜单切回“每次询问（移除记忆）”选项。
    pub prompts_action_ask_every_time: &'static str,
    /// 分节 1：未注册残留旧键单条清除按钮标签。
    pub prompts_btn_clear_one: &'static str,
    /// 分节 1：清空全部通用决策按钮标签。
    pub prompts_btn_clear_all: &'static str,
    /// 分节 1：仅本次会话作用域提示徽标。
    pub prompts_badge_session_only: &'static str,
    /// 分节 1：未注册残留旧键只读提示标签。
    pub prompts_badge_unregistered: &'static str,
    /// 分节 2：窗口与调试行为分节标题。
    pub prompts_section_behavior_title: &'static str,
    /// 分节 2：关闭主窗口行为行标题。
    pub prompts_window_close_label: &'static str,
    /// 分节 2：关闭主窗口行为行说明副标题。
    pub prompts_window_close_description: &'static str,
    /// 分节 2：关闭主窗口行为——每次询问。
    pub prompts_window_close_ask: &'static str,
    /// 分节 2：关闭主窗口行为——最小化到托盘。
    pub prompts_window_close_minimize_to_tray: &'static str,
    /// 分节 2：关闭主窗口行为——退出应用。
    pub prompts_window_close_exit: &'static str,
    /// 分节 2：UI 调试工具（DevTools）行标题。
    pub prompts_devtools_label: &'static str,
    /// 分节 2：UI 调试工具（DevTools）行说明副标题。
    pub prompts_devtools_description: &'static str,
    /// 分节 2：UI 调试工具策略——完整启用。
    pub prompts_devtools_enabled: &'static str,
    /// 分节 2：UI 调试工具策略——仅热键启用。
    pub prompts_devtools_hotkey_only: &'static str,
    /// 分节 2：UI 调试工具策略——禁用。
    pub prompts_devtools_disabled: &'static str,
    /// 分节 2：UI 调试工具快捷打开按钮标签。
    pub prompts_devtools_btn_open: &'static str,
}

impl SettingsStrings {
    /// 英文（`en-US`）静态文案表。
    pub const EN: Self = Self {
        settings_title: "Settings",
        search_placeholder: "Find a setting",
        search_no_results: "No matching settings found",
        reset_module: "Reset section",
        reset_all: "Reset all defaults",
        back: "Back",
        system_default: "System default",
        toggle_on: "On",
        toggle_off: "Off",

        appearance_title: "Appearance",
        appearance_description: "Theme mode, surface material, and accent colors",
        background_title: "Background",
        background_description: "Desktop backdrop material, wallpaper image, solid color, slideshow, video, blur, and scrim",
        display_title: "Display & Fonts",
        display_description: "Interface zoom scale, UI typeface, monospace font, and text scale",
        language_title: "Language",
        language_description: "Display language and regional formatting preferences",
        motion_title: "Motion",
        motion_description: "Animation speed, reduced motion accessibility, and smooth scrolling",
        network_title: "Network",
        network_description: "Shared network profile, proxy configuration, and URL mirror acceleration rules",
        updates_title: "Updates",
        updates_description: "Check for updates, incremental delta downloads, release notes, and restart handoff",
        prompts_behavior_title: "Prompts & Behavior",
        prompts_behavior_description: "Remembered confirmation prompts, window close behavior, and UI DevTools policy",

        theme_label: "App theme",
        theme_description: "Choose which mode appears in this app",
        theme_system: "Use system setting",
        theme_light: "Light",
        theme_dark: "Dark",
        theme_high_contrast: "High contrast",
        surface_style_label: "Surface material",
        surface_style_description: "Choose how cards, panels, and overlays are rendered",
        surface_style_acrylic: "Acrylic (Frosted)",
        surface_style_solid: "Solid",
        surface_style_translucent: "Translucent",
        surface_style_flat: "Flat",
        accent_label: "Accent color",
        accent_system: "Follow system",
        accent_manual: "Manual",
        accent_brand: "Brand presets",
        accent_custom: "Custom color",
        accent_recent: "Recent colors",
        accent_title_bar_label: "Show accent color on title bar and borders",
        backdrop_label: "Backdrop material",
        backdrop_description: "Choose the window backdrop material",
        backdrop_mica: "Mica",
        backdrop_tabbed: "Mica Alt (Tabbed)",
        backdrop_acrylic: "Acrylic",
        backdrop_none: "None (Solid)",
        backdrop_strength_label: "Backdrop strength",
        backdrop_strength_description: "Adjust the blend intensity of Mica, Tabbed, or Acrylic backdrop",
        corner_label: "Corner system",
        corner_description: "Choose global corner curve preset, radius scale, or superellipse curvature",
        corner_preset_sharp: "None (Sharp)",
        corner_preset_css_round: "Standard (CSS n=2)",
        corner_preset_xiaomi: "Xiaomi Superellipse (n=3)",
        corner_preset_ios: "iOS Continuous (n=4.5)",
        corner_preset_custom: "Custom",
        corner_radius_scale_label: "Corner radius scale",
        corner_radius_scale_description: "Scale corner radius across cards, controls, and overlays",
        corner_scale_none: "None",
        corner_scale_compact: "Compact",
        corner_scale_standard: "Standard",
        corner_scale_generous: "Generous",
        corner_curvature_label: "Superellipse curvature (n)",
        corner_curvature_note: "Rendered via superellipse |x|^n + |y|^n = 1. Native OS window frame corners remain bounded by discrete DWM tiers (sharp / small / round).",
        corner_preview_title: "Live corner preview",
        corner_preview_sharp_readout: "Sharp · 0px",
        corner_preview_reference_legend: "Outer muted contour shows standard CSS n = 2.0 arc",
        corner_preview_reference_exact: "Matches standard CSS n = 2.0 arc",
        corner_preview_pill_exempt_note: "Pill controls remain circular",
        corner_preview_a11y_label: "Live superellipse corner preview",

        background_mode_label: "Personalize your background",
        background_follow_desktop: "Follow desktop",
        background_follow_desktop_description: "Syncs with desktop wallpaper and Mica / Acrylic backdrop materials",
        background_no_picture_selected: "No picture selected",
        background_no_album_folder_selected: "No album folder selected",
        background_no_video_selected: "No video selected",
        action_apply: "Apply",
        background_picture: "Picture",
        background_solid_color: "Solid color",
        background_slideshow: "Slideshow",
        background_video: "Video",
        background_browse_picture: "Browse photos",
        background_browse_folder: "Browse folder",
        background_browse_video: "Browse video",
        background_fit_label: "Choose a fit",
        background_fit_fill: "Fill",
        background_fit_fit: "Fit",
        background_fit_stretch: "Stretch",
        background_fit_tile: "Tile",
        background_fit_center: "Center",
        background_fit_span: "Span",
        background_blur_label: "Background blur",
        background_opacity_label: "Background opacity",
        background_scrim_label: "Readability scrim",
        background_slideshow_interval_label: "Change picture every",
        background_slideshow_shuffle_label: "Shuffle picture order",

        ui_scale_label: "UI scale",
        ui_font_label: "Interface font",
        mono_font_label: "Monospace font",
        font_scale_label: "Text scale",

        display_language_label: "Display language",

        animation_speed_label: "Animation speed",
        reduced_motion_label: "Reduced motion",
        reduced_motion_system: "Follow system",
        reduced_motion_on: "Always on",
        reduced_motion_off: "Always off",
        smooth_scrolling_label: "Smooth scrolling",

        network_unsaved_banner: "You have unsaved network changes",
        network_btn_save: "Save & apply",
        network_btn_discard: "Discard",
        network_profile_label: "Configuration source",
        network_profile_shared: "Shared profile",
        network_profile_override: "App override",
        network_btn_import: "Import",
        network_btn_export: "Export",
        network_proxy_section: "Proxy configuration",
        network_proxy_mode_label: "Proxy mode",
        network_proxy_auto: "Automatic (System)",
        network_proxy_manual: "Manual",
        network_proxy_direct: "Direct (No proxy)",
        network_proxy_detected_label: "Detected system proxy",
        network_proxy_none_detected: "Direct / None detected",
        network_proxy_redetect: "Re-detect",
        network_proxy_protocol_label: "Protocol",
        network_proxy_host_label: "Proxy host",
        network_proxy_port_label: "Port",
        network_proxy_bypass_label: "Bypass list",
        network_proxy_timeout_label: "Request timeout",
        network_btn_test_connectivity: "Test connectivity",
        network_mirrors_section: "URL mirror rewrite rules",
        network_mirror_routing_label: "Mirror routing policy",
        network_mirror_routing_desc: "Auto-select by region and latency, stay direct, or prefer mirrors",
        network_mirror_routing_auto: "Auto (Region & Speed)",
        network_mirror_routing_direct: "Direct only (Origin)",
        network_mirror_routing_mirror_first: "Mirror first",
        network_mirrors_empty: "No mirror rules configured. Add a common source skeleton or import rules.",
        network_mirrors_add_skeleton: "Add common source skeleton",
        network_mirrors_probe_all: "Probe latency",
        network_mirrors_sort_latency: "Sort by latency",
        network_mirror_mode_prefix: "Prefix wrap",
        network_mirror_mode_host: "Host replace",
        network_mirror_bypass_proxy: "Bypass proxy",
        network_mirror_fallback: "Fallback to origin",
        network_mirror_probe_one: "Probe",
        network_mirror_target_empty: "Target URL not set",
        network_mirror_move_up: "Up",
        network_mirror_move_down: "Down",
        network_mirror_remove: "Remove",
        network_mirrors_restore_builtin: "Restore built-in presets",
        network_mirror_builtin_badge: "Built-in",
        network_mirror_custom_badge: "Custom",
        network_mirror_status_unreachable: "Unreachable",
        network_mirror_status_probing: "Probing...",
        network_mirror_overview_label: "Rule overview",
        network_mirror_hosts_any: "All matching hosts",
        network_mirror_probe_detail_failed: "Probe failed",
        network_mirror_mode_label: "Rewrite mode",
        network_mirror_actions_label: "Order and actions",

        updates_status_idle: "Ready to check for updates",
        updates_status_checking: "Checking for updates...",
        updates_status_up_to_date: "You're up to date",
        updates_status_available: "Update available",
        updates_status_downloading: "Downloading update...",
        updates_status_verifying: "Verifying integrity & signature...",
        updates_status_staging: "Preparing update package...",
        updates_status_ready_restart: "Ready to restart and update",
        updates_status_failed: "Update failed",
        updates_status_cancelled: "Update cancelled",
        updates_status_managed: "Managed externally",
        updates_btn_check: "Check for updates",
        updates_btn_download: "Download & install",
        updates_btn_cancel: "Cancel",
        updates_btn_restart_now: "Restart now",
        updates_btn_retry: "Try again",
        updates_btn_open_network: "Go to Network settings",
        updates_current_version_label: "Current version",
        updates_last_checked_label: "Last checked",
        updates_never_checked: "Never",
        updates_delta_title: "Incremental delta update",
        updates_delta_full_title: "Full package update",
        updates_release_notes_title: "What's new",
        updates_release_notes_subtitle: "View sanitized release notes",
        updates_release_notes_empty: "Includes stability improvements and bug fixes.",
        updates_uac_hint: "Administrator permission (UAC) will be requested when restarting.",
        updates_readonly_hint: "Installed in a read-only or externally managed directory. In-app updates are disabled.",
        updates_more_options_section: "More options",
        updates_channel_label: "Release channel",
        updates_channel_stable: "Stable",
        updates_channel_beta: "Beta",
        updates_channel_nightly: "Nightly",
        updates_auto_check_label: "Automatically check for updates",
        updates_apply_on_exit_label: "Apply staged update when closing app",
        updates_status_paused: "Download paused",
        updates_status_paused_hint: "Partial download is saved on disk and ready to resume",
        updates_btn_pause: "Pause",
        updates_btn_resume: "Resume download",
        updates_btn_retry_download: "Resume / Retry download",
        updates_btn_retry_check: "Retry check",
        updates_progress_title: "Downloading update",
        updates_progress_paused_title: "Update download paused",
        updates_metric_speed: "Speed",
        updates_metric_eta: "Remaining",
        updates_metric_mirror: "Mirror",
        updates_mirror_direct: "Direct",
        updates_failed_retry_count: "Retries",
        updates_failed_can_resume_hint: "Partial download preserved for resume",
        updates_manual_download_title: "Manual download",
        updates_manual_download_subtitle: "Copy or open direct download links and release page in your browser",
        updates_manual_download_empty: "Check for updates first to populate download links.",
        updates_link_mirror_label: "Mirror direct link",
        updates_link_direct_label: "Original direct link",
        updates_link_release_page_label: "Release page",
        updates_btn_copy_link: "Copy link",
        updates_btn_open_link: "Open in browser",
        updates_local_package_title: "Update from local package",
        updates_local_package_subtitle: "Import a .zip or .tar.gz / .tgz archive to verify and stage offline",
        updates_local_package_path_placeholder: "Select or paste path to .zip / .tar.gz / .tgz package...",
        updates_local_package_browse_tooltip: "Browse local package...",
        updates_local_package_sha256_placeholder: "Optional SHA-256 checksum",
        updates_btn_verify_install: "Verify & install",
        updates_local_unverified_title: "Local manual import (remote hash not verified)",
        updates_local_unverified_desc: "Archive structure passed safety checks, but no remote or manual SHA-256 reference was provided.",

        prompts_section_remembered_title: "Remembered prompt decisions",
        prompts_section_remembered_subtitle: "Review, change, or remove remembered \"Don't ask again\" dialog choices",
        prompts_empty_state: "No remembered prompt decisions",
        prompts_action_ask_every_time: "Ask every time (remove)",
        prompts_btn_clear_one: "Clear",
        prompts_btn_clear_all: "Clear all decisions",
        prompts_badge_session_only: "This session only",
        prompts_badge_unregistered: "Unregistered legacy key",
        prompts_section_behavior_title: "Window & debug behavior",
        prompts_window_close_label: "Window close behavior",
        prompts_window_close_description: "Choose what happens when closing the main window",
        prompts_window_close_ask: "Ask every time",
        prompts_window_close_minimize_to_tray: "Minimize to tray",
        prompts_window_close_exit: "Exit application",
        prompts_devtools_label: "UI DevTools",
        prompts_devtools_description: "Control F12 hotkey and context-menu inspection tools",
        prompts_devtools_enabled: "Enabled",
        prompts_devtools_hotkey_only: "Hotkey only (F12)",
        prompts_devtools_disabled: "Disabled",
        prompts_devtools_btn_open: "Open (F12)",
    };

    /// 简体中文（`zh-CN`）静态文案表。
    pub const ZH: Self = Self {
        settings_title: "设置",
        search_placeholder: "查找设置",
        search_no_results: "未找到匹配的设置项",
        reset_module: "重置本页",
        reset_all: "恢复全部默认设置",
        back: "返回",
        system_default: "跟随系统默认",
        toggle_on: "开",
        toggle_off: "关",

        appearance_title: "外观",
        appearance_description: "主题模式、表面材质与强调色",
        background_title: "背景",
        background_description: "桌面后景材质、背景图片、纯色、幻灯片、动态视频、背景模糊与可读性薄纱",
        display_title: "显示与字体",
        display_description: "界面缩放比例、界面字体、等宽字体与文字大小缩放",
        language_title: "语言",
        language_description: "界面显示语言与区域格式偏好",
        motion_title: "动效",
        motion_description: "动画速度倍率、减弱动态效果与平滑滚动",
        network_title: "网络",
        network_description: "共享网络档案、代理配置与 URL 镜像加速规则",
        updates_title: "更新",
        updates_description: "检查更新、增量差分下载、更新日志与重启交接",
        prompts_behavior_title: "提示与行为",
        prompts_behavior_description: "管理已记忆的弹窗决策、关闭主窗口行为与 UI 调试工具策略",

        theme_label: "应用主题",
        theme_description: "选择应用显示的浅色、深色或系统主题模式",
        theme_system: "跟随系统设置",
        theme_light: "浅色",
        theme_dark: "深色",
        theme_high_contrast: "高对比度",
        surface_style_label: "表面材质",
        surface_style_description: "选择卡片、侧栏面板与浮层的内部表面材质风格",
        surface_style_acrylic: "毛玻璃 (Acrylic)",
        surface_style_solid: "不透明纯色 (Solid)",
        surface_style_translucent: "半透明薄纱 (Translucent)",
        surface_style_flat: "极简扁平 (Flat)",
        accent_label: "强调色",
        accent_system: "跟随系统",
        accent_manual: "手动",
        accent_brand: "品牌预设",
        accent_custom: "自定义颜色",
        accent_recent: "最近使用的颜色",
        accent_title_bar_label: "在标题栏和窗口边框上显示强调色",
        backdrop_label: "后景材质",
        backdrop_description: "选择窗口底层云母、亚克力或纯色后景材质",
        backdrop_mica: "云母 (Mica)",
        backdrop_tabbed: "云母替代 (Tabbed)",
        backdrop_acrylic: "亚克力 (Acrylic)",
        backdrop_none: "无（纯色）",
        backdrop_strength_label: "后景效果强度",
        backdrop_strength_description: "调节云母、Tabbed 或亚克力后景材质的透出强弱",
        corner_label: "圆角系统",
        corner_description: "调整全局圆角曲率预设、圆角尺度或超椭圆连续曲率",
        corner_preset_sharp: "无圆角（直角）",
        corner_preset_css_round: "标准圆角 (CSS n=2)",
        corner_preset_xiaomi: "小米超椭圆 (n=3)",
        corner_preset_ios: "iOS 连续圆角 (n=4.5)",
        corner_preset_custom: "自定义",
        corner_radius_scale_label: "圆角尺度",
        corner_radius_scale_description: "缩放卡片、控件与浮层的全局圆角半径",
        corner_scale_none: "无",
        corner_scale_compact: "紧凑",
        corner_scale_standard: "标准",
        corner_scale_generous: "宽松",
        corner_curvature_label: "连续曲率 (n)",
        corner_curvature_note: "基于超椭圆方程 |x|^n + |y|^n = 1 渲染。OS 原生窗口边框受 DWM 离散档位（直角 / 小圆角 / 标准圆角）限制。",
        corner_preview_title: "圆角实时预览",
        corner_preview_sharp_readout: "直角 · 0px",
        corner_preview_reference_legend: "叠加细线为标准 CSS n = 2.0 圆弧参考轮廓",
        corner_preview_reference_exact: "当前与标准 CSS n = 2.0 圆弧重合",
        corner_preview_pill_exempt_note: "胶囊控件保持正圆不受影响",
        corner_preview_a11y_label: "超椭圆圆角实时预览",

        background_mode_label: "个性化设置背景",
        background_follow_desktop: "跟随桌面",
        background_follow_desktop_description: "与桌面壁纸及云母 / 亚克力后景材质同步",
        background_no_picture_selected: "尚未选择图片",
        background_no_album_folder_selected: "尚未选择相册文件夹",
        background_no_video_selected: "尚未选择视频",
        action_apply: "应用",
        background_picture: "图片",
        background_solid_color: "纯色",
        background_slideshow: "幻灯片放映",
        background_video: "视频",
        background_browse_picture: "浏览照片",
        background_browse_folder: "浏览文件夹",
        background_browse_video: "浏览视频",
        background_fit_label: "选择契合方式",
        background_fit_fill: "填充",
        background_fit_fit: "适应",
        background_fit_stretch: "拉伸",
        background_fit_tile: "平铺",
        background_fit_center: "居中",
        background_fit_span: "跨区",
        background_blur_label: "背景模糊强度",
        background_opacity_label: "背景不透明度",
        background_scrim_label: "可读性薄纱强度",
        background_slideshow_interval_label: "图片切换频率",
        background_slideshow_shuffle_label: "无序播放图片",

        ui_scale_label: "界面缩放",
        ui_font_label: "界面字体",
        mono_font_label: "等宽字体",
        font_scale_label: "文字缩放",

        display_language_label: "显示语言",

        animation_speed_label: "动画速度",
        reduced_motion_label: "减弱动态效果",
        reduced_motion_system: "跟随系统",
        reduced_motion_on: "始终开启",
        reduced_motion_off: "始终关闭",
        smooth_scrolling_label: "平滑滚动",

        network_unsaved_banner: "当前网络配置有未保存的更改",
        network_btn_save: "保存并生效",
        network_btn_discard: "放弃修改",
        network_profile_label: "配置来源",
        network_profile_shared: "共享网络档案",
        network_profile_override: "本应用独立覆盖",
        network_btn_import: "导入配置",
        network_btn_export: "导出配置",
        network_proxy_section: "代理配置",
        network_proxy_mode_label: "代理模式",
        network_proxy_auto: "自动（系统代理）",
        network_proxy_manual: "手动配置",
        network_proxy_direct: "直连（不使用代理）",
        network_proxy_detected_label: "已探测系统代理",
        network_proxy_none_detected: "直连 / 未检测到系统代理",
        network_proxy_redetect: "重新探测",
        network_proxy_protocol_label: "代理协议",
        network_proxy_host_label: "代理主机",
        network_proxy_port_label: "端口",
        network_proxy_bypass_label: "绕过地址列表",
        network_proxy_timeout_label: "请求超时",
        network_btn_test_connectivity: "连通性自检",
        network_mirrors_section: "URL 镜像重写规则",
        network_mirror_routing_label: "镜像路由策略",
        network_mirror_routing_desc: "控制下载时按区域与测速自动优选、仅直连原站或始终优先镜像",
        network_mirror_routing_auto: "自动（区域与测速）",
        network_mirror_routing_direct: "仅直连原站",
        network_mirror_routing_mirror_first: "镜像优先",
        network_mirrors_empty: "尚未配置镜像规则，可添加常见源骨架或导入规则。",
        network_mirrors_add_skeleton: "添加常见源骨架",
        network_mirrors_probe_all: "手动测速",
        network_mirrors_sort_latency: "按延迟排序",
        network_mirror_mode_prefix: "前缀包裹",
        network_mirror_mode_host: "域名替换",
        network_mirror_bypass_proxy: "镜像绕过代理",
        network_mirror_fallback: "失败回退原站",
        network_mirror_probe_one: "测速",
        network_mirror_target_empty: "未填写目标镜像地址",
        network_mirror_move_up: "上移",
        network_mirror_move_down: "下移",
        network_mirror_remove: "删除",
        network_mirrors_restore_builtin: "恢复内置镜像预设",
        network_mirror_builtin_badge: "内置",
        network_mirror_custom_badge: "自定义",
        network_mirror_status_unreachable: "不可达",
        network_mirror_status_probing: "测速中",
        network_mirror_overview_label: "规则概览",
        network_mirror_hosts_any: "全部匹配域名",
        network_mirror_probe_detail_failed: "测速失败",
        network_mirror_mode_label: "重写模式",
        network_mirror_actions_label: "排序与操作",

        updates_status_idle: "准备检查更新",
        updates_status_checking: "正在检查更新...",
        updates_status_up_to_date: "已是最新版本",
        updates_status_available: "发现可用更新",
        updates_status_downloading: "正在下载更新...",
        updates_status_verifying: "正在校验完整性与签名...",
        updates_status_staging: "正在准备更新暂存包...",
        updates_status_ready_restart: "已就绪，重启以完成更新",
        updates_status_failed: "更新检查或下载失败",
        updates_status_cancelled: "已取消更新",
        updates_status_managed: "由外部包管理器托管",
        updates_btn_check: "检查更新",
        updates_btn_download: "下载并安装",
        updates_btn_cancel: "取消",
        updates_btn_restart_now: "立即重启并更新",
        updates_btn_retry: "重试",
        updates_btn_open_network: "前往网络设置",
        updates_current_version_label: "当前版本",
        updates_last_checked_label: "上次检查",
        updates_never_checked: "从未",
        updates_delta_title: "增量差分更新",
        updates_delta_full_title: "完整安装包更新",
        updates_release_notes_title: "更新内容",
        updates_release_notes_subtitle: "查看本次更新的变更摘要",
        updates_release_notes_empty: "包含稳定性改进与问题修复。",
        updates_uac_hint: "重启应用更新时将请求管理员权限（UAC）。",
        updates_readonly_hint: "当前安装在只读或外部受管目录中，已禁用应用内原地更新。",
        updates_more_options_section: "更多选项",
        updates_channel_label: "发布通道",
        updates_channel_stable: "稳定版 (Stable)",
        updates_channel_beta: "测试版 (Beta)",
        updates_channel_nightly: "每日构建 (Nightly)",
        updates_auto_check_label: "自动检查更新",
        updates_apply_on_exit_label: "退出应用时自动应用已就绪更新",
        updates_status_paused: "下载已暂停",
        updates_status_paused_hint: "已保留磁盘断点，可随时恢复继续下载",
        updates_btn_pause: "暂停",
        updates_btn_resume: "继续下载",
        updates_btn_retry_download: "继续/重试下载",
        updates_btn_retry_check: "重试检查",
        updates_progress_title: "正在下载更新",
        updates_progress_paused_title: "更新下载已暂停",
        updates_metric_speed: "速率",
        updates_metric_eta: "预计剩余",
        updates_metric_mirror: "镜像",
        updates_mirror_direct: "直连原站",
        updates_failed_retry_count: "重试次数",
        updates_failed_can_resume_hint: "已保留断点文件，可直接继续下载",
        updates_manual_download_title: "手动下载引导",
        updates_manual_download_subtitle: "复制或用浏览器打开镜像直链、原始直链与发布页链接",
        updates_manual_download_empty: "请先检查更新以获取可用下载链接。",
        updates_link_mirror_label: "镜像直链",
        updates_link_direct_label: "原始直链",
        updates_link_release_page_label: "发布页链接",
        updates_btn_copy_link: "复制链接",
        updates_btn_open_link: "浏览器打开",
        updates_local_package_title: "从本地安装包更新",
        updates_local_package_subtitle: "选择本地 .zip 或 .tar.gz / .tgz 归档包进行离线校验并暂存",
        updates_local_package_path_placeholder: "选择或粘贴本地 .zip / .tar.gz / .tgz 安装包路径...",
        updates_local_package_browse_tooltip: "浏览本地安装包...",
        updates_local_package_sha256_placeholder: "可选 SHA-256 校验和",
        updates_btn_verify_install: "校验并安装",
        updates_local_unverified_title: "本地手动导入（未校验远端哈希）",
        updates_local_unverified_desc: "归档结构已通过安全检查，但未提供远端或手动 SHA-256 参考哈希，请确认来源可信后再重启更新。",

        prompts_section_remembered_title: "已记忆弹窗决策",
        prompts_section_remembered_subtitle: "查看、修改或撤销已在确认弹窗中记住的“不再提示”决策",
        prompts_empty_state: "暂无已记忆的弹窗决策",
        prompts_action_ask_every_time: "每次询问（移除记忆）",
        prompts_btn_clear_one: "清除",
        prompts_btn_clear_all: "清空全部决策",
        prompts_badge_session_only: "仅本次会话",
        prompts_badge_unregistered: "未注册残留旧键",
        prompts_section_behavior_title: "窗口与调试行为",
        prompts_window_close_label: "关闭主窗口行为",
        prompts_window_close_description: "选择点击主窗口关闭按钮时的默认行为",
        prompts_window_close_ask: "每次询问",
        prompts_window_close_minimize_to_tray: "最小化到托盘",
        prompts_window_close_exit: "退出应用",
        prompts_devtools_label: "UI 调试工具（DevTools）",
        prompts_devtools_description: "控制 F12 热键与右键检查元素等调试工具的启用策略",
        prompts_devtools_enabled: "完整启用",
        prompts_devtools_hotkey_only: "仅热键启用 (F12)",
        prompts_devtools_disabled: "禁用",
        prompts_devtools_btn_open: "打开 (F12)",
    };

    /// 按当前 [`Locale`] 返回对应的静态文案表。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::EN,
            Locale::ZhCn => Self::ZH,
        }
    }
}
