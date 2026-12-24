//! 8 档非均匀 16 位分层叠层契约（`LayerTier × LocalSlot -> PackedZ(u16)`）。
//!
//! 本模块是渲染排序、命中裁决、屏障式 `inert`、`Esc` 退栈、毛玻璃分段过滤与
//! DevTools 3D 爆炸图共享的单一真值源。GPU `GpuPrimitiveInstance` 锁死在 64B 单缓存行与
//! 16-bit `z16`，因此所有业务层区间严格递增、互不重叠且 `<= 64_895`，严禁侵入
//! `INSPECTOR_Z (64_900..=64_999)` 与 `DevToolsZLayer (65_200..=65_535)` 保留带。

use core::fmt;

/// 业务可用 `z16` 最高绘制深度（为 `INSPECTOR_Z` 与 `DevToolsZLayer` 预留顶部空间）。
pub const LAYER_Z_BUSINESS_MAX: u16 = 64_895;
/// 调试检查器保留区间下界。
pub const INSPECTOR_Z_BASE: u16 = 64_900;
/// 开发者工具保留区间下界。
pub const DEVTOOLS_Z_BASE: u16 = 65_200;
/// `F9` 性能浮层专属绘制深度下界（位于 `DEVTOOLS_Z_BASE` 保留段内，严格高于业务 `LayerTier::TopMost`）。
pub const PERF_MONITOR_Z_BASE: u16 = 65_480;
/// `F9` 性能浮层 Tooltip 专属绘制深度下界（严格高于 `F9` 浮层自身且低于双层 `FocusRing` `65_534..=65_535`）。
pub const PERF_MONITOR_TOOLTIP_Z_BASE: u16 = 65_520;

/// 全框架 8 档宏观叠层（按单调递增的 16 位 `z16` 非均匀划分）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerTier {
    /// 常规流内容层（`0..=999`，哨兵间隙 `1_000..=1_023`）。
    #[default]
    Flow = 0,
    /// 页面内悬浮工具与铬边层（`1_024..=4_095`，24 × 128）。
    PageChrome = 1,
    /// 沉浸预览舞台与附着控件层（`4_096..=12_287`，8 × 1,024）。
    ImmersiveStage = 2,
    /// 全局常驻浮岛层（`12_288..=16_383`，32 × 128，严格高于 `ImmersiveStage`）。
    GlobalIsland = 3,
    /// 瞬态锚定弹出层（`16_384..=32_767`，64 × 256）。
    TransientPopup = 4,
    /// 全局通知宿主层（`32_768..=36_863`，4,096；高于一切普通浮层与查看器覆盖层，低于模态）。
    GlobalNotice = 5,
    /// 嵌套模态栈层（`36_864..=61_439`，12 代 × 2,048，含自有弹层/悬停/提示子槽）。
    ModalStack = 6,
    /// 全局顶层非阻断代理与无宿主全局提示层（`61_440..=64_895`，3,456；仅限 `DragProxy` 与无宿主全局 `Tooltip`）。
    TopMost = 7,
}

impl LayerTier {
    /// 全部 8 档宏观层级（严格升序）。
    pub const ALL: [Self; 8] = [
        Self::Flow,
        Self::PageChrome,
        Self::ImmersiveStage,
        Self::GlobalIsland,
        Self::TransientPopup,
        Self::GlobalNotice,
        Self::ModalStack,
        Self::TopMost,
    ];

    // 区间边界常量（供编译期断言与着色器切点共用）。
    pub const FLOW_BASE: u16 = 0;
    pub const FLOW_MAX: u16 = 999;

    pub const PAGE_CHROME_BASE: u16 = 1_024;
    pub const PAGE_CHROME_MAX: u16 = 4_095;
    pub const PAGE_CHROME_STRIDE: u16 = 128;
    pub const PAGE_CHROME_MAX_GENERATIONS: u8 = 24;

    pub const IMMERSIVE_STAGE_BASE: u16 = 4_096;
    pub const IMMERSIVE_STAGE_MAX: u16 = 12_287;
    pub const IMMERSIVE_STAGE_STRIDE: u16 = 1_024;
    pub const IMMERSIVE_STAGE_MAX_GENERATIONS: u8 = 8;

    pub const GLOBAL_ISLAND_BASE: u16 = 12_288;
    pub const GLOBAL_ISLAND_MAX: u16 = 16_383;
    pub const GLOBAL_ISLAND_STRIDE: u16 = 128;
    pub const GLOBAL_ISLAND_MAX_GENERATIONS: u8 = 32;

    pub const TRANSIENT_POPUP_BASE: u16 = 16_384;
    pub const TRANSIENT_POPUP_MAX: u16 = 32_767;
    pub const TRANSIENT_POPUP_STRIDE: u16 = 256;
    pub const TRANSIENT_POPUP_MAX_GENERATIONS: u8 = 64;

    pub const GLOBAL_NOTICE_BASE: u16 = 32_768;
    pub const GLOBAL_NOTICE_MAX: u16 = 36_863;
    pub const GLOBAL_NOTICE_STRIDE: u16 = 128;
    pub const GLOBAL_NOTICE_MAX_GENERATIONS: u8 = 32;

    pub const MODAL_STACK_BASE: u16 = 36_864;
    pub const MODAL_STACK_MAX: u16 = 61_439;
    pub const MODAL_STACK_STRIDE: u16 = 2_048;
    pub const MODAL_STACK_MAX_GENERATIONS: u8 = 12;

    pub const TOP_MOST_BASE: u16 = 61_440;
    pub const TOP_MOST_DRAG_PROXY_BASE: u16 = 61_440;
    pub const TOP_MOST_DRAG_PROXY_MAX: u16 = 62_463;
    pub const TOP_MOST_TOOLTIP_BASE: u16 = 62_464;
    pub const TOP_MOST_STRIDE: u16 = 100;
    pub const TOP_MOST_MAX: u16 = 64_895;

    // `ImmersiveStage` 代内子槽（相对代基址）。
    pub const STAGE_SCRIM_OFFSET: u16 = 0;
    pub const STAGE_SCRIM_LEN: u16 = 64;
    pub const STAGE_BODY_OFFSET: u16 = 64;
    pub const STAGE_BODY_LEN: u16 = 192;
    pub const STAGE_CHROME_OFFSET: u16 = 256;
    pub const STAGE_CHROME_LEN: u16 = 768;

