//! Swapchain Damage Ring 局部重绘规划与物理像素脏区协议（ADR-0107）。
//!
//! 负责维护交换链每张图像自上次渲染以来的物理像素脏区历史并集、执行全帧安全回退守卫判定，
//! 以及将物理像素脏区打包为 `PushConstants::scratch_bda5` 的 4×`u16` 紧凑格式供 `cull.comp`
//! 零额外缓冲剔除使用。

use ash::vk;

/// 局部重绘允许的最大脏区面积占比（超过视口面积 40% 时确定性回退全帧 `LOAD_OP_CLEAR`）。
pub const DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO: f32 = 0.40;

/// 物理像素空间半开脏区矩形 `[x0, x1) × [y0, y1)`。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DamageRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl DamageRect {
    /// 空脏区常量。
    pub const EMPTY: Self = Self {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    /// 从半开区间坐标构建物理像素脏区矩形。
    #[inline]
    #[must_use]
    pub const fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// 从左上角坐标与宽高构建物理像素脏区矩形。
    #[inline]
    #[must_use]
    pub const fn from_xywh(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x0: x,
            y0: y,
            x1: x.saturating_add(width),
            y1: y.saturating_add(height),
        }
    }

    /// 矩形是否为空（宽度或高度为 0）。
    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// 矩形宽度（物理像素）。
    #[inline]
    #[must_use]
    pub const fn width(self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }

    /// 矩形高度（物理像素）。
    #[inline]
    #[must_use]
    pub const fn height(self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }

    /// 矩形面积（物理像素数）。
    #[inline]
    #[must_use]
    pub const fn area(self) -> u64 {
        (self.width() as u64).saturating_mul(self.height() as u64)
    }

    /// 计算与另一个脏区矩形的最小外包并集；若任一方为空则返回另一方。
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let x0 = if self.x0 < other.x0 {
            self.x0
        } else {
            other.x0
        };
        let y0 = if self.y0 < other.y0 {
            self.y0
        } else {
            other.y0
        };
        let x1 = if self.x1 > other.x1 {
            self.x1
        } else {
            other.x1
        };
        let y1 = if self.y1 > other.y1 {
            self.y1
        } else {
            other.y1
        };
        Self { x0, y0, x1, y1 }
    }

    /// 计算与视口尺寸 `(width, height)` 的交集。
    #[inline]
    #[must_use]
    pub const fn clamp_to_extent(self, width: u32, height: u32) -> Self {
        if self.is_empty() || width == 0 || height == 0 {
            return Self::EMPTY;
        }
        let x0 = if self.x0 < width { self.x0 } else { width };
        let y0 = if self.y0 < height { self.y0 } else { height };
        let x1 = if self.x1 < width { self.x1 } else { width };
        let y1 = if self.y1 < height { self.y1 } else { height };
        if x1 <= x0 || y1 <= y0 {
            Self::EMPTY
        } else {
            Self { x0, y0, x1, y1 }
        }
    }

    /// 判断脏区面积是否严格超过视口面积的指定占比（默认 40%）。
    #[inline]
    #[must_use]
    pub fn exceeds_area_ratio(self, width: u32, height: u32, max_ratio: f32) -> bool {
        let viewport_area = (width as u64).saturating_mul(height as u64);
        if viewport_area == 0 {
            return true;
        }
        let clamped_ratio = if max_ratio.is_finite() {
            max_ratio.clamp(0.0, 1.0)
        } else {
            DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO
        };
        let damage_area = self.area() as f64;
        damage_area > (viewport_area as f64) * f64::from(clamped_ratio)
    }

    /// 转换为 Vulkan `vk::Rect2D`。
    #[inline]
    pub fn to_vk_rect2d(self) -> vk::Rect2D {
        vk::Rect2D {
            offset: vk::Offset2D {
                x: i32::try_from(self.x0).unwrap_or(i32::MAX),
                y: i32::try_from(self.y0).unwrap_or(i32::MAX),
            },
            extent: vk::Extent2D {
                width: self.width(),
                height: self.height(),
            },
        }
    }

    /// 转换为 `VK_KHR_incremental_present` 使用的 `vk::RectLayerKHR`。
    #[inline]
    pub fn to_vk_rect_layer(self) -> vk::RectLayerKHR {
        vk::RectLayerKHR {
            offset: vk::Offset2D {
                x: i32::try_from(self.x0).unwrap_or(i32::MAX),
                y: i32::try_from(self.y0).unwrap_or(i32::MAX),
            },
            extent: vk::Extent2D {
                width: self.width(),
                height: self.height(),
            },
            layer: 0,
        }
    }

    /// 将非空脏区打包为 4×`u16` 小端 `u64` 供 `cull.comp` 经 `PushConstants::scratch_bda5` 读取。
    ///
    /// 布局：`x0 | (y0 << 16) | (x1 << 32) | (y1 << 48)`。
    /// 非空脏区必满足 `x1 >= 1 && y1 >= 1`，因此返回值恒非零；`0` 保留表示“禁用脏区剔除”。
    /// 若脏区为空或任一坐标超出 `u16::MAX`，返回 `None`。
    #[inline]
    #[must_use]
    pub fn pack_u64(self) -> Option<u64> {
        if self.is_empty() {
            return None;
        }
        let x0 = u16::try_from(self.x0).ok()?;
        let y0 = u16::try_from(self.y0).ok()?;
        let x1 = u16::try_from(self.x1).ok()?;
        let y1 = u16::try_from(self.y1).ok()?;
        let packed =
            u64::from(x0) | (u64::from(y0) << 16) | (u64::from(x1) << 32) | (u64::from(y1) << 48);
        (packed != 0).then_some(packed)
    }

    /// 从 `PushConstants::scratch_bda5` 编码字解包物理像素脏区；`0` 或空矩形返回 `None`。
    #[inline]
    #[must_use]
    pub const fn unpack_u64(packed: u64) -> Option<Self> {
        if packed == 0 {
            return None;
        }
        let x0 = (packed & 0xFFFF) as u32;
        let y0 = ((packed >> 16) & 0xFFFF) as u32;
        let x1 = ((packed >> 32) & 0xFFFF) as u32;
        let y1 = ((packed >> 48) & 0xFFFF) as u32;
        let rect = Self { x0, y0, x1, y1 };
        if rect.is_empty() { None } else { Some(rect) }
    }
}

