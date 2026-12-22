//! 复选框（Checkbox）：带有勾选标记的方框控件。

use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, instance, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 默认方框尺寸。对齐 WinUI `CheckBoxSize = 20`。
pub const CHECKBOX_BOX: f32 = 20.0;

/// 方框与标签之间的间距。WinUI 的方框列宽 20 + `CheckBoxPadding` 左边距 8。
pub const CHECKBOX_GAP: f32 = 28.0;

/// 勾选标记尺寸。对齐 WinUI `CheckBoxGlyphSize = 12`。
pub const CHECKBOX_GLYPH: f32 = 12.0;

/// 复选框标准高度。对齐 WinUI `CheckBoxHeight = 32`。
pub const CHECKBOX_HEIGHT: f32 = 32.0;

/// 复选框最小宽度。对齐 WinUI `CheckBoxMinWidth = 120`。
pub const CHECKBOX_MIN_WIDTH: f32 = 120.0;

/// 复选框的三种状态。
///
/// `Indeterminate` 表示“部分子节点已选中”：三态列表使用该状态，绝不能与“已选中”混淆。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    /// 方框为空（未选中）。
    #[default]
    Unchecked,
    /// 方框内带有勾选标记（已选中）。
    Checked,
    /// 方框内带有短横线（半选/不确定）。
    Indeterminate,
}

impl CheckState {
    /// 判断复选框是否处于完全选中状态。
    #[must_use]
    pub const fn is_checked(self) -> bool {
        matches!(self, Self::Checked)
    }

    /// 判断复选框是否处于混合（半选）状态。
    #[must_use]
    pub const fn is_indeterminate(self) -> bool {
        matches!(self, Self::Indeterminate)
    }

    /// 该状态映射到的 AccessKit `Toggled` 值。
    ///
    /// `Indeterminate` 必须作为 `Mixed` 传递给辅助技术，而非第二个“关闭”：
    /// 屏幕阅读器需要播报三态值。
    #[must_use]
    pub const fn toggled(self) -> Toggled {
        match self {
            Self::Unchecked => Toggled::False,
            Self::Checked => Toggled::True,
            Self::Indeterminate => Toggled::Mixed,
        }
    }
}

/// 复选框绘制使用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckboxTokens {
    /// 未选中时的方框填充色。
    pub box_empty: Token,
    /// 悬停时的方框填充色。
    pub box_hover: Token,
    /// 选中时的方框填充色。
    pub box_checked: Token,
    /// 禁用时的方框填充色。
    pub box_disabled: Token,
    /// 未选中方框的边框色。
    pub border: Token,
    /// 禁用状态方框的边框色。
    pub border_disabled: Token,
    /// 勾选标记颜色。
    pub mark: Token,
    /// 禁用状态下的勾选标记颜色。
    pub mark_disabled: Token,
    /// 标签文字颜色。
    pub label: Token,
    /// 禁用状态下的标签文字颜色。
    pub label_disabled: Token,
    /// 键盘焦点环颜色。
    pub focus_ring: Token,
}

impl CheckboxTokens {
    /// 标准配色方案。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            box_empty: Token::CONTROL_ALT_FILL_SECONDARY,
            box_hover: Token::CONTROL_HOVER,
            box_checked: Token::PRIMARY,
            box_disabled: Token::CONTROL_ALT_FILL_DISABLED,
            border: Token::CONTROL_TRACK_STROKE,
            border_disabled: Token::CONTROL_STRONG_STROKE_DISABLED,
            mark: Token::ON_PRIMARY,
            mark_disabled: Token::CONTROL_DISABLED_THUMB,
            label: Token::TEXT_PRIMARY,
            label_disabled: Token::TEXT_DISABLED,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

/// 复选框的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CheckboxDesc {
    /// 复选框所占的行矩形。
    pub rect: Rect,
    /// 无障碍标签。
    pub label: String,
    /// 方框状态。
    pub state: CheckState,
    /// 方框尺寸。
    pub box_size: f32,
    /// 方框与标签之间的距离。
    pub gap: f32,
    /// 绘制顺序键。
    pub z: u16,
    /// 是否处于禁用状态（置灰且不响应点击与聚焦）。
    pub disabled: bool,
    /// 控件级稀疏样式覆写补丁（最高优先级）。
    pub style_patch: crate::style_patch::StylePatch,
}

