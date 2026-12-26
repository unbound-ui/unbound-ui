
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const CROP_HANDLE_SIZE: f32 = 10.0;
pub const CROP_SCRIM_BAND: f32 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ImageCropperDesc {
    pub rect: Rect,
    pub inset: f32,
    pub handle: f32,
    pub label: String,
    pub disabled: bool,
    pub z: u16,
}

impl ImageCropperDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            inset: 24.0,
            handle: CROP_HANDLE_SIZE,
            label: "Crop image".to_owned(),
            disabled: false,
            z: 728,
        }
    }

    #[must_use]
    pub fn with_inset(mut self, inset: f32) -> Self {
        self.inset = inset.max(0.0);
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn crop_rect(&self) -> Rect {
        let inset = self
            .inset
            .min(self.rect.width() * 0.25)
            .min(self.rect.height() * 0.25);
        Rect::new(
            self.rect.origin.x + inset,
            self.rect.origin.y + inset,
            (self.rect.width() - inset * 2.0).max(0.0),
            (self.rect.height() - inset * 2.0).max(0.0),
        )
    }

    #[must_use]
    pub fn handle_rect(&self, index: usize) -> Rect {
        let crop = self.crop_rect();
        let size = self.handle.max(0.0);
        let half = size * 0.5;
        let (x, y) = match index % 8 {
            0 => (crop.origin.x, crop.origin.y),
            1 => (crop.max().x, crop.origin.y),
            2 => (crop.max().x, crop.max().y),
            3 => (crop.origin.x, crop.max().y),
            4 => (crop.center().x, crop.origin.y),
            5 => (crop.max().x, crop.center().y),
            6 => (crop.center().x, crop.max().y),
            _ => (crop.origin.x, crop.center().y),
        };
        Rect::new(x - half, y - half, size, size)
    }

    #[must_use]
    pub fn scrim_rects(&self) -> [Rect; 4] {
        let crop = self.crop_rect();
        [
            Rect::new(
                self.rect.origin.x,
                self.rect.origin.y,
                self.rect.width(),
                (crop.origin.y - self.rect.origin.y).max(0.0),
            ),
            Rect::new(
                self.rect.origin.x,
                crop.max().y,
                self.rect.width(),
                (self.rect.max().y - crop.max().y).max(0.0),
            ),
            Rect::new(
                self.rect.origin.x,
                crop.origin.y,
                (crop.origin.x - self.rect.origin.x).max(0.0),
                crop.height(),
            ),
            Rect::new(
                crop.max().x,
                crop.origin.y,
                (self.rect.max().x - crop.max().x).max(0.0),
                crop.height(),
            ),
        ]
    }
}

#[must_use]
pub fn emit_image_cropper(
    node: u64,
    desc: &ImageCropperDesc,
    control: ControlState,
    label_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;

    let mut primitives = Vec::with_capacity(13 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    primitives.push(surface(rect, 8.0, Token::SURFACE_SUNKEN, z));
    for band in desc.scrim_rects() {
        primitives.push(surface(band, 0.0, Token::SCRIM, z + 1));
    }
    primitives.push(outlined(
        desc.crop_rect(),
        0.0,
        Token::NONE,
        if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if hovered {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY
        },
        2.0,
        0.0,
        z + 2,
    ));
    for index in 0..8 {
        primitives.push(surface(
            desc.handle_rect(index),
            2.0,
            if disabled {
                Token::CONTROL_DISABLED_BG
            } else {
                Token::PRIMARY
            },
            z + 3,
        ));
    }
    emit_glyphs(
        label_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 4,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, 8.0));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect).with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Image, desc.label.clone(), rect)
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
    use super::*;

    fn desc() -> ImageCropperDesc {
        ImageCropperDesc::new(Rect::new(0.0, 0.0, 320.0, 220.0))
    }

    #[test]
    fn the_crop_frame_is_inset_from_the_image() {
        let d = desc();
        let crop = d.crop_rect();
        assert!(d.rect.contains_rect(&crop));
        assert_eq!(crop.origin.x, d.rect.origin.x + d.inset);
        assert_eq!(crop.origin.y, d.rect.origin.y + d.inset);
    }

    #[test]
    fn eight_handles_ring_the_crop_frame() {
        let d = desc();
        let crop = d.crop_rect();
        for index in 0..8 {
            let handle = d.handle_rect(index);
            assert_eq!(handle.size.x, d.handle);
            assert!(handle.center().x >= crop.origin.x - 0.01);
            assert!(handle.center().x <= crop.max().x + 0.01);
        }
    }

    #[test]
    fn the_scrim_stays_outside_the_crop_frame() {
        let d = desc();
        let crop = d.crop_rect();
        let [top, bottom, left, right] = d.scrim_rects();
        assert!(top.max().y <= crop.origin.y + 0.01);
        assert!(bottom.origin.y >= crop.max().y - 0.01);
        assert!(left.max().x <= crop.origin.x + 0.01);
        assert!(right.origin.x >= crop.max().x - 0.01);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc();
        let mut counts = Vec::new();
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
                        counts.push(emit_image_cropper(1, &d, state, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }
}
