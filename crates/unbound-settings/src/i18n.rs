//! lang-allow: 内置五语种设置文案与多语种本地化文本值类型
//! 模块化设置系统内置五语种（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR`）静态文案表
//! 与纯数据多语种本地化文本模型（[`LocalizedText`]）。
//!
//! 覆盖全部八大内置模块（外观、背景、显示与字体、语言、动效、网络、更新、提示与行为）的标题、
//! 简介、选项标签、操作按钮与搜索占位符，零堆分配，供渲染层与宿主设置壳直接消费。

use std::collections::BTreeMap;

use unbound_app::i18n::Locale;
use unbound_widgets::reorder::ReorderMenuLabels;

/// 纯数据多语种本地化文本值类型（必含英文回退，支持按 [`Locale`] 与自定义 BCP-47 标签扩展）。
///
/// 供设置模块标题、简介、侧栏分组头与设置项检索元数据作为单一事实源使用：
/// - 英文回退文本（`en`）始终存在，确保任意缺失语种确定性回退至英文；
/// - 可通过 [`Self::with`] 附加内置 [`Locale`] 译文，或通过 [`Self::with_tag`]
///   附加任意额外 BCP-47 语种译文；
/// - [`Self::resolve`] 按 [`Locale`] 返回译文（缺失或为空时回退至英文），
///   [`Self::all_texts`] 按确定顺序迭代全部非空已注册文本（供多语种搜索引擎索引）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalizedText {
    /// 英文回退文本（`en-US`）。
    en: String,
    /// 非英文内置语种译文映射（按 [`Locale`] 确定性排序）。
    translations: BTreeMap<Locale, String>,
    /// 额外自定义 BCP-47 标签译文映射（键统一规范化为小写连字符形式，如 `"fr-fr"`）。
    extra_tags: BTreeMap<String, String>,
}

impl LocalizedText {
    /// 创建仅含英文回退文本的 [`LocalizedText`]。
    #[must_use]
    pub fn new(en: impl Into<String>) -> Self {
        Self {
            en: en.into(),
            translations: BTreeMap::new(),
            extra_tags: BTreeMap::new(),
        }
    }

    /// 创建包含英文与简体中文的双语 [`LocalizedText`] 便捷构造器。
    #[must_use]
    pub fn bilingual(en: impl Into<String>, zh_cn: impl Into<String>) -> Self {
        Self::new(en).with(Locale::ZhCn, zh_cn)
    }

    /// 从 BCP-47 语种标签键值对（例如 JSON 协议中的 `{ "en": "...", "zh-CN": "..." }`）构建 [`LocalizedText`]。
    #[must_use]
    pub fn from_tag_map<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<String>,
    {
        let mut text = Self::default();
        for (tag, value) in entries {
            text = text.with_tag(tag, value);
        }
        text
    }

    /// 为指定内置 [`Locale`] 附加或覆盖译文。
    #[must_use]
    pub fn with(mut self, locale: Locale, text: impl Into<String>) -> Self {
        let value = text.into();
        if locale == Locale::EnUs {
            self.en = value;
        } else {
            self.translations.insert(locale, value);
        }
        self
    }

    /// 为任意 BCP-47 语种标签附加或覆盖译文（如 `"fr-FR"`、`"de-DE"`）。
    #[must_use]
    pub fn with_tag(mut self, tag: impl AsRef<str>, text: impl Into<String>) -> Self {
        let normalized = normalize_bcp47_tag(tag.as_ref());
        let value = text.into();
        match normalized.as_str() {
            "en" | "en-us" => self.en = value,
            "zh" | "zh-cn" | "zh-hans" | "zh-hans-cn" => {
                self.translations.insert(Locale::ZhCn, value);
            }
            "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" | "zh-hant-tw" => {
                self.translations.insert(Locale::ZhTw, value);
            }
            "ja" | "ja-jp" => {
                self.translations.insert(Locale::JaJp, value);
            }
            "ko" | "ko-kr" => {
                self.translations.insert(Locale::KoKr, value);
            }
            "de" | "de-de" => {
                self.translations.insert(Locale::DeDe, value);
            }
            "fr" | "fr-fr" => {
                self.translations.insert(Locale::FrFr, value);
            }
            _ => {
                if !normalized.is_empty() {
                    self.extra_tags.insert(normalized, value);
                }
            }
        }
        self
    }

    /// 返回必选英文回退文本。
    #[must_use]
    pub fn en(&self) -> &str {
        self.en.as_str()
    }

    /// 按 [`Locale`] 解析本地化文本；目标语种缺失或为空字符串时确定性回退至英文。
    #[must_use]
    pub fn resolve(&self, locale: Locale) -> &str {
        if locale == Locale::EnUs {
            return self.en.as_str();
        }
        self.translations
            .get(&locale)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(self.en.as_str())
    }

    /// 按任意 BCP-47 语种标签解析本地化文本：
    /// 先精确匹配自定义扩展标签，再回退至内置 [`Locale::from_tag`] 解析与英文回退。
    #[must_use]
    pub fn resolve_tag(&self, tag: &str) -> &str {
        let normalized = normalize_bcp47_tag(tag);
        if let Some(found) = self
            .extra_tags
            .get(&normalized)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
        {
            return found;
        }
        self.resolve(Locale::from_tag(tag))
    }

    /// 按确定性顺序迭代全部非空已注册语种文本（英文 → 内置语种 → 额外 BCP-47 标签）。
    pub fn all_texts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.en.as_str())
            .chain(self.translations.values().map(String::as_str))
            .chain(self.extra_tags.values().map(String::as_str))
            .filter(|s| !s.is_empty())
    }

    /// 是否所有语种文本均为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all_texts().next().is_none()
    }
}

impl From<&str> for LocalizedText {
    fn from(en: &str) -> Self {
        Self::new(en)
    }
}

impl From<String> for LocalizedText {
    fn from(en: String) -> Self {
        Self::new(en)
    }
}

fn normalize_bcp47_tag(tag: &str) -> String {
    tag.trim().to_ascii_lowercase().replace('_', "-")
}

/// 设置系统静态本地化文案集。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SettingsStrings {
    /// 设置页面总标题。
    pub settings_title: &'static str,
    /// 全局搜索框占位提示文本。
    pub search_placeholder: &'static str,
    /// 搜索无命中结果时的空态文案。
    pub search_no_results: &'static str,
    /// 全页搜索结果视图主标题。
    pub search_results_title: &'static str,
    /// 搜索下拉浮层底部快捷键提示说明文案。
    pub search_shortcut_footer_caption: &'static str,
    /// 搜索下拉浮层二级快捷键列表弹窗标题。
    pub search_shortcut_popover_title: &'static str,
    /// 快捷键说明：上下切换命中项。
    pub search_shortcut_navigate: &'static str,
    /// 快捷键说明：打开当前高亮命中项。
    pub search_shortcut_open: &'static str,
    /// 快捷键说明：清空并收起搜索。
    pub search_shortcut_clear: &'static str,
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
    /// 高对比度主题启用时禁用窗口后景材质的悬停原因提示。
    pub backdrop_disabled_high_contrast: &'static str,
    /// 系统透明效果关闭时禁用窗口后景材质的悬停原因提示。
    pub backdrop_disabled_transparency_off: &'static str,
    /// 当前平台不支持窗口后景材质时的悬停原因提示。
    pub backdrop_disabled_unsupported_platform: &'static str,
    /// 后景材质：Mica。
    pub backdrop_mica: &'static str,
    /// 后景材质：Tabbed。
    pub backdrop_tabbed: &'static str,
    /// 后景材质：Acrylic。
    pub backdrop_acrylic: &'static str,
    /// 后景材质：无。
    pub backdrop_none: &'static str,
    /// 内容页面背景模式标题。
    pub page_background_mode_label: &'static str,
    /// 内容页面背景模式说明。
    pub page_background_mode_description: &'static str,
    /// 页面背景模式选项：跟随窗口。
    pub page_background_follow_window: &'static str,
    /// 页面背景模式选项：纯色。
    pub page_background_solid: &'static str,
    /// 显示模块「字体与排版」折叠卡标题。
    pub typography_label: &'static str,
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
    /// 外观分节标题：主题与材质。
    pub appearance_section_theme_material: &'static str,
    /// 外观分节标题：界面与交互细节。
    pub appearance_section_details: &'static str,
    /// 外框与焦点折叠卡片标题。
    pub outline_focus_label: &'static str,
    /// 外框与焦点折叠卡片说明。
    pub outline_focus_description: &'static str,
    /// 外框主宽度设置行标题。
    pub outline_primary_width_label: &'static str,
    /// 外框主宽度设置行说明。
    pub outline_primary_width_description: &'static str,
    /// 派生轻焦点宽度（0.75x）实时读数前缀。
    pub outline_light_focus_hint: &'static str,
    /// 焦点环双层线宽实时读数前缀。
    pub outline_focus_ring_hint: &'static str,
    /// 外扩贴合间距设置行标题。
    pub outline_outset_gap_label: &'static str,
    /// 外扩贴合间距设置行说明。
    pub outline_outset_gap_description: &'static str,
    /// 0.0px 外扩间距的“紧贴”提示词。
    pub outline_gap_flush_hint: &'static str,
    /// 外框宽度与贴合间距下拉末项「自定义」文案。
    pub outline_preset_custom: &'static str,
    /// 外框主宽度自定义滑条子卡片标题。
    pub outline_primary_width_custom_label: &'static str,
    /// 外扩贴合间距自定义滑条子卡片标题。
    pub outline_outset_gap_custom_label: &'static str,
    /// 焦点显示策略设置行标题。
    pub focus_visual_policy_label: &'static str,
    /// 焦点显示策略设置行说明。
    pub focus_visual_policy_description: &'static str,
    /// 焦点显示策略：仅键盘触发（Auto）。
    pub focus_policy_auto: &'static str,
    /// 焦点显示策略：始终显示（Always）。
    pub focus_policy_always: &'static str,
    /// 外观「标签宽度模式」设置项标题。
    pub tab_width_mode_label: &'static str,
    /// 外观「标签宽度模式」设置项说明文案。
    pub tab_width_mode_description: &'static str,
    /// 外观「标签宽度模式」选项：自适应。
    pub tab_width_mode_adaptive: &'static str,
    /// 外观「标签宽度模式」选项：固定宽度。
    pub tab_width_mode_fixed: &'static str,
    /// 外观「固定标签宽度」滑块行标题。
    pub tab_fixed_width_label: &'static str,
    /// 外观「固定标签宽度」滑块行说明文案。
    pub tab_fixed_width_description: &'static str,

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
    /// 上层背景内容选项：无。
    pub background_none: &'static str,
    /// 上层背景内容选项：实时动效（严禁使用「光效」）。
    pub background_live_motion: &'static str,
    /// 折叠卡内底层分组标题：窗口后景材质（底层）。
    pub background_layer_backdrop_title: &'static str,
    /// 折叠卡内上层分组标题：背景内容（上层）。
    pub background_layer_content_title: &'static str,
    /// 上层背景内容类型标签。
    pub background_content_kind_label: &'static str,
    /// 上层背景内容来源标签。
    pub background_source_label: &'static str,
    /// 上层背景内容来源选项：自定义。
    pub background_source_custom: &'static str,
    /// 实时动效预设标签。
    pub background_live_motion_preset_label: &'static str,
    /// 实时动效默认占位预设文案。
    pub background_live_motion_preset_placeholder: &'static str,
    /// 实时动效同步主题强调色标签。
    pub background_live_motion_sync_accent_label: &'static str,
    /// 实时动效速率标签。
    pub background_live_motion_speed_label: &'static str,
    /// 实时动效预设名：精密向量场。
    pub background_lm_preset_vector_field: &'static str,
    /// 实时动效预设名：神经张量拓扑。
    pub background_lm_preset_neural_topology: &'static str,
    /// 实时动效预设名：潜空间点云。
    pub background_lm_preset_latent_manifold: &'static str,
    /// 实时动效预设名：注意力微阵。
    pub background_lm_preset_attention_matrix: &'static str,
    /// 实时动效预设名：点阵波场。
    pub background_lm_preset_dot_matrix: &'static str,
    /// 实时动效预设名：等高线波纹。
    pub background_lm_preset_topo_contours: &'static str,
    /// 实时动效预设名：流体色域。
    pub background_lm_preset_fluid_mesh: &'static str,
    /// 实时动效预设名：丝绸波浪。
    pub background_lm_preset_silk_ribbons: &'static str,
    /// 实时动效预设名：棱镜折射。
    pub background_lm_preset_prism_facets: &'static str,
    /// 实时动效预设名：微尘景深。
    pub background_lm_preset_ambient_drift: &'static str,
    /// 实时动效画面密度标签。
    pub background_lm_density_label: &'static str,
    /// 画面密度：简洁。
    pub background_lm_density_simple: &'static str,
    /// 画面密度：适中。
    pub background_lm_density_medium: &'static str,
    /// 画面密度：精密。
    pub background_lm_density_dense: &'static str,
    /// 画面密度：极密。
    pub background_lm_density_ultra_dense: &'static str,
    /// 实时动效色调模式标签。
    pub background_lm_tone_label: &'static str,
    /// 色调模式：克制强调。
    pub background_lm_tone_muted_accent: &'static str,
    /// 色调模式：钛金冷暖。
    pub background_lm_tone_editorial_dual: &'static str,
    /// 色调模式：瑞士银灰。
    pub background_lm_tone_swiss_mono: &'static str,
    /// 实时动效渲染维度标签。
    pub background_lm_dimension_label: &'static str,
    /// 渲染维度：2D。
    pub background_lm_dimension_2d: &'static str,
    /// 渲染维度：3D。
    pub background_lm_dimension_3d: &'static str,
    /// 实时动效 3D 旋转开关标签。
    pub background_lm_rotate_3d_label: &'static str,
    /// 实时动效失焦时放慢播放速度开关标题。
    pub background_lm_slow_unfocused_label: &'static str,
    /// 实时动效失焦时放慢播放速度开关说明。
    pub background_lm_slow_unfocused_desc: &'static str,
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
    /// 帧率与呈现调度折叠卡标题。
    pub frame_pacing_label: &'static str,
    /// 帧率与呈现调度折叠卡说明。
    pub frame_pacing_description: &'static str,
    /// 帧率遥测状态行标题。
    pub frame_pacing_telemetry_label: &'static str,
    /// 遥测字段：当前显示器探测刷新率前缀。
    pub frame_pacing_display_refresh_label: &'static str,
    /// 遥测字段：当前生效帧率上限前缀。
    pub frame_pacing_effective_cap_label: &'static str,
    /// 遥测字段：实际呈现模式前缀。
    pub frame_pacing_actual_present_label: &'static str,
    /// 遥测字段：实测呈现 FPS 前缀。
    pub frame_pacing_measured_fps_label: &'static str,
    /// 遥测字段：主动交互加速激活徽章文案。
    pub frame_pacing_boost_active: &'static str,
    /// 遥测字段：主动交互加速待机文案。
    pub frame_pacing_boost_standby: &'static str,
    /// 遥测字段：已挂起（0 FPS）文案。
    pub frame_pacing_suspended: &'static str,
    /// 常规与动画帧率上限设置行标题。
    pub frame_pacing_base_cap_label: &'static str,
    /// 常规与动画帧率上限设置行说明。
    pub frame_pacing_base_cap_description: &'static str,
    /// 帧率上限选项：对齐当前显示器刷新率。
    pub frame_pacing_cap_match_display: &'static str,
    /// 帧率上限选项：无上限。
    pub frame_pacing_cap_unlimited: &'static str,
    /// 主动交互低延迟开关设置行标题。
    pub frame_pacing_low_latency_label: &'static str,
    /// 主动交互低延迟开关设置行说明。
    pub frame_pacing_low_latency_description: &'static str,
    /// 主动交互频率上限设置行标题。
    pub frame_pacing_interactive_cap_label: &'static str,
    /// 主动交互频率上限设置行说明。
    pub frame_pacing_interactive_cap_description: &'static str,
    /// 主动交互频率上限选项前缀：跟随输入（封顶）。
    pub frame_pacing_interactive_follow_prefix: &'static str,
    /// 主动交互频率上限选项后缀（用于闭合括号等语种标点）。
    pub frame_pacing_interactive_follow_suffix: &'static str,
    /// 呈现同步模式设置行标题。
    pub frame_pacing_present_sync_label: &'static str,
    /// 呈现同步模式设置行说明。
    pub frame_pacing_present_sync_description: &'static str,
    /// 呈现同步模式选项：自动（无撕裂）。
    pub frame_pacing_sync_auto: &'static str,
    /// 呈现同步模式选项：严格 VSync。
    pub frame_pacing_sync_strict_vsync: &'static str,
    /// 呈现同步模式选项：低延迟（允许撕裂）。
    pub frame_pacing_sync_low_latency_tearing: &'static str,
    /// 严格 VSync 硬件钳制透明提示横幅前缀（后接当前显示器刷新率与后缀）。
    pub frame_pacing_strict_vsync_notice_prefix: &'static str,
    /// 严格 VSync 硬件钳制透明提示横幅后缀。
    pub frame_pacing_strict_vsync_notice_suffix: &'static str,
    /// 关闭主动交互低延迟开关时禁用交互频率上限下拉框的悬停原因提示。
    pub frame_pacing_interactive_cap_disabled_reason: &'static str,
    /// 显示管线不支持 Immediate 立即呈现模式时禁用「低延迟（允许撕裂）」选项的悬停原因提示。
    pub frame_pacing_immediate_unsupported_reason: &'static str,
    /// 后台失焦降帧策略设置行标题。
    pub frame_pacing_unfocused_idle_label: &'static str,
    /// 后台失焦降帧策略设置行说明。
    pub frame_pacing_unfocused_idle_description: &'static str,
    /// 后台失焦降帧选项：不降帧（保持常规上限）。
    pub frame_pacing_unfocused_keep_active: &'static str,

    // ── 语言模块选项标签 ──
    /// 显示语言标题。
    pub display_language_label: &'static str,
    /// 语言下拉框首选项「跟随系统」本地化文案（对应 `AUTO_LOCALE_TAG`）。
    pub language_follow_system: &'static str,
    /// 「日期与时间格式」分节标题。
    pub date_time_section_title: &'static str,
    /// 日期时间实时预览摘要卡标题。
    pub date_time_preview_title: &'static str,
    /// 日期时间实时预览：日期字段标签。
    pub date_time_preview_date_label: &'static str,
    /// 日期时间实时预览：时间字段标签。
    pub date_time_preview_time_label: &'static str,
    /// 日期时间实时预览：完整日期时间字段标签。
    pub date_time_preview_full_label: &'static str,
    /// 日期时间实时预览来源说明：跟随操作系统区域格式。
    pub date_time_preview_source_system: &'static str,
    /// 日期时间实时预览来源说明：跟随应用显示语言。
    pub date_time_preview_source_app: &'static str,
    /// 区域格式策略设置卡标题。
    pub date_time_region_policy_label: &'static str,
    /// 区域格式策略设置卡副标题说明。
    pub date_time_region_policy_description: &'static str,
    /// 区域格式策略：跟随系统。
    pub date_time_region_follow_system: &'static str,
    /// 区域格式策略：跟随应用语言。
    pub date_time_region_follow_app: &'static str,
    /// 日期格式设置卡标题。
    pub date_time_date_format_label: &'static str,
    /// 日期格式设置卡副标题说明。
    pub date_time_date_format_description: &'static str,
    /// 日期格式预设：跟随系统。
    pub date_format_system: &'static str,
    /// 日期格式预设：ISO 8601。
    pub date_format_iso8601: &'static str,
    /// 日期格式预设：年/月/日。
    pub date_format_ymd_slash: &'static str,
    /// 日期格式预设：年.月.日。
    pub date_format_ymd_dot: &'static str,
    /// 日期格式预设：月/日/年。
    pub date_format_mdy_slash: &'static str,
    /// 日期格式预设：日/月/年。
    pub date_format_dmy_slash: &'static str,
    /// 日期格式预设：日.月.年。
    pub date_format_dmy_dot: &'static str,
    /// 日期格式预设：日-月-年。
    pub date_format_dmy_dash: &'static str,
    /// 日期格式预设：本地化短日期。
    pub date_format_localized_short: &'static str,
    /// 日期格式预设：本地化中日期。
    pub date_format_localized_medium: &'static str,
    /// 日期格式预设：本地化长日期。
    pub date_format_localized_long: &'static str,
    /// 时间制式设置卡标题。
    pub date_time_clock_format_label: &'static str,
    /// 时间制式设置卡副标题说明。
    pub date_time_clock_format_description: &'static str,
    /// 时间制式：跟随系统。
    pub clock_format_system: &'static str,
    /// 时间制式：24 小时制。
    pub clock_format_24h: &'static str,
    /// 时间制式：12 小时制。
    pub clock_format_12h: &'static str,
    /// 秒数显示设置卡标题。
    pub date_time_seconds_display_label: &'static str,
    /// 秒数显示设置卡副标题说明。
    pub date_time_seconds_display_description: &'static str,
    /// 秒数显示：跟随系统。
    pub seconds_display_system: &'static str,
    /// 秒数显示：显示秒数。
    pub seconds_display_show: &'static str,
    /// 秒数显示：隐藏秒数。
    pub seconds_display_hide: &'static str,

    // ── 外观动画折叠块选项标签 ──
    /// 动画折叠块标题。
    pub animations_label: &'static str,
    /// 动画状态副标题前缀：已开启。
    pub animations_status_enabled: &'static str,
    /// 动画状态副标题：已关闭。
    pub animations_status_off: &'static str,
    /// 动画状态副标题：已按系统偏好减弱动效。
    pub animations_status_reduced_system: &'static str,
    /// 动画状态副标题：已开启减弱动态效果。
    pub animations_status_reduced_on: &'static str,
    /// 默认动画速度标题。
    pub animation_speed_label: &'static str,
    /// 分类速度选项：跟随默认。
    pub animation_speed_follow_default: &'static str,
    /// 减弱动态效果标题。
    pub reduced_motion_label: &'static str,
    /// 减弱动态效果：跟随系统。
    pub reduced_motion_system: &'static str,
    /// 减弱动态效果：始终开启。
    pub reduced_motion_on: &'static str,
    /// 减弱动态效果：始终关闭。
    pub reduced_motion_off: &'static str,
    /// 分类：移动与转场动画。
    pub motion_cat_movement_label: &'static str,
    /// 分类：显隐与材质过渡。
    pub motion_cat_surface_fade_label: &'static str,
    /// 分类：平滑滚动与惯性。
    pub motion_cat_scrolling_label: &'static str,
    /// 分类：装饰与循环动效。
    pub motion_cat_decorative_label: &'static str,
    /// 分类：装饰与循环动效副标题（涵盖图标悬停微动效）。
    pub motion_cat_decorative_subtitle: &'static str,
    /// 分类：布局与列表过渡。
    pub motion_cat_layout_transition_label: &'static str,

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
    /// 下载加速卡片标题。
    pub network_download_section: &'static str,
    /// 下载线程模式行标题。
    pub network_download_mode_label: &'static str,
    /// 下载线程模式副标题。
    pub network_download_mode_desc: &'static str,
    /// 下载线程模式：手动固定。
    pub network_download_mode_manual: &'static str,
    /// 下载线程模式：智能自适应（默认）。
    pub network_download_mode_adaptive: &'static str,
    /// 手动模式下载线程数行标题。
    pub network_download_manual_threads_label: &'static str,
    /// 手动模式下载线程数副标题。
    pub network_download_manual_threads_desc: &'static str,
    /// 自适应模式最大线程上限行标题。
    pub network_download_adaptive_max_label: &'static str,
    /// 自适应模式最大线程上限副标题。
    pub network_download_adaptive_max_desc: &'static str,
    /// 自适应模式自动上限选项文案（对应值 `0`）。
    pub network_download_adaptive_auto: &'static str,
    /// 默认项后缀文案（用于 `1（默认）`）。
    pub network_download_default_suffix: &'static str,
    /// 连通性自检标题（名词短语）。
    pub network_btn_test_connectivity: &'static str,
    /// 连通性自检说明副标题。
    pub network_connectivity_desc: &'static str,
    /// 连通性自检触发按钮文案（动词短语）。
    pub network_connectivity_action: &'static str,
    /// 连通性错误摘要：TLS/证书校验失败。
    pub network_connectivity_err_tls: &'static str,
    /// 连通性错误摘要：连接超时。
    pub network_connectivity_err_timeout: &'static str,
    /// 连通性错误摘要：DNS 解析失败。
    pub network_connectivity_err_dns: &'static str,
    /// 连通性错误摘要：连接被拒绝。
    pub network_connectivity_err_refused: &'static str,
    /// 连通性错误摘要：通用网络连接失败。
    pub network_connectivity_err_generic: &'static str,
    /// URL 镜像重写规则区块标题。
    pub network_mirrors_section: &'static str,
    /// 镜像源折叠列表头卡标题。
    pub network_mirrors_list_title: &'static str,
    /// 新建自定义镜像规则默认名称前缀（替代硬编码 Mirror Rule #）。
    pub network_mirror_rule_default_prefix: &'static str,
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
    /// 添加自定义规则按钮。
    pub network_mirrors_add_skeleton: &'static str,
    /// 预设镜像下拉框占位文案。
    pub network_mirrors_preset_placeholder: &'static str,
    /// 低频「高级设置 / 档案管理」分组标题。
    pub network_advanced_section: &'static str,
    /// 低频「高级设置 / 档案管理」分组说明。
    pub network_advanced_desc: &'static str,
    /// 手动测速按钮。
    pub network_mirrors_probe_all: &'static str,
    /// 按延迟排序按钮。
    pub network_mirrors_sort_latency: &'static str,
    /// 镜像模式：前缀包裹。
    pub network_mirror_mode_prefix: &'static str,
    /// 镜像模式：域名替换。
    pub network_mirror_mode_host: &'static str,
    /// 镜像模式：路径模板。
    pub network_mirror_mode_template: &'static str,
    /// 镜像规则名称标签。
    pub network_mirror_name_label: &'static str,
    /// 镜像规则名称占位符。
    pub network_mirror_name_placeholder: &'static str,
    /// 镜像匹配域名标签。
    pub network_mirror_hosts_label: &'static str,
    /// 镜像匹配域名说明。
    pub network_mirror_hosts_desc: &'static str,
    /// 镜像匹配域名占位符。
    pub network_mirror_hosts_placeholder: &'static str,
    /// 镜像目标地址标签。
    pub network_mirror_target_label: &'static str,
    /// 镜像路径模板标签。
    pub network_mirror_template_label: &'static str,
    /// 镜像目标地址占位符。
    pub network_mirror_target_placeholder: &'static str,
    /// 镜像路径模板占位符。
    pub network_mirror_template_placeholder: &'static str,
    /// 镜像路径模板占位符提示。
    pub network_mirror_template_hint: &'static str,
    /// 镜像实时重写预览标签。
    pub network_mirror_preview_label: &'static str,
    /// 镜像实时重写预览不可用提示。
    pub network_mirror_preview_unavailable: &'static str,
    /// 镜像校验状态：有效。
    pub network_mirror_preview_valid: &'static str,
    /// 镜像校验状态：无效。
    pub network_mirror_preview_invalid: &'static str,
    /// 镜像规则删除撤销提示文案。
    pub network_mirror_undo_banner: &'static str,
    /// 镜像规则撤销恢复按钮标签。
    pub network_mirror_undo_btn: &'static str,
    /// 保存拦截提示文案。
    pub network_mirror_save_blocked: &'static str,
    /// 镜像绕过代理开关。
    pub network_mirror_bypass_proxy: &'static str,
    /// 镜像失败回退原站开关。
    pub network_mirror_fallback: &'static str,
    /// 单条规则测速按钮。
    pub network_mirror_probe_one: &'static str,
    /// 目标镜像地址留空提示。
    pub network_mirror_target_empty: &'static str,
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
    /// 发布通道：预览版。
    pub updates_channel_preview: &'static str,
    /// 自动检查更新开关标题。
    pub updates_auto_check_label: &'static str,
    /// 后台自动下载更新开关标题。
    pub updates_auto_download_label: &'static str,
    /// 后台自动下载更新开关说明副标题。
    pub updates_auto_download_desc: &'static str,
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
    /// 增量省流百分比语义化前缀（如「增量省流」/「Saved」）。
    pub updates_delta_saved_label: &'static str,
    /// 上游英文 `downloading` 状态在 UI 层的本地化前缀。
    pub updates_stage_downloading_prefix: &'static str,
    /// 多源并发态展示模板（支持 `{count}` 与 `{name}` 占位符）。
    pub updates_multi_source_template: &'static str,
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
    /// 分节 2：全局加载占位延迟行标题。
    pub prompts_loading_delay_label: &'static str,
    /// 分节 2：全局加载占位延迟行说明副标题。
    pub prompts_loading_delay_description: &'static str,

    // ── 侧栏排序右键菜单与自定义分组文案（ADR-0125） ──
    /// 侧栏右键菜单：在上方插入分隔线。
    pub sidebar_reorder_insert_sep_above: &'static str,
    /// 侧栏右键菜单：在下方插入分隔线。
    pub sidebar_reorder_insert_sep_below: &'static str,
    /// 侧栏右键菜单：移入新建分组。
    pub sidebar_reorder_move_into_new_group: &'static str,
    /// 侧栏右键菜单：移出分组。
    pub sidebar_reorder_remove_from_group: &'static str,
    /// 侧栏右键菜单：新建分组。
    pub sidebar_reorder_new_group: &'static str,
    /// 侧栏右键菜单：新增分隔线。
    pub sidebar_reorder_add_sep: &'static str,
    /// 侧栏右键菜单：重命名分组。
    pub sidebar_reorder_rename_group: &'static str,
    /// 侧栏右键菜单：解散分组。
    pub sidebar_reorder_ungroup: &'static str,
    /// 侧栏右键菜单：删除分隔线。
    pub sidebar_reorder_delete_sep: &'static str,
    /// 侧栏右键菜单：恢复默认排序。
    pub sidebar_reorder_reset_default: &'static str,
    /// 新建用户分组及空标题回退默认名称。
    pub sidebar_reorder_default_group_title: &'static str,

    // ── 七大新增内置模块标题 ──
    /// 工作区模块标题。
    pub workspace_title: &'static str,
    /// 输入与搜索模块标题。
    pub input_and_search_title: &'static str,
    /// 快捷键模块标题。
    pub shortcuts_title: &'static str,
    /// 存储与缓存模块标题。
    pub storage_title: &'static str,
    /// 诊断与性能模块标题。
    pub diagnostics_title: &'static str,
    /// MCP 服务模块标题。
    pub mcp_title: &'static str,
    /// 系统集成与权限模块标题。
    pub system_and_permissions_title: &'static str,

    // ── 固定内容头右侧操作槽文案 ──
    /// 未保存更改状态徽章。
    pub header_unsaved_badge: &'static str,
    /// 导入设置按钮标签。
    pub header_btn_import: &'static str,
    /// 导出设置按钮标签。
    pub header_btn_export: &'static str,
    /// 本页重置按钮标签。
    pub header_btn_reset_page: &'static str,
    /// 全部重置按钮标签。
    pub header_btn_reset_all: &'static str,
    /// 可复用「配置备份与重置」标准卡片组分节标题。
    pub backup_reset_section_title: &'static str,
    /// 导入配置标准卡片标题。
    pub backup_import_title: &'static str,
    /// 导入配置标准卡片说明。
    pub backup_import_desc: &'static str,
    /// 导出配置标准卡片标题。
    pub backup_export_title: &'static str,
    /// 导出配置标准卡片说明。
    pub backup_export_desc: &'static str,
    /// 全部重置标准卡片标题。
    pub backup_reset_all_title: &'static str,
    /// 全部重置标准卡片说明。
    pub backup_reset_all_desc: &'static str,

    // ── 声明式表单辅助文案 ──
    /// 声明式分节折叠卡子项计数模板（含 `{count}` 占位符）。
    pub declarative_settings_count_template: &'static str,
    /// 声明式单项重置图标按钮无障碍名称。
    pub declarative_reset_to_default: &'static str,
    /// 声明式快捷键录制器空态按钮标签。
    pub declarative_record_shortcut: &'static str,

    // ── SoftRestart 三态提交栏文案 ──
    /// 待重启态徽章标签。
    pub soft_restart_badge_required: &'static str,
    /// 已延后态徽章标签。
    pub soft_restart_badge_deferred: &'static str,
    /// 已生效态徽章标签。
    pub soft_restart_badge_applied: &'static str,
    /// 待重启态单条变更内联摘要模板（含 `{title}` 与 `{change}` 占位符）。
    pub soft_restart_summary_single_required: &'static str,
    /// 待重启态多条变更计数摘要模板（含 `{count}` 占位符）。
    pub soft_restart_summary_multi_required: &'static str,
    /// 延后态单条变更内联摘要模板（含 `{title}` 与 `{change}` 占位符）。
    pub soft_restart_summary_single_deferred: &'static str,
    /// 延后态多条变更计数摘要模板（含 `{count}` 占位符）。
    pub soft_restart_summary_multi_deferred: &'static str,
    /// 已生效态提示文案。
    pub soft_restart_summary_applied: &'static str,
    /// 展开明细单行格式模板（含 `{title}` 与 `{change}` 占位符）。
    pub soft_restart_detail_row_template: &'static str,
    /// 展开变更详情按钮标签。
    pub soft_restart_btn_show_details: &'static str,
    /// 收起变更详情按钮标签。
    pub soft_restart_btn_hide_details: &'static str,
    /// 撤销挂起软重启更改按钮标签。
    pub soft_restart_btn_revert: &'static str,
    /// 稍后重启按钮标签。
    pub soft_restart_btn_later: &'static str,
    /// 立即重启按钮标签。
    pub soft_restart_btn_restart_now: &'static str,
    /// 关闭已应用提示按钮标签。
    pub soft_restart_btn_dismiss: &'static str,
    /// 空字符串或空值的可读占位文案。
    pub soft_restart_value_empty: &'static str,

    // ── 内置七类确认与告警弹窗文案 ──
    /// 弹窗通用取消按钮标签。
    pub dialog_btn_cancel: &'static str,
    /// 弹窗通用确定按钮标签。
    pub dialog_btn_ok: &'static str,
    /// 未知字段首次保留提示弹窗标题。
    pub dialog_unknown_fields_title: &'static str,
    /// 未知字段首次保留提示弹窗正文模板（含 `{count}` 与 `{preview}` 占位符）。
    pub dialog_unknown_fields_message: &'static str,
    /// 未知字段提示弹窗「保留并继续」按钮标签。
    pub dialog_unknown_fields_cancel: &'static str,
    /// 按页/按域重置二次确认弹窗标题模板（含 `{domain}` 占位符）。
    pub dialog_reset_domain_title: &'static str,
    /// 按页/按域重置二次确认弹窗正文。
    pub dialog_reset_domain_message: &'static str,
    /// 全部重置二次确认弹窗标题。
    pub dialog_reset_all_title: &'static str,
    /// 全部重置二次确认弹窗正文。
    pub dialog_reset_all_message: &'static str,
    /// MCP 高危 UI 操控二次确认弹窗标题。
    pub dialog_mcp_ui_control_title: &'static str,
    /// MCP 高危 UI 操控二次确认弹窗正文。
    pub dialog_mcp_ui_control_message: &'static str,
    /// MCP 高危 UI 操控二次确认按钮标签。
    pub dialog_mcp_ui_control_confirm: &'static str,
    /// MCP 跨设备远程暴露二次确认弹窗标题。
    pub dialog_mcp_remote_title: &'static str,
    /// MCP 跨设备远程暴露二次确认弹窗正文。
    pub dialog_mcp_remote_message: &'static str,
    /// MCP 跨设备远程暴露二次确认按钮标签。
    pub dialog_mcp_remote_confirm: &'static str,
    /// 快捷键冲突覆盖二次确认弹窗标题。
    pub dialog_shortcuts_conflict_title: &'static str,
    /// 快捷键冲突覆盖二次确认弹窗正文模板（含 `{chord}`、`{conflicting}` 与 `{command}` 占位符）。
    pub dialog_shortcuts_conflict_message: &'static str,
    /// 快捷键冲突覆盖二次确认按钮标签。
    pub dialog_shortcuts_conflict_confirm: &'static str,
    /// 快捷键恢复默认二次确认弹窗标题。
    pub dialog_shortcuts_reset_title: &'static str,
    /// 快捷键恢复默认二次确认弹窗正文。
    pub dialog_shortcuts_reset_message: &'static str,
    /// 快捷键恢复默认二次确认按钮标签。
    pub dialog_shortcuts_reset_confirm: &'static str,
    /// 存储数据根切换二次确认弹窗标题。
    pub dialog_storage_migration_title: &'static str,
    /// 存储数据根目标目录已有条目提示模板（含 `{target}` 与 `{count}` 占位符）。
    pub dialog_storage_migration_existing_message: &'static str,
    /// 存储数据根目标目录为空迁移提示模板（含 `{target}` 占位符）。
    pub dialog_storage_migration_empty_message: &'static str,
    /// 存储数据根切换二次确认按钮标签。
    pub dialog_storage_migration_confirm: &'static str,

    // ── B1–B7 内置设置页文案 ──
    /// MCP 传输模式：已禁用。
    pub mcp_transport_disabled: &'static str,
    /// MCP 传输模式：仅 Stdio IPC。
    pub mcp_transport_stdio_only: &'static str,
    /// MCP 传输模式：仅本机回环 HTTP。
    pub mcp_transport_loopback_http: &'static str,
    /// MCP 传输模式：跨设备 HTTP。
    pub mcp_transport_cross_device_http: &'static str,
    /// MCP 运行状态徽章：运行中。
    pub mcp_status_running_badge: &'static str,
    /// MCP 运行状态徽章：已停止。
    pub mcp_status_stopped_badge: &'static str,
    /// MCP 运行状态摘要模板（含 `{endpoint}` 与 `{sessions}`）。
    pub mcp_status_running_template: &'static str,
    /// MCP 默认已停止提示。
    pub mcp_status_stopped_default: &'static str,
    /// 启用 MCP 服务卡片标题。
    pub mcp_enable_title: &'static str,
    /// Stdio IPC 通道卡片标题。
    pub mcp_stdio_title: &'static str,
    /// Stdio IPC 通道卡片说明。
    pub mcp_stdio_desc: &'static str,
    /// 传输模式卡片标题。
    pub mcp_transport_title: &'static str,
    /// 传输模式卡片说明。
    pub mcp_transport_desc: &'static str,
    /// 监听地址与端口卡片标题。
    pub mcp_bind_host_port_title: &'static str,
    /// 回环强制鉴权卡片标题。
    pub mcp_token_title: &'static str,
    /// 未生成令牌时的默认提示。
    pub mcp_token_empty_hint: &'static str,
    /// 令牌预览摘要模板（含 `{preview}`）。
    pub mcp_token_preview_template: &'static str,
    /// 轮换令牌按钮文案。
    pub mcp_btn_rotate_token: &'static str,
    /// 白名单卡片标题。
    pub mcp_allowlist_title: &'static str,
    /// 白名单计数摘要模板（含 `{hosts}` 与 `{origins}`）。
    pub mcp_allowlist_summary_template: &'static str,
    /// 允许主机输入框占位符。
    pub mcp_allowed_hosts_placeholder: &'static str,
    /// 允许来源输入框占位符。
    pub mcp_allowed_origins_placeholder: &'static str,
    /// 只读能力权限卡片标题。
    pub mcp_cap_read_only_title: &'static str,
    /// 只读能力权限卡片说明。
    pub mcp_cap_read_only_desc: &'static str,
    /// 写入能力权限卡片标题。
    pub mcp_cap_write_title: &'static str,
    /// 写入能力权限卡片说明。
    pub mcp_cap_write_desc: &'static str,
    /// 界面操控能力权限卡片标题。
    pub mcp_cap_ui_control_title: &'static str,
    /// 界面操控能力权限卡片说明。
    pub mcp_cap_ui_control_desc: &'static str,
    /// 管理能力权限卡片标题。
    pub mcp_cap_admin_title: &'static str,
    /// 管理能力权限卡片说明。
    pub mcp_cap_admin_desc: &'static str,
    /// 日志级别：错误。
    pub diag_log_level_error: &'static str,
    /// 日志级别：警告。
    pub diag_log_level_warn: &'static str,
    /// 日志级别：信息。
    pub diag_log_level_info: &'static str,
    /// 日志级别：调试。
    pub diag_log_level_debug: &'static str,
    /// 日志级别：追踪。
    pub diag_log_level_trace: &'static str,
    /// 性能目标档位：节能。
    pub diag_perf_tier_power_saver: &'static str,
    /// 性能目标档位：均衡。
    pub diag_perf_tier_balanced: &'static str,
    /// 性能目标档位：高性能。
    pub diag_perf_tier_performance: &'static str,
    /// 性能健康状态：健康。
    pub diag_health_healthy: &'static str,
    /// 性能健康状态：波动。
    pub diag_health_degraded: &'static str,
    /// 性能健康状态：告警。
    pub diag_health_critical: &'static str,
    /// 性能门禁健康卡片标题。
    pub diag_perf_gate_title: &'static str,
    /// 性能摘要模板（含 `{status}`、`{p95}`、`{mem}`）。
    pub diag_perf_summary_template: &'static str,
    /// 运行日志级别卡片标题。
    pub diag_log_level_title: &'static str,
    /// 运行日志级别卡片说明。
    pub diag_log_level_desc: &'static str,
    /// 日志落盘卡片标题。
    pub diag_log_to_file_title: &'static str,
    /// 日志落盘默认说明。
    pub diag_log_to_file_desc_default: &'static str,
    /// 日志目录路径模板（含 `{dir}`）。
    pub diag_log_dir_template: &'static str,
    /// 打开日志目录按钮。
    pub diag_btn_open_log_dir: &'static str,
    /// 应用内 DevTools 控制台卡片标题。
    pub diag_devtools_title: &'static str,
    /// 应用内 DevTools 控制台卡片说明。
    pub diag_devtools_desc: &'static str,
    /// 打开控制台按钮。
    pub diag_btn_open_console: &'static str,
    /// 匿名诊断遥测卡片标题。
    pub diag_telemetry_title: &'static str,
    /// 匿名诊断遥测卡片说明。
    pub diag_telemetry_desc: &'static str,
    /// 离线脱敏诊断包卡片标题。
    pub diag_bundle_title: &'static str,
    /// 离线脱敏诊断包默认说明。
    pub diag_bundle_desc_default: &'static str,
    /// 导出诊断包按钮。
    pub diag_btn_export_bundle: &'static str,
    /// 正在导出诊断包按钮。
    pub diag_btn_exporting_bundle: &'static str,
    /// 右键菜单模式：紧凑。
    pub input_context_menu_compact: &'static str,
    /// 右键菜单模式：完整。
    pub input_context_menu_full: &'static str,
    /// 双拼方案：微软。
    pub input_shuangpin_microsoft: &'static str,
    /// 双拼方案：小鹤。
    pub input_shuangpin_xiaohe: &'static str,
    /// 双拼方案：自然码。
    pub input_shuangpin_ziranma: &'static str,
    /// 双拼方案：搜狗。
    pub input_shuangpin_sogou: &'static str,
    /// 双拼方案：智能 ABC。
    pub input_shuangpin_smart_abc: &'static str,
    /// 双拼方案：紫光。
    pub input_shuangpin_ziguang: &'static str,
    /// 滚轮倍率卡片标题。
    pub input_wheel_multiplier_title: &'static str,
    /// 鼠标拖拽防抖阈值卡片标题。
    pub input_drag_threshold_title: &'static str,
    /// 防误拖拽总开关标题。
    pub drag_guard_enabled_title: &'static str,
    /// 防误拖拽总开关说明。
    pub drag_guard_enabled_desc: &'static str,
    /// 防误拖拽预设档位标题。
    pub drag_guard_preset_title: &'static str,
    /// 防误拖拽预设档位说明。
    pub drag_guard_preset_desc: &'static str,
    /// 防误拖拽预设：敏捷。
    pub drag_guard_preset_relaxed: &'static str,
    /// 防误拖拽预设：标准。
    pub drag_guard_preset_standard: &'static str,
    /// 防误拖拽预设：严格。
    pub drag_guard_preset_strict: &'static str,
    /// 防误拖拽高级参数折叠卡片标题。
    pub drag_guard_advanced_title: &'static str,
    /// 防误拖拽高级参数折叠卡片说明。
    pub drag_guard_advanced_desc: &'static str,
    /// 起拖位移阈值标题。
    pub drag_guard_start_dp_title: &'static str,
    /// 意图武装最小时长标题。
    pub drag_guard_min_intent_ms_title: &'static str,
    /// 变更落点首次停留确认时长标题。
    pub drag_guard_mutating_dwell_ms_title: &'static str,
    /// 变更落点连拖停留确认时长标题。
    pub drag_guard_mutating_chain_dwell_ms_title: &'static str,
    /// 高危落点首次停留确认时长标题。
    pub drag_guard_destructive_hold_ms_title: &'static str,
    /// 原点取消区半径标题。
    pub drag_guard_origin_cancel_radius_dp_title: &'static str,
    /// 防误拖拽恢复默认标题。
    pub drag_guard_reset_default_title: &'static str,
    /// 防误拖拽恢复默认按钮文案。
    pub drag_guard_reset_default_action: &'static str,
    /// 单击误触冷却卡片标题。
    pub input_click_cooldown_title: &'static str,
    /// 单击误触冷却关闭说明。
    pub input_click_cooldown_disabled: &'static str,
    /// 单击误触冷却关闭选项。
    pub input_click_cooldown_off: &'static str,
    /// 默认右键菜单模式卡片标题。
    pub input_context_menu_title: &'static str,
    /// 默认右键菜单模式卡片说明。
    pub input_context_menu_desc: &'static str,
    /// 下拉快捷键提示页脚卡片标题。
    pub input_dropdown_footer_title: &'static str,
    /// 下拉快捷键提示页脚卡片说明。
    pub input_dropdown_footer_desc: &'static str,
    /// 全拼搜索卡片标题。
    pub input_quanpin_title: &'static str,
    /// 全拼搜索卡片说明。
    pub input_quanpin_desc: &'static str,
    /// 双拼搜索卡片标题。
    pub input_shuangpin_title: &'static str,
    /// 双拼搜索卡片说明。
    pub input_shuangpin_desc: &'static str,
    /// 双拼键盘方案卡片标题。
    pub input_shuangpin_scheme_title: &'static str,
    /// 双拼键盘方案卡片说明。
    pub input_shuangpin_scheme_desc: &'static str,
    /// 拼音首字母匹配卡片标题。
    pub input_initials_title: &'static str,
    /// 拼音首字母匹配卡片说明。
    pub input_initials_desc: &'static str,
    /// 页面持久化策略：恢复全部标签页。
    pub workspace_persistence_restore_all: &'static str,
    /// 页面持久化策略：仅固定标签页。
    pub workspace_persistence_pinned_only: &'static str,
    /// 页面持久化策略：全新启动。
    pub workspace_persistence_clean_start: &'static str,
    /// 恢复上次会话卡片标题。
    pub workspace_restore_session_title: &'static str,
    /// 恢复上次会话卡片说明。
    pub workspace_restore_session_desc: &'static str,
    /// 多标签关闭确认卡片标题。
    pub workspace_confirm_multi_close_title: &'static str,
    /// 多标签关闭确认卡片说明。
    pub workspace_confirm_multi_close_desc: &'static str,
    /// 最近关闭标签页上限卡片标题。
    pub workspace_recent_tabs_title: &'static str,
    /// 最近关闭标签页上限副标题模板（含 `{count}`）。
    pub workspace_recent_tabs_desc_template: &'static str,
    /// 最近关闭标签页上限下拉选项模板（含 `{count}`）。
    pub workspace_recent_tabs_option_template: &'static str,
    /// 水平标签最小宽度卡片标题。
    pub workspace_tab_min_width_title: &'static str,
    /// 水平标签最大宽度卡片标题。
    pub workspace_tab_max_width_title: &'static str,
    /// 垂直标签页卡片标题。
    pub workspace_vertical_tabs_title: &'static str,
    /// 垂直标签页卡片说明。
    pub workspace_vertical_tabs_desc: &'static str,
    /// 固定垂直标签栏卡片标题。
    pub workspace_vertical_tabs_pin_title: &'static str,
    /// 固定垂直标签栏卡片说明。
    pub workspace_vertical_tabs_pin_desc: &'static str,
    /// 垂直标签栏宽度卡片标题。
    pub workspace_vertical_tabs_width_title: &'static str,
    /// 标签悬停预览卡片标题。
    pub workspace_tab_hover_preview_title: &'static str,
    /// 标签悬停预览卡片说明。
    pub workspace_tab_hover_preview_desc: &'static str,
    /// 实时内容预览卡片标题。
    pub workspace_tab_live_preview_title: &'static str,
    /// 实时内容预览卡片说明。
    pub workspace_tab_live_preview_desc: &'static str,
    /// 启动时显示欢迎页卡片标题。
    pub workspace_show_welcome_title: &'static str,
    /// 启动时显示欢迎页卡片说明。
    pub workspace_show_welcome_desc: &'static str,
    /// 页面持久化策略卡片标题。
    pub workspace_persistence_title: &'static str,
    /// 页面持久化策略卡片说明。
    pub workspace_persistence_desc: &'static str,
    /// 当前预设方案卡片标题。
    pub shortcuts_active_preset_title: &'static str,
    /// 当前预设方案副标题模板（含 `{preset}`）。
    pub shortcuts_active_preset_desc_template: &'static str,
    /// 全部作用域下拉选项。
    pub shortcuts_all_scopes: &'static str,
    /// 按作用域与关键词筛选卡片标题。
    pub shortcuts_filter_title: &'static str,
    /// 命令与冲突计数模板（含 `{commands}` 与 `{conflicts}`）。
    pub shortcuts_filter_desc_template: &'static str,
    /// 快捷键搜索框占位符。
    pub shortcuts_search_placeholder: &'static str,
    /// 仅显示冲突卡片标题。
    pub shortcuts_conflicts_only_title: &'static str,
    /// 仅显示冲突卡片说明。
    pub shortcuts_conflicts_only_desc: &'static str,
    /// 导入导出与重置卡片标题。
    pub shortcuts_import_export_title: &'static str,
    /// 导入导出与重置默认说明。
    pub shortcuts_import_export_desc_default: &'static str,
    /// 导入 JSON 按钮。
    pub shortcuts_btn_import_json: &'static str,
    /// 导出 Markdown 按钮。
    pub shortcuts_btn_export_markdown: &'static str,
    /// 恢复默认按钮。
    pub shortcuts_btn_reset_defaults: &'static str,
    /// 命令快捷键绑定分区标题。
    pub shortcuts_section_bindings: &'static str,
    /// 无匹配快捷键空态标题。
    pub shortcuts_empty_title: &'static str,
    /// 无匹配快捷键空态说明。
    pub shortcuts_empty_desc: &'static str,
    /// 未绑定按键标签。
    pub shortcuts_unbound: &'static str,
    /// 冲突后缀模板（含 `{conflicts}`）。
    pub shortcuts_conflict_suffix_template: &'static str,
    /// 取消录制按钮。
    pub shortcuts_btn_cancel_recording: &'static str,
    /// 录制快捷键按钮。
    pub shortcuts_btn_record_binding: &'static str,
    /// 登录自启卡片标题。
    pub sys_launch_at_login_title: &'static str,
    /// 登录自启受支持说明。
    pub sys_launch_at_login_desc_supported: &'static str,
    /// 登录自启不支持说明。
    pub sys_launch_at_login_desc_unsupported: &'static str,
    /// 静默启动到托盘卡片标题。
    pub sys_start_minimized_title: &'static str,
    /// 静默托盘受支持说明。
    pub sys_start_minimized_desc_supported: &'static str,
    /// 静默托盘不支持说明。
    pub sys_start_minimized_desc_unsupported: &'static str,
    /// 重开欢迎页卡片标题。
    pub sys_reopen_welcome_title: &'static str,
    /// 重开欢迎页默认说明。
    pub sys_reopen_welcome_desc_default: &'static str,
    /// 打开欢迎页按钮。
    pub sys_btn_open_welcome: &'static str,
    /// 应用能力权限分区标题。
    pub sys_section_permissions: &'static str,
    /// 无已注册权限空态标题。
    pub sys_permissions_empty_title: &'static str,
    /// 无已注册权限空态说明。
    pub sys_permissions_empty_desc: &'static str,
    /// 权限更新时间后缀模板（含 `{desc}` 与 `{ts}`）。
    pub sys_permission_updated_template: &'static str,
    /// 权限审计记录卡片标题。
    pub sys_audit_trail_title: &'static str,
    /// 权限审计记录摘要模板（含 `{count}`、`{id}`、`{action}`、`{ts}`）。
    pub sys_audit_trail_desc_template: &'static str,
    /// 任务栏隐藏最近项目卡片标题。
    pub sys_hide_recent_taskbar_title: &'static str,
    /// 任务栏隐藏最近项目卡片说明。
    pub sys_hide_recent_taskbar_desc: &'static str,
    /// 导出报告脱敏本地路径卡片标题。
    pub sys_redact_paths_title: &'static str,
    /// 导出报告脱敏本地路径卡片说明。
    pub sys_redact_paths_desc: &'static str,
    /// 数据根模式：标准用户数据目录。
    pub storage_data_root_standard: &'static str,
    /// 数据根模式：便携模式。
    pub storage_data_root_portable: &'static str,
    /// 数据根模式：自定义目录。
    pub storage_data_root_custom: &'static str,
    /// 缓存目录卡片标题。
    pub storage_cache_dir_title: &'static str,
    /// 缓存目录默认说明。
    pub storage_cache_dir_desc_default: &'static str,
    /// 缓存目录输入框占位符。
    pub storage_cache_dir_placeholder: &'static str,
    /// 最大缓存上限卡片标题。
    pub storage_max_cache_title: &'static str,
    /// 缺失资源自动清理卡片标题。
    pub storage_auto_clean_title: &'static str,
    /// 缺失资源自动清理卡片说明。
    pub storage_auto_clean_desc: &'static str,
    /// 数据根模式卡片标题。
    pub storage_data_root_mode_title: &'static str,
    /// 数据根模式卡片说明。
    pub storage_data_root_mode_desc: &'static str,
    /// 自定义数据根路径卡片标题。
    pub storage_custom_root_title: &'static str,
    /// 自定义数据根路径默认说明。
    pub storage_custom_root_desc_default: &'static str,
    /// 自定义数据根路径输入框占位符。
    pub storage_custom_root_placeholder: &'static str,
    /// 切换并迁移按钮。
    pub storage_btn_switch_migrate: &'static str,
    pub storage_reset_section_title: &'static str,
    pub storage_reset_safe_title: &'static str,
    pub storage_reset_safe_desc: &'static str,
    pub storage_reset_safe_btn: &'static str,
    pub storage_reset_soft_title: &'static str,
    pub storage_reset_soft_desc: &'static str,
    pub storage_reset_soft_btn: &'static str,
    pub storage_reset_hard_title: &'static str,
    pub storage_reset_hard_desc: &'static str,
    pub storage_reset_hard_btn: &'static str,
    pub storage_reset_selected_title: &'static str,
    pub storage_reset_selected_empty_desc: &'static str,
    pub storage_reset_selected_count_suffix: &'static str,
    pub storage_reset_run_selected_btn: &'static str,
    pub storage_reset_tier_safe: &'static str,
    pub storage_reset_tier_preference: &'static str,
    pub storage_reset_tier_destructive: &'static str,
    pub storage_reset_requires_restart: &'static str,
    pub storage_reset_irreversible: &'static str,
    /// 声明式通用分节标题。
    pub section_general: &'static str,
    /// 声明式高级分节标题。
    pub section_advanced: &'static str,
}

