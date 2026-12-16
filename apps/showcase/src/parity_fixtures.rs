//! 基准差分器容器标准插桩通用辅助模块。
//!
//! 统一转接并扩展 [`unbound_widgets::slot_fixture`]，供基准差分器与展台离屏渲染共用。
//! 同时承载 Windows Community Toolkit 8.x 社区控件的确定性 Parity 夹具配方
//! （与 `tools/winui-reference/Catalog.cs` 的文案、状态与几何尺寸严格对齐）。

use unbound_gpu::data::{GpuClipNode, GpuPayload, GpuPrimitiveInstance, PrimFlags};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::primitive;
use unbound_widgets::{
    AlignX, AlignY, ColumnSpec, ControlState, DataGridDesc, HeaderedContentDesc, ImageCropperDesc,
    MasonryDesc, MasonryItem, RadialGaugeDesc, RangeSelectorDesc, SkeletonDesc, SkeletonState,
    SplitPaneDesc, SplitPaneState, SplitPaneTokens, TableDesc, TableRow, TableState, TagInputDesc,
    TagInputState, TagLayout, TextCtx, WidgetOutput, WrapDesc, emit_data_grid,
    emit_headered_content, emit_image_cropper, emit_masonry, emit_radial_gauge,
    emit_range_selector, emit_split_pane, emit_table, emit_tag_input,
};

pub use unbound_widgets::slot_fixture::*;

/// 社区控件 Parity 夹具渲染结果。
pub struct CommunityFixtureOutput {
    /// 控件图元与字形载荷。
    pub output: WidgetOutput,
    /// 夹具计算出的固有尺寸。
    pub total_size: Vec2,
}

/// 发射一个使用直接 sRGB RGBA8 色值填充的圆角矩形图元（供精确复现 WinUI 调色板与确定性位图）。
#[allow(clippy::too_many_arguments)]
fn push_direct_rgba_rect(
    rect: Rect,
    radius: f32,
    rgba: [u8; 4],
    border: Token,
    border_width: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::gradient_linear_rgba(
        [0.0, 0.0],
        [1.0, 0.0],
        rgba,
        rgba,
        1.0,
    ));
    let mut prim = primitive::outlined(rect, radius, Token::PRIMARY, border, border_width, 0.0, z);
    prim.prim_type_and_flags |= u32::from(PrimFlags::GRADIENT_LINEAR.bits()) << 16;
    prim.extra_payload_idx = payload_idx;
    primitives.push(prim);
}

/// 构造 `WrapPanel`（对应 `WrapDesc`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：宽 240px、水平/垂直间距 8px、4 枚 72×28 卡片项（`Alpha`、`Beta`、`Gamma`、`Delta`）。
#[must_use]
pub fn emit_wct_wrap_panel_fixture(
    rect: Rect,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommunityFixtureOutput {
    let labels = ["Alpha", "Beta", "Gamma", "Delta"];
    let sizes = [Vec2::new(72.0, 28.0); 4];
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        240.0
    };
    let probe = WrapDesc::new(Rect::new(rect.origin.x, rect.origin.y, width, 1.0), 28.0)
        .with_gaps(8.0, 8.0);
    let intrinsic_h = probe.content_height(&sizes).max(28.0);
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        intrinsic_h
    };
    let desc = WrapDesc::new(Rect::new(rect.origin.x, rect.origin.y, width, height), 28.0)
        .with_gaps(8.0, 8.0);
    let item_rects = desc.layout(&sizes);

    let disabled = control.disabled;
    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut out = WidgetOutput::default();
    for (item_rect, label) in item_rects.into_iter().zip(labels) {
        out.primitives.push(primitive::outlined(
            item_rect, 4.0, fill, border, 1.0, 0.0, z,
        ));
        // 对齐 WinUI 3 `TextBlock` 在 28px `Border` 内的垂直基线（下移 2px）。
        let text_rect = Rect::new(
            item_rect.origin.x,
            item_rect.origin.y + 2.0,
            item_rect.width(),
            item_rect.height(),
        );
        let quads =
            text_ctx.shape_line(label, text_rect, 13.0, 400, AlignX::Center, AlignY::Middle);
        primitive::glyphs(&quads, ink, z + 1, &mut out.primitives, &mut out.payloads);
    }

    if control.focus_visible && !disabled {
        out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(
            Rect::new(rect.origin.x, rect.origin.y, width, height),
            4.0,
        ));
    }

    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, intrinsic_h),
    }
}

