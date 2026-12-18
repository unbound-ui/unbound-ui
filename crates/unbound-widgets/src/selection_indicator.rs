//! Fluent 2 左侧选中指示条（Selection Indicator Pill）共享原语。
//!
//! 本模块是全仓纵向选择列表、下拉弹层、搜索建议、命令面板与数据列表左侧主题色胶囊指示条的
//! 唯一真相源，统一维护以下视觉与交互不变量（遵循 ADR-0127 与 ADR-0142）：
//!
//! 1. **标准几何**：宽 `3.0px`、标准高 `16.0px`、全胶囊圆角 `1.5px`（宽度一半）、默认距行左缘
//!    `2.0px`（提供可配置偏移重载供 `NavigationView` 深度缩进复用）；矮行按
//!    `min(target, (row_h - 8.0).max(6.0).min(row_h))` 安全钳制不越界。
//! 2. **按压微缩**：选中且按下、未禁用且未开启减弱动效时，高度垂直居中收缩至 `10.0px`；
//!    开启减弱动效时退化为恒定标准高度 `16.0px`。
//! 3. **配色与透明度分层**：填充恒定绑定 [`Token::PRIMARY`]，正常可见 `1.0`、禁用且已选中
//!    `0.30`、不可见 `0.0`。
//! 4. **恒定单图元槽位（Stable Shape）**：[`selection_indicator_primitive`] 与
//!    [`push_selection_indicator`] 始终发射恒定 1 个 [`GpuPrimitiveInstance`]，仅以不透明度
//!    控制显隐，确保全仓 24 态图元数严格恒定。

use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::instance;
use crate::{ControlState, PointerPhase};

/// 左侧选中指示条宽度（对齐 WinUI `NavigationViewSelectionIndicatorWidth` = `3.0px`）。
pub const SELECTION_INDICATOR_WIDTH: f32 = 3.0;

/// 左侧选中指示条标准高度（对齐 WinUI `NavigationViewSelectionIndicatorHeight` = `16.0px`）。
pub const SELECTION_INDICATOR_HEIGHT: f32 = 16.0;

/// 左侧选中指示条按压微缩高度（选中且按下且未减弱动效时收缩至 `10.0px`）。
pub const SELECTION_INDICATOR_PRESSED_HEIGHT: f32 = 10.0;

/// 左侧选中指示条矮行安全最小高度（`6.0px`）。
pub const SELECTION_INDICATOR_MIN_HEIGHT: f32 = 6.0;

/// 左侧选中指示条矮行上下留白总和（`8.0px`，即上下各留 `4.0px` 安全净空）。
pub const SELECTION_INDICATOR_VERTICAL_MARGIN: f32 = 8.0;

/// 左侧选中指示条全胶囊圆角（宽度一半 = `1.5px`）。
pub const SELECTION_INDICATOR_RADIUS: f32 = SELECTION_INDICATOR_WIDTH * 0.5;

/// 左侧选中指示条默认左内边距（距行左缘 `2.0px`）。
pub const SELECTION_INDICATOR_INSET_X: f32 = 2.0;

/// 开启左侧选中指示条时的最小文本左内边距（`11.0px`，确保与 `x + 2..5` 竖条保留 `6px` 净空且不抖动）。
pub const SELECTION_INDICATOR_MIN_TEXT_INSET: f32 = 11.0;

/// 选中指示条正常可见不透明度（`1.0`）。
pub const SELECTION_INDICATOR_OPACITY_VISIBLE: f32 = 1.0;

/// 选中指示条禁用但已选中不透明度（`0.30`，对齐 WinUI 禁用态强调条）。
pub const SELECTION_INDICATOR_OPACITY_DISABLED: f32 = 0.30;

/// 选中指示条隐藏态不透明度（`0.0`，用于恒定单图元槽位保活）。
pub const SELECTION_INDICATOR_OPACITY_HIDDEN: f32 = 0.0;

/// 左侧选中指示条的纯渲染输入状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionIndicatorState {
    /// 指示条是否可见（仅在满足显现语义的选中/活动项为 `true`；纯鼠标悬停不得置为 `true`）。
    pub visible: bool,
    /// 当前行是否处于指针按下态（用于触发 `16.0px -> 10.0px` 按压微缩反馈）。
    pub pressed: bool,
    /// 当前行是否处于禁用态（禁用且可见时压低至 `0.30` 不透明度并抑制按压微缩）。
    pub disabled: bool,
    /// 是否启用减弱动效（为 `true` 时按压不收缩，退化为恒定标准高度）。
    ///
    /// 当前无态控件发射器经由 [`ControlState`] 尚未透传全局 `MotionPolicy::reduced_motion`，
    /// 因此原语层先以显式布尔参数固定契约，调用方在无策略上下文时默认传 `false`。
    pub reduced_motion: bool,
}

impl SelectionIndicatorState {
    /// 构造隐藏态指示条（恒定槽位保活，不透明度 `0.0`）。
    #[must_use]
    pub const fn hidden() -> Self {
        Self {
            visible: false,
            pressed: false,
            disabled: false,
            reduced_motion: false,
        }
    }