impl SettingsStrings {
    /// 英文（`en-US`）静态文案表。
    pub const EN: Self = Self {
        settings_title: "Settings",
        search_placeholder: "Find a setting",
        search_no_results: "No matching settings found",
        search_results_title: "Search results",
        search_shortcut_footer_caption: "Use arrow keys to navigate",
        search_shortcut_popover_title: "Search shortcuts",
        search_shortcut_navigate: "Move selection",
        search_shortcut_open: "Open setting",
        search_shortcut_clear: "Clear search",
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
        language_title: "Language & Region",
        language_description: "Display language and regional formatting preferences",
        network_title: "Network & Proxy",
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
        backdrop_disabled_high_contrast: "Unavailable while High Contrast theme is active",
        backdrop_disabled_transparency_off: "Unavailable while system transparency effects are turned off",
        backdrop_disabled_unsupported_platform: "Not supported on the current platform",
        backdrop_mica: "Mica",
        backdrop_tabbed: "Mica Alt (Tabbed)",
        backdrop_acrylic: "Acrylic",
        backdrop_none: "None (Solid)",
        page_background_mode_label: "Page background mode",
        page_background_mode_description: "Choose whether content pages reveal the window background or use a solid surface; automatically falls back to solid in high contrast or when transparency is disabled",
        page_background_follow_window: "Follow window",
        page_background_solid: "Solid",
        typography_label: "Fonts & typography",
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
        appearance_section_theme_material: "Theme & material",
        appearance_section_details: "Interface & interaction details",
        outline_focus_label: "Outline & focus",
        outline_focus_description: "Adjust selection outline width, outset fit gap, and focus ring visibility",
        outline_primary_width_label: "Outline primary width",
        outline_primary_width_description: "Selection outline width (1.0–4.0 px); focus ring thickness scales proportionally",
        outline_light_focus_hint: "Light focus (0.75x)",
        outline_focus_ring_hint: "Focus ring",
        outline_outset_gap_label: "Outset fit gap",
        outline_outset_gap_description: "Space between element edge and outset outline (0.0–4.0 px)",
        outline_gap_flush_hint: "Flush",
        outline_preset_custom: "Custom",
        outline_primary_width_custom_label: "Custom outline width",
        outline_outset_gap_custom_label: "Custom outset gap",
        focus_visual_policy_label: "Focus ring visibility",
        focus_visual_policy_description: "Show high-contrast focus ring only on keyboard navigation or always (selection outline is unaffected)",
        focus_policy_auto: "Keyboard only (Auto)",
        focus_policy_always: "Always show",
        tab_width_mode_label: "Tab width mode",
        tab_width_mode_description: "Choose whether tabs size dynamically to their titles or keep a uniform fixed width",
        tab_width_mode_adaptive: "Adaptive",
        tab_width_mode_fixed: "Fixed width",
        tab_fixed_width_label: "Fixed tab width",
        tab_fixed_width_description: "Set the uniform width (100–280 dp) used for tabs in fixed width mode",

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
        background_none: "None",
        background_live_motion: "Live motion",
        background_layer_backdrop_title: "Window backdrop (Base layer)",
        background_layer_content_title: "Background content (Top layer)",
        background_content_kind_label: "Content type",
        background_source_label: "Source",
        background_source_custom: "Custom",
        background_live_motion_preset_label: "Preset",
        background_live_motion_preset_placeholder: "Pending preset",
        background_live_motion_sync_accent_label: "Sync accent color",
        background_live_motion_speed_label: "Motion speed",
        background_lm_preset_vector_field: "Precision Vector Field",
        background_lm_preset_neural_topology: "Neural Topology",
        background_lm_preset_latent_manifold: "Latent Manifold",
        background_lm_preset_attention_matrix: "Attention Matrix",
        background_lm_preset_dot_matrix: "Dot Matrix Wave",
        background_lm_preset_topo_contours: "Topo Contours",
        background_lm_preset_fluid_mesh: "Fluid Mesh",
        background_lm_preset_silk_ribbons: "Silk Ribbons",
        background_lm_preset_prism_facets: "Prism Facets",
        background_lm_preset_ambient_drift: "Ambient Drift",
        background_lm_density_label: "Density",
        background_lm_density_simple: "Simple",
        background_lm_density_medium: "Medium",
        background_lm_density_dense: "Dense",
        background_lm_density_ultra_dense: "Ultra dense",
        background_lm_tone_label: "Color tone",
        background_lm_tone_muted_accent: "Muted accent",
        background_lm_tone_editorial_dual: "Editorial dual",
        background_lm_tone_swiss_mono: "Swiss mono",
        background_lm_dimension_label: "Dimension",
        background_lm_dimension_2d: "2D",
        background_lm_dimension_3d: "3D",
        background_lm_rotate_3d_label: "3D rotation",
        background_lm_slow_unfocused_label: "Slow down when unfocused",
        background_lm_slow_unfocused_desc: "Keep smooth frame rate while slowing playback speed when unfocused, then smoothly resume on focus.",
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
        frame_pacing_label: "Frame rate pacing",
        frame_pacing_description: "Align steady rendering to display refresh with low-latency active interaction boost",
        frame_pacing_telemetry_label: "Detected display & pacing status",
        frame_pacing_display_refresh_label: "Monitor",
        frame_pacing_effective_cap_label: "Effective cap",
        frame_pacing_actual_present_label: "Present",
        frame_pacing_measured_fps_label: "Measured",
        frame_pacing_boost_active: "Interactive boost active",
        frame_pacing_boost_standby: "Steady pacing",
        frame_pacing_suspended: "Suspended (0 FPS)",
        frame_pacing_base_cap_label: "Standard & animation frame rate cap",
        frame_pacing_base_cap_description: "Limit steady rendering and animations; Match display tracks the current monitor automatically",
        frame_pacing_cap_match_display: "Match display refresh rate",
        frame_pacing_cap_unlimited: "Unlimited",
        frame_pacing_low_latency_label: "Low-latency active interaction",
        frame_pacing_low_latency_description: "Temporarily uncap or raise the frame rate during dragging, scrolling, held keys, and active hover changes without affecting blank-area idle hover",
        frame_pacing_interactive_cap_label: "Active interaction frequency cap",
        frame_pacing_interactive_cap_description: "Upper limit during active interaction (Unlimited by default); choose a cap to save power on integrated GPUs",
        frame_pacing_interactive_follow_prefix: "Follow input up to",
        frame_pacing_interactive_follow_suffix: "",
        frame_pacing_present_sync_label: "Present sync mode",
        frame_pacing_present_sync_description: "Controls Vulkan swapchain presentation and tear-free synchronization behavior",
        frame_pacing_sync_auto: "Auto (tear-free)",
        frame_pacing_sync_strict_vsync: "Strict VSync",
        frame_pacing_sync_low_latency_tearing: "Low latency (allow tearing)",
        frame_pacing_strict_vsync_notice_prefix: "Strict VSync is active: hardware VSync clamps the effective frame rate to your current monitor refresh rate (",
        frame_pacing_strict_vsync_notice_suffix: "), even when higher standard or interactive caps are configured.",
        frame_pacing_interactive_cap_disabled_reason: "Enable Low-Latency Interaction Boost first to configure the interactive cap",
        frame_pacing_immediate_unsupported_reason: "Unavailable because the current display pipeline does not support Immediate present mode",
        frame_pacing_unfocused_idle_label: "Unfocused idle frame rate",
        frame_pacing_unfocused_idle_description: "Optionally reduce rendering frame rate after the window stays unfocused and idle",
        frame_pacing_unfocused_keep_active: "No throttling (keep standard cap)",

        display_language_label: "Display language",
        language_follow_system: "Follow system",
        date_time_section_title: "Date & time format",
        date_time_preview_title: "Live preview",
        date_time_preview_date_label: "Date",
        date_time_preview_time_label: "Time",
        date_time_preview_full_label: "Full",
        date_time_preview_source_system: "Source: System regional format",
        date_time_preview_source_app: "Source: App display language",
        date_time_region_policy_label: "Regional format",
        date_time_region_policy_description: "Choose whether month names, weekdays, and system defaults follow the OS or app language",
        date_time_region_follow_system: "Follow system",
        date_time_region_follow_app: "Follow app language",
        date_time_date_format_label: "Date format",
        date_time_date_format_description: "Choose how calendar dates are formatted across the app",
        date_format_system: "Follow system",
        date_format_iso8601: "ISO 8601",
        date_format_ymd_slash: "Year / Month / Day",
        date_format_ymd_dot: "Year . Month . Day",
        date_format_mdy_slash: "Month / Day / Year",
        date_format_dmy_slash: "Day / Month / Year",
        date_format_dmy_dot: "Day . Month . Year",
        date_format_dmy_dash: "Day - Month - Year",
        date_format_localized_short: "Localized short",
        date_format_localized_medium: "Localized medium",
        date_format_localized_long: "Localized long",
        date_time_clock_format_label: "Time format",
        date_time_clock_format_description: "Choose between 24-hour and 12-hour clock display",
        clock_format_system: "Follow system",
        clock_format_24h: "24-hour",
        clock_format_12h: "12-hour",
        date_time_seconds_display_label: "Seconds display",
        date_time_seconds_display_description: "Show or hide seconds in formatted timestamps",
        seconds_display_system: "Follow system",
        seconds_display_show: "Show seconds",
        seconds_display_hide: "Hide seconds",

        animations_label: "Animations",
        animations_status_enabled: "Enabled",
        animations_status_off: "Off",
        animations_status_reduced_system: "Reduced by system preference",
        animations_status_reduced_on: "Reduced motion enabled",
        animation_speed_label: "Default animation speed",
        animation_speed_follow_default: "Follow default",
        reduced_motion_label: "Reduced motion",
        reduced_motion_system: "Follow system",
        reduced_motion_on: "Always on",
        reduced_motion_off: "Always off",
        motion_cat_movement_label: "Movement & transitions",
        motion_cat_surface_fade_label: "Fades & surface transitions",
        motion_cat_scrolling_label: "Smooth scrolling & inertia",
        motion_cat_decorative_label: "Decorative & ambient",
        motion_cat_decorative_subtitle: "Skeleton shimmer, loading spinners, icon micro-interactions, and ambient loops",
        motion_cat_layout_transition_label: "Layout & list transitions",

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
        network_download_section: "Download acceleration",
        network_download_mode_label: "Download thread mode",
        network_download_mode_desc: "Choose fixed threads or let the app adjust automatically based on network speed",
        network_download_mode_manual: "Manual fixed",
        network_download_mode_adaptive: "Smart adaptive (default)",
        network_download_manual_threads_label: "Download threads",
        network_download_manual_threads_desc: "Number of simultaneous connections used when downloading updates",
        network_download_adaptive_max_label: "Maximum thread limit",
        network_download_adaptive_max_desc: "Upper bound for automatic adjustment when downloading updates",
        network_download_adaptive_auto: "Auto (match device)",
        network_download_default_suffix: " (default)",
        network_btn_test_connectivity: "Connectivity check",
        network_connectivity_desc: "Verify reachability of the update server and proxy settings",
        network_connectivity_action: "Test now",
        network_connectivity_err_tls: "TLS/certificate verification failed. Check system clock, proxy, or network security settings.",
        network_connectivity_err_timeout: "Connection timed out. Check your network connection or try switching mirror sources.",
        network_connectivity_err_dns: "DNS lookup failed. Check your network connection, DNS, or proxy settings.",
        network_connectivity_err_refused: "Connection was refused by the server or proxy. Check proxy settings and try again.",
        network_connectivity_err_generic: "Network connection failed. Check your proxy settings or try another mirror source.",
        network_mirrors_section: "Accelerated mirror sources",
        network_mirrors_list_title: "Mirror sources",
        network_mirror_rule_default_prefix: "Mirror rule",
        network_mirror_routing_label: "Mirror routing policy",
        network_mirror_routing_desc: "Auto-select by region and latency, stay direct, or prefer mirrors",
        network_mirror_routing_auto: "Auto (Region & Speed)",
        network_mirror_routing_direct: "Direct only (Origin)",
        network_mirror_routing_mirror_first: "Mirror first",
        network_mirrors_empty: "No mirror rules configured. Add a preset, custom rule, or import rules.",
        network_mirrors_add_skeleton: "Add custom rule",
        network_mirrors_preset_placeholder: "Add from preset...",
        network_advanced_section: "Advanced settings / Profile management",
        network_advanced_desc: "Request timeout, shared network profile source, import and export",
        network_mirrors_probe_all: "Probe latency",
        network_mirrors_sort_latency: "Sort by latency",
        network_mirror_mode_prefix: "Prefix wrap",
        network_mirror_mode_host: "Host replace",
        network_mirror_mode_template: "Path template",
        network_mirror_name_label: "Rule name",
        network_mirror_name_placeholder: "e.g. GitHub Mirror",
        network_mirror_hosts_label: "Matching hosts",
        network_mirror_hosts_desc: "Comma-separated hosts or URL prefixes (supports *.domain)",
        network_mirror_hosts_placeholder: "github.com, raw.githubusercontent.com",
        network_mirror_target_label: "Target URL",
        network_mirror_template_label: "Path template",
        network_mirror_target_placeholder: "https://mirror.example.com/",
        network_mirror_template_placeholder: "https://mirror.example.com/{url}",
        network_mirror_template_hint: "Placeholders: {url}, {scheme}, {host}, {path}, {query}, {url_no_scheme}",
        network_mirror_preview_label: "Live rewrite preview",
        network_mirror_preview_unavailable: "Fill in a valid target or template to preview rewrite",
        network_mirror_preview_valid: "Valid",
        network_mirror_preview_invalid: "Invalid",
        network_mirror_undo_banner: "Mirror rule removed",
        network_mirror_undo_btn: "Undo",
        network_mirror_save_blocked: "Fix or disable invalid mirror rules before saving.",
        network_mirror_bypass_proxy: "Bypass proxy",
        network_mirror_fallback: "Fallback to origin",
        network_mirror_probe_one: "Probe",
        network_mirror_target_empty: "Target URL not set",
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
        updates_channel_preview: "Preview",
        updates_auto_check_label: "Automatically check for updates",
        updates_auto_download_label: "Automatically download updates",
        updates_auto_download_desc: "Download available updates silently in the background without interrupting your work",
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
        updates_delta_saved_label: "Saved",
        updates_stage_downloading_prefix: "Downloading",
        updates_multi_source_template: "Multi-source ({count}) · Main: {name}",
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
        prompts_loading_delay_label: "Loading placeholder delay",
        prompts_loading_delay_description: "Wait before showing loading spinners or skeletons to prevent flicker on fast operations",
        sidebar_reorder_insert_sep_above: "Insert Separator Above",
        sidebar_reorder_insert_sep_below: "Insert Separator Below",
        sidebar_reorder_move_into_new_group: "Move to New Group",
        sidebar_reorder_remove_from_group: "Remove from Group",
        sidebar_reorder_new_group: "New Group",
        sidebar_reorder_add_sep: "Add Separator",
        sidebar_reorder_rename_group: "Rename Group",
        sidebar_reorder_ungroup: "Ungroup",
        sidebar_reorder_delete_sep: "Delete Separator",
        sidebar_reorder_reset_default: "Reset to Default Order",
        sidebar_reorder_default_group_title: "New Group",
        workspace_title: "Workspace",
        input_and_search_title: "Input & Search",
        shortcuts_title: "Shortcuts",
        storage_title: "Storage",
        diagnostics_title: "Diagnostics",
        mcp_title: "MCP",
        system_and_permissions_title: "System & Permissions",
        header_unsaved_badge: "Unsaved",
        header_btn_import: "Import",
        header_btn_export: "Export",
        header_btn_reset_page: "Reset page",
        header_btn_reset_all: "Reset all",
        backup_reset_section_title: "Backup and reset",
        backup_import_title: "Import settings",
        backup_import_desc: "Load and apply settings from an exported configuration file.",
        backup_export_title: "Export settings",
        backup_export_desc: "Save a redacted snapshot of current settings for backup or sharing.",
        backup_reset_all_title: "Reset all settings",
        backup_reset_all_desc: "Restore every settings module to its default values after confirmation.",
        declarative_settings_count_template: "{count} setting(s)",
        declarative_reset_to_default: "Reset to default",
        declarative_record_shortcut: "Record shortcut",
        soft_restart_badge_required: "Restart required",
        soft_restart_badge_deferred: "Restart deferred",
        soft_restart_badge_applied: "Applied",
        soft_restart_summary_single_required: "{title} ({change}) requires a restart to take effect.",
        soft_restart_summary_multi_required: "{count} settings require a restart to take effect.",
        soft_restart_summary_single_deferred: "{title} ({change}) will apply on next restart.",
        soft_restart_summary_multi_deferred: "{count} pending changes will apply on next restart.",
        soft_restart_summary_applied: "Restart changes have been applied.",
        soft_restart_detail_row_template: "{title}: {change}",
        soft_restart_btn_show_details: "Details",
        soft_restart_btn_hide_details: "Hide details",
        soft_restart_btn_revert: "Revert changes",
        soft_restart_btn_later: "Later",
        soft_restart_btn_restart_now: "Restart now",
        soft_restart_btn_dismiss: "Dismiss",
        soft_restart_value_empty: "(empty)",
        dialog_btn_cancel: "Cancel",
        dialog_btn_ok: "OK",
        dialog_unknown_fields_title: "Unrecognized settings preserved",
        dialog_unknown_fields_message: "Found {count} unrecognized setting(s) ({preview}). They will be preserved untouched when saving.",
        dialog_unknown_fields_cancel: "Keep and continue",
        dialog_reset_domain_title: "Reset {domain} settings?",
        dialog_reset_domain_message: "Restore all settings on this page to their default values. Other pages will not be affected.",
        dialog_reset_all_title: "Reset all settings?",
        dialog_reset_all_message: "Restore all settings to their default values. Custom overrides across all pages will be cleared.",
        dialog_mcp_ui_control_title: "Enable MCP UI control?",
        dialog_mcp_ui_control_message: "Connected MCP clients will be able to trigger pointer clicks, keyboard input, and window captures.",
        dialog_mcp_ui_control_confirm: "Enable UI control",
        dialog_mcp_remote_title: "Enable cross-device MCP access?",
        dialog_mcp_remote_message: "The MCP HTTP endpoint will listen on a network interface with bearer token authentication enforced.",
        dialog_mcp_remote_confirm: "Enable remote access",
        dialog_shortcuts_conflict_title: "Reassign conflicting shortcut?",
        dialog_shortcuts_conflict_message: "{chord} is currently assigned to {conflicting}. Reassigning it to {command} will remove the existing binding.",
        dialog_shortcuts_conflict_confirm: "Reassign shortcut",
        dialog_shortcuts_reset_title: "Reset shortcuts to defaults?",
        dialog_shortcuts_reset_message: "All custom keybindings will be cleared and restored to the active preset defaults.",
        dialog_shortcuts_reset_confirm: "Reset shortcuts",
        dialog_storage_migration_title: "Confirm data root change?",
        dialog_storage_migration_existing_message: "Target location ({target}) already contains {count} existing item(s). Confirming switches the data root and requires a soft restart.",
        dialog_storage_migration_empty_message: "Switch the data root to {target} and migrate current data on the next soft restart.",
        dialog_storage_migration_confirm: "Confirm switch",
        mcp_transport_disabled: "Disabled",
        mcp_transport_stdio_only: "Stdio IPC only",
        mcp_transport_loopback_http: "Loopback HTTP (127.0.0.1)",
        mcp_transport_cross_device_http: "Cross-device HTTP",
        mcp_status_running_badge: "Running",
        mcp_status_stopped_badge: "Stopped",
        mcp_status_running_template: "Running · {endpoint} ({sessions} active session(s))",
        mcp_status_stopped_default: "MCP service is stopped",
        mcp_enable_title: "Enable MCP service",
        mcp_stdio_title: "Stdio IPC channel",
        mcp_stdio_desc: "Allow local child-process clients to communicate over standard I/O",
        mcp_transport_title: "Transport mode",
        mcp_transport_desc: "Loopback HTTP is local-only; Cross-device HTTP requires explicit confirmation",
        mcp_bind_host_port_title: "Bind host & port",
        mcp_token_title: "Require bearer token on loopback",
        mcp_token_empty_hint: "Token will be generated on start",
        mcp_token_preview_template: "Token preview: {preview}",
        mcp_btn_rotate_token: "Rotate token",
        mcp_allowlist_title: "Allowed Hosts & Origins",
        mcp_allowlist_summary_template: "{hosts} host(s), {origins} origin(s)",
        mcp_allowed_hosts_placeholder: "Allowed hosts (CSV)",
        mcp_allowed_origins_placeholder: "Allowed origins (CSV)",
        mcp_cap_read_only_title: "Read-only capability",
        mcp_cap_read_only_desc: "Allow MCP clients to inspect application state and read-only queries",
        mcp_cap_write_title: "Write capability",
        mcp_cap_write_desc: "Allow MCP clients to create, modify, or remove application data",
        mcp_cap_ui_control_title: "UI control capability",
        mcp_cap_ui_control_desc: "Allow pointer clicks, typing, and window captures (disabled by default; requires confirmation)",
        mcp_cap_admin_title: "Admin capability",
        mcp_cap_admin_desc: "Allow administrative commands and diagnostic injectors (disabled by default)",
        diag_log_level_error: "Error",
        diag_log_level_warn: "Warn",
        diag_log_level_info: "Info",
        diag_log_level_debug: "Debug",
        diag_log_level_trace: "Trace",
        diag_perf_tier_power_saver: "Power Saver",
        diag_perf_tier_balanced: "Balanced",
        diag_perf_tier_performance: "Performance",
        diag_health_healthy: "Healthy",
        diag_health_degraded: "Degraded",
        diag_health_critical: "Critical",
        diag_perf_gate_title: "Performance status & target tier",
        diag_perf_summary_template: "Status: {status} · P95 {p95} ms · {mem} MiB",
        diag_log_level_title: "Runtime log level",
        diag_log_level_desc: "Adjust verbosity for runtime diagnostic logs",
        diag_log_to_file_title: "Write logs to file",
        diag_log_to_file_desc_default: "Persist diagnostic logs locally",
        diag_log_dir_template: "Log directory: {dir}",
        diag_btn_open_log_dir: "Open log directory",
        diag_devtools_title: "In-app DevTools console",
        diag_devtools_desc: "Enable the integrated DevTools inspector and console window",
        diag_btn_open_console: "Open console",
        diag_telemetry_title: "Anonymous diagnostics telemetry",
        diag_telemetry_desc: "Share anonymized crash and performance counters (disabled by default)",
        diag_bundle_title: "Offline redacted diagnostic bundle",
        diag_bundle_desc_default: "Generate an offline bundle with local paths and tokens redacted",
        diag_btn_export_bundle: "Export bundle",
        diag_btn_exporting_bundle: "Exporting...",
        input_context_menu_compact: "Compact",
        input_context_menu_full: "Full",
        input_shuangpin_microsoft: "Microsoft",
        input_shuangpin_xiaohe: "Xiaohe",
        input_shuangpin_ziranma: "Ziranma",
        input_shuangpin_sogou: "Sogou",
        input_shuangpin_smart_abc: "Smart ABC",
        input_shuangpin_ziguang: "Ziguang",
        input_wheel_multiplier_title: "Wheel scroll multiplier",
        input_drag_threshold_title: "Mouse drag debounce threshold",
        drag_guard_enabled_title: "Accidental drag protection",
        drag_guard_enabled_desc: "Prevent accidental moves or drops from quick flicks while keeping self-drop and Esc cancel active",
        drag_guard_preset_title: "Drag guard preset",
        drag_guard_preset_desc: "Choose sensitivity preset (turning protection off preserves your current preset and tuned values)",
        drag_guard_preset_relaxed: "Relaxed",
        drag_guard_preset_standard: "Standard",
        drag_guard_preset_strict: "Strict",
        drag_guard_advanced_title: "Advanced drag guard parameters",
        drag_guard_advanced_desc: "Fine-tune drag start distance, intent duration, target dwell, and origin cancel radius",
        drag_guard_start_dp_title: "Drag start threshold",
        drag_guard_min_intent_ms_title: "Intent arming duration",
        drag_guard_mutating_dwell_ms_title: "Mutating target dwell",
        drag_guard_mutating_chain_dwell_ms_title: "Chained mutating dwell",
        drag_guard_destructive_hold_ms_title: "Destructive target hold",
        drag_guard_origin_cancel_radius_dp_title: "Origin cancel radius",
        drag_guard_reset_default_title: "Reset drag guard to defaults",
        drag_guard_reset_default_action: "Reset",
        input_click_cooldown_title: "Single-click accidental cooldown",
        input_click_cooldown_disabled: "Disabled (0 ms)",
        input_click_cooldown_off: "Off",
        input_context_menu_title: "Default context menu mode",
        input_context_menu_desc: "Choose compact modern menus or full classic context menus",
        input_dropdown_footer_title: "Dropdown shortcut hint footer",
        input_dropdown_footer_desc: "Display keyboard navigation hints at the bottom of input dropdowns",
        input_quanpin_title: "Quanpin search matching",
        input_quanpin_desc: "Match Chinese setting titles and keywords using full Pinyin",
        input_shuangpin_title: "Shuangpin search matching",
        input_shuangpin_desc: "Match Chinese setting items using double-pinyin keystrokes",
        input_shuangpin_scheme_title: "Shuangpin keyboard scheme",
        input_shuangpin_scheme_desc: "Select one of the 6 supported Shuangpin layouts for settings search",
        input_initials_title: "Pinyin initials matching",
        input_initials_desc: "Match Chinese setting names by their Pinyin first letters",
        workspace_persistence_restore_all: "Restore all tabs",
        workspace_persistence_pinned_only: "Pinned tabs only",
        workspace_persistence_clean_start: "Clean start",
        workspace_restore_session_title: "Restore previous session",
        workspace_restore_session_desc: "Reopen tabs and windows from your previous session on startup",
        workspace_confirm_multi_close_title: "Confirm before closing multiple tabs",
        workspace_confirm_multi_close_desc: "Ask for confirmation when closing a window with multiple open tabs",
        workspace_recent_tabs_title: "Recently closed tab limit",
        workspace_recent_tabs_desc_template: "Keep up to {count} recently closed tabs",
        workspace_recent_tabs_option_template: "{count} tabs",
        workspace_tab_min_width_title: "Tab minimum width",
        workspace_tab_max_width_title: "Tab maximum width",
        workspace_vertical_tabs_title: "Vertical tabs",
        workspace_vertical_tabs_desc: "Place open tabs in a collapsible side rail",
        workspace_vertical_tabs_pin_title: "Pin vertical tab rail",
        workspace_vertical_tabs_pin_desc: "Keep the vertical tab rail expanded instead of auto-collapsing",
        workspace_vertical_tabs_width_title: "Vertical tab rail width",
        workspace_tab_hover_preview_title: "Tab hover preview",
        workspace_tab_hover_preview_desc: "Show a summary card when hovering over inactive tabs",
        workspace_tab_live_preview_title: "Live content preview",
        workspace_tab_live_preview_desc: "Render live content thumbnails inside tab hover cards",
        workspace_show_welcome_title: "Show welcome page on startup",
        workspace_show_welcome_desc: "Open the onboarding welcome overview when launching a fresh workspace",
        workspace_persistence_title: "Page persistence policy",
        workspace_persistence_desc: "Control how open pages are restored between launches",
        shortcuts_active_preset_title: "Active preset",
        shortcuts_active_preset_desc_template: "Preset: {preset}",
        shortcuts_all_scopes: "All scopes",
        shortcuts_filter_title: "Filter by scope & keyword",
        shortcuts_filter_desc_template: "{commands} command(s), {conflicts} conflict(s)",
        shortcuts_search_placeholder: "Search command or shortcut",
        shortcuts_conflicts_only_title: "Show conflicts only",
        shortcuts_conflicts_only_desc: "Filter the binding list to commands that share a conflicting chord in the same scope",
        shortcuts_import_export_title: "Import, export & reset",
        shortcuts_import_export_desc_default: "Import JSON overrides, export Markdown cheatsheet, or restore defaults",
        shortcuts_btn_import_json: "Import JSON",
        shortcuts_btn_export_markdown: "Export Markdown",
        shortcuts_btn_reset_defaults: "Reset defaults",
        shortcuts_section_bindings: "Command bindings",
        shortcuts_empty_title: "No matching shortcuts",
        shortcuts_empty_desc: "Adjust the scope filter or keyword query to view available command bindings.",
        shortcuts_unbound: "Unbound",
        shortcuts_conflict_suffix_template: "(conflict: {conflicts})",
        shortcuts_btn_cancel_recording: "Cancel recording",
        shortcuts_btn_record_binding: "Record binding",
        sys_launch_at_login_title: "Launch at login",
        sys_launch_at_login_desc_supported: "Automatically start the application when signing in",
        sys_launch_at_login_desc_unsupported: "Autostart integration is unavailable on this platform",
        sys_start_minimized_title: "Start minimized to tray",
        sys_start_minimized_desc_supported: "Launch quietly into the system tray without opening the main window",
        sys_start_minimized_desc_unsupported: "System tray integration is unavailable on this platform",
        sys_reopen_welcome_title: "Reopen welcome page",
        sys_reopen_welcome_desc_default: "Show the onboarding welcome overview again",
        sys_btn_open_welcome: "Open welcome page",
        sys_section_permissions: "Application capability permissions",
        sys_permissions_empty_title: "No capability permissions registered",
        sys_permissions_empty_desc: "Application capability permissions will appear here once registered by the host.",
        sys_permission_updated_template: "{desc} · Updated {ts}",
        sys_audit_trail_title: "Permission audit trail",
        sys_audit_trail_desc_template: "{count} record(s) · Latest: {id} {action} at {ts}",
        sys_hide_recent_taskbar_title: "Hide recent items in taskbar",
        sys_hide_recent_taskbar_desc: "Prevent recent workspaces and documents from appearing in OS jump lists",
        sys_redact_paths_title: "Redact local paths in exported reports",
        sys_redact_paths_desc: "Replace user home directories and local file paths with placeholders in exported reports",
        storage_data_root_standard: "Standard user data",
        storage_data_root_portable: "Portable (beside executable)",
        storage_data_root_custom: "Custom directory",
        storage_cache_dir_title: "Cache directory",
        storage_cache_dir_desc_default: "Default application cache directory",
        storage_cache_dir_placeholder: "Default cache folder",
        storage_max_cache_title: "Maximum cache size",
        storage_auto_clean_title: "Auto-clean missing assets",
        storage_auto_clean_desc: "Automatically prune orphaned cache entries when source files are removed",
        storage_data_root_mode_title: "Data root mode",
        storage_data_root_mode_desc: "Switching the data root prompts for migration confirmation and requires a soft restart",
        storage_custom_root_title: "Custom data root path",
        storage_custom_root_desc_default: "Specify a custom folder path before switching to Custom data root mode",
        storage_custom_root_placeholder: "/path/to/data-root",
        storage_btn_switch_migrate: "Switch & migrate",
        storage_reset_section_title: "Reset & Cleanup",
        storage_reset_safe_title: "Safe Cache Cleanup",
        storage_reset_safe_desc: "Clear rebuildable caches without touching preferences or user data.",
        storage_reset_safe_btn: "Run Safe",
        storage_reset_soft_title: "Soft Reset",
        storage_reset_soft_desc: "Clear safe caches and restore preference state (excludes destructive data and dedicated controls).",
        storage_reset_soft_btn: "Soft Reset",
        storage_reset_hard_title: "Hard Reset",
        storage_reset_hard_desc: "Reset all default-selected targets (protected dedicated controls remain excluded unless explicitly checked).",
        storage_reset_hard_btn: "Hard Reset",
        storage_reset_selected_title: "Selected Targets",
        storage_reset_selected_empty_desc: "Select one or more targets below to run a custom cleanup.",
        storage_reset_selected_count_suffix: "target(s) selected for cleanup.",
        storage_reset_run_selected_btn: "Run Selected",
        storage_reset_tier_safe: "Safe Cache",
        storage_reset_tier_preference: "Preference State",
        storage_reset_tier_destructive: "Destructive Data",
        storage_reset_requires_restart: "Requires restart",
        storage_reset_irreversible: "Irreversible",
        section_general: "General",
        section_advanced: "Advanced",
    };

