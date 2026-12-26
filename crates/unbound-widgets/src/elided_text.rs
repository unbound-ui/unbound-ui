
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::{GlyphQuad, TextEngine, TextStyle};
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, surface};
use crate::switch::CONTROL_LAYER;
use crate::tooltip::TooltipDesc;
use crate::{ControlState, WidgetOutput};

pub const ELLIPSIS: &str = "...";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ElideMode {
    #[default]
    End,
    Start,
    Middle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElideResult {
    pub display: String,
    pub was_elided: bool,
}

#[must_use]
pub fn elide_text_with_measure<F>(
    text: &str,
    max_width: f32,
    mode: ElideMode,
    mut measure: F,
) -> ElideResult
where
    F: FnMut(&str) -> f32,
{
    if text.is_empty() || !max_width.is_finite() || max_width <= 0.0 {
        return ElideResult {
            display: if text.is_empty() {
                String::new()
            } else {
                ELLIPSIS.to_owned()
            },
            was_elided: !text.is_empty(),
        };
    }

    if measure(text) <= max_width {
        return ElideResult {
            display: text.to_owned(),
            was_elided: false,
        };
    }

    let ellipsis_w = measure(ELLIPSIS);
    if ellipsis_w >= max_width {
        return ElideResult {
            display: ELLIPSIS.to_owned(),
            was_elided: true,
        };
    }

    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let char_count = chars.len();
    let display = match mode {
        ElideMode::End => elide_end(text, &chars, max_width, &mut measure),
        ElideMode::Start => elide_start(text, &chars, max_width, &mut measure),
        ElideMode::Middle => elide_middle(text, &chars, char_count, max_width, &mut measure),
    };

    ElideResult {
        display,
        was_elided: true,
    }
}

#[expect(
    clippy::string_slice,
    reason = "chars table stores char_indices byte offsets"
)]
fn byte_prefix<'a>(text: &'a str, chars: &[(usize, char)], count: usize) -> &'a str {
    if count == 0 {
        ""
    } else if count >= chars.len() {
        text
    } else {
        &text[..chars[count].0]
    }
}

#[expect(
    clippy::string_slice,
    reason = "chars table stores char_indices byte offsets"
)]
fn byte_suffix<'a>(text: &'a str, chars: &[(usize, char)], count: usize) -> &'a str {
    if count == 0 {
        ""
    } else if count >= chars.len() {
        text
    } else {
        let start_idx = chars.len() - count;
        &text[chars[start_idx].0..]
    }
}

fn elide_end<F>(text: &str, chars: &[(usize, char)], max_width: f32, measure: &mut F) -> String
where
    F: FnMut(&str) -> f32,
{
    let mut buf = String::with_capacity(text.len() + ELLIPSIS.len());
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        buf.clear();
        buf.push_str(byte_prefix(text, chars, mid));
        buf.push_str(ELLIPSIS);
        if measure(&buf) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    buf.clear();
    buf.push_str(byte_prefix(text, chars, lo));
    buf.push_str(ELLIPSIS);
    buf
}

fn elide_start<F>(text: &str, chars: &[(usize, char)], max_width: f32, measure: &mut F) -> String
where
    F: FnMut(&str) -> f32,
{
    let mut buf = String::with_capacity(text.len() + ELLIPSIS.len());
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        buf.clear();
        buf.push_str(ELLIPSIS);
        buf.push_str(byte_suffix(text, chars, mid));
        if measure(&buf) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    buf.clear();
    buf.push_str(ELLIPSIS);
    buf.push_str(byte_suffix(text, chars, lo));
    buf
}