    /// 构造无按压微缩的可见指示条。
    #[must_use]
    pub const fn visible(disabled: bool) -> Self {
        Self {
            visible: true,
            pressed: false,
            disabled,
            reduced_motion: false,
        }
    }

    /// 按显式标志构造指示条状态。
    #[must_use]
    pub const fn new(visible: bool, pressed: bool, disabled: bool, reduced_motion: bool) -> Self {
        Self {
            visible,
            pressed,
            disabled,
            reduced_motion,
        }
    }

    /// 从通用 [`ControlState`] 派生指示条状态。
    #[must_use]
    pub const fn from_control(visible: bool, state: ControlState, reduced_motion: bool) -> Self {
        Self {
            visible,
            pressed: matches!(state.phase, PointerPhase::Pressed) && !state.disabled,
            disabled: state.disabled,
            reduced_motion,
        }
    }

    /// 计算当前指示条的目标不透明度（`1.0` / `0.30` / `0.0`）。
    #[must_use]
    pub const fn opacity(self) -> f32 {
        if !self.visible {
            SELECTION_INDICATOR_OPACITY_HIDDEN
        } else if self.disabled {
            SELECTION_INDICATOR_OPACITY_DISABLED
        } else {
            SELECTION_INDICATOR_OPACITY_VISIBLE
        }
    }

    /// 当前是否应呈现按压微缩高度（选中且按下且非禁用且未开启减弱动效）。
    #[must_use]
    pub const fn is_shrunk(self) -> bool {
        self.visible && self.pressed && !self.disabled && !self.reduced_motion
    }
}

/// 计算指定行高与交互态下的选中指示条高度。
///
/// - 正常态目标高度 `16.0px`，按压且未开启减弱动效时收缩至 `10.0px`；
/// - 矮行安全上限为 `(row_height - 8.0).max(6.0).min(row_height)`，确保绝不越出行矩形边界；
/// - 非正或非有限行高返回 `0.0`。
#[must_use]
pub fn selection_indicator_height(row_height: f32, pressed: bool, reduced_motion: bool) -> f32 {
    if !row_height.is_finite() || row_height <= 0.0 {
        return 0.0;
    }
    let target = if pressed && !reduced_motion {
        SELECTION_INDICATOR_PRESSED_HEIGHT
    } else {
        SELECTION_INDICATOR_HEIGHT
    };
    let safe_cap = (row_height - SELECTION_INDICATOR_VERTICAL_MARGIN)
        .max(SELECTION_INDICATOR_MIN_HEIGHT)
        .min(row_height);
    target.min(safe_cap)
}

/// 计算默认左内边距（`2.0px`）下的垂直居中选中指示条矩形。
#[must_use]
pub fn selection_indicator_rect(row_rect: Rect, pressed: bool, reduced_motion: bool) -> Rect {
    selection_indicator_rect_at(
        row_rect,
        SELECTION_INDICATOR_INSET_X,
        pressed,
        reduced_motion,
    )
}

/// 计算自定义左内边距下的垂直居中选中指示条矩形（供 `NavigationView` 深度缩进等场景复用）。
#[must_use]
pub fn selection_indicator_rect_at(
    row_rect: Rect,
    inset_x: f32,
    pressed: bool,
    reduced_motion: bool,
) -> Rect {
    let height = selection_indicator_height(row_rect.size.y, pressed, reduced_motion);
    Rect::new(
        row_rect.origin.x + inset_x,
        row_rect.origin.y + (row_rect.size.y - height) * 0.5,
        SELECTION_INDICATOR_WIDTH,
        height,
    )
}

/// 构造默认左内边距下的恒定单图元选中指示条实例。
#[must_use]
pub fn selection_indicator_primitive(
    row_rect: Rect,
    state: SelectionIndicatorState,
    z: u16,
) -> GpuPrimitiveInstance {
    selection_indicator_primitive_at(row_rect, SELECTION_INDICATOR_INSET_X, state, z)
}

/// 构造自定义左内边距下的恒定单图元选中指示条实例。
#[must_use]
pub fn selection_indicator_primitive_at(
    row_rect: Rect,
    inset_x: f32,
    state: SelectionIndicatorState,
    z: u16,
) -> GpuPrimitiveInstance {
    let rect = selection_indicator_rect_at(row_rect, inset_x, state.is_shrunk(), false);
    let mut prim = instance(
        rect,
        [SELECTION_INDICATOR_RADIUS; 4],
        Token::PRIMARY,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        z,
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, state.opacity());
    prim
}

/// 向图元列表发射恒定 1 个默认左内边距的选中指示条槽位。
pub fn push_selection_indicator(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    row_rect: Rect,
    state: SelectionIndicatorState,
    z: u16,
) {
    primitives.push(selection_indicator_primitive(row_rect, state, z));
}

