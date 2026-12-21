//! lang-allow: 内置中英双语弹窗决策元数据与标准关窗弹窗文案
//! 声明式弹窗决策核心模型、元数据注册表与纯内存零 I/O 存储（ADR-0092）。
//!
//! 本模块定义在 `unbound-app` 中，由 `unbound-settings` 与 `unbound-ui` 门面层统一重导出，
//! 确保标准确认弹窗（[`crate::StandardAlertDialog`]）与模块化设置系统共享同一套类型且零循环依赖。
//! 严格遵循 ADR-0062 状态持久化红线：本模块不包含任何磁盘 I/O，`serde` 仅用于宿主侧自行落盘与还原。

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::i18n::Locale;

/// 框架预置的主窗口关闭行为单一真相源（SSOT）决策键。
pub const PROMPT_ID_WINDOW_CLOSE: &str = "unbound.window.close";

/// 主窗口关闭行为合法动作：退出应用。
pub const PROMPT_ACTION_WINDOW_CLOSE_EXIT: &str = "exit";

/// 主窗口关闭行为合法动作：最小化到系统托盘。
pub const PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY: &str = "minimize_to_tray";

/// 界面层“每次询问”语义哨兵值（存储层中对应移除该键而非写入该哨兵）。
pub const PROMPT_ACTION_ASK: &str = "ask";

/// 弹窗“不再提示”抑制作用域。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromptSuppressionScope {
    /// 持久记忆：支持 `serde` 跨重启保留，在设置页可见、可改选、可撤销。
    #[default]
    Persistent,
    /// 仅本次会话内存瞬态：绝不参与 `serde` 序列化落盘。
    SessionOnly,
    /// 高危/不可逆操作强制禁止抑制：弹窗层强制隐藏“不再提示”勾选框，存储层拒绝写入。
    NeverSuppress,
}

impl PromptSuppressionScope {
    /// 是否允许用户勾选“不再提示”并记住决策。
    #[must_use]
    pub const fn allows_suppression(self) -> bool {
        !matches!(self, Self::NeverSuppress)
    }

    /// 是否为持久跨重启作用域。
    #[must_use]
    pub const fn is_persistent(self) -> bool {
        matches!(self, Self::Persistent)
    }

    /// 是否为仅本次会话瞬态作用域。
    #[must_use]
    pub const fn is_session_only(self) -> bool {
        matches!(self, Self::SessionOnly)
    }

    /// 是否为强制禁止抑制的高危作用域。
    #[must_use]
    pub const fn is_never_suppress(self) -> bool {
        matches!(self, Self::NeverSuppress)
    }
}

/// 弹窗决策在设置页中的展示归位策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromptDisplayPlacement {
    /// 展示在「已记忆弹窗决策」通用列表中，计入通用列表统计并受「清空全部决策」管理。
    #[default]
    GenericList,
    /// 归位到专有控制项（如「窗口与调试行为」分节的关闭主窗口下拉菜单），
    /// 不在通用列表中重复展示，且绝不受「清空全部决策」影响（所见即所清）。
    DedicatedControl,
}

impl PromptDisplayPlacement {
    /// 是否归属于通用决策列表。
    #[must_use]
    pub const fn is_generic_list(self) -> bool {
        matches!(self, Self::GenericList)
    }

    /// 是否归属于专有控制项。
    #[must_use]
    pub const fn is_dedicated_control(self) -> bool {
        matches!(self, Self::DedicatedControl)
    }
}

/// 弹窗决策写入或校验失败时的错误类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptDecisionError {
    /// 决策键标识为空或仅含空白。
    EmptyPromptId,
    /// 动作标识为空或仅含空白。
    EmptyAction {
        /// 目标决策键。
        prompt_id: String,
    },
    /// 目标决策键的作用域为 [`PromptSuppressionScope::NeverSuppress`]，强制拒绝写入。
    NeverSuppress {
        /// 被拒绝的决策键。
        prompt_id: String,
    },
    /// 目标动作不在已注册描述符的合法动作列表中。
    InvalidAction {
        /// 目标决策键。
        prompt_id: String,
        /// 非法动作标识。
        action_id: String,
    },
}

