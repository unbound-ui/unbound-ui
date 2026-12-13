//! 骨架屏占位符、通用结构化骨架预设与防闪烁加载门控状态机。
//!
//! 骨架屏故意*不是*加载转圈：它镜像即将到达内容的形状，使数据加载完成时布局不会跳动。
//! 单个骨架块本身纯属装饰性——不输出独立语义节点；外围加载占位容器统一通过
//! `Role::Status` + `Live::Polite` + `busy` 语义向辅助技术播报加载状态。
//! 未指定骨架预设时，外围加载占位容器自动回退为解析矢量 `primitive::arc_stroke` 实现的 [`SpinnerDesc`]。

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_anim::{MotionPolicy, MotionToken, Tween};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::surface;
use crate::spinner::{SpinnerDesc, SpinnerState};
use crate::{ControlState, WidgetOutput};

/// 扫光宽度占骨架宽度的比例。
pub const SKELETON_SHIMMER: f32 = 0.32;
/// 默认速度下的扫光周期（秒）。
pub const SKELETON_PERIOD: f32 = 1.6;
/// 加载门控默认延迟显现阈值（毫秒）：短于该时长的加载不显示占位符以防瞬闪。
pub const DEFAULT_LOADING_DELAY_MS: u32 = 250;
/// 加载门控默认最短停留时长（毫秒）：占位符显现后至少保留该时长以防瞬闪。
pub const DEFAULT_LOADING_MIN_VISIBLE_MS: u32 = 200;
/// 就绪 `Entrance` 微升入场的起始垂直位移（逻辑像素）。
pub const LOADING_ENTRANCE_OFFSET_Y: f32 = 12.0;

/// 单个骨架块描述符。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonDesc {
    /// 骨架块矩形。
    pub rect: Rect,
    /// 圆角半径；默认使用较小的块级圆角。
    pub radius: f32,
    /// 是否启用扫光动画。
    pub animated: bool,
    /// 绘制顺序键。
    pub z: u16,
}

impl SkeletonDesc {
    /// 创建静态骨架块。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            // 块级圆角对齐 WinUI `ControlCornerRadius = 4`。
            radius: 4.0,
            animated: false,
            z: 400,
        }
    }

    /// 启用扫光动画。
    #[must_use]
    pub fn animated(mut self) -> Self {
        self.animated = true;
        self
    }

    /// 指定圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// 指定绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 计算在 `phase` 相位下往返于两端之间的扫光带矩形。
    #[must_use]
    pub fn shimmer_rect(&self, phase: f32) -> Rect {
        let width = (self.rect.size.x * SKELETON_SHIMMER)
            .min(self.rect.size.x)
            .max(0.0);
        let travel = (self.rect.size.x - width).max(0.0);
        let t = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        let t = if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 };
        Rect::new(
            self.rect.origin.x + travel * t,
            self.rect.origin.y,
            width,
            self.rect.size.y,
        )
    }

    /// 在给定 [`MotionPolicy`] 下输出骨架块。
    ///
    /// 当 `policy.reduced_motion == true` 时，即使 `self.animated == true` 也自动降级为静态占位块。
    #[must_use]
    pub fn render_with_policy(&self, state: &SkeletonState, policy: MotionPolicy) -> WidgetOutput {
        let show_shimmer = self.animated && !policy.reduced_motion;
        let mut primitives = Vec::with_capacity(if show_shimmer { 2 } else { 1 });
        primitives.push(surface(
            self.rect,
            self.radius,
            Token::SURFACE_SUNKEN,
            self.z,
        ));
        if show_shimmer {
            primitives.push(surface(
                self.shimmer_rect(state.phase()),
                self.radius,
                Token::CONTROL_HOVER,
                self.z.saturating_add(1),
            ));
        }
        WidgetOutput {
            primitives,
            payloads: Vec::new(),
            hit: None,
            // 装饰性控件：由外围实时区域（live region）负责播报。
            a11y: None,
            focusable: false,
            ..Default::default()
        }
    }
}

/// 单个骨架块的动画时钟，统一消费 [`MotionPolicy`]。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkeletonState {
    phase: f32,
}

impl SkeletonState {
    /// 创建初始相位为 `0.0` 的骨架动画状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前扫光相位。
    #[must_use]
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// 直接设置相位（用于恢复或捕获帧）。
    pub fn set_phase(&mut self, phase: f32) {
        self.phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
    }

    /// 以默认 [`MotionPolicy::normal`] 推进相位；返回是否发生了移动。
    pub fn tick(&mut self, dt: f32, animated: bool) -> bool {
        self.tick_with_policy(dt, animated, MotionPolicy::normal())
    }

    /// 在给定 [`MotionPolicy`] 下推进扫光相位；减弱动效或未启用动画时返回 `false` 停止连续帧。
    pub fn tick_with_policy(&mut self, dt: f32, animated: bool, policy: MotionPolicy) -> bool {
        if !animated || policy.reduced_motion {
            return false;
        }
        let scaled_dt = policy.effective_dt(dt);
        if scaled_dt <= 0.0 {
            return false;
        }
        self.phase = (self.phase + scaled_dt / SKELETON_PERIOD).rem_euclid(1.0);
        true
    }
}

/// 输出骨架块。
#[must_use]
pub fn emit_skeleton(desc: &SkeletonDesc, state: &SkeletonState) -> WidgetOutput {
    desc.render_with_policy(state, MotionPolicy::normal())
}

/// 单个自定义骨架块规范（坐标相对于外围容器左上角原点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonBlockSpec {
    /// 相对容器原点的矩形。
    pub rect: Rect,
    /// 圆角半径。
    pub radius: f32,
}

impl SkeletonBlockSpec {
    /// 创建自定义骨架块规范（默认圆角 `4.0`）。
    #[must_use]
    pub const fn new(rect: Rect) -> Self {
        Self { rect, radius: 4.0 }
    }

    /// 指定圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        self
    }
}

