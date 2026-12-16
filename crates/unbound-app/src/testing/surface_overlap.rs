//! 帧级同色背景重叠检测断言工具（ADR-0129 跨仓自动化防回归门禁）。
//!
//! 供上游 `unbound-ui` Showcase 回归测试与下游桌面应用（如 `dunting`）集成测试共用：
//! 在无头运行时单帧场景（[`AppRuntime::scene`]）或原始 [`GpuPrimitiveInstance`] 图元流上，
//! 自动豁免透明占位图元（[`is_transparent_placeholder_primitive`]），按当前主题 [`Palette`]
//! 解析所有大面积不透明背景矩形的实际 sRGB RGBA8 颜色，并拦截任意几何大面积重叠且颜色相同
//! 的冗余双层底板。

use core::fmt;

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType};
use unbound_math::Rect;
use unbound_theme::{Palette, ThemeSet, Token};

use crate::exploded_layers::is_transparent_placeholder_primitive;
use crate::{AppRuntime, Application};

/// 帧级同色背景重叠检测配置。
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceOverlapConfig {
    /// 纳入背景底板审计的最小有效不透明度（`0.0..=1.0`，默认 `0.95`）。
    pub min_alpha: f32,
    /// 纳入背景底板审计的最小逻辑像素面积（默认 `4096.0`，约 `64×64` px，排除小图标/徽章/细线）。
    pub min_area_px2: f32,
    /// 触发违例的最小重叠区域面积（默认 `4096.0`）。
    pub min_overlap_area_px2: f32,
    /// 触发违例的最小重叠占比（`交集面积 / min(下层面积, 上层面积)`，默认 `0.50`）。
    pub min_overlap_ratio: f32,
    /// 同色判定的单通道 sRGB8 容差（默认 `1`，兼容 f16 LUT 舍入误差）。
    pub color_channel_tolerance: u8,
    /// 显式豁免的逻辑节点键集合（按需由调用方注入）。
    pub ignored_node_keys: FxHashSet<u64>,
}

impl Default for SurfaceOverlapConfig {
    fn default() -> Self {
        Self {
            min_alpha: 0.95,
            min_area_px2: 4096.0,
            min_overlap_area_px2: 4096.0,
            min_overlap_ratio: 0.50,
            color_channel_tolerance: 1,
            ignored_node_keys: FxHashSet::default(),
        }
    }
}

impl SurfaceOverlapConfig {
    /// 设置纳入背景底板审计的最小逻辑像素面积。
    #[must_use]
    pub const fn with_min_area_px2(mut self, min_area_px2: f32) -> Self {
        self.min_area_px2 = min_area_px2;
        self
    }

    /// 设置触发违例的最小重叠面积与最小重叠占比。
    #[must_use]
    pub const fn with_min_overlap(
        mut self,
        min_overlap_area_px2: f32,
        min_overlap_ratio: f32,
    ) -> Self {
        self.min_overlap_area_px2 = min_overlap_area_px2;
        self.min_overlap_ratio = min_overlap_ratio;
        self
    }

    /// 添加显式豁免的逻辑节点键列表。
    #[must_use]
    pub fn with_ignored_nodes(mut self, keys: impl IntoIterator<Item = u64>) -> Self {
        self.ignored_node_keys.extend(keys);
        self
    }
}

/// 单条帧级同色背景叠压违例记录。
#[derive(Clone, Debug, PartialEq)]
pub struct SameColorSurfaceOverlap {
    /// 下层图元索引。
    pub lower_prim_index: usize,
    /// 上层图元索引。
    pub upper_prim_index: usize,
    /// 下层所属 UI 节点键（当传入 `node_spans` 时回填）。
    pub lower_node_key: Option<u64>,
    /// 上层所属 UI 节点键（当传入 `node_spans` 时回填）。
    pub upper_node_key: Option<u64>,
    /// 下层图元深度 `z`。
    pub lower_z: u16,
    /// 上层图元深度 `z`。
    pub upper_z: u16,
    /// 下层几何矩形。
    pub lower_rect: Rect,
    /// 上层几何矩形。
    pub upper_rect: Rect,
    /// 重叠交集矩形。
    pub overlap_rect: Rect,
    /// 相对较小表面的重叠占比（`0.0..=1.0`）。
    pub overlap_ratio: f32,
    /// 解析后的 sRGB RGBA8 背景色。
    pub color_rgba: [u8; 4],
    /// 下层主题令牌（直接 RGBA 填充时为 `None`）。
    pub lower_token: Option<Token>,
    /// 上层主题令牌（直接 RGBA 填充时为 `None`）。
    pub upper_token: Option<Token>,
}

