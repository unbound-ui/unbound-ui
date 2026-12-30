use accesskit::Role;
use unbound_a11y::{A11yNode, Semantics};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{MenuComposer, MenuContribution, MenuItem, MenuSection};

use crate::i18n::TextContextMenuStrings;

pub const BUILTIN_CUT_TEXT_MENU_ID: &str = "builtin.cut_text";
pub const BUILTIN_COPY_TEXT_MENU_ID: &str = "builtin.copy_text";
pub const BUILTIN_PASTE_TEXT_MENU_ID: &str = "builtin.paste_text";
pub const BUILTIN_SELECT_ALL_MENU_ID: &str = "builtin.select_all";
pub const TEXT_CLIP_NONE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextHitSpan {
    pub rect: Rect,
    pub clip_idx: u32,
    pub z: u16,
    pub start: usize,
    pub end: usize,
}

impl TextHitSpan {
    #[must_use]
    pub const fn byte_range(&self) -> core::ops::Range<usize> {
        self.start..self.end
    }
}

#[derive(Debug, Default, Clone)]
pub struct FrameTextArena {
    pub text: String,
    pub spans: Vec<TextHitSpan>,
    pub clip_aabbs: Vec<[f32; 4]>,
}

impl FrameTextArena {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            text: String::new(),
            spans: Vec::new(),
            clip_aabbs: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.spans.clear();
        self.clip_aabbs.clear();
    }

    #[must_use]
    pub fn take_bufs(&mut self) -> (String, Vec<TextHitSpan>) {
        (
            core::mem::take(&mut self.text),
            core::mem::take(&mut self.spans),
        )
    }

    pub fn replace_from_bufs(
        &mut self,
        text: String,
        spans: Vec<TextHitSpan>,
        clip_aabbs: Vec<[f32; 4]>,
    ) {
        self.text = text;
        self.spans = spans;
        self.clip_aabbs = clip_aabbs;
    }

    pub fn extend_from_bufs(
        &mut self,
        text: String,
        spans: Vec<TextHitSpan>,
        clip_aabbs: Vec<[f32; 4]>,
    ) {
        if self.text.is_empty() && self.spans.is_empty() && self.clip_aabbs.is_empty() {
            self.replace_from_bufs(text, spans, clip_aabbs);
            return;
        }
        let text_base = self.text.len();
        let clip_base = u32::try_from(self.clip_aabbs.len()).unwrap_or(u32::MAX);
        self.text.push_str(&text);
        self.clip_aabbs.extend(clip_aabbs);
        let clip_len = self.clip_aabbs.len();
        self.spans.reserve(spans.len());
        for mut span in spans {
            span.start = span.start.saturating_add(text_base);
            span.end = span.end.saturating_add(text_base);
            if span.clip_idx != TEXT_CLIP_NONE {
                let remapped = span.clip_idx.saturating_add(clip_base);
                span.clip_idx = if remapped != TEXT_CLIP_NONE && (remapped as usize) < clip_len {
                    remapped
                } else {
                    TEXT_CLIP_NONE
                };
            }
            self.spans.push(span);
        }
    }

    pub fn push_clip_aabb(&mut self, aabb: [f32; 4]) -> u32 {
        if let Some(last) = self.clip_aabbs.last()
            && *last == aabb
            && let Some(last_idx) = self.clip_aabbs.len().checked_sub(1)
            && let Ok(idx) = u32::try_from(last_idx)
        {
            return idx;
        }
        let Ok(idx) = u32::try_from(self.clip_aabbs.len()) else {
            return TEXT_CLIP_NONE;
        };
        if idx == TEXT_CLIP_NONE {
            return TEXT_CLIP_NONE;
        }
        self.clip_aabbs.push(aabb);
        idx
    }

    pub fn push_span(&mut self, rect: Rect, clip_idx: u32, z: u16, text: &str) {
        if text.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let safe_clip_idx =
            if clip_idx != TEXT_CLIP_NONE && (clip_idx as usize) < self.clip_aabbs.len() {
                clip_idx
            } else {
                TEXT_CLIP_NONE
            };
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        self.spans.push(TextHitSpan {
            rect,
            clip_idx: safe_clip_idx,
            z,
            start,
            end,
        });
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    #[must_use]
    pub fn hit_test(&self, pos: Vec2) -> Option<&str> {
        let mut best: Option<&TextHitSpan> = None;
        for span in &self.spans {
            if !span.rect.contains_point(pos) {
                continue;
            }
            if span.clip_idx != TEXT_CLIP_NONE {
                if let Some(&[min_x, min_y, max_x, max_y]) =
                    self.clip_aabbs.get(span.clip_idx as usize)
                {
                    if pos.x < min_x || pos.x > max_x || pos.y < min_y || pos.y > max_y {
                        continue;
                    }
                    let rect_max = span.rect.max();
                    if rect_max.x <= min_x
                        || span.rect.origin.x >= max_x
                        || rect_max.y <= min_y
                        || span.rect.origin.y >= max_y
                    {
                        continue;
                    }
                }
            }
            let replace = match best {
                None => true,
                Some(prev) => span.z >= prev.z,
            };
            if replace {
                best = Some(span);
            }
        }
        best.and_then(|span| self.text.get(span.start..span.end))
    }
}

