//! 命令面板宿主控制器与浮层渲染入口（载体无关、零磁盘 I/O）。
//!
//! 封装 [`unbound_widgets::CommandPaletteState`] 与 `unbound-app` 重导出的
//! [`CommandRegistry`] / [`KeymapOverrides`]，提供：
//! - 打开/关闭生命周期与焦点归还（遵循统一 Overlay / Esc 退栈契约，ADR-0165/0166）；
//! - 与命令注册表和快捷键覆盖表的实时同步（保留 `recency` 与检索状态）；
//! - 最近使用 `recency` 权重追踪（仅作匹配平局加权，绝不提升不匹配项）；
//! - 查询输入与上下键/Enter/Esc 键盘归约（尊重 IME 组合态）；
//! - 对接 `ViewBuilder::command_palette` 的声明式浮层渲染入口。
//!
//! 本模块不自动接管全局热键，不强绑标签栏或窗口外壳，也不硬编码任何业务快捷键冲突表。

use unbound_app::prelude::{NodeId, Rect};
use unbound_app::{CommandId, CommandRegistry, FocusId, KeymapOverrides, PlatformKey, ViewBuilder};
use unbound_i18n::{Locale, global_locale};
use unbound_widgets::{
    COMMAND_INPUT, COMMAND_PALETTE_EMPTY_PRIMARY_ACTION_ID,
    COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID, Command, CommandPaletteDesc, CommandPaletteState,
    TextInputEvent, command_palette_empty_primary_node, command_palette_empty_secondary_node,
};

use crate::i18n::SurfaceStrings;

/// 默认命令面板宿主浮层键（`UB_CPHOST`）。
///
/// 下游宿主可在同一窗口挂载多个命令面板实例时通过 [`CommandPaletteHostConfig::overlay_key`] 覆写。
pub const DEFAULT_COMMAND_PALETTE_OVERLAY_KEY: u64 = 0x5542_4350_484F_5354;

/// 默认命令面板逻辑宽度。
pub const DEFAULT_COMMAND_PALETTE_WIDTH: f32 = 560.0;

/// 默认单行命令高度（对齐 WinUI `MenuFlyoutThemeMinHeight = 32`）。
pub const DEFAULT_COMMAND_PALETTE_ROW_HEIGHT: f32 = 32.0;

/// 未显式传入视口时的默认键盘翻页/滚动同步可见行数。
pub const DEFAULT_COMMAND_PALETTE_PAGE_ROWS: usize = 8;

/// 命令面板宿主配置（纯值对象，不含任何业务快捷键或宿主载体耦合）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandPaletteHostConfig {
    /// 声明式浮层稳定键，用于接入 `ViewBuilder::command_palette` 与 `OverlayManager`。
    pub overlay_key: u64,
    /// 首选面板宽度（实际渲染时会依据视口安全区自适应钳制）。
    pub preferred_width: f32,
    /// 单行命令逻辑高度。
    pub row_height: f32,
    /// 最大可见行数（默认 `usize::MAX`，随视口安全区自适应展开）。
    pub max_rows: usize,
    /// 可选显式语种覆写；为 `None` 时读取全局当前语种 [`global_locale`]。
    pub locale: Option<Locale>,
}

impl Default for CommandPaletteHostConfig {
    fn default() -> Self {
        Self {
            overlay_key: DEFAULT_COMMAND_PALETTE_OVERLAY_KEY,
            preferred_width: DEFAULT_COMMAND_PALETTE_WIDTH,
            row_height: DEFAULT_COMMAND_PALETTE_ROW_HEIGHT,
            max_rows: usize::MAX,
            locale: None,
        }
    }
}

/// 命令面板宿主向外发出的离散语义事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandPaletteHostEvent {
    /// 命令面板已打开。
    Opened,
    /// 命令面板已关闭（由 `Esc` 或宿主主动调用 `close()` 触发），携带待归还的焦点目标。
    Closed { restore_focus: Option<FocusId> },
    /// 用户确认执行了某条命令；面板已自动关闭并记录 `recency`，携带待归还的焦点目标。
    Executed {
        command_id: Option<CommandId>,
        id: u64,
        restore_focus: Option<FocusId>,
    },
    /// 当前高亮索引发生变化。
    SelectionChanged {
        selected: usize,
        command_id: Option<CommandId>,
        id: u64,
    },
    /// 查询字符串发生变化。
    QueryChanged { query: String },
    /// 用户点击了空态次动作（打开键盘快捷键/引导页）。
    OpenShortcutsRequested,
}

