//! 开始页纯内存瞬态视图状态（严格遵循 ADR-0062 显式滚动持久化红线）。

use std::collections::BTreeSet;

use unbound_app::const_fnv1a_hash;
use unbound_math::Rect;
use unbound_widgets::{ScrollPersistence, ScrollableArea};

use super::model::{WelcomeLayoutMode, WelcomePageModel, WelcomeRecentItem};

/// 开始页主滚动区确定性语义标识键（供显式 `ScrollPersistence` 构造与哈希使用，ADR-0062）。
pub const WELCOME_SCROLL_PERSIST_KEY: &str = "welcome_system.content_scroll";

/// 最近项目单条移除或全部清空后的纯内存撤销缓冲快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WelcomeRecentUndoBuffer {
    /// 单条移除快照（保留原始索引位置以便撤销时精准还原顺序）。
    Single {
        /// 移除前的原始下标。
        index: usize,
        /// 被移除的最近项目完整快照。
        item: WelcomeRecentItem,
    },
    /// 全部清空快照（保留清空前的完整顺序）。
    ClearedAll(Vec<WelcomeRecentItem>),
}

impl WelcomeRecentUndoBuffer {
    /// 返回本次可撤销恢复的最近项目条数。
    #[must_use]
    pub fn count(&self) -> usize {
        match self {
            Self::Single { .. } => 1,
            Self::ClearedAll(items) => items.len(),
        }
    }

    /// 若为单条移除快照，返回该项目标题；全部清空快照返回 `None`。
    #[must_use]
    pub fn single_title(&self) -> Option<&str> {
        match self {
            Self::Single { item, .. } => Some(item.title.as_str()),
            Self::ClearedAll(_) => None,
        }
    }
}

/// 开始页纯内存瞬态视图状态。
///
/// 遵循 ADR-0062：主滚动容器 [`Self::content_scroll`] 显式声明 [`ScrollPersistence`]，
/// 默认使用 [`ScrollPersistence::Ephemeral`]（开始页属于瞬态引导视图，不落盘滚动位置）；
/// 宿主亦可通过 [`Self::with_scroll_persistence`] 按需覆写。
#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeViewState {
    /// 当前页面布局模式（工作区标签页 / 居中独立页）。
    pub layout_mode: WelcomeLayoutMode,
    /// 多步骤向导当前激活步骤索引（`0..step_count`）。
    pub current_step: usize,
    /// 多步骤向导总步数（由 [`Self::sync_from_model`] 自动同步；单页模式为 `0`）。
    pub step_count: usize,
    /// 当前处于展开状态的可折叠分组标识集合。
    pub expanded_sections: BTreeSet<String>,
    /// 已同步过的可折叠分组标识集合（用于区分新增分组与用户主动折叠态，避免刷新覆盖用户选择）。
    known_sections: BTreeSet<String>,
    /// 当前逻辑聚焦或最近激活的语义项标识（卡片/快捷操作/分组/最近项目）。
    pub focused_item_id: Option<String>,
    /// 当前指针悬停的语义项标识。
    pub hovered_item_id: Option<String>,
    /// 最近项目单条移除或全部清空后的纯内存撤销缓冲快照。
    pub recent_undo: Option<WelcomeRecentUndoBuffer>,
    /// 主内容滚动容器（显式声明 ADR-0062 `ScrollPersistence`）。
    pub content_scroll: ScrollableArea,
}

impl Default for WelcomeViewState {
    fn default() -> Self {
        Self::with_scroll_persistence(ScrollPersistence::Ephemeral)
    }
}

impl WelcomeViewState {
    /// 创建默认视图状态（`WorkspaceTab` + `ScrollPersistence::Ephemeral`）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 使用指定滚动持久化策略创建视图状态（显式遵守 ADR-0062）。
    #[must_use]
    pub fn with_scroll_persistence(persistence: ScrollPersistence) -> Self {
        let content_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(WELCOME_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            persistence,
        );
        Self {
            layout_mode: WelcomeLayoutMode::WorkspaceTab,
            current_step: 0,
            step_count: 0,
            expanded_sections: BTreeSet::new(),
            known_sections: BTreeSet::new(),
            focused_item_id: None,
            hovered_item_id: None,
            recent_undo: None,
            content_scroll,
        }
    }

    /// 从 [`WelcomePageModel`] 初始化视图状态，并同步各分组默认展开态。
    #[must_use]
    pub fn from_model(model: &WelcomePageModel) -> Self {
        let mut state = Self::new();
        state.sync_from_model(model);
        state
    }

    /// 指定页面布局模式。
    #[must_use]
    pub const fn with_layout_mode(mut self, layout_mode: WelcomeLayoutMode) -> Self {
        self.layout_mode = layout_mode;
        self
    }

