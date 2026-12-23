//! 命令面板（CommandPalette）：基于 [`SearchBoxState`] 与 [`SearchMatcher`] 的带排序命令搜索面板。
//!
//! 排序是 `(query, command, recency)` 的纯函数，支持中文、全拼、双拼、多词 `AND` 与连接符容错，
//! 并返回每条命令标题的高亮字符区间；`recency` 仅作为匹配平局加权，绝不会提升不匹配项。

use accesskit::Role;
use rustc_hash::FxHashMap;
use unbound_a11y::A11yNode;
use unbound_input::{
    parse_shortcut_str, CommandId, CommandMeta, CommandRegistry, CursorKind, EffectiveBinding,
    HitRegion, InputSequence, KeyDisplayDialect, KeymapOverrides, Shape, ShortcutDisplaySpec,
};
use unbound_math::Rect;
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::kbd::{KbdSize, KbdVariant};
use crate::menu::{arbitrate_row_shortcut_aligned, measure_shortcut_column_width};
use crate::primitive::{glyphs, outlined, surface};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::search_box::SearchBoxState;
use crate::shortcut_hint::emit_shortcut_hint;
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;
use crate::text_input::{
    focus_underline, reduce_text_input, TextEditState, TextInputDesc, TextInputEvent,
    TextInputOutcome,
};
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 默认行高。对齐 WinUI `MenuFlyoutThemeMinHeight = 32`（建议行与菜单行同档）。
pub const COMMAND_ROW: f32 = 32.0;

/// 搜索框高度。对齐 WinUI `TextControlThemeMinHeight = 32`（AutoSuggestBox / TextBox）。
pub const COMMAND_INPUT: f32 = 32.0;

/// 无匹配结果时的最小空态内容区高度（避免面板缩成孤立的 32px 输入框）。
pub const COMMAND_EMPTY_STATE_HEIGHT: f32 = 48.0;

/// 无匹配结果且携带空态双操作按钮时的推荐空态内容区高度。
pub const COMMAND_EMPTY_WITH_ACTIONS_HEIGHT: f32 = 96.0;

/// 命令分组头行高（逻辑像素）。
pub const COMMAND_GROUP_HEADER_HEIGHT: f32 = 24.0;

/// 空态主动作（清空筛选）稳定命中标识。
pub const COMMAND_PALETTE_EMPTY_PRIMARY_ACTION_ID: u64 = 0x4350_454D_5054_5901;

/// 空态次动作（打开快捷键/重置引导）稳定命中标识。
pub const COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID: u64 = 0x4350_454D_5054_5902;

/// 推导空态主动作按钮的稳定子控件节点键。
#[must_use]
pub const fn command_palette_empty_primary_node(panel_key: u64) -> u64 {
    panel_key.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ COMMAND_PALETTE_EMPTY_PRIMARY_ACTION_ID
}

/// 推导空态次动作按钮的稳定子控件节点键。
#[must_use]
pub const fn command_palette_empty_secondary_node(panel_key: u64) -> u64 {
    panel_key.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID
}

/// 命令面板列表可视化行条目（区分非交互分组头与可导航命令项）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandPaletteDisplayRow {
    /// 非交互分组头（`↑/↓` 键盘导航自动跳过）。
    GroupHeader {
        /// 分组显示标题。
        label: String,
        /// 该分组下的命令条目数。
        count: usize,
    },
    /// 可导航命令项。
    Command {
        /// 在 `CommandPaletteState::commands` 中的下标。
        command_index: usize,
        /// 在 `CommandPaletteState::results()` 中的顺序下标（对应 `state.selected`）。
        result_index: usize,
    },
}

/// 面板（浮层）圆角。对齐 WinUI `OverlayCornerRadius = 8`（FlyoutPresenter）。
const PALETTE_RADIUS: f32 = 8.0;
/// 搜索框圆角。对齐 WinUI `ControlCornerRadius = 4`。
const INPUT_RADIUS: f32 = 4.0;
/// 结果行圆角。对齐 WinUI `ListViewItemCornerRadius = 4` / `ControlCornerRadius = 4`。
const ROW_RADIUS: f32 = 4.0;

/// 面板中的单条命令。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// 稳定标识。
    pub id: u64,
    /// 列表中显示的标签。
    pub title: String,
    /// 分组标题。
    pub group: String,
    /// 参与匹配但不显示的额外关键词。
    pub keywords: Vec<String>,
    /// 显示在右侧的快捷键提示（兼容保留，推荐使用 `shortcut_spec`）。
    pub shortcut: Option<String>,
    /// 结构化快捷键展示规格 IR（保留完整序列与触发时机）。
    pub shortcut_spec: Option<ShortcutDisplaySpec>,
    /// 关联的语义命令标识（用于与命令目录同步）。
    pub command_id: Option<CommandId>,
    /// 命令当前是否可执行（默认 `true`）。
    pub enabled: bool,
    /// 命令被禁用时的可读原因说明（供无障碍描述与宿主提示消费）。
    pub disabled_reason: Option<String>,
}

impl Command {
    /// 创建带标题与分组的命令。
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>, group: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            group: group.into(),
            keywords: Vec::new(),
            shortcut: None,
            shortcut_spec: None,
            command_id: None,
            enabled: true,
            disabled_reason: None,
        }
    }

    /// 设置命令是否可执行。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 标记命令为禁用并附带可读原因说明。
    #[must_use]
    pub fn with_disabled_reason(mut self, reason: impl Into<String>) -> Self {
        self.enabled = false;
        self.disabled_reason = Some(reason.into());
        self
    }

    /// 添加隐藏搜索关键词。
    #[must_use]
    pub fn with_keywords(mut self, keywords: &[&str]) -> Self {
        self.keywords = keywords.iter().map(|word| (*word).to_owned()).collect();
        self
    }

    /// 添加快捷键提示字符串（自动解析为结构化 [`ShortcutDisplaySpec`]）。
    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        let raw = shortcut.into();
        self.shortcut_spec = parse_shortcut_str(&raw).ok().filter(|spec| !spec.is_empty());
        self.shortcut = Some(raw);
        self
    }

    /// 添加结构化快捷键展示规格 IR。
    #[must_use]
    pub fn with_shortcut_spec(mut self, spec: ShortcutDisplaySpec) -> Self {
        if spec.is_empty() {
            self.shortcut = None;
            self.shortcut_spec = None;
        } else {
            self.shortcut = Some(spec.plain_text(KeyDisplayDialect::host_default()));
            self.shortcut_spec = Some(spec);
        }
        self
    }

    /// 获取当前生效的结构化快捷键展示规格（优先 `shortcut_spec`，回退解析 `shortcut`）。
    #[must_use]
    pub fn effective_shortcut_spec(&self) -> Option<ShortcutDisplaySpec> {
        if let Some(spec) = self.shortcut_spec.as_ref().filter(|s| !s.is_empty()) {
            return Some(spec.clone());
        }
        if let Some(raw) = self.shortcut.as_deref().filter(|s| !s.trim().is_empty()) {
            return parse_shortcut_str(raw).ok().filter(|spec| !spec.is_empty());
        }
        None
    }

    /// 从中心化命令目录元数据构造命令条目。
    #[must_use]
    pub fn from_meta(meta: &CommandMeta, shortcut: Option<String>) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in meta.id.as_str().as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        let shortcut_spec = shortcut
            .as_deref()
            .and_then(|raw| parse_shortcut_str(raw).ok())
            .filter(|spec| !spec.is_empty());
        Self {
            id: hash,
            title: meta.title.clone(),
            group: meta.group.clone(),
            keywords: meta.keywords.clone(),
            shortcut,
            shortcut_spec,
            command_id: Some(meta.id.clone()),
            enabled: true,
            disabled_reason: None,
        }
    }

    /// 从中心化命令目录元数据与结构化 [`EffectiveBinding`] 构造命令条目（保留完整序列与触发时机）。
    #[must_use]
    pub fn from_meta_with_binding(
        meta: &CommandMeta,
        binding: Option<&EffectiveBinding>,
    ) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in meta.id.as_str().as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        let shortcut_spec = binding.and_then(ShortcutDisplaySpec::from_effective_binding);
        let shortcut = binding.and_then(|e| e.sequence.as_ref().map(InputSequence::display_label));
        Self {
            id: hash,
            title: meta.title.clone(),
            group: meta.group.clone(),
            keywords: meta.keywords.clone(),
            shortcut,
            shortcut_spec,
            command_id: Some(meta.id.clone()),
            enabled: true,
            disabled_reason: None,
        }
    }
}

/// 命令面板的纯描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CommandPaletteDesc {
    /// 面板矩形。
    pub rect: Rect,
    /// 查询为空时显示的占位文本。
    pub placeholder: String,
    /// 无匹配结果时显示的空态提示文本（`BG-CP-01`）。
    pub empty_label: String,
    /// 行高。
    pub row_height: f32,
    /// 单次最多显示的行数（默认 `usize::MAX`，随面板与视口安全区自适应展开，无硬编码行数上限）。
    pub max_rows: usize,
    /// 绘制顺序键。
    pub z: u16,
    /// 可选局部表面材质覆写逃生舱（ADR-0085）。
    pub surface_override: Option<SurfaceOverride>,
    /// 是否在结果列表中展示分组头（`#2786`）。
    pub show_group_headers: bool,
    /// 空查询下「最近使用」分组头本地化文案。
    pub recent_group_label: Option<String>,
    /// 未指定分组时的默认分组头本地化文案。
    pub all_group_label: Option<String>,
    /// 空态主动作按钮文案（如「清空筛选」）。
    pub empty_primary_action: Option<String>,
    /// 空态次动作按钮文案（如「键盘快捷键」或重置引导动作）。
    pub empty_secondary_action: Option<String>,
    /// 命令被禁用但未显式提供 `disabled_reason` 时的默认原因提示文案。
    pub disabled_fallback_reason: Option<String>,
}

