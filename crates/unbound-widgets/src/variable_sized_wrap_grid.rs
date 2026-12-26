
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const TILE_RADIUS: f32 = 4.0;
const PANEL_PADDING: f32 = 1.0;
const TILE_GAP: f32 = 4.0;
const TILE_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrapGridTile {
    pub col_span: usize,
    pub row_span: usize,
    pub label: String,
}

impl WrapGridTile {
    #[must_use]
    pub fn new(col_span: usize, row_span: usize, label: impl Into<String>) -> Self {
        Self {
            col_span: col_span.max(1),
            row_span: row_span.max(1),
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariableSizedWrapGridDesc {
    pub rect: Rect,
    pub item_width: f32,
    pub item_height: f32,
    pub max_columns: usize,
    pub tiles: Vec<WrapGridTile>,
    pub z: f32,
}

impl VariableSizedWrapGridDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            item_width: 52.0,
            item_height: 40.0,
            max_columns: 4,
            tiles: Vec::new(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_item_size(mut self, width: f32, height: f32) -> Self {
        self.item_width = width.max(1.0);
        self.item_height = height.max(1.0);
        self
    }

    #[must_use]
    pub fn with_max_columns(mut self, max_columns: usize) -> Self {
        self.max_columns = max_columns.max(1);
        self
    }

    #[must_use]
    pub fn with_tiles(mut self, tiles: Vec<WrapGridTile>) -> Self {
        self.tiles = tiles;
        self
    }

    #[must_use]
    pub fn add_tile(mut self, tile: WrapGridTile) -> Self {
        self.tiles.push(tile);
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
            .with_item_size(52.0, 40.0)
            .with_max_columns(4)
            .with_tiles(vec![
                WrapGridTile::new(2, 1, "Wide"),
                WrapGridTile::new(1, 2, "Tall"),
                WrapGridTile::new(1, 1, "1x1"),
                WrapGridTile::new(2, 1, "Span"),
            ])
    }
}

fn can_place(
    occupied: &[Vec<bool>],
    row: usize,
    col: usize,
    row_span: usize,
    col_span: usize,
) -> bool {
    for r in row..row + row_span {
        if let Some(line) = occupied.get(r) {
            for c in col..col + col_span {
                if line.get(c).copied().unwrap_or(true) {
                    return false;
                }
            }
        }
    }
    true
}

#[must_use]
pub fn solve_wrap_grid_tiles(desc: &VariableSizedWrapGridDesc) -> Vec<Rect> {
    let cols = desc.max_columns.max(1);
    let cell_w = desc.item_width.max(1.0);
    let cell_h = desc.item_height.max(1.0);
    let origin_x = desc.rect.origin.x + PANEL_PADDING;
    let origin_y = desc.rect.origin.y + PANEL_PADDING;

    let mut occupied: Vec<Vec<bool>> = Vec::new();
    let mut rects = Vec::with_capacity(desc.tiles.len());

    for tile in &desc.tiles {
        let c_span = tile.col_span.max(1).min(cols);
        let r_span = tile.row_span.max(1);

        let mut row = 0_usize;
        let placed = 'search: loop {
            for col in 0..=cols - c_span {
                if can_place(&occupied, row, col, r_span, c_span) {
                    break 'search (row, col);
                }
            }
            row += 1;
        };

        let (pr, pc) = placed;
        let needed_rows = pr + r_span;
        if occupied.len() < needed_rows {
            occupied.resize(needed_rows, vec![false; cols]);
        }
        for line in &mut occupied[pr..needed_rows] {
            for slot in &mut line[pc..pc + c_span] {
                *slot = true;
            }
        }

        let x = origin_x + pc as f32 * (cell_w + TILE_GAP);
        let y = origin_y + pr as f32 * (cell_h + TILE_GAP);
        let w = c_span as f32 * cell_w + (c_span - 1) as f32 * TILE_GAP;
        let h = r_span as f32 * cell_h + (r_span - 1) as f32 * TILE_GAP;
        rects.push(Rect::new(x, y, w, h));
    }

    rects
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_variable_sized_wrap_grid(
    node: u64,
    desc: &VariableSizedWrapGridDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_variable_sized_wrap_grid_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_variable_sized_wrap_grid_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &VariableSizedWrapGridDesc,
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

    let tile_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let tile_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let tile_rects = solve_wrap_grid_tiles(desc);
    let mut primitives = Vec::with_capacity(2 + tile_rects.len());
    let mut payloads = Vec::new();

    let _ = (panel_bg, panel_border);
    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        base_z,
    ));

    let tile_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (tile, rect) in desc.tiles.iter().zip(tile_rects.iter()) {
        primitives.push(outlined(
            *rect,
            TILE_RADIUS,
            tile_bg,
            tile_border,
            1.0,
            0.0,
            tile_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - TILE_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&tile.label, origin, TILE_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Group, "VariableSizedWrapGrid", desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::variable_sized_wrap_grid::{
        emit_variable_sized_wrap_grid, solve_wrap_grid_tiles, VariableSizedWrapGridDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_packs_variable_span_tiles_without_overlap() {
        let desc = VariableSizedWrapGridDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 100.0));
        let rects = solve_wrap_grid_tiles(&desc);
        assert_eq!(rects.len(), 4);
        assert_eq!(rects[0].width(), 52.0 * 2.0 + 4.0);
        assert_eq!(rects[1].height(), 40.0 * 2.0 + 4.0);
        assert!(rects[2].origin.x > rects[1].origin.x);
        assert!(rects[3].origin.y > rects[0].origin.y);
        assert_eq!(rects[3].origin.x, rects[0].origin.x);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = VariableSizedWrapGridDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 100.0));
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
                        counts.push(emit_variable_sized_wrap_grid(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