impl fmt::Display for PromptDecisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPromptId => write!(f, "prompt_id must not be empty"),
            Self::EmptyAction { prompt_id } => {
                write!(f, "action_id for prompt '{prompt_id}' must not be empty")
            }
            Self::NeverSuppress { prompt_id } => {
                write!(
                    f,
                    "prompt '{prompt_id}' has scope NeverSuppress and cannot be remembered"
                )
            }
            Self::InvalidAction {
                prompt_id,
                action_id,
            } => write!(
                f,
                "action '{action_id}' is not registered for prompt '{prompt_id}'"
            ),
        }
    }
}

impl std::error::Error for PromptDecisionError {}

/// 弹窗决策的单个合法动作选项（中英双语标签）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PromptActionOption {
    /// 稳定的动作标识（如 `"exit"`、`"minimize_to_tray"`）。
    pub action_id: String,
    /// 英文展示标签。
    pub label_en: String,
    /// 简体中文展示标签。
    pub label_zh: String,
}

impl PromptActionOption {
    /// 创建弹窗动作选项。
    #[must_use]
    pub fn new(
        action_id: impl Into<String>,
        label_en: impl Into<String>,
        label_zh: impl Into<String>,
    ) -> Self {
        Self {
            action_id: action_id.into(),
            label_en: label_en.into(),
            label_zh: label_zh.into(),
        }
    }

    /// 按当前语言区域返回动作展示标签。
    #[must_use]
    pub fn label_for(&self, locale: Locale) -> &str {
        if locale.is_zh() {
            &self.label_zh
        } else {
            &self.label_en
        }
    }
}

/// 弹窗决策的声明式元数据描述符。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptDescriptor {
    /// 全局稳定的决策键（建议采用反向域名/命名空间形式，如 `"unbound.window.close"`）。
    pub prompt_id: String,
    /// 英文标题。
    pub title_en: String,
    /// 简体中文标题。
    pub title_zh: String,
    /// 英文说明文案。
    pub description_en: String,
    /// 简体中文说明文案。
    pub description_zh: String,
    /// 允许记住的合法动作列表。
    pub actions: Vec<PromptActionOption>,
    /// 抑制作用域（`Persistent` / `SessionOnly` / `NeverSuppress`）。
    pub scope: PromptSuppressionScope,
    /// 设置页展示归位（`GenericList` / `DedicatedControl`）。
    pub placement: PromptDisplayPlacement,
    /// 附加双语搜索关键词（供设置全局搜索引擎索引）。
    #[serde(default)]
    pub keywords: Vec<String>,
}

impl PromptDescriptor {
    /// 创建带稳定键与双语标题的弹窗描述符（默认 `Persistent` + `GenericList`）。
    #[must_use]
    pub fn new(
        prompt_id: impl Into<String>,
        title_en: impl Into<String>,
        title_zh: impl Into<String>,
    ) -> Self {
        Self {
            prompt_id: prompt_id.into(),
            title_en: title_en.into(),
            title_zh: title_zh.into(),
            description_en: String::new(),
            description_zh: String::new(),
            actions: Vec::new(),
            scope: PromptSuppressionScope::Persistent,
            placement: PromptDisplayPlacement::GenericList,
            keywords: Vec::new(),
        }
    }

    /// 设置中英双语说明文案。
    #[must_use]
    pub fn description(mut self, en: impl Into<String>, zh: impl Into<String>) -> Self {
        self.description_en = en.into();
        self.description_zh = zh.into();
        self
    }

    /// 追加单个合法动作选项。
    #[must_use]
    pub fn action(
        mut self,
        action_id: impl Into<String>,
        label_en: impl Into<String>,
        label_zh: impl Into<String>,
    ) -> Self {
        self.actions
            .push(PromptActionOption::new(action_id, label_en, label_zh));
        self
    }

    /// 批量设置合法动作选项列表。
    #[must_use]
    pub fn actions(mut self, actions: impl IntoIterator<Item = PromptActionOption>) -> Self {
        self.actions = actions.into_iter().collect();
        self
    }

    /// 设置抑制作用域。
    #[must_use]
    pub const fn scope(mut self, scope: PromptSuppressionScope) -> Self {
        self.scope = scope;
        self
    }