    /// 简体中文（`zh-CN`）静态文案表。
    pub const ZH: Self = Self {
        settings_title: "设置",
        search_placeholder: "查找设置",
        search_no_results: "未找到匹配的设置项",
        search_results_title: "搜索结果",
        search_shortcut_footer_caption: "使用方向键切换结果",
        search_shortcut_popover_title: "搜索快捷键",
        search_shortcut_navigate: "切换选中项",
        search_shortcut_open: "打开设置项",
        search_shortcut_clear: "清空搜索",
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
        language_title: "语言与区域",
        language_description: "界面显示语言与区域格式偏好",
        network_title: "网络与代理",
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
        backdrop_disabled_high_contrast: "高对比度主题启用时不可用",
        backdrop_disabled_transparency_off: "系统透明效果已关闭时不可用",
        backdrop_disabled_unsupported_platform: "当前平台不支持此窗口后景材质",
        backdrop_mica: "云母 (Mica)",
        backdrop_tabbed: "云母替代 (Tabbed)",
        backdrop_acrylic: "亚克力 (Acrylic)",
        backdrop_none: "无（纯色）",
        page_background_mode_label: "页面背景模式",
        page_background_mode_description: "控制各内容页面是透出窗口背景还是使用纯色底板；在高对比度或关闭透明材质时自动回退纯色",
        page_background_follow_window: "跟随窗口",
        page_background_solid: "纯色",
        typography_label: "字体与排版",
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
        appearance_section_theme_material: "主题与材质",
        appearance_section_details: "界面与交互细节",
        outline_focus_label: "外框与焦点",
        outline_focus_description: "调节选中外框主宽度、外扩贴合间距与焦点环显示策略",
        outline_primary_width_label: "外框主宽度",
        outline_primary_width_description: "控制选中外框主宽度（1.0–4.0 px），焦点环线宽同步按比例缩放",
        outline_light_focus_hint: "轻焦点 (0.75x)",
        outline_focus_ring_hint: "焦点环",
        outline_outset_gap_label: "外扩贴合间距",
        outline_outset_gap_description: "控制外框相对内层控件边界的外扩贴合间距（0.0–4.0 px）",
        outline_gap_flush_hint: "紧贴",
        outline_preset_custom: "自定义",
        outline_primary_width_custom_label: "自定义外框宽度",
        outline_outset_gap_custom_label: "自定义外扩间距",
        focus_visual_policy_label: "焦点显示策略",
        focus_visual_policy_description: "选择高对比双层焦点环仅在键盘导航时显现，或聚焦时始终显示（不影响选中外框）",
        focus_policy_auto: "仅键盘触发",
        focus_policy_always: "始终显示",
        tab_width_mode_label: "标签宽度模式",
        tab_width_mode_description: "选择标签按标题长度自适应排布，或统一使用固定宽度",
        tab_width_mode_adaptive: "自适应",
        tab_width_mode_fixed: "固定宽度",
        tab_fixed_width_label: "固定标签宽度",
        tab_fixed_width_description: "设置固定宽度模式下单个标签的统一宽度（100–280 dp）",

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
        background_none: "无",
        background_live_motion: "实时动效",
        background_layer_backdrop_title: "窗口后景材质（底层）",
        background_layer_content_title: "背景内容（上层）",
        background_content_kind_label: "内容类型",
        background_source_label: "来源",
        background_source_custom: "自定义",
        background_live_motion_preset_label: "预设效果",
        background_live_motion_preset_placeholder: "待接入预设",
        background_live_motion_sync_accent_label: "同步主题强调色",
        background_live_motion_speed_label: "动效速率",
        background_lm_preset_vector_field: "精密向量场",
        background_lm_preset_neural_topology: "神经张量拓扑",
        background_lm_preset_latent_manifold: "潜空间点云",
        background_lm_preset_attention_matrix: "注意力微阵",
        background_lm_preset_dot_matrix: "点阵波场",
        background_lm_preset_topo_contours: "等高线波纹",
        background_lm_preset_fluid_mesh: "流体色域",
        background_lm_preset_silk_ribbons: "丝绸波浪",
        background_lm_preset_prism_facets: "棱镜折射",
        background_lm_preset_ambient_drift: "微尘景深",
        background_lm_density_label: "画面密度",
        background_lm_density_simple: "简洁",
        background_lm_density_medium: "适中",
        background_lm_density_dense: "精密",
        background_lm_density_ultra_dense: "极密",
        background_lm_tone_label: "色调模式",
        background_lm_tone_muted_accent: "克制强调",
        background_lm_tone_editorial_dual: "钛金冷暖",
        background_lm_tone_swiss_mono: "瑞士银灰",
        background_lm_dimension_label: "渲染维度",
        background_lm_dimension_2d: "2D",
        background_lm_dimension_3d: "3D",
        background_lm_rotate_3d_label: "3D 旋转",
        background_lm_slow_unfocused_label: "失焦时放慢速度",
        background_lm_slow_unfocused_desc: "窗口失焦时保持流畅帧率并平滑放慢播放速度，重新聚焦时平滑恢复。",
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
        frame_pacing_label: "帧率与呈现调度",
        frame_pacing_description: "默认对齐当前显示器刷新率，并在主动拖拽或滚轮交互期间启用低延迟预算",
        frame_pacing_telemetry_label: "显示器探测与实时调度状态",
        frame_pacing_display_refresh_label: "显示器刷新率",
        frame_pacing_effective_cap_label: "当前生效上限",
        frame_pacing_actual_present_label: "实际呈现模式",
        frame_pacing_measured_fps_label: "实测呈现",
        frame_pacing_boost_active: "交互加速中",
        frame_pacing_boost_standby: "常规节拍",
        frame_pacing_suspended: "已挂起（0 FPS）",
        frame_pacing_base_cap_label: "常规与动画帧率上限",
        frame_pacing_base_cap_description: "控制常规渲染与连续动画上限；对齐显示器会自动跟随窗口所在屏幕刷新率",
        frame_pacing_cap_match_display: "对齐显示器刷新率",
        frame_pacing_cap_unlimited: "无上限",
        frame_pacing_low_latency_label: "主动交互低延迟加速",
        frame_pacing_low_latency_description: "在拖拽、滚轮缩放、长按按键与有效悬停变化期间自动启用低延迟预算，空白区空晃不触发",
        frame_pacing_interactive_cap_label: "主动交互频率上限",
        frame_pacing_interactive_cap_description: "主动交互期间的最高帧率（默认无上限），也可按需设为有界上限以降低功耗",
        frame_pacing_interactive_follow_prefix: "跟随输入（上限",
        frame_pacing_interactive_follow_suffix: "）",
        frame_pacing_present_sync_label: "呈现同步模式",
        frame_pacing_present_sync_description: "控制交换链呈现模式与防撕裂同步策略，切换后将于下一帧平滑生效",
        frame_pacing_sync_auto: "自动（无撕裂）",
        frame_pacing_sync_strict_vsync: "严格 VSync",
        frame_pacing_sync_low_latency_tearing: "低延迟（允许撕裂）",
        frame_pacing_strict_vsync_notice_prefix: "当前已启用严格 VSync：硬件垂直同步会将有效帧率钳制为不超过当前显示器刷新率（",
        frame_pacing_strict_vsync_notice_suffix: "），即使配置了更高的常规或主动交互上限。",
        frame_pacing_interactive_cap_disabled_reason: "请先开启「主动交互低延迟」，再配置交互频率上限",
        frame_pacing_immediate_unsupported_reason: "当前显示管线不支持 Immediate 立即呈现模式",
        frame_pacing_unfocused_idle_label: "后台失焦降帧策略",
        frame_pacing_unfocused_idle_description: "窗口失去焦点并超过空闲宽限期后，可选降低渲染帧率以进一步节能",
        frame_pacing_unfocused_keep_active: "不降帧（保持常规上限）",

        display_language_label: "显示语言",
        language_follow_system: "跟随系统",
        date_time_section_title: "日期与时间格式",
        date_time_preview_title: "实时预览",
        date_time_preview_date_label: "日期",
        date_time_preview_time_label: "时间",
        date_time_preview_full_label: "完整",
        date_time_preview_source_system: "来源：跟随系统区域格式",
        date_time_preview_source_app: "来源：跟随应用显示语言",
        date_time_region_policy_label: "区域格式策略",
        date_time_region_policy_description: "决定月份名、星期名、上下午标签及「跟随系统」选项的解析来源",
        date_time_region_follow_system: "跟随系统",
        date_time_region_follow_app: "跟随应用语言",
        date_time_date_format_label: "日期格式",
        date_time_date_format_description: "选择应用内公历日期的显示格式预设",
        date_format_system: "跟随系统",
        date_format_iso8601: "ISO 8601",
        date_format_ymd_slash: "年/月/日",
        date_format_ymd_dot: "年.月.日",
        date_format_mdy_slash: "月/日/年",
        date_format_dmy_slash: "日/月/年",
        date_format_dmy_dot: "日.月.年",
        date_format_dmy_dash: "日-月-年",
        date_format_localized_short: "本地化短日期",
        date_format_localized_medium: "本地化中日期",
        date_format_localized_long: "本地化长日期",
        date_time_clock_format_label: "时间制式",
        date_time_clock_format_description: "切换 24 小时制或 12 小时制时间显示",
        clock_format_system: "跟随系统",
        clock_format_24h: "24 小时制",
        clock_format_12h: "12 小时制",
        date_time_seconds_display_label: "秒数显示",
        date_time_seconds_display_description: "控制在常规时间显示中是否包含秒数",
        seconds_display_system: "跟随系统",
        seconds_display_show: "显示秒数",
        seconds_display_hide: "隐藏秒数",

        animations_label: "动画",
        animations_status_enabled: "已开启",
        animations_status_off: "已关闭",
        animations_status_reduced_system: "已按系统偏好减弱动效",
        animations_status_reduced_on: "已开启减弱动态效果",
        animation_speed_label: "默认动画速度",
        animation_speed_follow_default: "跟随默认",
        reduced_motion_label: "减弱动态效果",
        reduced_motion_system: "跟随系统",
        reduced_motion_on: "始终开启",
        reduced_motion_off: "始终关闭",
        motion_cat_movement_label: "移动与转场动画",
        motion_cat_surface_fade_label: "显隐与材质过渡",
        motion_cat_scrolling_label: "平滑滚动与惯性",
        motion_cat_decorative_label: "装饰与循环动效",
        motion_cat_decorative_subtitle: "骨架屏扫光、加载环、图标悬停微动效与循环装饰动效",
        motion_cat_layout_transition_label: "布局与列表过渡",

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
        network_download_section: "下载加速",
        network_download_mode_label: "下载线程模式",
        network_download_mode_desc: "选择固定线程数，或根据网络状况自动调节下载速度",
        network_download_mode_manual: "手动固定",
        network_download_mode_adaptive: "智能自适应（默认）",
        network_download_manual_threads_label: "下载线程数",
        network_download_manual_threads_desc: "下载更新时同时使用的连接数量",
        network_download_adaptive_max_label: "最大线程上限",
        network_download_adaptive_max_desc: "智能自适应调节时允许使用的最高线程数",
        network_download_adaptive_auto: "自动（按设备自适应）",
        network_download_default_suffix: "（默认）",
        network_btn_test_connectivity: "连通性自检",
        network_connectivity_desc: "检测更新服务器与当前代理配置的连通状态",
        network_connectivity_action: "立即检测",
        network_connectivity_err_tls: "TLS/证书校验失败，请检查系统时间、代理或网络安全设置。",
        network_connectivity_err_timeout: "连接超时，请检查网络连接或尝试切换镜像源。",
        network_connectivity_err_dns: "DNS 解析失败，请检查网络连接、DNS 或代理设置。",
        network_connectivity_err_refused: "连接被服务器或代理拒绝，请检查代理设置后重试。",
        network_connectivity_err_generic: "网络连接失败，请检查代理设置或尝试切换其他镜像源。",
        network_mirrors_section: "加速镜像源",
        network_mirrors_list_title: "镜像源列表",
        network_mirror_rule_default_prefix: "镜像规则",
        network_mirror_routing_label: "镜像路由策略",
        network_mirror_routing_desc: "控制下载时按区域与测速自动优选、仅直连原站或始终优先镜像",
        network_mirror_routing_auto: "自动（区域与测速）",
        network_mirror_routing_direct: "仅直连原站",
        network_mirror_routing_mirror_first: "镜像优先",
        network_mirrors_empty: "尚未配置加速镜像源，可从预设添加、创建自定义规则或导入规则。",
        network_mirrors_add_skeleton: "添加自定义规则",
        network_mirrors_preset_placeholder: "选择预设镜像…",
        network_advanced_section: "高级设置 / 档案管理",
        network_advanced_desc: "请求超时、共享网络档案来源与导入/导出",
        network_mirrors_probe_all: "手动测速",
        network_mirrors_sort_latency: "按延迟排序",
        network_mirror_mode_prefix: "前缀包裹",
        network_mirror_mode_host: "域名替换",
        network_mirror_mode_template: "路径模板",
        network_mirror_name_label: "规则名称",
        network_mirror_name_placeholder: "例如：GitHub 镜像",
        network_mirror_hosts_label: "匹配域名",
        network_mirror_hosts_desc: "逗号分隔的源站域名或 URL 前缀（支持 *.domain 通配）",
        network_mirror_hosts_placeholder: "github.com, raw.githubusercontent.com",
        network_mirror_target_label: "目标地址",
        network_mirror_template_label: "路径模板",
        network_mirror_target_placeholder: "https://mirror.example.com/",
        network_mirror_template_placeholder: "https://mirror.example.com/{url}",
        network_mirror_template_hint: "支持占位符：{url}、{scheme}、{host}、{path}、{query}、{url_no_scheme}",
        network_mirror_preview_label: "实时重写预览",
        network_mirror_preview_unavailable: "填写有效目标地址或模板后即可实时预览重写结果",
        network_mirror_preview_valid: "有效",
        network_mirror_preview_invalid: "无效",
        network_mirror_undo_banner: "已删除镜像规则",
        network_mirror_undo_btn: "撤销恢复",
        network_mirror_save_blocked: "请先修正或禁用存在校验错误的镜像规则后再保存。",
        network_mirror_bypass_proxy: "镜像绕过代理",
        network_mirror_fallback: "失败回退原站",
        network_mirror_probe_one: "测速",
        network_mirror_target_empty: "未填写目标镜像地址",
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
        updates_channel_preview: "预览版 (Preview)",
        updates_auto_check_label: "自动检查更新",
        updates_auto_download_label: "自动下载更新",
        updates_auto_download_desc: "发现新版本后在后台静默下载并暂存，不打断当前工作",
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
        updates_delta_saved_label: "增量省流",
        updates_stage_downloading_prefix: "正在下载",
        updates_multi_source_template: "多源并发（{count} 个源）· 主: {name}",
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
        prompts_loading_delay_label: "加载占位延迟",
        prompts_loading_delay_description: "显示加载指示器或骨架屏前的静默等待时间，避免快速操作闪烁",
        sidebar_reorder_insert_sep_above: "在上方插入分隔线",
        sidebar_reorder_insert_sep_below: "在下方插入分隔线",
        sidebar_reorder_move_into_new_group: "移入新建分组",
        sidebar_reorder_remove_from_group: "移出分组",
        sidebar_reorder_new_group: "新建分组",
        sidebar_reorder_add_sep: "新增分隔线",
        sidebar_reorder_rename_group: "重命名分组",
        sidebar_reorder_ungroup: "解散分组",
        sidebar_reorder_delete_sep: "删除分隔线",
        sidebar_reorder_reset_default: "恢复默认排序",
        sidebar_reorder_default_group_title: "新建分组",
        workspace_title: "工作区",
        input_and_search_title: "输入与搜索",
        shortcuts_title: "快捷键",
        storage_title: "存储与缓存",
        diagnostics_title: "诊断与性能",
        mcp_title: "MCP 服务",
        system_and_permissions_title: "系统集成与权限",
        header_unsaved_badge: "未保存",
        header_btn_import: "导入",
        header_btn_export: "导出",
        header_btn_reset_page: "重置本页",
        header_btn_reset_all: "全部重置",
        backup_reset_section_title: "配置备份与重置",
        backup_import_title: "导入配置",
        backup_import_desc: "从已导出的配置文件加载并应用设置。",
        backup_export_title: "导出配置",
        backup_export_desc: "保存当前设置的脱敏快照，用于备份或迁移。",
        backup_reset_all_title: "重置全部设置",
        backup_reset_all_desc: "二次确认后将全部设置模块恢复为默认值。",
        declarative_settings_count_template: "{count} 项设置",
        declarative_reset_to_default: "恢复默认值",
        declarative_record_shortcut: "录制快捷键",
        soft_restart_badge_required: "需要重启",
        soft_restart_badge_deferred: "已延后重启",
        soft_restart_badge_applied: "已生效",
        soft_restart_summary_single_required: "{title}（{change}）将在重启后生效。",
        soft_restart_summary_multi_required: "{count} 项设置将在重启后生效。",
        soft_restart_summary_single_deferred: "{title}（{change}）将在下次重启时生效。",
        soft_restart_summary_multi_deferred: "{count} 项待重启更改将在下次重启时生效。",
        soft_restart_summary_applied: "待重启更改已生效。",
        soft_restart_detail_row_template: "{title}：{change}",
        soft_restart_btn_show_details: "查看详情",
        soft_restart_btn_hide_details: "收起详情",
        soft_restart_btn_revert: "撤销更改",
        soft_restart_btn_later: "稍后",
        soft_restart_btn_restart_now: "立即重启",
        soft_restart_btn_dismiss: "关闭",
        soft_restart_value_empty: "（空）",
        dialog_btn_cancel: "取消",
        dialog_btn_ok: "确定",
        dialog_unknown_fields_title: "已保留未识别的设置项",
        dialog_unknown_fields_message: "检测到 {count} 个未识别的设置项（{preview}）。保存时将原样保留，不会修改。",
        dialog_unknown_fields_cancel: "保留并继续",
        dialog_reset_domain_title: "重置“{domain}”设置？",
        dialog_reset_domain_message: "将本页全部设置恢复为默认值。其他页面的设置不受影响。",
        dialog_reset_all_title: "重置全部设置？",
        dialog_reset_all_message: "将全部设置恢复为默认值，并清除所有页面的自定义覆盖。",
        dialog_mcp_ui_control_title: "启用 MCP UI 操控能力？",
        dialog_mcp_ui_control_message: "已连接的 MCP 客户端将能够触发指针点击、键盘输入与窗口截图。",
        dialog_mcp_ui_control_confirm: "启用 UI 操控",
        dialog_mcp_remote_title: "启用跨设备 MCP 远程访问？",
        dialog_mcp_remote_message: "MCP HTTP 端点将在网络接口上监听，并强制启用 Bearer 令牌鉴权。",
        dialog_mcp_remote_confirm: "启用远程访问",
        dialog_shortcuts_conflict_title: "覆盖冲突的快捷键？",
        dialog_shortcuts_conflict_message: "{chord} 当前已分配给 {conflicting}。将其重新分配给 {command} 将移除原有绑定。",
        dialog_shortcuts_conflict_confirm: "覆盖快捷键",
        dialog_shortcuts_reset_title: "恢复默认快捷键？",
        dialog_shortcuts_reset_message: "将清除全部自定义键位绑定，并恢复为当前预设方案的默认值。",
        dialog_shortcuts_reset_confirm: "恢复默认",
        dialog_storage_migration_title: "确认切换数据根目录？",
        dialog_storage_migration_existing_message: "目标位置（{target}）已存在 {count} 个条目。确认后将切换数据根目录，并需要软重启生效。",
        dialog_storage_migration_empty_message: "将数据根目录切换至 {target}，并在下次软重启时迁移当前数据。",
        dialog_storage_migration_confirm: "确认切换",
        mcp_transport_disabled: "已禁用",
        mcp_transport_stdio_only: "仅 Stdio IPC",
        mcp_transport_loopback_http: "本机回环 HTTP (127.0.0.1)",
        mcp_transport_cross_device_http: "跨设备 HTTP",
        mcp_status_running_badge: "运行中",
        mcp_status_stopped_badge: "已停止",
        mcp_status_running_template: "运行中 · {endpoint}（{sessions} 个活跃会话）",
        mcp_status_stopped_default: "MCP 服务已停止",
        mcp_enable_title: "启用 MCP 服务",
        mcp_stdio_title: "Stdio IPC 通道",
        mcp_stdio_desc: "允许本地子进程客户端通过标准输入输出进行通信",
        mcp_transport_title: "传输模式",
        mcp_transport_desc: "本机回环 HTTP 仅限本地访问；跨设备 HTTP 需显式二次确认",
        mcp_bind_host_port_title: "监听地址与端口",
        mcp_token_title: "回环地址强制 Bearer Token 鉴权",
        mcp_token_empty_hint: "启动服务时将自动生成访问令牌",
        mcp_token_preview_template: "令牌预览：{preview}",
        mcp_btn_rotate_token: "轮换令牌",
        mcp_allowlist_title: "允许的主机与来源（白名单）",
        mcp_allowlist_summary_template: "{hosts} 个主机，{origins} 个来源",
        mcp_allowed_hosts_placeholder: "允许的主机（逗号分隔）",
        mcp_allowed_origins_placeholder: "允许的来源（逗号分隔）",
        mcp_cap_read_only_title: "只读能力权限",
        mcp_cap_read_only_desc: "允许 MCP 客户端查看应用状态并执行只读查询",
        mcp_cap_write_title: "写入能力权限",
        mcp_cap_write_desc: "允许 MCP 客户端创建、修改或删除应用数据",
        mcp_cap_ui_control_title: "界面操控能力权限",
        mcp_cap_ui_control_desc: "允许模拟指针点击、键盘输入与窗口截图（默认关闭，开启需二次确认）",
        mcp_cap_admin_title: "管理员能力权限",
        mcp_cap_admin_desc: "允许执行管理命令与诊断注入器（默认关闭）",
        diag_log_level_error: "错误",
        diag_log_level_warn: "警告",
        diag_log_level_info: "信息",
        diag_log_level_debug: "调试",
        diag_log_level_trace: "追踪",
        diag_perf_tier_power_saver: "节能优先",
        diag_perf_tier_balanced: "均衡模式",
        diag_perf_tier_performance: "性能优先",
        diag_health_healthy: "健康",
        diag_health_degraded: "轻微波动",
        diag_health_critical: "超限告警",
        diag_perf_gate_title: "性能状态与目标档位",
        diag_perf_summary_template: "状态：{status} · P95 {p95} ms · {mem} MiB",
        diag_log_level_title: "运行日志级别",
        diag_log_level_desc: "调节运行时诊断日志的输出详细程度",
        diag_log_to_file_title: "将日志写入本地文件",
        diag_log_to_file_desc_default: "在本地持久化保存诊断日志文件",
        diag_log_dir_template: "日志目录：{dir}",
        diag_btn_open_log_dir: "打开日志目录",
        diag_devtools_title: "应用内 DevTools 控制台",
        diag_devtools_desc: "启用内置 DevTools 检查器与控制台窗口",
        diag_btn_open_console: "打开控制台",
        diag_telemetry_title: "匿名诊断遥测",
        diag_telemetry_desc: "共享匿名化的崩溃与性能统计指标（默认关闭）",
        diag_bundle_title: "离线脱敏诊断包",
        diag_bundle_desc_default: "生成已自动脱敏本地路径与访问令牌的离线诊断包",
        diag_btn_export_bundle: "导出诊断包",
        diag_btn_exporting_bundle: "正在导出...",
        input_context_menu_compact: "紧凑现代",
        input_context_menu_full: "完整经典",
        input_shuangpin_microsoft: "微软双拼",
        input_shuangpin_xiaohe: "小鹤双拼",
        input_shuangpin_ziranma: "自然码",
        input_shuangpin_sogou: "搜狗双拼",
        input_shuangpin_smart_abc: "智能 ABC",
        input_shuangpin_ziguang: "紫光双拼",
        input_wheel_multiplier_title: "滚轮滚动倍率",
        input_drag_threshold_title: "鼠标拖拽防抖阈值",
        drag_guard_enabled_title: "防误拖拽保护",
        drag_guard_enabled_desc: "拦截快速误甩与擦边误落；关闭后仍保留自落拦截、目标校验与 Esc 取消",
        drag_guard_preset_title: "防误拖拽预设档位",
        drag_guard_preset_desc: "选择灵敏度预设（关闭保护会保留当前档位与微调参数）",
        drag_guard_preset_relaxed: "敏捷",
        drag_guard_preset_standard: "标准",
        drag_guard_preset_strict: "严格",
        drag_guard_advanced_title: "防误拖拽高级参数",
        drag_guard_advanced_desc: "微调起拖位移、意图武装时长、目标停留确认与原点取消半径",
        drag_guard_start_dp_title: "起拖位移阈值",
        drag_guard_min_intent_ms_title: "意图武装时长",
        drag_guard_mutating_dwell_ms_title: "变更落点首次停留",
        drag_guard_mutating_chain_dwell_ms_title: "变更落点连拖停留",
        drag_guard_destructive_hold_ms_title: "高危落点首次停留",
        drag_guard_origin_cancel_radius_dp_title: "原点取消区半径",
        drag_guard_reset_default_title: "恢复防误拖拽默认值",
        drag_guard_reset_default_action: "恢复默认",
        input_click_cooldown_title: "单击误触冷却时间",
        input_click_cooldown_disabled: "已禁用（0 ms）",
        input_click_cooldown_off: "关闭",
        input_context_menu_title: "默认右键菜单模式",
        input_context_menu_desc: "选择紧凑现代右键菜单或完整经典右键菜单",
        input_dropdown_footer_title: "下拉列表快捷键提示页脚",
        input_dropdown_footer_desc: "在输入下拉浮层底部显示键盘导航快捷键提示",
        input_quanpin_title: "全拼搜索匹配",
        input_quanpin_desc: "使用完整汉语拼音匹配中文设置标题与关键词",
        input_shuangpin_title: "双拼搜索匹配",
        input_shuangpin_desc: "使用双拼按键编码匹配中文设置项",
        input_shuangpin_scheme_title: "双拼键位方案",
        input_shuangpin_scheme_desc: "选择设置检索支持的 6 套双拼键位方案之一",
        input_initials_title: "拼音首字母匹配",
        input_initials_desc: "按汉字拼音首字母快速匹配中文设置名称",
        workspace_persistence_restore_all: "恢复全部标签页",
        workspace_persistence_pinned_only: "仅恢复固定标签页",
        workspace_persistence_clean_start: "全新空白启动",
        workspace_restore_session_title: "启动时恢复上次会话",
        workspace_restore_session_desc: "应用启动时自动重新打开上次会话的标签页与窗口",
        workspace_confirm_multi_close_title: "关闭多个标签页前确认",
        workspace_confirm_multi_close_desc: "关闭包含多个已打开标签页的窗口时弹出确认提示",
        workspace_recent_tabs_title: "最近关闭标签页保留上限",
        workspace_recent_tabs_desc_template: "最多保留 {count} 个最近关闭的标签页",
        workspace_recent_tabs_option_template: "{count} 个标签页",
        workspace_tab_min_width_title: "标签页最小宽度",
        workspace_tab_max_width_title: "标签页最大宽度",
        workspace_vertical_tabs_title: "垂直标签页",
        workspace_vertical_tabs_desc: "将已打开的标签页排列在可折叠的侧边导航栏中",
        workspace_vertical_tabs_pin_title: "固定垂直标签栏",
        workspace_vertical_tabs_pin_desc: "保持垂直标签栏始终展开，不自动收起",
        workspace_vertical_tabs_width_title: "垂直标签栏宽度",
        workspace_tab_hover_preview_title: "标签页悬停预览",
        workspace_tab_hover_preview_desc: "鼠标悬停在非活动标签页上时显示摘要预览卡片",
        workspace_tab_live_preview_title: "实时内容缩略图预览",
        workspace_tab_live_preview_desc: "在标签悬停卡片中实时渲染页面内容缩略图",
        workspace_show_welcome_title: "启动时显示欢迎页",
        workspace_show_welcome_desc: "打开全新工作区时自动展示新手引导欢迎概览页",
        workspace_persistence_title: "页面持久化策略",
        workspace_persistence_desc: "控制两次启动之间如何恢复已打开的页面",
        shortcuts_active_preset_title: "当前预设方案",
        shortcuts_active_preset_desc_template: "当前方案：{preset}",
        shortcuts_all_scopes: "全部作用域",
        shortcuts_filter_title: "按作用域与关键词筛选",
        shortcuts_filter_desc_template: "{commands} 条命令，{conflicts} 处冲突",
        shortcuts_search_placeholder: "搜索命令名称或快捷键",
        shortcuts_conflicts_only_title: "仅显示冲突项",
        shortcuts_conflicts_only_desc: "仅保留同一作用域内存在按键冲突的命令条目",
        shortcuts_import_export_title: "导入、导出与重置",
        shortcuts_import_export_desc_default: "导入 JSON 键位覆写、导出 Markdown 速查表或恢复默认快捷键",
        shortcuts_btn_import_json: "导入 JSON",
        shortcuts_btn_export_markdown: "导出 Markdown",
        shortcuts_btn_reset_defaults: "恢复默认",
        shortcuts_section_bindings: "命令快捷键绑定",
        shortcuts_empty_title: "未找到匹配的快捷键",
        shortcuts_empty_desc: "请调整作用域筛选条件或搜索关键词以查看可用的命令绑定。",
        shortcuts_unbound: "未绑定",
        shortcuts_conflict_suffix_template: "（冲突：{conflicts}）",
        shortcuts_btn_cancel_recording: "取消录制",
        shortcuts_btn_record_binding: "录制快捷键",
        sys_launch_at_login_title: "登录时自动启动",
        sys_launch_at_login_desc_supported: "登录系统后自动启动本应用",
        sys_launch_at_login_desc_unsupported: "当前平台暂不支持开机自启集成",
        sys_start_minimized_title: "启动时最小化到系统托盘",
        sys_start_minimized_desc_supported: "静默启动到系统托盘而不自动弹出主窗口",
        sys_start_minimized_desc_unsupported: "当前平台暂不支持系统托盘集成",
        sys_reopen_welcome_title: "重新打开欢迎页",
        sys_reopen_welcome_desc_default: "再次展示新手引导欢迎概览页面",
        sys_btn_open_welcome: "打开欢迎页",
        sys_section_permissions: "应用能力权限",
        sys_permissions_empty_title: "尚未注册任何能力权限",
        sys_permissions_empty_desc: "宿主应用注册能力权限项后将在此处统一显示。",
        sys_permission_updated_template: "{desc} · 更新于 {ts}",
        sys_audit_trail_title: "权限审计记录",
        sys_audit_trail_desc_template: "{count} 条记录 · 最新：{id} {action}（{ts}）",
        sys_hide_recent_taskbar_title: "在任务栏隐藏最近使用的项目",
        sys_hide_recent_taskbar_desc: "阻止最近访问的工作区与文档出现在系统任务栏跳转列表中",
        sys_redact_paths_title: "导出报告时脱敏本地路径",
        sys_redact_paths_desc: "在导出的报告中将用户主目录与本地文件路径替换为脱敏占位符",
        storage_data_root_standard: "标准用户数据目录",
        storage_data_root_portable: "便携模式（程序同级目录）",
        storage_data_root_custom: "自定义目录",
        storage_cache_dir_title: "缓存目录",
        storage_cache_dir_desc_default: "默认应用缓存目录",
        storage_cache_dir_placeholder: "默认缓存文件夹",
        storage_max_cache_title: "最大缓存容量",
        storage_auto_clean_title: "自动清理缺失资源缓存",
        storage_auto_clean_desc: "当源文件被移除时自动清理孤立的缓存条目",
        storage_data_root_mode_title: "数据根目录模式",
        storage_data_root_mode_desc: "切换数据根目录将弹出迁移确认并在软重启后生效",
        storage_custom_root_title: "自定义数据根目录路径",
        storage_custom_root_desc_default: "切换到自定义数据根目录模式前请先指定目标文件夹路径",
        storage_custom_root_placeholder: "输入自定义数据目录路径",
        storage_btn_switch_migrate: "切换并迁移",
        storage_reset_section_title: "重置与清理",
        storage_reset_safe_title: "安全缓存清理",
        storage_reset_safe_desc: "清理可重建缓存，不触碰偏好设置与用户数据。",
        storage_reset_safe_btn: "安全清理",
        storage_reset_soft_title: "软重置",
        storage_reset_soft_desc: "清理安全缓存并恢复偏好状态（不含破坏性数据与独立开关控制项）。",
        storage_reset_soft_btn: "执行软重置",
        storage_reset_hard_title: "硬重置",
        storage_reset_hard_desc: "重置所有默认勾选项（受保护的独立控制项除非显式勾选，否则保持排除）。",
        storage_reset_hard_btn: "执行硬重置",
        storage_reset_selected_title: "已选清理项",
        storage_reset_selected_empty_desc: "在下方勾选一项或多项后可执行自定义清理。",
        storage_reset_selected_count_suffix: "项已选待清理。",
        storage_reset_run_selected_btn: "执行已选项",
        storage_reset_tier_safe: "安全缓存",
        storage_reset_tier_preference: "偏好状态",
        storage_reset_tier_destructive: "破坏性数据",
        storage_reset_requires_restart: "需重启生效",
        storage_reset_irreversible: "不可恢复",
        section_general: "常规",
        section_advanced: "高级",
    };

