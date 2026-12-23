//! 开始页声明式纯数据模型（零磁盘 I/O，支持 `serde` 序列化）。

use serde::{Deserialize, Serialize};
use unbound_icons::FluentIcon;

/// 开始页双布局呈现模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WelcomeLayoutMode {
    /// 嵌入主工作区标签页：占满可用容器并按内容限宽居中排布。
    #[default]
    WorkspaceTab,
    /// 居中独立引导页：提供独立画布居中容器与对称垂直留白。
    StandaloneCentered,
}

/// 引导卡片状态徽标语义色系。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WelcomeBadgeTone {
    /// 中性信息徽标。
    #[default]
    Neutral,
    /// 主题强调色徽标。
    Accent,
    /// 成功/已启用状态徽标。
    Success,
    /// 警示/待处理状态徽标。
    Warning,
    /// 错误/风险状态徽标。
    Danger,
}

/// 引导卡片尾部交互形态。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WelcomeCardInteraction {
    /// 整卡可点击触发动作（发射 [`crate::WelcomeEvent::CardActivated`]）。
    #[default]
    Action,
    /// 卡片尾部内置开关控件（发射 [`crate::WelcomeEvent::CardToggled`]）。
    Toggle {
        /// 当前开关是否处于开启态。
        enabled: bool,
    },
    /// 卡片尾部委托给宿主 `WelcomeRenderHooks` 的自定义扩展槽。
    CustomSlot(String),
    /// 纯信息展示卡片（不可点击）。
    Informational,
}

/// 顶部品牌 Hero 区块模型。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeHero {
    /// 主标题（应用或引导页名称，由宿主传入）。
    pub title: String,
    /// 副标题或核心价值一句话说明。
    pub subtitle: String,
    /// 可选状态/通道徽标文本（如 `"Preview"`、`"v2.0"`）。
    #[serde(default)]
    pub badge: Option<String>,
    /// 可选版本或补充元信息文本。
    #[serde(default)]
    pub version_label: Option<String>,
    /// 可选内置矢量图标槽（运行期视觉槽，不参与文本序列化）。
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
}

impl WelcomeHero {
    /// 创建包含主标题与副标题的 Hero 区块。
    #[must_use]
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            badge: None,
            version_label: None,
            icon: None,
        }
    }

    /// 设置可选状态徽标文本。
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 设置可选版本/补充标签文本。
    #[must_use]
    pub fn with_version_label(mut self, version_label: impl Into<String>) -> Self {
        self.version_label = Some(version_label.into());
        self
    }

    /// 设置顶部品牌图标槽。
    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// 单条功能引导卡片模型。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeCardItem {
    /// 卡片在页面内的唯一语义标识。
    pub id: String,
    /// 卡片标题。
    pub title: String,
    /// 卡片说明文本。
    pub description: String,
    /// 可选单色矢量图标槽。
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
    /// 可选状态标签文本（如 `"Recommended"`、`"Enabled"`）。
    #[serde(default)]
    pub status_badge: Option<String>,
    /// 状态标签语义色系。
    #[serde(default)]
    pub status_tone: WelcomeBadgeTone,
    /// 卡片尾部交互类型。
    #[serde(default)]
    pub interaction: WelcomeCardInteraction,
    /// 是否禁用交互。
    #[serde(default)]
    pub disabled: bool,
}

impl WelcomeCardItem {
    /// 创建默认可点击动作型引导卡片。
    #[must_use]
    pub fn action(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::Action,
            disabled: false,
        }
    }

    /// 创建内置开关型引导卡片。
    #[must_use]
    pub fn toggle(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        enabled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::Toggle { enabled },
            disabled: false,
        }
    }

    /// 创建委托自定义渲染钩子的引导卡片。
    #[must_use]
    pub fn custom_slot(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        slot_id: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::CustomSlot(slot_id.into()),
            disabled: false,
        }
    }

    /// 创建纯信息展示型引导卡片。
    #[must_use]
    pub fn informational(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::Informational,
            disabled: false,
        }
    }

    /// 设置卡片前置图标。
    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置卡片状态徽标及其语义色系。
    #[must_use]
    pub fn with_status_badge(mut self, badge: impl Into<String>, tone: WelcomeBadgeTone) -> Self {
        self.status_badge = Some(badge.into());
        self.status_tone = tone;
        self
    }

    /// 设置卡片是否禁用。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// 功能引导分组模型。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeSection {
    /// 分组唯一语义标识。
    pub id: String,
    /// 分组标题。
    pub title: String,
    /// 可选分组副标题/说明。
    #[serde(default)]
    pub description: Option<String>,
    /// 分组是否支持折叠/展开切换。
    #[serde(default)]
    pub collapsible: bool,
    /// 初始构建视图状态时是否默认展开。
    #[serde(default = "default_true")]
    pub default_expanded: bool,
    /// 分组下包含的引导卡片列表。
    #[serde(default)]
    pub cards: Vec<WelcomeCardItem>,
    /// 可选分组级扩展槽标识（交由 `WelcomeRenderHooks::render_section_extra` 渲染）。
    #[serde(default)]
    pub custom_slot: Option<String>,
}