    // `ModalStack` 代内子槽（相对代基址）。
    pub const MODAL_BACKDROP_OFFSET: u16 = 0;
    pub const MODAL_BACKDROP_LEN: u16 = 64;
    pub const MODAL_BODY_OFFSET: u16 = 64;
    pub const MODAL_BODY_LEN: u16 = 448;
    pub const MODAL_OWNED_POPUP_OFFSET: u16 = 512;
    pub const MODAL_OWNED_POPUP_LEN: u16 = 1_280;
    pub const MODAL_OWNED_HOVER_OFFSET: u16 = 1_792;
    pub const MODAL_OWNED_HOVER_LEN: u16 = 128;
    pub const MODAL_OWNED_TOOLTIP_OFFSET: u16 = 1_920;
    pub const MODAL_OWNED_TOOLTIP_LEN: u16 = 128;

    /// 返回该层级的含边界起始 `z16`。
    #[inline]
    #[must_use]
    pub const fn base(self) -> u16 {
        match self {
            Self::Flow => Self::FLOW_BASE,
            Self::PageChrome => Self::PAGE_CHROME_BASE,
            Self::ImmersiveStage => Self::IMMERSIVE_STAGE_BASE,
            Self::GlobalIsland => Self::GLOBAL_ISLAND_BASE,
            Self::TransientPopup => Self::TRANSIENT_POPUP_BASE,
            Self::GlobalNotice => Self::GLOBAL_NOTICE_BASE,
            Self::ModalStack => Self::MODAL_STACK_BASE,
            Self::TopMost => Self::TOP_MOST_BASE,
        }
    }

    /// 返回该层级的含边界最大 `z16`。
    #[inline]
    #[must_use]
    pub const fn max(self) -> u16 {
        match self {
            Self::Flow => Self::FLOW_MAX,
            Self::PageChrome => Self::PAGE_CHROME_MAX,
            Self::ImmersiveStage => Self::IMMERSIVE_STAGE_MAX,
            Self::GlobalIsland => Self::GLOBAL_ISLAND_MAX,
            Self::TransientPopup => Self::TRANSIENT_POPUP_MAX,
            Self::GlobalNotice => Self::GLOBAL_NOTICE_MAX,
            Self::ModalStack => Self::MODAL_STACK_MAX,
            Self::TopMost => Self::TOP_MOST_MAX,
        }
    }

    /// 返回该层级内多实例叠放的推荐步进。
    #[inline]
    #[must_use]
    pub const fn stride(self) -> u16 {
        match self {
            Self::Flow => 1,
            Self::PageChrome => Self::PAGE_CHROME_STRIDE,
            Self::ImmersiveStage => Self::IMMERSIVE_STAGE_STRIDE,
            Self::GlobalIsland => Self::GLOBAL_ISLAND_STRIDE,
            Self::TransientPopup => Self::TRANSIENT_POPUP_STRIDE,
            Self::GlobalNotice => Self::GLOBAL_NOTICE_STRIDE,
            Self::ModalStack => Self::MODAL_STACK_STRIDE,
            Self::TopMost => Self::TOP_MOST_STRIDE,
        }
    }

    /// 返回供 `cull.comp` 毛玻璃 Backdrop `[pc.digit, pc.aux)` 使用的排除上界（哨兵切点）。
    #[inline]
    #[must_use]
    pub const fn sentinel_upper(self) -> u16 {
        match self {
            Self::Flow => Self::PAGE_CHROME_BASE,
            Self::PageChrome => Self::IMMERSIVE_STAGE_BASE,
            Self::ImmersiveStage => Self::GLOBAL_ISLAND_BASE,
            Self::GlobalIsland => Self::TRANSIENT_POPUP_BASE,
            Self::TransientPopup => Self::GLOBAL_NOTICE_BASE,
            Self::GlobalNotice => Self::MODAL_STACK_BASE,
            Self::ModalStack => Self::TOP_MOST_BASE,
            Self::TopMost => INSPECTOR_Z_BASE,
        }
    }

    /// 将原始 ABI 字节安全解码为 [`LayerTier`]；未知字节返回 `None`。
    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Flow),
            1 => Some(Self::PageChrome),
            2 => Some(Self::ImmersiveStage),
            3 => Some(Self::GlobalIsland),
            4 => Some(Self::TransientPopup),
            5 => Some(Self::GlobalNotice),
            6 => Some(Self::ModalStack),
            7 => Some(Self::TopMost),
            _ => None,
        }
    }

    /// 将任意业务 `z16` 分类到对应的 [`LayerTier`]（哨兵间隙向上归并至下一档或 `TopMost`）。
    #[inline]
    #[must_use]
    pub const fn classify(z: u16) -> Self {
        if z <= Self::FLOW_MAX {
            Self::Flow
        } else if z <= Self::PAGE_CHROME_MAX {
            Self::PageChrome
        } else if z <= Self::IMMERSIVE_STAGE_MAX {
            Self::ImmersiveStage
        } else if z <= Self::GLOBAL_ISLAND_MAX {
            Self::GlobalIsland
        } else if z <= Self::TRANSIENT_POPUP_MAX {
            Self::TransientPopup
        } else if z <= Self::GLOBAL_NOTICE_MAX {
            Self::GlobalNotice
        } else if z <= Self::MODAL_STACK_MAX {
            Self::ModalStack
        } else {
            Self::TopMost
        }
    }
}

