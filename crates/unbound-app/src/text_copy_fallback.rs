//! 不可选中文本与卡片的右键复制分层反查与内置菜单组合（ADR-0073）。
//!
//! 职责边界：
//! - 维护内置文本右键菜单稳定语义标识（`builtin.copy_text` / `builtin.select_all`）与能力分档；
//! - 在不改动 `CONTROL_LAYER` `HitRegion` 的前提下，基于 `unbound_a11y::Semantics` 实现
//!   「叶子裸文本 > 语义控件（排除 `"Card"`/`"Border"` 等纯占位名）> 容器直属非交互文本聚合」反查；
//! - 严格过滤密码/敏感字段、`copyable:false` 与空矩形，允许 `disabled: true` 只读文字复制；
//! - 经 [`MenuComposer`] 声明式装配 `Selectable`（复制+全选）与 `CopyOnly`（仅复制）两档菜单。

use accesskit::Role;
use unbound_a11y::{A11yNode, Semantics};
use unbound_devtools::DevToolsStrings;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{MenuComposer, MenuContribution, MenuItem, MenuSection};

/// 内置文本右键菜单「Cut」项稳定语义标识。
pub const BUILTIN_CUT_TEXT_MENU_ID: &str = "builtin.cut_text";
/// 内置文本右键菜单「Copy」项稳定语义标识（ADR-0073）。
pub const BUILTIN_COPY_TEXT_MENU_ID: &str = "builtin.copy_text";
/// 内置文本右键菜单「Paste」项稳定语义标识。
pub const BUILTIN_PASTE_TEXT_MENU_ID: &str = "builtin.paste_text";
/// 内置文本右键菜单「Select All」项稳定语义标识（ADR-0073）。
pub const BUILTIN_SELECT_ALL_MENU_ID: &str = "builtin.select_all";
/// `TextHitSpan::clip_idx` 表示无裁剪节点的哨兵值（与 `unbound_gpu::CLIP_NONE` 对齐）。
pub const TEXT_CLIP_NONE: u32 = u32::MAX;

/// 单帧内已绘制文本的连续 Arena 命中区间（稳态零 per-string 堆分配）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextHitSpan {
    /// 文本在逻辑坐标空间中的包围盒。
    pub rect: Rect,
    /// 绘制时的裁剪节点索引（`TEXT_CLIP_NONE` 表示无裁剪）。
    pub clip_idx: u32,
    /// 绘制深度 Z 序（数值越大越靠前）。
    pub z: u16,
    /// 在 `text_arena` 中的 UTF-8 字节起始偏移。
    pub start: usize,
    /// 在 `text_arena` 中的 UTF-8 字节结束偏移（开区间）。
    pub end: usize,
}

impl TextHitSpan {
    /// 返回该命中区间对应的 UTF-8 字节范围。
    #[must_use]
    pub const fn byte_range(&self) -> core::ops::Range<usize> {
        self.start..self.end
    }
}

/// 帧间复用容量的连续文本 Arena 快照（由 `UiCanvas` 产出并交还 `AppRuntime` 供右键复制反查）。
#[derive(Debug, Default, Clone)]
pub struct FrameTextArena {
    /// 连续存储的未截断 UTF-8 原文缓冲。
    pub text: String,
    /// 与 `text` 偏移一一对应的命中区间列表。
    pub spans: Vec<TextHitSpan>,
    /// 对应帧的裁剪节点逻辑 AABB 列表（`[min_x, min_y, max_x, max_y]`）。
    pub clip_aabbs: Vec<[f32; 4]>,
}