impl CommandPaletteDesc {
    /// 生成命令面板结果列表的声明式 FLIP 布局过渡快照（基于 [`Command::id`] 稳定业务键，
    /// 在实时模糊搜索与权重重排时开箱即用）。
    #[must_use]
    pub fn layout_transition_snapshot(
        &self,
        state: &CommandPaletteState,
    ) -> crate::layout_transition::WidgetLayoutTransitionSnapshot {
        let list_rect = self.list_rect();
        let visible_indices = state.visible_results(self);
        let mut items = Vec::with_capacity(visible_indices.len());
        for (visual_idx, &cmd_idx) in visible_indices.iter().enumerate() {
            let Some(cmd) = state.commands.get(cmd_idx) else {
                continue;
            };
            let screen_rect = self.row_rect(visual_idx);
            let visible = screen_rect.max().y > list_rect.origin.y
                && screen_rect.origin.y < list_rect.max().y;
            let local_rect = crate::layout_transition::to_container_local_rect(
                screen_rect,
                list_rect.origin,
                unbound_math::Vec2::ZERO,
            );
            let key = crate::layout_transition::stable_layout_item_key_u64(
                "command_palette",
                cmd.id,
            );
            items.push(unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible));
        }
        crate::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: list_rect,
            scroll_offset: unbound_math::Vec2::ZERO,
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items,
            suppression: crate::layout_transition::ReorderSuppressionSignal::none(),
        }
    }

    /// 创建指定尺寸的命令面板。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            placeholder: "Type a command…".to_owned(),
            empty_label: "No matching commands found.".to_owned(),
            row_height: COMMAND_ROW,
            max_rows: usize::MAX,
            z: 900,
            surface_override: None,
            show_group_headers: false,
            recent_group_label: None,
            all_group_label: None,
            empty_primary_action: None,
            empty_secondary_action: None,
            disabled_fallback_reason: None,
        }
    }

    /// 开启或关闭结果列表分组头展示。
    #[must_use]
    pub const fn with_group_headers(mut self, show: bool) -> Self {
        self.show_group_headers = show;
        self
    }

    /// 配置「最近使用」与默认分组头的本地化文案。
    #[must_use]
    pub fn with_group_labels(
        mut self,
        recent: impl Into<String>,
        all: impl Into<String>,
    ) -> Self {
        self.recent_group_label = Some(recent.into());
        self.all_group_label = Some(all.into());
        self
    }

    /// 配置无匹配空态下的双按钮操作区文案（主动作如「清空筛选」，次动作如「键盘快捷键」）。
    #[must_use]
    pub fn with_empty_actions(
        mut self,
        primary: impl Into<String>,
        secondary: impl Into<String>,
    ) -> Self {
        self.empty_primary_action = Some(primary.into());
        self.empty_secondary_action = Some(secondary.into());
        self
    }

    /// 配置禁用命令在缺失显式 `disabled_reason` 时的回退提示文案。
    #[must_use]
    pub fn with_disabled_fallback_reason(mut self, reason: impl Into<String>) -> Self {
        self.disabled_fallback_reason = Some(reason.into());
        self
    }

    /// 结合当前状态（含分组头与空态双按钮高度）自适应计算居中顶部命令面板矩形。
    #[must_use]
    pub fn resolve_adaptive_rect_for_state(
        &self,
        state: &CommandPaletteState,
        viewport: Rect,
    ) -> Rect {
        let margin = crate::overlay::TOOLTIP_VIEWPORT_MARGIN;
        let safe_w = (viewport.width() - margin * 2.0).max(0.0);
        let safe_h = (viewport.height() - margin * 2.0).max(0.0);
        let w = self.rect.width().max(200.0).min(safe_w);
        let content_h = state.total_display_height(self);
        let natural_h = COMMAND_INPUT + content_h;
        let h = natural_h.max(COMMAND_INPUT).min(safe_h);
        let x = viewport.origin.x + ((viewport.width() - w) * 0.5).max(margin);
        let max_y = (viewport.max().y - margin - h).max(viewport.origin.y + margin);
        let preferred_top = viewport.origin.y + (viewport.height() * 0.12).clamp(margin, 72.0);
        let y = preferred_top.min(max_y).max(viewport.origin.y + margin);
        Rect::new(x, y, w, h)
    }

    /// 覆写无匹配结果时的空态提示文案。
    #[must_use]
    pub fn with_empty_label(mut self, label: impl Into<String>) -> Self {
        self.empty_label = label.into();
        self
    }

    /// 附加局部表面材质覆写逃生舱（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 依据条目数、单行高度与窗口视口安全区自适应计算居中顶部命令面板矩形（无固定像素或行数上限）。
    ///
    /// - 无匹配结果（`item_count == 0`）时保留最小空态高度，确保空态文案可见而非缩成孤立输入框；
    /// - 短内容时紧贴实际行数自然高度收缩，不留多余空白；
    /// - 长内容在高视口下突破旧经验上限，持续伸展直至视口安全区最大可用高度；
    /// - 矮视口下严格钳制在视口安全区内零溢出。
    #[must_use]
    pub fn resolve_adaptive_rect(
        width: f32,
        item_count: usize,
        row_height: f32,
        viewport: Rect,
    ) -> Rect {
        let margin = crate::overlay::TOOLTIP_VIEWPORT_MARGIN;
        let safe_w = (viewport.width() - margin * 2.0).max(0.0);
        let safe_h = (viewport.height() - margin * 2.0).max(0.0);
        let w = width.max(200.0).min(safe_w);
        let row_h = row_height.max(1.0);
        let content_h = if item_count == 0 {
            COMMAND_EMPTY_STATE_HEIGHT.max(row_h)
        } else {
            item_count as f32 * row_h
        };
        let natural_h = COMMAND_INPUT + content_h;
        let h = natural_h.max(COMMAND_INPUT).min(safe_h);
        let x = viewport.origin.x + ((viewport.width() - w) * 0.5).max(margin);
        let max_y = (viewport.max().y - margin - h).max(viewport.origin.y + margin);
        let preferred_top = viewport.origin.y + (viewport.height() * 0.12).clamp(margin, 72.0);
        let y = preferred_top.min(max_y).max(viewport.origin.y + margin);
        Rect::new(x, y, w, h)
    }

    /// 返回依据当前结果数量与窗口视口安全区自适应伸缩后的面板描述符副本。
    #[must_use]
    pub fn adaptive_in_viewport(&self, item_count: usize, viewport: Rect) -> Self {
        let mut out = self.clone();
        out.rect = Self::resolve_adaptive_rect(self.rect.width(), item_count, self.row_height, viewport);
        out
    }

    /// 搜索框矩形。
    #[must_use]
    pub fn input_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.size.x,
            COMMAND_INPUT.min(self.rect.size.y),
        )
    }

    /// 命令面板列表瞬态滚动区域的稳定标识（ADR-0062）。
    #[must_use]
    pub const fn scroll_area_id(&self) -> u64 {
        0x434D_5041_0001u64 ^ (self.z as u64)
    }

    /// 搜索框下方的列表矩形。
    #[must_use]
    pub fn list_rect(&self) -> Rect {
        let input = self.input_rect();
        Rect::new(
            self.rect.origin.x,
            input.max().y,
            self.rect.size.x,
            (self.rect.size.y - input.size.y).max(0.0),
        )
    }

    /// 第 n 个可见结果的矩形。
    #[must_use]
    pub fn row_rect(&self, index: usize) -> Rect {
        let list = self.list_rect();
        Rect::new(
            list.origin.x,
            list.origin.y + index as f32 * self.row_height,
            list.size.x,
            self.row_height
                .min((list.max().y - list.origin.y - index as f32 * self.row_height).max(0.0)),
        )
    }
}

/// 命令与查询的匹配程度（保留公开兼容枚举）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchKind {
    /// 不匹配。
    None,
    /// 字符按顺序出现，中间存在间隔。
    Subsequence,
    /// 查询字符串作为子串出现在标题或关键词中。
    Substring,
    /// 标题或关键词以查询字符串开头。
    Prefix,
}

/// 带高亮区间的命令匹配结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandMatch {
    /// 命中的命令在 `CommandPaletteState::commands` 中的下标。
    pub index: usize,
    /// [`SearchMatcher`] 综合得分（含 `recency` 加权）。
    pub score: u32,
    /// 命令标题命中的字符高亮半开区间 `[start_char, end_char)` 列表。
    pub title_char_ranges: Vec<(usize, usize)>,
}

fn match_command_with_config(
    matcher: &SearchMatcher,
    query: &str,
    command: &Command,
    recency: u32,
) -> Option<(u32, Vec<(usize, usize)>)> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let bonus = recency
            .min(9)
            .saturating_mul(matcher.config().recency_weight);
        return Some((bonus, Vec::new()));
    }

    let mut fields: Vec<SearchField<'_>> = Vec::with_capacity(2 + command.keywords.len());
    fields.push(SearchField::new(&command.title, 100));
    fields.push(SearchField::new(&command.group, 40));
    for kw in &command.keywords {
        fields.push(SearchField::new(kw, 60));
    }
    let outcome = matcher.match_fields_with_recency(&fields, trimmed, Some(recency.min(9)))?;
    let title_ranges = outcome
        .field_matches
        .iter()
        .find(|fm| fm.field_index == 0)
        .map(|fm| fm.char_ranges.clone())
        .unwrap_or_default();
    Some((outcome.score, title_ranges))
}

/// 基于 [`SearchMatcher`] 对单条命令与查询进行评分（支持中文/全拼/双拼与 `recency` 加权）。
///
/// 无匹配时返回 `None`。
#[must_use]
pub fn score_command(query: &str, command: &Command, recency: u32) -> Option<i32> {
    let matcher = SearchMatcher::new();
    let (score, _) = match_command_with_config(&matcher, query, command, recency)?;
    Some(score.min(i32::MAX as u32) as i32)
}

/// 命令面板的实时状态。
#[derive(Clone, Debug, PartialEq)]
pub struct CommandPaletteState {
    /// 面板是否可见。
    pub open: bool,
    /// 内嵌通用搜索框状态（持有 `TextEditState`、IME 组合态与查询缓存）。
    pub search: SearchBoxState,
    /// 当前高亮结果的索引。
    pub selected: usize,
    /// 命令结果列表纵向滚动偏移（逻辑像素）。
    pub scroll_y: f32,
    /// 面板已知的所有命令。
    pub commands: Vec<Command>,
    /// 使用计数；数值越大表示越近期使用。
    recency: FxHashMap<u64, u32>,
    /// 单调递增的使用计数器。
    tick: u32,
}