const fn default_true() -> bool {
    true
}

impl WelcomeSection {
    /// 创建默认展开的非折叠引导分组。
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            collapsible: false,
            default_expanded: true,
            cards: Vec::new(),
            custom_slot: None,
        }
    }

    /// 设置分组说明。
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 设置分组是否可折叠及默认展开态。
    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool, default_expanded: bool) -> Self {
        self.collapsible = collapsible;
        self.default_expanded = default_expanded;
        self
    }

    /// 追加一张引导卡片。
    #[must_use]
    pub fn with_card(mut self, card: WelcomeCardItem) -> Self {
        self.cards.push(card);
        self
    }

    /// 批量设置引导卡片列表。
    #[must_use]
    pub fn with_cards(mut self, cards: Vec<WelcomeCardItem>) -> Self {
        self.cards = cards;
        self
    }

    /// 设置分组级自定义扩展槽标识。
    #[must_use]
    pub fn with_custom_slot(mut self, slot_id: impl Into<String>) -> Self {
        self.custom_slot = Some(slot_id.into());
        self
    }
}

/// 快捷操作瓷贴项模型。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeQuickAction {
    /// 快捷操作唯一语义标识。
    pub id: String,
    /// 瓷贴主标题。
    pub title: String,
    /// 可选副标题。
    #[serde(default)]
    pub subtitle: Option<String>,
    /// 可选瓷贴图标。
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
    /// 是否禁用。
    #[serde(default)]
    pub disabled: bool,
}

impl WelcomeQuickAction {
    /// 创建快捷操作瓷贴项。
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            disabled: false,
        }
    }

    /// 设置副标题。
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 设置图标。
    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置是否禁用。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// 欢迎页一等最近项目实体模型（支持置顶分组、失效路径标记与删除清空生命周期）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeRecentItem {
    /// 最近项目唯一语义标识。
    pub id: String,
    /// 项目主标题（如工程名或工作区名称）。
    pub title: String,
    /// 项目路径或位置描述文本。
    pub path: String,
    /// 可选补充元信息（如最近打开时间、分支或类型标签）。
    #[serde(default)]
    pub meta: Option<String>,
    /// 可选前置矢量图标槽（运行期视觉槽，不参与文本序列化）。
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
    /// 是否已固定置顶（视图自动归入置顶分组）。
    #[serde(default)]
    pub pinned: bool,
    /// 路径当前是否有效（`false` 时展示失效路径徽标与提示）。
    #[serde(default = "default_true")]
    pub path_valid: bool,
    /// 可选自定义失效路径提示文本（`None` 时回退至 `WelcomeStrings::recent_invalid_path_hint`）。
    #[serde(default)]
    pub invalid_reason: Option<String>,
}

impl WelcomeRecentItem {
    /// 创建一条默认有效且未置顶的最近项目实体。
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            path: path.into(),
            meta: None,
            icon: None,
            pinned: false,
            path_valid: true,
            invalid_reason: None,
        }
    }

    /// 设置补充元信息文本。
    #[must_use]
    pub fn with_meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// 设置前置矢量图标。
    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置是否固定置顶。
    #[must_use]
    pub const fn with_pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// 设置路径当前是否有效。
    #[must_use]
    pub const fn with_path_valid(mut self, path_valid: bool) -> Self {
        self.path_valid = path_valid;
        self
    }

    /// 标记路径失效并附带自定义说明原因。
    #[must_use]
    pub fn with_invalid_reason(mut self, reason: impl Into<String>) -> Self {
        self.path_valid = false;
        self.invalid_reason = Some(reason.into());
        self
    }
}

