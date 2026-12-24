//! 通用九宫格容器停靠锚点（ADR-0081）。
//!
//! 为浮层、通知、HUD 与缩放提示等组件提供统一的 9 方位定位原语与
//! 视口安全边距防越界钳制能力，与画布变换操纵手柄保持语义分离。

use crate::rect::Rect;
use crate::vec2::Vec2;

/// 矩形容器内的通用九宫格停靠锚点。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum RectAnchor {
    /// 左上角。
    TopLeft,
    /// 顶部水平居中。
    TopCenter,
    /// 右上角。
    TopRight,
    /// 左侧垂直居中。
    CenterLeft,
    /// 容器正中心（默认值）。
    #[default]
    Center,
    /// 右侧垂直居中。
    CenterRight,
    /// 左下角。
    BottomLeft,
    /// 底部水平居中。
    BottomCenter,
    /// 右下角。
    BottomRight,
}

impl RectAnchor {
    /// 按行优先顺序排列的全部九宫格锚点。
    pub const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::CenterLeft,
        Self::Center,
        Self::CenterRight,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    /// 返回当前锚点在 `[0.0, 1.0]²` 坐标系中的归一化偏移。
    #[inline]
    #[must_use]
    pub const fn normalized(&self) -> Vec2 {
        match self {
            Self::TopLeft => Vec2::new(0.0, 0.0),
            Self::TopCenter => Vec2::new(0.5, 0.0),
            Self::TopRight => Vec2::new(1.0, 0.0),
            Self::CenterLeft => Vec2::new(0.0, 0.5),
            Self::Center => Vec2::new(0.5, 0.5),
            Self::CenterRight => Vec2::new(1.0, 0.5),
            Self::BottomLeft => Vec2::new(0.0, 1.0),
            Self::BottomCenter => Vec2::new(0.5, 1.0),
            Self::BottomRight => Vec2::new(1.0, 1.0),
        }
    }

    /// 返回当前锚点落在 `container` 上的基准坐标点。
    #[inline]
    #[must_use]
    pub fn point_in(&self, container: Rect) -> Vec2 {
        let n = self.normalized();
        let ox = sanitize_origin(container.origin.x);
        let oy = sanitize_origin(container.origin.y);
        let sx = sanitize_origin(container.size.x);
        let sy = sanitize_origin(container.size.y);
        let x = ox + sx * n.x;
        let y = oy + sy * n.y;
        Vec2::new(
            if x.is_finite() { x } else { ox },
            if y.is_finite() { y } else { oy },
        )
    }

    /// 在 `container` 内按当前锚点与安全边距 `margin` 放置尺寸为 `size` 的矩形。
    ///
    /// - 容器空间充裕时，严格保持目标尺寸并遵守 `margin` 安全边距；
    /// - 容器较窄导致无法同时满足完整 `margin` 时，优先收缩有效边距以保持元素居中不越界；
    /// - 容器尺寸小于目标 `size` 时，自动将输出尺寸钳制至容器边界内，保证结果始终有限且不溢出容器。
    #[inline]
    #[must_use]
    pub fn place_in(&self, container: Rect, size: Vec2, margin: f32) -> Rect {
        let n = self.normalized();
        let (x, w) = place_axis(container.origin.x, container.size.x, size.x, margin, n.x);
        let (y, h) = place_axis(container.origin.y, container.size.y, size.y, margin, n.y);
        Rect::new(x, y, w, h)
    }
}

