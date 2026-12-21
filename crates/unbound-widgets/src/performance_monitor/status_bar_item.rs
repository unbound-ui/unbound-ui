//! 状态栏性能监视器控件（`PerfStatusBarItem`，Issue #799）。
//!
//! 面向所有基于 `unbound-ui` / `unbound-app` 的桌面应用与组件提供开箱即用的
//! 状态栏紧凑性能胶囊与悬停亚克力详情浮层：
//! - **状态栏胶囊**：左侧语义状态圆点 + 右侧紧凑摘要文本，默认低存在感样式，
//!   支持 [`PerfStatusNoisePolicy::ErrorsOnly`] 降噪策略，点击后可打开完整性能面板；
//! - **悬停详情浮层**：采用 [`OverlaySurface::tooltip`]（鼠标穿透、不抢点击、不闪烁）+
//!   应用内亚克力底板与 [`place_adaptive_popup`] 视口钳制，展示核心帧率/耗时/
//!   预算/CPU/GPU 指标以及任意自定义分组指标（[`PerfMetricSection`] / [`CustomMetric`]）；
//! - **纯令牌驱动**：100% 基于 [`unbound_theme::Token`] 与标准圆角常量，绝不硬编码颜色。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use super::{CustomMetric, PerfSeverity, PerformanceSnapshot};
use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::overlay::{
    ACRYLIC_OVERLAY_RADIUS, AcrylicPreset, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride, SurfaceStyle};
use crate::{ControlState, OverlaySurface, PointerPhase, WidgetOutput};

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;
/// 默认状态栏性能监视器绘制与命中深度（高于 `unbound-app` 常规容器表面遮挡层 `<= 480`）。
pub const DEFAULT_PERF_STATUS_Z: u16 = 690;
const FLYOUT_OVERLAY_SALT: u64 = 0x5053_464C_0001;

// 浮层内部版式常量（与 `compute_flyout_size` 及发射器严格共享，杜绝裁切与溢出）。
const FLYOUT_MIN_WIDTH: f32 = 220.0;
const FLYOUT_PAD_X: f32 = 12.0;
const FLYOUT_PAD_TOP: f32 = 10.0;
const FLYOUT_PAD_BOTTOM: f32 = 10.0;
const FLYOUT_HEADER_HEIGHT: f32 = 22.0;
const FLYOUT_DIVIDER_BLOCK: f32 = 11.0;
const FLYOUT_SECTION_TITLE_HEIGHT: f32 = 18.0;
const FLYOUT_ROW_HEIGHT: f32 = 20.0;
const FLYOUT_DETAIL_HEIGHT: f32 = 15.0;
const FLYOUT_FOOTER_HEIGHT: f32 = 16.0;
const FLYOUT_HEADER_DOT_SIZE: f32 = 8.0;
const FLYOUT_ITEM_DOT_SIZE: f32 = 6.0;
const FLYOUT_BADGE_HEIGHT: f32 = 18.0;
const FLYOUT_BADGE_RADIUS: f32 = 4.0;
const DEFAULT_CUSTOM_SECTION_TITLE: &str = "Metrics";

/// 派生状态栏性能监视器悬停浮层的稳定浮层键。
#[must_use]
pub const fn perf_status_flyout_overlay_key(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ FLYOUT_OVERLAY_SALT
}

/// 悬停详情浮层中的一个自定义指标分组。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfMetricSection {
    /// 分组标题（英文或由应用本地化注入）。
    pub title: String,
    /// 分组内包含的指标项列表。
    pub items: Vec<CustomMetric>,
}

impl PerfMetricSection {
    /// 创建一个空的指标分组。
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            items: Vec::new(),
        }
    }

    /// 向当前分组追加单条指标项。
    #[must_use]
    pub fn with_item(mut self, item: CustomMetric) -> Self {
        self.items.push(item);
        self
    }

    /// 向当前分组批量追加指标项。
    #[must_use]
    pub fn with_items(mut self, items: impl IntoIterator<Item = CustomMetric>) -> Self {
        self.items.extend(items);
        self
    }
}

/// 状态栏胶囊的视觉降噪策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerfStatusNoisePolicy {
    /// 标准策略：`Caution` 与 `Critical` 均在状态栏胶囊上显示对应语义告警色。
    #[default]
    Standard,
    /// 仅错误高亮策略：仅在 `Critical` 时于状态栏胶囊上显示告警色，
    /// 其余等级在胶囊上保持低存在感正常态；悬停详情浮层仍完整显示真实严重度与指标。
    ErrorsOnly,
}

/// 状态栏性能监视器的可本地化纯数据文案配置（默认英文）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerfStatusLabels {
    pub title: String,
    pub footer_hint: String,
    pub idle_label: String,
    pub good_label: String,
    pub info_label: String,
    pub caution_label: String,
    pub critical_label: String,
    pub fps_label: String,
    pub frame_time_label: String,
    pub budget_label: String,
    pub cpu_label: String,
    pub gpu_label: String,
    pub no_samples_label: String,
}

impl Default for PerfStatusLabels {
    fn default() -> Self {
        Self {
            title: "Performance Monitor".to_owned(),
            footer_hint: "Click to open performance panel".to_owned(),
            idle_label: "Idle".to_owned(),
            good_label: "Healthy".to_owned(),
            info_label: "Info".to_owned(),
            caution_label: "Warning".to_owned(),
            critical_label: "Critical".to_owned(),
            fps_label: "FPS".to_owned(),
            frame_time_label: "Frame Time".to_owned(),
            budget_label: "Budget".to_owned(),
            cpu_label: "CPU".to_owned(),
            gpu_label: "GPU".to_owned(),
            no_samples_label: "0.0ms".to_owned(),
        }
    }
}

impl PerfStatusLabels {
    /// 按严重度返回对应的展示标签文本。
    #[must_use]
    pub fn severity_label(&self, severity: PerfSeverity) -> &str {
        match severity {
            PerfSeverity::Idle => &self.idle_label,
            PerfSeverity::Good => &self.good_label,
            PerfSeverity::Info => &self.info_label,
            PerfSeverity::Caution => &self.caution_label,
            PerfSeverity::Critical => &self.critical_label,
        }
    }

    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    #[must_use]
    pub fn with_footer_hint(mut self, hint: impl Into<String>) -> Self {
        self.footer_hint = hint.into();
        self
    }

    #[must_use]
    pub fn with_idle_label(mut self, label: impl Into<String>) -> Self {
        self.idle_label = label.into();
        self
    }

    #[must_use]
    pub fn with_good_label(mut self, label: impl Into<String>) -> Self {
        self.good_label = label.into();
        self
    }

    #[must_use]
    pub fn with_info_label(mut self, label: impl Into<String>) -> Self {
        self.info_label = label.into();
        self
    }

    #[must_use]
    pub fn with_caution_label(mut self, label: impl Into<String>) -> Self {
        self.caution_label = label.into();
        self
    }

    #[must_use]
    pub fn with_critical_label(mut self, label: impl Into<String>) -> Self {
        self.critical_label = label.into();
        self
    }

    #[must_use]
    pub fn with_fps_label(mut self, label: impl Into<String>) -> Self {
        self.fps_label = label.into();
        self
    }

    #[must_use]
    pub fn with_frame_time_label(mut self, label: impl Into<String>) -> Self {
        self.frame_time_label = label.into();
        self
    }

    #[must_use]
    pub fn with_budget_label(mut self, label: impl Into<String>) -> Self {
        self.budget_label = label.into();
        self
    }

    #[must_use]
    pub fn with_cpu_label(mut self, label: impl Into<String>) -> Self {
        self.cpu_label = label.into();
        self
    }

    #[must_use]
    pub fn with_gpu_label(mut self, label: impl Into<String>) -> Self {
        self.gpu_label = label.into();
        self
    }

    #[must_use]
    pub fn with_no_samples_label(mut self, label: impl Into<String>) -> Self {
        self.no_samples_label = label.into();
        self
    }
}

