
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_text::search::{SearchConfig, SearchMatcher};
use unbound_theme::Token;

use unbound_gpu::data::{PrimType, SubElement};

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, instance, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    TextEditState, TextInputDesc, TextInputEvent, focus_underline, reduce_text_input,
};
use crate::{ControlState, WidgetOutput};

pub const TAG_HEIGHT: f32 = 24.0;
pub const TAG_GAP: f32 = 6.0;
pub const TAG_PADDING: f32 = 8.0;
pub const TAG_CLOSE: f32 = 14.0;
pub const TAG_CLOSE_RIGHT_INSET: f32 = 5.0;
pub const TAG_INSET: f32 = 8.0;
pub const TAG_RADIUS: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TagInputDesc {
    pub rect: Rect,
    pub label: String,
    pub placeholder: String,
    pub max_tags: usize,
    pub max_tag_bytes: usize,
    pub suggestions: Vec<String>,
    pub disabled: bool,
    pub z: u16,
}

impl TagInputDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            placeholder: String::new(),
            max_tags: usize::MAX,
            max_tag_bytes: 64,
            suggestions: Vec::new(),
            disabled: false,
            z: 738,
        }
    }

    #[must_use]
    pub fn with_suggestions(
        mut self,
        suggestions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.suggestions = suggestions.into_iter().map(Into::into).collect();
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagSuggestionMatch {
    pub index: usize,
    pub label: String,
    pub score: u32,
    pub char_ranges: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKey {
    Enter,
    Backspace,
    Previous,
    Next,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagInputOutcome {
    pub changed: bool,
    pub committed: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagInputState {
    tags: Vec<String>,
    input: TextEditState,
    selected: Option<usize>,
    highlighted_suggestion: Option<usize>,
}

impl TagInputState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tags: Vec::new(),
            input: TextEditState::new(),
            selected: None,
            highlighted_suggestion: None,
        }
    }

    #[must_use]
    pub fn with_tags(tags: impl IntoIterator<Item = String>) -> Self {
        Self {
            tags: tags.into_iter().collect(),
            input: TextEditState::new(),
            selected: None,
            highlighted_suggestion: None,
        }
    }

    #[must_use]
    pub const fn highlighted_suggestion(&self) -> Option<usize> {
        self.highlighted_suggestion
    }

    #[must_use]
    pub fn filtered_suggestions(&self, desc: &TagInputDesc) -> Vec<TagSuggestionMatch> {
        self.filtered_suggestions_with_config(desc, SearchConfig::new())
    }

    #[must_use]
    pub fn filtered_suggestions_with_config(
        &self,
        desc: &TagInputDesc,
        config: SearchConfig,
    ) -> Vec<TagSuggestionMatch> {
        if desc.suggestions.is_empty() {
            return Vec::new();
        }
        let query = self.input.text();
        if query.trim().is_empty() {
            return desc
                .suggestions
                .iter()
                .enumerate()
                .filter(|(_, s)| !self.tags.iter().any(|existing| existing == *s))
                .map(|(index, label)| TagSuggestionMatch {
                    index,
                    label: label.clone(),
                    score: 0,
                    char_ranges: Vec::new(),
                })
                .collect();
        }
        let matcher = SearchMatcher::with_config(config);
        let mut matched: Vec<TagSuggestionMatch> = desc
            .suggestions
            .iter()
            .enumerate()
            .filter(|(_, s)| !self.tags.iter().any(|existing| existing == *s))
            .filter_map(|(index, label)| {
                matcher.match_text(label, query).map(|outcome| {
                    let char_ranges = outcome
                        .field_matches
                        .first()
                        .map(|fm| fm.char_ranges.clone())
                        .unwrap_or_default();
                    TagSuggestionMatch {
                        index,
                        label: label.clone(),
                        score: outcome.score,
                        char_ranges,
                    }
                })
            })
            .collect();
        matched.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
        matched
    }

    pub fn step_suggestion(&mut self, desc: &TagInputDesc, delta: isize) -> bool {
        let suggestions = self.filtered_suggestions(desc);
        if suggestions.is_empty() {
            self.highlighted_suggestion = None;
            return false;
        }
        let len = suggestions.len() as isize;
        let next = match self.highlighted_suggestion {
            Some(cur) if cur < suggestions.len() => (cur as isize + delta).rem_euclid(len) as usize,
            _ if delta >= 0 => 0,
            _ => suggestions.len() - 1,
        };
        let changed = self.highlighted_suggestion != Some(next);
        self.highlighted_suggestion = Some(next);
        changed
    }

    pub fn commit_highlighted_suggestion(&mut self, desc: &TagInputDesc) -> bool {
        let Some(pos) = self.highlighted_suggestion else {
            return false;
        };
        let suggestions = self.filtered_suggestions(desc);
        let Some(chosen) = suggestions.get(pos) else {
            return false;
        };
        if !self.insert_tag(&chosen.label, desc) {
            return false;
        }
        self.input = TextEditState::new();
        self.highlighted_suggestion = None;
        true
    }

    #[must_use]
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    #[must_use]
    pub fn input(&self) -> &TextEditState {
        &self.input
    }

    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn set_input(&mut self, text: impl Into<String>) {
        self.input = TextEditState::with_text(text);
    }

    pub fn insert_tag(&mut self, text: &str, desc: &TagInputDesc) -> bool {
        let tag = text.trim();
        if tag.is_empty()
            || tag.len() > desc.max_tag_bytes
            || self.tags.iter().any(|existing| existing == tag)
            || self.tags.len() >= desc.max_tags
        {
            return false;
        }
        self.tags.push(tag.to_owned());
        true
    }

    pub fn commit_input(&mut self, desc: &TagInputDesc) -> bool {
        let text = self.input.text().to_owned();
        if !self.insert_tag(&text, desc) {
            return false;
        }
        self.input = TextEditState::new();
        true
    }

    pub fn delete_tag(&mut self, index: usize) -> bool {
        if index >= self.tags.len() {
            return false;
        }
        self.tags.remove(index);
        self.selected = match self.selected {
            Some(selected) if selected > index => Some(selected - 1),
            Some(selected) if selected == index => {
                if self.tags.is_empty() {
                    None
                } else {
                    Some(index.min(self.tags.len() - 1))
                }
            }
            other => other,
        };
        true
    }

    pub fn select_step(&mut self, delta: isize) -> bool {
        if self.tags.is_empty() {
            return false;
        }
        let current = self.selected.map_or(0, |index| index as isize);
        let next = (current + delta).clamp(0, self.tags.len() as isize - 1);
        let changed = self.selected != Some(next as usize);
        self.selected = Some(next as usize);
        changed
    }

    pub fn on_text_input(
        &mut self,
        desc: &TagInputDesc,
        event: &TextInputEvent,
    ) -> TagInputOutcome {
        if desc.disabled {
            return TagInputOutcome::default();
        }
        let mut editor = TextInputDesc::new(desc.rect);
        editor.label = desc.label.clone();
        editor.max_bytes = desc.max_tag_bytes;
        let outcome = reduce_text_input(&editor, &mut self.input, event);
        let mut committed = Vec::new();
        let mut changed = outcome.changed;

        if let TextInputEvent::Insert(text) = event {
            if text.contains(',') || text.contains('\n') {
                let buffer = self.input.text().to_owned();
                for segment in buffer.split([',', '\n']) {
                    if self.insert_tag(segment, desc) {
                        committed.push(segment.trim().to_owned());
                        changed = true;
                    }
                }
                self.input = TextEditState::new();
            }
        }
        TagInputOutcome { changed, committed }
    }

    pub fn key(&mut self, desc: &TagInputDesc, key: TagKey) -> TagInputOutcome {
        match key {
            TagKey::Enter => {
                let before = self.tags.len();
                let changed = if self.commit_highlighted_suggestion(desc) {
                    true
                } else {
                    self.commit_input(desc)
                };
                let committed = if self.tags.len() > before {
                    self.tags.last().cloned().into_iter().collect()
                } else {
                    Vec::new()
                };
                TagInputOutcome { changed, committed }
            }
            TagKey::Backspace => {
                if self.input.text().is_empty() && self.tags.pop().is_some() {
                    self.selected = None;
                    return TagInputOutcome {
                        changed: true,
                        committed: Vec::new(),
                    };
                }
                TagInputOutcome::default()
            }
            TagKey::Previous => TagInputOutcome {
                changed: self.select_step(-1),
                committed: Vec::new(),
            },
            TagKey::Next => TagInputOutcome {
                changed: self.select_step(1),
                committed: Vec::new(),
            },
        }
    }
}

impl Default for TagInputState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagLayout {
    pub chips: Vec<Rect>,
    pub close: Vec<Rect>,
    pub input: Rect,
    pub lines: usize,
}

#[must_use]
pub fn layout_tags(
    desc: &TagInputDesc,
    state: &TagInputState,
    measure: impl Fn(&str) -> f32,
) -> TagLayout {
    let content = desc.rect.inflate(-TAG_INSET);
    let mut x = content.origin.x;
    let mut y = content.origin.y;
    let mut chips = Vec::with_capacity(state.tags.len());
    let mut close = Vec::with_capacity(state.tags.len());
    let mut lines = 1usize;
    let row_end = content.max().x;

    for tag in &state.tags {
        let width =
            (measure(tag) + TAG_PADDING * 2.0 + TAG_CLOSE + TAG_CLOSE_RIGHT_INSET).max(TAG_HEIGHT);
        if x > content.origin.x && x + width > row_end {
            x = content.origin.x;
            y += TAG_HEIGHT + TAG_GAP;
            lines += 1;
        }
        let chip = Rect::new(x, y, width, TAG_HEIGHT);
        chips.push(chip);
        close.push(Rect::new(
            chip.max().x - TAG_CLOSE - TAG_CLOSE_RIGHT_INSET,
            chip.origin.y,
            TAG_CLOSE,
            chip.size.y,
        ));
        x = chip.max().x + TAG_GAP;
    }

    let remaining = (row_end - x).max(80.0);
    let input = Rect::new(x, y, remaining, TAG_HEIGHT);
    TagLayout {
        chips,
        close,
        input,
        lines,
    }
}

#[must_use]
pub fn emit_tag_input(
    node: u64,
    desc: &TagInputDesc,
    state: &TagInputState,
    control: ControlState,
    layout: &TagLayout,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    render_tag_input_with_blink(node, desc, state, control, layout, glyphs, true)
}

pub fn render_tag_input_with_blink(
    node: u64,
    desc: &TagInputDesc,
    state: &TagInputState,
    control: ControlState,
    layout: &TagLayout,
    glyphs: &mut [GlyphQuad],
    caret_blink_visible: bool,
) -> WidgetOutput {
    let rect = desc.rect;
    let mut primitives = Vec::with_capacity(6 + layout.chips.len() * 2 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    let fill = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else if control.phase == crate::PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let border = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(rect, TAG_RADIUS, fill, border, 1.0, 0.0, desc.z));

    let underline_inset = TAG_RADIUS.min(rect.size.x * 0.5);
    primitives.push(instance(
        Rect::new(
            rect.origin.x + underline_inset,
            rect.max().y - 1.0,
            (rect.size.x - underline_inset * 2.0).max(0.0),
            1.0,
        ),
        [0.0; 4],
        if control.focused && !control.disabled {
            Token::NONE
        } else {
            Token::CONTROL_STROKE_STRONG
        },
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        desc.z,
    ));

    primitives.push(focus_underline(
        rect,
        TAG_RADIUS,
        desc.z,
        if control.focused && !control.disabled {
            1.0
        } else {
            0.0
        },
    ));

    let close_ink = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    for (index, chip) in layout.chips.iter().enumerate() {
        let selected = state.selected == Some(index);
        primitives.push(outlined(
            *chip,
            TAG_RADIUS,
            Token::CARD_BG,
            if selected {
                Token::PRIMARY
            } else {
                Token::CONTROL_STROKE_SUBTLE
            },
            1.0,
            0.0,
            desc.z,
        ));
        if let Some(close) = layout.close.get(index) {
            let cx = close.center().x;
            let cy = close.center().y;
            let arm = 3.5;
            curve_stroke(
                [cx - arm, cy - arm],
                [cx + arm, cy + arm],
                1.0,
                close_ink,
                desc.z,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [cx + arm, cy - arm],
                [cx - arm, cy + arm],
                1.0,
                close_ink,
                desc.z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let mut caret = surface(
        Rect::new(
            layout.input.origin.x,
            layout.input.origin.y + 4.0,
            1.5,
            TAG_HEIGHT - 8.0,
        ),
        0.0,
        Token::TEXT_PRIMARY,
        desc.z,
    );
    caret.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        caret.depth_u16(),
        if state.input.text().is_empty()
            && control.focused
            && !control.disabled
            && caret_blink_visible
        {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(caret);

    let ink = if control.disabled {
        Token::TEXT_DISABLED
    } else if state.tags.is_empty() && state.input.text().is_empty() {
        Token::TEXT_SECONDARY
    } else {
        Token::TEXT_PRIMARY
    };
    emit_glyphs(glyphs, ink, desc.z, &mut primitives, &mut payloads);

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: [TAG_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Text)
    });
    let mut a11y = A11yNode::new(Role::Group, desc.label.clone(), rect)
        .clickable()
        .disabled(control.disabled);
    a11y.value = state.tags.join(", ");
    a11y.description = desc.placeholder.clone();

    let effective_disabled = control.disabled || desc.disabled;
    let text_input_mode = if !effective_disabled {
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [rect.origin.x, rect.origin.y, rect.size.x, rect.size.y],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !effective_disabled,
        text_input_mode,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> TagInputDesc {
        TagInputDesc::new(Rect::new(10.0, 10.0, 300.0, 80.0))
    }

    #[test]
    fn chips_are_trimmed_and_deduplicated() {
        let desc = desc();
        let mut state = TagInputState::new();
        assert!(state.insert_tag("  rust ", &desc));
        assert_eq!(state.tags(), ["rust"]);
        assert!(!state.insert_tag("rust", &desc));
        assert!(!state.insert_tag("   ", &desc));
        assert_eq!(state.tags().len(), 1);
    }

    #[test]
    fn limits_are_enforced() {
        let mut desc = desc();
        desc.max_tags = 3;
        desc.max_tag_bytes = 4;
        let mut state = TagInputState::new();
        assert!(state.insert_tag("one", &desc));
        assert!(state.insert_tag("two", &desc));
        assert!(state.insert_tag("four", &desc));
        assert!(!state.insert_tag("five", &desc), "max tags");
        assert!(!state.insert_tag("long", &desc));
        assert_eq!(state.tags().len(), 3);
    }

    #[test]
    fn committing_clears_the_editor() {
        let desc = desc();
        let mut state = TagInputState::new();
        state.set_input("hello");
        assert!(state.commit_input(&desc));
        assert_eq!(state.tags(), ["hello"]);
        assert!(state.input().text().is_empty());
    }

    #[test]
    fn a_comma_commits_every_segment() {
        let desc = desc();
        let mut state = TagInputState::new();
        let outcome = state.on_text_input(&desc, &TextInputEvent::Insert("a, b,c".into()));
        assert_eq!(outcome.committed, ["a", "b", "c"]);
        assert_eq!(state.tags(), ["a", "b", "c"]);
        assert!(state.input().text().is_empty());
    }

    #[test]
    fn backspace_on_an_empty_editor_pops_the_last_chip() {
        let desc = desc();
        let mut state = TagInputState::with_tags(["a".to_owned(), "b".to_owned()]);
        let outcome = state.key(&desc, TagKey::Backspace);
        assert!(outcome.changed);
        assert_eq!(state.tags(), ["a"]);
        assert!(state.key(&desc, TagKey::Backspace).changed);
        assert!(!state.key(&desc, TagKey::Backspace).changed);
    }

    #[test]
    fn deleting_a_chip_keeps_the_selection_valid() {
        let mut state = TagInputState::with_tags(["a".to_owned(), "b".to_owned(), "c".to_owned()]);
        state.select_step(1);
        state.select_step(1);
        assert_eq!(state.selected(), Some(2));
        assert!(state.delete_tag(1));
        assert_eq!(state.selected(), Some(1));
        assert!(!state.delete_tag(9));
    }

    #[test]
    fn chips_wrap_and_the_editor_takes_the_rest_of_the_row() {
        let desc = TagInputDesc::new(Rect::new(0.0, 0.0, 120.0, 100.0));
        let state =
            TagInputState::with_tags(["one".to_owned(), "two".to_owned(), "three".to_owned()]);
        let layout = layout_tags(&desc, &state, |tag| tag.len() as f32 * 8.0);
        assert_eq!(layout.chips.len(), 3);
        assert!(layout.lines >= 2);
        assert!(layout.chips[2].origin.y > layout.chips[0].origin.y);
        assert!(layout.input.origin.x >= 0.0);
        assert!(layout.input.size.x >= 80.0);
    }

    #[test]
    fn the_emitter_reports_a_group_with_the_chip_values() {
        let desc = desc();
        let state = TagInputState::with_tags(["rust".to_owned(), "gpu".to_owned()]);
        let layout = layout_tags(&desc, &state, |tag| tag.len() as f32 * 8.0);
        let output = emit_tag_input(11, &desc, &state, ControlState::default(), &layout, &mut []);
        let a11y = output.a11y.expect("reachable");
        assert_eq!(a11y.role, Role::Group);
        assert_eq!(a11y.value, "rust, gpu");
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Text))
        );
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let state = TagInputState::new();
        let layout = layout_tags(&desc, &state, |tag| tag.len() as f32 * 8.0);
        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let output = emit_tag_input(11, &desc, &state, control, &layout, &mut []);
                        counts.push(output.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn suggestions_filter_with_highlights_and_commit_on_enter() {
        let desc = desc().with_suggestions(["Rust", "TypeScript", "Python"]);
        let mut state = TagInputState::new();
        state.set_input("typ");
        let hits = state.filtered_suggestions(&desc);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].label, "TypeScript");
        assert!(!hits[0].char_ranges.is_empty());

        assert!(state.step_suggestion(&desc, 1));
        let outcome = state.key(&desc, TagKey::Enter);
        assert!(outcome.changed);
        assert_eq!(outcome.committed, ["TypeScript"]);
        assert_eq!(state.tags(), ["TypeScript"]);
        assert!(state.input().text().is_empty());
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_without_inset() {
        let d = desc();
        let state = TagInputState::new();
        let layout = layout_tags(&d, &state, |tag| tag.len() as f32 * 8.0);
        let out = emit_tag_input(11, &d, &state, ControlState::default(), &layout, &mut []);
        assert_eq!(out.primitives.len(), 4);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [TAG_RADIUS; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);
    }
}