impl fmt::Display for SameColorSurfaceOverlap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b, a] = self.color_rgba;
        write!(
            f,
            "SameColorSurfaceOverlap(color=#{r:02X}{g:02X}{b:02X}{a:02X}, \
             lower=prim#{}(node={:?}, z={}, rect={:.0}x{:.0}@{:.0},{:.0}, token={:?}), \
             upper=prim#{}(node={:?}, z={}, rect={:.0}x{:.0}@{:.0},{:.0}, token={:?}), \
             overlap={:.0}x{:.0}, ratio={:.2})",
            self.lower_prim_index,
            self.lower_node_key,
            self.lower_z,
            self.lower_rect.size.x,
            self.lower_rect.size.y,
            self.lower_rect.origin.x,
            self.lower_rect.origin.y,
            self.lower_token.map(Token::raw),
            self.upper_prim_index,
            self.upper_node_key,
            self.upper_z,
            self.upper_rect.size.x,
            self.upper_rect.size.y,
            self.upper_rect.origin.x,
            self.upper_rect.origin.y,
            self.upper_token.map(Token::raw),
            self.overlap_rect.size.x,
            self.overlap_rect.size.y,
            self.overlap_ratio,
        )
    }
}

/// 单帧同色背景重叠检查报告。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceOverlapReport {
    /// 纳入审计的大面积可见背景表面数量。
    pub checked_surfaces: usize,
    /// 本帧按 ADR-0129 透明占位豁免规则跳过的纯占位图元数量。
    pub filtered_placeholders: usize,
    /// 检测到的同色背景叠压违例列表。
    pub overlaps: Vec<SameColorSurfaceOverlap>,
}

impl SurfaceOverlapReport {
    /// 当前帧是否存在零同色背景叠压违例。
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.overlaps.is_empty()
    }

    /// 生成便于断言失败输出的人类可读摘要。
    #[must_use]
    pub fn summary(&self) -> String {
        if self.overlaps.is_empty() {
            return format!(
                "clean (checked_surfaces={}, filtered_placeholders={})",
                self.checked_surfaces, self.filtered_placeholders
            );
        }
        let mut out = format!(
            "found {} same-color background overlap(s) across {} checked surface(s) \
             (filtered_placeholders={}):\n",
            self.overlaps.len(),
            self.checked_surfaces,
            self.filtered_placeholders
        );
        for (idx, item) in self.overlaps.iter().enumerate() {
            out.push_str(&format!("  {}. {item}\n", idx + 1));
        }
        out
    }
}

#[derive(Clone, Copy)]
struct AuditedSurface {
    prim_index: usize,
    node_key: Option<u64>,
    z: u16,
    rect: Rect,
    area: f32,
    rgba: [u8; 4],
    token: Option<Token>,
}

