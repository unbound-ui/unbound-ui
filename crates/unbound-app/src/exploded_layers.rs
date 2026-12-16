//! 爆炸视图图层元数据分析、同色背景层归并与逐层可见性侧表处理（工单 #2322）。
//!
//! 职责边界：
//! * 纯 CPU 只读分析本帧压实层表，产出可供 HUD 图层树、只读清单与调试导出的
//!   [`ExplodedLayerInfo`]；绝不触盘、绝不重新发射图元；
//! * 「同色背景层归并」把仅包含不透明背景表面且与下层同色的层折叠进下层，直接消解
//!   「多层背景同一颜色」的视觉重复（不改动任何 2D 热路径与关闭态开销）；
//! * 逐层可见性通过紧凑层级侧表高 16 位 `EXPLODED_NODE_FLAG_HIDDEN` 生效，
//!   与 `cull_exploded` 既有单图元隐藏标记 100% 同源，零着色器改动。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_devtools::{DevToolsSnapshot, ExplodedZBand};
use unbound_gpu::GpuPrimitiveInstance;
use unbound_gpu::data::{PrimFlags, PrimType};
use unbound_math::Vec2;
use unbound_theme::{Palette, Token};

use crate::exploded_view::LayerCompactionResult;

/// 判定「背景表面」的最小视口覆盖率：图元面积达到宿主内容视口面积的比例下限。
pub const EXPLODED_BACKGROUND_COVERAGE_RATIO: f32 = 0.60;

/// 单一压实层的只读元数据（供 HUD 图层树、清单导出与调试定位使用）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExplodedLayerInfo {
    /// 压实后的逻辑层号。
    pub layer: u16,
    /// 所属五段式绘制深度分区。
    pub z_band: ExplodedZBand,
    /// 该层最深节点的树深（由 DevTools 快照回填）。
    pub tree_depth: u16,
    /// 该层实际发射的可见图元数量。
    pub primitive_count: u32,
    /// 该层命中的 UI 节点数量（由 DevTools 快照回填）。
    pub node_count: u32,
    /// 该层是否仅包含不透明背景表面。
    pub background_only: bool,
    /// 背景主色填充键（主题令牌号或 `0x8000_0000` 标记的直接 RGBA）。
    pub background_fill_key: Option<u32>,
    /// 背景主色（sRGB RGBA8，仅背景层可用）。
    pub color_rgba: Option<[u8; 4]>,
    /// 是否为与下层同色的冗余背景层。
    pub redundant_background: bool,
    /// 归并目标层（`Some` 表示本层会被折叠进该层）。
    pub merged_into: Option<u16>,
    /// 代表节点展示名（优先本地化 `display_name`）。
    pub display_name: Option<String>,
    /// 代表节点语义路径。
    pub tree_path: Option<String>,
    /// 真实可见同色背景叠压诊断告警（ADR-0129）：不因层内含子图元或已触发视觉归并而静默遮瑕。
    pub same_color_overlap_warning: Option<String>,
    /// 与当前层发生同色背景叠压的更低层号（若存在）。
    pub overlap_source_layer: Option<u16>,
}

impl ExplodedLayerInfo {
    /// 生成图层树行内展示标签（`L3 · Panel · 18p`）。
    #[must_use]
    pub fn hud_label(&self) -> String {
        let name = self
            .display_name
            .as_deref()
            .filter(|n| !n.is_empty())
            .or_else(|| {
                self.tree_path
                    .as_deref()
                    .and_then(|p| p.rsplit(" > ").next())
                    .filter(|n| !n.is_empty())
            })
            .unwrap_or("Layer");
        format!("L{} · {} · {}p", self.layer, name, self.primitive_count)
    }
}

