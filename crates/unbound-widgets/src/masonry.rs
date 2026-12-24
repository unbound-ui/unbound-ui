//! 纵横比容器（AspectRatioBox）与自适应多列瀑布流布局（MasonryGrid）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::outlined;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const MAX_MASONRY_ITEMS: usize = 6;

/// [`AspectRatioBox`] 容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AspectRatioBoxDesc {
    /// 可用外层边界。
    pub bounds: Rect,
    /// 目标 `width / height` 宽高比。
    pub ratio: f32,
}

impl AspectRatioBoxDesc {
    /// 在 `bounds` 内计算符合 `ratio` 的最大居中矩形。
    #[must_use]
    pub fn fit(&self) -> Rect {
        let r = if self.ratio.is_finite() {
            self.ratio.max(0.05)
        } else {
            1.0
        };
        let ox = if self.bounds.origin.x.is_finite() {
            self.bounds.origin.x
        } else {
            0.0
        };
        let oy = if self.bounds.origin.y.is_finite() {
            self.bounds.origin.y
        } else {
            0.0
        };
        let bw = if self.bounds.width().is_finite() {
            self.bounds.width().max(1.0)
        } else {
            1.0
        };
        let bh = if self.bounds.height().is_finite() {
            self.bounds.height().max(1.0)
        } else {
            1.0
        };
        let (w, h) = if bw / bh > r {
            (bh * r, bh)
        } else {
            (bw, bw / r)
        };
        Rect::new(ox + (bw - w) * 0.5, oy + (bh - h) * 0.5, w, h)
    }
}

/// 单个瀑布流图块规格。
#[derive(Clone, Debug, PartialEq)]
pub struct MasonryItem {
    /// 图块高度（或纵横比高度）。
    pub height: f32,
}

/// [`MasonryGrid`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MasonryDesc {
    /// 容器矩形。
    pub rect: Rect,
    /// 列数（>= 1）。
    pub columns: usize,
    /// 图块间距（逻辑像素）。
    pub gap: f32,
    /// 待排列的图块列表。
    pub items: Vec<MasonryItem>,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
    /// 是否绘制外层容器背景与描边（WinUI `StaggeredPanel` 透明无外框时设为 `false`）。
    pub show_frame: bool,
    /// 可选左侧内边距覆盖；为 `None` 时沿用 `gap`。
    pub padding_left: Option<f32>,
    /// 可选固定列宽覆盖（对齐 WCT `StaggeredPanel.DesiredColumnWidth`）；为 `None` 时自动等分容器宽度。
    pub column_width: Option<f32>,
}

impl MasonryDesc {
    /// 创建瀑布流网格描述符。
    #[must_use]
    pub fn new(rect: Rect, columns: usize, items: Vec<MasonryItem>) -> Self {
        Self {
            rect,
            columns: columns.max(1),
            gap: 6.0,
            items,
            label: "Masonry Grid".to_owned(),
            z: 600,
            show_frame: true,
            padding_left: None,
            column_width: None,
        }
    }
}

/// 纯瀑布流最短列放置算法。
#[must_use]
pub fn layout_masonry(desc: &MasonryDesc) -> Vec<Rect> {
    let cols = desc.columns.max(1);
    let gap = if desc.gap.is_finite() {
        desc.gap.max(0.0)
    } else {
        0.0
    };
    let origin_x = if desc.rect.origin.x.is_finite() {
        desc.rect.origin.x
    } else {
        0.0
    };
    let origin_y = if desc.rect.origin.y.is_finite() {
        desc.rect.origin.y
    } else {
        0.0
    };
    let rect_w = if desc.rect.width().is_finite() {
        desc.rect.width().max(0.0)
    } else {
        0.0
    };
    let col_w = desc
        .column_width
        .filter(|w| w.is_finite())
        .map(|w| w.max(8.0))
        .unwrap_or_else(|| ((rect_w - gap * (cols as f32 + 1.0)) / cols as f32).max(8.0));
    let pad_left = desc
        .padding_left
        .filter(|p| p.is_finite())
        .map_or(gap, |p| p.max(0.0));
    let mut col_y = vec![origin_y + gap; cols];
    let mut out = Vec::with_capacity(desc.items.len());
    for item in &desc.items {
        let Some((best_col, &best_y)) = col_y
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
        else {
            continue;
        };
        let x = origin_x + pad_left + best_col as f32 * (col_w + gap);
        let h = if item.height.is_finite() {
            item.height.max(12.0)
        } else {
            12.0
        };
        out.push(Rect::new(x, best_y, col_w, h));
        col_y[best_col] = best_y + h + gap;
    }
    out
}

/// 发射固定形状的瀑布流网格（1 背景 + 6 图块槽位 + 1 焦点环 = 8 个图元）。
#[must_use]
pub fn emit_masonry(node: u64, desc: &MasonryDesc, state: ControlState) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8);
    let payloads = Vec::new();

    let hovered = state.phase == PointerPhase::Hovered;
    let mut frame = outlined(
        desc.rect,
        6.0,
        Token::SURFACE_SUNKEN,
        if hovered || state.focused {
            Token::FOCUS_RING
        } else {
            Token::CARD_BORDER
        },
        1.0,
        0.0,
        desc.z,
    );
    if !desc.show_frame {
        frame.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(frame.depth_u16(), 0.0);
    }
    primitives.push(frame);

    let tile_fill = if !desc.show_frame {
        Token::CARD_BG
    } else if hovered {
        Token::SURFACE_RAISED
    } else {
        Token::SURFACE
    };
    let tile_border = if !desc.show_frame {
        Token::CONTROL_STROKE
    } else {
        Token::CARD_BORDER
    };

    let rects = layout_masonry(desc);
    for idx in 0..MAX_MASONRY_ITEMS {
        let r_opt = rects.get(idx).copied();
        let r =
            r_opt.unwrap_or_else(|| Rect::new(desc.rect.origin.x, desc.rect.origin.y, 12.0, 12.0));
        let mut tile_inst = outlined(
            r,
            4.0,
            tile_fill,
            tile_border,
            1.0,
            0.0,
            desc.z.saturating_add(1),
        );
        if r_opt.is_none() {
            tile_inst.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(tile_inst.depth_u16(), 0.0);
        }
        primitives.push(tile_inst);
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 6.0));

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Default)
    });
    let a11y = A11yNode::new(Role::Grid, desc.label.clone(), desc.rect).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_ratio_box_centers_and_fits_bounds() {
        let fit = AspectRatioBoxDesc {
            bounds: Rect::new(0.0, 0.0, 200.0, 100.0),
            ratio: 1.0,
        }
        .fit();
        assert_eq!(fit, Rect::new(50.0, 0.0, 100.0, 100.0));
    }

    #[test]
    fn masonry_balances_shortest_column() {
        let desc = MasonryDesc::new(
            Rect::new(0.0, 0.0, 220.0, 200.0),
            2,
            vec![
                MasonryItem { height: 60.0 },
                MasonryItem { height: 20.0 },
                MasonryItem { height: 30.0 },
            ],
        );
        let rects = layout_masonry(&desc);
        assert_eq!(rects.len(), 3);
        assert!(rects[2].origin.x > rects[0].origin.x);
        assert_eq!(rects[2].origin.y, 32.0);
    }
}
