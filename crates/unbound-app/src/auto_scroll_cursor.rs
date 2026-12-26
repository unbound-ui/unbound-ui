use std::sync::OnceLock;

use unbound_input::CursorKind;
use unbound_widgets::{AutoScrollAxes, AutoScrollDirection};

const CURSOR_SIZE: u32 = 32;
const CURSOR_HOTSPOT: u32 = CURSOR_SIZE / 2;

#[derive(Clone, Copy, Debug)]
struct AutoScrollCursorSet {
    center_omni: Option<CursorKind>,
    center_vertical: Option<CursorKind>,
    center_horizontal: Option<CursorKind>,
    north: Option<CursorKind>,
    north_east: Option<CursorKind>,
    east: Option<CursorKind>,
    south_east: Option<CursorKind>,
    south: Option<CursorKind>,
    south_west: Option<CursorKind>,
    west: Option<CursorKind>,
    north_west: Option<CursorKind>,
}

static CURSOR_SET: OnceLock<AutoScrollCursorSet> = OnceLock::new();

#[must_use]
pub(crate) fn auto_scroll_cursor_kind(
    axes: AutoScrollAxes,
    direction: AutoScrollDirection,
) -> CursorKind {
    let set = CURSOR_SET.get_or_init(build_and_register_cursor_set);
    let custom = match direction {
        AutoScrollDirection::Center => {
            if axes.horizontal && axes.vertical {
                set.center_omni
            } else if axes.vertical {
                set.center_vertical
            } else {
                set.center_horizontal
            }
        }
        AutoScrollDirection::North => set.north,
        AutoScrollDirection::NorthEast => set.north_east,
        AutoScrollDirection::East => set.east,
        AutoScrollDirection::SouthEast => set.south_east,
        AutoScrollDirection::South => set.south,
        AutoScrollDirection::SouthWest => set.south_west,
        AutoScrollDirection::West => set.west,
        AutoScrollDirection::NorthWest => set.north_west,
    };
    custom.unwrap_or_else(|| fallback_cursor_kind(axes, direction))
}

#[must_use]
const fn fallback_cursor_kind(axes: AutoScrollAxes, direction: AutoScrollDirection) -> CursorKind {
    match direction {
        AutoScrollDirection::Center => {
            if axes.horizontal && axes.vertical {
                CursorKind::Move
            } else if axes.vertical {
                CursorKind::ResizeNorthSouth
            } else {
                CursorKind::ResizeEastWest
            }
        }
        AutoScrollDirection::North | AutoScrollDirection::South => CursorKind::ResizeNorthSouth,
        AutoScrollDirection::East | AutoScrollDirection::West => CursorKind::ResizeEastWest,
        AutoScrollDirection::NorthWest | AutoScrollDirection::SouthEast => {
            CursorKind::ResizeNorthWestSouthEast
        }
        AutoScrollDirection::NorthEast | AutoScrollDirection::SouthWest => {
            CursorKind::ResizeNorthEastSouthWest
        }
    }
}

fn build_and_register_cursor_set() -> AutoScrollCursorSet {
    AutoScrollCursorSet {
        center_omni: register_bitmap(&render_center_cursor(true, true)),
        center_vertical: register_bitmap(&render_center_cursor(false, true)),
        center_horizontal: register_bitmap(&render_center_cursor(true, false)),
        north: register_bitmap(&render_direction_cursor(0.0, -1.0)),
        north_east: register_bitmap(&render_direction_cursor(
            core::f32::consts::FRAC_1_SQRT_2,
            -core::f32::consts::FRAC_1_SQRT_2,
        )),
        east: register_bitmap(&render_direction_cursor(1.0, 0.0)),
        south_east: register_bitmap(&render_direction_cursor(
            core::f32::consts::FRAC_1_SQRT_2,
            core::f32::consts::FRAC_1_SQRT_2,
        )),
        south: register_bitmap(&render_direction_cursor(0.0, 1.0)),
        south_west: register_bitmap(&render_direction_cursor(
            -core::f32::consts::FRAC_1_SQRT_2,
            core::f32::consts::FRAC_1_SQRT_2,
        )),
        west: register_bitmap(&render_direction_cursor(-1.0, 0.0)),
        north_west: register_bitmap(&render_direction_cursor(
            -core::f32::consts::FRAC_1_SQRT_2,
            -core::f32::consts::FRAC_1_SQRT_2,
        )),
    }
}

fn register_bitmap(rgba: &[u8]) -> Option<CursorKind> {
    unbound_platform::register_custom_cursor(
        rgba,
        CURSOR_SIZE,
        CURSOR_SIZE,
        CURSOR_HOTSPOT,
        CURSOR_HOTSPOT,
    )
    .map(|id| CursorKind::Custom(id.0))
}