    /// 设置初始激活步骤索引（若已知 `step_count` 则自动钳制）。
    #[must_use]
    pub fn with_current_step(mut self, step: usize) -> Self {
        self.current_step = if self.step_count == 0 {
            step
        } else {
            step.min(self.step_count - 1)
        };
        self
    }

    /// 返回当前已同步的向导总步数。
    #[must_use]
    pub const fn step_count(&self) -> usize {
        self.step_count
    }

    /// 安全切换当前向导步骤索引并执行边界校验；若步骤发生变化则重置滚动容器键以回到顶部并返回 `true`。
    pub fn set_step(&mut self, step: usize) -> bool {
        let clamped = if self.step_count == 0 {
            0
        } else {
            step.min(self.step_count - 1)
        };
        if self.current_step == clamped {
            false
        } else {
            self.current_step = clamped;
            self.reset_scroll_to_top();
            true
        }
    }

    /// 刷新主滚动容器键（按当前步骤派生确定性键）以促使运行时在换步后滚回顶部。
    pub fn reset_scroll_to_top(&mut self) {
        let step_salt = u32::try_from(self.current_step).unwrap_or(u32::MAX);
        self.content_scroll.id = const_fnv1a_hash(WELCOME_SCROLL_PERSIST_KEY, step_salt, 0);
    }

    /// 将模型中声明为默认展开的新增分组与向导步骤总数同步到视图状态，保留用户已主动折叠/展开的分组状态并裁剪已移除的分组标识。
    pub fn sync_from_model(&mut self, model: &WelcomePageModel) {
        let prev_step = self.current_step;
        self.step_count = model.steps.len();
        if self.step_count == 0 {
            self.current_step = 0;
        } else {
            self.current_step = self.current_step.min(self.step_count - 1);
        }
        if self.current_step != prev_step {
            self.reset_scroll_to_top();
        }

        let valid_ids: BTreeSet<&str> = model
            .sections
            .iter()
            .chain(model.steps.iter().flat_map(|step| step.sections.iter()))
            .map(|s| s.id.as_str())
            .collect();
        self.expanded_sections
            .retain(|id| valid_ids.contains(id.as_str()));
        self.known_sections
            .retain(|id| valid_ids.contains(id.as_str()));
        for section in model
            .sections
            .iter()
            .chain(model.steps.iter().flat_map(|step| step.sections.iter()))
        {
            if !section.collapsible {
                if !self.expanded_sections.contains(section.id.as_str()) {
                    self.expanded_sections.insert(section.id.clone());
                }
                if !self.known_sections.contains(section.id.as_str()) {
                    self.known_sections.insert(section.id.clone());
                }
            } else if !self.known_sections.contains(section.id.as_str()) {
                self.known_sections.insert(section.id.clone());
                if section.default_expanded && !self.expanded_sections.contains(section.id.as_str())
                {
                    self.expanded_sections.insert(section.id.clone());
                }
            }
        }
    }

    /// 查询指定分组当前是否处于展开状态。
    #[must_use]
    pub fn is_section_expanded(&self, section_id: &str) -> bool {
        self.expanded_sections.contains(section_id)
    }

    /// 显式设置指定分组的展开状态；若状态发生变化返回 `true`。
    pub fn set_section_expanded(&mut self, section_id: impl Into<String>, expanded: bool) -> bool {
        let id = section_id.into();
        if expanded {
            self.expanded_sections.insert(id)
        } else {
            self.expanded_sections.remove(&id)
        }
    }

    /// 切换指定分组展开状态，返回切换后是否处于展开态。
    pub fn toggle_section(&mut self, section_id: impl Into<String>) -> bool {
        let id = section_id.into();
        if self.expanded_sections.contains(&id) {
            self.expanded_sections.remove(&id);
            false
        } else {
            self.expanded_sections.insert(id);
            true
        }
    }

    /// 更新当前逻辑聚焦项标识。
    pub fn set_focused_item(&mut self, item_id: Option<String>) {
        self.focused_item_id = item_id;
    }

    /// 更新当前悬停项标识。
    pub fn set_hovered_item(&mut self, item_id: Option<String>) {
        self.hovered_item_id = item_id;
    }

    /// 当前是否存在待撤销的最近项目删除/清空快照。
    #[must_use]
    pub const fn has_recent_undo(&self) -> bool {
        self.recent_undo.is_some()
    }

    /// 显式丢弃当前最近项目撤销缓冲快照；若原本存在快照返回 `true`。
    pub fn clear_recent_undo(&mut self) -> bool {
        self.recent_undo.take().is_some()
    }

    /// 返回主滚动容器当前声明的滚动持久化策略（ADR-0062）。
    #[must_use]
    pub const fn scroll_persistence(&self) -> &ScrollPersistence {
        &self.content_scroll.persistence
    }
}
