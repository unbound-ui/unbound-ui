//! 爆炸视图（Exploded View）宿主运行时状态机、层级压实侧表、无锁三轨仲裁与冻结过渡。
//!
//! 严格遵循 ADR-0108（轻量真 3D 透视投影、关闭态零开销）、ADR-0093（不引入外部 3D 依赖）、
//! ADR-0103（动画收敛与冻结静止态零空闲自激重绘）与 ADR-0062（HUD 滚动容器显式 `Ephemeral`）。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_devtools::{
    DevToolsSnapshot, ExplodedCameraPreset as HudCameraPreset, ExplodedGroupingMode,
    ExplodedHudControl, ExplodedHudLayerRow, ExplodedHudLayout, ExplodedHudState,
    ExplodedProjectionMode as HudProjectionMode, ExplodedZBand,
};
use unbound_gpu::{
    BlendMode, CLIP_NONE, EXPLODED_FLAG_BACK_FACE_VIEW, EXPLODED_FLAG_HIDE_SHADOWS,
    ExplodedStageStyle, ExplodedViewConfig, ExplodedWireframeConfig, GpuClipNode, GpuPayload,
    GpuPrimitiveInstance, GpuTransform, PrimFlags, PrimType, SubElement, pack_exploded_layer_entry,
    pack_rgba8,
};
use unbound_input::{
    EXPLODED_Z_SPACING_MAX, EXPLODED_Z_SPACING_MIN, ExplodedCamera, ExplodedCameraPreset,
    ExplodedPlaneHit, ExplodedProjection, ExplodedRaycastResolver, HitRegion, PointerButton,
};
use unbound_math::{Rect, Vec2};
use unbound_theme::{Palette, Token};
use unbound_widgets::BackdropRequest;
use unbound_world::NodeId;

use crate::exploded_layers::{
    ExplodedLayerInfo, analyze_exploded_layers, apply_hidden_layers, fill_layer_node_metadata,
    merge_redundant_backgrounds, prune_hidden_layers,
};

/// 展开/退出/预设/聚焦平滑过渡时长（秒，`220ms` Ease-Out-Cubic）。
pub const EXPLODED_TRANSITION_DURATION_SECS: f32 = 0.220;

/// 拖拽判定死区（逻辑像素）：位移达到 `>= 4.0px` 进入轨道旋转/平移并吞噬配对 `pointer_up`，
/// `< 4.0px` 放行常规右键上下文菜单点击或 `Shift+右键`/`Alt+左键` 拾取。
pub const EXPLODED_DRAG_SLOP_PX: f32 = 4.0;

/// 轨道旋转灵敏度（度 / 逻辑像素）。
pub const EXPLODED_ORBIT_DEG_PER_PX: f32 = 0.35;

/// 顶栏 HUD 胶囊安全区高度（含上下内缩边距，供 `ExplodedCamera::fit_to_stack` 扣除）。
pub const EXPLODED_FIT_HUD_TOP_PX: f32 = unbound_devtools::EXPLODED_HUD_TOP_HEIGHT + 16.0;

/// 底栏 HUD 胶囊安全区高度（含上下内缩边距，供 `ExplodedCamera::fit_to_stack` 扣除）。
pub const EXPLODED_FIT_HUD_BOTTOM_PX: f32 = unbound_devtools::EXPLODED_HUD_BOTTOM_HEIGHT + 16.0;

/// `ExplodedCamera::fit_to_stack` 视口安全边距比例。
pub const EXPLODED_FIT_MARGIN_RATIO: f32 = 0.06;

/// 爆炸视图生命周期阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ExplodedPhase {
    /// 完全关闭（零分配、零管线编译、零热路径开销）。
    #[default]
    Off,
    /// 激活态（含进入/预设/聚焦过渡中与稳态）。
    Active,
    /// 退出收起过渡中（归零回 2D 平面后自动回到 `Off` 并彻底清理）。
    Exiting,
}

/// 单条发射记录的原始层级元组（供压实算法消费）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RawLayerTag {
    pub z_band: ExplodedZBand,
    pub z_base: u16,
    pub depth: u16,
    pub node: NodeId,
}

impl RawLayerTag {
    /// 根据分组模式导出用于排序去重的离散键。
    #[inline]
    #[must_use]
    pub const fn sort_key(self, mode: ExplodedGroupingMode) -> (u8, u16, u16) {
        let band_rank = zband_rank(self.z_band);
        match mode {
            ExplodedGroupingMode::TreeDepth => (band_rank, self.z_base, self.depth),
            ExplodedGroupingMode::ZBandOnly => (band_rank, 0, 0),
        }
    }
}

/// 将 `ExplodedZBand` 映射为严格单调的排序序数。
#[inline]
#[must_use]
pub const fn zband_rank(band: ExplodedLayerTier) -> u8 {
    match band {
        ExplodedLayerTier::Flow => 0,
        ExplodedLayerTier::GlobalIsland => 1,
        ExplodedLayerTier::TransientPopup => 2,
        ExplodedLayerTier::ModalStack => 3,
        ExplodedLayerTier::TopMost => 4,
    }
}

/// 单帧非空有序压实与跨 `LayerTier` `+1` 空档插入的结果。
#[derive(Clone, Debug, Default)]
pub struct LayerCompactionResult {
    /// 与 `collector.primitives` 宿主段一一对应的紧凑层级侧表（低 16 位层号）。
    pub prim_layers: Vec<u32>,
    /// 与 `collector.canvas_primitives` 一一对应的紧凑层级侧表。
    pub canvas_prim_layers: Vec<u32>,
    /// 与宿主 `HitRegion` 一一对应的压实层号。
    pub region_layers: Vec<u16>,
    /// 节点 → `(压实层号, 所属 LayerTier)` 映射。
    pub node_layers: FxHashMap<NodeId, (u16, ExplodedLayerTier)>,
    /// 实际发射了可见图元的节点集合（用于检查器 3D 拾取穿透透明包装壳）。
    pub node_has_visible_prims: FxHashSet<NodeId>,
    /// 严格升序去重后的全部非空压实层号。
    pub active_layers: Vec<u16>,
    /// 位于 `LayerTier` 切换边界之后的首个层号列表（供 `Layer Wireframe` 加强对比）。
    pub zband_boundary_layers: Vec<u16>,
    /// 本帧非空层总数（至少为 1 当存在任意层时；空场景为 0）。
    pub layer_count: u16,
    /// `Popup` 分区对应的压实层号（供独立原生 OS 浮窗 3D 线框占位对齐）。
    pub popup_layer: u16,
}