// 编译期硬断言：锁死 8 档区间严格递增、互不重叠、不侵入保留带。
const _: () = {
    assert!(LayerTier::FLOW_MAX < LayerTier::PAGE_CHROME_BASE);
    assert!(LayerTier::PAGE_CHROME_MAX < LayerTier::IMMERSIVE_STAGE_BASE);
    assert!(LayerTier::IMMERSIVE_STAGE_MAX < LayerTier::GLOBAL_ISLAND_BASE);
    assert!(LayerTier::GLOBAL_ISLAND_MAX < LayerTier::TRANSIENT_POPUP_BASE);
    assert!(LayerTier::TRANSIENT_POPUP_MAX < LayerTier::GLOBAL_NOTICE_BASE);
    assert!(LayerTier::GLOBAL_NOTICE_MAX < LayerTier::MODAL_STACK_BASE);
    assert!(LayerTier::MODAL_STACK_MAX < LayerTier::TOP_MOST_BASE);

    assert!(
        LayerTier::PAGE_CHROME_STRIDE * LayerTier::PAGE_CHROME_MAX_GENERATIONS as u16
            == LayerTier::PAGE_CHROME_MAX - LayerTier::PAGE_CHROME_BASE + 1
    );
    assert!(
        LayerTier::IMMERSIVE_STAGE_STRIDE * LayerTier::IMMERSIVE_STAGE_MAX_GENERATIONS as u16
            == LayerTier::IMMERSIVE_STAGE_MAX - LayerTier::IMMERSIVE_STAGE_BASE + 1
    );
    assert!(
        LayerTier::GLOBAL_ISLAND_STRIDE * LayerTier::GLOBAL_ISLAND_MAX_GENERATIONS as u16
            == LayerTier::GLOBAL_ISLAND_MAX - LayerTier::GLOBAL_ISLAND_BASE + 1
    );
    assert!(
        LayerTier::TRANSIENT_POPUP_STRIDE * LayerTier::TRANSIENT_POPUP_MAX_GENERATIONS as u16
            == LayerTier::TRANSIENT_POPUP_MAX - LayerTier::TRANSIENT_POPUP_BASE + 1
    );
    assert!(
        LayerTier::GLOBAL_NOTICE_STRIDE * LayerTier::GLOBAL_NOTICE_MAX_GENERATIONS as u16
            == LayerTier::GLOBAL_NOTICE_MAX - LayerTier::GLOBAL_NOTICE_BASE + 1
    );
    assert!(
        LayerTier::MODAL_STACK_STRIDE * LayerTier::MODAL_STACK_MAX_GENERATIONS as u16
            == LayerTier::MODAL_STACK_MAX - LayerTier::MODAL_STACK_BASE + 1
    );

    assert!(
        LayerTier::STAGE_CHROME_OFFSET + LayerTier::STAGE_CHROME_LEN
            == LayerTier::IMMERSIVE_STAGE_STRIDE
    );
    assert!(
        LayerTier::MODAL_OWNED_TOOLTIP_OFFSET + LayerTier::MODAL_OWNED_TOOLTIP_LEN
            == LayerTier::MODAL_STACK_STRIDE
    );

    assert!(LayerTier::TOP_MOST_BASE == LayerTier::TOP_MOST_DRAG_PROXY_BASE);
    assert!(LayerTier::TOP_MOST_DRAG_PROXY_MAX < LayerTier::TOP_MOST_TOOLTIP_BASE);
    assert!(LayerTier::TOP_MOST_TOOLTIP_BASE < LayerTier::TOP_MOST_MAX);
    assert!(LayerTier::TOP_MOST_MAX == LAYER_Z_BUSINESS_MAX);
    assert!(LAYER_Z_BUSINESS_MAX == 64_895);
    assert!(LAYER_Z_BUSINESS_MAX < INSPECTOR_Z_BASE);
    assert!(INSPECTOR_Z_BASE < DEVTOOLS_Z_BASE);
};

/// 层内局部子槽（与 [`LayerTier`] 正交组合生成唯一 [`PackedZ`]）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LocalSlot {
    /// 舞台遮罩幕布（`ImmersiveStage`）。
    Scrim = 0,
    /// 模态背景遮罩（`ModalStack`）。
    Backdrop = 1,
    /// 主体内容槽。
    #[default]
    Body = 2,
    /// 舞台内悬浮控件/工具条（`ImmersiveStage`）。
    Chrome = 3,
    /// 模态自有弹层（`ModalStack`，5 × 256）。
    OwnedPopup = 4,
    /// 模态自有悬停预览（`ModalStack`）。
    OwnedHover = 5,
    /// 模态自有提示（`ModalStack`）。
    OwnedTooltip = 6,
    /// 全局通知宿主 / Toast / Hover（`GlobalNotice`）。
    NoticeHost = 7,
    /// 非阻断拖拽代理幽灵（`TopMost` 低段）。
    DragProxy = 8,
    /// 无宿主全局顶层提示（`TopMost` 高段）。
    Tooltip = 9,
}

impl LocalSlot {
    /// 将原始 ABI 字节安全解码为 [`LocalSlot`]；未知字节返回 `None`。
    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Scrim),
            1 => Some(Self::Backdrop),
            2 => Some(Self::Body),
            3 => Some(Self::Chrome),
            4 => Some(Self::OwnedPopup),
            5 => Some(Self::OwnedHover),
            6 => Some(Self::OwnedTooltip),
            7 => Some(Self::NoticeHost),
            8 => Some(Self::DragProxy),
            9 => Some(Self::Tooltip),
            _ => None,
        }
    }
}

/// 打包后的 16 位业务叠层深度（单一真值源）。
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackedZ(pub u16);

impl PackedZ {
    /// 读取底层 `u16` 深度值。
    #[inline]
    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// 反解为层级、代际、子槽与槽内偏移。
    #[inline]
    #[must_use]
    pub const fn decode(self) -> DecodedLayerZ {
        decode_layer_z(self)
    }
}

/// 强类型节点叠层深度（封死裸 `i32` 魔法整数与跨档越界；**严禁**提供 `raw(i32)` 逃生口）。
///
/// 底层维持与 [`crate::desc::RawNodeDesc::z_index`] C-ABI 兼容的 `#[repr(transparent)] i32` 布局：
/// - [`Self::ZERO`]：常规流默认基准深度（`0`）。
/// - [`Self::local`]：卡片/画布/鸟瞰等局部相对叠序，允许负偏移垫底，严格夹紧在 `Flow` 档区间内，绝不溢出至更高档。
/// - [`Self::tier`]：全局宏观层级确定性槽位，与 [`pack_layer_z`] 单源对齐；越界在 debug 下触发 `debug_assert!`，release 下按档上限饱和。
/// - [`Self::OUTLINE_NORMAL`] / [`Self::OUTLINE_ELEVATED`] / [`Self::OUTLINE_MAX`]：`Flow` 内预留的外框提权槽（ADR-0084）。
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerDepth(i32);