/// 逐层分析本帧压实层表，返回按层号升序的只读元数据列表。
///
/// `primitives` 与 `layers`（紧凑层级侧表条目）必须一一对应；长度不一致时仅分析公共前缀。
#[must_use]
pub fn analyze_exploded_layers(
    host_primitives: &[GpuPrimitiveInstance],
    host_layers: &[u32],
    canvas_primitives: &[GpuPrimitiveInstance],
    canvas_layers: &[u32],
    host_viewport_size: Vec2,
    palette: &Palette,
) -> Vec<ExplodedLayerInfo> {
    let host_area = (host_viewport_size.x.max(0.0) * host_viewport_size.y.max(0.0)).max(1.0);
    let mut accum: FxHashMap<u16, LayerAccum> = FxHashMap::default();
    let mut accumulate = |prim: &GpuPrimitiveInstance, layer: u16| {
        // ADR-0129 透明占位图元豁免：过滤 `Token::NONE` / `opacity <= 0.001` 等不可见纯占位图元，
        // 不计入有效图元计数，也不生成纯占位图层节点。
        if is_transparent_placeholder_primitive(prim, palette) {
            return;
        }
        let entry = accum.entry(layer).or_insert_with(|| LayerAccum {
            z_band: ExplodedZBand::from_z(prim.depth_u16()),
            ..LayerAccum::default()
        });
        entry.primitive_count = entry.primitive_count.saturating_add(1);
        if let Some((fill_key, rgba)) = background_surface_descriptor(prim, host_area, palette) {
            entry.background_surfaces = entry.background_surfaces.saturating_add(1);
            match entry.background_fill_key {
                None => {
                    entry.background_fill_key = Some(fill_key);
                    entry.color_rgba = Some(rgba);
                }
                Some(existing) if existing == fill_key => {}
                Some(_) => entry.mixed_background = true,
            }
        }
    };
    for (prim, entry) in host_primitives.iter().zip(host_layers.iter()) {
        accumulate(prim, (*entry & 0xFFFF) as u16);
    }
    for (prim, entry) in canvas_primitives.iter().zip(canvas_layers.iter()) {
        accumulate(prim, (*entry & 0xFFFF) as u16);
    }

    let mut layer_entries: Vec<(ExplodedLayerInfo, Option<[u8; 4]>)> = accum
        .into_iter()
        .map(|(layer, acc)| {
            let background_only = acc.primitive_count > 0
                && acc.background_surfaces == acc.primitive_count
                && !acc.mixed_background;
            let primary_bg_rgba = if acc.background_surfaces > 0 && !acc.mixed_background {
                acc.color_rgba
            } else {
                None
            };
            (
                ExplodedLayerInfo {
                    layer,
                    z_band: acc.z_band,
                    tree_depth: 0,
                    primitive_count: acc.primitive_count,
                    node_count: 0,
                    background_only,
                    background_fill_key: background_only
                        .then_some(acc.background_fill_key)
                        .flatten(),
                    color_rgba: background_only.then_some(acc.color_rgba).flatten(),
                    redundant_background: false,
                    merged_into: None,
                    display_name: None,
                    tree_path: None,
                    same_color_overlap_warning: None,
                    overlap_source_layer: None,
                },
                primary_bg_rgba,
            )
        })
        .collect();
    layer_entries.sort_by_key(|(info, _)| info.layer);

    // 真实可见同色背景叠压诊断：跨任意层（含非纯背景层）按解析后的 sRGB RGBA8 检测，
    // 发现同色全幅底板叠压即写入显式诊断告警，绝不静默遮瑕。
    let mut seen_bg_by_rgba: FxHashMap<[u8; 4], u16> = FxHashMap::default();
    let mut previous_background: Option<(u16, u32)> = None;
    let mut infos = Vec::with_capacity(layer_entries.len());
    for (mut info, primary_bg_rgba) in layer_entries {
        if let Some(rgba) = primary_bg_rgba {
            if let Some(&lower_layer) = seen_bg_by_rgba.get(&rgba) {
                info.overlap_source_layer = Some(lower_layer);
                info.same_color_overlap_warning = Some(format!(
                    "Same-color opaque background #{:02X}{:02X}{:02X}{:02X} overlaps lower layer L{}",
                    rgba[0], rgba[1], rgba[2], rgba[3], lower_layer
                ));
            } else {
                seen_bg_by_rgba.insert(rgba, info.layer);
            }
        }
        // 相邻层同色冗余背景判定：仅当上一层（更低层）也是同色纯背景时才折叠。
        match (info.background_only, info.background_fill_key) {
            (true, Some(key)) => {
                if let Some((prev_layer, prev_key)) = previous_background {
                    if prev_key == key {
                        info.redundant_background = true;
                        info.merged_into = Some(prev_layer);
                    }
                }
                if !info.redundant_background {
                    previous_background = Some((info.layer, key));
                }
            }
            _ => previous_background = None,
        }
        infos.push(info);
    }
    infos
}

