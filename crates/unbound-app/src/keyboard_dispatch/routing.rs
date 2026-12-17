//! 复合子键透明路由、双模 `RovingActivation` 与 `WidgetIntent` 目标解析（ADR-0108）。
//!
//! 本模块封装无状态纯函数，便于直接单测验证：
//! - `resolve_mounted_widget_route`：将聚焦子键或子热区键透明映射至宿主 `mounted_widgets`
//!   并携带精确 `active_sub_key`；
//! - `evaluate_roving_follow_focus`：在 `RovingActivation::FollowFocus` 移焦后产出目标选中决策；
//! - `resolve_intent_click_target`：将 `WidgetIntent` 统一桥接至 `select_action` /
//!   `segmented_action` / `bind_action` / `Click` 目标键；
//! - `is_path_picker_browse_activation_key`：统一识别 `Enter` 与 `AppKey::Space`（修复空格匹配缺陷）。

use unbound_input::{FocusChanged, FocusTree, RovingActivation, ScopeId};
use unbound_widgets::{WidgetIntent, WidgetReduceCtx};

use crate::{AppKey, Modifiers};

/// 复合控件透明路由解析结果：宿主挂载键与可选子焦点/子热区键。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MountedWidgetRoute {
    /// 宿主在 `mounted_widgets` 中的主挂载键。
    pub host_key: u64,
    /// 若触发键为宿主内部子焦点或子热区键，则携带该真实子键；否则为 `None`。
    pub active_sub_key: Option<u64>,
}

impl MountedWidgetRoute {
    /// 构造传递给 [`unbound_widgets::UiWidget::reduce`] 的只读路由上下文。
    #[must_use]
    pub const fn to_reduce_ctx(self, is_key_repeat: bool) -> WidgetReduceCtx {
        self.to_reduce_ctx_with_modifiers(is_key_repeat, unbound_widgets::PointerModifiers::NONE)
    }

    /// 构造携带当前键盘/指针修饰键快照的 [`WidgetReduceCtx`]。
    #[must_use]
    pub const fn to_reduce_ctx_with_modifiers(
        self,
        is_key_repeat: bool,
        modifiers: unbound_widgets::PointerModifiers,
    ) -> WidgetReduceCtx {
        WidgetReduceCtx {
            host_key: self.host_key,
            active_sub_key: self.active_sub_key,
            is_key_repeat,
            now_ms: 0,
            modifiers,
        }
    }
}

/// 纯函数：将原始触发键解析为已挂载宿主控件路由 `(host_key, active_sub_key)`。
#[must_use]
pub fn resolve_mounted_widget_route(
    raw_key: u64,
    is_mounted: impl Fn(u64) -> bool,
    hit_owner_of: impl Fn(u64) -> Option<u64>,
) -> Option<MountedWidgetRoute> {
    if is_mounted(raw_key) {
        Some(MountedWidgetRoute {
            host_key: raw_key,
            active_sub_key: None,
        })
    } else {
        hit_owner_of(raw_key)
            .filter(|&owner| is_mounted(owner))
            .map(|host_key| MountedWidgetRoute {
                host_key,
                active_sub_key: (raw_key != host_key).then_some(raw_key),
            })
    }
}

/// 双模 `RovingActivation::FollowFocus` 移焦后的同帧选中决策。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RovingFollowDecision {
    /// 移焦后的目标节点键。
    pub target_key: u64,
    /// 目标节点在所属漫游作用域有序条目列表中的索引（用于 `WidgetIntent::SelectIndex`）。
    pub item_index: Option<usize>,
}

/// 纯函数：判断一次漫游移焦是否属于 `RovingActivation::FollowFocus` 并解析目标索引。
///
/// `RovingActivation::ManualActivate` 仅移焦等待显式 `Enter`/`Space`，本函数返回 `None`。
#[must_use]
pub fn evaluate_roving_follow_focus(
    tree: &FocusTree,
    modal_scope: Option<ScopeId>,
    changed: &FocusChanged,
) -> Option<RovingFollowDecision> {
    let target_fid = changed.to?;
    let (roving_scope, policy) = tree.nearest_roving_scope(target_fid, modal_scope)?;
    if policy.activation() != RovingActivation::FollowFocus {
        return None;
    }
    let items = tree.roving_items(roving_scope);
    let item_index = items.iter().position(|&id| id == target_fid);
    Some(RovingFollowDecision {
        target_key: target_fid.raw(),
        item_index,
    })
}