/// 对单次发射循环采集的原始图元/画布/命中区层级标签执行非空有序压实，
/// 并在相邻 `LayerTier` 切换边界插入 `+1` 个视觉空档（绝不硬截断层号）。
#[must_use]
pub fn compact_exploded_layers(
    raw_prim_tags: &[RawLayerTag],
    raw_canvas_tags: &[RawLayerTag],
    raw_region_tags: &[RawLayerTag],
    mode: ExplodedGroupingMode,
) -> LayerCompactionResult {
    let mut keys: Vec<(u8, u16, u16)> = Vec::with_capacity(
        raw_prim_tags
            .len()
            .saturating_add(raw_canvas_tags.len())
            .saturating_add(raw_region_tags.len())
            .min(512),
    );
    for tag in raw_prim_tags
        .iter()
        .chain(raw_canvas_tags.iter())
        .chain(raw_region_tags.iter())
    {
        keys.push(tag.sort_key(mode));
    }
    keys.sort_unstable();
    keys.dedup();

    let mut key_to_layer: FxHashMap<(u8, u16, u16), u16> =
        FxHashMap::with_capacity_and_hasher(keys.len(), Default::default());
    let mut active_layers: Vec<u16> = Vec::with_capacity(keys.len());
    let mut zband_boundary_layers: Vec<u16> = Vec::new();
    let mut current_layer: u16 = 0;
    let mut prev_band: Option<u8> = None;

    for (idx, &k) in keys.iter().enumerate() {
        if idx > 0 {
            if prev_band.is_some_and(|b| b != k.0) {
                // 相邻 LayerTier 切换边界额外插入 +1 个 z_spacing 视觉空档。
                current_layer = current_layer.saturating_add(2);
                zband_boundary_layers.push(current_layer);
            } else {
                current_layer = current_layer.saturating_add(1);
            }
        }
        prev_band = Some(k.0);
        key_to_layer.insert(k, current_layer);
        active_layers.push(current_layer);
    }

    let mut node_layers: FxHashMap<NodeId, (u16, ExplodedLayerTier)> = FxHashMap::default();
    let mut node_has_visible_prims: FxHashSet<NodeId> = FxHashSet::default();

    let mut prim_layers = Vec::with_capacity(raw_prim_tags.len());
    for tag in raw_prim_tags {
        let layer = key_to_layer.get(&tag.sort_key(mode)).copied().unwrap_or(0);
        prim_layers.push(pack_exploded_layer_entry(layer, 0));
        node_has_visible_prims.insert(tag.node);
        node_layers
            .entry(tag.node)
            .and_modify(|e| {
                if layer > e.0 {
                    *e = (layer, tag.z_band);
                }
            })
            .or_insert((layer, tag.z_band));
    }

    let mut canvas_prim_layers = Vec::with_capacity(raw_canvas_tags.len());
    for tag in raw_canvas_tags {
        let layer = key_to_layer.get(&tag.sort_key(mode)).copied().unwrap_or(0);
        canvas_prim_layers.push(pack_exploded_layer_entry(layer, 0));
        node_has_visible_prims.insert(tag.node);
        node_layers
            .entry(tag.node)
            .and_modify(|e| {
                if layer > e.0 {
                    *e = (layer, tag.z_band);
                }
            })
            .or_insert((layer, tag.z_band));
    }

    let mut region_layers = Vec::with_capacity(raw_region_tags.len());
    for tag in raw_region_tags {
        let layer = key_to_layer.get(&tag.sort_key(mode)).copied().unwrap_or(0);
        region_layers.push(layer);
        node_layers.entry(tag.node).or_insert((layer, tag.z_band));
    }

    // 计算 Popup 占位层号：若已有 Popup 层取其最高层；否则取低于 Popup 分区的最高层 + 2（含 LayerTier 空档）。
    let popup_rank = zband_rank(ExplodedLayerTier::TransientPopup);
    let popup_layer = keys
        .iter()
        .rev()
        .find(|k| k.0 == popup_rank)
        .and_then(|k| key_to_layer.get(k).copied())
        .unwrap_or_else(|| {
            let max_below = keys
                .iter()
                .rev()
                .find(|k| k.0 < popup_rank)
                .and_then(|k| key_to_layer.get(k).copied());
            match max_below {
                Some(l) => l.saturating_add(2),
                None => 0,
            }
        });

    let layer_count = u16::try_from(active_layers.len()).unwrap_or(u16::MAX);

    LayerCompactionResult {
        prim_layers,
        canvas_prim_layers,
        region_layers,
        node_layers,
        node_has_visible_prims,
        active_layers,
        zband_boundary_layers,
        layer_count,
        popup_layer,
    }
}

/// 判断图元切片（含画布图元）中是否存在至少两个不同的 `depth_u16()` 深度层级。
#[must_use]
pub fn primitives_have_distinct_z16(
    primitives: &[GpuPrimitiveInstance],
    canvas_primitives: &[GpuPrimitiveInstance],
) -> bool {
    let mut first: Option<u16> = None;
    for prim in primitives.iter().chain(canvas_primitives.iter()) {
        let z = prim.depth_u16();
        match first {
            None => first = Some(z),
            Some(prev) if prev != z => return true,
            Some(_) => {}
        }
    }
    false
}

/// 按分组模式将原始 `u16` 绘制深度转换为 `(band_rank, z_key)` 排序键。
#[inline]
#[must_use]
const fn z16_sort_key(z16: u16, mode: ExplodedGroupingMode) -> (u8, u16) {
    let band_rank = zband_rank(ExplodedZBand::from_z(z16));
    match mode {
        ExplodedGroupingMode::TreeDepth => (band_rank, z16),
        ExplodedGroupingMode::ZBandOnly => (band_rank, 0),
    }
}

/// 非 `ViewBuilder` 场景（直接向 `SceneCollector` 推入图元与热区）CPU 侧 `z16` 回退压实：
/// 按 `(ZBand, z16)`（`ZBandOnly` 按 `LayerTier`）去重压实生成 `prim_layers`、`active_layers`、
/// `zband_boundary_layers` 并保留相邻 `LayerTier` `+1` 空档；同步按 `HitRegion::z` 映射全部
/// 非 `DEBUG_LAYER` 宿主 `HitRegion::exploded_layer`，确保 GPU、HUD 与 3D 射线 100% 同源。
/// 混合场景统一压实（`ViewBuilder` 已打标前缀 + 尾部未打标 `z16` 图元/画布/热区）：
/// 将已打标项与尾部未打标项归入同一 `(band_rank, z_base, depth)` 离散键空间统一排序压实，
/// 同步产出 `prim_layers`、`canvas_prim_layers`、`region_layers`、`active_layers` 与 `layer_count`，
/// 保证 GPU、CPU、HUD 与 3D 射线 100% 同源。
#[must_use]
pub fn compact_exploded_layers_unified(
    raw_prim_tags: &[RawLayerTag],
    raw_canvas_tags: &[RawLayerTag],
    raw_region_tags: &[RawLayerTag],
    primitives: &[GpuPrimitiveInstance],
    canvas_primitives: &[GpuPrimitiveInstance],
    regions: &[HitRegion],
    mode: ExplodedGroupingMode,
) -> LayerCompactionResult {
    let mut keys: Vec<(u8, u16, u16)> = Vec::with_capacity(
        primitives
            .len()
            .saturating_add(canvas_primitives.len())
            .saturating_add(regions.len())
            .min(512),
    );
    let z16_to_key = |z16: u16| -> (u8, u16, u16) {
        let (band, z_ord) = z16_sort_key(z16, mode);
        (band, z_ord, 0)
    };
    for (idx, prim) in primitives.iter().enumerate() {
        let k = raw_prim_tags
            .get(idx)
            .map(|t| t.sort_key(mode))
            .unwrap_or_else(|| z16_to_key(prim.depth_u16()));
        keys.push(k);
    }
    for (idx, prim) in canvas_primitives.iter().enumerate() {
        let k = raw_canvas_tags
            .get(idx)
            .map(|t| t.sort_key(mode))
            .unwrap_or_else(|| z16_to_key(prim.depth_u16()));
        keys.push(k);
    }
    for (idx, region) in regions.iter().enumerate() {
        if region.layer == unbound_input::DEBUG_LAYER {
            continue;
        }
        let k = raw_region_tags
            .get(idx)
            .map(|t| t.sort_key(mode))
            .unwrap_or_else(|| z16_to_key(u16::try_from(region.z).unwrap_or(u16::MAX)));
        keys.push(k);
    }
    keys.sort_unstable();
    keys.dedup();

    let mut key_to_layer: FxHashMap<(u8, u16, u16), u16> =
        FxHashMap::with_capacity_and_hasher(keys.len(), Default::default());
    let mut active_layers: Vec<u16> = Vec::with_capacity(keys.len());
    let mut zband_boundary_layers: Vec<u16> = Vec::new();
    let mut current_layer: u16 = 0;
    let mut prev_band: Option<u8> = None;

    for (idx, &k) in keys.iter().enumerate() {
        if idx > 0 {
            if prev_band.is_some_and(|b| b != k.0) {
                current_layer = current_layer.saturating_add(2);
                zband_boundary_layers.push(current_layer);
            } else {
                current_layer = current_layer.saturating_add(1);
            }
        }
        prev_band = Some(k.0);
        key_to_layer.insert(k, current_layer);
        active_layers.push(current_layer);
    }

    let mut node_layers: FxHashMap<NodeId, (u16, ExplodedLayerTier)> = FxHashMap::default();
    let mut node_has_visible_prims: FxHashSet<NodeId> = FxHashSet::default();
    let fallback_layer = active_layers.first().copied().unwrap_or(0);

    let mut prim_layers = Vec::with_capacity(primitives.len());
    for (idx, prim) in primitives.iter().enumerate() {
        let k = raw_prim_tags
            .get(idx)
            .map(|t| t.sort_key(mode))
            .unwrap_or_else(|| z16_to_key(prim.depth_u16()));
        let layer = key_to_layer.get(&k).copied().unwrap_or(fallback_layer);
        prim_layers.push(pack_exploded_layer_entry(layer, 0));
        if let Some(tag) = raw_prim_tags.get(idx) {
            node_has_visible_prims.insert(tag.node);
            node_layers
                .entry(tag.node)
                .and_modify(|e| {
                    if layer > e.0 {
                        *e = (layer, tag.z_band);
                    }
                })
                .or_insert((layer, tag.z_band));
        }
    }

    let mut canvas_prim_layers = Vec::with_capacity(canvas_primitives.len());
    for (idx, prim) in canvas_primitives.iter().enumerate() {
        let k = raw_canvas_tags
            .get(idx)
            .map(|t| t.sort_key(mode))
            .unwrap_or_else(|| z16_to_key(prim.depth_u16()));
        let layer = key_to_layer.get(&k).copied().unwrap_or(fallback_layer);
        canvas_prim_layers.push(pack_exploded_layer_entry(layer, 0));
        if let Some(tag) = raw_canvas_tags.get(idx) {
            node_has_visible_prims.insert(tag.node);
            node_layers
                .entry(tag.node)
                .and_modify(|e| {
                    if layer > e.0 {
                        *e = (layer, tag.z_band);
                    }
                })
                .or_insert((layer, tag.z_band));
        }
    }

    let mut region_layers = Vec::with_capacity(regions.len());
    for (idx, region) in regions.iter().enumerate() {
        if region.layer == unbound_input::DEBUG_LAYER {
            region_layers.push(0);
            continue;
        }
        let k = raw_region_tags
            .get(idx)
            .map(|t| t.sort_key(mode))
            .unwrap_or_else(|| z16_to_key(u16::try_from(region.z).unwrap_or(u16::MAX)));
        let layer = key_to_layer.get(&k).copied().unwrap_or(fallback_layer);
        region_layers.push(layer);
        if let Some(tag) = raw_region_tags.get(idx) {
            node_layers.entry(tag.node).or_insert((layer, tag.z_band));
        }
    }

    let popup_rank = zband_rank(ExplodedLayerTier::TransientPopup);
    let popup_layer = keys
        .iter()
        .filter(|k| k.0 == popup_rank)
        .filter_map(|k| key_to_layer.get(k).copied())
        .next()
        .unwrap_or_else(|| active_layers.last().copied().unwrap_or(0).saturating_add(2));

    let layer_count = u16::try_from(active_layers.len()).unwrap_or(u16::MAX);
    LayerCompactionResult {
        prim_layers,
        canvas_prim_layers,
        region_layers,
        node_layers,
        node_has_visible_prims,
        active_layers,
        zband_boundary_layers,
        layer_count,
        popup_layer,
    }
}

