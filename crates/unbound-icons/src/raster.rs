//! 物理像素矢量光栅化管线：基于 `resvg` + `tiny-skia`（ADR-0078）。
//!
//! 契约要点：
//! - 单色与双色图层光栅化后提取 `px[3]` 覆盖率写入带 `1px` 透明 padding 的 R8 缓冲区；
//! - 多色 SVG 与彩色位图执行精确整数反预乘（Straight Alpha）与单趟 8-邻域 Alpha Bleeding，
//!   在深色背景动画 `BILINEAR` 采样下严格保证零黑边。

use std::borrow::Cow;
use std::fmt::Write as _;
use std::io::Cursor;

use resvg::tiny_skia;
use resvg::usvg;

use crate::types::{FillRule, LineCap, LineJoin, PathIconSource, PathPaint};

/// 图标图集允许的单边最大物理像素尺寸（超出部分应走外部纹理槽位）。
pub const MAX_ICON_ATLAS_DIM: u32 = 512;

/// 单份图标 SVG 输入允许的最大字节数（1 MiB），防止恶意超长 SVG 造成解析 DoS。
const MAX_SVG_INPUT_BYTES: usize = 1024 * 1024;
/// SVG 语义拆层允许的最大元素嵌套深度，防止极端深层嵌套耗尽堆内存。
const MAX_SVG_NESTING_DEPTH: usize = 128;
/// 图标 PNG 压缩输入允许的最大字节数（16 MiB）。
const MAX_ICON_PNG_INPUT_BYTES: usize = 16 * 1024 * 1024;
/// 图标 PNG 允许的最大单边尺寸（4096px）。
const MAX_ICON_PNG_DIM: u32 = 4096;
/// 图标 PNG 允许的最大像素总数（16M 像素）。
const MAX_ICON_PNG_PIXELS: usize = 16_000_000;
/// 图标 PNG 解码输出缓冲最大字节数（64 MiB）。
const MAX_ICON_PNG_DECODE_BYTES: usize = 64 * 1024 * 1024;

/// 按逻辑边长与窗口缩放倍率计算精确物理像素尺寸（钳制至 `1..=512`）。
#[must_use]
pub fn physical_icon_size(logical: f32, scale_factor: f32) -> u32 {
    if !logical.is_finite() || !scale_factor.is_finite() {
        return 1;
    }
    let px = (logical.max(1.0) * scale_factor.max(0.25)).round();
    (px as u32).clamp(1, MAX_ICON_ATLAS_DIM)
}

/// 稳定 64-bit FNV-1a 哈希（用于跨帧确定性图标缓存键，不依赖随机 HashState）。
#[must_use]
pub fn hash_bytes_fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// 在已有 64-bit FNV-1a 哈希值上继续混入字节序列。
#[must_use]
pub fn hash_extend_fnv1a64(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// 将 `tiny-skia` 输出的预乘 RGBA8 精确反预乘为 `unbound-gpu` 要求的直通 Alpha RGBA8。
pub fn unpremultiply_rgba8(pm: &[u8], out: &mut [u8]) {
    for (src, dst) in pm.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3];
        if a == 0 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            dst.copy_from_slice(src);
        } else {
            let a32 = u32::from(a);
            let half = a32 >> 1;
            dst[0] = ((u32::from(src[0]) * 255 + half) / a32).min(255) as u8;
            dst[1] = ((u32::from(src[1]) * 255 + half) / a32).min(255) as u8;
            dst[2] = ((u32::from(src[2]) * 255 + half) / a32).min(255) as u8;
            dst[3] = a;
        }
    }
}

