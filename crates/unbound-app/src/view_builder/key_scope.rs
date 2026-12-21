//! lang-allow: 中文注释与文档
//! `ViewBuilder` 栈式键作用域与浮层锚点 `MountedKey` 获取路径。
//!
//! 将作用域隔离与声明顺序子键不变量下沉到框架单点接缝，
//! 在保持既有 `mix_key` / `ui_key!` / `KeyScope` 兼容的同时，
//! 为声明式构树与浮层锚点消费者提供确定性、可嵌套、零污染的键派生原语。

use core::hash::{Hash, Hasher};

use unbound_widgets::overlay::MountedKey;

use crate::ViewBuilder;
use crate::key_scope::KeyScope;
use crate::mix_key;

/// 哈希结果为 0 时的非零回退常量（避免与根作用域或无键哨兵 0 混淆）。
const NON_ZERO_KEY_FALLBACK: u64 = 0x9E37_79B9_7F4A_7C15;

/// 顺序键（`next_key`）域分离标签，避免与显式 `child_key` 发生数值碰撞。
const SEQ_KEY_DOMAIN_TAG: u64 = 0x5345_515F_4B45_5931;

/// 显式局部子键（`child_key`）域分离标签，避免与顺序键发生数值碰撞。
const CHILD_KEY_DOMAIN_TAG: u64 = 0x4348_4C44_5F4B_4559;

/// 栈式键作用域帧：保存进入前的父 `KeyScope` 与当前作用域内顺序自增计数。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyScopeFrame {
    /// 进入本作用域之前的父级 `KeyScope`（退出时精确恢复，零污染）。
    prev_scope: KeyScope,
    /// 当前作用域的 64 位非零哈希。
    scope_hash: u64,
    /// 当前作用域内已分配的顺序子键计数（1-based 递增）。
    seq: u64,
}

impl KeyScopeFrame {
    /// 创建新的作用域帧（初始顺序计数为 0）。
    #[inline]
    pub(crate) const fn new(prev_scope: KeyScope, scope_hash: u64) -> Self {
        Self {
            prev_scope,
            scope_hash,
            seq: 0,
        }
    }

    /// 推进本帧顺序计数并返回确定性、非零、域分离的顺序子键。
    #[inline]
    pub(crate) fn next_key(&mut self) -> u64 {
        self.seq = self.seq.wrapping_add(1);
        derive_seq_key(self.scope_hash, self.seq)
    }

    /// 返回进入前保存的父作用域。
    #[inline]
    pub(crate) const fn prev_scope(self) -> KeyScope {
        self.prev_scope
    }
}

/// 确定性哈希任意 `Hash` 键组件（固定种子 `FxHasher`，保证非零）。
#[inline]
fn hash_key_component<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut hasher = rustc_hash::FxHasher::default();
    value.hash(&mut hasher);
    let hash = hasher.finish();
    if hash == 0 {
        NON_ZERO_KEY_FALLBACK
    } else {
        hash
    }
}

/// 将作用域哈希与顺序计数混合为非零顺序键（含域分离标签）。
#[inline]
const fn derive_seq_key(scope_hash: u64, seq: u64) -> u64 {
    let disc = mix_key(SEQ_KEY_DOMAIN_TAG, seq);
    let base = if scope_hash == 0 {
        NON_ZERO_KEY_FALLBACK
    } else {
        scope_hash
    };
    let raw = mix_key(base, disc);
    if raw == 0 {
        NON_ZERO_KEY_FALLBACK
    } else {
        raw
    }
}

/// 在给定 `KeyScope` 下将任意 `Hash` 局部 ID 派生为非零、域分离的子键。
#[inline]
fn derive_child_key<T: Hash + ?Sized>(scope: KeyScope, local_id: &T) -> u64 {
    let local_hash = hash_key_component(local_id);
    let disc = mix_key(CHILD_KEY_DOMAIN_TAG, local_hash);
    let raw = scope.key(disc);
    if raw == 0 {
        NON_ZERO_KEY_FALLBACK
    } else {
        raw
    }
}

/// 压入新作用域帧并同步返回新 `KeyScope`。
#[inline]
fn push_scope_frame(
    current_scope: &mut KeyScope,
    stack: &mut Vec<KeyScopeFrame>,
    scope_id: impl Hash,
) -> KeyScope {
    let prev_scope = *current_scope;
    let scope_hash = hash_key_component(&scope_id);
    let next_scope = prev_scope.scope(scope_hash);
    *current_scope = next_scope;
    stack.push(KeyScopeFrame::new(prev_scope, next_scope.raw()));
    next_scope
}