/// 载体无关的命令面板宿主控制器。
///
/// 以 [`CommandPaletteState`] 为唯一命令状态真相源，维护打开前焦点快照以便在关闭或执行后
/// 确定性归还焦点（符合统一 Overlay / Esc 退栈契约）。
#[derive(Clone, Debug, PartialEq)]
pub struct CommandPaletteHost {
    state: CommandPaletteState,
    previous_focus: Option<FocusId>,
    config: CommandPaletteHostConfig,
    scroll_viewport: Option<Rect>,
}

impl CommandPaletteHost {
    /// 基于给定命令清单创建关闭状态的命令面板宿主。
    #[must_use]
    pub fn new(commands: Vec<Command>) -> Self {
        Self {
            state: CommandPaletteState::new(commands),
            previous_focus: None,
            config: CommandPaletteHostConfig::default(),
            scroll_viewport: None,
        }
    }

    /// 从中心化 [`CommandRegistry`] 与 [`KeymapOverrides`] 构建命令面板宿主。
    #[must_use]
    pub fn from_registry(registry: &CommandRegistry, overrides: &KeymapOverrides) -> Self {
        Self {
            state: CommandPaletteState::from_registry(registry, overrides),
            previous_focus: None,
            config: CommandPaletteHostConfig::default(),
            scroll_viewport: None,
        }
    }

    /// 覆写宿主配置。
    #[must_use]
    pub fn with_config(mut self, config: CommandPaletteHostConfig) -> Self {
        self.config = config;
        self
    }

    /// 记录最近一次宿主视口矩形，用于键盘导航与翻页时同步 `scroll_y`。
    ///
    /// 非有限浮点（`NaN`/`±Inf`）或非正尺寸视口将被安全忽略并清空缓存。
    pub fn set_scroll_viewport(&mut self, viewport: Rect) {
        self.scroll_viewport = sanitize_viewport_rect(viewport);
    }

    /// 返回当前宿主配置。
    #[must_use]
    pub const fn config(&self) -> &CommandPaletteHostConfig {
        &self.config
    }

    /// 只读访问底层 [`CommandPaletteState`]。
    #[must_use]
    pub const fn state(&self) -> &CommandPaletteState {
        &self.state
    }

    /// 可变访问底层 [`CommandPaletteState`]。
    pub fn state_mut(&mut self) -> &mut CommandPaletteState {
        &mut self.state
    }