/// 单趟 8-邻域 Alpha Bleeding：将非透明边缘像素 RGB 外扩至相邻 `a == 0` 透明像素（保持 `a = 0`）。
///
/// 用于防止动画期 `BILINEAR` 采样跨透明边缘插值出 `[0,0,0]` 黑晕。
pub fn apply_alpha_bleeding_1pass(rgba: &mut [u8], width: u32, height: u32) {
    let w = width as usize;
    let h = height as usize;
    let Some(total_bytes) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
        return;
    };
    if w == 0 || h == 0 || rgba.len() < total_bytes {
        return;
    }
    // 快路径：全不透明或全透明图像无需拷贝快照与边缘扩散。
    let mut has_transparent = false;
    let mut has_opaque = false;
    for px in rgba[..total_bytes].chunks_exact(4) {
        if px[3] == 0 {
            has_transparent = true;
        } else {
            has_opaque = true;
        }
        if has_transparent && has_opaque {
            break;
        }
    }
    if !has_transparent || !has_opaque {
        return;
    }
    let snapshot = rgba[..total_bytes].to_vec();
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            if snapshot[idx + 3] != 0 {
                continue;
            }
            let mut sum_r: u32 = 0;
            let mut sum_g: u32 = 0;
            let mut sum_b: u32 = 0;
            let mut count: u32 = 0;

            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(h - 1);
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(w - 1);
            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if ny == y && nx == x {
                        continue;
                    }
                    let nidx = (ny * w + nx) * 4;
                    if snapshot[nidx + 3] > 0 {
                        sum_r += u32::from(snapshot[nidx]);
                        sum_g += u32::from(snapshot[nidx + 1]);
                        sum_b += u32::from(snapshot[nidx + 2]);
                        count += 1;
                    }
                }
            }
            if let Some(nz) = std::num::NonZeroU32::new(count) {
                rgba[idx] = (sum_r / nz) as u8;
                rgba[idx + 1] = (sum_g / nz) as u8;
                rgba[idx + 2] = (sum_b / nz) as u8;
                rgba[idx + 3] = 0;
            }
        }
    }
}

/// 将内部紧凑 R8 覆盖率图打包为四周带 `1px` 透明边界（`0x00`）的上传缓冲。
#[must_use]
pub fn pack_r8_with_padding(alpha: &[u8], phys_w: u32, phys_h: u32) -> Vec<u8> {
    let Some(pw_u32) = phys_w.checked_add(2) else {
        return Vec::new();
    };
    let Some(ph_u32) = phys_h.checked_add(2) else {
        return Vec::new();
    };
    let pw = pw_u32 as usize;
    let ph = ph_u32 as usize;
    let Some(total) = pw.checked_mul(ph) else {
        return Vec::new();
    };
    let w = phys_w as usize;
    let h = phys_h as usize;
    let mut padded = vec![0u8; total];
    for y in 0..h {
        let src_start = y * w;
        let dst_start = (y + 1) * pw + 1;
        if src_start
            .checked_add(w)
            .is_some_and(|end| end <= alpha.len())
        {
            padded[dst_start..dst_start + w].copy_from_slice(&alpha[src_start..src_start + w]);
        }
    }
    padded
}

/// 从直通或预乘 RGBA8 像素中提取 Alpha 通道，并打包为带 `1px` 透明边界的 R8 上传缓冲。
#[must_use]
pub fn pack_rgba_alpha_mask_padded(rgba: &[u8], phys_w: u32, phys_h: u32) -> Vec<u8> {
    let Some(pw_u32) = phys_w.checked_add(2) else {
        return Vec::new();
    };
    let Some(ph_u32) = phys_h.checked_add(2) else {
        return Vec::new();
    };
    let pw = pw_u32 as usize;
    let ph = ph_u32 as usize;
    let Some(total) = pw.checked_mul(ph) else {
        return Vec::new();
    };
    let w = phys_w as usize;
    let h = phys_h as usize;
    let mut padded = vec![0u8; total];
    for y in 0..h {
        let dst_row = (y + 1) * pw + 1;
        for x in 0..w {
            let src_idx = (y * w + x) * 4 + 3;
            if src_idx < rgba.len() {
                padded[dst_row + x] = rgba[src_idx];
            }
        }
    }
    padded
}

/// 将直通 RGBA8 像素打包为四周带 `1px` 边界的上传缓冲并执行单趟 Alpha Bleeding。
#[must_use]
pub fn pack_rgba_straight_padded_bleed(straight_rgba: &[u8], phys_w: u32, phys_h: u32) -> Vec<u8> {
    let Some(pw) = phys_w.checked_add(2) else {
        return Vec::new();
    };
    let Some(ph) = phys_h.checked_add(2) else {
        return Vec::new();
    };
    let Some(total_bytes) = (pw as usize)
        .checked_mul(ph as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return Vec::new();
    };
    let w = phys_w as usize;
    let h = phys_h as usize;
    let row_bytes = w * 4;
    let mut padded = vec![0u8; total_bytes];
    for y in 0..h {
        let src_start = y * row_bytes;
        let dst_start = ((y + 1) * (pw as usize) + 1) * 4;
        if src_start
            .checked_add(row_bytes)
            .is_some_and(|end| end <= straight_rgba.len())
        {
            padded[dst_start..dst_start + row_bytes]
                .copy_from_slice(&straight_rgba[src_start..src_start + row_bytes]);
        }
    }
    apply_alpha_bleeding_1pass(&mut padded, pw, ph);
    padded
}

