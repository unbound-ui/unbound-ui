//! 状态栏性能监视器控件（`PerfStatusBarItem`，Issue #799）。
//!
//! 面向所有基于 `unbound-ui` / `unbound-app` 的桌面应用与组件提供开箱即用的
//! 状态栏紧凑性能胶囊与悬停亚克力详情浮层：
//! - **状态栏胶囊**：左侧语义状态圆点 + 右侧紧凑摘要文本，默认低存在感样式，
//!   支持 [`PerfStatusNoisePolicy::ErrorsOnly`] 降噪策略，点击后可打开完整性能面板；
//! - **悬停详情浮层**：采用 [`OverlaySurface::tooltip`]（鼠标穿透、不抢点击、不闪烁）+
//!   应用内亚克力底板与 [`place_anchored_popup_detailed`] 视口钳制，展示核心帧率/耗时/
//!   预算/CPU/GPU 指标以及任意自定义分组指标（[`PerfMetricSection`] / [`CustomMetric`]）；
//! - **纯令牌驱动**：100% 基于 [`unbound_theme::Token`] 与标准圆角常量，绝不硬编码颜色。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent};
use crate::overlay::{
    ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW, AcrylicPreset, BackdropRequest, Placement,
    acrylic_surface_primitives, place_anchored_popup_detailed,
};
use crate::performance_monitor::{CustomMetric, PerfSeverity, PerformanceSnapshot};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, OverlaySurface, PointerPhase, WidgetOutput};

