
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::glyphs as emit_glyphs;
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const ITEM_RADIUS: f32 = 4.0;
const ITEM_FONT_SIZE: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockPanelEdge {
    Left,
    Top,
    Right,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockPanelItem {
    pub dock: DockPanelEdge,
    pub extent: f32,
    pub label: String,
}

impl DockPanelItem {
    #[must_use]
    pub fn new(dock: DockPanelEdge, extent: f32, label: impl Into<String>) -> Self {
        Self {
            dock,
            extent,
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockPanelDesc {
    pub rect: Rect,
    pub horizontal_spacing: f32,
    pub vertical_spacing: f32,
    pub last_child_fill: bool,
    pub items: Vec<DockPanelItem>,
    pub label: String,
    pub z: f32,
    pub surface_override: Option<SurfaceOverride>,
}

impl DockPanelDesc {
    #[must_use]
    pub fn new(rect: Rect, items: Vec<DockPanelItem>) -> Self {
        Self {
            rect,
            horizontal_spacing: 4.0,
            vertical_spacing: 4.0,
            last_child_fill: true,
            items,
            label: "DockPanel".to_owned(),
            z: 712.0,
            surface_override: None,
        }
    }

    #[must_use]
    pub const fn with_spacing(mut self, horizontal: f32, vertical: f32) -> Self {
        self.horizontal_spacing = horizontal;
        self.vertical_spacing = vertical;
        self
    }

    #[must_use]
    pub const fn with_last_child_fill(mut self, fill: bool) -> Self {
        self.last_child_fill = fill;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                DockPanelItem::new(DockPanelEdge::Top, 24.0, "Top"),
                DockPanelItem::new(DockPanelEdge::Left, 64.0, "Left"),
                DockPanelItem::new(DockPanelEdge::Right, 0.0, "Fill"),
            ],
        )
        .with_spacing(4.0, 4.0)
        .with_last_child_fill(true)
    }
}

#[must_use]
pub fn solve_dock_panel_items(desc: &DockPanelDesc) -> Vec<Rect> {
    let mut left = desc.rect.origin.x;
    let mut top = desc.rect.origin.y;
    let mut right = desc.rect.origin.x + desc.rect.width();
    let mut bottom = desc.rect.origin.y + desc.rect.height();

    let h_gap = desc.horizontal_spacing.max(0.0);
    let v_gap = desc.vertical_spacing.max(0.0);
    let count = desc.items.len();

    let mut out = Vec::with_capacity(count);
    for (idx, item) in desc.items.iter().enumerate() {
        let avail_w = (right - left).max(0.0);
        let avail_h = (bottom - top).max(0.0);
        let is_last = idx + 1 == count;
        if is_last && desc.last_child_fill {
            out.push(Rect::new(left, top, avail_w, avail_h));
            break;
        }
        let ext = item.extent.max(0.0);
        match item.dock {
            DockPanelEdge::Left => {
                let w = ext.min(avail_w);
                out.push(Rect::new(left, top, w, avail_h));
                left = (left + w + h_gap).min(right);
            }
            DockPanelEdge::Right => {
                let w = ext.min(avail_w);
                let x = (right - w).max(left);
                out.push(Rect::new(x, top, w, avail_h));
                right = (x - h_gap).max(left);
            }
            DockPanelEdge::Top => {
                let h = ext.min(avail_h);
                out.push(Rect::new(left, top, avail_w, h));
                top = (top + h + v_gap).min(bottom);
            }
            DockPanelEdge::Bottom => {
                let h = ext.min(avail_h);
                let y = (bottom - h).max(top);
                out.push(Rect::new(left, y, avail_w, h));
                bottom = (y - v_gap).max(top);
            }
        }
    }
    out
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_dock_panel(node: u64, desc: &DockPanelDesc, state: ControlState) -> WidgetOutput {
    emit_dock_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_dock_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &DockPanelDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let item_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let item_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let rects = solve_dock_panel_items(desc);
    let mut primitives = Vec::with_capacity(rects.len() + 1);
    let mut payloads = Vec::new();

    let panel_chrome = SurfaceChrome::panel(desc.rect, base_z)
        .with_node(node)
        .with_radius(ITEM_RADIUS)
        .with_border_width(1.0)
        .with_override_opt(desc.surface_override);
    let mut item_surfaces = Vec::with_capacity(rects.len());

    for (item, rect) in desc.items.iter().zip(rects.iter()) {
        let mut item_chrome = SurfaceChrome::card(*rect, base_z.saturating_add(1))
            .with_node(node)
            .with_radius(ITEM_RADIUS)
            .with_border_width(1.0)
            .with_override_opt(desc.surface_override);
        if item_bg != Token::CARD_BG {
            item_chrome = item_chrome.with_fill_token(item_bg);
        }
        if item_border != Token::CARD_BORDER {
            item_chrome = item_chrome.with_border_token(item_border);
        }
        item_surfaces.push(item_chrome);
        if !item.label.is_empty() && rect.width() > 6.0 && rect.height() > 6.0 {
            let est_w = item.label.chars().count() as f32 * (ITEM_FONT_SIZE * 0.56);
            let tx = rect.origin.x + ((rect.width() - est_w) * 0.5).max(4.0);
            let ty = rect.origin.y + (rect.height() - ITEM_FONT_SIZE) * 0.5;
            let quads = shape(&item.label, Vec2::new(tx, ty), ITEM_FONT_SIZE);
            emit_glyphs(&quads, text_color, base_z.saturating_add(2), &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, ITEM_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::Group, desc.label.clone(), desc.rect)
            .disabled(disabled),
    );

    let mut out = WidgetOutput {
        primitives,
        payloads,
        clips: Vec::new(),
        hit,
        a11y,
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(panel_chrome);
    out.surfaces.extend(item_surfaces);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_panel_slices_top_left_and_fills_remaining() {
        let desc = DockPanelDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 92.0));
        let rects = solve_dock_panel_items(&desc);
        assert_eq!(rects.len(), 3);
        assert!((rects[0].width() - 220.0).abs() < 0.01);
        assert!((rects[0].height() - 24.0).abs() < 0.01);
        assert!((rects[1].origin.y - 28.0).abs() < 0.01);
        assert!((rects[1].width() - 64.0).abs() < 0.01);
        assert!((rects[2].origin.x - 68.0).abs() < 0.01);
        assert!((rects[2].width() - 152.0).abs() < 0.01);
        assert!((rects[2].height() - 64.0).abs() < 0.01);
    }

    #[test]
    fn dock_panel_stable_shape() {
        let desc = DockPanelDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 92.0));
        let base = emit_dock_panel(1, &desc, ControlState::default()).primitives.len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_dock_panel(1, &desc, st).primitives.len(), base);
        }
    }

    #[test]
    fn dock_panel_surface_chrome_emits_pane_backdrop_in_acrylic_and_respects_override() {
        let desc = DockPanelDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 92.0));
        let out = emit_dock_panel(30, &desc, ControlState::default());
        assert_eq!(out.surfaces.len(), 4);
        assert_eq!(out.surfaces[0].role, crate::SurfaceRole::Panel);
        assert!(out.surfaces[1..].iter().all(|s| s.role == crate::SurfaceRole::Card));

        let mut collector = crate::SceneCollector::new(0);
        collector.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        collector.push(30, out);
        assert_eq!(collector.backdrops.len(), 1);
        assert_eq!(
            collector.backdrops[0].preset,
            unbound_theme::AcrylicPreset::Pane
        );

        let locked = desc.with_surface_override(SurfaceOverride::Style(crate::SurfaceStyle::Solid));
        let locked_out = emit_dock_panel(31, &locked, ControlState::default());
        let mut locked_col = crate::SceneCollector::new(0);
        locked_col.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(31, locked_out);
        assert!(locked_col.backdrops.is_empty());
    }
}