/// 弹出栈顶作用域帧并恢复进入前的父 `KeyScope`。
#[inline]
fn pop_scope_frame(
    current_scope: &mut KeyScope,
    stack: &mut Vec<KeyScopeFrame>,
    fallback_prev: KeyScope,
) {
    if let Some(frame) = stack.pop() {
        *current_scope = frame.prev_scope();
    } else {
        *current_scope = fallback_prev;
    }
}

/// 分配当前作用域（或根级）的下一个确定性顺序键。
#[inline]
fn alloc_next_key(stack: &mut [KeyScopeFrame], root_seq: &mut u64) -> u64 {
    if let Some(frame) = stack.last_mut() {
        frame.next_key()
    } else {
        *root_seq = root_seq.wrapping_add(1);
        derive_seq_key(0, *root_seq)
    }
}

impl<'a> ViewBuilder<'a> {
    /// 获取当前生效的作用域对象。
    #[must_use]
    pub fn key_scope(&self) -> KeyScope {
        self.key_scope
    }

    /// 返回当前栈式键作用域嵌套深度（根级为 `0`）。
    #[must_use]
    pub fn key_scope_depth(&self) -> usize {
        self.key_scope_stack.len()
    }

    /// 在嵌套的栈式键作用域内执行子视图构建，退出时自动出栈并恢复父作用域。
    ///
    /// 作用域哈希基于确定性固定种子计算；进入后同步更新 `self.key_scope`，
    /// 使既有 `scoped_key` 与控件构建原语同新增 `child_key` / `next_key` 共享同一隔离边界。
    pub fn with_key_scope<R>(
        &mut self,
        scope_id: impl Hash,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prev_scope = self.key_scope;
        let _next_scope = push_scope_frame(&mut self.key_scope, &mut self.key_scope_stack, scope_id);
        let result = f(self);
        pop_scope_frame(&mut self.key_scope, &mut self.key_scope_stack, prev_scope);
        result
    }

    /// 在当前作用域下将任意 `Hash` 局部 ID 派生为确定性、域分离的非零子键。
    #[must_use]
    pub fn child_key(&self, local_id: impl Hash) -> u64 {
        derive_child_key(self.key_scope, &local_id)
    }

    /// 基于当前作用域与声明顺序自增计数，分配确定性、无碰撞的非零子键。
    pub fn next_key(&mut self) -> u64 {
        alloc_next_key(&mut self.key_scope_stack, &mut self.root_key_seq)
    }

    /// 将原始节点键按当前作用域派生并包装为强类型 [`MountedKey`]（无 `seen_keys` 副作用）。
    ///
    /// 供浮层锚点消费者直接获取 `MountedKey`，无需手工复刻哈希派生逻辑。
    #[inline]
    #[must_use]
    pub fn track_mounted_key(&self, raw_key: u64) -> MountedKey {
        MountedKey::from_raw(self.scoped_key(raw_key))
    }

    /// 在当前作用域下将任意 `Hash` 局部 ID 派生为浮层锚点强类型 [`MountedKey`]。
    #[inline]
    #[must_use]
    pub fn mounted_child_key(&self, local_id: impl Hash) -> MountedKey {
        MountedKey::from_raw(self.child_key(local_id))
    }

    /// 按当前作用域声明顺序分配下一个浮层锚点强类型 [`MountedKey`]。
    #[inline]
    pub fn next_mounted_key(&mut self) -> MountedKey {
        MountedKey::from_raw(self.next_key())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        KeyScopeFrame, alloc_next_key, derive_child_key, pop_scope_frame, push_scope_frame,
    };
    use crate::key_scope::KeyScope;
    use unbound_widgets::overlay::{MountedKey, OverlayAnchor};