    /// 繁体中文（`zh-TW`）静态文案表。
    pub const ZH_TW: Self = Self {
        settings_title: "設定",
        search_placeholder: "尋找設定",
        search_no_results: "找不到相符的設定項目",
        search_results_title: "搜尋結果",
        search_shortcut_footer_caption: "使用方向鍵切換結果",
        search_shortcut_popover_title: "搜尋快速鍵",
        search_shortcut_navigate: "切換選取項目",
        search_shortcut_open: "開啟設定項目",
        search_shortcut_clear: "清除搜尋",
        reset_module: "重設本頁",
        reset_all: "還原全部預設值",
        back: "返回",
        system_default: "跟隨系統預設",
        toggle_on: "開",
        toggle_off: "關",

        appearance_title: "外觀",
        appearance_description: "主題模式、表面材質與強調色",
        background_title: "背景",
        background_description: "桌面後景材質、背景圖片、純色、投影片、動態視訊、背景模糊與可讀性薄紗",
        display_title: "顯示與字型",
        display_description: "介面縮放比例、介面字型、等寬字型與文字大小縮放",
        language_title: "語言與區域",
        language_description: "介面顯示語言與地區格式偏好",
        network_title: "網路與代理",
        network_description: "共用網路設定檔、Proxy 設定與 URL 鏡像加速規則",
        updates_title: "更新",
        updates_description: "檢查更新、增量差分下載、更新日誌與重新啟動交接",
        prompts_behavior_title: "提示與行為",
        prompts_behavior_description: "管理已記住的確認提示、主視窗關閉行為與 UI 偵錯工具原則",

        theme_label: "應用程式主題",
        theme_description: "選擇應用程式顯示的淺色、深色或系統主題模式",
        theme_system: "使用系統設定",
        theme_light: "淺色",
        theme_dark: "深色",
        theme_high_contrast: "高對比",
        surface_style_label: "表面材質",
        surface_style_description: "選擇卡片、側欄面板與浮層的表面材質風格",
        surface_style_acrylic: "毛玻璃 (Acrylic)",
        surface_style_solid: "不透明純色 (Solid)",
        surface_style_translucent: "半透明薄紗 (Translucent)",
        surface_style_flat: "極簡扁平 (Flat)",
        accent_label: "強調色",
        accent_system: "跟隨系統",
        accent_manual: "手動",
        accent_brand: "品牌預設",
        accent_custom: "自訂色彩",
        accent_recent: "最近使用的色彩",
        accent_title_bar_label: "在標題列與視窗框線顯示強調色",
        backdrop_label: "後景材質",
        backdrop_description: "選擇視窗底層雲母、壓克力或純色後景材質",
        backdrop_disabled_high_contrast: "高對比主題啟用時無法使用",
        backdrop_disabled_transparency_off: "系統透明效果已關閉時無法使用",
        backdrop_disabled_unsupported_platform: "目前平台不支援此視窗背景材質",
        backdrop_mica: "雲母 (Mica)",
        backdrop_tabbed: "雲母替代 (Tabbed)",
        backdrop_acrylic: "壓克力 (Acrylic)",
        backdrop_none: "無（純色）",
        page_background_mode_label: "頁面背景模式",
        page_background_mode_description: "控制各內容頁面是透出視窗背景還是使用純色底板；在高對比度或關閉透明材質時自動回退純色",
        page_background_follow_window: "跟隨視窗",
        page_background_solid: "純色",
        typography_label: "字型與排版",
        backdrop_strength_label: "後景效果強度",
        backdrop_strength_description: "調整雲母、Tabbed 或壓克力後景材質的透出強弱",
        corner_label: "圓角系統",
        corner_description: "調整全域圓角曲率預設、圓角尺度或超橢圓連續曲率",
        corner_preset_sharp: "無圓角（直角）",
        corner_preset_css_round: "標準圓角 (CSS n=2)",
        corner_preset_xiaomi: "小米超橢圓 (n=3)",
        corner_preset_ios: "iOS 連續圓角 (n=4.5)",
        corner_preset_custom: "自訂",
        corner_radius_scale_label: "圓角尺度",
        corner_radius_scale_description: "縮放卡片、控制項與浮層的全域圓角半徑",
        corner_scale_none: "無",
        corner_scale_compact: "緊湊",
        corner_scale_standard: "標準",
        corner_scale_generous: "寬鬆",
        corner_curvature_label: "連續曲率 (n)",
        corner_curvature_note: "以超橢圓方程式 |x|^n + |y|^n = 1 繪製。作業系統原生視窗框線仍受限於離散 DWM 檔位（直角 / 小圓角 / 標準圓角）。",
        corner_preview_title: "圓角即時預覽",
        corner_preview_sharp_readout: "直角 · 0px",
        corner_preview_reference_legend: "疊加細線為標準 CSS n = 2.0 圓弧參考輪廓",
        corner_preview_reference_exact: "目前與標準 CSS n = 2.0 圓弧重合",
        corner_preview_pill_exempt_note: "膠囊控制項維持正圓不受影響",
        corner_preview_a11y_label: "超橢圓圓角即時預覽",
        appearance_section_theme_material: "主題與材質",
        appearance_section_details: "介面與互動細節",
        outline_focus_label: "外框與焦點",
        outline_focus_description: "調整選取外框主寬度、外擴貼合間距與焦點環顯示策略",
        outline_primary_width_label: "外框主寬度",
        outline_primary_width_description: "控制選取外框主寬度（1.0–4.0 px），焦點環線寬同步依比例縮放",
        outline_light_focus_hint: "輕焦點 (0.75x)",
        outline_focus_ring_hint: "焦點環",
        outline_outset_gap_label: "外擴貼合間距",
        outline_outset_gap_description: "控制外框相對內層控制項邊界的外擴貼合間距（0.0–4.0 px）",
        outline_gap_flush_hint: "緊貼",
        outline_preset_custom: "自訂",
        outline_primary_width_custom_label: "自訂外框寬度",
        outline_outset_gap_custom_label: "自訂外擴間距",
        focus_visual_policy_label: "焦點顯示策略",
        focus_visual_policy_description: "選擇高對比雙層焦點環僅在鍵盤導覽時顯示，或聚焦時始終顯示（不影響選取外框）",
        focus_policy_auto: "僅鍵盤觸發",
        focus_policy_always: "始終顯示",
        tab_width_mode_label: "分頁寬度模式",
        tab_width_mode_description: "選擇分頁依標題長度自動調整，或統一使用固定寬度",
        tab_width_mode_adaptive: "自動調整",
        tab_width_mode_fixed: "固定寬度",
        tab_fixed_width_label: "固定分頁寬度",
        tab_fixed_width_description: "設定固定寬度模式下單一分頁的統一寬度（100–280 dp）",

        background_mode_label: "個人化您的背景",
        background_follow_desktop: "跟隨桌面",
        background_follow_desktop_description: "與桌面桌布及雲母 / 壓克力後景材質同步",
        background_no_picture_selected: "尚未選擇圖片",
        background_no_album_folder_selected: "尚未選擇相簿資料夾",
        background_no_video_selected: "尚未選擇視訊",
        action_apply: "套用",
        background_picture: "圖片",
        background_solid_color: "純色",
        background_slideshow: "投影片放映",
        background_video: "視訊",
        background_none: "無",
        background_live_motion: "即時動效",
        background_layer_backdrop_title: "視窗背景材質（底層）",
        background_layer_content_title: "背景內容（上層）",
        background_content_kind_label: "內容類型",
        background_source_label: "來源",
        background_source_custom: "自訂",
        background_live_motion_preset_label: "預設效果",
        background_live_motion_preset_placeholder: "待接入預設",
        background_live_motion_sync_accent_label: "同步佈景主題輔色",
        background_live_motion_speed_label: "動效速率",
        background_lm_preset_vector_field: "精密向量場",
        background_lm_preset_neural_topology: "神經張量拓撲",
        background_lm_preset_latent_manifold: "潛空間點雲",
        background_lm_preset_attention_matrix: "注意力微陣",
        background_lm_preset_dot_matrix: "點陣波場",
        background_lm_preset_topo_contours: "等高線波紋",
        background_lm_preset_fluid_mesh: "流體色域",
        background_lm_preset_silk_ribbons: "絲綢波浪",
        background_lm_preset_prism_facets: "稜鏡折射",
        background_lm_preset_ambient_drift: "微塵景深",
        background_lm_density_label: "畫面密度",
        background_lm_density_simple: "簡潔",
        background_lm_density_medium: "適中",
        background_lm_density_dense: "精密",
        background_lm_density_ultra_dense: "極密",
        background_lm_tone_label: "色調模式",
        background_lm_tone_muted_accent: "克制強調",
        background_lm_tone_editorial_dual: "鈦金冷暖",
        background_lm_tone_swiss_mono: "瑞士銀灰",
        background_lm_dimension_label: "算繪維度",
        background_lm_dimension_2d: "2D",
        background_lm_dimension_3d: "3D",
        background_lm_rotate_3d_label: "3D 旋轉",
        background_lm_slow_unfocused_label: "失焦時放慢速度",
        background_lm_slow_unfocused_desc: "視窗失焦時保持流暢影格率並平滑放慢播放速度，重新聚焦時平滑恢復。",
        background_browse_picture: "瀏覽相片",
        background_browse_folder: "瀏覽資料夾",
        background_browse_video: "瀏覽視訊",
        background_fit_label: "選擇契合方式",
        background_fit_fill: "填滿",
        background_fit_fit: "適合",
        background_fit_stretch: "延展",
        background_fit_tile: "並排",
        background_fit_center: "置中",
        background_fit_span: "跨螢幕",
        background_blur_label: "背景模糊強度",
        background_opacity_label: "背景不透明度",
        background_scrim_label: "可讀性薄紗強度",
        background_slideshow_interval_label: "圖片變更頻率",
        background_slideshow_shuffle_label: "隨機播放圖片",

        ui_scale_label: "介面縮放",
        ui_font_label: "介面字型",
        mono_font_label: "等寬字型",
        font_scale_label: "文字縮放",
        frame_pacing_label: "幀率與呈現排程",
        frame_pacing_description: "預設對齊目前顯示器更新率，並在主動拖曳或滾輪互動期間啟用低延遲預算",
        frame_pacing_telemetry_label: "顯示器偵測與即時排程狀態",
        frame_pacing_display_refresh_label: "顯示器更新率",
        frame_pacing_effective_cap_label: "目前生效上限",
        frame_pacing_actual_present_label: "實際呈現模式",
        frame_pacing_measured_fps_label: "實測呈現",
        frame_pacing_boost_active: "互動加速中",
        frame_pacing_boost_standby: "一般節拍",
        frame_pacing_suspended: "已暫停（0 FPS）",
        frame_pacing_base_cap_label: "一般與動畫幀率上限",
        frame_pacing_base_cap_description: "控制一般彩現與連續動畫上限；對齊顯示器會自動跟隨視窗所在螢幕更新率",
        frame_pacing_cap_match_display: "對齊顯示器更新率",
        frame_pacing_cap_unlimited: "無上限",
        frame_pacing_low_latency_label: "主動互動低延遲加速",
        frame_pacing_low_latency_description: "在拖曳、滾輪縮放、長按按鍵與有效懸停變化期間自動啟用低延遲預算，空白區空晃不觸發",
        frame_pacing_interactive_cap_label: "主動互動頻率上限",
        frame_pacing_interactive_cap_description: "主動互動期間的最高幀率（預設無上限），也可按需設為有界上限以降低功耗",
        frame_pacing_interactive_follow_prefix: "跟隨輸入（上限",
        frame_pacing_interactive_follow_suffix: "）",
        frame_pacing_present_sync_label: "呈現同步模式",
        frame_pacing_present_sync_description: "控制交換鏈呈現模式與防撕裂同步策略，切換後將於下一幀平滑生效",
        frame_pacing_sync_auto: "自動（無撕裂）",
        frame_pacing_sync_strict_vsync: "嚴格 VSync",
        frame_pacing_sync_low_latency_tearing: "低延遲（允許撕裂）",
        frame_pacing_strict_vsync_notice_prefix: "目前已啟用嚴格 VSync：硬體垂直同步會將有效幀率鉗制為不超過目前顯示器更新率（",
        frame_pacing_strict_vsync_notice_suffix: "），即使設定了更高的一般或主動互動上限。",
        frame_pacing_interactive_cap_disabled_reason: "請先開啟「主動互動低延遲」，再設定互動頻率上限",
        frame_pacing_immediate_unsupported_reason: "目前顯示管線不支援 Immediate 立即呈現模式",
        frame_pacing_unfocused_idle_label: "背景失焦降幀策略",
        frame_pacing_unfocused_idle_description: "視窗失去焦點並超過閒置寬限期後，可選降低彩現幀率以節省功耗",
        frame_pacing_unfocused_keep_active: "不降幀（保持一般上限）",

        display_language_label: "顯示語言",
        language_follow_system: "跟隨系統",
        date_time_section_title: "日期與時間格式",
        date_time_preview_title: "即時預覽",
        date_time_preview_date_label: "日期",
        date_time_preview_time_label: "時間",
        date_time_preview_full_label: "完整",
        date_time_preview_source_system: "來源：跟隨系統地區格式",
        date_time_preview_source_app: "來源：跟隨應用程式顯示語言",
        date_time_region_policy_label: "地區格式原則",
        date_time_region_policy_description: "決定月份名稱、星期名稱、上下午標籤及「跟隨系統」選項的解析來源",
        date_time_region_follow_system: "跟隨系統",
        date_time_region_follow_app: "跟隨應用程式語言",
        date_time_date_format_label: "日期格式",
        date_time_date_format_description: "選擇應用程式內西曆日期的顯示格式預設",
        date_format_system: "跟隨系統",
        date_format_iso8601: "ISO 8601",
        date_format_ymd_slash: "年/月/日",
        date_format_ymd_dot: "年.月.日",
        date_format_mdy_slash: "月/日/年",
        date_format_dmy_slash: "日/月/年",
        date_format_dmy_dot: "日.月.年",
        date_format_dmy_dash: "日-月-年",
        date_format_localized_short: "本地化短日期",
        date_format_localized_medium: "本地化中日期",
        date_format_localized_long: "本地化長日期",
        date_time_clock_format_label: "時間制式",
        date_time_clock_format_description: "切換 24 小時制或 12 小時制時間顯示",
        clock_format_system: "跟隨系統",
        clock_format_24h: "24 小時制",
        clock_format_12h: "12 小時制",
        date_time_seconds_display_label: "秒數顯示",
        date_time_seconds_display_description: "控制在常規時間顯示中是否包含秒數",
        seconds_display_system: "跟隨系統",
        seconds_display_show: "顯示秒數",
        seconds_display_hide: "隱藏秒數",

        animation_speed_label: "預設動畫速度",
        animations_label: "動畫",
        animations_status_enabled: "已啟用",
        animations_status_off: "已關閉",
        animations_status_reduced_system: "跟隨系統減弱動態效果",
        animations_status_reduced_on: "已開啟減弱動態效果",
        animation_speed_follow_default: "跟隨預設",
        motion_cat_movement_label: "移動與轉場動畫",
        motion_cat_surface_fade_label: "顯隱與材質過渡",
        motion_cat_scrolling_label: "平滑捲動與慣性",
        motion_cat_decorative_label: "裝飾與循環動效",
        motion_cat_decorative_subtitle: "骨架屏掃光、載入環、圖示懸停微動效與循環裝飾動效",
        motion_cat_layout_transition_label: "佈局與清單過渡",
        reduced_motion_label: "減少動態效果",
        reduced_motion_system: "跟隨系統",
        reduced_motion_on: "一律開啟",
        reduced_motion_off: "一律關閉",

        network_unsaved_banner: "目前網路設定有尚未儲存的變更",
        network_btn_save: "儲存並套用",
        network_btn_discard: "捨棄變更",
        network_profile_label: "設定來源",
        network_profile_shared: "共用網路設定檔",
        network_profile_override: "本應用程式獨立覆寫",
        network_btn_import: "匯入設定",
        network_btn_export: "匯出設定",
        network_proxy_section: "Proxy 設定",
        network_proxy_mode_label: "Proxy 模式",
        network_proxy_auto: "自動（系統 Proxy）",
        network_proxy_manual: "手動設定",
        network_proxy_direct: "直連（不使用 Proxy）",
        network_proxy_detected_label: "已偵測系統 Proxy",
        network_proxy_none_detected: "直連 / 未偵測到系統 Proxy",
        network_proxy_redetect: "重新偵測",
        network_proxy_protocol_label: "通訊協定",
        network_proxy_host_label: "Proxy 主機",
        network_proxy_port_label: "連接埠",
        network_proxy_bypass_label: "略過清單",
        network_proxy_timeout_label: "請求逾時",
        network_download_section: "下載加速",
        network_download_mode_label: "下載執行緒模式",
        network_download_mode_desc: "選擇固定執行緒數，或依網路狀況自動調整下載速度",
        network_download_mode_manual: "手動固定",
        network_download_mode_adaptive: "智慧自適應（預設）",
        network_download_manual_threads_label: "下載執行緒數",
        network_download_manual_threads_desc: "下載更新時同時使用的連線數量",
        network_download_adaptive_max_label: "最大執行緒上限",
        network_download_adaptive_max_desc: "智慧自適應調整時允許使用的最高執行緒數",
        network_download_adaptive_auto: "自動（依裝置自適應）",
        network_download_default_suffix: "（預設）",
        network_btn_test_connectivity: "連線能力測試",
        network_connectivity_desc: "檢測更新伺服器與目前 Proxy 設定的連線狀態",
        network_connectivity_action: "立即檢測",
        network_connectivity_err_tls: "TLS/憑證驗證失敗，請檢查系統時間、Proxy 或網路安全設定。",
        network_connectivity_err_timeout: "連線逾時，請檢查網路連線或嘗試切換鏡像來源。",
        network_connectivity_err_dns: "DNS 解析失敗，請檢查網路連線、DNS 或 Proxy 設定。",
        network_connectivity_err_refused: "連線被伺服器或 Proxy 拒絕，請檢查 Proxy 設定後重試。",
        network_connectivity_err_generic: "網路連線失敗，請檢查 Proxy 設定或嘗試切換其他鏡像來源。",
        network_mirrors_section: "加速鏡像來源",
        network_mirrors_list_title: "鏡像來源清單",
        network_mirror_rule_default_prefix: "鏡像規則",
        network_mirror_routing_label: "鏡像路由原則",
        network_mirror_routing_desc: "依地區與延遲自動選取、僅直連原站或優先使用鏡像",
        network_mirror_routing_auto: "自動（地區與測速）",
        network_mirror_routing_direct: "僅直連原站",
        network_mirror_routing_mirror_first: "鏡像優先",
        network_mirrors_empty: "尚未設定加速鏡像來源，可從預設新增、建立自訂規則或匯入規則。",
        network_mirrors_add_skeleton: "新增自訂規則",
        network_mirrors_preset_placeholder: "選擇預設鏡像…",
        network_advanced_section: "進階設定 / 設定檔管理",
        network_advanced_desc: "要求逾時、共用網路設定檔來源與匯入/匯出",
        network_mirrors_probe_all: "手動測速",
        network_mirrors_sort_latency: "依延遲排序",
        network_mirror_mode_prefix: "前綴封裝",
        network_mirror_mode_host: "網域替換",
        network_mirror_mode_template: "路徑範本",
        network_mirror_name_label: "規則名稱",
        network_mirror_name_placeholder: "例如：GitHub 鏡像",
        network_mirror_hosts_label: "符合網域",
        network_mirror_hosts_desc: "以逗號分隔的來源網域或 URL 前綴（支援 *.domain 萬用字元）",
        network_mirror_hosts_placeholder: "github.com, raw.githubusercontent.com",
        network_mirror_target_label: "目標網址",
        network_mirror_template_label: "路徑範本",
        network_mirror_target_placeholder: "https://mirror.example.com/",
        network_mirror_template_placeholder: "https://mirror.example.com/{url}",
        network_mirror_template_hint: "支援預留位置：{url}、{scheme}、{host}、{path}、{query}、{url_no_scheme}",
        network_mirror_preview_label: "即時重寫預覽",
        network_mirror_preview_unavailable: "填寫有效目標網址或範本後即可即時預覽重寫結果",
        network_mirror_preview_valid: "有效",
        network_mirror_preview_invalid: "無效",
        network_mirror_undo_banner: "已移除鏡像規則",
        network_mirror_undo_btn: "復原",
        network_mirror_save_blocked: "請先修正或停用存在驗證錯誤的鏡像規則後再儲存。",
        network_mirror_bypass_proxy: "鏡像略過 Proxy",
        network_mirror_fallback: "失敗回退原站",
        network_mirror_probe_one: "測速",
        network_mirror_target_empty: "未設定目標鏡像網址",
        network_mirror_remove: "移除",
        network_mirrors_restore_builtin: "還原內建鏡像預設",
        network_mirror_builtin_badge: "內建",
        network_mirror_custom_badge: "自訂",
        network_mirror_status_unreachable: "無法連線",
        network_mirror_status_probing: "測速中...",
        network_mirror_overview_label: "規則概覽",
        network_mirror_hosts_any: "全部符合網域",
        network_mirror_probe_detail_failed: "測速失敗",
        network_mirror_mode_label: "重寫模式",
        network_mirror_actions_label: "順序與操作",

        updates_status_idle: "準備檢查更新",
        updates_status_checking: "正在檢查更新...",
        updates_status_up_to_date: "已是最新版本",
        updates_status_available: "發現可用更新",
        updates_status_downloading: "正在下載更新...",
        updates_status_verifying: "正在驗證完整性與簽章...",
        updates_status_staging: "正在準備更新暫存套件...",
        updates_status_ready_restart: "已就緒，重新啟動以完成更新",
        updates_status_failed: "更新檢查或下載失敗",
        updates_status_cancelled: "已取消更新",
        updates_status_managed: "由外部套件管理員託管",
        updates_btn_check: "檢查更新",
        updates_btn_download: "下載並安裝",
        updates_btn_cancel: "取消",
        updates_btn_restart_now: "立即重新啟動並更新",
        updates_btn_retry: "重試",
        updates_btn_open_network: "前往網路設定",
        updates_current_version_label: "目前版本",
        updates_last_checked_label: "上次檢查",
        updates_never_checked: "從未",
        updates_delta_title: "增量差分更新",
        updates_delta_full_title: "完整安裝套件更新",
        updates_release_notes_title: "更新內容",
        updates_release_notes_subtitle: "檢視本次更新的變更摘要",
        updates_release_notes_empty: "包含穩定性改進與錯誤修正。",
        updates_uac_hint: "重新啟動套用更新時將要求系統管理員權限（UAC）。",
        updates_readonly_hint: "目前安裝於唯讀或外部託管目錄中，已停用應用程式內更新。",
        updates_more_options_section: "更多選項",
        updates_channel_label: "發佈通道",
        updates_channel_stable: "穩定版 (Stable)",
        updates_channel_preview: "預覽版 (Preview)",
        updates_auto_check_label: "自動檢查更新",
        updates_auto_download_label: "自動下載更新",
        updates_auto_download_desc: "發現新版本後在背景靜默下載並暫存，不打斷目前工作",
        updates_apply_on_exit_label: "結束應用程式時自動套用已就緒更新",
        updates_status_paused: "下載已暫停",
        updates_status_paused_hint: "已保留磁碟斷點，可隨時繼續下載",
        updates_btn_pause: "暫停",
        updates_btn_resume: "繼續下載",
        updates_btn_retry_download: "繼續/重試下載",
        updates_btn_retry_check: "重試檢查",
        updates_progress_title: "正在下載更新",
        updates_progress_paused_title: "更新下載已暫停",
        updates_metric_speed: "速度",
        updates_metric_eta: "預計剩餘",
        updates_metric_mirror: "鏡像",
        updates_mirror_direct: "直連原站",
        updates_delta_saved_label: "增量省流",
        updates_stage_downloading_prefix: "正在下載",
        updates_multi_source_template: "多源並行（{count} 個來源）· 主: {name}",
        updates_failed_retry_count: "重試次數",
        updates_failed_can_resume_hint: "已保留斷點檔案，可直接繼續下載",
        updates_manual_download_title: "手動下載引導",
        updates_manual_download_subtitle: "複製或以瀏覽器開啟鏡像直連、原始直連與發佈頁連結",
        updates_manual_download_empty: "請先檢查更新以取得可用的下載連結。",
        updates_link_mirror_label: "鏡像直連",
        updates_link_direct_label: "原始直連",
        updates_link_release_page_label: "發佈頁連結",
        updates_btn_copy_link: "複製連結",
        updates_btn_open_link: "於瀏覽器開啟",
        updates_local_package_title: "從本機安裝套件更新",
        updates_local_package_subtitle: "匯入本機 .zip 或 .tar.gz / .tgz 封存檔以離線驗證並暫存",
        updates_local_package_path_placeholder: "選擇或貼上本機 .zip / .tar.gz / .tgz 套件路徑...",
        updates_local_package_browse_tooltip: "瀏覽本機套件...",
        updates_local_package_sha256_placeholder: "選填 SHA-256 校驗碼",
        updates_btn_verify_install: "驗證並安裝",
        updates_local_unverified_title: "本機手動匯入（未驗證遠端雜湊）",
        updates_local_unverified_desc: "封存檔結構已通過安全檢查，但未提供遠端或手動 SHA-256 參考雜湊，請確認來源可信後再重新啟動更新。",

        prompts_section_remembered_title: "已記住的提示決策",
        prompts_section_remembered_subtitle: "檢視、變更或移除於確認對話方塊中記住的「不再詢問」選擇",
        prompts_empty_state: "尚無已記住的提示決策",
        prompts_action_ask_every_time: "每次詢問（移除記憶）",
        prompts_btn_clear_one: "清除",
        prompts_btn_clear_all: "清除全部決策",
        prompts_badge_session_only: "僅本次工作階段",
        prompts_badge_unregistered: "未註冊的舊有鍵值",
        prompts_section_behavior_title: "視窗與偵錯行為",
        prompts_window_close_label: "關閉主視窗行為",
        prompts_window_close_description: "選擇關閉主視窗時的預設行為",
        prompts_window_close_ask: "每次詢問",
        prompts_window_close_minimize_to_tray: "最小化至系統匣",
        prompts_window_close_exit: "結束應用程式",
        prompts_devtools_label: "UI 偵錯工具 (DevTools)",
        prompts_devtools_description: "控制 F12 快速鍵與右鍵檢查工具的啟用原則",
        prompts_devtools_enabled: "完整啟用",
        prompts_devtools_hotkey_only: "僅快速鍵啟用 (F12)",
        prompts_devtools_disabled: "停用",
        prompts_devtools_btn_open: "開啟 (F12)",
        prompts_loading_delay_label: "載入佔位延遲",
        prompts_loading_delay_description: "顯示載入指示器或骨架畫面前的靜默等待時間，避免快速操作閃爍",
        sidebar_reorder_insert_sep_above: "在上方插入分隔線",
        sidebar_reorder_insert_sep_below: "在下方插入分隔線",
        sidebar_reorder_move_into_new_group: "移入新建群組",
        sidebar_reorder_remove_from_group: "移出群組",
        sidebar_reorder_new_group: "新建群組",
        sidebar_reorder_add_sep: "新增分隔線",
        sidebar_reorder_rename_group: "重新命名群組",
        sidebar_reorder_ungroup: "解散群組",
        sidebar_reorder_delete_sep: "刪除分隔線",
        sidebar_reorder_reset_default: "還原預設排序",
        sidebar_reorder_default_group_title: "新建群組",
        workspace_title: "工作區",
        input_and_search_title: "輸入與搜尋",
        shortcuts_title: "快捷鍵",
        storage_title: "儲存與快取",
        diagnostics_title: "診斷與效能",
        mcp_title: "MCP 服務",
        system_and_permissions_title: "系統整合與權限",
        header_unsaved_badge: "未儲存",
        header_btn_import: "匯入",
        header_btn_export: "匯出",
        header_btn_reset_page: "重設此頁",
        header_btn_reset_all: "全部重設",
        backup_reset_section_title: "設定備份與重設",
        backup_import_title: "匯入設定",
        backup_import_desc: "從已匯出的設定檔載入並套用設定。",
        backup_export_title: "匯出設定",
        backup_export_desc: "儲存目前設定的脫敏快照，用於備份或遷移。",
        backup_reset_all_title: "重設全部設定",
        backup_reset_all_desc: "二次確認後將全部設定模組恢復為預設值。",
        declarative_settings_count_template: "{count} 項設定",
        declarative_reset_to_default: "還原預設值",
        declarative_record_shortcut: "錄製快捷鍵",
        soft_restart_badge_required: "需要重新啟動",
        soft_restart_badge_deferred: "已延後重新啟動",
        soft_restart_badge_applied: "已套用",
        soft_restart_summary_single_required: "{title}（{change}）將在重新啟動後生效。",
        soft_restart_summary_multi_required: "{count} 項設定將在重新啟動後生效。",
        soft_restart_summary_single_deferred: "{title}（{change}）將在下次重新啟動時生效。",
        soft_restart_summary_multi_deferred: "{count} 項待重新啟動變更將在下次重新啟動時生效。",
        soft_restart_summary_applied: "待重新啟動變更已生效。",
        soft_restart_detail_row_template: "{title}：{change}",
        soft_restart_btn_show_details: "檢視詳情",
        soft_restart_btn_hide_details: "收合詳情",
        soft_restart_btn_revert: "還原變更",
        soft_restart_btn_later: "稍後",
        soft_restart_btn_restart_now: "立即重新啟動",
        soft_restart_btn_dismiss: "關閉",
        soft_restart_value_empty: "（空）",
        dialog_btn_cancel: "取消",
        dialog_btn_ok: "確定",
        dialog_unknown_fields_title: "已保留未辨識的設定項目",
        dialog_unknown_fields_message: "偵測到 {count} 個未辨識的設定項目（{preview}）。儲存時將原樣保留，不會修改。",
        dialog_unknown_fields_cancel: "保留並繼續",
        dialog_reset_domain_title: "重設「{domain}」設定？",
        dialog_reset_domain_message: "將此頁全部設定還原為預設值。其他頁面的設定不受影響。",
        dialog_reset_all_title: "重設全部設定？",
        dialog_reset_all_message: "將全部設定還原為預設值，並清除所有頁面的自訂覆寫。",
        dialog_mcp_ui_control_title: "啟用 MCP UI 操控能力？",
        dialog_mcp_ui_control_message: "已連線的 MCP 用戶端將能夠觸發指標點擊、鍵盤輸入與視窗擷取。",
        dialog_mcp_ui_control_confirm: "啟用 UI 操控",
        dialog_mcp_remote_title: "啟用跨裝置 MCP 遠端存取？",
        dialog_mcp_remote_message: "MCP HTTP 端點將在網路介面上監聽，並強制啟用 Bearer 權杖驗證。",
        dialog_mcp_remote_confirm: "啟用遠端存取",
        dialog_shortcuts_conflict_title: "覆寫衝突的快捷鍵？",
        dialog_shortcuts_conflict_message: "{chord} 目前已指派給 {conflicting}。重新指派給 {command} 將移除原有繫結。",
        dialog_shortcuts_conflict_confirm: "覆寫快捷鍵",
        dialog_shortcuts_reset_title: "還原預設快捷鍵？",
        dialog_shortcuts_reset_message: "將清除全部自訂鍵位繫結，並還原為目前預設方案的預設值。",
        dialog_shortcuts_reset_confirm: "還原預設",
        dialog_storage_migration_title: "確認切換資料根目錄？",
        dialog_storage_migration_existing_message: "目標位置（{target}）已存在 {count} 個項目。確認後將切換資料根目錄，並需要軟重啟生效。",
        dialog_storage_migration_empty_message: "將資料根目錄切換至 {target}，並在下次軟重啟時遷移目前資料。",
        dialog_storage_migration_confirm: "確認切換",
        mcp_transport_disabled: "已停用",
        mcp_transport_stdio_only: "僅 Stdio IPC",
        mcp_transport_loopback_http: "本機回環 HTTP (127.0.0.1)",
        mcp_transport_cross_device_http: "跨裝置 HTTP",
        mcp_status_running_badge: "執行中",
        mcp_status_stopped_badge: "已停止",
        mcp_status_running_template: "執行中 · {endpoint}（{sessions} 個作用中工作階段）",
        mcp_status_stopped_default: "MCP 服務已停止",
        mcp_enable_title: "啟用 MCP 服務",
        mcp_stdio_title: "Stdio IPC 通道",
        mcp_stdio_desc: "允許本機子處理程序用戶端透過標準輸入輸出進行通訊",
        mcp_transport_title: "傳輸模式",
        mcp_transport_desc: "本機回環 HTTP 僅限本機存取；跨裝置 HTTP 需明確二次確認",
        mcp_bind_host_port_title: "監聽位址與連接埠",
        mcp_token_title: "回環位址強制 Bearer Token 驗證",
        mcp_token_empty_hint: "啟動服務時將自動產生存取權杖",
        mcp_token_preview_template: "權杖預覽：{preview}",
        mcp_btn_rotate_token: "輪換權杖",
        mcp_allowlist_title: "允許的主機與來源（白名單）",
        mcp_allowlist_summary_template: "{hosts} 個主機，{origins} 個來源",
        mcp_allowed_hosts_placeholder: "允許的主機（逗號分隔）",
        mcp_allowed_origins_placeholder: "允許的來源（逗號分隔）",
        mcp_cap_read_only_title: "唯讀能力權限",
        mcp_cap_read_only_desc: "允許 MCP 用戶端檢視應用程式狀態並執行唯讀查詢",
        mcp_cap_write_title: "寫入能力權限",
        mcp_cap_write_desc: "允許 MCP 用戶端建立、修改或刪除應用程式資料",
        mcp_cap_ui_control_title: "介面操控能力權限",
        mcp_cap_ui_control_desc: "允許模擬指標點擊、鍵盤輸入與視窗擷取（預設關閉，開啟需二次確認）",
        mcp_cap_admin_title: "管理員能力權限",
        mcp_cap_admin_desc: "允許執行管理命令與診斷注入器（預設關閉）",
        diag_log_level_error: "錯誤",
        diag_log_level_warn: "警告",
        diag_log_level_info: "資訊",
        diag_log_level_debug: "偵錯",
        diag_log_level_trace: "追蹤",
        diag_perf_tier_power_saver: "節能優先",
        diag_perf_tier_balanced: "均衡模式",
        diag_perf_tier_performance: "效能優先",
        diag_health_healthy: "健康",
        diag_health_degraded: "輕微波動",
        diag_health_critical: "超限警示",
        diag_perf_gate_title: "效能狀態與目標檔位",
        diag_perf_summary_template: "狀態：{status} · P95 {p95} ms · {mem} MiB",
        diag_log_level_title: "執行日誌層級",
        diag_log_level_desc: "調整執行階段診斷日誌的輸出詳細程度",
        diag_log_to_file_title: "將日誌寫入本機檔案",
        diag_log_to_file_desc_default: "在本機持久化儲存診斷日誌檔案",
        diag_log_dir_template: "日誌目錄：{dir}",
        diag_btn_open_log_dir: "開啟日誌目錄",
        diag_devtools_title: "應用程式內 DevTools 主控台",
        diag_devtools_desc: "啟用內建 DevTools 檢查器與主控台視窗",
        diag_btn_open_console: "開啟主控台",
        diag_telemetry_title: "匿名診斷遙測",
        diag_telemetry_desc: "分享匿名化的當機與效能統計指標（預設關閉）",
        diag_bundle_title: "離線遮罩診斷封包",
        diag_bundle_desc_default: "產生已自動遮罩本機路徑與存取權杖的離線診斷封包",
        diag_btn_export_bundle: "匯出診斷封包",
        diag_btn_exporting_bundle: "正在匯出...",
        input_context_menu_compact: "精簡現代",
        input_context_menu_full: "完整經典",
        input_shuangpin_microsoft: "微軟雙拼",
        input_shuangpin_xiaohe: "小鶴雙拼",
        input_shuangpin_ziranma: "自然碼",
        input_shuangpin_sogou: "搜狗雙拼",
        input_shuangpin_smart_abc: "智慧 ABC",
        input_shuangpin_ziguang: "紫光雙拼",
        input_wheel_multiplier_title: "滾輪捲動倍率",
        input_drag_threshold_title: "滑鼠拖曳防抖閾值",
        drag_guard_enabled_title: "防誤拖曳保護",
        drag_guard_enabled_desc: "攔截快速誤甩與擦邊誤落；關閉後仍保留自落攔截、目標校驗與 Esc 取消",
        drag_guard_preset_title: "防誤拖曳預設檔位",
        drag_guard_preset_desc: "選擇靈敏度預設（關閉保護會保留目前檔位與微調參數）",
        drag_guard_preset_relaxed: "敏捷",
        drag_guard_preset_standard: "標準",
        drag_guard_preset_strict: "嚴格",
        drag_guard_advanced_title: "防誤拖曳進階參數",
        drag_guard_advanced_desc: "微調起拖位移、意圖武裝時長、目標停留確認與原點取消半徑",
        drag_guard_start_dp_title: "起拖位移閾值",
        drag_guard_min_intent_ms_title: "意圖武裝時長",
        drag_guard_mutating_dwell_ms_title: "變更落點首次停留",
        drag_guard_mutating_chain_dwell_ms_title: "變更落點連拖停留",
        drag_guard_destructive_hold_ms_title: "高危落點首次停留",
        drag_guard_origin_cancel_radius_dp_title: "原點取消區半徑",
        drag_guard_reset_default_title: "還原防誤拖曳預設值",
        drag_guard_reset_default_action: "還原預設",
        input_click_cooldown_title: "單擊誤觸冷卻時間",
        input_click_cooldown_disabled: "已停用（0 ms）",
        input_click_cooldown_off: "關閉",
        input_context_menu_title: "預設右鍵選單模式",
        input_context_menu_desc: "選擇精簡現代右鍵選單或完整經典右鍵選單",
        input_dropdown_footer_title: "下拉選單快捷鍵提示頁尾",
        input_dropdown_footer_desc: "在輸入下拉浮層底部顯示鍵盤導覽快捷鍵提示",
        input_quanpin_title: "全拼搜尋匹配",
        input_quanpin_desc: "使用完整漢語拼音匹配中文設定標題與關鍵字",
        input_shuangpin_title: "雙拼搜尋匹配",
        input_shuangpin_desc: "使用雙拼按鍵編碼匹配中文設定項目",
        input_shuangpin_scheme_title: "雙拼鍵位方案",
        input_shuangpin_scheme_desc: "選擇設定檢索支援的 6 套雙拼鍵位方案之一",
        input_initials_title: "拼音首字母匹配",
        input_initials_desc: "依漢字拼音首字母快速匹配中文設定名稱",
        workspace_persistence_restore_all: "恢復全部分頁",
        workspace_persistence_pinned_only: "僅恢復釘選分頁",
        workspace_persistence_clean_start: "全新空白啟動",
        workspace_restore_session_title: "啟動時恢復上次工作階段",
        workspace_restore_session_desc: "應用程式啟動時自動重新開啟上次工作階段的分頁與視窗",
        workspace_confirm_multi_close_title: "關閉多個分頁前確認",
        workspace_confirm_multi_close_desc: "關閉包含多個已開啟分頁的視窗時顯示確認提示",
        workspace_recent_tabs_title: "最近關閉分頁保留上限",
        workspace_recent_tabs_desc_template: "最多保留 {count} 個最近關閉的分頁",
        workspace_recent_tabs_option_template: "{count} 個分頁",
        workspace_tab_min_width_title: "分頁最小寬度",
        workspace_tab_max_width_title: "分頁最大寬度",
        workspace_vertical_tabs_title: "垂直分頁",
        workspace_vertical_tabs_desc: "將已開啟的分頁排列在可摺疊的側邊導覽列中",
        workspace_vertical_tabs_pin_title: "釘選垂直分頁列",
        workspace_vertical_tabs_pin_desc: "保持垂直分頁列始終展開，不自動收合",
        workspace_vertical_tabs_width_title: "垂直分頁列寬度",
        workspace_tab_hover_preview_title: "分頁懸停預覽",
        workspace_tab_hover_preview_desc: "滑鼠懸停在非作用中分頁上時顯示摘要預覽卡片",
        workspace_tab_live_preview_title: "即時內容縮圖預覽",
        workspace_tab_live_preview_desc: "在分頁懸停卡片中即時算繪頁面內容縮圖",
        workspace_show_welcome_title: "啟動時顯示歡迎頁",
        workspace_show_welcome_desc: "開啟全新工作區時自動顯示新手引導歡迎概覽頁",
        workspace_persistence_title: "頁面持久化策略",
        workspace_persistence_desc: "控制兩次啟動之間如何恢復已開啟的頁面",
        shortcuts_active_preset_title: "目前預設方案",
        shortcuts_active_preset_desc_template: "目前方案：{preset}",
        shortcuts_all_scopes: "全部作用域",
        shortcuts_filter_title: "依作用域與關鍵字篩選",
        shortcuts_filter_desc_template: "{commands} 條命令，{conflicts} 處衝突",
        shortcuts_search_placeholder: "搜尋命令名稱或快捷鍵",
        shortcuts_conflicts_only_title: "僅顯示衝突項目",
        shortcuts_conflicts_only_desc: "僅保留同一作用域內存在按鍵衝突的命令條目",
        shortcuts_import_export_title: "匯入、匯出與重設",
        shortcuts_import_export_desc_default: "匯入 JSON 鍵位覆寫、匯出 Markdown 速查表或恢復預設快捷鍵",
        shortcuts_btn_import_json: "匯入 JSON",
        shortcuts_btn_export_markdown: "匯出 Markdown",
        shortcuts_btn_reset_defaults: "恢復預設",
        shortcuts_section_bindings: "命令快捷鍵繫結",
        shortcuts_empty_title: "找不到符合的快捷鍵",
        shortcuts_empty_desc: "請調整作用域篩選條件或搜尋關鍵字以檢視可用的命令繫結。",
        shortcuts_unbound: "未繫結",
        shortcuts_conflict_suffix_template: "（衝突：{conflicts}）",
        shortcuts_btn_cancel_recording: "取消錄製",
        shortcuts_btn_record_binding: "錄製快捷鍵",
        sys_launch_at_login_title: "登入時自動啟動",
        sys_launch_at_login_desc_supported: "登入系統後自動啟動本應用程式",
        sys_launch_at_login_desc_unsupported: "目前平台暫不支援開機自啟整合",
        sys_start_minimized_title: "啟動時最小化至系統匣",
        sys_start_minimized_desc_supported: "靜默啟動至系統匣而不自動彈出主視窗",
        sys_start_minimized_desc_unsupported: "目前平台暫不支援系統匣整合",
        sys_reopen_welcome_title: "重新開啟歡迎頁",
        sys_reopen_welcome_desc_default: "再次顯示新手引導歡迎概覽頁面",
        sys_btn_open_welcome: "開啟歡迎頁",
        sys_section_permissions: "應用程式能力權限",
        sys_permissions_empty_title: "尚未註冊任何能力權限",
        sys_permissions_empty_desc: "宿主應用程式註冊能力權限項目後將在此處統一顯示。",
        sys_permission_updated_template: "{desc} · 更新於 {ts}",
        sys_audit_trail_title: "權限稽核記錄",
        sys_audit_trail_desc_template: "{count} 筆記錄 · 最新：{id} {action}（{ts}）",
        sys_hide_recent_taskbar_title: "在工作列隱藏最近使用的項目",
        sys_hide_recent_taskbar_desc: "阻止最近存取的工作區與文件出現在系統工作列跳轉清單中",
        sys_redact_paths_title: "匯出報告時遮罩本機路徑",
        sys_redact_paths_desc: "在匯出的報告中將使用者主目錄與本機檔案路徑替換為遮罩預留位置",
        storage_data_root_standard: "標準使用者資料目錄",
        storage_data_root_portable: "可攜模式（程式同級目錄）",
        storage_data_root_custom: "自訂目錄",
        storage_cache_dir_title: "快取目錄",
        storage_cache_dir_desc_default: "預設應用程式快取目錄",
        storage_cache_dir_placeholder: "預設快取資料夾",
        storage_max_cache_title: "最大快取容量",
        storage_auto_clean_title: "自動清理遺失資源快取",
        storage_auto_clean_desc: "當來源檔案被移除時自動清理孤立的快取條目",
        storage_data_root_mode_title: "資料根目錄模式",
        storage_data_root_mode_desc: "切換資料根目錄將顯示遷移確認並在軟重啟後生效",
        storage_custom_root_title: "自訂資料根目錄路徑",
        storage_custom_root_desc_default: "切換至自訂資料根目錄模式前請先指定目標資料夾路徑",
        storage_custom_root_placeholder: "輸入自訂資料目錄路徑",
        storage_btn_switch_migrate: "切換並遷移",
        storage_reset_section_title: "重設與清理",
        storage_reset_safe_title: "安全快取清理",
        storage_reset_safe_desc: "清理可重建快取，不更動偏好設定與使用者資料。",
        storage_reset_safe_btn: "安全清理",
        storage_reset_soft_title: "軟重設",
        storage_reset_soft_desc: "清理安全快取並還原偏好狀態（不含破壞性資料與獨立控制項）。",
        storage_reset_soft_btn: "執行軟重設",
        storage_reset_hard_title: "硬重設",
        storage_reset_hard_desc: "重設所有預設勾選項（受保護的獨立控制項除非明確勾選，否則保持排除）。",
        storage_reset_hard_btn: "執行硬重設",
        storage_reset_selected_title: "已選清理項",
        storage_reset_selected_empty_desc: "於下方勾選一項或多項後可執行自訂清理。",
        storage_reset_selected_count_suffix: "項已選待清理。",
        storage_reset_run_selected_btn: "執行已選項",
        storage_reset_tier_safe: "安全快取",
        storage_reset_tier_preference: "偏好狀態",
        storage_reset_tier_destructive: "破壞性資料",
        storage_reset_requires_restart: "需重啟生效",
        storage_reset_irreversible: "不可復原",
        section_general: "一般",
        section_advanced: "進階",
    };