#[must_use]
pub fn compact_exploded_layers_from_z16(
    primitives: &[GpuPrimitiveInstance],
    canvas_primitives: &[GpuPrimitiveInstance],
    regions: &[HitRegion],
    mode: ExplodedGroupingMode,
) -> LayerCompactionResult {
    let mut keys: Vec<(u8, u16)> = Vec::with_capacity(
        primitives
            .len()
            .saturating_add(canvas_primitives.len())
            .min(512),
    );
    for prim in primitives.iter().chain(canvas_primitives.iter()) {
        keys.push(z16_sort_key(prim.depth_u16(), mode));
    }
    // 若场景仅含热区而无图元，兜底使用非 DEBUG_LAYER 热区深度建表。
    if keys.is_empty() {
        for region in regions {
            if region.layer != unbound_input::DEBUG_LAYER {
                let z16 = u16::try_from(region.z).unwrap_or(u16::MAX);
                keys.push(z16_sort_key(z16, mode));
            }
        }
    }
    keys.sort_unstable();
    keys.dedup();

    let mut key_to_layer: FxHashMap<(u8, u16), u16> =
        FxHashMap::with_capacity_and_hasher(keys.len(), Default::default());
    let mut active_layers: Vec<u16> = Vec::with_capacity(keys.len());
    let mut zband_boundary_layers: Vec<u16> = Vec::new();
    let mut current_layer: u16 = 0;
    let mut prev_band: Option<u8> = None;

    for (idx, &k) in keys.iter().enumerate() {
        if idx > 0 {
            if prev_band.is_some_and(|b| b != k.0) {
                current_layer = current_layer.saturating_add(2);
                zband_boundary_layers.push(current_layer);
            } else {
                current_layer = current_layer.saturating_add(1);
            }
        }
        prev_band = Some(k.0);
        key_to_layer.insert(k, current_layer);
        active_layers.push(current_layer);
    }

    let lookup_nearest_layer = |key: (u8, u16)| -> u16 {
        if let Some(&exact) = key_to_layer.get(&key) {
            return exact;
        }
        if keys.is_empty() {
            return 0;
        }
        let pos = keys.partition_point(|&k| k <= key);
        let chosen_key = if pos > 0 { keys[pos - 1] } else { keys[0] };
        key_to_layer.get(&chosen_key).copied().unwrap_or(0)
    };

    let mut prim_layers = Vec::with_capacity(primitives.len());
    for prim in primitives {
        let layer = lookup_nearest_layer(z16_sort_key(prim.depth_u16(), mode));
        prim_layers.push(pack_exploded_layer_entry(layer, 0));
    }

    let mut canvas_prim_layers = Vec::with_capacity(canvas_primitives.len());
    for prim in canvas_primitives {
        let layer = lookup_nearest_layer(z16_sort_key(prim.depth_u16(), mode));
        canvas_prim_layers.push(pack_exploded_layer_entry(layer, 0));
    }

    let mut region_layers = Vec::with_capacity(regions.len());
    for region in regions {
        if region.layer == unbound_input::DEBUG_LAYER {
            region_layers.push(0);
        } else {
            let z16 = u16::try_from(region.z).unwrap_or(u16::MAX);
            let layer = lookup_nearest_layer(z16_sort_key(z16, mode));
            region_layers.push(layer);
        }
    }

    let popup_rank = zband_rank(ExplodedLayerTier::TransientPopup);
    let popup_layer = keys
        .iter()
        .rev()
        .find(|k| k.0 == popup_rank)
        .and_then(|k| key_to_layer.get(k).copied())
        .unwrap_or_else(|| {
            let max_below = keys
                .iter()
                .rev()
                .find(|k| k.0 < popup_rank)
                .and_then(|k| key_to_layer.get(k).copied());
            match max_below {
                Some(l) => l.saturating_add(2),
                None => 0,
            }
        });

    let layer_count = u16::try_from(active_layers.len()).unwrap_or(u16::MAX);

    LayerCompactionResult {
        prim_layers,
        canvas_prim_layers,
        region_layers,
        node_layers: FxHashMap::default(),
        node_has_visible_prims: FxHashSet::default(),
        active_layers,
        zband_boundary_layers,
        layer_count,
        popup_layer,
    }
}

/// 相机平滑过渡快照（`220ms` Ease-Out-Cubic 缓动端点）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CameraAnimSnapshot {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub zoom: f32,
    pub pan_offset: Vec2,
    pub target_z: f32,
    pub z_spacing: f32,
}

impl CameraAnimSnapshot {
    #[must_use]
    pub const fn from_camera(cam: &ExplodedCamera) -> Self {
        Self {
            yaw_deg: cam.yaw_deg,
            pitch_deg: cam.pitch_deg,
            zoom: cam.zoom,
            pan_offset: cam.pan_offset,
            target_z: cam.target_z,
            z_spacing: cam.z_spacing,
        }
    }

    pub fn apply_to(&self, cam: &mut ExplodedCamera) {
        cam.yaw_deg = self.yaw_deg.rem_euclid(360.0);
        cam.pitch_deg = self.pitch_deg.clamp(
            unbound_input::EXPLODED_PITCH_MIN_DEG,
            unbound_input::EXPLODED_PITCH_MAX_DEG,
        );
        cam.set_zoom(self.zoom);
        cam.pan_offset = self.pan_offset;
        cam.target_z = self.target_z;
        cam.set_z_spacing(self.z_spacing);
    }

