use unbound_icons::FluentIcon;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReorderMenuTargetKind {
    Item { in_group: bool },
    UserGroup,
    UserSeparator,
    EmptyArea,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReorderMenuAction {
    InsertSeparatorAbove,
    InsertSeparatorBelow,
    MoveIntoNewGroup,
    RemoveFromGroup,
    NewGroup,
    AddSeparator,
    RenameGroup,
    Ungroup,
    DeleteSeparator,
    ResetToDefault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderMenuEntry {
    pub action: ReorderMenuAction,
    pub label: String,
    pub icon: FluentIcon,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderMenuLabels {
    pub insert_separator_above: String,
    pub insert_separator_below: String,
    pub move_into_new_group: String,
    pub remove_from_group: String,
    pub new_group: String,
    pub add_separator: String,
    pub rename_group: String,
    pub ungroup: String,
    pub delete_separator: String,
    pub reset_to_default: String,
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