/// 在给定图元流与主题调色板上执行帧级同色背景重叠审计。
#[must_use]
pub fn check_primitives_surface_overlaps(
    primitives: &[GpuPrimitiveInstance],
    node_spans: Option<&FxHashMap<u64, (u32, u32)>>,
    palette: &Palette,
    config: &SurfaceOverlapConfig,
) -> SurfaceOverlapReport {
    let prim_to_node = node_spans.map(|spans| build_prim_node_lookup(primitives.len(), spans));

    let mut report = SurfaceOverlapReport::default();
    let mut surfaces: Vec<AuditedSurface> = Vec::new();

    for (idx, prim) in primitives.iter().enumerate() {
        if is_transparent_placeholder_primitive(prim, palette) {
            report.filtered_placeholders = report.filtered_placeholders.saturating_add(1);
            continue;
        }
        let node_key = prim_to_node
            .as_ref()
            .and_then(|lookup| lookup.get(idx).copied().flatten());
        if let Some(key) = node_key {
            if config.ignored_node_keys.contains(&key) {
                continue;
            }
        }
        let Some((rgba, token)) = resolve_opaque_surface_color(prim, palette, config.min_alpha)
        else {
            continue;
        };
        let w = prim.size[0].max(0.0);
        let h = prim.size[1].max(0.0);
        let area = w * h;
        if area < config.min_area_px2 {
            continue;
        }
        let rect = Rect::new(prim.local_pos[0], prim.local_pos[1], w, h);
        surfaces.push(AuditedSurface {
            prim_index: idx,
            node_key,
            z: prim.depth_u16(),
            rect,
            area,
            rgba,
            token,
        });
    }

    report.checked_surfaces = surfaces.len();
    for i in 0..surfaces.len() {
        let a = surfaces[i];
        for &b in &surfaces[(i + 1)..] {
            if !colors_match(a.rgba, b.rgba, config.color_channel_tolerance) {
                continue;
            }
            let overlap_rect = a.rect.intersect(&b.rect);
            let overlap_area = overlap_rect.size.x.max(0.0) * overlap_rect.size.y.max(0.0);
            if overlap_area < config.min_overlap_area_px2 {
                continue;
            }
            let min_area = a.area.min(b.area).max(1.0);
            let overlap_ratio = (overlap_area / min_area).clamp(0.0, 1.0);
            if overlap_ratio < config.min_overlap_ratio {
                continue;
            }
            let (lower, upper) = if a.z <= b.z { (a, b) } else { (b, a) };
            report.overlaps.push(SameColorSurfaceOverlap {
                lower_prim_index: lower.prim_index,
                upper_prim_index: upper.prim_index,
                lower_node_key: lower.node_key,
                upper_node_key: upper.node_key,
                lower_z: lower.z,
                upper_z: upper.z,
                lower_rect: lower.rect,
                upper_rect: upper.rect,
                overlap_rect,
                overlap_ratio,
                color_rgba: upper.rgba,
                lower_token: lower.token,
                upper_token: upper.token,
            });
        }
    }

    report
}

/// 断言给定图元流不存在任何同色背景叠压违例，违例时输出完整诊断摘要并 panic。
pub fn assert_primitives_no_same_color_surface_overlap(
    primitives: &[GpuPrimitiveInstance],
    node_spans: Option<&FxHashMap<u64, (u32, u32)>>,
    palette: &Palette,
    config: &SurfaceOverlapConfig,
) {
    let report = check_primitives_surface_overlaps(primitives, node_spans, palette, config);
    assert!(
        report.is_clean(),
        "Frame same-color background overlap gate failed: {}",
        report.summary()
    );
}

/// 使用默认配置检查无头运行时当前帧的同色背景重叠情况。
#[must_use]
pub fn check_frame_surface_overlaps<A: Application>(rt: &AppRuntime<A>) -> SurfaceOverlapReport {
    check_frame_surface_overlaps_with_config(rt, &SurfaceOverlapConfig::default())
}

/// 使用自定义配置检查无头运行时当前帧的同色背景重叠情况。
#[must_use]
pub fn check_frame_surface_overlaps_with_config<A: Application>(
    rt: &AppRuntime<A>,
    config: &SurfaceOverlapConfig,
) -> SurfaceOverlapReport {
    let theme_set = ThemeSet::default_set();
    let palette = theme_set.palette(rt.context().theme);
    let scene = rt.scene();
    check_primitives_surface_overlaps(&scene.primitives, Some(&scene.node_spans), palette, config)
}

/// 使用默认配置断言无头运行时当前帧不存在同色背景叠压。
pub fn assert_frame_no_same_color_surface_overlap<A: Application>(rt: &AppRuntime<A>) {
    assert_frame_no_same_color_surface_overlap_with_config(rt, &SurfaceOverlapConfig::default());
}

/// 使用自定义配置断言无头运行时当前帧不存在同色背景叠压。
pub fn assert_frame_no_same_color_surface_overlap_with_config<A: Application>(
    rt: &AppRuntime<A>,
    config: &SurfaceOverlapConfig,
) {
    let report = check_frame_surface_overlaps_with_config(rt, config);
    assert!(
        report.is_clean(),
        "Frame same-color background overlap gate failed (theme={:?}): {}",
        rt.context().theme,
        report.summary()
    );
}

