//! Step 3.5 `KeyCapturePolicy` 作用域按键让渡契约（ADR-0108）。
//!
//! 在 Step 3（聚焦控件消费与冒泡）未消费之后、Step 4（框架导航与激活）及
//! Step 5（作用域/全局快捷键）之前，沿当前焦点所属的祖先 `FocusScope` 链由内向外
//! 检查 `key_capture: KeyCapturePolicy`：
//! - `CAPTURE_TAB`：`Tab` / `Shift+Tab`（不含 `Ctrl`/`Alt`/`Meta`）；
//! - `CAPTURE_ARROWS`：方向键（不含 `Ctrl`/`Alt`/`Meta`）；
//! - `CAPTURE_SPACE`：裸 `Space`；
//! - `TYPE_TO_FILTER`：严格门控于 `TextInputMode::None`、`!ime_preedit_active`
//!   且无 `Ctrl`/`Alt`/`Meta` 的可打印字符；
//! - `CAPTURE_PAGE_KEYS`：`Home` / `End` / `PageUp` / `PageDown`（受非文本输入与非 IME 门控）。

use unbound_input::{FocusId, FocusTree, KeyCapturePolicy, ScopeId};

use crate::input_arbiter::InputArbiter;
use crate::{AppKey, Modifiers};

/// Step 3.5 命中的按键捕获类别。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyCaptureMatch {
    /// 命中 `KeyCapturePolicy::CAPTURE_TAB`。
    Tab,
    /// 命中 `KeyCapturePolicy::CAPTURE_ARROWS`。
    Arrows,
    /// 命中 `KeyCapturePolicy::CAPTURE_SPACE`。
    Space,
    /// 命中 `KeyCapturePolicy::TYPE_TO_FILTER`。
    TypeToFilter,
    /// 命中 `KeyCapturePolicy::CAPTURE_PAGE_KEYS`。
    PageKeys,
}

/// Step 3.5 作用域按键让渡命中目标。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyCaptureTarget {
    /// 声明该捕获策略的最近祖先 `FocusScope` 标识。
    pub scope_id: ScopeId,
    /// 命中的捕获策略类别。
    pub matched: KeyCaptureMatch,
}

/// 纯函数：判断给定 `KeyCapturePolicy` 在当前输入态下是否匹配本次按键。
#[must_use]
pub const fn matches_key_capture_policy(
    policy: KeyCapturePolicy,
    key: AppKey,
    modifiers: Modifiers,
    text_input_active: bool,
    ime_preedit_active: bool,
) -> Option<KeyCaptureMatch> {
    if policy.is_empty() {
        return None;
    }

    if policy.contains(KeyCapturePolicy::CAPTURE_TAB)
        && InputArbiter::framework_tab_key(key, modifiers).is_some()
    {
        return Some(KeyCaptureMatch::Tab);
    }

    if policy.contains(KeyCapturePolicy::CAPTURE_ARROWS)
        && !text_input_active
        && !ime_preedit_active
        && InputArbiter::is_arrow_capture_key(key, modifiers)
    {
        return Some(KeyCaptureMatch::Arrows);
    }

    if policy.contains(KeyCapturePolicy::CAPTURE_SPACE)
        && !text_input_active
        && !ime_preedit_active
        && !modifiers.ctrl
        && !modifiers.alt
        && !modifiers.meta
        && !modifiers.shift
        && matches!(key, AppKey::Space)
    {
        return Some(KeyCaptureMatch::Space);
    }

    if policy.contains(KeyCapturePolicy::TYPE_TO_FILTER)
        && InputArbiter::is_type_to_filter_key(
            key,
            modifiers,
            text_input_active,
            ime_preedit_active,
        )
    {
        return Some(KeyCaptureMatch::TypeToFilter);
    }

    if policy.contains(KeyCapturePolicy::CAPTURE_PAGE_KEYS)
        && !text_input_active
        && !ime_preedit_active
        && InputArbiter::is_page_capture_key(key, modifiers)
    {
        return Some(KeyCaptureMatch::PageKeys);
    }

    None
}

/// 纯函数：沿当前焦点（或活跃模态/根作用域）的祖先 `FocusScope` 链由内向外解析 Step 3.5 让渡目标。
///
/// 若存在活跃模态陷阱 `modal_scope`，遍历在检查完 `modal_scope` 自身后立即止步，
/// 严禁模态背后的外层作用域截获按键。
#[must_use]
pub fn resolve_step35_key_capture(
    tree: &FocusTree,
    focused_id: Option<FocusId>,
    modal_scope: Option<ScopeId>,
    key: AppKey,
    modifiers: Modifiers,
    text_input_active: bool,
    ime_preedit_active: bool,
) -> Option<KeyCaptureTarget> {
    if let Some(fid) = focused_id {
        for scope_id in tree.ancestors(fid) {
            if let Some(scope) = tree.scope(scope_id) {
                if scope.enabled
                    && let Some(matched) = matches_key_capture_policy(
                        scope.key_capture,
                        key,
                        modifiers,
                        text_input_active,
                        ime_preedit_active,
                    )
                {
                    return Some(KeyCaptureTarget { scope_id, matched });
                }
            }
            if modal_scope == Some(scope_id) {
                break;
            }
        }
        return None;
    }

    // 无逻辑焦点时，按模态边界检查顶层模态作用域或窗口根作用域。
    let fallback_scope = modal_scope.unwrap_or(ScopeId::ROOT);
    let scope = tree.scope(fallback_scope)?;
    if !scope.enabled {
        return None;
    }
    let matched = matches_key_capture_policy(
        scope.key_capture,
        key,
        modifiers,
        text_input_active,
        ime_preedit_active,
    )?;
    Some(KeyCaptureTarget {
        scope_id: fallback_scope,
        matched,
    })
}