impl CommandPaletteState {
    /// 基于给定命令列表创建关闭状态的面板。
    #[must_use]
    pub fn new(commands: Vec<Command>) -> Self {
        Self {
            open: false,
            search: SearchBoxState::new(),
            selected: 0,
            scroll_y: 0.0,
            commands,
            recency: FxHashMap::default(),
            tick: 0,
        }
    }

    /// 返回当前查询文本。
    #[must_use]
    pub fn query(&self) -> &str {
        self.search.query()
    }

    /// 只读访问底层单行文本编辑器状态（含 IME 组合区间与光标选区）。
    #[must_use]
    pub const fn editor(&self) -> &TextEditState {
        &self.search.edit
    }

    /// 可变访问底层单行文本编辑器状态。
    pub fn editor_mut(&mut self) -> &mut TextEditState {
        self.search.cache.invalidate();
        &mut self.search.edit
    }

    /// 当前是否处于输入法组合态。
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.search.is_composing()
    }

    /// 归约输入法/文本编辑事件，并在文本变更时重置高亮索引与失效查询缓存。
    pub fn reduce_text(&mut self, event: TextInputEvent) -> TextInputOutcome {
        let outcome = reduce_text_input(
            &TextInputDesc::new(Rect::ZERO),
            &mut self.search.edit,
            &event,
        );
        if outcome.changed {
            self.search.cache.invalidate();
            self.selected = 0;
            self.scroll_y = 0.0;
        }
        outcome
    }

    /// 清空查询并显示面板。
    pub fn open(&mut self) {
        self.open = true;
        self.search.open = true;
        self.search.focused = true;
        self.search.edit = TextEditState::new();
        self.search.cache.invalidate();
        self.selected = 0;
        self.scroll_y = 0.0;
    }

    /// 显示面板并保留当前查询与滚动状态（按需由宿主调用，避免无条件清空用户输入）。
    pub fn open_preserving_query(&mut self) {
        self.open = true;
        self.search.open = true;
        self.search.focused = true;
        self.search.cache.invalidate();
        let len = self.results().len();
        if len == 0 {
            self.selected = 0;
            self.scroll_y = 0.0;
        } else if self.selected >= len {
            self.selected = len.saturating_sub(1);
        }
    }

    /// 隐藏面板。
    pub fn close(&mut self) {
        self.open = false;
        self.search.open = false;
        self.search.focused = false;
    }

    /// 从中心化命令目录与当前增量覆盖表构建命令面板状态（保留结构化 `EffectiveBinding`）。
    #[must_use]
    pub fn from_registry(registry: &CommandRegistry, overrides: &KeymapOverrides) -> Self {
        let effective = registry.resolve_effective_bindings(overrides);
        let commands = registry
            .all()
            .iter()
            .map(|meta| {
                let binding = effective.iter().find(|e| e.command_id == meta.id);
                Command::from_meta_with_binding(meta, binding)
            })
            .collect();
        Self::new(commands)
    }

    /// 根据最新命令目录与覆盖表实时同步所有命令的快捷键展示规格。
    pub fn sync_shortcuts(&mut self, registry: &CommandRegistry, overrides: &KeymapOverrides) {
        let effective = registry.resolve_effective_bindings(overrides);
        for cmd in &mut self.commands {
            if let Some(ref cid) = cmd.command_id {
                let binding = effective.iter().find(|e| &e.command_id == cid);
                cmd.shortcut_spec = binding.and_then(ShortcutDisplaySpec::from_effective_binding);
                cmd.shortcut =
                    binding.and_then(|e| e.sequence.as_ref().map(InputSequence::display_label));
            }
        }
    }

    /// 替换查询并重置高亮索引。
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.search.edit = TextEditState::with_text(query);
        self.search.cache.invalidate();
        self.selected = 0;
        self.scroll_y = 0.0;
    }

    /// 使用默认 [`SearchConfig`] 返回带得分与标题高亮区间的匹配命令列表。
    #[must_use]
    pub fn results_with_highlights(&self) -> Vec<CommandMatch> {
        self.results_with_config(SearchConfig::new())
    }

    /// 使用指定 [`SearchConfig`] 返回带得分与标题高亮区间的匹配命令列表。
    #[must_use]
    pub fn results_with_config(&self, config: SearchConfig) -> Vec<CommandMatch> {
        let matcher = SearchMatcher::with_config(config);
        let query = self.search.query();
        let max_tick = self.recency.values().copied().max().unwrap_or(0);
        type ScoredCommand = (u32, u32, usize, Vec<(usize, usize)>);
        let mut scored: Vec<ScoredCommand> = self
            .commands
            .iter()
            .enumerate()
            .filter_map(|(index, command)| {
                let tick = self.recency.get(&command.id).copied().unwrap_or(0);
                let relative_recency = if tick == 0 || max_tick == 0 {
                    0
                } else {
                    9u32.saturating_sub(max_tick.saturating_sub(tick)).max(1)
                };
                match_command_with_config(&matcher, query, command, relative_recency)
                    .map(|(score, ranges)| (score, tick, index, ranges))
            })
            .collect();
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        scored
            .into_iter()
            .map(|(score, _, index, title_char_ranges)| CommandMatch {
                index,
                score,
                title_char_ranges,
            })
            .collect()
    }

    /// 匹配结果的索引列表，最佳匹配在前。
    #[must_use]
    pub fn results(&self) -> Vec<usize> {
        self.results_with_highlights()
            .into_iter()
            .map(|m| m.index)
            .collect()
    }

    /// 当前高亮的命令（若有）。
    #[must_use]
    pub fn selected_command(&self) -> Option<&Command> {
        let results = self.results();
        results
            .get(self.selected)
            .and_then(|index| self.commands.get(*index))
    }

    /// 移动高亮并在结果列表首尾循环。
    pub fn move_selection(&mut self, delta: isize) -> bool {
        let count = self.results().len();
        if count == 0 {
            return false;
        }
        let next = (self.selected as isize + delta).rem_euclid(count as isize) as usize;
        let changed = next != self.selected;
        self.selected = next;
        changed
    }

    /// 记录某条命令被调用：将其设为最近使用。
    pub fn record_use(&mut self, id: u64) {
        self.tick = self.tick.saturating_add(1);
        self.recency.insert(id, self.tick);
    }

    /// 构造带分组头的完整可视化行序列（`↑/↓` 仍严格按 `Command` 的 `result_index` 导航，自动跳过分组头）。
    #[must_use]
    pub fn display_rows(&self, desc: &CommandPaletteDesc) -> Vec<CommandPaletteDisplayRow> {
        let results = self.results();
        if results.is_empty() {
            return Vec::new();
        }
        if !desc.show_group_headers {
            return results
                .into_iter()
                .enumerate()
                .map(|(result_index, command_index)| CommandPaletteDisplayRow::Command {
                    command_index,
                    result_index,
                })
                .collect();
        }

        let query_empty = self.search.query().trim().is_empty();
        let recent_label = desc
            .recent_group_label
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Recent");
        let all_label = desc
            .all_group_label
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("All Commands");

        let mut rows = Vec::with_capacity(results.len() + 4);
        let mut current_group: Option<String> = None;
        let mut header_positions: Vec<(usize, usize)> = Vec::new();

        for (result_index, command_index) in results.into_iter().enumerate() {
            let Some(cmd) = self.commands.get(command_index) else {
                continue;
            };
            let is_recent = query_empty && self.recency(cmd.id) > 0;
            let group_label = if is_recent {
                recent_label.to_owned()
            } else if !cmd.group.trim().is_empty() {
                cmd.group.clone()
            } else {
                all_label.to_owned()
            };
            if current_group.as_deref() != Some(group_label.as_str()) {
                let header_idx = rows.len();
                rows.push(CommandPaletteDisplayRow::GroupHeader {
                    label: group_label.clone(),
                    count: 0,
                });
                header_positions.push((header_idx, 0));
                current_group = Some(group_label);
            }
            if let Some(last) = header_positions.last_mut() {
                last.1 += 1;
            }
            rows.push(CommandPaletteDisplayRow::Command {
                command_index,
                result_index,
            });
        }
        for (header_idx, count) in header_positions {
            if let Some(CommandPaletteDisplayRow::GroupHeader { count: slot, .. }) =
                rows.get_mut(header_idx)
            {
                *slot = count;
            }
        }
        rows
    }

    /// 计算当前列表内容总高度（含分组头高度或空态双按钮操作区高度）。
    #[must_use]
    pub fn total_display_height(&self, desc: &CommandPaletteDesc) -> f32 {
        let row_h = desc.row_height.max(1.0);
        let rows = self.display_rows(desc);
        if rows.is_empty() {
            let has_actions = desc.empty_primary_action.is_some()
                || desc.empty_secondary_action.is_some();
            return if has_actions {
                COMMAND_EMPTY_WITH_ACTIONS_HEIGHT.max(row_h)
            } else {
                COMMAND_EMPTY_STATE_HEIGHT.max(row_h)
            };
        }
        rows.iter()
            .map(|r| match r {
                CommandPaletteDisplayRow::GroupHeader { .. } => COMMAND_GROUP_HEADER_HEIGHT,
                CommandPaletteDisplayRow::Command { .. } => row_h,
            })
            .sum()
    }

    /// 按当前滚动偏移返回可见可视化行及其对应屏幕矩形。
    #[must_use]
    pub fn visible_display_rows(
        &self,
        desc: &CommandPaletteDesc,
    ) -> Vec<(CommandPaletteDisplayRow, Rect)> {
        let list = desc.list_rect();
        if list.size.y <= 0.0 {
            return Vec::new();
        }
        let rows = self.display_rows(desc);
        if rows.is_empty() {
            return Vec::new();
        }
        let row_h = desc.row_height.max(1.0);
        let total_h = self.total_display_height(desc);
        let max_scroll = (total_h - list.size.y).max(0.0);
        let scroll_y = if self.scroll_y.is_finite() {
            self.scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let mut cursor_y = 0.0_f32;
        let mut out = Vec::new();
        let mut rendered_commands = 0usize;
        for row in rows {
            let h = match row {
                CommandPaletteDisplayRow::GroupHeader { .. } => COMMAND_GROUP_HEADER_HEIGHT,
                CommandPaletteDisplayRow::Command { .. } => row_h,
            };
            let top = cursor_y - scroll_y;
            let bottom = top + h;
            cursor_y += h;
            if bottom <= 0.0 {
                continue;
            }
            if top >= list.size.y {
                break;
            }
            if matches!(row, CommandPaletteDisplayRow::Command { .. }) {
                if rendered_commands >= desc.max_rows {
                    break;
                }
                rendered_commands += 1;
            }
            let clamped_top = top.max(0.0);
            let clamped_h = (bottom.min(list.size.y) - clamped_top).max(0.0);
            if clamped_h <= 0.0 {
                continue;
            }
            out.push((
                row,
                Rect::new(list.origin.x, list.origin.y + clamped_top, list.size.x, clamped_h),
            ));
        }
        out
    }

    /// 获取命令的近期使用排名。
    #[must_use]
    pub fn recency(&self, id: u64) -> u32 {
        self.recency.get(&id).copied().unwrap_or(0)
    }

    /// 计算列表在当前面板高度下的最大可滚动纵向偏移（逻辑像素）。
    #[must_use]
    pub fn max_scroll_y(&self, desc: &CommandPaletteDesc) -> f32 {
        let row_h = desc.row_height.max(1.0);
        let list_h = desc.list_rect().size.y.max(0.0);
        let total_h = self.results().len() as f32 * row_h;
        (total_h - list_h).max(0.0)
    }

    /// 按增量滚动命令结果列表并自动钳制在有效范围内，偏移变化时返回 `true`。
    pub fn scroll_by(&mut self, desc: &CommandPaletteDesc, delta_y: f32) -> bool {
        if !delta_y.is_finite() {
            return false;
        }
        let max_scroll = self.max_scroll_y(desc);
        let current = if self.scroll_y.is_finite() {
            self.scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let next = (current + delta_y).clamp(0.0, max_scroll);
        if (next - self.scroll_y).abs() > f32::EPSILON {
            self.scroll_y = next;
            true
        } else {
            false
        }
    }

    /// 同步绝对纵向滚动偏移并自动钳制在有效范围内。
    pub fn set_scroll_y(&mut self, desc: &CommandPaletteDesc, scroll_y: f32) {
        let max_scroll = self.max_scroll_y(desc);
        self.scroll_y = if scroll_y.is_finite() {
            scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
    }

    /// 调整 `scroll_y` 以确保当前高亮项完整落入可见列表视口内。
    pub fn ensure_selected_visible(&mut self, desc: &CommandPaletteDesc) -> bool {
        let total = self.results().len();
        let row_h = desc.row_height.max(1.0);
        let list_h = desc.list_rect().size.y.max(0.0);
        if total == 0 || list_h <= 0.0 {
            let changed = self.scroll_y.abs() > f32::EPSILON;
            self.scroll_y = 0.0;
            return changed;
        }
        let max_scroll = (total as f32 * row_h - list_h).max(0.0);
        let current = if self.scroll_y.is_finite() {
            self.scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let sel = self.selected.min(total.saturating_sub(1));
        let item_top = sel as f32 * row_h;
        let item_bottom = item_top + row_h;
        let next = if item_top < current {
            item_top
        } else if item_bottom > current + list_h {
            (item_bottom - list_h).max(0.0)
        } else {
            current
        }
        .clamp(0.0, max_scroll);
        let changed = (next - self.scroll_y).abs() > f32::EPSILON;
        self.scroll_y = next;
        changed
    }

    /// 移动高亮并立即同步 `scroll_y` 确保目标项在当前面板视口内可见。
    pub fn move_selection_in_viewport(&mut self, desc: &CommandPaletteDesc, delta: isize) -> bool {
        let moved = self.move_selection(delta);
        if moved {
            self.ensure_selected_visible(desc);
        }
        moved
    }

    /// 计算当前滚动视口对应的首条可见结果在 `self.results()` 中的起始索引。
    #[must_use]
    pub fn first_visible_row(&self, desc: &CommandPaletteDesc) -> usize {
        let total = self.results().len();
        let row_h = desc.row_height.max(1.0);
        let list_h = desc.list_rect().size.y.max(0.0);
        let fit_rows = if list_h > 0.0 {
            (list_h / row_h).floor().max(1.0) as usize
        } else {
            0
        };
        let cap = desc.max_rows.min(fit_rows);
        if cap == 0 || total == 0 {
            return 0;
        }
        let max_scroll = (total as f32 * row_h - list_h).max(0.0);
        let clamped = if self.scroll_y.is_finite() {
            self.scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        ((clamped / row_h).floor().max(0.0) as usize).min(total.saturating_sub(cap))
    }

    /// 按顺序返回列表视口当前可容纳的结果切片（结合 `scroll_y`、`desc.max_rows` 与列表区可用高度）。
    #[must_use]
    pub fn visible_results(&self, desc: &CommandPaletteDesc) -> Vec<usize> {
        let results = self.results();
        let row_h = desc.row_height.max(1.0);
        let list_h = desc.list_rect().size.y.max(0.0);
        let fit_rows = if list_h > 0.0 {
            (list_h / row_h).floor().max(1.0) as usize
        } else {
            0
        };
        let cap = desc.max_rows.min(fit_rows);
        if cap == 0 || results.is_empty() {
            return Vec::new();
        }
        let max_scroll = (results.len() as f32 * row_h - list_h).max(0.0);
        let clamped = if self.scroll_y.is_finite() {
            self.scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let start =
            ((clamped / row_h).floor().max(0.0) as usize).min(results.len().saturating_sub(cap));
        results.into_iter().skip(start).take(cap).collect()
    }

    /// 计算当前过滤全集（`self.results()`）的右侧快捷键共享列宽（`KbdSize::Sm` + `KbdVariant::Plain`）。
    ///
    /// 基于完整过滤集而非 `visible_results` 视口切片求最大值，确保上下滚动时快捷键列宽稳定不抖动；
    /// 帧级循环可先调用一次本方法，再经 [`emit_command_row_with_text_ctx_aligned`] 下传至各可见行以避免逐行重复测宽。
    #[must_use]
    pub fn shortcut_column_width(&self, text_ctx: Option<&mut TextCtx<'_>>) -> f32 {
        let dialect = KeyDisplayDialect::host_default();
        let results = self.results();
        measure_shortcut_column_width(
            results.iter().filter_map(|&idx| {
                self.commands
                    .get(idx)
                    .and_then(Command::effective_shortcut_spec)
            }),
            dialect,
            KbdSize::Sm,
            KbdVariant::Plain,
            text_ctx,
        )
    }
}

/// 命令面板绘制使用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandPaletteTokens {
    /// 面板表面背景色。
    pub surface: Token,
    /// 面板边框色。
    pub border: Token,
    /// 搜索框背景色。
    pub input: Token,
    /// 闲置行背景色。
    pub row: Token,
    /// 高亮行背景色。
    pub row_selected: Token,
    /// 标题文字颜色。
    pub text: Token,
    /// 高亮行标题文字颜色。
    pub text_selected: Token,
    /// 分组与快捷键提示文字颜色。
    pub hint: Token,
    /// 键盘焦点环颜色。
    pub focus_ring: Token,
}

impl CommandPaletteTokens {
    /// 标准配色方案（面板底板与描边由 `SurfaceChrome::overlay` 统一解析，此处保留回退令牌兼容旧字段）。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            surface: Token::ACRYLIC_FALLBACK,
            border: Token::OUTLINE,
            // 搜索框底色对齐 WinUI `ControlFillColorDefault`（AutoSuggestBox）。
            input: Token::CONTROL_FILL,
            row: Token::NONE,
            row_selected: Token::NAV_SELECTED,
            text: Token::TEXT_PRIMARY,
            text_selected: Token::TEXT_PRIMARY,
            hint: Token::TEXT_SECONDARY,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

/// 发射面板外壳：经由 `SurfaceChrome::overlay` 解析的表面底板、搜索框与聚焦强调条。
#[must_use]
pub fn emit_command_palette(
    desc: &CommandPaletteDesc,
    state: &CommandPaletteState,
    tokens: CommandPaletteTokens,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3);
    // 面板底板统一经 `SurfaceChrome::overlay` 解析（圆角 `OverlayCornerRadius = 8`）。
    let panel_chrome = SurfaceChrome::overlay(desc.rect, desc.z)
        .with_radius(PALETTE_RADIUS)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_override_opt(desc.surface_override);
    let content_z = desc.z.saturating_add(1);
    let input = desc.input_rect();
    // 搜索框圆角 `ControlCornerRadius = 4`，底色 `ControlFillColorDefault`。
    primitives.push(surface(input, INPUT_RADIUS, tokens.input, content_z));
    // 描边 `ControlStrokeColorDefault`：1px（`TextControlBorderThemeThickness = 1`）。
    primitives.push(outlined(
        input,
        INPUT_RADIUS,
        Token::NONE,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        content_z,
    ));
    // 聚焦态底部 2px 强调条（`TextControlBorderThemeThicknessFocused = 1,1,1,2`）。
    // 图元始终存在，用不透明度表达“面板打开即有焦点”，保证图元数恒定。
    primitives.push(focus_underline(
        input,
        INPUT_RADIUS,
        content_z,
        if state.open { 1.0 } else { 0.0 },
    ));
    let list_viewport = desc.list_rect();
    let total_content_height = state.total_display_height(desc);
    let mut scroll_areas = Vec::new();
    if state.open && list_viewport.size.y > 0.0 {
        scroll_areas.push(
            crate::scroll::ScrollableArea::vertical(
                desc.scroll_area_id(),
                list_viewport,
                total_content_height,
                crate::scroll::ScrollPersistence::Ephemeral,
            )
            .with_scrollbar_host_rect(desc.rect)
            .with_layer(unbound_input::HitLayer::TransientPopup)
            .with_z(desc.z.saturating_add(1)),
        );
    }
    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit: None,
        a11y: None,
        focusable: true,
        scroll_areas: scroll_areas.into(),
        ..Default::default()
    }
    .with_surface(panel_chrome)
}

/// 发射单条结果行。
#[must_use]
pub fn emit_command_row(
    desc: &CommandPaletteDesc,
    state: &CommandPaletteState,
    visible_index: usize,
    control: ControlState,
    label: &[GlyphQuad],
    shortcut: &[GlyphQuad],
    tokens: CommandPaletteTokens,
) -> WidgetOutput {
    let results = state.visible_results(desc);
    let Some(command_index) = results.get(visible_index).copied() else {
        return WidgetOutput::default();
    };
    let Some(command) = state.commands.get(command_index) else {
        return WidgetOutput::default();
    };
    let rect = desc.row_rect(visible_index);
    if rect.size.y <= 0.0 {
        return WidgetOutput::default();
    }
    let highlighted = state.first_visible_row(desc) + visible_index == state.selected;
    let disabled = control.disabled || !command.enabled;
    let mut primitives = Vec::with_capacity(3 + label.len() + shortcut.len());
    let mut payloads = Vec::with_capacity(label.len() + shortcut.len());

    let fill = if highlighted {
        tokens.row_selected
    } else if !disabled && control.phase == PointerPhase::Hovered {
        // 建议行悬停底色对齐 WinUI `ListViewItemBackgroundPointerOver`
        // （`SubtleFillColorSecondary`，即 HOVER 令牌）。
        Token::HOVER
    } else {
        tokens.row
    };
    // 行圆角 `ControlCornerRadius = 4`。
    primitives.push(outlined(
        rect,
        ROW_RADIUS,
        fill,
        Token::NONE,
        0.0,
        0.0,
        desc.z,
    ));
    // 高亮标记槽位始终存在，通过共享原语恒定发射 1 个 3×16px 胶囊图元，保证各状态图元数恒定。
    push_selection_indicator(
        &mut primitives,
        rect,
        SelectionIndicatorState::from_control(highlighted, control, false),
        desc.z,
    );
    glyphs(
        label,
        if disabled {
            Token::TEXT_DISABLED
        } else if highlighted {
            tokens.text_selected
        } else {
            tokens.text
        },
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    glyphs(
        shortcut,
        tokens.hint,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(rect, ROW_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(command.id, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: [ROW_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let mut a11y = A11yNode::new(Role::ListBoxOption, command.title.clone(), rect)
        .clickable()
        .disabled(disabled);
    a11y.selected = highlighted;
    a11y.description = match (command.enabled, command.disabled_reason.as_deref()) {
        (false, Some(reason)) if !reason.trim().is_empty() => {
            if command.group.trim().is_empty() {
                reason.to_owned()
            } else {
                format!("{} — {}", command.group, reason)
            }
        }
        _ => command.group.clone(),
    };

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 发射单条命令面板结果行，并自动执行窄空间仲裁、主文案省略 `…` 与 `ShortcutHint`（`Plain` + 共享列左对齐）渲染。
///
/// 内部按完整过滤集 `state.results()` 计算共享快捷键列宽以杜绝滚动抖动；
/// 若在同一帧循环绘制多行，建议先调用 [`CommandPaletteState::shortcut_column_width`] 单次测宽，
/// 再传给 [`emit_command_row_with_text_ctx_aligned`] 避免逐行重复测宽。
#[must_use]
pub fn emit_command_row_with_text_ctx(
    desc: &CommandPaletteDesc,
    state: &CommandPaletteState,
    visible_index: usize,
    control: ControlState,
    label_font_size: f32,
    tokens: CommandPaletteTokens,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let aligned_shortcut_col_w = state.shortcut_column_width(Some(text_ctx));
    emit_command_row_with_text_ctx_aligned(
        desc,
        state,
        visible_index,
        control,
        label_font_size,
        tokens,
        (aligned_shortcut_col_w > 0.0).then_some(aligned_shortcut_col_w),
        text_ctx,
    )
}

/// 使用外部帧级预计算的共享快捷键列宽发射单条命令面板结果行。
///
/// - `aligned_shortcut_col_w`: 推荐由 [`CommandPaletteState::shortcut_column_width`] 基于过滤全集单次测得；
///   传入 `Some(w)`（且 `w > 0.0`）时复用该列宽左对齐，避免逐行重复测宽与滚动列宽抖动；
///   传入 `None` 时回退为单行右对齐。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_command_row_with_text_ctx_aligned(
    desc: &CommandPaletteDesc,
    state: &CommandPaletteState,
    visible_index: usize,
    control: ControlState,
    label_font_size: f32,
    tokens: CommandPaletteTokens,
    aligned_shortcut_col_w: Option<f32>,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let results = state.visible_results(desc);
    let Some(command_index) = results.get(visible_index).copied() else {
        return WidgetOutput::default();
    };
    let Some(command) = state.commands.get(command_index) else {
        return WidgetOutput::default();
    };
    let rect = desc.row_rect(visible_index);
    if rect.size.y <= 0.0 {
        return WidgetOutput::default();
    }

    let content_left = rect.origin.x + 12.0;
    let content_right = (rect.max().x - 12.0).max(content_left);
    let full_label_w = text_ctx.measure_line(&command.title, label_font_size, 400).x;
    let dialect = KeyDisplayDialect::host_default();
    let spec = command.effective_shortcut_spec();
    let arb = arbitrate_row_shortcut_aligned(
        content_left,
        content_right,
        rect.origin.y,
        rect.size.y,
        full_label_w,
        spec.as_ref(),
        dialect,
        KbdSize::Sm,
        KbdVariant::Plain,
        desc.z.saturating_add(1),
        aligned_shortcut_col_w.filter(|w| *w > 0.0),
        Some(text_ctx),
    );

    let label_quads = if arb.label_max_width > 0.0 && !command.title.is_empty() {
        let fitted = text_ctx.ellipsize_line(&command.title, label_font_size, 400, arb.label_max_width);
        if fitted.is_empty() {
            Vec::new()
        } else {
            let label_rect = Rect::new(content_left, rect.origin.y, arb.label_max_width, rect.size.y);
            text_ctx.shape_line(
                &fitted,
                label_rect,
                label_font_size,
                400,
                AlignX::Left,
                AlignY::Middle,
            )
        }
    } else {
        Vec::new()
    };

    let mut out = emit_command_row_at_rect(
        desc,
        state,
        command_index,
        state.first_visible_row(desc) + visible_index,
        rect,
        control,
        &label_quads,
        &[],
        tokens,
    );
    if !command.enabled {
        let reason_text = command
            .disabled_reason
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                desc.disabled_fallback_reason
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            });
        if let Some(reason) = reason_text {
            let reason_font = (label_font_size - 2.0).max(11.0);
            let max_reason_w = ((content_right - content_left) * 0.45).max(48.0);
            let fitted_reason = text_ctx.ellipsize_line(reason, reason_font, 400, max_reason_w);
            if !fitted_reason.is_empty() {
                let measured_w = text_ctx
                    .measure_line(&fitted_reason, reason_font, 400)
                    .x
                    .min(max_reason_w);
                let pill_pad_x = 6.0_f32;
                let pill_h = (rect.size.y - 10.0).clamp(16.0, 22.0);
                let pill_w = (measured_w + pill_pad_x * 2.0).min(content_right - content_left);
                let pill_rect = Rect::new(
                    (content_right - pill_w).max(content_left),
                    rect.origin.y + (rect.size.y - pill_h) * 0.5,
                    pill_w,
                    pill_h,
                );
                let reason_z = desc.z.saturating_add(1);
                out.primitives.push(outlined(
                    pill_rect,
                    4.0,
                    Token::CONTROL_FILL,
                    Token::OUTLINE,
                    1.0,
                    0.0,
                    reason_z,
                ));
                let reason_quads = text_ctx.shape_line(
                    &fitted_reason,
                    pill_rect,
                    reason_font,
                    400,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs(
                    &reason_quads,
                    Token::TEXT_DISABLED,
                    reason_z,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
        }
    } else if let Some(hint_desc) = arb.shortcut_hint {
        let hint_out = emit_shortcut_hint(command.id, &hint_desc, control, Some(text_ctx));
        out.append_child_primitives(hint_out);
    }
    out
}

/// 在指定矩形位置发射单条命令结果行（供分组布局与自定义视口复用）。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_command_row_at_rect(
    desc: &CommandPaletteDesc,
    state: &CommandPaletteState,
    command_index: usize,
    result_index: usize,
    rect: Rect,
    control: ControlState,
    label: &[GlyphQuad],
    shortcut: &[GlyphQuad],
    tokens: CommandPaletteTokens,
) -> WidgetOutput {
    let Some(command) = state.commands.get(command_index) else {
        return WidgetOutput::default();
    };
    if rect.size.y <= 0.0 {
        return WidgetOutput::default();
    }
    let highlighted = result_index == state.selected;
    let disabled = control.disabled || !command.enabled;
    let mut primitives = Vec::with_capacity(3 + label.len() + shortcut.len());
    let mut payloads = Vec::with_capacity(label.len() + shortcut.len());

    let fill = if highlighted {
        tokens.row_selected
    } else if !disabled && control.phase == PointerPhase::Hovered {
        Token::HOVER
    } else {
        tokens.row
    };
    primitives.push(outlined(
        rect,
        ROW_RADIUS,
        fill,
        Token::NONE,
        0.0,
        0.0,
        desc.z,
    ));
    push_selection_indicator(
        &mut primitives,
        rect,
        SelectionIndicatorState::from_control(highlighted, control, false),
        desc.z,
    );
    glyphs(
        label,
        if disabled {
            Token::TEXT_DISABLED
        } else if highlighted {
            tokens.text_selected
        } else {
            tokens.text
        },
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    glyphs(
        shortcut,
        tokens.hint,
        desc.z,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(rect, ROW_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(command.id, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: [ROW_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let mut a11y = A11yNode::new(Role::ListBoxOption, command.title.clone(), rect)
        .clickable()
        .disabled(disabled);
    a11y.selected = highlighted;
    a11y.description = match (command.enabled, command.disabled_reason.as_deref()) {
        (false, Some(reason)) if !reason.trim().is_empty() => {
            if command.group.trim().is_empty() {
                reason.to_owned()
            } else {
                format!("{} — {}", command.group, reason)
            }
        }
        (false, _) => match desc.disabled_fallback_reason.as_deref() {
            Some(fallback) if !fallback.trim().is_empty() => {
                if command.group.trim().is_empty() {
                    fallback.to_owned()
                } else {
                    format!("{} — {}", command.group, fallback)
                }
            }
            _ => command.group.clone(),
        },
        _ => command.group.clone(),
    };

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 在指定矩形位置发射带文本测量、窄空间仲裁与富禁用原因胶囊的单条命令结果行。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn emit_command_row_at_rect_with_text_ctx(
    desc: &CommandPaletteDesc,
    state: &CommandPaletteState,
    command_index: usize,
    result_index: usize,
    rect: Rect,
    control: ControlState,
    label_font_size: f32,
    tokens: CommandPaletteTokens,
    aligned_shortcut_col_w: Option<f32>,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let Some(command) = state.commands.get(command_index) else {
        return WidgetOutput::default();
    };
    if rect.size.y <= 0.0 {
        return WidgetOutput::default();
    }
    let content_left = rect.origin.x + 12.0;
    let content_right = (rect.max().x - 12.0).max(content_left);
    let reason_text = (!command.enabled).then(|| {
        command
            .disabled_reason
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                desc.disabled_fallback_reason
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }).flatten();

    let reason_font = (label_font_size - 2.0).max(11.0);
    let reserved_reason_w = reason_text.map_or(0.0, |reason| {
        let max_w = ((content_right - content_left) * 0.45).max(48.0);
        let fitted = text_ctx.ellipsize_line(reason, reason_font, 400, max_w);
        if fitted.is_empty() {
            0.0
        } else {
            text_ctx.measure_line(&fitted, reason_font, 400).x.min(max_w) + 20.0
        }
    });

    let full_label_w = text_ctx.measure_line(&command.title, label_font_size, 400).x;
    let dialect = KeyDisplayDialect::host_default();
    let spec = command.enabled.then(|| command.effective_shortcut_spec()).flatten();
    let arb = arbitrate_row_shortcut_aligned(
        content_left,
        (content_right - reserved_reason_w).max(content_left),
        rect.origin.y,
        rect.size.y,
        full_label_w,
        spec.as_ref(),
        dialect,
        KbdSize::Sm,
        KbdVariant::Plain,
        desc.z.saturating_add(1),
        aligned_shortcut_col_w.filter(|w| *w > 0.0),
        Some(text_ctx),
    );
    let label_quads = if arb.label_max_width > 0.0 && !command.title.is_empty() {
        let fitted =
            text_ctx.ellipsize_line(&command.title, label_font_size, 400, arb.label_max_width);
        if fitted.is_empty() {
            Vec::new()
        } else {
            let label_rect = Rect::new(content_left, rect.origin.y, arb.label_max_width, rect.size.y);
            text_ctx.shape_line(
                &fitted,
                label_rect,
                label_font_size,
                400,
                AlignX::Left,
                AlignY::Middle,
            )
        }
    } else {
        Vec::new()
    };

    let mut out = emit_command_row_at_rect(
        desc,
        state,
        command_index,
        result_index,
        rect,
        control,
        &label_quads,
        &[],
        tokens,
    );
    if let Some(reason) = reason_text {
        let max_reason_w = ((content_right - content_left) * 0.45).max(48.0);
        let fitted_reason = text_ctx.ellipsize_line(reason, reason_font, 400, max_reason_w);
        if !fitted_reason.is_empty() {
            let measured_w = text_ctx
                .measure_line(&fitted_reason, reason_font, 400)
                .x
                .min(max_reason_w);
            let pill_pad_x = 6.0_f32;
            let pill_h = (rect.size.y - 10.0).clamp(16.0, 22.0);
            let pill_w = (measured_w + pill_pad_x * 2.0).min(content_right - content_left);
            let pill_rect = Rect::new(
                (content_right - pill_w).max(content_left),
                rect.origin.y + (rect.size.y - pill_h) * 0.5,
                pill_w,
                pill_h,
            );
            let reason_z = desc.z.saturating_add(1);
            out.primitives.push(outlined(
                pill_rect,
                4.0,
                Token::CONTROL_FILL,
                Token::OUTLINE,
                1.0,
                0.0,
                reason_z,
            ));
            let reason_quads = text_ctx.shape_line(
                &fitted_reason,
                pill_rect,
                reason_font,
                400,
                AlignX::Center,
                AlignY::Middle,
            );
            glyphs(
                &reason_quads,
                Token::TEXT_DISABLED,
                reason_z,
                &mut out.primitives,
                &mut out.payloads,
            );
        }
    } else if let Some(hint_desc) = arb.shortcut_hint {
        let hint_out = emit_shortcut_hint(command.id, &hint_desc, control, Some(text_ctx));
        out.append_child_primitives(hint_out);
    }
    out
}

/// 发射命令面板非交互分组头（`Role::Heading`，不抢占焦点，键盘导航自动跳过）。
#[must_use]
pub fn emit_command_group_header(
    desc: &CommandPaletteDesc,
    rect: Rect,
    label: &str,
    count: usize,
    tokens: CommandPaletteTokens,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    if rect.size.y <= 0.0 || rect.size.x <= 0.0 {
        return WidgetOutput::default();
    }
    let mut primitives = Vec::with_capacity(8);
    let mut payloads = Vec::with_capacity(8);
    let header_z = desc.z.saturating_add(1);
    let text_rect = Rect::new(
        rect.origin.x + 12.0,
        rect.origin.y,
        (rect.size.x - 24.0).max(0.0),
        rect.size.y,
    );
    let title = if count > 0 {
        format!("{label} ({count})")
    } else {
        label.to_owned()
    };
    let fitted = text_ctx.ellipsize_line(&title, 11.0, 600, text_rect.size.x);
    if !fitted.is_empty() {
        let quads = text_ctx.shape_line(&fitted, text_rect, 11.0, 600, AlignX::Left, AlignY::Middle);
        glyphs(&quads, tokens.hint, header_z, &mut primitives, &mut payloads);
    }
    let a11y = A11yNode::new(Role::Heading, title, rect).with_focusable(false);
    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

/// 发射命令面板空态提示与双按钮操作区（主动作如清空筛选，次动作如键盘快捷键/引导动作）。
#[must_use]
pub fn emit_command_palette_empty_state(
    desc: &CommandPaletteDesc,
    panel_key: u64,
    query_non_empty: bool,
    tokens: CommandPaletteTokens,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let list_rect = desc.list_rect();
    if list_rect.size.y <= 0.0 || list_rect.size.x <= 0.0 {
        return WidgetOutput::default();
    }
    let mut primitives = Vec::with_capacity(16);
    let mut payloads = Vec::with_capacity(16);
    let mut sub_hits = Vec::new();
    let mut sub_a11y = Vec::new();
    let content_z = desc.z.saturating_add(1);

    let primary_label = query_non_empty
        .then(|| {
            desc.empty_primary_action
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        })
        .flatten();
    let secondary_label = desc
        .empty_secondary_action
        .as_deref()
        .filter(|s| !s.trim().is_empty());
    let has_actions = primary_label.is_some() || secondary_label.is_some();

    let label_area_h = if has_actions {
        (list_rect.size.y * 0.45).clamp(24.0, 40.0)
    } else {
        list_rect.size.y
    };
    let label_rect = Rect::new(
        list_rect.origin.x + 16.0,
        list_rect.origin.y + if has_actions { 8.0 } else { 0.0 },
        (list_rect.size.x - 32.0).max(0.0),
        label_area_h,
    );
    let fitted_empty = text_ctx.ellipsize_line(&desc.empty_label, 13.0, 400, label_rect.size.x);
    if !fitted_empty.is_empty() {
        let quads = text_ctx.shape_line(
            &fitted_empty,
            label_rect,
            13.0,
            400,
            AlignX::Center,
            AlignY::Middle,
        );
        glyphs(&quads, tokens.hint, content_z, &mut primitives, &mut payloads);
    }

    if has_actions && list_rect.size.y >= 64.0 {
        let btn_h = 28.0_f32;
        let btn_y = (label_rect.max().y + 6.0).min(list_rect.max().y - btn_h - 8.0);
        let gap = 8.0_f32;
        let max_btn_w = ((list_rect.size.x - 40.0) * 0.48).max(72.0);
        let primary_w = primary_label.map_or(0.0, |lbl| {
            (text_ctx.measure_line(lbl, 12.0, 500).x + 20.0).clamp(72.0, max_btn_w)
        });
        let secondary_w = secondary_label.map_or(0.0, |lbl| {
            (text_ctx.measure_line(lbl, 12.0, 500).x + 20.0).clamp(72.0, max_btn_w)
        });
        let total_w = primary_w
            + secondary_w
            + if primary_w > 0.0 && secondary_w > 0.0 {
                gap
            } else {
                0.0
            };
        let mut cur_x = list_rect.origin.x + ((list_rect.size.x - total_w) * 0.5).max(12.0);
        let btn_z = content_z.saturating_add(1);

        if let Some(lbl) = primary_label {
            let btn_rect = Rect::new(cur_x, btn_y, primary_w, btn_h);
            cur_x += primary_w + gap;
            primitives.push(outlined(
                btn_rect,
                4.0,
                Token::PRIMARY,
                Token::NONE,
                0.0,
                0.0,
                btn_z,
            ));
            let fitted = text_ctx.ellipsize_line(lbl, 12.0, 500, (primary_w - 12.0).max(0.0));
            if !fitted.is_empty() {
                let quads = text_ctx.shape_line(
                    &fitted,
                    btn_rect,
                    12.0,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs(
                    &quads,
                    Token::ON_PRIMARY,
                    btn_z,
                    &mut primitives,
                    &mut payloads,
                );
            }
            let node_id = command_palette_empty_primary_node(panel_key);
            sub_hits.push(
                HitRegion::new(node_id, CONTROL_LAYER, u32::from(btn_z), btn_rect)
                    .with_shape(Shape::Rounded {
                        radii: [4.0; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
            );
            sub_a11y.push((
                node_id,
                A11yNode::new(Role::Button, lbl.to_owned(), btn_rect)
                    .clickable()
                    .with_focusable(true),
            ));
        }

        if let Some(lbl) = secondary_label {
            let btn_rect = Rect::new(cur_x, btn_y, secondary_w, btn_h);
            primitives.push(outlined(
                btn_rect,
                4.0,
                Token::CONTROL_FILL,
                Token::OUTLINE,
                1.0,
                0.0,
                btn_z,
            ));
            let fitted = text_ctx.ellipsize_line(lbl, 12.0, 500, (secondary_w - 12.0).max(0.0));
            if !fitted.is_empty() {
                let quads = text_ctx.shape_line(
                    &fitted,
                    btn_rect,
                    12.0,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                );
                glyphs(&quads, tokens.text, btn_z, &mut primitives, &mut payloads);
            }
            let node_id = command_palette_empty_secondary_node(panel_key);
            sub_hits.push(
                HitRegion::new(node_id, CONTROL_LAYER, u32::from(btn_z), btn_rect)
                    .with_shape(Shape::Rounded {
                        radii: [4.0; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
            );
            sub_a11y.push((
                node_id,
                A11yNode::new(Role::Button, lbl.to_owned(), btn_rect)
                    .clickable()
                    .with_focusable(true),
            ));
        }
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(A11yNode::new(Role::Status, desc.empty_label.clone(), list_rect)),
        focusable: false,
        sub_hits: sub_hits.into(),
        sub_a11y: sub_a11y.into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_text::pinyin::ShuangpinScheme;

    fn commands() -> Vec<Command> {
        vec![
            Command::new(1, "Open File", "File").with_shortcut("Ctrl+O"),
            Command::new(2, "Close File", "File"),
            Command::new(3, "Open Folder", "File").with_keywords(&["directory", "workspace"]),
            Command::new(4, "Toggle Theme", "View").with_shortcut("Ctrl+T"),
            Command::new(5, "Rebuild", "Build"),
        ]
    }

    fn state() -> CommandPaletteState {
        CommandPaletteState::new(commands())
    }

    #[test]
    fn an_empty_query_lists_every_command() {
        let state = state();
        assert_eq!(state.results().len(), 5);
    }

    #[test]
    fn a_prefix_outranks_a_substring() {
        let mut state = state();
        state.set_query("open");
        let results = state.results();
        assert_eq!(results[0], 0, "Open File starts with the query");
        assert_eq!(results[1], 2, "Open Folder starts with the query");
        assert!(!results.contains(&1), "Close File is only a substring...");
    }

    #[test]
    fn hidden_keywords_participate_in_matching() {
        let mut state = state();
        state.set_query("workspace");
        assert_eq!(state.results(), vec![2]);
    }

    #[test]
    fn a_subsequence_matches_with_gaps() {
        let mut state = state();
        state.set_query("rbld");
        assert_eq!(state.results(), vec![4]);
    }

    #[test]
    fn recency_breaks_ties_but_cannot_invent_a_match() {
        let mut state = state();
        state.set_query("open");
        let before = state.results();
        state.record_use(2);
        assert!(
            !state.results().contains(&1),
            "Close File still does not match"
        );
        assert_eq!(state.results(), before);
        state.set_query("file");
        state.record_use(2);
        let after = state.results();
        assert_eq!(after[0], 1, "the most recent tie wins");
    }

    #[test]
    fn selection_wraps_and_moves() {
        let mut state = state();
        assert!(state.move_selection(1));
        assert_eq!(state.selected, 1);
        assert!(state.move_selection(-1));
        assert_eq!(state.selected, 0);
        assert!(state.move_selection(-1));
        assert_eq!(state.selected, 4);
        state.set_query("zzz");
        assert!(!state.move_selection(1));
    }

    #[test]
    fn the_selected_command_follows_the_query() {
        let mut state = state();
        state.set_query("toggle");
        assert_eq!(state.selected_command().map(|command| command.id), Some(4));
    }

    #[test]
    fn opening_resets_the_query() {
        let mut state = state();
        state.set_query("open");
        state.selected = 1;
        state.close();
        state.open();
        assert!(state.open);
        assert!(state.query().is_empty());
        assert_eq!(state.selected, 0);
    }

    #[test]
    fn only_max_rows_are_visible() {
        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 600.0, 400.0));
        let state = state();
        assert_eq!(state.visible_results(&desc).len(), 5);
        let mut narrow = desc.clone();
        narrow.max_rows = 2;
        assert_eq!(state.visible_results(&narrow).len(), 2);
    }

    #[test]
    fn rows_stack_below_the_search_field() {
        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 600.0, 400.0));
        assert_eq!(desc.input_rect().size.y, COMMAND_INPUT);
        assert_eq!(desc.list_rect().origin.y, COMMAND_INPUT);
        assert_eq!(desc.row_rect(1).origin.y, COMMAND_INPUT + COMMAND_ROW);
    }

    #[test]
    fn the_highlighted_row_is_selected_and_pickable() {
        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 600.0, 400.0));
        let mut state = state();
        state.open();
        state.set_query("open");
        let tokens = CommandPaletteTokens::standard();
        let output = emit_command_row(&desc, &state, 0, ControlState::default(), &[], &[], tokens);
        let a11y = output.a11y.expect("a row is reachable");
        assert!(a11y.selected);
        assert_eq!(a11y.role, Role::ListBoxOption);
        let hit = output.hit.expect("a row is pickable");
        assert_eq!(hit.node, 1);
    }

    #[test]
    fn an_out_of_range_row_emits_nothing() {
        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 600.0, 400.0));
        let state = state();
        let output = emit_command_row(
            &desc,
            &state,
            99,
            ControlState::default(),
            &[],
            &[],
            CommandPaletteTokens::standard(),
        );
        assert!(output.primitives.is_empty());
    }

    #[test]
    fn recency_continues_to_distinguish_commands_beyond_nine_invocations() {
        let mut state = state();
        for _ in 0..12 {
            state.record_use(1);
        }
        state.record_use(3);
        state.set_query("open");
        assert_eq!(
            state.results()[0],
            2,
            "the most recently used command must still outrank older commands after >9 ticks"
        );
    }

    #[test]
    fn chinese_pinyin_shuangpin_highlights_and_ime_work() {
        let mut state = CommandPaletteState::new(vec![
            Command::new(10, "切换主题", "外观").with_shortcut("Ctrl+T"), // lang-ok: pinyin/shuangpin matching sample
            Command::new(11, "打开文件", "文件").with_shortcut("Ctrl+O"), // lang-ok: pinyin/shuangpin matching sample
        ]);
        state.open();
        let preedit = state.reduce_text(TextInputEvent::ImePreedit {
            text: "qh".to_owned(),
            cursor: Some(2),
        });
        assert!(preedit.changed);
        assert!(state.is_composing());

        let commit = state.reduce_text(TextInputEvent::ImeCommit {
            text: "qhzt".to_owned(),
        });
        assert!(commit.changed);
        assert!(!state.is_composing());
        let matches = state.results_with_highlights();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].index, 0);
        assert_eq!(matches[0].title_char_ranges, vec![(0, 4)]);

        state.set_query("dkwj");
        let sp = state.results_with_config(
            SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Xiaohe),
        );
        assert_eq!(sp.len(), 1);
        assert_eq!(sp[0].index, 1);
    }

    #[test]
    fn from_registry_preserves_structured_effective_binding() {
        use unbound_input::{DefaultBinding, InputChord, InputSequence, TriggerPhase};

        let mut registry = CommandRegistry::new();
        registry.register(
            CommandMeta::new("file.save", "Save File", "File").with_default_binding(
                DefaultBinding {
                    sequence: InputSequence::single(InputChord::character('s').with_ctrl()),
                    phase: TriggerPhase::Release,
                },
            ),
        );
        let overrides = KeymapOverrides::new();
        let state = CommandPaletteState::from_registry(&registry, &overrides);
        let cmd = &state.commands[0];
        let spec = cmd
            .effective_shortcut_spec()
            .expect("structured shortcut_spec preserved");
        assert_eq!(spec.phase, Some(TriggerPhase::Release));
    }

    #[test]
    fn short_viewport_scrolling_slices_visible_results_and_updates_selection_highlight() {
        let cmds: Vec<Command> = (0..20)
            .map(|i| Command::new(i + 1, format!("Command {i}"), "General"))
            .collect();
        let mut state = CommandPaletteState::new(cmds);
        state.open();
        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 560.0, 400.0))
            .adaptive_in_viewport(state.results().len(), Rect::new(0.0, 0.0, 1280.0, 260.0));
        let before = state.visible_results(&desc);
        assert!(!before.is_empty());
        assert!(before.len() < 20);
        assert_eq!(before[0], 0);
        assert!(state.max_scroll_y(&desc) > 0.0);

        assert!(state.scroll_by(&desc, COMMAND_ROW * 4.0));
        let after = state.visible_results(&desc);
        assert_eq!(after.len(), before.len());
        assert_eq!(after[0], 4);
        assert_ne!(after, before);

        state.selected = 5;
        let row1 = emit_command_row(
            &desc,
            &state,
            1,
            ControlState::default(),
            &[],
            &[],
            CommandPaletteTokens::standard(),
        );
        let a11y = row1.a11y.expect("scrolled row must expose a11y");
        assert!(a11y.selected, "result index 5 at visible_index 1 must be highlighted");
        assert_eq!(row1.hit.expect("scrolled row hit").node, 6);

        state.set_query("Command");
        assert_eq!(state.scroll_y, 0.0);
        assert_eq!(state.first_visible_row(&desc), 0);
    }

    #[test]
    fn command_palette_surface_chrome_uses_overlay_and_responds_to_surface_style() {
        let desc = CommandPaletteDesc::new(Rect::new(100.0, 60.0, 560.0, 260.0));
        let mut st = state();
        st.open();
        let out = emit_command_palette(&desc, &st, CommandPaletteTokens::standard());
        assert!(out.focusable);
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].role, crate::SurfaceRole::Overlay);

        // Acrylic：产出 Transient 档模糊请求
        let mut acrylic = crate::SceneCollector::new(0);
        acrylic.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        acrylic.push(11, out.clone());
        assert_eq!(acrylic.backdrops.len(), 1);
        assert_eq!(
            acrylic.backdrops[0].preset,
            unbound_theme::AcrylicPreset::Transient
        );

        // Flat：关闭模糊且阴影归零
        let mut flat = crate::SceneCollector::new(0);
        flat.set_surface_context(crate::SurfaceContext {
            theme: unbound_theme::ThemeKind::Dark,
            style: crate::SurfaceStyle::Flat,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
        });
        flat.push(11, out);
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].shadow_blur, 0);
        assert_eq!(flat.primitives[0].opacity(), 1.0);

        // SurfaceOverride::Style(Solid)：局部锁定纯色不产出模糊
        let locked_desc =
            desc.with_surface_override(SurfaceOverride::Style(crate::SurfaceStyle::Solid));
        let locked = emit_command_palette(&locked_desc, &st, CommandPaletteTokens::standard());
        let mut locked_col = crate::SceneCollector::new(0);
        locked_col.set_surface_context(crate::SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(12, locked);
        assert!(locked_col.backdrops.is_empty());
    }

    #[test]
    fn highlighted_row_uses_fluent2_selection_indicator_and_nav_selected_tokens() {
        use unbound_gpu::data::PrimType;

        let tokens = CommandPaletteTokens::standard();
        assert_eq!(tokens.row_selected, Token::NAV_SELECTED);
        assert_eq!(tokens.text_selected, Token::TEXT_PRIMARY);

        let desc = CommandPaletteDesc::new(Rect::new(100.0, 60.0, 560.0, 260.0));
        let mut st = state();
        st.selected = 0;

        let row0 = emit_command_row(&desc, &st, 0, ControlState::default(), &[], &[], tokens);
        let row1 = emit_command_row(&desc, &st, 1, ControlState::default(), &[], &[], tokens);
        assert_eq!(row0.primitives.len(), row1.primitives.len());

        // Highlighted row: NAV_SELECTED bg + 3x16 RoundedRect PRIMARY pill at x+2.0
        assert_eq!(row0.primitives[0].fill_token_or_uv, u32::from(Token::NAV_SELECTED.raw()));
        let ind0 = row0.primitives[1];
        assert_eq!(ind0.prim_type(), PrimType::RoundedRect);
        assert_eq!(ind0.fill_token_or_uv, u32::from(Token::PRIMARY.raw()));
        assert!((ind0.size[0] - 3.0).abs() < 0.01);
        assert!((ind0.size[1] - 16.0).abs() < 0.01);
        assert!((ind0.opacity() - 1.0).abs() < 0.01);

        // Pressed highlighted row shrinks pill to 10px
        let row0_pressed = emit_command_row(
            &desc,
            &st,
            0,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &[],
            &[],
            tokens,
        );
        assert!((row0_pressed.primitives[1].size[1] - 10.0).abs() < 0.01);

        // Unhighlighted hovered row: HOVER bg + hidden indicator (opacity 0.0)
        let row1_hover = emit_command_row(
            &desc,
            &st,
            1,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            &[],
            tokens,
        );
        assert_eq!(row1_hover.primitives[0].fill_token_or_uv, u32::from(Token::HOVER.raw()));
        assert_eq!(row1_hover.primitives[1].opacity(), 0.0);
    }

    #[test]
    fn empty_results_keep_minimum_height_for_empty_state_text() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let rect = CommandPaletteDesc::resolve_adaptive_rect(560.0, 0, COMMAND_ROW, viewport);
        assert!(
            rect.height() >= COMMAND_INPUT + COMMAND_EMPTY_STATE_HEIGHT - 0.01,
            "empty results must not collapse to bare 32px input"
        );
        let desc = CommandPaletteDesc::new(rect).with_empty_label("Nothing matched");
        assert_eq!(desc.empty_label, "Nothing matched");
        assert!(desc.list_rect().height() >= COMMAND_EMPTY_STATE_HEIGHT - 0.01);
    }

    #[test]
    fn ensure_selected_visible_tracks_keyboard_navigation() {
        let cmds: Vec<Command> = (0..15)
            .map(|i| Command::new(i + 1, format!("Command {i}"), "General"))
            .collect();
        let mut st = CommandPaletteState::new(cmds);
        st.open();
        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 560.0, COMMAND_INPUT + COMMAND_ROW * 4.0));
        assert_eq!(st.scroll_y, 0.0);

        st.selected = 7;
        assert!(st.ensure_selected_visible(&desc));
        assert!((st.scroll_y - COMMAND_ROW * 4.0).abs() < 0.01);

        st.selected = 2;
        assert!(st.ensure_selected_visible(&desc));
        assert!((st.scroll_y - COMMAND_ROW * 2.0).abs() < 0.01);

        assert!(st.move_selection_in_viewport(&desc, -3));
        assert_eq!(st.selected, 14);
        assert!((st.scroll_y - st.max_scroll_y(&desc)).abs() < 0.01);
    }

    #[test]
    fn open_preserving_query_keeps_existing_query() {
        let mut st = state();
        st.set_query("open");
        st.selected = 1;
        st.close();
        st.open_preserving_query();
        assert!(st.open);
        assert_eq!(st.query(), "open");
        assert_eq!(st.selected, 1);
    }

    #[test]
    fn disabled_command_suppresses_hit_and_exposes_reason() {
        let mut st = CommandPaletteState::new(vec![
            Command::new(1, "Unavailable Action", "System")
                .with_disabled_reason("Requires active selection"),
        ]);
        st.open();
        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 560.0, 120.0));
        let out = emit_command_row(
            &desc,
            &st,
            0,
            ControlState::default(),
            &[],
            &[],
            CommandPaletteTokens::standard(),
        );
        assert!(out.hit.is_none());
        assert!(!out.focusable);
        let a11y = out.a11y.expect("disabled command row exposes a11y");
        assert!(a11y.disabled);
        assert_eq!(a11y.role, Role::ListBoxOption);
        assert!(a11y.description.contains("Requires active selection"));
    }

    #[test]
    fn group_headers_empty_dual_actions_and_disabled_reason_emit_correctly() {
        let mut st = CommandPaletteState::new(vec![
            Command::new(1, "Open File", "File").with_shortcut("Ctrl+O"),
            Command::new(2, "Save File", "File").with_disabled_reason("No active document"),
            Command::new(3, "Toggle Theme", "View"),
        ]);
        st.record_use(3);
        st.open();

        let desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, 560.0, 260.0))
            .with_group_headers(true)
            .with_group_labels("Recent", "All Commands")
            .with_empty_actions("Clear filter", "Keyboard Shortcuts")
            .with_disabled_fallback_reason("Unavailable");

        // 1. 空查询下置顶「Recent」分组头，其余命令按 `group` 分组，且 `↑/↓` 自动跳过分组头。
        let rows = st.display_rows(&desc);
        assert!(matches!(
            rows.first(),
            Some(CommandPaletteDisplayRow::GroupHeader { label, count: 1 }) if label == "Recent"
        ));
        assert!(rows.iter().any(|r| matches!(
            r,
            CommandPaletteDisplayRow::GroupHeader { label, count: 2 } if label == "File"
        )));
        let cmd_rows: Vec<usize> = rows
            .iter()
            .filter_map(|r| match r {
                CommandPaletteDisplayRow::Command { result_index, .. } => Some(*result_index),
                CommandPaletteDisplayRow::GroupHeader { .. } => None,
            })
            .collect();
        assert_eq!(cmd_rows, vec![0, 1, 2]);
        assert!(st.move_selection(1));
        assert_eq!(st.selected, 1);

        // 2. 分组头与空态双按钮操作区均正确发射无障碍语义与独立点击区域。
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let tokens = CommandPaletteTokens::standard();

        let header_out = emit_command_group_header(
            &desc,
            Rect::new(0.0, 32.0, 560.0, COMMAND_GROUP_HEADER_HEIGHT),
            "File",
            2,
            tokens,
            &mut text_ctx,
        );
        assert!(header_out.hit.is_none());
        assert!(!header_out.focusable);
        assert_eq!(header_out.a11y.expect("header a11y").role, Role::Heading);

        // 3. 禁用命令展示富禁用原因且保留 `Role::ListBoxOption` 语义。
        let disabled_idx = st
            .results()
            .iter()
            .position(|&idx| st.commands[idx].id == 2)
            .expect("disabled cmd result");
        let disabled_out = emit_command_row_at_rect_with_text_ctx(
            &desc,
            &st,
            1,
            disabled_idx,
            Rect::new(0.0, 88.0, 560.0, COMMAND_ROW),
            ControlState::default(),
            13.0,
            tokens,
            None,
            &mut text_ctx,
        );
        assert!(disabled_out.hit.is_none());
        let disabled_a11y = disabled_out.a11y.expect("disabled a11y");
        assert_eq!(disabled_a11y.role, Role::ListBoxOption);
        assert!(disabled_a11y.disabled);
        assert!(disabled_a11y.description.contains("No active document"));

        // 4. 无匹配查询时，空态双按钮操作区渲染两个可点击 `Role::Button` 控件。
        st.set_query("zzz_no_match");
        let empty_desc = desc.clone();
        let empty_rect =
            empty_desc.resolve_adaptive_rect_for_state(&st, Rect::new(0.0, 0.0, 1280.0, 720.0));
        assert!(empty_rect.height() >= COMMAND_INPUT + COMMAND_EMPTY_WITH_ACTIONS_HEIGHT);
        let empty_out = emit_command_palette_empty_state(
            &CommandPaletteDesc {
                rect: empty_rect,
                ..empty_desc
            },
            0xABCD,
            true,
            tokens,
            &mut text_ctx,
        );
        assert_eq!(empty_out.sub_hits.len(), 2);
        assert_eq!(empty_out.sub_a11y.len(), 2);
        assert!(empty_out
            .sub_a11y
            .iter()
            .all(|(_, node)| node.role == Role::Button));
    }
}