/// 将 SVG 文本光栅化到物理像素 `tiny-skia::Pixmap`（等比居中适应 `phys_w × phys_h`）。
fn rasterize_svg_pixmap(svg: &str, phys_w: u32, phys_h: u32) -> Option<tiny_skia::Pixmap> {
    if phys_w == 0
        || phys_h == 0
        || phys_w > MAX_ICON_ATLAS_DIM
        || phys_h > MAX_ICON_ATLAS_DIM
        || svg.len() > MAX_SVG_INPUT_BYTES
        || svg.as_bytes().contains(&0)
    {
        return None;
    }
    let opts = usvg::Options::default();
    let tree = usvg::Tree::from_str(svg, &opts).ok()?;
    let tree_size = tree.size();
    if !tree_size.width().is_finite()
        || !tree_size.height().is_finite()
        || tree_size.width() <= 0.0
        || tree_size.height() <= 0.0
    {
        return None;
    }

    let scale_x = phys_w as f32 / tree_size.width();
    let scale_y = phys_h as f32 / tree_size.height();
    let scale = scale_x.min(scale_y);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let tx = (phys_w as f32 - tree_size.width() * scale) * 0.5;
    let ty = (phys_h as f32 - tree_size.height() * scale) * 0.5;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);

    let mut pixmap = tiny_skia::Pixmap::new(phys_w, phys_h)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}

/// 将单色 SVG 光栅化为带 `1px` 透明边界的 R8 覆盖率掩码（尺寸 `(phys_w+2) × (phys_h+2)`）。
#[must_use]
pub fn rasterize_svg_r8(svg: &str, phys_w: u32, phys_h: u32) -> Option<Vec<u8>> {
    if phys_w == 0
        || phys_h == 0
        || phys_w > MAX_ICON_ATLAS_DIM
        || phys_h > MAX_ICON_ATLAS_DIM
        || svg.len() > MAX_SVG_INPUT_BYTES
        || svg.as_bytes().contains(&0)
    {
        return None;
    }
    // 将 currentColor 统一替换为纯白，确保 resvg 产出完整不透明覆盖率。
    let normalized;
    let svg_src = if svg.contains("currentColor") {
        normalized = svg.replace("currentColor", "#ffffff");
        normalized.as_str()
    } else {
        svg
    };
    let pixmap = rasterize_svg_pixmap(svg_src, phys_w, phys_h)?;
    Some(pack_rgba_alpha_mask_padded(pixmap.data(), phys_w, phys_h))
}

/// 将多色 SVG 光栅化为带 `1px` Bleeding 边界的直通 RGBA8 缓冲（尺寸 `(phys_w+2) × (phys_h+2) × 4`）。
#[must_use]
pub fn rasterize_svg_rgba8(svg: &str, phys_w: u32, phys_h: u32) -> Option<Vec<u8>> {
    let pixmap = rasterize_svg_pixmap(svg, phys_w, phys_h)?;
    let pw = phys_w + 2;
    let ph = phys_h + 2;
    let w = phys_w as usize;
    let h = phys_h as usize;
    let row_bytes = w * 4;
    // 直接按行反预乘写入带 1px padding 的目标缓冲，省去中间 straight RGBA8 整图分配。
    let mut padded = vec![0u8; (pw as usize) * (ph as usize) * 4];
    let pm = pixmap.data();
    for y in 0..h {
        let src_start = y * row_bytes;
        let dst_start = ((y + 1) * (pw as usize) + 1) * 4;
        unpremultiply_rgba8(
            &pm[src_start..src_start + row_bytes],
            &mut padded[dst_start..dst_start + row_bytes],
        );
    }
    apply_alpha_bleeding_1pass(&mut padded, pw, ph);
    Some(padded)
}

/// 将 `PathIconSource` 组装为标准最小 SVG 并光栅化为带 `1px` 边界的 R8 覆盖率掩码。
#[must_use]
pub fn rasterize_path_r8(path: &PathIconSource, phys_w: u32, phys_h: u32) -> Option<Vec<u8>> {
    let svg = path_source_to_svg(path);
    rasterize_svg_r8(&svg, phys_w, phys_h)
}