#[derive(Clone, Default)]
struct LayerAccum {
    z_band: ExplodedZBand,
    primitive_count: u32,
    background_surfaces: u32,
    background_fill_key: Option<u32>,
    color_rgba: Option<[u8; 4]>,
    mixed_background: bool,
}

/// 判定图元是否为不可见的纯透明占位图元（用于 24 态恒定图元数槽位保留，ADR-0129）。
///
/// 满足以下任一条件即视为纯透明占位图元：
/// 1. `prim.opacity() <= 0.001`；
/// 2. 对于 `RoundedRect` / `Triangle` / `ConcaveCorner`：无渐变/棋盘/内阴影标志、无外阴影
///    （`shadow_blur == 0`）、填充色透明（`Token::NONE`、主题解析后 `alpha <= 0.001` 或直接 RGBA
///    的 `a == 0`），且无可见描边（`border_width == 0` 或描边色透明）；
/// 3. 对于 `Stroke`：`border_width == 0` 或描边色透明。
#[must_use]
pub fn is_transparent_placeholder_primitive(
    prim: &GpuPrimitiveInstance,
    palette: &Palette,
) -> bool {
    if prim.opacity() <= 0.001 {
        return true;
    }
    let flags = (prim.prim_type_and_flags >> 16) as u16;
    match prim.prim_type() {
        PrimType::RoundedRect | PrimType::Triangle | PrimType::ConcaveCorner => {
            if flags
                & (PrimFlags::GRADIENT_ANY.bits()
                    | PrimFlags::CHECKERBOARD.bits()
                    | PrimFlags::INNER_SHADOW.bits())
                != 0
            {
                return false;
            }
            if prim.shadow_blur != 0 {
                return false;
            }
            if is_color_slot_visible(
                prim.fill_token_or_uv,
                flags,
                PrimFlags::DIRECT_RGBA_FILL,
                palette,
            ) {
                return false;
            }
            let border_visible = prim.border_width != 0
                && is_color_slot_visible(
                    prim.border_token_or_tex,
                    flags,
                    PrimFlags::DIRECT_RGBA_BORDER,
                    palette,
                );
            !border_visible
        }
        PrimType::Stroke => {
            prim.border_width == 0
                || !is_color_slot_visible(
                    prim.border_token_or_tex,
                    flags,
                    PrimFlags::DIRECT_RGBA_BORDER,
                    palette,
                )
        }
        _ => false,
    }
}

fn is_color_slot_visible(
    token_or_rgba: u32,
    flags: u16,
    direct_rgba_flag: PrimFlags,
    palette: &Palette,
) -> bool {
    if flags & direct_rgba_flag.bits() != 0 {
        let [_, _, _, a] = token_or_rgba.to_le_bytes();
        return a > 0;
    }
    let raw = (token_or_rgba & 0xFFFF) as u16;
    if raw == Token::NONE.raw() {
        return false;
    }
    palette.color(Token::new(raw)).a > 0.001
}