/// 底部操作栏配置模型。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeFooterConfig {
    /// 是否显示「下次启动时显示」勾选开关。
    #[serde(default = "default_true")]
    pub show_on_startup_visible: bool,
    /// 「下次启动时显示」当前勾选态。
    #[serde(default)]
    pub show_on_startup: bool,
    /// 可选覆写「下次启动时显示」标签文案（`None` 时回退至 `WelcomeStrings`）。
    #[serde(default)]
    pub show_on_startup_label: Option<String>,
    /// 可选主操作按钮动作标识（例如 `"get_started"` / `"done"`）。
    #[serde(default)]
    pub primary_action_id: Option<String>,
    /// 可选覆写主操作按钮文案（`None` 时回退至 `WelcomeStrings`）。
    #[serde(default)]
    pub primary_action_label: Option<String>,
    /// 可选次操作按钮动作标识（例如 `"skip"`）。
    #[serde(default)]
    pub secondary_action_id: Option<String>,
    /// 可选覆写次操作按钮文案（`None` 时回退至 `WelcomeStrings`）。
    #[serde(default)]
    pub secondary_action_label: Option<String>,
    /// 是否在底栏或页头展示独立关闭动作按钮。
    #[serde(default)]
    pub show_close_button: bool,
}

impl Default for WelcomeFooterConfig {
    fn default() -> Self {
        Self {
            show_on_startup_visible: true,
            show_on_startup: false,
            show_on_startup_label: None,
            primary_action_id: Some("get_started".to_owned()),
            primary_action_label: None,
            secondary_action_id: Some("skip".to_owned()),
            secondary_action_label: None,
            show_close_button: false,
        }
    }
}

impl WelcomeFooterConfig {
    /// 设置「启动时显示」开关可见性与当前状态。
    #[must_use]
    pub const fn with_show_on_startup(mut self, visible: bool, checked: bool) -> Self {
        self.show_on_startup_visible = visible;
        self.show_on_startup = checked;
        self
    }

    /// 设置主操作按钮标识与可选文案覆写。
    #[must_use]
    pub fn with_primary_action(
        mut self,
        action_id: impl Into<String>,
        label: Option<String>,
    ) -> Self {
        self.primary_action_id = Some(action_id.into());
        self.primary_action_label = label;
        self
    }

    /// 设置次操作按钮标识与可选文案覆写。
    #[must_use]
    pub fn with_secondary_action(
        mut self,
        action_id: impl Into<String>,
        label: Option<String>,
    ) -> Self {
        self.secondary_action_id = Some(action_id.into());
        self.secondary_action_label = label;
        self
    }

    /// 控制是否显示独立关闭按钮。
    #[must_use]
    pub const fn with_close_button(mut self, show_close_button: bool) -> Self {
        self.show_close_button = show_close_button;
        self
    }
}

/// 向导步骤底部附加链接描述。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeStepLink {
    /// 链接展示文案。
    pub label: String,
    /// 链接目标标识或 URI（由宿主解析）。
    pub target: String,
}

impl WelcomeStepLink {
    /// 创建附加链接。
    #[must_use]
    pub fn new(label: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            target: target.into(),
        }
    }
}

/// 多步骤引导向导中的单个步骤模型。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeStep {
    /// 步骤唯一语义标识。
    pub id: String,
    /// 步骤主标题。
    pub title: String,
    /// 可选步骤副标题/说明。
    #[serde(default)]
    pub subtitle: Option<String>,
    /// 可选步骤内引导分组列表。
    #[serde(default)]
    pub sections: Vec<WelcomeSection>,
    /// 可选亮点摘要条目列表。
    #[serde(default)]
    pub highlights: Vec<String>,
    /// 可选快捷操作区标题（`None` 时回退至页面级或词条默认标题）。
    #[serde(default)]
    pub quick_actions_title: Option<String>,
    /// 可选快捷操作瓷贴列表。
    #[serde(default)]
    pub quick_actions: Vec<WelcomeQuickAction>,
    /// 可选底部补充说明文案。
    #[serde(default)]
    pub footer_note: Option<String>,
    /// 可选附加链接。
    #[serde(default)]
    pub extra_link: Option<WelcomeStepLink>,
}

