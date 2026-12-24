//! 通用缩略图最近资产历史卡片控件（[`RecentAssetCardDesc`] / [`RecentAssetCardWidget`]）。
//!
//! 适用于最近壁纸、最近打开项目、最近导入图片/素材等需要“缩略图预览 + 文件名 + 路径提示 + 快捷移除”
//! 的横向历史条场景：
//! - **缩略图区域**：支持已解析图像纹理（`ObjectFit::Cover` 等比裁切）、异步加载占位态与失效文件占位态
//!   （虚线轮廓 + 警告图标 + 语义化失效徽章）；
//! - **选中环与焦点环**：当前激活项以 `Token::ACCENT` 2px 选中环标识，键盘聚焦时自动叠加焦点外框；
//! - **防误触移除交互**：右上角移除角标默认仅在卡片或角标悬停/聚焦时显式出现（独立命中热区），
//!   并天然兼容宿主右键菜单与焦点态 `Delete`/`Backspace` 快捷移除；
//! - **零磁盘 I/O 契约**：控件层仅消费描述符与已解析的 [`ResolvedImage`] / [`ImageAssetResolver`]，
//!   绝不执行文件系统探测或同步解码。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::{
    ExternalTextureFilter, GpuPayload, ImageChannelMask, PrimType, SubElement,
};
use unbound_icons::FluentIcon;
use unbound_input::{
    ActivationPolicy, CursorKind, FocusId, HitRegion, PointerButton, Shape, derive_item_id,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::FocusContract;
use crate::image::{ImageAssetResolver, ImageSource, ObjectFit, ResolvedImage, fit_image};
use crate::primitive::{dashed_line_stroke, glyphs, instance, outlined, surface};
use crate::shell::{WidgetIcon, push_widget_icon_command};
use crate::switch::CONTROL_LAYER;
use crate::{AlignX, AlignY, ControlState, PointerPhase, TextCtx, UiWidget, WidgetOutput};

/// 最近资产卡片默认宽度（逻辑像素）。
pub const RECENT_ASSET_CARD_DEFAULT_WIDTH: f32 = 136.0;
/// 最近资产卡片默认高度（逻辑像素）。
pub const RECENT_ASSET_CARD_DEFAULT_HEIGHT: f32 = 104.0;
/// 卡片内缩略图预览区默认高度（逻辑像素，约 16:10 比例）。
pub const RECENT_ASSET_CARD_THUMB_HEIGHT: f32 = 74.0;
/// 卡片外框圆角半径（对齐 WinUI `OverlayCornerRadius`）。
pub const RECENT_ASSET_CARD_RADIUS: f32 = 8.0;
/// 缩略图内框圆角半径。
pub const RECENT_ASSET_CARD_THUMB_RADIUS: f32 = 6.0;
/// 卡片内边距（逻辑像素）。
pub const RECENT_ASSET_CARD_PADDING: f32 = 4.0;
/// 右上角悬停移除角标按钮尺寸（逻辑像素）。
pub const RECENT_ASSET_CARD_REMOVE_SIZE: f32 = 22.0;
/// 移除角标相对缩略图右上角的内缩距离（逻辑像素）。
pub const RECENT_ASSET_CARD_REMOVE_INSET: f32 = 4.0;
/// 失效状态徽章高度（逻辑像素）。
pub const RECENT_ASSET_CARD_BADGE_HEIGHT: f32 = 18.0;
/// 横向历史条卡片间默认水平间距（逻辑像素）。
pub const RECENT_ASSET_STRIP_DEFAULT_GAP: f32 = 8.0;
/// 横向历史条滚动容器推荐高度（含卡片高度与底部水平滚动条留白）。
pub const RECENT_ASSET_STRIP_DEFAULT_HEIGHT: f32 = 122.0;

/// 派生移除角标子节点键所使用的稳定盐值（ADR-0165 `derive_item_id`）。
const RECENT_ASSET_CARD_REMOVE_SALT: u64 = 0x5245_4345_4E54_524D;

/// 派生单张最近资产卡片右上角移除按钮的确定性节点键。
#[must_use]
pub fn recent_asset_card_remove_node(card_node: u64) -> u64 {
    derive_item_id(FocusId::new(card_node), RECENT_ASSET_CARD_REMOVE_SALT).raw()
}

/// 派生横向历史条内第 `index` 张卡片的确定性节点键。
#[must_use]
pub fn recent_asset_strip_item_node(strip_node: u64, index: usize) -> u64 {
    derive_item_id(FocusId::new(strip_node), index as u64).raw()
}

/// 计算横向最近资产历史条在给定卡片数量下的内容总宽度。
#[must_use]
pub fn compute_recent_asset_strip_content_width(
    count: usize,
    card_width: f32,
    gap: f32,
    padding_x: f32,
) -> f32 {
    if count == 0 {
        return padding_x.max(0.0) * 2.0;
    }
    let w = card_width.max(0.0);
    let g = gap.max(0.0);
    let pad = padding_x.max(0.0);
    (count as f32) * w + ((count - 1) as f32) * g + pad * 2.0
}

/// 资产缩略图加载与文件可用性状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RecentAssetStatus {
    /// 资产可用，存在可绘制缩略图（若纹理尚未就绪则展示中性加载占位）。
    #[default]
    Ready,
    /// 后台线程正在异步读取或解码缩略图。
    Loading,
    /// 目标路径缺失、无权读取或图像解码失败，展示失效占位态与警示徽章。
    Missing,
}