/// 将标量清洗为有限非负值。
#[inline]
fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// 将原点标量清洗为有限值。
#[inline]
fn sanitize_origin(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// 单轴向锚点定位与窄容器防越界钳制。
#[inline]
fn place_axis(origin: f32, container_len: f32, item_len: f32, margin: f32, t: f32) -> (f32, f32) {
    let origin = f64::from(sanitize_origin(origin));
    let container_len = f64::from(sanitize_non_negative(container_len));
    let item_len = f64::from(sanitize_non_negative(item_len)).min(container_len);
    let margin = f64::from(sanitize_non_negative(margin));
    let max_margin = (container_len - item_len) * 0.5;
    let effective_margin = margin.min(max_margin);
    let min_pos = origin + effective_margin;
    let max_pos = (origin + container_len - effective_margin - item_len).max(min_pos);
    let pos = crate::clamp_safe_f64(
        min_pos + (max_pos - min_pos) * f64::from(t),
        min_pos,
        max_pos,
    );
    let pos_f32 = pos as f32;
    let safe_pos = if pos_f32.is_finite() {
        pos_f32
    } else {
        origin as f32
    };
    (safe_pos, item_len as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_serde_traits<T: serde::Serialize + serde::de::DeserializeOwned>() {}

    #[test]
    fn default_is_center_and_all_contains_nine_distinct_anchors() {
        assert_eq!(RectAnchor::default(), RectAnchor::Center);
        assert_eq!(RectAnchor::ALL.len(), 9);
        assert_serde_traits::<RectAnchor>();
        for (i, a) in RectAnchor::ALL.iter().enumerate() {
            for (j, b) in RectAnchor::ALL.iter().enumerate() {
                assert_eq!(i == j, a == b);
            }
        }
    }

    #[test]
    fn normalized_returns_exact_grid_coordinates_for_all_nine_anchors() {
        let cases = [
            (RectAnchor::TopLeft, Vec2::new(0.0, 0.0)),
            (RectAnchor::TopCenter, Vec2::new(0.5, 0.0)),
            (RectAnchor::TopRight, Vec2::new(1.0, 0.0)),
            (RectAnchor::CenterLeft, Vec2::new(0.0, 0.5)),
            (RectAnchor::Center, Vec2::new(0.5, 0.5)),
            (RectAnchor::CenterRight, Vec2::new(1.0, 0.5)),
            (RectAnchor::BottomLeft, Vec2::new(0.0, 1.0)),
            (RectAnchor::BottomCenter, Vec2::new(0.5, 1.0)),
            (RectAnchor::BottomRight, Vec2::new(1.0, 1.0)),
        ];
        for (anchor, expected) in cases {
            assert_eq!(anchor.normalized(), expected);
        }
    }

    #[test]
    fn place_in_positions_all_nine_anchors_with_margin_and_offset_origin() {
        let container = Rect::new(100.0, 50.0, 800.0, 600.0);
        let size = Vec2::new(200.0, 60.0);
        let margin = 16.0;

        // 水平可用起点：116 / 400 / 684；垂直可用起点：66 / 320 / 574
        let cases = [
            (RectAnchor::TopLeft, Rect::new(116.0, 66.0, 200.0, 60.0)),
            (RectAnchor::TopCenter, Rect::new(400.0, 66.0, 200.0, 60.0)),
            (RectAnchor::TopRight, Rect::new(684.0, 66.0, 200.0, 60.0)),
            (RectAnchor::CenterLeft, Rect::new(116.0, 320.0, 200.0, 60.0)),
            (RectAnchor::Center, Rect::new(400.0, 320.0, 200.0, 60.0)),
            (
                RectAnchor::CenterRight,
                Rect::new(684.0, 320.0, 200.0, 60.0),
            ),
            (RectAnchor::BottomLeft, Rect::new(116.0, 574.0, 200.0, 60.0)),
            (
                RectAnchor::BottomCenter,
                Rect::new(400.0, 574.0, 200.0, 60.0),
            ),
            (
                RectAnchor::BottomRight,
                Rect::new(684.0, 574.0, 200.0, 60.0),
            ),
        ];

        for (anchor, expected) in cases {
            let placed = anchor.place_in(container, size, margin);
            assert_eq!(placed, expected, "anchor={anchor:?}");
            assert!(container.contains_rect(&placed));
        }
    }

    #[test]
    fn place_in_relaxes_margin_and_clamps_inside_narrow_containers() {
        let size = Vec2::new(216.0, 52.0);
        let margin = 16.0;

        // 容器略大于目标尺寸但不足以容纳双侧 16px 边距：保留目标尺寸并居中钳制在容器内
        let tight = Rect::new(10.0, 20.0, 220.0, 60.0);
        for anchor in RectAnchor::ALL {
            let placed = anchor.place_in(tight, size, margin);
            assert_eq!(placed, Rect::new(12.0, 24.0, 216.0, 52.0));
            assert!(tight.contains_rect(&placed));
        }

        // 容器极端狭小（小于目标尺寸）：尺寸钳制至容器大小且不越界
        let tiny = Rect::new(10.0, 20.0, 100.0, 30.0);
        for anchor in RectAnchor::ALL {
            let placed = anchor.place_in(tiny, size, margin);
            assert_eq!(placed, Rect::new(10.0, 20.0, 100.0, 30.0));
            assert!(tiny.contains_rect(&placed));
        }
    }

    #[test]
    fn place_in_handles_degenerate_and_non_finite_inputs_safely() {
        let zero = Rect::new(24.0, 36.0, 0.0, 0.0);
        let placed_zero = RectAnchor::BottomRight.place_in(zero, Vec2::new(120.0, 40.0), 12.0);
        assert_eq!(placed_zero, Rect::new(24.0, 36.0, 0.0, 0.0));

        let container = Rect::new(0.0, 0.0, 400.0, 300.0);
        let placed_neg_margin =
            RectAnchor::TopLeft.place_in(container, Vec2::new(100.0, 40.0), -20.0);
        assert_eq!(placed_neg_margin, Rect::new(0.0, 0.0, 100.0, 40.0));

        let placed_nan = RectAnchor::Center.place_in(
            Rect::new(f32::NAN, 0.0, 200.0, f32::INFINITY),
            Vec2::new(f32::NAN, 40.0),
            f32::NAN,
        );
        assert!(placed_nan.is_finite());
        assert_eq!(placed_nan, Rect::new(100.0, 0.0, 0.0, 0.0));

        // 极大有限坐标（f32::MAX）下不得因中间加法溢出产生 NaN 或 panic。
        let extreme = Rect::new(f32::MAX, f32::MAX, f32::MAX, f32::MAX);
        for anchor in RectAnchor::ALL {
            let placed = anchor.place_in(extreme, Vec2::new(100.0, 50.0), 16.0);
            assert!(
                placed.is_finite(),
                "extreme place_in must be finite for {anchor:?}"
            );
            let pt = anchor.point_in(Rect::new(0.0, 0.0, f32::INFINITY, f32::NAN));
            assert!(
                pt.is_finite(),
                "non-finite point_in must be finite for {anchor:?}"
            );
        }
    }

    #[test]
    fn point_in_returns_anchor_point_on_container() {
        let container = Rect::new(10.0, 20.0, 100.0, 60.0);
        assert_eq!(
            RectAnchor::TopLeft.point_in(container),
            Vec2::new(10.0, 20.0)
        );
        assert_eq!(
            RectAnchor::Center.point_in(container),
            Vec2::new(60.0, 50.0)
        );
        assert_eq!(
            RectAnchor::BottomRight.point_in(container),
            Vec2::new(110.0, 80.0)
        );
    }
}
