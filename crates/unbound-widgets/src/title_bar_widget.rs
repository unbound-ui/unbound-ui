
use std::cell::RefCell;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::HitRegion;
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::glyphs as emit_glyphs;
use crate::switch::CONTROL_LAYER;
use crate::title_bar::{
    TITLE_BAR_CHROME_RULE_Z, TitleBarChrome, WindowCaptionButtonControlStates,
    WindowCaptionButtons, emit_window_caption_buttons,
};
use crate::{ControlState, PointerPhase, TextCtx, UiWidget, WidgetOutput};

const BAR_PADDING_X: f32 = 10.0;
const SUBTITLE_GAP: f32 = 8.0;
const SUBTITLE_RIGHT_MARGIN: f32 = 12.0;
const TITLE_FONT_SIZE: f32 = 13.0;
const SUBTITLE_FONT_SIZE: f32 = 11.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarWidgetDesc {
    pub rect: Rect,
    pub title: String,
    pub subtitle: String,
    pub z: f32,
}

impl TitleBarWidgetDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            subtitle: subtitle.into(),
            z: 100.0,
        }
    }

    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Unbound App", "Preview")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

fn with_scratch_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
    thread_local! {
        static SCRATCH: RefCell<(unbound_text::TextEngine, unbound_text::GlyphCache)> =
            RefCell::new((unbound_text::TextEngine::empty(), unbound_text::GlyphCache::new()));
    }
    SCRATCH.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (engine, cache) = &mut *guard;
        let mut text_ctx = TextCtx {
            engine,
            cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        f(&mut text_ctx)
    })
}