impl LayerDepth {
    /// 常规流默认基准深度（`0`）。
    pub const ZERO: Self = Self(LayerTier::FLOW_BASE as i32);

    /// `Flow` 档内预留槽：普通/悬停无布局外框深度（ADR-0084，高于图片 `690`）。
    pub const OUTLINE_NORMAL: Self = Self(692);
    /// `Flow` 档内预留槽：抬升/选中/聚焦无布局外框深度（ADR-0084）。
    pub const OUTLINE_ELEVATED: Self = Self(696);
    /// `Flow` 档内预留槽：无布局外框子带上限（严格低于控件 `+700..=720` 与滚动条 `+740`）。
    pub const OUTLINE_MAX: Self = Self(699);

    /// 局部相对叠序：允许负偏移垫底，严格夹紧在 `LayerTier::Flow` 区间内（`<= FLOW_MAX`），绝不溢出至更高层级。
    #[inline]
    #[must_use]
    pub const fn local(offset: i8) -> Self {
        let v = offset as i32;
        if v > LayerTier::FLOW_MAX as i32 {
            Self(LayerTier::FLOW_MAX as i32)
        } else {
            Self(v)
        }
    }

    /// 计算各档位默认子槽在 `slot` 越界时的饱和上限 `z16`（与 [`pack_layer_z`] 单源对齐）。
    #[inline]
    const fn tier_default_saturated_z(tier: LayerTier) -> u16 {
        match tier {
            LayerTier::Flow => LayerTier::FLOW_MAX,
            LayerTier::PageChrome => {
                LayerTier::PAGE_CHROME_BASE
                    + ((LayerTier::PAGE_CHROME_MAX_GENERATIONS - 1) as u16)
                        * LayerTier::PAGE_CHROME_STRIDE
            }
            LayerTier::ImmersiveStage => {
                LayerTier::IMMERSIVE_STAGE_BASE
                    + ((LayerTier::IMMERSIVE_STAGE_MAX_GENERATIONS - 1) as u16)
                        * LayerTier::IMMERSIVE_STAGE_STRIDE
                    + LayerTier::STAGE_BODY_OFFSET
            }
            LayerTier::GlobalIsland => {
                LayerTier::GLOBAL_ISLAND_BASE
                    + ((LayerTier::GLOBAL_ISLAND_MAX_GENERATIONS - 1) as u16)
                        * LayerTier::GLOBAL_ISLAND_STRIDE
            }
            LayerTier::TransientPopup => {
                LayerTier::TRANSIENT_POPUP_BASE
                    + ((LayerTier::TRANSIENT_POPUP_MAX_GENERATIONS - 1) as u16)
                        * LayerTier::TRANSIENT_POPUP_STRIDE
            }
            LayerTier::GlobalNotice => LayerTier::GLOBAL_NOTICE_MAX,
            LayerTier::ModalStack => {
                LayerTier::MODAL_STACK_BASE
                    + ((LayerTier::MODAL_STACK_MAX_GENERATIONS - 1) as u16)
                        * LayerTier::MODAL_STACK_STRIDE
                    + LayerTier::MODAL_BODY_OFFSET
            }
            LayerTier::TopMost => LayerTier::TOP_MOST_DRAG_PROXY_MAX,
        }
    }

    /// 全局宏观层级确定性深度：与 [`pack_layer_z`] 单源对齐。
    ///
    /// 参数 `slot` 语义：
    /// - 对单代档位（`Flow` / `GlobalNotice` / `TopMost`）表示槽内 `local_offset`（固定 `Body` / `NoticeHost` / `DragProxy`）；
    /// - 对多代档位（`PageChrome` / `ImmersiveStage` / `GlobalIsland` / `TransientPopup` / `ModalStack`）表示 `generation`（固定 `LocalSlot::Body`）。
    ///
    /// 需要显式指定其他 [`LocalSlot`]（如 `Chrome`、`Backdrop`、`OwnedPopup`、`Tooltip`）时请使用 [`pack_layer_z`] 配合 [`Self::from_packed`]。
    /// 当 `slot` 超出该档位容量时，debug 构建通过 `debug_assert!` 捕获越界，release 构建按该档上限饱和。
    #[inline]
    #[must_use]
    pub const fn tier(tier: LayerTier, slot: u8) -> Self {
        let packed_res = match tier {
            LayerTier::Flow => pack_layer_z(tier, 0, LocalSlot::Body, slot as u16),
            LayerTier::GlobalNotice => pack_layer_z(tier, 0, LocalSlot::NoticeHost, slot as u16),
            LayerTier::TopMost => pack_layer_z(tier, 0, LocalSlot::DragProxy, slot as u16),
            LayerTier::PageChrome
            | LayerTier::ImmersiveStage
            | LayerTier::GlobalIsland
            | LayerTier::TransientPopup
            | LayerTier::ModalStack => pack_layer_z(tier, slot, LocalSlot::Body, 0),
        };
        match packed_res {
            Ok(packed) => Self(packed.0 as i32),
            Err(_) => {
                debug_assert!(false, "LayerDepth::tier slot out of range for tier");
                Self(Self::tier_default_saturated_z(tier) as i32)
            }
        }
    }

    /// 从经 [`pack_layer_z`] 或 `LayerAllocator` 校验产出的 [`PackedZ`] 构造 [`LayerDepth`]。
    #[inline]
    #[must_use]
    pub const fn from_packed(packed: PackedZ) -> Self {
        Self(packed.0 as i32)
    }

    /// 读取底层 `i32` 表示（供 `RawNodeDesc::z_index` C-ABI 字段与排序比较内部使用）。
    #[inline]
    #[must_use]
    pub const fn as_i32(self) -> i32 {
        self.0
    }

    /// 将深度夹紧为非负 `u16` 表示（负数夹紧为 `0`，超上界夹紧为 `u16::MAX`）。
    #[inline]
    #[must_use]
    pub const fn as_u16_clamped(self) -> u16 {
        if self.0 <= 0 {
            0
        } else if self.0 > u16::MAX as i32 {
            u16::MAX
        } else {
            self.0 as u16
        }
    }
}

