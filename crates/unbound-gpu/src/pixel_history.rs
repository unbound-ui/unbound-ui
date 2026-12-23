//! 像素历史（Pixel History）确定性查询与 `2×2` 偶对齐 Scissor 重放辅助（ADR-0116 / `#1498`）。
//!
//! 统一三类确定性条目：
//! 1. `UiPrimitive`：CPU 几何/裁剪粗筛 + 单 CB 偶对齐 `2×2` Scissor 复用 `uber_normal` 精确读回；
//! 2. `BackdropComposite`：按 `BackdropRequest::rect` 命中毛玻璃背景合成并采样前后 RGBA；
//! 3. `CustomViewportOpaque`：采样自定义 3D 视口 `resolve_image` 并在黑盒边界返回 `viewport_id`、
//!    `debug_label` 与归一化 UV，显式不穿透外部 3D DrawCall。

use ash::vk;

use crate::capture::{
    CapturedRtTexture, PassEventKind, PassEventNode, PixelHistoryEntry, PixelHistoryKind,
    PixelRejectReason, StaleResourceWarning,
};
use crate::custom_pass::ViewportId;
use crate::data::{
    CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, GpuTransform, PrimFlags, PrimType,
};
use crate::device::{Gpu, GpuError};
use crate::frame::Camera;

/// 单个候选图元在 `2×2` Scissor 重放中的前后 RGBA 对 `(before_rgba, after_rgba)`。
pub type PixelStepRgba = ([f32; 4], [f32; 4]);

/// UI 节点到 `SceneUpload::primitives` 索引区间的映射（供 `UiPrimitive::node_id` 反查）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NodePrimitiveSpan {
    /// 对应 `UiWorld` 节点 ID。
    pub node_id: u64,
    /// 图元起始索引（含）。
    pub start_primitive: u32,
    /// 图元结束索引（不含）。
    pub end_primitive: u32,
}

/// 外部自定义 3D 视口在主画面中的放置矩形描述（用于 `CustomViewportOpaque` 命中与 UV 计算）。
#[derive(Clone, Debug, PartialEq)]
pub struct CustomViewportPlacement {
    /// 所属事件 ID。
    pub event_id: u32,
    /// 自定义视口 ID。
    pub viewport_id: ViewportId,
    /// 视口调试标签。
    pub debug_label: String,
    /// 视口在主渲染目标上的物理像素矩形 `[x, y, width, height]`。
    pub screen_rect: [f32; 4],
}

/// 像素历史查询请求。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PixelHistoryQuery {
    /// 目标物理像素 X 坐标。
    pub x: u32,
    /// 目标物理像素 Y 坐标。
    pub y: u32,
    /// 可选节点图元范围表（用于反查 `UiPrimitive::node_id`）。
    pub node_spans: Vec<NodePrimitiveSpan>,
    /// 可选自定义 3D 视口放置矩形表（用于产出 `CustomViewportOpaque` 黑盒条目）。
    pub custom_viewports: Vec<CustomViewportPlacement>,
}

/// 像素历史查询完整返回。
#[derive(Clone, Debug, PartialEq)]
pub struct PixelHistoryResult {
    /// 查询目标像素物理坐标 `(x, y)`。
    pub pixel: (u32, u32),
    /// 实际使用的偶对齐 `2×2` Scissor 矩形 `(offset_x, offset_y, width, height)`。
    pub scissor_rect: (i32, i32, u32, u32),
    /// 按真实绘制顺序排列的三类确定性历史条目。
    pub entries: Vec<PixelHistoryEntry>,
    /// 查询期间通过弱代次对账检测到的外部资源漂移告警。
    pub stale_resources: Vec<StaleResourceWarning>,
}

/// CPU 粗筛后的单个 UI 图元候选。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CpuPixelCandidate {
    /// 在 `FrozenSceneData::primitives` 中的原始索引。
    pub primitive_index: u32,
    /// 图元 Z 深度（用于按绘制顺序排序）。
    pub z: u16,
    /// 对应的 `UiWorld` 节点 ID（反查可得时为 `Some`）。
    pub node_id: Option<u64>,
    /// 图元类型编码（低 8 位）。
    pub prim_type: u8,
    /// 混合模式编码（bits 8..=9）。
    pub blend_mode: u8,
    /// CPU 侧即可确定的静态剔除原因（如 `Clipped` / `ZeroAlpha`）。
    pub static_reject: Option<PixelRejectReason>,
}