/// 最近资产卡片内部子区域布局几何。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RecentAssetCardLayout {
    /// 卡片整体包围盒。
    pub card_rect: Rect,
    /// 顶部缩略图预览区矩形。
    pub thumb_rect: Rect,
    /// 底部单行文件名矩形。
    pub footer_rect: Rect,
    /// 右上角悬停移除角标按钮矩形。
    pub remove_button_rect: Rect,
    /// 失效态左上角语义徽章矩形。
    pub missing_badge_rect: Rect,
}

/// 计算单张最近资产卡片的各子区域几何布局。
#[must_use]
pub fn compute_recent_asset_card_layout(rect: Rect) -> RecentAssetCardLayout {
    let pad = RECENT_ASSET_CARD_PADDING;
    let inner_w = (rect.width() - pad * 2.0).max(0.0);
    let footer_h = 22.0_f32.min((rect.height() - pad * 2.0).max(0.0));
    let thumb_h = (rect.height() - pad * 2.0 - footer_h - 2.0).max(0.0);

    let thumb_rect = Rect::new(rect.origin.x + pad, rect.origin.y + pad, inner_w, thumb_h);
    let footer_rect = Rect::new(
        rect.origin.x + pad + 2.0,
        thumb_rect.max().y + 2.0,
        (inner_w - 4.0).max(0.0),
        footer_h,
    );

    let rm_size = RECENT_ASSET_CARD_REMOVE_SIZE.min(thumb_w_or_h(thumb_rect));
    let remove_button_rect = Rect::new(
        (thumb_rect.max().x - rm_size - RECENT_ASSET_CARD_REMOVE_INSET).max(thumb_rect.origin.x),
        thumb_rect.origin.y + RECENT_ASSET_CARD_REMOVE_INSET,
        rm_size,
        rm_size,
    );

    let badge_w = (thumb_rect.width() - rm_size - RECENT_ASSET_CARD_REMOVE_INSET * 3.0)
        .clamp(44.0, 88.0)
        .min(thumb_rect.width());
    let badge_h = RECENT_ASSET_CARD_BADGE_HEIGHT.min(thumb_rect.height());
    let missing_badge_rect = Rect::new(
        thumb_rect.origin.x + RECENT_ASSET_CARD_REMOVE_INSET,
        thumb_rect.origin.y + RECENT_ASSET_CARD_REMOVE_INSET,
        badge_w,
        badge_h,
    );

    RecentAssetCardLayout {
        card_rect: rect,
        thumb_rect,
        footer_rect,
        remove_button_rect,
        missing_badge_rect,
    }
}

#[inline]
fn thumb_w_or_h(rect: Rect) -> f32 {
    rect.width().min(rect.height()).max(0.0)
}