    #[must_use]
    pub fn lerp(self, to: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        // 偏航角走最短圆弧插值，避免跨越 0°/360° 时反向绕大圈。
        let mut dyaw = (to.yaw_deg - self.yaw_deg).rem_euclid(360.0);
        if dyaw > 180.0 {
            dyaw -= 360.0;
        }
        Self {
            yaw_deg: (self.yaw_deg + dyaw * t).rem_euclid(360.0),
            pitch_deg: self.pitch_deg + (to.pitch_deg - self.pitch_deg) * t,
            zoom: self.zoom + (to.zoom - self.zoom) * t,
            pan_offset: Vec2::new(
                self.pan_offset.x + (to.pan_offset.x - self.pan_offset.x) * t,
                self.pan_offset.y + (to.pan_offset.y - self.pan_offset.y) * t,
            ),
            target_z: self.target_z + (to.target_z - self.target_z) * t,
            z_spacing: self.z_spacing + (to.z_spacing - self.z_spacing) * t,
        }
    }
}

/// 爆炸视图相机平滑过渡状态。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedCameraTransition {
    pub from: CameraAnimSnapshot,
    pub to: CameraAnimSnapshot,
    pub elapsed: f32,
    pub duration: f32,
    pub exiting: bool,
}

impl ExplodedCameraTransition {
    /// 计算 Ease-Out-Cubic 进度：`1 - (1 - t)^3`。
    #[inline]
    #[must_use]
    pub fn eased_t(&self) -> f32 {
        if self.duration <= 1e-6 {
            return 1.0;
        }
        let u = (self.elapsed / self.duration).clamp(0.0, 1.0);
        let inv = 1.0 - u;
        1.0 - inv * inv * inv
    }
}

/// 无锁三轨相机手势状态机。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum ExplodedCameraGesture {
    #[default]
    None,
    /// 右键按下待定：位移 `> 3px` 转 `Orbit`（无 Shift）或 `Pan`（含 Shift）并吞噬配对 `pointer_up`；
    /// 位移 `<= 3px` 在抬起时按常规右键放行宿主或触发 `Shift+右键 inspect_at`。
    PendingRight { start: Vec2, shift: bool },
    /// `Alt + 左键` 按下待定：位移 `> 3px` 转 `Orbit`；`<= 3px` 在抬起时选中并展开 Elements 树而不点击宿主。
    PendingAltLeft { start: Vec2 },
    /// 活跃轨道旋转。
    Orbit { last: Vec2, button: PointerButton },
    /// 活跃相机平移。
    Pan { last: Vec2, button: PointerButton },
}

/// 瞬态帧冻结（`Freeze Frame`）捕获的宿主 3D 场景快照。
#[derive(Clone, Debug, Default)]
pub struct FrozenExplodedFrame {
    pub host_primitives: Vec<GpuPrimitiveInstance>,
    pub host_payloads: Vec<GpuPayload>,
    pub host_transforms: Vec<GpuTransform>,
    pub host_clips: Vec<GpuClipNode>,
    pub host_backdrops: Vec<BackdropRequest>,
    pub host_regions: Vec<HitRegion>,
    pub layer_table: Vec<u32>,
    pub active_layers: Vec<u16>,
    pub zband_boundary_layers: Vec<u16>,
    pub layer_count: u16,
    pub popup_layer: u16,
    pub node_layers: FxHashMap<NodeId, (u16, ExplodedLayerTier)>,
    pub node_has_visible_prims: FxHashSet<NodeId>,
    pub devtools_snapshot: Option<DevToolsSnapshot>,
}

/// 爆炸视图 `tick` 步进输出。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ExplodedTickOutcome {
    /// 本步是否推进了相机状态（需要标脏 `PAINT`）。
    pub changed: bool,
    /// 退出过渡是否刚刚收口完成（调用方应清理 Router 与渲染器）。
    pub exited: bool,
}

/// 宿主运行时持有的完整爆炸视图状态。
#[derive(Clone, Debug)]
pub struct ExplodedViewState {
    pub phase: ExplodedPhase,
    pub camera: ExplodedCamera,
    pub grouping: ExplodedGroupingMode,
    pub lock_camera: bool,
    pub hide_shadows: bool,
    pub freeze_custom_viewports: bool,
    pub layer_wireframe: bool,
    pub user_custom_z_spacing: bool,
    pub needs_initial_adaptive_spacing: bool,
    pub needs_initial_fit: bool,
    pub user_adjusted_camera: bool,

    // 层过滤与单层隔离（Solo）
    pub visible_layer_min: u16,
    pub visible_layer_max: u16,
    pub solo_layer: Option<u16>,
    pub pre_solo_range: Option<(u16, u16)>,

    // 图层树：逐层可见性、同色背景层归并与只读层元数据（工单 #2322）
    pub hidden_layers: FxHashSet<u16>,
    pub merge_backgrounds: bool,
    pub layer_infos: Vec<ExplodedLayerInfo>,

    // 双胶囊 2D 悬浮 HUD 状态与独立门控交互态（独立于 `if docked`）
    pub hud: ExplodedHudState,
    pub last_hud_layout: ExplodedHudLayout,
    pub hud_swallow_next_up: Option<PointerButton>,
    pub hud_dragging_z_slider: bool,

    // 无锁三轨相机手势
    pub gesture: ExplodedCameraGesture,

    // Pointer Capture 跨帧统一锁面归口
    pub captured_exploded_layer: Option<u16>,
    pub last_valid_locked_host_pos: Option<Vec2>,

    // 非阻断式 3D 悬停高亮状态（仅爆炸视图激活时消费，零污染 2D 非 Pick 契约）
    pub hovered_3d_node_key: Option<u64>,
    pub hovered_3d_layer: Option<u16>,

    // 过渡动画
    pub transition: Option<ExplodedCameraTransition>,

    // 瞬态帧冻结
    pub frozen: bool,
    pub pending_freeze_capture: bool,
    pub frozen_frame: Option<FrozenExplodedFrame>,

    // 本帧压实层表与节点元数据（仅激活时填充，关闭时清空）
    pub compaction: LayerCompactionResult,
    pub last_host_content_vp: Rect,
    pub last_gpu_config: Option<ExplodedViewConfig>,
}

impl Default for ExplodedViewState {
    fn default() -> Self {
        Self::new()
    }
}

