//! 通用排序上下文右键菜单动作模型与可注入本地化文案钩子。
//!
//! 图标严格遵循 ADR-0078 单色规范（全部使用 [`FluentIcon`]）；
//! `Default` 提供完整英文默认文案以通过代码语言门禁，中英文文案由上层通过 i18n 机制注入。

use unbound_icons::FluentIcon;

/// 右键菜单目标节点类型（决定上下文敏感动作集合）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReorderMenuTargetKind {
    /// 业务条目（标识其当前是否位于用户分组内部）。
    Item {
        /// 若为 `true`，额外展示“移出分组”动作。
        in_group: bool,
    },
    /// 用户自定义分组。
    UserGroup,
    /// 用户自定义分隔线。
    UserSeparator,
    /// 容器空白区域。
    EmptyArea,
}

/// 排序右键菜单可执行动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReorderMenuAction {
    /// 在当前目标上方插入用户分隔线。
    InsertSeparatorAbove,
    /// 在当前目标下方插入用户分隔线。
    InsertSeparatorBelow,
    /// 将当前业务条目移入新建可折叠分组。
    MoveIntoNewGroup,
    /// 将当前业务条目移出所在用户分组。
    RemoveFromGroup,
    /// 在容器空白区新建可折叠分组。
    NewGroup,
    /// 在容器空白区新增用户分隔线。
    AddSeparator,
    /// 内联重命名用户分组。
    RenameGroup,
    /// 解散用户分组（组内子项安全退回父级原位）。
    Ungroup,
    /// 删除用户分隔线。
    DeleteSeparator,
    /// 恢复开发者默认排序。
    ResetToDefault,
}

/// 单条构建完成的右键菜单项描述（动作 + 本地化文案 + 单色图标）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderMenuEntry {
    /// 菜单项对应的语义动作。
    pub action: ReorderMenuAction,
    /// 本地化显示文案。
    pub label: String,
    /// ADR-0078 单色操作图标。
    pub icon: FluentIcon,
}

/// 排序右键菜单与默认分组标题的可注入本地化文案表。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderMenuLabels {
    /// “在上方插入分隔线”文案。
    pub insert_separator_above: String,
    /// “在下方插入分隔线”文案。
    pub insert_separator_below: String,
    /// “移入新建分组”文案。
    pub move_into_new_group: String,
    /// “移出分组”文案。
    pub remove_from_group: String,
    /// “新建分组”文案。
    pub new_group: String,
    /// “新增分隔线”文案。
    pub add_separator: String,
    /// “重命名分组”文案。
    pub rename_group: String,
    /// “解散分组”文案。
    pub ungroup: String,
    /// “删除分隔线”文案。
    pub delete_separator: String,
    /// “恢复默认排序”文案。
    pub reset_to_default: String,
    /// 新建分组及空标题回退时的默认分组名。
    pub default_group_title: String,
}

impl Default for ReorderMenuLabels {
    fn default() -> Self {
        Self {
            insert_separator_above: "Insert Separator Above".to_owned(),
            insert_separator_below: "Insert Separator Below".to_owned(),
            move_into_new_group: "Move to New Group".to_owned(),
            remove_from_group: "Remove from Group".to_owned(),
            new_group: "New Group".to_owned(),
            add_separator: "Add Separator".to_owned(),
            rename_group: "Rename Group".to_owned(),
            ungroup: "Ungroup".to_owned(),
            delete_separator: "Delete Separator".to_owned(),
            reset_to_default: "Reset to Default Order".to_owned(),
            default_group_title: "New Group".to_owned(),
        }
    }
}

impl ReorderMenuLabels {
    /// 查询指定动作对应的本地化文案。
    #[must_use]
    pub fn label_for(&self, action: ReorderMenuAction) -> &str {
        match action {
            ReorderMenuAction::InsertSeparatorAbove => &self.insert_separator_above,
            ReorderMenuAction::InsertSeparatorBelow => &self.insert_separator_below,
            ReorderMenuAction::MoveIntoNewGroup => &self.move_into_new_group,
            ReorderMenuAction::RemoveFromGroup => &self.remove_from_group,
            ReorderMenuAction::NewGroup => &self.new_group,
            ReorderMenuAction::AddSeparator => &self.add_separator,
            ReorderMenuAction::RenameGroup => &self.rename_group,
            ReorderMenuAction::Ungroup => &self.ungroup,
            ReorderMenuAction::DeleteSeparator => &self.delete_separator,
            ReorderMenuAction::ResetToDefault => &self.reset_to_default,
        }
    }

    /// 返回指定动作遵循 ADR-0078 的单色 [`FluentIcon`]。
    #[must_use]
    pub const fn icon_for(action: ReorderMenuAction) -> FluentIcon {
        match action {
            ReorderMenuAction::InsertSeparatorAbove | ReorderMenuAction::InsertSeparatorBelow => {
                FluentIcon::Minus
            }
            ReorderMenuAction::MoveIntoNewGroup => FluentIcon::Group,
            ReorderMenuAction::RemoveFromGroup => FluentIcon::ArrowRight,
            ReorderMenuAction::NewGroup => FluentIcon::FolderAdd,
            ReorderMenuAction::AddSeparator => FluentIcon::AddCircle,
            ReorderMenuAction::RenameGroup => FluentIcon::Rename,
            ReorderMenuAction::Ungroup => FluentIcon::Ungroup,
            ReorderMenuAction::DeleteSeparator => FluentIcon::Delete,
            ReorderMenuAction::ResetToDefault => FluentIcon::Undo,
        }
    }
}

/// 根据目标类型与是否支持分组构建上下文敏感的右键菜单条目列表。
#[must_use]
pub fn build_reorder_context_menu(
    target: ReorderMenuTargetKind,
    allow_groups: bool,
    labels: &ReorderMenuLabels,
) -> Vec<ReorderMenuEntry> {
    let mut actions = Vec::new();
    match target {
        ReorderMenuTargetKind::Item { in_group } => {
            actions.push(ReorderMenuAction::InsertSeparatorAbove);
            actions.push(ReorderMenuAction::InsertSeparatorBelow);
            if allow_groups {
                actions.push(ReorderMenuAction::MoveIntoNewGroup);
            }
            if in_group {
                actions.push(ReorderMenuAction::RemoveFromGroup);
            }
            actions.push(ReorderMenuAction::ResetToDefault);
        }
        ReorderMenuTargetKind::UserGroup => {
            actions.push(ReorderMenuAction::RenameGroup);
            actions.push(ReorderMenuAction::Ungroup);
            actions.push(ReorderMenuAction::InsertSeparatorAbove);
            actions.push(ReorderMenuAction::InsertSeparatorBelow);
            actions.push(ReorderMenuAction::ResetToDefault);
        }
        ReorderMenuTargetKind::UserSeparator => {
            actions.push(ReorderMenuAction::DeleteSeparator);
            actions.push(ReorderMenuAction::ResetToDefault);
        }
        ReorderMenuTargetKind::EmptyArea => {
            if allow_groups {
                actions.push(ReorderMenuAction::NewGroup);
            }
            actions.push(ReorderMenuAction::AddSeparator);
            actions.push(ReorderMenuAction::ResetToDefault);
        }
    }

    actions
        .into_iter()
        .map(|action| ReorderMenuEntry {
            action,
            label: labels.label_for(action).to_owned(),
            icon: ReorderMenuLabels::icon_for(action),
        })
        .collect()
}