/// 将 `PathIconSource` 转换为最小无 XML 冗余的纯白 `<svg>` 文本。
#[must_use]
pub fn path_source_to_svg(path: &PathIconSource) -> String {
    let vb = path.view_box;
    let vb_x = if vb.origin.x.is_finite() {
        vb.origin.x
    } else {
        0.0
    };
    let vb_y = if vb.origin.y.is_finite() {
        vb.origin.y
    } else {
        0.0
    };
    let vb_w = if vb.size.x.is_finite() {
        vb.size.x.max(1.0)
    } else {
        1.0
    };
    let vb_h = if vb.size.y.is_finite() {
        vb.size.y.max(1.0)
    } else {
        1.0
    };
    let fill_rule_str = |r: FillRule| match r {
        FillRule::NonZero => "nonzero",
        FillRule::EvenOdd => "evenodd",
    };
    let cap_str = |c: LineCap| match c {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    };
    let join_str = |j: LineJoin| match j {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    };

    let mut out = String::with_capacity(path.data.len() + 192);
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb_x} {vb_y} {vb_w} {vb_h}"><path d=""#
    );
    // 快路径：标准路径不含控制字符或 XML 转义敏感字符时直接追加。
    let needs_sanitize = path
        .data
        .bytes()
        .any(|b| b < 0x20 || matches!(b, b'"' | b'<' | b'>' | b'&'));
    if !needs_sanitize {
        out.push_str(&path.data);
    } else {
        for ch in path.data.chars() {
            match ch {
                '"' => out.push_str("&quot;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '&' => out.push_str("&amp;"),
                c if c.is_ascii_control() && !matches!(c, '\t' | '\n' | '\r') => {}
                c => out.push(c),
            }
        }
    }
    out.push_str("\" ");
    match path.paint {
        PathPaint::Fill { fill_rule } => {
            let _ = write!(
                out,
                r##"fill="#ffffff" fill-rule="{}" stroke="none""##,
                fill_rule_str(fill_rule)
            );
        }
        PathPaint::Stroke { width, cap, join } => {
            let w = if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            };
            let _ = write!(
                out,
                r##"fill="none" stroke="#ffffff" stroke-width="{w}" stroke-linecap="{}" stroke-linejoin="{}""##,
                cap_str(cap),
                join_str(join)
            );
        }
        PathPaint::FillAndStroke {
            fill_rule,
            stroke_width,
            cap,
            join,
        } => {
            let w = if stroke_width.is_finite() {
                stroke_width.max(0.0)
            } else {
                0.0
            };
            let _ = write!(
                out,
                r##"fill="#ffffff" fill-rule="{}" stroke="#ffffff" stroke-width="{w}" stroke-linecap="{}" stroke-linejoin="{}""##,
                fill_rule_str(fill_rule),
                cap_str(cap),
                join_str(join)
            );
        }
    }
    out.push_str("/></svg>");
    out
}

/// 多语义 SVG 拆层结果（最多 3 个语义槽，分别对应 `IconRasterMode::DuotoneLayer(0..=2)`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticSvgLayers {
    /// 第 0 槽：主色图层（`currentColor` / `var(--icon-primary)` / `var(--primary-color)`）。
    pub primary: String,
    /// 第 1 槽：强调色图层（`var(--accent-color)` / `accentColor` / `var(--icon-accent)`）。
    pub accent: String,
    /// 第 2 槽（可选）：次级辅助色图层（`var(--secondary-color)` / `secondaryColor` / `var(--icon-secondary)`）。
    /// 仅当输入 SVG 中至少有一个图形节点解析到次级语义槽时为 `Some(...)`。
    pub secondary: Option<String>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SemanticSlot {
    Primary,
    Accent,
    Secondary,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PaintKind {
    Inherit,
    None,
    Slot(SemanticSlot),
    Other,
}

#[derive(Copy, Clone, Debug)]
struct InheritedPaint {
    fill: PaintKind,
    stroke: PaintKind,
}

#[inline]
fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn classify_paint_value(raw: &str) -> PaintKind {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PaintKind::Inherit;
    }
    if trimmed.eq_ignore_ascii_case("inherit") {
        return PaintKind::Inherit;
    }
    if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("transparent") {
        return PaintKind::None;
    }
    if trimmed.eq_ignore_ascii_case("currentcolor")
        || starts_with_ignore_ascii_case(trimmed, "var(--icon-primary")
        || starts_with_ignore_ascii_case(trimmed, "var(--primary-color")
    {
        return PaintKind::Slot(SemanticSlot::Primary);
    }
    if trimmed.eq_ignore_ascii_case("accentcolor")
        || starts_with_ignore_ascii_case(trimmed, "var(--accent-color")
        || starts_with_ignore_ascii_case(trimmed, "var(--icon-accent")
    {
        return PaintKind::Slot(SemanticSlot::Accent);
    }
    if trimmed.eq_ignore_ascii_case("secondarycolor")
        || starts_with_ignore_ascii_case(trimmed, "var(--secondary-color")
        || starts_with_ignore_ascii_case(trimmed, "var(--icon-secondary")
    {
        return PaintKind::Slot(SemanticSlot::Secondary);
    }
    PaintKind::Other
}

