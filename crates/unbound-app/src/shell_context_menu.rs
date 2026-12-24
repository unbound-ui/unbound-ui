//! 工作区窗口外壳右键上下文菜单（基于 ADR-0073 单会话服务与声明式装配）。
//!
//! 职责边界：
//! - 定义全部外壳右键菜单目标（[`ShellContextMenuTarget`]）、动作路由（[`ShellContextAction`]）
//!   与纯只读装配上下文（[`ShellMenuContext`]）；
//! - 通过 [`MenuComposer`]、[`MenuSection`] 与 [`MenuContributor`] 声明式装配
//!   `Tab` / `ColorGroupHeader` / `TabStrip` 三类目标菜单、共享视图项与宿主扩展项；
//! - 为每个可交互条目绑定稳定语义 [`MenuItemId`]，通过 [`resolve_shell_action`]
//!   完成无歧义确定性解码，彻底移除路径哈希表映射；
//! - 通过 [`ShellContextMenuSession`] 封装 [`ContextMenuService`]，统一管理单会话
//!   [`SessionToken`]、语义化解散原因与路径激活桥接。

use unbound_input::{CommandId, builtin_commands};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    ContextMenuDismissReason, ContextMenuService, ContextMenuState, MenuComposer, MenuContribution,
    MenuContributor, MenuInteraction, MenuItem, MenuItemId, MenuSection, Placement, SessionToken,
};
use unbound_workspace::{ColorGroupId, NodeId as WorkspaceNodeId, SlotId, TabSlotKind, Workspace};

use crate::i18n::global_locale;
use crate::workspace_delegate::{TabAddMenuContext, TabContextMenuContext, WorkspaceMenuAction};

#[allow(dead_code)]
mod app_strings {
    include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));
}

// ============================================================================
// 语义分组定义（决定相邻非空分组间的自动分隔符与确定性排序）
// ============================================================================

const SECTION_TAB_PRIMARY: MenuSection = MenuSection::new("shell.tab.primary", 100);
const SECTION_TAB_LAYOUT: MenuSection = MenuSection::new("shell.tab.layout", 200);
const SECTION_TAB_CLOSE: MenuSection = MenuSection::new("shell.tab.close", 300);
const SECTION_HISTORY_VIEW: MenuSection = MenuSection::new("shell.history_view", 400);
const SECTION_HOST_EXTENSIONS: MenuSection = MenuSection::new("shell.host_extensions", 500);

const SECTION_STRIP_PRIMARY: MenuSection = MenuSection::new("shell.strip.primary", 100);
const SECTION_VIEW_LAYOUT: MenuSection = MenuSection::new("shell.view.layout", 400);

const SECTION_CG_PRIMARY: MenuSection = MenuSection::new("shell.color_group.primary", 100);
const SECTION_CG_ORGANIZE: MenuSection = MenuSection::new("shell.color_group.organize", 200);
const SECTION_CG_DANGER: MenuSection = MenuSection::new("shell.color_group.danger", 300);

// ============================================================================
// 稳定语义 MenuItemId 常量与动态前缀
// ============================================================================

const ID_TAB_NEW: &str = "shell.tab.new";
const ID_TAB_COLOR_GROUP: &str = "shell.tab.color_group";
const PREFIX_TAB_COLOR_GROUP_ADD: &str = "shell.tab.color_group.add:";
const ID_TAB_COLOR_GROUP_NEW: &str = "shell.tab.color_group.new";
const ID_TAB_COLOR_GROUP_REMOVE: &str = "shell.tab.color_group.remove";
const ID_TAB_DUPLICATE: &str = "shell.tab.duplicate";
const ID_TAB_MOVE: &str = "shell.tab.move";
const ID_TAB_MOVE_NEW_WINDOW: &str = "shell.tab.move.new_window";
const PREFIX_TAB_MOVE_GROUP: &str = "shell.tab.move.group:";
const ID_TAB_TOGGLE_PIN: &str = "shell.tab.toggle_pin";
const ID_TAB_SPLIT_RIGHT: &str = "shell.tab.split.right";
const ID_TAB_SPLIT_DOWN: &str = "shell.tab.split.down";
const ID_TAB_MOVE_NESTED: &str = "shell.tab.move.nested";
const ID_TAB_CLOSE: &str = "shell.tab.close";
const ID_TAB_CLOSE_OTHERS: &str = "shell.tab.close_others";
const ID_TAB_CLOSE_RIGHT: &str = "shell.tab.close_right";

const ID_STRIP_NEW_TAB: &str = "shell.strip.new_tab";

const ID_REOPEN_CLOSED: &str = "shell.reopen_closed";
const ID_TOGGLE_VERTICAL_TABS: &str = "shell.view.toggle_vertical_tabs";
const ID_PIN_VERTICAL_TABS: &str = "shell.view.pin_vertical_tabs";

const ID_CG_RENAME_RECOLOR: &str = "shell.color_group.rename_recolor";
const ID_CG_NEW_TAB: &str = "shell.color_group.new_tab";
const ID_CG_TOGGLE_COLLAPSED: &str = "shell.color_group.toggle_collapsed";
const ID_CG_UNGROUP: &str = "shell.color_group.ungroup";
const ID_CG_MOVE_NEW_WINDOW: &str = "shell.color_group.move_new_window";
const ID_CG_CLOSE_ALL: &str = "shell.color_group.close_all";

const PREFIX_HOST_ACTION: &str = "host:";
const PREFIX_HOST_GROUP: &str = "host_group:";

// ============================================================================
// 公开内部类型：动作枚举、目标枚举与装配输入上下文
// ============================================================================