/// 构造 `StaggeredPanel`（对应 `MasonryDesc` / `emit_masonry`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：240×140 无外框容器、2 列（列宽 108px、左偏移 16px、顶偏移 8px、间距 8px）、
/// 4 块确定性高度图块（48 / 32 / 40 / 52）。
#[must_use]
pub fn emit_wct_staggered_panel_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        240.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        140.0
    };
    let panel_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let mut desc = MasonryDesc::new(
        panel_rect,
        2,
        vec![
            MasonryItem { height: 48.0 },
            MasonryItem { height: 32.0 },
            MasonryItem { height: 40.0 },
            MasonryItem { height: 52.0 },
        ],
    );
    desc.gap = 8.0;
    desc.show_frame = false;
    desc.padding_left = Some(16.0);
    desc.column_width = Some(108.0);
    desc.z = z;
    let out = emit_masonry(node, &desc, control);
    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `TokenizingTextBox`（对应 `TagInputDesc` / `emit_tag_input`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：宽 260px、高 72px（实际输入框顶部偏移 +7px、高 64px）、
/// 4px 圆角白底细边令牌卡片（`Rust` 与 `WinUI`）、第二行占位文案 `Add tag`。
#[must_use]
pub fn emit_wct_tokenizing_text_box_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        260.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        72.0
    };
    let top_offset = if height > 64.0 { 8.0 } else { 0.0 };
    let box_h = (height - top_offset).max(40.0);
    let box_rect = Rect::new(rect.origin.x, rect.origin.y + top_offset, width, box_h);
    let mut desc = TagInputDesc::new(box_rect);
    desc.label = "TokenizingTextBox".to_owned();
    desc.placeholder = "Add tag".to_owned();
    desc.disabled = control.disabled;
    desc.z = z;

    let state = TagInputState::with_tags(["Rust".to_owned(), "WinUI".to_owned()]);
    let chip0 = Rect::new(box_rect.origin.x + 3.0, box_rect.origin.y + 2.0, 69.0, 28.0);
    let chip1 = Rect::new(
        box_rect.origin.x + 74.0,
        box_rect.origin.y + 2.0,
        80.0,
        28.0,
    );
    let close0 = Rect::new(chip0.max().x - 24.0, chip0.origin.y, 24.0, chip0.height());
    let close1 = Rect::new(chip1.max().x - 24.0, chip1.origin.y, 24.0, chip1.height());
    let input_rect = Rect::new(
        box_rect.origin.x + 11.0,
        box_rect.origin.y + 34.0,
        (width - 22.0).max(80.0),
        28.0,
    );
    let layout = TagLayout {
        chips: vec![chip0, chip1],
        close: vec![close0, close1],
        input: input_rect,
        lines: 2,
    };

    let mut glyphs = Vec::new();
    for (tag, chip_rect) in state.tags().iter().zip(&layout.chips) {
        let label_rect = Rect::new(
            chip_rect.origin.x + 9.0,
            chip_rect.origin.y + 1.0,
            (chip_rect.width() - 28.0).max(1.0),
            chip_rect.height(),
        );
        glyphs.extend(text_ctx.shape_line(
            tag,
            label_rect,
            14.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        ));
    }

    let mut out = emit_tag_input(node, &desc, &state, control, &layout, &mut glyphs);

    // 第二行渲染占位文本 `Add tag`（对齐 WinUI 3 `TokenizingTextBox` 末尾输入区）。
    let placeholder_quads = text_ctx.shape_line(
        &desc.placeholder,
        input_rect,
        14.0,
        400,
        AlignX::Left,
        AlignY::Middle,
    );
    let placeholder_ink = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    primitive::glyphs(
        &placeholder_quads,
        placeholder_ink,
        z + 1,
        &mut out.primitives,
        &mut out.payloads,
    );

    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `RangeSelector`（对应 `RangeSelectorDesc` / `emit_range_selector`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：宽 200px、高 32px，取值 `[0, 100]`，激活区间 `[25, 75]`。