impl ExplodedViewState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            phase: ExplodedPhase::Off,
            camera: ExplodedCamera::default(),
            grouping: ExplodedGroupingMode::TreeDepth,
            lock_camera: false,
            hide_shadows: false,
            freeze_custom_viewports: false,
            layer_wireframe: false,
            user_custom_z_spacing: false,
            needs_initial_adaptive_spacing: true,
            needs_initial_fit: false,
            user_adjusted_camera: false,
            visible_layer_min: 0,
            visible_layer_max: u16::MAX,
            solo_layer: None,
            pre_solo_range: None,
            hidden_layers: FxHashSet::default(),
            merge_backgrounds: true,
            layer_infos: Vec::new(),
            hud: ExplodedHudState::default(),
            last_hud_layout: ExplodedHudLayout::default(),
            hud_swallow_next_up: None,
            hud_dragging_z_slider: false,
            gesture: ExplodedCameraGesture::None,
            captured_exploded_layer: None,
            last_valid_locked_host_pos: None,
            hovered_3d_node_key: None,
            hovered_3d_layer: None,
            transition: None,
            frozen: false,
            pending_freeze_capture: false,
            frozen_frame: None,
            compaction: LayerCompactionResult::default(),
            last_host_content_vp: Rect::ZERO,
            last_gpu_config: None,
        }
    }

    /// 爆炸视图是否处于激活或退出过渡中（为 `false` 时宿主走 100% 零开销 2D 热路径）。
    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self.phase, ExplodedPhase::Off)
    }

    /// 当前是否处于瞬态帧冻结态。
    #[inline]
    #[must_use]
    pub const fn is_frozen(&self) -> bool {
        self.is_active() && self.frozen
    }

    /// 当前是否有活跃的相机过渡动画（用于 ADR-0103 唤醒调度，收敛后立刻返回 `false`）。
    #[inline]
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.transition.is_some()
    }

    /// 计算给定姿态与层间距下，使完整 3D 堆叠居中落入扣除顶/底 HUD 安全区内的目标相机快照。
    #[must_use]
    pub fn compute_fitted_snapshot(
        &self,
        base: CameraAnimSnapshot,
        host_vp_size: Vec2,
        max_layer: u16,
    ) -> CameraAnimSnapshot {
        let mut cam = self.camera;
        base.apply_to(&mut cam);
        let max_z = f32::from(max_layer) * cam.z_spacing.max(0.0);
        cam.fit_to_stack(
            host_vp_size,
            max_z,
            EXPLODED_FIT_HUD_TOP_PX,
            EXPLODED_FIT_HUD_BOTTOM_PX,
            EXPLODED_FIT_MARGIN_RATIO,
        );
        CameraAnimSnapshot::from_camera(&cam)
    }

    /// 进入爆炸视图：从平铺 2D 平面（`yaw=0, pitch=0, z_spacing=0`）平滑过渡到 `Iso` 视角
    /// 并自适应拟合至安全视口（`prefers_reduced_motion == true` 时 0ms 瞬切终态）。
    pub fn enter(&mut self, layer_count_hint: usize, reduced_motion: bool) {
        let target_spacing = if self.user_custom_z_spacing {
            self.camera.z_spacing
        } else {
            self.needs_initial_adaptive_spacing = true;
            ExplodedCamera::adaptive_z_spacing(layer_count_hint.max(1))
        };
        let (iso_yaw, iso_pitch) = ExplodedCameraPreset::Iso.yaw_pitch_deg();
        let base_target = CameraAnimSnapshot {
            yaw_deg: iso_yaw,
            pitch_deg: iso_pitch,
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            target_z: 0.0,
            z_spacing: target_spacing,
        };
        let target =
            if self.last_host_content_vp.size.x > 1.0 && self.last_host_content_vp.size.y > 1.0 {
                self.compute_fitted_snapshot(
                    base_target,
                    self.last_host_content_vp.size,
                    self.max_active_layer(),
                )
            } else {
                base_target
            };
        self.phase = ExplodedPhase::Active;
        self.user_adjusted_camera = false;
        self.needs_initial_fit = true;
        self.clear_capture();
        self.gesture = ExplodedCameraGesture::None;
        self.hud_swallow_next_up = None;
        self.hud_dragging_z_slider = false;

        if reduced_motion {
            target.apply_to(&mut self.camera);
            self.transition = None;
        } else {
            let from = CameraAnimSnapshot {
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                zoom: 1.0,
                pan_offset: Vec2::ZERO,
                target_z: 0.0,
                z_spacing: 0.0,
            };
            from.apply_to(&mut self.camera);
            self.transition = Some(ExplodedCameraTransition {
                from,
                to: target,
                elapsed: 0.0,
                duration: EXPLODED_TRANSITION_DURATION_SECS,
                exiting: false,
            });
        }
    }

    /// 退出爆炸视图：反向归零回 2D 平面后彻底清理并释放 3D 侧表
    /// （`prefers_reduced_motion == true` 时 0ms 瞬切退出）。
    pub fn exit(&mut self, reduced_motion: bool) {
        if matches!(self.phase, ExplodedPhase::Off) {
            return;
        }
        // 退出时立即解冻并清零捕获态与手势态。
        self.unfreeze();
        self.clear_capture();
        self.gesture = ExplodedCameraGesture::None;
        self.hud_swallow_next_up = None;
        self.hud_dragging_z_slider = false;
        self.hud.filter_menu_open = false;
        self.hud.overflow_menu_open = false;
        self.hovered_3d_node_key = None;
        self.hovered_3d_layer = None;

        if reduced_motion {
            self.finish_exit_cleanup();
        } else {
            self.phase = ExplodedPhase::Exiting;
            let from = CameraAnimSnapshot::from_camera(&self.camera);
            let to = CameraAnimSnapshot {
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                zoom: 1.0,
                pan_offset: Vec2::ZERO,
                target_z: 0.0,
                z_spacing: 0.0,
            };
            self.transition = Some(ExplodedCameraTransition {
                from,
                to,
                elapsed: 0.0,
                duration: EXPLODED_TRANSITION_DURATION_SECS,
                exiting: true,
            });
        }
    }

    /// 彻底收口退出态，清空全部侧表与 GPU 3D 配置，回到零开销 2D 路径。
    pub fn finish_exit_cleanup(&mut self) {
        self.phase = ExplodedPhase::Off;
        self.transition = None;
        self.unfreeze();
        self.clear_capture();
        self.gesture = ExplodedCameraGesture::None;
        self.hud_swallow_next_up = None;
        self.hud_dragging_z_slider = false;
        self.hud.filter_menu_open = false;
        self.hud.overflow_menu_open = false;
        self.hud.hovered_key = None;
        self.hud.pressed_key = None;
        self.hovered_3d_node_key = None;
        self.hovered_3d_layer = None;
        self.needs_initial_fit = false;
        self.user_adjusted_camera = false;
        self.compaction = LayerCompactionResult::default();
        self.layer_infos.clear();
        self.hidden_layers.clear();
        self.last_gpu_config = None;
    }

    /// 按四分类 [`MotionPolicy`] 推进过渡动画（消费 `MotionCategory::Movement`）；收敛后立即清空 `transition`。
    pub fn tick_with_policy(&mut self, dt: f32, policy: MotionPolicy) -> ExplodedTickOutcome {
        if policy.should_snap_for(MotionCategory::Movement, false) {
            if let Some(tr) = self.transition.take() {
                tr.to.apply_to(&mut self.camera);
                if tr.exiting {
                    self.finish_exit_cleanup();
                    return ExplodedTickOutcome {
                        changed: true,
                        exited: true,
                    };
                }
                return ExplodedTickOutcome {
                    changed: true,
                    exited: false,
                };
            }
            return ExplodedTickOutcome::default();
        }
        let eff_dt = policy.effective_dt_for(MotionCategory::Movement, dt);
        self.tick(eff_dt)
    }

    /// 推进过渡动画；收敛后立即清空 `transition`（ADR-0103 零空闲自激重绘）。
    pub fn tick(&mut self, dt: f32) -> ExplodedTickOutcome {
        let Some(mut tr) = self.transition else {
            return ExplodedTickOutcome::default();
        };
        let dt_safe = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        tr.elapsed += dt_safe;
        let t = tr.eased_t();
        let current = tr.from.lerp(tr.to, t);
        current.apply_to(&mut self.camera);

        if tr.elapsed + 1e-5 >= tr.duration {
            tr.to.apply_to(&mut self.camera);
            self.transition = None;
            if tr.exiting {
                self.finish_exit_cleanup();
                return ExplodedTickOutcome {
                    changed: true,
                    exited: true,
                };
            }
            return ExplodedTickOutcome {
                changed: true,
                exited: false,
            };
        }
        self.transition = Some(tr);
        ExplodedTickOutcome {
            changed: true,
            exited: false,
        }
    }

    /// 平滑切换至预设视角（`reduced_motion` 时 0ms 瞬切）。
    pub fn animate_to_preset(&mut self, preset: ExplodedCameraPreset, reduced_motion: bool) {
        let (yaw_deg, pitch_deg) = preset.yaw_pitch_deg();
        let mut to = CameraAnimSnapshot::from_camera(&self.camera);
        to.yaw_deg = yaw_deg;
        to.pitch_deg = pitch_deg;
        self.start_camera_transition(to, reduced_motion);
    }

    /// 一键复位至 `Iso` 视角、`pan = (0, 0)`、自适应 `z_spacing` 并调用 `fit_to_stack` 居中展示全貌。
    pub fn reset_camera(&mut self, reduced_motion: bool) {
        self.user_custom_z_spacing = false;
        self.user_adjusted_camera = false;
        let layer_count = usize::from(self.active_layer_count().max(1));
        let (iso_yaw, iso_pitch) = ExplodedCameraPreset::Iso.yaw_pitch_deg();
        let base = CameraAnimSnapshot {
            yaw_deg: iso_yaw,
            pitch_deg: iso_pitch,
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            target_z: 0.0,
            z_spacing: ExplodedCamera::adaptive_z_spacing(layer_count),
        };
        let to = if self.last_host_content_vp.size.x > 1.0 && self.last_host_content_vp.size.y > 1.0
        {
            self.needs_initial_fit = false;
            self.compute_fitted_snapshot(
                base,
                self.last_host_content_vp.size,
                self.max_active_layer(),
            )
        } else {
            self.needs_initial_fit = true;
            base
        };
        self.start_camera_transition(to, reduced_motion);
    }

    /// 平滑飞镜聚焦至指定节点的逻辑矩形中心与所在层 Z 高度（用于 Elements 树双击 / 聚焦按钮）。
    pub fn focus_node_rect(
        &mut self,
        node_host_rect: Rect,
        node_layer: u16,
        host_content_size: Vec2,
        reduced_motion: bool,
    ) {
        let center = node_host_rect.center();
        let vp_center = Vec2::new(host_content_size.x * 0.5, host_content_size.y * 0.5);
        let mut to = CameraAnimSnapshot::from_camera(&self.camera);
        to.pan_offset = center - vp_center;
        to.target_z = f32::from(node_layer) * self.camera.z_spacing;
        self.start_camera_transition(to, reduced_motion);
    }

    fn start_camera_transition(&mut self, to: CameraAnimSnapshot, reduced_motion: bool) {
        if reduced_motion {
            to.apply_to(&mut self.camera);
            self.transition = None;
        } else {
            let from = CameraAnimSnapshot::from_camera(&self.camera);
            self.transition = Some(ExplodedCameraTransition {
                from,
                to,
                elapsed: 0.0,
                duration: EXPLODED_TRANSITION_DURATION_SECS,
                exiting: false,
            });
        }
    }

    /// 清除跨帧锁面捕获态（`pointer_up` / `cancel_pointer` / 失焦 / 外拖 / 退出时调用）。
    #[inline]
    pub fn clear_capture(&mut self) {
        self.captured_exploded_layer = None;
        self.last_valid_locked_host_pos = None;
    }

    /// 锁定跨帧拖拽平面。
    #[inline]
    pub fn lock_capture_plane(&mut self, plane: ExplodedPlaneHit) {
        self.captured_exploded_layer = Some(plane.layer);
        self.last_valid_locked_host_pos = Some(plane.host_pos);
    }

    /// 切换瞬态帧冻结。
    pub fn toggle_freeze(&mut self) {
        if self.frozen {
            self.unfreeze();
        } else {
            self.frozen = true;
            self.pending_freeze_capture = true;
            self.clear_capture();
        }
    }

    /// 解除瞬态帧冻结并释放快照。
    pub fn unfreeze(&mut self) {
        self.frozen = false;
        self.pending_freeze_capture = false;
        self.frozen_frame = None;
    }

    /// 切换单层隔离（`Solo`）：开启时将可见层范围收窄至 `target_layer..=target_layer`，
    /// 再次点击恢复先前范围。
    pub fn toggle_solo(&mut self, target_layer: Option<u16>) {
        if self.solo_layer.is_some() {
            self.solo_layer = None;
            if let Some((min_l, max_l)) = self.pre_solo_range.take() {
                self.visible_layer_min = min_l;
                self.visible_layer_max = max_l;
            } else {
                self.visible_layer_min = 0;
                self.visible_layer_max = u16::MAX;
            }
        } else if let Some(layer) = target_layer {
            self.pre_solo_range = Some((self.visible_layer_min, self.visible_layer_max));
            self.solo_layer = Some(layer);
            self.visible_layer_min = layer;
            self.visible_layer_max = layer;
        }
    }

    /// 手动调整可见层下限/上限（自动退出 Solo 态）。
    pub fn adjust_visible_layer_min(&mut self, delta: i32) {
        self.solo_layer = None;
        self.pre_solo_range = None;
        let max_layer = self.max_active_layer();
        let next = (i32::from(self.visible_layer_min) + delta)
            .clamp(0, i32::from(self.visible_layer_max.min(max_layer))) as u16;
        self.visible_layer_min = next;
    }

    pub fn adjust_visible_layer_max(&mut self, delta: i32) {
        self.solo_layer = None;
        self.pre_solo_range = None;
        let max_layer = self.max_active_layer();
        let cur = self.visible_layer_max.min(max_layer);
        let next = (i32::from(cur) + delta)
            .clamp(i32::from(self.visible_layer_min), i32::from(max_layer))
            as u16;
        self.visible_layer_max = next;
    }

    /// 返回当前生效的非空压实层表（冻结态优先返回冻结快照）。
    #[must_use]
    pub fn active_layers(&self) -> &[u16] {
        if let Some(frozen) = self.frozen_frame.as_ref().filter(|_| self.frozen) {
            &frozen.active_layers
        } else {
            &self.compaction.active_layers
        }
    }

    /// 返回当前生效的层数。
    #[must_use]
    pub fn active_layer_count(&self) -> u16 {
        if let Some(frozen) = self.frozen_frame.as_ref().filter(|_| self.frozen) {
            frozen.layer_count
        } else {
            self.compaction.layer_count
        }
    }

    /// 返回当前最大压实层号。
    #[must_use]
    pub fn max_active_layer(&self) -> u16 {
        self.active_layers().last().copied().unwrap_or(0)
    }

    /// 返回当前生效的节点层号与分区映射。
    #[must_use]
    pub fn active_node_layers(&self) -> &FxHashMap<NodeId, (u16, ExplodedLayerTier)> {
        if let Some(frozen) = self.frozen_frame.as_ref().filter(|_| self.frozen) {
            &frozen.node_layers
        } else {
            &self.compaction.node_layers
        }
    }

    /// 返回当前生效的可见图元节点集合。
    #[must_use]
    pub fn active_visible_prim_nodes(&self) -> &FxHashSet<NodeId> {
        if let Some(frozen) = self.frozen_frame.as_ref().filter(|_| self.frozen) {
            &frozen.node_has_visible_prims
        } else {
            &self.compaction.node_has_visible_prims
        }
    }

    /// 构造与当前帧渲染侧 100% 同源的统一 3D 射线求交器。
    #[must_use]
    pub fn build_raycast_resolver(&self, host_content_vp: Rect) -> ExplodedRaycastResolver {
        let visible: Vec<u16> = self
            .active_layers()
            .iter()
            .copied()
            .filter(|layer| !self.hidden_layers.contains(layer))
            .collect();
        ExplodedRaycastResolver::new(self.camera, host_content_vp, visible)
            .with_visible_layers(self.visible_layer_min, self.visible_layer_max)
    }

    /// 返回当前层的只读元数据列表（按层号升序；关闭态为空）。
    #[must_use]
    pub fn layer_infos(&self) -> &[ExplodedLayerInfo] {
        &self.layer_infos
    }

    /// 返回当前被用户隐藏的层号集合。
    #[must_use]
    pub fn hidden_layers(&self) -> &FxHashSet<u16> {
        &self.hidden_layers
    }

    /// 判断指定层是否已被用户隐藏。
    #[must_use]
    pub fn is_layer_hidden(&self, layer: u16) -> bool {
        self.hidden_layers.contains(&layer)
    }

    /// 设置指定层的逐层可见性（隐藏层同时从 3D 渲染与射线拾取中剔除）。
    pub fn set_layer_visible(&mut self, layer: u16, visible: bool) {
        if visible {
            self.hidden_layers.remove(&layer);
        } else {
            self.hidden_layers.insert(layer);
        }
    }

    /// 翻转指定层的逐层可见性。
    pub fn toggle_layer_visible(&mut self, layer: u16) {
        if self.hidden_layers.contains(&layer) {
            self.set_layer_visible(layer, true);
        } else {
            self.set_layer_visible(layer, false);
        }
    }

    /// 当前可见（未被隐藏）的层数量。
    #[must_use]
    pub fn visible_layer_count(&self) -> u16 {
        u16::try_from(
            self.layer_infos
                .iter()
                .filter(|info| !self.hidden_layers.contains(&info.layer))
                .count(),
        )
        .unwrap_or(u16::MAX)
    }

    /// 对本帧压实层表执行图层分析、可选的同色背景层归并，并收敛隐藏层集合。
    ///
    /// 必须在 `compaction` 写入之后、`HitRegion::exploded_layer` 回填之前调用，
    /// 保证 GPU 侧表、HUD 层号与 3D 射线求交 100% 同源。
    pub fn analyze_layers(
        &mut self,
        host_primitives: &[GpuPrimitiveInstance],
        canvas_primitives: &[GpuPrimitiveInstance],
        host_viewport_size: Vec2,
        palette: &Palette,
    ) {
        if !self.is_active() {
            self.layer_infos.clear();
            self.hidden_layers.clear();
            return;
        }
        let mut infos = analyze_exploded_layers(
            host_primitives,
            &self.compaction.prim_layers,
            canvas_primitives,
            &self.compaction.canvas_prim_layers,
            host_viewport_size,
            palette,
        );
        if self.merge_backgrounds {
            merge_redundant_backgrounds(&mut self.compaction, &mut infos);
        }
        prune_hidden_layers(&mut self.hidden_layers, &self.compaction.active_layers);
        self.layer_infos = infos;
    }

    /// 从当帧 DevTools 快照回填图层树代表节点名称与树深（在快照构建之后调用）。
    pub fn fill_layer_names(&mut self, snapshot: &DevToolsSnapshot) {
        if !self.is_active() {
            return;
        }
        fill_layer_node_metadata(&mut self.layer_infos, snapshot);
    }

    /// 把逐层可见性写入宿主与画布两张紧凑层级侧表（高 16 位隐藏标志）。
    pub fn apply_layer_visibility(&self, entries: &mut [u32]) {
        apply_hidden_layers(entries, &self.hidden_layers);
    }

    /// 将当前相机、过滤与开关状态同步至 `ExplodedHudState` 供 2D 悬浮 HUD 渲染。
    pub fn sync_hud_state(&mut self, pick_mode: bool) {
        self.hud.layer_count = self.active_layer_count().max(1);
        self.hud.z_spacing = self.camera.z_spacing;
        self.hud.projection = match self.camera.projection {
            ExplodedProjection::Perspective => HudProjectionMode::Perspective,
            ExplodedProjection::Orthographic => HudProjectionMode::Orthographic,
        };
        self.hud.active_preset = detect_active_preset(&self.camera);
        self.hud.pick_mode = pick_mode;
        self.hud.lock_camera = self.lock_camera;
        self.hud.grouping = self.grouping;
        self.hud.frozen = self.frozen;
        self.hud.solo_layer = self.solo_layer;
        self.hud.visible_layer_min = self.visible_layer_min;
        self.hud.visible_layer_max = self.visible_layer_max.min(self.max_active_layer());
        self.hud.layer_wireframe = self.layer_wireframe;
        self.hud.hide_shadows = self.hide_shadows;
        self.hud.freeze_custom_viewports = self.freeze_custom_viewports;
        self.hud.merge_backgrounds = self.merge_backgrounds;
        self.hud.hidden_layer_count = u16::try_from(
            self.layer_infos
                .iter()
                .filter(|info| self.hidden_layers.contains(&info.layer))
                .count(),
        )
        .unwrap_or(u16::MAX);
        self.hud.layer_count = u16::try_from(self.layer_infos.len())
            .unwrap_or(u16::MAX)
            .max(1);
        // 图层树行仅在弹出面板展开时构建，避免菜单收起时每帧重复分配标签字符串。
        if self.hud.filter_menu_open {
            self.hud.layers = self
                .layer_infos
                .iter()
                .map(|info| ExplodedHudLayerRow {
                    layer: info.layer,
                    label: info.hud_label(),
                    z_band: info.z_band,
                    tree_depth: info.tree_depth,
                    primitive_count: info.primitive_count,
                    hidden: self.hidden_layers.contains(&info.layer),
                    background_only: info.background_only,
                    redundant_background: info.redundant_background,
                    color_rgba: info.color_rgba.unwrap_or([0x80, 0x80, 0x80, 0xFF]),
                })
                .collect();
        }
    }

    /// 响应单个 HUD 控件点击；返回 `(是否需要切换外部 PickMode, 是否触发了动作)`。
    pub fn apply_hud_control(
        &mut self,
        control: ExplodedHudControl,
        selected_layer: Option<u16>,
        reduced_motion: bool,
    ) -> HudControlOutcome {
        let mut outcome = HudControlOutcome {
            handled: true,
            toggle_pick_mode: false,
            needs_layout: false,
        };
        match control {
            ExplodedHudControl::TopCapsuleBg
            | ExplodedHudControl::BottomCapsuleBg
            | ExplodedHudControl::FilterMenuBg
            | ExplodedHudControl::OverflowMenuBg
            | ExplodedHudControl::FilterMenuScroll
            | ExplodedHudControl::OverflowMenuScroll
            | ExplodedHudControl::ZSpacingSlider => {}
            ExplodedHudControl::ToggleProjection => {
                self.camera.toggle_projection();
            }
            ExplodedHudControl::PresetIso => {
                self.animate_to_preset(ExplodedCameraPreset::Iso, reduced_motion);
            }
            ExplodedHudControl::PresetTop => {
                self.animate_to_preset(ExplodedCameraPreset::Top, reduced_motion);
            }
            ExplodedHudControl::PresetSide => {
                self.animate_to_preset(ExplodedCameraPreset::Side, reduced_motion);
            }
            ExplodedHudControl::Reset => {
                self.reset_camera(reduced_motion);
            }
            ExplodedHudControl::Close => {
                self.exit(reduced_motion);
                outcome.needs_layout = true;
            }
            ExplodedHudControl::TogglePick => {
                outcome.toggle_pick_mode = true;
            }
            ExplodedHudControl::ToggleLockCamera => {
                self.lock_camera = !self.lock_camera;
                if self.lock_camera {
                    self.gesture = ExplodedCameraGesture::None;
                }
            }
            ExplodedHudControl::ToggleGrouping => {
                self.grouping = match self.grouping {
                    ExplodedGroupingMode::TreeDepth => ExplodedGroupingMode::ZBandOnly,
                    ExplodedGroupingMode::ZBandOnly => ExplodedGroupingMode::TreeDepth,
                };
                outcome.needs_layout = true;
            }
            ExplodedHudControl::ToggleFreeze => {
                self.toggle_freeze();
                outcome.needs_layout = true;
            }
            ExplodedHudControl::ToggleFilterMenu => {
                self.hud.filter_menu_open = !self.hud.filter_menu_open;
                if self.hud.filter_menu_open {
                    self.hud.overflow_menu_open = false;
                }
            }
            ExplodedHudControl::ToggleOverflowMenu => {
                self.hud.overflow_menu_open = !self.hud.overflow_menu_open;
                if self.hud.overflow_menu_open {
                    self.hud.filter_menu_open = false;
                }
            }
            ExplodedHudControl::ToggleSolo => {
                let target = selected_layer
                    .or(self.hovered_3d_layer)
                    .or_else(|| self.active_layers().last().copied());
                self.toggle_solo(target);
            }
            ExplodedHudControl::LayerMinDec => self.adjust_visible_layer_min(-1),
            ExplodedHudControl::LayerMinInc => self.adjust_visible_layer_min(1),
            ExplodedHudControl::LayerMaxDec => self.adjust_visible_layer_max(-1),
            ExplodedHudControl::LayerMaxInc => self.adjust_visible_layer_max(1),
            ExplodedHudControl::ToggleLayerWireframe => {
                self.layer_wireframe = !self.layer_wireframe;
            }
            ExplodedHudControl::ToggleHideShadows => {
                self.hide_shadows = !self.hide_shadows;
            }
            ExplodedHudControl::ToggleFreezeViewport => {
                self.freeze_custom_viewports = !self.freeze_custom_viewports;
            }
            ExplodedHudControl::ToggleMergeBackgrounds => {
                self.merge_backgrounds = !self.merge_backgrounds;
                outcome.needs_layout = true;
            }
            ExplodedHudControl::ToggleLayerVisibility(layer) => {
                self.toggle_layer_visible(layer);
            }
            ExplodedHudControl::SoloLayer(layer) => {
                self.toggle_solo(Some(layer));
            }
        }
        outcome
    }

    /// 构造提交给 `unbound-gpu::Renderer::set_exploded_view` 的单帧渲染配置。
    ///
    /// 自动将宿主本地 3D 视图投影矩阵组合至全窗口 Vulkan NDC 子视口（匹配停靠 DevTools 抽屉的
    /// `host_content_vp` Scissor），并在 Left 停靠平移过宿主图元时预抵消 `-host_offset`。
    #[must_use]
    pub fn build_gpu_config(
        &self,
        host_content_vp: Rect,
        full_viewport: Vec2,
        host_offset_applied: Vec2,
        exploded_3d_count: u32,
        layer_table: Vec<u32>,
        palette: &Palette,
    ) -> ExplodedViewConfig {
        let host_vp_mat = self.camera.view_proj_matrix(host_content_vp.size);
        let view_proj = compose_subviewport_view_proj(
            host_vp_mat,
            host_content_vp,
            full_viewport,
            host_offset_applied,
        );
        let cam_pos = self.camera.position(host_content_vp.size).to_array();
        let mut flags = 0u32;
        if self.hide_shadows {
            flags |= EXPLODED_FLAG_HIDE_SHADOWS;
        }
        if self.camera.is_back_view() {
            flags |= EXPLODED_FLAG_BACK_FACE_VIEW;
        }
        let stage_style = semantic_stage_style(palette);
        let zband_boundaries =
            if let Some(frozen) = self.frozen_frame.as_ref().filter(|_| self.frozen) {
                frozen.zband_boundary_layers.clone()
            } else {
                self.compaction.zband_boundary_layers.clone()
            };
        let wireframe = self
            .layer_wireframe
            .then(|| semantic_wireframe_config(palette, zband_boundaries));

        ExplodedViewConfig {
            view_proj,
            cam_pos,
            z_spacing: self
                .camera
                .z_spacing
                .clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX),
            dist_quant_scale: 0.0, // 自动防饱和推导
            flags,
            visible_layer_min: u32::from(self.visible_layer_min),
            visible_layer_max: u32::from(self.visible_layer_max),
            exploded_3d_count: Some(exploded_3d_count),
            host_content_vp: Some([
                host_content_vp.origin.x,
                host_content_vp.origin.y,
                host_content_vp.size.x,
                host_content_vp.size.y,
            ]),
            layer_table,
            backdrop_layers: Vec::new(),
            freeze_custom_viewports: self.freeze_custom_viewports || self.frozen,
            stage_style: Some(stage_style),
            wireframe,
        }
    }
}