impl FrameTextArena {
    /// 创建空的文本 Arena 容器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            text: String::new(),
            spans: Vec::new(),
            clip_aabbs: Vec::new(),
        }
    }

    /// 清空当前帧内容但保留底层容量，维持稳态零堆分配。
    pub fn clear(&mut self) {
        self.text.clear();
        self.spans.clear();
        self.clip_aabbs.clear();
    }

    /// 取出文本与区间缓冲区供下一帧 `UiCanvas::with_text_arena_bufs` 复用。
    #[must_use]
    pub fn take_bufs(&mut self) -> (String, Vec<TextHitSpan>) {
        (
            core::mem::take(&mut self.text),
            core::mem::take(&mut self.spans),
        )
    }

    /// 接收本帧 `UiCanvas` 产出的连续文本 Arena 缓冲区与裁剪 AABB 列表（覆盖替换）。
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

    /// 在当前帧已有数据基础上共存追加文本 Arena 缓冲区，并对 `clip_idx` 做基址偏移重映射。
    ///
    /// 若当前 Arena 为空则直接接管输入缓冲以保持零拷贝快速路径；若非空则追加并重映射
    /// `start`/`end` 与 `clip_idx`，越界或溢出时降级为 `TEXT_CLIP_NONE`。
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

    /// 追加单条裁剪 AABB 并返回其索引（对尾部连续相同矩形做 O(1) 去重）。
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

    /// 追加单条未截断文本命中区间（与 `view.set_frame_text_arena` 共存，绝不清空覆盖）。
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

    /// 判断当前帧是否未记录任何文本命中区间。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// 按顶层 Z 序优先与裁剪可见性查询给定逻辑坐标命中的未截断文本原文。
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

/// 内置文本右键菜单语义分组。
const BUILTIN_TEXT_MENU_SECTION: MenuSection = MenuSection::new("builtin.text", 0);

/// 内置文本右键菜单能力分档。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltinTextContextMenuMode {
    /// 显式可编辑输入控件：显示剪切、复制、粘贴与全选。
    Editable,
    /// 既有 6 类可选中文本控件：显示复制与全选，维持选区优先复制。
    Selectable,
    /// 不可选中静态文本与卡片聚合：仅显示复制，隐藏无效的全选按钮。
    CopyOnly,
    /// 无可复制文本或命中敏感/禁复制节点时的系统组兜底：不含复制/全选，仅由 `emit_context_menu` 注入尾部系统组。
    SystemOnly,
}

/// 声明式装配内置文本右键菜单所需的上下文。
pub(crate) struct BuiltinTextMenuCtx<'a> {
    pub mode: BuiltinTextContextMenuMode,
    pub strings: &'a DevToolsStrings,
}

/// 经 ADR-0073 [`MenuComposer`] 装配内置文本右键菜单条目。
#[must_use]
pub(crate) fn compose_builtin_text_menu_items(
    mode: BuiltinTextContextMenuMode,
    strings: &DevToolsStrings,
) -> Vec<MenuItem> {
    if mode == BuiltinTextContextMenuMode::SystemOnly {
        return Vec::new();
    }
    let ctx = BuiltinTextMenuCtx { mode, strings };
    let mut composer = MenuComposer::<BuiltinTextMenuCtx<'_>>::new();
    composer.register_fn(|menu_ctx, out| match menu_ctx.mode {
        BuiltinTextContextMenuMode::Editable => {
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                0,
                MenuItem::action("Cut")
                    .with_id(BUILTIN_CUT_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+X"),
            ));
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                1,
                MenuItem::action(menu_ctx.strings.copy_text)
                    .with_id(BUILTIN_COPY_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+C"),
            ));
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                2,
                MenuItem::action("Paste")
                    .with_id(BUILTIN_PASTE_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+V"),
            ));
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                3,
                MenuItem::action(menu_ctx.strings.select_all)
                    .with_id(BUILTIN_SELECT_ALL_MENU_ID)
                    .with_shortcut("Ctrl+A"),
            ));
        }
        BuiltinTextContextMenuMode::Selectable => {
            out.push(MenuContribution::new(
                BUILTIN_TEXT_MENU_SECTION,
                0,
                MenuItem::action(menu_ctx.strings.copy_text)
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
                MenuItem::action(menu_ctx.strings.copy_text)
                    .with_id(BUILTIN_COPY_TEXT_MENU_ID)
                    .with_shortcut("Ctrl+C"),
            ));
        }
        BuiltinTextContextMenuMode::SystemOnly => {}
    });
    composer.compose(&ctx)
}