    /// 日语（`ja-JP`）静态文案表。
    pub const JA: Self = Self {
        settings_title: "設定",
        search_placeholder: "設定の検索",
        search_no_results: "一致する設定が見つかりません",
        search_results_title: "検索結果",
        search_shortcut_footer_caption: "矢印キーで候補を選択",
        search_shortcut_popover_title: "検索ショートカット",
        search_shortcut_navigate: "選択を移動",
        search_shortcut_open: "設定を開く",
        search_shortcut_clear: "検索をクリア",
        reset_module: "このセクションをリセット",
        reset_all: "すべての既定値を復元",
        back: "戻る",
        system_default: "システム既定",
        toggle_on: "オン",
        toggle_off: "オフ",

        appearance_title: "外観",
        appearance_description: "テーマモード、サーフェスマテリアル、アクセントカラー",
        background_title: "背景",
        background_description: "デスクトップ背景マテリアル、画像、単色、スライドショー、動画、ぼかし、スクリム",
        display_title: "表示とフォント",
        display_description: "UI スケール、インターフェースフォント、等幅フォント、文字サイズ",
        language_title: "言語と地域",
        language_description: "表示言語と地域フォーマットの設定",
        network_title: "ネットワークとプロキシ",
        network_description: "共有ネットワークプロファイル、プロキシ設定、URL ミラー高速化ルール",
        updates_title: "更新",
        updates_description: "更新の確認、差分ダウンロード、リリースノート、再起動による適用",
        prompts_behavior_title: "確認と動作",
        prompts_behavior_description: "記憶済みの確認ダイアログ、ウィンドウを閉じる動作、UI DevTools ポリシー",

        theme_label: "アプリテーマ",
        theme_description: "アプリに表示するテーマモードを選択します",
        theme_system: "システム設定を使用",
        theme_light: "ライト",
        theme_dark: "ダーク",
        theme_high_contrast: "ハイコントラスト",
        surface_style_label: "サーフェスマテリアル",
        surface_style_description: "カード、パネル、オーバーレイの質感を選択します",
        surface_style_acrylic: "アクリル (すりガラス)",
        surface_style_solid: "ソリッド (不透明)",
        surface_style_translucent: "半透明 (Translucent)",
        surface_style_flat: "フラット (Flat)",
        accent_label: "アクセントカラー",
        accent_system: "システムに従う",
        accent_manual: "手動",
        accent_brand: "ブランドプリセット",
        accent_custom: "カスタムカラー",
        accent_recent: "最近使用した色",
        accent_title_bar_label: "タイトルバーとウィンドウ境界線にアクセントカラーを表示",
        backdrop_label: "背景マテリアル",
        backdrop_description: "ウィンドウの背景マテリアルを選択します",
        backdrop_disabled_high_contrast: "ハイコントラスト テーマが有効な場合は使用できません",
        backdrop_disabled_transparency_off: "システムの透明効果がオフの場合は使用できません",
        backdrop_disabled_unsupported_platform: "現在のプラットフォームではこの背景マテリアルはサポートされていません",
        backdrop_mica: "Mica",
        backdrop_tabbed: "Mica Alt (Tabbed)",
        backdrop_acrylic: "Acrylic",
        backdrop_none: "なし (単色)",
        page_background_mode_label: "ページ背景モード",
        page_background_mode_description: "各コンテンツページでウィンドウ背景を透かすか単色サーフェスを使うかを選択します。ハイコントラストまたは透明効果オフ時は自動で単色に戻ります",
        page_background_follow_window: "ウィンドウに従う",
        page_background_solid: "単色",
        typography_label: "フォントとタイポグラフィ",
        backdrop_strength_label: "背景マテリアルの強さ",
        backdrop_strength_description: "Mica、Tabbed、Acrylic 背景マテリアルのブレンド強度を調整します",
        corner_label: "角丸システム",
        corner_description: "全体の角丸プリセット、半径スケール、スーパー楕円曲率を調整します",
        corner_preset_sharp: "なし (直角)",
        corner_preset_css_round: "標準 (CSS n=2)",
        corner_preset_xiaomi: "Xiaomi スーパー楕円 (n=3)",
        corner_preset_ios: "iOS 連続角丸 (n=4.5)",
        corner_preset_custom: "カスタム",
        corner_radius_scale_label: "角丸スケール",
        corner_radius_scale_description: "カード、コントロール、オーバーレイの角丸半径を拡大縮小します",
        corner_scale_none: "なし",
        corner_scale_compact: "コンパクト",
        corner_scale_standard: "標準",
        corner_scale_generous: "大きめ",
        corner_curvature_label: "スーパー楕円曲率 (n)",
        corner_curvature_note: "スーパー楕円 |x|^n + |y|^n = 1 で描画されます。OS ネイティブウィンドウ枠は DWM の離散段階（直角 / 小 / 標準）に制限されます。",
        corner_preview_title: "角丸ライブプレビュー",
        corner_preview_sharp_readout: "直角 · 0px",
        corner_preview_reference_legend: "外側の淡い輪郭線は標準 CSS n = 2.0 円弧を示します",
        corner_preview_reference_exact: "標準 CSS n = 2.0 円弧と一致しています",
        corner_preview_pill_exempt_note: "ピル型コントロールは正円を維持します",
        corner_preview_a11y_label: "スーパー楕円角丸のライブプレビュー",
        appearance_section_theme_material: "テーマとマテリアル",
        appearance_section_details: "インターフェースと操作の細部",
        outline_focus_label: "アウトラインとフォーカス",
        outline_focus_description: "選択アウトラインの幅、外向きフィット間隔、フォーカスリングの表示方針を調整します",
        outline_primary_width_label: "アウトライン主幅",
        outline_primary_width_description: "選択アウトラインの幅（1.0–4.0 px）を設定し、フォーカスリング線幅を比例連動させます",
        outline_light_focus_hint: "ライトフォーカス (0.75x)",
        outline_focus_ring_hint: "フォーカスリング",
        outline_outset_gap_label: "外向きフィット間隔",
        outline_outset_gap_description: "要素境界と外向きアウトラインの間隔（0.0–4.0 px）を調整します",
        outline_gap_flush_hint: "密着",
        outline_preset_custom: "カスタム",
        outline_primary_width_custom_label: "カスタムアウトライン幅",
        outline_outset_gap_custom_label: "カスタム外向き間隔",
        focus_visual_policy_label: "フォーカスリング表示ポリシー",
        focus_visual_policy_description: "高コントラストのフォーカスリングをキーボード操作時のみ表示するか常に表示するか選択します（選択アウトラインには影響しません）",
        focus_policy_auto: "キーボード操作時のみ",
        focus_policy_always: "常に表示",
        tab_width_mode_label: "タブ幅モード",
        tab_width_mode_description: "タブをタイトルに応じて自動調整するか、一定の固定幅にするかを選択します",
        tab_width_mode_adaptive: "自動調整",
        tab_width_mode_fixed: "固定幅",
        tab_fixed_width_label: "固定タブ幅",
        tab_fixed_width_description: "固定幅モードで使用するタブ幅（100–280 dp）を設定します",

        background_mode_label: "背景をカスタマイズ",
        background_follow_desktop: "デスクトップに従う",
        background_follow_desktop_description: "デスクトップ壁紙および Mica / Acrylic 背景マテリアルと同期します",
        background_no_picture_selected: "画像が選択されていません",
        background_no_album_folder_selected: "アルバムフォルダーが選択されていません",
        background_no_video_selected: "動画が選択されていません",
        action_apply: "適用",
        background_picture: "画像",
        background_solid_color: "単色",
        background_slideshow: "スライドショー",
        background_video: "動画",
        background_none: "なし",
        background_live_motion: "ライブモーション",
        background_layer_backdrop_title: "ウィンドウ背景マテリアル（下層）",
        background_layer_content_title: "背景コンテンツ（上層）",
        background_content_kind_label: "コンテンツの種類",
        background_source_label: "ソース",
        background_source_custom: "カスタム",
        background_live_motion_preset_label: "プリセット",
        background_live_motion_preset_placeholder: "プリセット未設定",
        background_live_motion_sync_accent_label: "アクセントカラーを同期",
        background_live_motion_speed_label: "モーション速度",
        background_lm_preset_vector_field: "精密ベクトル場",
        background_lm_preset_neural_topology: "ニューラルトポロジー",
        background_lm_preset_latent_manifold: "潜在空間マニホールド",
        background_lm_preset_attention_matrix: "アテンション行列",
        background_lm_preset_dot_matrix: "ドットマトリクス波",
        background_lm_preset_topo_contours: "等高線ウェーブ",
        background_lm_preset_fluid_mesh: "フルイドメッシュ",
        background_lm_preset_silk_ribbons: "シルクリボン",
        background_lm_preset_prism_facets: "プリズム屈折",
        background_lm_preset_ambient_drift: "アンビエントドリフト",
        background_lm_density_label: "密度",
        background_lm_density_simple: "シンプル",
        background_lm_density_medium: "標準",
        background_lm_density_dense: "精密",
        background_lm_density_ultra_dense: "超高密度",
        background_lm_tone_label: "カラートーン",
        background_lm_tone_muted_accent: "控えめアクセント",
        background_lm_tone_editorial_dual: "チタンデュアル",
        background_lm_tone_swiss_mono: "スイスモノクロ",
        background_lm_dimension_label: "次元",
        background_lm_dimension_2d: "2D",
        background_lm_dimension_3d: "3D",
        background_lm_rotate_3d_label: "3D 回転",
        background_lm_slow_unfocused_label: "非フォーカス時に減速",
        background_lm_slow_unfocused_desc: "非フォーカス時は滑らかなフレームレートを保ちつつ再生速度を落とし、フォーカス復帰時に滑らかに戻します。",
        background_browse_picture: "写真を参照",
        background_browse_folder: "フォルダーを参照",
        background_browse_video: "動画を参照",
        background_fit_label: "調整方法を選択",
        background_fit_fill: "ページ幅に合わせる",
        background_fit_fit: "ページに合わせる",
        background_fit_stretch: "拡大して表示",
        background_fit_tile: "並べて表示",
        background_fit_center: "中央に表示",
        background_fit_span: "スパン",
        background_blur_label: "背景のぼかし",
        background_opacity_label: "背景の不透明度",
        background_scrim_label: "可読性スクリム",
        background_slideshow_interval_label: "画像の切り替え間隔",
        background_slideshow_shuffle_label: "画像をシャッフル再生",

        ui_scale_label: "UI スケール",
        ui_font_label: "インターフェースフォント",
        mono_font_label: "等幅フォント",
        font_scale_label: "文字スケール",
        frame_pacing_label: "フレームレート制御",
        frame_pacing_description: "通常描画をディスプレイのリフレッシュレートに同期し、操作中のみ低遅延加速を有効化します",
        frame_pacing_telemetry_label: "ディスプレイ検出と制御ステータス",
        frame_pacing_display_refresh_label: "モニター",
        frame_pacing_effective_cap_label: "有効上限",
        frame_pacing_actual_present_label: "表示モード",
        frame_pacing_measured_fps_label: "実測",
        frame_pacing_boost_active: "操作ブースト中",
        frame_pacing_boost_standby: "通常ペーシング",
        frame_pacing_suspended: "一時停止 (0 FPS)",
        frame_pacing_base_cap_label: "通常・アニメーション上限",
        frame_pacing_base_cap_description: "通常描画とアニメーションの上限を制御します（モニター同期で自動追従）",
        frame_pacing_cap_match_display: "ディスプレイのリフレッシュレートに合わせる",
        frame_pacing_cap_unlimited: "無制限",
        frame_pacing_low_latency_label: "低遅延アクティブ操作",
        frame_pacing_low_latency_description: "ドラッグ、スクロール、キー長押し、有効なホバー変化時に低遅延予算を有効化し、空白領域の空振りでは発動しません",
        frame_pacing_interactive_cap_label: "アクティブ操作の周波数上限",
        frame_pacing_interactive_cap_description: "アクティブ操作中の上限周波数です（既定は無制限）。省電力向けに上限を選択することもできます",
        frame_pacing_interactive_follow_prefix: "入力に追従（最大",
        frame_pacing_interactive_follow_suffix: "）",
        frame_pacing_present_sync_label: "表示同期モード",
        frame_pacing_present_sync_description: "スワップチェーンの表示同期とティアリング防止動作を制御します",
        frame_pacing_sync_auto: "自動（ティアリングなし）",
        frame_pacing_sync_strict_vsync: "厳格 VSync",
        frame_pacing_sync_low_latency_tearing: "低遅延（ティアリング許可）",
        frame_pacing_strict_vsync_notice_prefix: "厳格 VSync が有効です：ハードウェア VSync により有効フレームレートは現在のモニター更新率（",
        frame_pacing_strict_vsync_notice_suffix: "）以下に制限されます。",
        frame_pacing_interactive_cap_disabled_reason: "インタラクティブ上限を設定するには、先に低遅延インタラクションを有効にしてください",
        frame_pacing_immediate_unsupported_reason: "現在の表示パイプラインは Immediate プレゼンモードをサポートしていません",
        frame_pacing_unfocused_idle_label: "非アクティブ時の降フレーム",
        frame_pacing_unfocused_idle_description: "ウィンドウが非アクティブかつアイドル状態になった後にフレームレートを制限します",
        frame_pacing_unfocused_keep_active: "制限なし（通常上限を維持）",

        display_language_label: "表示言語",
        language_follow_system: "システムに従う",
        date_time_section_title: "日付と時刻の形式",
        date_time_preview_title: "ライブプレビュー",
        date_time_preview_date_label: "日付",
        date_time_preview_time_label: "時刻",
        date_time_preview_full_label: "完全",
        date_time_preview_source_system: "ソース：システム地域形式に従う",
        date_time_preview_source_app: "ソース：アプリの表示言語に従う",
        date_time_region_policy_label: "地域形式ポリシー",
        date_time_region_policy_description: "月名・曜日・午前/午後ラベルおよび「システムに従う」の基準を選択します",
        date_time_region_follow_system: "システムに従う",
        date_time_region_follow_app: "アプリ言語に従う",
        date_time_date_format_label: "日付の形式",
        date_time_date_format_description: "アプリ内での日付の表示形式プリセットを選択します",
        date_format_system: "システムに従う",
        date_format_iso8601: "ISO 8601",
        date_format_ymd_slash: "年/月/日",
        date_format_ymd_dot: "年.月.日",
        date_format_mdy_slash: "月/日/年",
        date_format_dmy_slash: "日/月/年",
        date_format_dmy_dot: "日.月.年",
        date_format_dmy_dash: "日-月-年",
        date_format_localized_short: "ローカライズ短形式",
        date_format_localized_medium: "ローカライズ中形式",
        date_format_localized_long: "ローカライズ長形式",
        date_time_clock_format_label: "時刻の形式",
        date_time_clock_format_description: "24時間制または12時間制の表示を選択します",
        clock_format_system: "システムに従う",
        clock_format_24h: "24時間制",
        clock_format_12h: "12時間制",
        date_time_seconds_display_label: "秒の表示",
        date_time_seconds_display_description: "通常の時刻表示に秒を含めるかどうかを設定します",
        seconds_display_system: "システムに従う",
        seconds_display_show: "秒を表示",
        seconds_display_hide: "秒を非表示",

        animation_speed_label: "既定のアニメーション速度",
        animations_label: "アニメーション",
        animations_status_enabled: "有効",
        animations_status_off: "オフ",
        animations_status_reduced_system: "システムの視差効果低減に追従",
        animations_status_reduced_on: "視差効果低減が有効",
        animation_speed_follow_default: "既定に従う",
        motion_cat_movement_label: "移動・画面遷移アニメーション",
        motion_cat_surface_fade_label: "表示・マテリアル遷移",
        motion_cat_scrolling_label: "スムーズスクロールと慣性",
        motion_cat_decorative_label: "装飾・ループモーション",
        motion_cat_decorative_subtitle: "スケルトンシマー、ローディングスピナー、アイコンのホバー微動およびループ装飾",
        motion_cat_layout_transition_label: "レイアウト・リスト遷移",
        reduced_motion_label: "視差効果を減らす",
        reduced_motion_system: "システムに従う",
        reduced_motion_on: "常にオン",
        reduced_motion_off: "常にオフ",

        network_unsaved_banner: "未保存のネットワーク変更があります",
        network_btn_save: "保存して適用",
        network_btn_discard: "破棄",
        network_profile_label: "構成ソース",
        network_profile_shared: "共有プロファイル",
        network_profile_override: "アプリ個別上書き",
        network_btn_import: "インポート",
        network_btn_export: "エクスポート",
        network_proxy_section: "プロキシ設定",
        network_proxy_mode_label: "プロキシモード",
        network_proxy_auto: "自動 (システム)",
        network_proxy_manual: "手動",
        network_proxy_direct: "直接接続 (プロキシなし)",
        network_proxy_detected_label: "検出されたシステムプロキシ",
        network_proxy_none_detected: "直接接続 / 未検出",
        network_proxy_redetect: "再検出",
        network_proxy_protocol_label: "プロトコル",
        network_proxy_host_label: "プロキシホスト",
        network_proxy_port_label: "ポート",
        network_proxy_bypass_label: "バイパスリスト",
        network_proxy_timeout_label: "リクエストタイムアウト",
        network_download_section: "ダウンロード高速化",
        network_download_mode_label: "ダウンロードスレッドモード",
        network_download_mode_desc: "固定スレッド数を選ぶか、回線状況に応じて自動調整します",
        network_download_mode_manual: "手動固定",
        network_download_mode_adaptive: "スマート自動調整（既定）",
        network_download_manual_threads_label: "ダウンロードスレッド数",
        network_download_manual_threads_desc: "更新のダウンロード時に同時に使用する接続数",
        network_download_adaptive_max_label: "最大スレッド上限",
        network_download_adaptive_max_desc: "自動調整時に許可する最大スレッド数",
        network_download_adaptive_auto: "自動（デバイスに合わせる）",
        network_download_default_suffix: "（既定）",
        network_btn_test_connectivity: "接続テスト",
        network_connectivity_desc: "更新サーバーと現在のプロキシ設定の到達性を確認します",
        network_connectivity_action: "今すぐテスト",
        network_connectivity_err_tls: "TLS/証明書の検証に失敗しました。システム時刻・プロキシ・セキュリティ設定を確認してください。",
        network_connectivity_err_timeout: "接続がタイムアウトしました。ネットワーク接続またはミラーソースを確認してください。",
        network_connectivity_err_dns: "DNS 解決に失敗しました。ネットワーク接続・DNS・プロキシ設定を確認してください。",
        network_connectivity_err_refused: "サーバーまたはプロキシによって接続が拒否されました。プロキシ設定を確認してください。",
        network_connectivity_err_generic: "ネットワーク接続に失敗しました。プロキシ設定または別のミラーソースを試してください。",
        network_mirrors_section: "高速化ミラーソース",
        network_mirrors_list_title: "ミラーソース一覧",
        network_mirror_rule_default_prefix: "ミラールール",
        network_mirror_routing_label: "ミラールーティングポリシー",
        network_mirror_routing_desc: "地域とレイテンシによる自動選択、直接接続のみ、またはミラー優先を制御します",
        network_mirror_routing_auto: "自動 (地域と速度)",
        network_mirror_routing_direct: "直接接続のみ (オリジン)",
        network_mirror_routing_mirror_first: "ミラー優先",
        network_mirrors_empty: "ミラーソースが設定されていません。プリセットから追加、カスタムルール作成、またはインポートしてください。",
        network_mirrors_add_skeleton: "カスタムルールを追加",
        network_mirrors_preset_placeholder: "プリセットから追加...",
        network_advanced_section: "詳細設定 / プロファイル管理",
        network_advanced_desc: "リクエストタイムアウト、共有プロファイルソース、インポート/エクスポート",
        network_mirrors_probe_all: "レイテンシ計測",
        network_mirrors_sort_latency: "レイテンシ順に並べ替え",
        network_mirror_mode_prefix: "プレフィックス付与",
        network_mirror_mode_host: "ホスト置換",
        network_mirror_mode_template: "パステンプレート",
        network_mirror_name_label: "ルール名",
        network_mirror_name_placeholder: "例: GitHub ミラー",
        network_mirror_hosts_label: "一致ホスト",
        network_mirror_hosts_desc: "カンマ区切りのホストまたは URL プレフィックス（*.domain 対応）",
        network_mirror_hosts_placeholder: "github.com, raw.githubusercontent.com",
        network_mirror_target_label: "ターゲット URL",
        network_mirror_template_label: "パステンプレート",
        network_mirror_target_placeholder: "https://mirror.example.com/",
        network_mirror_template_placeholder: "https://mirror.example.com/{url}",
        network_mirror_template_hint: "プレースホルダー: {url}, {scheme}, {host}, {path}, {query}, {url_no_scheme}",
        network_mirror_preview_label: "リアルタイム書き換えプレビュー",
        network_mirror_preview_unavailable: "有効なターゲットまたはテンプレートを入力するとプレビューが表示されます",
        network_mirror_preview_valid: "有効",
        network_mirror_preview_invalid: "無効",
        network_mirror_undo_banner: "ミラールールを削除しました",
        network_mirror_undo_btn: "元に戻す",
        network_mirror_save_blocked: "保存する前に無効な有効化済みミラールールを修正してください。",
        network_mirror_bypass_proxy: "プロキシをバイパス",
        network_mirror_fallback: "失敗時はオリジンへフォールバック",
        network_mirror_probe_one: "計測",
        network_mirror_target_empty: "対象ミラー URL 未設定",
        network_mirror_remove: "削除",
        network_mirrors_restore_builtin: "組み込みプリセットを復元",
        network_mirror_builtin_badge: "組み込み",
        network_mirror_custom_badge: "カスタム",
        network_mirror_status_unreachable: "到達不可",
        network_mirror_status_probing: "計測中...",
        network_mirror_overview_label: "ルール概要",
        network_mirror_hosts_any: "すべての一致ホスト",
        network_mirror_probe_detail_failed: "計測失敗",
        network_mirror_mode_label: "書き換えモード",
        network_mirror_actions_label: "順序と操作",

        updates_status_idle: "更新を確認できます",
        updates_status_checking: "更新を確認しています...",
        updates_status_up_to_date: "最新の状態です",
        updates_status_available: "利用可能な更新があります",
        updates_status_downloading: "更新をダウンロードしています...",
        updates_status_verifying: "整合性と署名を検証しています...",
        updates_status_staging: "更新パッケージを準備しています...",
        updates_status_ready_restart: "再起動して更新する準備ができました",
        updates_status_failed: "更新に失敗しました",
        updates_status_cancelled: "更新をキャンセルしました",
        updates_status_managed: "外部パッケージマネージャー管理",
        updates_btn_check: "更新を確認",
        updates_btn_download: "ダウンロードしてインストール",
        updates_btn_cancel: "キャンセル",
        updates_btn_restart_now: "今すぐ再起動",
        updates_btn_retry: "再試行",
        updates_btn_open_network: "ネットワーク設定を開く",
        updates_current_version_label: "現在のバージョン",
        updates_last_checked_label: "最終確認",
        updates_never_checked: "未確認",
        updates_delta_title: "差分アップデート",
        updates_delta_full_title: "フルパッケージアップデート",
        updates_release_notes_title: "新機能・変更点",
        updates_release_notes_subtitle: "リリースノートを表示",
        updates_release_notes_empty: "安定性の向上と不具合の修正が含まれます。",
        updates_uac_hint: "再起動時に管理者権限 (UAC) の許可が求められます。",
        updates_readonly_hint: "読み取り専用または外部管理フォルダーにインストールされているため、アプリ内更新は無効です。",
        updates_more_options_section: "その他のオプション",
        updates_channel_label: "リリースチャネル",
        updates_channel_stable: "安定版 (Stable)",
        updates_channel_preview: "プレビュー版 (Preview)",
        updates_auto_check_label: "更新を自動的に確認する",
        updates_auto_download_label: "更新を自動的にダウンロードする",
        updates_auto_download_desc: "作業を妨げずに新しい更新をバックグラウンドで静かにダウンロードします",
        updates_apply_on_exit_label: "アプリ終了時に準備済みの更新を適用する",
        updates_status_paused: "ダウンロードを一時停止しました",
        updates_status_paused_hint: "途中までダウンロードしたデータは保存されており、再開できます",
        updates_btn_pause: "一時停止",
        updates_btn_resume: "ダウンロードを再開",
        updates_btn_retry_download: "再開 / 再試行",
        updates_btn_retry_check: "確認を再試行",
        updates_progress_title: "更新をダウンロード中",
        updates_progress_paused_title: "更新のダウンロードを一時停止中",
        updates_metric_speed: "速度",
        updates_metric_eta: "残り時間",
        updates_metric_mirror: "ミラー",
        updates_mirror_direct: "直接接続",
        updates_delta_saved_label: "差分節約",
        updates_stage_downloading_prefix: "ダウンロード中",
        updates_multi_source_template: "マルチソース ({count}) · メイン: {name}",
        updates_failed_retry_count: "再試行回数",
        updates_failed_can_resume_hint: "再開用の部分ダウンロードを保持しています",
        updates_manual_download_title: "手動ダウンロード",
        updates_manual_download_subtitle: "直接ダウンロードリンクやリリースページをコピーまたはブラウザーで開きます",
        updates_manual_download_empty: "ダウンロードリンクを取得するには、先に更新を確認してください。",
        updates_link_mirror_label: "ミラー直リンク",
        updates_link_direct_label: "オリジナル直リンク",
        updates_link_release_page_label: "リリースページ",
        updates_btn_copy_link: "リンクをコピー",
        updates_btn_open_link: "ブラウザーで開く",
        updates_local_package_title: "ローカルパッケージから更新",
        updates_local_package_subtitle: "ローカルの .zip または .tar.gz / .tgz アーカイブをオフラインで検証・準備します",
        updates_local_package_path_placeholder: ".zip / .tar.gz / .tgz パッケージのパスを選択または貼り付け...",
        updates_local_package_browse_tooltip: "ローカルパッケージを参照...",
        updates_local_package_sha256_placeholder: "任意の SHA-256 チェックサム",
        updates_btn_verify_install: "検証してインストール",
        updates_local_unverified_title: "ローカル手動インポート (リモートハッシュ未検証)",
        updates_local_unverified_desc: "アーカイブ構造の安全性チェックは通過しましたが、リモートまたは手動の SHA-256 参照値が指定されていません。",

        prompts_section_remembered_title: "記憶済みの確認設定",
        prompts_section_remembered_subtitle: "「次回から表示しない」で記憶された確認ダイアログの選択を確認・変更・削除します",
        prompts_empty_state: "記憶済みの確認設定はありません",
        prompts_action_ask_every_time: "毎回確認する (記憶を解除)",
        prompts_btn_clear_one: "クリア",
        prompts_btn_clear_all: "すべてクリア",
        prompts_badge_session_only: "このセッションのみ",
        prompts_badge_unregistered: "未登録の旧キー",
        prompts_section_behavior_title: "ウィンドウとデバッグの動作",
        prompts_window_close_label: "ウィンドウを閉じる動作",
        prompts_window_close_description: "メインウィンドウを閉じたときの動作を選択します",
        prompts_window_close_ask: "毎回確認する",
        prompts_window_close_minimize_to_tray: "トレイに最小化",
        prompts_window_close_exit: "アプリを終了",
        prompts_devtools_label: "UI DevTools",
        prompts_devtools_description: "F12 ショートカットとコンテキストメニューの検査ツールを制御します",
        prompts_devtools_enabled: "有効",
        prompts_devtools_hotkey_only: "ホットキーのみ (F12)",
        prompts_devtools_disabled: "無効",
        prompts_devtools_btn_open: "開く (F12)",
        prompts_loading_delay_label: "読み込みプレースホルダー遅延",
        prompts_loading_delay_description: "高速な操作でのちらつきを防ぐため、読み込みインジケーターやスケルトン表示までの待機時間を設定します",
        sidebar_reorder_insert_sep_above: "上に区切り線を挿入",
        sidebar_reorder_insert_sep_below: "下に区切り線を挿入",
        sidebar_reorder_move_into_new_group: "新しいグループに移動",
        sidebar_reorder_remove_from_group: "グループから削除",
        sidebar_reorder_new_group: "新しいグループ",
        sidebar_reorder_add_sep: "区切り線を追加",
        sidebar_reorder_rename_group: "グループ名を変更",
        sidebar_reorder_ungroup: "グループを解除",
        sidebar_reorder_delete_sep: "区切り線を削除",
        sidebar_reorder_reset_default: "既定の順序に戻す",
        sidebar_reorder_default_group_title: "新しいグループ",
        workspace_title: "ワークスペース",
        input_and_search_title: "入力と検索",
        shortcuts_title: "ショートカット",
        storage_title: "ストレージ",
        diagnostics_title: "診断とパフォーマンス",
        mcp_title: "MCP サービス",
        system_and_permissions_title: "システムと権限",
        header_unsaved_badge: "未保存",
        header_btn_import: "インポート",
        header_btn_export: "エクスポート",
        header_btn_reset_page: "このページをリセット",
        header_btn_reset_all: "すべてリセット",
        backup_reset_section_title: "バックアップとリセット",
        backup_import_title: "設定をインポート",
        backup_import_desc: "エクスポートした設定ファイルから設定を読み込んで適用します。",
        backup_export_title: "設定をエクスポート",
        backup_export_desc: "バックアップや共有用に現在の設定のマスク済みスナップショットを保存します。",
        backup_reset_all_title: "すべての設定をリセット",
        backup_reset_all_desc: "確認後にすべての設定モジュールを既定値に戻します。",
        declarative_settings_count_template: "{count} 件の設定",
        declarative_reset_to_default: "デフォルトに戻す",
        declarative_record_shortcut: "ショートカットを記録",
        soft_restart_badge_required: "再起動が必要",
        soft_restart_badge_deferred: "再起動を保留中",
        soft_restart_badge_applied: "適用済み",
        soft_restart_summary_single_required: "{title}（{change}）は再起動後に反映されます。",
        soft_restart_summary_multi_required: "{count} 件の設定は再起動後に反映されます。",
        soft_restart_summary_single_deferred: "{title}（{change}）は次回の再起動時に反映されます。",
        soft_restart_summary_multi_deferred: "{count} 件の保留中の変更は次回の再起動時に反映されます。",
        soft_restart_summary_applied: "再起動が必要な変更が適用されました。",
        soft_restart_detail_row_template: "{title}：{change}",
        soft_restart_btn_show_details: "詳細を表示",
        soft_restart_btn_hide_details: "詳細を隠す",
        soft_restart_btn_revert: "変更を元に戻す",
        soft_restart_btn_later: "後で",
        soft_restart_btn_restart_now: "今すぐ再起動",
        soft_restart_btn_dismiss: "閉じる",
        soft_restart_value_empty: "（空）",
        dialog_btn_cancel: "キャンセル",
        dialog_btn_ok: "OK",
        dialog_unknown_fields_title: "不明な設定項目を保持しました",
        dialog_unknown_fields_message: "{count} 件の不明な設定項目（{preview}）が見つかりました。保存時に変更せず保持されます。",
        dialog_unknown_fields_cancel: "保持して続行",
        dialog_reset_domain_title: "「{domain}」の設定をリセットしますか？",
        dialog_reset_domain_message: "このページのすべての設定をデフォルト値に戻します。他のページには影響しません。",
        dialog_reset_all_title: "すべての設定をリセットしますか？",
        dialog_reset_all_message: "すべての設定をデフォルト値に戻し、全ページのカスタム上書きをクリアします。",
        dialog_mcp_ui_control_title: "MCP UI 操作を有効にしますか？",
        dialog_mcp_ui_control_message: "接続された MCP クライアントがポインタークリック、キーボード入力、ウィンドウキャプチャを実行できるようになります。",
        dialog_mcp_ui_control_confirm: "UI 操作を有効化",
        dialog_mcp_remote_title: "デバイス間の MCP アクセスを有効にしますか？",
        dialog_mcp_remote_message: "MCP HTTP エンドポイントがネットワークインターフェースで待ち受け、Bearer トークン認証が強制されます。",
        dialog_mcp_remote_confirm: "リモートアクセスを有効化",
        dialog_shortcuts_conflict_title: "競合するショートカットを再割り当てしますか？",
        dialog_shortcuts_conflict_message: "{chord} は現在 {conflicting} に割り当てられています。{command} に再割り当てすると既存の割り当ては解除されます。",
        dialog_shortcuts_conflict_confirm: "再割り当て",
        dialog_shortcuts_reset_title: "ショートカットをデフォルトに戻しますか？",
        dialog_shortcuts_reset_message: "すべてのカスタムキー割り当てがクリアされ、現在のプリセットのデフォルトに戻ります。",
        dialog_shortcuts_reset_confirm: "ショートカットをリセット",
        dialog_storage_migration_title: "データルートの変更を確認しますか？",
        dialog_storage_migration_existing_message: "指定先（{target}）には既に {count} 件の項目が存在します。確定するとデータルートが切り替わり、再起動が必要になります。",
        dialog_storage_migration_empty_message: "データルートを {target} に切り替え、次回の再起動時に現在のデータを移行します。",
        dialog_storage_migration_confirm: "切り替えを確定",
        mcp_transport_disabled: "無効",
        mcp_transport_stdio_only: "Stdio IPC のみ",
        mcp_transport_loopback_http: "ループバック HTTP (127.0.0.1)",
        mcp_transport_cross_device_http: "クロスデバイス HTTP",
        mcp_status_running_badge: "実行中",
        mcp_status_stopped_badge: "停止中",
        mcp_status_running_template: "実行中 · {endpoint}（アクティブセッション {sessions} 件）",
        mcp_status_stopped_default: "MCP サービスは停止しています",
        mcp_enable_title: "MCP サービスを有効にする",
        mcp_stdio_title: "Stdio IPC チャネル",
        mcp_stdio_desc: "ローカル子プロセスのクライアントが標準入出力経由で通信できるようにします",
        mcp_transport_title: "トランスポートモード",
        mcp_transport_desc: "ループバック HTTP はローカル専用です。クロスデバイス HTTP には明示的な確認が必要です",
        mcp_bind_host_port_title: "バインドホストとポート",
        mcp_token_title: "ループバックでもベアラートークン認証を必須にする",
        mcp_token_empty_hint: "トークンは起動時に自動生成されます",
        mcp_token_preview_template: "トークンプレビュー: {preview}",
        mcp_btn_rotate_token: "トークンを更新",
        mcp_allowlist_title: "許可ホストとオリジン",
        mcp_allowlist_summary_template: "ホスト {hosts} 件、オリジン {origins} 件",
        mcp_allowed_hosts_placeholder: "許可ホスト（カンマ区切り）",
        mcp_allowed_origins_placeholder: "許可オリジン（カンマ区切り）",
        mcp_cap_read_only_title: "読み取り専用権限",
        mcp_cap_read_only_desc: "MCP クライアントによるアプリ状態の参照と読み取り専用クエリを許可します",
        mcp_cap_write_title: "書き込み権限",
        mcp_cap_write_desc: "MCP クライアントによるアプリデータの作成・変更・削除を許可します",
        mcp_cap_ui_control_title: "UI 操作権限",
        mcp_cap_ui_control_desc: "クリック・入力・ウィンドウ取得を許可します（既定オフ、有効化には確認が必要）",
        mcp_cap_admin_title: "管理者権限",
        mcp_cap_admin_desc: "管理コマンドおよび診断インジェクタの実行を許可します（既定オフ）",
        diag_log_level_error: "エラー",
        diag_log_level_warn: "警告",
        diag_log_level_info: "情報",
        diag_log_level_debug: "デバッグ",
        diag_log_level_trace: "トレース",
        diag_perf_tier_power_saver: "省電力",
        diag_perf_tier_balanced: "バランス",
        diag_perf_tier_performance: "パフォーマンス",
        diag_health_healthy: "正常",
        diag_health_degraded: "低下",
        diag_health_critical: "危険",
        diag_perf_gate_title: "パフォーマンス健全性と目標ティア",
        diag_perf_summary_template: "状態: {status} · P95 {p95} ms · {mem} MiB",
        diag_log_level_title: "実行時ログレベル",
        diag_log_level_desc: "実行時の診断ログの詳細度を調整します",
        diag_log_to_file_title: "ログをファイルへ書き出す",
        diag_log_to_file_desc_default: "診断ログをローカルに保存します",
        diag_log_dir_template: "ログディレクトリ: {dir}",
        diag_btn_open_log_dir: "ログフォルダを開く",
        diag_devtools_title: "アプリ内 DevTools コンソール",
        diag_devtools_desc: "内蔵の DevTools インスペクタとコンソールウィンドウを有効にします",
        diag_btn_open_console: "コンソールを開く",
        diag_telemetry_title: "匿名の診断テレメトリ",
        diag_telemetry_desc: "匿名化されたクラッシュおよびパフォーマンス指標を共有します（既定オフ）",
        diag_bundle_title: "オフライン匿名化診断バンドル",
        diag_bundle_desc_default: "ローカルパスやトークンをマスクしたオフライン診断バンドルを生成します",
        diag_btn_export_bundle: "バンドルを書き出す",
        diag_btn_exporting_bundle: "書き出し中...",
        input_context_menu_compact: "コンパクト",
        input_context_menu_full: "フル表示",
        input_shuangpin_microsoft: "Microsoft 双拼",
        input_shuangpin_xiaohe: "小鶴双拼",
        input_shuangpin_ziranma: "自然碼双拼",
        input_shuangpin_sogou: "Sogou 双拼",
        input_shuangpin_smart_abc: "スマート ABC",
        input_shuangpin_ziguang: "紫光双拼",
        input_wheel_multiplier_title: "ホイールスクロール倍率",
        input_drag_threshold_title: "マウスドラッグ開始しきい値",
        drag_guard_enabled_title: "誤ドラッグ防止",
        drag_guard_enabled_desc: "素早い誤操作やかすめ落としを防止します（無効時でも自己ドロップ防止と Esc キャンセルは有効です）",
        drag_guard_preset_title: "誤ドラッグ防止プリセット",
        drag_guard_preset_desc: "感度プリセットを選択します（無効にしても現在のプリセットと微調整値は保持されます）",
        drag_guard_preset_relaxed: "軽快",
        drag_guard_preset_standard: "標準",
        drag_guard_preset_strict: "厳格",
        drag_guard_advanced_title: "誤ドラッグ防止の詳細設定",
        drag_guard_advanced_desc: "開始距離、意図確定時間、ターゲット滞在時間、原点キャンセル半径を微調整します",
        drag_guard_start_dp_title: "ドラッグ開始しきい値",
        drag_guard_min_intent_ms_title: "意図確定時間",
        drag_guard_mutating_dwell_ms_title: "変更ターゲット初回滞在時間",
        drag_guard_mutating_chain_dwell_ms_title: "変更ターゲット連続滞在時間",
        drag_guard_destructive_hold_ms_title: "破壊的ターゲット初回保持時間",
        drag_guard_origin_cancel_radius_dp_title: "原点キャンセル半径",
        drag_guard_reset_default_title: "誤ドラッグ防止を既定に戻す",
        drag_guard_reset_default_action: "リセット",
        input_click_cooldown_title: "シングルクリック誤操作防止クールダウン",
        input_click_cooldown_disabled: "無効（0 ms）",
        input_click_cooldown_off: "オフ",
        input_context_menu_title: "既定のコンテキストメニュー形式",
        input_context_menu_desc: "コンパクトなモダンメニューまたは従来のフルメニューを選択します",
        input_dropdown_footer_title: "ドロップダウン下部のショートカットヒント",
        input_dropdown_footer_desc: "入力ドロップダウンの下部にキーボード操作ヒントを表示します",
        input_quanpin_title: "全ピンイン検索一致",
        input_quanpin_desc: "フルピンインで中国語の設定タイトルとキーワードを検索します",
        input_shuangpin_title: "双ピンイン検索一致",
        input_shuangpin_desc: "ダブルピンインのキー入力で中国語の設定項目を検索します",
        input_shuangpin_scheme_title: "双ピンイン配列方式",
        input_shuangpin_scheme_desc: "設定検索で使用する 6 種類の双ピンイン配列から選択します",
        input_initials_title: "ピンイン頭文字一致",
        input_initials_desc: "中国語設定名のピンイン頭文字で一致検索します",
        workspace_persistence_restore_all: "すべてのタブを復元",
        workspace_persistence_pinned_only: "固定タブのみ復元",
        workspace_persistence_clean_start: "クリーン起動",
        workspace_restore_session_title: "前回のセッションを復元",
        workspace_restore_session_desc: "起動時に前回のタブとウィンドウを自動的に開き直します",
        workspace_confirm_multi_close_title: "複数タブを閉じる前に確認",
        workspace_confirm_multi_close_desc: "複数のタブが開いたウィンドウを閉じる際に確認を求めます",
        workspace_recent_tabs_title: "最近閉じたタブの保持上限",
        workspace_recent_tabs_desc_template: "最近閉じたタブを最大 {count} 件まで保持",
        workspace_recent_tabs_option_template: "{count} タブ",
        workspace_tab_min_width_title: "タブの最小幅",
        workspace_tab_max_width_title: "タブの最大幅",
        workspace_vertical_tabs_title: "垂直タブ",
        workspace_vertical_tabs_desc: "開いているタブを折りたたみ可能なサイドバーに配置します",
        workspace_vertical_tabs_pin_title: "垂直タブバーを固定",
        workspace_vertical_tabs_pin_desc: "垂直タブバーを自動折りたたみせず常に展開したままにします",
        workspace_vertical_tabs_width_title: "垂直タブバーの幅",
        workspace_tab_hover_preview_title: "タブのホバープレビュー",
        workspace_tab_hover_preview_desc: "非アクティブなタブにカーソルを合わせると概要カードを表示します",
        workspace_tab_live_preview_title: "ライブコンテンツプレビュー",
        workspace_tab_live_preview_desc: "タブのホバーカード内にライブのコンテンツサムネイルを表示します",
        workspace_show_welcome_title: "起動時にようこそページを表示",
        workspace_show_welcome_desc: "新しいワークスペースの起動時にオンボーディング概要を開きます",
        workspace_persistence_title: "ページ永続化ポリシー",
        workspace_persistence_desc: "再起動時に開いていたページをどのように復元するか制御します",
        shortcuts_active_preset_title: "アクティブなプリセット",
        shortcuts_active_preset_desc_template: "プリセット: {preset}",
        shortcuts_all_scopes: "すべてのスコープ",
        shortcuts_filter_title: "スコープとキーワードで絞り込み",
        shortcuts_filter_desc_template: "コマンド {commands} 件、競合 {conflicts} 件",
        shortcuts_search_placeholder: "コマンドまたはショートカットを検索",
        shortcuts_conflicts_only_title: "競合のみ表示",
        shortcuts_conflicts_only_desc: "同じスコープ内でキーが競合しているコマンドのみ表示します",
        shortcuts_import_export_title: "インポート・エクスポート・リセット",
        shortcuts_import_export_desc_default: "JSON のインポート、Markdown チートシート書き出し、または既定値への復元を行います",
        shortcuts_btn_import_json: "JSON をインポート",
        shortcuts_btn_export_markdown: "Markdown を書き出す",
        shortcuts_btn_reset_defaults: "既定値に戻す",
        shortcuts_section_bindings: "コマンドバインド",
        shortcuts_empty_title: "一致するショートカットがありません",
        shortcuts_empty_desc: "スコープフィルタや検索キーワードを変更して利用可能なバインドを表示してください。",
        shortcuts_unbound: "未割り当て",
        shortcuts_conflict_suffix_template: "（競合: {conflicts}）",
        shortcuts_btn_cancel_recording: "記録をキャンセル",
        shortcuts_btn_record_binding: "キーを記録",
        sys_launch_at_login_title: "ログイン時に起動",
        sys_launch_at_login_desc_supported: "サインイン時にアプリを自動的に起動します",
        sys_launch_at_login_desc_unsupported: "このプラットフォームでは自動起動統合を利用できません",
        sys_start_minimized_title: "トレイに最小化して起動",
        sys_start_minimized_desc_supported: "メインウィンドウを開かずシステムトレイへ静かに起動します",
        sys_start_minimized_desc_unsupported: "このプラットフォームではシステムトレイ統合を利用できません",
        sys_reopen_welcome_title: "ようこそページを再度開く",
        sys_reopen_welcome_desc_default: "オンボーディング用のようこそ概要を再度表示します",
        sys_btn_open_welcome: "ようこそページを開く",
        sys_section_permissions: "アプリ機能権限",
        sys_permissions_empty_title: "登録済みの機能権限はありません",
        sys_permissions_empty_desc: "ホストアプリが機能権限を登録するとここに表示されます。",
        sys_permission_updated_template: "{desc} · 更新日時 {ts}",
        sys_audit_trail_title: "権限監査ログ",
        sys_audit_trail_desc_template: "{count} 件の記録 · 最新: {id} {action}（{ts}）",
        sys_hide_recent_taskbar_title: "タスクバーの最近使った項目を隠す",
        sys_hide_recent_taskbar_desc: "最近使ったワークスペースやドキュメントが OS のジャンプリストに表示されないようにします",
        sys_redact_paths_title: "エクスポート時のローカルパスをマスク",
        sys_redact_paths_desc: "エクスポートしたレポート内のホームディレクトリやローカルパスをプレースホルダーに置換します",
        storage_data_root_standard: "標準ユーザーデータ",
        storage_data_root_portable: "ポータブル（実行ファイル横）",
        storage_data_root_custom: "カスタムディレクトリ",
        storage_cache_dir_title: "キャッシュディレクトリ",
        storage_cache_dir_desc_default: "既定のアプリキャッシュディレクトリ",
        storage_cache_dir_placeholder: "既定のキャッシュフォルダ",
        storage_max_cache_title: "最大キャッシュサイズ",
        storage_auto_clean_title: "欠損アセットを自動クリーンアップ",
        storage_auto_clean_desc: "元ファイルが削除された際に孤立したキャッシュ項目を自動整理します",
        storage_data_root_mode_title: "データルートモード",
        storage_data_root_mode_desc: "データルートの切り替え時は移行確認が表示され、ソフト再起動が必要です",
        storage_custom_root_title: "カスタムデータルートパス",
        storage_custom_root_desc_default: "カスタムデータルートモードへ切り替える前にフォルダパスを指定してください",
        storage_custom_root_placeholder: "カスタムデータディレクトリのパス",
        storage_btn_switch_migrate: "切り替えて移行",
        storage_reset_section_title: "リセットとクリーンアップ",
        storage_reset_safe_title: "安全なキャッシュ消去",
        storage_reset_safe_desc: "設定やユーザーデータに触れず再生成可能なキャッシュのみ消去します。",
        storage_reset_safe_btn: "安全消去",
        storage_reset_soft_title: "ソフトリセット",
        storage_reset_soft_desc: "安全なキャッシュを消去し設定状態を復元します（破壊的データと専用制御は除外）。",
        storage_reset_soft_btn: "ソフトリセット",
        storage_reset_hard_title: "ハードリセット",
        storage_reset_hard_desc: "既定選択の項目をリセットします（保護された専用制御は明示選択時のみ対象）。",
        storage_reset_hard_btn: "ハードリセット",
        storage_reset_selected_title: "選択中の項目",
        storage_reset_selected_empty_desc: "下から項目を選択してカスタムクリーンアップを実行します。",
        storage_reset_selected_count_suffix: "件選択中。",
        storage_reset_run_selected_btn: "選択項目を実行",
        storage_reset_tier_safe: "安全なキャッシュ",
        storage_reset_tier_preference: "設定状態",
        storage_reset_tier_destructive: "破壊的データ",
        storage_reset_requires_restart: "再起動が必要",
        storage_reset_irreversible: "復元不可",
        section_general: "一般",
        section_advanced: "詳細設定",
    };

