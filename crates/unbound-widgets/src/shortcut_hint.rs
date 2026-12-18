//! 通用快捷键提示展示组件（`ShortcutHint`）。
//!
//! 面向菜单项尾置、列表/树行尾、命令面板与 ToolTip 等宿主场景，实现 `ADR-0064` 定义的
//! 统一展示语法与四级防回环渐进降级：
//! * 数据源优先消费 [`ShortcutDisplaySpec`]、[`InputSequence`]、[`InputChord`]、
//!   [`EffectiveBinding`] 与 [`CommandRegistry`]（解绑时自动折叠为 `None`），并支持安全字符串解析；
//! * 视觉语法分层：组合键内 `4px` + `+`（紧凑符号态隐藏 `+`），连击序列间 `8px` + `,`，
//!   备选分支间 `6px` + `or` 弱文本，非默认 [`TriggerPhase`] 末尾附加微缩弱文本徽章；
//! * 四级防抖动降级（基于外部 `available_width` 与可选 [`TextCtx`] 实测宽度）：
//!   `Full` → `CompactSymbols` → `PrimaryOnly` → `OverflowPolicy::{Hide, Visible}`；
//! * 24 态图元数恒定，`hit: None, focusable: false`，并生成完整英文 `A11yNode`。

use unbound_a11y::A11yNode;
use unbound_input::{
    CommandId, CommandRegistry, EffectiveBinding, InputChord, InputSequence, KeyDisplayDialect,
    KeymapOverrides, ShortcutDisplaySpec, ShortcutParseError,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::kbd::{
    CONTROL_RADIUS, KbdContent, KbdDesc, KbdSize, KbdVariant, center_glyphs_in_rect,
    emit_kbd_with_shaper, emit_kbd_with_text_ctx, glyphs_visual_bounds,
    measure_text_width_with_ctx,
};
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::{ControlState, WidgetOutput};

/// 组合键内部键帽与 `+` 连接符的水平间距（逻辑像素）。
const COMBO_GAP: f32 = 4.0;
/// 紧凑符号模式下相邻键帽的紧排间距（逻辑像素）。
const COMPACT_CAP_GAP: f32 = 2.0;
/// `+` 连接符占位宽度（逻辑像素）。
const PLUS_CONNECTOR_WIDTH: f32 = 8.0;
/// 连击序列步骤间的水平间距（逻辑像素）。
const STEP_GAP: f32 = 8.0;
/// `,` 连击分隔符占位宽度（逻辑像素）。
const COMMA_CONNECTOR_WIDTH: f32 = 6.0;
/// 备选分支间的水平间距（逻辑像素）。
const BRANCH_GAP: f32 = 6.0;
/// 非默认触发时机徽章的水平内边距（逻辑像素）。
const PHASE_BADGE_PAD_X: f32 = 4.0;
/// `Plain` 纯弱文本模式下组合键与 `+` 连接符之间的紧凑水平间距（逻辑像素）。
const PLAIN_COMBO_GAP: f32 = 1.0;
/// `Plain` 纯弱文本模式下紧凑符号键位间距（逻辑像素）。
const PLAIN_COMPACT_CAP_GAP: f32 = 1.0;
/// `Plain` 纯弱文本模式下 `+` 连接符占位宽度（逻辑像素）。
const PLAIN_PLUS_CONNECTOR_WIDTH: f32 = 6.0;
/// `Plain` 纯弱文本模式下连击序列步骤间距（逻辑像素）。
const PLAIN_STEP_GAP: f32 = 4.0;
/// `Plain` 纯弱文本模式下备选分支间距（逻辑像素）。
const PLAIN_BRANCH_GAP: f32 = 4.0;
/// `Plain` 纯弱文本模式下非默认触发时机弱文本内边距（逻辑像素）。
const PLAIN_PHASE_BADGE_PAD_X: f32 = 1.0;

/// 窄容器溢出策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum OverflowPolicy {
    /// 超出 `available_width` 且已达最高降级仍无法容纳时整组隐藏（默认，防止与主文案重叠）。
    #[default]
    Hide,
    /// 允许保留最小主绑定展示（不隐藏）。
    Visible,
}