impl WelcomeStep {
    /// 创建包含唯一标识与标题的向导步骤。
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            sections: Vec::new(),
            highlights: Vec::new(),
            quick_actions_title: None,
            quick_actions: Vec::new(),
            footer_note: None,
            extra_link: None,
        }
    }

    /// 设置步骤副标题。
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 追加一个引导分组。
    #[must_use]
    pub fn with_section(mut self, section: WelcomeSection) -> Self {
        self.sections.push(section);
        self
    }

    /// 批量设置引导分组列表。
    #[must_use]
    pub fn with_sections(mut self, sections: Vec<WelcomeSection>) -> Self {
        self.sections = sections;
        self
    }

    /// 追加一条亮点摘要。
    #[must_use]
    pub fn with_highlight(mut self, highlight: impl Into<String>) -> Self {
        self.highlights.push(highlight.into());
        self
    }

    /// 批量设置亮点摘要列表。
    #[must_use]
    pub fn with_highlights(mut self, highlights: Vec<String>) -> Self {
        self.highlights = highlights;
        self
    }

    /// 设置步骤内快捷操作区标题。
    #[must_use]
    pub fn with_quick_actions_title(mut self, title: impl Into<String>) -> Self {
        self.quick_actions_title = Some(title.into());
        self
    }

    /// 追加一个快捷操作瓷贴。
    #[must_use]
    pub fn with_quick_action(mut self, action: WelcomeQuickAction) -> Self {
        self.quick_actions.push(action);
        self
    }

    /// 批量设置快捷操作瓷贴列表。
    #[must_use]
    pub fn with_quick_actions(mut self, actions: Vec<WelcomeQuickAction>) -> Self {
        self.quick_actions = actions;
        self
    }

    /// 设置底部补充说明文案。
    #[must_use]
    pub fn with_footer_note(mut self, note: impl Into<String>) -> Self {
        self.footer_note = Some(note.into());
        self
    }

    /// 设置附加链接。
    #[must_use]
    pub fn with_extra_link(mut self, label: impl Into<String>, target: impl Into<String>) -> Self {
        self.extra_link = Some(WelcomeStepLink::new(label, target));
        self
    }
}

/// 声明式开始页完整页面模型。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomePageModel {
    /// 顶部品牌 Hero 区块。
    pub hero: WelcomeHero,
    /// 可选最近项目区标题（`None` 时回退至 `WelcomeStrings::recent_items_title`）。
    #[serde(default)]
    pub recent_items_title: Option<String>,
    /// 一等最近项目实体列表（默认空，保持 100% 向下兼容）。
    #[serde(default)]
    pub recent_items: Vec<WelcomeRecentItem>,
    /// 当 `recent_items` 为空时是否主动展示空态卡片（默认 `false`；清空后存在撤销缓冲时自动展示）。
    #[serde(default)]
    pub show_recent_empty_state: bool,
    /// 功能引导分组列表。
    #[serde(default)]
    pub sections: Vec<WelcomeSection>,
    /// 可选快捷操作区标题（`None` 时回退至 `WelcomeStrings::quick_actions_title`）。
    #[serde(default)]
    pub quick_actions_title: Option<String>,
    /// 快捷操作瓷贴列表。
    #[serde(default)]
    pub quick_actions: Vec<WelcomeQuickAction>,
    /// 多步骤向导列表（为空时自动回退至传统单页模式，保持 100% 向下兼容）。
    #[serde(default)]
    pub steps: Vec<WelcomeStep>,
    /// 底部操作栏配置。
    #[serde(default)]
    pub footer: WelcomeFooterConfig,
}

impl WelcomePageModel {
    /// 使用指定 Hero 区块构建开始页模型。
    #[must_use]
    pub fn new(hero: WelcomeHero) -> Self {
        Self {
            hero,
            recent_items_title: None,
            recent_items: Vec::new(),
            show_recent_empty_state: false,
            sections: Vec::new(),
            quick_actions_title: None,
            quick_actions: Vec::new(),
            steps: Vec::new(),
            footer: WelcomeFooterConfig::default(),
        }
    }

    /// 设置最近项目区自定义标题。
    #[must_use]
    pub fn with_recent_items_title(mut self, title: impl Into<String>) -> Self {
        self.recent_items_title = Some(title.into());
        self
    }

    /// 追加一条最近项目实体。
    #[must_use]
    pub fn with_recent_item(mut self, item: WelcomeRecentItem) -> Self {
        self.recent_items.push(item);
        self
    }