const BUILTIN_TEXT_MENU_SECTION: MenuSection = MenuSection::new("builtin.text", 0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltinTextContextMenuMode {
    Editable,
    Selectable,
    CopyOnly,
    SystemOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditableTextMenuState {
    pub read_only: bool,
    pub password: bool,
    pub has_selection: bool,
    pub has_text: bool,
    pub has_clipboard_text: bool,
}

impl EditableTextMenuState {
    #[must_use]
    pub const fn default_editable() -> Self {
        Self {
            read_only: false,
            password: false,
            has_selection: true,
            has_text: true,
            has_clipboard_text: true,
        }
    }

    #[must_use]
    pub const fn can_cut(self) -> bool {
        !self.read_only && !self.password && self.has_selection
    }

    #[must_use]
    pub const fn can_copy(self) -> bool {
        !self.password && self.has_selection
    }

    #[must_use]
    pub const fn can_paste(self) -> bool {
        !self.read_only && self.has_clipboard_text
    }

    #[must_use]
    pub const fn can_select_all(self) -> bool {
        self.has_text
    }
}

pub(crate) struct BuiltinTextMenuCtx<'a> {
    pub mode: BuiltinTextContextMenuMode,
    pub editable_state: EditableTextMenuState,
    pub strings: &'a TextContextMenuStrings,
}

#[must_use]
pub fn compose_editable_text_menu_items(
    editable_state: EditableTextMenuState,
    strings: &TextContextMenuStrings,
) -> Vec<MenuItem> {
    compose_builtin_text_menu_items_with_state(
        BuiltinTextContextMenuMode::Editable,
        editable_state,
        strings,
    )
}

#[must_use]
pub(crate) fn compose_builtin_text_menu_items(
    mode: BuiltinTextContextMenuMode,
    strings: &TextContextMenuStrings,
) -> Vec<MenuItem> {
    compose_builtin_text_menu_items_with_state(
        mode,
        EditableTextMenuState::default_editable(),
        strings,
    )
}

#[must_use]
pub(crate) fn compose_builtin_text_menu_items_with_state(
    mode: BuiltinTextContextMenuMode,
    editable_state: EditableTextMenuState,
    strings: &TextContextMenuStrings,
) -> Vec<MenuItem> {
    if mode == BuiltinTextContextMenuMode::SystemOnly {
        return Vec::new();
    }
    let ctx = BuiltinTextMenuCtx {
        mode,
        editable_state,
        strings,
    };
    let mut composer = MenuComposer::<BuiltinTextMenuCtx<'_>>::new();
    composer.register_fn(|menu_ctx, out| match menu_ctx.mode {
        BuiltinTextContextMenuMode::Editable => {
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                0,
                MenuItem::action(menu_ctx.strings.cut)
                    .with_id(BUILTIN_CUT_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+X")
                    .with_disabled(!menu_ctx.editable_state.can_cut()),
            ));
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                1,
                MenuItem::action(menu_ctx.strings.copy)
                    .with_id(BUILTIN_COPY_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+C")
                    .with_disabled(!menu_ctx.editable_state.can_copy()),
            ));
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                2,
                MenuItem::action(menu_ctx.strings.paste)
                    .with_id(BUILTIN_PASTE_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+V")
                    .with_disabled(!menu_ctx.editable_state.can_paste()),
            ));
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                3,
                MenuItem::action(menu_ctx.strings.select_all)
                    .with_id(BUILTIN_SELECT_ALL_MENU_ID)
                    .with_shortcut("Ctrl+A")
                    .with_disabled(!menu_ctx.editable_state.can_select_all()),
            ));
        }
        BuiltinTextContextMenuMode::Selectable => {
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                0,
                MenuItem::action(menu_ctx.strings.copy)
                    .with_id(BUILTIN_COPY_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+C"),
            ));
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                1,
                MenuItem::action(menu_ctx.strings.select_all)
                    .with_id(BUILTIN_SELECT_ALL_MENU_ID)
                    .with_shortcut("Ctrl+A"),
            ));
        }
        BuiltinTextContextMenuMode::CopyOnly => {
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                0,
                MenuItem::action(menu_ctx.strings.copy)
                    .with_id(BUILTIN_COPY_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+C"),
            ));
        }
        BuiltinTextContextMenuMode::SystemOnly => {}
    });
    composer.compose(&ctx)
}