fn is_shape_tag(tag: &str) -> bool {
    matches!(
        tag,
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "use"
    )
}

fn is_passthrough_defs_tag(tag: &str) -> bool {
    matches!(tag, "defs" | "clipPath" | "mask" | "style")
}

/// 解析单个 XML 开始/自闭合标签中的属性列表，返回 `(name, quote, raw_value)`。
#[expect(
    clippy::string_slice,
    reason = "XML attribute parser only slices at verified ASCII whitespace, '=', '/', and quote byte offsets"
)]
fn parse_xml_attributes_into<'a>(attr_str: &'a str, attrs: &mut Vec<(&'a str, char, &'a str)>) {
    attrs.clear();
    let bytes = attr_str.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= len {
            break;
        }
        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let name = &attr_str[name_start..i];
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len || bytes[i] != b'=' {
            if i == name_start {
                i += 1;
            }
            continue;
        }
        i += 1; // skip '='
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let quote = bytes[i] as char;
        if quote == '"' || quote == '\'' {
            i += 1;
            let val_start = i;
            while i < len && bytes[i] as char != quote {
                i += 1;
            }
            let val = &attr_str[val_start..i];
            if i < len {
                i += 1;
            }
            if !name.is_empty() {
                attrs.push((name, quote, val));
            }
        } else {
            let val_start = i;
            while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
                i += 1;
            }
            if !name.is_empty() {
                attrs.push((name, '"', &attr_str[val_start..i]));
            }
        }
    }
}

/// 解析内联 `style="..."`，抽取 `fill`/`stroke` 并返回剔除这两项后的剩余样式字符串。
fn split_inline_style(style: &str) -> (PaintKind, PaintKind, String) {
    let mut fill = PaintKind::Inherit;
    let mut stroke = PaintKind::Inherit;
    let mut kept = Vec::new();

    for decl in style.split(';') {
        let trimmed = decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            if key.eq_ignore_ascii_case("fill") {
                fill = classify_paint_value(v);
                continue;
            }
            if key.eq_ignore_ascii_case("stroke") {
                stroke = classify_paint_value(v);
                continue;
            }
        }
        kept.push(trimmed);
    }

    (fill, stroke, kept.join(";"))
}

fn resolve_paint(local: PaintKind, inherited: PaintKind) -> PaintKind {
    match local {
        PaintKind::Inherit => inherited,
        other => other,
    }
}

fn paint_matches_slot(paint: PaintKind, target: SemanticSlot) -> bool {
    match paint {
        PaintKind::Slot(slot) => slot == target,
        PaintKind::Other => target == SemanticSlot::Primary,
        PaintKind::Inherit | PaintKind::None => false,
    }
}

