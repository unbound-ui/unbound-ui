use std::collections::VecDeque;

use rustc_hash::FxHashMap;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TextureFormat {
    Rgba8,
    Rgba16f,
    R8,
}

impl TextureFormat {
    #[must_use]
    pub const fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Rgba8 | Self::Rgba16f => 4,
            Self::R8 => 1,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextureDesc {
    pub width: u32,
    pub height: u32,
    pub format: TextureFormat,
    pub samples: u32,
}

impl TextureDesc {
    #[must_use]
    pub const fn new(width: u32, height: u32, format: TextureFormat) -> Self {
        Self {
            width,
            height,
            format,
            samples: 1,
        }
    }

    #[must_use]
    pub const fn byte_size(self) -> u64 {
        (self.width as u64)
            .saturating_mul(self.height as u64)
            .saturating_mul(self.format.bytes_per_pixel() as u64)
    }

    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0 && self.samples > 0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PooledTexture {
    pub slot: u32,
    pub desc: TextureDesc,
}

#[derive(Debug, Default)]
pub struct OffscreenPool {
    slots: Vec<Option<TextureDesc>>,
    free: VecDeque<u32>,
    live: FxHashMap<u32, TextureDesc>,
    live_by_desc: FxHashMap<TextureDesc, u32>,
    reuses: u64,
    rebinds: u64,
    creations: u64,
    bytes: u64,
}

impl OffscreenPool {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn acquire(&mut self, desc: TextureDesc) -> PooledTexture {
        if let Some(&slot) = self.live_by_desc.get(&desc) {
            self.reuses += 1;
            return PooledTexture { slot, desc };
        }
        if let Some(pos) = self
            .free
            .iter()
            .position(|&slot| self.slots[slot as usize] == Some(desc))
        {
            let slot = self.free.remove(pos).unwrap_or_default();
            self.reuses += 1;
            self.live.insert(slot, desc);
            self.live_by_desc.insert(desc, slot);
            return PooledTexture { slot, desc };
        }
        let slot = match self.free.pop_front() {
            Some(slot) => {
                let previous = self.slots[slot as usize];
                self.rebinds += 1;
                self.bytes = self
                    .bytes
                    .saturating_sub(previous.map_or(0, TextureDesc::byte_size));
                self.slots[slot as usize] = Some(desc);
                self.bytes = self.bytes.saturating_add(desc.byte_size());
                self.live.insert(slot, desc);
                self.live_by_desc.insert(desc, slot);
                slot
            }
            None => {
                let slot = self.slots.len() as u32;
                self.slots.push(Some(desc));
                self.live.insert(slot, desc);
                self.live_by_desc.insert(desc, slot);
                self.creations += 1;
                self.bytes = self.bytes.saturating_add(desc.byte_size());
                slot
            }
        };
        PooledTexture { slot, desc }
    }

    pub fn release(&mut self, texture: PooledTexture) {
        if let Some(desc) = self.live.remove(&texture.slot) {
            self.live_by_desc.remove(&desc);
            self.free.push_back(texture.slot);
        }
    }

    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    #[must_use]
    pub fn live_count(&self) -> usize {
        self.live.len()
    }

    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    #[must_use]
    pub const fn reuse_count(&self) -> u64 {
        self.reuses
    }

    #[must_use]
    pub const fn creation_count(&self) -> u64 {
        self.creations
    }

    #[must_use]
    pub const fn rebind_count(&self) -> u64 {
        self.rebinds
    }