fn build_prim_node_lookup(
    prim_count: usize,
    node_spans: &FxHashMap<u64, (u32, u32)>,
) -> Vec<Option<u64>> {
    let mut lookup = vec![None; prim_count];
    for (&node_key, &(start, end)) in node_spans {
        let s = (start as usize).min(prim_count);
        let e = (end as usize).min(prim_count);
        for slot in &mut lookup[s..e] {
            *slot = Some(node_key);
        }
    }
    lookup
}

fn resolve_opaque_surface_color(
    prim: &GpuPrimitiveInstance,
    palette: &Palette,
    min_alpha: f32,
) -> Option<([u8; 4], Option<Token>)> {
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
        return Some(([r, g, b, (eff_a * 255.0).round() as u8], None));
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
        [enc(r), enc(g), enc(b), (eff_a * 255.0).round() as u8],
        Some(token),
    ))
}

fn colors_match(a: [u8; 4], b: [u8; 4], tolerance: u8) -> bool {
    a[0].abs_diff(b[0]) <= tolerance
        && a[1].abs_diff(b[1]) <= tolerance
        && a[2].abs_diff(b[2]) <= tolerance
        && a[3].abs_diff(b[3]) <= tolerance
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::CLIP_NONE;
    use unbound_math::Color;
    use unbound_theme::ThemeKind;

    fn test_palette() -> Palette {
        Palette::new(
            ThemeKind::Dark,
            &[
                (Token::SURFACE, Color::new(0.014, 0.014, 0.014, 1.0)),
                (
                    Token::WORKSPACE_SURFACE,
                    Color::new(0.009, 0.009, 0.009, 1.0),
                ),
                (Token::SURFACE_RAISED, Color::new(0.024, 0.024, 0.024, 1.0)),
                (Token::HEADER_BG, Color::new(0.014, 0.014, 0.014, 0.0)),
            ],
        )
    }

    fn rect_prim(pos: [f32; 2], size: [f32; 2], token: Token, z: u16) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: pos,
            size,
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: u32::from(token.raw()),
            border_token_or_tex: 0,
            prim_type_and_flags: u32::from(PrimType::RoundedRect as u8),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: 0,
        }
    }

    #[test]
    fn detects_same_color_nested_background_and_ignores_placeholders() {
        let palette = test_palette();
        let prims = vec![
            rect_prim([0.0, 0.0], [1200.0, 800.0], Token::WORKSPACE_SURFACE, 10),
            rect_prim([200.0, 48.0], [1000.0, 752.0], Token::WORKSPACE_SURFACE, 20),
            rect_prim([0.0, 0.0], [1200.0, 800.0], Token::NONE, 25),
            rect_prim([0.0, 0.0], [1200.0, 32.0], Token::HEADER_BG, 30),
        ];
        let mut spans = FxHashMap::default();
        spans.insert(0x1001, (0, 1));
        spans.insert(0x1002, (1, 2));

        let report = check_primitives_surface_overlaps(
            &prims,
            Some(&spans),
            &palette,
            &SurfaceOverlapConfig::default(),
        );
        assert_eq!(report.filtered_placeholders, 2);
        assert_eq!(report.checked_surfaces, 2);
        assert_eq!(report.overlaps.len(), 1);
        assert_eq!(report.overlaps[0].lower_node_key, Some(0x1001));
        assert_eq!(report.overlaps[0].upper_node_key, Some(0x1002));
        assert!((report.overlaps[0].overlap_ratio - 1.0).abs() < 1e-3);
    }

    #[test]
    fn distinct_semantic_surfaces_and_disjoint_siblings_pass_cleanly() {
        let palette = test_palette();
        let prims = vec![
            rect_prim([0.0, 0.0], [1200.0, 800.0], Token::SURFACE, 10),
            rect_prim([0.0, 48.0], [600.0, 752.0], Token::WORKSPACE_SURFACE, 20),
            rect_prim([600.0, 48.0], [600.0, 752.0], Token::WORKSPACE_SURFACE, 20),
            rect_prim([24.0, 80.0], [320.0, 200.0], Token::SURFACE_RAISED, 30),
        ];
        assert_primitives_no_same_color_surface_overlap(
            &prims,
            None,
            &palette,
            &SurfaceOverlapConfig::default(),
        );
    }
}