/// 100% 通用的结构化骨架屏布局预设（不含任何下游宿主业务概念）。
#[derive(Clone, Debug, PartialEq)]
pub enum SkeletonPreset {
    /// 通用列表骨架：行首可选圆形图标占位 + 主副两行文本占位。
    List {
        /// 列表行数；为 `0` 时按容器高度自动估算（至少 1 行）。
        rows: usize,
        /// 单行高度（逻辑像素，默认 `48.0`）。
        row_height: f32,
        /// 行间距（逻辑像素，默认 `8.0`）。
        gap: f32,
        /// 是否显示行首图标占位。
        show_leading: bool,
    },
    /// 通用卡片网格骨架：多列等宽卡片（媒体区 + 两行标题占位）。
    CardGrid {
        /// 网格列数（至少 1）。
        columns: usize,
        /// 卡片总数；为 `0` 时按容器高度与列数自动估算。
        count: usize,
        /// 单张卡片高度（逻辑像素，默认 `168.0`）。
        card_height: f32,
        /// 网格横纵间距（逻辑像素，默认 `12.0`）。
        gap: f32,
    },
    /// 通用设置卡片堆栈骨架：默认 69px 卡片高度 + 3px 卡片间距，对齐 Win11 设置卡片几何。
    SettingsCards {
        /// 卡片数量；为 `0` 时按容器高度自动估算（至少 1 张）。
        count: usize,
        /// 单张卡片高度（逻辑像素，默认 `69.0`）。
        card_height: f32,
        /// 卡片垂直间距（逻辑像素，默认 `3.0`）。
        gap: f32,
    },
    /// 通用主从分栏详情骨架：左侧列表栏 + 右侧标题/内容详情区。
    DetailSplit {
        /// 左侧分栏宽度占比（钳制在 `[0.2, 0.55]`，默认 `0.34`）。
        left_ratio: f32,
        /// 左右分栏间距（逻辑像素，默认 `16.0`）。
        gap: f32,
        /// 左侧列表行数（默认 `5`）。
        list_rows: usize,
        /// 右侧正文行数（默认 `4`）。
        detail_lines: usize,
    },
    /// 通用段落文本块骨架：多行自然递减宽度的文本行占位。
    TextBlock {
        /// 文本行数（至少 1，默认 `4`）。
        lines: usize,
        /// 单行高度（逻辑像素，默认 `14.0`）。
        line_height: f32,
        /// 行间距（逻辑像素，默认 `10.0`）。
        gap: f32,
    },
    /// 自定义结构化骨架块集合。
    Custom(Vec<SkeletonBlockSpec>),
}

impl SkeletonPreset {
    /// 构造默认参数的列表骨架预设。
    #[must_use]
    pub const fn list(rows: usize) -> Self {
        Self::List {
            rows,
            row_height: 48.0,
            gap: 8.0,
            show_leading: true,
        }
    }

    /// 构造默认参数的卡片网格骨架预设。
    #[must_use]
    pub const fn card_grid(columns: usize, count: usize) -> Self {
        Self::CardGrid {
            columns,
            count,
            card_height: 168.0,
            gap: 12.0,
        }
    }

    /// 构造默认参数的设置卡片骨架预设（69px 卡高 + 3px 间距）。
    #[must_use]
    pub const fn settings_cards(count: usize) -> Self {
        Self::SettingsCards {
            count,
            card_height: 69.0,
            gap: 3.0,
        }
    }

    /// 构造默认参数的主从分栏详情骨架预设。
    #[must_use]
    pub const fn detail_split() -> Self {
        Self::DetailSplit {
            left_ratio: 0.34,
            gap: 16.0,
            list_rows: 5,
            detail_lines: 4,
        }
    }

    /// 构造默认参数的段落文本骨架预设。
    #[must_use]
    pub const fn text_block(lines: usize) -> Self {
        Self::TextBlock {
            lines,
            line_height: 14.0,
            gap: 10.0,
        }
    }

    /// 构造自定义骨架块预设。
    #[must_use]
    pub const fn custom(blocks: Vec<SkeletonBlockSpec>) -> Self {
        Self::Custom(blocks)
    }

    /// 将骨架预设在给定 `bounds` 内展开为具体装饰性 [`SkeletonDesc`] 列表。
    ///
    /// 所有输出的骨架块均严格裁剪在 `bounds` 内；若容器宽高非正或非有限值则返回空列表。
    #[must_use]
    pub fn layout(&self, bounds: Rect, animated: bool, z: u16) -> Vec<SkeletonDesc> {
        if !bounds.origin.x.is_finite()
            || !bounds.origin.y.is_finite()
            || !bounds.size.x.is_finite()
            || !bounds.size.y.is_finite()
            || bounds.width() <= 0.0
            || bounds.height() <= 0.0
        {
            return Vec::new();
        }

        let mut blocks = Vec::new();
        match self {
            Self::List {
                rows,
                row_height,
                gap,
                show_leading,
            } => layout_list(
                bounds,
                *rows,
                *row_height,
                *gap,
                *show_leading,
                animated,
                z,
                &mut blocks,
            ),
            Self::CardGrid {
                columns,
                count,
                card_height,
                gap,
            } => layout_card_grid(
                bounds,
                *columns,
                *count,
                *card_height,
                *gap,
                animated,
                z,
                &mut blocks,
            ),
            Self::SettingsCards {
                count,
                card_height,
                gap,
            } => layout_settings_cards(
                bounds,
                *count,
                *card_height,
                *gap,
                animated,
                z,
                &mut blocks,
            ),
            Self::DetailSplit {
                left_ratio,
                gap,
                list_rows,
                detail_lines,
            } => layout_detail_split(
                bounds,
                *left_ratio,
                *gap,
                *list_rows,
                *detail_lines,
                animated,
                z,
                &mut blocks,
            ),
            Self::TextBlock {
                lines,
                line_height,
                gap,
            } => layout_text_block(bounds, *lines, *line_height, *gap, animated, z, &mut blocks),
            Self::Custom(specs) => {
                for spec in specs {
                    let translated = Rect::new(
                        bounds.origin.x + spec.rect.origin.x,
                        bounds.origin.y + spec.rect.origin.y,
                        spec.rect.width(),
                        spec.rect.height(),
                    );
                    push_clipped_block(bounds, translated, spec.radius, animated, z, &mut blocks);
                }
            }
        }
        blocks
    }
}

/// 将候选块裁剪至容器边界内并推入列表。
fn push_clipped_block(
    bounds: Rect,
    candidate: Rect,
    radius: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let x0 = candidate.origin.x.max(bounds.origin.x);
    let y0 = candidate.origin.y.max(bounds.origin.y);
    let x1 = (candidate.origin.x + candidate.width()).min(bounds.origin.x + bounds.width());
    let y1 = (candidate.origin.y + candidate.height()).min(bounds.origin.y + bounds.height());
    let w = x1 - x0;
    let h = y1 - y0;
    if !w.is_finite() || !h.is_finite() || w < 1.0 || h < 1.0 {
        return;
    }
    let mut desc = SkeletonDesc::new(Rect::new(x0, y0, w, h))
        .with_radius(radius.min(w * 0.5).min(h * 0.5))
        .with_z(z);
    if animated {
        desc = desc.animated();
    }
    out.push(desc);
}