/// 解析不透明背景图元的填充键、有效 sRGB RGBA8 颜色与主题令牌（供爆炸视图与帧级重叠审计复用）。
///
/// 仅匹配非渐变/非棋盘/非内阴影的实心几何图元，且有效不透明度（颜色自身 Alpha × 图元 `opacity`）
/// 必须达到 `min_alpha`，防止半透明主题令牌或半透明直接 RGBA 被误判为实底叠压。
pub(crate) fn resolve_opaque_surface_fill(
    prim: &GpuPrimitiveInstance,
    palette: &Palette,
    min_alpha: f32,
) -> Option<(u32, [u8; 4], Option<Token>)> {
    if !matches!(
        prim.prim_type(),
        PrimType::RoundedRect | PrimType::Triangle | PrimType::ConcaveCorner
    ) {
        return None;
    }
    let flags = (prim.prim_type_and_flags >> 16) as u16;
    if flags
        & (PrimFlags::GRADIENT_ANY.bits()
            | PrimFlags::CHECKERBOARD.bits()
            | PrimFlags::INNER_SHADOW.bits())
        != 0
    {
        return None;
    }
    let prim_opacity = prim.opacity().clamp(0.0, 1.0);
    if flags & PrimFlags::DIRECT_RGBA_FILL.bits() != 0 {
        let [r, g, b, a_raw] = prim.fill_token_or_uv.to_le_bytes();
        let eff_a = (f32::from(a_raw) / 255.0) * prim_opacity;
        if eff_a < min_alpha {
            return None;
        }
        return Some((
            0x8000_0000 | prim.fill_token_or_uv,
            [r, g, b, (eff_a * 255.0).round() as u8],
            None,
        ));
    }
    let raw = (prim.fill_token_or_uv & 0xFFFF) as u16;
    if raw == Token::NONE.raw() {
        return None;
    }
    let token = Token::new(raw);
    let [r, g, b, a] = palette.color(token).to_array();
    let eff_a = a.clamp(0.0, 1.0) * prim_opacity;
    if eff_a < min_alpha {
        return None;
    }
    let enc =
        |v: f32| (unbound_math::color::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    Some((
        u32::from(raw),
        [enc(r), enc(g), enc(b), (eff_a * 255.0).round() as u8],
        Some(token),
    ))
}

/// 判断图元是否为不透明背景表面，并返回其填充键与 sRGB 主色。
fn background_surface_descriptor(
    prim: &GpuPrimitiveInstance,
    host_area: f32,
    palette: &Palette,
) -> Option<(u32, [u8; 4])> {
    let area = (prim.size[0].max(0.0)) * (prim.size[1].max(0.0));
    if area < host_area * EXPLODED_BACKGROUND_COVERAGE_RATIO {
        return None;
    }
    let (fill_key, rgba, _) = resolve_opaque_surface_fill(prim, palette, 0.95)?;
    Some((fill_key, rgba))
}

/// 把冗余同色背景层折叠进下层：重写全部层号侧表、层列表与层边界列表，保证
/// GPU 渲染、HUD 层数与 3D 射线求交 100% 同源。
pub fn merge_redundant_backgrounds(
    compaction: &mut LayerCompactionResult,
    infos: &mut Vec<ExplodedLayerInfo>,
) {
    let mut remap: FxHashMap<u16, u16> = FxHashMap::default();
    for info in infos.iter() {
        if let Some(target) = info.merged_into {
            remap.insert(info.layer, target);
        }
    }
    if remap.is_empty() {
        return;
    }
    let resolve = |layer: u16| -> u16 {
        let mut current = layer;
        for _ in 0..8 {
            match remap.get(&current).copied() {
                Some(next) if next != current => current = next,
                _ => break,
            }
        }
        current
    };
    for entry in &mut compaction.prim_layers {
        let layer = (*entry & 0xFFFF) as u16;
        let flags = *entry >> 16;
        *entry = u32::from(resolve(layer)) | (flags << 16);
    }
    for entry in &mut compaction.canvas_prim_layers {
        let layer = (*entry & 0xFFFF) as u16;
        let flags = *entry >> 16;
        *entry = u32::from(resolve(layer)) | (flags << 16);
    }
    for layer in &mut compaction.region_layers {
        *layer = resolve(*layer);
    }
    for (assigned, _band) in compaction.node_layers.values_mut() {
        *assigned = resolve(*assigned);
    }
    compaction.active_layers = layer_list_after_remap(&compaction.active_layers, resolve);
    compaction.zband_boundary_layers =
        layer_list_after_remap(&compaction.zband_boundary_layers, resolve);
    compaction.popup_layer = resolve(compaction.popup_layer);
    compaction.layer_count = u16::try_from(compaction.active_layers.len()).unwrap_or(u16::MAX);

    let mut merged_counts: FxHashMap<u16, u16> = FxHashMap::default();
    let merged: FxHashSet<u16> = infos
        .iter()
        .filter_map(|info| {
            let target = resolve(info.merged_into?);
            let count = merged_counts.entry(target).or_insert(0);
            *count = count.saturating_add(1);
            Some(info.layer)
        })
        .collect();
    infos.retain(|info| !merged.contains(&info.layer));
    for info in infos.iter_mut() {
        info.layer = resolve(info.layer);
        if let Some(src) = info.overlap_source_layer {
            info.overlap_source_layer = Some(resolve(src));
        }
        // 视觉归并后仍保留显式诊断告警，防止静默遮瑕（ADR-0129）。
        if let Some(&count) = merged_counts.get(&info.layer) {
            if info.same_color_overlap_warning.is_none() {
                info.same_color_overlap_warning = Some(format!(
                    "Merged {count} redundant same-color background layer(s) into L{}",
                    info.layer
                ));
            }
        }
        info.redundant_background = false;
        info.merged_into = None;
    }
}

fn layer_list_after_remap(layers: &[u16], resolve: impl Fn(u16) -> u16) -> Vec<u16> {
    let mut remapped: Vec<u16> = layers.iter().map(|&l| resolve(l)).collect();
    remapped.sort_unstable();
    remapped.dedup();
    remapped
}

/// 从 DevTools 快照回填每层的代表节点名称、树深与节点计数。
pub fn fill_layer_node_metadata(infos: &mut [ExplodedLayerInfo], snapshot: &DevToolsSnapshot) {
    let mut by_layer: FxHashMap<u16, NodeAccum> = FxHashMap::default();
    for node in &snapshot.nodes {
        let entry = by_layer.entry(node.exploded_layer).or_default();
        entry.node_count = entry.node_count.saturating_add(1);
        entry.max_depth = entry.max_depth.max(node.depth);
        let area = node.world_rect.size.x.max(0.0) * node.world_rect.size.y.max(0.0);
        let has_name = node
            .display_name
            .as_deref()
            .is_some_and(|n| !n.trim().is_empty())
            || !node.tree_path.trim().is_empty();
        if has_name && area >= entry.best_area {
            entry.best_area = area;
            entry.display_name = node.display_name.clone().filter(|n| !n.trim().is_empty());
            entry.tree_path = Some(node.tree_path.clone());
        }
    }
    for info in infos.iter_mut() {
        if let Some(acc) = by_layer.get(&info.layer) {
            info.node_count = acc.node_count;
            info.tree_depth = acc.max_depth;
            if info.display_name.is_none() {
                info.display_name.clone_from(&acc.display_name);
            }
            if info.tree_path.is_none() {
                info.tree_path.clone_from(&acc.tree_path);
            }
        }
    }
}

#[derive(Default)]
struct NodeAccum {
    node_count: u32,
    max_depth: u16,
    best_area: f32,
    display_name: Option<String>,
    tree_path: Option<String>,
}

/// 把被用户隐藏的层写入紧凑层级侧表高 16 位 `EXPLODED_NODE_FLAG_HIDDEN`。
pub fn apply_hidden_layers(entries: &mut [u32], hidden: &FxHashSet<u16>) {
    if hidden.is_empty() {
        return;
    }
    const HIDDEN_FLAG: u32 = 1;
    for entry in entries.iter_mut() {
        let layer = (*entry & 0xFFFF) as u16;
        if hidden.contains(&layer) {
            *entry |= HIDDEN_FLAG << 16;
        }
    }
}

/// 剔除已经不存在于当前层表的隐藏层号（归并或层结构变化后自动收敛）。
pub fn prune_hidden_layers(hidden: &mut FxHashSet<u16>, active_layers: &[u16]) {
    if hidden.is_empty() {
        return;
    }
    hidden.retain(|layer| active_layers.binary_search(layer).is_ok());
}

/// 只读图层清单行（Agent 与开发者通过 JSON 读取）。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExplodedLayerManifestRow {
    pub layer: u16,
    pub z_band: ExplodedZBand,
    pub tree_depth: u16,
    pub primitive_count: u32,
    pub node_count: u32,
    pub hidden: bool,
    pub background_only: bool,
    pub redundant_background: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_rgba: Option<[u8; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tree_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_color_overlap_warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_source_layer: Option<u16>,
}

/// 单帧只读图层清单（`schema` 固定为 `dunting.exploded-layers.v1`）。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExplodedLayerManifest {
    pub schema: &'static str,
    pub layer_count: u16,
    pub visible_layer_count: u16,
    pub overlap_warning_count: u16,
    pub merge_backgrounds: bool,
    pub z_spacing: f32,
    pub host_viewport: [f32; 4],
    pub layers: Vec<ExplodedLayerManifestRow>,
}

