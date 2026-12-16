//! 两帧之间的差异，表现为上传计划（Diff）与自动物理像素脏区推导（ADR-0107）。
//!
//! UI 帧从应用状态重建，因此每帧都拥有*完整*场景。全部重新上传会造成浪费：
//! 悬停仅重绘单个控件，而一个控件在数千个图元的场景中仅占少数几个图元。
//!
//! [`diff_primitives`] 回答渲染器唯一关心的问题——“图元池中哪些字节范围已过期？”——
//! 当切片补丁无法修复图元池时则拒绝使用补丁，从而确保渲染器始终拥有正确的回退方案。
//! [`diff_primitives_with_damage`] 在此基础上自动推导变化图元与载荷在物理像素空间的
//! 最小外包脏区 [`DamageRect`]，供 GPU 侧 Swapchain Damage Ring 与 `cull.comp` 剔除使用。

use unbound_gpu::damage::DamageRect;
use unbound_gpu::data::{
    CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform, TRANSFORM_INDEX_MASK,
};

/// 逻辑世界块边长，与 `shaders/common.glsl` 中的 `CHUNK_SIZE` 严格镜像。
const CHUNK_SIZE: f32 = 4096.0;

/// 物理像素抗锯齿与像素网格对齐保守出血余量（与 `cull.comp` 2px 守卫对称）。
const DAMAGE_AA_BLEED_PX: f32 = 2.0;

/// 图元池中发生变化的单个切片，以 `[start, end)` 图元索引表示。
pub type Range = (u32, u32);

/// 两帧之间的变化类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneDiff {
    /// 无任何变化：无需上传。
    Identical,
    /// 仅图元*内容*发生变化，渲染器可精确修补这些切片并保留图元池其余部分。
    Ranges(Vec<Range>),
    /// 帧结构发生变化——图元数量改变，或变换/裁剪/载荷表改变——切片补丁无法修复。
    Whole,
}

impl SceneDiff {
    /// 对于包含 `primitives` 个图元的帧，此差异将通过总线传输的字节数。
    #[must_use]
    pub fn bytes(&self, primitives: usize) -> u32 {
        let stride = core::mem::size_of::<GpuPrimitiveInstance>();
        match self {
            Self::Identical => 0,
            Self::Ranges(ranges) => ranges
                .iter()
                .map(|(start, end)| (end - start) as usize * stride)
                .sum::<usize>() as u32,
            Self::Whole => (primitives * stride) as u32,
        }
    }

    /// 渲染器是否需要推进上传代数。
    ///
    /// 切片补丁无需推进：图元池版本号不变，仅更新部分内容。其余情况均需推进。
    #[must_use]
    pub fn bumps_generation(&self) -> bool {
        matches!(self, Self::Whole)
    }

    /// 需要修补的范围列表，或空切片。
    #[must_use]
    pub fn ranges(&self) -> &[Range] {
        match self {
            Self::Ranges(ranges) => ranges,
            _ => &[],
        }
    }
}

/// 结合图元池增量上传计划与自动物理像素脏区的差分结果（ADR-0107）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneDiffWithDamage {
    /// 图元池增量上传计划。
    pub diff: SceneDiff,
    /// 自动推导出的物理像素脏区并集：
    /// - `None`：发生全帧结构变更或无法精确局部化，须回退全帧 `LOAD_OP_CLEAR`；
    /// - `Some(DamageRect::EMPTY)`：像素内容无变化；
    /// - `Some(rect)`：变化图元旧/新几何并集裁剪至视口后的物理像素脏区。
    pub damage: Option<DamageRect>,
}