    /// 设置在设置页中的展示归位。
    #[must_use]
    pub const fn placement(mut self, placement: PromptDisplayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// 设置额外双语搜索关键词。
    #[must_use]
    pub fn keywords(mut self, keywords: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// 按语言区域返回标题。
    #[must_use]
    pub fn title_for(&self, locale: Locale) -> &str {
        if locale.is_zh() {
            &self.title_zh
        } else {
            &self.title_en
        }
    }

    /// 按语言区域返回说明文案。
    #[must_use]
    pub fn description_for(&self, locale: Locale) -> &str {
        if locale.is_zh() {
            &self.description_zh
        } else {
            &self.description_en
        }
    }

    /// 按动作标识查找已注册的合法动作选项。
    #[must_use]
    pub fn find_action(&self, action_id: &str) -> Option<&PromptActionOption> {
        self.actions.iter().find(|opt| opt.action_id == action_id)
    }

    /// 判断 `action_id` 是否属于该描述符的合法动作集合。
    #[must_use]
    pub fn supports_action(&self, action_id: &str) -> bool {
        self.find_action(action_id).is_some()
    }

    /// 判断该弹窗是否允许“不再提示”抑制。
    #[must_use]
    pub const fn allows_suppression(&self) -> bool {
        self.scope.allows_suppression()
    }
}

/// 构造框架预置的主窗口关闭行为弹窗描述符（`PROMPT_ID_WINDOW_CLOSE`）。
///
/// 归位标记为 [`PromptDisplayPlacement::DedicatedControl`]，由设置页专有下拉项管理，
/// 不在通用“已记忆弹窗决策”列表中重复展示，也不受“清空全部决策”影响。
#[must_use]
pub fn window_close_prompt_descriptor() -> PromptDescriptor {
    PromptDescriptor::new(
        PROMPT_ID_WINDOW_CLOSE,
        "Window close behavior",
        "关闭主窗口行为",
    )
    .description(
        "Choose what happens when closing the main window",
        "选择关闭主窗口时的默认动作",
    )
    .action(
        PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
        "Minimize to tray",
        "最小化到托盘",
    )
    .action(
        PROMPT_ACTION_WINDOW_CLOSE_EXIT,
        "Exit application",
        "退出应用",
    )
    .scope(PromptSuppressionScope::Persistent)
    .placement(PromptDisplayPlacement::DedicatedControl)
    .keywords([
        "close",
        "window",
        "tray",
        "minimize",
        "exit",
        "关闭",
        "主窗口",
        "托盘",
        "最小化",
        "退出",
    ])
}

/// 弹窗决策元数据注册表。
///
/// 按确定性注册顺序维护所有已声明的 [`PromptDescriptor`]，默认预置
/// [`PROMPT_ID_WINDOW_CLOSE`]（[`PromptDisplayPlacement::DedicatedControl`]）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDecisionRegistry {
    descriptors: Vec<PromptDescriptor>,
}

impl Default for PromptDecisionRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl PromptDecisionRegistry {
    /// 创建空白注册表（不含预置项，适用于隔离测试或完全自定义场景）。
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            descriptors: Vec::new(),
        }
    }

    /// 创建包含框架内置预置描述符（含 `unbound.window.close`）的默认注册表。
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut reg = Self::empty();
        reg.register(window_close_prompt_descriptor());
        reg
    }

    /// 注册或按相同 `prompt_id` 原地更新一条描述符。
    pub fn register(&mut self, descriptor: PromptDescriptor) -> &mut Self {
        if let Some(existing) = self
            .descriptors
            .iter_mut()
            .find(|item| item.prompt_id == descriptor.prompt_id)
        {
            *existing = descriptor;
        } else {
            self.descriptors.push(descriptor);
        }
        self
    }

    /// 注销指定 `prompt_id` 的描述符并返回原值。
    pub fn unregister(&mut self, prompt_id: &str) -> Option<PromptDescriptor> {
        let idx = self
            .descriptors
            .iter()
            .position(|item| item.prompt_id == prompt_id)?;
        Some(self.descriptors.remove(idx))
    }

    /// 查询指定 `prompt_id` 的描述符。
    #[must_use]
    pub fn get(&self, prompt_id: &str) -> Option<&PromptDescriptor> {
        self.descriptors
            .iter()
            .find(|item| item.prompt_id == prompt_id)
    }

    /// 判断 `prompt_id` 是否已在注册表中声明。
    #[must_use]
    pub fn contains(&self, prompt_id: &str) -> bool {
        self.get(prompt_id).is_some()
    }

    /// 返回按注册顺序排列的全部描述符切片。
    #[must_use]
    pub fn descriptors(&self) -> &[PromptDescriptor] {
        &self.descriptors
    }

    /// 遍历全部已注册描述符。
    pub fn iter(&self) -> std::slice::Iter<'_, PromptDescriptor> {
        self.descriptors.iter()
    }

    /// 解析 `prompt_id` 的设置页展示归位。
    ///
    /// 未注册的残留旧键统一归类为 [`PromptDisplayPlacement::GenericList`]，
    /// 以便用户在通用列表中可见并安全清理。
    #[must_use]
    pub fn placement_of(&self, prompt_id: &str) -> PromptDisplayPlacement {
        self.get(prompt_id)
            .map_or(PromptDisplayPlacement::GenericList, |desc| desc.placement)
    }

    /// 查询已注册 `prompt_id` 的抑制作用域。
    #[must_use]
    pub fn scope_of(&self, prompt_id: &str) -> Option<PromptSuppressionScope> {
        self.get(prompt_id).map(|desc| desc.scope)
    }

    /// 注册表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.descriptors.is_empty()
    }

    /// 已注册描述符数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.descriptors.len()
    }
}