/// 构造只读图层清单（按层号升序）。
#[must_use]
pub fn build_layer_manifest(
    infos: &[ExplodedLayerInfo],
    hidden: &FxHashSet<u16>,
    merge_backgrounds: bool,
    z_spacing: f32,
    host_viewport: [f32; 4],
) -> ExplodedLayerManifest {
    let rows: Vec<ExplodedLayerManifestRow> = infos
        .iter()
        .map(|info| ExplodedLayerManifestRow {
            layer: info.layer,
            z_band: info.z_band,
            tree_depth: info.tree_depth,
            primitive_count: info.primitive_count,
            node_count: info.node_count,
            hidden: hidden.contains(&info.layer),
            background_only: info.background_only,
            redundant_background: info.redundant_background,
            color_rgba: info.color_rgba,
            display_name: info.display_name.clone(),
            tree_path: info.tree_path.clone(),
            same_color_overlap_warning: info.same_color_overlap_warning.clone(),
            overlap_source_layer: info.overlap_source_layer,
        })
        .collect();
    let visible_layer_count =
        u16::try_from(rows.iter().filter(|r| !r.hidden).count()).unwrap_or(u16::MAX);
    let overlap_warning_count = u16::try_from(
        rows.iter()
            .filter(|r| r.same_color_overlap_warning.is_some())
            .count(),
    )
    .unwrap_or(u16::MAX);
    ExplodedLayerManifest {
        schema: "dunting.exploded-layers.v1",
        layer_count: u16::try_from(rows.len()).unwrap_or(u16::MAX),
        visible_layer_count,
        overlap_warning_count,
        merge_backgrounds,
        z_spacing,
        host_viewport,
        layers: rows,
    }
}