    /// 韩语（`ko-KR`）静态文案表。
    pub const KO: Self = Self {
        settings_title: "설정",
        search_placeholder: "설정 찾기",
        search_no_results: "일치하는 설정을 찾을 수 없습니다",
        search_results_title: "검색 결과",
        search_shortcut_footer_caption: "방향키로 결과 이동",
        search_shortcut_popover_title: "검색 단축키",
        search_shortcut_navigate: "선택 이동",
        search_shortcut_open: "설정 열기",
        search_shortcut_clear: "검색 지우기",
        reset_module: "섹션 초기화",
        reset_all: "모든 기본값 복원",
        back: "뒤로",
        system_default: "시스템 기본값",
        toggle_on: "켬",
        toggle_off: "끔",

        appearance_title: "모양",
        appearance_description: "테마 모드, 표면 재질 및 강조 색",
        background_title: "배경",
        background_description: "데스크톱 배경 재질, 사진, 단색, 슬라이드 쇼, 비디오, 흐림 및 스크림",
        display_title: "디스플레이 및 글꼴",
        display_description: "인터페이스 배율, UI 글꼴, 고정폭 글꼴 및 텍스트 크기",
        language_title: "언어 및 지역",
        language_description: "표시 언어 및 지역 서식 기본 설정",
        network_title: "네트워크 및 프록시",
        network_description: "공유 네트워크 프로필, 프록시 구성 및 URL 미러 가속 규칙",
        updates_title: "업데이트",
        updates_description: "업데이트 확인, 증분 델타 다운로드, 릴리스 정보 및 재시작 적용",
        prompts_behavior_title: "프롬프트 및 동작",
        prompts_behavior_description: "기억된 확인 프롬프트, 창 닫기 동작 및 UI DevTools 정책",

        theme_label: "앱 테마",
        theme_description: "이 앱에 표시할 모드를 선택합니다",
        theme_system: "시스템 설정 사용",
        theme_light: "라이트",
        theme_dark: "다크",
        theme_high_contrast: "고대비",
        surface_style_label: "표면 재질",
        surface_style_description: "카드, 패널 및 오버레이의 렌더링 재질을 선택합니다",
        surface_style_acrylic: "아크릴 (반투명 흐림)",
        surface_style_solid: "단색 (Solid)",
        surface_style_translucent: "반투명 (Translucent)",
        surface_style_flat: "플랫 (Flat)",
        accent_label: "강조 색",
        accent_system: "시스템 따르기",
        accent_manual: "수동",
        accent_brand: "브랜드 프리셋",
        accent_custom: "사용자 지정 색",
        accent_recent: "최근 사용한 색",
        accent_title_bar_label: "제목 표시줄 및 창 테두리에 강조 색 표시",
        backdrop_label: "배경 재질",
        backdrop_description: "창 배경 재질을 선택합니다",
        backdrop_disabled_high_contrast: "고대비 테마가 활성화된 동안에는 사용할 수 없습니다",
        backdrop_disabled_transparency_off: "시스템 투명 효과가 꺼져 있는 동안에는 사용할 수 없습니다",
        backdrop_disabled_unsupported_platform: "현재 플랫폼에서는 이 창 배경 재질을 지원하지 않습니다",
        backdrop_mica: "Mica",
        backdrop_tabbed: "Mica Alt (Tabbed)",
        backdrop_acrylic: "Acrylic",
        backdrop_none: "없음 (단색)",
        page_background_mode_label: "페이지 배경 모드",
        page_background_mode_description: "각 콘텐츠 페이지가 창 배경을 비출지 단색 표면을 사용할지 선택합니다. 고대비 또는 투명 효과 해제 시 자동으로 단색으로 전환됩니다",
        page_background_follow_window: "창 배경 따르기",
        page_background_solid: "단색",
        typography_label: "글꼴 및 타이포그래피",
        backdrop_strength_label: "배경 재질 강도",
        backdrop_strength_description: "Mica, Tabbed 또는 Acrylic 배경 재질의 혼합 강도를 조절합니다",
        corner_label: "모서리 시스템",
        corner_description: "전역 모서리 곡선 프리셋, 반경 배율 또는 초타원 곡률을 조정합니다",
        corner_preset_sharp: "없음 (직각)",
        corner_preset_css_round: "표준 (CSS n=2)",
        corner_preset_xiaomi: "Xiaomi 초타원 (n=3)",
        corner_preset_ios: "iOS 연속 모서리 (n=4.5)",
        corner_preset_custom: "사용자 지정",
        corner_radius_scale_label: "모서리 반경 배율",
        corner_radius_scale_description: "카드, 컨트롤 및 오버레이의 모서리 반경을 조정합니다",
        corner_scale_none: "없음",
        corner_scale_compact: "좁게",
        corner_scale_standard: "표준",
        corner_scale_generous: "넓게",
        corner_curvature_label: "초타원 곡률 (n)",
        corner_curvature_note: "초타원 |x|^n + |y|^n = 1 수식으로 렌더링됩니다. 네이티브 OS 창 테두리는 이산 DWM 단계(직각 / 작게 / 둥글게)로 제한됩니다.",
        corner_preview_title: "실시간 모서리 미리보기",
        corner_preview_sharp_readout: "직각 · 0px",
        corner_preview_reference_legend: "바깥쪽 연한 윤곽선은 표준 CSS n = 2.0 원호를 나타냅니다",
        corner_preview_reference_exact: "표준 CSS n = 2.0 원호와 일치합니다",
        corner_preview_pill_exempt_note: "필 형태 컨트롤은 원형을 유지합니다",
        corner_preview_a11y_label: "실시간 초타원 모서리 미리보기",
        appearance_section_theme_material: "테마 및 재질",
        appearance_section_details: "인터페이스 및 상호작용 세부 정보",
        outline_focus_label: "외곽선 및 포커스",
        outline_focus_description: "선택 외곽선 너비, 바깥쪽 맞춤 간격 및 포커스 링 표시 정책을 조정합니다",
        outline_primary_width_label: "외곽선 기본 너비",
        outline_primary_width_description: "선택 외곽선 너비(1.0–4.0 px)를 설정하며 포커스 링 두께도 비례하여 조정됩니다",
        outline_light_focus_hint: "약한 포커스 (0.75x)",
        outline_focus_ring_hint: "포커스 링",
        outline_outset_gap_label: "바깥쪽 맞춤 간격",
        outline_outset_gap_description: "요소 경계와 바깥쪽 외곽선 사이의 간격(0.0–4.0 px)을 조정합니다",
        outline_gap_flush_hint: "밀착",
        outline_preset_custom: "사용자 지정",
        outline_primary_width_custom_label: "사용자 지정 외곽선 너비",
        outline_outset_gap_custom_label: "사용자 지정 바깥쪽 간격",
        focus_visual_policy_label: "포커스 링 표시 정책",
        focus_visual_policy_description: "고대비 포커스 링을 키보드 탐색 시에만 표시하거나 항상 표시합니다(선택 외곽선에는 영향을 주지 않음)",
        focus_policy_auto: "키보드 탐색 시에만",
        focus_policy_always: "항상 표시",
        tab_width_mode_label: "탭 너비 모드",
        tab_width_mode_description: "탭 너비를 제목 길이에 맞춰 자동 조정할지 또는 균일한 고정 너비로 유지할지 선택합니다",
        tab_width_mode_adaptive: "자동 맞춤",
        tab_width_mode_fixed: "고정 너비",
        tab_fixed_width_label: "고정 탭 너비",
        tab_fixed_width_description: "고정 너비 모드에서 사용할 균일한 탭 너비(100–280 dp)를 설정합니다",

        background_mode_label: "배경 개인 설정",
        background_follow_desktop: "데스크톱 따르기",
        background_follow_desktop_description: "데스크톱 배경 화면 및 Mica / Acrylic 배경 재질과 동기화합니다",
        background_no_picture_selected: "선택된 사진 없음",
        background_no_album_folder_selected: "선택된 앨범 폴더 없음",
        background_no_video_selected: "선택된 비디오 없음",
        action_apply: "적용",
        background_picture: "사진",
        background_solid_color: "단색",
        background_slideshow: "슬라이드 쇼",
        background_video: "비디오",
        background_none: "없음",
        background_live_motion: "라이브 모션",
        background_layer_backdrop_title: "창 배경 재질 (하단 레이어)",
        background_layer_content_title: "배경 콘텐츠 (상단 레이어)",
        background_content_kind_label: "콘텐츠 유형",
        background_source_label: "소스",
        background_source_custom: "사용자 지정",
        background_live_motion_preset_label: "프리셋",
        background_live_motion_preset_placeholder: "프리셋 대기 중",
        background_live_motion_sync_accent_label: "강조 색 동기화",
        background_live_motion_speed_label: "모션 속도",
        background_lm_preset_vector_field: "정밀 벡터장",
        background_lm_preset_neural_topology: "뉴럴 토폴로지",
        background_lm_preset_latent_manifold: "잠재 공간 매니폴드",
        background_lm_preset_attention_matrix: "어텐션 매트릭스",
        background_lm_preset_dot_matrix: "도트 매트릭스 웨이브",
        background_lm_preset_topo_contours: "등고선 웨이브",
        background_lm_preset_fluid_mesh: "플루이드 메시",
        background_lm_preset_silk_ribbons: "실크 리본",
        background_lm_preset_prism_facets: "프리즘 굴절",
        background_lm_preset_ambient_drift: "앰비언트 드리프트",
        background_lm_density_label: "밀도",
        background_lm_density_simple: "간결",
        background_lm_density_medium: "보통",
        background_lm_density_dense: "정밀",
        background_lm_density_ultra_dense: "초정밀",
        background_lm_tone_label: "색조 모드",
        background_lm_tone_muted_accent: "절제 강조",
        background_lm_tone_editorial_dual: "티타늄 듀얼",
        background_lm_tone_swiss_mono: "스위스 모노",
        background_lm_dimension_label: "차원",
        background_lm_dimension_2d: "2D",
        background_lm_dimension_3d: "3D",
        background_lm_rotate_3d_label: "3D 회전",
        background_lm_slow_unfocused_label: "비활성 시 속도 늦추기",
        background_lm_slow_unfocused_desc: "창이 포커스를 잃어도 부드러운 프레임 레이트를 유지하며 재생 속도를 늦추고, 다시 포커스되면 부드럽게 복원합니다.",
        background_browse_picture: "사진 찾아보기",
        background_browse_folder: "폴더 찾아보기",
        background_browse_video: "비디오 찾아보기",
        background_fit_label: "맞춤 선택",
        background_fit_fill: "채우기",
        background_fit_fit: "맞춤",
        background_fit_stretch: "확대",
        background_fit_tile: "바둑판식 배열",
        background_fit_center: "가운데",
        background_fit_span: "스팬",
        background_blur_label: "배경 흐림",
        background_opacity_label: "배경 불투명도",
        background_scrim_label: "가독성 스크림",
        background_slideshow_interval_label: "사진 변경 주기",
        background_slideshow_shuffle_label: "사진 순서 섞기",

        ui_scale_label: "UI 배율",
        ui_font_label: "인터페이스 글꼴",
        mono_font_label: "고정폭 글꼴",
        font_scale_label: "텍스트 배율",
        frame_pacing_label: "프레임 속도 조절",
        frame_pacing_description: "일반 렌더링을 모니터 주사율에 맞추고 능동 조작 중 저지연 부스트를 활성화합니다",
        frame_pacing_telemetry_label: "감지된 디스플레이 및 조절 상태",
        frame_pacing_display_refresh_label: "모니터",
        frame_pacing_effective_cap_label: "유효 상한",
        frame_pacing_actual_present_label: "표시 모드",
        frame_pacing_measured_fps_label: "실측",
        frame_pacing_boost_active: "상호작용 부스트 활성",
        frame_pacing_boost_standby: "일반 페이싱",
        frame_pacing_suspended: "일시 중단 (0 FPS)",
        frame_pacing_base_cap_label: "일반 및 애니메이션 프레임 상한",
        frame_pacing_base_cap_description: "일반 렌더링 및 애니메이션 상한을 설정합니다(디스플레이 일치 시 자동 추적)",
        frame_pacing_cap_match_display: "디스플레이 주사율에 맞춤",
        frame_pacing_cap_unlimited: "무제한",
        frame_pacing_low_latency_label: "저지연 능동 상호작용",
        frame_pacing_low_latency_description: "드래그, 스크롤, 키 길게 누르기 및 유효한 호버 변화 시 저지연 예산을 활성화하며 빈 영역 호버에는 반응하지 않습니다",
        frame_pacing_interactive_cap_label: "능동 상호작용 주파수 상한",
        frame_pacing_interactive_cap_description: "능동 상호작용 중 최대 프레임 속도입니다(기본값: 무제한). 절전을 위해 상한을 선택할 수 있습니다",
        frame_pacing_interactive_follow_prefix: "입력 추적 (최대",
        frame_pacing_interactive_follow_suffix: ")",
        frame_pacing_present_sync_label: "표시 동기화 모드",
        frame_pacing_present_sync_description: "스왑체인 표시 모드와 티어링 방지 동기화 동작을 제어합니다",
        frame_pacing_sync_auto: "자동 (티어링 없음)",
        frame_pacing_sync_strict_vsync: "엄격한 VSync",
        frame_pacing_sync_low_latency_tearing: "저지연 (티어링 허용)",
        frame_pacing_strict_vsync_notice_prefix: "엄격한 VSync가 활성화되어 있습니다: 하드웨어 VSync가 유효 프레임 속도를 현재 모니터 주사율(",
        frame_pacing_strict_vsync_notice_suffix: ") 이하로 제한합니다.",
        frame_pacing_interactive_cap_disabled_reason: "상호작용 프레임 상한을 설정하려면 먼저 저지연 상호작용을 활성화하세요",
        frame_pacing_immediate_unsupported_reason: "현재 디스플레이 파이프라인에서 Immediate 프레젠트 모드를 지원하지 않습니다",
        frame_pacing_unfocused_idle_label: "백그라운드 비활성 프레임 제한",
        frame_pacing_unfocused_idle_description: "창이 비활성 유휴 상태가 되면 렌더링 프레임 속도를 낮춰 전력을 절약합니다",
        frame_pacing_unfocused_keep_active: "제한 없음 (일반 상한 유지)",

        display_language_label: "표시 언어",
        language_follow_system: "시스템 설정 따름",
        date_time_section_title: "날짜 및 시간 형식",
        date_time_preview_title: "실시간 미리 보기",
        date_time_preview_date_label: "날짜",
        date_time_preview_time_label: "시간",
        date_time_preview_full_label: "전체",
        date_time_preview_source_system: "출처: 시스템 지역 형식 따름",
        date_time_preview_source_app: "출처: 앱 표시 언어 따름",
        date_time_region_policy_label: "지역 형식 정책",
        date_time_region_policy_description: "월/요일 이름, 오전/오후 레이블 및 시스템 기본값의 해석 기준을 선택합니다",
        date_time_region_follow_system: "시스템 따름",
        date_time_region_follow_app: "앱 언어 따름",
        date_time_date_format_label: "날짜 형식",
        date_time_date_format_description: "앱 전체에서 날짜를 표시할 형식 프리셋을 선택합니다",
        date_format_system: "시스템 따름",
        date_format_iso8601: "ISO 8601",
        date_format_ymd_slash: "년/월/일",
        date_format_ymd_dot: "년.월.일",
        date_format_mdy_slash: "월/일/년",
        date_format_dmy_slash: "일/월/년",
        date_format_dmy_dot: "일.월.년",
        date_format_dmy_dash: "일-월-년",
        date_format_localized_short: "지역화 짧은 형식",
        date_format_localized_medium: "지역화 중간 형식",
        date_format_localized_long: "지역화 긴 형식",
        date_time_clock_format_label: "시간 형식",
        date_time_clock_format_description: "24시간제 또는 12시간제 시간 표시를 선택합니다",
        clock_format_system: "시스템 따름",
        clock_format_24h: "24시간제",
        clock_format_12h: "12시간제",
        date_time_seconds_display_label: "초 표시",
        date_time_seconds_display_description: "일반 시간 표시에서 초 단위 표시 여부를 설정합니다",
        seconds_display_system: "시스템 따름",
        seconds_display_show: "초 표시",
        seconds_display_hide: "초 숨기기",

        animation_speed_label: "기본 애니메이션 속도",
        animations_label: "애니메이션",
        animations_status_enabled: "사용",
        animations_status_off: "끔",
        animations_status_reduced_system: "시스템 동작 줄이기 따름",
        animations_status_reduced_on: "동작 줄이기 켜짐",
        animation_speed_follow_default: "기본값 따름",
        motion_cat_movement_label: "이동 및 전환 애니메이션",
        motion_cat_surface_fade_label: "표시 및 재질 전환",
        motion_cat_scrolling_label: "부드러운 스크롤 및 관성",
        motion_cat_decorative_label: "장식 및 반복 모션",
        motion_cat_decorative_subtitle: "스켈레톤 시머, 로딩 스피너, 아이콘 호버 마이크로 모션 및 반복 장식 모션",
        motion_cat_layout_transition_label: "레이아웃 및 목록 전환",
        reduced_motion_label: "동작 줄이기",
        reduced_motion_system: "시스템 따르기",
        reduced_motion_on: "항상 켬",
        reduced_motion_off: "항상 끔",

        network_unsaved_banner: "저장되지 않은 네트워크 변경 사항이 있습니다",
        network_btn_save: "저장 및 적용",
        network_btn_discard: "취소",
        network_profile_label: "구성 소스",
        network_profile_shared: "공유 프로필",
        network_profile_override: "앱 개별 재정의",
        network_btn_import: "가져오기",
        network_btn_export: "내보내기",
        network_proxy_section: "프록시 구성",
        network_proxy_mode_label: "프록시 모드",
        network_proxy_auto: "자동 (시스템)",
        network_proxy_manual: "수동",
        network_proxy_direct: "직접 연결 (프록시 없음)",
        network_proxy_detected_label: "감지된 시스템 프록시",
        network_proxy_none_detected: "직접 연결 / 감지 안 됨",
        network_proxy_redetect: "다시 감지",
        network_proxy_protocol_label: "프로토콜",
        network_proxy_host_label: "프록시 호스트",
        network_proxy_port_label: "포트",
        network_proxy_bypass_label: "우회 목록",
        network_proxy_timeout_label: "요청 시간 제한",
        network_download_section: "다운로드 가속",
        network_download_mode_label: "다운로드 스레드 모드",
        network_download_mode_desc: "고정 스레드 수를 선택하거나 네트워크 상태에 따라 자동 조절합니다",
        network_download_mode_manual: "수동 고정",
        network_download_mode_adaptive: "스마트 자동 조절(기본값)",
        network_download_manual_threads_label: "다운로드 스레드 수",
        network_download_manual_threads_desc: "업데이트 다운로드 시 동시에 사용할 연결 수",
        network_download_adaptive_max_label: "최대 스레드 한도",
        network_download_adaptive_max_desc: "자동 조절 시 허용할 최대 스레드 수",
        network_download_adaptive_auto: "자동(기기 환경에 맞춤)",
        network_download_default_suffix: "(기본값)",
        network_btn_test_connectivity: "연결 테스트",
        network_connectivity_desc: "업데이트 서버 및 현재 프록시 설정의 연결 상태를 확인합니다",
        network_connectivity_action: "지금 테스트",
        network_connectivity_err_tls: "TLS/인증서 확인에 실패했습니다. 시스템 시간, 프록시 또는 네트워크 보안 설정을 확인하세요.",
        network_connectivity_err_timeout: "연결 시간이 초과되었습니다. 네트워크 연결을 확인하거나 미러 소스를 변경해 보세요.",
        network_connectivity_err_dns: "DNS 조회에 실패했습니다. 네트워크 연결, DNS 또는 프록시 설정을 확인하세요.",
        network_connectivity_err_refused: "서버 또는 프록시가 연결을 거부했습니다. 프록시 설정을 확인한 후 다시 시도하세요.",
        network_connectivity_err_generic: "네트워크 연결에 실패했습니다. 프록시 설정을 확인하거나 다른 미러 소스를 시도하세요.",
        network_mirrors_section: "가속 미러 소스",
        network_mirrors_list_title: "미러 소스 목록",
        network_mirror_rule_default_prefix: "미러 규칙",
        network_mirror_routing_label: "미러 라우팅 정책",
        network_mirror_routing_desc: "지역 및 지연 시간 기반 자동 선택, 직접 연결만 사용 또는 미러 우선 선택",
        network_mirror_routing_auto: "자동 (지역 및 속도)",
        network_mirror_routing_direct: "직접 연결만 (원본)",
        network_mirror_routing_mirror_first: "미러 우선",
        network_mirrors_empty: "구성된 미러 소스가 없습니다. 프리셋에서 추가, 사용자 지정 규칙 생성 또는 가져오기를 사용하세요.",
        network_mirrors_add_skeleton: "사용자 지정 규칙 추가",
        network_mirrors_preset_placeholder: "프리셋에서 추가...",
        network_advanced_section: "고급 설정 / 프로필 관리",
        network_advanced_desc: "요청 시간 제한, 공유 네트워크 프로필 소스 및 가져오기/내보내기",
        network_mirrors_probe_all: "지연 시간 측정",
        network_mirrors_sort_latency: "지연 시간순 정렬",
        network_mirror_mode_prefix: "접두사 감싸기",
        network_mirror_mode_host: "호스트 교체",
        network_mirror_mode_template: "경로 템플릿",
        network_mirror_name_label: "규칙 이름",
        network_mirror_name_placeholder: "예: GitHub 미러",
        network_mirror_hosts_label: "일치 호스트",
        network_mirror_hosts_desc: "쉼표로 구분된 호스트 또는 URL 접두사 (*.domain 지원)",
        network_mirror_hosts_placeholder: "github.com, raw.githubusercontent.com",
        network_mirror_target_label: "대상 URL",
        network_mirror_template_label: "경로 템플릿",
        network_mirror_target_placeholder: "https://mirror.example.com/",
        network_mirror_template_placeholder: "https://mirror.example.com/{url}",
        network_mirror_template_hint: "자리 표시자: {url}, {scheme}, {host}, {path}, {query}, {url_no_scheme}",
        network_mirror_preview_label: "실시간 재작성 미리보기",
        network_mirror_preview_unavailable: "유효한 대상 또는 템플릿을 입력하면 미리보기가 표시됩니다",
        network_mirror_preview_valid: "유효",
        network_mirror_preview_invalid: "잘못됨",
        network_mirror_undo_banner: "미러 규칙이 제거되었습니다",
        network_mirror_undo_btn: "실행 취소",
        network_mirror_save_blocked: "저장하기 전에 잘못된 활성 미러 규칙을 수정하세요.",
        network_mirror_bypass_proxy: "프록시 우회",
        network_mirror_fallback: "실패 시 원본으로 폴백",
        network_mirror_probe_one: "측정",
        network_mirror_target_empty: "대상 미러 URL 미설정",
        network_mirror_remove: "제거",
        network_mirrors_restore_builtin: "기본 미러 프리셋 복원",
        network_mirror_builtin_badge: "기본 제공",
        network_mirror_custom_badge: "사용자 지정",
        network_mirror_status_unreachable: "연결 불가",
        network_mirror_status_probing: "측정 중...",
        network_mirror_overview_label: "규칙 개요",
        network_mirror_hosts_any: "일치하는 모든 호스트",
        network_mirror_probe_detail_failed: "측정 실패",
        network_mirror_mode_label: "재작성 모드",
        network_mirror_actions_label: "순서 및 작업",

        updates_status_idle: "업데이트 확인할 준비가 되었습니다",
        updates_status_checking: "업데이트 확인 중...",
        updates_status_up_to_date: "최신 상태입니다",
        updates_status_available: "사용 가능한 업데이트가 있습니다",
        updates_status_downloading: "업데이트 다운로드 중...",
        updates_status_verifying: "무결성 및 서명 확인 중...",
        updates_status_staging: "업데이트 패키지 준비 중...",
        updates_status_ready_restart: "재시작하여 업데이트할 준비가 되었습니다",
        updates_status_failed: "업데이트 실패",
        updates_status_cancelled: "업데이트 취소됨",
        updates_status_managed: "외부 패키지 관리자 관리",
        updates_btn_check: "업데이트 확인",
        updates_btn_download: "다운로드 및 설치",
        updates_btn_cancel: "취소",
        updates_btn_restart_now: "지금 다시 시작",
        updates_btn_retry: "다시 시도",
        updates_btn_open_network: "네트워크 설정으로 이동",
        updates_current_version_label: "현재 버전",
        updates_last_checked_label: "마지막 확인",
        updates_never_checked: "없음",
        updates_delta_title: "증분 델타 업데이트",
        updates_delta_full_title: "전체 패키지 업데이트",
        updates_release_notes_title: "새로운 기능",
        updates_release_notes_subtitle: "릴리스 정보 보기",
        updates_release_notes_empty: "안정성 개선 및 버그 수정이 포함되어 있습니다.",
        updates_uac_hint: "다시 시작할 때 관리자 권한(UAC)이 요청됩니다.",
        updates_readonly_hint: "읽기 전용 또는 외부 관리 디렉터리에 설치되어 앱 내 업데이트가 비활성화되었습니다.",
        updates_more_options_section: "추가 옵션",
        updates_channel_label: "릴리스 채널",
        updates_channel_stable: "안정판 (Stable)",
        updates_channel_preview: "미리 보기 (Preview)",
        updates_auto_check_label: "자동으로 업데이트 확인",
        updates_auto_download_label: "자동으로 업데이트 다운로드",
        updates_auto_download_desc: "작업을 방해하지 않고 백그라운드에서 새 업데이트를 조용히 다운로드합니다",
        updates_apply_on_exit_label: "앱 종료 시 준비된 업데이트 적용",
        updates_status_paused: "다운로드 일시 중지됨",
        updates_status_paused_hint: "부분 다운로드가 디스크에 저장되어 언제든 재개할 수 있습니다",
        updates_btn_pause: "일시 중지",
        updates_btn_resume: "다운로드 재개",
        updates_btn_retry_download: "재개 / 다시 시도",
        updates_btn_retry_check: "다시 확인",
        updates_progress_title: "업데이트 다운로드 중",
        updates_progress_paused_title: "업데이트 다운로드 일시 중지됨",
        updates_metric_speed: "속도",
        updates_metric_eta: "남은 시간",
        updates_metric_mirror: "미러",
        updates_mirror_direct: "직접 연결",
        updates_delta_saved_label: "절감",
        updates_stage_downloading_prefix: "다운로드 중",
        updates_multi_source_template: "다중 소스 ({count}) · 기본: {name}",
        updates_failed_retry_count: "재시도 횟수",
        updates_failed_can_resume_hint: "재개를 위해 부분 다운로드가 보존되었습니다",
        updates_manual_download_title: "수동 다운로드",
        updates_manual_download_subtitle: "직접 다운로드 링크 및 릴리스 페이지를 복사하거나 브라우저에서 엽니다",
        updates_manual_download_empty: "다운로드 링크를 가져오려면 먼저 업데이트를 확인하세요.",
        updates_link_mirror_label: "미러 직접 링크",
        updates_link_direct_label: "원본 직접 링크",
        updates_link_release_page_label: "릴리스 페이지",
        updates_btn_copy_link: "링크 복사",
        updates_btn_open_link: "브라우저에서 열기",
        updates_local_package_title: "로컬 패키지에서 업데이트",
        updates_local_package_subtitle: "오프라인 검증 및 스테이징을 위해 .zip 또는 .tar.gz / .tgz 아카이브 가져오기",
        updates_local_package_path_placeholder: ".zip / .tar.gz / .tgz 패키지 경로를 선택하거나 붙여넣기...",
        updates_local_package_browse_tooltip: "로컬 패키지 찾아보기...",
        updates_local_package_sha256_placeholder: "선택적 SHA-256 체크섬",
        updates_btn_verify_install: "검증 및 설치",
        updates_local_unverified_title: "로컬 수동 가져오기 (원격 해시 미검증)",
        updates_local_unverified_desc: "아카이브 구조는 안전 검사를 통과했으나 원격 또는 수동 SHA-256 참조 값이 제공되지 않았습니다.",

        prompts_section_remembered_title: "기억된 프롬프트 결정",
        prompts_section_remembered_subtitle: "기억된 '다시 묻지 않음' 대화 상자 선택을 검토, 변경 또는 제거합니다",
        prompts_empty_state: "기억된 프롬프트 결정이 없습니다",
        prompts_action_ask_every_time: "매번 묻기 (기억 제거)",
        prompts_btn_clear_one: "지우기",
        prompts_btn_clear_all: "모든 결정 지우기",
        prompts_badge_session_only: "이번 세션만",
        prompts_badge_unregistered: "등록되지 않은 이전 키",
        prompts_section_behavior_title: "창 및 디버그 동작",
        prompts_window_close_label: "창 닫기 동작",
        prompts_window_close_description: "기본 창을 닫을 때 수행할 동작을 선택합니다",
        prompts_window_close_ask: "매번 묻기",
        prompts_window_close_minimize_to_tray: "트레이로 최소화",
        prompts_window_close_exit: "앱 종료",
        prompts_devtools_label: "UI DevTools",
        prompts_devtools_description: "F12 단축키 및 컨텍스트 메뉴 검사 도구를 제어합니다",
        prompts_devtools_enabled: "사용",
        prompts_devtools_hotkey_only: "단축키만 사용 (F12)",
        prompts_devtools_disabled: "사용 안 함",
        prompts_devtools_btn_open: "열기 (F12)",
        prompts_loading_delay_label: "로딩 자리 표시자 지연",
        prompts_loading_delay_description: "빠른 작업 시 깜빡임을 방지하기 위해 로딩 표시기나 스켈레톤을 표시하기 전 대기 시간을 설정합니다",
        sidebar_reorder_insert_sep_above: "위에 구분선 삽입",
        sidebar_reorder_insert_sep_below: "아래에 구분선 삽입",
        sidebar_reorder_move_into_new_group: "새 그룹으로 이동",
        sidebar_reorder_remove_from_group: "그룹에서 제거",
        sidebar_reorder_new_group: "새 그룹",
        sidebar_reorder_add_sep: "구분선 추가",
        sidebar_reorder_rename_group: "그룹 이름 바꾸기",
        sidebar_reorder_ungroup: "그룹 해제",
        sidebar_reorder_delete_sep: "구분선 삭제",
        sidebar_reorder_reset_default: "기본 순서로 복원",
        sidebar_reorder_default_group_title: "새 그룹",
        workspace_title: "작업 공간",
        input_and_search_title: "입력 및 검색",
        shortcuts_title: "단축키",
        storage_title: "저장소",
        diagnostics_title: "진단 및 성능",
        mcp_title: "MCP 서비스",
        system_and_permissions_title: "시스템 및 권한",
        header_unsaved_badge: "저장되지 않음",
        header_btn_import: "가져오기",
        header_btn_export: "내보내기",
        header_btn_reset_page: "이 페이지 재설정",
        header_btn_reset_all: "모두 재설정",
        backup_reset_section_title: "백업 및 재설정",
        backup_import_title: "설정 가져오기",
        backup_import_desc: "내보낸 구성 파일에서 설정을 불러와 적용합니다.",
        backup_export_title: "설정 내보내기",
        backup_export_desc: "백업 또는 공유를 위해 현재 설정의 민감 정보 제거 스냅샷을 저장합니다.",
        backup_reset_all_title: "모든 설정 재설정",
        backup_reset_all_desc: "확인 후 모든 설정 모듈을 기본값으로 복원합니다.",
        declarative_settings_count_template: "{count}개 설정",
        declarative_reset_to_default: "기본값으로 재설정",
        declarative_record_shortcut: "단축키 기록",
        soft_restart_badge_required: "다시 시작 필요",
        soft_restart_badge_deferred: "다시 시작 연기됨",
        soft_restart_badge_applied: "적용됨",
        soft_restart_summary_single_required: "{title}({change}) 변경 사항은 다시 시작한 후 적용됩니다.",
        soft_restart_summary_multi_required: "{count}개 설정은 다시 시작한 후 적용됩니다.",
        soft_restart_summary_single_deferred: "{title}({change}) 변경 사항은 다음 다시 시작 시 적용됩니다.",
        soft_restart_summary_multi_deferred: "보류 중인 변경 사항 {count}개가 다음 다시 시작 시 적용됩니다.",
        soft_restart_summary_applied: "다시 시작 변경 사항이 적용되었습니다.",
        soft_restart_detail_row_template: "{title}: {change}",
        soft_restart_btn_show_details: "세부 정보",
        soft_restart_btn_hide_details: "세부 정보 숨기기",
        soft_restart_btn_revert: "변경 되돌리기",
        soft_restart_btn_later: "나중에",
        soft_restart_btn_restart_now: "지금 다시 시작",
        soft_restart_btn_dismiss: "닫기",
        soft_restart_value_empty: "(비어 있음)",
        dialog_btn_cancel: "취소",
        dialog_btn_ok: "확인",
        dialog_unknown_fields_title: "인식되지 않은 설정 유지됨",
        dialog_unknown_fields_message: "인식되지 않은 설정 {count}개({preview})가 발견되었습니다. 저장 시 수정하지 않고 그대로 유지됩니다.",
        dialog_unknown_fields_cancel: "유지하고 계속",
        dialog_reset_domain_title: "{domain} 설정을 재설정하시겠습니까?",
        dialog_reset_domain_message: "이 페이지의 모든 설정을 기본값으로 복원합니다. 다른 페이지에는 영향을 주지 않습니다.",
        dialog_reset_all_title: "모든 설정을 재설정하시겠습니까?",
        dialog_reset_all_message: "모든 설정을 기본값으로 복원하고 모든 페이지의 사용자 지정 재정의를 지웁니다.",
        dialog_mcp_ui_control_title: "MCP UI 제어를 사용하시겠습니까?",
        dialog_mcp_ui_control_message: "연결된 MCP 클라이언트가 포인터 클릭, 키보드 입력 및 창 캡처를 수행할 수 있게 됩니다.",
        dialog_mcp_ui_control_confirm: "UI 제어 사용",
        dialog_mcp_remote_title: "기기 간 MCP 원격 액세스를 사용하시겠습니까?",
        dialog_mcp_remote_message: "MCP HTTP 엔드포인트가 네트워크 인터페이스에서 수신 대기하며 Bearer 토큰 인증이 강제 적용됩니다.",
        dialog_mcp_remote_confirm: "원격 액세스 사용",
        dialog_shortcuts_conflict_title: "충돌하는 단축키를 다시 할당하시겠습니까?",
        dialog_shortcuts_conflict_message: "{chord}은(는) 현재 {conflicting}에 할당되어 있습니다. {command}에 다시 할당하면 기존 바인딩이 제거됩니다.",
        dialog_shortcuts_conflict_confirm: "단축키 재할당",
        dialog_shortcuts_reset_title: "단축키를 기본값으로 재설정하시겠습니까?",
        dialog_shortcuts_reset_message: "모든 사용자 지정 키 바인딩이 지워지고 현재 프리셋의 기본값으로 복원됩니다.",
        dialog_shortcuts_reset_confirm: "단축키 재설정",
        dialog_storage_migration_title: "데이터 루트 변경을 확인하시겠습니까?",
        dialog_storage_migration_existing_message: "대상 위치({target})에 이미 {count}개의 항목이 있습니다. 확인하면 데이터 루트가 전환되며 다시 시작이 필요합니다.",
        dialog_storage_migration_empty_message: "데이터 루트를 {target}(으)로 전환하고 다음 다시 시작 시 현재 데이터를 마이그레이션합니다.",
        dialog_storage_migration_confirm: "전환 확인",
        mcp_transport_disabled: "사용 안 함",
        mcp_transport_stdio_only: "Stdio IPC 전용",
        mcp_transport_loopback_http: "루프백 HTTP (127.0.0.1)",
        mcp_transport_cross_device_http: "기기 간 HTTP",
        mcp_status_running_badge: "실행 중",
        mcp_status_stopped_badge: "중지됨",
        mcp_status_running_template: "실행 중 · {endpoint} (활성 세션 {sessions}개)",
        mcp_status_stopped_default: "MCP 서비스가 중지되었습니다",
        mcp_enable_title: "MCP 서비스 사용",
        mcp_stdio_title: "Stdio IPC 채널",
        mcp_stdio_desc: "로컬 하위 프로세스 클라이언트가 표준 입출력으로 통신하도록 허용합니다",
        mcp_transport_title: "전송 모드",
        mcp_transport_desc: "루프백 HTTP는 로컬 전용이며 기기 간 HTTP는 명시적 확인이 필요합니다",
        mcp_bind_host_port_title: "바인딩 호스트 및 포트",
        mcp_token_title: "루프백에서 베어러 토큰 인증 필수",
        mcp_token_empty_hint: "토큰은 서비스 시작 시 자동 생성됩니다",
        mcp_token_preview_template: "토큰 미리 보기: {preview}",
        mcp_btn_rotate_token: "토큰 교체",
        mcp_allowlist_title: "허용된 호스트 및 출처",
        mcp_allowlist_summary_template: "호스트 {hosts}개, 출처 {origins}개",
        mcp_allowed_hosts_placeholder: "허용된 호스트(쉼표 구분)",
        mcp_allowed_origins_placeholder: "허용된 출처(쉼표 구분)",
        mcp_cap_read_only_title: "읽기 전용 권한",
        mcp_cap_read_only_desc: "MCP 클라이언트가 앱 상태를 확인하고 읽기 전용 쿼리를 실행하도록 허용합니다",
        mcp_cap_write_title: "쓰기 권한",
        mcp_cap_write_desc: "MCP 클라이언트가 앱 데이터를 생성, 수정 또는 삭제하도록 허용합니다",
        mcp_cap_ui_control_title: "UI 제어 권한",
        mcp_cap_ui_control_desc: "포인터 클릭, 키보드 입력 및 창 캡처를 허용합니다(기본값 끔, 확인 필요)",
        mcp_cap_admin_title: "관리자 권한",
        mcp_cap_admin_desc: "관리 명령 및 진단 인젝터 실행을 허용합니다(기본값 끔)",
        diag_log_level_error: "오류",
        diag_log_level_warn: "경고",
        diag_log_level_info: "정보",
        diag_log_level_debug: "디버그",
        diag_log_level_trace: "추적",
        diag_perf_tier_power_saver: "절전",
        diag_perf_tier_balanced: "균형",
        diag_perf_tier_performance: "고성능",
        diag_health_healthy: "정상",
        diag_health_degraded: "저하",
        diag_health_critical: "위험",
        diag_perf_gate_title: "성능 상태 및 목표 등급",
        diag_perf_summary_template: "상태: {status} · P95 {p95} ms · {mem} MiB",
        diag_log_level_title: "런타임 로그 수준",
        diag_log_level_desc: "런타임 진단 로그의 상세 수준을 조절합니다",
        diag_log_to_file_title: "로그를 파일에 기록",
        diag_log_to_file_desc_default: "진단 로그를 로컬 파일에 저장합니다",
        diag_log_dir_template: "로그 디렉터리: {dir}",
        diag_btn_open_log_dir: "로그 폴더 열기",
        diag_devtools_title: "앱 내 DevTools 콘솔",
        diag_devtools_desc: "통합 DevTools 검사기 및 콘솔 창을 사용합니다",
        diag_btn_open_console: "콘솔 열기",
        diag_telemetry_title: "익명 진단 원격 분석",
        diag_telemetry_desc: "익명화된 충돌 및 성능 카운터를 공유합니다(기본값 끔)",
        diag_bundle_title: "오프라인 마스킹 진단 번들",
        diag_bundle_desc_default: "로컬 경로와 토큰이 마스킹된 오프라인 진단 번들을 생성합니다",
        diag_btn_export_bundle: "번들 내보내기",
        diag_btn_exporting_bundle: "내보내는 중...",
        input_context_menu_compact: "간결하게",
        input_context_menu_full: "전체 표시",
        input_shuangpin_microsoft: "Microsoft 쌍병음",
        input_shuangpin_xiaohe: "샤오허 쌍병음",
        input_shuangpin_ziranma: "쯔란마 쌍병음",
        input_shuangpin_sogou: "소고우 쌍병음",
        input_shuangpin_smart_abc: "스마트 ABC",
        input_shuangpin_ziguang: "쯔광 쌍병음",
        input_wheel_multiplier_title: "휠 스크롤 배율",
        input_drag_threshold_title: "마우스 드래그 시작 임계값",
        drag_guard_enabled_title: "오작동 드래그 방지",
        drag_guard_enabled_desc: "빠른 오작동이나 스침 드롭을 방지합니다 (끄더라도 자기 드롭 차단과 Esc 취소는 유지됩니다)",
        drag_guard_preset_title: "드래그 방지 프리셋",
        drag_guard_preset_desc: "감도 프리셋을 선택합니다 (보호를 꺼도 현재 프리셋과 미세 조정 값은 유지됩니다)",
        drag_guard_preset_relaxed: "민첩",
        drag_guard_preset_standard: "표준",
        drag_guard_preset_strict: "엄격",
        drag_guard_advanced_title: "드래그 방지 고급 매개변수",
        drag_guard_advanced_desc: "시작 임계값, 의도 확정 시간, 대상 대기 시간 및 원점 취소 반경을 미세 조정합니다",
        drag_guard_start_dp_title: "드래그 시작 임계값",
        drag_guard_min_intent_ms_title: "의도 확정 시간",
        drag_guard_mutating_dwell_ms_title: "변경 대상 최초 대기 시간",
        drag_guard_mutating_chain_dwell_ms_title: "변경 대상 연속 대기 시간",
        drag_guard_destructive_hold_ms_title: "위험 대상 최초 유지 시간",
        drag_guard_origin_cancel_radius_dp_title: "원점 취소 반경",
        drag_guard_reset_default_title: "드래그 방지 기본값으로 복원",
        drag_guard_reset_default_action: "복원",
        input_click_cooldown_title: "단일 클릭 오작동 방지 대기 시간",
        input_click_cooldown_disabled: "사용 안 함 (0 ms)",
        input_click_cooldown_off: "끔",
        input_context_menu_title: "기본 컨텍스트 메뉴 모드",
        input_context_menu_desc: "간결한 최신 메뉴 또는 전체 클래식 컨텍스트 메뉴를 선택합니다",
        input_dropdown_footer_title: "드롭다운 단축키 힌트 바닥글",
        input_dropdown_footer_desc: "입력 드롭다운 하단에 키보드 탐색 힌트를 표시합니다",
        input_quanpin_title: "전병음 검색 일치",
        input_quanpin_desc: "전체 병음으로 중국어 설정 제목 및 키워드를 일치시킵니다",
        input_shuangpin_title: "쌍병음 검색 일치",
        input_shuangpin_desc: "쌍병음 키 입력으로 중국어 설정 항목을 일치시킵니다",
        input_shuangpin_scheme_title: "쌍병음 키보드 배열",
        input_shuangpin_scheme_desc: "설정 검색에서 지원하는 6가지 쌍병음 배열 중 하나를 선택합니다",
        input_initials_title: "병음 초성 일치",
        input_initials_desc: "중국어 설정 이름의 병음 첫 글자로 빠르게 일치시킵니다",
        workspace_persistence_restore_all: "모든 탭 복원",
        workspace_persistence_pinned_only: "고정된 탭만 복원",
        workspace_persistence_clean_start: "새로 시작",
        workspace_restore_session_title: "이전 세션 복원",
        workspace_restore_session_desc: "시작 시 이전 세션의 탭과 창을 다시 엽니다",
        workspace_confirm_multi_close_title: "여러 탭을 닫기 전에 확인",
        workspace_confirm_multi_close_desc: "여러 탭이 열린 창을 닫을 때 확인을 요청합니다",
        workspace_recent_tabs_title: "최근 닫은 탭 보관 한도",
        workspace_recent_tabs_desc_template: "최근 닫은 탭을 최대 {count}개까지 보관",
        workspace_recent_tabs_option_template: "{count}개 탭",
        workspace_tab_min_width_title: "탭 최소 너비",
        workspace_tab_max_width_title: "탭 최대 너비",
        workspace_vertical_tabs_title: "세로 탭",
        workspace_vertical_tabs_desc: "열린 탭을 접을 수 있는 측면 막대에 배치합니다",
        workspace_vertical_tabs_pin_title: "세로 탭 막대 고정",
        workspace_vertical_tabs_pin_desc: "세로 탭 막대를 자동으로 접지 않고 항상 펼친 상태로 유지합니다",
        workspace_vertical_tabs_width_title: "세로 탭 막대 너비",
        workspace_tab_hover_preview_title: "탭 호버 미리 보기",
        workspace_tab_hover_preview_desc: "비활성 탭 위에 마우스를 올리면 요약 카드를 표시합니다",
        workspace_tab_live_preview_title: "실시간 콘텐츠 미리 보기",
        workspace_tab_live_preview_desc: "탭 호버 카드 안에 실시간 콘텐츠 미리 보기 이미지를 표시합니다",
        workspace_show_welcome_title: "시작 시 시작 페이지 표시",
        workspace_show_welcome_desc: "새 작업 공간을 시작할 때 온보딩 시작 개요를 엽니다",
        workspace_persistence_title: "페이지 유지 정책",
        workspace_persistence_desc: "앱을 다시 시작할 때 열린 페이지를 복원하는 방식을 제어합니다",
        shortcuts_active_preset_title: "활성 프리셋",
        shortcuts_active_preset_desc_template: "프리셋: {preset}",
        shortcuts_all_scopes: "모든 범위",
        shortcuts_filter_title: "범위 및 키워드로 필터링",
        shortcuts_filter_desc_template: "명령 {commands}개, 충돌 {conflicts}개",
        shortcuts_search_placeholder: "명령 또는 단축키 검색",
        shortcuts_conflicts_only_title: "충돌 항목만 표시",
        shortcuts_conflicts_only_desc: "같은 범위 내에서 단축키가 충돌하는 명령만 표시합니다",
        shortcuts_import_export_title: "가져오기, 내보내기 및 재설정",
        shortcuts_import_export_desc_default: "JSON 재정의 가져오기, Markdown 치트시트 내보내기 또는 기본값 복원을 수행합니다",
        shortcuts_btn_import_json: "JSON 가져오기",
        shortcuts_btn_export_markdown: "Markdown 내보내기",
        shortcuts_btn_reset_defaults: "기본값 재설정",
        shortcuts_section_bindings: "명령 단축키 바인딩",
        shortcuts_empty_title: "일치하는 단축키가 없습니다",
        shortcuts_empty_desc: "범위 필터 또는 검색어를 조정하여 사용 가능한 명령 바인딩을 확인하세요.",
        shortcuts_unbound: "할당 안 됨",
        shortcuts_conflict_suffix_template: "(충돌: {conflicts})",
        shortcuts_btn_cancel_recording: "기록 취소",
        shortcuts_btn_record_binding: "단축키 기록",
        sys_launch_at_login_title: "로그인 시 자동 실행",
        sys_launch_at_login_desc_supported: "로그인할 때 앱을 자동으로 시작합니다",
        sys_launch_at_login_desc_unsupported: "이 플랫폼에서는 자동 실행 통합을 사용할 수 없습니다",
        sys_start_minimized_title: "트레이로 최소화하여 시작",
        sys_start_minimized_desc_supported: "주 창을 열지 않고 시스템 트레이로 조용히 시작합니다",
        sys_start_minimized_desc_unsupported: "이 플랫폼에서는 시스템 트레이 통합을 사용할 수 없습니다",
        sys_reopen_welcome_title: "시작 페이지 다시 열기",
        sys_reopen_welcome_desc_default: "온보딩 시작 개요를 다시 표시합니다",
        sys_btn_open_welcome: "시작 페이지 열기",
        sys_section_permissions: "앱 기능 권한",
        sys_permissions_empty_title: "등록된 기능 권한이 없습니다",
        sys_permissions_empty_desc: "호스트 앱이 기능 권한을 등록하면 여기에 표시됩니다.",
        sys_permission_updated_template: "{desc} · 업데이트 {ts}",
        sys_audit_trail_title: "권한 감사 기록",
        sys_audit_trail_desc_template: "{count}개 기록 · 최근: {id} {action} ({ts})",
        sys_hide_recent_taskbar_title: "작업 표시줄에서 최근 항목 숨기기",
        sys_hide_recent_taskbar_desc: "최근 작업 공간 및 문서가 OS 점프 목록에 표시되지 않도록 합니다",
        sys_redact_paths_title: "내보낸 보고서에서 로컬 경로 마스킹",
        sys_redact_paths_desc: "내보낸 보고서에서 사용자 홈 디렉터리와 로컬 파일 경로를 자리 표시자로 대체합니다",
        storage_data_root_standard: "표준 사용자 데이터",
        storage_data_root_portable: "포터블(실행 파일 옆)",
        storage_data_root_custom: "사용자 지정 디렉터리",
        storage_cache_dir_title: "캐시 디렉터리",
        storage_cache_dir_desc_default: "기본 앱 캐시 디렉터리",
        storage_cache_dir_placeholder: "기본 캐시 폴더",
        storage_max_cache_title: "최대 캐시 크기",
        storage_auto_clean_title: "누락된 리소스 자동 정리",
        storage_auto_clean_desc: "원본 파일이 제거되면 고립된 캐시 항목을 자동으로 정리합니다",
        storage_data_root_mode_title: "데이터 루트 모드",
        storage_data_root_mode_desc: "데이터 루트를 전환하면 마이그레이션 확인이 표시되며 소프트 재시작이 필요합니다",
        storage_custom_root_title: "사용자 지정 데이터 루트 경로",
        storage_custom_root_desc_default: "사용자 지정 데이터 루트 모드로 전환하기 전에 폴더 경로를 지정하세요",
        storage_custom_root_placeholder: "사용자 지정 데이터 폴더 경로",
        storage_btn_switch_migrate: "전환 및 마이그레이션",
        storage_reset_section_title: "초기화 및 정리",
        storage_reset_safe_title: "안전 캐시 정리",
        storage_reset_safe_desc: "환경설정과 사용자 데이터를 건드리지 않고 재생성 가능한 캐시만 정리합니다.",
        storage_reset_safe_btn: "안전 정리",
        storage_reset_soft_title: "소프트 초기화",
        storage_reset_soft_desc: "안전 캐시를 정리하고 환경설정 상태를 복원합니다(파괴적 데이터와 전용 제어 제외).",
        storage_reset_soft_btn: "소프트 초기화",
        storage_reset_hard_title: "하드 초기화",
        storage_reset_hard_desc: "기본 선택 항목을 초기화합니다(보호된 전용 제어는 명시적 선택 시에만 포함).",
        storage_reset_hard_btn: "하드 초기화",
        storage_reset_selected_title: "선택한 항목",
        storage_reset_selected_empty_desc: "아래에서 항목을 하나 이상 선택해 사용자 지정 정리를 실행하세요.",
        storage_reset_selected_count_suffix: "개 항목 선택됨.",
        storage_reset_run_selected_btn: "선택 항목 실행",
        storage_reset_tier_safe: "안전 캐시",
        storage_reset_tier_preference: "환경설정 상태",
        storage_reset_tier_destructive: "파괴적 데이터",
        storage_reset_requires_restart: "재시작 필요",
        storage_reset_irreversible: "복구 불가",
        section_general: "일반",
        section_advanced: "고급",
    };