/// 触发全帧 `AttachmentLoadOp::CLEAR` 安全回退的具体原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FullRedrawReason {
    /// 目标图像为首帧或从未完整渲染过，必须以 `UNDEFINED + CLEAR` 初始化。
    UnrenderedTarget,
    /// 窗口或渲染目标尺寸发生变化（缩放或交换链重建）。
    ExtentChanged,
    /// 本帧为全量场景上传（`SceneDiff::Whole`、版本号变更或缓冲池扩容）。
    SceneDiffWhole,
    /// 相机参数（位置、缩放、视口或 DPI）发生变化。
    CameraChanged,
    /// 主题 LUT 或清屏颜色发生变化。
    ThemeChanged,
    /// 已分配外部 Bindless 纹理槽位发生原位换绑，图元字节未变但采样像素已更新。
    ExternalTextureRebound,
    /// 存在活跃的毛玻璃 `BackdropRequest`（跨像素模糊不可局部裁剪）。
    BackdropActive,
    /// 存在活跃的自定义离屏 3D 视口 Pass。
    CustomViewportActive,
    /// 存在独立的 `PassLayer::Canvas` 前导 Pass。
    CanvasLayerActive,
    /// 处于离屏 Alpha 擦除羽化通道。
    AlphaEraseActive,
    /// 当前 WSI 后端无法保证交换链图像历史内容保真。
    WsiNoPreserve,
    /// 调用方未提供局部脏区（显式请求全帧渲染）或环内标记了全帧失效。
    FullDamageRequested,
    /// 裁剪至视口后的合并脏区为空。
    EmptyDamage,
    /// 合并后脏区面积超过视口面积阈值（默认 40%）。
    AreaThresholdExceeded,
    /// 脏区坐标超出 `u16::MAX`（65535px）无法编码进 `scratch_bda5`。
    CoordinatesOutOfRange,
}