/// 单条已记忆弹窗决策的只读快照视图。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDecisionRecord {
    /// 决策键。
    pub prompt_id: String,
    /// 已记住的动作标识。
    pub action_id: String,
    /// 实际生效的存储作用域（`Persistent` 或 `SessionOnly`）。
    pub scope: PromptSuppressionScope,
}

/// 纯内存、零磁盘 I/O 的弹窗决策存储（ADR-0062 / ADR-0092）。
///
/// * `persistent` 映射参与 `serde` 序列化，供宿主应用跨重启保存；
/// * `session_only` 映射带有 `#[serde(skip)]`，绝不参与序列化落盘；
/// * 对 [`PromptSuppressionScope::NeverSuppress`] 的写入一律拒绝且不改变任何状态。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptDecisionStore {
    /// 持久记忆条目（`prompt_id -> action_id`），参与 `serde` 序列化。
    #[serde(default)]
    persistent: BTreeMap<String, String>,
    /// 仅本次会话瞬态条目（`prompt_id -> action_id`），绝不参与 `serde` 序列化。
    #[serde(skip)]
    session_only: BTreeMap<String, String>,
}

impl PromptDecisionStore {
    /// 创建空的纯内存弹窗决策存储。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            persistent: BTreeMap::new(),
            session_only: BTreeMap::new(),
        }
    }

    /// 查询已记住的动作标识（无记录返回 `None`，表示“每次询问”）。
    #[must_use]
    pub fn get(&self, prompt_id: &str) -> Option<&str> {
        self.session_only
            .get(prompt_id)
            .or_else(|| self.persistent.get(prompt_id))
            .map(String::as_str)
    }

    /// 查询已记住条目的实际存储作用域。
    #[must_use]
    pub fn scope_of(&self, prompt_id: &str) -> Option<PromptSuppressionScope> {
        if self.session_only.contains_key(prompt_id) {
            Some(PromptSuppressionScope::SessionOnly)
        } else if self.persistent.contains_key(prompt_id) {
            Some(PromptSuppressionScope::Persistent)
        } else {
            None
        }
    }

    /// 判断指定 `prompt_id` 是否已记住某个动作。
    #[must_use]
    pub fn contains(&self, prompt_id: &str) -> bool {
        self.get(prompt_id).is_some()
    }

    /// 返回持久化条目映射的只读引用。
    #[must_use]
    pub const fn persistent_entries(&self) -> &BTreeMap<String, String> {
        &self.persistent
    }

    /// 返回会话瞬态条目映射的只读引用。
    #[must_use]
    pub const fn session_only_entries(&self) -> &BTreeMap<String, String> {
        &self.session_only
    }

    /// 当前存储是否不含任何已记忆决策（含持久与会话瞬态）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.persistent.is_empty() && self.session_only.is_empty()
    }

    /// 当前已记忆决策总数（含持久与会话瞬态）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.persistent.len() + self.session_only.len()
    }

    /// 按显式作用域写入一条决策记忆。
    ///
    /// * `NeverSuppress` 会返回 [`PromptDecisionError::NeverSuppress`] 且保持存储状态不变；
    /// * 同一 `prompt_id` 切换作用域时会自动清理另一作用域中的旧记录，避免遮蔽冲突。
    pub fn remember_with_scope(
        &mut self,
        prompt_id: impl Into<String>,
        action_id: impl Into<String>,
        scope: PromptSuppressionScope,
    ) -> Result<(), PromptDecisionError> {
        let prompt_id = prompt_id.into();
        if prompt_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyPromptId);
        }
        let action_id = action_id.into();
        if action_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyAction { prompt_id });
        }
        match scope {
            PromptSuppressionScope::NeverSuppress => {
                Err(PromptDecisionError::NeverSuppress { prompt_id })
            }
            PromptSuppressionScope::Persistent => {
                self.session_only.remove(&prompt_id);
                self.persistent.insert(prompt_id, action_id);
                Ok(())
            }
            PromptSuppressionScope::SessionOnly => {
                self.persistent.remove(&prompt_id);
                self.session_only.insert(prompt_id, action_id);
                Ok(())
            }
        }
    }

    /// 结合 [`PromptDecisionRegistry`] 校验作用域与合法动作后写入决策记忆。
    ///
    /// * 若 `prompt_id` 已注册且作用域为 `NeverSuppress`，拒绝写入且不改变状态；
    /// * 若 `prompt_id` 已注册且声明了非空 `actions` 列表，仅放行列表中的合法动作；
    /// * 若 `prompt_id` 未注册，默认按 [`PromptSuppressionScope::Persistent`] 写入。
    pub fn remember(
        &mut self,
        registry: &PromptDecisionRegistry,
        prompt_id: &str,
        action_id: impl Into<String>,
    ) -> Result<(), PromptDecisionError> {
        if prompt_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyPromptId);
        }
        let action_id = action_id.into();
        if action_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyAction {
                prompt_id: prompt_id.to_owned(),
            });
        }
        if let Some(desc) = registry.get(prompt_id) {
            if desc.scope.is_never_suppress() {
                return Err(PromptDecisionError::NeverSuppress {
                    prompt_id: prompt_id.to_owned(),
                });
            }
            if !desc.actions.is_empty() && !desc.supports_action(&action_id) {
                return Err(PromptDecisionError::InvalidAction {
                    prompt_id: prompt_id.to_owned(),
                    action_id,
                });
            }
            self.remember_with_scope(prompt_id, action_id, desc.scope)
        } else {
            self.remember_with_scope(prompt_id, action_id, PromptSuppressionScope::Persistent)
        }
    }

    /// 移除指定 `prompt_id` 的决策记忆（恢复为“每次询问”或清理未注册残留旧键）。
    pub fn forget(&mut self, prompt_id: &str) -> Option<String> {
        let removed_session = self.session_only.remove(prompt_id);
        let removed_persistent = self.persistent.remove(prompt_id);
        removed_session.or(removed_persistent)
    }

    /// 枚举当前存储中的全部决策记录（按 `prompt_id` 字典序确定性排列）。
    #[must_use]
    pub fn all_entries(&self) -> Vec<PromptDecisionRecord> {
        let mut records = Vec::with_capacity(self.len());
        for (prompt_id, action_id) in &self.persistent {
            records.push(PromptDecisionRecord {
                prompt_id: prompt_id.clone(),
                action_id: action_id.clone(),
                scope: PromptSuppressionScope::Persistent,
            });
        }
        for (prompt_id, action_id) in &self.session_only {
            records.push(PromptDecisionRecord {
                prompt_id: prompt_id.clone(),
                action_id: action_id.clone(),
                scope: PromptSuppressionScope::SessionOnly,
            });
        }
        records.sort_by(|a, b| a.prompt_id.cmp(&b.prompt_id));
        records
    }

    /// 枚举归属于设置页「已记忆弹窗决策」通用列表的条目（含 `GenericList` 已注册项及未注册残留旧键）。
    ///
    /// 严格排除标记为 [`PromptDisplayPlacement::DedicatedControl`] 的专有控制项（如 `unbound.window.close`）。
    #[must_use]
    pub fn generic_list_entries(
        &self,
        registry: &PromptDecisionRegistry,
    ) -> Vec<PromptDecisionRecord> {
        self.all_entries()
            .into_iter()
            .filter(|rec| registry.placement_of(&rec.prompt_id).is_generic_list())
            .collect()
    }

    /// 统计通用列表中可见的已记忆决策数量（不含 `DedicatedControl` 条目）。
    #[must_use]
    pub fn generic_list_count(&self, registry: &PromptDecisionRegistry) -> usize {
        self.persistent
            .keys()
            .filter(|id| registry.placement_of(id).is_generic_list())
            .count()
            + self
                .session_only
                .keys()
                .filter(|id| registry.placement_of(id).is_generic_list())
                .count()
    }

    /// 执行“所见即所清”：仅清空通用列表（`GenericList`）条目及未注册残留旧键，
    /// 绝不误清标记为 [`PromptDisplayPlacement::DedicatedControl`] 的专有控制项。
    ///
    /// 返回本次清除的条目总数。
    pub fn clear_generic_list(&mut self, registry: &PromptDecisionRegistry) -> usize {
        let before = self.len();
        self.persistent
            .retain(|id, _| registry.placement_of(id).is_dedicated_control());
        self.session_only
            .retain(|id, _| registry.placement_of(id).is_dedicated_control());
        before.saturating_sub(self.len())
    }

    /// 枚举存储中存在但当前 `registry` 未注册的残留旧键（按 `prompt_id` 字典序排列）。
    #[must_use]
    pub fn unregistered_entries(
        &self,
        registry: &PromptDecisionRegistry,
    ) -> Vec<PromptDecisionRecord> {
        self.all_entries()
            .into_iter()
            .filter(|rec| !registry.contains(&rec.prompt_id))
            .collect()
    }

    /// 清空全部会话瞬态条目，保留持久条目。
    pub fn clear_session_only(&mut self) {
        self.session_only.clear();
    }

    /// 清空全部条目（含持久与专有控制项；设置页“清空全部决策”按钮应使用 [`Self::clear_generic_list`]）。
    pub fn clear_all(&mut self) {
        self.persistent.clear();
        self.session_only.clear();
    }

    /// 读取主窗口关闭行为单一真相源（`PROMPT_ID_WINDOW_CLOSE`），无记录返回 `None`（每次询问）。
    #[must_use]
    pub fn window_close_action(&self) -> Option<&str> {
        self.get(PROMPT_ID_WINDOW_CLOSE)
    }

    /// 更新主窗口关闭行为单一真相源（`None` 或 `Some("ask")` 表示恢复为“每次询问”）。
    pub fn set_window_close_action(
        &mut self,
        action_id: Option<&str>,
    ) -> Result<(), PromptDecisionError> {
        match action_id {
            None | Some(PROMPT_ACTION_ASK) => {
                self.forget(PROMPT_ID_WINDOW_CLOSE);
                Ok(())
            }
            Some(
                action @ (PROMPT_ACTION_WINDOW_CLOSE_EXIT
                | PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY),
            ) => self.remember_with_scope(
                PROMPT_ID_WINDOW_CLOSE,
                action,
                PromptSuppressionScope::Persistent,
            ),
            Some(other) => Err(PromptDecisionError::InvalidAction {
                prompt_id: PROMPT_ID_WINDOW_CLOSE.to_owned(),
                action_id: other.to_owned(),
            }),
        }
    }
}

