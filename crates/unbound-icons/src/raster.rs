use std::borrow::Cow;
use std::fmt::Write as _;
use std::io::Cursor;

use resvg::tiny_skia;
use resvg::usvg;

use crate::types::{FillRule, LineCap, LineJoin, PathIconSource, PathPaint};

pub const MAX_ICON_ATLAS_DIM: u32 = 512;

const MAX_SVG_INPUT_BYTES: usize = 1024 * 1024;
const MAX_SVG_NESTING_DEPTH: usize = 128;
const MAX_ICON_PNG_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_ICON_PNG_DIM: u32 = 4096;
const MAX_ICON_PNG_PIXELS: usize = 16_000_000;
const MAX_ICON_PNG_DECODE_BYTES: usize = 64 * 1024 * 1024;

#[must_use]
pub fn physical_icon_size(logical: f32, scale_factor: f32) -> u32 {
    if !logical.is_finite() || !scale_factor.is_finite() {
        return 1;
    }
    let px = (logical.max(1.0) * scale_factor.max(0.25)).round();
    (px as u32).clamp(1, MAX_ICON_ATLAS_DIM)
}

#[must_use]
pub fn hash_bytes_fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[must_use]
pub fn hash_extend_fnv1a64(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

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

pub fn apply_alpha_bleeding_1pass(rgba: &mut [u8], width: u32, height: u32) {
    let w = width as usize;
    let h = height as usize;
    let Some(total_bytes) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
        return;
    };
    if w == 0 || h == 0 || rgba.len() < total_bytes {
        return;
    }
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

#[must_use]
pub fn rasterize_svg_rgba8(svg: &str, phys_w: u32, phys_h: u32) -> Option<Vec<u8>> {
    let pixmap = rasterize_svg_pixmap(svg, phys_w, phys_h)?;
    let pw = phys_w + 2;
    let ph = phys_h + 2;
    let w = phys_w as usize;
    let h = phys_h as usize;
    let row_bytes = w * 4;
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

#[must_use]
pub fn rasterize_path_r8(path: &PathIconSource, phys_w: u32, phys_h: u32) -> Option<Vec<u8>> {
    let svg = path_source_to_svg(path);
    rasterize_svg_r8(&svg, phys_w, phys_h)
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticSvgLayers {
    pub primary: String,
    pub accent: String,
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
        i += 1;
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
