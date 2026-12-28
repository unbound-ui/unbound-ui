use ash::vk;

pub const DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO: f32 = 0.40;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DamageRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl DamageRect {
    pub const EMPTY: Self = Self {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    #[inline]
    #[must_use]
    pub const fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Self {
        Self { x0, y0, x1, y1 }
    }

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

    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    #[inline]
    #[must_use]
    pub const fn width(self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }

    #[inline]
    #[must_use]
    pub const fn height(self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }

    #[inline]
    #[must_use]
    pub const fn area(self) -> u64 {
        (self.width() as u64).saturating_mul(self.height() as u64)
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FullRedrawReason {
    UnrenderedTarget,
    ExtentChanged,
    SceneDiffWhole,
    CameraChanged,
    ThemeChanged,
    ExternalTextureRebound,
    BackdropActive,
    CustomViewportActive,
    CanvasLayerActive,
    AlphaEraseActive,
    WsiNoPreserve,
    FullDamageRequested,
    EmptyDamage,
    AreaThresholdExceeded,
    CoordinatesOutOfRange,
}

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PartialRedrawPlan {
    Partial {
        damage: DamageRect,
        initial_layout: vk::ImageLayout,
    },
    Full {
        initial_layout: vk::ImageLayout,
        reason: FullRedrawReason,
    },
}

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

#[derive(Clone, Debug)]
pub struct SwapchainDamageRing {
    slots: Vec<ImageDamageSlot>,
    extent: (u32, u32),
    max_area_ratio: f32,
}

impl SwapchainDamageRing {
    #[must_use]
    pub fn new(image_count: usize, extent: (u32, u32)) -> Self {
        Self {
            slots: vec![ImageDamageSlot::default(); image_count],
            extent,
            max_area_ratio: DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO,
        }
    }

    pub fn reset(&mut self, image_count: usize, extent: (u32, u32)) {
        self.slots.clear();
        self.slots.resize(image_count, ImageDamageSlot::default());
        self.extent = extent;
    }

    pub fn set_max_area_ratio(&mut self, ratio: f32) {
        self.max_area_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO
        };
    }

    #[must_use]
    pub const fn max_area_ratio(&self) -> f32 {
        self.max_area_ratio
    }

    #[must_use]
    pub fn image_count(&self) -> usize {
        self.slots.len()
    }

    #[must_use]
    pub const fn extent(&self) -> (u32, u32) {
        self.extent
    }

    #[must_use]
    pub fn is_image_rendered(&self, image_index: u32) -> bool {
        self.slots
            .get(image_index as usize)
            .is_some_and(|slot| slot.rendered)
    }

    pub fn invalidate_all(&mut self) {
        for slot in &mut self.slots {
            slot.force_full = true;
            slot.pending_damage = None;
        }
    }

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

        let over_40 = Some(DamageRect::from_xywh(0, 0, 650, 650));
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

        ring.record_frame_damage(tiny_damage);
        assert_eq!(
            ring.plan_image_render(0, (1280, 720), base_guards),
            PartialRedrawPlan::Partial {
                damage: DamageRect::from_xywh(12, 12, 1, 1),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );
    }

    #[test]
    fn inactive_backdrop_guard_preserves_partial_redraw_and_recovers_after_backdrop_deactivates() {
        let mut ring = SwapchainDamageRing::new(2, (1280, 720));
        let inactive_guards = PartialRedrawGuards {
            wsi_preserves_contents: true,
            backdrop_active: false,
            ..Default::default()
        };
        let active_guards = PartialRedrawGuards {
            backdrop_active: true,
            ..inactive_guards
        };
        let small = Some(DamageRect::from_xywh(10, 10, 40, 40));

        for idx in 0..2u32 {
            ring.record_frame_damage(small);
            assert!(matches!(
                ring.plan_image_render(idx, (1280, 720), inactive_guards),
                PartialRedrawPlan::Full {
                    reason: FullRedrawReason::UnrenderedTarget,
                    ..
                }
            ));
            ring.commit_rendered(idx);
        }

        ring.record_frame_damage(small);
        assert_eq!(
            ring.plan_image_render(0, (1280, 720), inactive_guards),
            PartialRedrawPlan::Partial {
                damage: DamageRect::from_xywh(10, 10, 40, 40),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );
        ring.commit_rendered(0);

        ring.record_frame_damage(small);
        assert_eq!(
            ring.plan_image_render(1, (1280, 720), active_guards),
            PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::BackdropActive,
            }
        );
        ring.commit_rendered(1);

        ring.record_frame_damage(small);
        assert_eq!(
            ring.plan_image_render(0, (1280, 720), inactive_guards),
            PartialRedrawPlan::Full {
                initial_layout: vk::ImageLayout::UNDEFINED,
                reason: FullRedrawReason::FullDamageRequested,
            }
        );
        ring.commit_rendered(0);

        ring.record_frame_damage(small);
        assert_eq!(
            ring.plan_image_render(1, (1280, 720), inactive_guards),
            PartialRedrawPlan::Partial {
                damage: DamageRect::from_xywh(10, 10, 40, 40),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );
        ring.commit_rendered(1);

        ring.record_frame_damage(small);
        assert_eq!(
            ring.plan_image_render(0, (1280, 720), inactive_guards),
            PartialRedrawPlan::Partial {
                damage: DamageRect::from_xywh(10, 10, 40, 40),
                initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            }
        );
    }
}