/// `WidgetIntent` 桥接目标键解析时的宿主控件类型提示。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IntentHostKind {
    /// 通用或自定义控件。
    Generic,
    /// `SelectDesc` 下拉选择框（`SelectIndex(idx)` 映射到 `select_option_key(host, idx)`）。
    Select,
    /// `SegmentedDesc` 分段选择控件（`SelectIndex(idx)` 映射到 `segmented_slot_node(host, idx)`）。
    Segmented,
    /// `TabsDesc` 标签栏控件（`SelectIndex(idx)` 映射到 `tab_item_node(host, idx)`）。
    Tabs,
}

/// 纯函数：根据宿主类型与语义意图解析应派发 `AppEvent::Click`（及 `bind_action` 提取）的目标节点键。
#[must_use]
pub fn resolve_intent_click_target(
    host_key: u64,
    active_sub_key: Option<u64>,
    host_kind: IntentHostKind,
    intent: &WidgetIntent,
) -> u64 {
    match intent {
        WidgetIntent::Activate { sub_key } => sub_key.or(active_sub_key).unwrap_or(host_key),
        WidgetIntent::SelectIndex(idx) => match host_kind {
            IntentHostKind::Select => crate::select_option_key(host_key, *idx),
            IntentHostKind::Segmented => unbound_widgets::segmented_slot_node(host_key, *idx),
            IntentHostKind::Tabs => unbound_widgets::tab_item_node(host_key, *idx),
            IntentHostKind::Generic => active_sub_key.unwrap_or(host_key),
        },
        WidgetIntent::Toggle(_)
        | WidgetIntent::ValueChanged(_)
        | WidgetIntent::Expanded(_)
        | WidgetIntent::ClipboardCopy(_) => active_sub_key.unwrap_or(host_key),
    }
}

/// 纯函数：判断按键是否为托管 `PathPicker` 浏览按钮的激活键（修复 `AppKey::Character(' ')` 误判为 `AppKey::Space`）。
#[must_use]
pub const fn is_path_picker_browse_activation_key(key: AppKey, modifiers: Modifiers) -> bool {
    !modifiers.ctrl
        && !modifiers.alt
        && !modifiers.meta
        && matches!(key, AppKey::Enter | AppKey::Space)
}

#[cfg(test)]
mod tests {
    use unbound_input::{
        FocusCause, FocusChanged, FocusId, FocusNode, FocusScope, FocusTree, RovingActivation,
        RovingOrientation, RovingPolicy, ScopeId,
    };
    use unbound_widgets::{WidgetIntent, WidgetReduceCtx};

    use crate::keyboard_dispatch::routing::{
        IntentHostKind, MountedWidgetRoute, RovingFollowDecision, evaluate_roving_follow_focus,
        is_path_picker_browse_activation_key, resolve_intent_click_target,
        resolve_mounted_widget_route,
    };
    use crate::{AppKey, Modifiers, select_option_key};

    #[test]
    fn resolves_direct_host_and_composite_sub_key_routes() {
        let host = 500_u64;
        let sub = 501_u64;
        let unknown = 999_u64;

        let is_mounted = |k: u64| k == host;
        let hit_owner = |k: u64| (k == sub).then_some(host);

        let direct = resolve_mounted_widget_route(host, is_mounted, hit_owner);
        assert_eq!(
            direct,
            Some(MountedWidgetRoute {
                host_key: host,
                active_sub_key: None,
            })
        );
        if let Some(route) = direct {
            assert_eq!(
                route.to_reduce_ctx(true),
                WidgetReduceCtx {
                    host_key: host,
                    active_sub_key: None,
                    is_key_repeat: true,
                    now_ms: 0,
                    modifiers: unbound_widgets::PointerModifiers::NONE,
                }
            );
        }

        let child = resolve_mounted_widget_route(sub, is_mounted, hit_owner);
        assert_eq!(
            child,
            Some(MountedWidgetRoute {
                host_key: host,
                active_sub_key: Some(sub),
            })
        );
        if let Some(route) = child {
            assert_eq!(
                route.to_reduce_ctx(false),
                WidgetReduceCtx {
                    host_key: host,
                    active_sub_key: Some(sub),
                    is_key_repeat: false,
                    now_ms: 0,
                    modifiers: unbound_widgets::PointerModifiers::NONE,
                }
            );
        }

        assert_eq!(
            resolve_mounted_widget_route(unknown, is_mounted, hit_owner),
            None
        );
    }