#[expect(clippy::too_many_arguments)]
fn layout_list(
    bounds: Rect,
    rows: usize,
    row_height: f32,
    gap: f32,
    show_leading: bool,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let rh = sanitize_positive(row_height, 48.0).max(20.0);
    let g = sanitize_non_negative(gap, 8.0);
    let stride = rh + g;
    let auto_rows = ((bounds.height() + g) / stride).floor().max(1.0) as usize;
    let row_count = if rows == 0 { auto_rows } else { rows };

    for idx in 0..row_count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(rh);
        if avail_h < 12.0 {
            break;
        }

        let mut text_x = bounds.origin.x;
        if show_leading && bounds.width() >= 64.0 {
            let icon_sz = (avail_h * 0.68).clamp(16.0, 36.0);
            let icon_y = y + (avail_h - icon_sz) * 0.5;
            push_clipped_block(
                bounds,
                Rect::new(bounds.origin.x, icon_y, icon_sz, icon_sz),
                icon_sz * 0.5,
                animated,
                z,
                out,
            );
            text_x = bounds.origin.x + icon_sz + 12.0;
        }

        let text_w = (bounds.origin.x + bounds.width() - text_x).max(0.0);
        if text_w < 8.0 {
            continue;
        }

        let title_h = (avail_h * 0.28).clamp(8.0, 14.0);
        let subtitle_h = (avail_h * 0.22).clamp(6.0, 11.0);
        let title_ratio = if idx % 2 == 0 { 0.58 } else { 0.48 };
        let sub_ratio = if idx % 3 == 0 { 0.82 } else { 0.68 };

        let title_y = y + (avail_h - title_h - subtitle_h - 6.0).max(0.0) * 0.5;
        push_clipped_block(
            bounds,
            Rect::new(text_x, title_y, text_w * title_ratio, title_h),
            4.0,
            animated,
            z,
            out,
        );
        let sub_y = title_y + title_h + 6.0;
        if sub_y + subtitle_h <= y + avail_h {
            push_clipped_block(
                bounds,
                Rect::new(text_x, sub_y, text_w * sub_ratio, subtitle_h),
                4.0,
                animated,
                z,
                out,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_card_grid(
    bounds: Rect,
    columns: usize,
    count: usize,
    card_height: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let cols = columns.max(1);
    let g = sanitize_non_negative(gap, 12.0);
    let ch = sanitize_positive(card_height, 168.0).max(48.0);
    let total_gap_x = g * (cols.saturating_sub(1) as f32);
    let card_w = (bounds.width() - total_gap_x) / (cols as f32);
    if card_w < 24.0 {
        return;
    }

    let stride_y = ch + g;
    let visible_rows = ((bounds.height() + g) / stride_y).floor().max(1.0) as usize;
    let total = if count == 0 {
        visible_rows.saturating_mul(cols)
    } else {
        count
    };

    for idx in 0..total {
        let col = idx % cols;
        let row = idx / cols;
        let x = bounds.origin.x + (col as f32) * (card_w + g);
        let y = bounds.origin.y + (row as f32) * stride_y;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(ch);
        if avail_h < 28.0 {
            break;
        }

        let media_h = (avail_h * 0.58).max(16.0);
        push_clipped_block(
            bounds,
            Rect::new(x, y, card_w, media_h),
            6.0,
            animated,
            z,
            out,
        );

        let title_y = y + media_h + 10.0;
        let title_h = 12.0_f32.min((y + avail_h - title_y).max(0.0));
        if title_h >= 6.0 {
            push_clipped_block(
                bounds,
                Rect::new(x, title_y, card_w * 0.72, title_h),
                4.0,
                animated,
                z,
                out,
            );
        }

        let sub_y = title_y + title_h + 8.0;
        let sub_h = 10.0_f32.min((y + avail_h - sub_y).max(0.0));
        if sub_h >= 6.0 {
            push_clipped_block(
                bounds,
                Rect::new(x, sub_y, card_w * 0.46, sub_h),
                4.0,
                animated,
                z,
                out,
            );
        }
    }
}

fn layout_settings_cards(
    bounds: Rect,
    count: usize,
    card_height: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let ch = sanitize_positive(card_height, 69.0).max(36.0);
    let g = sanitize_non_negative(gap, 3.0);
    let stride = ch + g;
    let auto_count = ((bounds.height() + g) / stride).floor().max(1.0) as usize;
    let card_count = if count == 0 { auto_count } else { count };

    for idx in 0..card_count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(ch);
        if avail_h < 24.0 {
            break;
        }

        let pad_x = 16.0_f32.min(bounds.width() * 0.1);
        let icon_sz = 20.0_f32.min(avail_h * 0.5);
        let icon_x = bounds.origin.x + pad_x;
        let icon_y = y + (avail_h - icon_sz) * 0.5;
        push_clipped_block(
            bounds,
            Rect::new(icon_x, icon_y, icon_sz, icon_sz),
            4.0,
            animated,
            z,
            out,
        );

        let control_w = 44.0_f32.min(bounds.width() * 0.2);
        let control_h = 20.0_f32.min(avail_h * 0.45);
        let control_x = bounds.origin.x + bounds.width() - pad_x - control_w;
        let control_y = y + (avail_h - control_h) * 0.5;

        let text_x = icon_x + icon_sz + 14.0;
        let text_max_w = (control_x - text_x - 16.0).max(0.0);
        if text_max_w >= 16.0 {
            let title_h = 13.0_f32.min(avail_h * 0.25);
            let sub_h = 10.0_f32.min(avail_h * 0.20);
            let block_h = title_h + sub_h + 6.0;
            let title_y = y + (avail_h - block_h).max(0.0) * 0.5;
            let title_ratio = if idx % 2 == 0 { 0.42 } else { 0.34 };
            let sub_ratio = if idx % 2 == 0 { 0.66 } else { 0.54 };
            push_clipped_block(
                bounds,
                Rect::new(text_x, title_y, text_max_w * title_ratio, title_h),
                4.0,
                animated,
                z,
                out,
            );
            push_clipped_block(
                bounds,
                Rect::new(
                    text_x,
                    title_y + title_h + 6.0,
                    text_max_w * sub_ratio,
                    sub_h,
                ),
                4.0,
                animated,
                z,
                out,
            );
        }

        if control_x > text_x {
            push_clipped_block(
                bounds,
                Rect::new(control_x, control_y, control_w, control_h),
                control_h * 0.5,
                animated,
                z,
                out,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn layout_detail_split(
    bounds: Rect,
    left_ratio: f32,
    gap: f32,
    list_rows: usize,
    detail_lines: usize,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    let ratio = if left_ratio.is_finite() {
        left_ratio.clamp(0.2, 0.55)
    } else {
        0.34
    };
    let g = sanitize_non_negative(gap, 16.0).min(bounds.width() * 0.25);
    let left_w = ((bounds.width() - g) * ratio).max(0.0);
    let right_x = bounds.origin.x + left_w + g;
    let right_w = (bounds.origin.x + bounds.width() - right_x).max(0.0);

    if left_w >= 24.0 {
        let left_bounds = Rect::new(bounds.origin.x, bounds.origin.y, left_w, bounds.height());
        layout_list(
            left_bounds,
            list_rows.max(1),
            44.0,
            8.0,
            true,
            animated,
            z,
            out,
        );
    }

    if right_w >= 32.0 {
        // 右侧主标题 + 详情摘要块 + 正文多行占位。
        let title_h = 20.0_f32.min(bounds.height() * 0.16);
        push_clipped_block(
            bounds,
            Rect::new(right_x, bounds.origin.y, right_w * 0.54, title_h),
            4.0,
            animated,
            z,
            out,
        );

        let hero_y = bounds.origin.y + title_h + 12.0;
        let hero_h = (bounds.height() * 0.28).clamp(36.0, 120.0);
        if hero_y + 16.0 < bounds.origin.y + bounds.height() {
            push_clipped_block(
                bounds,
                Rect::new(
                    right_x,
                    hero_y,
                    right_w,
                    hero_h.min(bounds.origin.y + bounds.height() - hero_y),
                ),
                6.0,
                animated,
                z,
                out,
            );
        }

        let body_y = hero_y + hero_h + 16.0;
        let body_h = bounds.origin.y + bounds.height() - body_y;
        if body_h >= 14.0 {
            let body_bounds = Rect::new(right_x, body_y, right_w, body_h);
            layout_text_block(
                body_bounds,
                detail_lines.max(1),
                14.0,
                10.0,
                animated,
                z,
                out,
            );
        }
    }
}

fn layout_text_block(
    bounds: Rect,
    lines: usize,
    line_height: f32,
    gap: f32,
    animated: bool,
    z: u16,
    out: &mut Vec<SkeletonDesc>,
) {
    const LINE_RATIOS: [f32; 4] = [0.94, 1.0, 0.88, 0.76];
    let lh = sanitize_positive(line_height, 14.0).max(6.0);
    let g = sanitize_non_negative(gap, 10.0);
    let stride = lh + g;
    let count = lines.max(1);

    for idx in 0..count {
        let y = bounds.origin.y + (idx as f32) * stride;
        if y >= bounds.origin.y + bounds.height() {
            break;
        }
        let avail_h = (bounds.origin.y + bounds.height() - y).min(lh);
        if avail_h < 4.0 {
            break;
        }
        let ratio = if count > 1 && idx + 1 == count {
            0.58
        } else {
            LINE_RATIOS[idx % LINE_RATIOS.len()]
        };
        push_clipped_block(
            bounds,
            Rect::new(bounds.origin.x, y, bounds.width() * ratio, avail_h),
            4.0,
            animated,
            z,
            out,
        );
    }
}

fn sanitize_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn sanitize_non_negative(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

/// 加载就绪后从占位符衔接至真实内容的过渡方式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LoadingRevealMode {
    /// 微升入场加淡入（消费 `MotionToken::PageEntrance`）。
    #[default]
    Entrance,
    /// 纯交叉淡入淡出（消费 `MotionToken::OverlayEnter`）。
    CrossFade,
}

impl LoadingRevealMode {
    /// 返回该过渡方式对应的 [`MotionToken`]。
    #[must_use]
    pub const fn motion_token(self) -> MotionToken {
        match self {
            Self::Entrance => MotionToken::PageEntrance,
            Self::CrossFade => MotionToken::OverlayEnter,
        }
    }
}

/// 防闪烁加载门控配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoadingGateConfig {
    /// 延迟显现阈值（毫秒）；`0` 表示立即显示占位符。
    pub delay_ms: u32,
    /// 占位符显现后的最短停留时长（毫秒）；`0` 表示不强制最短停留。
    pub min_visible_ms: u32,
    /// 就绪后从占位符衔接至真实内容的过渡方式。
    pub reveal_mode: LoadingRevealMode,
}

impl Default for LoadingGateConfig {
    fn default() -> Self {
        Self {
            delay_ms: DEFAULT_LOADING_DELAY_MS,
            min_visible_ms: DEFAULT_LOADING_MIN_VISIBLE_MS,
            reveal_mode: LoadingRevealMode::Entrance,
        }
    }
}

impl LoadingGateConfig {
    /// 创建立即显示占位符（`delay_ms = 0`）的门控配置。
    #[must_use]
    pub const fn immediate() -> Self {
        Self {
            delay_ms: 0,
            min_visible_ms: DEFAULT_LOADING_MIN_VISIBLE_MS,
            reveal_mode: LoadingRevealMode::Entrance,
        }
    }

    /// 设置延迟显现阈值（毫秒）。
    #[must_use]
    pub const fn with_delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    /// 设置占位符最短停留时长（毫秒）。
    #[must_use]
    pub const fn with_min_visible_ms(mut self, min_visible_ms: u32) -> Self {
        self.min_visible_ms = min_visible_ms;
        self
    }

    /// 设置就绪后的衔接过渡模式。
    #[must_use]
    pub const fn with_reveal_mode(mut self, reveal_mode: LoadingRevealMode) -> Self {
        self.reveal_mode = reveal_mode;
        self
    }

    fn delay_secs(self) -> f32 {
        (self.delay_ms as f32) * 0.001
    }

    fn min_visible_secs(self) -> f32 {
        (self.min_visible_ms as f32) * 0.001
    }
}

/// 防闪烁加载门控状态机所处的生命周期阶段。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LoadingGatePhase {
    /// 非加载态或就绪过渡已完全收敛，真实内容完全可见。
    Ready,
    /// 加载中但尚未达到 `delay_ms` 阈值，暂不展示占位符以避免瞬闪。
    PendingDelay,
    /// 占位符已显现，并受 `min_visible_ms` 最短停留保护。
    Visible,
    /// 数据已就绪，正在执行从占位符到真实内容的平滑衔接过渡。
    Revealing,
}

/// 内置防闪烁加载门控状态机。
///
/// 统一治理延迟显现（默认 `250ms`，支持 `0ms` 立即显现）、最短停留防闪烁（默认 `200ms`）、
/// 就绪后消费 `unbound-anim` [`MotionToken`] 与 [`MotionPolicy`] 的平滑衔接过渡，
/// 并对外输出 `content_ready` 信号以联动持久化滚动区恢复。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadingGateState {
    config: LoadingGateConfig,
    loading: bool,
    phase: LoadingGatePhase,
    delay_elapsed: f32,
    visible_elapsed: f32,
    reveal_tween: Tween,
    skeleton: SkeletonState,
    spinner: SpinnerState,
}

impl Default for LoadingGateState {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadingGateState {
    /// 创建默认配置、初始处于 [`LoadingGatePhase::Ready`] 的加载门控状态机。
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(LoadingGateConfig::default())
    }

    /// 使用指定配置创建初始处于 [`LoadingGatePhase::Ready`] 的加载门控状态机。
    #[must_use]
    pub fn with_config(config: LoadingGateConfig) -> Self {
        Self {
            config,
            loading: false,
            phase: LoadingGatePhase::Ready,
            delay_elapsed: 0.0,
            visible_elapsed: 0.0,
            reveal_tween: Tween::settled(1.0, config.reveal_mode.motion_token()),
            skeleton: SkeletonState::new(),
            spinner: SpinnerState::new(),
        }
    }

    /// 创建初始即处于加载中的门控状态机（当 `delay_ms == 0` 时立即进入 `Visible`）。
    #[must_use]
    pub fn loading(config: LoadingGateConfig) -> Self {
        let mut state = Self::with_config(config);
        state.set_loading(true);
        state
    }

    /// 返回当前门控配置。
    #[must_use]
    pub const fn config(&self) -> LoadingGateConfig {
        self.config
    }

    /// 更新门控配置。
    pub fn set_config(&mut self, config: LoadingGateConfig) {
        self.config = config;
        if self.phase == LoadingGatePhase::PendingDelay && self.config.delay_ms == 0 {
            self.phase = LoadingGatePhase::Visible;
            self.visible_elapsed = 0.0;
            self.reveal_tween = Tween::settled(0.0, self.config.reveal_mode.motion_token());
        }
    }

    /// 更新底层数据是否仍在加载中的信号。
    pub fn set_loading(&mut self, loading: bool) {
        if self.loading == loading {
            return;
        }
        self.loading = loading;
        if loading {
            self.delay_elapsed = 0.0;
            self.visible_elapsed = 0.0;
            self.reveal_tween = Tween::settled(0.0, self.config.reveal_mode.motion_token());
            if self.config.delay_ms == 0 {
                self.phase = LoadingGatePhase::Visible;
            } else {
                self.phase = LoadingGatePhase::PendingDelay;
            }
            return;
        }

        // 加载结束：若仍在延迟期内（从未展示占位符），直接就绪避免无谓闪烁。
        match self.phase {
            LoadingGatePhase::PendingDelay => {
                self.phase = LoadingGatePhase::Ready;
                self.delay_elapsed = 0.0;
                self.visible_elapsed = 0.0;
                self.reveal_tween.snap_to(1.0);
            }
            LoadingGatePhase::Visible => {
                if self.visible_elapsed >= self.config.min_visible_secs() {
                    self.begin_reveal(MotionPolicy::normal());
                }
            }
            LoadingGatePhase::Revealing | LoadingGatePhase::Ready => {}
        }
    }

    /// 更新加载信号并在 [`MotionPolicy`] 下立即处理减弱动效瞬切。
    pub fn set_loading_with_policy(&mut self, loading: bool, policy: MotionPolicy) {
        let was_visible = self.phase == LoadingGatePhase::Visible;
        self.set_loading(loading);
        if !loading && was_visible && self.phase == LoadingGatePhase::Revealing && policy.reduced_motion
        {
            self.finish_ready();
        }
    }

    /// 原始加载输入信号是否为 `true`。
    #[must_use]
    pub const fn is_loading(&self) -> bool {
        self.loading
    }

    /// 当前门控生命周期阶段。
    #[must_use]
    pub const fn phase(&self) -> LoadingGatePhase {
        self.phase
    }

    /// 外围无障碍容器是否应播报 `busy` 状态（`PendingDelay` 与 `Visible` 阶段为 `true`）。
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(
            self.phase,
            LoadingGatePhase::PendingDelay | LoadingGatePhase::Visible
        )
    }

    /// 当前帧是否应绘制加载占位符（骨架屏或 Spinner 回退）。
    #[must_use]
    pub fn show_placeholder(&self) -> bool {
        match self.phase {
            LoadingGatePhase::Visible => true,
            LoadingGatePhase::Revealing => self.placeholder_opacity() > 0.0,
            LoadingGatePhase::Ready | LoadingGatePhase::PendingDelay => false,
        }
    }

    /// 真实内容是否已就绪可挂载与恢复持久化滚动偏移（`Revealing` 与 `Ready` 阶段为 `true`）。
    #[must_use]
    pub const fn content_ready(&self) -> bool {
        matches!(
            self.phase,
            LoadingGatePhase::Revealing | LoadingGatePhase::Ready
        )
    }

    /// 真实内容当前不透明度 `[0.0, 1.0]`。
    #[must_use]
    pub fn content_opacity(&self) -> f32 {
        match self.phase {
            LoadingGatePhase::Ready => 1.0,
            LoadingGatePhase::PendingDelay | LoadingGatePhase::Visible => 0.0,
            LoadingGatePhase::Revealing => self.reveal_tween.value().clamp(0.0, 1.0),
        }
    }

    /// 占位符当前不透明度 `[0.0, 1.0]`。
    #[must_use]
    pub fn placeholder_opacity(&self) -> f32 {
        match self.phase {
            LoadingGatePhase::Visible => 1.0,
            LoadingGatePhase::Revealing => (1.0 - self.reveal_tween.value()).clamp(0.0, 1.0),
            LoadingGatePhase::Ready | LoadingGatePhase::PendingDelay => 0.0,
        }
    }

    /// 真实内容在 `Entrance` 衔接过渡期的垂直位移偏移（逻辑像素）；`CrossFade` 或减弱动效下恒为 `0.0`。
    #[must_use]
    pub fn content_offset_y(&self, policy: MotionPolicy) -> f32 {
        if policy.reduced_motion
            || self.phase != LoadingGatePhase::Revealing
            || self.config.reveal_mode != LoadingRevealMode::Entrance
        {
            return 0.0;
        }
        (1.0 - self.reveal_tween.value()).clamp(0.0, 1.0) * LOADING_ENTRANCE_OFFSET_Y
    }

    /// 内部骨架扫光动画状态。
    #[must_use]
    pub const fn skeleton_state(&self) -> &SkeletonState {
        &self.skeleton
    }

    /// 内部回退加载环动画状态。
    #[must_use]
    pub const fn spinner_state(&self) -> &SpinnerState {
        &self.spinner
    }

    /// 判断当前门控在给定 [`MotionPolicy`] 下是否仍需要持续请求下一帧。
    #[must_use]
    pub fn is_animating(&self, policy: MotionPolicy) -> bool {
        match self.phase {
            LoadingGatePhase::Ready => false,
            LoadingGatePhase::PendingDelay => true,
            LoadingGatePhase::Visible => {
                if !policy.reduced_motion {
                    true
                } else {
                    self.visible_elapsed < self.config.min_visible_secs() || !self.loading
                }
            }
            LoadingGatePhase::Revealing => !policy.reduced_motion && !self.reveal_tween.is_settled(),
        }
    }

    /// 在给定 [`MotionPolicy`] 下推进 `dt` 秒；若仍需请求连续帧则返回 `true`，收敛或休眠后返回 `false`。
    pub fn tick(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        let clean_dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };

        match self.phase {
            LoadingGatePhase::Ready => false,
            LoadingGatePhase::PendingDelay => {
                self.delay_elapsed += clean_dt;
                let delay_secs = self.config.delay_secs();
                if self.delay_elapsed >= delay_secs {
                    let overflow = (self.delay_elapsed - delay_secs).max(0.0);
                    self.phase = LoadingGatePhase::Visible;
                    self.visible_elapsed = overflow;
                    self.reveal_tween = Tween::settled(0.0, self.config.reveal_mode.motion_token());
                    self.advance_placeholder_anim(overflow, policy);
                    if !self.loading && self.visible_elapsed >= self.config.min_visible_secs() {
                        self.begin_reveal(policy);
                    }
                }
                self.is_animating(policy)
            }
            LoadingGatePhase::Visible => {
                self.visible_elapsed += clean_dt;
                self.advance_placeholder_anim(clean_dt, policy);
                let min_visible_secs = self.config.min_visible_secs();
                if !self.loading && self.visible_elapsed >= min_visible_secs {
                    let overflow = (self.visible_elapsed - min_visible_secs).max(0.0);
                    self.begin_reveal(policy);
                    if self.phase == LoadingGatePhase::Revealing
                        && overflow > 0.0
                        && !self.reveal_tween.step(overflow, policy)
                    {
                        self.finish_ready();
                    }
                }
                self.is_animating(policy)
            }
            LoadingGatePhase::Revealing => {
                if policy.reduced_motion {
                    self.finish_ready();
                    return false;
                }
                self.advance_placeholder_anim(clean_dt, policy);
                if !self.reveal_tween.step(clean_dt, policy) {
                    self.finish_ready();
                    return false;
                }
                true
            }
        }
    }

    fn advance_placeholder_anim(&mut self, dt: f32, policy: MotionPolicy) {
        if dt <= 0.0 {
            return;
        }
        let _ = self.skeleton.tick_with_policy(dt, true, policy);
        let _ = self.spinner.tick_with_policy(dt, true, policy);
    }

    fn begin_reveal(&mut self, policy: MotionPolicy) {
        if policy.reduced_motion {
            self.finish_ready();
            return;
        }
        self.phase = LoadingGatePhase::Revealing;
        self.reveal_tween = Tween::new(0.0, 1.0, self.config.reveal_mode.motion_token());
        if self.reveal_tween.is_settled() {
            self.finish_ready();
        }
    }

    fn finish_ready(&mut self) {
        self.phase = LoadingGatePhase::Ready;
        self.reveal_tween.snap_to(1.0);
    }
}

/// 外围加载占位容器配置与发射入口。
///
/// - 当 `preset` 为 `Some(...)` 时发射结构化骨架块，且仅在外围容器输出 `Role::Status` + `Live::Polite`
///   （以及忙时 `busy` 语义），绝不将单个装饰矩形暴露为独立无障碍节点；
/// - 当 `preset` 为 `None` 时自动回退为居中解析矢量 `primitive::arc_stroke` 实现的 [`SpinnerDesc`]，
///   严格保持恒定 2 图元输出。
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingPlaceholder {
    /// 容器边界矩形。
    pub rect: Rect,
    /// 可选结构化骨架预设；为 `None` 时默认回退为解析矢量 `Spinner`。
    pub preset: Option<SkeletonPreset>,
    /// 是否启用扫光/旋转动画（受 `MotionPolicy::reduced_motion` 约束）。
    pub animated: bool,
    /// 容器附加不透明度乘子 `[0.0, 1.0]`。
    pub opacity: f32,
    /// 外围实时区域无障碍标签（默认 `"Loading"`）。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: u16,
}

impl LoadingPlaceholder {
    /// 创建默认回退为 `Spinner` 的加载占位容器配置。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            preset: None,
            animated: true,
            opacity: 1.0,
            label: "Loading".to_owned(),
            z: 400,
        }
    }

    /// 指定结构化骨架预设。
    #[must_use]
    pub fn with_preset(mut self, preset: SkeletonPreset) -> Self {
        self.preset = Some(preset);
        self
    }

    /// 指定可选骨架预设（`None` 时回退为解析矢量 `Spinner`）。
    #[must_use]
    pub fn with_optional_preset(mut self, preset: Option<SkeletonPreset>) -> Self {
        self.preset = preset;
        self
    }

    /// 设置是否启用占位动画。
    #[must_use]
    pub const fn with_animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// 设置整体不透明度乘子。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// 设置外围实时区域无障碍播报标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 基于 [`LoadingGateState`] 发射外围加载占位容器（骨架预设或 `Spinner` 回退）。
    #[must_use]
    pub fn render_for_gate(&self, gate: &LoadingGateState, policy: MotionPolicy) -> WidgetOutput {
        let effective_opacity = self.opacity.clamp(0.0, 1.0) * gate.placeholder_opacity();
        let scaled = self.clone().with_opacity(effective_opacity);
        scaled.render(
            gate.skeleton_state(),
            gate.spinner_state(),
            gate.is_busy(),
            policy,
        )
    }

    /// 发射结构化骨架预设或解析矢量 `Spinner` 默认回退，并附着外围 `Live::Polite` / `busy` 无障碍节点。
    #[must_use]
    pub fn render(
        &self,
        skeleton_state: &SkeletonState,
        spinner_state: &SpinnerState,
        busy: bool,
        policy: MotionPolicy,
    ) -> WidgetOutput {
        let alpha = if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let mut a11y = A11yNode::new(Role::Status, self.label.clone(), self.rect)
            .with_live(Live::Polite);
        if busy {
            a11y = a11y.with_value("busy").with_tag("busy");
        }

        let Some(preset) = &self.preset else {
            // 未指定骨架预设时，回退至解析矢量 `primitive::arc_stroke` 实现的居中 Spinner（恒定 2 图元）。
            let spin_sz = self.rect.width().min(self.rect.height()).clamp(16.0, 32.0);
            let spin_rect = Rect::new(
                self.rect.origin.x + (self.rect.width() - spin_sz) * 0.5,
                self.rect.origin.y + (self.rect.height() - spin_sz) * 0.5,
                spin_sz,
                spin_sz,
            );
            let spin = SpinnerDesc::new(spin_rect, spinner_state.phase())
                .with_label(self.label.clone())
                .with_z(self.z)
                .render_with_opacity(ControlState::default(), alpha);
            return WidgetOutput {
                primitives: spin.primitives,
                payloads: spin.payloads,
                hit: None,
                a11y: Some(a11y),
                focusable: false,
                ..Default::default()
            };
        };

        let animate = self.animated && !policy.reduced_motion;
        let blocks = preset.layout(self.rect, animate, self.z);
        let mut primitives = Vec::with_capacity(blocks.len() * if animate { 2 } else { 1 });

        if alpha > 0.0 {
            for block in &blocks {
                let block_out = block.render_with_policy(skeleton_state, policy);
                for mut prim in block_out.primitives {
                    let scaled = prim.opacity() * alpha;
                    prim.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), scaled);
                    primitives.push(prim);
                }
            }
        }

        WidgetOutput {
            primitives,
            payloads: Vec::new(),
            hit: None,
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{Live, Role};
    use unbound_anim::MotionPolicy;
    use unbound_gpu::data::PrimType;
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::skeleton::{
        DEFAULT_LOADING_DELAY_MS, DEFAULT_LOADING_MIN_VISIBLE_MS, LoadingGateConfig,
        LoadingGatePhase, LoadingGateState, LoadingPlaceholder, LoadingRevealMode, SKELETON_PERIOD,
        SkeletonBlockSpec, SkeletonDesc, SkeletonPreset, SkeletonState, emit_skeleton,
    };
    use crate::spinner::SpinnerState;

    fn desc() -> SkeletonDesc {
        SkeletonDesc::new(Rect::new(10.0, 20.0, 200.0, 16.0))
    }

    #[test]
    fn a_static_block_paints_one_surface() {
        let output = emit_skeleton(&desc(), &SkeletonState::new());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_SUNKEN.raw())
        );
        assert!(output.a11y.is_none());
        assert!(output.hit.is_none());
    }

    #[test]
    fn an_animated_block_adds_a_shimmer() {
        let output = emit_skeleton(&desc().animated(), &SkeletonState::new());
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(
            output.primitives[1].fill_token_or_uv,
            u32::from(Token::CONTROL_HOVER.raw())
        );
    }

    #[test]
    fn reduced_motion_degrades_skeleton_shimmer_to_static_placeholder() {
        let output = desc()
            .animated()
            .render_with_policy(&SkeletonState::new(), MotionPolicy::reduced());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_SUNKEN.raw())
        );

        let mut state = SkeletonState::new();
        assert!(!state.tick_with_policy(0.5, true, MotionPolicy::reduced()));
        assert_eq!(state.phase(), 0.0);
    }

    #[test]
    fn the_shimmer_bounces_between_the_edges() {
        let desc = desc();
        let start = desc.shimmer_rect(0.0);
        let end = desc.shimmer_rect(0.5);
        let back = desc.shimmer_rect(1.0);
        assert_eq!(start.origin.x, desc.rect.origin.x);
        assert!((end.max().x - desc.rect.max().x).abs() < 0.001);
        assert_eq!(back.origin.x, start.origin.x);
        let middle = desc.shimmer_rect(0.25);
        assert!(middle.origin.x > start.origin.x);
        assert!(middle.origin.x < end.origin.x);
    }

    #[test]
    fn the_shimmer_never_escapes_the_block() {
        let desc = desc();
        for phase in [0.0, 0.1, 0.33, 0.5, 0.75, 0.99, 7.4] {
            let shimmer = desc.shimmer_rect(phase);
            assert!(desc.rect.inflate(0.01).contains_rect(&shimmer));
        }
    }

    #[test]
    fn only_an_animated_block_advances_its_clock() {
        let mut state = SkeletonState::new();
        assert!(!state.tick(0.5, false));
        assert_eq!(state.phase(), 0.0);
        assert!(state.tick(SKELETON_PERIOD * 0.5, true));
        assert!((state.phase() - 0.5).abs() < 0.001);
    }

    #[test]
    fn a_zero_radius_block_is_a_plain_rectangle() {
        let desc = desc().with_radius(-4.0);
        assert_eq!(desc.radius, 0.0);
    }

    #[test]
    fn all_six_skeleton_presets_produce_in_bounds_blocks_and_outer_live_busy_a11y() {
        let bounds = Rect::new(16.0, 24.0, 640.0, 360.0);
        let presets = [
            SkeletonPreset::list(4),
            SkeletonPreset::card_grid(3, 6),
            SkeletonPreset::settings_cards(4),
            SkeletonPreset::detail_split(),
            SkeletonPreset::text_block(5),
            SkeletonPreset::custom(vec![
                SkeletonBlockSpec::new(Rect::new(0.0, 0.0, 120.0, 24.0)).with_radius(6.0),
                SkeletonBlockSpec::new(Rect::new(0.0, 32.0, 300.0, 80.0)),
            ]),
        ];

        let sk_state = SkeletonState::new();
        let sp_state = SpinnerState::new();
        for preset in &presets {
            let blocks = preset.layout(bounds, true, 400);
            assert!(!blocks.is_empty(), "preset {preset:?} must emit blocks");
            for block in &blocks {
                assert!(
                    bounds.inflate(0.01).contains_rect(&block.rect),
                    "block {:?} escaped bounds {:?}",
                    block.rect,
                    bounds
                );
                // 单个装饰矩形不暴露独立无障碍节点。
                let single = emit_skeleton(block, &sk_state);
                assert!(single.a11y.is_none());
            }

            let container = LoadingPlaceholder::new(bounds)
                .with_preset(preset.clone())
                .with_label("Loading content");
            let out = container.render(&sk_state, &sp_state, true, MotionPolicy::normal());
            assert_eq!(out.primitives.len(), blocks.len() * 2);
            let Some(a11y) = out.a11y else {
                panic!("loading container must emit outer live region accessibility node");
            };
            assert_eq!(a11y.role, Role::Status);
            assert_eq!(a11y.live, Some(Live::Polite));
            assert_eq!(a11y.value, "busy");
            assert!(a11y.tags.iter().any(|tag| tag == "busy"));

            // 减弱动效下扫光降级为静态占位块（每块 1 图元）。
            let reduced_out = container.render(&sk_state, &sp_state, true, MotionPolicy::reduced());
            assert_eq!(reduced_out.primitives.len(), blocks.len());
        }
    }

    #[test]
    fn settings_cards_preset_uses_69px_height_and_3px_gap_by_default() {
        let preset = SkeletonPreset::settings_cards(2);
        assert_eq!(
            preset,
            SkeletonPreset::SettingsCards {
                count: 2,
                card_height: 69.0,
                gap: 3.0,
            }
        );
    }

    #[test]
    fn placeholder_without_preset_falls_back_to_analytic_arc_spinner() {
        let bounds = Rect::new(0.0, 0.0, 320.0, 200.0);
        let placeholder = LoadingPlaceholder::new(bounds);
        let gate = LoadingGateState::loading(LoadingGateConfig::immediate());
        let out = placeholder.render_for_gate(&gate, MotionPolicy::normal());

        // 未指定骨架预设时回退至恒定 2 个解析 `PRIM_ARC` 图元的 Spinner。
        assert_eq!(out.primitives.len(), 2);
        assert_eq!(out.payloads.len(), 2);
        for prim in &out.primitives {
            assert_eq!(prim.prim_type(), PrimType::Arc);
        }
        let Some(a11y) = out.a11y else {
            panic!("fallback spinner placeholder must emit outer accessibility node");
        };
        assert_eq!(a11y.role, Role::Status);
        assert_eq!(a11y.live, Some(Live::Polite));
        assert_eq!(a11y.value, "busy");
    }

    #[test]
    fn loading_gate_fast_completion_before_delay_never_flashes_placeholder() {
        let mut gate = LoadingGateState::new();
        assert_eq!(gate.config().delay_ms, DEFAULT_LOADING_DELAY_MS);
        assert_eq!(gate.config().min_visible_ms, DEFAULT_LOADING_MIN_VISIBLE_MS);
        assert!(gate.content_ready());
        assert!(!gate.tick(0.016, MotionPolicy::normal()));

        gate.set_loading(true);
        assert_eq!(gate.phase(), LoadingGatePhase::PendingDelay);
        assert!(!gate.show_placeholder());
        assert!(!gate.content_ready());
        assert!(gate.is_busy());

        // 150ms < 250ms 延迟阈值：占位符仍未显现。
        assert!(gate.tick(0.15, MotionPolicy::normal()));
        assert_eq!(gate.phase(), LoadingGatePhase::PendingDelay);
        assert!(!gate.show_placeholder());

        // 在延迟期内完成加载：直接回到 Ready，绝不闪现占位符，且停止请求连续帧。
        gate.set_loading(false);
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(!gate.show_placeholder());
        assert!(gate.content_ready());
        assert!(!gate.is_busy());
        assert_eq!(gate.content_opacity(), 1.0);
        assert_eq!(gate.placeholder_opacity(), 0.0);
        assert!(!gate.tick(0.016, MotionPolicy::normal()));
    }

    #[test]
    fn loading_gate_zero_delay_shows_placeholder_immediately() {
        let gate = LoadingGateState::loading(LoadingGateConfig::default().with_delay_ms(0));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(gate.show_placeholder());
        assert!(!gate.content_ready());
        assert_eq!(gate.placeholder_opacity(), 1.0);
        assert_eq!(gate.content_opacity(), 0.0);
    }

    #[test]
    fn loading_gate_enforces_min_visible_dwell_and_smooth_reveal_then_settles_to_idle() {
        let policy = MotionPolicy::normal();
        let mut gate = LoadingGateState::loading(
            LoadingGateConfig::default()
                .with_delay_ms(250)
                .with_min_visible_ms(200)
                .with_reveal_mode(LoadingRevealMode::Entrance),
        );

        // 跨越 250ms 延迟阈值进入 Visible。
        assert!(gate.tick(0.25, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(gate.show_placeholder());
        assert!(!gate.content_ready());

        // 仅展示 50ms 时数据就绪，必须受 200ms 最短停留保护继续停留在 Visible。
        assert!(gate.tick(0.05, policy));
        gate.set_loading(false);
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(!gate.content_ready());

        // 再推进 100ms（累计 150ms < 200ms），仍保持 Visible。
        assert!(gate.tick(0.10, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert!(!gate.content_ready());

        // 再推进 50ms（达到 200ms），进入 Revealing 并拉高 content_ready。
        assert!(gate.tick(0.05, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Revealing);
        assert!(gate.content_ready());
        assert!(!gate.is_busy());

        // 过渡中途应存在平滑不透明度与微升位移。
        assert!(gate.tick(0.10, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Revealing);
        assert!(gate.content_opacity() > 0.0 && gate.content_opacity() < 1.0);
        assert!(gate.placeholder_opacity() > 0.0 && gate.placeholder_opacity() < 1.0);
        assert!(gate.content_offset_y(policy) > 0.0);

        // 推进至超过 PageEntrance (220ms) 后收敛至 Ready 并停止连续帧。
        assert!(!gate.tick(0.20, policy));
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(gate.content_ready());
        assert!(!gate.show_placeholder());
        assert_eq!(gate.content_opacity(), 1.0);
        assert_eq!(gate.placeholder_opacity(), 0.0);
        assert_eq!(gate.content_offset_y(policy), 0.0);
        assert!(!gate.tick(0.016, policy));
    }

    #[test]
    fn loading_gate_snaps_reveal_and_idles_under_reduced_motion() {
        let reduced = MotionPolicy::reduced();
        let mut gate = LoadingGateState::loading(
            LoadingGateConfig::default()
                .with_delay_ms(0)
                .with_min_visible_ms(200),
        );
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);

        // 在减弱动效下，一旦满足最短停留且仍在加载中，静态占位符停止请求连续帧。
        assert!(!gate.tick(0.20, reduced));
        assert_eq!(gate.phase(), LoadingGatePhase::Visible);
        assert_eq!(gate.skeleton_state().phase(), 0.0);
        assert_eq!(gate.spinner_state().phase(), 0.0);

        // 数据就绪时 0ms 瞬切至 Ready，无位移与过渡帧。
        gate.set_loading_with_policy(false, reduced);
        assert_eq!(gate.phase(), LoadingGatePhase::Ready);
        assert!(gate.content_ready());
        assert_eq!(gate.content_opacity(), 1.0);
        assert_eq!(gate.placeholder_opacity(), 0.0);
        assert_eq!(gate.content_offset_y(reduced), 0.0);
        assert!(!gate.tick(0.016, reduced));
    }
}