/// 序列化为稳定 JSON（Agent 与开发者可直接落盘读取）。
#[must_use]
pub fn layer_manifest_json(manifest: &ExplodedLayerManifest) -> String {
    serde_json::to_string_pretty(manifest).unwrap_or_else(|_| String::from("{}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::CLIP_NONE;
    use unbound_math::Color;

    fn test_palette() -> Palette {
        Palette::new(
            unbound_theme::ThemeKind::Dark,
            &[
                (Token::SURFACE, Color::new(0.1, 0.1, 0.1, 1.0)),
                (Token::SURFACE_RAISED, Color::new(0.2, 0.2, 0.2, 1.0)),
            ],
        )
    }

    fn prim(kind: PrimType, size: [f32; 2], token: Token, z: u16) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size,
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: u32::from(token.raw()),
            border_token_or_tex: 0,
            prim_type_and_flags: u32::from(kind as u8),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: 0,
        }
    }

    #[test]
    fn redundant_same_color_background_layers_merge_into_layer_below() {
        let palette = test_palette();
        let viewport = Vec2::new(800.0, 600.0);
        // 层 0：背景 + 文本（非纯背景）；层 2/3：同色纯背景；层 4：异色纯背景。
        let prims = vec![
            prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 1),
            prim(PrimType::Glyph, [40.0, 16.0], Token::SURFACE, 2),
            prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 3),
            prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 4),
            prim(
                PrimType::RoundedRect,
                [800.0, 600.0],
                Token::SURFACE_RAISED,
                5,
            ),
        ];
        let host_layers = vec![0u32, 0, 2, 3, 4];
        let infos = analyze_exploded_layers(&prims, &host_layers, &[], &[], viewport, &palette);
        assert_eq!(infos.len(), 4);
        assert!(
            !infos[0].background_only,
            "a layer containing glyphs is not background-only"
        );
        assert!(infos[1].background_only && !infos[1].redundant_background);
        assert!(
            infos[2].redundant_background,
            "same-color background layer must be flagged redundant"
        );
        assert_eq!(infos[2].merged_into, Some(2));
        assert!(
            !infos[3].redundant_background,
            "different-color background layer must not be merged"
        );

        let mut compaction = LayerCompactionResult {
            prim_layers: vec![0, 0, 2, 3, 4],
            active_layers: vec![0, 2, 3, 4],
            layer_count: 4,
            region_layers: vec![2, 3],
            ..LayerCompactionResult::default()
        };
        let mut infos = infos;
        merge_redundant_backgrounds(&mut compaction, &mut infos);
        assert_eq!(compaction.active_layers, vec![0, 2, 4]);
        assert_eq!(compaction.layer_count, 3);
        assert_eq!(compaction.prim_layers, vec![0, 0, 2, 2, 4]);
        assert_eq!(compaction.region_layers, vec![2, 2]);
        assert_eq!(infos.len(), 3);
        assert_eq!(infos.iter().filter(|i| i.layer == 2).count(), 1);
    }

    #[test]
    fn hidden_layer_flags_and_manifest_roundtrip() {
        let mut entries = vec![2u32, 2, 5];
        let mut hidden = FxHashSet::default();
        hidden.insert(2u16);
        apply_hidden_layers(&mut entries, &hidden);
        assert_eq!(entries[0] >> 16, 1);
        assert_eq!(entries[2] >> 16, 0);
        assert_eq!(entries[2] & 0xFFFF, 5);

        let mut stale = FxHashSet::default();
        stale.insert(3u16);
        prune_hidden_layers(&mut stale, &[0, 2, 5]);
        assert!(stale.is_empty(), "stale hidden layer ids must be pruned");

        let infos = vec![ExplodedLayerInfo {
            layer: 2,
            primitive_count: 7,
            background_only: true,
            color_rgba: Some([1, 2, 3, 255]),
            display_name: Some(String::from("Panel")),
            ..ExplodedLayerInfo::default()
        }];
        let manifest = build_layer_manifest(&infos, &hidden, true, 24.0, [0.0, 0.0, 800.0, 600.0]);
        assert_eq!(manifest.layer_count, 1);
        assert_eq!(manifest.visible_layer_count, 0);
        assert!(manifest.layers[0].hidden);
        assert!(manifest.layers[0].background_only);
        let json = layer_manifest_json(&manifest);
        let parsed: serde_json::Value =
            serde_json::from_str(&json).expect("manifest must be valid JSON");
        assert_eq!(parsed["schema"], "dunting.exploded-layers.v1");
        assert_eq!(parsed["layers"][0]["layer"], 2);
        assert_eq!(parsed["layers"][0]["displayName"], "Panel");
    }

    #[test]
    fn layer_row_label_includes_index_count_and_name() {
        let info = ExplodedLayerInfo {
            layer: 5,
            primitive_count: 12,
            display_name: Some(String::from("ContentGrid")),
            ..ExplodedLayerInfo::default()
        };
        assert_eq!(info.hud_label(), "L5 · ContentGrid · 12p");
        let fallback = ExplodedLayerInfo {
            layer: 1,
            primitive_count: 3,
            tree_path: Some(String::from("WindowRoot > Shell > Card")),
            ..ExplodedLayerInfo::default()
        };
        assert_eq!(fallback.hud_label(), "L1 · Card · 3p");
    }

    #[test]
    fn transparent_placeholders_are_filtered_from_counts_and_layers() {
        let palette = Palette::new(
            unbound_theme::ThemeKind::Dark,
            &[
                (Token::SURFACE, Color::new(0.1, 0.1, 0.1, 1.0)),
                (Token::HEADER_BG, Color::new(0.1, 0.1, 0.1, 0.0)),
                (Token::CARD_BORDER, Color::new(0.4, 0.4, 0.4, 1.0)),
            ],
        );
        let viewport = Vec2::new(800.0, 600.0);

        let mut zero_opacity = prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 1);
        zero_opacity.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(1, 0.0);

        let token_none = prim(PrimType::RoundedRect, [800.0, 600.0], Token::NONE, 2);
        let transparent_header = prim(PrimType::RoundedRect, [800.0, 32.0], Token::HEADER_BG, 3);

        // 带可见 1px 描边的 Token::NONE 矩形不是纯占位图元，必须保留。
        let mut outlined_none = prim(PrimType::RoundedRect, [300.0, 200.0], Token::NONE, 4);
        outlined_none.border_width = unbound_math::f16::f32_to_f16(1.0);
        outlined_none.border_token_or_tex = u32::from(Token::CARD_BORDER.raw());

        let visible_bg = prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 5);

        let prims = vec![
            zero_opacity,
            token_none,
            transparent_header,
            outlined_none,
            visible_bg,
        ];
        // 层 0 仅含纯透明占位图元；层 1 含占位 + 可见描边矩形；层 2 含可见实底。
        let host_layers = vec![0u32, 0, 1, 1, 2];
        let infos = analyze_exploded_layers(&prims, &host_layers, &[], &[], viewport, &palette);

        assert_eq!(infos.len(), 2, "pure placeholder layer 0 must be excluded");
        assert_eq!(infos[0].layer, 1);
        assert_eq!(
            infos[0].primitive_count, 1,
            "transparent HEADER_BG must not be counted alongside visible outlined rect"
        );
        assert_eq!(infos[1].layer, 2);
        assert_eq!(infos[1].primitive_count, 1);
        assert!(infos[1].same_color_overlap_warning.is_none());
    }

    #[test]
    fn visible_same_color_overlap_emits_diagnostic_warning_even_with_children_or_merge() {
        let palette = test_palette();
        let viewport = Vec2::new(800.0, 600.0);
        // 层 0：实色底板 + 文本（非 background_only）；层 1：同色实底；层 2：相邻同色纯背景。
        let prims = vec![
            prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 1),
            prim(PrimType::Glyph, [40.0, 16.0], Token::SURFACE, 2),
            prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 3),
            prim(PrimType::RoundedRect, [800.0, 600.0], Token::SURFACE, 4),
        ];
        let host_layers = vec![0u32, 0, 1, 2];
        let mut infos = analyze_exploded_layers(&prims, &host_layers, &[], &[], viewport, &palette);
        assert_eq!(infos.len(), 3);
        assert!(infos[0].same_color_overlap_warning.is_none());
        assert_eq!(infos[1].overlap_source_layer, Some(0));
        assert!(
            infos[1].same_color_overlap_warning.is_some(),
            "same-color overlap above non-background-only layer must emit diagnostic warning"
        );
        assert_eq!(infos[2].overlap_source_layer, Some(0));
        assert!(infos[2].redundant_background);

        let mut compaction = LayerCompactionResult {
            prim_layers: host_layers,
            active_layers: vec![0, 1, 2],
            layer_count: 3,
            ..LayerCompactionResult::default()
        };
        merge_redundant_backgrounds(&mut compaction, &mut infos);
        assert_eq!(infos.len(), 2);
        assert!(
            infos[1].same_color_overlap_warning.is_some(),
            "merged surviving layer must retain diagnostic warning instead of silently hiding overlap"
        );

        let manifest = build_layer_manifest(
            &infos,
            &FxHashSet::default(),
            true,
            24.0,
            [0.0, 0.0, 800.0, 600.0],
        );
        assert_eq!(manifest.overlap_warning_count, 1);
        let parsed: serde_json::Value =
            serde_json::from_str(&layer_manifest_json(&manifest)).expect("valid manifest JSON");
        assert_eq!(parsed["overlapWarningCount"], 1);
        assert!(parsed["layers"][1]["sameColorOverlapWarning"].is_string());
    }

    #[test]
    fn translucent_theme_token_and_direct_rgba_do_not_trigger_same_color_overlap_warning() {
        let palette = Palette::new(
            unbound_theme::ThemeKind::Dark,
            &[(Token::HOVER, Color::new(0.25, 0.25, 0.25, 0.35))],
        );
        let viewport = Vec2::new(800.0, 600.0);

        let token_l0 = prim(PrimType::RoundedRect, [800.0, 600.0], Token::HOVER, 1);
        let token_l1 = prim(PrimType::RoundedRect, [800.0, 600.0], Token::HOVER, 2);

        let mut direct_l2 = prim(PrimType::RoundedRect, [800.0, 600.0], Token::NONE, 3);
        direct_l2.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        direct_l2.fill_token_or_uv = u32::from_le_bytes([64, 64, 64, 128]);
        let mut direct_l3 = direct_l2;
        direct_l3.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(4, 1.0);

        let prims = vec![token_l0, token_l1, direct_l2, direct_l3];
        let host_layers = vec![0u32, 1, 2, 3];
        let infos = analyze_exploded_layers(&prims, &host_layers, &[], &[], viewport, &palette);

        assert_eq!(infos.len(), 4);
        for info in &infos {
            assert!(
                !info.background_only,
                "translucent surface on layer {} must not be treated as opaque background",
                info.layer
            );
            assert!(
                info.same_color_overlap_warning.is_none(),
                "translucent surface on layer {} must not trigger opaque overlap warning: {:?}",
                info.layer,
                info.same_color_overlap_warning
            );
            assert!(info.overlap_source_layer.is_none());
            assert!(!info.redundant_background);
        }
    }
}