/// 计算覆盖目标像素 `(x, y)` 的偶对齐 `2×2` Scissor（保证 `2×2` 片元 quad 对齐、`dFdx`/`dFdy`/`fwidth`
/// 与全帧渲染数值一致）。
pub fn even_aligned_2x2_scissor(x: u32, y: u32, extent: (u32, u32)) -> vk::Rect2D {
    let max_w = extent.0.max(1);
    let max_h = extent.1.max(1);
    let clamped_x = x.min(max_w.saturating_sub(1));
    let clamped_y = y.min(max_h.saturating_sub(1));
    let ox = (clamped_x & !1).min(max_w.saturating_sub(1));
    let oy = (clamped_y & !1).min(max_h.saturating_sub(1));
    let w = (max_w - ox).clamp(1, 2);
    let h = (max_h - oy).clamp(1, 2);
    vk::Rect2D {
        offset: vk::Offset2D {
            x: ox as i32,
            y: oy as i32,
        },
        extent: vk::Extent2D {
            width: w,
            height: h,
        },
    }
}

/// 根据节点图元区间表反查 `primitive_index` 所属的 `UiWorld` 节点 ID。
#[must_use]
pub fn resolve_node_id(spans: &[NodePrimitiveSpan], primitive_index: u32) -> Option<u64> {
    spans
        .iter()
        .find(|s| primitive_index >= s.start_primitive && primitive_index < s.end_primitive)
        .map(|s| s.node_id)
}

/// 根据抓帧事件树按图元索引区间与 `z` 深度反查所属 `PassEventNode::event_id`。
#[must_use]
pub fn resolve_primitive_event_id(events: &[PassEventNode], primitive_index: u32, z: u16) -> u32 {
    if events.is_empty() {
        return 1;
    }
    let z_u32 = u32::from(z);
    if let Some(node) = events.iter().find(|node| match node.kind {
        PassEventKind::CanvasPass { .. } => {
            primitive_index >= node.primitive_start
                && primitive_index < node.primitive_start.saturating_add(node.primitive_count)
        }
        PassEventKind::UiPass { min_z, max_z, .. } => {
            primitive_index >= node.primitive_start
                && primitive_index < node.primitive_start.saturating_add(node.primitive_count)
                && z_u32 >= min_z
                && (max_z == 0 || z_u32 < max_z)
        }
        _ => false,
    }) {
        return node.event_id;
    }
    events
        .iter()
        .find(|node| {
            matches!(
                node.kind,
                PassEventKind::CanvasPass { .. } | PassEventKind::UiPass { .. }
            )
        })
        .map_or(1, |node| node.event_id)
}

/// 根据抓帧事件树按 `split_z` 反查所属 `BackdropComposite` 的 `PassEventNode::event_id`。
#[must_use]
pub fn resolve_backdrop_event_id(events: &[PassEventNode], split_z: u16) -> u32 {
    if events.is_empty() {
        return 2;
    }
    if let Some(node) = events.iter().find(|node| {
        matches!(
            node.kind,
            PassEventKind::BackdropComposite { split_z: ev_z } if ev_z == split_z
        )
    }) {
        return node.event_id;
    }
    events
        .iter()
        .find(|node| matches!(node.kind, PassEventKind::BackdropComposite { .. }))
        .map_or(2, |node| node.event_id)
}

/// 将 `B8G8R8A8` 4 字节像素转为 `[r, g, b, a]`（`0.0..=1.0`）。
#[must_use]
pub fn bgra8_to_rgba_f32(px: [u8; 4]) -> [f32; 4] {
    [
        f32::from(px[2]) / 255.0,
        f32::from(px[1]) / 255.0,
        f32::from(px[0]) / 255.0,
        f32::from(px[3]) / 255.0,
    ]
}

/// 将 `R8G8B8A8` 4 字节像素转为 `[r, g, b, a]`（`0.0..=1.0`）。
#[must_use]
pub fn rgba8_to_rgba_f32(px: [u8; 4]) -> [f32; 4] {
    [
        f32::from(px[0]) / 255.0,
        f32::from(px[1]) / 255.0,
        f32::from(px[2]) / 255.0,
        f32::from(px[3]) / 255.0,
    ]
}

/// 按 Vulkan 格式将原始 4 字节像素解码为 `[r, g, b, a]`。
#[must_use]
pub fn decode_pixel_rgba_f32(format: vk::Format, px: [u8; 4]) -> [f32; 4] {
    match format {
        vk::Format::B8G8R8A8_SRGB | vk::Format::B8G8R8A8_UNORM => bgra8_to_rgba_f32(px),
        _ => rgba8_to_rgba_f32(px),
    }
}

/// 判断两帧 RGBA 像素是否发生可观测变化（阈值 `0.5 / 255.0`）。
#[must_use]
pub fn rgba_changed(before: [f32; 4], after: [f32; 4]) -> bool {
    const EPS: f32 = 0.5 / 255.0;
    (before[0] - after[0]).abs() > EPS
        || (before[1] - after[1]).abs() > EPS
        || (before[2] - after[2]).abs() > EPS
        || (before[3] - after[3]).abs() > EPS
}