#[expect(
    clippy::string_slice,
    reason = "sep_pos and dot_pos are ASCII separator/dot offsets returned by rfind"
)]
fn elide_middle<F>(
    text: &str,
    chars: &[(usize, char)],
    char_count: usize,
    max_width: f32,
    measure: &mut F,
) -> String
where
    F: FnMut(&str) -> f32,
{
    let mut buf = String::with_capacity(text.len() + ELLIPSIS.len());

    if let Some(sep_pos) = text.rfind(['/', '\\']) {
        let sep_len = text[sep_pos..].chars().next().map_or(1, char::len_utf8);
        let tail = &text[sep_pos..];
        let head_part = &text[..sep_pos];
        if sep_pos + sep_len < text.len() {
            let root_prefix = extract_path_root(head_part);
            if !root_prefix.is_empty() {
                buf.clear();
                buf.push_str(root_prefix);
                buf.push_str(ELLIPSIS);
                buf.push_str(tail);
                if measure(&buf) <= max_width {
                    let head_chars: Vec<(usize, char)> = head_part.char_indices().collect();
                    let root_char_count = root_prefix.chars().count();
                    let mut lo = root_char_count;
                    let mut hi = head_chars.len();
                    while lo < hi {
                        let mid = lo + (hi - lo).div_ceil(2);
                        let prefix = byte_prefix(head_part, &head_chars, mid);
                        buf.clear();
                        buf.push_str(prefix);
                        buf.push_str(ELLIPSIS);
                        buf.push_str(tail);
                        if measure(&buf) <= max_width {
                            lo = mid;
                        } else {
                            hi = mid - 1;
                        }
                    }
                    let prefix = byte_prefix(head_part, &head_chars, lo);
                    buf.clear();
                    buf.push_str(prefix);
                    buf.push_str(ELLIPSIS);
                    buf.push_str(tail);
                    return buf;
                }
            }
            buf.clear();
            buf.push_str(ELLIPSIS);
            buf.push_str(tail);
            if measure(&buf) <= max_width {
                return buf;
            }
            if let Some(dot_pos) = tail.rfind('.') {
                let ext = &tail[dot_pos..];
                if dot_pos > sep_len {
                    buf.clear();
                    buf.push_str(ELLIPSIS);
                    buf.push_str(ext);
                    if measure(&buf) <= max_width {
                        let stem = &tail[sep_len..dot_pos];
                        let stem_chars: Vec<(usize, char)> = stem.char_indices().collect();
                        let mut lo = 0usize;
                        let mut hi = stem_chars.len();
                        while lo < hi {
                            let mid = lo + (hi - lo).div_ceil(2);
                            buf.clear();
                            buf.push_str(byte_prefix(stem, &stem_chars, mid));
                            buf.push_str(ELLIPSIS);
                            buf.push_str(ext);
                            if measure(&buf) <= max_width {
                                lo = mid;
                            } else {
                                hi = mid - 1;
                            }
                        }
                        buf.clear();
                        buf.push_str(byte_prefix(stem, &stem_chars, lo));
                        buf.push_str(ELLIPSIS);
                        buf.push_str(ext);
                        return buf;
                    }
                }
            }
        }
    }

    let mut lo = 0usize;
    let mut hi = char_count.saturating_sub(1);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let right = mid.div_ceil(2);
        let left = mid - right;
        buf.clear();
        buf.push_str(byte_prefix(text, chars, left));
        buf.push_str(ELLIPSIS);
        buf.push_str(byte_suffix(text, chars, right));
        if measure(&buf) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let right = lo.div_ceil(2);
    let left = lo - right;
    buf.clear();
    buf.push_str(byte_prefix(text, chars, left));
    buf.push_str(ELLIPSIS);
    buf.push_str(byte_suffix(text, chars, right));
    buf
}

#[expect(
    clippy::string_slice,
    reason = "caller checks ASCII drive letter + ':' (+ separator) prefix before slicing"
)]
fn extract_path_root(head: &str) -> &str {
    let bytes = head.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return &head[..3];
    }
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return &head[..2];
    }
    if head.starts_with('/') {
        return "/";
    }
    ""
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElidedTextState {
    cached_source: String,
    cached_width_bits: u32,
    cached_font_size_bits: u32,
    cached_mode: ElideMode,
    display: String,
    was_elided: bool,
    valid: bool,
    recompute_count: u64,
}