#[must_use]
pub(crate) fn is_placeholder_semantic_label(label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return true;
    }
    matches!(
        trimmed,
        "Card"
            | "Border"
            | "Container"
            | "Group"
            | "Panel"
            | "Region"
            | "Stack"
            | "Row"
            | "Column"
            | "Box"
            | "Root"
            | "Window"
            | "ScrollView"
    )
}

#[must_use]
pub(crate) const fn is_interactive_role(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::TextInput
            | Role::PasswordInput
            | Role::SearchInput
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::ComboBox
            | Role::Slider
            | Role::MenuItem
            | Role::Tab
            | Role::Link
            | Role::ListBox
            | Role::ListBoxOption
            | Role::TreeItem
            | Role::SpinButton
    )
}

#[must_use]
pub(crate) const fn is_leaf_text_role(role: Role) -> bool {
    matches!(role, Role::Label | Role::Paragraph)
}

#[must_use]
pub(crate) fn is_sensitive_a11y_node(node: &A11yNode) -> bool {
    node.role == Role::PasswordInput
        || node
            .tags
            .iter()
            .any(|tag| tag == "password" || tag == "sensitive" || tag == "copyable:false")
}

#[must_use]
fn is_expander_node(node: &A11yNode) -> bool {
    node.expanded.is_some()
        || node
            .tags
            .iter()
            .any(|tag| tag == "settings-expander" || tag == "SettingsExpander")
}