/// 将 `GpuPrimitiveInstance` 在相机与可选 `GpuTransform` 下的物理屏幕空间 AABB 算出 `[min_x, min_y, max_x, max_y]`。
///
/// 与 `uber.vert` / `common.slang::rel_to_screen` 严格同源：
/// `chunk_base = (prim.chunk_id - camera.chunk) * 4096.0 - camera.local`，
/// `screen = rel * (zoom * dpi_scale) + viewport_extent * 0.5`。
fn primitive_screen_aabb(
    prim: &GpuPrimitiveInstance,
    transforms: &[GpuTransform],
    camera: &Camera,
    viewport_extent: (u32, u32),
) -> [f32; 4] {
    const CHUNK_SIZE: f32 = 4096.0;
    let chunk_bx = (prim.chunk_id[0] - camera.chunk[0]) as f32 * CHUNK_SIZE - camera.local[0];
    let chunk_by = (prim.chunk_id[1] - camera.chunk[1]) as f32 * CHUNK_SIZE - camera.local[1];
    let scale = camera.zoom.max(1e-6) * camera.dpi_scale.max(1e-6);
    let half_w = viewport_extent.0 as f32 * 0.5;
    let half_h = viewport_extent.1 as f32 * 0.5;

    let x = prim.local_pos[0];
    let y = prim.local_pos[1];
    let w = prim.size[0];
    let h = prim.size[1];

    let tf_idx = (prim.transform_idx & 0x7FFF_FFFF) as usize;
    let (m00, m10, m01, m11, tx, ty) = if let Some(tf) = transforms.get(tf_idx) {
        // `GpuTransform::linear` 为列主序 `[m00, m10, m01, m11]`。
        (
            tf.linear[0],
            tf.linear[1],
            tf.linear[2],
            tf.linear[3],
            tf.translation[0],
            tf.translation[1],
        )
    } else {
        (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
    };

    let eff_ox = chunk_bx + (m00 * x + m01 * y + tx);
    let eff_oy = chunk_by + (m10 * x + m11 * y + ty);
    let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (cx, cy) in corners {
        let rx = eff_ox + m00 * cx + m01 * cy;
        let ry = eff_oy + m10 * cx + m11 * cy;
        let sx = rx * scale + half_w;
        let sy = ry * scale + half_h;
        min_x = min_x.min(sx);
        min_y = min_y.min(sy);
        max_x = max_x.max(sx);
        max_y = max_y.max(sy);
    }
    [min_x, min_y, max_x, max_y]
}

/// 判定单个图元圆角裁剪槽位是否覆盖物理像素中心 `(px, py)`（与 `uber.frag::clip_slot_coverage` 同源）。
fn point_inside_rounded_clip_slot(
    pixel: (f32, f32),
    chunk_base: (f32, f32),
    scale: f32,
    half_vp: (f32, f32),
    rect: [f32; 4],
    radii_packed: [u16; 4],
    corner_n: f32,
) -> bool {
    let (px, py) = pixel;
    let (chunk_bx, chunk_by) = chunk_base;
    let (half_w, half_h) = half_vp;
    if rect[2] >= 1.0e8 || rect[3] >= 1.0e8 {
        return true;
    }
    let center_rel_x = chunk_bx + rect[0];
    let center_rel_y = chunk_by + rect[1];
    let mut cx_s = center_rel_x * scale + half_w;
    let mut cy_s = center_rel_y * scale + half_h;
    let mut hx_s = rect[2] * scale;
    let mut hy_s = rect[3] * scale;
    if scale > 1.0e-5 {
        let min_sx = ((center_rel_x - rect[2]) * scale + half_w + 1.0e-4).floor();
        let min_sy = ((center_rel_y - rect[3]) * scale + half_h + 1.0e-4).floor();
        let max_sx = ((center_rel_x + rect[2]) * scale + half_w - 1.0e-4).ceil();
        let max_sy = ((center_rel_y + rect[3]) * scale + half_h - 1.0e-4).ceil();
        if max_sx > min_sx && max_sy > min_sy {
            cx_s = (min_sx + max_sx) * 0.5;
            cy_s = (min_sy + max_sy) * 0.5;
            hx_s = (max_sx - min_sx) * 0.5;
            hy_s = (max_sy - min_sy) * 0.5;
        }
    }
    let dx = (px - cx_s).abs();
    let dy = (py - cy_s).abs();
    if dx > hx_s || dy > hy_s {
        return false;
    }
    let rx = unpack_radii_max(radii_packed, px >= cx_s, py >= cy_s) * scale;
    if rx <= 0.0 {
        return true;
    }
    let qx = (dx - (hx_s - rx)).max(0.0);
    let qy = (dy - (hy_s - rx)).max(0.0);
    if qx == 0.0 && qy == 0.0 {
        return true;
    }
    let n = if corner_n > 0.0 { corner_n } else { 2.0 };
    (qx.powf(n) + qy.powf(n)).powf(1.0 / n) <= rx + 0.5
}

fn unpack_radii_max(packed: [u16; 4], right: bool, bottom: bool) -> f32 {
    let idx = match (right, bottom) {
        (false, false) => 0,
        (true, false) => 1,
        (true, true) => 2,
        (false, true) => 3,
    };
    unbound_math::f16::f16_to_f32(packed[idx]).max(0.0)
}

/// CPU 几何粗筛：找出所有 AABB 覆盖物理像素中心 `(x + 0.5, y + 0.5)` 的 UI 图元候选，并按绘制顺序（`z` 升序 + 原始索引升序）排列。
#[expect(
    clippy::too_many_arguments,
    reason = "Vulkan command recording and capture context forward multiple borrowed handles and metadata"
)]
#[must_use]
pub fn filter_candidates_at_pixel(
    primitives: &[GpuPrimitiveInstance],
    transforms: &[GpuTransform],
    clips: &[GpuClipNode],
    camera: &Camera,
    canvas_camera: Option<&Camera>,
    canvas_primitive_count: u32,
    viewport_extent: (u32, u32),
    node_spans: &[NodePrimitiveSpan],
    x: u32,
    y: u32,
) -> Vec<CpuPixelCandidate> {
    filter_candidates_at_pixel_with_scissor(
        primitives,
        transforms,
        clips,
        camera,
        canvas_camera,
        canvas_primitive_count,
        viewport_extent,
        None,
        node_spans,
        x,
        y,
    )
}