/// 计算两个图元列表之间的差异。
///
/// `structure_changed` 表示图元*索引指向*的表（变换、裁剪、载荷）是否发生变化。
/// 补丁仅写入图元本身，因此即使图元数量未变，表结构变化也会使整个图元池失效。
///
/// 仅当补丁成本低于重新上传整个场景时才值得使用：超过半数图元变化时直接整帧重传，
/// 因为驱动遍历补丁列表的耗时将高于直接拷贝字节。
#[must_use]
pub fn diff_primitives(
    previous: &[GpuPrimitiveInstance],
    current: &[GpuPrimitiveInstance],
    structure_changed: bool,
) -> SceneDiff {
    if structure_changed || previous.len() != current.len() {
        return SceneDiff::Whole;
    }

    let stride = core::mem::size_of::<GpuPrimitiveInstance>() as u64;
    let total = current.len() as u64 * stride;
    let mut ranges: Vec<Range> = Vec::new();
    let mut start: Option<u32> = None;
    for (index, (old, new)) in previous.iter().zip(current.iter()).enumerate() {
        if old == new {
            if let Some(begin) = start.take() {
                ranges.push((begin, index as u32));
            }
        } else if start.is_none() {
            start = Some(index as u32);
        }
    }
    if let Some(begin) = start {
        ranges.push((begin, current.len() as u32));
    }

    if ranges.is_empty() {
        return SceneDiff::Identical;
    }

    let dirty: u64 = ranges
        .iter()
        .map(|(start, end)| u64::from(end - start) * stride)
        .sum();
    if dirty * 2 >= total {
        return SceneDiff::Whole;
    }
    SceneDiff::Ranges(ranges)
}

/// 计算单个 UI 图元在物理像素空间中的保守外包脏区矩形（与 `cull.comp` 严格镜像）。
///
/// 完整纳入：
/// 1. 图元阴影外扩（`shadow_blur * 3.0`）；
/// 2. 仿射变换 `transforms[transform_idx & TRANSFORM_INDEX_MASK]` 对四角点的线性映射与平移；
/// 3. 裁剪节点 `clips[clip_idx].aabb_clip` 局部空间求交；
/// 4. 2px 物理像素抗锯齿外扩出血与视口 `(viewport_width, viewport_height)` 钳制。
#[must_use]
pub fn primitive_physical_damage_rect(
    prim: &GpuPrimitiveInstance,
    transforms: &[GpuTransform],
    clips: &[GpuClipNode],
    dpi_scale: f32,
    viewport_width: u32,
    viewport_height: u32,
) -> DamageRect {
    if viewport_width == 0 || viewport_height == 0 {
        return DamageRect::EMPTY;
    }
    if !prim.local_pos[0].is_finite()
        || !prim.local_pos[1].is_finite()
        || !prim.size[0].is_finite()
        || !prim.size[1].is_finite()
    {
        return DamageRect::EMPTY;
    }

    let shadow = unbound_math::f16_to_f32(prim.shadow_blur);
    let pad = if shadow.is_finite() && shadow > 0.0 {
        shadow * 3.0
    } else {
        0.0
    };

    let t_idx = (prim.transform_idx & TRANSFORM_INDEX_MASK) as usize;
    let transform = transforms
        .get(t_idx)
        .copied()
        .unwrap_or(GpuTransform::IDENTITY);

    let x0 = prim.local_pos[0] - pad;
    let y0 = prim.local_pos[1] - pad;
    let x1 = prim.local_pos[0] + prim.size[0] + pad;
    let y1 = prim.local_pos[1] + prim.size[1] + pad;

    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
    let mut aabb_min_x = f32::INFINITY;
    let mut aabb_min_y = f32::INFINITY;
    let mut aabb_max_x = f32::NEG_INFINITY;
    let mut aabb_max_y = f32::NEG_INFINITY;
    for (cx, cy) in corners {
        // `GpuTransform::linear` 为列主序 `[m00, m10, m01, m11]`，与 GLSL `mat2` 一致。
        let tx = transform.linear[0] * cx + transform.linear[2] * cy + transform.translation[0];
        let ty = transform.linear[1] * cx + transform.linear[3] * cy + transform.translation[1];
        aabb_min_x = aabb_min_x.min(tx);
        aabb_min_y = aabb_min_y.min(ty);
        aabb_max_x = aabb_max_x.max(tx);
        aabb_max_y = aabb_max_y.max(ty);
    }

    if !aabb_min_x.is_finite()
        || !aabb_min_y.is_finite()
        || !aabb_max_x.is_finite()
        || !aabb_max_y.is_finite()
    {
        return DamageRect::EMPTY;
    }

    // 与裁剪节点 `aabb_clip` 在 chunk 局部空间求交。
    if prim.clip_idx != CLIP_NONE
        && let Some(clip) = clips.get(prim.clip_idx as usize)
    {
        aabb_min_x = aabb_min_x.max(clip.aabb_clip[0]);
        aabb_min_y = aabb_min_y.max(clip.aabb_clip[1]);
        aabb_max_x = aabb_max_x.min(clip.aabb_clip[2]);
        aabb_max_y = aabb_max_y.min(clip.aabb_clip[3]);
        if aabb_max_x <= aabb_min_x || aabb_max_y <= aabb_min_y {
            return DamageRect::EMPTY;
        }
    }

    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let chunk_off_x = prim.chunk_id[0] as f32 * CHUNK_SIZE;
    let chunk_off_y = prim.chunk_id[1] as f32 * CHUNK_SIZE;

    let phys_x0 = ((aabb_min_x + chunk_off_x) * scale).floor() - DAMAGE_AA_BLEED_PX;
    let phys_y0 = ((aabb_min_y + chunk_off_y) * scale).floor() - DAMAGE_AA_BLEED_PX;
    let phys_x1 = ((aabb_max_x + chunk_off_x) * scale).ceil() + DAMAGE_AA_BLEED_PX;
    let phys_y1 = ((aabb_max_y + chunk_off_y) * scale).ceil() + DAMAGE_AA_BLEED_PX;

    let rx0 = phys_x0.max(0.0).min(viewport_width as f32) as u32;
    let ry0 = phys_y0.max(0.0).min(viewport_height as f32) as u32;
    let rx1 = phys_x1.max(0.0).min(viewport_width as f32) as u32;
    let ry1 = phys_y1.max(0.0).min(viewport_height as f32) as u32;

    DamageRect::new(rx0, ry0, rx1, ry1).clamp_to_extent(viewport_width, viewport_height)
}