    /// 命令面板当前是否处于打开状态。
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.state.open
    }

    /// 返回打开面板时记录的待归还焦点目标。
    #[must_use]
    pub const fn previous_focus(&self) -> Option<FocusId> {
        self.previous_focus
    }

    /// 返回当前查询文本。
    #[must_use]
    pub fn query(&self) -> &str {
        self.state.query()
    }

    /// 返回当前高亮结果下标。
    #[must_use]
    pub const fn selected_index(&self) -> usize {
        self.state.selected
    }

    /// 返回当前高亮命令（若有）。
    #[must_use]
    pub fn selected_command(&self) -> Option<&Command> {
        self.state.selected_command()
    }

    /// 返回当前匹配结果在 `state.commands` 中的下标列表（按综合得分与平局 `recency` 排序）。
    #[must_use]
    pub fn results(&self) -> Vec<usize> {
        self.state.results()
    }

    /// 打开命令面板并记录关闭时待归还的焦点目标。
    ///
    /// 若面板已打开且此前已保存焦点目标，则保留最初的焦点快照以避免误覆写。
    pub fn open(&mut self, previous_focus: Option<FocusId>) -> CommandPaletteHostEvent {
        if !self.state.open || self.previous_focus.is_none() {
            self.previous_focus = previous_focus;
        }
        self.state.open();
        CommandPaletteHostEvent::Opened
    }

    /// 打开命令面板并保留上次查询文本与滚动位置（按需由宿主调用）。
    pub fn open_preserving_query(
        &mut self,
        previous_focus: Option<FocusId>,
    ) -> CommandPaletteHostEvent {
        if !self.state.open || self.previous_focus.is_none() {
            self.previous_focus = previous_focus;
        }
        self.state.open_preserving_query();
        self.sync_scroll_to_selected();
        CommandPaletteHostEvent::Opened
    }

    /// 关闭命令面板并产出携带待归还焦点目标的 [`CommandPaletteHostEvent::Closed`] 事件。
    ///
    /// 若面板本身已处于关闭状态则返回 `None`。
    pub fn close(&mut self) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        self.state.close();
        let restore_focus = self.previous_focus.take();
        Some(CommandPaletteHostEvent::Closed { restore_focus })
    }

    /// 仅刷新现有命令条目对应的结构化快捷键展示规格（委托 [`CommandPaletteState::sync_shortcuts`]）。
    pub fn sync_shortcuts(&mut self, registry: &CommandRegistry, overrides: &KeymapOverrides) {
        self.state.sync_shortcuts(registry, overrides);
    }

    /// 从最新 [`CommandRegistry`] 与 [`KeymapOverrides`] 全量同步命令列表与快捷键显示。
    ///
    /// 保留当前的 `open`、`query`、`scroll_y` 与 `recency` 记录，并在结果集缩减时自动钳制 `selected`。
    pub fn sync_from_registry(&mut self, registry: &CommandRegistry, overrides: &KeymapOverrides) {
        let refreshed = CommandPaletteState::from_registry(registry, overrides);
        self.state.commands = refreshed.commands;
        self.clamp_selection();
    }

    /// 记录指定命令数值标识的一次使用（用于匹配平局时的 `recency` 加权）。
    pub fn record_use(&mut self, id: u64) {
        self.state.record_use(id);
    }

    /// 按语义 [`CommandId`] 记录一次使用；找到匹配命令时返回 `true`。
    pub fn record_command_use(&mut self, command_id: &CommandId) -> bool {
        let matched_id = self
            .state
            .commands
            .iter()
            .find(|cmd| cmd.command_id.as_ref() == Some(command_id))
            .map(|cmd| cmd.id);
        if let Some(id) = matched_id {
            self.state.record_use(id);
            true
        } else {
            false
        }
    }

    /// 获取指定命令数值标识当前的 `recency` 权重计数。
    #[must_use]
    pub fn recency(&self, id: u64) -> u32 {
        self.state.recency(id)
    }

    /// 替换当前查询字符串并重置高亮索引。
    pub fn set_query(&mut self, query: impl Into<String>) -> CommandPaletteHostEvent {
        self.state.set_query(query);
        CommandPaletteHostEvent::QueryChanged {
            query: self.state.query().to_owned(),
        }
    }

    /// 归约来自底层输入框的文本编辑/IME 事件。
    pub fn reduce_text(&mut self, event: TextInputEvent) -> Option<CommandPaletteHostEvent> {
        let outcome = self.state.reduce_text(event);
        outcome
            .changed
            .then(|| CommandPaletteHostEvent::QueryChanged {
                query: self.state.query().to_owned(),
            })
    }

    /// 按增量移动当前高亮项（在结果列表首尾循环），并同步纵向滚动偏移。
    pub fn move_selection(&mut self, delta: isize) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        if !self.state.move_selection(delta) {
            return None;
        }
        self.sync_scroll_to_selected();
        self.selected_event()
    }

    /// 确认执行当前高亮命令，自动记录 `recency` 并关闭面板以归还焦点。
    ///
    /// 若当前高亮命令被标记为禁用（`!enabled`），返回 `None` 且不关闭面板。
    pub fn confirm_selected(&mut self) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        let (id, command_id) = {
            let selected = self.state.selected_command()?;
            if !selected.enabled {
                return None;
            }
            (selected.id, selected.command_id.clone())
        };
        self.state.record_use(id);
        self.state.close();
        let restore_focus = self.previous_focus.take();
        Some(CommandPaletteHostEvent::Executed {
            command_id,
            id,
            restore_focus,
        })
    }

    /// 归约命令面板激活期间的键盘事件。
    ///
    /// - `ArrowDown` / `ArrowUp`：循环移动高亮项并滚动跟随；
    /// - `PageDown` / `PageUp`：按可见页行数移动高亮项并滚动跟随（钳制在首尾边界）；
    /// - `Home` / `End`：跳转至首项或末项并滚动跟随；
    /// - `Enter`：执行当前高亮项并关闭面板（IME 组合态或禁用命令下忽略）；
    /// - `Escape`：遵循 `IME 组合态 → 清空非空查询 → 关闭面板并归还焦点` 顺序。
    pub fn handle_key(&mut self, key: &PlatformKey) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        let PlatformKey::Named(name) = key else {
            return None;
        };
        if self.state.is_composing() && (name == "Enter" || name == "Escape") {
            return None;
        }
        match name.as_str() {
            "ArrowDown" => self.move_selection(1),
            "ArrowUp" => self.move_selection(-1),
            "PageDown" => {
                let len = self.state.results().len();
                if len == 0 {
                    None
                } else {
                    let step = self.page_rows_for_total(len);
                    self.select_absolute_with_len(self.state.selected.saturating_add(step), len)
                }
            }
            "PageUp" => {
                let len = self.state.results().len();
                if len == 0 {
                    None
                } else {
                    let step = self.page_rows_for_total(len);
                    self.select_absolute_with_len(self.state.selected.saturating_sub(step), len)
                }
            }
            "Home" => self.select_absolute(0),
            "End" => {
                let len = self.state.results().len();
                if len == 0 {
                    None
                } else {
                    self.select_absolute_with_len(len.saturating_sub(1), len)
                }
            }
            "Enter" => self.confirm_selected(),
            "Escape" => {
                if !self.state.query().is_empty() {
                    Some(self.set_query(""))
                } else {
                    self.close()
                }
            }
            _ => None,
        }
    }

    /// 解析当前宿主使用的 7 语种静态词典文案表。
    #[must_use]
    pub fn localized_strings(&self) -> SurfaceStrings {
        let locale = self.config.locale.unwrap_or_else(global_locale);
        SurfaceStrings::for_locale(locale)
    }

    /// 返回空匹配结果时的本地化提示文案。
    #[must_use]
    pub fn empty_state_label(&self) -> &'static str {
        self.localized_strings().command_palette_empty
    }

    /// 返回「最近使用」分组的本地化标题文案（供宿主/降级渲染消费）。
    #[must_use]
    pub fn section_recent_label(&self) -> &'static str {
        self.localized_strings().command_palette_section_recent
    }

    /// 返回「全部命令」分组的本地化标题文案（供宿主/降级渲染消费）。
    #[must_use]
    pub fn section_all_label(&self) -> &'static str {
        self.localized_strings().command_palette_section_all
    }

    /// 返回「键盘快捷键」直达入口的本地化文案（供宿主/空态次动作消费）。
    #[must_use]
    pub fn open_shortcuts_label(&self) -> &'static str {
        self.localized_strings().command_palette_open_shortcuts
    }

    /// 返回「清空筛选」空态主动作的本地化文案。
    #[must_use]
    pub fn clear_filter_label(&self) -> &'static str {
        self.localized_strings().command_palette_clear_filter
    }

    /// 返回禁用命令缺失具体原因时的本地化默认提示文案。
    #[must_use]
    pub fn disabled_hint_label(&self) -> &'static str {
        self.localized_strings().command_palette_disabled_hint
    }

    /// 处理空态双按钮操作区点击（兼容静态动作常量与派生的子控件节点键）。
    pub fn handle_empty_action(
        &mut self,
        node_or_action_id: u64,
    ) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        let primary_node = command_palette_empty_primary_node(self.config.overlay_key);
        let secondary_node = command_palette_empty_secondary_node(self.config.overlay_key);
        if node_or_action_id == COMMAND_PALETTE_EMPTY_PRIMARY_ACTION_ID
            || node_or_action_id == primary_node
        {
            if !self.state.query().is_empty() {
                return Some(self.set_query(""));
            }
            return None;
        }
        if node_or_action_id == COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID
            || node_or_action_id == secondary_node
        {
            return Some(CommandPaletteHostEvent::OpenShortcutsRequested);
        }
        None
    }

    /// 返回当前匹配结果数量的本地化计数文案。
    #[must_use]
    pub fn count_label(&self) -> String {
        self.localized_strings()
            .fmt_command_palette_count(self.state.results().len())
    }

    /// 将当前匹配结果按是否具有 `recency > 0` 拆分为 `(recent, all)` 两组下标（仅空查询时区分）。
    #[must_use]
    pub fn partition_results(&self) -> (Vec<usize>, Vec<usize>) {
        let results = self.state.results();
        if !self.state.query().trim().is_empty() {
            return (Vec::new(), results);
        }
        let mut recent = Vec::new();
        let mut all = Vec::new();
        for idx in results {
            let is_recent = self
                .state
                .commands
                .get(idx)
                .is_some_and(|cmd| self.state.recency(cmd.id) > 0);
            if is_recent {
                recent.push(idx);
            } else {
                all.push(idx);
            }
        }
        (recent, all)
    }

    /// 构造供 [`ViewBuilder::command_palette`] 使用的纯描述符。
    ///
    /// 矩形高度置零以便由 `ViewBuilder::command_palette` 按实际结果数量与视口安全区自适应展开。
    #[must_use]
    pub fn build_desc(&self) -> CommandPaletteDesc {
        let strings = self.localized_strings();
        let width = sanitize_preferred_width(self.config.preferred_width);
        let mut desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, width, 0.0));
        desc.placeholder = strings.command_palette_placeholder.to_owned();
        desc.empty_label = strings.command_palette_empty.to_owned();
        desc.row_height = sanitize_row_height(self.config.row_height);
        desc.max_rows = self.config.max_rows;
        desc = desc
            .with_group_headers(true)
            .with_group_labels(
                strings.command_palette_section_recent,
                strings.command_palette_section_all,
            )
            .with_empty_actions(
                strings.command_palette_clear_filter,
                strings.command_palette_open_shortcuts,
            )
            .with_disabled_fallback_reason(strings.command_palette_disabled_hint);
        desc
    }

    fn scroll_desc_for_total(&self, total: usize) -> CommandPaletteDesc {
        let width = sanitize_preferred_width(self.config.preferred_width);
        let row_h = sanitize_row_height(self.config.row_height);
        let mut desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, width, 0.0));
        desc.row_height = row_h;
        desc.max_rows = self.config.max_rows;
        if let Some(vp) = self.scroll_viewport {
            desc = desc.adaptive_in_viewport(total, vp);
        } else {
            let max_h = COMMAND_INPUT + DEFAULT_COMMAND_PALETTE_PAGE_ROWS as f32 * row_h;
            desc.rect = Rect::new(0.0, 0.0, width, max_h);
        }
        desc
    }

    fn page_rows_for_total(&self, total: usize) -> usize {
        let desc = self.scroll_desc_for_total(total);
        let row_h = sanitize_row_height(desc.row_height);
        let list_h = desc.list_rect().size.y;
        if !list_h.is_finite() || list_h <= 0.0 {
            DEFAULT_COMMAND_PALETTE_PAGE_ROWS
        } else {
            let rows = (list_h / row_h).floor();
            if rows.is_finite() && rows >= 1.0 {
                rows as usize
            } else {
                DEFAULT_COMMAND_PALETTE_PAGE_ROWS
            }
        }
    }

    fn sync_scroll_to_selected_with_total(&mut self, total: usize) {
        let desc = self.scroll_desc_for_total(total);
        let _ = self.state.ensure_selected_visible(&desc);
    }

    fn sync_scroll_to_selected(&mut self) {
        let total = self.state.results().len();
        self.sync_scroll_to_selected_with_total(total);
    }

    fn select_absolute(&mut self, target: usize) -> Option<CommandPaletteHostEvent> {
        let len = self.state.results().len();
        self.select_absolute_with_len(target, len)
    }

    fn select_absolute_with_len(
        &mut self,
        target: usize,
        len: usize,
    ) -> Option<CommandPaletteHostEvent> {
        if len == 0 {
            return None;
        }
        let clamped = target.min(len.saturating_sub(1));
        if clamped == self.state.selected {
            return None;
        }
        self.state.selected = clamped;
        self.sync_scroll_to_selected_with_total(len);
        self.selected_event()
    }

    fn selected_event(&self) -> Option<CommandPaletteHostEvent> {
        let cmd = self.state.selected_command()?;
        Some(CommandPaletteHostEvent::SelectionChanged {
            selected: self.state.selected,
            command_id: cmd.command_id.clone(),
            id: cmd.id,
        })
    }

    fn clamp_selection(&mut self) {
        let len = self.state.results().len();
        if len == 0 {
            self.state.selected = 0;
        } else if self.state.selected >= len {
            self.state.selected = len.saturating_sub(1);
        }
        self.sync_scroll_to_selected_with_total(len);
    }
}