/// `ShortcutHint` 四级渐进降级状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutHintDegradeLevel {
    /// 第 1 级：按目标方言完整展示。
    Full,
    /// 第 2 级：切换为 `CompactSymbols` 紧凑符号（隐藏 `+`）。
    CompactSymbols,
    /// 第 3 级：仅保留主绑定分支（裁掉 `' / '` 备选分支）并采用紧凑符号。
    PrimaryOnly,
    /// 第 4 级：按 [`OverflowPolicy::Hide`] 整组隐藏。
    Hidden,
}

/// 单个布局好的分隔符或弱文本元素。
#[derive(Clone, Debug, PartialEq)]
enum ConnectorItem {
    /// `+` 连接符矩形。
    Plus(Rect),
    /// `,` 连击分隔符矩形。
    Comma(Rect),
    /// `"or"` 备选分支弱文本矩形。
    OrText(Rect),
    /// 非默认触发时机徽章（矩形 + 标签）。
    PhaseBadge { rect: Rect, label: &'static str },
}

/// `ShortcutHint` 完整测宽与布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutHintLayout {
    /// 最终选定的降级档位。
    pub level: ShortcutHintDegradeLevel,
    /// 最终生效的显示方言。
    pub dialect: KeyDisplayDialect,
    /// 最终渲染的展示规格（已应用 `PrimaryOnly` 裁剪或空集隐藏）。
    pub effective_spec: ShortcutDisplaySpec,
    /// 布局后的键帽描述符列表。
    pub caps: Vec<KbdDesc>,
    /// 布局后的连接符与徽章列表。
    connectors: Vec<ConnectorItem>,
    /// 整组外包边界矩形。
    pub bounds: Rect,
}

impl ShortcutHintLayout {
    /// 整组提示是否被隐藏。
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        matches!(self.level, ShortcutHintDegradeLevel::Hidden)
    }
}

/// 通用快捷键提示描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutHintDesc {
    /// 目标放置矩形（取 `origin` 为起点，右对齐或居中由宿主决定；若未显式设置 `available_width`，
    /// 当 `rect.width() > 0.0` 时也可作为默认展示盒）。
    pub rect: Rect,
    /// 统一快捷键展示规格 IR。
    pub spec: ShortcutDisplaySpec,
    /// 目标显示方言（默认 [`KeyDisplayDialect::host_default()`]）。
    pub dialect: KeyDisplayDialect,
    /// 键帽尺寸档位（默认 [`KbdSize::Sm`]）。
    pub size: KbdSize,
    /// 键帽视觉变体（默认 [`KbdVariant::Plain`]）。
    pub variant: KbdVariant,
    /// 容器注入的最大可用宽度（`None` 表示不限制宽度，直接走 `Full`）。
    pub available_width: Option<f32>,
    /// 超限溢出策略（默认 [`OverflowPolicy::Hide`]）。
    pub overflow_policy: OverflowPolicy,
    /// 基础绘制 z-index。
    pub z: u16,
}

impl ShortcutHintDesc {
    /// 从 [`ShortcutDisplaySpec`] 构建快捷键提示描述符。
    #[must_use]
    pub fn from_spec(rect: Rect, spec: ShortcutDisplaySpec) -> Self {
        Self {
            rect,
            spec,
            dialect: KeyDisplayDialect::host_default(),
            size: KbdSize::Sm,
            variant: KbdVariant::Plain,
            available_width: None,
            overflow_policy: OverflowPolicy::Hide,
            z: 20,
        }
    }

    /// 从 [`InputSequence`] 构建快捷键提示描述符。
    #[must_use]
    pub fn from_sequence(rect: Rect, sequence: &InputSequence) -> Self {
        Self::from_spec(rect, ShortcutDisplaySpec::from_sequence(sequence))
    }

    /// 从单个 [`InputChord`] 构建快捷键提示描述符。
    #[must_use]
    pub fn from_chord(rect: Rect, chord: InputChord) -> Self {
        Self::from_spec(rect, ShortcutDisplaySpec::from_chord(chord))
    }