    #[test]
    fn roving_activation_distinguishes_follow_focus_and_manual_activate() {
        let mut tree = FocusTree::new();
        let follow_scope = ScopeId::from_raw(10);
        let manual_scope = ScopeId::from_raw(20);

        tree.begin_scope(
            FocusScope::new(follow_scope).with_roving(
                RovingPolicy::linear(RovingOrientation::Horizontal, true)
                    .with_activation(RovingActivation::FollowFocus),
            ),
        );
        tree.push_node(FocusNode::new(FocusId::new(11)));
        tree.push_node(FocusNode::new(FocusId::new(12)));
        tree.end_scope();

        tree.begin_scope(
            FocusScope::new(manual_scope).with_roving(
                RovingPolicy::linear(RovingOrientation::Horizontal, true)
                    .with_activation(RovingActivation::ManualActivate),
            ),
        );
        tree.push_node(FocusNode::new(FocusId::new(21)));
        tree.push_node(FocusNode::new(FocusId::new(22)));
        tree.end_scope();

        let follow_changed = FocusChanged {
            from: Some(FocusId::new(11)),
            to: Some(FocusId::new(12)),
            cause: FocusCause::Keyboard,
            left_scopes: Default::default(),
            entered_scopes: Default::default(),
        };
        assert_eq!(
            evaluate_roving_follow_focus(&tree, None, &follow_changed),
            Some(RovingFollowDecision {
                target_key: 12,
                item_index: Some(1),
            })
        );

        let manual_changed = FocusChanged {
            from: Some(FocusId::new(21)),
            to: Some(FocusId::new(22)),
            cause: FocusCause::Keyboard,
            left_scopes: Default::default(),
            entered_scopes: Default::default(),
        };
        assert_eq!(
            evaluate_roving_follow_focus(&tree, None, &manual_changed),
            None
        );
    }

    #[test]
    fn intent_click_target_bridges_select_segmented_tabs_and_activate() {
        let host = 777_u64;
        assert_eq!(
            resolve_intent_click_target(
                host,
                None,
                IntentHostKind::Select,
                &WidgetIntent::SelectIndex(2),
            ),
            select_option_key(host, 2)
        );
        assert_eq!(
            resolve_intent_click_target(
                host,
                None,
                IntentHostKind::Segmented,
                &WidgetIntent::SelectIndex(1),
            ),
            unbound_widgets::segmented_slot_node(host, 1)
        );
        assert_eq!(
            resolve_intent_click_target(
                host,
                None,
                IntentHostKind::Tabs,
                &WidgetIntent::SelectIndex(3),
            ),
            unbound_widgets::tab_item_node(host, 3)
        );
        assert_eq!(
            resolve_intent_click_target(
                host,
                Some(888),
                IntentHostKind::Generic,
                &WidgetIntent::Activate { sub_key: Some(999) },
            ),
            999
        );
        assert_eq!(
            resolve_intent_click_target(
                host,
                Some(888),
                IntentHostKind::Generic,
                &WidgetIntent::Activate { sub_key: None },
            ),
            888
        );
    }

    #[test]
    fn path_picker_activation_matches_space_key_not_character_space() {
        let bare = Modifiers::default();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert!(is_path_picker_browse_activation_key(AppKey::Enter, bare));
        assert!(is_path_picker_browse_activation_key(AppKey::Space, bare));
        assert!(!is_path_picker_browse_activation_key(
            AppKey::Character(' '),
            bare
        ));
        assert!(!is_path_picker_browse_activation_key(AppKey::Space, ctrl));
    }
}