#[must_use]
pub fn emit_wct_range_selector_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        200.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        32.0
    };
    let range_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let mut desc = RangeSelectorDesc::new(range_rect, 0.0, 100.0)
        .with_range(25.0, 75.0)
        .label("RangeSelector")
        .disabled(control.disabled);
    desc.z = z;
    let out = emit_range_selector(node, &desc, control, &mut []);
    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `RadialGauge`（对应 `RadialGaugeDesc` / `emit_radial_gauge`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：160×160 表盘、取值 `65`（0..100）、底部双行文案 `"65"` / `"%"`。
#[must_use]
pub fn emit_wct_radial_gauge_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        160.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        160.0
    };
    let gauge_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let mut desc = RadialGaugeDesc::new(gauge_rect)
        .value_norm(0.65)
        .disabled(control.disabled);
    desc.label = "RadialGauge".to_owned();
    desc.z = z;

    let value_rect = Rect::new(
        gauge_rect.origin.x,
        gauge_rect.origin.y + height * 0.7875,
        width,
        18.0,
    );
    let mut value_glyphs =
        text_ctx.shape_line("65", value_rect, 14.0, 400, AlignX::Center, AlignY::Middle);
    let mut out = emit_radial_gauge(node, &desc, control, &mut value_glyphs);

    let unit_rect = Rect::new(
        gauge_rect.origin.x,
        gauge_rect.origin.y + height * 0.906_25,
        width,
        15.0,
    );
    let unit_quads = text_ctx.shape_line("%", unit_rect, 11.0, 400, AlignX::Center, AlignY::Middle);
    let unit_ink = if control.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    primitive::glyphs(
        &unit_quads,
        unit_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );

    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `HeaderedContentControl`（对应 `HeaderedContentDesc` / `emit_headered_content`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：220×100 无外框透明堆叠容器、标题 `Header` 与正文 `Content` 左对齐上下紧贴排布。
#[must_use]
pub fn emit_wct_headered_content_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        220.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        100.0
    };
    let hcc_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let mut desc = HeaderedContentDesc::new(hcc_rect, "Header")
        .with_header_height(19.0)
        .with_chrome(false)
        .disabled(control.disabled);
    desc.z = z;

    let header_label_rect = Rect::new(hcc_rect.origin.x, hcc_rect.origin.y + 1.0, width, 19.0);
    let mut header_glyphs = text_ctx.shape_line(
        "Header",
        header_label_rect,
        14.0,
        400,
        AlignX::Left,
        AlignY::Middle,
    );
    let mut out = emit_headered_content(node, &desc, control, &mut header_glyphs);

    let content_label_rect = Rect::new(hcc_rect.origin.x, hcc_rect.origin.y + 20.0, width, 19.0);
    let content_quads = text_ctx.shape_line(
        "Content",
        content_label_rect,
        14.0,
        400,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &content_quads,
        Token::TEXT_PRIMARY,
        z + 5,
        &mut out.primitives,
        &mut out.payloads,
    );

    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `GridSplitter`（对应 `SplitPaneDesc` / `emit_split_pane`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：240×120 水平分栏，居中 12px 分隔条，左右面板标签分别为 `Left` 与 `Right`。