/// 右键菜单动作路由条目（由稳定语义 [`MenuItemId`] 确定性解码得到）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ShellContextAction {
    /// 在指定标签组的目标槽位后新建默认标签。
    NewTabInGroup {
        group_id: WorkspaceNodeId,
        after_slot_id: SlotId,
    },
    /// 将标签加入已有色彩组。
    AddToExistingColorGroup {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
        color_group_id: ColorGroupId,
    },
    /// 为标签创建新的色彩组。
    AddToNewColorGroup {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 将标签从当前色彩组移除。
    RemoveFromColorGroup {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 复制当前标签。
    DuplicateTab {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 将标签移出至新窗口。
    MoveTabToNewWindow {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 将标签移入同窗其他标签组。
    MoveTabToGroup {
        slot_id: SlotId,
        target_group_id: WorkspaceNodeId,
    },
    /// 切换标签固定状态。
    TogglePinTab {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 向右拆分标签。
    SplitTabRight {
        slot_id: SlotId,
        group_id: WorkspaceNodeId,
    },
    /// 向下拆分标签。
    SplitTabDown {
        slot_id: SlotId,
        group_id: WorkspaceNodeId,
    },
    /// 将标签移入嵌套工作台。
    MoveToNestedWorkbench {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 关闭当前标签。
    CloseTab {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 关闭同组其他非固定标签。
    CloseOtherTabs {
        group_id: WorkspaceNodeId,
        anchor_slot_id: SlotId,
    },
    /// 关闭同组右侧非固定标签。
    CloseTabsToRight {
        group_id: WorkspaceNodeId,
        anchor_slot_id: SlotId,
    },
    /// 在标签组末尾新建默认标签。
    NewTabAtGroupEnd { group_id: WorkspaceNodeId },
    /// 重新打开最近关闭的标签。
    ReopenClosedTab,
    /// 切换水平/垂直标签栏模式。
    ToggleVerticalTabs,
    /// 切换垂直标签栏固定/折叠态。
    ToggleVerticalStripPinned,
    /// 触发宿主通过 `WorkspaceDelegate` 注册的扩展动作。
    HostExtension {
        action_id: String,
        ctx: TabContextMenuContext,
    },
    /// 触发宿主通过 `WorkspaceDelegate::add_tab_menu_items` 注册的新建按钮菜单动作。
    AddTabMenuAction {
        action_id: String,
        ctx: TabAddMenuContext,
    },
    /// 触发宿主通过 `WorkspaceDelegate::add_dropdown_menu_items` 注册的 `+ | v` 下拉菜单动作。
    AddDropdownAction {
        action_id: String,
        ctx: TabAddMenuContext,
    },
    /// 打开色彩组标题头「重命名与配色」轻量气泡。
    OpenColorGroupEditor {
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
        anchor_key: u64,
        anchor_pos: Vec2,
    },
    /// 在指定色彩组内新建默认标签。
    NewTabInColorGroup {
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
    },
    /// 切换色彩组折叠/展开态。
    ToggleColorGroupCollapsed {
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
    },
    /// 解散色彩组（保留成员标签）。
    UngroupColorGroup {
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
    },
    /// 将色彩组内全部标签移至新窗口。
    MoveColorGroupToNewWindow {
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
    },
    /// 关闭色彩组内全部标签。
    CloseAllTabsInColorGroup {
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
    },
}

/// 右键上下文菜单的目标实体类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellContextMenuTarget {
    /// 标签卡片目标。
    Tab {
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
    },
    /// 色彩组标题头目标。
    ColorGroupHeader {
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
    },
    /// 标签栏空白区或融合标题栏拖拽区目标。
    TabStrip { group_id: WorkspaceNodeId },
    /// 标签栏 `+` 新建按钮下拉菜单目标。
    TabAdd { group_id: WorkspaceNodeId },
    /// 标签栏 `+ | v` 附属下拉按钮菜单目标。
    TabAddDropdown { group_id: WorkspaceNodeId },
}

impl ShellContextMenuTarget {
    /// 判断该目标实体在当前工作区中是否仍然存活。
    #[must_use]
    pub(crate) fn is_valid_in(self, workspace: &Workspace) -> bool {
        match self {
            Self::Tab { group_id, slot_id } => workspace
                .root()
                .find_group(group_id)
                .and_then(|g| g.find_slot(slot_id))
                .is_some(),
            Self::ColorGroupHeader {
                group_id,
                color_group_id,
            } => workspace
                .root()
                .find_group(group_id)
                .and_then(|g| g.find_color_group(color_group_id))
                .is_some(),
            Self::TabStrip { group_id }
            | Self::TabAdd { group_id }
            | Self::TabAddDropdown { group_id } => workspace.root().find_group(group_id).is_some(),
        }
    }
}

/// 声明式菜单装配所需的纯只读输入上下文。
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellMenuContext<'a> {
    /// 当前工作区模型只读引用。
    pub(crate) workspace: &'a Workspace,
    /// 右键命中的目标实体。
    pub(crate) target: ShellContextMenuTarget,
    /// 是否存在可恢复的已关闭标签历史。
    pub(crate) has_closed_history: bool,
    /// 当前是否处于垂直标签栏模式。
    pub(crate) is_vertical_tabs: bool,
    /// 当前目标标签是否允许克隆复制（仅对 `Tab` 目标生效）。
    pub(crate) can_clone: bool,
    /// 当前目标标签是否允许关闭（仅对 `Tab` 目标生效）。
    pub(crate) closable: bool,
    /// 宿主通过 `WorkspaceDelegate::tab_context_menu_items` 提供的扩展项切片。
    pub(crate) host_actions: &'a [WorkspaceMenuAction],
}

// ============================================================================
// 稳定语义 ID 确定性解码
// ============================================================================

/// 将稳定语义 [`MenuItemId`] 确定性解码为 [`ShellContextAction`]。
#[must_use]
pub(crate) fn resolve_shell_action(
    item_id: &MenuItemId,
    target: ShellContextMenuTarget,
    anchor_key: u64,
    anchor_pos: Vec2,
    tab_menu_ctx: Option<TabContextMenuContext>,
    tab_add_menu_ctx: Option<TabAddMenuContext>,
) -> Option<ShellContextAction> {
    let id = item_id.as_str();

    if let Some(action_id) = id.strip_prefix(PREFIX_HOST_ACTION) {
        if action_id.is_empty() {
            return None;
        }
        return match target {
            ShellContextMenuTarget::TabAdd { .. } => {
                let ctx = tab_add_menu_ctx?;
                Some(ShellContextAction::AddTabMenuAction {
                    action_id: action_id.to_owned(),
                    ctx,
                })
            }
            ShellContextMenuTarget::TabAddDropdown { .. } => {
                let ctx = tab_add_menu_ctx?;
                Some(ShellContextAction::AddDropdownAction {
                    action_id: action_id.to_owned(),
                    ctx,
                })
            }
            _ => {
                let ctx = tab_menu_ctx?;
                Some(ShellContextAction::HostExtension {
                    action_id: action_id.to_owned(),
                    ctx,
                })
            }
        };
    }

    match id {
        ID_REOPEN_CLOSED => return Some(ShellContextAction::ReopenClosedTab),
        ID_TOGGLE_VERTICAL_TABS => return Some(ShellContextAction::ToggleVerticalTabs),
        ID_PIN_VERTICAL_TABS => return Some(ShellContextAction::ToggleVerticalStripPinned),
        _ => {}
    }

    match target {
        ShellContextMenuTarget::Tab { group_id, slot_id } => {
            if let Some(raw_str) = id.strip_prefix(PREFIX_TAB_COLOR_GROUP_ADD) {
                let raw = raw_str.parse::<u64>().ok()?;
                return Some(ShellContextAction::AddToExistingColorGroup {
                    group_id,
                    slot_id,
                    color_group_id: ColorGroupId::new(raw),
                });
            }
            if let Some(raw_str) = id.strip_prefix(PREFIX_TAB_MOVE_GROUP) {
                let raw = raw_str.parse::<u64>().ok()?;
                return Some(ShellContextAction::MoveTabToGroup {
                    slot_id,
                    target_group_id: WorkspaceNodeId::new(raw),
                });
            }
            match id {
                ID_TAB_NEW => Some(ShellContextAction::NewTabInGroup {
                    group_id,
                    after_slot_id: slot_id,
                }),
                ID_TAB_COLOR_GROUP_NEW => {
                    Some(ShellContextAction::AddToNewColorGroup { group_id, slot_id })
                }
                ID_TAB_COLOR_GROUP_REMOVE => {
                    Some(ShellContextAction::RemoveFromColorGroup { group_id, slot_id })
                }
                ID_TAB_DUPLICATE => Some(ShellContextAction::DuplicateTab { group_id, slot_id }),
                ID_TAB_MOVE_NEW_WINDOW => {
                    Some(ShellContextAction::MoveTabToNewWindow { group_id, slot_id })
                }
                ID_TAB_TOGGLE_PIN => Some(ShellContextAction::TogglePinTab { group_id, slot_id }),
                ID_TAB_SPLIT_RIGHT => Some(ShellContextAction::SplitTabRight { slot_id, group_id }),
                ID_TAB_SPLIT_DOWN => Some(ShellContextAction::SplitTabDown { slot_id, group_id }),
                ID_TAB_MOVE_NESTED => {
                    Some(ShellContextAction::MoveToNestedWorkbench { group_id, slot_id })
                }
                ID_TAB_CLOSE => Some(ShellContextAction::CloseTab { group_id, slot_id }),
                ID_TAB_CLOSE_OTHERS => Some(ShellContextAction::CloseOtherTabs {
                    group_id,
                    anchor_slot_id: slot_id,
                }),
                ID_TAB_CLOSE_RIGHT => Some(ShellContextAction::CloseTabsToRight {
                    group_id,
                    anchor_slot_id: slot_id,
                }),
                _ => None,
            }
        }
        ShellContextMenuTarget::TabStrip { group_id } => match id {
            ID_STRIP_NEW_TAB => Some(ShellContextAction::NewTabAtGroupEnd { group_id }),
            _ => None,
        },
        ShellContextMenuTarget::ColorGroupHeader {
            group_id,
            color_group_id,
        } => match id {
            ID_CG_RENAME_RECOLOR => Some(ShellContextAction::OpenColorGroupEditor {
                group_id,
                color_group_id,
                anchor_key,
                anchor_pos,
            }),
            ID_CG_NEW_TAB => Some(ShellContextAction::NewTabInColorGroup {
                group_id,
                color_group_id,
            }),
            ID_CG_TOGGLE_COLLAPSED => Some(ShellContextAction::ToggleColorGroupCollapsed {
                group_id,
                color_group_id,
            }),
            ID_CG_UNGROUP => Some(ShellContextAction::UngroupColorGroup {
                group_id,
                color_group_id,
            }),
            ID_CG_MOVE_NEW_WINDOW => Some(ShellContextAction::MoveColorGroupToNewWindow {
                group_id,
                color_group_id,
            }),
            ID_CG_CLOSE_ALL => Some(ShellContextAction::CloseAllTabsInColorGroup {
                group_id,
                color_group_id,
            }),
            _ => None,
        },
        ShellContextMenuTarget::TabAdd { .. } | ShellContextMenuTarget::TabAddDropdown { .. } => {
            None
        }
    }
}

// ============================================================================
// ADR-0073 声明式贡献者与装配入口
// ============================================================================

/// 标签卡片专属菜单贡献者（新建、色彩组、复制、移动、固定、分屏与关闭）。
struct TabTargetContributor;

impl<'a> MenuContributor<ShellMenuContext<'a>> for TabTargetContributor {
    fn contribute(&self, ctx: &ShellMenuContext<'a>, out: &mut Vec<MenuContribution>) {
        let ShellContextMenuTarget::Tab { group_id, slot_id } = ctx.target else {
            return;
        };
        let Some(group) = ctx.workspace.root().find_group(group_id) else {
            return;
        };
        let Some(slot_idx) = group.slot_index(slot_id) else {
            return;
        };
        let slot = &group.slots[slot_idx];
        let has_other_closable = group
            .slots
            .iter()
            .enumerate()
            .any(|(i, s)| i != slot_idx && !s.pinned);
        let has_right_closable = group
            .slots
            .iter()
            .enumerate()
            .any(|(i, s)| i > slot_idx && !s.pinned);

        let copy = app_strings::AppDialogStrings::for_locale(global_locale());

        // 1. 新建标签
        out.push(MenuContribution::new(
            SECTION_TAB_PRIMARY,
            10,
            MenuItem::action(copy.shell_menu_new_tab).with_id(ID_TAB_NEW),
        ));

        // 2. Add to group 二级子菜单
        let mut group_sub_items = Vec::new();
        for cg in &group.color_groups {
            let label = if cg.title.trim().is_empty() {
                copy.fmt_shell_menu_group_numbered(cg.id.raw())
            } else {
                cg.title.clone()
            };
            group_sub_items.push(
                MenuItem::action(label)
                    .with_id(format!("{PREFIX_TAB_COLOR_GROUP_ADD}{}", cg.id.raw()))
                    .checked(slot.color_group_id == Some(cg.id)),
            );
        }
        if !group_sub_items.is_empty() {
            group_sub_items.push(MenuItem::separator());
        }
        group_sub_items
            .push(MenuItem::action(copy.shell_menu_new_group).with_id(ID_TAB_COLOR_GROUP_NEW));
        if slot.color_group_id.is_some() {
            group_sub_items.push(
                MenuItem::action(copy.shell_menu_remove_from_group)
                    .with_id(ID_TAB_COLOR_GROUP_REMOVE),
            );
        }
        let mut add_to_group_item = MenuItem::action(copy.shell_menu_add_to_group)
            .with_id(ID_TAB_COLOR_GROUP)
            .with_submenu(group_sub_items);
        if slot.pinned {
            add_to_group_item = add_to_group_item.disabled();
        }
        out.push(MenuContribution::new(
            SECTION_TAB_PRIMARY,
            20,
            add_to_group_item,
        ));

        // 3. Duplicate tab
        let mut dup_item = MenuItem::action(copy.shell_menu_duplicate_tab)
            .with_id(ID_TAB_DUPLICATE)
            .with_command_id(CommandId::new(builtin_commands::TAB_DUPLICATE))
            .with_shortcut("Ctrl+Shift+K");
        if !ctx.can_clone {
            dup_item = dup_item.disabled();
        }
        out.push(MenuContribution::new(SECTION_TAB_PRIMARY, 30, dup_item));

        // 4. Move tab to 二级子菜单
        let mut move_sub_items =
            vec![MenuItem::action(copy.shell_menu_new_window).with_id(ID_TAB_MOVE_NEW_WINDOW)];
        let other_groups: Vec<WorkspaceNodeId> = ctx
            .workspace
            .root()
            .collect_group_ids()
            .into_iter()
            .filter(|id| *id != group_id)
            .collect();
        if !other_groups.is_empty() {
            move_sub_items.push(MenuItem::separator());
            for (pane_ord, other_gid) in other_groups.into_iter().enumerate() {
                move_sub_items.push(
                    MenuItem::action(copy.fmt_shell_menu_pane_numbered(pane_ord + 1))
                        .with_id(format!("{PREFIX_TAB_MOVE_GROUP}{}", other_gid.raw())),
                );
            }
        }
        out.push(MenuContribution::new(
            SECTION_TAB_PRIMARY,
            40,
            MenuItem::action(copy.shell_menu_move_tab_to)
                .with_id(ID_TAB_MOVE)
                .with_submenu(move_sub_items),
        ));

        // 5. Pin tab / Unpin tab
        let pin_label = if slot.pinned {
            copy.shell_menu_unpin_tab
        } else {
            copy.shell_menu_pin_tab
        };
        out.push(MenuContribution::new(
            SECTION_TAB_PRIMARY,
            50,
            MenuItem::action(pin_label).with_id(ID_TAB_TOGGLE_PIN),
        ));

        // 6. Split right / Split down / Move to nested workbench
        let can_split_tab = group.slots.len() > 1;
        let mut split_right_item =
            MenuItem::action(copy.shell_menu_split_right).with_id(ID_TAB_SPLIT_RIGHT);
        let mut split_down_item =
            MenuItem::action(copy.shell_menu_split_down).with_id(ID_TAB_SPLIT_DOWN);
        if !can_split_tab {
            split_right_item = split_right_item.disabled();
            split_down_item = split_down_item.disabled();
        }
        out.push(MenuContribution::new(
            SECTION_TAB_LAYOUT,
            10,
            split_right_item,
        ));
        out.push(MenuContribution::new(
            SECTION_TAB_LAYOUT,
            20,
            split_down_item,
        ));
        let mut nested_item =
            MenuItem::action(copy.shell_menu_move_nested).with_id(ID_TAB_MOVE_NESTED);
        if !ctx.workspace.policy().allow_nested_workbench {
            nested_item = nested_item.disabled();
        }
        out.push(MenuContribution::new(SECTION_TAB_LAYOUT, 30, nested_item));

        // 7. Close tab / Close other tabs / Close tabs to right
        let mut close_item = MenuItem::action(copy.shell_menu_close_tab)
            .with_id(ID_TAB_CLOSE)
            .with_command_id(CommandId::new(builtin_commands::TAB_CLOSE))
            .with_shortcut("Ctrl+W");
        if !ctx.closable {
            close_item = close_item.disabled();
        }
        out.push(MenuContribution::new(SECTION_TAB_CLOSE, 10, close_item));

        let mut close_others_item =
            MenuItem::action(copy.shell_menu_close_others).with_id(ID_TAB_CLOSE_OTHERS);
        if !has_other_closable {
            close_others_item = close_others_item.disabled();
        }
        out.push(MenuContribution::new(
            SECTION_TAB_CLOSE,
            20,
            close_others_item,
        ));

        let mut close_right_item =
            MenuItem::action(copy.shell_menu_close_right).with_id(ID_TAB_CLOSE_RIGHT);
        if !has_right_closable {
            close_right_item = close_right_item.disabled();
        }
        out.push(MenuContribution::new(
            SECTION_TAB_CLOSE,
            30,
            close_right_item,
        ));
    }
}

/// 色彩组标题头专属菜单贡献者。
struct ColorGroupHeaderContributor;

impl<'a> MenuContributor<ShellMenuContext<'a>> for ColorGroupHeaderContributor {
    fn contribute(&self, ctx: &ShellMenuContext<'a>, out: &mut Vec<MenuContribution>) {
        let ShellContextMenuTarget::ColorGroupHeader {
            group_id,
            color_group_id,
        } = ctx.target
        else {
            return;
        };
        let Some(cg) = ctx
            .workspace
            .root()
            .find_group(group_id)
            .and_then(|g| g.find_color_group(color_group_id))
        else {
            return;
        };
        let copy = app_strings::AppDialogStrings::for_locale(global_locale());

        out.push(MenuContribution::new(
            SECTION_CG_PRIMARY,
            10,
            MenuItem::action(copy.shell_menu_cg_rename_recolor).with_id(ID_CG_RENAME_RECOLOR),
        ));
        out.push(MenuContribution::new(
            SECTION_CG_PRIMARY,
            20,
            MenuItem::action(copy.shell_menu_cg_new_tab).with_id(ID_CG_NEW_TAB),
        ));
        out.push(MenuContribution::new(
            SECTION_CG_PRIMARY,
            30,
            MenuItem::action(if cg.collapsed {
                copy.shell_menu_cg_expand
            } else {
                copy.shell_menu_cg_collapse
            })
            .with_id(ID_CG_TOGGLE_COLLAPSED),
        ));

        out.push(MenuContribution::new(
            SECTION_CG_ORGANIZE,
            10,
            MenuItem::action(copy.shell_menu_cg_ungroup).with_id(ID_CG_UNGROUP),
        ));
        out.push(MenuContribution::new(
            SECTION_CG_ORGANIZE,
            20,
            MenuItem::action(copy.shell_menu_cg_move_new_window).with_id(ID_CG_MOVE_NEW_WINDOW),
        ));

        out.push(MenuContribution::new(
            SECTION_CG_DANGER,
            10,
            MenuItem::action(copy.shell_menu_cg_close_all)
                .with_id(ID_CG_CLOSE_ALL)
                .danger(true),
        ));
    }
}

/// 标签栏空白区专属菜单贡献者。
struct TabStripTargetContributor;

impl<'a> MenuContributor<ShellMenuContext<'a>> for TabStripTargetContributor {
    fn contribute(&self, ctx: &ShellMenuContext<'a>, out: &mut Vec<MenuContribution>) {
        let ShellContextMenuTarget::TabStrip { group_id } = ctx.target else {
            return;
        };
        if ctx.workspace.root().find_group(group_id).is_none() {
            return;
        }
        let copy = app_strings::AppDialogStrings::for_locale(global_locale());
        out.push(MenuContribution::new(
            SECTION_STRIP_PRIMARY,
            10,
            MenuItem::action(copy.shell_menu_new_tab).with_id(ID_STRIP_NEW_TAB),
        ));
    }
}

/// 跨目标共享视图与历史贡献者（`Tab` 与 `TabStrip` 共享恢复关闭标签与垂直标签栏切换）。
struct SharedViewContributor;

impl<'a> MenuContributor<ShellMenuContext<'a>> for SharedViewContributor {
    fn contribute(&self, ctx: &ShellMenuContext<'a>, out: &mut Vec<MenuContribution>) {
        let (reopen_section, view_section) = match ctx.target {
            ShellContextMenuTarget::Tab { group_id, slot_id } => {
                let exists = ctx
                    .workspace
                    .root()
                    .find_group(group_id)
                    .and_then(|g| g.find_slot(slot_id))
                    .is_some();
                if !exists {
                    return;
                }
                (SECTION_HISTORY_VIEW, SECTION_HISTORY_VIEW)
            }
            ShellContextMenuTarget::TabStrip { group_id } => {
                if ctx.workspace.root().find_group(group_id).is_none() {
                    return;
                }
                (SECTION_STRIP_PRIMARY, SECTION_VIEW_LAYOUT)
            }
            ShellContextMenuTarget::ColorGroupHeader { .. }
            | ShellContextMenuTarget::TabAdd { .. }
            | ShellContextMenuTarget::TabAddDropdown { .. } => return,
        };
        let copy = app_strings::AppDialogStrings::for_locale(global_locale());

        let mut reopen_item = MenuItem::action(copy.shell_menu_reopen_closed)
            .with_id(ID_REOPEN_CLOSED)
            .with_command_id(CommandId::new(builtin_commands::TAB_REOPEN_CLOSED))
            .with_shortcut("Ctrl+Shift+T");
        if !ctx.has_closed_history {
            reopen_item = reopen_item.disabled();
        }
        out.push(MenuContribution::new(reopen_section, 20, reopen_item));

        let toggle_vertical_item = MenuItem::action(copy.shell_menu_toggle_vertical_tabs)
            .with_id(ID_TOGGLE_VERTICAL_TABS)
            .with_command_id(CommandId::new(builtin_commands::TAB_TOGGLE_VERTICAL))
            .with_shortcut("Ctrl+Shift+,")
            .checked(ctx.is_vertical_tabs);
        out.push(MenuContribution::new(
            view_section,
            30,
            toggle_vertical_item,
        ));

        if ctx.is_vertical_tabs {
            let pin_vertical_item = MenuItem::action(copy.shell_menu_pin_vertical_tabs)
                .with_id(ID_PIN_VERTICAL_TABS)
                .checked(ctx.workspace.policy().vertical_strip_pinned);
            out.push(MenuContribution::new(view_section, 40, pin_vertical_item));
        }
    }
}

/// 宿主扩展菜单贡献者（递归展开 `WorkspaceMenuAction`，分隔符由 `MenuComposer` 自动清理）。
struct HostExtensionContributor;

impl<'a> MenuContributor<ShellMenuContext<'a>> for HostExtensionContributor {
    fn contribute(&self, ctx: &ShellMenuContext<'a>, out: &mut Vec<MenuContribution>) {
        let ShellContextMenuTarget::Tab { group_id, slot_id } = ctx.target else {
            return;
        };
        let exists = ctx
            .workspace
            .root()
            .find_group(group_id)
            .and_then(|g| g.find_slot(slot_id))
            .is_some();
        if !exists || ctx.host_actions.is_empty() {
            return;
        }

        let mut order: i32 = 0;
        for action in ctx.host_actions {
            if action.separator_before {
                out.push(MenuContribution::new(
                    SECTION_HOST_EXTENSIONS,
                    order,
                    MenuItem::separator(),
                ));
                order = order.saturating_add(1);
            }
            out.push(MenuContribution::new(
                SECTION_HOST_EXTENSIONS,
                order,
                build_host_menu_item(action),
            ));
            order = order.saturating_add(1);
        }
    }
}

fn build_host_menu_item(action: &WorkspaceMenuAction) -> MenuItem {
    let mut item = MenuItem::action(action.label.clone()).with_widget_icon(action.icon.clone());
    if let Some(ref shortcut) = action.shortcut {
        item = item.with_shortcut(shortcut.clone());
    }
    if !action.enabled {
        item = item.disabled();
    }
    if action.children.is_empty() {
        item = item.with_id(format!("{PREFIX_HOST_ACTION}{}", action.id));
    } else {
        item = item
            .with_id(format!("{PREFIX_HOST_GROUP}{}", action.id))
            .with_submenu(build_host_submenu_items(&action.children));
    }
    item
}

/// 将宿主 [`WorkspaceMenuAction`] 列表递归转换为可渲染的 [`MenuItem`] 列表（用于 `+` 与 `+ | v` 菜单）。
#[must_use]
pub(crate) fn build_host_menu_items(actions: &[WorkspaceMenuAction]) -> Vec<MenuItem> {
    build_host_submenu_items(actions)
}

fn build_host_submenu_items(actions: &[WorkspaceMenuAction]) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for action in actions {
        if action.separator_before {
            out.push(MenuItem::separator());
        }
        out.push(build_host_menu_item(action));
    }
    out
}

/// 基于 ADR-0073 [`MenuComposer`] 声明式装配外壳右键上下文菜单条目。
///
/// 自动完成贡献者分组排序、组间分隔符插入与递归首尾/双分隔符清理。
#[must_use]
pub(crate) fn compose_shell_context_menu(ctx: &ShellMenuContext<'_>) -> Vec<MenuItem> {
    let mut composer = MenuComposer::new();
    composer
        .register(TabTargetContributor)
        .register(ColorGroupHeaderContributor)
        .register(TabStripTargetContributor)
        .register(SharedViewContributor)
        .register(HostExtensionContributor);
    composer.compose(ctx)
}

/// 从目标标签槽位构建宿主扩展回调所需的 [`TabContextMenuContext`]。
#[must_use]
pub(crate) fn build_tab_menu_context(
    workspace: &Workspace,
    group_id: WorkspaceNodeId,
    slot_id: SlotId,
) -> Option<TabContextMenuContext> {
    let slot = workspace.root().find_group(group_id)?.find_slot(slot_id)?;
    let content_id = match slot.kind {
        TabSlotKind::Page(cid) => Some(cid),
        TabSlotKind::Nested(_) => None,
    };
    Some(TabContextMenuContext {
        window_id: workspace.window_id(),
        group_id,
        slot_id,
        content_id,
        is_nested: matches!(slot.kind, TabSlotKind::Nested(_)),
        pinned: slot.pinned,
    })
}

// ============================================================================
// 单会话上下文菜单托管（封装 ContextMenuService）
// ============================================================================

/// 工作区外壳单会话右键上下文菜单控制器。
#[derive(Clone, Debug, Default)]
pub(crate) struct ShellContextMenuSession {
    service: ContextMenuService,
    target: Option<ShellContextMenuTarget>,
    anchor_key: Option<u64>,
    effective_key: Option<u64>,
    tab_menu_ctx: Option<TabContextMenuContext>,
    tab_add_menu_ctx: Option<TabAddMenuContext>,
}

impl ShellContextMenuSession {
    /// 创建初始关闭状态的单会话控制器。
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 当前是否存在打开中的菜单会话。
    #[must_use]
    pub(crate) const fn is_open(&self) -> bool {
        self.service.is_open()
    }

    /// 返回最近一次解散原因（供测试与诊断）。
    #[must_use]
    #[cfg(test)]
    pub(crate) const fn last_dismiss_reason(&self) -> Option<ContextMenuDismissReason> {
        self.service.last_dismiss_reason()
    }

    /// 只读访问底层 [`ContextMenuState`]（供 `ViewBuilder::context_menu` 渲染）。
    #[must_use]
    pub(crate) const fn state(&self) -> &ContextMenuState {
        self.service.state()
    }

    /// 只读访问当前会话持有的已清理菜单项切片。
    #[must_use]
    pub(crate) fn items(&self) -> &[MenuItem] {
        self.service.items()
    }

    /// 判断当前会话是否已针对指定锚点节点打开。
    #[must_use]
    pub(crate) const fn is_open_for_anchor(&self, anchor_key: u64) -> bool {
        if !self.service.is_open() {
            return false;
        }
        match self.anchor_key {
            Some(key) => key == anchor_key,
            None => false,
        }
    }

    /// 打开或原子替换当前右键菜单会话（空菜单或纯分隔符菜单将被静默拒绝）。
    pub(crate) fn open(
        &mut self,
        anchor: Vec2,
        anchor_key: u64,
        target: ShellContextMenuTarget,
        tab_menu_ctx: Option<TabContextMenuContext>,
        items: Vec<MenuItem>,
    ) -> Option<SessionToken> {
        let token = self.service.open(anchor, anchor_key, None, items)?;
        self.target = Some(target);
        self.anchor_key = Some(anchor_key);
        self.effective_key = None;
        self.tab_menu_ctx = tab_menu_ctx;
        self.tab_add_menu_ctx = None;
        Some(token)
    }

    /// 围绕控件锚定矩形按指定 [`Placement`] 打开或原子替换当前菜单会话（用于 `+` 与 `+ | v` 按钮菜单）。
    pub(crate) fn open_anchored(
        &mut self,
        anchor_rect: Rect,
        placement: Placement,
        anchor_key: u64,
        target: ShellContextMenuTarget,
        tab_add_menu_ctx: Option<TabAddMenuContext>,
        items: Vec<MenuItem>,
    ) -> Option<SessionToken> {
        let token = self
            .service
            .open_anchored(anchor_rect, placement, anchor_key, None, items)?;
        self.target = Some(target);
        self.anchor_key = Some(anchor_key);
        self.effective_key = None;
        self.tab_menu_ctx = None;
        self.tab_add_menu_ctx = tab_add_menu_ctx;
        Some(token)
    }

    /// 按语义原因关闭当前菜单会话并清空元数据。
    pub(crate) fn dismiss(&mut self, reason: ContextMenuDismissReason) -> Option<SessionToken> {
        let token = self.service.dismiss(reason)?;
        self.clear_metadata();
        Some(token)
    }

    /// 记录当前帧经 `ViewBuilder::scoped_key` 派生后的实际菜单节点键。
    pub(crate) fn set_effective_key(&mut self, effective_key: u64) {
        if self.service.is_open() {
            self.effective_key = Some(effective_key);
        }
    }

    /// 判断事件携带的菜单节点键是否命中当前打开的右键菜单会话。
    #[must_use]
    pub(crate) const fn matches_menu_key(&self, menu_key: u64, base_menu_key: u64) -> bool {
        if !self.service.is_open() {
            return false;
        }
        match self.effective_key {
            Some(eff) => menu_key == base_menu_key || eff == menu_key,
            None => menu_key == base_menu_key,
        }
    }

    /// 校验当前会话绑定的目标实体在工作区中是否仍然存活。
    #[must_use]
    pub(crate) fn is_target_valid(&self, workspace: &Workspace) -> bool {
        self.service.is_open()
            && self
                .target
                .is_some_and(|target| target.is_valid_in(workspace))
    }

    /// 按多级索引路径激活菜单项并解码为 [`ShellContextAction`]。
    ///
    /// 禁用项、分隔符与父级子菜单项将被 [`ContextMenuService`] 自动拦截且保持菜单不解散。
    pub(crate) fn activate_path(&mut self, path: &[usize]) -> Option<ShellContextAction> {
        if !self.service.is_open() {
            return None;
        }
        let target = self.target?;
        let anchor_key = self.anchor_key?;
        let anchor_pos = self.service.open_anchor();
        let tab_menu_ctx = self.tab_menu_ctx;
        let tab_add_menu_ctx = self.tab_add_menu_ctx;
        let token = self.service.session_token();

        let interaction = self.service.activate_by_path(path, token)?;
        let item_id = match interaction {
            MenuInteraction::Activated { id, .. }
            | MenuInteraction::Toggled { id, .. }
            | MenuInteraction::SegmentSelected { id, .. } => id,
        };
        if !self.service.is_open() {
            self.clear_metadata();
        }
        resolve_shell_action(
            &item_id,
            target,
            anchor_key,
            anchor_pos,
            tab_menu_ctx,
            tab_add_menu_ctx,
        )
    }

    fn clear_metadata(&mut self) {
        self.target = None;
        self.anchor_key = None;
        self.effective_key = None;
        self.tab_menu_ctx = None;
        self.tab_add_menu_ctx = None;
    }
}

#[cfg(test)]
mod tests {
    use unbound_widgets::find_menu_item_path_by_id;
    use unbound_workspace::{
        ContentId, SplitDirection, TabGroupColor, WindowId as WorkspaceWindowId, WorkspacePolicy,
    };

    use super::*;

    fn make_workspace_with_tabs(count: usize) -> (Workspace, WorkspaceNodeId, Vec<SlotId>) {
        let mut ws = Workspace::new(
            WorkspaceWindowId::new(1),
            true,
            ContentId::new(101),
            WorkspacePolicy::default(),
        );
        let gid = ws.focused_group_id();
        let first = ws.root().find_group(gid).expect("root group").slots[0].id;
        let mut slots = vec![first];
        for i in 1..count {
            let sid = ws
                .add_tab(gid, ContentId::new(101 + i as u64), false)
                .expect("add tab");
            slots.push(sid);
        }
        (ws, gid, slots)
    }

    fn assert_separator_invariants(items: &[MenuItem]) {
        assert!(
            !items.first().is_some_and(|i| i.separator),
            "menu must not start with separator"
        );
        assert!(
            !items.last().is_some_and(|i| i.separator),
            "menu must not end with separator"
        );
        for pair in items.windows(2) {
            assert!(
                !(pair[0].separator && pair[1].separator),
                "menu must not contain adjacent separators"
            );
        }
        for item in items {
            if let Some(sub) = item.submenu.as_deref() {
                assert_separator_invariants(sub);
            }
        }
    }

    #[test]
    fn tab_target_generates_stable_ids_commands_and_dynamic_submenus() {
        let _locale_guard =
            crate::i18n::test_support::GlobalLocaleGuard::with_locale(crate::i18n::Locale::EnUs);
        let (mut ws, gid, slots) = make_workspace_with_tabs(3);
        let cg_id = ws
            .create_color_group(gid, &[slots[0]], "Docs", TabGroupColor::Teal)
            .expect("create color group");
        let (second_gid, _) = ws
            .dock_tab_as_split(slots[2], gid, SplitDirection::Right)
            .expect("split tab right");

        let ctx = ShellMenuContext {
            workspace: &ws,
            target: ShellContextMenuTarget::Tab {
                group_id: gid,
                slot_id: slots[0],
            },
            has_closed_history: true,
            is_vertical_tabs: true,
            can_clone: true,
            closable: true,
            host_actions: &[],
        };
        let items = compose_shell_context_menu(&ctx);
        assert_separator_invariants(&items);

        let dup = items
            .iter()
            .find(|i| {
                i.id.as_ref()
                    .is_some_and(|id| id.as_str() == ID_TAB_DUPLICATE)
            })
            .expect("duplicate item");
        assert_eq!(dup.label, "Duplicate tab");
        assert!(!dup.disabled);
        assert_eq!(
            dup.command_id,
            Some(CommandId::new(builtin_commands::TAB_DUPLICATE))
        );

        let close = items
            .iter()
            .find(|i| i.id.as_ref().is_some_and(|id| id.as_str() == ID_TAB_CLOSE))
            .expect("close item");
        assert_eq!(
            close.command_id,
            Some(CommandId::new(builtin_commands::TAB_CLOSE))
        );

        let reopen = items
            .iter()
            .find(|i| {
                i.id.as_ref()
                    .is_some_and(|id| id.as_str() == ID_REOPEN_CLOSED)
            })
            .expect("reopen item");
        assert!(!reopen.disabled);
        assert_eq!(
            reopen.command_id,
            Some(CommandId::new(builtin_commands::TAB_REOPEN_CLOSED))
        );

        let vertical = items
            .iter()
            .find(|i| {
                i.id.as_ref()
                    .is_some_and(|id| id.as_str() == ID_TOGGLE_VERTICAL_TABS)
            })
            .expect("vertical item");
        assert_eq!(vertical.checked, Some(true));
        assert_eq!(
            vertical.command_id,
            Some(CommandId::new(builtin_commands::TAB_TOGGLE_VERTICAL))
        );

        assert!(items.iter().any(|i| {
            i.id.as_ref()
                .is_some_and(|id| id.as_str() == ID_PIN_VERTICAL_TABS)
                && i.checked == Some(true)
        }));

        // 验证 Add to group 动态子菜单项编码
        let add_group = items
            .iter()
            .find(|i| {
                i.id.as_ref()
                    .is_some_and(|id| id.as_str() == ID_TAB_COLOR_GROUP)
            })
            .expect("add to group");
        let group_sub = add_group.submenu.as_deref().expect("group submenu");
        let expected_cg_id = format!("{PREFIX_TAB_COLOR_GROUP_ADD}{}", cg_id.raw());
        assert!(group_sub.iter().any(|i| {
            i.label == "Docs"
                && i.checked == Some(true)
                && i.id
                    .as_ref()
                    .is_some_and(|id| id.as_str() == expected_cg_id)
        }));
        assert!(group_sub.iter().any(|i| {
            i.id.as_ref()
                .is_some_and(|id| id.as_str() == ID_TAB_COLOR_GROUP_NEW)
        }));
        assert!(group_sub.iter().any(|i| {
            i.id.as_ref()
                .is_some_and(|id| id.as_str() == ID_TAB_COLOR_GROUP_REMOVE)
        }));

        // 验证 Move tab to 动态目标组编码
        let move_item = items
            .iter()
            .find(|i| i.id.as_ref().is_some_and(|id| id.as_str() == ID_TAB_MOVE))
            .expect("move tab to");
        let move_sub = move_item.submenu.as_deref().expect("move submenu");
        let expected_move_id = format!("{PREFIX_TAB_MOVE_GROUP}{}", second_gid.raw());
        assert!(move_sub.iter().any(|i| {
            i.label == "Pane 1"
                && i.id
                    .as_ref()
                    .is_some_and(|id| id.as_str() == expected_move_id)
        }));
    }

    #[test]
    fn color_group_header_and_tab_strip_targets_bind_ids_danger_and_commands() {
        let _locale_guard =
            crate::i18n::test_support::GlobalLocaleGuard::with_locale(crate::i18n::Locale::EnUs);
        let (mut ws, gid, slots) = make_workspace_with_tabs(2);
        let cg_id = ws
            .create_color_group(gid, &[slots[0]], "Work", TabGroupColor::Blue)
            .expect("create color group");
        let _ = ws.toggle_color_group_collapsed(gid, cg_id);

        let cg_ctx = ShellMenuContext {
            workspace: &ws,
            target: ShellContextMenuTarget::ColorGroupHeader {
                group_id: gid,
                color_group_id: cg_id,
            },
            has_closed_history: false,
            is_vertical_tabs: false,
            can_clone: false,
            closable: true,
            host_actions: &[],
        };
        let cg_items = compose_shell_context_menu(&cg_ctx);
        assert_separator_invariants(&cg_items);
        assert!(cg_items.iter().any(|i| {
            i.label == "Expand"
                && i.id
                    .as_ref()
                    .is_some_and(|id| id.as_str() == ID_CG_TOGGLE_COLLAPSED)
        }));
        let close_all = cg_items
            .iter()
            .find(|i| {
                i.id.as_ref()
                    .is_some_and(|id| id.as_str() == ID_CG_CLOSE_ALL)
            })
            .expect("close all");
        assert!(close_all.danger);
        assert_eq!(close_all.label, "Close all tabs in group");

        let strip_ctx = ShellMenuContext {
            workspace: &ws,
            target: ShellContextMenuTarget::TabStrip { group_id: gid },
            has_closed_history: false,
            is_vertical_tabs: false,
            can_clone: false,
            closable: true,
            host_actions: &[],
        };
        let strip_items = compose_shell_context_menu(&strip_ctx);
        assert_separator_invariants(&strip_items);
        assert!(strip_items.iter().any(|i| {
            i.label == "New tab"
                && i.id
                    .as_ref()
                    .is_some_and(|id| id.as_str() == ID_STRIP_NEW_TAB)
        }));
        let reopen = strip_items
            .iter()
            .find(|i| {
                i.id.as_ref()
                    .is_some_and(|id| id.as_str() == ID_REOPEN_CLOSED)
            })
            .expect("reopen");
        assert!(reopen.disabled);
        assert_eq!(
            reopen.command_id,
            Some(CommandId::new(builtin_commands::TAB_REOPEN_CLOSED))
        );
        assert!(strip_items.iter().all(|i| {
            !i.id
                .as_ref()
                .is_some_and(|id| id.as_str() == ID_PIN_VERTICAL_TABS)
        }));
    }

    #[test]
    fn disabled_state_matrix_covers_clone_closable_pinned_single_tab_and_history() {
        let _locale_guard =
            crate::i18n::test_support::GlobalLocaleGuard::with_locale(crate::i18n::Locale::EnUs);
        let (mut ws, gid, slots) = make_workspace_with_tabs(1);
        ws.policy_mut().allow_nested_workbench = false;
        let _ = ws.set_tab_pinned(gid, slots[0], true);

        let ctx = ShellMenuContext {
            workspace: &ws,
            target: ShellContextMenuTarget::Tab {
                group_id: gid,
                slot_id: slots[0],
            },
            has_closed_history: false,
            is_vertical_tabs: false,
            can_clone: false,
            closable: false,
            host_actions: &[],
        };
        let items = compose_shell_context_menu(&ctx);
        assert_separator_invariants(&items);

        let by_id = |id: &str| {
            items
                .iter()
                .find(|i| i.id.as_ref().is_some_and(|mid| mid.as_str() == id))
                .expect("menu item")
        };

        assert!(by_id(ID_TAB_COLOR_GROUP).disabled);
        assert!(by_id(ID_TAB_DUPLICATE).disabled);
        assert_eq!(by_id(ID_TAB_TOGGLE_PIN).label, "Unpin tab");
        assert!(by_id(ID_TAB_SPLIT_RIGHT).disabled);
        assert!(by_id(ID_TAB_SPLIT_DOWN).disabled);
        assert!(by_id(ID_TAB_MOVE_NESTED).disabled);
        assert!(by_id(ID_TAB_CLOSE).disabled);
        assert!(by_id(ID_TAB_CLOSE_OTHERS).disabled);
        assert!(by_id(ID_TAB_CLOSE_RIGHT).disabled);
        assert!(by_id(ID_REOPEN_CLOSED).disabled);
    }

    #[test]
    fn host_extension_separator_before_and_nested_submenus_sanitize_cleanly() {
        let (ws, gid, slots) = make_workspace_with_tabs(2);
        let host_actions = vec![
            WorkspaceMenuAction::new("ext.first", "First Host Action")
                .with_separator_before(true)
                .with_shortcut("Ctrl+Alt+F")
                .with_icon(unbound_icons::FluentIcon::Settings),
            WorkspaceMenuAction::new("ext.group", "Host Group")
                .with_separator_before(true)
                .with_icon(unbound_icons::FluentIcon::Layers)
                .with_children(vec![
                    WorkspaceMenuAction::new("ext.sub.a", "Sub A")
                        .with_separator_before(true)
                        .with_icon(unbound_icons::FluentIcon::Duplicate),
                    WorkspaceMenuAction::new("ext.sub.b", "Sub B")
                        .with_separator_before(true)
                        .with_enabled(false),
                ]),
        ];
        let ctx = ShellMenuContext {
            workspace: &ws,
            target: ShellContextMenuTarget::Tab {
                group_id: gid,
                slot_id: slots[0],
            },
            has_closed_history: false,
            is_vertical_tabs: false,
            can_clone: true,
            closable: true,
            host_actions: &host_actions,
        };
        let items = compose_shell_context_menu(&ctx);
        assert_separator_invariants(&items);

        let sub_a_path =
            find_menu_item_path_by_id(&items, "host:ext.sub.a").expect("host submenu child a");
        assert_eq!(sub_a_path.len(), 2);
        let sub_b_path =
            find_menu_item_path_by_id(&items, "host:ext.sub.b").expect("host submenu child b");
        assert_eq!(sub_b_path.len(), 2);

        let first_path =
            find_menu_item_path_by_id(&items, "host:ext.first").expect("host first action");
        assert_eq!(
            items[first_path[0]].widget_icon,
            unbound_widgets::WidgetIcon::fluent(unbound_icons::FluentIcon::Settings)
        );
        assert_eq!(
            items[sub_a_path[0]].widget_icon,
            unbound_widgets::WidgetIcon::fluent(unbound_icons::FluentIcon::Layers)
        );
        let sub_a = &items[sub_a_path[0]]
            .submenu
            .as_deref()
            .expect("host submenu")[sub_a_path[1]];
        assert_eq!(
            sub_a.widget_icon,
            unbound_widgets::WidgetIcon::fluent(unbound_icons::FluentIcon::Duplicate)
        );
    }

    #[test]
    fn session_roundtrip_dynamic_ids_disabled_guard_and_token_replacement() {
        let (mut ws, gid, slots) = make_workspace_with_tabs(3);
        let cg_id = ws
            .create_color_group(gid, &[slots[0]], "Core", TabGroupColor::Purple)
            .expect("create color group");
        let (other_gid, _) = ws
            .dock_tab_as_split(slots[2], gid, SplitDirection::Right)
            .expect("split right");

        let host_actions = vec![
            WorkspaceMenuAction::new("ext.tools", "Tools").with_children(vec![
                WorkspaceMenuAction::new("ext.tools.run", "Run Tool"),
                WorkspaceMenuAction::new("ext.tools.disabled", "Disabled Tool").with_enabled(false),
            ]),
        ];
        let target = ShellContextMenuTarget::Tab {
            group_id: gid,
            slot_id: slots[1],
        };
        let tab_menu_ctx = build_tab_menu_context(&ws, gid, slots[1]).expect("tab menu ctx");
        let ctx = ShellMenuContext {
            workspace: &ws,
            target,
            has_closed_history: false,
            is_vertical_tabs: false,
            can_clone: false,
            closable: true,
            host_actions: &host_actions,
        };
        let items = compose_shell_context_menu(&ctx);

        let mut session = ShellContextMenuSession::new();
        let t1 = session
            .open(
                Vec2::new(40.0, 24.0),
                100,
                target,
                Some(tab_menu_ctx),
                items.clone(),
            )
            .expect("first open");
        assert_eq!(t1, SessionToken(1));
        assert!(session.is_open());

        // 禁用项与父级子菜单项拦截（不解散会话）
        let dup_path = find_menu_item_path_by_id(session.items(), ID_TAB_DUPLICATE).expect("dup");
        assert_eq!(session.activate_path(&dup_path), None);
        assert!(session.is_open());

        let parent_path =
            find_menu_item_path_by_id(session.items(), ID_TAB_COLOR_GROUP).expect("parent");
        assert_eq!(session.activate_path(&parent_path), None);
        assert!(session.is_open());

        // 重复打开原子替换并递增 SessionToken
        let t2 = session
            .open(
                Vec2::new(80.0, 32.0),
                200,
                target,
                Some(tab_menu_ctx),
                items.clone(),
            )
            .expect("replace open");
        assert_eq!(t2, SessionToken(2));
        assert_eq!(
            session.last_dismiss_reason(),
            Some(ContextMenuDismissReason::Replaced)
        );

        // 动态颜色组 ID 激活往返
        let cg_item_id = format!("{PREFIX_TAB_COLOR_GROUP_ADD}{}", cg_id.raw());
        let cg_path = find_menu_item_path_by_id(session.items(), &cg_item_id).expect("cg item");
        assert_eq!(
            session.activate_path(&cg_path),
            Some(ShellContextAction::AddToExistingColorGroup {
                group_id: gid,
                slot_id: slots[1],
                color_group_id: cg_id,
            })
        );
        assert!(!session.is_open());
        assert_eq!(
            session.last_dismiss_reason(),
            Some(ContextMenuDismissReason::Activated)
        );

        // 动态目标组 ID 激活往返
        let t3 = session
            .open(
                Vec2::new(80.0, 32.0),
                200,
                target,
                Some(tab_menu_ctx),
                items.clone(),
            )
            .expect("reopen");
        assert_eq!(t3, SessionToken(3));
        let move_item_id = format!("{PREFIX_TAB_MOVE_GROUP}{}", other_gid.raw());
        let move_path =
            find_menu_item_path_by_id(session.items(), &move_item_id).expect("move item");
        assert_eq!(
            session.activate_path(&move_path),
            Some(ShellContextAction::MoveTabToGroup {
                slot_id: slots[1],
                target_group_id: other_gid,
            })
        );
        assert!(!session.is_open());

        // 嵌套宿主扩展项激活往返
        let _ = session
            .open(
                Vec2::new(80.0, 32.0),
                200,
                target,
                Some(tab_menu_ctx),
                items,
            )
            .expect("reopen for host");
        let disabled_host_path =
            find_menu_item_path_by_id(session.items(), "host:ext.tools.disabled")
                .expect("disabled host item");
        assert_eq!(session.activate_path(&disabled_host_path), None);
        assert!(session.is_open());

        let host_path =
            find_menu_item_path_by_id(session.items(), "host:ext.tools.run").expect("host run");
        assert_eq!(
            session.activate_path(&host_path),
            Some(ShellContextAction::HostExtension {
                action_id: "ext.tools.run".to_owned(),
                ctx: tab_menu_ctx,
            })
        );
        assert!(!session.is_open());

        // ColorGroupHeader 激活携带 anchor_key 与 anchor_pos
        let cg_target = ShellContextMenuTarget::ColorGroupHeader {
            group_id: gid,
            color_group_id: cg_id,
        };
        let cg_items = compose_shell_context_menu(&ShellMenuContext {
            workspace: &ws,
            target: cg_target,
            has_closed_history: false,
            is_vertical_tabs: false,
            can_clone: false,
            closable: true,
            host_actions: &[],
        });
        let anchor_pos = Vec2::new(12.0, 18.0);
        let _ = session
            .open(anchor_pos, 777, cg_target, None, cg_items)
            .expect("open cg menu");
        let rename_path =
            find_menu_item_path_by_id(session.items(), ID_CG_RENAME_RECOLOR).expect("rename");
        assert_eq!(
            session.activate_path(&rename_path),
            Some(ShellContextAction::OpenColorGroupEditor {
                group_id: gid,
                color_group_id: cg_id,
                anchor_key: 777,
                anchor_pos,
            })
        );
    }

    #[test]
    fn context_menu_strings_cover_all_seven_locales_without_flattening_zh_tw() {
        for locale in unbound_i18n::Locale::ALL {
            let copy = app_strings::AppDialogStrings::for_locale(locale);
            for label in [
                copy.shell_menu_new_tab,
                copy.shell_menu_new_group,
                copy.shell_menu_remove_from_group,
                copy.shell_menu_add_to_group,
                copy.shell_menu_duplicate_tab,
                copy.shell_menu_new_window,
                copy.shell_menu_move_tab_to,
                copy.shell_menu_pin_tab,
                copy.shell_menu_unpin_tab,
                copy.shell_menu_split_right,
                copy.shell_menu_split_down,
                copy.shell_menu_move_nested,
                copy.shell_menu_close_tab,
                copy.shell_menu_close_others,
                copy.shell_menu_close_right,
                copy.shell_menu_cg_rename_recolor,
                copy.shell_menu_cg_new_tab,
                copy.shell_menu_cg_expand,
                copy.shell_menu_cg_collapse,
                copy.shell_menu_cg_ungroup,
                copy.shell_menu_cg_move_new_window,
                copy.shell_menu_cg_close_all,
                copy.shell_menu_reopen_closed,
                copy.shell_menu_toggle_vertical_tabs,
                copy.shell_menu_pin_vertical_tabs,
            ] {
                assert!(!label.trim().is_empty());
            }
            let group_label = copy.fmt_shell_menu_group_numbered(7);
            let pane_label = copy.fmt_shell_menu_pane_numbered(2);
            assert!(!group_label.trim().is_empty());
            assert!(!pane_label.trim().is_empty());
            assert!(group_label.contains('7'));
            assert!(pane_label.contains('2'));
        }
        let zh_cn = app_strings::AppDialogStrings::for_locale(unbound_i18n::Locale::ZhCn);
        let zh_tw = app_strings::AppDialogStrings::for_locale(unbound_i18n::Locale::ZhTw);
        assert_ne!(zh_cn.shell_menu_new_tab, zh_tw.shell_menu_new_tab);
        assert_ne!(zh_cn.shell_menu_close_tab, zh_tw.shell_menu_close_tab);
    }
}
