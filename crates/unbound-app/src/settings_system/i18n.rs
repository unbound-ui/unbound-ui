//! lang-allow: 内置中英双语设置文案
//! 模块化设置系统内置中英双语（`en-US` / `zh-CN`）静态文案表。
//!
//! 覆盖全部五大内置模块的标题、简介、选项标签、操作按钮与搜索占位符，
//! 零堆分配，供 Slice #852 渲染层与宿主设置壳直接消费。

use crate::i18n::Locale;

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

    // ── 五大内置模块标题与描述 ──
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
    /// 透明效果开关标题。
    pub transparency_label: &'static str,
    /// 透明效果行说明副标题。
    pub transparency_description: &'static str,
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

    // ── 背景模块选项标签 ──
    /// 背景模式标题。
    pub background_mode_label: &'static str,
    /// 背景模式：跟随桌面。
    pub background_follow_desktop: &'static str,
    /// 背景模式：图片。
    pub background_picture: &'static str,
    /// 背景模式：纯色。
    pub background_solid_color: &'static str,
    /// 背景模式：幻灯片放映。
    pub background_slideshow: &'static str,
    /// 浏览背景图片按钮标签。
    pub background_browse_picture: &'static str,
    /// 浏览幻灯片目录按钮标签。
    pub background_browse_folder: &'static str,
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
        appearance_description: "Theme mode, accent colors, transparency, and backdrop material",
        background_title: "Background",
        background_description: "Wallpaper image, solid color, slideshow, and readability scrim",
        display_title: "Display & Fonts",
        display_description: "Interface zoom scale, UI typeface, monospace font, and text scale",
        language_title: "Language",
        language_description: "Display language and regional formatting preferences",
        motion_title: "Motion",
        motion_description: "Animation speed, reduced motion accessibility, and smooth scrolling",

        theme_label: "App theme",
        theme_description: "Choose which mode appears in this app",
        theme_system: "Use system setting",
        theme_light: "Light",
        theme_dark: "Dark",
        theme_high_contrast: "High contrast",
        transparency_label: "Transparency effects",
        transparency_description: "Windows and surfaces appear translucent",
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

        background_mode_label: "Personalize your background",
        background_follow_desktop: "Follow desktop",
        background_picture: "Picture",
        background_solid_color: "Solid color",
        background_slideshow: "Slideshow",
        background_browse_picture: "Browse photos",
        background_browse_folder: "Browse folder",
        background_fit_label: "Choose a fit",
        background_fit_fill: "Fill",
        background_fit_fit: "Fit",
        background_fit_stretch: "Stretch",
        background_fit_tile: "Tile",
        background_fit_center: "Center",
        background_fit_span: "Span",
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
        appearance_description: "主题模式、强调色、透明效果与窗口后景材质",
        background_title: "背景",
        background_description: "背景图片、纯色、幻灯片放映与前景可读性薄纱",
        display_title: "显示与字体",
        display_description: "界面缩放比例、界面字体、等宽字体与文字大小缩放",
        language_title: "语言",
        language_description: "界面显示语言与区域格式偏好",
        motion_title: "动效",
        motion_description: "动画速度倍率、减弱动态效果与平滑滚动",

        theme_label: "应用主题",
        theme_description: "选择应用显示的浅色、深色或系统主题模式",
        theme_system: "跟随系统设置",
        theme_light: "浅色",
        theme_dark: "深色",
        theme_high_contrast: "高对比度",
        transparency_label: "透明效果",
        transparency_description: "使窗口与界面表面呈现半透明视觉层次",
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

        background_mode_label: "个性化设置背景",
        background_follow_desktop: "跟随桌面",
        background_picture: "图片",
        background_solid_color: "纯色",
        background_slideshow: "幻灯片放映",
        background_browse_picture: "浏览照片",
        background_browse_folder: "浏览文件夹",
        background_fit_label: "选择契合方式",
        background_fit_fill: "填充",
        background_fit_fit: "适应",
        background_fit_stretch: "拉伸",
        background_fit_tile: "平铺",
        background_fit_center: "居中",
        background_fit_span: "跨区",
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