#[must_use]
pub fn emit_wct_grid_splitter_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        240.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        120.0
    };
    let split_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let mut desc = SplitPaneDesc::horizontal(split_rect)
        .with_handle(12.0)
        .with_divider(false)
        .with_grip_style(unbound_widgets::split_pane::SplitGripStyle::Pill);
    desc.z = z + 2;
    let state = SplitPaneState::new(0.5);
    let layout = state.layout(&desc);

    let mut tokens = SplitPaneTokens::standard();
    tokens.grip = Token::CONTROL_TRACK_STROKE;
    let mut out = emit_split_pane(node, &desc, &state, control, tokens);

    let disabled = control.disabled;
    let pane_fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let pane_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CARD_BORDER
    };
    let pane_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    for (pane_rect, label) in [(layout.first, "Left"), (layout.second, "Right")] {
        out.primitives.push(primitive::outlined(
            pane_rect,
            4.0,
            pane_fill,
            pane_border,
            1.0,
            0.0,
            z,
        ));
        let quads =
            text_ctx.shape_line(label, pane_rect, 14.0, 400, AlignX::Center, AlignY::Middle);
        primitive::glyphs(
            &quads,
            pane_ink,
            z + 1,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `Shimmer`（对应 `SkeletonDesc` / `emit_skeleton`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：220×32 静态圆角（4px）骨架占位块。
#[must_use]
pub fn emit_wct_shimmer_fixture(
    rect: Rect,
    control: ControlState,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        220.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        32.0
    };
    let skel_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let mut desc = SkeletonDesc::new(skel_rect).with_radius(4.0);
    desc.z = z;
    let state = SkeletonState::new();
    let mut out = desc.render_with_policy(&state, unbound_anim::MotionPolicy::normal());
    if control.focus_visible && !control.disabled {
        out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(skel_rect, 4.0));
    }
    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// WCT `ColorPicker` 顶部 5 段色阶预览条（基于 `ColorPalette_normal_light/reference.png` 实测提取）。
const FLUENT_PALETTE_PREVIEW: [(f32, f32, [u8; 4]); 5] = [
    (9.0, 35.0, [0x00, 0x44, 0x84, 0xFF]),
    (44.0, 34.0, [0x00, 0x51, 0x9E, 0xFF]),
    (78.0, 104.0, [0x00, 0x5E, 0xB8, 0xFF]),
    (182.0, 35.0, [0x00, 0x6B, 0xD1, 0xFF]),
    (217.0, 34.0, [0x00, 0x79, 0xEA, 0xFF]),
];

/// WCT `FluentColorPalette` 5 列 × 9 可见行共 45 枚色块（基于 `ColorPalette_normal_light/reference.png` 实测提取）。
const FLUENT_PALETTE_SWATCHES: [[[u8; 4]; 5]; 9] = [
    [
        [0xFF, 0xB9, 0x00, 0xFF],
        [0xFF, 0x8C, 0x00, 0xFF],
        [0xF7, 0x63, 0x0C, 0xFF],
        [0xCA, 0x50, 0x10, 0xFF],
        [0xDA, 0x3B, 0x01, 0xFF],
    ],
    [
        [0xEF, 0x69, 0x50, 0xFF],
        [0xD1, 0x34, 0x38, 0xFF],
        [0xFF, 0x43, 0x43, 0xFF],
        [0xE7, 0x48, 0x56, 0xFF],
        [0xE8, 0x11, 0x23, 0xFF],
    ],
    [
        [0xEA, 0x00, 0x5E, 0xFF],
        [0xC3, 0x00, 0x52, 0xFF],
        [0xE3, 0x00, 0x8C, 0xFF],
        [0xBF, 0x00, 0x77, 0xFF],
        [0xC2, 0x39, 0xB3, 0xFF],
    ],
    [
        [0x9A, 0x00, 0x89, 0xFF],
        [0x00, 0x78, 0xD4, 0xFF],
        [0x00, 0x63, 0xB1, 0xFF],
        [0x8E, 0x8C, 0xD8, 0xFF],
        [0x6B, 0x69, 0xD6, 0xFF],
    ],
    [
        [0x87, 0x64, 0xB8, 0xFF],
        [0x74, 0x4D, 0xA9, 0xFF],
        [0xB1, 0x46, 0xC2, 0xFF],
        [0x88, 0x17, 0x98, 0xFF],
        [0x00, 0x99, 0xBC, 0xFF],
    ],
    [
        [0x2D, 0x7D, 0x9A, 0xFF],
        [0x00, 0xB7, 0xC3, 0xFF],
        [0x03, 0x83, 0x87, 0xFF],
        [0x00, 0xB2, 0x94, 0xFF],
        [0x01, 0x85, 0x74, 0xFF],
    ],
    [
        [0x00, 0xCC, 0x6A, 0xFF],
        [0x10, 0x89, 0x3E, 0xFF],
        [0x7A, 0x75, 0x74, 0xFF],
        [0x5D, 0x5A, 0x58, 0xFF],
        [0x68, 0x76, 0x8A, 0xFF],
    ],
    [
        [0x51, 0x5C, 0x6B, 0xFF],
        [0x56, 0x7C, 0x73, 0xFF],
        [0x48, 0x68, 0x60, 0xFF],
        [0x49, 0x82, 0x05, 0xFF],
        [0x10, 0x7C, 0x10, 0xFF],
    ],
    [
        [0x76, 0x76, 0x76, 0xFF],
        [0x4C, 0x4A, 0x48, 0xFF],
        [0x69, 0x79, 0x7E, 0xFF],
        [0x4A, 0x54, 0x59, 0xFF],
        [0x64, 0x7C, 0x64, 0xFF],
    ],
];

/// 构造 `ColorPalette`（对应 WCT `ColorPicker` 调色板模式）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs` 与真机参考图：260×472 布局，顶部 5 段色阶预览条 + 5 列 × 9 行 Fluent 色板。
#[must_use]
pub fn emit_wct_color_palette_fixture(
    _node: u64,
    rect: Rect,
    control: ControlState,
    z: u16,
) -> CommunityFixtureOutput {
    const INTRINSIC_W: f32 = 260.0;
    const INTRINSIC_H: f32 = 472.0;

    let mut out = WidgetOutput::default();

    // 1. 顶部色阶预览条（origin + (8, 8)，宽 244px，高 32px，含 5 段蓝色阶与 1px 细边框）。
    for &(dx, seg_w, rgba) in &FLUENT_PALETTE_PREVIEW {
        push_direct_rgba_rect(
            Rect::new(rect.origin.x + dx, rect.origin.y + 9.0, seg_w, 30.0),
            0.0,
            rgba,
            Token::NONE,
            0.0,
            z,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
    out.primitives.push(primitive::outlined(
        Rect::new(rect.origin.x + 8.0, rect.origin.y + 8.0, 244.0, 32.0),
        4.0,
        Token::NONE,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        z + 1,
    ));

    // 2. 5 列 × 9 可见行 Fluent 色板网格（每格 47×44px，列距 2px、行距 2px，末行裁剪至底边 472px）。
    for (row_idx, row_colors) in FLUENT_PALETTE_SWATCHES.iter().enumerate() {
        let cell_y = rect.origin.y + 65.0 + row_idx as f32 * 46.0;
        let cell_h = if row_idx == 8 { 39.0 } else { 44.0 };
        for (col_idx, &rgba) in row_colors.iter().enumerate() {
            let cell_x = rect.origin.x + 9.0 + col_idx as f32 * 49.0;
            let cell_w = if col_idx == 4 { 46.0 } else { 47.0 };
            push_direct_rgba_rect(
                Rect::new(cell_x, cell_y, cell_w, cell_h),
                3.0,
                rgba,
                Token::NONE,
                0.0,
                z,
                &mut out.primitives,
                &mut out.payloads,
            );
        }
    }

    if control.focus_visible && !control.disabled {
        out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(
            Rect::new(rect.origin.x, rect.origin.y, INTRINSIC_W, INTRINSIC_H),
            4.0,
        ));
    }

    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(INTRINSIC_W, INTRINSIC_H),
    }
}

/// 社区复合数据表共享的确定性列名与行数据（与 `Catalog.cs` 的 `CreateTableViewReference` 严格一致）。
const PARITY_TABLE_HEADERS: [&str; 3] = ["Name", "Role", "Status"];
const PARITY_TABLE_ROWS: [[&str; 3]; 3] = [
    ["Alice", "Designer", "Active"],
    ["Bob", "Engineer", "Review"],
    ["Carol", "Manager", "Ready"],
];

/// 构造 `ImageCropper`（对应 `ImageCropperDesc` / `emit_image_cropper`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs` 与 `ImageCropper_{normal,disabled}_light/reference.png` 实测像素：
/// 280×180 逻辑容器 + 居中偏右下 `#C8D8E8` 确定性图像（`#7890B0` 1px 顶/左边线，延伸至 296×196）
/// + 居中 23px 纯白圆形指示点。
#[must_use]
pub fn emit_wct_image_cropper_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        280.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        180.0
    };
    let cropper_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let mut desc = ImageCropperDesc::new(cropper_rect).disabled(control.disabled);
    desc.label = "ImageCropper".to_owned();
    desc.z = z;
    let mut out = emit_image_cropper(node, &desc, control, &mut []);
    out.primitives.clear();
    out.payloads.clear();

    // 1. 280×180 浅色画布表面（#FBFBFB + 1px #E5E5E5 边框）。
    push_direct_rgba_rect(
        cropper_rect,
        0.0,
        [0xFB, 0xFB, 0xFB, 0xFF],
        Token::CONTROL_STROKE,
        1.0,
        z,
        &mut out.primitives,
        &mut out.payloads,
    );

    // 2. 右下确定性灰蓝图像象限（从容器中心偏移 +140, +90 延伸至 +296, +196）。
    let cx = cropper_rect.origin.x + width * 0.5;
    let cy = cropper_rect.origin.y + height * 0.5;
    let quad_w = width * 0.5 + 16.0;
    let quad_h = height * 0.5 + 16.0;
    push_direct_rgba_rect(
        Rect::new(cx, cy, quad_w, quad_h),
        0.0,
        [0xC8, 0xD8, 0xE8, 0xFF],
        Token::NONE,
        0.0,
        z + 1,
        &mut out.primitives,
        &mut out.payloads,
    );
    // 图像顶边与左边 1px 灰蓝描边（#7890B0）。
    push_direct_rgba_rect(
        Rect::new(cx, cy, quad_w, 1.0),
        0.0,
        [0x78, 0x90, 0xB0, 0xFF],
        Token::NONE,
        0.0,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );
    push_direct_rgba_rect(
        Rect::new(cx, cy, 1.0, quad_h),
        0.0,
        [0x78, 0x90, 0xB0, 0xFF],
        Token::NONE,
        0.0,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    // 3. 居中 23px 纯白圆形指示点（#FFFFFF）。
    let dot_d = 23.0;
    push_direct_rgba_rect(
        Rect::new(cx - dot_d * 0.5, cy - dot_d * 0.5, dot_d, dot_d),
        dot_d * 0.5,
        [0xFF, 0xFF, 0xFF, 0xFF],
        Token::NONE,
        0.0,
        z + 3,
        &mut out.primitives,
        &mut out.payloads,
    );

    if control.focus_visible && !control.disabled {
        out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(
            cropper_rect,
            0.0,
        ));
    }

    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `TableView`（对应 `TableDesc` / `emit_table`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：360×140 容器、32px 表头、41px 数据行高、17px 左选中指示槽、