/// 局部重绘安全回退守卫输入集合。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PartialRedrawGuards {
    pub scene_diff_whole: bool,
    pub camera_changed: bool,
    pub theme_changed: bool,
    pub external_texture_rebound: bool,
    pub backdrop_active: bool,
    pub custom_viewport_active: bool,
    pub canvas_layer_active: bool,
    pub alpha_erase_active: bool,
    pub wsi_preserves_contents: bool,
}

impl PartialRedrawGuards {
    /// 检查是否存在命中全帧回退的场景级守卫（不含目标历史与面积阈值）。
    #[must_use]
    pub const fn first_blocking_reason(self) -> Option<FullRedrawReason> {
        if !self.wsi_preserves_contents {
            return Some(FullRedrawReason::WsiNoPreserve);
        }
        if self.scene_diff_whole {
            return Some(FullRedrawReason::SceneDiffWhole);
        }
        if self.camera_changed {
            return Some(FullRedrawReason::CameraChanged);
        }
        if self.theme_changed {
            return Some(FullRedrawReason::ThemeChanged);
        }
        if self.external_texture_rebound {
            return Some(FullRedrawReason::ExternalTextureRebound);
        }
        if self.backdrop_active {
            return Some(FullRedrawReason::BackdropActive);
        }
        if self.custom_viewport_active {
            return Some(FullRedrawReason::CustomViewportActive);
        }
        if self.canvas_layer_active {
            return Some(FullRedrawReason::CanvasLayerActive);
        }
        if self.alpha_erase_active {
            return Some(FullRedrawReason::AlphaEraseActive);
        }
        None
    }

    /// 命中该组守卫时，除当前图像外其余交换链图像是否也必须失效为全帧。
    #[must_use]
    pub const fn invalidates_all_swapchain_images(self) -> bool {
        self.scene_diff_whole
            || self.camera_changed
            || self.theme_changed
            || self.external_texture_rebound
            || self.backdrop_active
            || self.custom_viewport_active
            || self.canvas_layer_active
            || self.alpha_erase_active
    }
}

/// 单帧渲染通道的执行计划：局部重绘或确定性全帧回退。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PartialRedrawPlan {
    /// 执行局部重绘：`LOAD_OP_LOAD` + `cmd_clear_attachments(COLOR | DEPTH, damage)` + `scissor`。
    Partial {
        damage: DamageRect,
        initial_layout: vk::ImageLayout,
    },
    /// 回退全帧重绘：`LOAD_OP_CLEAR` + 全视口渲染。
    Full {
        initial_layout: vk::ImageLayout,
        reason: FullRedrawReason,
    },
}

