//! 运行时分层契约：统一 [`LayerTier`] 分层真值源、轻关闭消费令牌与屏障式 `inert`。
//!
//! 本模块承接 `unbound_abi::LayerTier × LocalSlot -> PackedZ(u16)` 的单一真值，
//! 供 `OverlayStack`、`SceneCollector`、开发者工具分层视图、命中裁决、焦点仲裁与无头回归测试共享。

pub use unbound_abi::{
    DecodedLayerZ, DismissPolicy, EscapePolicy, LAYER_Z_BUSINESS_MAX, LayerDepth, LayerOverflow,
    LayerSpec, LayerTier, LocalSlot, PackedZ, decode_layer_z, pack_layer_z,
};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_tier_base_is_strictly_monotonic_and_roundtrips() {
        let bases: Vec<u16> = LayerTier::ALL.iter().map(|t| t.base()).collect();
        for pair in bases.windows(2) {
            assert!(
                pair[0] < pair[1],
                "LayerTier base must strictly increase: {bases:?}"
            );
        }
        for tier in LayerTier::ALL {
            assert_eq!(LayerTier::classify(tier.base()), tier);
        }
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
}
