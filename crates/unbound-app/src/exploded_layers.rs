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

    let mut infos: Vec<ExplodedLayerInfo> = accum
        .into_iter()
        .map(|(layer, acc)| {
            let background_only = acc.primitive_count > 0
                && acc.background_surfaces == acc.primitive_count
                && !acc.mixed_background;
            ExplodedLayerInfo {
                layer,
                z_band: acc.z_band,
                tree_depth: 0,
                primitive_count: acc.primitive_count,
                node_count: 0,
                background_only,
                background_fill_key: background_only.then_some(acc.background_fill_key).flatten(),
                color_rgba: background_only.then_some(acc.color_rgba).flatten(),
                redundant_background: false,
                merged_into: None,
                display_name: None,
                tree_path: None,
            }
        })
        .collect();
    infos.sort_by_key(|info| info.layer);

    // 相邻层同色冗余背景判定：仅当上一层（更低层）也是同色纯背景时才折叠。
    let mut previous_background: Option<(u16, u32)> = None;
    for info in &mut infos {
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

/// 判断图元是否为不透明背景表面，并返回其填充键与 sRGB 主色。
fn background_surface_descriptor(
    prim: &GpuPrimitiveInstance,
    host_area: f32,
    palette: &Palette,
) -> Option<(u32, [u8; 4])> {
    if prim.opacity() < 0.95 {
        return None;
    }
    if !matches!(
        prim.prim_type(),
        PrimType::RoundedRect | PrimType::Triangle | PrimType::ConcaveCorner
    ) {
        return None;
    }
    let area = (prim.size[0].max(0.0)) * (prim.size[1].max(0.0));
    if area < host_area * EXPLODED_BACKGROUND_COVERAGE_RATIO {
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
    if flags & PrimFlags::DIRECT_RGBA_FILL.bits() != 0 {
        return Some((
            0x8000_0000 | prim.fill_token_or_uv,
            prim.fill_token_or_uv.to_le_bytes(),
        ));
    }
    let raw = (prim.fill_token_or_uv & 0xFFFF) as u16;
    if raw == Token::NONE.raw() {
        return None;
    }
    Some((u32::from(raw), token_to_srgb8(palette, Token::new(raw))))
}

fn token_to_srgb8(palette: &Palette, token: Token) -> [u8; 4] {
    let [r, g, b, a] = palette.color(token).to_array();
    let enc =
        |v: f32| (unbound_math::color::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    [
        enc(r),
        enc(g),
        enc(b),
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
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

    let merged: FxHashSet<u16> = infos
        .iter()
        .filter(|info| info.merged_into.is_some())
        .map(|info| info.layer)
        .collect();
    infos.retain(|info| !merged.contains(&info.layer));
    for info in infos.iter_mut() {
        info.layer = resolve(info.layer);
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
}

/// 单帧只读图层清单（`schema` 固定为 `dunting.exploded-layers.v1`）。
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExplodedLayerManifest {
    pub schema: &'static str,
    pub layer_count: u16,
    pub visible_layer_count: u16,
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
        })
        .collect();
    let visible_layer_count =
        u16::try_from(rows.iter().filter(|r| !r.hidden).count()).unwrap_or(u16::MAX);
    ExplodedLayerManifest {
        schema: "dunting.exploded-layers.v1",
        layer_count: u16::try_from(rows.len()).unwrap_or(u16::MAX),
        visible_layer_count,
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
}