impl From<PackedZ> for LayerDepth {
    #[inline]
    fn from(packed: PackedZ) -> Self {
        Self::from_packed(packed)
    }
}

/// [`PackedZ`] 的无损反解结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DecodedLayerZ {
    pub tier: LayerTier,
    pub generation: u8,
    pub slot: LocalSlot,
    pub local_offset: u16,
}

/// 分层深度溢出错误（禁止静默夹紧，调试/CI 硬失败）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LayerOverflow {
    pub tier: LayerTier,
    pub slot: LocalSlot,
    pub generation: u8,
    pub requested_offset: u16,
    pub max_offset: u16,
}

impl fmt::Display for LayerOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "layer z overflow in {:?}/{:?} gen {}: offset {} exceeds max {}",
            self.tier, self.slot, self.generation, self.requested_offset, self.max_offset
        )
    }
}

impl std::error::Error for LayerOverflow {}

/// 打包 `(tier, generation, slot, local_offset)` 为 [`PackedZ`]。
///
/// 越界时返回显式 [`Err(LayerOverflow)`]，杜绝静默夹紧造成层级倒挂。
pub const fn pack_layer_z(
    tier: LayerTier,
    generation: u8,
    slot: LocalSlot,
    local_offset: u16,
) -> Result<PackedZ, LayerOverflow> {
    match tier {
        LayerTier::Flow => {
            if generation != 0 {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: generation as u16,
                    max_offset: 0,
                });
            }
            if local_offset > LayerTier::FLOW_MAX {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: local_offset,
                    max_offset: LayerTier::FLOW_MAX,
                });
            }
            Ok(PackedZ(LayerTier::FLOW_BASE + local_offset))
        }
        LayerTier::PageChrome => pack_uniform_tier(
            tier,
            generation,
            slot,
            local_offset,
            LayerTier::PAGE_CHROME_BASE,
            LayerTier::PAGE_CHROME_STRIDE,
            LayerTier::PAGE_CHROME_MAX_GENERATIONS,
        ),
        LayerTier::ImmersiveStage => {
            if generation >= LayerTier::IMMERSIVE_STAGE_MAX_GENERATIONS {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: generation as u16,
                    max_offset: (LayerTier::IMMERSIVE_STAGE_MAX_GENERATIONS - 1) as u16,
                });
            }
            let (slot_off, slot_len) = match slot {
                LocalSlot::Scrim => (LayerTier::STAGE_SCRIM_OFFSET, LayerTier::STAGE_SCRIM_LEN),
                LocalSlot::Body => (LayerTier::STAGE_BODY_OFFSET, LayerTier::STAGE_BODY_LEN),
                LocalSlot::Chrome => (LayerTier::STAGE_CHROME_OFFSET, LayerTier::STAGE_CHROME_LEN),
                _ => (LayerTier::STAGE_BODY_OFFSET, LayerTier::STAGE_BODY_LEN),
            };
            if local_offset >= slot_len {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: local_offset,
                    max_offset: slot_len - 1,
                });
            }
            let gen_base = LayerTier::IMMERSIVE_STAGE_BASE
                + (generation as u16) * LayerTier::IMMERSIVE_STAGE_STRIDE;
            Ok(PackedZ(gen_base + slot_off + local_offset))
        }
        LayerTier::GlobalIsland => pack_uniform_tier(
            tier,
            generation,
            slot,
            local_offset,
            LayerTier::GLOBAL_ISLAND_BASE,
            LayerTier::GLOBAL_ISLAND_STRIDE,
            LayerTier::GLOBAL_ISLAND_MAX_GENERATIONS,
        ),
        LayerTier::TransientPopup => pack_uniform_tier(
            tier,
            generation,
            slot,
            local_offset,
            LayerTier::TRANSIENT_POPUP_BASE,
            LayerTier::TRANSIENT_POPUP_STRIDE,
            LayerTier::TRANSIENT_POPUP_MAX_GENERATIONS,
        ),
        LayerTier::GlobalNotice => {
            if generation != 0 {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: generation as u16,
                    max_offset: 0,
                });
            }
            let max_off = LayerTier::GLOBAL_NOTICE_MAX - LayerTier::GLOBAL_NOTICE_BASE;
            if local_offset > max_off {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: local_offset,
                    max_offset: max_off,
                });
            }
            Ok(PackedZ(LayerTier::GLOBAL_NOTICE_BASE + local_offset))
        }
        LayerTier::ModalStack => {
            if generation >= LayerTier::MODAL_STACK_MAX_GENERATIONS {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: generation as u16,
                    max_offset: (LayerTier::MODAL_STACK_MAX_GENERATIONS - 1) as u16,
                });
            }
            let (slot_off, slot_len) = match slot {
                LocalSlot::Backdrop => (
                    LayerTier::MODAL_BACKDROP_OFFSET,
                    LayerTier::MODAL_BACKDROP_LEN,
                ),
                LocalSlot::Body => (LayerTier::MODAL_BODY_OFFSET, LayerTier::MODAL_BODY_LEN),
                LocalSlot::OwnedPopup => (
                    LayerTier::MODAL_OWNED_POPUP_OFFSET,
                    LayerTier::MODAL_OWNED_POPUP_LEN,
                ),
                LocalSlot::OwnedHover => (
                    LayerTier::MODAL_OWNED_HOVER_OFFSET,
                    LayerTier::MODAL_OWNED_HOVER_LEN,
                ),
                LocalSlot::OwnedTooltip => (
                    LayerTier::MODAL_OWNED_TOOLTIP_OFFSET,
                    LayerTier::MODAL_OWNED_TOOLTIP_LEN,
                ),
                _ => (LayerTier::MODAL_BODY_OFFSET, LayerTier::MODAL_BODY_LEN),
            };
            if local_offset >= slot_len {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: local_offset,
                    max_offset: slot_len - 1,
                });
            }
            let gen_base =
                LayerTier::MODAL_STACK_BASE + (generation as u16) * LayerTier::MODAL_STACK_STRIDE;
            Ok(PackedZ(gen_base + slot_off + local_offset))
        }
        LayerTier::TopMost => {
            if generation != 0 {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: generation as u16,
                    max_offset: 0,
                });
            }
            let (slot_base, slot_max) = match slot {
                LocalSlot::DragProxy => (
                    LayerTier::TOP_MOST_DRAG_PROXY_BASE,
                    LayerTier::TOP_MOST_DRAG_PROXY_MAX,
                ),
                LocalSlot::Tooltip => (LayerTier::TOP_MOST_TOOLTIP_BASE, LayerTier::TOP_MOST_MAX),
                _ => {
                    return Err(LayerOverflow {
                        tier,
                        slot,
                        generation,
                        requested_offset: local_offset,
                        max_offset: 0,
                    });
                }
            };
            let max_off = slot_max - slot_base;
            if local_offset > max_off {
                return Err(LayerOverflow {
                    tier,
                    slot,
                    generation,
                    requested_offset: local_offset,
                    max_offset: max_off,
                });
            }
            Ok(PackedZ(slot_base + local_offset))
        }
    }
}

