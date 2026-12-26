pub use unbound_abi::{
    DecodedLayerZ, DismissPolicy, EscapePolicy, LAYER_Z_BUSINESS_MAX, LayerDepth, LayerOverflow,
    LayerSpec, LayerTier, LocalSlot, PackedZ, decode_layer_z, pack_layer_z,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DismissedOnSamePointerDown {
    consumed_keys: Vec<u64>,
}

impl DismissedOnSamePointerDown {
    pub fn record(&mut self, key: u64) {
        if !self.consumed_keys.contains(&key) {
            self.consumed_keys.push(key);
        }
    }

    #[inline]
    #[must_use]
    pub fn is_blocked(&self, key: u64) -> bool {
        self.consumed_keys.contains(&key)
    }

    pub fn clear(&mut self) {
        self.consumed_keys.clear();
    }
}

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