    /// 按当前 [`Locale`] 返回对应的静态文案表。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs | Locale::DeDe | Locale::FrFr => Self::EN,
            Locale::ZhCn => Self::ZH,
            Locale::ZhTw => Self::ZH_TW,
            Locale::JaJp => Self::JA,
            Locale::KoKr => Self::KO,
        }
    }

    /// 将当前语种的侧栏排序菜单与默认分组标题转换为 [`ReorderMenuLabels`]。
    #[must_use]
    pub fn reorder_menu_labels(&self) -> ReorderMenuLabels {
        ReorderMenuLabels {
            insert_separator_above: self.sidebar_reorder_insert_sep_above.to_owned(),
            insert_separator_below: self.sidebar_reorder_insert_sep_below.to_owned(),
            move_into_new_group: self.sidebar_reorder_move_into_new_group.to_owned(),
            remove_from_group: self.sidebar_reorder_remove_from_group.to_owned(),
            new_group: self.sidebar_reorder_new_group.to_owned(),
            add_separator: self.sidebar_reorder_add_sep.to_owned(),
            rename_group: self.sidebar_reorder_rename_group.to_owned(),
            ungroup: self.sidebar_reorder_ungroup.to_owned(),
            delete_separator: self.sidebar_reorder_delete_sep.to_owned(),
            reset_to_default: self.sidebar_reorder_reset_default.to_owned(),
            default_group_title: self.sidebar_reorder_default_group_title.to_owned(),
        }
    }

    /// 格式化声明式折叠分节子项数量说明。
    #[must_use]
    pub fn format_declarative_settings_count(&self, count: usize) -> String {
        self.declarative_settings_count_template
            .replace("{count}", &count.to_string())
    }

    /// 格式化待重启态单条设置变更摘要。
    #[must_use]
    pub fn format_soft_restart_single_required(&self, title: &str, change: &str) -> String {
        self.soft_restart_summary_single_required
            .replace("{title}", title)
            .replace("{change}", change)
    }

    /// 格式化待重启态多条设置计数摘要。
    #[must_use]
    pub fn format_soft_restart_multi_required(&self, count: usize) -> String {
        self.soft_restart_summary_multi_required
            .replace("{count}", &count.to_string())
    }

    /// 格式化已延后态单条设置变更摘要。
    #[must_use]
    pub fn format_soft_restart_single_deferred(&self, title: &str, change: &str) -> String {
        self.soft_restart_summary_single_deferred
            .replace("{title}", title)
            .replace("{change}", change)
    }

    /// 格式化已延后态多条设置计数摘要。
    #[must_use]
    pub fn format_soft_restart_multi_deferred(&self, count: usize) -> String {
        self.soft_restart_summary_multi_deferred
            .replace("{count}", &count.to_string())
    }

    /// 格式化重启提示条展开明细单行文案。
    #[must_use]
    pub fn format_soft_restart_detail_row(&self, title: &str, change: &str) -> String {
        self.soft_restart_detail_row_template
            .replace("{title}", title)
            .replace("{change}", change)
    }

    /// 格式化未知字段首次告警弹窗正文。
    #[must_use]
    pub fn format_dialog_unknown_fields_message(&self, count: usize, preview: &str) -> String {
        self.dialog_unknown_fields_message
            .replace("{count}", &count.to_string())
            .replace("{preview}", preview)
    }

    /// 格式化按页/按域重置确认弹窗标题。
    #[must_use]
    pub fn format_dialog_reset_domain_title(&self, domain: &str) -> String {
        self.dialog_reset_domain_title.replace("{domain}", domain)
    }

    /// 格式化快捷键冲突覆盖确认弹窗正文。
    #[must_use]
    pub fn format_dialog_shortcuts_conflict_message(
        &self,
        chord: &str,
        conflicting: &str,
        command: &str,
    ) -> String {
        self.dialog_shortcuts_conflict_message
            .replace("{chord}", chord)
            .replace("{conflicting}", conflicting)
            .replace("{command}", command)
    }

    /// 格式化存储数据根切换（目标已有条目）确认弹窗正文。
    #[must_use]
    pub fn format_dialog_storage_migration_existing(&self, target: &str, count: u32) -> String {
        self.dialog_storage_migration_existing_message
            .replace("{target}", target)
            .replace("{count}", &count.to_string())
    }

    /// 格式化存储数据根切换（目标为空）确认弹窗正文。
    #[must_use]
    pub fn format_dialog_storage_migration_empty(&self, target: &str) -> String {
        self.dialog_storage_migration_empty_message
            .replace("{target}", target)
    }

    /// 格式化 MCP 服务运行态摘要。
    #[must_use]
    pub fn format_mcp_status_running(&self, endpoint: &str, sessions: u32) -> String {
        self.mcp_status_running_template
            .replace("{endpoint}", endpoint)
            .replace("{sessions}", &sessions.to_string())
    }

    /// 格式化 MCP 令牌预览摘要。
    #[must_use]
    pub fn format_mcp_token_preview(&self, preview: &str) -> String {
        self.mcp_token_preview_template
            .replace("{preview}", preview)
    }

    /// 格式化 MCP 允许的主机与来源计数摘要。
    #[must_use]
    pub fn format_mcp_allowlist_summary(&self, hosts: usize, origins: usize) -> String {
        self.mcp_allowlist_summary_template
            .replace("{hosts}", &hosts.to_string())
            .replace("{origins}", &origins.to_string())
    }

    /// 格式化性能门禁健康摘要。
    #[must_use]
    pub fn format_diag_perf_summary(&self, status: &str, p95_ms: f32, mem_mb: u32) -> String {
        self.diag_perf_summary_template
            .replace("{status}", status)
            .replace("{p95}", &format!("{p95_ms:.1}"))
            .replace("{mem}", &mem_mb.to_string())
    }

    /// 格式化日志目录路径副标题。
    #[must_use]
    pub fn format_diag_log_dir(&self, dir: &str) -> String {
        self.diag_log_dir_template.replace("{dir}", dir)
    }

    /// 格式化最近关闭标签页保留上限副标题。
    #[must_use]
    pub fn format_workspace_recent_tabs_desc(&self, count: u32) -> String {
        self.workspace_recent_tabs_desc_template
            .replace("{count}", &count.to_string())
    }

    /// 格式化最近关闭标签页上限下拉选项。
    #[must_use]
    pub fn format_workspace_recent_tabs_option(&self, count: u32) -> String {
        self.workspace_recent_tabs_option_template
            .replace("{count}", &count.to_string())
    }

    /// 格式化快捷键当前预设方案副标题。
    #[must_use]
    pub fn format_shortcuts_active_preset_desc(&self, preset: &str) -> String {
        self.shortcuts_active_preset_desc_template
            .replace("{preset}", preset)
    }

    /// 格式化快捷键命令与冲突计数摘要。
    #[must_use]
    pub fn format_shortcuts_filter_desc(&self, commands: usize, conflicts: usize) -> String {
        self.shortcuts_filter_desc_template
            .replace("{commands}", &commands.to_string())
            .replace("{conflicts}", &conflicts.to_string())
    }

    /// 格式化快捷键冲突列表后缀。
    #[must_use]
    pub fn format_shortcuts_conflict_suffix(&self, conflicts: &str) -> String {
        self.shortcuts_conflict_suffix_template
            .replace("{conflicts}", conflicts)
    }

    /// 格式化系统能力权限更新时间副标题。
    #[must_use]
    pub fn format_sys_permission_updated(&self, desc: &str, ts: &str) -> String {
        self.sys_permission_updated_template
            .replace("{desc}", desc)
            .replace("{ts}", ts)
    }

    /// 格式化权限审计记录摘要。
    #[must_use]
    pub fn format_sys_audit_trail_desc(
        &self,
        count: usize,
        id: &str,
        action: &str,
        ts: &str,
    ) -> String {
        self.sys_audit_trail_desc_template
            .replace("{count}", &count.to_string())
            .replace("{id}", id)
            .replace("{action}", action)
            .replace("{ts}", ts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_text_resolves_locales_and_falls_back_to_english() {
        let bilingual = LocalizedText::bilingual("Appearance", "外观");
        assert_eq!(bilingual.en(), "Appearance");
        assert_eq!(bilingual.resolve(Locale::EnUs), "Appearance");
        assert_eq!(bilingual.resolve(Locale::ZhCn), "外观");
        assert_eq!(bilingual.resolve(Locale::ZhTw), "Appearance");
        assert_eq!(bilingual.resolve(Locale::JaJp), "Appearance");
        assert_eq!(bilingual.resolve(Locale::KoKr), "Appearance");

        let full = bilingual
            .with(Locale::ZhTw, "外觀")
            .with(Locale::JaJp, "外観")
            .with(Locale::KoKr, "모양");
        assert_eq!(full.resolve(Locale::ZhTw), "外觀");
        assert_eq!(full.resolve(Locale::JaJp), "外観");
        assert_eq!(full.resolve(Locale::KoKr), "모양");

        // 空译文自动回退至英文
        let empty_override = LocalizedText::new("Network").with(Locale::JaJp, "");
        assert_eq!(empty_override.resolve(Locale::JaJp), "Network");
    }

    #[test]
    fn localized_text_supports_extra_bcp47_tags_and_all_texts() {
        let text = LocalizedText::bilingual("Language", "语言")
            .with_tag("fr_FR", "Langue")
            .with_tag("zh-TW", "語言");

        assert_eq!(text.resolve_tag("fr-FR"), "Langue");
        assert_eq!(text.resolve_tag("FR_fr"), "Langue");
        assert_eq!(text.resolve_tag("zh-TW"), "語言");
        assert_eq!(text.resolve_tag("zh-HK"), "語言");
        assert_eq!(text.resolve_tag("de-DE"), "Language");

        let all: Vec<&str> = text.all_texts().collect();
        assert_eq!(all, vec!["Language", "语言", "語言", "Langue"]);
        assert!(!text.is_empty());
        assert!(LocalizedText::default().is_empty());
    }

    #[test]
    fn settings_strings_covers_all_five_locales_with_non_empty_fields() {
        for locale in Locale::ALL {
            let s = SettingsStrings::for_locale(locale);
            let samples = [
                s.settings_title,
                s.search_placeholder,
                s.search_no_results,
                s.search_results_title,
                s.search_shortcut_footer_caption,
                s.search_shortcut_popover_title,
                s.search_shortcut_navigate,
                s.search_shortcut_open,
                s.search_shortcut_clear,
                s.reset_module,
                s.reset_all,
                s.back,
                s.system_default,
                s.toggle_on,
                s.toggle_off,
                s.appearance_title,
                s.appearance_description,
                s.background_title,
                s.background_description,
                s.display_title,
                s.display_description,
                s.language_title,
                s.language_description,
                s.animations_label,
                s.network_title,
                s.network_description,
                s.updates_title,
                s.updates_description,
                s.prompts_behavior_title,
                s.prompts_behavior_description,
                s.theme_label,
                s.surface_style_label,
                s.accent_label,
                s.backdrop_label,
                s.corner_label,
                s.outline_primary_width_label,
                s.outline_outset_gap_label,
                s.outline_preset_custom,
                s.outline_primary_width_custom_label,
                s.outline_outset_gap_custom_label,
                s.focus_visual_policy_label,
                s.focus_policy_auto,
                s.focus_policy_always,
                s.tab_width_mode_label,
                s.tab_width_mode_description,
                s.tab_width_mode_adaptive,
                s.tab_width_mode_fixed,
                s.tab_fixed_width_label,
                s.tab_fixed_width_description,
                s.background_mode_label,
                s.ui_scale_label,
                s.display_language_label,
                s.language_follow_system,
                s.date_time_section_title,
                s.date_time_preview_title,
                s.date_time_preview_date_label,
                s.date_time_preview_time_label,
                s.date_time_preview_full_label,
                s.date_time_preview_source_system,
                s.date_time_preview_source_app,
                s.date_time_region_policy_label,
                s.date_time_region_policy_description,
                s.date_time_region_follow_system,
                s.date_time_region_follow_app,
                s.date_time_date_format_label,
                s.date_time_date_format_description,
                s.date_format_system,
                s.date_format_iso8601,
                s.date_format_ymd_slash,
                s.date_format_ymd_dot,
                s.date_format_mdy_slash,
                s.date_format_dmy_slash,
                s.date_format_dmy_dot,
                s.date_format_dmy_dash,
                s.date_format_localized_short,
                s.date_format_localized_medium,
                s.date_format_localized_long,
                s.date_time_clock_format_label,
                s.date_time_clock_format_description,
                s.clock_format_system,
                s.clock_format_24h,
                s.clock_format_12h,
                s.date_time_seconds_display_label,
                s.date_time_seconds_display_description,
                s.seconds_display_system,
                s.seconds_display_show,
                s.seconds_display_hide,
                s.animation_speed_label,
                s.network_proxy_section,
                s.network_mirrors_section,
                s.updates_btn_check,
                s.updates_local_package_title,
                s.prompts_section_remembered_title,
                s.prompts_window_close_label,
                s.prompts_devtools_label,
                s.prompts_loading_delay_label,
                s.prompts_loading_delay_description,
                s.workspace_title,
                s.input_and_search_title,
                s.shortcuts_title,
                s.storage_title,
                s.diagnostics_title,
                s.mcp_title,
                s.system_and_permissions_title,
                s.header_unsaved_badge,
                s.header_btn_import,
                s.header_btn_export,
                s.header_btn_reset_page,
                s.header_btn_reset_all,
                s.backup_reset_section_title,
                s.backup_import_title,
                s.backup_import_desc,
                s.backup_export_title,
                s.backup_export_desc,
                s.backup_reset_all_title,
                s.backup_reset_all_desc,
                s.declarative_settings_count_template,
                s.declarative_reset_to_default,
                s.declarative_record_shortcut,
                s.soft_restart_badge_required,
                s.soft_restart_badge_deferred,
                s.soft_restart_badge_applied,
                s.soft_restart_summary_single_required,
                s.soft_restart_summary_multi_required,
                s.soft_restart_summary_single_deferred,
                s.soft_restart_summary_multi_deferred,
                s.soft_restart_summary_applied,
                s.soft_restart_detail_row_template,
                s.soft_restart_btn_show_details,
                s.soft_restart_btn_hide_details,
                s.soft_restart_btn_revert,
                s.soft_restart_btn_later,
                s.soft_restart_btn_restart_now,
                s.soft_restart_btn_dismiss,
                s.soft_restart_value_empty,
                s.dialog_btn_cancel,
                s.dialog_btn_ok,
                s.dialog_unknown_fields_title,
                s.dialog_unknown_fields_message,
                s.dialog_unknown_fields_cancel,
                s.dialog_reset_domain_title,
                s.dialog_reset_domain_message,
                s.dialog_reset_all_title,
                s.dialog_reset_all_message,
                s.dialog_mcp_ui_control_title,
                s.dialog_mcp_ui_control_message,
                s.dialog_mcp_ui_control_confirm,
                s.dialog_mcp_remote_title,
                s.dialog_mcp_remote_message,
                s.dialog_mcp_remote_confirm,
                s.dialog_shortcuts_conflict_title,
                s.dialog_shortcuts_conflict_message,
                s.dialog_shortcuts_conflict_confirm,
                s.dialog_shortcuts_reset_title,
                s.dialog_shortcuts_reset_message,
                s.dialog_shortcuts_reset_confirm,
                s.dialog_storage_migration_title,
                s.dialog_storage_migration_existing_message,
                s.dialog_storage_migration_empty_message,
                s.dialog_storage_migration_confirm,
            ];
            for field in samples {
                assert!(
                    !field.trim().is_empty(),
                    "empty SettingsStrings field for locale {locale:?}"
                );
            }
        }

        // 确认五个语种的表互不退化为同一语言
        assert_eq!(
            SettingsStrings::for_locale(Locale::EnUs).settings_title,
            "Settings"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::ZhCn).settings_title,
            "设置"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::ZhTw).settings_title,
            "設定"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::JaJp).settings_title,
            "設定"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::KoKr).settings_title,
            "설정"
        );
        assert_ne!(
            SettingsStrings::for_locale(Locale::ZhTw).search_placeholder,
            SettingsStrings::for_locale(Locale::JaJp).search_placeholder
        );
        assert_eq!(SettingsStrings::ZH.soft_restart_badge_required, "需要重启");
        assert_eq!(SettingsStrings::ZH.soft_restart_btn_restart_now, "立即重启");
        assert_eq!(SettingsStrings::ZH.header_unsaved_badge, "未保存");
        assert_eq!(SettingsStrings::ZH.header_btn_reset_page, "重置本页");
        assert_eq!(SettingsStrings::ZH.dialog_btn_cancel, "取消");
        assert_eq!(SettingsStrings::ZH.dialog_reset_all_title, "重置全部设置？");
        assert_eq!(SettingsStrings::ZH.workspace_title, "工作区");
    }

    #[test]
    fn b1_to_b7_settings_strings_five_locales_completeness_gate() {
        let en = SettingsStrings::EN;
        for locale in [
            Locale::EnUs,
            Locale::ZhCn,
            Locale::ZhTw,
            Locale::JaJp,
            Locale::KoKr,
        ] {
            let s = SettingsStrings::for_locale(locale);
            let entries: [(&str, &str, &str); 167] = [
                (
                    "mcp_transport_disabled",
                    s.mcp_transport_disabled,
                    en.mcp_transport_disabled,
                ),
                (
                    "mcp_transport_stdio_only",
                    s.mcp_transport_stdio_only,
                    en.mcp_transport_stdio_only,
                ),
                (
                    "mcp_transport_loopback_http",
                    s.mcp_transport_loopback_http,
                    en.mcp_transport_loopback_http,
                ),
                (
                    "mcp_transport_cross_device_http",
                    s.mcp_transport_cross_device_http,
                    en.mcp_transport_cross_device_http,
                ),
                (
                    "mcp_status_running_badge",
                    s.mcp_status_running_badge,
                    en.mcp_status_running_badge,
                ),
                (
                    "mcp_status_stopped_badge",
                    s.mcp_status_stopped_badge,
                    en.mcp_status_stopped_badge,
                ),
                (
                    "mcp_status_running_template",
                    s.mcp_status_running_template,
                    en.mcp_status_running_template,
                ),
                (
                    "mcp_status_stopped_default",
                    s.mcp_status_stopped_default,
                    en.mcp_status_stopped_default,
                ),
                ("mcp_enable_title", s.mcp_enable_title, en.mcp_enable_title),
                ("mcp_stdio_title", s.mcp_stdio_title, en.mcp_stdio_title),
                ("mcp_stdio_desc", s.mcp_stdio_desc, en.mcp_stdio_desc),
                (
                    "mcp_transport_title",
                    s.mcp_transport_title,
                    en.mcp_transport_title,
                ),
                (
                    "mcp_transport_desc",
                    s.mcp_transport_desc,
                    en.mcp_transport_desc,
                ),
                (
                    "mcp_bind_host_port_title",
                    s.mcp_bind_host_port_title,
                    en.mcp_bind_host_port_title,
                ),
                ("mcp_token_title", s.mcp_token_title, en.mcp_token_title),
                (
                    "mcp_token_empty_hint",
                    s.mcp_token_empty_hint,
                    en.mcp_token_empty_hint,
                ),
                (
                    "mcp_token_preview_template",
                    s.mcp_token_preview_template,
                    en.mcp_token_preview_template,
                ),
                (
                    "mcp_btn_rotate_token",
                    s.mcp_btn_rotate_token,
                    en.mcp_btn_rotate_token,
                ),
                (
                    "mcp_allowlist_title",
                    s.mcp_allowlist_title,
                    en.mcp_allowlist_title,
                ),
                (
                    "mcp_allowlist_summary_template",
                    s.mcp_allowlist_summary_template,
                    en.mcp_allowlist_summary_template,
                ),
                (
                    "mcp_allowed_hosts_placeholder",
                    s.mcp_allowed_hosts_placeholder,
                    en.mcp_allowed_hosts_placeholder,
                ),
                (
                    "mcp_allowed_origins_placeholder",
                    s.mcp_allowed_origins_placeholder,
                    en.mcp_allowed_origins_placeholder,
                ),
                (
                    "mcp_cap_read_only_title",
                    s.mcp_cap_read_only_title,
                    en.mcp_cap_read_only_title,
                ),
                (
                    "mcp_cap_read_only_desc",
                    s.mcp_cap_read_only_desc,
                    en.mcp_cap_read_only_desc,
                ),
                (
                    "mcp_cap_write_title",
                    s.mcp_cap_write_title,
                    en.mcp_cap_write_title,
                ),
                (
                    "mcp_cap_write_desc",
                    s.mcp_cap_write_desc,
                    en.mcp_cap_write_desc,
                ),
                (
                    "mcp_cap_ui_control_title",
                    s.mcp_cap_ui_control_title,
                    en.mcp_cap_ui_control_title,
                ),
                (
                    "mcp_cap_ui_control_desc",
                    s.mcp_cap_ui_control_desc,
                    en.mcp_cap_ui_control_desc,
                ),
                (
                    "mcp_cap_admin_title",
                    s.mcp_cap_admin_title,
                    en.mcp_cap_admin_title,
                ),
                (
                    "mcp_cap_admin_desc",
                    s.mcp_cap_admin_desc,
                    en.mcp_cap_admin_desc,
                ),
                (
                    "diag_log_level_error",
                    s.diag_log_level_error,
                    en.diag_log_level_error,
                ),
                (
                    "diag_log_level_warn",
                    s.diag_log_level_warn,
                    en.diag_log_level_warn,
                ),
                (
                    "diag_log_level_info",
                    s.diag_log_level_info,
                    en.diag_log_level_info,
                ),
                (
                    "diag_log_level_debug",
                    s.diag_log_level_debug,
                    en.diag_log_level_debug,
                ),
                (
                    "diag_log_level_trace",
                    s.diag_log_level_trace,
                    en.diag_log_level_trace,
                ),
                (
                    "diag_perf_tier_power_saver",
                    s.diag_perf_tier_power_saver,
                    en.diag_perf_tier_power_saver,
                ),
                (
                    "diag_perf_tier_balanced",
                    s.diag_perf_tier_balanced,
                    en.diag_perf_tier_balanced,
                ),
                (
                    "diag_perf_tier_performance",
                    s.diag_perf_tier_performance,
                    en.diag_perf_tier_performance,
                ),
                (
                    "diag_health_healthy",
                    s.diag_health_healthy,
                    en.diag_health_healthy,
                ),
                (
                    "diag_health_degraded",
                    s.diag_health_degraded,
                    en.diag_health_degraded,
                ),
                (
                    "diag_health_critical",
                    s.diag_health_critical,
                    en.diag_health_critical,
                ),
                (
                    "diag_perf_gate_title",
                    s.diag_perf_gate_title,
                    en.diag_perf_gate_title,
                ),
                (
                    "diag_perf_summary_template",
                    s.diag_perf_summary_template,
                    en.diag_perf_summary_template,
                ),
                (
                    "diag_log_level_title",
                    s.diag_log_level_title,
                    en.diag_log_level_title,
                ),
                (
                    "diag_log_level_desc",
                    s.diag_log_level_desc,
                    en.diag_log_level_desc,
                ),
                (
                    "diag_log_to_file_title",
                    s.diag_log_to_file_title,
                    en.diag_log_to_file_title,
                ),
                (
                    "diag_log_to_file_desc_default",
                    s.diag_log_to_file_desc_default,
                    en.diag_log_to_file_desc_default,
                ),
                (
                    "diag_log_dir_template",
                    s.diag_log_dir_template,
                    en.diag_log_dir_template,
                ),
                (
                    "diag_btn_open_log_dir",
                    s.diag_btn_open_log_dir,
                    en.diag_btn_open_log_dir,
                ),
                (
                    "diag_devtools_title",
                    s.diag_devtools_title,
                    en.diag_devtools_title,
                ),
                (
                    "diag_devtools_desc",
                    s.diag_devtools_desc,
                    en.diag_devtools_desc,
                ),
                (
                    "diag_btn_open_console",
                    s.diag_btn_open_console,
                    en.diag_btn_open_console,
                ),
                (
                    "diag_telemetry_title",
                    s.diag_telemetry_title,
                    en.diag_telemetry_title,
                ),
                (
                    "diag_telemetry_desc",
                    s.diag_telemetry_desc,
                    en.diag_telemetry_desc,
                ),
                (
                    "diag_bundle_title",
                    s.diag_bundle_title,
                    en.diag_bundle_title,
                ),
                (
                    "diag_bundle_desc_default",
                    s.diag_bundle_desc_default,
                    en.diag_bundle_desc_default,
                ),
                (
                    "diag_btn_export_bundle",
                    s.diag_btn_export_bundle,
                    en.diag_btn_export_bundle,
                ),
                (
                    "diag_btn_exporting_bundle",
                    s.diag_btn_exporting_bundle,
                    en.diag_btn_exporting_bundle,
                ),
                (
                    "input_context_menu_compact",
                    s.input_context_menu_compact,
                    en.input_context_menu_compact,
                ),
                (
                    "input_context_menu_full",
                    s.input_context_menu_full,
                    en.input_context_menu_full,
                ),
                (
                    "input_shuangpin_microsoft",
                    s.input_shuangpin_microsoft,
                    en.input_shuangpin_microsoft,
                ),
                (
                    "input_shuangpin_xiaohe",
                    s.input_shuangpin_xiaohe,
                    en.input_shuangpin_xiaohe,
                ),
                (
                    "input_shuangpin_ziranma",
                    s.input_shuangpin_ziranma,
                    en.input_shuangpin_ziranma,
                ),
                (
                    "input_shuangpin_sogou",
                    s.input_shuangpin_sogou,
                    en.input_shuangpin_sogou,
                ),
                (
                    "input_shuangpin_smart_abc",
                    s.input_shuangpin_smart_abc,
                    en.input_shuangpin_smart_abc,
                ),
                (
                    "input_shuangpin_ziguang",
                    s.input_shuangpin_ziguang,
                    en.input_shuangpin_ziguang,
                ),
                (
                    "input_wheel_multiplier_title",
                    s.input_wheel_multiplier_title,
                    en.input_wheel_multiplier_title,
                ),
                (
                    "input_drag_threshold_title",
                    s.input_drag_threshold_title,
                    en.input_drag_threshold_title,
                ),
                (
                    "input_click_cooldown_title",
                    s.input_click_cooldown_title,
                    en.input_click_cooldown_title,
                ),
                (
                    "input_click_cooldown_disabled",
                    s.input_click_cooldown_disabled,
                    en.input_click_cooldown_disabled,
                ),
                (
                    "input_click_cooldown_off",
                    s.input_click_cooldown_off,
                    en.input_click_cooldown_off,
                ),
                (
                    "input_context_menu_title",
                    s.input_context_menu_title,
                    en.input_context_menu_title,
                ),
                (
                    "input_context_menu_desc",
                    s.input_context_menu_desc,
                    en.input_context_menu_desc,
                ),
                (
                    "input_dropdown_footer_title",
                    s.input_dropdown_footer_title,
                    en.input_dropdown_footer_title,
                ),
                (
                    "input_dropdown_footer_desc",
                    s.input_dropdown_footer_desc,
                    en.input_dropdown_footer_desc,
                ),
                (
                    "input_quanpin_title",
                    s.input_quanpin_title,
                    en.input_quanpin_title,
                ),
                (
                    "input_quanpin_desc",
                    s.input_quanpin_desc,
                    en.input_quanpin_desc,
                ),
                (
                    "input_shuangpin_title",
                    s.input_shuangpin_title,
                    en.input_shuangpin_title,
                ),
                (
                    "input_shuangpin_desc",
                    s.input_shuangpin_desc,
                    en.input_shuangpin_desc,
                ),
                (
                    "input_shuangpin_scheme_title",
                    s.input_shuangpin_scheme_title,
                    en.input_shuangpin_scheme_title,
                ),
                (
                    "input_shuangpin_scheme_desc",
                    s.input_shuangpin_scheme_desc,
                    en.input_shuangpin_scheme_desc,
                ),
                (
                    "input_initials_title",
                    s.input_initials_title,
                    en.input_initials_title,
                ),
                (
                    "input_initials_desc",
                    s.input_initials_desc,
                    en.input_initials_desc,
                ),
                (
                    "workspace_persistence_restore_all",
                    s.workspace_persistence_restore_all,
                    en.workspace_persistence_restore_all,
                ),
                (
                    "workspace_persistence_pinned_only",
                    s.workspace_persistence_pinned_only,
                    en.workspace_persistence_pinned_only,
                ),
                (
                    "workspace_persistence_clean_start",
                    s.workspace_persistence_clean_start,
                    en.workspace_persistence_clean_start,
                ),
                (
                    "workspace_restore_session_title",
                    s.workspace_restore_session_title,
                    en.workspace_restore_session_title,
                ),
                (
                    "workspace_restore_session_desc",
                    s.workspace_restore_session_desc,
                    en.workspace_restore_session_desc,
                ),
                (
                    "workspace_confirm_multi_close_title",
                    s.workspace_confirm_multi_close_title,
                    en.workspace_confirm_multi_close_title,
                ),
                (
                    "workspace_confirm_multi_close_desc",
                    s.workspace_confirm_multi_close_desc,
                    en.workspace_confirm_multi_close_desc,
                ),
                (
                    "workspace_recent_tabs_title",
                    s.workspace_recent_tabs_title,
                    en.workspace_recent_tabs_title,
                ),
                (
                    "workspace_recent_tabs_desc_template",
                    s.workspace_recent_tabs_desc_template,
                    en.workspace_recent_tabs_desc_template,
                ),
                (
                    "workspace_recent_tabs_option_template",
                    s.workspace_recent_tabs_option_template,
                    en.workspace_recent_tabs_option_template,
                ),
                (
                    "workspace_tab_min_width_title",
                    s.workspace_tab_min_width_title,
                    en.workspace_tab_min_width_title,
                ),
                (
                    "workspace_tab_max_width_title",
                    s.workspace_tab_max_width_title,
                    en.workspace_tab_max_width_title,
                ),
                (
                    "workspace_vertical_tabs_title",
                    s.workspace_vertical_tabs_title,
                    en.workspace_vertical_tabs_title,
                ),
                (
                    "workspace_vertical_tabs_desc",
                    s.workspace_vertical_tabs_desc,
                    en.workspace_vertical_tabs_desc,
                ),
                (
                    "workspace_vertical_tabs_pin_title",
                    s.workspace_vertical_tabs_pin_title,
                    en.workspace_vertical_tabs_pin_title,
                ),
                (
                    "workspace_vertical_tabs_pin_desc",
                    s.workspace_vertical_tabs_pin_desc,
                    en.workspace_vertical_tabs_pin_desc,
                ),
                (
                    "workspace_vertical_tabs_width_title",
                    s.workspace_vertical_tabs_width_title,
                    en.workspace_vertical_tabs_width_title,
                ),
                (
                    "workspace_tab_hover_preview_title",
                    s.workspace_tab_hover_preview_title,
                    en.workspace_tab_hover_preview_title,
                ),
                (
                    "workspace_tab_hover_preview_desc",
                    s.workspace_tab_hover_preview_desc,
                    en.workspace_tab_hover_preview_desc,
                ),
                (
                    "workspace_tab_live_preview_title",
                    s.workspace_tab_live_preview_title,
                    en.workspace_tab_live_preview_title,
                ),
                (
                    "workspace_tab_live_preview_desc",
                    s.workspace_tab_live_preview_desc,
                    en.workspace_tab_live_preview_desc,
                ),
                (
                    "workspace_show_welcome_title",
                    s.workspace_show_welcome_title,
                    en.workspace_show_welcome_title,
                ),
                (
                    "workspace_show_welcome_desc",
                    s.workspace_show_welcome_desc,
                    en.workspace_show_welcome_desc,
                ),
                (
                    "workspace_persistence_title",
                    s.workspace_persistence_title,
                    en.workspace_persistence_title,
                ),
                (
                    "workspace_persistence_desc",
                    s.workspace_persistence_desc,
                    en.workspace_persistence_desc,
                ),
                (
                    "shortcuts_active_preset_title",
                    s.shortcuts_active_preset_title,
                    en.shortcuts_active_preset_title,
                ),
                (
                    "shortcuts_active_preset_desc_template",
                    s.shortcuts_active_preset_desc_template,
                    en.shortcuts_active_preset_desc_template,
                ),
                (
                    "shortcuts_all_scopes",
                    s.shortcuts_all_scopes,
                    en.shortcuts_all_scopes,
                ),
                (
                    "shortcuts_filter_title",
                    s.shortcuts_filter_title,
                    en.shortcuts_filter_title,
                ),
                (
                    "shortcuts_filter_desc_template",
                    s.shortcuts_filter_desc_template,
                    en.shortcuts_filter_desc_template,
                ),
                (
                    "shortcuts_search_placeholder",
                    s.shortcuts_search_placeholder,
                    en.shortcuts_search_placeholder,
                ),
                (
                    "shortcuts_conflicts_only_title",
                    s.shortcuts_conflicts_only_title,
                    en.shortcuts_conflicts_only_title,
                ),
                (
                    "shortcuts_conflicts_only_desc",
                    s.shortcuts_conflicts_only_desc,
                    en.shortcuts_conflicts_only_desc,
                ),
                (
                    "shortcuts_import_export_title",
                    s.shortcuts_import_export_title,
                    en.shortcuts_import_export_title,
                ),
                (
                    "shortcuts_import_export_desc_default",
                    s.shortcuts_import_export_desc_default,
                    en.shortcuts_import_export_desc_default,
                ),
                (
                    "shortcuts_btn_import_json",
                    s.shortcuts_btn_import_json,
                    en.shortcuts_btn_import_json,
                ),
                (
                    "shortcuts_btn_export_markdown",
                    s.shortcuts_btn_export_markdown,
                    en.shortcuts_btn_export_markdown,
                ),
                (
                    "shortcuts_btn_reset_defaults",
                    s.shortcuts_btn_reset_defaults,
                    en.shortcuts_btn_reset_defaults,
                ),
                (
                    "shortcuts_section_bindings",
                    s.shortcuts_section_bindings,
                    en.shortcuts_section_bindings,
                ),
                (
                    "shortcuts_empty_title",
                    s.shortcuts_empty_title,
                    en.shortcuts_empty_title,
                ),
                (
                    "shortcuts_empty_desc",
                    s.shortcuts_empty_desc,
                    en.shortcuts_empty_desc,
                ),
                (
                    "shortcuts_unbound",
                    s.shortcuts_unbound,
                    en.shortcuts_unbound,
                ),
                (
                    "shortcuts_conflict_suffix_template",
                    s.shortcuts_conflict_suffix_template,
                    en.shortcuts_conflict_suffix_template,
                ),
                (
                    "shortcuts_btn_cancel_recording",
                    s.shortcuts_btn_cancel_recording,
                    en.shortcuts_btn_cancel_recording,
                ),
                (
                    "shortcuts_btn_record_binding",
                    s.shortcuts_btn_record_binding,
                    en.shortcuts_btn_record_binding,
                ),
                (
                    "sys_launch_at_login_title",
                    s.sys_launch_at_login_title,
                    en.sys_launch_at_login_title,
                ),
                (
                    "sys_launch_at_login_desc_supported",
                    s.sys_launch_at_login_desc_supported,
                    en.sys_launch_at_login_desc_supported,
                ),
                (
                    "sys_launch_at_login_desc_unsupported",
                    s.sys_launch_at_login_desc_unsupported,
                    en.sys_launch_at_login_desc_unsupported,
                ),
                (
                    "sys_start_minimized_title",
                    s.sys_start_minimized_title,
                    en.sys_start_minimized_title,
                ),
                (
                    "sys_start_minimized_desc_supported",
                    s.sys_start_minimized_desc_supported,
                    en.sys_start_minimized_desc_supported,
                ),
                (
                    "sys_start_minimized_desc_unsupported",
                    s.sys_start_minimized_desc_unsupported,
                    en.sys_start_minimized_desc_unsupported,
                ),
                (
                    "sys_reopen_welcome_title",
                    s.sys_reopen_welcome_title,
                    en.sys_reopen_welcome_title,
                ),
                (
                    "sys_reopen_welcome_desc_default",
                    s.sys_reopen_welcome_desc_default,
                    en.sys_reopen_welcome_desc_default,
                ),
                (
                    "sys_btn_open_welcome",
                    s.sys_btn_open_welcome,
                    en.sys_btn_open_welcome,
                ),
                (
                    "sys_section_permissions",
                    s.sys_section_permissions,
                    en.sys_section_permissions,
                ),
                (
                    "sys_permissions_empty_title",
                    s.sys_permissions_empty_title,
                    en.sys_permissions_empty_title,
                ),
                (
                    "sys_permissions_empty_desc",
                    s.sys_permissions_empty_desc,
                    en.sys_permissions_empty_desc,
                ),
                (
                    "sys_permission_updated_template",
                    s.sys_permission_updated_template,
                    en.sys_permission_updated_template,
                ),
                (
                    "sys_audit_trail_title",
                    s.sys_audit_trail_title,
                    en.sys_audit_trail_title,
                ),
                (
                    "sys_audit_trail_desc_template",
                    s.sys_audit_trail_desc_template,
                    en.sys_audit_trail_desc_template,
                ),
                (
                    "sys_hide_recent_taskbar_title",
                    s.sys_hide_recent_taskbar_title,
                    en.sys_hide_recent_taskbar_title,
                ),
                (
                    "sys_hide_recent_taskbar_desc",
                    s.sys_hide_recent_taskbar_desc,
                    en.sys_hide_recent_taskbar_desc,
                ),
                (
                    "sys_redact_paths_title",
                    s.sys_redact_paths_title,
                    en.sys_redact_paths_title,
                ),
                (
                    "sys_redact_paths_desc",
                    s.sys_redact_paths_desc,
                    en.sys_redact_paths_desc,
                ),
                (
                    "storage_data_root_standard",
                    s.storage_data_root_standard,
                    en.storage_data_root_standard,
                ),
                (
                    "storage_data_root_portable",
                    s.storage_data_root_portable,
                    en.storage_data_root_portable,
                ),
                (
                    "storage_data_root_custom",
                    s.storage_data_root_custom,
                    en.storage_data_root_custom,
                ),
                (
                    "storage_cache_dir_title",
                    s.storage_cache_dir_title,
                    en.storage_cache_dir_title,
                ),
                (
                    "storage_cache_dir_desc_default",
                    s.storage_cache_dir_desc_default,
                    en.storage_cache_dir_desc_default,
                ),
                (
                    "storage_cache_dir_placeholder",
                    s.storage_cache_dir_placeholder,
                    en.storage_cache_dir_placeholder,
                ),
                (
                    "storage_max_cache_title",
                    s.storage_max_cache_title,
                    en.storage_max_cache_title,
                ),
                (
                    "storage_auto_clean_title",
                    s.storage_auto_clean_title,
                    en.storage_auto_clean_title,
                ),
                (
                    "storage_auto_clean_desc",
                    s.storage_auto_clean_desc,
                    en.storage_auto_clean_desc,
                ),
                (
                    "storage_data_root_mode_title",
                    s.storage_data_root_mode_title,
                    en.storage_data_root_mode_title,
                ),
                (
                    "storage_data_root_mode_desc",
                    s.storage_data_root_mode_desc,
                    en.storage_data_root_mode_desc,
                ),
                (
                    "storage_custom_root_title",
                    s.storage_custom_root_title,
                    en.storage_custom_root_title,
                ),
                (
                    "storage_custom_root_desc_default",
                    s.storage_custom_root_desc_default,
                    en.storage_custom_root_desc_default,
                ),
                (
                    "storage_custom_root_placeholder",
                    s.storage_custom_root_placeholder,
                    en.storage_custom_root_placeholder,
                ),
                (
                    "storage_btn_switch_migrate",
                    s.storage_btn_switch_migrate,
                    en.storage_btn_switch_migrate,
                ),
                ("section_general", s.section_general, en.section_general),
                ("section_advanced", s.section_advanced, en.section_advanced),
                (
                    "updates_auto_download_label",
                    s.updates_auto_download_label,
                    en.updates_auto_download_label,
                ),
                (
                    "updates_auto_download_desc",
                    s.updates_auto_download_desc,
                    en.updates_auto_download_desc,
                ),
                (
                    "updates_readonly_hint",
                    s.updates_readonly_hint,
                    en.updates_readonly_hint,
                ),
            ];
            for (name, val, en_val) in entries {
                assert!(
                    !val.trim().is_empty(),
                    "empty B1-B7 SettingsStrings field {name} for {locale:?}"
                );
                if locale != Locale::EnUs {
                    assert_ne!(
                        val.trim(),
                        en_val.trim(),
                        "B1-B7 SettingsStrings field {name} for {locale:?} must not copy English verbatim ({en_val:?})"
                    );
                }
            }
        }
    }
}