#[expect(
    clippy::string_slice,
    reason = "SVG semantic layer splitter only slices at verified ASCII tag/comment delimiters ('<', '>', '/')"
)]
fn build_semantic_layer_svg(svg: &str, target: SemanticSlot) -> (String, bool) {
    if svg.len() > MAX_SVG_INPUT_BYTES {
        return (String::new(), false);
    }
    let mut out = String::with_capacity(svg.len() + 64);
    let mut stack: Vec<InheritedPaint> = Vec::new();
    let mut attrs_buf: Vec<(&str, char, &str)> = Vec::new();
    let mut filtered_attrs: Vec<(&str, char, Cow<'_, str>)> = Vec::new();
    let mut passthrough_depth: usize = 0;
    let mut matched_any = false;

    let bytes = svg.as_bytes();
    let len = bytes.len();
    let mut pos = 0;

    while pos < len {
        let Some(lt_rel) = svg[pos..].find('<') else {
            out.push_str(&svg[pos..]);
            break;
        };
        let lt = pos + lt_rel;
        if lt > pos {
            out.push_str(&svg[pos..lt]);
        }

        // 注释 `<!-- ... -->`
        if svg[lt..].starts_with("<!--") {
            if let Some(end_rel) = svg[lt + 4..].find("-->") {
                let end = lt + 4 + end_rel + 3;
                out.push_str(&svg[lt..end]);
                pos = end;
                continue;
            }
            out.push_str(&svg[lt..]);
            break;
        }

        // 处理指令 `<? ... ?>` 或声明 `<! ... >`
        if svg[lt..].starts_with("<?") || svg[lt..].starts_with("<!") {
            if let Some(gt_rel) = svg[lt..].find('>') {
                let end = lt + gt_rel + 1;
                out.push_str(&svg[lt..end]);
                pos = end;
                continue;
            }
            out.push_str(&svg[lt..]);
            break;
        }

        // 查找标签结束 `>`（忽略引号内部）
        let mut gt = lt + 1;
        let mut in_quote: Option<u8> = None;
        while gt < len {
            let b = bytes[gt];
            if let Some(q) = in_quote {
                if b == q {
                    in_quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                in_quote = Some(b);
            } else if b == b'>' {
                break;
            }
            gt += 1;
        }
        if gt >= len {
            out.push_str(&svg[lt..]);
            break;
        }

        let token = &svg[lt..=gt];
        pos = gt + 1;

        let inner = token[1..token.len() - 1].trim();
        if let Some(close_name) = inner.strip_prefix('/') {
            let tag = close_name.trim();
            if passthrough_depth > 0 {
                if is_passthrough_defs_tag(tag) {
                    passthrough_depth -= 1;
                }
                out.push_str(token);
                continue;
            }
            let _ = stack.pop();
            out.push_str(token);
            continue;
        }

        let self_closing = inner.ends_with('/');
        let body = if self_closing {
            inner[..inner.len() - 1].trim_end()
        } else {
            inner
        };
        let (tag, attr_part) = match body.find(|c: char| c.is_ascii_whitespace()) {
            Some(idx) => (&body[..idx], &body[idx..]),
            None => (body, ""),
        };

        if passthrough_depth > 0 {
            if !self_closing && is_passthrough_defs_tag(tag) {
                passthrough_depth += 1;
            }
            out.push_str(token);
            continue;
        }
        if is_passthrough_defs_tag(tag) {
            if !self_closing {
                passthrough_depth += 1;
            }
            out.push_str(token);
            continue;
        }

        // SVG 规范：根元素默认填充为实体（归入 Primary），默认无描边。
        let parent = stack.last().copied().unwrap_or(InheritedPaint {
            fill: PaintKind::Other,
            stroke: PaintKind::None,
        });

        parse_xml_attributes_into(attr_part, &mut attrs_buf);
        let mut attr_fill = PaintKind::Inherit;
        let mut attr_stroke = PaintKind::Inherit;
        let mut style_fill = PaintKind::Inherit;
        let mut style_stroke = PaintKind::Inherit;
        filtered_attrs.clear();

        for &(name, quote, val) in &attrs_buf {
            if name.eq_ignore_ascii_case("fill") {
                attr_fill = classify_paint_value(val);
            } else if name.eq_ignore_ascii_case("stroke") {
                attr_stroke = classify_paint_value(val);
            } else if name.eq_ignore_ascii_case("style") {
                let (sf, ss, kept_style) = split_inline_style(val);
                style_fill = sf;
                style_stroke = ss;
                if !kept_style.is_empty() {
                    filtered_attrs.push((name, quote, Cow::Owned(kept_style)));
                }
            } else {
                filtered_attrs.push((name, quote, Cow::Borrowed(val)));
            }
        }

        // CSS 内联 style 优先级高于同元素 presentation 属性。
        let local_fill = resolve_paint(style_fill, attr_fill);
        let local_stroke = resolve_paint(style_stroke, attr_stroke);
        let effective = InheritedPaint {
            fill: resolve_paint(local_fill, parent.fill),
            stroke: resolve_paint(local_stroke, parent.stroke),
        };

        if !self_closing {
            if stack.len() >= MAX_SVG_NESTING_DEPTH {
                return (String::new(), false);
            }
            stack.push(effective);
        }

        if is_shape_tag(tag) {
            let fill_hit = paint_matches_slot(effective.fill, target);
            let stroke_hit = paint_matches_slot(effective.stroke, target);
            if fill_hit || stroke_hit {
                matched_any = true;
            }
            let out_fill = if fill_hit { "#ffffff" } else { "none" };
            let out_stroke = if stroke_hit { "#ffffff" } else { "none" };
            out.push('<');
            out.push_str(tag);
            for &(name, quote, ref val) in &filtered_attrs {
                out.push(' ');
                out.push_str(name);
                out.push('=');
                out.push(quote);
                out.push_str(val);
                out.push(quote);
            }
            out.push_str(r#" fill=""#);
            out.push_str(out_fill);
            out.push_str(r#"" stroke=""#);
            out.push_str(out_stroke);
            out.push('"');
            if self_closing {
                out.push_str("/>");
            } else {
                out.push('>');
            }
        } else {
            // 容器节点（如 <svg>/<g>）剥离颜色属性避免误屏蔽子元素，保留其余所有布局/变换/线宽属性。
            out.push('<');
            out.push_str(tag);
            for &(name, quote, ref val) in &filtered_attrs {
                out.push(' ');
                out.push_str(name);
                out.push('=');
                out.push(quote);
                out.push_str(val);
                out.push(quote);
            }
            if self_closing {
                out.push_str("/>");
            } else {
                out.push('>');
            }
        }
    }

    (out, matched_any)
}

/// 属性/节点级多语义 SVG 拆层：正确处理 `<g fill="currentColor">` 等祖先属性继承，
/// 并支持最多 3 个语义槽（`primary` / `accent` / 可选 `secondary`，对应 `DuotoneLayer(0..=2)`）。
#[must_use]
pub fn split_semantic_svg_layers(svg: &str) -> SemanticSvgLayers {
    let (primary, _) = build_semantic_layer_svg(svg, SemanticSlot::Primary);
    let (accent, _) = build_semantic_layer_svg(svg, SemanticSlot::Accent);
    let (secondary_svg, has_secondary) = build_semantic_layer_svg(svg, SemanticSlot::Secondary);
    SemanticSvgLayers {
        primary,
        accent,
        secondary: has_secondary.then_some(secondary_svg),
    }
}

/// 解码 PNG 字节流为直通 Alpha RGBA8 像素数据。
#[must_use]
pub fn decode_png_rgba8(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.is_empty() || bytes.len() > MAX_ICON_PNG_INPUT_BYTES {
        return None;
    }
    let limits = png::Limits {
        bytes: MAX_ICON_PNG_DECODE_BYTES,
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let header = reader.info();
    if header.width == 0
        || header.height == 0
        || header.width > MAX_ICON_PNG_DIM
        || header.height > MAX_ICON_PNG_DIM
    {
        return None;
    }
    let header_pixels = (header.width as usize).checked_mul(header.height as usize)?;
    if header_pixels > MAX_ICON_PNG_PIXELS {
        return None;
    }
    let buf_size = reader.output_buffer_size()?;
    if buf_size > MAX_ICON_PNG_DECODE_BYTES {
        return None;
    }
    let mut raw = vec![0u8; buf_size];
    let info = reader.next_frame(&mut raw).ok()?;
    let w = info.width;
    let h = info.height;
    let pixels = (w as usize).checked_mul(h as usize)?;
    let out_bytes = pixels.checked_mul(4)?;
    let frame_len = info.buffer_size();

    let rgba = match info.color_type {
        png::ColorType::Rgba => {
            raw.truncate(frame_len);
            raw
        }
        png::ColorType::Rgb => {
            let src = &raw[..frame_len];
            let mut out = Vec::with_capacity(out_bytes);
            for chunk in src.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let src = &raw[..frame_len];
            let mut out = Vec::with_capacity(out_bytes);
            for chunk in src.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let src = &raw[..frame_len];
            let mut out = Vec::with_capacity(out_bytes);
            for &g in src {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };
    Some((w, h, rgba))
}

/// 对直通 RGBA8 位图做简单高质量双线性缩放至目标物理尺寸（供 `BitmapIcon`/`ImageIcon` 按 DPI 入图集）。
#[must_use]
pub fn resize_rgba8_bilinear(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return Vec::new();
    }
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let Some(expected_src) = sw.checked_mul(sh).and_then(|n| n.checked_mul(4)) else {
        return Vec::new();
    };
    if src.len() < expected_src {
        return Vec::new();
    }
    if src_w == dst_w && src_h == dst_h {
        return src[..expected_src].to_vec();
    }
    let Some(dst_len) = dw.checked_mul(dh).and_then(|n| n.checked_mul(4)) else {
        return Vec::new();
    };
    let mut out = vec![0u8; dst_len];

    let scale_x = src_w as f32 / dst_w as f32;
    let scale_y = src_h as f32 / dst_h as f32;
    let max_x = (src_w - 1) as f32;
    let max_y = (src_h - 1) as f32;
    const INV_255: f32 = 1.0 / 255.0;

    // 预计算水平方向双线性采样点与权重，避免内层循环按像素重复计算浮点坐标。
    let x_taps: Vec<(usize, usize, f32)> = (0..dw)
        .map(|x| {
            let fx = ((x as f32 + 0.5) * scale_x - 0.5).clamp(0.0, max_x);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = fx - x0 as f32;
            (x0, x1, wx)
        })
        .collect();

    for y in 0..dh {
        let fy = ((y as f32 + 0.5) * scale_y - 0.5).clamp(0.0, max_y);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = fy - y0 as f32;
        let inv_wy = 1.0 - wy;

        for (x, &(x0, x1, wx)) in x_taps.iter().enumerate() {
            let inv_wx = 1.0 - wx;

            let sample = |sx: usize, sy: usize| -> [f32; 4] {
                let i = (sy * sw + sx) * 4;
                let a = f32::from(src[i + 3]) * INV_255;
                // 在预乘空间插值，防止透明边缘混入脏色。
                [
                    f32::from(src[i]) * a,
                    f32::from(src[i + 1]) * a,
                    f32::from(src[i + 2]) * a,
                    a,
                ]
            };

            let p00 = sample(x0, y0);
            let p10 = sample(x1, y0);
            let p01 = sample(x0, y1);
            let p11 = sample(x1, y1);

            let w00 = inv_wx * inv_wy;
            let w10 = wx * inv_wy;
            let w01 = inv_wx * wy;
            let w11 = wx * wy;

            let pm_r = p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11;
            let pm_g = p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11;
            let pm_b = p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11;
            let a = (p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11).clamp(0.0, 1.0);

            let di = (y * dw + x) * 4;
            if a > 1e-4 {
                out[di] = (pm_r / a).round().clamp(0.0, 255.0) as u8;
                out[di + 1] = (pm_g / a).round().clamp(0.0, 255.0) as u8;
                out[di + 2] = (pm_b / a).round().clamp(0.0, 255.0) as u8;
                out[di + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_rasterizer_and_splitter_reject_oversized_and_deeply_nested_inputs() {
        // 超过 1 MiB 上限的 SVG 必须被快速拒绝。
        let mut huge_svg = String::with_capacity(MAX_SVG_INPUT_BYTES + 128);
        huge_svg.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#);
        while huge_svg.len() <= MAX_SVG_INPUT_BYTES {
            huge_svg.push_str(r#"<path d="M0 0h1v1z"/>"#);
        }
        huge_svg.push_str("</svg>");
        assert!(rasterize_svg_r8(&huge_svg, 24, 24).is_none());
        assert!(rasterize_svg_rgba8(&huge_svg, 24, 24).is_none());
        let layers = split_semantic_svg_layers(&huge_svg);
        assert!(layers.primary.is_empty());
        assert!(layers.secondary.is_none());

        // 超过最大嵌套深度的 SVG 在语义拆层时必须安全中止而非无界增长。
        let mut deep_svg = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg">"#);
        for _ in 0..=MAX_SVG_NESTING_DEPTH {
            deep_svg.push_str("<g>");
        }
        deep_svg.push_str(r#"<path d="M0 0h1v1z"/>"#);
        for _ in 0..=MAX_SVG_NESTING_DEPTH {
            deep_svg.push_str("</g>");
        }
        deep_svg.push_str("</svg>");
        let deep_layers = split_semantic_svg_layers(&deep_svg);
        assert!(deep_layers.primary.is_empty());
    }

    #[test]
    fn decode_png_rgba8_rejects_decompression_bomb_header() {
        // 构造合法 PNG 签名与 65535x65535 IHDR，验证在分配像素缓冲前即被拒绝。
        fn crc32(bytes: &[u8]) -> u32 {
            let mut crc: u32 = 0xFFFF_FFFF;
            for &b in bytes {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            !crc
        }

        let mut png_bytes = Vec::new();
        png_bytes.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
        let mut ihdr = Vec::with_capacity(17);
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&65_535u32.to_be_bytes());
        ihdr.extend_from_slice(&65_535u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        png_bytes.extend_from_slice(&13u32.to_be_bytes());
        png_bytes.extend_from_slice(&ihdr);
        png_bytes.extend_from_slice(&crc32(&ihdr).to_be_bytes());
        png_bytes.extend_from_slice(&0u32.to_be_bytes());
        png_bytes.extend_from_slice(b"IDAT");
        png_bytes.extend_from_slice(&crc32(b"IDAT").to_be_bytes());

        assert!(decode_png_rgba8(&png_bytes).is_none());
    }

    #[test]
    fn resize_rgba8_bilinear_preserves_uniform_color_with_precomputed_taps() {
        let mut src = Vec::with_capacity(4 * 4 * 4);
        for _ in 0..16 {
            src.extend_from_slice(&[80, 160, 240, 200]);
        }
        let dst = resize_rgba8_bilinear(&src, 4, 4, 6, 6);
        assert_eq!(dst.len(), 6 * 6 * 4);
        for px in dst.chunks_exact(4) {
            assert_eq!(px, [80, 160, 240, 200]);
        }
    }
}