const fn pack_uniform_tier(
    tier: LayerTier,
    generation: u8,
    slot: LocalSlot,
    local_offset: u16,
    base: u16,
    stride: u16,
    max_generations: u8,
) -> Result<PackedZ, LayerOverflow> {
    if generation >= max_generations {
        return Err(LayerOverflow {
            tier,
            slot,
            generation,
            requested_offset: generation as u16,
            max_offset: (max_generations - 1) as u16,
        });
    }
    if local_offset >= stride {
        return Err(LayerOverflow {
            tier,
            slot,
            generation,
            requested_offset: local_offset,
            max_offset: stride - 1,
        });
    }
    Ok(PackedZ(base + (generation as u16) * stride + local_offset))
}

/// 将任意业务 [`PackedZ`] 无损反解为 `(tier, generation, slot, local_offset)`。
#[must_use]
pub const fn decode_layer_z(packed: PackedZ) -> DecodedLayerZ {
    let z = packed.0;
    let tier = LayerTier::classify(z);
    match tier {
        LayerTier::Flow => DecodedLayerZ {
            tier,
            generation: 0,
            slot: LocalSlot::Body,
            local_offset: z,
        },
        LayerTier::PageChrome => {
            let rel = z.saturating_sub(LayerTier::PAGE_CHROME_BASE);
            DecodedLayerZ {
                tier,
                generation: (rel / LayerTier::PAGE_CHROME_STRIDE) as u8,
                slot: LocalSlot::Body,
                local_offset: rel % LayerTier::PAGE_CHROME_STRIDE,
            }
        }
        LayerTier::ImmersiveStage => {
            let rel = z.saturating_sub(LayerTier::IMMERSIVE_STAGE_BASE);
            let generation = (rel / LayerTier::IMMERSIVE_STAGE_STRIDE) as u8;
            let in_gen = rel % LayerTier::IMMERSIVE_STAGE_STRIDE;
            let (slot, local_offset) = if in_gen < LayerTier::STAGE_BODY_OFFSET {
                (
                    LocalSlot::Scrim,
                    in_gen.saturating_sub(LayerTier::STAGE_SCRIM_OFFSET),
                )
            } else if in_gen < LayerTier::STAGE_CHROME_OFFSET {
                (
                    LocalSlot::Body,
                    in_gen.saturating_sub(LayerTier::STAGE_BODY_OFFSET),
                )
            } else {
                (
                    LocalSlot::Chrome,
                    in_gen.saturating_sub(LayerTier::STAGE_CHROME_OFFSET),
                )
            };
            DecodedLayerZ {
                tier,
                generation,
                slot,
                local_offset,
            }
        }
        LayerTier::GlobalIsland => {
            let rel = z.saturating_sub(LayerTier::GLOBAL_ISLAND_BASE);
            DecodedLayerZ {
                tier,
                generation: (rel / LayerTier::GLOBAL_ISLAND_STRIDE) as u8,
                slot: LocalSlot::Body,
                local_offset: rel % LayerTier::GLOBAL_ISLAND_STRIDE,
            }
        }
        LayerTier::TransientPopup => {
            let rel = z.saturating_sub(LayerTier::TRANSIENT_POPUP_BASE);
            DecodedLayerZ {
                tier,
                generation: (rel / LayerTier::TRANSIENT_POPUP_STRIDE) as u8,
                slot: LocalSlot::Body,
                local_offset: rel % LayerTier::TRANSIENT_POPUP_STRIDE,
            }
        }
        LayerTier::GlobalNotice => DecodedLayerZ {
            tier,
            generation: 0,
            slot: LocalSlot::NoticeHost,
            local_offset: z.saturating_sub(LayerTier::GLOBAL_NOTICE_BASE),
        },
        LayerTier::ModalStack => {
            let rel = z.saturating_sub(LayerTier::MODAL_STACK_BASE);
            let generation = (rel / LayerTier::MODAL_STACK_STRIDE) as u8;
            let in_gen = rel % LayerTier::MODAL_STACK_STRIDE;
            let (slot, local_offset) = if in_gen < LayerTier::MODAL_BODY_OFFSET {
                (
                    LocalSlot::Backdrop,
                    in_gen.saturating_sub(LayerTier::MODAL_BACKDROP_OFFSET),
                )
            } else if in_gen < LayerTier::MODAL_OWNED_POPUP_OFFSET {
                (
                    LocalSlot::Body,
                    in_gen.saturating_sub(LayerTier::MODAL_BODY_OFFSET),
                )
            } else if in_gen < LayerTier::MODAL_OWNED_HOVER_OFFSET {
                (
                    LocalSlot::OwnedPopup,
                    in_gen.saturating_sub(LayerTier::MODAL_OWNED_POPUP_OFFSET),
                )
            } else if in_gen < LayerTier::MODAL_OWNED_TOOLTIP_OFFSET {
                (
                    LocalSlot::OwnedHover,
                    in_gen.saturating_sub(LayerTier::MODAL_OWNED_HOVER_OFFSET),
                )
            } else {
                (
                    LocalSlot::OwnedTooltip,
                    in_gen.saturating_sub(LayerTier::MODAL_OWNED_TOOLTIP_OFFSET),
                )
            };
            DecodedLayerZ {
                tier,
                generation,
                slot,
                local_offset,
            }
        }
        LayerTier::TopMost => {
            if z >= LayerTier::TOP_MOST_TOOLTIP_BASE {
                DecodedLayerZ {
                    tier,
                    generation: 0,
                    slot: LocalSlot::Tooltip,
                    local_offset: z.saturating_sub(LayerTier::TOP_MOST_TOOLTIP_BASE),
                }
            } else {
                DecodedLayerZ {
                    tier,
                    generation: 0,
                    slot: LocalSlot::DragProxy,
                    local_offset: z.saturating_sub(LayerTier::TOP_MOST_DRAG_PROXY_BASE),
                }
            }
        }
    }
}