impl ElidedTextState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn display_text(&self) -> &str {
        &self.display
    }

    #[must_use]
    pub const fn was_elided(&self) -> bool {
        self.was_elided
    }

    #[must_use]
    pub const fn recompute_count(&self) -> u64 {
        self.recompute_count
    }

    pub fn invalidate(&mut self) {
        self.valid = false;
    }

    pub fn update_with_engine(
        &mut self,
        engine: &mut TextEngine,
        style: &TextStyle,
        text: &str,
        max_width: f32,
        mode: ElideMode,
    ) -> &str {
        self.update_with_measure(text, max_width, style.font_size, mode, |sample| {
            engine.measure(sample, style).x
        })
    }

    pub fn update_with_measure<F>(
        &mut self,
        text: &str,
        max_width: f32,
        font_size: f32,
        mode: ElideMode,
        measure: F,
    ) -> &str
    where
        F: FnMut(&str) -> f32,
    {
        let width_bits = max_width.to_bits();
        let size_bits = font_size.to_bits();
        if self.valid
            && self.cached_width_bits == width_bits
            && self.cached_font_size_bits == size_bits
            && self.cached_mode == mode
            && self.cached_source == text
        {
            return &self.display;
        }

        let res = elide_text_with_measure(text, max_width, mode, measure);
        self.cached_source.clear();
        self.cached_source.push_str(text);
        self.cached_width_bits = width_bits;
        self.cached_font_size_bits = size_bits;
        self.cached_mode = mode;
        self.display = res.display;
        self.was_elided = res.was_elided;
        self.valid = true;
        self.recompute_count += 1;
        &self.display
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElidedTextDesc {
    pub rect: Rect,
    pub full_text: String,
    pub display_text: String,
    pub mode: ElideMode,
    pub is_elided: bool,
    pub color: Token,
    pub z: u16,
}

impl ElidedTextDesc {
    #[must_use]
    pub fn new(rect: Rect, full_text: impl Into<String>) -> Self {
        let full_text = full_text.into();
        Self {
            rect,
            display_text: full_text.clone(),
            full_text,
            mode: ElideMode::End,
            is_elided: false,
            color: Token::TEXT_PRIMARY,
            z: 10,
        }
    }

    #[must_use]
    pub fn from_state(
        rect: Rect,
        full_text: impl Into<String>,
        mode: ElideMode,
        state: &ElidedTextState,
    ) -> Self {
        Self {
            rect,
            full_text: full_text.into(),
            display_text: state.display_text().to_owned(),
            mode,
            is_elided: state.was_elided(),
            color: Token::TEXT_PRIMARY,
            z: 10,
        }
    }

    #[must_use]
    pub const fn with_mode(mut self, mode: ElideMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub fn with_elided(mut self, display_text: impl Into<String>, is_elided: bool) -> Self {
        self.display_text = display_text.into();
        self.is_elided = is_elided;
        self
    }

    #[must_use]
    pub const fn with_color(mut self, color: Token) -> Self {
        self.color = color;
        self
    }

    #[must_use]
    pub fn tooltip_desc(&self, viewport: Rect) -> Option<TooltipDesc> {
        if !self.is_elided || self.full_text.is_empty() {
            return None;
        }
        Some(TooltipDesc::labeled(self.rect, viewport, self.full_text.clone()))
    }
}

#[must_use]
pub fn emit_elided_text(
    node: u64,
    desc: &ElidedTextDesc,
    state: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(1 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    primitives.push(surface(desc.rect, 0.0, Token::NONE, desc.z));

    if !glyphs.is_empty() {
        let color = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            desc.color
        };
        emit_glyphs(glyphs, color, desc.z + 1, &mut primitives, &mut payloads);
    }

    let hit = (desc.is_elided && !state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Default)
    });

    let a11y = A11yNode::static_text(desc.full_text.clone(), desc.rect).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    fn mono_measure(sample: &str) -> f32 {
        sample.chars().count() as f32 * 8.0
    }

    #[test]
    fn elide_end_start_and_path_aware_middle() {
        let fit = elide_text_with_measure("short.rs", 120.0, ElideMode::End, mono_measure);
        assert!(!fit.was_elided);
        assert_eq!(fit.display, "short.rs");

        let end = elide_text_with_measure("abcdefghijklmnop", 80.0, ElideMode::End, mono_measure);
        assert!(end.was_elided);
        assert!(end.display.ends_with(ELLIPSIS));
        assert!(mono_measure(&end.display) <= 80.0);

        let start =
            elide_text_with_measure("abcdefghijklmnop", 80.0, ElideMode::Start, mono_measure);
        assert!(start.was_elided);
        assert!(start.display.starts_with(ELLIPSIS));
        assert!(mono_measure(&start.display) <= 80.0);

        let path = r"C:\Projects\Unbound\Captures\2026\frame_0042.rdc";
        let mid = elide_text_with_measure(path, 200.0, ElideMode::Middle, mono_measure);
        assert!(mid.was_elided);
        assert!(mid.display.starts_with("C:\\"));
        assert!(mid.display.ends_with("\\frame_0042.rdc"));
        assert!(mid.display.contains(ELLIPSIS));
        assert!(mono_measure(&mid.display) <= 200.0);
    }

    #[test]
    fn elided_text_cache_avoids_redundant_recomputation() {
        let mut st = ElidedTextState::new();
        let text = "C:/workspace/render/debugger/capture_scene.rdc";

        let first = st
            .update_with_measure(text, 160.0, 14.0, ElideMode::Middle, mono_measure)
            .to_owned();
        assert_eq!(st.recompute_count(), 1);
        assert!(st.was_elided());

        let second = st
            .update_with_measure(text, 160.0, 14.0, ElideMode::Middle, mono_measure)
            .to_owned();
        assert_eq!(first, second);
        assert_eq!(st.recompute_count(), 1);

        let _third = st.update_with_measure(text, 600.0, 14.0, ElideMode::Middle, mono_measure);
        assert_eq!(st.recompute_count(), 2);
        assert!(!st.was_elided());
    }

    #[test]
    fn elided_text_conditional_tooltip_and_headless_geometry() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let rect = Rect::new(24.0, 24.0, 180.0, 24.0);

        let unelided = ElidedTextDesc::new(rect, "Hello");
        assert!(unelided.tooltip_desc(viewport).is_none());

        let elided = ElidedTextDesc::new(rect, "Very long diagnostic path")
            .with_elided("Very long...", true);
        let tip = elided
            .tooltip_desc(viewport)
            .expect("elided text must produce a tooltip");
        assert_eq!(tip.label, "Very long diagnostic path");

        let out = emit_elided_text(7, &elided, ControlState::default(), &[]);
        assert_eq!(out.a11y.as_ref().unwrap().label, "Very long diagnostic path");
        assert!(out.hit.is_some());

        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Text {
                ink: rect,
                ellipsis: true,
            },
            rect,
            "ElidedText",
        );
        frame.set_text_colors([28, 30, 38], [255, 255, 255]);
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());

        let base = out.primitives.len();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(emit_elided_text(7, &elided, st, &[]).primitives.len(), base);
                    }
                }
            }
        }
    }
}