/// HUD 控件点击分发返回值。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct HudControlOutcome {
    pub handled: bool,
    pub toggle_pick_mode: bool,
    pub needs_layout: bool,
}

/// 判断当前相机角度是否匹配某个高频预设视角（容差 `0.5°`）。
#[must_use]
fn detect_active_preset(cam: &ExplodedCamera) -> Option<HudCameraPreset> {
    let presets = [
        (ExplodedCameraPreset::Iso, HudCameraPreset::Iso),
        (ExplodedCameraPreset::Top, HudCameraPreset::Top),
        (ExplodedCameraPreset::Side, HudCameraPreset::Side),
    ];
    for (p, hud_p) in presets {
        let (py, pp) = p.yaw_pitch_deg();
        let dy = ((cam.yaw_deg - py + 180.0).rem_euclid(360.0) - 180.0).abs();
        let dp = (cam.pitch_deg - pp).abs();
        if dy <= 0.5 && dp <= 0.5 {
            return Some(hud_p);
        }
    }
    None
}

#[inline]
fn color_to_srgb8(c: unbound_math::Color) -> [u8; 4] {
    let [r, g, b, a] = c.to_array();
    let enc =
        |v: f32| (unbound_math::color::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    [
        enc(r),
        enc(g),
        enc(b),
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

/// 从当前主题语义令牌推导 3D 舞台暗场衬底配色（零硬编码 RGB）。
#[must_use]
pub fn semantic_stage_style(palette: &Palette) -> ExplodedStageStyle {
    let bg = color_to_srgb8(palette.color(Token::SURFACE_SUNKEN));
    let border = color_to_srgb8(palette.color(Token::OUTLINE));
    // 暗色主题下进一步加深舞台衬底，浅色主题下采用柔和中性灰底。
    let lum = (u16::from(bg[0]) * 299 + u16::from(bg[1]) * 587 + u16::from(bg[2]) * 114) / 1000;
    let fill_rgba = if lum < 128 {
        [
            bg[0].saturating_sub(10),
            bg[1].saturating_sub(10),
            bg[2].saturating_sub(10),
            255,
        ]
    } else {
        [
            bg[0].saturating_sub(14),
            bg[1].saturating_sub(14),
            bg[2].saturating_sub(14),
            255,
        ]
    };
    let grid_rgba = [border[0], border[1], border[2], 32];
    ExplodedStageStyle {
        fill_rgba,
        grid_rgba,
        grid_spacing: 24.0,
    }
}

/// 从当前主题语义令牌推导 `Layer Wireframe` 辅助层级线框配色（零硬编码 RGB）。
#[must_use]
pub fn semantic_wireframe_config(
    palette: &Palette,
    zband_boundary_layers: Vec<u16>,
) -> ExplodedWireframeConfig {
    let subtle = color_to_srgb8(palette.color(Token::OUTLINE_STRONG));
    let accent = color_to_srgb8(palette.color(Token::ACCENT));
    ExplodedWireframeConfig {
        enabled: true,
        regular_rgba: [subtle[0], subtle[1], subtle[2], 128],
        zband_boundary_rgba: [accent[0], accent[1], accent[2], 210],
        stroke_width: 1.0,
        zband_boundary_layers,
    }
}

/// 为脱离主窗渲染的独立原生 OS 浮窗（`active_native_popups`）生成主窗 3D `Popup` 层半透明线框占位图元。
#[must_use]
pub fn build_native_popup_placeholder_primitives(
    popup_rects_logical: &[Rect],
    popup_layer: u16,
    palette: &Palette,
) -> (Vec<GpuPrimitiveInstance>, Vec<u32>) {
    if popup_rects_logical.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let accent = color_to_srgb8(palette.color(Token::ACCENT));
    let fill_rgba = pack_rgba8([accent[0], accent[1], accent[2], 38]);
    let stroke_rgba = pack_rgba8([accent[0], accent[1], accent[2], 200]);
    let layer_entry = pack_exploded_layer_entry(popup_layer, 0);

    let mut prims = Vec::with_capacity(popup_rects_logical.len() * 2);
    let mut layers = Vec::with_capacity(popup_rects_logical.len() * 2);

    for &rect in popup_rects_logical {
        if rect.size.x <= 0.5 || rect.size.y <= 0.5 {
            continue;
        }
        let radii = unbound_math::f16::pack_radii([6.0; 4]);
        let fill_flags =
            PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits();
        prims.push(GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [rect.origin.x, rect.origin.y],
            size: [rect.size.x, rect.size.y],
            corner_radii: radii,
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: fill_rgba,
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                fill_flags,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10_500, 1.0),
            extra_payload_idx: 0,
        });
        layers.push(layer_entry);

        let stroke_flags =
            PrimFlags::with_sub(SubElement::Border, PrimFlags::DIRECT_RGBA_BORDER).bits();
        prims.push(GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [rect.origin.x, rect.origin.y],
            size: [rect.size.x, rect.size.y],
            corner_radii: radii,
            border_width: unbound_math::f32_to_f16(1.5),
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: 0,
            border_token_or_tex: stroke_rgba,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Stroke,
                BlendMode::Normal,
                stroke_flags,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10_501, 1.0),
            extra_payload_idx: 0,
        });
        layers.push(layer_entry);
    }

    (prims, layers)
}