/// 状态栏性能监视器的纯 Fluent 2 令牌样式配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PerfStatusBarStyle {
    pub height: f32,
    /// 可选显式圆角半径；为 `None` 时按 `height * 0.5` 自动计算完整胶囊圆角。
    pub corner_radius: Option<f32>,
    pub padding_x: f32,
    pub gap: f32,
    pub dot_size: f32,
    pub font_size: f32,
    pub flyout_width: f32,
    pub flyout_placement: Placement,
    pub flyout_acrylic: AcrylicPreset,
    pub normal_surface: Token,
    pub normal_border: Token,
    pub normal_text: Token,
    pub hover_surface: Token,
    pub pressed_surface: Token,
}

impl PerfStatusBarStyle {
    /// 可选紧凑全圆胶囊预设（高度 `24.0`，自动按 `height * 0.5` 计算胶囊圆角）。
    #[must_use]
    pub const fn pill() -> Self {
        Self {
            height: 24.0,
            corner_radius: None,
            padding_x: 8.0,
            gap: 5.0,
            dot_size: 7.0,
            font_size: 11.0,
            flyout_width: 300.0,
            flyout_placement: Placement::TopEnd,
            flyout_acrylic: AcrylicPreset::Transient,
            normal_surface: Token::STATUS_BAR_SURFACE,
            normal_border: Token::NONE,
            normal_text: Token::TEXT_SECONDARY,
            hover_surface: Token::CONTROL_HOVER,
            pressed_surface: Token::PRESSED,
        }
    }

    /// 默认轻量化小圆角预设（圆角 `4.0`、`normal_border = Token::NONE`，与标准 Fluent 2 状态栏按钮一致）。
    #[must_use]
    pub const fn subtle() -> Self {
        Self {
            corner_radius: Some(4.0),
            ..Self::pill()
        }
    }

    /// 解析最终生效的圆角半径：未显式指定时自动取 `height * 0.5` 胶囊圆角。
    #[must_use]
    pub fn resolved_corner_radius(&self) -> f32 {
        self.corner_radius
            .unwrap_or_else(|| self.height.max(0.0) * 0.5)
            .max(0.0)
    }

    #[must_use]
    pub const fn with_height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    #[must_use]
    pub const fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = Some(radius);
        self
    }

    #[must_use]
    pub const fn with_padding_x(mut self, padding_x: f32) -> Self {
        self.padding_x = padding_x;
        self
    }

    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    #[must_use]
    pub const fn with_dot_size(mut self, dot_size: f32) -> Self {
        self.dot_size = dot_size;
        self
    }

    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    #[must_use]
    pub const fn with_flyout_width(mut self, width: f32) -> Self {
        self.flyout_width = width;
        self
    }

    #[must_use]
    pub const fn with_flyout_placement(mut self, placement: Placement) -> Self {
        self.flyout_placement = placement;
        self
    }

    #[must_use]
    pub const fn with_flyout_acrylic(mut self, acrylic: AcrylicPreset) -> Self {
        self.flyout_acrylic = acrylic;
        self
    }

    #[must_use]
    pub const fn with_normal_surface(mut self, token: Token) -> Self {
        self.normal_surface = token;
        self
    }

    #[must_use]
    pub const fn with_normal_border(mut self, token: Token) -> Self {
        self.normal_border = token;
        self
    }

    #[must_use]
    pub const fn with_normal_text(mut self, token: Token) -> Self {
        self.normal_text = token;
        self
    }

    #[must_use]
    pub const fn with_hover_surface(mut self, token: Token) -> Self {
        self.hover_surface = token;
        self
    }

    #[must_use]
    pub const fn with_pressed_surface(mut self, token: Token) -> Self {
        self.pressed_surface = token;
        self
    }
}

impl Default for PerfStatusBarStyle {
    fn default() -> Self {
        Self::subtle()
    }
}

/// 状态栏性能监视器点击产生的语义动作。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerfStatusBarAction {
    /// 未命中当前状态栏项。
    #[default]
    None,
    /// 请求打开完整性能监测面板。
    OpenPanel,
}

/// 状态栏性能监视器无状态交互归约器（严格遵循无瞬态布尔值铁律）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfStatusBarItemState;

impl PerfStatusBarItemState {
    /// 将点击节点键映射为语义动作。
    #[must_use]
    pub fn handle_action(&mut self, base_node: u64, clicked_key: u64) -> PerfStatusBarAction {
        if clicked_key == base_node {
            PerfStatusBarAction::OpenPanel
        } else {
            PerfStatusBarAction::None
        }
    }
}

/// 状态栏性能监视器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct PerfStatusBarItemDesc {
    /// 状态栏项布局矩形（通过 `ViewBuilder` 挂载时由布局引擎自动填充）。
    pub rect: Rect,
    /// 宿主窗口逻辑视口矩形，用于浮层方向翻转与防裁切钳制。
    pub viewport: Rect,
    /// 主体胶囊绘制基准深度。
    pub z: u16,
    /// 运行时只读性能快照。
    pub snapshot: PerformanceSnapshot,
    /// 显式覆盖计算出的有效严重度（为 `None` 时自动按快照与自定义指标归并）。
    pub severity_override: Option<PerfSeverity>,
    /// 显式覆盖胶囊右侧摘要文本（为 `None` 时自动格式化快照摘要）。
    pub summary_override: Option<String>,
    /// 悬停浮层中额外展示的自定义指标分组。
    pub sections: Vec<PerfMetricSection>,
    /// 状态栏胶囊告警降噪策略。
    pub noise_policy: PerfStatusNoisePolicy,
    /// 可本地化文案配置。
    pub labels: PerfStatusLabels,
    /// 纯令牌视觉与浮层样式配置。
    pub style: PerfStatusBarStyle,
    /// 指针悬停在状态栏项上时是否自动展开详情浮层（默认 `true`）。
    pub show_flyout_on_hover: bool,
    /// 是否强制展开详情浮层（适用于无头截图、目录预览与自动化测试，默认 `false`）。
    pub force_flyout_open: bool,
}

impl Default for PerfStatusBarItemDesc {
    fn default() -> Self {
        Self {
            rect: Rect::ZERO,
            viewport: Rect::ZERO,
            z: DEFAULT_PERF_STATUS_Z,
            snapshot: PerformanceSnapshot::default(),
            severity_override: None,
            summary_override: None,
            sections: Vec::new(),
            noise_policy: PerfStatusNoisePolicy::Standard,
            labels: PerfStatusLabels::default(),
            style: PerfStatusBarStyle::default(),
            show_flyout_on_hover: true,
            force_flyout_open: false,
        }
    }
}

