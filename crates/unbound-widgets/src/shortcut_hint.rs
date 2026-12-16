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
    emit_kbd_with_shaper, emit_kbd_with_text_ctx, KbdContent, KbdDesc, KbdSize,
    KbdVariant, CONTROL_RADIUS,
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
    /// 键帽视觉变体（默认 [`KbdVariant::Subtle`]）。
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
            variant: KbdVariant::Subtle,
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
        ShortcutDisplaySpec::from_effective_binding(binding)
            .map(|spec| Self::from_spec(rect, spec))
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
            return self.layout_for(
                ShortcutHintDegradeLevel::Full,
                self.dialect,
                &self.spec,
                text_ctx,
            );
        };

        // 第 1 级：完整方言展示。
        let full = self.layout_for(
            ShortcutHintDegradeLevel::Full,
            self.dialect,
            &self.spec,
            text_ctx.as_deref_mut(),
        );
        if full.bounds.width() <= limit {
            return full;
        }

        // 第 2 级：紧凑符号方言。
        let compact = self.layout_for(
            ShortcutHintDegradeLevel::CompactSymbols,
            KeyDisplayDialect::CompactSymbols,
            &self.spec,
            text_ctx.as_deref_mut(),
        );
        if compact.bounds.width() <= limit {
            return compact;
        }

        // 第 3 级：仅保留主绑定分支（裁掉备选分支）。
        let primary_spec = self.spec.primary_only();
        let primary = self.layout_for(
            ShortcutHintDegradeLevel::PrimaryOnly,
            KeyDisplayDialect::CompactSymbols,
            &primary_spec,
            text_ctx,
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

    fn layout_for(
        &self,
        level: ShortcutHintDegradeLevel,
        dialect: KeyDisplayDialect,
        spec: &ShortcutDisplaySpec,
        mut text_ctx: Option<&mut TextCtx<'_>>,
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

        let or_w = if let Some(ctx) = text_ctx.as_deref_mut() {
            ctx.measure_line("or", self.size.font_size(), 400).x
        } else {
            2.0 * self.size.char_width()
        };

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
                            connectors.push(ConnectorItem::Plus(Rect::new(
                                x, origin_y, plus_w, h,
                            )));
                            x += plus_w + combo_gap;
                        }
                    }

                    let content = KbdContent::from_token(token, dialect);
                    let cap_w = content.measure_width_for_variant(
                        self.size,
                        self.variant,
                        text_ctx.as_deref_mut(),
                    );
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
            let text_w = if let Some(ctx) = text_ctx {
                ctx.measure_line(badge, badge_font, badge_weight).x
            } else {
                badge.chars().count() as f32 * (self.size.char_width() * 0.85)
            };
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
        state.disabled,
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
    let layout = desc.compute_layout(None);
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
        state.disabled,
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
    disabled: bool,
    mut text_ctx: Option<&mut TextCtx<'_>>,
    mut shaper: Option<&mut F>,
    primitives: &mut Vec<unbound_gpu::data::GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let weak_color = if disabled {
        Token::TEXT_DISABLED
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
                    ctx.shape_line("or", *r, size.font_size(), 400, AlignX::Center, AlignY::Middle)
                } else if let Some(shape) = shaper.as_deref_mut() {
                    let y = r.origin.y + ((r.height() - size.font_size()) * 0.5).max(0.0);
                    shape("or", Vec2::new(r.origin.x, y), size.font_size())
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
                let badge_pad = if is_plain {
                    PLAIN_PHASE_BADGE_PAD_X
                } else {
                    PHASE_BADGE_PAD_X
                };
                let quads = if let Some(ctx) = text_ctx.as_deref_mut() {
                    ctx.shape_line(
                        label,
                        *rect,
                        badge_font,
                        badge_weight,
                        AlignX::Center,
                        AlignY::Middle,
                    )
                } else if let Some(shape) = shaper.as_deref_mut() {
                    let y = rect.origin.y + ((rect.height() - badge_font) * 0.5).max(0.0);
                    shape(label, Vec2::new(rect.origin.x + badge_pad, y), badge_font)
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
            .with_size(KbdSize::Xs)
            .with_variant(KbdVariant::Plain);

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
}