/// 轻关闭策略（对标 CSS Popover `auto` / `hint` / `manual`）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DismissPolicy {
    /// 点击锚点与窄作用域豁免节点之外即关闭。
    #[default]
    Auto = 0,
    /// 非阻塞提示型浮层，不设置命中屏障也不吞噬外部点击。
    Hint = 1,
    /// 仅由显式关闭动作或策略允许的 `Esc` 关闭。
    Manual = 2,
}

impl DismissPolicy {
    /// 将原始 ABI 字节安全解码为 [`DismissPolicy`]；未知字节返回 `None`。
    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Auto),
            1 => Some(Self::Hint),
            2 => Some(Self::Manual),
            _ => None,
        }
    }
}

/// `Esc` 退栈策略。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EscapePolicy {
    /// 忽略 `Esc`。
    Ignore = 0,
    /// 关闭自身（常规浮层）。
    #[default]
    CloseSelf = 1,
    /// 强模态屏障：截断 `Esc` 向下穿透。
    StrongModal = 2,
}

impl EscapePolicy {
    /// 将原始 ABI 字节安全解码为 [`EscapePolicy`]；未知字节返回 `None`。
    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Ignore),
            1 => Some(Self::CloseSelf),
            2 => Some(Self::StrongModal),
            _ => None,
        }
    }
}

/// 声明式统一覆盖层规格（供 `view.overlay(key, LayerSpec)` 消费）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerSpec {
    pub tier: LayerTier,
    pub local_slot: LocalSlot,
    pub local_offset: u8,
    pub anchor_key: Option<u64>,
    pub dismiss_policy: DismissPolicy,
    pub escape_policy: EscapePolicy,
    pub occludes_background: Option<u64>,
    pub allow_file_drop: bool,
    pub blocks_unfocused_keys: bool,
}