#[must_use]
pub(crate) fn join_unique_fields(label: &str, description: &str, value: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::with_capacity(3);
    for raw in [label, description, value] {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !parts.contains(&trimmed) {
            parts.push(trimmed);
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

#[must_use]
fn node_own_copy_text(node: &A11yNode) -> Option<String> {
    if is_sensitive_a11y_node(node) {
        return None;
    }
    let label = if is_placeholder_semantic_label(&node.label) {
        ""
    } else {
        node.label.as_str()
    };
    join_unique_fields(label, &node.description, &node.value)
}

#[inline]
fn node_contains_anchor(node: &A11yNode, pos: Vec2) -> bool {
    node.bounds.size.x > 0.0 && node.bounds.size.y > 0.0 && node.bounds.contains_point(pos)
}

#[must_use]
fn aggregate_direct_non_interactive_text(
    semantics: &Semantics,
    container_id: u64,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for &child_id in semantics.children_of(container_id) {
        let Some(child) = semantics.get(child_id) else {
            continue;
        };
        if is_sensitive_a11y_node(child) || is_interactive_role(child.role) {
            continue;
        }
        let Some(text) = node_own_copy_text(child) else {
            continue;
        };
        for line in text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !parts.iter().any(|existing| existing == trimmed) {
                parts.push(trimmed.to_owned());
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

#[must_use]
pub(crate) fn resolve_a11y_copy_text(
    semantics: &Semantics,
    start_key: u64,
    pos: Vec2,
) -> Option<(u64, String)> {
    if let Some(hit) = semantics.get(start_key) {
        if is_sensitive_a11y_node(hit) {
            return None;
        }
    }

    let mut best_leaf: Option<(u64, i32, f32, String)> = None;
    let mut candidates = vec![start_key];
    candidates.extend_from_slice(semantics.children_of(start_key));
    for id in candidates {
        let Some(node) = semantics.get(id) else {
            continue;
        };
        if !is_leaf_text_role(node.role) || !node_contains_anchor(node, pos) {
            continue;
        }
        let Some(text) = node_own_copy_text(node) else {
            continue;
        };
        let area = node.bounds.size.x * node.bounds.size.y;
        let replace = match &best_leaf {
            None => true,
            Some((_, prev_z, prev_area, _)) => {
                node.z_index > *prev_z || (node.z_index == *prev_z && area < *prev_area)
            }
        };
        if replace {
            best_leaf = Some((id, node.z_index, area, text));
        }
    }
    if let Some((id, _, _, text)) = best_leaf {
        return Some((id, text));
    }

    let mut cur = Some(start_key);
    let mut depth = 0usize;
    while let Some(id) = cur {
        if depth >= 32 {
            break;
        }
        depth += 1;
        let Some(node) = semantics.get(id) else {
            break;
        };
        if is_sensitive_a11y_node(node) {
            return None;
        }
        if is_expander_node(node) {
            if let Some(text) = node_own_copy_text(node) {
                return Some((id, text));
            }
            break;
        }
        if let Some(text) = node_own_copy_text(node) {
            return Some((id, text));
        }
        if let Some(agg) = aggregate_direct_non_interactive_text(semantics, id) {
            return Some((id, agg));
        }
        cur = semantics.parent_of(id);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_i18n::Locale;
    use unbound_math::Rect;

    #[test]
    fn join_unique_fields_preserves_order_and_deduplicates() {
        assert_eq!(
            join_unique_fields("Theme", "Choose app theme", "Dark").as_deref(),
            Some("Theme\nChoose app theme\nDark")
        );
        assert_eq!(
            join_unique_fields("Theme", "Theme", "  ").as_deref(),
            Some("Theme")
        );
        assert_eq!(join_unique_fields("", "  ", ""), None);
    }

    #[test]
    fn compose_builtin_text_menu_respects_mode_and_locale() {
        let en = crate::i18n::text_context_menu_strings(Locale::EnUs);
        let zh = crate::i18n::text_context_menu_strings(Locale::ZhCn);

        let selectable =
            compose_builtin_text_menu_items(BuiltinTextContextMenuMode::Selectable, &en);
        assert_eq!(selectable.len(), 2);
        assert_eq!(
            selectable[0]
                .id
                .as_ref()
                .map(unbound_widgets::MenuItemId::as_str),
            Some(BUILTIN_COPY_TEXT_MENU_ID)
        );
        assert_eq!(selectable[0].label, "Copy");
        assert_eq!(
            selectable[1]
                .id
                .as_ref()
                .map(unbound_widgets::MenuItemId::as_str),
            Some(BUILTIN_SELECT_ALL_MENU_ID)
        );
        assert_eq!(selectable[1].label, "Select All");

        let copy_only_zh =
            compose_builtin_text_menu_items(BuiltinTextContextMenuMode::CopyOnly, &zh);
        assert_eq!(copy_only_zh.len(), 1);
        assert_eq!(
            copy_only_zh[0]
                .id
                .as_ref()
                .map(unbound_widgets::MenuItemId::as_str),
            Some(BUILTIN_COPY_TEXT_MENU_ID)
        );
        assert_eq!(copy_only_zh[0].label, "复制");
    }

    #[test]
    fn compose_editable_text_menu_covers_all_seven_locales_without_english_leak() {
        let en = crate::i18n::text_context_menu_strings(Locale::EnUs);
        let locales = [
            Locale::EnUs,
            Locale::ZhCn,
            Locale::ZhTw,
            Locale::JaJp,
            Locale::KoKr,
            Locale::DeDe,
            Locale::FrFr,
        ];
        for locale in locales {
            let strings = crate::i18n::text_context_menu_strings(locale);
            let items =
                compose_builtin_text_menu_items(BuiltinTextContextMenuMode::Editable, &strings);
            assert_eq!(items.len(), 4);
            assert_eq!(
                items[0]
                    .id
                    .as_ref()
                    .map(unbound_widgets::MenuItemId::as_str),
                Some(BUILTIN_CUT_TEXT_MENU_ID)
            );
            assert_eq!(
                items[1]
                    .id
                    .as_ref()
                    .map(unbound_widgets::MenuItemId::as_str),
                Some(BUILTIN_COPY_TEXT_MENU_ID)
            );
            assert_eq!(
                items[2]
                    .id
                    .as_ref()
                    .map(unbound_widgets::MenuItemId::as_str),
                Some(BUILTIN_PASTE_TEXT_MENU_ID)
            );
            assert_eq!(
                items[3]
                    .id
                    .as_ref()
                    .map(unbound_widgets::MenuItemId::as_str),
                Some(BUILTIN_SELECT_ALL_MENU_ID)
            );
            assert_eq!(items[0].label, strings.cut);
            assert_eq!(items[1].label, strings.copy);
            assert_eq!(items[2].label, strings.paste);
            assert_eq!(items[3].label, strings.select_all);
            if locale != Locale::EnUs {
                assert_ne!(items[0].label, en.cut, "{locale:?} leaked English Cut");
                assert_ne!(items[2].label, en.paste, "{locale:?} leaked English Paste");
            }
        }
    }

    #[test]
    fn compose_editable_text_menu_enforces_state_enablement_matrix() {
        let strings = crate::i18n::text_context_menu_strings(Locale::EnUs);

        let full = compose_editable_text_menu_items(
            EditableTextMenuState {
                read_only: false,
                password: false,
                has_selection: true,
                has_text: true,
                has_clipboard_text: true,
            },
            &strings,
        );
        assert!(full.iter().all(|item| !item.disabled));

        let read_only = compose_editable_text_menu_items(
            EditableTextMenuState {
                read_only: true,
                password: false,
                has_selection: true,
                has_text: true,
                has_clipboard_text: true,
            },
            &strings,
        );
        assert!(read_only[0].disabled, "Cut must be disabled when read_only");
        assert!(!read_only[1].disabled, "Copy stays enabled when read_only");
        assert!(
            read_only[2].disabled,
            "Paste must be disabled when read_only"
        );
        assert!(
            !read_only[3].disabled,
            "Select All stays enabled when read_only with text"
        );

        let password = compose_editable_text_menu_items(
            EditableTextMenuState {
                read_only: false,
                password: true,
                has_selection: true,
                has_text: true,
                has_clipboard_text: true,
            },
            &strings,
        );
        assert!(password[0].disabled, "Cut must be disabled for password");
        assert!(password[1].disabled, "Copy must be disabled for password");
        assert!(
            !password[2].disabled,
            "Paste stays enabled for password with clipboard"
        );
        assert!(
            !password[3].disabled,
            "Select All stays enabled for password with text"
        );

        let empty_and_no_clipboard = compose_editable_text_menu_items(
            EditableTextMenuState {
                read_only: false,
                password: false,
                has_selection: false,
                has_text: false,
                has_clipboard_text: false,
            },
            &strings,
        );
        assert!(empty_and_no_clipboard.iter().all(|item| item.disabled));
    }

    #[test]
    fn leaf_text_beats_parent_card_and_disabled_is_copyable() {
        let mut sem = Semantics::new(1);
        let card = A11yNode::new(Role::Group, "Card", Rect::new(0.0, 0.0, 300.0, 100.0));
        let leaf = A11yNode::static_text("Exact leaf text", Rect::new(10.0, 10.0, 120.0, 24.0))
            .disabled(true);
        let other = A11yNode::static_text("Sibling text", Rect::new(10.0, 40.0, 120.0, 24.0));
        sem.upsert(10, card);
        sem.upsert(11, leaf);
        sem.upsert(12, other);
        sem.set_children(10, &[11, 12]);

        let hit = resolve_a11y_copy_text(&sem, 10, Vec2::new(20.0, 20.0));
        assert_eq!(hit, Some((11, "Exact leaf text".to_owned())));
    }

    #[test]
    fn card_aggregates_only_direct_non_interactive_text() {
        let mut sem = Semantics::new(1);
        let card = A11yNode::new(Role::Group, "Card", Rect::new(0.0, 0.0, 300.0, 100.0));
        let title = A11yNode::static_text("Update channel", Rect::new(10.0, 10.0, 140.0, 20.0));
        let desc =
            A11yNode::static_text("Receive beta releases", Rect::new(10.0, 32.0, 180.0, 20.0));
        let btn = A11yNode::new(
            Role::Button,
            "Check now",
            Rect::new(200.0, 20.0, 80.0, 30.0),
        );
        sem.upsert(20, card);
        sem.upsert(21, title);
        sem.upsert(22, desc);
        sem.upsert(23, btn);
        sem.set_children(20, &[21, 22, 23]);

        let hit = resolve_a11y_copy_text(&sem, 20, Vec2::new(190.0, 80.0));
        assert_eq!(
            hit,
            Some((20, "Update channel\nReceive beta releases".to_owned()))
        );
    }

    #[test]
    fn settings_expander_aggregates_header_three_fields_only() {
        let mut sem = Semantics::new(1);
        let expander = A11yNode::new(Role::Button, "Proxy", Rect::new(0.0, 0.0, 400.0, 60.0))
            .with_description("Configure HTTP proxy")
            .with_value("Enabled")
            .expanded(true);
        let body_child =
            A11yNode::static_text("Expanded body detail", Rect::new(20.0, 70.0, 200.0, 20.0));
        sem.upsert(30, expander);
        sem.upsert(31, body_child);
        sem.set_children(30, &[31]);

        let hit = resolve_a11y_copy_text(&sem, 30, Vec2::new(100.0, 20.0));
        assert_eq!(
            hit,
            Some((30, "Proxy\nConfigure HTTP proxy\nEnabled".to_owned()))
        );
    }

    #[test]
    fn sensitive_password_and_non_copyable_nodes_are_skipped() {
        let mut sem = Semantics::new(1);
        let pwd = A11yNode::new(
            Role::PasswordInput,
            "Password",
            Rect::new(0.0, 0.0, 200.0, 30.0),
        )
        .with_value("secret");
        let no_copy = A11yNode::static_text("Protected notice", Rect::new(0.0, 40.0, 200.0, 30.0))
            .with_tag("copyable:false");
        sem.upsert(40, pwd);
        sem.upsert(41, no_copy);

        assert_eq!(
            resolve_a11y_copy_text(&sem, 40, Vec2::new(10.0, 10.0)),
            None
        );
        assert_eq!(
            resolve_a11y_copy_text(&sem, 41, Vec2::new(10.0, 50.0)),
            None
        );
    }

    #[test]
    fn compose_builtin_text_menu_system_only_is_empty() {
        let en = crate::i18n::text_context_menu_strings(Locale::EnUs);
        assert!(
            compose_builtin_text_menu_items(BuiltinTextContextMenuMode::SystemOnly, &en).is_empty()
        );
    }

    #[test]
    fn frame_text_arena_extend_and_push_span_coexist_with_remapped_clips() {
        let mut arena = FrameTextArena::new();
        arena.extend_from_bufs(
            "CanvasText".to_owned(),
            vec![TextHitSpan {
                rect: Rect::new(10.0, 10.0, 100.0, 20.0),
                clip_idx: 0,
                z: 5,
                start: 0,
                end: "CanvasText".len(),
            }],
            vec![[0.0, 0.0, 120.0, 40.0]],
        );
        arena.extend_from_bufs(
            "SecondCanvas".to_owned(),
            vec![TextHitSpan {
                rect: Rect::new(10.0, 60.0, 100.0, 20.0),
                clip_idx: 0,
                z: 5,
                start: 0,
                end: "SecondCanvas".len(),
            }],
            vec![[0.0, 50.0, 120.0, 90.0]],
        );
        let clip_idx = arena.push_clip_aabb([0.0, 100.0, 200.0, 140.0]);
        arena.push_span(
            Rect::new(10.0, 110.0, 120.0, 20.0),
            clip_idx,
            6,
            "EmittedInline",
        );

        assert_eq!(arena.clip_aabbs.len(), 3);
        assert_eq!(arena.spans.len(), 3);
        assert_eq!(arena.spans[0].clip_idx, 0);
        assert_eq!(arena.spans[1].clip_idx, 1);
        assert_eq!(arena.spans[2].clip_idx, 2);
        assert_eq!(arena.hit_test(Vec2::new(20.0, 20.0)), Some("CanvasText"));
        assert_eq!(arena.hit_test(Vec2::new(20.0, 70.0)), Some("SecondCanvas"));
        assert_eq!(
            arena.hit_test(Vec2::new(20.0, 120.0)),
            Some("EmittedInline")
        );
        assert_eq!(arena.push_clip_aabb([0.0, 100.0, 200.0, 140.0]), clip_idx);
        assert_eq!(arena.clip_aabbs.len(), 3);
    }
}