    /// 从 [`EffectiveBinding`] 构建快捷键提示描述符（已解绑时返回 `None`）。
    #[must_use]
    pub fn from_effective_binding(rect: Rect, binding: &EffectiveBinding) -> Option<Self> {
        ShortcutDisplaySpec::from_effective_binding(binding).map(|spec| Self::from_spec(rect, spec))
    }

    /// 从 [`CommandRegistry`] 与 [`KeymapOverrides`] 动态求值构建描述符（未注册或已解绑返回 `None`）。
    #[must_use]
    pub fn from_command(
        rect: Rect,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
        command_id: &CommandId,
    ) -> Option<Self> {
        registry
            .display_spec_for(command_id, overrides)
            .map(|spec| Self::from_spec(rect, spec))
    }

    /// 通过安全字符串解析器构建快捷键提示描述符。
    ///
    /// # Errors
    ///
    /// 输入不合法时返回 [`ShortcutParseError`]。
    pub fn parse(rect: Rect, raw: &str) -> Result<Self, ShortcutParseError> {
        let spec = unbound_input::parse_shortcut_str(raw)?;
        Ok(Self::from_spec(rect, spec))
    }

    /// 构造目录探针与展厅用的标准默认示例（`Ctrl+Shift+P`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::from_chord(rect, InputChord::character('p').with_ctrl().with_shift())
            .with_dialect(KeyDisplayDialect::Windows)
    }

    /// 设置显示方言。
    #[must_use]
    pub const fn with_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    /// 设置键帽尺寸档位。
    #[must_use]
    pub const fn with_size(mut self, size: KbdSize) -> Self {
        self.size = size;
        self
    }

    /// 设置键帽视觉变体。
    #[must_use]
    pub const fn with_variant(mut self, variant: KbdVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置外部可用宽度约束（用于四级渐进降级）。
    #[must_use]
    pub const fn with_available_width(mut self, available_width: Option<f32>) -> Self {
        self.available_width = available_width;
        self
    }

    /// 设置超限溢出策略。
    #[must_use]
    pub const fn with_overflow_policy(mut self, policy: OverflowPolicy) -> Self {
        self.overflow_policy = policy;
        self
    }

    /// 设置绘制 z-index。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 按 `available_width` 与可选 [`TextCtx`] 计算防回环四级降级布局。
    pub fn compute_layout(&self, mut text_ctx: Option<&mut TextCtx<'_>>) -> ShortcutHintLayout {
        let size = self.size;
        let mut measure = |text: &str, font_size: f32, weight: u16| -> f32 {
            if let Some(ctx) = text_ctx.as_deref_mut() {
                measure_text_width_with_ctx(ctx, text, font_size, weight)
            } else {
                let scale = if size.font_size() > 0.0 {
                    font_size / size.font_size()
                } else {
                    1.0
                };
                size.estimate_text_width(text) * scale
            }
        };
        self.compute_layout_with_measurer(&mut measure)
    }

    /// 通过外部字形塑形回调实测字形包围盒宽度，计算防回环四级降级布局。
    pub fn compute_layout_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
        &self,
        shape: &mut F,
    ) -> ShortcutHintLayout {
        let size = self.size;
        let mut measure = |text: &str, font_size: f32, _weight: u16| -> f32 {
            let quads = shape(text, Vec2::ZERO, font_size);
            glyphs_visual_bounds(&quads)
                .map(|b| b.width())
                .filter(|&w| w > 0.0)
                .unwrap_or_else(|| {
                    let scale = if size.font_size() > 0.0 {
                        font_size / size.font_size()
                    } else {
                        1.0
                    };
                    size.estimate_text_width(text) * scale
                })
        };
        self.compute_layout_with_measurer(&mut measure)
    }

    fn compute_layout_with_measurer<M: FnMut(&str, f32, u16) -> f32>(
        &self,
        measure: &mut M,
    ) -> ShortcutHintLayout {
        if self.spec.is_empty() {
            return ShortcutHintLayout {
                level: ShortcutHintDegradeLevel::Hidden,
                dialect: self.dialect,
                effective_spec: ShortcutDisplaySpec::default(),
                caps: Vec::new(),
                connectors: Vec::new(),
                bounds: Rect::new(self.rect.origin.x, self.rect.origin.y, 0.0, 0.0),
            };
        }

        let Some(limit) = self.available_width.filter(|w| w.is_finite() && *w >= 0.0) else {
            return self.layout_for_with_measurer(
                ShortcutHintDegradeLevel::Full,
                self.dialect,
                &self.spec,
                measure,
            );
        };

        // 第 1 级：完整方言展示。
        let full = self.layout_for_with_measurer(
            ShortcutHintDegradeLevel::Full,
            self.dialect,
            &self.spec,
            measure,
        );
        if full.bounds.width() <= limit {
            return full;
        }

        // 第 2 级：紧凑符号方言。
        let compact = self.layout_for_with_measurer(
            ShortcutHintDegradeLevel::CompactSymbols,
            KeyDisplayDialect::CompactSymbols,
            &self.spec,
            measure,
        );
        if compact.bounds.width() <= limit {
            return compact;
        }

        // 第 3 级：仅保留主绑定分支（裁掉备选分支）。
        let primary_spec = self.spec.primary_only();
        let primary = self.layout_for_with_measurer(
            ShortcutHintDegradeLevel::PrimaryOnly,
            KeyDisplayDialect::CompactSymbols,
            &primary_spec,
            measure,
        );
        if primary.bounds.width() <= limit || self.overflow_policy == OverflowPolicy::Visible {
            return primary;
        }

        // 第 4 级：按 `OverflowPolicy::Hide` 整组隐藏。
        ShortcutHintLayout {
            level: ShortcutHintDegradeLevel::Hidden,
            dialect: KeyDisplayDialect::CompactSymbols,
            effective_spec: ShortcutDisplaySpec::default(),
            caps: Vec::new(),
            connectors: Vec::new(),
            bounds: Rect::new(self.rect.origin.x, self.rect.origin.y, 0.0, 0.0),
        }
    }

    fn layout_for_with_measurer<M: FnMut(&str, f32, u16) -> f32>(
        &self,
        level: ShortcutHintDegradeLevel,
        dialect: KeyDisplayDialect,
        spec: &ShortcutDisplaySpec,
        measure: &mut M,
    ) -> ShortcutHintLayout {
        let mut caps = Vec::new();
        let mut connectors = Vec::new();
        let h = self.size.height();
        let origin_x = self.rect.origin.x;
        let origin_y = self.rect.origin.y;
        let mut x = origin_x;
        let is_plain = self.variant == KbdVariant::Plain;
        let combo_gap = if is_plain { PLAIN_COMBO_GAP } else { COMBO_GAP };
        let compact_cap_gap = if is_plain {
            PLAIN_COMPACT_CAP_GAP
        } else {
            COMPACT_CAP_GAP
        };
        let plus_w = if is_plain {
            PLAIN_PLUS_CONNECTOR_WIDTH
        } else {
            PLUS_CONNECTOR_WIDTH
        };
        let step_gap = if is_plain { PLAIN_STEP_GAP } else { STEP_GAP };
        let branch_gap = if is_plain {
            PLAIN_BRANCH_GAP
        } else {
            BRANCH_GAP
        };
        let badge_pad_x = if is_plain {
            PLAIN_PHASE_BADGE_PAD_X
        } else {
            PHASE_BADGE_PAD_X
        };

        let or_w = measure("or", self.size.font_size(), 400);

        for (b_idx, branch) in spec.branches.iter().enumerate() {
            if b_idx > 0 {
                x += branch_gap;
                connectors.push(ConnectorItem::OrText(Rect::new(x, origin_y, or_w, h)));
                x += or_w + branch_gap;
            }

            for (s_idx, step) in branch.steps.iter().enumerate() {
                if s_idx > 0 {
                    x += step_gap * 0.5;
                    connectors.push(ConnectorItem::Comma(Rect::new(
                        x,
                        origin_y,
                        COMMA_CONNECTOR_WIDTH,
                        h,
                    )));
                    x += COMMA_CONNECTOR_WIDTH + step_gap * 0.5;
                }

                for (t_idx, token) in step.tokens.iter().enumerate() {
                    if t_idx > 0 {
                        if dialect.is_compact() {
                            x += compact_cap_gap;
                        } else {
                            x += combo_gap;
                            connectors.push(ConnectorItem::Plus(Rect::new(x, origin_y, plus_w, h)));
                            x += plus_w + combo_gap;
                        }
                    }

                    let content = KbdContent::from_token(token, dialect);
                    let cap_w =
                        content.measure_width_for_variant_with(self.size, self.variant, measure);
                    let cap_rect = Rect::new(x, origin_y, cap_w, h);
                    let cap_desc = KbdDesc {
                        rect: cap_rect,
                        key: token.a11y_label(dialect),
                        size: self.size,
                        variant: self.variant,
                        content,
                        z: self.z,
                    };
                    caps.push(cap_desc);
                    x += cap_w;
                }
            }
        }

        if let Some(badge) = spec.non_default_phase_badge() {
            let badge_font = (self.size.font_size() - 1.5).max(9.0);
            let badge_weight = if is_plain { 400 } else { 500 };
            let text_w = measure(badge, badge_font, badge_weight);
            let badge_w = text_w + badge_pad_x * 2.0;
            x += COMBO_GAP;
            connectors.push(ConnectorItem::PhaseBadge {
                rect: Rect::new(x, origin_y + 1.0, badge_w, (h - 2.0).max(14.0)),
                label: badge,
            });
            x += badge_w;
        }

        let total_w = (x - origin_x).max(0.0);
        ShortcutHintLayout {
            level,
            dialect,
            effective_spec: spec.clone(),
            caps,
            connectors,
            bounds: Rect::new(origin_x, origin_y, total_w, h),
        }
    }
}