/// 向图元列表发射恒定 1 个自定义左内边距的选中指示条槽位。
pub fn push_selection_indicator_at(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    row_rect: Rect,
    inset_x: f32,
    state: SelectionIndicatorState,
    z: u16,
) {
    primitives.push(selection_indicator_primitive_at(
        row_rect, inset_x, state, z,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_row_geometry_matches_fluent2_spec() {
        let row = Rect::new(10.0, 20.0, 180.0, 32.0);
        let pill = selection_indicator_rect(row, false, false);
        assert!((pill.origin.x - 12.0).abs() < 1e-4);
        assert!((pill.origin.y - 28.0).abs() < 1e-4);
        assert!((pill.size.x - 3.0).abs() < 1e-4);
        assert!((pill.size.y - 16.0).abs() < 1e-4);
        assert!((SELECTION_INDICATOR_RADIUS - 1.5).abs() < 1e-4);
    }

    #[test]
    fn custom_inset_offsets_horizontal_anchor_only() {
        let row = Rect::new(10.0, 20.0, 180.0, 32.0);
        let pill = selection_indicator_rect_at(row, 16.0, false, false);
        assert!((pill.origin.x - 26.0).abs() < 1e-4);
        assert!((pill.origin.y - 28.0).abs() < 1e-4);
        assert!((pill.size.x - 3.0).abs() < 1e-4);
        assert!((pill.size.y - 16.0).abs() < 1e-4);
    }

    #[test]
    fn short_rows_clamp_safely_without_overflow() {
        // 20px 行高：safe_cap = (20 - 8).max(6) = 12px
        assert!((selection_indicator_height(20.0, false, false) - 12.0).abs() < 1e-4);
        assert!((selection_indicator_height(20.0, true, false) - 10.0).abs() < 1e-4);

        // 16px 行高：safe_cap = 8px，正常与按压均不越界
        assert!((selection_indicator_height(16.0, false, false) - 8.0).abs() < 1e-4);
        assert!((selection_indicator_height(16.0, true, false) - 8.0).abs() < 1e-4);

        // 10px 极矮行：safe_cap = 6px
        assert!((selection_indicator_height(10.0, false, false) - 6.0).abs() < 1e-4);

        // 4px 超极矮行：不超过行高本身
        assert!((selection_indicator_height(4.0, false, false) - 4.0).abs() < 1e-4);

        // 零高与负数安全归零
        assert_eq!(selection_indicator_height(0.0, false, false), 0.0);
        assert_eq!(selection_indicator_height(-8.0, false, false), 0.0);
    }

    #[test]
    fn pressed_shrinks_to_10px_and_reduced_motion_stays_16px() {
        let row = Rect::new(0.0, 0.0, 160.0, 32.0);

        let normal = selection_indicator_rect(row, false, false);
        assert!((normal.size.y - 16.0).abs() < 1e-4);
        assert!((normal.origin.y - 8.0).abs() < 1e-4);

        let pressed = selection_indicator_rect(row, true, false);
        assert!((pressed.size.y - 10.0).abs() < 1e-4);
        assert!((pressed.origin.y - 11.0).abs() < 1e-4);

        let reduced = selection_indicator_rect(row, true, true);
        assert!((reduced.size.y - 16.0).abs() < 1e-4);
        assert!((reduced.origin.y - 8.0).abs() < 1e-4);
    }

    #[test]
    fn opacity_layers_and_disabled_shrink_suppression() {
        let row = Rect::new(0.0, 0.0, 160.0, 32.0);

        let visible = selection_indicator_primitive(
            row,
            SelectionIndicatorState::new(true, false, false, false),
            12,
        );
        assert_eq!(visible.prim_type(), PrimType::RoundedRect);
        assert_eq!(visible.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
        assert!((visible.opacity() - 1.0).abs() < 0.01);
        assert!((visible.size[1] - 16.0).abs() < 1e-4);

        let disabled_pressed = selection_indicator_primitive(
            row,
            SelectionIndicatorState::new(true, true, true, false),
            12,
        );
        assert!((disabled_pressed.opacity() - 0.30).abs() < 0.01);
        assert!(
            (disabled_pressed.size[1] - 16.0).abs() < 1e-4,
            "disabled state must not trigger press shrink"
        );

        let hidden = selection_indicator_primitive(row, SelectionIndicatorState::hidden(), 12);
        assert_eq!(hidden.opacity(), 0.0);
        assert_eq!(hidden.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
    }

    #[test]
    fn push_always_emits_constant_single_slot_across_all_states() {
        let row = Rect::new(0.0, 0.0, 160.0, 32.0);
        for visible in [false, true] {
            for pressed in [false, true] {
                for disabled in [false, true] {
                    for reduced_motion in [false, true] {
                        let mut prims = Vec::new();
                        push_selection_indicator(
                            &mut prims,
                            row,
                            SelectionIndicatorState::new(
                                visible,
                                pressed,
                                disabled,
                                reduced_motion,
                            ),
                            8,
                        );
                        assert_eq!(
                            prims.len(),
                            1,
                            "every state combination must emit exactly 1 primitive slot"
                        );
                    }
                }
            }
        }
    }
}