#[must_use]
pub fn emit_title_bar_widget(
    node: u64,
    desc: &TitleBarWidgetDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_title_bar_widget_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_title_bar_widget_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TitleBarWidgetDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let active_phase = if disabled {
        PointerPhase::Idle
    } else {
        state.phase
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let subtitle_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let caption_desc = WindowCaptionButtons::new()
        .height(desc.rect.size.y)
        .focused(!disabled)
        .maximized(false);
    let caption_states = WindowCaptionButtonControlStates {
        minimize: ControlState {
            phase: active_phase,
            focused: false,
            focus_visible: false,
            disabled,
            selected: false,
        },
        maximize: ControlState {
            phase: active_phase,
            focused: false,
            focus_visible: false,
            disabled,
            selected: false,
        },
        close: ControlState {
            phase: active_phase,
            focused: false,
            focus_visible: false,
            disabled,
            selected: false,
        },
    };

    let mut primitives = Vec::with_capacity(12);
    let mut payloads = Vec::new();

    let (chrome_out, caption_out) = with_scratch_text_ctx(|text_ctx| {
        let chrome = TitleBarChrome::new(!disabled)
            .with_caption_reserved_width(caption_desc.total_width())
            .emit_laid_out(node, desc.rect, ControlState::default(), &(), text_ctx);
        let captions =
            emit_window_caption_buttons(&caption_desc, desc.rect, false, caption_states, text_ctx);
        (chrome, captions)
    });
    WidgetOutput::extend_primitives_and_payloads(
        &mut primitives,
        &mut payloads,
        chrome_out.primitives,
        chrome_out.payloads,
    );

    let glyph_z = base_z.max(TITLE_BAR_CHROME_RULE_Z.saturating_add(1));
    let title_origin = Vec2::new(
        desc.rect.origin.x + BAR_PADDING_X,
        desc.rect.origin.y + (desc.rect.height() - TITLE_FONT_SIZE).max(0.0) * 0.5,
    );
    let caption_total_w = caption_desc.total_width();
    let caption_left = desc.rect.origin.x + (desc.rect.size.x - caption_total_w).max(0.0);
    let subtitle_max_x = caption_left - SUBTITLE_RIGHT_MARGIN;

    let title_quads: Vec<GlyphQuad> = shape(&desc.title, title_origin, TITLE_FONT_SIZE)
        .into_iter()
        .filter(|q| q.rect.max().x <= subtitle_max_x)
        .collect();
    let title_right = title_quads
        .iter()
        .map(|q| q.rect.max().x)
        .fold(title_origin.x, f32::max);
    emit_glyphs(
        &title_quads,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let subtitle_x = title_right + SUBTITLE_GAP;
    if !desc.subtitle.is_empty() && subtitle_x < subtitle_max_x {
        let subtitle_origin = Vec2::new(
            subtitle_x,
            desc.rect.origin.y + (desc.rect.height() - SUBTITLE_FONT_SIZE).max(0.0) * 0.5,
        );
        let subtitle_quads: Vec<GlyphQuad> =
            shape(&desc.subtitle, subtitle_origin, SUBTITLE_FONT_SIZE)
                .into_iter()
                .filter(|q| q.rect.max().x <= subtitle_max_x)
                .collect();
        emit_glyphs(
            &subtitle_quads,
            subtitle_color,
            glyph_z,
            &mut primitives,
            &mut payloads,
        );
    }

    for entry in caption_out.entries {
        WidgetOutput::extend_primitives_and_payloads(
            &mut primitives,
            &mut payloads,
            entry.output.primitives,
            entry.output.payloads,
        );
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 0.0));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)),
        a11y: Some(A11yNode::new(Role::TitleBar, desc.title.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::{Rect, Vec2};
    use unbound_text::GlyphQuad;

    use crate::title_bar::TITLE_BAR_CAPTION_WIDTH;
    use crate::title_bar_widget::{
        SUBTITLE_GAP, SUBTITLE_RIGHT_MARGIN, TitleBarWidgetDesc, emit_title_bar_widget,
        emit_title_bar_widget_with_shaper,
    };
    use crate::{ControlState, PointerPhase};

    fn fixed_width_shaper(char_width: f32) -> impl FnMut(&str, Vec2, f32) -> Vec<GlyphQuad> {
        move |text, origin, size| {
            text.chars()
                .enumerate()
                .map(|(idx, _)| GlyphQuad {
                    rect: Rect::new(
                        origin.x + idx as f32 * char_width,
                        origin.y,
                        char_width,
                        size,
                    ),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    layer: 0,
                    color: false,
                    msdf: false,
                    phase: 0,
                })
                .collect()
        }
    }

    #[test]
    fn default_parity_sets_title_and_subtitle() {
        let desc = TitleBarWidgetDesc::default_parity(Rect::new(0.0, 0.0, 320.0, 36.0));
        assert_eq!(desc.title, "Unbound App");
        assert_eq!(desc.subtitle, "Preview");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TitleBarWidgetDesc::default_parity(Rect::new(0.0, 0.0, 360.0, 36.0));
        let mut counts = Vec::with_capacity(24);
        let mut shaped_counts = Vec::with_capacity(24);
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
                        counts.push(emit_title_bar_widget(1, &desc, state).primitives.len());
                        shaped_counts.push(
                            emit_title_bar_widget_with_shaper(
                                1,
                                &desc,
                                state,
                                fixed_width_shaper(7.0),
                            )
                            .primitives
                            .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.iter().all(|&c| c == 9), "{counts:?}");
        assert!(
            shaped_counts.windows(2).all(|w| w[0] == w[1]),
            "{shaped_counts:?}"
        );
    }

    #[test]
    fn long_title_pushes_subtitle_without_overlap_and_narrow_width_protects_caption_buttons() {
        let wide_rect = Rect::new(0.0, 0.0, 480.0, 36.0);
        let long_title = "Very Long Application";
        let subtitle = "Release";
        let desc = TitleBarWidgetDesc::new(wide_rect, long_title, subtitle);

        let mut recorded_origins: Vec<(String, Vec2)> = Vec::new();
        let mut shaper = fixed_width_shaper(8.0);
        let wide_out = emit_title_bar_widget_with_shaper(
            1,
            &desc,
            ControlState::default(),
            |text, origin, size| {
                recorded_origins.push((text.to_owned(), origin));
                shaper(text, origin, size)
            },
        );
        assert_eq!(recorded_origins.len(), 2);
        let title_origin_x = recorded_origins[0].1.x;
        let title_right = title_origin_x + long_title.chars().count() as f32 * 8.0;
        let subtitle_origin_x = recorded_origins[1].1.x;
        assert!(
            subtitle_origin_x >= title_right + SUBTITLE_GAP - 1e-4,
            "subtitle x ({subtitle_origin_x}) must not overlap long title right edge ({title_right})"
        );
        let expected_glyphs = long_title.chars().count() + subtitle.chars().count();
        assert_eq!(wide_out.primitives.len(), 9 + expected_glyphs);

        let narrow_rect = Rect::new(0.0, 0.0, 220.0, 36.0);
        let narrow_desc = TitleBarWidgetDesc::new(narrow_rect, "App", "Long Subtitle Text");
        let caption_left =
            narrow_rect.origin.x + (narrow_rect.size.x - TITLE_BAR_CAPTION_WIDTH * 3.0).max(0.0);
        let subtitle_max_x = caption_left - SUBTITLE_RIGHT_MARGIN;
        let narrow_out = emit_title_bar_widget_with_shaper(
            1,
            &narrow_desc,
            ControlState::default(),
            fixed_width_shaper(8.0),
        );
        let glyph_end = narrow_out.primitives.len() - 8;
        let subtitle_glyphs = &narrow_out.primitives[2 + 3..glyph_end];
        assert!(!subtitle_glyphs.is_empty());
        for prim in subtitle_glyphs {
            let max_x = prim.local_pos[0] + prim.size[0];
            assert!(
                max_x <= subtitle_max_x + 1e-4,
                "subtitle glyph max_x ({max_x}) must not exceed caption guard ({subtitle_max_x})"
            );
        }
        assert!(
            subtitle_glyphs.len() < "Long Subtitle Text".chars().count(),
            "narrow width must clip overflowing subtitle glyphs before reaching caption buttons"
        );

        let ultra_narrow_desc =
            TitleBarWidgetDesc::new(Rect::new(0.0, 0.0, 190.0, 36.0), "App", "Hidden");
        let ultra_narrow_out = emit_title_bar_widget_with_shaper(
            1,
            &ultra_narrow_desc,
            ControlState::default(),
            fixed_width_shaper(8.0),
        );
        assert_eq!(ultra_narrow_out.primitives.len(), 9 + 3);
    }

    #[test]
    fn scratch_text_ctx_does_not_trigger_system_font_scan() {
        let before = unbound_text::shared_font_stats();
        let desc = TitleBarWidgetDesc::default_parity(Rect::new(0.0, 0.0, 360.0, 36.0));
        let out = emit_title_bar_widget(7, &desc, ControlState::default());
        assert_eq!(out.primitives.len(), 9);
        let after = unbound_text::shared_font_stats();
        assert_eq!(
            before.map(|s| (s.core_load_count, s.full_scan_count)),
            after.map(|s| (s.core_load_count, s.full_scan_count)),
            "TitleBarWidget pure-geometry scratch context must never trigger system font loading"
        );
    }
}