/// 带可选硬件 Scissor 矩形的 CPU 几何粗筛与静态剔除归因。
#[expect(
    clippy::too_many_arguments,
    reason = "Vulkan command recording and capture context forward multiple borrowed handles and metadata"
)]
#[must_use]
pub fn filter_candidates_at_pixel_with_scissor(
    primitives: &[GpuPrimitiveInstance],
    transforms: &[GpuTransform],
    clips: &[GpuClipNode],
    camera: &Camera,
    canvas_camera: Option<&Camera>,
    canvas_primitive_count: u32,
    viewport_extent: (u32, u32),
    active_scissor: Option<vk::Rect2D>,
    node_spans: &[NodePrimitiveSpan],
    x: u32,
    y: u32,
) -> Vec<CpuPixelCandidate> {
    const CHUNK_SIZE: f32 = 4096.0;
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;
    let vp_w = viewport_extent.0 as f32;
    let vp_h = viewport_extent.1 as f32;
    let half_w = vp_w * 0.5;
    let half_h = vp_h * 0.5;
    let outside_viewport_scissor = x >= viewport_extent.0 || y >= viewport_extent.1;
    let outside_active_scissor = active_scissor.is_some_and(|sc| {
        let sx0 = sc.offset.x as f32;
        let sy0 = sc.offset.y as f32;
        let sx1 = sx0 + sc.extent.width as f32;
        let sy1 = sy0 + sc.extent.height as f32;
        px < sx0 || px >= sx1 || py < sy0 || py >= sy1
    });
    let mut candidates = Vec::new();

    for (idx, prim) in primitives.iter().enumerate() {
        let idx_u32 = idx as u32;
        let active_cam = if idx_u32 < canvas_primitive_count {
            canvas_camera.unwrap_or(camera)
        } else {
            camera
        };
        let aabb = primitive_screen_aabb(prim, transforms, active_cam, viewport_extent);
        // 留出 1px 抗锯齿余量，确保边缘图元不会被误漏。
        if px < aabb[0] - 1.0 || px > aabb[2] + 1.0 || py < aabb[1] - 1.0 || py > aabb[3] + 1.0 {
            continue;
        }

        let z = (prim.z_and_opacity >> 16) as u16;
        let opacity_u16 = (prim.z_and_opacity & 0xFFFF) as u16;
        let prim_type = (prim.prim_type_and_flags & 0xFF) as u8;
        let blend_mode = ((prim.prim_type_and_flags >> 8) & 0x03) as u8;

        let extent_x = (aabb[2] - aabb[0]).max(0.0);
        let extent_y = (aabb[3] - aabb[1]).max(0.0);
        let culled_by_viewport =
            aabb[2] < -1.0 || aabb[0] > vp_w + 1.0 || aabb[3] < -1.0 || aabb[1] > vp_h + 1.0;
        let culled_by_subpixel = extent_x * extent_y < 0.5;

        let mut static_reject = None;
        if outside_viewport_scissor || outside_active_scissor {
            static_reject = Some(PixelRejectReason::Scissor);
        } else if culled_by_viewport || culled_by_subpixel {
            static_reject = Some(PixelRejectReason::Culled);
        } else if opacity_u16 == 0 {
            static_reject = Some(PixelRejectReason::ZeroAlpha);
        } else if prim.clip_idx != CLIP_NONE
            && let Some(clip) = clips.get(prim.clip_idx as usize)
        {
            let chunk_bx =
                (prim.chunk_id[0] - active_cam.chunk[0]) as f32 * CHUNK_SIZE - active_cam.local[0];
            let chunk_by =
                (prim.chunk_id[1] - active_cam.chunk[1]) as f32 * CHUNK_SIZE - active_cam.local[1];
            let scale = active_cam.zoom.max(1e-6) * active_cam.dpi_scale.max(1e-6);
            let cmin_x = (chunk_bx + clip.aabb_clip[0]) * scale + half_w;
            let cmin_y = (chunk_by + clip.aabb_clip[1]) * scale + half_h;
            let cmax_x = (chunk_bx + clip.aabb_clip[2]) * scale + half_w;
            let cmax_y = (chunk_by + clip.aabb_clip[3]) * scale + half_h;
            let outside_aabb = px < cmin_x || px > cmax_x || py < cmin_y || py > cmax_y;
            let outside_r0 = !point_inside_rounded_clip_slot(
                (px, py),
                (chunk_bx, chunk_by),
                scale,
                (half_w, half_h),
                clip.rounded_clip_0,
                clip.radii_0,
                clip.corner_n[0],
            );
            let outside_r1 = !point_inside_rounded_clip_slot(
                (px, py),
                (chunk_bx, chunk_by),
                scale,
                (half_w, half_h),
                clip.rounded_clip_1,
                clip.radii_1,
                clip.corner_n[1],
            );
            if outside_aabb || outside_r0 || outside_r1 {
                static_reject = Some(PixelRejectReason::Clipped);
            }
        }

        candidates.push(CpuPixelCandidate {
            primitive_index: idx_u32,
            z,
            node_id: resolve_node_id(node_spans, idx_u32),
            prim_type,
            blend_mode,
            static_reject,
        });
    }

    // 与渲染管线画家算法顺序对齐：按 z 升序，同 z 保持提交顺序。
    candidates.sort_by_key(|c| (c.z, c.primitive_index));
    candidates
}