/// 对比前后帧图元、载荷表与双帧变换表，同时产出增量上传计划 [`SceneDiff`] 与物理像素脏区 [`DamageRect`]。
///
/// - 当 `structure_changed` 为真、或图元数量 / 载荷表长度变化时，返回 `damage: None` 触发全帧安全回退；
/// - 若图元数量与载荷表长度恒定且无结构性变化，即使上传策略因微场景半数以上变更选择 [`SceneDiff::Whole`]，
///   仍精确推导局部脏区 `Some(damage)`，不无故退化为全屏重绘；
/// - 对每对 `(old, new)` 校验 `old != new || payload_changed || prev_xform(old) != curr_xform(new)`，
///   分别基于 `previous_transforms` 与 `current_transforms` 计算 `old_rect.union(new_rect)`
///   （自动涵盖四角点仿射外扩 AABB、阴影外扩、裁剪求交与 2px 物理 AA 出血），彻底消除变换与归零末帧残影。
#[expect(clippy::too_many_arguments)]
#[must_use]
pub fn diff_primitives_with_damage(
    previous: &[GpuPrimitiveInstance],
    current: &[GpuPrimitiveInstance],
    previous_payloads: &[GpuPayload],
    current_payloads: &[GpuPayload],
    previous_transforms: &[GpuTransform],
    current_transforms: &[GpuTransform],
    clips: &[GpuClipNode],
    structure_changed: bool,
    dpi_scale: f32,
    viewport_width: u32,
    viewport_height: u32,
) -> SceneDiffWithDamage {
    let diff = diff_primitives(previous, current, structure_changed);
    if structure_changed
        || previous.len() != current.len()
        || previous_payloads.len() != current_payloads.len()
    {
        return SceneDiffWithDamage { diff, damage: None };
    }

    let payloads_differ = previous_payloads != current_payloads;
    let transforms_differ = previous_transforms != current_transforms;
    if matches!(diff, SceneDiff::Identical) && !payloads_differ && !transforms_differ {
        return SceneDiffWithDamage {
            diff,
            damage: Some(DamageRect::EMPTY),
        };
    }

    let mut damage = DamageRect::EMPTY;
    for (old, new) in previous.iter().zip(current.iter()) {
        let prim_changed = old != new;
        let payload_changed = if !prim_changed && payloads_differ {
            let uses_payload = crate::WidgetOutput::primitive_uses_payload(new)
                || crate::WidgetOutput::primitive_uses_payload(old);
            if uses_payload {
                let old_payload = previous_payloads.get(old.extra_payload_idx as usize);
                let new_payload = current_payloads.get(new.extra_payload_idx as usize);
                old_payload != new_payload
            } else {
                false
            }
        } else {
            false
        };
        let transform_changed = if !prim_changed && !payload_changed && transforms_differ {
            let old_xform = previous_transforms
                .get((old.transform_idx & TRANSFORM_INDEX_MASK) as usize)
                .copied()
                .unwrap_or(GpuTransform::IDENTITY);
            let new_xform = current_transforms
                .get((new.transform_idx & TRANSFORM_INDEX_MASK) as usize)
                .copied()
                .unwrap_or(GpuTransform::IDENTITY);
            old_xform != new_xform
        } else {
            false
        };

        if prim_changed || payload_changed || transform_changed {
            let old_rect = primitive_physical_damage_rect(
                old,
                previous_transforms,
                clips,
                dpi_scale,
                viewport_width,
                viewport_height,
            );
            let new_rect = primitive_physical_damage_rect(
                new,
                current_transforms,
                clips,
                dpi_scale,
                viewport_width,
                viewport_height,
            );
            damage = damage.union(old_rect).union(new_rect);
        }
    }

    SceneDiffWithDamage {
        diff,
        damage: Some(damage),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::{BlendMode, PrimFlags, PrimType, SubElement};

    /// 生成 `count` 个互不相同的图元列表，以便区分单个图元的变更。
    fn frame(count: usize) -> Vec<GpuPrimitiveInstance> {
        (0..count)
            .map(|index| GpuPrimitiveInstance {
                local_pos: [index as f32, 0.0],
                ..GpuPrimitiveInstance::default()
            })
            .collect()
    }

    fn make_rect_prim(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        shadow_blur: f32,
        transform_idx: u32,
        clip_idx: u32,
    ) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w, h],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: unbound_math::f32_to_f16(shadow_blur),
            transform_idx,
            clip_idx,
            fill_token_or_uv: 1,
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
            extra_payload_idx: 0,
        }
    }

    #[test]
    fn an_unchanged_frame_uploads_nothing() {
        let previous = frame(100);
        let current = previous.clone();
        assert_eq!(
            diff_primitives(&previous, &current, false),
            SceneDiff::Identical
        );
        assert_eq!(
            diff_primitives(&previous, &current, false).bytes(100),
            0,
            "an identical frame must not move a single byte"
        );
    }

    #[test]
    fn a_hover_patches_only_its_own_primitives() {
        // 同屏 100 个控件，每个包含 8 个图元。
        const CONTROLS: usize = 100;
        const PER_CONTROL: usize = 8;
        let previous = frame(CONTROLS * PER_CONTROL);
        let mut current = previous.clone();
        // 第 5 个控件发生变化：连续 8 个图元。
        let first = 4 * PER_CONTROL;
        for prim in &mut current[first..first + PER_CONTROL] {
            prim.local_pos[1] += 1.0;
        }
        let diff = diff_primitives(&previous, &current, false);
        assert_eq!(
            diff,
            SceneDiff::Ranges(vec![(first as u32, (first + PER_CONTROL) as u32)])
        );
        let stride = core::mem::size_of::<GpuPrimitiveInstance>() as u32;
        assert_eq!(diff.bytes(current.len()), PER_CONTROL as u32 * stride);
        assert!(
            diff.bytes(current.len()) < 1024,
            "hovering one of 100 controls must stay under 1 KiB, got {} B",
            diff.bytes(current.len())
        );
        assert!(!diff.bumps_generation(), "a patch keeps the generation");
    }

    #[test]
    fn scattered_changes_become_separate_ranges() {
        let previous = frame(100);
        let mut current = previous.clone();
        current[10].local_pos[1] += 1.0;
        current[70].local_pos[1] += 1.0;
        assert_eq!(
            diff_primitives(&previous, &current, false),
            SceneDiff::Ranges(vec![(10, 11), (70, 71)])
        );
    }

    #[test]
    fn a_run_of_changes_is_merged_into_one_range() {
        let previous = frame(100);
        let mut current = previous.clone();
        for prim in &mut current[20..30] {
            prim.local_pos[1] += 1.0;
        }
        assert_eq!(
            diff_primitives(&previous, &current, false),
            SceneDiff::Ranges(vec![(20, 30)]),
            "one contiguous run is one copy, not ten"
        );
    }

    #[test]
    fn a_changed_shape_uploads_the_whole_frame() {
        let previous = frame(100);
        let current = frame(101);
        assert_eq!(
            diff_primitives(&previous, &current, false),
            SceneDiff::Whole
        );
        assert!(diff_primitives(&previous, &current, false).bumps_generation());
    }

    #[test]
    fn a_changed_transform_table_uploads_the_whole_frame() {
        // 图元列表完全相同，但变换表中的某个索引含义已变，若打补丁则会绘制旧几何。
        let previous = frame(100);
        let current = previous.clone();
        assert_eq!(diff_primitives(&previous, &current, true), SceneDiff::Whole);
    }

    #[test]
    fn a_patch_that_costs_more_than_half_the_frame_gives_up() {
        let previous = frame(100);
        let mut current = previous.clone();
        // 100 个图元中有 60 个发生变化：补丁列表开销高于其节省的拷贝量。
        for prim in &mut current[..60] {
            prim.local_pos[1] += 1.0;
        }
        assert_eq!(
            diff_primitives(&previous, &current, false),
            SceneDiff::Whole
        );
    }

    #[test]
    fn damage_derivation_includes_shadow_aa_bleed_transform_and_clip() {
        // 2x DPI + 4px 阴影（外扩 12px 逻辑）+ 2px 物理 AA 出血 + 裁剪求交。
        let transforms = [
            GpuTransform::IDENTITY,
            GpuTransform {
                linear: [1.0, 0.0, 0.0, 1.0],
                translation: [10.0, 20.0],
                scale_hint: 1.0,
                flags: 0,
            },
        ];
        let clips = [GpuClipNode::from_aabb([50.0, 50.0, 150.0, 150.0])];
        let mut prev = vec![
            make_rect_prim(0.0, 0.0, 20.0, 20.0, 0.0, 0, CLIP_NONE),
            make_rect_prim(100.0, 100.0, 20.0, 20.0, 0.0, 0, CLIP_NONE),
            make_rect_prim(60.0, 60.0, 20.0, 20.0, 4.0, 1, 0),
        ];
        let mut curr = prev.clone();
        // 仅修改第 3 个图元（向右移动 10px 逻辑）：
        // old 变换后 [70, 80]..[90, 100]，加 shadow*3=12 -> [58, 68]..[102, 112]，均在 clip [50..150] 内；
        // new 变换后 [80, 80]..[100, 100]，加 shadow*3=12 -> [68, 68]..[112, 112]；
        // 并集逻辑 [58, 68]..[112, 112]，乘 2x DPI -> [116, 136]..[224, 224]，加 2px AA -> [114, 134]..[226, 226]。
        curr[2].local_pos[0] = 70.0;

        let res = diff_primitives_with_damage(
            &prev,
            &curr,
            &[],
            &[],
            &transforms,
            &transforms,
            &clips,
            false,
            2.0,
            800,
            600,
        );
        assert_eq!(res.diff, SceneDiff::Ranges(vec![(2, 3)]));
        assert_eq!(res.damage, Some(DamageRect::new(114, 134, 226, 226)));

        // 当图元变化且被 clip 完全裁切至可见区域时，脏区不会越出 clip + 2px AA。
        prev[2] = make_rect_prim(140.0, 140.0, 30.0, 30.0, 0.0, 0, 0);
        curr[2] = make_rect_prim(142.0, 140.0, 30.0, 30.0, 0.0, 0, 0);
        let clipped = diff_primitives_with_damage(
            &prev,
            &curr,
            &[],
            &[],
            &transforms,
            &transforms,
            &clips,
            false,
            1.0,
            400,
            400,
        );
        assert_eq!(clipped.damage, Some(DamageRect::new(138, 138, 152, 152)));
    }

    #[test]
    fn damage_derivation_detects_arc_payload_only_rotation() {
        // 模拟 SpinnerDesc / SyncSpin：图元本身未变，仅 GpuPayload 角度变化。
        let mut arc_prim = make_rect_prim(40.0, 50.0, 32.0, 32.0, 0.0, 0, CLIP_NONE);
        arc_prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::Arc,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
        );
        arc_prim.extra_payload_idx = 0;

        let static_prim = make_rect_prim(0.0, 0.0, 20.0, 20.0, 0.0, 0, CLIP_NONE);
        let prims = [static_prim, arc_prim];
        let prev_payloads = [GpuPayload::arc([16.0, 16.0], 12.0, 0.0, 1.5, 3.0)];
        let curr_payloads = [GpuPayload::arc([16.0, 16.0], 12.0, 0.5, 1.5, 3.0)];

        let res = diff_primitives_with_damage(
            &prims,
            &prims,
            &prev_payloads,
            &curr_payloads,
            &[GpuTransform::IDENTITY],
            &[GpuTransform::IDENTITY],
            &[],
            false,
            1.0,
            400,
            300,
        );
        assert_eq!(res.diff, SceneDiff::Identical);
        assert_eq!(res.damage, Some(DamageRect::new(38, 48, 74, 84)));
    }

    #[test]
    fn whole_scene_diff_returns_none_damage_for_full_redraw_fallback() {
        let prev = frame(10);
        let curr = frame(11);
        let res = diff_primitives_with_damage(
            &prev,
            &curr,
            &[],
            &[],
            &[],
            &[],
            &[],
            false,
            1.0,
            800,
            600,
        );
        assert_eq!(res.diff, SceneDiff::Whole);
        assert_eq!(res.damage, None);
    }

    #[test]
    fn dual_transform_damage_covers_translation_rotation_and_convergence_reset_without_ghosting() {
        use unbound_gpu::data::TRANSFORM_ANIMATED_BIT;
        use unbound_math::{Affine2, Vec2};

        let mut base = vec![
            make_rect_prim(0.0, 0.0, 20.0, 20.0, 0.0, 0, CLIP_NONE),
            make_rect_prim(500.0, 500.0, 20.0, 20.0, 0.0, 0, CLIP_NONE),
            make_rect_prim(600.0, 600.0, 20.0, 20.0, 0.0, 0, CLIP_NONE),
            make_rect_prim(
                100.0,
                100.0,
                20.0,
                20.0,
                0.0,
                1 | TRANSFORM_ANIMATED_BIT,
                CLIP_NONE,
            ),
        ];

        // 1. 平移帧：图元本身未变，仅变换表项 1 从 tx=0 移至 tx=12。
        let prev_t_move = [
            GpuTransform::IDENTITY,
            GpuTransform::from_affine(Affine2::translation(Vec2::new(0.0, 0.0))),
        ];
        let curr_t_move = [
            GpuTransform::IDENTITY,
            GpuTransform::from_affine(Affine2::translation(Vec2::new(12.0, -4.0))),
        ];
        let move_res = diff_primitives_with_damage(
            &base,
            &base,
            &[],
            &[],
            &prev_t_move,
            &curr_t_move,
            &[],
            false,
            1.0,
            1920,
            1080,
        );
        assert_eq!(move_res.diff, SceneDiff::Identical);
        let expected_old =
            primitive_physical_damage_rect(&base[3], &prev_t_move, &[], 1.0, 1920, 1080);
        let expected_new =
            primitive_physical_damage_rect(&base[3], &curr_t_move, &[], 1.0, 1920, 1080);
        assert_eq!(move_res.damage, Some(expected_old.union(expected_new)));

        // 2. 旋转帧：绕中心旋转 45° 外扩 AABB（四角点仿射外扩）。
        let pivot = Vec2::new(110.0, 110.0);
        let curr_t_rot = [
            GpuTransform::IDENTITY,
            GpuTransform::from_affine(Affine2::around(
                pivot,
                Vec2::ONE,
                std::f32::consts::FRAC_PI_4,
                Vec2::ZERO,
            )),
        ];
        let rot_res = diff_primitives_with_damage(
            &base,
            &base,
            &[],
            &[],
            &curr_t_move,
            &curr_t_rot,
            &[],
            false,
            1.0,
            1920,
            1080,
        );
        let rot_old = primitive_physical_damage_rect(&base[3], &curr_t_move, &[], 1.0, 1920, 1080);
        let rot_new = primitive_physical_damage_rect(&base[3], &curr_t_rot, &[], 1.0, 1920, 1080);
        assert_eq!(rot_res.damage, Some(rot_old.union(rot_new)));
        assert!(
            rot_new.width() > 24,
            "45-deg rotated 20x20 rect must expand AABB"
        );

        // 3. 归零收敛末帧：transform_idx 从 `1 | ANIMATED` 复位为 `0`，新表缩回仅含 IDENTITY。
        let prev_prims = base.clone();
        base[3].transform_idx = 0;
        let reset_t = [GpuTransform::IDENTITY];
        let reset_res = diff_primitives_with_damage(
            &prev_prims,
            &base,
            &[],
            &[],
            &curr_t_rot,
            &reset_t,
            &[],
            false,
            1.0,
            1920,
            1080,
        );
        assert_eq!(reset_res.diff, SceneDiff::Ranges(vec![(3, 4)]));
        let reset_old =
            primitive_physical_damage_rect(&prev_prims[3], &curr_t_rot, &[], 1.0, 1920, 1080);
        let reset_new = primitive_physical_damage_rect(&base[3], &reset_t, &[], 1.0, 1920, 1080);
        assert_eq!(reset_res.damage, Some(reset_old.union(reset_new)));

        // 4. 微场景（仅 2 个图元且 1 个变化，dirty*2 >= total 触发 SceneDiff::Whole）仍保留局部脏区而非退化 None。
        let micro_prev = vec![
            make_rect_prim(0.0, 0.0, 20.0, 20.0, 0.0, 0, CLIP_NONE),
            make_rect_prim(
                100.0,
                100.0,
                20.0,
                20.0,
                0.0,
                1 | TRANSFORM_ANIMATED_BIT,
                CLIP_NONE,
            ),
        ];
        let mut micro_curr = micro_prev.clone();
        micro_curr[1].transform_idx = 0;
        let micro_res = diff_primitives_with_damage(
            &micro_prev,
            &micro_curr,
            &[],
            &[],
            &curr_t_rot,
            &reset_t,
            &[],
            false,
            1.0,
            1920,
            1080,
        );
        assert_eq!(micro_res.diff, SceneDiff::Whole);
        assert_eq!(
            micro_res.damage,
            Some(reset_old.union(reset_new)),
            "micro-scene with constant shape must still derive local damage instead of None"
        );
    }
}