const LAYER: u8 = 1;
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
    pub corner_radius: f32,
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
    /// 默认紧凑胶囊预设（高度 `24.0`，圆角 `12.0`）。
    #[must_use]
    pub const fn pill() -> Self {
        Self {
            height: 24.0,
            corner_radius: 12.0,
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

    /// 轻量化小圆角预设（圆角 `4.0`，与标准 Fluent 2 状态栏按钮一致）。
    #[must_use]
    pub const fn subtle() -> Self {
        Self {
            corner_radius: 4.0,
            ..Self::pill()
        }
    }

    #[must_use]
    pub const fn with_height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    #[must_use]
    pub const fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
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
        Self::pill()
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
            z: 1,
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

        let (base_bg, border, text) = if is_alert {
            (
                display_sev.soft_surface_token(),
                display_sev.border_token(),
                display_sev.text_token(),
            )
        } else {
            (
                self.style.normal_surface,
                self.style.normal_border,
                self.style.normal_text,
            )
        };

        let bg = match state.phase {
            PointerPhase::Pressed => self.style.pressed_surface,
            PointerPhase::Hovered => {
                if is_alert {
                    base_bg
                } else {
                    self.style.hover_surface
                }
            }
            PointerPhase::Idle => base_bg,
        };

        (dot, bg, border, text)
    }

    /// 归并显式 `sections` 与 `snapshot.custom_metrics`（按 `CustomMetric::group` 自动分组）。
    fn collect_display_sections(&self) -> Vec<PerfMetricSection> {
        let mut out: Vec<PerfMetricSection> = self
            .sections
            .iter()
            .filter(|s| !s.items.is_empty())
            .cloned()
            .collect();

        if self.snapshot.custom_metrics.is_empty() {
            return out;
        }

        let mut grouped: Vec<PerfMetricSection> = Vec::new();
        for metric in &self.snapshot.custom_metrics {
            let group_title = metric
                .group
                .as_deref()
                .filter(|g| !g.is_empty())
                .unwrap_or(DEFAULT_CUSTOM_SECTION_TITLE);
            if let Some(existing) = grouped.iter_mut().find(|s| s.title == group_title) {
                existing.items.push(metric.clone());
            } else {
                grouped.push(PerfMetricSection::new(group_title).with_item(metric.clone()));
            }
        }
        out.extend(grouped);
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

    /// 基于锚点矩形与宿主视口计算悬停浮层最终矩形（自动翻转并钳制在视口内）。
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
        place_anchored_popup_detailed(anchor, size, effective_vp, self.style.flyout_placement).rect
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
    let radius = style.corner_radius.min(rect.size.y * 0.5).max(0.0);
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
        out.hit = Some(
            HitRegion::new(node, LAYER, u32::from(z), rect).with_cursor(CursorKind::Pointer),
        );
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

    if let Some(req) = BackdropRequest::acrylic(overlay_key, flyout_rect, desc.style.flyout_acrylic)
    {
        overlay = overlay.with_backdrop(req.with_corner_radius(ACRYLIC_OVERLAY_RADIUS));
    }

    // 亚克力浮层底板（含阴影、毛玻璃底色与 `Token::FLYOUT_STROKE` 描边）。
    overlay.primitives.extend(acrylic_surface_primitives(
        flyout_rect,
        ACRYLIC_OVERLAY_RADIUS,
        0,
        desc.style.flyout_acrylic,
        ACRYLIC_OVERLAY_SHADOW,
    ));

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

    let content_x = flyout_rect.origin.x + FLYOUT_PAD_X;
    let content_w = (flyout_rect.size.x - FLYOUT_PAD_X * 2.0).max(40.0);
    let mut cursor_y = flyout_rect.origin.y + FLYOUT_PAD_TOP;

    // 1. 顶部标题栏：真实严重度圆点 + 标题 + 右侧严重度徽章。
    let effective_sev = desc.effective_severity();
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

    let badge_text = desc.labels.severity_label(effective_sev);
    let badge_w = ((badge_text.chars().count() as f32) * 6.5 + 14.0).clamp(46.0, 96.0);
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

    let title_x = header_dot.max().x + 6.0;
    let title_w = (badge_rect.origin.x - title_x - 8.0).max(24.0);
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

    let push_divider = |overlay: &mut OverlaySurface, y: f32| {
        let line_y = y + (FLYOUT_DIVIDER_BLOCK - 1.0) * 0.5;
        overlay.primitives.push(surface(
            Rect::new(content_x, line_y, content_w, 1.0),
            0.0,
            Token::DIVIDER,
            1,
        ));
    };

    // 2. 核心性能指标区（有有效采样时展示 Frame Time / FPS / Budget / CPU / GPU）。
    if desc.has_core_samples() {
        push_divider(&mut overlay, cursor_y);
        cursor_y += FLYOUT_DIVIDER_BLOCK;

        let snap = &desc.snapshot;
        let fps_value = if snap.fps_1_percent_low > 0.0 {
            format!("{:.0} (1% Low {:.0})", snap.fps, snap.fps_1_percent_low)
        } else {
            format!("{:.0}", snap.fps)
        };
        let frame_value = format!("{:.2} ms", snap.frame_ms.max(0.0));
        let budget_value = format!("{:.1} ms ({:.0}%)", snap.budget_ms, snap.budget_percent());
        let cpu_value = format!("{:.2} ms", snap.cpu.total_ms());
        let gpu_value = snap
            .gpu
            .map_or_else(|| "N/A".to_owned(), |g| format!("{:.2} ms", g.total_ms));

        let core_rows = [
            (&desc.labels.frame_time_label, frame_value),
            (&desc.labels.fps_label, fps_value),
            (&desc.labels.budget_label, budget_value),
            (&desc.labels.cpu_label, cpu_value),
            (&desc.labels.gpu_label, gpu_value),
        ];

        for (label, value) in core_rows {
            let label_w = (content_w * 0.44).max(60.0);
            let value_w = (content_w - label_w - 8.0).max(40.0);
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
    for section in &sections {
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
            let mut label_x = content_x;
            let value_color = if let Some(item_sev) = item.severity {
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

            let remaining_w = (content_x + content_w - label_x).max(40.0);
            let label_w = (remaining_w * 0.54).max(36.0);
            let value_w = (remaining_w - label_w - 6.0).max(32.0);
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
                let detail_w = (content_x + content_w - label_x).max(32.0);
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

    // 4. 底部分割线与点击引导提示。
    if !desc.labels.footer_hint.is_empty() {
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

    fn reduce(&self, _state: &mut Self::State, _rect: Rect, event: &WidgetInputEvent) -> bool {
        matches!(event, WidgetInputEvent::PointerDown { .. })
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
    use crate::overlay::OverlayKind;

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
        let desc = PerfStatusBarItemDesc::new(good_snap.clone())
            .with_section(
                PerfMetricSection::new("Pipeline")
                    .with_item(
                        CustomMetric::new("Cache", "92%").with_severity(PerfSeverity::Info),
                    )
                    .with_item(
                        CustomMetric::new("Queue", "14 pending")
                            .with_severity(PerfSeverity::Caution),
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
        assert_eq!(bg_std, Token::WARNING_SOFT);
        assert_eq!(border_std, Token::WARNING);
        assert_eq!(text_std, Token::WARNING);

        // `ErrorsOnly` 下 Caution 在胶囊上降噪为低存在感正常态，但有效严重度保持 Caution。
        let quiet = PerfStatusBarItemDesc::new(caution_snap)
            .with_noise_policy(PerfStatusNoisePolicy::ErrorsOnly);
        assert_eq!(quiet.effective_severity(), PerfSeverity::Caution);
        assert_eq!(quiet.display_severity(), PerfSeverity::Good);
        let (dot_q, bg_q, border_q, text_q) = quiet.resolved_pill_tokens(ControlState::default());
        assert_eq!(dot_q, Token::SUCCESS);
        assert_eq!(bg_q, Token::STATUS_BAR_SURFACE);
        assert_eq!(border_q, Token::NONE);
        assert_eq!(text_q, Token::TEXT_SECONDARY);

        // `Critical` 在 `ErrorsOnly` 下依然显示错误告警色。
        let critical = PerfStatusBarItemDesc::new(active_snapshot(20.0, 16.666_666, 50.0))
            .with_noise_policy(PerfStatusNoisePolicy::ErrorsOnly);
        assert_eq!(critical.display_severity(), PerfSeverity::Critical);
        let (dot_c, bg_c, border_c, text_c) =
            critical.resolved_pill_tokens(ControlState::default());
        assert_eq!(dot_c, Token::ERROR);
        assert_eq!(bg_c, Token::ERROR_SOFT);
        assert_eq!(border_c, Token::ERROR);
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
        assert!(ov.backdrop.is_some());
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
                        CustomMetric::new("Indexer", "Synced")
                            .with_detail("0 pending tasks"),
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
        let subtle = PerfStatusBarStyle::subtle();
        assert_eq!(subtle.corner_radius, 4.0);
        assert_eq!(PerfStatusBarStyle::pill().corner_radius, 12.0);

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
}