/// 解析图元在 `opaque_core.vert` 下的不透明核心填充 Alpha（直传 RGBA 或主题 LUT）。
fn resolve_fill_alpha(prim: &GpuPrimitiveInstance, lut_entries: &[[u16; 4]]) -> f32 {
    let flags_bits = (prim.prim_type_and_flags >> 16) as u16;
    if (flags_bits & PrimFlags::DIRECT_RGBA_FILL.0) != 0 {
        let a_byte = (prim.fill_token_or_uv >> 24) & 0xFF;
        return a_byte as f32 / 255.0;
    }
    let idx = (prim.fill_token_or_uv as usize).min(lut_entries.len().saturating_sub(1));
    lut_entries
        .get(idx)
        .map_or(1.0, |rgba| unbound_math::f16::f16_to_f32(rgba[3]))
}

/// 判断图元是否符合 `opaque_core.vert` 深度写入资格且其内缩核心覆盖物理像素 `(px, py)`。
fn covers_opaque_core_at_pixel(
    prim: &GpuPrimitiveInstance,
    transforms: &[GpuTransform],
    camera: &Camera,
    viewport_extent: (u32, u32),
    lut_entries: &[[u16; 4]],
    px: f32,
    py: f32,
) -> bool {
    const CHUNK_SIZE: f32 = 4096.0;
    const CORE_MIN_AREA: f32 = 4096.0;

    let prim_type = (prim.prim_type_and_flags & 0xFF) as u8;
    if prim_type != PrimType::RoundedRect as u8 {
        return false;
    }
    let flags_bits = (prim.prim_type_and_flags >> 16) as u16;
    if (flags_bits
        & (PrimFlags::GRADIENT_LINEAR.0 | PrimFlags::GRADIENT_RADIAL.0 | PrimFlags::CHECKERBOARD.0))
        != 0
    {
        return false;
    }
    let opacity = f32::from((prim.z_and_opacity & 0xFFFF) as u16) / 65535.0;
    if opacity < 0.999 || prim.clip_idx != CLIP_NONE {
        return false;
    }
    if resolve_fill_alpha(prim, lut_entries) < 0.999 {
        return false;
    }
    if prim.size[0] * prim.size[1] < CORE_MIN_AREA {
        return false;
    }
    let max_r = prim
        .corner_radii
        .iter()
        .map(|&bits| unbound_math::f16::f16_to_f32(bits).max(0.0))
        .fold(0.0f32, f32::max);
    let core_w = prim.size[0] - 2.0 * max_r;
    let core_h = prim.size[1] - 2.0 * max_r;
    if core_w <= 1.0 || core_h <= 1.0 {
        return false;
    }

    let chunk_bx = (prim.chunk_id[0] - camera.chunk[0]) as f32 * CHUNK_SIZE - camera.local[0];
    let chunk_by = (prim.chunk_id[1] - camera.chunk[1]) as f32 * CHUNK_SIZE - camera.local[1];
    let scale = camera.zoom.max(1e-6) * camera.dpi_scale.max(1e-6);
    let half_w = viewport_extent.0 as f32 * 0.5;
    let half_h = viewport_extent.1 as f32 * 0.5;

    let tf_idx = (prim.transform_idx & 0x7FFF_FFFF) as usize;
    let (m00, m10, m01, m11, tx, ty) = if let Some(tf) = transforms.get(tf_idx) {
        (
            tf.linear[0],
            tf.linear[1],
            tf.linear[2],
            tf.linear[3],
            tf.translation[0],
            tf.translation[1],
        )
    } else {
        (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
    };
    let eff_ox = chunk_bx + (m00 * prim.local_pos[0] + m01 * prim.local_pos[1] + tx);
    let eff_oy = chunk_by + (m10 * prim.local_pos[0] + m11 * prim.local_pos[1] + ty);
    let lo = max_r;
    let hi_x = prim.size[0] - max_r;
    let hi_y = prim.size[1] - max_r;
    let corners = [(lo, lo), (hi_x, lo), (lo, hi_y), (hi_x, hi_y)];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (cx, cy) in corners {
        let rx = eff_ox + m00 * cx + m01 * cy;
        let ry = eff_oy + m10 * cx + m11 * cy;
        let sx = rx * scale + half_w;
        let sy = ry * scale + half_h;
        min_x = min_x.min(sx);
        min_y = min_y.min(sy);
        max_x = max_x.max(sx);
        max_y = max_y.max(sy);
    }
    px >= min_x && px <= max_x && py >= min_y && py <= max_y
}

/// 标记同 Pass 或前序 Pass 中被更高 Z 的 `opaque_core` 遮挡的候选图元为 `PixelRejectReason::EarlyZ`。
#[expect(
    clippy::too_many_arguments,
    reason = "Early-Z occlusion analysis requires scene geometry, LUT, pass events and target pixel"
)]
pub fn mark_early_z_occluders(
    candidates: &mut [CpuPixelCandidate],
    primitives: &[GpuPrimitiveInstance],
    transforms: &[GpuTransform],
    camera: &Camera,
    canvas_camera: Option<&Camera>,
    canvas_primitive_count: u32,
    viewport_extent: (u32, u32),
    lut_entries: &[[u16; 4]],
    events: &[PassEventNode],
    x: u32,
    y: u32,
) {
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;
    let mut occluders: Vec<(u32, u16)> = Vec::new();
    for cand in candidates.iter() {
        if cand.static_reject.is_some() {
            continue;
        }
        let Some(prim) = primitives.get(cand.primitive_index as usize) else {
            continue;
        };
        let active_cam = if cand.primitive_index < canvas_primitive_count {
            canvas_camera.unwrap_or(camera)
        } else {
            camera
        };
        if covers_opaque_core_at_pixel(
            prim,
            transforms,
            active_cam,
            viewport_extent,
            lut_entries,
            px,
            py,
        ) {
            let ev_id = resolve_primitive_event_id(events, cand.primitive_index, cand.z);
            occluders.push((ev_id, cand.z));
        }
    }
    if occluders.is_empty() {
        return;
    }
    for cand in candidates.iter_mut() {
        if cand.static_reject.is_some() {
            continue;
        }
        let cand_ev = resolve_primitive_event_id(events, cand.primitive_index, cand.z);
        if occluders
            .iter()
            .any(|&(occ_ev, occ_z)| occ_ev <= cand_ev && occ_z > cand.z)
        {
            cand.static_reject = Some(PixelRejectReason::EarlyZ);
        }
    }
}

