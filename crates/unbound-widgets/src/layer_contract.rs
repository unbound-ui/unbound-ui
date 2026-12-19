//! 运行时分层契约：`OwnerScope` 自动抬升、轻关闭消费令牌、屏障式 `inert` 与 `StageFocusScope`。
//!
//! 本模块承接 `unbound_abi::LayerTier × LocalSlot -> PackedZ(u16)` 的单一真值，
//! 供 `OverlayStack`、命中裁决、焦点仲裁与无头回归测试共享。

pub use unbound_abi::{
    DecodedLayerZ, DismissPolicy, EscapePolicy, LAYER_Z_BUSINESS_MAX, LayerOverflow, LayerSpec,
    LayerTier, LocalSlot, PackedZ, decode_layer_z, pack_layer_z,
};

/// 【未接线草稿 / ADR-0147 预留】覆盖层归属作用域（决定其最终挂入的宏观档位与模态代际）。
///
/// 本轮暂未接入运行时生产路径，禁止作为已接线契约依赖。
#[doc(hidden)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OwnerScope {
    pub tier: LayerTier,
    pub generation: u8,
}

impl OwnerScope {
    #[inline]
    #[must_use]
    pub const fn new(tier: LayerTier, generation: u8) -> Self {
        Self { tier, generation }
    }
}

/// 【未接线草稿 / ADR-0147 预留】3 级 `OwnerScope` 自动抬升解析结果。
///
/// 本轮暂未接入运行时生产路径，禁止作为已接线契约依赖。
#[doc(hidden)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OwnerScopeResolution {
    /// 正常命中存活归属链或显式档位挂载。
    Resolved(OwnerScope),
    /// 跨帧 Diff 瞬态失联锚点，沿用上一帧 `OwnerScope` 宽限 1 帧并记审计告警。
    GraceFallback(OwnerScope),
}

impl OwnerScopeResolution {
    #[inline]
    #[must_use]
    pub const fn scope(self) -> OwnerScope {
        match self {
            Self::Resolved(s) | Self::GraceFallback(s) => s,
        }
    }

    #[inline]
    #[must_use]
    pub const fn is_grace_fallback(self) -> bool {
        matches!(self, Self::GraceFallback(_))
    }
}

/// 【未接线草稿 / ADR-0147 预留】3 级 `OwnerScope` 自动抬升解析：
///
/// 本轮暂未接入运行时生产路径，禁止作为已接线契约依赖。
/// 1. 有 `anchor_key` 且命中存活 `ModalStack` 归属链时，继承最深祖先模态代际；
/// 2. 无锚点或仅在 `Flow` / `PageChrome` / `GlobalIsland` 时按显式 `tier` 挂载；
/// 3. 跨帧 Diff 瞬态找不到 `anchor_key` 时，若提供 `prev_grace` 则宽限 1 帧，严禁掉回低层闪退。
#[doc(hidden)]
#[must_use]
pub fn resolve_owner_scope(
    anchor_key: Option<u64>,
    explicit_tier: LayerTier,
    prev_grace: Option<OwnerScope>,
    alive_owners: &[(u64, OwnerScope)],
) -> OwnerScopeResolution {
    if let Some(anchor) = anchor_key {
        if let Some((_, owner)) = alive_owners.iter().find(|(k, _)| *k == anchor) {
            if owner.tier == LayerTier::ModalStack {
                return OwnerScopeResolution::Resolved(*owner);
            }
            return OwnerScopeResolution::Resolved(OwnerScope::new(explicit_tier, 0));
        }
        if let Some(grace) = prev_grace {
            return OwnerScopeResolution::GraceFallback(grace);
        }
    }
    OwnerScopeResolution::Resolved(OwnerScope::new(explicit_tier, 0))
}

/// 单次手势消费令牌：拦截同次 `PointerDown -> Click` 对锚点/豁免节点的二次开合翻转。
///
/// 已接入 `unbound-app` 的 `pointer_down` 轻关闭级联与 `reduce_pointer(Click)` 生产路径。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DismissedOnSamePointerDown {
    consumed_keys: Vec<u64>,
}

impl DismissedOnSamePointerDown {
    /// 记录在当前 `PointerDown` 中刚被轻关闭的浮层锚点/开关节点键。
    pub fn record(&mut self, key: u64) {
        if !self.consumed_keys.contains(&key) {
            self.consumed_keys.push(key);
        }
    }

    /// 检查给定节点键是否被本手势令牌拦截（防止紧随其后的 `Click` 重新打开同一浮层）。
    #[inline]
    #[must_use]
    pub fn is_blocked(&self, key: u64) -> bool {
        self.consumed_keys.contains(&key)
    }

    /// 在消费完毕或新一轮指针手势开始时清空令牌。
    pub fn clear(&mut self) {
        self.consumed_keys.clear();
    }
}

/// 【未接线草稿 / ADR-0147 预留】沉浸舞台焦点作用域：关闭时恢复进入前焦点，但不压入全窗 `Modal` 陷阱以保持 `GlobalIsland` 可交互。
///
/// 本轮暂未接入运行时生产路径，禁止作为已接线契约依赖。
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageFocusScope {
    active: bool,
    previous_focus: Option<u64>,
}

