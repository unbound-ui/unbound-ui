
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_input::{
    parse_shortcut_str, CursorKind, HitRegion, KeyDisplayDialect, Shape, ShortcutDisplaySpec,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::kbd::{KbdSize, KbdVariant};
use crate::menu::arbitrate_row_shortcut_aligned;
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, instance, surface};
use crate::shortcut_hint::emit_shortcut_hint_with_shaper;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const ITEM_RADIUS: f32 = 4.0;
const DIVIDER_RADIUS: f32 = 0.0;
const TRIGGER_WIDTH: f32 = 32.0;
const DIVIDER_WIDTH: f32 = 1.0;
const LABEL_PADDING_X: f32 = 12.0;
const LABEL_FONT_SIZE: f32 = 14.0;
const ARROW_STROKE_WIDTH: f32 = 1.5;

#[derive(Clone, Debug, PartialEq)]
pub struct SplitMenuFlyoutItemDesc {
    pub rect: Rect,
    pub label: String,
    pub shortcut: Option<ShortcutDisplaySpec>,
    pub shortcut_column_width: Option<f32>,
    pub z: f32,
}

impl SplitMenuFlyoutItemDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            shortcut: None,
            shortcut_column_width: None,
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        self.shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self
    }

    #[must_use]
    pub fn with_shortcut_str(mut self, raw: &str) -> Self {
        self.shortcut = parse_shortcut_str(raw).ok().filter(|spec| !spec.is_empty());
        self
    }

    #[must_use]
    pub const fn with_shortcut_column_width(mut self, width: Option<f32>) -> Self {
        self.shortcut_column_width = width;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    fn trigger_width(&self) -> f32 {
        TRIGGER_WIDTH.min((self.rect.width() * 0.35).max(0.0))
    }

    #[must_use]
    pub fn main_rect(&self) -> Rect {
        let trigger_w = self.trigger_width();
        let main_w = (self.rect.width() - trigger_w - DIVIDER_WIDTH).max(0.0);
        Rect::new(self.rect.origin.x, self.rect.origin.y, main_w, self.rect.height())
    }

    #[must_use]
    pub fn divider_rect(&self) -> Rect {
        let main = self.main_rect();
        let inset_y = (self.rect.height() * 0.2).min(6.0);
        Rect::new(
            main.origin.x + main.width(),
            self.rect.origin.y + inset_y,
            DIVIDER_WIDTH,
            (self.rect.height() - inset_y * 2.0).max(0.0),
        )
    }

    #[must_use]
    pub fn trigger_rect(&self) -> Rect {
        let trigger_w = self.trigger_width();
        Rect::new(
            self.rect.origin.x + (self.rect.width() - trigger_w).max(0.0),
            self.rect.origin.y,
            trigger_w,
            self.rect.height(),
        )
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Export")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_split_menu_flyout_item(
    node: u64,
    desc: &SplitMenuFlyoutItemDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_split_menu_flyout_item_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_split_menu_flyout_item_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SplitMenuFlyoutItemDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let main_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::HOVER
    } else {
        Token::NONE
    };
    let trigger_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::NONE
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let arrow_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::SUBMENU_ARROW
    };

    let main_rect = desc.main_rect();
    let divider_rect = desc.divider_rect();
    let trigger_rect = desc.trigger_rect();

    let mut primitives = Vec::with_capacity(6);
    let mut payloads = Vec::with_capacity(2);

    primitives.push(instance(
        main_rect,
        [ITEM_RADIUS, 0.0, 0.0, ITEM_RADIUS],
        main_bg,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        base_z,
    ));

    primitives.push(instance(
        trigger_rect,
        [0.0, ITEM_RADIUS, ITEM_RADIUS, 0.0],
        trigger_bg,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        base_z,
    ));

    primitives.push(surface(
        divider_rect,
        DIVIDER_RADIUS,
        divider_color,
        base_z.saturating_add(1),
    ));

    let content_z = base_z.saturating_add(2);
    let content_left = main_rect.origin.x + LABEL_PADDING_X;
    let content_right = (main_rect.max().x - LABEL_PADDING_X).max(content_left);
    let est_label_w = desc.label.chars().count() as f32 * 7.6;
    let arb = arbitrate_row_shortcut_aligned(
        content_left,
        content_right,
        main_rect.origin.y,
        main_rect.height(),
        est_label_w,
        desc.shortcut.as_ref(),
        KeyDisplayDialect::host_default(),
        KbdSize::Xs,
        KbdVariant::Plain,
        content_z,
        desc.shortcut_column_width,
        None,
    );

    let label_origin = Vec2::new(
        content_left,
        main_rect.origin.y + (main_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let label_limit_x = content_left + arb.label_max_width;
    let mut quads = shape(&desc.label, label_origin, LABEL_FONT_SIZE);
    let overflows = quads
        .last()
        .is_some_and(|q| q.rect.max().x > label_limit_x + 0.5);
    if overflows {
        let mut chars: Vec<char> = desc.label.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let candidate: String = chars.iter().collect::<String>() + "…";
            let cand_quads = shape(&candidate, label_origin, LABEL_FONT_SIZE);
            if cand_quads
                .last()
                .is_none_or(|q| q.rect.max().x <= label_limit_x + 0.5)
            {
                quads = cand_quads;
                break;
            }
        }
        quads.retain(|q| q.rect.max().x <= label_limit_x + 0.5);
    }
    emit_glyphs(&quads, text_color, content_z, &mut primitives, &mut payloads);

    if let Some(hint_desc) = arb.shortcut_hint {
        let hint_out = emit_shortcut_hint_with_shaper(node, &hint_desc, state, &mut shape);
        let payload_base = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
        for mut prim in hint_out.primitives {
            if payload_base != 0 && WidgetOutput::primitive_uses_payload(&prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            primitives.push(prim);
        }
        payloads.extend(hint_out.payloads);
    }

    let acx = trigger_rect.origin.x + trigger_rect.width() * 0.5;
    let acy = trigger_rect.origin.y + trigger_rect.height() * 0.5;
    let arrow_dx = 3.0;
    let arrow_dy = 4.0;
    curve_stroke(
        [acx - arrow_dx * 0.5, acy - arrow_dy],
        [acx + arrow_dx, acy],
        ARROW_STROKE_WIDTH,
        arrow_color,
        content_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [acx + arrow_dx, acy],
        [acx - arrow_dx * 0.5, acy + arrow_dy],
        ARROW_STROKE_WIDTH,
        arrow_color,
        content_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, ITEM_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [ITEM_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::MenuItem, desc.label.clone(), desc.rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::split_menu_flyout_item::{emit_split_menu_flyout_item, SplitMenuFlyoutItemDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn partitions_main_divider_and_trigger_regions() {
        let desc = SplitMenuFlyoutItemDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 36.0));
        assert_eq!(desc.label, "Export");
        let main = desc.main_rect();
        let divider = desc.divider_rect();
        let trigger = desc.trigger_rect();
        assert_eq!(divider.origin.x, main.origin.x + main.width());
        assert_eq!(trigger.origin.x, divider.origin.x + divider.width());
        assert_eq!(main.width() + divider.width() + trigger.width(), 200.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = SplitMenuFlyoutItemDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 36.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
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
                        counts.push(emit_split_menu_flyout_item(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn optional_shortcut_slot_preserves_24_state_constant_count() {
        let desc = SplitMenuFlyoutItemDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 36.0))
            .with_shortcut_str("Ctrl+E");
        assert!(desc.shortcut.is_some());

        let base_count = emit_split_menu_flyout_item(
            1,
            &SplitMenuFlyoutItemDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 36.0)),
            ControlState::default(),
        )
        .primitives
        .len();
        let with_sc_out = emit_split_menu_flyout_item(1, &desc, ControlState::default());
        let with_sc_idle = with_sc_out.primitives.len();
        assert!(with_sc_idle > base_count);
        let base_rr = emit_split_menu_flyout_item(
            1,
            &SplitMenuFlyoutItemDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 36.0)),
            ControlState::default(),
        )
        .primitives
        .iter()
        .filter(|p| p.prim_type() == unbound_gpu::data::PrimType::RoundedRect)
        .count();
        let with_sc_rr = with_sc_out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == unbound_gpu::data::PrimType::RoundedRect)
            .count();
        assert_eq!(with_sc_rr, base_rr);

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let count = emit_split_menu_flyout_item(
                            1,
                            &desc,
                            ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            },
                        )
                        .primitives
                        .len();
                        assert_eq!(count, with_sc_idle);
                    }
                }
            }
        }
    }

    #[test]
    fn shared_shortcut_column_width_left_aligns_split_menu_rows() {
        use unbound_gpu::data::PrimType;
        use unbound_input::KeyDisplayDialect;
        use unbound_math::Vec2;
        use unbound_text::GlyphQuad;

        use crate::kbd::{KbdSize, KbdVariant};
        use crate::menu::measure_shortcut_column_width;
        use crate::split_menu_flyout_item::emit_split_menu_flyout_item_with_shaper;

        let short_desc =
            SplitMenuFlyoutItemDesc::new(Rect::new(0.0, 0.0, 280.0, 36.0), "Settings")
                .with_shortcut_str("Ctrl+,");
        let long_desc =
            SplitMenuFlyoutItemDesc::new(Rect::new(0.0, 36.0, 280.0, 36.0), "Command Palette")
                .with_shortcut_str("Ctrl+Shift+P");

        let col_w = measure_shortcut_column_width(
            [&short_desc, &long_desc]
                .into_iter()
                .filter_map(|d| d.shortcut.as_ref()),
            KeyDisplayDialect::host_default(),
            KbdSize::Xs,
            KbdVariant::Plain,
            None,
        );
        let short_desc = short_desc.with_shortcut_column_width(Some(col_w));
        let long_desc = long_desc.with_shortcut_column_width(Some(col_w));

        let mut mock_shaper = |text: &str, origin: Vec2, font_size: f32| -> Vec<GlyphQuad> {
            let mut x = origin.x;
            text.chars()
                .map(|_| {
                    let adv = font_size * 0.55;
                    let q = GlyphQuad {
                        rect: Rect::new(x, origin.y, adv, font_size * 0.75),
                        uv: [0.0, 0.0, 1.0, 1.0],
                        layer: 0,
                        color: false,
                        msdf: false,
                        phase: 0,
                    };
                    x += adv;
                    q
                })
                .collect()
        };

        let out_short = emit_split_menu_flyout_item_with_shaper(
            10,
            &short_desc,
            ControlState::default(),
            &mut mock_shaper,
        );
        let out_long = emit_split_menu_flyout_item_with_shaper(
            11,
            &long_desc,
            ControlState::default(),
            &mut mock_shaper,
        );

        let sec_token = u32::from(unbound_theme::Token::TEXT_SECONDARY.raw());
        let short_min_x = out_short
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph && p.fill_token_or_uv == sec_token)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);
        let long_min_x = out_long
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph && p.fill_token_or_uv == sec_token)
            .map(|p| p.local_pos[0])
            .fold(f32::INFINITY, f32::min);

        assert!(short_min_x.is_finite() && long_min_x.is_finite());
        assert!(
            (short_min_x - long_min_x).abs() <= 0.5,
            "aligned SplitMenuFlyoutItem rows must share shortcut start X: {short_min_x} vs {long_min_x}"
        );
    }
}