fn render_center_cursor(horizontal: bool, vertical: bool) -> Vec<u8> {
    let mut buf = vec![0u8; (CURSOR_SIZE * CURSOR_SIZE * 4) as usize];
    let c = CURSOR_HOTSPOT as f32;
    for y in 0..CURSOR_SIZE {
        for x in 0..CURSOR_SIZE {
            let px = x as f32 + 0.5 - c;
            let py = y as f32 + 0.5 - c;

            let mut d = (px * px + py * py).sqrt() - 2.3;
            if vertical {
                d = d.min(sd_triangle(px, py, (0.0, -11.5), (-3.5, -7.0), (3.5, -7.0)));
                d = d.min(sd_triangle(px, py, (0.0, 11.5), (-3.5, 7.0), (3.5, 7.0)));
            }
            if horizontal {
                d = d.min(sd_triangle(px, py, (-11.5, 0.0), (-7.0, -3.5), (-7.0, 3.5)));
                d = d.min(sd_triangle(px, py, (11.5, 0.0), (7.0, -3.5), (7.0, 3.5)));
            }
            write_outlined_sdf_pixel(&mut buf, x, y, d);
        }
    }
    buf
}

fn render_direction_cursor(dir_x: f32, dir_y: f32) -> Vec<u8> {
    let mut buf = vec![0u8; (CURSOR_SIZE * CURSOR_SIZE * 4) as usize];
    let c = CURSOR_HOTSPOT as f32;
    let perp_x = -dir_y;
    let perp_y = dir_x;

    let tip = (dir_x * 12.0, dir_y * 12.0);
    let left = (dir_x * 5.0 + perp_x * 4.5, dir_y * 5.0 + perp_y * 4.5);
    let right = (dir_x * 5.0 - perp_x * 4.5, dir_y * 5.0 - perp_y * 4.5);

    for y in 0..CURSOR_SIZE {
        for x in 0..CURSOR_SIZE {
            let px = x as f32 + 0.5 - c;
            let py = y as f32 + 0.5 - c;
            let d_dot = (px * px + py * py).sqrt() - 2.2;
            let d_arrow = sd_triangle(px, py, tip, left, right);
            let d = d_dot.min(d_arrow);
            write_outlined_sdf_pixel(&mut buf, x, y, d);
        }
    }
    buf
}

fn write_outlined_sdf_pixel(buf: &mut [u8], x: u32, y: u32, sdf: f32) {
    let outline_alpha = (1.5 - sdf).clamp(0.0, 1.0);
    if outline_alpha <= 0.0 {
        return;
    }
    let fill_alpha = (0.4 - sdf).clamp(0.0, 1.0);
    let rgb = (fill_alpha * 255.0).round() as u8;
    let a = (outline_alpha * 255.0).round() as u8;
    let idx = ((y * CURSOR_SIZE + x) * 4) as usize;
    buf[idx] = rgb;
    buf[idx + 1] = rgb;
    buf[idx + 2] = rgb;
    buf[idx + 3] = a;
}

fn sd_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    let (ax, ay) = a;
    let (bx, by) = b;
    let (cx, cy) = c;
    let e0x = bx - ax;
    let e0y = by - ay;
    let e1x = cx - bx;
    let e1y = cy - by;
    let e2x = ax - cx;
    let e2y = ay - cy;

    let v0x = px - ax;
    let v0y = py - ay;
    let v1x = px - bx;
    let v1y = py - by;
    let v2x = px - cx;
    let v2y = py - cy;

    let pq0 = ((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y)).clamp(0.0, 1.0);
    let pq1 = ((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y)).clamp(0.0, 1.0);
    let pq2 = ((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y)).clamp(0.0, 1.0);

    let d0x = v0x - e0x * pq0;
    let d0y = v0y - e0y * pq0;
    let d1x = v1x - e1x * pq1;
    let d1y = v1y - e1y * pq1;
    let d2x = v2x - e2x * pq2;
    let d2y = v2y - e2y * pq2;

    let s = (e0x * e2y - e0y * e2x).signum();
    let d0 = (d0x * d0x + d0y * d0y, s * (v0x * e0y - v0y * e0x));
    let d1 = (d1x * d1x + d1y * d1y, s * (v1x * e1y - v1y * e1x));
    let d2 = (d2x * d2x + d2y * d2y, s * (v2x * e2y - v2y * e2x));

    let min_dist_sq = d0.0.min(d1.0).min(d2.0);
    let min_cross = d0.1.min(d1.1).min(d2.1);
    -min_dist_sq.sqrt() * min_cross.signum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_and_direction_bitmaps_have_valid_size_and_opaque_hotspot() {
        let omni = render_center_cursor(true, true);
        assert_eq!(omni.len(), (CURSOR_SIZE * CURSOR_SIZE * 4) as usize);
        let center_idx = ((CURSOR_HOTSPOT * CURSOR_SIZE + CURSOR_HOTSPOT) * 4) as usize;
        assert!(omni[center_idx + 3] > 200);

        let south = render_direction_cursor(0.0, 1.0);
        assert_eq!(south.len(), (CURSOR_SIZE * CURSOR_SIZE * 4) as usize);
        assert!(south[center_idx + 3] > 200);
    }

    #[test]
    fn auto_scroll_cursor_kind_resolves_custom_or_fallback() {
        let vertical = AutoScrollAxes {
            horizontal: false,
            vertical: true,
        };
        let kind = auto_scroll_cursor_kind(vertical, AutoScrollDirection::South);
        assert!(matches!(
            kind,
            CursorKind::Custom(_) | CursorKind::ResizeNorthSouth
        ));
    }
}
