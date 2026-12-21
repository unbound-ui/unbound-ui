//! 运行时分层契约：统一 [`LayerBand`] 五档分层枚举、轻关闭消费令牌与屏障式 `inert`。
//!
//! 本模块承接 `unbound_abi::LayerTier × LocalSlot -> PackedZ(u16)` 的单一真值，
//! 供 `OverlayStack`、`SceneCollector`、开发者工具分层视图、命中裁决、焦点仲裁与无头回归测试共享。

use serde::{Deserialize, Serialize};
pub use unbound_abi::{
    DecodedLayerZ, DismissPolicy, EscapePolicy, LAYER_Z_BUSINESS_MAX, LayerOverflow, LayerSpec,
    LayerTier, LocalSlot, PackedZ, decode_layer_z, pack_layer_z,
};

/// 公开五档语义分层枚举（与 [`LayerTier`] 基础 `z_index` 档位单源对齐）。
///
/// 供 `ViewBuilder`、`SceneCollector`、`OverlayEntry` 与 `unbound-devtools` 共享，
/// 消除各层魔法整数层级与平行枚举定义。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum LayerBand {
    /// 常规流内容层（对应 `LayerTier::Flow`）。
    #[default]
    Flow,
    /// 页面内悬浮工具、铬边与窗口覆盖层（对应 `LayerTier::PageChrome`）。
    Chrome,
    /// 瞬态锚定弹出层、菜单与气泡层（对应 `LayerTier::TransientPopup`）。
    Popup,
    /// 模态对话框与阻断抽屉层（对应 `LayerTier::ModalStack`）。
    Modal,
    /// 全局顶层非阻断提示与拖拽反馈层（对应 `LayerTier::TopMost`）。
    TopMost,
}

impl LayerBand {
    /// 全部五档分层枚举（严格升序）。
    pub const ALL: [Self; 5] = [
        Self::Flow,
        Self::Chrome,
        Self::Popup,
        Self::Modal,
        Self::TopMost,
    ];

    /// 映射到权威 [`LayerTier`]。
    #[inline]
    #[must_use]
    pub const fn layer_tier(self) -> LayerTier {
        match self {
            Self::Flow => LayerTier::Flow,
            Self::Chrome => LayerTier::PageChrome,
            Self::Popup => LayerTier::TransientPopup,
            Self::Modal => LayerTier::ModalStack,
            Self::TopMost => LayerTier::TopMost,
        }
    }

    /// 返回该分层档位对应的确定性基础 `z_index`（`u16`）。
    #[inline]
    #[must_use]
    pub const fn base_z(self) -> u16 {
        self.layer_tier().base()
    }

    /// 按原始 `u16` 绘制深度归类至对应分层档位（对齐 [`LayerTier`] 区间边界）。
    #[inline]
    #[must_use]
    pub const fn from_z(z: u16) -> Self {
        if z <= LayerTier::FLOW_MAX {
            Self::Flow
        } else if z < LayerTier::GLOBAL_ISLAND_BASE {
            Self::Chrome
        } else if z < LayerTier::MODAL_STACK_BASE {
            Self::Popup
        } else if z < LayerTier::TOP_MOST_BASE {
            Self::Modal
        } else {
            Self::TopMost
        }
    }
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
    fn layer_band_base_z_is_strictly_monotonic_and_roundtrips() {
        let bases: Vec<u16> = LayerBand::ALL.iter().map(|b| b.base_z()).collect();
        for pair in bases.windows(2) {
            assert!(
                pair[0] < pair[1],
                "LayerBand base_z must strictly increase: {bases:?}"
            );
        }
        for band in LayerBand::ALL {
            assert_eq!(LayerBand::from_z(band.base_z()), band);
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