impl Default for LayerSpec {
    fn default() -> Self {
        Self {
            tier: LayerTier::TransientPopup,
            local_slot: LocalSlot::Body,
            local_offset: 0,
            anchor_key: None,
            dismiss_policy: DismissPolicy::Auto,
            escape_policy: EscapePolicy::CloseSelf,
            occludes_background: None,
            allow_file_drop: false,
            blocks_unfocused_keys: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_and_decode_round_trips_all_tiers() {
        let cases = [
            (LayerTier::Flow, 0, LocalSlot::Body, 42),
            (LayerTier::PageChrome, 3, LocalSlot::Body, 17),
            (LayerTier::ImmersiveStage, 2, LocalSlot::Scrim, 5),
            (LayerTier::ImmersiveStage, 2, LocalSlot::Body, 33),
            (LayerTier::ImmersiveStage, 2, LocalSlot::Chrome, 120),
            (LayerTier::GlobalIsland, 1, LocalSlot::Body, 12),
            (LayerTier::TransientPopup, 10, LocalSlot::Body, 200),
            (LayerTier::GlobalNotice, 0, LocalSlot::NoticeHost, 15),
            (LayerTier::ModalStack, 4, LocalSlot::Backdrop, 1),
            (LayerTier::ModalStack, 4, LocalSlot::Body, 90),
            (LayerTier::ModalStack, 4, LocalSlot::OwnedPopup, 300),
            (LayerTier::ModalStack, 4, LocalSlot::OwnedHover, 10),
            (LayerTier::ModalStack, 4, LocalSlot::OwnedTooltip, 7),
            (LayerTier::TopMost, 0, LocalSlot::DragProxy, 99),
            (LayerTier::TopMost, 0, LocalSlot::Tooltip, 50),
        ];
        for (tier, generation, slot, offset) in cases {
            let packed = pack_layer_z(tier, generation, slot, offset).expect("valid pack");
            assert!(packed.raw() <= LAYER_Z_BUSINESS_MAX);
            let decoded = decode_layer_z(packed);
            assert_eq!(decoded.tier, tier);
            assert_eq!(decoded.generation, generation);
            assert_eq!(decoded.slot, slot);
            assert_eq!(decoded.local_offset, offset);
        }
    }

    #[test]
    fn pack_layer_z_rejects_overflow_explicitly() {
        assert!(pack_layer_z(LayerTier::Flow, 0, LocalSlot::Body, 1_000).is_err());
        assert!(pack_layer_z(LayerTier::PageChrome, 24, LocalSlot::Body, 0).is_err());
        assert!(pack_layer_z(LayerTier::ImmersiveStage, 0, LocalSlot::Scrim, 64).is_err());
        assert!(pack_layer_z(LayerTier::GlobalNotice, 1, LocalSlot::NoticeHost, 0).is_err());
        assert!(pack_layer_z(LayerTier::GlobalNotice, 0, LocalSlot::NoticeHost, 4_096).is_err());
        assert!(pack_layer_z(LayerTier::ModalStack, 12, LocalSlot::Body, 0).is_err());
        assert!(pack_layer_z(LayerTier::ModalStack, 0, LocalSlot::OwnedTooltip, 128).is_err());
        assert!(pack_layer_z(LayerTier::TopMost, 0, LocalSlot::NoticeHost, 0).is_err());
        assert!(pack_layer_z(LayerTier::TopMost, 0, LocalSlot::DragProxy, 1_024).is_err());
        assert!(pack_layer_z(LayerTier::TopMost, 0, LocalSlot::Tooltip, 2_432).is_err());
    }

    #[test]
    fn tiers_and_sentinels_are_strictly_monotonic() {
        assert_eq!(LayerTier::GlobalNotice.base(), 32_768);
        assert_eq!(LayerTier::GlobalNotice.max(), 36_863);
        assert_eq!(LayerTier::ModalStack.base(), 36_864);
        assert_eq!(LayerTier::ModalStack.max(), 61_439);
        assert_eq!(LayerTier::TopMost.base(), 61_440);
        assert_eq!(LayerTier::TopMost.max(), 64_895);
        for pair in LayerTier::ALL.windows(2) {
            assert!(pair[0].max() < pair[1].base());
            assert_eq!(pair[0].sentinel_upper(), pair[1].base());
        }
        assert_eq!(LayerTier::TopMost.sentinel_upper(), INSPECTOR_Z_BASE);
    }

    #[test]
    fn layer_depth_local_stays_clamped_in_flow_and_allows_negative() {
        assert_eq!(LayerDepth::ZERO.as_i32(), 0);
        assert_eq!(LayerDepth::local(i8::MIN).as_i32(), i32::from(i8::MIN));
        assert_eq!(LayerDepth::local(-1).as_i32(), -1);
        assert_eq!(LayerDepth::local(0).as_i32(), 0);
        assert_eq!(LayerDepth::local(2).as_i32(), 2);
        assert_eq!(LayerDepth::local(i8::MAX).as_i32(), i32::from(i8::MAX));
        assert!(LayerDepth::local(i8::MAX).as_i32() <= i32::from(LayerTier::FLOW_MAX));
        assert!(LayerDepth::local(i8::MAX).as_i32() < i32::from(LayerTier::PAGE_CHROME_BASE));
        assert_eq!(LayerDepth::local(-5).as_u16_clamped(), 0);
    }

    #[test]
    fn layer_depth_tier_aligns_with_pack_layer_z() {
        assert_eq!(
            LayerDepth::tier(LayerTier::Flow, 10).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::Flow, 0, LocalSlot::Body, 10)
                    .expect("valid flow slot")
                    .raw()
            )
        );
        assert_eq!(
            LayerDepth::tier(LayerTier::PageChrome, 2).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::PageChrome, 2, LocalSlot::Body, 0)
                    .expect("valid page chrome slot")
                    .raw()
            )
        );
        assert_eq!(
            LayerDepth::tier(LayerTier::ImmersiveStage, 1).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::ImmersiveStage, 1, LocalSlot::Body, 0)
                    .expect("valid immersive stage slot")
                    .raw()
            )
        );
        assert_eq!(
            LayerDepth::tier(LayerTier::GlobalIsland, 3).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::GlobalIsland, 3, LocalSlot::Body, 0)
                    .expect("valid global island slot")
                    .raw()
            )
        );
        assert_eq!(
            LayerDepth::tier(LayerTier::TransientPopup, 5).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::TransientPopup, 5, LocalSlot::Body, 0)
                    .expect("valid transient popup slot")
                    .raw()
            )
        );
        assert_eq!(
            LayerDepth::tier(LayerTier::GlobalNotice, 4).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::GlobalNotice, 0, LocalSlot::NoticeHost, 4)
                    .expect("valid global notice slot")
                    .raw()
            )
        );
        assert_eq!(
            LayerDepth::tier(LayerTier::ModalStack, 1).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::ModalStack, 1, LocalSlot::Body, 0)
                    .expect("valid modal stack slot")
                    .raw()
            )
        );
        assert_eq!(
            LayerDepth::tier(LayerTier::TopMost, 7).as_i32(),
            i32::from(
                pack_layer_z(LayerTier::TopMost, 0, LocalSlot::DragProxy, 7)
                    .expect("valid topmost slot")
                    .raw()
            )
        );
        assert!(LayerDepth::OUTLINE_NORMAL.as_i32() > 690);
        assert!(LayerDepth::OUTLINE_ELEVATED > LayerDepth::OUTLINE_NORMAL);
        assert!(LayerDepth::OUTLINE_ELEVATED <= LayerDepth::OUTLINE_MAX);
        assert!(LayerDepth::OUTLINE_MAX.as_i32() <= i32::from(LayerTier::FLOW_MAX));
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "LayerDepth::tier slot out of range")]
    fn layer_depth_tier_panics_on_overflow_in_debug() {
        let _ = LayerDepth::tier(
            LayerTier::PageChrome,
            LayerTier::PAGE_CHROME_MAX_GENERATIONS,
        );
    }

    #[test]
    fn layer_depth_from_packed_round_trips() {
        let packed = pack_layer_z(LayerTier::TransientPopup, 4, LocalSlot::Body, 12)
            .expect("valid packed z");
        assert_eq!(LayerDepth::from(packed).as_i32(), i32::from(packed.raw()));
        assert_eq!(
            LayerDepth::from_packed(packed).as_u16_clamped(),
            packed.raw()
        );
    }

    #[test]
    fn decode_layer_z_never_underflows_across_entire_u16_range() {
        // 含哨兵间隙 1_000..=1_023 与顶部保留带 64_896..=65_535，均不得下溢 panic。
        for z in 0..=u16::MAX {
            let decoded = decode_layer_z(PackedZ(z));
            if (1_000..=1_023).contains(&z) {
                assert_eq!(decoded.tier, LayerTier::PageChrome);
                assert_eq!(decoded.generation, 0);
                assert_eq!(decoded.local_offset, 0);
            }
        }
    }

    #[test]
    fn pack_layer_z_rejects_nonzero_topmost_generation_and_enum_decoders_are_total() {
        assert!(pack_layer_z(LayerTier::TopMost, 1, LocalSlot::DragProxy, 0).is_err());
        assert!(pack_layer_z(LayerTier::TopMost, 1, LocalSlot::Tooltip, 0).is_err());

        for v in 0..=u8::MAX {
            assert_eq!(LayerTier::from_u8(v).is_some(), v <= 7);
            assert_eq!(LocalSlot::from_u8(v).is_some(), v <= 9);
            assert_eq!(DismissPolicy::from_u8(v).is_some(), v <= 2);
            assert_eq!(EscapePolicy::from_u8(v).is_some(), v <= 2);
        }
    }
}