/// 标准三按钮关闭主窗口确认弹窗的本地化静态文案集。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowCloseDialogCopy {
    pub title: &'static str,
    pub message: &'static str,
    pub cancel: &'static str,
    pub minimize_to_tray: &'static str,
    pub exit: &'static str,
    pub remember_choice: &'static str,
}

/// 按语言区域返回标准关窗确认弹窗文案。
#[must_use]
pub(crate) const fn window_close_dialog_copy(locale: Locale) -> WindowCloseDialogCopy {
    match locale {
        Locale::EnUs => WindowCloseDialogCopy {
            title: "Close main window?",
            message: "Choose whether to minimize to the system tray or exit the application.",
            cancel: "Cancel",
            minimize_to_tray: "Minimize to tray",
            exit: "Exit",
            remember_choice: "Remember my choice",
        },
        Locale::ZhCn => WindowCloseDialogCopy {
            title: "关闭主窗口？",
            message: "请选择最小化到系统托盘，或直接退出应用。",
            cancel: "取消",
            minimize_to_tray: "最小化到托盘",
            exit: "退出",
            remember_choice: "记住我的选择",
        },
        Locale::ZhTw => WindowCloseDialogCopy {
            title: "關閉主視窗？",
            message: "請選擇最小化至系統匣，或直接結束應用程式。",
            cancel: "取消",
            minimize_to_tray: "最小化至系統匣",
            exit: "結束",
            remember_choice: "記住我的選擇",
        },
        Locale::JaJp => WindowCloseDialogCopy {
            title: "メインウィンドウを閉じますか？",
            message: "システムトレイに最小化するか、アプリを終了するかを選択してください。",
            cancel: "キャンセル",
            minimize_to_tray: "トレイに最小化",
            exit: "終了",
            remember_choice: "この選択を記憶する",
        },
        Locale::KoKr => WindowCloseDialogCopy {
            title: "기본 창을 닫으시겠습니까?",
            message: "시스템 트레이로 최소화할지 앱을 종료할지 선택하세요.",
            cancel: "취소",
            minimize_to_tray: "트레이로 최소화",
            exit: "종료",
            remember_choice: "내 선택 기억",
        },
        Locale::DeDe => WindowCloseDialogCopy {
            title: "Hauptfenster schließen?",
            message: "Wählen Sie, ob die Anwendung in den Infobereich minimiert oder beendet werden soll.",
            cancel: "Abbrechen",
            minimize_to_tray: "In den Infobereich minimieren",
            exit: "Beenden",
            remember_choice: "Meine Auswahl merken",
        },
        Locale::FrFr => WindowCloseDialogCopy {
            title: "Fermer la fenêtre principale ?",
            message: "Choisissez de réduire dans la zone de notification ou de quitter l'application.",
            cancel: "Annuler",
            minimize_to_tray: "Réduire dans la zone de notification",
            exit: "Quitter",
            remember_choice: "Mémoriser mon choix",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_registry() -> PromptDecisionRegistry {
        let mut reg = PromptDecisionRegistry::with_builtins();
        reg.register(
            PromptDescriptor::new("app.confirm.export", "Confirm export", "确认导出")
                .description("Ask before overwriting export files", "覆盖导出文件前询问")
                .action("overwrite", "Overwrite", "覆盖")
                .action("skip", "Skip", "跳过")
                .scope(PromptSuppressionScope::Persistent)
                .placement(PromptDisplayPlacement::GenericList),
        );
        reg.register(
            PromptDescriptor::new(
                "app.session.large_paste",
                "Large paste confirmation",
                "大文本粘贴确认",
            )
            .action("paste", "Paste", "粘贴")
            .scope(PromptSuppressionScope::SessionOnly)
            .placement(PromptDisplayPlacement::GenericList),
        );
        reg.register(
            PromptDescriptor::new(
                "app.danger.delete_workspace",
                "Delete workspace",
                "删除工作区",
            )
            .action("delete", "Delete forever", "永久删除")
            .scope(PromptSuppressionScope::NeverSuppress)
            .placement(PromptDisplayPlacement::GenericList),
        );
        reg
    }

    #[test]
    fn serde_roundtrip_persists_only_persistent_and_rejects_never_suppress() {
        let reg = sample_registry();
        let mut store = PromptDecisionStore::new();

        // Persistent 写入成功。
        store
            .remember(&reg, "app.confirm.export", "overwrite")
            .expect("persistent prompt should be remembered");
        // SessionOnly 写入成功。
        store
            .remember(&reg, "app.session.large_paste", "paste")
            .expect("session-only prompt should be remembered");
        // NeverSuppress 必须被拒绝且不污染存储。
        let err = store
            .remember(&reg, "app.danger.delete_workspace", "delete")
            .expect_err("never-suppress prompt must be rejected");
        assert_eq!(
            err,
            PromptDecisionError::NeverSuppress {
                prompt_id: "app.danger.delete_workspace".to_owned(),
            }
        );
        assert!(!store.contains("app.danger.delete_workspace"));
        assert_eq!(store.len(), 2);

        // 直接按作用域写入 NeverSuppress 同样必须拒绝且不改变状态。
        let direct_err = store
            .remember_with_scope(
                "custom.irreversible",
                "confirm",
                PromptSuppressionScope::NeverSuppress,
            )
            .expect_err("direct NeverSuppress write must be rejected");
        assert_eq!(
            direct_err,
            PromptDecisionError::NeverSuppress {
                prompt_id: "custom.irreversible".to_owned(),
            }
        );
        assert_eq!(store.len(), 2);

        // serde 往返：仅 Persistent 保留，SessionOnly 绝不落盘。
        let json = serde_json::to_string(&store).expect("store must serialize");
        assert!(json.contains("app.confirm.export"));
        assert!(!json.contains("app.session.large_paste"));

        let restored: PromptDecisionStore =
            serde_json::from_str(&json).expect("store must deserialize");
        assert_eq!(restored.get("app.confirm.export"), Some("overwrite"));
        assert_eq!(
            restored.scope_of("app.confirm.export"),
            Some(PromptSuppressionScope::Persistent)
        );
        assert_eq!(restored.get("app.session.large_paste"), None);
        assert!(restored.session_only_entries().is_empty());
        assert_eq!(restored.len(), 1);
    }

    #[test]
    fn builtin_window_close_is_dedicated_control_and_protected_from_generic_clear() {
        let reg = sample_registry();
        let desc = reg
            .get(PROMPT_ID_WINDOW_CLOSE)
            .expect("builtin window close prompt must exist");
        assert_eq!(desc.placement, PromptDisplayPlacement::DedicatedControl);
        assert_eq!(desc.scope, PromptSuppressionScope::Persistent);
        assert!(desc.supports_action(PROMPT_ACTION_WINDOW_CLOSE_EXIT));
        assert!(desc.supports_action(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY));

        let mut store = PromptDecisionStore::new();
        store
            .set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY))
            .expect("window close action should save");
        store
            .remember(&reg, "app.confirm.export", "skip")
            .expect("generic persistent prompt should save");
        store
            .remember(&reg, "app.session.large_paste", "paste")
            .expect("generic session prompt should save");
        store
            .remember_with_scope(
                "legacy.removed.prompt",
                "allow",
                PromptSuppressionScope::Persistent,
            )
            .expect("legacy orphan prompt should save");

        // 通用列表计数应为 3（不含 DedicatedControl 的 unbound.window.close）。
        assert_eq!(store.generic_list_count(&reg), 3);
        let generic_entries = store.generic_list_entries(&reg);
        let generic_ids: Vec<&str> = generic_entries
            .iter()
            .map(|r| r.prompt_id.as_str())
            .collect();
        assert_eq!(
            generic_ids,
            vec![
                "app.confirm.export",
                "app.session.large_paste",
                "legacy.removed.prompt"
            ]
        );

        // “所见即所清”只清空通用列表与未注册残留键，绝不误清 unbound.window.close。
        let cleared = store.clear_generic_list(&reg);
        assert_eq!(cleared, 3);
        assert_eq!(store.generic_list_count(&reg), 0);
        assert_eq!(
            store.window_close_action(),
            Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
        );
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn unregistered_legacy_keys_are_preserved_enumerated_and_individually_removable() {
        let reg = PromptDecisionRegistry::with_builtins();
        let json = r#"{"persistent":{"legacy.plugin.confirm":"ok","unbound.window.close":"exit"}}"#;
        let mut store: PromptDecisionStore =
            serde_json::from_str(json).expect("legacy json should deserialize");

        assert_eq!(store.get("legacy.plugin.confirm"), Some("ok"));
        assert_eq!(
            store.window_close_action(),
            Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
        );

        let orphans = store.unregistered_entries(&reg);
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].prompt_id, "legacy.plugin.confirm");
        assert_eq!(orphans[0].action_id, "ok");

        // 单项清除残留旧键。
        assert_eq!(store.forget("legacy.plugin.confirm").as_deref(), Some("ok"));
        assert!(store.unregistered_entries(&reg).is_empty());
        assert_eq!(
            store.window_close_action(),
            Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
        );
    }

    #[test]
    fn registry_rejects_invalid_action_for_registered_prompt() {
        let reg = sample_registry();
        let mut store = PromptDecisionStore::new();
        let err = store
            .remember(&reg, PROMPT_ID_WINDOW_CLOSE, "reboot")
            .expect_err("unregistered action must be rejected");
        assert_eq!(
            err,
            PromptDecisionError::InvalidAction {
                prompt_id: PROMPT_ID_WINDOW_CLOSE.to_owned(),
                action_id: "reboot".to_owned(),
            }
        );
        assert!(store.is_empty());
    }
}