/// 通用最近资产缩略图卡片描述符（别名为 [`ThumbnailCardDesc`]）。
#[derive(Clone, Debug, PartialEq)]
pub struct RecentAssetCardDesc {
    /// 卡片包围盒（默认 `136 × 104`）。
    pub rect: Rect,
    /// 底部单行展示标签（通常为文件名或消歧后的 `parent/name`）。
    pub label: String,
    /// 完整路径提示文本（供无障碍描述与宿主 Tooltip 绑定）。
    pub tooltip_path: String,
    /// 可选异步或图集缩略图来源（通过 [`ImageAssetResolver`] 解析）。
    pub thumbnail: Option<ImageSource>,
    /// 可选已解析缩略图纹理（优先于 `thumbnail` 使用，便于声明式 [`UiWidget`] 零解析器发射）。
    pub resolved_thumbnail: Option<ResolvedImage>,
    /// 资产状态（就绪 / 加载中 / 失效）。
    pub status: RecentAssetStatus,
    /// 是否为当前选中项（启用 `Token::ACCENT` 选中环）。
    pub selected: bool,
    /// 失效态徽章文本（默认 `"Missing"`，由调用方传入本地化文案）。
    pub missing_badge_label: String,
    /// 移除角标无障碍名称（默认 `"Remove"`，由调用方传入本地化文案）。
    pub remove_accessible_label: String,
    /// 是否启用悬停/聚焦显示移除角标（默认 `true`，防止静态并列按钮误触）。
    pub show_remove_on_hover: bool,
    /// 是否完全启用移除角标（默认 `true`）。
    pub removable: bool,
    /// 可选覆盖移除角标按钮的命中节点键（未指定时默认使用 [`recent_asset_card_remove_node`]）。
    pub remove_node_override: Option<u64>,
    /// 基准绘制层级。
    pub z: f32,
}

/// [`RecentAssetCardDesc`] 的语义别名（对应通用缩略图卡片命名）。
pub type ThumbnailCardDesc = RecentAssetCardDesc;

impl RecentAssetCardDesc {
    /// 构造默认尺寸的最近资产缩略图卡片描述符。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        let effective_rect = if rect.width() <= 0.0 || rect.height() <= 0.0 {
            Rect::new(
                rect.origin.x,
                rect.origin.y,
                RECENT_ASSET_CARD_DEFAULT_WIDTH,
                RECENT_ASSET_CARD_DEFAULT_HEIGHT,
            )
        } else {
            rect
        };
        Self {
            rect: effective_rect,
            label: label.into(),
            tooltip_path: String::new(),
            thumbnail: None,
            resolved_thumbnail: None,
            status: RecentAssetStatus::Ready,
            selected: false,
            missing_badge_label: "Missing".to_owned(),
            remove_accessible_label: "Remove".to_owned(),
            show_remove_on_hover: true,
            removable: true,
            remove_node_override: None,
            z: 690.0,
        }
    }

    /// 设置完整路径提示文案。
    #[must_use]
    pub fn with_tooltip_path(mut self, path: impl Into<String>) -> Self {
        self.tooltip_path = path.into();
        self
    }

    /// 设置缩略图图像来源。
    #[must_use]
    pub fn with_thumbnail(mut self, source: ImageSource) -> Self {
        self.thumbnail = Some(source);
        self
    }

    /// 设置已解析的缩略图纹理。
    #[must_use]
    pub fn with_resolved_thumbnail(mut self, resolved: Option<ResolvedImage>) -> Self {
        self.resolved_thumbnail = resolved;
        self
    }

    /// 设置资产加载与有效性状态。
    #[must_use]
    pub fn with_status(mut self, status: RecentAssetStatus) -> Self {
        self.status = status;
        self
    }

    /// 设置选中态（控制 Accent 选中环）。
    #[must_use]
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 设置失效态徽章本地化文本。
    #[must_use]
    pub fn with_missing_badge_label(mut self, label: impl Into<String>) -> Self {
        self.missing_badge_label = label.into();
        self
    }

    /// 设置移除角标无障碍名称。
    #[must_use]
    pub fn with_remove_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.remove_accessible_label = label.into();
        self
    }

    /// 控制移除角标是否仅在悬停或聚焦时展示（默认 `true`）。
    #[must_use]
    pub fn with_show_remove_on_hover(mut self, on_hover: bool) -> Self {
        self.show_remove_on_hover = on_hover;
        self
    }

    /// 控制是否展示移除角标入口。
    #[must_use]
    pub fn with_removable(mut self, removable: bool) -> Self {
        self.removable = removable;
        self
    }

    /// 显式指定移除角标命中节点键（便于宿主绑定已有动作键）。
    #[must_use]
    pub fn with_remove_node(mut self, remove_node: u64) -> Self {
        self.remove_node_override = Some(remove_node);
        self
    }

    /// 设置基准绘制层级。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 设置卡片目标尺寸。
    #[must_use]
    pub fn with_size(mut self, size: Vec2) -> Self {
        self.rect = Rect::new(self.rect.origin.x, self.rect.origin.y, size.x, size.y);
        self
    }

    /// 返回实际生效的移除角标节点键。
    #[must_use]
    pub fn effective_remove_node(&self, card_node: u64) -> u64 {
        self.remove_node_override
            .unwrap_or_else(|| recent_asset_card_remove_node(card_node))
    }
}