/// 从已捕获的 RT 纹理读回单个物理像素 `(x, y)` 的 `[r, g, b, a]` 浮点值。
///
/// # Errors
/// 透传纹理回读错误。
pub fn readback_single_pixel_rgba(
    gpu: &Gpu,
    tex: &CapturedRtTexture,
    x: u32,
    y: u32,
) -> Result<[f32; 4], GpuError> {
    let bytes = tex.readback_color_bytes(gpu)?;
    let (w, h) = (tex.meta.width, tex.meta.height);
    if w == 0 || h == 0 {
        return Ok([0.0; 4]);
    }
    let cx = x.min(w - 1) as usize;
    let cy = y.min(h - 1) as usize;
    let offset = (cy * (w as usize) + cx) * 4;
    if offset + 4 > bytes.len() {
        return Ok([0.0; 4]);
    }
    Ok(decode_pixel_rgba_f32(
        tex.meta.format,
        [
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ],
    ))
}

/// 根据单个候选图元及其前后读回 RGBA 构造确定性 `PixelHistoryEntry`。
#[must_use]
pub fn build_ui_primitive_entry(
    event_id: u32,
    candidate: &CpuPixelCandidate,
    before_rgba: [f32; 4],
    after_rgba: [f32; 4],
) -> PixelHistoryEntry {
    let changed = rgba_changed(before_rgba, after_rgba);
    let (passed, reject_reason) = if let Some(reason) = candidate.static_reject {
        (false, Some(reason))
    } else if changed {
        (true, None)
    } else {
        // 几何命中但输出未变：可能被 Early-Z 或纯透明边缘/相同颜色覆盖，归类为 ZeroAlpha。
        (false, Some(PixelRejectReason::ZeroAlpha))
    };

    PixelHistoryEntry {
        event_id,
        kind: PixelHistoryKind::UiPrimitive {
            primitive_index: candidate.primitive_index,
            node_id: candidate.node_id,
            prim_type: candidate.prim_type,
            blend_mode: candidate.blend_mode,
            passed,
            reject_reason,
        },
        before_rgba,
        after_rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::PrimType;

    #[test]
    fn even_aligned_2x2_scissor_always_aligns_to_even_quad() {
        let s_odd = even_aligned_2x2_scissor(13, 27, (128, 128));
        assert_eq!(s_odd.offset.x, 12);
        assert_eq!(s_odd.offset.y, 26);
        assert_eq!(s_odd.extent.width, 2);
        assert_eq!(s_odd.extent.height, 2);

        let s_even = even_aligned_2x2_scissor(14, 28, (128, 128));
        assert_eq!(s_even.offset.x, 14);
        assert_eq!(s_even.offset.y, 28);
        assert_eq!(s_even.extent.width, 2);
        assert_eq!(s_even.extent.height, 2);

        // 边界退化至 1×1 时不越界。
        let s_edge = even_aligned_2x2_scissor(100, 100, (1, 1));
        assert_eq!(s_edge.offset.x, 0);
        assert_eq!(s_edge.offset.y, 0);
        assert_eq!(s_edge.extent.width, 1);
        assert_eq!(s_edge.extent.height, 1);
    }

    #[test]
    fn filter_candidates_detects_clip_and_node_span() {
        let prims = vec![
            GpuPrimitiveInstance {
                local_pos: [10.0, 10.0],
                size: [50.0, 50.0],
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(20, 1.0),
                prim_type_and_flags: PrimType::RoundedRect as u32,
                clip_idx: 0,
                ..GpuPrimitiveInstance::default()
            },
            GpuPrimitiveInstance {
                local_pos: [10.0, 10.0],
                size: [50.0, 50.0],
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
                prim_type_and_flags: PrimType::RoundedRect as u32,
                clip_idx: CLIP_NONE,
                ..GpuPrimitiveInstance::default()
            },
        ];
        let clips = vec![GpuClipNode::from_aabb([10.0, 10.0, 20.0, 20.0])];
        let spans = vec![
            NodePrimitiveSpan {
                node_id: 101,
                start_primitive: 0,
                end_primitive: 1,
            },
            NodePrimitiveSpan {
                node_id: 202,
                start_primitive: 1,
                end_primitive: 2,
            },
        ];
        let cam = Camera::ui((128.0, 128.0), 1.0);
        let cands = filter_candidates_at_pixel(
            &prims,
            &[],
            &clips,
            &cam,
            None,
            0,
            (128, 128),
            &spans,
            30,
            30,
        );
        assert_eq!(cands.len(), 2);
        // z=10 排在 z=20 之前。
        assert_eq!(cands[0].primitive_index, 1);
        assert_eq!(cands[0].node_id, Some(202));
        assert_eq!(cands[0].static_reject, None);

        assert_eq!(cands[1].primitive_index, 0);
        assert_eq!(cands[1].node_id, Some(101));
        assert_eq!(cands[1].static_reject, Some(PixelRejectReason::Clipped));
    }

    #[test]
    fn resolve_event_ids_matches_pass_ranges_and_split_z() {
        let events = vec![
            PassEventNode {
                event_id: 0,
                parent_id: None,
                name: "FrameRoot".to_string(),
                kind: PassEventKind::FrameRoot,
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 0,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            PassEventNode {
                event_id: 3,
                parent_id: Some(0),
                name: "CanvasPass".to_string(),
                kind: PassEventKind::CanvasPass { pass_index: 0 },
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 2,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            PassEventNode {
                event_id: 7,
                parent_id: Some(0),
                name: "UiPass(0..30)".to_string(),
                kind: PassEventKind::UiPass {
                    pass_index: 1,
                    min_z: 0,
                    max_z: 30,
                },
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 2,
                primitive_count: 4,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            PassEventNode {
                event_id: 8,
                parent_id: Some(0),
                name: "BackdropComposite(split_z=30)".to_string(),
                kind: PassEventKind::BackdropComposite { split_z: 30 },
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 0,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            PassEventNode {
                event_id: 12,
                parent_id: Some(0),
                name: "UiPass(30..inf)".to_string(),
                kind: PassEventKind::UiPass {
                    pass_index: 2,
                    min_z: 30,
                    max_z: 0,
                },
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 2,
                primitive_count: 4,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
        ];

        assert_eq!(resolve_primitive_event_id(&events, 1, 50), 3);
        assert_eq!(resolve_primitive_event_id(&events, 2, 10), 7);
        assert_eq!(resolve_primitive_event_id(&events, 3, 29), 7);
        assert_eq!(resolve_primitive_event_id(&events, 3, 30), 12);
        assert_eq!(resolve_primitive_event_id(&events, 5, 100), 12);
        assert_eq!(resolve_backdrop_event_id(&events, 30), 8);
        assert_eq!(resolve_primitive_event_id(&[], 0, 10), 1);
        assert_eq!(resolve_backdrop_event_id(&[], 30), 2);
    }

    #[test]
    fn filter_and_early_z_distinguish_scissor_culled_zero_alpha_clipped_and_early_z() {
        let cam = Camera::ui((128.0, 128.0), 1.0);
        let mut lut = vec![[0u16; 4]; 16];
        lut[1] = [
            unbound_math::f16::f32_to_f16(1.0),
            unbound_math::f16::f32_to_f16(1.0),
            unbound_math::f16::f32_to_f16(1.0),
            unbound_math::f16::f32_to_f16(1.0),
        ];
        let prims = vec![
            // 0: 亚像素图元 (0.4 x 0.4 < 0.5 px²) -> Culled
            GpuPrimitiveInstance {
                local_pos: [30.0, 30.0],
                size: [0.4, 0.4],
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(5, 1.0),
                prim_type_and_flags: PrimType::RoundedRect as u32,
                clip_idx: CLIP_NONE,
                fill_token_or_uv: 1,
                ..GpuPrimitiveInstance::default()
            },
            // 1: 零透明度 -> ZeroAlpha
            GpuPrimitiveInstance {
                local_pos: [10.0, 10.0],
                size: [80.0, 80.0],
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 0.0),
                prim_type_and_flags: PrimType::RoundedRect as u32,
                clip_idx: CLIP_NONE,
                fill_token_or_uv: 1,
                ..GpuPrimitiveInstance::default()
            },
            // 2: 被 80x80 不透明核心遮挡的低 Z 图元 -> EarlyZ
            GpuPrimitiveInstance {
                local_pos: [10.0, 10.0],
                size: [80.0, 80.0],
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(15, 1.0),
                prim_type_and_flags: PrimType::RoundedRect as u32,
                clip_idx: CLIP_NONE,
                fill_token_or_uv: 1,
                ..GpuPrimitiveInstance::default()
            },
            // 3: 80x80 不透明核心 (z=20) -> 通过
            GpuPrimitiveInstance {
                local_pos: [10.0, 10.0],
                size: [80.0, 80.0],
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(20, 1.0),
                prim_type_and_flags: PrimType::RoundedRect as u32,
                clip_idx: CLIP_NONE,
                fill_token_or_uv: 1,
                ..GpuPrimitiveInstance::default()
            },
        ];

        let mut cands =
            filter_candidates_at_pixel(&prims, &[], &[], &cam, None, 0, (128, 128), &[], 30, 30);
        mark_early_z_occluders(
            &mut cands,
            &prims,
            &[],
            &cam,
            None,
            0,
            (128, 128),
            &lut,
            &[],
            30,
            30,
        );
        assert_eq!(cands.len(), 4);
        assert_eq!(cands[0].static_reject, Some(PixelRejectReason::Culled));
        assert_eq!(cands[1].static_reject, Some(PixelRejectReason::ZeroAlpha));
        assert_eq!(cands[2].static_reject, Some(PixelRejectReason::EarlyZ));
        assert_eq!(cands[3].static_reject, None);

        // 视口外像素 -> Scissor
        let scissor_cands =
            filter_candidates_at_pixel(&prims, &[], &[], &cam, None, 0, (128, 128), &[], 200, 200);
        for c in &scissor_cands {
            assert_eq!(c.static_reject, Some(PixelRejectReason::Scissor));
        }
        let custom_scissor_cands = filter_candidates_at_pixel_with_scissor(
            &prims,
            &[],
            &[],
            &cam,
            None,
            0,
            (128, 128),
            Some(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D {
                    width: 20,
                    height: 20,
                },
            }),
            &[],
            30,
            30,
        );
        assert_eq!(custom_scissor_cands.len(), 4);
        for c in &custom_scissor_cands {
            assert_eq!(c.static_reject, Some(PixelRejectReason::Scissor));
        }
    }

    #[test]
    fn build_ui_primitive_entry_sets_passed_and_reject_reason() {
        let cand = CpuPixelCandidate {
            primitive_index: 3,
            z: 5,
            node_id: Some(42),
            prim_type: 0,
            blend_mode: 0,
            static_reject: None,
        };
        let entry = build_ui_primitive_entry(7, &cand, [0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(entry.event_id, 7);
        match entry.kind {
            PixelHistoryKind::UiPrimitive {
                primitive_index,
                node_id,
                passed,
                reject_reason,
                ..
            } => {
                assert_eq!(primitive_index, 3);
                assert_eq!(node_id, Some(42));
                assert!(passed);
                assert_eq!(reject_reason, None);
            }
            _ => panic!("expected UiPrimitive"),
        }
    }
}