impl CheckboxDesc {
    /// 使用默认度量的复选框。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            state: CheckState::Unchecked,
            box_size: CHECKBOX_BOX,
            gap: CHECKBOX_GAP,
            z: 700,
            disabled: false,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    /// 设置控件级稀疏样式覆写补丁。
    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    /// 设置二态选中状态。
    ///
    /// 保留为布尔快捷方法以兼容既有调用方；三态调用方请使用 [`Self::with_state`]。
    #[must_use]
    pub fn with_checked(mut self, checked: bool) -> Self {
        self.state = if checked {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        };
        self
    }

    /// 显式设置三态位置。
    #[must_use]
    pub fn with_state(mut self, state: CheckState) -> Self {
        self.state = state;
        self
    }

    /// 设置复选框禁用状态（置灰并忽略交互命中）。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 方框矩形：在行内左对齐且垂直居中。
    #[must_use]
    pub fn box_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + (self.rect.size.y - self.box_size) * 0.5,
            self.box_size,
            self.box_size,
        )
    }

    /// 标签矩形。
    #[must_use]
    pub fn label_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + self.gap,
            self.rect.origin.y,
            (self.rect.size.x - self.gap).max(0.0),
            self.rect.size.y,
        )
    }
}

/// 发射复选框：包含方框、勾选标记、标签与焦点环。
///
/// 保留 `mark` 参数以维持源码兼容性；标记现由 [`CheckboxDesc::state`]
/// 直接绘制为矢量图元，因此会忽略该字形串。
#[must_use]
pub fn emit_checkbox(
    node: u64,
    desc: &CheckboxDesc,
    state: ControlState,
    mark: &[GlyphQuad],
    label: &[GlyphQuad],
    tokens: CheckboxTokens,
) -> WidgetOutput {
    emit_checkbox_with_defaults(node, desc, state, mark, label, tokens, None)
}

/// 发射复选框并应用 4 级确定性样式优先级（局部 `StylePatch` > 应用级默认表 > Fluent 常量）。
#[must_use]
pub fn emit_checkbox_with_defaults(
    node: u64,
    desc: &CheckboxDesc,
    state: ControlState,
    _mark: &[GlyphQuad],
    label: &[GlyphQuad],
    tokens: CheckboxTokens,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Checkbox,
    );
    let tokens = CheckboxTokens {
        box_empty: patch.bg.unwrap_or(tokens.box_empty),
        box_hover: patch.bg_hover.unwrap_or(tokens.box_hover),
        box_checked: patch
            .bg_checked
            .or(patch.accent)
            .unwrap_or(tokens.box_checked),
        box_disabled: patch.bg_disabled.unwrap_or(tokens.box_disabled),
        border: patch.border.unwrap_or(tokens.border),
        border_disabled: patch.border_disabled.unwrap_or(tokens.border_disabled),
        mark: patch.thumb.unwrap_or(tokens.mark),
        mark_disabled: patch.thumb_disabled.unwrap_or(tokens.mark_disabled),
        label: patch.fg.unwrap_or(tokens.label),
        label_disabled: patch.fg_disabled.unwrap_or(tokens.label_disabled),
        focus_ring: patch.focus_ring.unwrap_or(tokens.focus_ring),
    };
    let box_radius = patch.radius.unwrap_or(4.0);
    let border_width = patch.border_width.unwrap_or(1.0);
    let box_size = patch.size.unwrap_or(desc.box_size);

    let mut primitives = Vec::with_capacity(4 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let z = desc.z;
    let box_rect = Rect::new(
        desc.rect.origin.x,
        desc.rect.origin.y + (desc.rect.size.y - box_size) * 0.5,
        box_size,
        box_size,
    );
    let disabled = state.disabled || desc.disabled;

    let fill = if disabled {
        tokens.box_disabled
    } else {
        match desc.state {
            CheckState::Checked => tokens.box_checked,
            CheckState::Indeterminate => Token::INDETERMINATE_FILL,
            CheckState::Unchecked => {
                if state.phase == PointerPhase::Hovered {
                    tokens.box_hover
                } else {
                    tokens.box_empty
                }
            }
        }
    };
    let border = if disabled {
        tokens.border_disabled
    } else if desc.state == CheckState::Unchecked {
        tokens.border
    } else {
        Token::NONE
    };
    primitives.push(outlined(
        box_rect,
        box_radius,
        fill,
        border,
        border_width,
        0.0,
        z,
    ));

    // 标记使用几何图元而非字形：即使字体不含 `✓` 也能正确绘制复选框，
    // 且描边粗细会随方框尺寸等比缩放。
    let mark = if disabled {
        tokens.mark_disabled
    } else {
        tokens.mark
    };
    match desc.state {
        CheckState::Checked => check_mark(box_rect, mark, z, &mut primitives, &mut payloads),
        CheckState::Indeterminate => indeterminate_dash(box_rect, mark, z, &mut primitives),
        CheckState::Unchecked => {}
    }

    let label_color = if disabled {
        tokens.label_disabled
    } else {
        tokens.label
    };
    glyphs(label, label_color, z, &mut primitives, &mut payloads);

    // 声明式键盘焦点视觉由统一 Focus Adorner Pass 在顶层绘制双层焦点框。

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(Role::CheckBox, desc.label.clone(), desc.rect)
        .clickable()
        .disabled(disabled)
        .with_toggled(desc.state.toggled());

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    };
    if !disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Toggle),
        );
    }
    out
}