#[must_use]
fn sanitize_preferred_width(width: f32) -> f32 {
    if width.is_finite() {
        width.max(200.0)
    } else {
        DEFAULT_COMMAND_PALETTE_WIDTH
    }
}

#[must_use]
fn sanitize_row_height(height: f32) -> f32 {
    if height.is_finite() && height > 0.0 {
        height.max(1.0)
    } else {
        DEFAULT_COMMAND_PALETTE_ROW_HEIGHT
    }
}

#[must_use]
fn sanitize_viewport_rect(rect: Rect) -> Option<Rect> {
    if rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
        && rect.size.x > 0.0
        && rect.size.y > 0.0
    {
        Some(rect)
    } else {
        None
    }
}

/// 声明式命令面板浮层渲染入口。
///
/// 面板关闭时直接返回 `None`（零节点分配）；打开时委托 [`ViewBuilder::command_palette`]
/// 挂载至统一模态浮层层段（自动接入 `OverlayManager` 焦点陷阱、自动入焦、`Esc` 退栈与
/// `SurfaceChrome::overlay` 渲染，遵循 ADR-0165/0166）。
pub fn render_command_palette_overlay(
    ui: &mut ViewBuilder<'_>,
    host: &CommandPaletteHost,
) -> Option<NodeId> {
    if !host.is_open() {
        return None;
    }
    Some(ui.command_palette(host.config().overlay_key, host.build_desc(), host.state()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_i18n::Locale;

    fn sample_commands() -> Vec<Command> {
        let mut first = Command::new(10, "Open File", "File");
        first.command_id = Some(CommandId::from("surface.open_file"));
        vec![
            first,
            Command::new(20, "Open Folder", "File"),
            Command::new(30, "Close Window", "Window"),
        ]
    }

    #[test]
    fn open_and_close_restore_previous_focus() {
        let mut host = CommandPaletteHost::new(sample_commands());
        let caller_focus = FocusId::new(42);
        assert!(!host.is_open());
        assert_eq!(host.close(), None);

        assert_eq!(
            host.open(Some(caller_focus)),
            CommandPaletteHostEvent::Opened
        );
        assert!(host.is_open());
        assert_eq!(host.previous_focus(), Some(caller_focus));

        // 重复打开不会覆盖最初记录的调用方焦点。
        assert_eq!(
            host.open(Some(FocusId::new(99))),
            CommandPaletteHostEvent::Opened
        );
        assert_eq!(host.previous_focus(), Some(caller_focus));

        let ev = host.handle_key(&PlatformKey::Named("Escape".to_owned()));
        assert_eq!(
            ev,
            Some(CommandPaletteHostEvent::Closed {
                restore_focus: Some(caller_focus),
            })
        );
        assert!(!host.is_open());
        assert_eq!(host.previous_focus(), None);
    }

    #[test]
    fn query_filtering_and_keyboard_navigation_wrap_around() {
        let mut host = CommandPaletteHost::new(sample_commands());
        host.open(Some(FocusId::new(7)));

        let q_ev = host.set_query("open");
        assert_eq!(
            q_ev,
            CommandPaletteHostEvent::QueryChanged {
                query: "open".to_owned(),
            }
        );
        assert_eq!(host.results().len(), 2);
        assert_eq!(host.selected_index(), 0);

        let down = host.handle_key(&PlatformKey::Named("ArrowDown".to_owned()));
        assert_eq!(
            down,
            Some(CommandPaletteHostEvent::SelectionChanged {
                selected: 1,
                command_id: None,
                id: 20,
            })
        );

        let wrap = host.handle_key(&PlatformKey::Named("ArrowDown".to_owned()));
        assert_eq!(
            wrap,
            Some(CommandPaletteHostEvent::SelectionChanged {
                selected: 0,
                command_id: Some(CommandId::from("surface.open_file")),
                id: 10,
            })
        );

        let up_wrap = host.handle_key(&PlatformKey::Named("ArrowUp".to_owned()));
        assert_eq!(
            up_wrap,
            Some(CommandPaletteHostEvent::SelectionChanged {
                selected: 1,
                command_id: None,
                id: 20,
            })
        );
    }

    #[test]
    fn confirm_records_recency_and_closes_with_focus_restore() {
        let mut host = CommandPaletteHost::new(sample_commands());
        let caller_focus = FocusId::new(123);
        host.open(Some(caller_focus));
        let _ = host.handle_key(&PlatformKey::Named("ArrowDown".to_owned()));

        let exec = host.handle_key(&PlatformKey::Named("Enter".to_owned()));
        assert_eq!(
            exec,
            Some(CommandPaletteHostEvent::Executed {
                command_id: None,
                id: 20,
                restore_focus: Some(caller_focus),
            })
        );
        assert!(!host.is_open());
        assert!(host.recency(20) > 0);
        assert_eq!(host.recency(10), 0);

        // 重新打开后空查询按最近使用优先排序，同时不提升不匹配的查询结果。
        host.open(Some(caller_focus));
        assert_eq!(host.selected_command().map(|c| c.id), Some(20));

        host.set_query("close");
        let results = host.results();
        assert_eq!(results.len(), 1);
        assert_eq!(host.selected_command().map(|c| c.id), Some(30));
    }

    #[test]
    fn sync_from_registry_preserves_recency_and_query() {
        let registry = CommandRegistry::new();
        let overrides = KeymapOverrides::new();
        let mut host = CommandPaletteHost::from_registry(&registry, &overrides);
        host.open(None);
        host.set_query("alpha");
        host.record_use(999);

        let next_registry = CommandRegistry::new();
        host.sync_from_registry(&next_registry, &overrides);
        assert!(host.is_open());
        assert_eq!(host.query(), "alpha");
        assert_eq!(host.recency(999), 1);
        assert_eq!(host.selected_index(), 0);
    }

    #[test]
    fn localized_desc_covers_all_seven_locales() {
        for locale in Locale::ALL {
            let host =
                CommandPaletteHost::new(sample_commands()).with_config(CommandPaletteHostConfig {
                    locale: Some(locale),
                    ..Default::default()
                });
            let desc = host.build_desc();
            assert!(!desc.placeholder.trim().is_empty());
            assert!(desc.rect.width() >= 200.0);
            assert_eq!(desc.rect.height(), 0.0);

            let strings = crate::i18n::SurfaceStrings::for_locale(locale);
            for key_text in [
                strings.command_palette_empty,
                strings.command_palette_open_shortcuts,
                strings.command_palette_clear_filter,
                strings.command_palette_disabled_hint,
                strings.command_palette_section_all,
                strings.command_palette_section_recent,
                strings.command_palette_title,
                strings.history_panel_mode_embedded,
            ] {
                assert!(
                    !key_text.trim().is_empty(),
                    "empty scalar key for {locale:?}"
                );
            }
            assert!(desc.show_group_headers);
            assert_eq!(
                desc.empty_primary_action.as_deref(),
                Some(strings.command_palette_clear_filter)
            );
            assert_eq!(
                desc.empty_secondary_action.as_deref(),
                Some(strings.command_palette_open_shortcuts)
            );
            assert_eq!(
                desc.disabled_fallback_reason.as_deref(),
                Some(strings.command_palette_disabled_hint)
            );
            for count in [0, 1, 5] {
                assert!(
                    !strings.fmt_command_palette_count(count).trim().is_empty(),
                    "empty command_palette_count for {locale:?}/{count}"
                );
                assert!(
                    !strings.fmt_history_panel_count(count).trim().is_empty(),
                    "empty history_panel_count for {locale:?}/{count}"
                );
            }
        }
    }

    #[test]
    fn ime_composing_blocks_enter_and_escape() {
        let mut host = CommandPaletteHost::new(sample_commands());
        host.open(Some(FocusId::new(1)));
        host.state_mut().reduce_text(TextInputEvent::ImePreedit {
            text: "kai".to_owned(),
            cursor: Some(3),
        });
        assert!(host.state().is_composing());
        assert_eq!(
            host.handle_key(&PlatformKey::Named("Enter".to_owned())),
            None
        );
        assert_eq!(
            host.handle_key(&PlatformKey::Named("Escape".to_owned())),
            None
        );
        assert!(host.is_open());
    }

    #[test]
    fn escape_clears_query_before_closing() {
        let mut host = CommandPaletteHost::new(sample_commands());
        let caller_focus = FocusId::new(11);
        host.open(Some(caller_focus));
        host.set_query("open");

        let first_esc = host.handle_key(&PlatformKey::Named("Escape".to_owned()));
        assert_eq!(
            first_esc,
            Some(CommandPaletteHostEvent::QueryChanged {
                query: String::new(),
            })
        );
        assert!(host.is_open());
        assert!(host.query().is_empty());

        let second_esc = host.handle_key(&PlatformKey::Named("Escape".to_owned()));
        assert_eq!(
            second_esc,
            Some(CommandPaletteHostEvent::Closed {
                restore_focus: Some(caller_focus),
            })
        );
        assert!(!host.is_open());
    }

    #[test]
    fn page_navigation_syncs_scroll_and_clamps_bounds() {
        let cmds: Vec<Command> = (0..20)
            .map(|i| Command::new(i + 1, format!("Command {i}"), "General"))
            .collect();
        let mut host = CommandPaletteHost::new(cmds);
        host.open(Some(FocusId::new(5)));
        host.set_scroll_viewport(Rect::new(0.0, 0.0, 1280.0, 260.0));

        let pgdn = host.handle_key(&PlatformKey::Named("PageDown".to_owned()));
        assert!(matches!(
            pgdn,
            Some(CommandPaletteHostEvent::SelectionChanged { .. })
        ));
        assert!(host.selected_index() > 0);
        assert!(host.state().scroll_y > 0.0);

        let end = host.handle_key(&PlatformKey::Named("End".to_owned()));
        assert!(matches!(
            end,
            Some(CommandPaletteHostEvent::SelectionChanged { selected: 19, .. })
        ));
        assert!(host.state().scroll_y > 0.0);

        let pgup = host.handle_key(&PlatformKey::Named("PageUp".to_owned()));
        assert!(matches!(
            pgup,
            Some(CommandPaletteHostEvent::SelectionChanged { .. })
        ));
        assert!(host.selected_index() < 19);

        let home = host.handle_key(&PlatformKey::Named("Home".to_owned()));
        assert!(matches!(
            home,
            Some(CommandPaletteHostEvent::SelectionChanged { selected: 0, .. })
        ));
        assert_eq!(host.state().scroll_y, 0.0);
    }

    #[test]
    fn disabled_command_cannot_be_confirmed() {
        let caller_focus = FocusId::new(88);
        let mut host = CommandPaletteHost::new(vec![
            Command::new(100, "Disabled Action", "System").with_disabled_reason("Not available"),
        ]);
        host.open(Some(caller_focus));
        assert_eq!(
            host.handle_key(&PlatformKey::Named("Enter".to_owned())),
            None
        );
        assert!(host.is_open());
        assert_eq!(host.recency(100), 0);
        assert_eq!(host.previous_focus(), Some(caller_focus));
    }

    #[test]
    fn partition_results_and_empty_label_follow_locale() {
        let mut host =
            CommandPaletteHost::new(sample_commands()).with_config(CommandPaletteHostConfig {
                locale: Some(Locale::ZhCn),
                ..Default::default()
            });
        host.open(None);
        host.record_use(30);
        let (recent, all) = host.partition_results();
        assert_eq!(recent, vec![2]);
        assert_eq!(all.len(), 2);

        let desc = host.build_desc();
        assert_eq!(desc.empty_label, host.empty_state_label());
        assert!(!host.section_recent_label().trim().is_empty());
        assert!(!host.section_all_label().trim().is_empty());
        assert!(!host.open_shortcuts_label().trim().is_empty());
        assert!(!host.clear_filter_label().trim().is_empty());
        assert!(!host.disabled_hint_label().trim().is_empty());
        assert!(!host.count_label().trim().is_empty());
    }

    #[test]
    fn handle_empty_action_clears_query_and_requests_shortcuts() {
        let mut host = CommandPaletteHost::new(sample_commands());
        host.open(Some(FocusId::new(1)));
        host.set_query("nonexistent");

        let primary_node = command_palette_empty_primary_node(host.config().overlay_key);
        let secondary_node = command_palette_empty_secondary_node(host.config().overlay_key);

        assert_eq!(
            host.handle_empty_action(primary_node),
            Some(CommandPaletteHostEvent::QueryChanged {
                query: String::new(),
            })
        );
        assert!(host.query().is_empty());
        assert_eq!(host.handle_empty_action(primary_node), None);

        assert_eq!(
            host.handle_empty_action(secondary_node),
            Some(CommandPaletteHostEvent::OpenShortcutsRequested)
        );
        assert_eq!(
            host.handle_empty_action(COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID),
            Some(CommandPaletteHostEvent::OpenShortcutsRequested)
        );
    }

    #[test]
    fn non_finite_and_negative_geometry_bounds_are_sanitized() {
        let mut host =
            CommandPaletteHost::new(sample_commands()).with_config(CommandPaletteHostConfig {
                preferred_width: f32::INFINITY,
                row_height: f32::NAN,
                ..CommandPaletteHostConfig::default()
            });
        host.set_scroll_viewport(Rect::new(f32::NAN, 0.0, -100.0, f32::INFINITY));
        assert!(host.scroll_viewport.is_none());

        let desc = host.build_desc();
        assert!(desc.rect.size.x.is_finite());
        assert_eq!(desc.rect.size.x, DEFAULT_COMMAND_PALETTE_WIDTH);
        assert!(desc.row_height.is_finite());
        assert_eq!(desc.row_height, DEFAULT_COMMAND_PALETTE_ROW_HEIGHT);

        host.open(None);
        let ev = host.handle_key(&PlatformKey::Named("PageDown".to_owned()));
        assert!(matches!(
            ev,
            Some(CommandPaletteHostEvent::SelectionChanged { selected: 2, .. })
        ));
        assert!(host.state().scroll_y.is_finite());
    }
}