impl StageFocusScope {
    /// 进入沉浸舞台并记录进入前焦点节点。
    pub fn enter(&mut self, previous_focus: Option<u64>) {
        if !self.active {
            self.previous_focus = previous_focus;
            self.active = true;
        }
    }

    /// 退出沉浸舞台并返回需要恢复的进入前焦点节点。
    pub fn exit(&mut self) -> Option<u64> {
        if self.active {
            self.active = false;
            self.previous_focus.take()
        } else {
            None
        }
    }

    /// 是否处于激活态（不会锁定 `GlobalIsland` 层）。
    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }
}

/// 按 `PackedZ` 裁决屏障式 `inert`：
///
/// 已接入 `unbound-app` 的模态屏障命中/拖放裁决生产路径：
/// - 若不存在活跃模态屏障（`barrier_z == None`），任何节点均非 `inert`；
/// - 其余节点（含位于模态下方的 `GlobalNotice` / `NoticeHost`）在 `node_z < barrier_z` 时判定为 `inert`。
#[inline]
#[must_use]
pub const fn is_node_inert_for_barrier(node_z: PackedZ, barrier_z: Option<PackedZ>) -> bool {
    let Some(barrier) = barrier_z else {
        return false;
    };
    node_z.raw() < barrier.raw()
}

/// 【未接线草稿 / ADR-0147 预留】窄作用域 `dismiss_exempt_nodes` 审计守卫：禁止收录全窗或过宽父容器（面积超过视口 35%）。
///
/// 本轮暂未接入运行时生产路径，禁止作为已接线契约依赖。
#[doc(hidden)]
#[inline]
#[must_use]
pub fn is_narrow_dismiss_exempt(exempt_area: f32, viewport_area: f32) -> bool {
    if !exempt_area.is_finite() || !viewport_area.is_finite() || viewport_area <= 0.0 {
        return false;
    }
    exempt_area >= 0.0 && exempt_area <= viewport_area * 0.35
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_scope_elevates_modal_child_and_applies_one_frame_grace() {
        let modal_gen2 = OwnerScope::new(LayerTier::ModalStack, 2);
        let alive = [
            (100u64, modal_gen2),
            (200u64, OwnerScope::new(LayerTier::GlobalIsland, 0)),
        ];

        // 命中模态祖先：自动抬升并继承代际 2。
        assert_eq!(
            resolve_owner_scope(Some(100), LayerTier::TransientPopup, None, &alive),
            OwnerScopeResolution::Resolved(modal_gen2)
        );
        // 命中 GlobalIsland 祖先：不抬升至模态，按显式档位挂载。
        assert_eq!(
            resolve_owner_scope(Some(200), LayerTier::TransientPopup, None, &alive),
            OwnerScopeResolution::Resolved(OwnerScope::new(LayerTier::TransientPopup, 0))
        );
        // 跨帧 diff 瞬态找不到锚点：宽限 1 帧保留上一帧归属。
        let grace = resolve_owner_scope(
            Some(999),
            LayerTier::TransientPopup,
            Some(modal_gen2),
            &alive,
        );
        assert_eq!(grace, OwnerScopeResolution::GraceFallback(modal_gen2));
        assert!(grace.is_grace_fallback());
    }

    #[test]
    fn dismissed_on_same_pointer_down_blocks_reopen_until_cleared() {
        let mut token = DismissedOnSamePointerDown::default();
        token.record(42);
        assert!(token.is_blocked(42));
        assert!(!token.is_blocked(99));
        token.clear();
        assert!(!token.is_blocked(42));
    }

    #[test]
    fn barrier_inert_respects_packed_z_and_blocks_notice_host() {
        let modal_backdrop =
            pack_layer_z(LayerTier::ModalStack, 0, LocalSlot::Backdrop, 0).expect("valid");
        let modal_body = pack_layer_z(LayerTier::ModalStack, 0, LocalSlot::Body, 1).expect("valid");
        let island = pack_layer_z(LayerTier::GlobalIsland, 0, LocalSlot::Body, 0).expect("valid");
        let notice =
            pack_layer_z(LayerTier::GlobalNotice, 0, LocalSlot::NoticeHost, 0).expect("valid");

        assert!(is_node_inert_for_barrier(island, Some(modal_backdrop)));
        assert!(!is_node_inert_for_barrier(modal_body, Some(modal_backdrop)));
        assert!(is_node_inert_for_barrier(notice, Some(modal_backdrop)));
        assert!(!is_node_inert_for_barrier(island, None));
    }

    #[test]
    fn stage_focus_scope_restores_previous_focus() {
        let mut scope = StageFocusScope::default();
        scope.enter(Some(7));
        assert!(scope.is_active());
        scope.enter(Some(99)); // 幂等：不覆盖首次进入前焦点。
        assert_eq!(scope.exit(), Some(7));
        assert!(!scope.is_active());
        assert_eq!(scope.exit(), None);
    }

    #[test]
    fn narrow_dismiss_exempt_audit_rejects_full_window() {
        assert!(is_narrow_dismiss_exempt(320.0 * 56.0, 1280.0 * 720.0));
        assert!(!is_narrow_dismiss_exempt(1280.0 * 720.0, 1280.0 * 720.0));
    }
}