/// 构成勾选标记的两段二次曲线。
fn check_mark(
    box_rect: Rect,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let x = box_rect.origin.x;
    let y = box_rect.origin.y;
    let w = box_rect.size.x;
    let h = box_rect.size.y;
    // 两臂采用等宽 1.5px 抗锯齿描边，避免左粗右细与 45° 斜线断续像素点。
    const CHECK_STROKE_WIDTH: f32 = 1.5;
    let start = [x + w * 0.24, y + h * 0.52];
    let elbow = [x + w * 0.42, y + h * 0.70];
    let tip = [x + w * 0.76, y + h * 0.32];
    curve_stroke(
        [
            start,
            [(start[0] + elbow[0]) * 0.5, (start[1] + elbow[1]) * 0.5],
            elbow,
        ],
        CHECK_STROKE_WIDTH,
        color,
        z,
        primitives,
        payloads,
    );
    curve_stroke(
        [
            elbow,
            [(elbow[0] + tip[0]) * 0.5, (elbow[1] + tip[1]) * 0.5],
            tip,
        ],
        CHECK_STROKE_WIDTH,
        color,
        z,
        primitives,
        payloads,
    );
}

/// 单段二次曲线描边，打包进带描边半宽边距的局部包围盒。
fn curve_stroke(
    points: [[f32; 2]; 3],
    width: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (width * 0.5 + 1.5).ceil();
    let min_x = points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min) - pad;
    let min_y = points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min) - pad;
    let max_x = points
        .iter()
        .map(|p| p[0])
        .fold(f32::NEG_INFINITY, f32::max)
        + pad;
    let max_y = points
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max)
        + pad;
    let local = points.map(|point| [point[0] - min_x, point[1] - min_y]);
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(local[0], local[1], local[2], width));
    let mut primitive = instance(
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        ),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    primitive.extra_payload_idx = payload_idx;
    primitives.push(primitive);
}

/// 圆角短横线，用于表示半选（混合）状态。
fn indeterminate_dash(
    box_rect: Rect,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
) {
    let w = box_rect.size.x;
    let h = box_rect.size.y;
    let dash = Rect::new(
        box_rect.origin.x + w * 0.22,
        box_rect.origin.y + h * 0.5 - h * 0.07,
        w * 0.56,
        (h * 0.14).max(2.0),
    );
    primitives.push(outlined(
        dash,
        dash.size.y * 0.5,
        color,
        Token::NONE,
        0.0,
        0.0,
        z,
    ));
}