/// 列主序 4x4 矩阵乘法 `a * b`。
#[must_use]
fn mul_mat4(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for col in 0..4 {
        for row in 0..4 {
            out[col][row] = a[0][row] * b[col][0]
                + a[1][row] * b[col][1]
                + a[2][row] * b[col][2]
                + a[3][row] * b[col][3];
        }
    }
    out
}

/// 将宿主本地 `view_proj` 组合为全窗口 NDC 子视口矩阵，并抵消 Left 停靠平移偏移。
#[must_use]
fn compose_subviewport_view_proj(
    host_view_proj: [[f32; 4]; 4],
    host_content_vp: Rect,
    full_viewport: Vec2,
    host_offset_applied: Vec2,
) -> [[f32; 4]; 4] {
    let fw = full_viewport.x.max(1.0);
    let fh = full_viewport.y.max(1.0);
    let sx = (host_content_vp.size.x / fw).clamp(1e-4, 1.0);
    let sy = (host_content_vp.size.y / fh).clamp(1e-4, 1.0);
    let cx = host_content_vp.origin.x + host_content_vp.size.x * 0.5;
    let cy = host_content_vp.origin.y + host_content_vp.size.y * 0.5;
    let ox = (2.0 * cx / fw) - 1.0;
    let oy = (2.0 * cy / fh) - 1.0;

    let sub_vp = [
        [sx, 0.0, 0.0, 0.0],
        [0.0, sy, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [ox, oy, 0.0, 1.0],
    ];
    let pre_translate = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [-host_offset_applied.x, -host_offset_applied.y, 0.0, 1.0],
    ];
    mul_mat4(sub_vp, mul_mat4(host_view_proj, pre_translate))
}