/// 评估单张目标图像的局部重绘资格（供离屏目标与交换链图像共用）。
#[must_use]
pub fn evaluate_partial_redraw_plan(
    target_rendered: bool,
    extent: (u32, u32),
    previous_extent: Option<(u32, u32)>,
    damage: Option<DamageRect>,
    guards: PartialRedrawGuards,
    preserved_layout: vk::ImageLayout,
    max_area_ratio: f32,
) -> PartialRedrawPlan {
    if !target_rendered {
        return PartialRedrawPlan::Full {
            initial_layout: vk::ImageLayout::UNDEFINED,
            reason: FullRedrawReason::UnrenderedTarget,
        };
    }
    if previous_extent.is_some_and(|prev| prev != extent) || extent.0 == 0 || extent.1 == 0 {
        return PartialRedrawPlan::Full {
            initial_layout: vk::ImageLayout::UNDEFINED,
            reason: FullRedrawReason::ExtentChanged,
        };
    }
    if let Some(reason) = guards.first_blocking_reason() {
        return PartialRedrawPlan::Full {
            initial_layout: vk::ImageLayout::UNDEFINED,
            reason,
        };
    }
    let Some(raw_damage) = damage else {
        return PartialRedrawPlan::Full {
            initial_layout: vk::ImageLayout::UNDEFINED,
            reason: FullRedrawReason::FullDamageRequested,
        };
    };
    let clamped = raw_damage.clamp_to_extent(extent.0, extent.1);
    if clamped.is_empty() {
        return PartialRedrawPlan::Full {
            initial_layout: vk::ImageLayout::UNDEFINED,
            reason: FullRedrawReason::EmptyDamage,
        };
    }
    if clamped.exceeds_area_ratio(extent.0, extent.1, max_area_ratio) {
        return PartialRedrawPlan::Full {
            initial_layout: vk::ImageLayout::UNDEFINED,
            reason: FullRedrawReason::AreaThresholdExceeded,
        };
    }
    if clamped.pack_u64().is_none() {
        return PartialRedrawPlan::Full {
            initial_layout: vk::ImageLayout::UNDEFINED,
            reason: FullRedrawReason::CoordinatesOutOfRange,
        };
    }
    PartialRedrawPlan::Partial {
        damage: clamped,
        initial_layout: preserved_layout,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct ImageDamageSlot {
    rendered: bool,
    pending_damage: Option<DamageRect>,
    force_full: bool,
}

impl Default for ImageDamageSlot {
    fn default() -> Self {
        Self {
            rendered: false,
            pending_damage: None,
            force_full: true,
        }
    }
}

/// 交换链每图脏区历史环（Swapchain Per-Image Damage Ring）。
///
/// 在双/三缓冲轮转下，每张交换链图像自上次被渲染后可能错过了 1~2 帧的局部改动；
/// 本结构按图像索引累积所有错过的帧脏区并集，并在首帧、重建、缩放或全帧回退时
/// 确定性切回 `VK_IMAGE_LAYOUT_UNDEFINED + AttachmentLoadOp::CLEAR`。
#[derive(Clone, Debug)]
pub struct SwapchainDamageRing {
    slots: Vec<ImageDamageSlot>,
    extent: (u32, u32),
    max_area_ratio: f32,
}

impl SwapchainDamageRing {
    /// 创建对应 `image_count` 张交换链图像的初始脏区环（所有图像初始均为未渲染态）。
    #[must_use]
    pub fn new(image_count: usize, extent: (u32, u32)) -> Self {
        Self {
            slots: vec![ImageDamageSlot::default(); image_count],
            extent,
            max_area_ratio: DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO,
        }
    }

    /// 重置脏区环（用于交换链重建或尺寸变化），将所有图像恢复为未渲染态。
    pub fn reset(&mut self, image_count: usize, extent: (u32, u32)) {
        self.slots.clear();
        self.slots.resize(image_count, ImageDamageSlot::default());
        self.extent = extent;
    }

    /// 设置局部重绘面积回退阈值（默认 `0.40`）。
    pub fn set_max_area_ratio(&mut self, ratio: f32) {
        self.max_area_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO
        };
    }

    /// 读取当前局部重绘面积回退阈值（默认 `0.40`）。
    #[must_use]
    pub const fn max_area_ratio(&self) -> f32 {
        self.max_area_ratio
    }

    /// 当前追踪的交换链图像数量。
    #[must_use]
    pub fn image_count(&self) -> usize {
        self.slots.len()
    }

    /// 当前环对应的交换链物理像素尺寸。
    #[must_use]
    pub const fn extent(&self) -> (u32, u32) {
        self.extent
    }

    /// 查询指定交换链图像是否至少完整渲染过一次。
    #[must_use]
    pub fn is_image_rendered(&self, image_index: u32) -> bool {
        self.slots
            .get(image_index as usize)
            .is_some_and(|slot| slot.rendered)
    }

    /// 将所有交换链图像标记为需要全帧重绘（保留 `rendered` 标记不变）。
    pub fn invalidate_all(&mut self) {
        for slot in &mut self.slots {
            slot.force_full = true;
            slot.pending_damage = None;
        }
    }

    /// 记录本帧产生的物理像素脏区到环内所有图像的历史并集。
    ///
    /// 若 `frame_damage` 为 `None`（本帧为全帧更新），则将全部图像标记为需要全帧重绘。
    pub fn record_frame_damage(&mut self, frame_damage: Option<DamageRect>) {
        match frame_damage {
            None => self.invalidate_all(),
            Some(rect) => {
                if rect.is_empty() {
                    return;
                }
                for slot in &mut self.slots {
                    if !slot.force_full {
                        slot.pending_damage = Some(match slot.pending_damage {
                            Some(existing) => existing.union(rect),
                            None => rect,
                        });
                    }
                }
            }
        }
    }

    /// 为本次获取的 `image_index` 解析局部或全帧渲染计划。
    ///
    /// 调用方应先调用 [`Self::record_frame_damage`] 将本帧脏区并入环中，再调用本方法；
    /// 渲染提交成功后调用 [`Self::commit_rendered`] 清除该图像已消费的脏区历史。
    #[must_use]
    pub fn plan_image_render(
        &mut self,
        image_index: u32,
        extent: (u32, u32),
        guards: PartialRedrawGuards,
    ) -> PartialRedrawPlan {
        if extent != self.extent {
            let count = self.slots.len();
            self.reset(count, extent);
            return PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::ExtentChanged,
            };
        }
        if guards.invalidates_all_swapchain_images() {
            self.invalidate_all();
        }
        let Some(slot) = self.slots.get(image_index as usize).copied() else {
            return PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::UnrenderedTarget,
            };
        };
        let effective_damage = if slot.force_full {
            None
        } else {
            slot.pending_damage
        };
        evaluate_partial_redraw_plan(
            slot.rendered,
            extent,
            Some(self.extent),
            effective_damage,
            guards,
            vk::ImageLayout::PRESENT_SRC_KHR,
            self.max_area_ratio,
        )
    }

    /// 标记指定交换链图像已完成渲染并消费其累积脏区历史。
    pub fn commit_rendered(&mut self, image_index: u32) {
        if let Some(slot) = self.slots.get_mut(image_index as usize) {
            slot.rendered = true;
            slot.pending_damage = None;
            slot.force_full = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_rect_pack_unpack_roundtrip_and_bit_layout() {
        let rect = DamageRect::new(12, 34, 567, 890);
        let packed = rect.pack_u64().expect("non-empty rect within u16 packs");
        assert_eq!(packed & 0xFFFF, 12);
        assert_eq!((packed >> 16) & 0xFFFF, 34);
        assert_eq!((packed >> 32) & 0xFFFF, 567);
        assert_eq!((packed >> 48) & 0xFFFF, 890);
        assert_eq!(DamageRect::unpack_u64(packed), Some(rect));
    }

    #[test]
    fn damage_rect_pack_rejects_empty_and_out_of_u16_range() {
        assert_eq!(DamageRect::EMPTY.pack_u64(), None);
        assert_eq!(DamageRect::new(10, 10, 10, 20).pack_u64(), None);
        assert_eq!(DamageRect::new(0, 0, 70_000, 100).pack_u64(), None);
        assert_eq!(DamageRect::unpack_u64(0), None);
    }

    #[test]
    fn triple_buffered_ring_initializes_all_images_full_then_merges_damage_history() {
        let mut ring = SwapchainDamageRing::new(3, (1000, 1000));
        let ok_guards = PartialRedrawGuards {
            wsi_preserves_contents: true,
            ..Default::default()
        };

        // 首轮 3 张未渲染图像均必须走 UNDEFINED + Full 初始化。
        for (idx, dmg) in [
            (0u32, DamageRect::from_xywh(10, 10, 40, 40)),
            (1u32, DamageRect::from_xywh(20, 20, 40, 40)),
            (2u32, DamageRect::from_xywh(30, 30, 40, 40)),
        ] {
            ring.record_frame_damage(Some(dmg));
            let plan = ring.plan_image_render(idx, (1000, 1000), ok_guards);
            assert_eq!(
                plan,
                PartialRedrawPlan::Full {
                    initial_layout: vk::ImageLayout::UNDEFINED,
                    reason: FullRedrawReason::UnrenderedTarget,
                }
            );
            ring.commit_rendered(idx);
            assert!(ring.is_image_rendered(idx));
        }

        // 第 4 帧轮回图像 0：应合并第 2、3、4 帧的脏区并集，且起始布局为 PRESENT_SRC_KHR。
        ring.record_frame_damage(Some(DamageRect::from_xywh(40, 40, 40, 40)));
        let plan0 = ring.plan_image_render(0, (1000, 1000), ok_guards);
        assert_eq!(
            plan0,
            PartialRedrawPlan::Partial {
                damage: DamageRect::new(20, 20, 80, 80),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );
        ring.commit_rendered(0);

        // 第 5 帧轮回图像 1：应合并第 3、4、5 帧的脏区并集。
        ring.record_frame_damage(Some(DamageRect::from_xywh(100, 100, 20, 20)));
        let plan1 = ring.plan_image_render(1, (1000, 1000), ok_guards);
        assert_eq!(
            plan1,
            PartialRedrawPlan::Partial {
                damage: DamageRect::new(30, 30, 120, 120),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );
    }

    #[test]
    fn full_redraw_guards_trigger_deterministically() {
        let base_guards = PartialRedrawGuards {
            wsi_preserves_contents: true,
            ..Default::default()
        };
        let small = Some(DamageRect::from_xywh(10, 10, 50, 50));

        // 超过 40% 面积阈值回退。
        let over_40 = Some(DamageRect::from_xywh(0, 0, 650, 650)); // 42.25% of 1000x1000
        assert_eq!(
            evaluate_partial_redraw_plan(
                true,
                (1000, 1000),
                Some((1000, 1000)),
                over_40,
                base_guards,
                vk::ImageLayout::PRESENT_SRC_KHR,
                DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO,
            ),
            PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::AreaThresholdExceeded,
            }
        );

        // 恰好 40% 仍允许局部重绘。
        let exact_40 = Some(DamageRect::from_xywh(0, 0, 400, 1000));
        assert_eq!(
            evaluate_partial_redraw_plan(
                true,
                (1000, 1000),
                Some((1000, 1000)),
                exact_40,
                base_guards,
                vk::ImageLayout::PRESENT_SRC_KHR,
                DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO,
            ),
            PartialRedrawPlan::Partial {
                damage: DamageRect::new(0, 0, 400, 1000),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );

        // Backdrop、CustomViewport、SceneDiffWhole、Camera、Theme、WSI 守卫均确定性回退。
        let cases = [
            (
                PartialRedrawGuards {
                    wsi_preserves_contents: false,
                    ..base_guards
                },
                FullRedrawReason::WsiNoPreserve,
            ),
            (
                PartialRedrawGuards {
                    scene_diff_whole: true,
                    ..base_guards
                },
                FullRedrawReason::SceneDiffWhole,
            ),
            (
                PartialRedrawGuards {
                    camera_changed: true,
                    ..base_guards
                },
                FullRedrawReason::CameraChanged,
            ),
            (
                PartialRedrawGuards {
                    theme_changed: true,
                    ..base_guards
                },
                FullRedrawReason::ThemeChanged,
            ),
            (
                PartialRedrawGuards {
                    backdrop_active: true,
                    ..base_guards
                },
                FullRedrawReason::BackdropActive,
            ),
            (
                PartialRedrawGuards {
                    custom_viewport_active: true,
                    ..base_guards
                },
                FullRedrawReason::CustomViewportActive,
            ),
        ];
        for (guards, expected_reason) in cases {
            assert_eq!(
                evaluate_partial_redraw_plan(
                    true,
                    (1000, 1000),
                    Some((1000, 1000)),
                    small,
                    guards,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO,
                ),
                PartialRedrawPlan::Full {
                    initial_layout: vk::ImageLayout::UNDEFINED,
                    reason: expected_reason,
                }
            );
        }
    }

    #[test]
    fn scene_wide_guard_invalidates_all_other_images_in_ring() {
        let mut ring = SwapchainDamageRing::new(2, (800, 600));
        let ok_guards = PartialRedrawGuards {
            wsi_preserves_contents: true,
            ..Default::default()
        };
        for idx in 0..2 {
            ring.record_frame_damage(None);
            let _ = ring.plan_image_render(idx, (800, 600), ok_guards);
            ring.commit_rendered(idx);
        }

        // 图像 0 在本帧遇到主题变化，不仅图像 0 回退全帧，图像 1 下帧也必须回退全帧。
        let theme_guards = PartialRedrawGuards {
            theme_changed: true,
            ..ok_guards
        };
        ring.record_frame_damage(Some(DamageRect::from_xywh(10, 10, 30, 30)));
        assert_eq!(
            ring.plan_image_render(0, (800, 600), theme_guards),
            PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::ThemeChanged,
            }
        );
        ring.commit_rendered(0);

        ring.record_frame_damage(Some(DamageRect::from_xywh(10, 10, 30, 30)));
        assert_eq!(
            ring.plan_image_render(1, (800, 600), ok_guards),
            PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::FullDamageRequested,
            }
        );
    }

    #[test]
    fn partial_redraw_external_texture_rebound_forces_full_redraw_and_invalidates_swapchain_ring() {
        let base_guards = PartialRedrawGuards {
            wsi_preserves_contents: true,
            ..Default::default()
        };
        assert!(!base_guards.invalidates_all_swapchain_images());

        let rebound_guards = PartialRedrawGuards {
            external_texture_rebound: true,
            ..base_guards
        };
        assert_eq!(
            rebound_guards.first_blocking_reason(),
            Some(FullRedrawReason::ExternalTextureRebound)
        );
        assert!(rebound_guards.invalidates_all_swapchain_images());

        // 即使局部脏区仅 1x1 像素或无图元变化（None），原位换绑仍必须强制回退全帧重绘。
        let tiny_damage = Some(DamageRect::from_xywh(12, 12, 1, 1));
        for damage in [tiny_damage, None] {
            assert_eq!(
                evaluate_partial_redraw_plan(
                    true,
                    (1920, 1080),
                    Some((1920, 1080)),
                    damage,
                    rebound_guards,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO,
                ),
                PartialRedrawPlan::Full {
                    initial_layout: vk::ImageLayout::UNDEFINED,
                    reason: FullRedrawReason::ExternalTextureRebound,
                }
            );
        }

        // 在三缓冲交换链环中，图像 0 命中 ExternalTextureRebound 后，其余全部图像也必须失效回退全帧。
        let mut ring = SwapchainDamageRing::new(3, (1280, 720));
        for idx in 0..3 {
            ring.record_frame_damage(None);
            let _ = ring.plan_image_render(idx, (1280, 720), base_guards);
            ring.commit_rendered(idx);
        }

        ring.record_frame_damage(tiny_damage);
        assert_eq!(
            ring.plan_image_render(0, (1280, 720), rebound_guards),
            PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::ExternalTextureRebound,
            }
        );
        ring.commit_rendered(0);

        for idx in [1u32, 2u32] {
            ring.record_frame_damage(tiny_damage);
            assert_eq!(
                ring.plan_image_render(idx, (1280, 720), base_guards),
                PartialRedrawPlan::Full {
                    initial_layout: vk::ImageLayout::UNDEFINED,
                    reason: FullRedrawReason::FullDamageRequested,
                }
            );
            ring.commit_rendered(idx);
        }

        // 全部交换链图像刷新完毕后，下帧极小脏区重新恢复局部重绘。
        ring.record_frame_damage(tiny_damage);
        assert_eq!(
            ring.plan_image_render(0, (1280, 720), base_guards),
            PartialRedrawPlan::Partial {
                damage: DamageRect::from_xywh(12, 12, 1, 1),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );
    }
}