#[cfg(test)]
mod tests {
    use unbound_input::{FocusId, FocusNode, FocusScope, FocusTree, KeyCapturePolicy, ScopeId};

    use crate::keyboard_dispatch::key_capture::{
        KeyCaptureMatch, KeyCaptureTarget, matches_key_capture_policy, resolve_step35_key_capture,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn matches_tab_arrows_space_and_respects_modifiers() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };

        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_TAB,
                AppKey::Tab,
                bare,
                true,
                false,
            ),
            Some(KeyCaptureMatch::Tab)
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_TAB,
                AppKey::Tab,
                shift,
                true,
                false,
            ),
            Some(KeyCaptureMatch::Tab)
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_TAB,
                AppKey::Tab,
                ctrl,
                false,
                false,
            ),
            None
        );

        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_ARROWS,
                AppKey::Down,
                bare,
                false,
                false,
            ),
            Some(KeyCaptureMatch::Arrows)
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_ARROWS,
                AppKey::Right,
                shift,
                false,
                false,
            ),
            Some(KeyCaptureMatch::Arrows)
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_ARROWS,
                AppKey::Down,
                ctrl,
                false,
                false,
            ),
            None
        );

        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_SPACE,
                AppKey::Space,
                bare,
                false,
                false,
            ),
            Some(KeyCaptureMatch::Space)
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_SPACE,
                AppKey::Space,
                shift,
                false,
                false,
            ),
            None
        );
    }

    #[test]
    fn type_to_filter_strictly_gated_on_non_text_non_ime_and_no_ctrl_alt_meta() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let meta = Modifiers {
            meta: true,
            ..Modifiers::default()
        };

        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::TYPE_TO_FILTER,
                AppKey::Character('f'),
                bare,
                false,
                false,
            ),
            Some(KeyCaptureMatch::TypeToFilter)
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::TYPE_TO_FILTER,
                AppKey::Character('F'),
                shift,
                false,
                false,
            ),
            Some(KeyCaptureMatch::TypeToFilter)
        );

        // TextInputMode::Active 严禁触发 TYPE_TO_FILTER。
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::TYPE_TO_FILTER,
                AppKey::Character('f'),
                bare,
                true,
                false,
            ),
            None
        );
        // IME 组合预编辑态严禁触发 TYPE_TO_FILTER。
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::TYPE_TO_FILTER,
                AppKey::Character('f'),
                bare,
                false,
                true,
            ),
            None
        );
        // Ctrl/Alt/Meta 组合快捷键严禁触发 TYPE_TO_FILTER。
        for mods in [ctrl, alt, meta] {
            assert_eq!(
                matches_key_capture_policy(
                    KeyCapturePolicy::TYPE_TO_FILTER,
                    AppKey::Character('f'),
                    mods,
                    false,
                    false,
                ),
                None
            );
        }
        // Space / 控制字符不触发 TYPE_TO_FILTER。
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::TYPE_TO_FILTER,
                AppKey::Space,
                bare,
                false,
                false,
            ),
            None
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::TYPE_TO_FILTER,
                AppKey::Character('\n'),
                bare,
                false,
                false,
            ),
            None
        );
    }

    #[test]
    fn resolves_innermost_ancestor_first_and_stops_at_modal_boundary() {
        let mut tree = FocusTree::new();
        let outer = ScopeId::from_raw(100);
        let modal = ScopeId::from_raw(200);
        let inner = ScopeId::from_raw(300);
        let item = FocusId::new(301);

        tree.begin_scope(
            FocusScope::new(outer)
                .with_key_capture(KeyCapturePolicy::CAPTURE_SPACE | KeyCapturePolicy::CAPTURE_TAB),
        );
        tree.begin_scope(FocusScope::new(modal));
        tree.begin_scope(FocusScope::new(inner).with_key_capture(KeyCapturePolicy::CAPTURE_ARROWS));
        tree.push_node(FocusNode::new(item));
        tree.end_scope();
        tree.end_scope();
        tree.end_scope();

        let bare = Modifiers::default();

        // 内层作用域优先命中 CAPTURE_ARROWS。
        assert_eq!(
            resolve_step35_key_capture(&tree, Some(item), None, AppKey::Down, bare, false, false),
            Some(KeyCaptureTarget {
                scope_id: inner,
                matched: KeyCaptureMatch::Arrows,
            })
        );

        // 无模态陷阱时可向外穿透命中 outer 的 CAPTURE_SPACE。
        assert_eq!(
            resolve_step35_key_capture(&tree, Some(item), None, AppKey::Space, bare, false, false),
            Some(KeyCaptureTarget {
                scope_id: outer,
                matched: KeyCaptureMatch::Space,
            })
        );

        // 存在模态陷阱 `modal` 时严禁穿透至外层 `outer`。
        assert_eq!(
            resolve_step35_key_capture(
                &tree,
                Some(item),
                Some(modal),
                AppKey::Space,
                bare,
                false,
                false,
            ),
            None
        );
    }

    #[test]
    fn capture_space_and_arrows_yield_in_text_input_and_ime_while_tab_remains_active() {
        let bare = Modifiers::default();
        let all_capture = KeyCapturePolicy::CAPTURE_TAB
            | KeyCapturePolicy::CAPTURE_ARROWS
            | KeyCapturePolicy::CAPTURE_SPACE;

        // 文本输入激活态下，Space 与方向键必须放行，仅 Tab 保持捕获。
        assert_eq!(
            matches_key_capture_policy(all_capture, AppKey::Space, bare, true, false),
            None
        );
        assert_eq!(
            matches_key_capture_policy(all_capture, AppKey::Down, bare, true, false),
            None
        );
        assert_eq!(
            matches_key_capture_policy(all_capture, AppKey::Tab, bare, true, false),
            Some(KeyCaptureMatch::Tab)
        );

        // IME 预编辑态下，Space 与方向键同样必须放行。
        assert_eq!(
            matches_key_capture_policy(all_capture, AppKey::Space, bare, false, true),
            None
        );
        assert_eq!(
            matches_key_capture_policy(all_capture, AppKey::Left, bare, false, true),
            None
        );
    }

    #[test]
    fn capture_page_keys_respects_modifiers_and_text_input_gates() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let alt = Modifiers {
            alt: true,
            ..Default::default()
        };

        for key in [AppKey::Home, AppKey::End, AppKey::PageUp, AppKey::PageDown] {
            assert_eq!(
                matches_key_capture_policy(
                    KeyCapturePolicy::CAPTURE_PAGE_KEYS,
                    key,
                    bare,
                    false,
                    false
                ),
                Some(KeyCaptureMatch::PageKeys)
            );
            assert_eq!(
                matches_key_capture_policy(
                    KeyCapturePolicy::CAPTURE_PAGE_KEYS,
                    key,
                    shift,
                    false,
                    false
                ),
                Some(KeyCaptureMatch::PageKeys)
            );
            assert_eq!(
                matches_key_capture_policy(
                    KeyCapturePolicy::CAPTURE_PAGE_KEYS,
                    key,
                    bare,
                    true,
                    false
                ),
                None
            );
            assert_eq!(
                matches_key_capture_policy(
                    KeyCapturePolicy::CAPTURE_PAGE_KEYS,
                    key,
                    bare,
                    false,
                    true
                ),
                None
            );
            assert_eq!(
                matches_key_capture_policy(
                    KeyCapturePolicy::CAPTURE_PAGE_KEYS,
                    key,
                    alt,
                    false,
                    false
                ),
                None
            );
        }

        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_PAGE_KEYS,
                AppKey::End,
                ctrl,
                false,
                false
            ),
            Some(KeyCaptureMatch::PageKeys)
        );
        assert_eq!(
            matches_key_capture_policy(
                KeyCapturePolicy::CAPTURE_PAGE_KEYS,
                AppKey::PageDown,
                ctrl,
                false,
                false
            ),
            None
        );
    }

    #[test]
    fn resolve_step35_captures_page_keys_on_root_scope_without_logical_focus() {
        let mut tree = FocusTree::new();
        tree.begin_scope(
            FocusScope::new(ScopeId::ROOT).with_key_capture(KeyCapturePolicy::CAPTURE_PAGE_KEYS),
        );
        tree.end_scope();

        let bare = Modifiers::default();
        assert_eq!(
            resolve_step35_key_capture(&tree, None, None, AppKey::End, bare, false, false),
            Some(KeyCaptureTarget {
                scope_id: ScopeId::ROOT,
                matched: KeyCaptureMatch::PageKeys,
            })
        );
        assert_eq!(
            resolve_step35_key_capture(&tree, None, None, AppKey::PageDown, bare, false, false),
            Some(KeyCaptureTarget {
                scope_id: ScopeId::ROOT,
                matched: KeyCaptureMatch::PageKeys,
            })
        );
        assert_eq!(
            resolve_step35_key_capture(&tree, None, None, AppKey::End, bare, true, false),
            None
        );
    }
}