/// 最近资产卡片的瞬时交互状态（由输入路由器派生，绝不持久化布尔标志）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentAssetCardState {
    /// 卡片主体交互状态。
    pub card: ControlState,
    /// 右上角移除角标交互状态。
    pub remove_button: ControlState,
}

impl RecentAssetCardState {
    /// 判断当前帧是否应显示右上角移除角标。
    #[must_use]
    pub fn should_show_remove_badge(&self, desc: &RecentAssetCardDesc) -> bool {
        if !desc.removable || self.card.disabled {
            return false;
        }
        if !desc.show_remove_on_hover {
            return true;
        }
        self.card.phase != PointerPhase::Idle
            || self.card.focused
            || self.remove_button.phase != PointerPhase::Idle
            || self.remove_button.focused
    }
}

/// 发射最近资产缩略图卡片（不带文本整形与资产解析器，适用于轻量测试与几何校验）。
#[must_use]
pub fn emit_recent_asset_card(
    node: u64,
    desc: &RecentAssetCardDesc,
    state: RecentAssetCardState,
) -> WidgetOutput {
    emit_recent_asset_card_with_shaper(node, desc, state, None, |_, _, _, _| Vec::new())
}

/// 发射最近资产缩略图卡片（支持 [`ImageAssetResolver`] 与真实文本整形回调）。
#[must_use]
pub fn emit_recent_asset_card_with_shaper<F>(
    node: u64,
    desc: &RecentAssetCardDesc,
    state: RecentAssetCardState,
    resolver: Option<&dyn ImageAssetResolver>,
    mut shape_line: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, AlignX) -> Vec<GlyphQuad>,
{
    let mut out = WidgetOutput::default();
    let layout = compute_recent_asset_card_layout(desc.rect);
    let base_z = desc.z.clamp(0.0, u16::MAX as f32) as u16;
    let content_z = base_z.saturating_add(1);
    let overlay_z = base_z.saturating_add(2);
    let remove_z = base_z.saturating_add(3);
    let remove_node = desc.effective_remove_node(node);
    let show_remove = state.should_show_remove_badge(desc);

    // 1. 卡片底板与选中环 / 交互边框。
    let card_fill = match state.card.phase {
        PointerPhase::Pressed => Token::SURFACE_SUNKEN,
        PointerPhase::Hovered => Token::HOVER,
        PointerPhase::Idle => Token::SURFACE_RAISED,
    };
    let (border_token, border_width) = if desc.selected {
        (Token::ACCENT, 2.0)
    } else if state.card.focused {
        (Token::FOCUS_RING, 1.5)
    } else if desc.status == RecentAssetStatus::Missing {
        (Token::WARNING, 1.0)
    } else if state.card.phase == PointerPhase::Hovered {
        (Token::CARD_BORDER, 1.0)
    } else {
        (Token::DIVIDER, 1.0)
    };
    out.primitives.push(outlined(
        layout.card_rect,
        RECENT_ASSET_CARD_RADIUS,
        card_fill,
        border_token,
        border_width,
        0.0,
        base_z,
    ));

    // 2. 缩略图区域：已解析纹理 / 加载占位 / 失效占位与徽章。
    let resolved = resolve_thumbnail(desc, resolver);
    match desc.status {
        RecentAssetStatus::Ready => {
            if let Some(img) = resolved {
                emit_resolved_thumbnail(layout.thumb_rect, img, content_z, &mut out);
            } else {
                emit_loading_placeholder(
                    layout.thumb_rect,
                    state.card.disabled,
                    content_z,
                    &mut out,
                );
            }
        }
        RecentAssetStatus::Loading => {
            emit_loading_placeholder(layout.thumb_rect, state.card.disabled, content_z, &mut out);
        }
        RecentAssetStatus::Missing => {
            emit_missing_placeholder(
                &layout,
                &desc.missing_badge_label,
                state.card.disabled,
                content_z,
                overlay_z,
                &mut out,
                &mut shape_line,
            );
        }
    }

    // 3. 底部单行文件名（超出宽度时平滑省略）。
    if !desc.label.is_empty() && layout.footer_rect.width() > 4.0 {
        let display_label =
            truncate_single_line_label(&desc.label, layout.footer_rect.width(), 12.0);
        let text_color = if state.card.disabled {
            Token::TEXT_DISABLED
        } else if desc.status == RecentAssetStatus::Missing {
            Token::TEXT_SECONDARY
        } else {
            Token::TEXT_PRIMARY
        };
        let quads = shape_line(&display_label, layout.footer_rect, 12.0, AlignX::Left);
        glyphs(
            &quads,
            text_color,
            content_z,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    // 4. 卡片主体命中热区与焦点合同（位于移除角标之下，确保点击角标不误选卡片）。
    out.focusable = !state.card.disabled;
    out.focus_visual = state
        .card
        .focus_visible
        .then(|| crate::FocusVisualSpec::standard(layout.card_rect, RECENT_ASSET_CARD_RADIUS));
    if !state.card.disabled {
        out.hit = Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), layout.card_rect)
                .with_shape(Shape::Rounded {
                    radii: [RECENT_ASSET_CARD_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
        );
    }

    // 5. 右上角悬停移除角标（防误触：默认仅悬停/聚焦时发射视觉与命中热区）。
    if show_remove && layout.remove_button_rect.width() > 4.0 {
        let rm_fill = match state.remove_button.phase {
            PointerPhase::Pressed | PointerPhase::Hovered => Token::ERROR,
            PointerPhase::Idle => Token::SURFACE_RAISED,
        };
        let rm_border = match state.remove_button.phase {
            PointerPhase::Hovered | PointerPhase::Pressed => Token::ERROR,
            PointerPhase::Idle => Token::CARD_BORDER,
        };
        let rm_icon_color = match state.remove_button.phase {
            PointerPhase::Hovered | PointerPhase::Pressed => Token::ON_ACCENT,
            PointerPhase::Idle => Token::TEXT_PRIMARY,
        };
        let rm_radius = layout.remove_button_rect.width() * 0.5;
        out.primitives.push(outlined(
            layout.remove_button_rect,
            rm_radius,
            rm_fill,
            rm_border,
            1.0,
            0.0,
            remove_z,
        ));
        push_widget_icon_command(
            &WidgetIcon::from(FluentIcon::Close),
            layout.remove_button_rect,
            11.0,
            rm_icon_color,
            state.card.disabled,
            remove_z.saturating_add(1),
            &mut out.icons,
        );
        out.sub_hits.push(
            HitRegion::new(
                remove_node,
                CONTROL_LAYER,
                u32::from(remove_z),
                layout.remove_button_rect,
            )
            .with_shape(Shape::Rounded {
                radii: [rm_radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer),
        );
    }

    // 6. 无障碍语义节点：卡片主体按钮 +（可见时）移除角标子按钮。
    let mut card_a11y = A11yNode::new(Role::Button, desc.label.clone(), layout.card_rect)
        .with_actions(A11yActions::single(A11yAction::Click));
    if desc.selected {
        card_a11y = card_a11y.selected(true);
    }
    if state.card.disabled {
        card_a11y = card_a11y.disabled(true);
    }
    let a11y_desc = match (desc.status, desc.tooltip_path.is_empty()) {
        (RecentAssetStatus::Missing, false) => {
            format!("{} ({})", desc.tooltip_path, desc.missing_badge_label)
        }
        (RecentAssetStatus::Missing, true) => desc.missing_badge_label.clone(),
        (_, false) => desc.tooltip_path.clone(),
        (_, true) => String::new(),
    };
    if !a11y_desc.is_empty() {
        card_a11y = card_a11y.with_description(a11y_desc);
    }
    out.a11y = Some(card_a11y);

    if show_remove {
        let rm_a11y = A11yNode::new(
            Role::Button,
            desc.remove_accessible_label.clone(),
            layout.remove_button_rect,
        )
        .with_actions(A11yActions::single(A11yAction::Click));
        out.sub_a11y.push((remove_node, rm_a11y));
    }

    out
}

fn resolve_thumbnail(
    desc: &RecentAssetCardDesc,
    resolver: Option<&dyn ImageAssetResolver>,
) -> Option<ResolvedImage> {
    if let Some(resolved) = desc.resolved_thumbnail {
        return Some(resolved);
    }
    match desc.thumbnail {
        Some(ImageSource::AtlasLayer {
            layer,
            natural_size,
        }) => Some(ResolvedImage {
            layer,
            uv: Rect::new(0.0, 0.0, 1.0, 1.0),
            size: natural_size,
            rotate_ccw90: false,
        }),
        Some(ImageSource::Asset(id)) => resolver.and_then(|r| r.resolve(id)),
        None => None,
    }
}

fn emit_resolved_thumbnail(
    thumb_rect: Rect,
    resolved: ResolvedImage,
    z: u16,
    out: &mut WidgetOutput,
) {
    // 先铺底色防止含透明通道的 PNG 露出卡片背景杂色。
    out.primitives.push(surface(
        thumb_rect,
        RECENT_ASSET_CARD_THUMB_RADIUS,
        Token::SURFACE_SUNKEN,
        z,
    ));
    let fitted = fit_image(thumb_rect, resolved.size, ObjectFit::Cover);
    let mapped_sample = if resolved.rotate_ccw90 {
        Rect::new(
            1.0 - fitted.uv.max().y,
            fitted.uv.origin.x,
            fitted.uv.height(),
            fitted.uv.width(),
        )
    } else {
        fitted.uv
    };
    let uv = Rect::new(
        resolved.uv.origin.x + mapped_sample.origin.x * resolved.uv.width(),
        resolved.uv.origin.y + mapped_sample.origin.y * resolved.uv.height(),
        mapped_sample.width() * resolved.uv.width(),
        mapped_sample.height() * resolved.uv.height(),
    );
    let payload_idx = out.payloads.len() as u32;
    let payload = GpuPayload::image_sampled(
        [uv.origin.x, uv.origin.y],
        [uv.max().x, uv.max().y],
        ImageChannelMask::Rgba,
        true,
        ExternalTextureFilter::Bilinear,
        false,
    )
    .with_image_rotate_ccw90(resolved.rotate_ccw90);
    out.payloads.push(payload);
    let mut prim = instance(
        fitted.rect,
        [RECENT_ASSET_CARD_THUMB_RADIUS; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Image,
        SubElement::Content,
        z,
    );
    prim.border_token_or_tex = resolved.layer;
    prim.extra_payload_idx = payload_idx;
    out.primitives.push(prim);
}

fn emit_loading_placeholder(thumb_rect: Rect, disabled: bool, z: u16, out: &mut WidgetOutput) {
    out.primitives.push(surface(
        thumb_rect,
        RECENT_ASSET_CARD_THUMB_RADIUS,
        Token::SURFACE_SUNKEN,
        z,
    ));
    push_widget_icon_command(
        &WidgetIcon::from(FluentIcon::Image),
        thumb_rect,
        22.0,
        Token::TEXT_SECONDARY,
        disabled,
        z.saturating_add(1),
        &mut out.icons,
    );
}

fn emit_missing_placeholder<F>(
    layout: &RecentAssetCardLayout,
    badge_label: &str,
    disabled: bool,
    content_z: u16,
    overlay_z: u16,
    out: &mut WidgetOutput,
    shape_line: &mut F,
) where
    F: FnMut(&str, Rect, f32, AlignX) -> Vec<GlyphQuad>,
{
    let thumb_rect = layout.thumb_rect;
    let badge_rect = layout.missing_badge_rect;
    out.primitives.push(surface(
        thumb_rect,
        RECENT_ASSET_CARD_THUMB_RADIUS,
        Token::SURFACE_SUNKEN,
        content_z,
    ));
    // 四边虚线框强化“文件已失效/不可用”视觉识别。
    let inset = 1.0;
    let x0 = thumb_rect.origin.x + inset;
    let y0 = thumb_rect.origin.y + inset;
    let x1 = (thumb_rect.max().x - inset).max(x0);
    let y1 = (thumb_rect.max().y - inset).max(y0);
    for (start, end) in [
        ([x0, y0], [x1, y0]),
        ([x1, y0], [x1, y1]),
        ([x1, y1], [x0, y1]),
        ([x0, y1], [x0, y0]),
    ] {
        dashed_line_stroke(
            start,
            end,
            1.0,
            4.0,
            3.0,
            Token::WARNING,
            0.75,
            content_z,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    push_widget_icon_command(
        &WidgetIcon::from(FluentIcon::Warning),
        thumb_rect,
        20.0,
        Token::WARNING,
        disabled,
        overlay_z,
        &mut out.icons,
    );

    if !badge_label.is_empty() && badge_rect.width() > 8.0 && badge_rect.height() > 8.0 {
        let pill_radius = badge_rect.height() * 0.5;
        out.primitives.push(outlined(
            badge_rect,
            pill_radius,
            Token::SURFACE_RAISED,
            Token::WARNING,
            1.0,
            0.0,
            overlay_z,
        ));
        let text_rect = Rect::new(
            badge_rect.origin.x + 5.0,
            badge_rect.origin.y,
            (badge_rect.width() - 10.0).max(0.0),
            badge_rect.height(),
        );
        let text = truncate_single_line_label(badge_label, text_rect.width(), 10.0);
        let quads = shape_line(&text, text_rect, 10.0, AlignX::Center);
        glyphs(
            &quads,
            Token::WARNING,
            overlay_z.saturating_add(1),
            &mut out.primitives,
            &mut out.payloads,
        );
    }
}

fn truncate_single_line_label(label: &str, max_width: f32, font_size: f32) -> String {
    let avg_char_w = (font_size * 0.58).max(4.0);
    let max_chars = ((max_width / avg_char_w).floor() as usize).max(2);
    let char_count = label.chars().count();
    if char_count <= max_chars {
        return label.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut truncated: String = label.chars().take(keep).collect();
    truncated.push('…');
    truncated
}

/// 声明式 [`UiWidget`] 包装器：支持直接通过 `ViewBuilder::add` 挂载到横向滚动条或网格容器中。
#[derive(Clone, Debug, PartialEq)]
pub struct RecentAssetCardWidget {
    /// 卡片描述符。
    pub desc: RecentAssetCardDesc,
    /// 移除角标的当前交互状态（由调用方结合 `hovered` / `active` 传入）。
    pub remove_control: ControlState,
}

/// [`RecentAssetCardWidget`] 的语义别名（对应通用缩略图卡片组件）。
pub type ThumbnailCardWidget = RecentAssetCardWidget;

impl RecentAssetCardWidget {
    /// 使用描述符与移除角标交互状态构造声明式卡片控件。
    #[must_use]
    pub fn new(desc: RecentAssetCardDesc, remove_control: ControlState) -> Self {
        Self {
            desc,
            remove_control,
        }
    }
}

impl UiWidget for RecentAssetCardWidget {
    type State = ();

    const FOCUS_CONTRACT: FocusContract = FocusContract::LeafAction {
        activation: ActivationPolicy::Button,
    };

    fn accepts_pointer_button(&self, button: PointerButton) -> bool {
        matches!(button, PointerButton::Left | PointerButton::Right)
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(
            if self.desc.rect.width() > 0.0 {
                self.desc.rect.width()
            } else {
                RECENT_ASSET_CARD_DEFAULT_WIDTH
            },
            if self.desc.rect.height() > 0.0 {
                self.desc.rect.height()
            } else {
                RECENT_ASSET_CARD_DEFAULT_HEIGHT
            },
        )
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.desc.clone();
        desc.rect = rect;
        let state = RecentAssetCardState {
            card: control,
            remove_button: self.remove_control,
        };
        emit_recent_asset_card_with_shaper(node, &desc, state, None, |text, bounds, size, align| {
            text_ctx.shape_line(text, bounds, size, 400, align, AlignY::Middle)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_geometry_splits_thumb_footer_and_corner_controls() {
        let rect = Rect::new(10.0, 20.0, 136.0, 104.0);
        let layout = compute_recent_asset_card_layout(rect);
        assert_eq!(layout.card_rect, rect);
        assert!(layout.thumb_rect.width() > 100.0);
        assert!(layout.thumb_rect.height() >= 68.0);
        assert!(layout.footer_rect.origin.y >= layout.thumb_rect.max().y);
        assert!(layout.remove_button_rect.max().x <= layout.thumb_rect.max().x);
        assert!(layout.missing_badge_rect.origin.x >= layout.thumb_rect.origin.x);
    }

    #[test]
    fn strip_content_width_computes_horizontal_extent() {
        assert_eq!(
            compute_recent_asset_strip_content_width(0, 136.0, 8.0, 4.0),
            8.0
        );
        assert_eq!(
            compute_recent_asset_strip_content_width(3, 136.0, 8.0, 4.0),
            3.0 * 136.0 + 2.0 * 8.0 + 8.0
        );
    }

    #[test]
    fn remove_badge_is_hidden_at_rest_and_shown_on_hover_or_focus() {
        let desc = RecentAssetCardDesc::new(Rect::ZERO, "sunset.png")
            .with_tooltip_path("/wallpapers/sunset.png");

        let rest_out = emit_recent_asset_card(100, &desc, RecentAssetCardState::default());
        assert!(rest_out.hit.is_some());
        assert!(
            rest_out.sub_hits.is_empty(),
            "rest state must not expose remove hit region"
        );
        assert!(rest_out.a11y.is_some());
        assert!(rest_out.sub_a11y.is_empty());

        let hovered_state = RecentAssetCardState {
            card: ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            remove_button: ControlState::default(),
        };
        let hovered_out = emit_recent_asset_card(100, &desc, hovered_state);
        assert_eq!(
            hovered_out.sub_hits.len(),
            1,
            "hover state should expose remove corner badge"
        );
        assert_eq!(
            hovered_out.sub_hits[0].node,
            recent_asset_card_remove_node(100)
        );
        assert!(hovered_out.sub_hits[0].z > hovered_out.hit.as_ref().unwrap().z);
        assert_eq!(hovered_out.sub_a11y.len(), 1);

        let focused_state = RecentAssetCardState {
            card: ControlState {
                focused: true,
                ..ControlState::default()
            },
            remove_button: ControlState::default(),
        };
        let focused_out = emit_recent_asset_card(100, &desc, focused_state);
        assert_eq!(
            focused_out.sub_hits.len(),
            1,
            "focused card should also expose remove badge"
        );
    }

    #[test]
    fn selected_card_emits_accent_border_and_a11y_selected() {
        let desc = RecentAssetCardDesc::new(Rect::ZERO, "hero.png").with_selected(true);
        let out = emit_recent_asset_card(200, &desc, RecentAssetCardState::default());
        let card_prim = &out.primitives[0];
        assert_eq!(
            card_prim.border_token_or_tex,
            u32::from(Token::ACCENT.raw())
        );
        assert!(card_prim.border_width > 0);
        assert!(out.a11y.as_ref().unwrap().selected);
    }

    #[test]
    fn resolved_thumbnail_emits_image_primitive_with_uv_payload() {
        let resolved = ResolvedImage {
            layer: 7,
            uv: Rect::new(0.0, 0.0, 1.0, 1.0),
            size: Vec2::new(1920.0, 1080.0),
            rotate_ccw90: false,
        };
        let desc = RecentAssetCardDesc::new(Rect::ZERO, "landscape.jpg")
            .with_resolved_thumbnail(Some(resolved));
        let out = emit_recent_asset_card(300, &desc, RecentAssetCardState::default());
        assert!(
            out.primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image && p.border_token_or_tex == 7),
            "ready card with resolved thumbnail must emit PrimType::Image"
        );
        assert!(!out.payloads.is_empty());
    }

    #[test]
    fn missing_status_emits_dashed_outline_warning_icon_and_badge() {
        let desc = RecentAssetCardDesc::new(Rect::ZERO, "gone.png")
            .with_tooltip_path("/missing/gone.png")
            .with_status(RecentAssetStatus::Missing)
            .with_missing_badge_label("Missing");
        let out = emit_recent_asset_card(400, &desc, RecentAssetCardState::default());
        assert!(
            out.primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Curve),
            "missing placeholder should emit dashed border curves"
        );
        assert!(
            out.icons.iter().any(|i| matches!(
                &i.source,
                unbound_icons::IconSource::Fluent {
                    icon: FluentIcon::Warning,
                    ..
                }
            )),
            "missing placeholder should emit monochrome FluentIcon::Warning"
        );
        let a11y_desc = &out.a11y.as_ref().unwrap().description;
        assert!(a11y_desc.contains("/missing/gone.png") && a11y_desc.contains("Missing"));
    }

    #[test]
    fn thumbnail_card_alias_and_remove_node_override_work() {
        let desc: ThumbnailCardDesc = RecentAssetCardDesc::new(Rect::ZERO, "alias.png")
            .with_remove_node(9999)
            .with_show_remove_on_hover(false);
        assert_eq!(desc.effective_remove_node(123), 9999);
        let out = emit_recent_asset_card(123, &desc, RecentAssetCardState::default());
        assert_eq!(out.sub_hits.len(), 1);
        assert_eq!(out.sub_hits[0].node, 9999);
    }
}
