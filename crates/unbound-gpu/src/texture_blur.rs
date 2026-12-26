use std::collections::HashMap;

use crate::data::pack_rgba8;

pub const DEFAULT_MAX_BLUR_RADIUS: f32 = 128.0;

pub const MAX_KAWASE_ROUNDS: u32 = 3;

pub const MIN_TWO_LEVEL_EXTENT: u32 = 8;

pub const MAX_SUB_REGION_BLUR_SLOTS: usize = 8;

fn normalize_uv_bits(value: f32) -> u32 {
    let cleaned = if value == 0.0 || !value.is_finite() {
        0.0
    } else {
        value
    };
    cleaned.to_bits()
}

#[must_use]
pub fn quantize_blur_radius(radius: f32) -> u32 {
    let clamped = if radius.is_finite() {
        radius.clamp(0.0, DEFAULT_MAX_BLUR_RADIUS)
    } else {
        0.0
    };
    (clamped * 100.0).round() as u32
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BlurQualityTier {
    UltraLow,
    #[default]
    Low,
    Medium,
    High,
}

impl BlurQualityTier {
    #[must_use]
    pub const fn max_output_extent(self) -> u32 {
        match self {
            Self::UltraLow => 256,
            Self::Low => 512,
            Self::Medium => 1024,
            Self::High => 1920,
        }
    }

    #[must_use]
    pub const fn is_low_aliasing(self) -> bool {
        matches!(self, Self::Medium | Self::High)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureBlurSourceKey {
    pub source_slot: u32,
    pub uv_rect_bits: [u32; 4],
    pub radius_centipx: u32,
    pub quality_tier: BlurQualityTier,
}

impl TextureBlurSourceKey {
    pub const FULL_UV_RECT: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    #[must_use]
    pub fn full(source_slot: u32) -> Self {
        Self::full_with_radius_and_tier(source_slot, 0.0, BlurQualityTier::Low)
    }

    #[must_use]
    pub fn full_with_radius(source_slot: u32, radius: f32) -> Self {
        Self::full_with_radius_and_tier(source_slot, radius, BlurQualityTier::Low)
    }

    #[must_use]
    pub fn full_with_radius_and_tier(
        source_slot: u32,
        radius: f32,
        quality_tier: BlurQualityTier,
    ) -> Self {
        Self {
            source_slot,
            uv_rect_bits: Self::FULL_UV_RECT.map(f32::to_bits),
            radius_centipx: quantize_blur_radius(radius),
            quality_tier,
        }
    }

    #[must_use]
    pub fn sub_rect(source_slot: u32, uv_rect: [f32; 4]) -> Self {
        Self::sub_rect_with_radius_and_tier(source_slot, uv_rect, 0.0, BlurQualityTier::Low)
    }

    #[must_use]
    pub fn sub_rect_with_radius(source_slot: u32, uv_rect: [f32; 4], radius: f32) -> Self {
        Self::sub_rect_with_radius_and_tier(source_slot, uv_rect, radius, BlurQualityTier::Low)
    }

    #[must_use]
    pub fn sub_rect_with_radius_and_tier(
        source_slot: u32,
        uv_rect: [f32; 4],
        radius: f32,
        quality_tier: BlurQualityTier,
    ) -> Self {
        Self {
            source_slot,
            uv_rect_bits: uv_rect.map(normalize_uv_bits),
            radius_centipx: quantize_blur_radius(radius),
            quality_tier,
        }
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius_centipx = quantize_blur_radius(radius);
        self
    }

    #[must_use]
    pub const fn with_quality_tier(mut self, quality_tier: BlurQualityTier) -> Self {
        self.quality_tier = quality_tier;
        self
    }

    #[must_use]
    pub fn is_full(&self) -> bool {
        self.uv_rect_bits == Self::FULL_UV_RECT.map(f32::to_bits)
    }

    #[must_use]
    pub fn uv_rect(&self) -> [f32; 4] {
        self.uv_rect_bits.map(f32::from_bits)
    }

    #[must_use]
    pub fn radius(&self) -> f32 {
        self.radius_centipx as f32 / 100.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextureBlurParams {
    pub radius: f32,
    pub darken_alpha: f32,
    pub darken_color: [u8; 4],
    pub quality_tier: BlurQualityTier,
}

impl Default for TextureBlurParams {
    fn default() -> Self {
        Self::NONE
    }
}

impl TextureBlurParams {
    pub const NONE: Self = Self {
        radius: 0.0,
        darken_alpha: 0.0,
        darken_color: [0, 0, 0, 255],
        quality_tier: BlurQualityTier::Low,
    };

    #[must_use]
    pub const fn new(radius: f32) -> Self {
        Self {
            radius,
            darken_alpha: 0.0,
            darken_color: [0, 0, 0, 255],
            quality_tier: BlurQualityTier::Low,
        }
    }

    #[must_use]
    pub const fn with_darken(mut self, alpha: f32, color: [u8; 4]) -> Self {
        self.darken_alpha = alpha;
        self.darken_color = color;
        self
    }

    #[must_use]
    pub const fn with_darken_alpha(mut self, alpha: f32) -> Self {
        self.darken_alpha = alpha;
        self
    }

    #[must_use]
    pub const fn with_darken_color(mut self, color: [u8; 4]) -> Self {
        self.darken_color = color;
        self
    }

    #[must_use]
    pub const fn with_quality_tier(mut self, quality_tier: BlurQualityTier) -> Self {
        self.quality_tier = quality_tier;
        self
    }

    #[must_use]
    pub const fn max_output_extent(self) -> u32 {
        self.quality_tier.max_output_extent()
    }

    #[must_use]
    pub fn normalized(self) -> Self {
        let radius = if self.radius.is_finite() {
            self.radius.clamp(0.0, DEFAULT_MAX_BLUR_RADIUS)
        } else {
            0.0
        };
        let darken_alpha = if self.darken_alpha.is_finite() {
            self.darken_alpha.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            radius,
            darken_alpha,
            darken_color: self.darken_color,
            quality_tier: self.quality_tier,
        }
    }

    #[must_use]
    pub fn is_passthrough(self) -> bool {
        self.normalized().radius <= 0.0
    }

    #[must_use]
    pub fn effective_darken_alpha(self) -> f32 {
        let norm = self.normalized();
        let color_alpha = f32::from(norm.darken_color[3]) / 255.0;
        (norm.darken_alpha * color_alpha).clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn has_darken(self) -> bool {
        self.effective_darken_alpha() > 1e-4
    }

    #[must_use]
    pub fn effective_darken_rgba_u32(self) -> u32 {
        let norm = self.normalized();
        let alpha_u8 = (self.effective_darken_alpha() * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        pack_rgba8([
            norm.darken_color[0],
            norm.darken_color[1],
            norm.darken_color[2],
            alpha_u8,
        ])
    }

    #[must_use]
    pub fn apply_darken_rgba8(self, src: [u8; 4]) -> [u8; 4] {
        let a = self.effective_darken_alpha();
        if a <= 0.0 {
            return src;
        }
        let inv = 1.0 - a;
        let blend = |dst: u8, over: u8| -> u8 {
            (f32::from(dst) * inv + f32::from(over) * a)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        [
            blend(src[0], self.darken_color[0]),
            blend(src[1], self.darken_color[1]),
            blend(src[2], self.darken_color[2]),
            src[3],
        ]
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KawasePassKind {
    Downsample,
    Upsample,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct KawasePassStep {
    pub kind: KawasePassKind,
    pub descriptor_set_index: usize,
    pub src_size: (u32, u32),
    pub dst_size: (u32, u32),
    pub offset_radius: f32,
    pub iteration: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextureBlurPlan {
    pub passthrough: bool,
    pub source_size: (u32, u32),
    pub half_size: (u32, u32),
    pub quarter_size: Option<(u32, u32)>,
    pub rounds: u32,
    pub use_two_levels: bool,
    pub step_radius: f32,
    pub steps: Vec<KawasePassStep>,
    pub darken_alpha: f32,
    pub darken_color: [u8; 4],
    pub quality_tier: BlurQualityTier,
}

impl TextureBlurPlan {
    #[must_use]
    pub fn compute(source_width: u32, source_height: u32, params: TextureBlurParams) -> Self {
        let norm = params.normalized();
        let darken_alpha = norm.effective_darken_alpha();
        if source_width == 0 || source_height == 0 || norm.radius <= 0.0 {
            return Self {
                passthrough: true,
                source_size: (source_width, source_height),
                half_size: (source_width.max(1), source_height.max(1)),
                quarter_size: None,
                rounds: 0,
                use_two_levels: false,
                step_radius: 0.0,
                steps: Vec::new(),
                darken_alpha,
                darken_color: norm.darken_color,
                quality_tier: norm.quality_tier,
            };
        }

        let r = norm.radius;
        let can_two_levels =
            source_width >= MIN_TWO_LEVEL_EXTENT && source_height >= MIN_TWO_LEVEL_EXTENT;
        let source_size = (source_width, source_height);
        let half_res = ((source_width / 2).max(1), (source_height / 2).max(1));
        let (rounds, use_two_levels, half_size, step_radius) = match norm.quality_tier {
            BlurQualityTier::High => {
                if r <= 4.0 {
                    (1, false, source_size, (r * 0.25).clamp(0.08, 1.0))
                } else if r <= 18.0 {
                    (1, false, half_res, (0.35 + (r - 4.0) * 0.07).min(1.35))
                } else if r <= 48.0 {
                    (2, false, half_res, (0.70 + (r - 18.0) * 0.022).min(1.35))
                } else {
                    (
                        MAX_KAWASE_ROUNDS,
                        can_two_levels,
                        half_res,
                        (0.95 + (r - 48.0) * 0.005).min(1.35),
                    )
                }
            }
            BlurQualityTier::Medium => {
                if r <= 4.0 {
                    (1, false, source_size, (r * 0.25).clamp(0.08, 1.0))
                } else if r <= 18.0 {
                    (1, false, half_res, (0.35 + (r - 4.0) * 0.08).min(1.35))
                } else if r <= 48.0 {
                    (
                        2,
                        can_two_levels,
                        half_res,
                        (0.65 + (r - 18.0) * 0.023).min(1.35),
                    )
                } else {
                    (
                        MAX_KAWASE_ROUNDS,
                        can_two_levels,
                        half_res,
                        (1.05 + (r - 48.0) * 0.004).min(1.45),
                    )
                }
            }
            BlurQualityTier::Low | BlurQualityTier::UltraLow => {
                if r <= 4.0 {
                    (1, false, source_size, (r * 0.25).clamp(0.08, 1.0))
                } else if r <= 18.0 {
                    (1, false, half_res, 0.35 + (r - 4.0) * 0.14)
                } else if r <= 48.0 {
                    (2, can_two_levels, half_res, 0.75 + (r - 18.0) * 0.075)
                } else {
                    (
                        MAX_KAWASE_ROUNDS,
                        can_two_levels,
                        half_res,
                        1.6 + (r - 48.0) * 0.075,
                    )
                }
            }
        };
        let quarter_size =
            use_two_levels.then_some(((source_width / 4).max(1), (source_height / 4).max(1)));

        let steps_per_round = if use_two_levels { 4 } else { 2 };
        let mut steps = Vec::with_capacity((rounds as usize) * steps_per_round);
        for round in 0..rounds {
            let base = (round as usize) * 4;
            let round_offset = if norm.quality_tier.is_low_aliasing() {
                (step_radius * (1.0 + round as f32 * 0.10)).min(1.75)
            } else {
                step_radius * (1.0 + round as f32 * 0.15)
            };
            steps.push(KawasePassStep {
                kind: KawasePassKind::Downsample,
                descriptor_set_index: base,
                src_size: source_size,
                dst_size: half_size,
                offset_radius: round_offset,
                iteration: 0,
            });
            if let Some(q_size) = quarter_size {
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Downsample,
                    descriptor_set_index: base + 1,
                    src_size: half_size,
                    dst_size: q_size,
                    offset_radius: round_offset,
                    iteration: 1,
                });
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Upsample,
                    descriptor_set_index: base + 2,
                    src_size: q_size,
                    dst_size: half_size,
                    offset_radius: round_offset,
                    iteration: 1,
                });
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Upsample,
                    descriptor_set_index: base + 3,
                    src_size: half_size,
                    dst_size: source_size,
                    offset_radius: round_offset,
                    iteration: 0,
                });
            } else {
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Upsample,
                    descriptor_set_index: base + 1,
                    src_size: half_size,
                    dst_size: source_size,
                    offset_radius: round_offset,
                    iteration: 0,
                });
            }
        }

        Self {
            passthrough: false,
            source_size,
            half_size,
            quarter_size,
            rounds,
            use_two_levels,
            step_radius,
            steps,
            darken_alpha,
            darken_color: norm.darken_color,
            quality_tier: norm.quality_tier,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TextureBlurSyncDecision {
    Passthrough {
        source_slot: u32,
    },
    Cached {
        output_slot: u32,
    },
    ReuseAndBlur {
        output_slot: u32,
        plan: TextureBlurPlan,
    },
    AllocateAndBlur {
        stale_output_slot: Option<u32>,
        plan: TextureBlurPlan,
    },
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct BlurredSlotEntry {
    output_slot: u32,
    width: u32,
    height: u32,
    source_generation: u64,
    params: TextureBlurParams,
    last_used_seq: u64,
}

#[derive(Debug)]
pub struct TextureBlurSlotTracker {
    entries: HashMap<TextureBlurSourceKey, BlurredSlotEntry>,
    sub_region_limit: usize,
    access_seq: u64,
}

impl Default for TextureBlurSlotTracker {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            sub_region_limit: MAX_SUB_REGION_BLUR_SLOTS,
            access_seq: 0,
        }
    }
}

impl TextureBlurSlotTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_sub_region_limit(mut self, limit: usize) -> Self {
        self.sub_region_limit = limit.max(1);
        self
    }

    #[must_use]
    pub fn evaluate(
        &self,
        source_slot: u32,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) -> TextureBlurSyncDecision {
        self.evaluate_region(
            TextureBlurSourceKey::full_with_radius_and_tier(
                source_slot,
                params.radius,
                params.quality_tier,
            ),
            width,
            height,
            source_generation,
            params,
        )
    }

    #[must_use]
    pub fn evaluate_region(
        &self,
        key: TextureBlurSourceKey,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) -> TextureBlurSyncDecision {
        let norm = params.normalized();
        let plan = TextureBlurPlan::compute(width, height, norm);
        if plan.passthrough {
            return TextureBlurSyncDecision::Passthrough {
                source_slot: key.source_slot,
            };
        }
        if let Some(entry) = self.entries.get(&key) {
            if entry.width == width && entry.height == height {
                if entry.source_generation == source_generation
                    && quantize_blur_radius(entry.params.radius)
                        == quantize_blur_radius(norm.radius)
                    && entry.params.quality_tier == norm.quality_tier
                {
                    return TextureBlurSyncDecision::Cached {
                        output_slot: entry.output_slot,
                    };
                }
                return TextureBlurSyncDecision::ReuseAndBlur {
                    output_slot: entry.output_slot,
                    plan,
                };
            }
            return TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: Some(entry.output_slot),
                plan,
            };
        }
        TextureBlurSyncDecision::AllocateAndBlur {
            stale_output_slot: None,
            plan,
        }
    }

    pub fn touch_region(&mut self, key: TextureBlurSourceKey) {
        self.access_seq = self.access_seq.saturating_add(1);
        let seq = self.access_seq;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used_seq = seq;
        }
    }

    pub fn commit(
        &mut self,
        source_slot: u32,
        output_slot: u32,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) {
        let _ = self.commit_region(
            TextureBlurSourceKey::full_with_radius_and_tier(
                source_slot,
                params.radius,
                params.quality_tier,
            ),
            output_slot,
            width,
            height,
            source_generation,
            params,
        );
    }

    pub fn commit_region(
        &mut self,
        key: TextureBlurSourceKey,
        output_slot: u32,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) -> Vec<(TextureBlurSourceKey, u32)> {
        self.access_seq = self.access_seq.saturating_add(1);
        let seq = self.access_seq;
        self.entries.insert(
            key,
            BlurredSlotEntry {
                output_slot,
                width,
                height,
                source_generation,
                params: params.normalized(),
                last_used_seq: seq,
            },
        );
        if key.is_full() {
            return Vec::new();
        }
        let mut evicted = Vec::new();
        while self.sub_region_len() > self.sub_region_limit {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| !k.is_full() && **k != key)
                .min_by_key(|(_, entry)| entry.last_used_seq)
                .map(|(k, _)| *k);
            let Some(victim_key) = victim else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim_key) {
                evicted.push((victim_key, removed.output_slot));
            }
        }
        evicted
    }

    #[must_use]
    pub fn output_slot_for(&self, source_slot: u32) -> Option<u32> {
        self.entries
            .iter()
            .filter(|(k, _)| k.source_slot == source_slot && k.is_full())
            .max_by_key(|(_, entry)| entry.last_used_seq)
            .map(|(_, entry)| entry.output_slot)
    }

    #[must_use]
    pub fn previous_output_slot_for(&self, source_slot: u32) -> Option<u32> {
        self.output_slot_for(source_slot).or_else(|| {
            self.entries
                .iter()
                .filter(|(k, _)| k.source_slot == source_slot)
                .max_by_key(|(_, entry)| entry.last_used_seq)
                .map(|(_, entry)| entry.output_slot)
        })
    }

    #[must_use]
    pub fn output_slot_for_radius(&self, source_slot: u32, radius: f32) -> Option<u32> {
        self.output_slot_for_radius_and_tier(source_slot, radius, BlurQualityTier::Low)
    }

    #[must_use]
    pub fn output_slot_for_radius_and_tier(
        &self,
        source_slot: u32,
        radius: f32,
        quality_tier: BlurQualityTier,
    ) -> Option<u32> {
        self.output_slot_for_region(TextureBlurSourceKey::full_with_radius_and_tier(
            source_slot,
            radius,
            quality_tier,
        ))
    }

    #[must_use]
    pub fn output_slot_for_region(&self, key: TextureBlurSourceKey) -> Option<u32> {
        self.entries.get(&key).map(|entry| entry.output_slot)
    }

    pub fn remove_source(&mut self, source_slot: u32) -> Option<u32> {
        let victim = self
            .entries
            .iter()
            .filter(|(k, _)| k.source_slot == source_slot && k.is_full())
            .max_by_key(|(_, entry)| entry.last_used_seq)
            .map(|(k, _)| *k)?;
        self.entries.remove(&victim).map(|entry| entry.output_slot)
    }

    pub fn remove_all_for_source(&mut self, source_slot: u32) -> Vec<u32> {
        let keys: Vec<TextureBlurSourceKey> = self
            .entries
            .keys()
            .copied()
            .filter(|k| k.source_slot == source_slot)
            .collect();
        let mut removed = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(entry) = self.entries.remove(&key) {
                removed.push(entry.output_slot);
            }
        }
        removed
    }

    #[must_use]
    pub fn sub_region_len(&self) -> usize {
        self.entries.keys().filter(|k| !k.is_full()).count()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_and_non_positive_radius_is_passthrough() {
        assert!(TextureBlurParams::NONE.is_passthrough());
        assert!(TextureBlurParams::new(0.0).is_passthrough());
        assert!(TextureBlurParams::new(-12.5).is_passthrough());
        assert!(TextureBlurParams::new(f32::NAN).is_passthrough());
        assert!(TextureBlurParams::new(f32::INFINITY).is_passthrough());

        let plan = TextureBlurPlan::compute(1920, 1080, TextureBlurParams::new(0.0));
        assert!(plan.passthrough);
        assert_eq!(plan.rounds, 0);
        assert!(plan.steps.is_empty());
        assert_eq!(plan.quarter_size, None);
    }

    #[test]
    fn continuous_radius_scales_rounds_and_step_weights_monotonically() {
        let gentle = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(1.0));
        assert!(!gentle.passthrough);
        assert_eq!(gentle.rounds, 1);
        assert!(!gentle.use_two_levels);
        assert_eq!(gentle.steps.len(), 2);
        assert_eq!(gentle.half_size, (1280, 720));
        assert_eq!(gentle.quarter_size, None);
        assert!(gentle.step_radius < 0.5);

        let small = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(8.0));
        assert!(!small.passthrough);
        assert_eq!(small.rounds, 1);
        assert!(!small.use_two_levels);
        assert_eq!(small.steps.len(), 2);
        assert_eq!(small.half_size, (640, 360));
        assert_eq!(small.quarter_size, None);
        assert!(small.step_radius > gentle.step_radius);

        let medium = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(28.0));
        assert!(!medium.passthrough);
        assert_eq!(medium.rounds, 2);
        assert!(medium.use_two_levels);
        assert_eq!(medium.steps.len(), 8);
        assert_eq!(medium.quarter_size, Some((320, 180)));

        let large = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(64.0));
        assert!(!large.passthrough);
        assert_eq!(large.rounds, MAX_KAWASE_ROUNDS);
        assert!(large.use_two_levels);
        assert_eq!(large.steps.len(), 12);
        assert!(large.step_radius > medium.step_radius);

        let extra_large = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(100.0));
        assert_eq!(extra_large.rounds, MAX_KAWASE_ROUNDS);
        assert!(extra_large.step_radius > large.step_radius);

        for step in &large.steps {
            assert!(step.descriptor_set_index < 12);
            assert!(step.offset_radius > 0.0);
        }
        assert_eq!(large.steps.last().map(|s| s.dst_size), Some((1280, 720)));
    }

    #[test]
    fn tiny_textures_fallback_to_single_level_pyramid() {
        let plan = TextureBlurPlan::compute(4, 4, TextureBlurParams::new(64.0));
        assert!(!plan.passthrough);
        assert!(!plan.use_two_levels);
        assert_eq!(plan.quarter_size, None);
        assert_eq!(plan.rounds, MAX_KAWASE_ROUNDS);
        assert_eq!(plan.steps.len(), (MAX_KAWASE_ROUNDS as usize) * 2);
        assert_eq!(plan.steps.last().map(|s| s.dst_size), Some((4, 4)));
    }

    #[test]
    fn darken_params_normalize_pack_and_blend_accurately() {
        let params = TextureBlurParams::new(24.0).with_darken(1.5, [10, 20, 30, 128]);
        let norm = params.normalized();
        assert!((norm.darken_alpha - 1.0).abs() < 1e-6);
        assert!(params.has_darken());
        let expected_alpha = 128.0 / 255.0;
        assert!((params.effective_darken_alpha() - expected_alpha).abs() < 1e-5);

        let packed = params.effective_darken_rgba_u32();
        assert_eq!(packed, pack_rgba8([10, 20, 30, 128]));

        let half_black = TextureBlurParams::new(0.0).with_darken(0.5, [0, 0, 0, 255]);
        assert!(half_black.is_passthrough());
        assert!(half_black.has_darken());
        let darkened = half_black.apply_darken_rgba8([200, 100, 50, 255]);
        assert_eq!(darkened, [100, 50, 25, 255]);

        let invalid = TextureBlurParams::new(10.0).with_darken(f32::NAN, [0, 0, 0, 255]);
        assert!(!invalid.has_darken());
        assert_eq!(
            invalid.apply_darken_rgba8([120, 80, 40, 255]),
            [120, 80, 40, 255]
        );
    }

    #[test]
    fn slot_tracker_reuses_gpu_texture_across_video_frame_updates() {
        let mut tracker = TextureBlurSlotTracker::new();
        let params = TextureBlurParams::new(18.0).with_darken_alpha(0.35);

        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, TextureBlurParams::NONE),
            TextureBlurSyncDecision::Passthrough { source_slot: 48 }
        );

        match tracker.evaluate(48, 1920, 1080, 1, params) {
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                plan,
            } => assert!(!plan.passthrough),
            other => panic!("expected AllocateAndBlur, got {other:?}"),
        }
        tracker.commit(48, 49, 1920, 1080, 1, params);

        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, params),
            TextureBlurSyncDecision::Cached { output_slot: 49 }
        );

        match tracker.evaluate(48, 1920, 1080, 2, params) {
            TextureBlurSyncDecision::ReuseAndBlur { output_slot, plan } => {
                assert_eq!(output_slot, 49);
                assert!(!plan.passthrough);
            }
            other => panic!("expected ReuseAndBlur, got {other:?}"),
        }
        tracker.commit(48, 49, 1920, 1080, 2, params);

        match tracker.evaluate(48, 1280, 720, 3, params) {
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: Some(49),
                plan,
            } => assert_eq!(plan.source_size, (1280, 720)),
            other => panic!("expected AllocateAndBlur with stale slot, got {other:?}"),
        }

        assert_eq!(tracker.remove_source(48), Some(49));
        assert!(tracker.is_empty());
    }

    #[test]
    fn source_key_normalizes_negative_zero_and_isolates_sub_rects() {
        let full = TextureBlurSourceKey::full(50);
        let neg_zero_full = TextureBlurSourceKey::sub_rect(50, [-0.0, -0.0, 1.0, 1.0]);
        assert_eq!(full, neg_zero_full);
        assert!(full.is_full());
        assert_eq!(full.uv_rect(), TextureBlurSourceKey::FULL_UV_RECT);

        let region_a = TextureBlurSourceKey::sub_rect(50, [0.0, 0.0, 0.25, 0.25]);
        let region_b = TextureBlurSourceKey::sub_rect(50, [0.25, 0.0, 0.25, 0.25]);
        assert!(!region_a.is_full());
        assert_ne!(region_a, region_b);
        assert_ne!(region_a, full);

        let mut tracker = TextureBlurSlotTracker::new();
        let params = TextureBlurParams::new(16.0);
        assert!(matches!(
            tracker.evaluate_region(region_a, 256, 256, 1, params),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        assert!(
            tracker
                .commit_region(region_a, 60, 256, 256, 1, params)
                .is_empty()
        );

        assert!(matches!(
            tracker.evaluate_region(region_b, 256, 256, 1, params),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        assert!(
            tracker
                .commit_region(region_b, 61, 256, 256, 1, params)
                .is_empty()
        );

        assert_eq!(
            tracker.evaluate_region(region_a, 256, 256, 1, params),
            TextureBlurSyncDecision::Cached { output_slot: 60 }
        );
        assert_eq!(
            tracker.evaluate_region(region_b, 256, 256, 1, params),
            TextureBlurSyncDecision::Cached { output_slot: 61 }
        );
    }

    #[test]
    fn sub_region_tracker_evicts_least_recently_used_slots_beyond_limit() {
        let mut tracker = TextureBlurSlotTracker::new().with_sub_region_limit(2);
        let params = TextureBlurParams::new(12.0);

        tracker.commit(48, 59, 512, 512, 1, params);

        let key_a = TextureBlurSourceKey::sub_rect(50, [0.0, 0.0, 0.25, 0.25]);
        let key_b = TextureBlurSourceKey::sub_rect(50, [0.25, 0.0, 0.25, 0.25]);
        let key_c = TextureBlurSourceKey::sub_rect(50, [0.5, 0.0, 0.25, 0.25]);

        assert!(
            tracker
                .commit_region(key_a, 60, 256, 256, 1, params)
                .is_empty()
        );
        assert!(
            tracker
                .commit_region(key_b, 61, 256, 256, 1, params)
                .is_empty()
        );
        tracker.touch_region(key_a);

        let evicted = tracker.commit_region(key_c, 62, 256, 256, 1, params);
        assert_eq!(evicted, vec![(key_b, 61)]);
        assert_eq!(tracker.sub_region_len(), 2);
        assert_eq!(tracker.output_slot_for(48), Some(59));
        assert_eq!(tracker.output_slot_for_region(key_a), Some(60));
        assert_eq!(tracker.output_slot_for_region(key_b), None);
        assert_eq!(tracker.output_slot_for_region(key_c), Some(62));

        let mut removed = tracker.remove_all_for_source(50);
        removed.sort_unstable();
        assert_eq!(removed, vec![60, 62]);
        assert_eq!(tracker.output_slot_for(48), Some(59));
    }

    #[test]
    fn source_key_isolates_different_radii_and_reuses_same_quantized_radius() {
        let k_small = TextureBlurSourceKey::full_with_radius(50, 8.0);
        let k_small_jitter = TextureBlurSourceKey::full_with_radius(50, 8.0004);
        let k_large = TextureBlurSourceKey::full_with_radius(50, 56.0);
        assert_eq!(k_small, k_small_jitter);
        assert_ne!(k_small, k_large);
        assert_eq!(k_small.radius_centipx, 800);
        assert_eq!(k_large.radius_centipx, 5600);
        assert!((k_large.radius() - 56.0).abs() < 1e-4);

        assert_eq!(quantize_blur_radius(-4.0), 0);
        assert_eq!(quantize_blur_radius(f32::NAN), 0);
        assert_eq!(
            quantize_blur_radius(DEFAULT_MAX_BLUR_RADIUS + 40.0),
            quantize_blur_radius(DEFAULT_MAX_BLUR_RADIUS)
        );

        let mut tracker = TextureBlurSlotTracker::new();
        let params_small = TextureBlurParams::new(8.0);
        let params_large = TextureBlurParams::new(56.0);
        let params_small_dark = TextureBlurParams::new(8.0002).with_darken_alpha(0.4);

        assert!(matches!(
            tracker.evaluate(50, 1280, 720, 1, params_small),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        tracker.commit(50, 70, 1280, 720, 1, params_small);

        assert!(matches!(
            tracker.evaluate(50, 1280, 720, 1, params_large),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        tracker.commit(50, 71, 1280, 720, 1, params_large);

        assert_eq!(
            tracker.evaluate(50, 1280, 720, 1, params_small),
            TextureBlurSyncDecision::Cached { output_slot: 70 }
        );
        assert_eq!(
            tracker.evaluate(50, 1280, 720, 1, params_small_dark),
            TextureBlurSyncDecision::Cached { output_slot: 70 }
        );
        assert_eq!(
            tracker.evaluate(50, 1280, 720, 1, params_large),
            TextureBlurSyncDecision::Cached { output_slot: 71 }
        );
        assert_eq!(tracker.output_slot_for_radius(50, 8.0), Some(70));
        assert_eq!(tracker.output_slot_for_radius(50, 56.0), Some(71));

        let mut removed = tracker.remove_all_for_source(50);
        removed.sort_unstable();
        assert_eq!(removed, vec![70, 71]);
        assert!(tracker.is_empty());
    }

    #[test]
    fn quality_tier_max_output_extents_and_default_compatibility() {
        assert_eq!(BlurQualityTier::default(), BlurQualityTier::Low);
        assert_eq!(BlurQualityTier::UltraLow.max_output_extent(), 256);
        assert_eq!(BlurQualityTier::Low.max_output_extent(), 512);
        assert_eq!(BlurQualityTier::Medium.max_output_extent(), 1024);
        assert_eq!(BlurQualityTier::High.max_output_extent(), 1920);
        assert!(!BlurQualityTier::UltraLow.is_low_aliasing());
        assert!(!BlurQualityTier::Low.is_low_aliasing());
        assert!(BlurQualityTier::Medium.is_low_aliasing());
        assert!(BlurQualityTier::High.is_low_aliasing());

        assert_eq!(TextureBlurParams::NONE.quality_tier, BlurQualityTier::Low);
        assert_eq!(TextureBlurParams::NONE.max_output_extent(), 512);
        let high = TextureBlurParams::new(24.0).with_quality_tier(BlurQualityTier::High);
        assert_eq!(high.quality_tier, BlurQualityTier::High);
        assert_eq!(high.max_output_extent(), 1920);
        assert_eq!(high.normalized().quality_tier, BlurQualityTier::High);
    }

    #[test]
    fn high_and_medium_tiers_converge_step_radius_and_downsample_levels() {
        let low_mid = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(32.0).with_quality_tier(BlurQualityTier::Low),
        );
        let high_mid = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(32.0).with_quality_tier(BlurQualityTier::High),
        );
        assert!(low_mid.use_two_levels);
        assert!(!high_mid.use_two_levels);
        assert_eq!(high_mid.quarter_size, None);
        assert_eq!(high_mid.rounds, 2);
        assert_eq!(high_mid.steps.len(), 4);
        assert!(high_mid.step_radius < low_mid.step_radius);
        for step in &high_mid.steps {
            assert!(step.offset_radius <= 1.75);
            assert!(step.descriptor_set_index < 12);
        }

        let low_large = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(96.0).with_quality_tier(BlurQualityTier::Low),
        );
        let medium_large = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(96.0).with_quality_tier(BlurQualityTier::Medium),
        );
        let high_large = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(96.0).with_quality_tier(BlurQualityTier::High),
        );
        assert_eq!(high_large.quality_tier, BlurQualityTier::High);
        assert_eq!(medium_large.quality_tier, BlurQualityTier::Medium);
        assert!(high_large.step_radius < low_large.step_radius);
        assert!(medium_large.step_radius < low_large.step_radius);
        for step in high_large.steps.iter().chain(medium_large.steps.iter()) {
            assert!(step.offset_radius <= 1.75);
            assert!(step.descriptor_set_index < 12);
        }
        assert_eq!(
            high_large.steps.last().map(|s| s.dst_size),
            Some((1920, 1080))
        );
    }

    #[test]
    fn slot_tracker_isolates_quality_tiers_and_retains_previous_slot_during_switch() {
        let mut tracker = TextureBlurSlotTracker::new();
        let low = TextureBlurParams::new(24.0).with_quality_tier(BlurQualityTier::Low);
        let high = TextureBlurParams::new(24.0).with_quality_tier(BlurQualityTier::High);

        let key_low =
            TextureBlurSourceKey::full_with_radius_and_tier(48, 24.0, BlurQualityTier::Low);
        let key_high =
            TextureBlurSourceKey::full_with_radius_and_tier(48, 24.0, BlurQualityTier::High);
        assert_ne!(key_low, key_high);

        tracker.commit(48, 80, 1920, 1080, 1, low);
        assert_eq!(
            tracker.output_slot_for_radius_and_tier(48, 24.0, BlurQualityTier::Low),
            Some(80)
        );
        assert_eq!(tracker.previous_output_slot_for(48), Some(80));

        assert!(matches!(
            tracker.evaluate(48, 1920, 1080, 1, high),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        assert_eq!(tracker.previous_output_slot_for(48), Some(80));
        assert_eq!(
            tracker.output_slot_for_radius_and_tier(48, 24.0, BlurQualityTier::High),
            None
        );

        tracker.commit(48, 81, 1920, 1080, 1, high);
        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, high),
            TextureBlurSyncDecision::Cached { output_slot: 81 }
        );
        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, low),
            TextureBlurSyncDecision::Cached { output_slot: 80 }
        );
        assert_eq!(tracker.previous_output_slot_for(48), Some(81));

        let mut removed = tracker.remove_all_for_source(48);
        removed.sort_unstable();
        assert_eq!(removed, vec![80, 81]);
        assert_eq!(tracker.previous_output_slot_for(48), None);
    }
}
