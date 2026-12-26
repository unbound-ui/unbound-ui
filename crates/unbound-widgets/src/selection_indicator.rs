use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::instance;
use crate::{ControlState, PointerPhase};

pub const SELECTION_INDICATOR_WIDTH: f32 = 3.0;

pub const SELECTION_INDICATOR_HEIGHT: f32 = 16.0;

pub const SELECTION_INDICATOR_PRESSED_HEIGHT: f32 = 10.0;

pub const SELECTION_INDICATOR_MIN_HEIGHT: f32 = 6.0;

pub const SELECTION_INDICATOR_VERTICAL_MARGIN: f32 = 8.0;

pub const SELECTION_INDICATOR_RADIUS: f32 = SELECTION_INDICATOR_WIDTH * 0.5;

pub const SELECTION_INDICATOR_INSET_X: f32 = 2.0;

pub const SELECTION_INDICATOR_MIN_TEXT_INSET: f32 = 11.0;

pub const SELECTION_INDICATOR_OPACITY_VISIBLE: f32 = 1.0;

pub const SELECTION_INDICATOR_OPACITY_DISABLED: f32 = 0.30;

pub const SELECTION_INDICATOR_OPACITY_HIDDEN: f32 = 0.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionIndicatorState {
    pub visible: bool,
    pub pressed: bool,
    pub disabled: bool,
    pub reduced_motion: bool,
}

impl SelectionIndicatorState {
    #[must_use]
    pub const fn hidden() -> Self {
        Self {
            visible: false,
            pressed: false,
            disabled: false,
            reduced_motion: false,
        }
    }

    #[must_use]
    pub const fn visible(disabled: bool) -> Self {
        Self {
            visible: true,
            pressed: false,
            disabled,
            reduced_motion: false,
        }
    }

    #[must_use]
    pub const fn new(visible: bool, pressed: bool, disabled: bool, reduced_motion: bool) -> Self {
        Self {
            visible,
            pressed,
            disabled,
            reduced_motion,
        }
    }

    #[must_use]
    pub const fn from_control(visible: bool, state: ControlState, reduced_motion: bool) -> Self {
        Self {
            visible,
            pressed: matches!(state.phase, PointerPhase::Pressed) && !state.disabled,
            disabled: state.disabled,
            reduced_motion,
        }
    }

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

    #[must_use]
    pub const fn is_shrunk(self) -> bool {
        self.visible && self.pressed && !self.disabled && !self.reduced_motion
    }
}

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

#[must_use]
pub fn selection_indicator_rect(row_rect: Rect, pressed: bool, reduced_motion: bool) -> Rect {
    selection_indicator_rect_at(
        row_rect,
        SELECTION_INDICATOR_INSET_X,
        pressed,
        reduced_motion,
    )
}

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

#[must_use]
pub fn selection_indicator_primitive(
    row_rect: Rect,
    state: SelectionIndicatorState,
    z: u16,
) -> GpuPrimitiveInstance {
    selection_indicator_primitive_at(row_rect, SELECTION_INDICATOR_INSET_X, state, z)
}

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

pub fn push_selection_indicator(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    row_rect: Rect,
    state: SelectionIndicatorState,
    z: u16,
) {
    primitives.push(selection_indicator_primitive(row_rect, state, z));
}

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
        assert!((selection_indicator_height(20.0, false, false) - 12.0).abs() < 1e-4);
        assert!((selection_indicator_height(20.0, true, false) - 10.0).abs() < 1e-4);

        assert!((selection_indicator_height(16.0, false, false) - 8.0).abs() < 1e-4);
        assert!((selection_indicator_height(16.0, true, false) - 8.0).abs() < 1e-4);

        assert!((selection_indicator_height(10.0, false, false) - 6.0).abs() < 1e-4);

        assert!((selection_indicator_height(4.0, false, false) - 4.0).abs() < 1e-4);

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