    #[must_use]
    pub fn slot_desc(&self, slot: u32) -> Option<TextureDesc> {
        self.slots.get(slot as usize).copied().flatten()
    }
}

const MAX_GAUSSIAN_RADIUS: u32 = 4096;

#[must_use]
pub fn gaussian_kernel(radius: u32) -> Vec<f32> {
    if radius == 0 {
        return vec![1.0];
    }
    let clamped_radius = radius.min(MAX_GAUSSIAN_RADIUS);
    let sigma = f64::from(clamped_radius) / 3.0;
    let inv_two_sigma_sq = 1.0 / (2.0 * sigma * sigma);
    let r = clamped_radius as usize;
    let size = r * 2 + 1;
    let mut kernel = vec![0.0f32; size];

    kernel[r] = 1.0;
    let mut sum = 1.0f64;
    for d in 1..=r {
        let x = d as f64;
        let value = (-(x * x) * inv_two_sigma_sq).exp();
        let w = value as f32;
        kernel[r - d] = w;
        kernel[r + d] = w;
        sum += 2.0 * value;
    }

    let inv_sum = 1.0 / sum;
    kernel[r] = (f64::from(kernel[r]) * inv_sum) as f32;
    for d in 1..=r {
        let normalized = (f64::from(kernel[r + d]) * inv_sum) as f32;
        kernel[r - d] = normalized;
        kernel[r + d] = normalized;
    }
    kernel
}

#[must_use]
pub fn box_blur_passes(radius: u32) -> u32 {
    if radius == 0 {
        return 0;
    }
    radius.ilog2().max(1)
}

#[must_use]
pub fn kernel_weight(kernel: &[f32]) -> f32 {
    kernel.iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_reuses_a_target_with_the_same_description() {
        let mut pool = OffscreenPool::new();
        let desc = TextureDesc::new(512, 512, TextureFormat::Rgba16f);
        let first = pool.acquire(desc);
        let second = pool.acquire(desc);
        assert_eq!(first.slot, second.slot);
        assert_eq!(pool.creation_count(), 1);
        assert_eq!(pool.reuse_count(), 1);
    }

    #[test]
    fn a_different_description_gets_its_own_slot() {
        let mut pool = OffscreenPool::new();
        let a = pool.acquire(TextureDesc::new(512, 512, TextureFormat::Rgba16f));
        let b = pool.acquire(TextureDesc::new(512, 512, TextureFormat::Rgba8));
        assert_ne!(a.slot, b.slot);
        assert_eq!(pool.creation_count(), 2);
    }

    #[test]
    fn a_released_slot_is_reused_for_the_next_request() {
        let mut pool = OffscreenPool::new();
        let desc = TextureDesc::new(64, 64, TextureFormat::Rgba8);
        let first = pool.acquire(desc);
        pool.release(first);
        let second = pool.acquire(TextureDesc::new(128, 128, TextureFormat::Rgba8));
        assert_eq!(second.slot, first.slot, "the freed slot must be reused");
        assert_eq!(pool.creation_count(), 1, "no new allocation is needed");
    }

    #[test]
    fn the_pool_accounts_for_its_memory() {
        let mut pool = OffscreenPool::new();
        pool.acquire(TextureDesc::new(64, 64, TextureFormat::Rgba16f));
        assert_eq!(pool.bytes(), 64 * 64 * 4);
        pool.acquire(TextureDesc::new(64, 64, TextureFormat::R8));
        assert_eq!(pool.bytes(), 64 * 64 * 4 + 64 * 64);
    }

    #[test]
    fn a_steady_state_frame_allocates_nothing() {
        let mut pool = OffscreenPool::new();
        let desc = TextureDesc::new(256, 256, TextureFormat::Rgba16f);
        for _ in 0..10 {
            let texture = pool.acquire(desc);
            pool.release(texture);
        }
        assert_eq!(pool.creation_count(), 1);
        assert_eq!(pool.reuse_count(), 9);
    }

    #[test]
    fn out_of_order_release_and_reacquire_prefers_exact_free_match() {
        let mut pool = OffscreenPool::new();
        let full = TextureDesc::new(1920, 1080, TextureFormat::Rgba8);
        let half = TextureDesc::new(960, 540, TextureFormat::Rgba16f);

        let a = pool.acquire(full);
        let b = pool.acquire(half);
        pool.release(a);
        pool.release(b);
        let b2 = pool.acquire(half);
        let a2 = pool.acquire(full);
        assert_eq!(b2.slot, b.slot);
        assert_eq!(a2.slot, a.slot);
        assert_eq!(pool.creation_count(), 2);
        assert_eq!(pool.reuse_count(), 2);
        assert_eq!(pool.rebind_count(), 0);

        pool.release(a2);
        pool.release(a2);
        assert_eq!(pool.live_count(), 1);
    }

    #[test]
    fn texture_desc_byte_size_saturates_without_overflow() {
        let huge = TextureDesc::new(u32::MAX, u32::MAX, TextureFormat::Rgba16f);
        assert_eq!(huge.byte_size(), u64::MAX);
    }

    #[test]
    fn the_gaussian_kernel_is_normalised() {
        for radius in [1u32, 2, 4, 8, 16] {
            let kernel = gaussian_kernel(radius);
            assert_eq!(kernel.len(), radius as usize * 2 + 1);
            assert!(
                (kernel_weight(&kernel) - 1.0).abs() < 1e-5,
                "radius {radius} sums to {}",
                kernel_weight(&kernel)
            );
        }
    }

    #[test]
    fn the_gaussian_kernel_is_symmetric() {
        let kernel = gaussian_kernel(8);
        let half = kernel.len() / 2;
        for i in 0..half {
            assert!((kernel[i] - kernel[kernel.len() - 1 - i]).abs() < 1e-7);
        }
    }

    #[test]
    fn a_zero_radius_is_the_identity_kernel() {
        assert_eq!(gaussian_kernel(0), vec![1.0]);
        assert_eq!(box_blur_passes(0), 0);
    }

    #[test]
    fn the_box_blur_pass_count_grows_with_the_radius() {
        assert_eq!(box_blur_passes(1), 1);
        assert_eq!(box_blur_passes(2), 1);
        assert_eq!(box_blur_passes(3), 1);
        assert_eq!(box_blur_passes(4), 2);
        assert_eq!(box_blur_passes(7), 2);
        assert_eq!(box_blur_passes(8), 3);
        assert_eq!(box_blur_passes(64), 6);
    }

    #[test]
    fn huge_gaussian_radius_is_clamped_without_oom_or_overflow() {
        for radius in [MAX_GAUSSIAN_RADIUS + 1, 1_000_000, u32::MAX] {
            let kernel = gaussian_kernel(radius);
            assert_eq!(kernel.len(), MAX_GAUSSIAN_RADIUS as usize * 2 + 1);
            assert!(kernel.iter().all(|w| w.is_finite() && *w >= 0.0));
            let weight = kernel_weight(&kernel);
            assert!(
                (weight - 1.0).abs() < 1e-4,
                "clamped radius {radius} sums to {weight}"
            );
        }
    }
}