impl CheckboxDesc {
    /// 混合状态的无障碍语义值。
    #[must_use]
    pub const fn toggled(&self) -> Toggled {
        self.state.toggled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> CheckboxDesc {
        CheckboxDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Enable telemetry")
    }

    #[test]
    fn the_box_is_left_aligned_and_centred() {
        let desc = desc();
        let rect = desc.box_rect();
        assert_eq!(rect.origin.x, 0.0);
        assert_eq!(rect.origin.y, 6.0);
        assert_eq!(rect.size.x, 20.0);
    }

    #[test]
    fn an_unchecked_box_keeps_its_border() {
        let tokens = CheckboxTokens::standard();
        let output = emit_checkbox(1, &desc(), ControlState::default(), &[], &[], tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.box_empty.raw() as u32
        );
        assert_eq!(
            output.primitives[0].border_token_or_tex,
            tokens.border.raw() as u32
        );
    }

    #[test]
    fn a_checked_box_fills_and_drops_the_border() {
        let tokens = CheckboxTokens::standard();
        let output = emit_checkbox(
            1,
            &desc().with_checked(true),
            ControlState::default(),
            &[],
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.box_checked.raw() as u32
        );
        assert_eq!(output.primitives[0].border_token_or_tex, 0);
    }

    #[test]
    fn a_hovered_box_changes_its_fill() {
        let tokens = CheckboxTokens::standard();
        let output = emit_checkbox(
            1,
            &desc(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            &[],
            tokens,
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.box_hover.raw() as u32
        );
    }

    #[test]
    fn the_semantic_node_reports_the_checked_state() {
        let tokens = CheckboxTokens::standard();
        let output = emit_checkbox(
            1,
            &desc().with_checked(true),
            ControlState::default(),
            &[],
            &[],
            tokens,
        );
        let a11y = output.a11y.expect("a checkbox is always reachable");
        assert_eq!(a11y.role, Role::CheckBox);
        assert_eq!(a11y.toggled, Some(Toggled::True));
        assert!(!a11y.selected);
    }

    #[test]
    fn a_disabled_checkbox_leaves_the_hit_set() {
        let tokens = CheckboxTokens::standard();
        let output = emit_checkbox(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            &[],
            tokens,
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn checked_mark_arms_are_symmetric_and_antialiased() {
        let tokens = CheckboxTokens::standard();
        let output = emit_checkbox(
            1,
            &desc().with_checked(true),
            ControlState::default(),
            &[],
            &[],
            tokens,
        );
        let curves: Vec<&GpuPrimitiveInstance> = output
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Curve)
            .collect();
        assert_eq!(curves.len(), 2);
        let no_aa_bit = u32::from(unbound_gpu::data::PrimFlags::NO_AA.bits()) << 16;
        for curve in &curves {
            assert_eq!(curve.prim_type_and_flags & no_aa_bit, 0);
        }
        let w0 = output.payloads[curves[0].extra_payload_idx as usize].line_width;
        let w1 = output.payloads[curves[1].extra_payload_idx as usize].line_width;
        assert!((w0 - w1).abs() < 1e-4, "left={w0}, right={w1}");
        assert!((w0 - 1.5).abs() < 1e-4, "expected 1.5, got {w0}");
    }

    #[test]
    fn desc_with_disabled_disables_checkbox_and_uses_disabled_tokens() {
        let tokens = CheckboxTokens::standard();
        let output = emit_checkbox(
            1,
            &desc().with_checked(true).with_disabled(true),
            ControlState::default(),
            &[],
            &[],
            tokens,
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.box_disabled.raw() as u32
        );
    }

    #[test]
    fn checkbox_exposes_tristate_toggled_without_legacy_value() {
        let rect = Rect::new(0.0, 0.0, 140.0, 24.0);
        let mixed = emit_checkbox(
            1,
            &CheckboxDesc::new(rect, "Select all").with_state(CheckState::Indeterminate),
            ControlState::default(),
            &[],
            &[],
            CheckboxTokens::standard(),
        );
        let a11y = mixed.a11y.expect("checkbox a11y");
        assert_eq!(a11y.role, Role::CheckBox);
        assert_eq!(a11y.toggled, Some(Toggled::Mixed));
        assert!(a11y.value.is_empty());
        assert!(!a11y.selected);
    }
}