/// 判断语义标签是否为纯占位容器名（不应单独作为复制结果）。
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

/// 判断无障碍角色是否属于交互式控件（容器聚合时跳过，不跨层吞并按钮/输入框文案）。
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

/// 判断无障碍节点是否为叶子裸文本角色（`A11yNode::static_text` 映射到 `Role::Label`）。
#[must_use]
pub(crate) const fn is_leaf_text_role(role: Role) -> bool {
    matches!(role, Role::Label | Role::Paragraph)
}

/// 判断无障碍节点是否属于密码/敏感或显式禁止复制节点。
#[must_use]
pub(crate) fn is_sensitive_a11y_node(node: &A11yNode) -> bool {
    node.role == Role::PasswordInput
        || node
            .tags
            .iter()
            .any(|tag| tag == "password" || tag == "sensitive" || tag == "copyable:false")
}

/// 判断无障碍节点是否为展开项头部（仅聚合自身三字段，不递归展开区子项）。
#[must_use]
fn is_expander_node(node: &A11yNode) -> bool {
    node.expanded.is_some()
        || node
            .tags
            .iter()
            .any(|tag| tag == "settings-expander" || tag == "SettingsExpander")
}

/// 按 `label → description → value` 顺序以 `\n` 去重拼接非空字段。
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

/// 提取单个非占位语义节点自身的可复制文本。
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

/// 判断节点几何是否非空且包含给定锚点。
#[inline]
fn node_contains_anchor(node: &A11yNode, pos: Vec2) -> bool {
    node.bounds.size.x > 0.0 && node.bounds.size.y > 0.0 && node.bounds.contains_point(pos)
}

/// 聚合容器直属非交互子节点文本（仅 1 层，不跨层吞并按钮/输入框等交互子控件）。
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

/// 在给定锚点与命中节点键上执行分层几何反查（仅覆盖优先级 2–4，优先级 1 由调用方先行判断）。
///
/// 优先级：
/// 1. 叶子裸文本（`Label` / `StaticText` / `Paragraph`）；
/// 2. 语义控件/节点（排除 `"Card"` / `"Border"` 等纯占位名；`SettingsExpander` 仅聚头部三字段）；
/// 3. 容器直属非交互文本聚合（1 层，不吞并交互子控件）。
#[must_use]
pub(crate) fn resolve_a11y_copy_text(
    semantics: &Semantics,
    start_key: u64,
    pos: Vec2,
) -> Option<(u64, String)> {
    // 若直接命中的节点自身是敏感节点，禁止向其复制或穿透泄露。
    if let Some(hit) = semantics.get(start_key) {
        if is_sensitive_a11y_node(hit) {
            return None;
        }
    }

    // 优先检查命中的叶子裸文本及其子节点（允许右键落在包裹容器内但点在裸文本上）。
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

    // 回退至命中节点自身及祖先链：先语义控件三字段，再容器直属非交互文本聚合。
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
        let en = DevToolsStrings::for_locale(Locale::EnUs);
        let zh = DevToolsStrings::for_locale(Locale::ZhCn);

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
        assert_eq!(copy_only_zh[0].label, "复制"); // lang-ok: zh-CN DevToolsStrings assertion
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

        // 点击卡片空白区时，仅聚合直属非交互文本，不吞并 Button。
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
        let en = DevToolsStrings::for_locale(Locale::EnUs);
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
        // 相同 clip 尾部 O(1) 去重不重复扩容。
        assert_eq!(arena.push_clip_aabb([0.0, 100.0, 200.0, 140.0]), clip_idx);
        assert_eq!(arena.clip_aabbs.len(), 3);
    }
}