    /// 批量设置最近项目实体列表。
    #[must_use]
    pub fn with_recent_items(mut self, items: Vec<WelcomeRecentItem>) -> Self {
        self.recent_items = items;
        self
    }

    /// 控制最近项目为空时是否展示空态卡片。
    #[must_use]
    pub const fn with_recent_empty_state(mut self, show: bool) -> Self {
        self.show_recent_empty_state = show;
        self
    }

    /// 按标识查找只读最近项目实体引用。
    #[must_use]
    pub fn find_recent_item(&self, item_id: &str) -> Option<&WelcomeRecentItem> {
        self.recent_items.iter().find(|item| item.id == item_id)
    }

    /// 按标识查找可变最近项目实体引用。
    pub fn find_recent_item_mut(&mut self, item_id: &str) -> Option<&mut WelcomeRecentItem> {
        self.recent_items.iter_mut().find(|item| item.id == item_id)
    }

    /// 追加一个向导步骤（当 `steps` 非空时自动启用多步骤向导模式）。
    #[must_use]
    pub fn with_step(mut self, step: WelcomeStep) -> Self {
        self.steps.push(step);
        self
    }

    /// 批量设置向导步骤列表。
    #[must_use]
    pub fn with_steps(mut self, steps: Vec<WelcomeStep>) -> Self {
        self.steps = steps;
        self
    }

    /// 当前是否处于多步骤向导模式。
    #[must_use]
    pub fn is_wizard(&self) -> bool {
        !self.steps.is_empty()
    }

    /// 返回向导总步数（单页模式返回 `0`）。
    #[must_use]
    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    /// 获取指定索引的向导步骤。
    #[must_use]
    pub fn step(&self, index: usize) -> Option<&WelcomeStep> {
        self.steps.get(index)
    }

    /// 追加一个引导分组。
    #[must_use]
    pub fn with_section(mut self, section: WelcomeSection) -> Self {
        self.sections.push(section);
        self
    }

    /// 追加一个快捷操作瓷贴。
    #[must_use]
    pub fn with_quick_action(mut self, action: WelcomeQuickAction) -> Self {
        self.quick_actions.push(action);
        self
    }

    /// 设置快捷操作区自定义标题。
    #[must_use]
    pub fn with_quick_actions_title(mut self, title: impl Into<String>) -> Self {
        self.quick_actions_title = Some(title.into());
        self
    }

    /// 替换底部操作栏配置。
    #[must_use]
    pub fn with_footer(mut self, footer: WelcomeFooterConfig) -> Self {
        self.footer = footer;
        self
    }

    /// 按分组标识查找只读分组引用（同时覆盖单页分组与向导步骤内分组）。
    #[must_use]
    pub fn find_section(&self, section_id: &str) -> Option<&WelcomeSection> {
        self.sections
            .iter()
            .chain(self.steps.iter().flat_map(|step| step.sections.iter()))
            .find(|s| s.id == section_id)
    }

    /// 按卡片标识查找只读卡片引用（同时覆盖单页与向导步骤内卡片）。
    #[must_use]
    pub fn find_card(&self, card_id: &str) -> Option<&WelcomeCardItem> {
        self.sections
            .iter()
            .chain(self.steps.iter().flat_map(|step| step.sections.iter()))
            .flat_map(|s| s.cards.iter())
            .find(|c| c.id == card_id)
    }

    /// 按卡片标识查找可变卡片引用（同时覆盖单页与向导步骤内卡片）。
    pub fn find_card_mut(&mut self, card_id: &str) -> Option<&mut WelcomeCardItem> {
        self.sections
            .iter_mut()
            .chain(
                self.steps
                    .iter_mut()
                    .flat_map(|step| step.sections.iter_mut()),
            )
            .flat_map(|s| s.cards.iter_mut())
            .find(|c| c.id == card_id)
    }

    /// 按快捷操作标识查找只读快捷项引用（同时覆盖单页与向导步骤内快捷项）。
    #[must_use]
    pub fn find_quick_action(&self, action_id: &str) -> Option<&WelcomeQuickAction> {
        self.quick_actions
            .iter()
            .chain(self.steps.iter().flat_map(|step| step.quick_actions.iter()))
            .find(|a| a.id == action_id)
    }
}