/// 发射通用快捷键提示组件（支持 [`TextCtx`] 精确测宽、四级渐进降级与英文读屏输出）。
#[must_use]
pub fn emit_shortcut_hint(
    node: u64,
    desc: &ShortcutHintDesc,
    state: ControlState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let layout = desc.compute_layout(text_ctx.as_deref_mut());
    if layout.is_hidden() {
        return WidgetOutput {
            hit: None,
            focusable: false,
            ..Default::default()
        };
    }

    let mut primitives = Vec::new();
    let mut payloads = Vec::new();

    for cap in &layout.caps {
        let out = emit_kbd_with_text_ctx(node, cap, state, text_ctx.as_deref_mut());
        let payload_base = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
        for mut prim in out.primitives {
            if payload_base != 0 && WidgetOutput::primitive_uses_payload(&prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            primitives.push(prim);
        }
        payloads.extend(out.payloads);
    }

    emit_connectors(
        &layout.connectors,
        desc.size,
        desc.variant,
        desc.z,
        state,
        text_ctx,
        None::<&mut fn(&str, Vec2, f32) -> Vec<GlyphQuad>>,
        &mut primitives,
        &mut payloads,
    );

    let a11y_text = desc.spec.a11y_label(layout.dialect);
    let a11y = A11yNode::static_text(a11y_text, layout.bounds).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

/// 通过外部字形塑形回调发射快捷键提示（供 `catalog.rs` 探针使用，零私有图集）。
#[must_use]
pub fn emit_shortcut_hint_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ShortcutHintDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let layout = desc.compute_layout_with_shaper(&mut shape);
    if layout.is_hidden() {
        return WidgetOutput {
            hit: None,
            focusable: false,
            ..Default::default()
        };
    }

    let mut primitives = Vec::new();
    let mut payloads = Vec::new();

    for cap in &layout.caps {
        let out = emit_kbd_with_shaper(node, cap, state, &mut shape);
        let payload_base = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
        for mut prim in out.primitives {
            if payload_base != 0 && WidgetOutput::primitive_uses_payload(&prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            primitives.push(prim);
        }
        payloads.extend(out.payloads);
    }

    emit_connectors(
        &layout.connectors,
        desc.size,
        desc.variant,
        desc.z,
        state,
        None,
        Some(&mut shape),
        &mut primitives,
        &mut payloads,
    );

    let a11y_text = desc.spec.a11y_label(layout.dialect);
    let a11y = A11yNode::static_text(a11y_text, layout.bounds).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_connectors<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    connectors: &[ConnectorItem],
    size: KbdSize,
    variant: KbdVariant,
    z: u16,
    state: ControlState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    mut shaper: Option<&mut F>,
    primitives: &mut Vec<unbound_gpu::data::GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let disabled = state.disabled;
    let weak_color = if disabled {
        Token::TEXT_DISABLED
    } else if variant == KbdVariant::Plain && state.focused {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    let badge_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let badge_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };

    for item in connectors {
        match item {
            ConnectorItem::Plus(r) => {
                let cx = r.origin.x + r.width() * 0.5;
                let cy = r.origin.y + r.height() * 0.5;
                curve_stroke(
                    [cx - 2.5, cy],
                    [cx + 2.5, cy],
                    1.2,
                    weak_color,
                    z + 1,
                    primitives,
                    payloads,
                );
                curve_stroke(
                    [cx, cy - 2.5],
                    [cx, cy + 2.5],
                    1.2,
                    weak_color,
                    z + 1,
                    primitives,
                    payloads,
                );
            }
            ConnectorItem::Comma(r) => {
                let cx = r.origin.x + r.width() * 0.5;
                let cy = r.origin.y + r.height() * 0.72;
                curve_stroke(
                    [cx + 0.6, cy - 1.5],
                    [cx - 0.8, cy + 2.0],
                    1.3,
                    weak_color,
                    z + 1,
                    primitives,
                    payloads,
                );
            }
            ConnectorItem::OrText(r) => {
                let quads = if let Some(ctx) = text_ctx.as_deref_mut() {
                    let mut q = ctx.shape_line(
                        "or",
                        *r,
                        size.font_size(),
                        400,
                        AlignX::Center,
                        AlignY::Middle,
                    );
                    center_glyphs_in_rect(&mut q, *r);
                    q
                } else if let Some(shape) = shaper.as_deref_mut() {
                    let mut q = shape("or", Vec2::ZERO, size.font_size());
                    center_glyphs_in_rect(&mut q, *r);
                    q
                } else {
                    Vec::new()
                };
                if !quads.is_empty() {
                    emit_glyphs(&quads, weak_color, z + 2, primitives, payloads);
                }
            }
            ConnectorItem::PhaseBadge { rect, label } => {
                let is_plain = variant == KbdVariant::Plain;
                if !is_plain {
                    primitives.push(outlined(
                        *rect,
                        CONTROL_RADIUS,
                        badge_bg,
                        badge_border,
                        1.0,
                        0.0,
                        z + 1,
                    ));
                }
                let badge_font = (size.font_size() - 1.5).max(9.0);
                let badge_weight = if is_plain { 400 } else { 500 };
                let quads = if let Some(ctx) = text_ctx.as_deref_mut() {
                    let mut q = ctx.shape_line(
                        label,
                        *rect,
                        badge_font,
                        badge_weight,
                        AlignX::Center,
                        AlignY::Middle,
                    );
                    center_glyphs_in_rect(&mut q, *rect);
                    q
                } else if let Some(shape) = shaper.as_deref_mut() {
                    let mut q = shape(label, Vec2::ZERO, badge_font);
                    center_glyphs_in_rect(&mut q, *rect);
                    q
                } else {
                    Vec::new()
                };
                if !quads.is_empty() {
                    emit_glyphs(&quads, weak_color, z + 2, primitives, payloads);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progressive_degradation_steps_through_four_levels() {
        let desc = ShortcutHintDesc::parse(Rect::new(0.0, 0.0, 240.0, 24.0), "Ctrl+Shift+P / F2")
            .expect("valid shortcut")
            .with_dialect(KeyDisplayDialect::Windows);

        let full = desc.compute_layout(None);
        assert_eq!(full.level, ShortcutHintDegradeLevel::Full);
        assert_eq!(full.caps.len(), 4);

        // 收紧宽度至仅能容纳紧凑符号。
        let compact_only = desc
            .clone()
            .with_available_width(Some(full.bounds.width() - 5.0))
            .compute_layout(None);
        assert!(matches!(
            compact_only.level,
            ShortcutHintDegradeLevel::CompactSymbols | ShortcutHintDegradeLevel::PrimaryOnly
        ));

        // 极窄宽度按 `OverflowPolicy::Hide` 整组隐藏。
        let hidden = desc
            .clone()
            .with_available_width(Some(12.0))
            .compute_layout(None);
        assert_eq!(hidden.level, ShortcutHintDegradeLevel::Hidden);
        assert!(hidden.is_hidden());
    }

    #[test]
    fn plain_variant_emits_zero_keycap_boxes_and_keeps_degradation_and_a11y() {
        use unbound_gpu::data::PrimType;

        let desc = ShortcutHintDesc::parse(Rect::new(0.0, 0.0, 240.0, 18.0), "Ctrl+Shift+P / F2")
            .expect("valid shortcut")
            .with_dialect(KeyDisplayDialect::Windows)
            .with_size(KbdSize::Xs);
        assert_eq!(desc.variant, KbdVariant::Plain);

        let full = desc.compute_layout(None);
        assert_eq!(full.level, ShortcutHintDegradeLevel::Full);
        assert_eq!(full.caps.len(), 4);

        let out = emit_shortcut_hint(1, &desc, ControlState::default(), None);
        assert!(
            !out.primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect),
            "Plain ShortcutHint must emit zero RoundedRect keycap boxes"
        );
        let a11y_label = out.a11y.as_ref().expect("a11y").label.as_str();
        assert!(a11y_label.contains("Control") && a11y_label.contains("Shift"));

        let degraded = desc
            .clone()
            .with_available_width(Some(full.bounds.width() - 5.0))
            .compute_layout(None);
        assert!(matches!(
            degraded.level,
            ShortcutHintDegradeLevel::CompactSymbols | ShortcutHintDegradeLevel::PrimaryOnly
        ));

        let hidden = desc
            .clone()
            .with_available_width(Some(8.0))
            .compute_layout(None);
        assert_eq!(hidden.level, ShortcutHintDegradeLevel::Hidden);
    }

    #[test]
    fn shaper_path_expands_wide_caps_and_centers_or_and_phase_badge() {
        use unbound_gpu::data::PrimType;
        use unbound_input::{KeyCapTokenIr, ShortcutBranchIr, ShortcutStepIr, TriggerPhase};

        let mut mock_shaper = |text: &str, origin: Vec2, font_size: f32| -> Vec<GlyphQuad> {
            let line_h = (font_size * 1.4).round();
            let glyph_h = font_size * 0.76;
            let top_y = origin.y + line_h * 0.8 - glyph_h;
            let mut cursor_x = origin.x;
            let mut quads = Vec::new();
            for ch in text.chars() {
                let adv = if crate::kbd::is_east_asian_wide(ch) {
                    font_size * 1.25
                } else if ch.is_ascii() {
                    font_size * 0.52
                } else {
                    font_size * 0.8
                };
                quads.push(GlyphQuad {
                    rect: Rect::new(cursor_x, top_y, adv, glyph_h),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    layer: 0,
                    color: false,
                    msdf: false,
                    phase: 0,
                });
                cursor_x += adv;
            }
            quads
        };

        // 构造包含 CJK 宽键帽、备选分支 `or` 与 `Hold` 阶段徽章的组合规格。
        let spec = ShortcutDisplaySpec {
            branches: vec![
                ShortcutBranchIr {
                    steps: vec![ShortcutStepIr {
                        tokens: vec![
                            KeyCapTokenIr::Keyboard("Ctrl".to_owned()),
                            KeyCapTokenIr::Keyboard("任意字符".to_owned()), // lang-ok: CJK wide keycap layout fixture
                        ],
                    }],
                },
                ShortcutBranchIr {
                    steps: vec![ShortcutStepIr {
                        tokens: vec![KeyCapTokenIr::Keyboard("F2".to_owned())],
                    }],
                },
            ],
            phase: Some(TriggerPhase::Hold),
        };
        let desc =
            ShortcutHintDesc::from_spec(Rect::new(10.0, 20.0, 400.0, KbdSize::Xs.height()), spec)
                .with_dialect(KeyDisplayDialect::Windows)
                .with_size(KbdSize::Xs)
                .with_variant(KbdVariant::Subtle);

        let out =
            emit_shortcut_hint_with_shaper(42, &desc, ControlState::default(), &mut mock_shaper);

        // 收集键帽主体矩形（每个键帽 2 个 RoundedRect 取第 2 个，最后 1 个单 RoundedRect 是 PhaseBadge）。
        let rounded: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::RoundedRect)
            .collect();
        // 3 个键帽 * 2 + 1 个 PhaseBadge = 7 个 RoundedRect。
        assert_eq!(rounded.len(), 7);
        let cap_rects = [
            Rect::new(
                rounded[1].local_pos[0],
                rounded[1].local_pos[1],
                rounded[1].size[0],
                rounded[1].size[1],
            ),
            Rect::new(
                rounded[3].local_pos[0],
                rounded[3].local_pos[1],
                rounded[3].size[0],
                rounded[3].size[1],
            ),
            Rect::new(
                rounded[5].local_pos[0],
                rounded[5].local_pos[1],
                rounded[5].size[0],
                rounded[5].size[1],
            ),
        ];
        let badge_rect = Rect::new(
            rounded[6].local_pos[0],
            rounded[6].local_pos[1],
            rounded[6].size[0],
            rounded[6].size[1],
        );

        // 相邻键帽及 PhaseBadge 均不可重叠。
        assert!(cap_rects[0].max().x < cap_rects[1].origin.x);
        assert!(cap_rects[1].max().x < cap_rects[2].origin.x);
        assert!(cap_rects[2].max().x < badge_rect.origin.x);

        // 宽键帽必须按实测 4 * 10.5 * 1.25 = 52.5 + 8 = 60.5 扩宽。
        let expected_cjk_cap_w =
            4.0 * KbdSize::Xs.font_size() * 1.25 + KbdSize::Xs.padding_x() * 2.0;
        assert!(
            cap_rects[1].width() >= expected_cjk_cap_w - 0.1,
            "CJK cap width {} must expand to measured >= {expected_cjk_cap_w}",
            cap_rects[1].width()
        );

        // 所有字形在垂直方向上均应与对应容器中心对齐（零下沉）。
        let row_cy = 20.0 + KbdSize::Xs.height() * 0.5;
        let glyph_prims: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .collect();
        assert!(!glyph_prims.is_empty());
        for g in &glyph_prims {
            let g_cy = g.local_pos[1] + g.size[1] * 0.5;
            assert!(
                (g_cy - row_cy).abs() <= 0.6,
                "glyph at x={} vertical center {g_cy} drifted from row center {row_cy}",
                g.local_pos[0]
            );
        }

        // PhaseBadge 内部字形必须水平与垂直居中且不越出 badge_rect。
        let badge_glyphs: Vec<_> = glyph_prims
            .iter()
            .filter(|g| g.local_pos[0] >= badge_rect.origin.x - 1.0)
            .collect();
        assert!(!badge_glyphs.is_empty(), "PhaseBadge must emit glyphs");
        let b_min_x = badge_glyphs
            .iter()
            .map(|g| g.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        let b_max_x = badge_glyphs
            .iter()
            .map(|g| g.local_pos[0] + g.size[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let b_cx = (b_min_x + b_max_x) * 0.5;
        let rect_cx = badge_rect.origin.x + badge_rect.width() * 0.5;
        assert!(
            b_min_x >= badge_rect.origin.x - 0.5 && b_max_x <= badge_rect.max().x + 0.5,
            "PhaseBadge glyphs [{b_min_x}, {b_max_x}] overflowed badge_rect [{}, {}]",
            badge_rect.origin.x,
            badge_rect.max().x
        );
        assert!(
            (b_cx - rect_cx).abs() <= 0.5,
            "PhaseBadge glyph_cx={b_cx} != rect_cx={rect_cx}"
        );
    }
}
