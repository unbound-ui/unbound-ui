
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const CONTROL_RADIUS: f32 = 4.0;
const SHARP_RADIUS: f32 = 0.0;
const TAB_STRIP_HEIGHT: f32 = 28.0;
const INNER_PADDING: f32 = 6.0;
const ITEM_GAP: f32 = 6.0;
const ITEM_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabbedCommandBarTab {
    pub header: String,
    pub commands: Vec<String>,
}

impl TabbedCommandBarTab {
    #[must_use]
    pub fn new(header: impl Into<String>, commands: Vec<String>) -> Self {
        Self {
            header: header.into(),
            commands,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabbedCommandBarDesc {
    pub rect: Rect,
    pub tabs: Vec<TabbedCommandBarTab>,
    pub selected_index: usize,
    pub label: String,
    pub z: f32,
}

impl TabbedCommandBarDesc {
    #[must_use]
    pub fn new(rect: Rect, tabs: Vec<TabbedCommandBarTab>) -> Self {
        Self {
            rect,
            tabs,
            selected_index: 0,
            label: "TabbedCommandBar".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_selected_index(mut self, selected_index: usize) -> Self {
        self.selected_index = selected_index;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn active_tab_index(&self) -> usize {
        if self.tabs.is_empty() {
            0
        } else {
            self.selected_index.min(self.tabs.len() - 1)
        }
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                TabbedCommandBarTab::new("Home", vec!["Copy".to_owned(), "Paste".to_owned()]),
                TabbedCommandBarTab::new("Insert", vec!["Table".to_owned(), "Image".to_owned()]),
            ],
        )
        .with_selected_index(0)
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_tabbed_command_bar(
    node: u64,
    desc: &TabbedCommandBarDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_tabbed_command_bar_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_tabbed_command_bar_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TabbedCommandBarDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let panel_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let cmd_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let cmd_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let text_primary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let text_secondary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let active_idx = desc.active_tab_index();
    let active_commands: &[String] = desc
        .tabs
        .get(active_idx)
        .map_or(&[], |tab| tab.commands.as_slice());

    let mut primitives = Vec::with_capacity(3 + desc.tabs.len() * 2 + active_commands.len());
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CONTROL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let strip_h = TAB_STRIP_HEIGHT.min(desc.rect.height());
    let layer_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 1.0,
            desc.rect.origin.y + strip_h,
            (desc.rect.width() - 2.0).max(0.0),
            1.0,
        ),
        SHARP_RADIUS,
        divider_color,
        layer_z,
    ));

    let tab_w = 68.0_f32;
    let tab_h = (strip_h - 6.0).max(0.0);
    for (idx, tab) in desc.tabs.iter().enumerate() {
        let is_active = idx == active_idx;
        let tx = desc.rect.origin.x + INNER_PADDING + idx as f32 * (tab_w + ITEM_GAP);
        let ty = desc.rect.origin.y + 3.0;
        let tab_bg = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if is_active {
            Token::PRIMARY_SOFT
        } else if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        primitives.push(surface(
            Rect::new(tx, ty, tab_w, tab_h),
            CONTROL_RADIUS,
            tab_bg,
            layer_z,
        ));

        let indicator_fill = if !is_active {
            Token::NONE
        } else if disabled {
            Token::CONTROL_DISABLED_THUMB
        } else {
            Token::PRIMARY
        };
        primitives.push(surface(
            Rect::new(tx + 8.0, desc.rect.origin.y + strip_h - 2.0, tab_w - 16.0, 2.0),
            SHARP_RADIUS,
            indicator_fill,
            text_z,
        ));

        let origin = Vec2::new(
            tx + 10.0,
            ty + (tab_h - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&tab.header, origin, ITEM_FONT_SIZE);
        let tab_text_color = if is_active {
            text_primary
        } else {
            text_secondary
        };
        emit_glyphs(&quads, tab_text_color, text_z, &mut primitives, &mut payloads);
    }

    let body_y = desc.rect.origin.y + strip_h + INNER_PADDING;
    let btn_h = (desc.rect.origin.y + desc.rect.height() - INNER_PADDING - body_y).max(0.0);
    let btn_w = 72.0_f32;
    for (idx, cmd) in active_commands.iter().enumerate() {
        let bx = desc.rect.origin.x + INNER_PADDING + idx as f32 * (btn_w + ITEM_GAP);
        let btn_rect = Rect::new(bx, body_y, btn_w, btn_h);
        primitives.push(outlined(
            btn_rect,
            CONTROL_RADIUS,
            cmd_bg,
            cmd_border,
            1.0,
            0.0,
            layer_z,
        ));
        let origin = Vec2::new(
            bx + 10.0,
            body_y + (btn_h - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(cmd, origin, ITEM_FONT_SIZE);
        emit_glyphs(&quads, text_primary, text_z, &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CONTROL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [CONTROL_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(
                Role::Toolbar,
                if desc.label.trim().is_empty() {
                    "Command bar".to_owned()
                } else {
                    desc.label.clone()
                },
                desc.rect,
            )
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

    use crate::tabbed_command_bar::{emit_tabbed_command_bar, TabbedCommandBarDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_two_tabs_and_home_commands() {
        let desc = TabbedCommandBarDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 76.0));
        assert_eq!(desc.tabs.len(), 2);
        assert_eq!(desc.tabs[0].header, "Home");
        assert_eq!(desc.tabs[1].header, "Insert");
        assert_eq!(desc.tabs[0].commands, vec!["Copy", "Paste"]);
        assert_eq!(desc.active_tab_index(), 0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TabbedCommandBarDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 76.0));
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
                        counts.push(emit_tabbed_command_bar(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