    #[test]
    fn nested_scopes_isolate_keys_and_restore_parent() {
        let mut current = KeyScope::root();
        let mut stack: Vec<KeyScopeFrame> = Vec::new();
        let mut root_seq = 0_u64;

        let root_k1 = alloc_next_key(&mut stack, &mut root_seq);
        let root_btn = derive_child_key(current, &"submit");

        let outer_a = push_scope_frame(&mut current, &mut stack, "panel_a");
        assert_eq!(stack.len(), 1);
        let a_btn = derive_child_key(current, &"submit");
        let a_seq1 = alloc_next_key(&mut stack, &mut root_seq);

        let inner_x = push_scope_frame(&mut current, &mut stack, 0_usize);
        assert_eq!(stack.len(), 2);
        let ax_btn = derive_child_key(current, &"submit");
        let ax_seq1 = alloc_next_key(&mut stack, &mut root_seq);
        assert_ne!(outer_a, inner_x);
        pop_scope_frame(&mut current, &mut stack, KeyScope::root());

        assert_eq!(current, outer_a);
        assert_eq!(stack.len(), 1);
        // 退出内层作用域后，外层顺序计数不受污染并继续递增。
        let a_seq2 = alloc_next_key(&mut stack, &mut root_seq);
        assert_ne!(a_seq1, a_seq2);
        pop_scope_frame(&mut current, &mut stack, KeyScope::root());

        let outer_b = push_scope_frame(&mut current, &mut stack, "panel_b");
        let b_btn = derive_child_key(current, &"submit");
        let b_seq1 = alloc_next_key(&mut stack, &mut root_seq);
        pop_scope_frame(&mut current, &mut stack, KeyScope::root());

        assert_eq!(current, KeyScope::root());
        assert!(stack.is_empty());
        assert_ne!(outer_a, outer_b);
        assert_ne!(root_btn, a_btn);
        assert_ne!(a_btn, b_btn);
        assert_ne!(a_btn, ax_btn);
        assert_ne!(a_seq1, b_seq1);
        assert_ne!(a_seq1, ax_seq1);
        assert_ne!(root_k1, a_seq1);
    }

    #[test]
    fn scope_order_matters_for_nested_hashes() {
        let mut s1 = KeyScope::root();
        let mut st1 = Vec::new();
        push_scope_frame(&mut s1, &mut st1, "alpha");
        push_scope_frame(&mut s1, &mut st1, "beta");

        let mut s2 = KeyScope::root();
        let mut st2 = Vec::new();
        push_scope_frame(&mut s2, &mut st2, "beta");
        push_scope_frame(&mut s2, &mut st2, "alpha");

        assert_ne!(s1, s2);
        assert_ne!(derive_child_key(s1, &"item"), derive_child_key(s2, &"item"));
    }

    #[test]
    fn sequential_keys_are_deterministic_and_distinct_from_child_keys() {
        let mut run = || {
            let mut scope = KeyScope::root();
            let mut stack = Vec::new();
            let mut root_seq = 0_u64;
            push_scope_frame(&mut scope, &mut stack, "list");
            let s1 = alloc_next_key(&mut stack, &mut root_seq);
            let s2 = alloc_next_key(&mut stack, &mut root_seq);
            let s3 = alloc_next_key(&mut stack, &mut root_seq);
            let c0 = derive_child_key(scope, &0_u64);
            let c1 = derive_child_key(scope, &1_u64);
            let c2 = derive_child_key(scope, &2_u64);
            (s1, s2, s3, c0, c1, c2)
        };

        let r1 = run();
        let r2 = run();
        assert_eq!(r1, r2);

        let all = [r1.0, r1.1, r1.2, r1.3, r1.4, r1.5];
        for (i, &ki) in all.iter().enumerate() {
            assert_ne!(ki, 0);
            for &kj in &all[i + 1..] {
                assert_ne!(ki, kj);
            }
        }
    }

    #[test]
    fn mounted_key_matches_scoped_anchor_contract() {
        let mut scope = KeyScope::root();
        let mut stack = Vec::new();
        let mut root_seq = 0_u64;

        push_scope_frame(&mut scope, &mut stack, "toolbar");
        let raw_anchor = derive_child_key(scope, &"menu_trigger");
        let mounted = MountedKey::from_raw(raw_anchor);
        let anchor = OverlayAnchor::Mounted(mounted);

        assert_eq!(mounted.raw(), raw_anchor);
        assert_eq!(anchor.mounted_key(), Some(mounted));
        assert_eq!(anchor.key(), Some(raw_anchor));

        let seq_mounted = MountedKey::from_raw(alloc_next_key(&mut stack, &mut root_seq));
        assert_ne!(seq_mounted, mounted);
        assert_ne!(seq_mounted.raw(), 0);
    }

    #[test]
    fn zero_inputs_never_produce_zero_keys() {
        let mut scope = KeyScope::root();
        let mut stack = Vec::new();
        let mut root_seq = 0_u64;

        let zero_child_root = derive_child_key(scope, &0_u64);
        assert_ne!(zero_child_root, 0);

        push_scope_frame(&mut scope, &mut stack, 0_u64);
        assert_ne!(scope.raw(), 0);
        assert_ne!(derive_child_key(scope, &0_u64), 0);
        assert_ne!(alloc_next_key(&mut stack, &mut root_seq), 0);
    }

    #[test]
    fn empty_stack_pop_restores_fallback_scope() {
        let fallback = KeyScope::new("fallback");
        let mut current = KeyScope::new("other");
        let mut stack = Vec::new();

        pop_scope_frame(&mut current, &mut stack, fallback);
        assert_eq!(current, fallback);
    }
}