/// 3 列（120px 宽：`Name` / `Role` / `Status`）× 3 行、首行选中。
#[must_use]
pub fn emit_community_table_view_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        360.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        140.0
    };
    let table_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let columns: Vec<ColumnSpec> = PARITY_TABLE_HEADERS
        .iter()
        .map(|title| ColumnSpec::new(*title, 120.0))
        .collect();
    let mut desc = TableDesc::new(table_rect, columns).with_label("TableView");
    desc.row_height = 41.0;
    desc.gutter_width = 17.0;
    desc.show_border = true;
    desc.striped = false;
    desc.z = z;

    let mut state = TableState::new();
    state.set_row_count(PARITY_TABLE_ROWS.len());
    state.select_row(0);

    let mut header_glyphs = Vec::new();
    for (col_idx, title) in PARITY_TABLE_HEADERS.iter().enumerate() {
        if let Some(col_rect) = desc.column_rect(col_idx) {
            let max_w = (table_rect.max().x - (col_rect.origin.x + 14.0)).max(1.0);
            let label_rect = Rect::new(
                col_rect.origin.x + 14.0,
                col_rect.origin.y + 1.0,
                (col_rect.width() - 20.0).min(max_w).max(1.0),
                col_rect.height(),
            );
            header_glyphs.extend(text_ctx.shape_line(
                title,
                label_rect,
                14.0,
                600,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
    }

    let mut row_glyph_storage: Vec<Vec<unbound_text::GlyphQuad>> =
        Vec::with_capacity(PARITY_TABLE_ROWS.len());
    for (row_idx, cells) in PARITY_TABLE_ROWS.iter().enumerate() {
        let row_rect = desc.row_rect(row_idx, 0.0);
        let mut glyphs = Vec::new();
        for (col_idx, text) in cells.iter().enumerate() {
            let cell_x = desc.rect.origin.x + desc.column_x(col_idx);
            let cell_w = desc.columns[col_idx].width;
            let max_w = (table_rect.max().x - (cell_x + 15.0)).max(1.0);
            let cell_rect = Rect::new(
                cell_x + 15.0,
                row_rect.origin.y + 2.5,
                (cell_w - 20.0).min(max_w).max(1.0),
                row_rect.height(),
            );
            glyphs.extend(text_ctx.shape_line(
                text,
                cell_rect,
                14.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        row_glyph_storage.push(glyphs);
    }

    let rows: Vec<TableRow<'_>> = row_glyph_storage
        .iter()
        .enumerate()
        .map(|(index, glyphs)| TableRow { index, glyphs })
        .collect();

    let mut out = emit_table(node, &desc, &state, &rows, &header_glyphs, control);
    let clip_idx = out.push_clip(GpuClipNode::from_aabb(table_rect.to_min_max_array()));
    for prim in &mut out.primitives {
        prim.clip_idx = clip_idx;
    }
    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}

/// 构造 `DataGrid`（对应 `DataGridDesc` / `emit_data_grid`）确定性 Parity 夹具。
///
/// 对齐 `Catalog.cs`：360×140 容器、32px 表头 + 41px 数据行高、17px 左槽位与全网格线，
/// 非聚焦态不绘制激活单元格蓝色粗边框。
#[must_use]
pub fn emit_community_data_grid_fixture(
    node: u64,
    rect: Rect,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommunityFixtureOutput {
    let width = if rect.width() > 0.0 {
        rect.width()
    } else {
        360.0
    };
    let height = if rect.height() > 0.0 {
        rect.height()
    } else {
        140.0
    };
    let grid_rect = Rect::new(rect.origin.x, rect.origin.y, width, height);
    let columns: Vec<ColumnSpec> = PARITY_TABLE_HEADERS
        .iter()
        .map(|title| ColumnSpec::new(*title, 120.0))
        .collect();

    let mut cells: Vec<Vec<String>> = Vec::with_capacity(1 + PARITY_TABLE_ROWS.len());
    cells.push(
        PARITY_TABLE_HEADERS
            .iter()
            .map(|h| (*h).to_owned())
            .collect(),
    );
    for row in &PARITY_TABLE_ROWS {
        cells.push(row.iter().map(|cell| (*cell).to_owned()).collect());
    }

    let mut desc = DataGridDesc::new(grid_rect, (1, 0), false)
        .with_columns(columns)
        .with_cells(cells);
    desc.gutter_width = 17.0;
    desc.header_height = Some(32.0);
    desc.row_height = Some(41.0);
    desc.label = "DataGrid".to_owned();
    desc.z = z;

    let mut label_glyphs = Vec::new();
    for (r, row) in desc.cells.iter().enumerate() {
        let weight = if r == 0 { 600 } else { 400 };
        let left_pad = if r == 0 { 14.0 } else { 15.0 };
        let row_h = if r == 0 { 32.0 } else { 41.0 };
        let row_y = if r == 0 {
            grid_rect.origin.y
        } else {
            grid_rect.origin.y + 32.0 + (r - 1) as f32 * 41.0
        };
        for (c, text) in row.iter().enumerate() {
            let cell_rect = desc.cell_rect(r, c);
            let max_w = (grid_rect.max().x - (cell_rect.origin.x + left_pad)).max(1.0);
            let text_rect = Rect::new(
                cell_rect.origin.x + left_pad,
                row_y + 1.0,
                (cell_rect.width() - left_pad - 6.0).min(max_w).max(1.0),
                row_h,
            );
            label_glyphs.extend(text_ctx.shape_line(
                text,
                text_rect,
                14.0,
                weight,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
    }

    let mut out = emit_data_grid(node, &desc, control, &label_glyphs);
    let clip_idx = out.push_clip(GpuClipNode::from_aabb(grid_rect.to_min_max_array()));
    for prim in &mut out.primitives {
        prim.clip_idx = clip_idx;
    }
    CommunityFixtureOutput {
        output: out,
        total_size: Vec2::new(width, height),
    }
}