impl PerfStatusBarItemDesc {
    /// 使用指定 [`PerformanceSnapshot`] 构造默认状态栏性能监视器描述符。
    #[must_use]
    pub fn new(snapshot: PerformanceSnapshot) -> Self {
        Self {
            snapshot,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = viewport;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_severity_override(mut self, severity: Option<PerfSeverity>) -> Self {
        self.severity_override = severity;
        self
    }

    #[must_use]
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary_override = Some(summary.into());
        self
    }

    #[must_use]
    pub fn with_summary_override(mut self, summary: Option<String>) -> Self {
        self.summary_override = summary;
        self
    }

    #[must_use]
    pub fn with_section(mut self, section: PerfMetricSection) -> Self {
        self.sections.push(section);
        self
    }

    #[must_use]
    pub fn with_sections(mut self, sections: impl IntoIterator<Item = PerfMetricSection>) -> Self {
        self.sections.extend(sections);
        self
    }

    #[must_use]
    pub const fn with_noise_policy(mut self, policy: PerfStatusNoisePolicy) -> Self {
        self.noise_policy = policy;
        self
    }

    #[must_use]
    pub fn with_labels(mut self, labels: PerfStatusLabels) -> Self {
        self.labels = labels;
        self
    }

    /// 按指定 [`crate::Locale`] 注入内置状态栏性能监视器文案表。
    #[must_use]
    pub fn with_locale(self, locale: crate::Locale) -> Self {
        self.with_labels(PerfStatusLabels::for_locale(locale))
    }

    /// 判断当前性能监视器描述符是否已显式覆盖默认文案表。
    #[must_use]
    pub fn has_custom_labels(&self) -> bool {
        self.labels != PerfStatusLabels::default()
    }

    #[must_use]
    pub const fn with_style(mut self, style: PerfStatusBarStyle) -> Self {
        self.style = style;
        self
    }

    #[must_use]
    pub const fn with_show_flyout_on_hover(mut self, show: bool) -> Self {
        self.show_flyout_on_hover = show;
        self
    }

    #[must_use]
    pub const fn with_force_flyout_open(mut self, force: bool) -> Self {
        self.force_flyout_open = force;
        self
    }

    /// 计算真实有效严重度：优先采用 `severity_override`，否则取快照与全部自定义指标中的最高等级。
    #[must_use]
    pub fn effective_severity(&self) -> PerfSeverity {
        if let Some(override_sev) = self.severity_override {
            return override_sev;
        }
        let mut severity = PerfSeverity::from_snapshot(&self.snapshot);
        for section in &self.sections {
            for item in &section.items {
                if let Some(item_sev) = item.severity {
                    severity = severity.max_severity(item_sev);
                }
            }
        }
        for item in &self.snapshot.custom_metrics {
            if let Some(item_sev) = item.severity {
                severity = severity.max_severity(item_sev);
            }
        }
        severity
    }

    /// 计算应用 [`PerfStatusNoisePolicy`] 后的胶囊展示严重度。
    #[must_use]
    pub fn display_severity(&self) -> PerfSeverity {
        let effective = self.effective_severity();
        match self.noise_policy {
            PerfStatusNoisePolicy::Standard => effective,
            PerfStatusNoisePolicy::ErrorsOnly => match effective {
                PerfSeverity::Critical => PerfSeverity::Critical,
                PerfSeverity::Idle => PerfSeverity::Idle,
                PerfSeverity::Good | PerfSeverity::Info | PerfSeverity::Caution => {
                    PerfSeverity::Good
                }
            },
        }
    }

    /// 判断快照是否包含可供核心性能区展示的有效采样。
    #[must_use]
    fn has_core_samples(&self) -> bool {
        self.snapshot.frame_ms > 0.0
            || self.snapshot.fps > 0.0
            || !self.snapshot.history.is_empty()
            || !self.snapshot.is_idle
    }

    /// 生成状态栏胶囊右侧展示的紧凑摘要文本。
    #[must_use]
    pub fn resolved_summary(&self) -> String {
        if let Some(summary) = self.summary_override.as_deref() {
            if !summary.is_empty() {
                return summary.to_owned();
            }
        }
        if !self.has_core_samples() {
            return self.labels.no_samples_label.clone();
        }
        if self.snapshot.is_idle {
            return format!(
                "{} · {:.1}ms",
                self.labels.idle_label,
                self.snapshot.frame_ms.max(0.0)
            );
        }
        format!(
            "{:.0} FPS · {:.1}ms",
            self.snapshot.fps.max(0.0),
            self.snapshot.frame_ms.max(0.0)
        )
    }

    /// 按当前控件交互态与展示严重度解析状态栏胶囊的语义令牌四元组 `(dot, bg, border, text)`。
    #[must_use]
    pub fn resolved_pill_tokens(&self, state: ControlState) -> (Token, Token, Token, Token) {
        if state.disabled {
            return (
                Token::TEXT_DISABLED,
                Token::CONTROL_DISABLED_BG,
                Token::CONTROL_DISABLED_BORDER,
                Token::TEXT_DISABLED,
            );
        }

        let display_sev = self.display_severity();
        let dot = display_sev.dot_token();
        let is_alert = matches!(display_sev, PerfSeverity::Caution | PerfSeverity::Critical);

        // 无论默认 `subtle()` 还是显式 `pill()`，告警态均不加高饱和彩色外描边与刺眼满底，
        // 仅通过状态圆点与柔和语义文本提示，悬停/按下走标准中性表面令牌。
        let text = if is_alert {
            display_sev.text_token()
        } else {
            self.style.normal_text
        };

        let border = if state.focused {
            Token::FOCUS_RING
        } else {
            self.style.normal_border
        };

        let bg = match state.phase {
            PointerPhase::Pressed => self.style.pressed_surface,
            PointerPhase::Hovered => self.style.hover_surface,
            PointerPhase::Idle => self.style.normal_surface,
        };

        (dot, bg, border, text)
    }

    /// 归并显式 `sections` 与 `snapshot.custom_metrics`（按标题合并同名分组）。
    fn collect_display_sections(&self) -> Vec<PerfMetricSection> {
        let mut out: Vec<PerfMetricSection> = Vec::new();

        for section in &self.sections {
            if section.items.is_empty() {
                continue;
            }
            if let Some(existing) = out.iter_mut().find(|s| s.title == section.title) {
                existing.items.extend(section.items.iter().cloned());
            } else {
                out.push(section.clone());
            }
        }

        for metric in &self.snapshot.custom_metrics {
            let group_title = metric
                .group
                .as_deref()
                .filter(|g| !g.is_empty())
                .unwrap_or(DEFAULT_CUSTOM_SECTION_TITLE);
            if let Some(existing) = out.iter_mut().find(|s| s.title == group_title) {
                existing.items.push(metric.clone());
            } else {
                out.push(PerfMetricSection::new(group_title).with_item(metric.clone()));
            }
        }

        out
    }

    /// 计算悬停详情浮层的精确内容尺寸。
    #[must_use]
    pub fn compute_flyout_size(&self) -> Vec2 {
        let width = self.style.flyout_width.max(FLYOUT_MIN_WIDTH);
        let mut height = FLYOUT_PAD_TOP + FLYOUT_HEADER_HEIGHT;

        if self.has_core_samples() {
            height += FLYOUT_DIVIDER_BLOCK + FLYOUT_ROW_HEIGHT * 5.0;
        }

        let sections = self.collect_display_sections();
        for section in &sections {
            height += FLYOUT_DIVIDER_BLOCK + FLYOUT_SECTION_TITLE_HEIGHT;
            for item in &section.items {
                height += FLYOUT_ROW_HEIGHT;
                if item.detail.as_deref().is_some_and(|d| !d.is_empty()) {
                    height += FLYOUT_DETAIL_HEIGHT;
                }
            }
        }

        if !self.labels.footer_hint.is_empty() {
            height += FLYOUT_DIVIDER_BLOCK + FLYOUT_FOOTER_HEIGHT;
        }

        height += FLYOUT_PAD_BOTTOM;
        Vec2::new(width, height.ceil())
    }

    /// 基于锚点矩形与宿主视口计算悬停浮层最终矩形（自动翻转并钳制在锚点同侧可用空间内，绝不顶出视口或遮挡状态栏）。
    #[must_use]
    pub fn compute_flyout_rect(&self, anchor: Rect, viewport: Rect) -> Rect {
        let size = self.compute_flyout_size();
        let effective_vp = if viewport.width() > 0.0 && viewport.height() > 0.0 {
            viewport
        } else {
            Rect::new(
                0.0,
                0.0,
                (anchor.max().x + 16.0).max(size.x + 16.0),
                (anchor.max().y + 16.0).max(size.y + 16.0),
            )
        };
        let min_height = (FLYOUT_PAD_TOP + FLYOUT_HEADER_HEIGHT + FLYOUT_PAD_BOTTOM).min(size.y);
        let min_size = Vec2::new(FLYOUT_MIN_WIDTH.min(size.x), min_height);
        place_adaptive_popup(
            anchor,
            size,
            min_size,
            effective_vp,
            self.style.flyout_placement,
            TOOLTIP_VIEWPORT_MARGIN,
        )
        .rect
    }
}

/// 不带字体塑形器的发射入口（适用于无头几何、热区与可访问性契约测试）。
#[must_use]
pub fn emit_perf_status_bar_item(
    node: u64,
    desc: &PerfStatusBarItemDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_perf_status_bar_item_with_shaper(node, desc, state, |_, _, _, _, _, _| Vec::new())
}

/// 完整发射状态栏性能监视器（紧凑胶囊 + 可选悬停亚克力详情浮层）。
pub fn emit_perf_status_bar_item_with_shaper<F>(
    node: u64,
    desc: &PerfStatusBarItemDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    if rect.size.x <= 1.0 || rect.size.y <= 1.0 {
        return out;
    }

    let z = desc.z;
    let style = desc.style;
    let radius = style
        .resolved_corner_radius()
        .min(rect.size.y * 0.5)
        .max(0.0);
    let (dot_token, bg_token, border_token, text_token) = desc.resolved_pill_tokens(state);
    let border_w = if border_token == Token::NONE {
        0.0
    } else {
        1.0
    };

    // 状态栏胶囊底板与可选描边。
    out.primitives.push(outlined(
        rect,
        radius,
        bg_token,
        border_token,
        border_w,
        0.0,
        z,
    ));

    // 左侧状态圆点（半径取直径一半，形成正圆）。
    let dot_size = style.dot_size.clamp(4.0, (rect.size.y - 4.0).max(4.0));
    let dot_x = rect.origin.x + style.padding_x;
    let dot_y = rect.origin.y + (rect.size.y - dot_size) * 0.5;
    let dot_rect = Rect::new(dot_x, dot_y, dot_size, dot_size);
    out.primitives
        .push(surface(dot_rect, dot_size * 0.5, dot_token, z + 1));

    // 右侧紧凑摘要文本。
    let summary = desc.resolved_summary();
    let text_x = dot_rect.max().x + style.gap;
    let text_w = (rect.max().x - style.padding_x - text_x).max(0.0);
    if text_w > 2.0 && !summary.is_empty() {
        let text_rect = Rect::new(text_x, rect.origin.y, text_w, rect.size.y);
        let quads = shape(
            &summary,
            text_rect,
            style.font_size,
            500,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &quads,
            text_token,
            z + 1,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    // 命中热区与无障碍按钮节点。
    if !state.disabled {
        out.hit =
            Some(HitRegion::new(node, LAYER, u32::from(z), rect).with_cursor(CursorKind::Pointer));
    }
    let a11y_label = format!("{}: {summary}", desc.labels.title);
    out.a11y = Some(A11yNode::new(Role::Button, a11y_label, rect).disabled(state.disabled));
    out.focusable = !state.disabled;

    // 悬停或强制展开时，通过 `OverlaySurface::tooltip` 发射鼠标穿透亚克力详情浮层。
    let show_flyout = desc.force_flyout_open
        || (!state.disabled && desc.show_flyout_on_hover && state.phase == PointerPhase::Hovered);
    if show_flyout {
        let flyout = emit_flyout_overlay(node, desc, rect, &mut shape);
        out.overlays.push(flyout);
    }

    out
}

/// 构造悬停详情浮层（鼠标穿透、亚克力背板 + 标题栏 + 核心指标 + 自定义分组 + 底部提示）。
fn emit_flyout_overlay<F>(
    node: u64,
    desc: &PerfStatusBarItemDesc,
    anchor: Rect,
    shape: &mut F,
) -> OverlaySurface
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    let flyout_rect = desc.compute_flyout_rect(anchor, desc.viewport);
    let overlay_key = perf_status_flyout_overlay_key(node);
    // 禁用外框自裁剪，确保亚克力投影完整渲染而不被硬切；浮层内文本由 shaper 省略裁切。
    let mut overlay = OverlaySurface::tooltip(overlay_key, flyout_rect).with_clip_to_bounds(false);
    if flyout_rect.size.x <= 1.0 || flyout_rect.size.y <= 1.0 {
        return overlay;
    }

    // 亚克力浮层底板与背板模糊统一经由 `SurfaceChrome::overlay` + `OverlayElevationTier::Island` 解析。
    let mut chrome = SurfaceChrome::overlay(flyout_rect, 0)
        .with_node(overlay_key)
        .with_radius(ACRYLIC_OVERLAY_RADIUS)
        .with_elevation(OverlayElevationTier::Island);
    if matches!(desc.style.flyout_acrylic, AcrylicPreset::Solid) {
        chrome = chrome.with_override(SurfaceOverride::Style(SurfaceStyle::Solid));
    }
    overlay = overlay.with_surface_chrome(chrome);

    let content_x = flyout_rect.origin.x + FLYOUT_PAD_X;
    let content_w = (flyout_rect.size.x - FLYOUT_PAD_X * 2.0).max(0.0);
    if content_w <= 2.0 {
        return overlay;
    }

    let inner_bottom = flyout_rect.max().y - FLYOUT_PAD_BOTTOM;
    let has_footer = !desc.labels.footer_hint.is_empty();
    let footer_reserved = if has_footer {
        FLYOUT_DIVIDER_BLOCK + FLYOUT_FOOTER_HEIGHT
    } else {
        0.0
    };
    let content_max_y = (inner_bottom - footer_reserved).max(flyout_rect.origin.y);
    let mut cursor_y = flyout_rect.origin.y + FLYOUT_PAD_TOP;

    let push_text = |overlay: &mut OverlaySurface,
                     shape: &mut F,
                     text: &str,
                     box_rect: Rect,
                     size: f32,
                     weight: u16,
                     align_x: AlignX,
                     align_y: AlignY,
                     color: Token,
                     local_z: u16| {
        if box_rect.size.x <= 2.0 || box_rect.size.y <= 2.0 || text.is_empty() {
            return;
        }
        let quads = shape(text, box_rect, size, weight, align_x, align_y);
        emit_glyphs(
            &quads,
            color,
            local_z,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    };

    // 1. 顶部标题栏：真实严重度圆点 + 标题 + 右侧严重度徽章（严格钳制宽度，杜绝重叠溢出）。
    if cursor_y + FLYOUT_HEADER_HEIGHT <= inner_bottom + 0.01 {
        let effective_sev = desc.effective_severity();
        let title_x = if content_w >= FLYOUT_HEADER_DOT_SIZE {
            let header_dot = Rect::new(
                content_x,
                cursor_y + (FLYOUT_HEADER_HEIGHT - FLYOUT_HEADER_DOT_SIZE) * 0.5,
                FLYOUT_HEADER_DOT_SIZE,
                FLYOUT_HEADER_DOT_SIZE,
            );
            overlay.primitives.push(surface(
                header_dot,
                FLYOUT_HEADER_DOT_SIZE * 0.5,
                effective_sev.dot_token(),
                1,
            ));
            header_dot.max().x + 6.0
        } else {
            content_x
        };

        let after_dot_w = (content_x + content_w - title_x).max(0.0);
        let badge_text = desc.labels.severity_label(effective_sev);
        let desired_badge_w = ((badge_text.chars().count() as f32) * 6.5 + 14.0).clamp(46.0, 96.0);
        let max_badge_w = (after_dot_w * 0.5).min(96.0);
        let badge_w = desired_badge_w.min(max_badge_w).max(0.0);
        let show_badge = badge_w >= 20.0;
        let header_gap = 8.0_f32.min(after_dot_w * 0.1);

        let title_w = if show_badge {
            let badge_rect = Rect::new(
                content_x + content_w - badge_w,
                cursor_y + (FLYOUT_HEADER_HEIGHT - FLYOUT_BADGE_HEIGHT) * 0.5,
                badge_w,
                FLYOUT_BADGE_HEIGHT,
            );
            overlay.primitives.push(outlined(
                badge_rect,
                FLYOUT_BADGE_RADIUS,
                effective_sev.soft_surface_token(),
                effective_sev.border_token(),
                1.0,
                0.0,
                1,
            ));
            push_text(
                &mut overlay,
                shape,
                badge_text,
                badge_rect,
                10.0,
                600,
                AlignX::Center,
                AlignY::Middle,
                effective_sev.text_token(),
                2,
            );
            (badge_rect.origin.x - title_x - header_gap).max(0.0)
        } else {
            after_dot_w
        };

        push_text(
            &mut overlay,
            shape,
            &desc.labels.title,
            Rect::new(title_x, cursor_y, title_w, FLYOUT_HEADER_HEIGHT),
            12.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            2,
        );
        cursor_y += FLYOUT_HEADER_HEIGHT;
    }

    let push_divider = |overlay: &mut OverlaySurface, y: f32| {
        let line_y = y + (FLYOUT_DIVIDER_BLOCK - 1.0) * 0.5;
        overlay.primitives.push(surface(
            Rect::new(content_x, line_y, content_w, 1.0),
            0.0,
            Token::DIVIDER,
            1,
        ));
    };

    // 2. 核心性能指标区（有有效采样且纵向空间充足时展示 Frame Time / FPS / Budget / CPU / GPU）。
    if desc.has_core_samples()
        && cursor_y + FLYOUT_DIVIDER_BLOCK + FLYOUT_ROW_HEIGHT <= content_max_y + 0.01
    {
        push_divider(&mut overlay, cursor_y);
        cursor_y += FLYOUT_DIVIDER_BLOCK;

        let snap = &desc.snapshot;
        let fps = snap.fps.max(0.0);
        let fps_low = snap.fps_1_percent_low.max(0.0);
        let fps_value = if fps_low > 0.0 {
            format!("{fps:.0} (1% Low {fps_low:.0})")
        } else {
            format!("{fps:.0}")
        };
        let frame_value = format!("{:.2} ms", snap.frame_ms.max(0.0));
        let budget_ms = snap.budget_ms.max(0.0);
        let budget_value = format!("{budget_ms:.1} ms ({:.0}%)", snap.budget_percent().max(0.0));
        let cpu_value = format!("{:.2} ms", snap.cpu.total_ms().max(0.0));
        let gpu_value = snap.gpu.map_or_else(
            || "N/A".to_owned(),
            |g| format!("{:.2} ms", g.total_ms.max(0.0)),
        );

        let core_rows = [
            (&desc.labels.frame_time_label, frame_value),
            (&desc.labels.fps_label, fps_value),
            (&desc.labels.budget_label, budget_value),
            (&desc.labels.cpu_label, cpu_value),
            (&desc.labels.gpu_label, gpu_value),
        ];

        let col_gap = 8.0_f32.min(content_w * 0.1);
        let avail_w = (content_w - col_gap).max(0.0);
        let label_w = (content_w * 0.44).min(avail_w);
        let value_w = (avail_w - label_w).max(0.0);

        for (label, value) in core_rows {
            if cursor_y + FLYOUT_ROW_HEIGHT > content_max_y + 0.01 {
                break;
            }
            push_text(
                &mut overlay,
                shape,
                label,
                Rect::new(content_x, cursor_y, label_w, FLYOUT_ROW_HEIGHT),
                11.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                2,
            );
            push_text(
                &mut overlay,
                shape,
                &value,
                Rect::new(
                    content_x + content_w - value_w,
                    cursor_y,
                    value_w,
                    FLYOUT_ROW_HEIGHT,
                ),
                11.0,
                600,
                AlignX::Right,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                2,
            );
            cursor_y += FLYOUT_ROW_HEIGHT;
        }
    }

    // 3. 自定义指标分组区（显式 sections + 按 group 归并的 snapshot.custom_metrics）。
    let sections = desc.collect_display_sections();
    'sections: for section in &sections {
        if cursor_y + FLYOUT_DIVIDER_BLOCK + FLYOUT_SECTION_TITLE_HEIGHT + FLYOUT_ROW_HEIGHT
            > content_max_y + 0.01
        {
            break;
        }
        push_divider(&mut overlay, cursor_y);
        cursor_y += FLYOUT_DIVIDER_BLOCK;

        push_text(
            &mut overlay,
            shape,
            &section.title,
            Rect::new(content_x, cursor_y, content_w, FLYOUT_SECTION_TITLE_HEIGHT),
            10.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            2,
        );
        cursor_y += FLYOUT_SECTION_TITLE_HEIGHT;

        for item in &section.items {
            if cursor_y + FLYOUT_ROW_HEIGHT > content_max_y + 0.01 {
                break 'sections;
            }
            let mut label_x = content_x;
            let value_color = if let Some(item_sev) = item.severity {
                if content_w >= FLYOUT_ITEM_DOT_SIZE {
                    let item_dot = Rect::new(
                        content_x,
                        cursor_y + (FLYOUT_ROW_HEIGHT - FLYOUT_ITEM_DOT_SIZE) * 0.5,
                        FLYOUT_ITEM_DOT_SIZE,
                        FLYOUT_ITEM_DOT_SIZE,
                    );
                    overlay.primitives.push(surface(
                        item_dot,
                        FLYOUT_ITEM_DOT_SIZE * 0.5,
                        item_sev.dot_token(),
                        1,
                    ));
                    label_x = item_dot.max().x + 6.0;
                }
                if matches!(
                    item_sev,
                    PerfSeverity::Info | PerfSeverity::Caution | PerfSeverity::Critical
                ) {
                    item_sev.text_token()
                } else {
                    Token::TEXT_PRIMARY
                }
            } else {
                Token::TEXT_PRIMARY
            };

            let remaining_w = (content_x + content_w - label_x).max(0.0);
            let col_gap = 6.0_f32.min(remaining_w * 0.1);
            let avail_w = (remaining_w - col_gap).max(0.0);
            let label_w = (remaining_w * 0.54).min(avail_w);
            let value_w = (avail_w - label_w).max(0.0);
            push_text(
                &mut overlay,
                shape,
                &item.label,
                Rect::new(label_x, cursor_y, label_w, FLYOUT_ROW_HEIGHT),
                11.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                2,
            );
            push_text(
                &mut overlay,
                shape,
                &item.value,
                Rect::new(
                    content_x + content_w - value_w,
                    cursor_y,
                    value_w,
                    FLYOUT_ROW_HEIGHT,
                ),
                11.0,
                600,
                AlignX::Right,
                AlignY::Middle,
                value_color,
                2,
            );
            cursor_y += FLYOUT_ROW_HEIGHT;

            if let Some(detail) = item.detail.as_deref().filter(|d| !d.is_empty()) {
                if cursor_y + FLYOUT_DETAIL_HEIGHT <= content_max_y + 0.01 {
                    let detail_w = (content_x + content_w - label_x).max(0.0);
                    push_text(
                        &mut overlay,
                        shape,
                        detail,
                        Rect::new(label_x, cursor_y, detail_w, FLYOUT_DETAIL_HEIGHT),
                        10.0,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_SECONDARY,
                        2,
                    );
                    cursor_y += FLYOUT_DETAIL_HEIGHT;
                }
            }
        }
    }

    // 4. 底部分割线与点击引导提示（严格受 `inner_bottom` 约束，绝不穿透底板）。
    if has_footer && cursor_y + FLYOUT_DIVIDER_BLOCK + FLYOUT_FOOTER_HEIGHT <= inner_bottom + 0.01 {
        push_divider(&mut overlay, cursor_y);
        cursor_y += FLYOUT_DIVIDER_BLOCK;
        push_text(
            &mut overlay,
            shape,
            &desc.labels.footer_hint,
            Rect::new(content_x, cursor_y, content_w, FLYOUT_FOOTER_HEIGHT),
            10.0,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            2,
        );
    }

    overlay
}

impl UiWidget for PerfStatusBarItemDesc {
    type State = PerfStatusBarItemState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let summary = self.resolved_summary();
        let measured = text_ctx.measure_line(&summary, self.style.font_size, 500);
        let width = (self.style.padding_x * 2.0
            + self.style.dot_size
            + self.style.gap
            + measured.x.ceil()
            + 2.0)
            .max(48.0);
        let height = self.style.height.max(18.0);
        Vec2::new(width, height)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::from_consumed(matches!(event, WidgetInputEvent::PointerDown { .. }))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_perf_status_bar_item_with_shaper(
            node,
            &desc,
            control,
            |text, r, size, weight, ax, ay| {
                text_ctx.shape_line_ellipsized(text, r, size, weight, ax, ay)
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::{OverlayKind, POPUP_GAP};

    fn active_snapshot(frame_ms: f32, budget_ms: f32, fps: f32) -> PerformanceSnapshot {
        PerformanceSnapshot {
            fps,
            frame_ms,
            budget_ms,
            is_idle: false,
            ..PerformanceSnapshot::default()
        }
    }

    #[test]
    fn severity_merging_and_override_behave_consistently() {
        let good_snap = active_snapshot(4.0, 16.666_666, 120.0);
        let desc = PerfStatusBarItemDesc::new(good_snap.clone()).with_section(
            PerfMetricSection::new("Pipeline")
                .with_item(CustomMetric::new("Cache", "92%").with_severity(PerfSeverity::Info))
                .with_item(
                    CustomMetric::new("Queue", "14 pending").with_severity(PerfSeverity::Caution),
                ),
        );
        assert_eq!(desc.effective_severity(), PerfSeverity::Caution);

        // `snapshot.custom_metrics` 中的 Critical 也必须向上归并。
        let mut crit_snap = good_snap;
        crit_snap.custom_metrics.push(
            CustomMetric::new("Decoder", "Stalled")
                .with_severity(PerfSeverity::Critical)
                .with_group("Runtime"),
        );
        let desc_crit = PerfStatusBarItemDesc::new(crit_snap);
        assert_eq!(desc_crit.effective_severity(), PerfSeverity::Critical);

        // 显式 `severity_override` 优先级最高。
        let desc_override = desc_crit.with_severity_override(Some(PerfSeverity::Info));
        assert_eq!(desc_override.effective_severity(), PerfSeverity::Info);
    }

    #[test]
    fn errors_only_noise_policy_suppresses_non_critical_pill_alerts() {
        let caution_snap = active_snapshot(13.5, 16.666_666, 74.0);
        let standard = PerfStatusBarItemDesc::new(caution_snap.clone())
            .with_noise_policy(PerfStatusNoisePolicy::Standard);
        assert_eq!(standard.effective_severity(), PerfSeverity::Caution);
        assert_eq!(standard.display_severity(), PerfSeverity::Caution);
        let (dot_std, bg_std, border_std, text_std) =
            standard.resolved_pill_tokens(ControlState::default());
        assert_eq!(dot_std, Token::WARNING);
        assert_eq!(bg_std, Token::STATUS_BAR_SURFACE);
        assert_eq!(border_std, Token::NONE);
        assert_eq!(text_std, Token::WARNING);

        // `ErrorsOnly` 下 Caution 在状态栏项上降噪为低存在感正常态，但有效严重度保持 Caution。
        let quiet = PerfStatusBarItemDesc::new(caution_snap)
            .with_noise_policy(PerfStatusNoisePolicy::ErrorsOnly);
        assert_eq!(quiet.effective_severity(), PerfSeverity::Caution);
        assert_eq!(quiet.display_severity(), PerfSeverity::Good);
        let (dot_q, bg_q, border_q, text_q) = quiet.resolved_pill_tokens(ControlState::default());
        assert_eq!(dot_q, Token::SUCCESS);
        assert_eq!(bg_q, Token::STATUS_BAR_SURFACE);
        assert_eq!(border_q, Token::NONE);
        assert_eq!(text_q, Token::TEXT_SECONDARY);

        // `Critical` 在 `ErrorsOnly` 下仅通过状态圆点与语义文本提示，无彩色描边与刺眼满底。
        let critical = PerfStatusBarItemDesc::new(active_snapshot(20.0, 16.666_666, 50.0))
            .with_noise_policy(PerfStatusNoisePolicy::ErrorsOnly);
        assert_eq!(critical.display_severity(), PerfSeverity::Critical);
        let (dot_c, bg_c, border_c, text_c) =
            critical.resolved_pill_tokens(ControlState::default());
        assert_eq!(dot_c, Token::ERROR);
        assert_eq!(bg_c, Token::STATUS_BAR_SURFACE);
        assert_eq!(border_c, Token::NONE);
        assert_eq!(text_c, Token::ERROR);
    }

    #[test]
    fn hover_emits_tooltip_flyout_and_idle_emits_zero_overlays() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let anchor = Rect::new(1170.0, 772.0, 98.0, 24.0);
        let desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::catalog_preview())
            .with_rect(anchor)
            .with_viewport(viewport)
            .with_section(
                PerfMetricSection::new("Memory").with_item(
                    CustomMetric::new("Heap", "142 MiB")
                        .with_detail("Peak 180 MiB")
                        .with_severity(PerfSeverity::Good),
                ),
            );

        // 非悬停态：零浮层。
        let idle_out = emit_perf_status_bar_item(100, &desc, ControlState::default());
        assert!(idle_out.overlays.is_empty());
        assert!(idle_out.hit.is_some());

        // 悬停态：产出 1 个鼠标穿透 Tooltip 浮层并携带亚克力背板请求。
        let hovered_state = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let hovered_out = emit_perf_status_bar_item(100, &desc, hovered_state);
        assert_eq!(hovered_out.overlays.len(), 1);
        let ov = &hovered_out.overlays[0];
        assert_eq!(ov.kind, OverlayKind::Tooltip);
        assert!(ov.hits.is_empty());
        assert!(
            ov.backdrop.is_none(),
            "backdrop must be resolved via SurfaceChrome::overlay instead of standalone BackdropRequest"
        );
        let chrome = ov
            .surface_chrome
            .expect("PerfStatusBarItem flyout must attach SurfaceChrome::overlay");
        assert_eq!(chrome.corner_radii, [ACRYLIC_OVERLAY_RADIUS; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Island.shadow_radius()
        );
        assert!(!ov.primitives.is_empty());

        // `force_flyout_open = true` 在非悬停态下也会产出浮层。
        let forced = desc.with_force_flyout_open(true);
        let forced_out = emit_perf_status_bar_item(100, &forced, ControlState::default());
        assert_eq!(forced_out.overlays.len(), 1);
    }

    #[test]
    fn bottom_right_flyout_clamps_inside_viewport_without_overflow() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let anchor = Rect::new(1190.0, 774.0, 86.0, 24.0);
        let desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::catalog_preview())
            .with_rect(anchor)
            .with_viewport(viewport)
            .with_section(
                PerfMetricSection::new("Services")
                    .with_item(CustomMetric::new("Worker", "4 active"))
                    .with_item(
                        CustomMetric::new("Indexer", "Synced").with_detail("0 pending tasks"),
                    ),
            );

        let flyout_rect = desc.compute_flyout_rect(anchor, viewport);
        assert!(flyout_rect.origin.x >= viewport.origin.x);
        assert!(flyout_rect.origin.y >= viewport.origin.y);
        assert!(flyout_rect.max().x <= viewport.max().x);
        assert!(flyout_rect.max().y <= viewport.max().y);
        // 位于状态栏右下角时应向上展开（浮层底边不低于锚点顶边）。
        assert!(flyout_rect.max().y <= anchor.origin.y);
    }

    #[test]
    fn state_handle_action_opens_panel_only_on_matching_key() {
        let mut state = PerfStatusBarItemState;
        assert_eq!(state.handle_action(42, 42), PerfStatusBarAction::OpenPanel);
        assert_eq!(state.handle_action(42, 99), PerfStatusBarAction::None);
    }

    #[test]
    fn pill_tokens_and_presets_use_semantic_tokens() {
        let default_style = PerfStatusBarStyle::default();
        let subtle = PerfStatusBarStyle::subtle();
        assert_eq!(default_style, subtle);
        assert_eq!(subtle.corner_radius, Some(4.0));
        assert_eq!(subtle.normal_border, Token::NONE);
        assert_eq!(subtle.resolved_corner_radius(), 4.0);
        let pill = PerfStatusBarStyle::pill();
        assert_eq!(pill.corner_radius, None);
        assert_eq!(pill.resolved_corner_radius(), pill.height * 0.5);

        // 无论默认 `subtle()` 还是显式 `pill()`，Caution/Critical 告警态均无彩色描边/满底，
        // 且悬停/按下走标准中性表面令牌。
        for style in [subtle, pill] {
            for (snap, expected_token) in [
                (active_snapshot(13.5, 16.666_666, 74.0), Token::WARNING),
                (active_snapshot(20.0, 16.666_666, 50.0), Token::ERROR),
            ] {
                let alert = PerfStatusBarItemDesc::new(snap).with_style(style);
                let (dot, bg, border, text) = alert.resolved_pill_tokens(ControlState::default());
                assert_eq!(dot, expected_token);
                assert_eq!(bg, style.normal_surface);
                assert_eq!(border, Token::NONE);
                assert_eq!(text, expected_token);

                let (_, hover_bg, hover_border, _) = alert.resolved_pill_tokens(ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                });
                assert_eq!(hover_bg, style.hover_surface);
                assert_eq!(hover_border, Token::NONE);

                let (_, pressed_bg, pressed_border, _) = alert.resolved_pill_tokens(ControlState {
                    phase: PointerPhase::Pressed,
                    ..ControlState::default()
                });
                assert_eq!(pressed_bg, style.pressed_surface);
                assert_eq!(pressed_border, Token::NONE);
            }
        }

        let desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::default()).with_style(subtle);
        let (dot_h, bg_h, _, _) = desc.resolved_pill_tokens(ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        });
        assert_eq!(dot_h, Token::TEXT_SECONDARY);
        assert_eq!(bg_h, Token::CONTROL_HOVER);

        let (_, bg_p, _, _) = desc.resolved_pill_tokens(ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        });
        assert_eq!(bg_p, Token::PRESSED);

        let (dot_d, bg_d, border_d, text_d) = desc.resolved_pill_tokens(ControlState {
            disabled: true,
            ..ControlState::default()
        });
        assert_eq!(dot_d, Token::TEXT_DISABLED);
        assert_eq!(bg_d, Token::CONTROL_DISABLED_BG);
        assert_eq!(border_d, Token::CONTROL_DISABLED_BORDER);
        assert_eq!(text_d, Token::TEXT_DISABLED);
    }

    #[test]
    fn custom_metric_builders_preserve_fields() {
        let metric = CustomMetric::new("Render Queue", "3 jobs")
            .with_detail("Avg 1.2 ms")
            .with_severity(PerfSeverity::Info)
            .with_group("Graphics");
        assert_eq!(metric.label, "Render Queue");
        assert_eq!(metric.value, "3 jobs");
        assert_eq!(metric.detail.as_deref(), Some("Avg 1.2 ms"));
        assert_eq!(metric.severity, Some(PerfSeverity::Info));
        assert_eq!(metric.group.as_deref(), Some("Graphics"));
    }

    #[test]
    fn all_24_control_states_keep_constant_primitive_count_and_apply_focus_ring() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let anchor = Rect::new(1120.0, 772.0, 110.0, 24.0);
        let desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::catalog_preview())
            .with_rect(anchor)
            .with_viewport(viewport);

        let phases = [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ];
        let mut expected_count = None;
        let mut checked = 0usize;

        for phase in phases {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let out = emit_perf_status_bar_item(200, &desc, state);
                        let count = out.primitives.len();
                        if let Some(exp) = expected_count {
                            assert_eq!(
                                count, exp,
                                "primitive count must stay constant across all 24 states (state={state:?})"
                            );
                        } else {
                            expected_count = Some(count);
                        }

                        let (_, _, border, _) = desc.resolved_pill_tokens(state);
                        if disabled {
                            assert_eq!(border, Token::CONTROL_DISABLED_BORDER);
                        } else if focused {
                            assert_eq!(border, Token::FOCUS_RING);
                        }
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 24);
        assert_eq!(expected_count, Some(2));
    }

    #[test]
    fn empty_default_snapshot_emits_gracefully_with_no_samples_summary() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(680.0, 572.0, 96.0, 24.0);
        let desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::default())
            .with_rect(anchor)
            .with_viewport(viewport)
            .with_force_flyout_open(true);

        assert_eq!(desc.resolved_summary(), desc.labels.no_samples_label);
        assert_eq!(desc.effective_severity(), PerfSeverity::Idle);

        let mut shaped_texts = Vec::new();
        let out = emit_perf_status_bar_item_with_shaper(
            201,
            &desc,
            ControlState::default(),
            |text, _, _, _, _, _| {
                shaped_texts.push(text.to_owned());
                Vec::new()
            },
        );
        assert_eq!(out.primitives.len(), 2);
        assert_eq!(out.overlays.len(), 1);
        assert!(shaped_texts.iter().any(|t| t == &desc.labels.title));
        assert!(shaped_texts.iter().any(|t| t == &desc.labels.footer_hint));
        assert!(
            !shaped_texts
                .iter()
                .any(|t| t == &desc.labels.frame_time_label)
        );
    }

    #[test]
    fn zero_and_tiny_viewports_clamp_flyout_without_overflow_or_overlap() {
        // 1) 空视口 `Rect::ZERO`：自动退化为安全正尺寸视口并正常发射。
        let anchor = Rect::new(100.0, 100.0, 96.0, 24.0);
        let zero_vp_desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::catalog_preview())
            .with_rect(anchor)
            .with_viewport(Rect::ZERO)
            .with_force_flyout_open(true);
        let zero_rect = zero_vp_desc.compute_flyout_rect(anchor, Rect::ZERO);
        assert!(zero_rect.size.x > 1.0 && zero_rect.size.y > 1.0);
        let zero_out = emit_perf_status_bar_item(202, &zero_vp_desc, ControlState::default());
        assert_eq!(zero_out.overlays.len(), 1);
        assert!(!zero_out.overlays[0].primitives.is_empty());

        // 2) 极小视口 `120×80`：所有文本绘制盒必须严格落在浮层边界内且互不重叠。
        let tiny_vp = Rect::new(0.0, 0.0, 120.0, 80.0);
        let tiny_anchor = Rect::new(20.0, 52.0, 96.0, 24.0);
        let tiny_desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::catalog_preview())
            .with_rect(tiny_anchor)
            .with_viewport(tiny_vp)
            .with_section(
                PerfMetricSection::new("Pipeline").with_item(
                    CustomMetric::new("Worker Queue Depth", "128 items")
                        .with_detail("Backpressure active")
                        .with_severity(PerfSeverity::Caution),
                ),
            )
            .with_force_flyout_open(true);

        let mut flyout_boxes: Vec<(String, Rect)> = Vec::new();
        let tiny_out = emit_perf_status_bar_item_with_shaper(
            203,
            &tiny_desc,
            ControlState::default(),
            |text, rect, _, _, _, _| {
                // 仅收集浮层内文本盒（排除主胶囊摘要矩形）。
                if rect.origin.y != tiny_anchor.origin.y || rect.size.y != tiny_anchor.size.y {
                    flyout_boxes.push((text.to_owned(), rect));
                }
                Vec::new()
            },
        );
        assert_eq!(tiny_out.overlays.len(), 1);
        let flyout_rect = tiny_out.overlays[0].bounds;
        assert!(flyout_rect.size.x <= tiny_vp.size.x + 0.01);
        assert!(flyout_rect.size.y <= tiny_vp.size.y + 0.01);

        for (label, b) in &flyout_boxes {
            assert!(
                b.origin.x >= flyout_rect.origin.x - 0.01
                    && b.max().x <= flyout_rect.max().x + 0.01
                    && b.origin.y >= flyout_rect.origin.y - 0.01
                    && b.max().y <= flyout_rect.max().y + 0.01,
                "text box `{label}` ({b:?}) overflowed flyout rect ({flyout_rect:?})"
            );
        }
        for i in 0..flyout_boxes.len() {
            for j in (i + 1)..flyout_boxes.len() {
                let a = flyout_boxes[i].1;
                let b = flyout_boxes[j].1;
                let overlap_x = a.origin.x < b.max().x - 0.01 && b.origin.x < a.max().x - 0.01;
                let overlap_y = a.origin.y < b.max().y - 0.01 && b.origin.y < a.max().y - 0.01;
                assert!(
                    !(overlap_x && overlap_y),
                    "overlapping text boxes `{}` ({a:?}) and `{}` ({b:?})",
                    flyout_boxes[i].0,
                    flyout_boxes[j].0
                );
            }
        }
    }

    #[test]
    fn many_long_custom_sections_prevent_overflow_and_merge_same_title() {
        let mut snap = PerformanceSnapshot::catalog_preview();
        snap.fps = -12.0;
        snap.fps_1_percent_low = -5.0;
        snap.budget_ms = -16.0;
        snap.custom_metrics.push(
            CustomMetric::new("Snapshot Shared Metric", "42 ops/s")
                .with_group("SharedGroup")
                .with_severity(PerfSeverity::Info),
        );

        let viewport = Rect::new(0.0, 0.0, 320.0, 280.0);
        let anchor = Rect::new(200.0, 252.0, 108.0, 24.0);
        let mut desc = PerfStatusBarItemDesc::new(snap)
            .with_rect(anchor)
            .with_viewport(viewport)
            .with_force_flyout_open(true)
            .with_section(
                PerfMetricSection::new("SharedGroup")
                    .with_item(CustomMetric::new("Explicit Shared Metric", "99.9%")),
            );

        for s in 0..8 {
            let mut section = PerfMetricSection::new(format!(
                "Long Custom Metric Section Title Number {s} With Extra Descriptive Words"
            ));
            for i in 0..4 {
                section = section.with_item(
                    CustomMetric::new(
                        format!("Very Long Metric Label {s}-{i} Exceeding Typical Column Width"),
                        format!("999,999.{i} ms / 100.0%"),
                    )
                    .with_detail(format!(
                        "Extended diagnostic detail line {s}-{i} explaining pipeline saturation"
                    ))
                    .with_severity(PerfSeverity::Caution),
                );
            }
            desc = desc.with_section(section);
        }

        // 同名分组必须自动合并。
        let merged = desc.collect_display_sections();
        let shared_sections: Vec<_> = merged.iter().filter(|s| s.title == "SharedGroup").collect();
        assert_eq!(shared_sections.len(), 1);
        assert_eq!(shared_sections[0].items.len(), 2);

        let mut flyout_boxes: Vec<(String, Rect)> = Vec::new();
        let out = emit_perf_status_bar_item_with_shaper(
            204,
            &desc,
            ControlState::default(),
            |text, rect, _, _, _, _| {
                if rect.origin.y != anchor.origin.y || rect.size.y != anchor.size.y {
                    flyout_boxes.push((text.to_owned(), rect));
                }
                Vec::new()
            },
        );
        assert_eq!(out.overlays.len(), 1);
        let flyout_rect = out.overlays[0].bounds;
        assert!(flyout_rect.size.x <= viewport.size.x + 0.01);
        assert!(flyout_rect.size.y <= viewport.size.y + 0.01);

        // 底部提示必须保留且不被自定义分组穿透或覆盖。
        assert!(
            flyout_boxes
                .iter()
                .any(|(t, _)| t == &desc.labels.footer_hint),
            "footer hint should remain visible when custom sections are truncated"
        );
        // 负值防护：不应出现 `-12` 或 `-16.0 ms`。
        assert!(
            !flyout_boxes
                .iter()
                .any(|(t, _)| t.contains("-12") || t.contains("-16.0"))
        );

        for (label, b) in &flyout_boxes {
            assert!(
                b.origin.x >= flyout_rect.origin.x - 0.01
                    && b.max().x <= flyout_rect.max().x + 0.01
                    && b.origin.y >= flyout_rect.origin.y - 0.01
                    && b.max().y <= flyout_rect.max().y + 0.01,
                "text box `{label}` ({b:?}) overflowed flyout rect ({flyout_rect:?})"
            );
        }
        for i in 0..flyout_boxes.len() {
            for j in (i + 1)..flyout_boxes.len() {
                let a = flyout_boxes[i].1;
                let b = flyout_boxes[j].1;
                let overlap_x = a.origin.x < b.max().x - 0.01 && b.origin.x < a.max().x - 0.01;
                let overlap_y = a.origin.y < b.max().y - 0.01 && b.origin.y < a.max().y - 0.01;
                assert!(
                    !(overlap_x && overlap_y),
                    "overlapping text boxes `{}` ({a:?}) and `{}` ({b:?})",
                    flyout_boxes[i].0,
                    flyout_boxes[j].0
                );
            }
        }
    }

    #[test]
    fn flyout_in_640x480_viewport_clamps_above_status_bar_without_overflow() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 480.0);
        let anchor = Rect::new(520.0, 454.0, 108.0, 24.0);
        let mut desc = PerfStatusBarItemDesc::new(PerformanceSnapshot::catalog_preview())
            .with_rect(anchor)
            .with_viewport(viewport)
            .with_force_flyout_open(true);
        for s in 0..6 {
            let mut section = PerfMetricSection::new(format!("Subsystem {s}"));
            for i in 0..3 {
                section = section.with_item(
                    CustomMetric::new(format!("Metric {s}-{i}"), format!("{i}2.4 ms"))
                        .with_detail(format!("Diagnostic detail {s}-{i}")),
                );
            }
            desc = desc.with_section(section);
        }

        // 自然高度远超 640x480 窗口高度，必须被钳制在状态栏上方可用空间内。
        assert!(desc.compute_flyout_size().y > viewport.height());
        let flyout_rect = desc.compute_flyout_rect(anchor, viewport);
        assert!(
            flyout_rect.origin.y >= viewport.origin.y + TOOLTIP_VIEWPORT_MARGIN - 0.01,
            "flyout top overflowed safe viewport: {flyout_rect:?}"
        );
        assert!(
            flyout_rect.max().y <= anchor.origin.y - POPUP_GAP + 0.01,
            "flyout overlapped status bar anchor: {flyout_rect:?} vs {anchor:?}"
        );
        assert!(flyout_rect.origin.x >= viewport.origin.x + TOOLTIP_VIEWPORT_MARGIN - 0.01);
        assert!(flyout_rect.max().x <= viewport.max().x - TOOLTIP_VIEWPORT_MARGIN + 0.01);

        let mut flyout_boxes: Vec<(String, Rect)> = Vec::new();
        let out = emit_perf_status_bar_item_with_shaper(
            205,
            &desc,
            ControlState::default(),
            |text, rect, _, _, _, _| {
                if rect.origin.y != anchor.origin.y || rect.size.y != anchor.size.y {
                    flyout_boxes.push((text.to_owned(), rect));
                }
                Vec::new()
            },
        );
        assert_eq!(out.overlays.len(), 1);
        assert!(
            flyout_boxes
                .iter()
                .any(|(t, _)| t == &desc.labels.footer_hint)
        );
        for (label, b) in &flyout_boxes {
            assert!(
                b.origin.y >= flyout_rect.origin.y - 0.01
                    && b.max().y <= flyout_rect.max().y + 0.01,
                "text box `{label}` ({b:?}) overflowed clamped 640x480 flyout ({flyout_rect:?})"
            );
        }
    }
}
