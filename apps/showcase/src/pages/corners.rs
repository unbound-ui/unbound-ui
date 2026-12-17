//! 设计指南：统一超椭圆圆角系统专题页（`PageId::Corners`，ADR-0094）。
//! lang-allow: Showcase 圆角系统专题页内置中英双语文案

use accesskit::Role;
use unbound_math::{
    CORNER_N_BEVEL, CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND, CORNER_N_XIAOMI, Rect,
    canonicalize_corner_n, corner_n_to_css_k, encode_corner_n_u6,
};
use unbound_theme::{
    CornerContext, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings, WindowCornerTier,
};

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};

/// 控件联动墙中「应用到全局外观」交互按钮的稳定部件编号。
pub const PART_APPLY_GLOBAL: u16 = 1;

/// 圆角系统专题页静态元数据。
pub const CORNERS_INFO: PageInfo = PageInfo {
    title: "Corner system",
    short: "Corner system",
    description: "Unified superellipse corner system across GPU shaders, CPU hit-testing, semantic roles, and Win11 DWM windows — from sharp edges and CSS n=2 arcs to Xiaomi Alive (n=3) and iOS Squircle (n=4.5).",
    crates: &[
        "unbound-math",
        "unbound-theme",
        "unbound-gpu",
        "unbound-input",
    ],
    keywords: "corner radius superellipse squircle xiaomi alive ios bevel sharp continuous curvature g2 dwm",
};

/// 圆角系统专题页全部 3 个交互实验卡片定义。
pub const CORNERS_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Superellipse math & Xiaomi Alive n=3 lab",
        "Compare standard CSS n=2 circular arcs against Bevel (n=1), Xiaomi Alive (n=3), iOS Squircle (n=4.5), and continuous superellipses with live 6-bit GPU codec readouts.",
        &["unbound-math", "unbound-gpu", "uber.frag"],
        r#"let n = canonicalize_corner_n(CORNER_N_XIAOMI); // 3.0
let k = corner_n_to_css_k(n);                     // log2(3) ≈ 1.585
let code = encode_corner_n_u6(n);                 // exact preset code 2
canvas.rect_with_corner_n(rect, 36.0, n, fill, border, 1.0, 0.0);"#,
        "Interactive superellipse lab with a large Alive-inspired specimen, optional CSS n=2 reference outline, mathematical readout panel, and five side-by-side curvature swatches.",
        &[
            KnobSpec::segmented(
                "Preset",
                &[
                    "Sharp",
                    "Bevel",
                    "CSS n=2",
                    "Xiaomi n=3",
                    "iOS n=4.5",
                    "Custom",
                ],
                3,
            ),
            KnobSpec::slider("Exponent n", 1.0, 10.0, 0.1, 3.0, ""),
            KnobSpec::slider("Corner radius", 0.0, 64.0, 2.0, 36.0, "px"),
            KnobSpec::toggle("CSS n=2 overlay", true),
        ],
        DemoKind::CornerSuperellipseLab,
    )
    .with_height(316.0),
    ExampleDef::new(
        "Global component wall & one-click apply",
        "Preview semantic CornerRole resolution across cards, buttons, inputs, focus rings, and CORNER_EXEMPT circular controls, then apply directly to the live Showcase window.",
        &["unbound-theme", "unbound-widgets", "unbound-app"],
        r#"let settings = CornerSettings {
    preset: CornerPreset::XiaomiAlive,
    radius_scale: CornerRadiusScale::Standard,
    custom_n: CORNER_N_XIAOMI,
};
ctx.set_corner_settings(settings); // syncs GPU primitives + Win11 DWM tier"#,
        "Live component preview wall with semantic controls, CORNER_EXEMPT radio/switch indicators, and an interactive button that applies the chosen corner settings globally.",
        &[
            KnobSpec::segmented("Preset", &["Sharp", "CSS n=2", "Xiaomi n=3", "iOS n=4.5"], 2),
            KnobSpec::segmented(
                "Radius scale",
                &["None", "Compact", "Standard", "Generous"],
                2,
            ),
        ],
        DemoKind::CornerComponentWall,
    )
    .with_height(312.0),
    ExampleDef::new(
        "Thick stroke, shadow & superellipse clip inspector",
        "Magnified three-up fidelity check: gradient-normalized thick borders, far-field clamped isotropic shadows, and pixel-tight superellipse rounded clipping.",
        &["unbound-gpu", "common.glsl", "uber.frag"],
        r#"canvas.begin_clip_rounded_with_corner_n(box_rect, radius, corner_n);
// child strips clipped by 80B GpuClipNode slot corner_n
canvas.end_clip();
canvas.stroke_with_corner_n(box_rect, radius, corner_n, border, 2.0);"#,
        "Three side-by-side magnified inspection tiles verifying thick superellipse border uniformity, isotropic shadow falloff, and rounded clip boundary alignment.",
        &[
            KnobSpec::slider("Curvature n", 1.0, 8.0, 0.1, 4.5, ""),
            KnobSpec::slider("Border Width", 1.0, 12.0, 1.0, 6.0, "px"),
            KnobSpec::slider("Shadow blur", 0.0, 32.0, 2.0, 18.0, "px"),
        ],
        DemoKind::CornerFidelityLab,
    )
    .with_height(296.0),
];

/// 根据控件联动墙（卡片 1）的两个分段旋钮索引构造 [`CornerSettings`]。
#[must_use]
pub fn wall_settings_from_knobs(
    preset_idx: usize,
    scale_idx: usize,
    custom_n: f32,
) -> CornerSettings {
    let preset = match preset_idx {
        0 => CornerPreset::Sharp,
        1 => CornerPreset::CssRound,
        2 => CornerPreset::XiaomiAlive,
        _ => CornerPreset::IosSquircle,
    };
    let radius_scale = match scale_idx {
        0 => CornerRadiusScale::None,
        1 => CornerRadiusScale::Compact,
        2 => CornerRadiusScale::Standard,
        _ => CornerRadiusScale::Generous,
    };
    CornerSettings {
        preset,
        radius_scale,
        custom_n,
    }
}

/// 返回超椭圆曲率对应的几何连续性级别标签。
fn continuity_label(is_sharp: bool, n: f32, is_zh: bool) -> &'static str {
    if is_sharp {
        if is_zh {
            "Sharp（直角折点）"
        } else {
            "Sharp (90 deg corner)"
        }
    } else if (n - CORNER_N_BEVEL).abs() < 0.05 {
        if is_zh {
            "G0 切角（Bevel）"
        } else {
            "G0 (Bevel chamfer)"
        }
    } else if (n - CORNER_N_ROUND).abs() < 0.05 {
        if is_zh {
            "G1 切线连续（CSS 圆弧）"
        } else {
            "G1 (Circular arc)"
        }
    } else if n > CORNER_N_ROUND + 0.05 {
        if is_zh {
            "G2 连续曲率（平滑过渡）"
        } else {
            "G2 (Continuous curvature)"
        }
    } else if is_zh {
        "G1 亚圆弧超椭圆"
    } else {
        "G1 (Sub-circular)"
    }
}

/// 返回 6-bit 编码所属分类说明（精确预设槽 `0..=3` 或对数刻度槽 `4..=63`）。
fn codec_slot_desc(code: u8, is_zh: bool) -> &'static str {
    match code {
        0 => {
            if is_zh {
                "精确预设槽 · CSS n=2"
            } else {
                "exact preset · CSS n=2"
            }
        }
        1 => {
            if is_zh {
                "精确预设槽 · Bevel n=1"
            } else {
                "exact preset · Bevel n=1"
            }
        }
        2 => {
            if is_zh {
                "精确预设槽 · Xiaomi n=3"
            } else {
                "exact preset · Xiaomi n=3"
            }
        }
        3 => {
            if is_zh {
                "精确预设槽 · iOS n=4.5"
            } else {
                "exact preset · iOS n=4.5"
            }
        }
        _ => {
            if is_zh {
                "60 档对数刻度槽"
            } else {
                "60-step log slot"
            }
        }
    }
}

/// 返回窗口圆角档位的可读名称（对应 Win11 DWM 离散枚举）。
fn dwm_tier_label(tier: WindowCornerTier) -> &'static str {
    match tier {
        WindowCornerTier::DoNotRound => "DWMWCP_DONOTROUND",
        WindowCornerTier::RoundSmall => "DWMWCP_ROUNDSMALL",
        WindowCornerTier::Round => "DWMWCP_ROUND",
    }
}

/// 返回预设的本地化短名称。
fn preset_short_label(preset: CornerPreset, is_zh: bool) -> &'static str {
    match preset {
        CornerPreset::Sharp => {
            if is_zh {
                "直角"
            } else {
                "Sharp"
            }
        }
        CornerPreset::CssRound => "CSS n=2",
        CornerPreset::XiaomiAlive => {
            if is_zh {
                "小米 n=3"
            } else {
                "Xiaomi n=3"
            }
        }
        CornerPreset::IosSquircle => "iOS n=4.5",
        CornerPreset::Custom => {
            if is_zh {
                "自定义"
            } else {
                "Custom"
            }
        }
    }
}

/// 返回尺度的本地化短名称。
fn scale_short_label(scale: CornerRadiusScale, is_zh: bool) -> &'static str {
    match scale {
        CornerRadiusScale::None => {
            if is_zh {
                "无 (0x)"
            } else {
                "None (0x)"
            }
        }
        CornerRadiusScale::Compact => {
            if is_zh {
                "紧凑 (0.75x)"
            } else {
                "Compact (0.75x)"
            }
        }
        CornerRadiusScale::Standard => {
            if is_zh {
                "标准 (1.0x)"
            } else {
                "Standard (1.0x)"
            }
        }
        CornerRadiusScale::Generous => {
            if is_zh {
                "宽松 (1.5x)"
            } else {
                "Generous (1.5x)"
            }
        }
    }
}

/// 卡片 1：超椭圆数学与小米 Alive $n = 3$ 对比实验室。
pub fn superellipse_lab(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let is_zh = ctx.state.locale.is_zh();

    let preset_idx = (ctx.knob(0).round() as usize).min(5);
    let slider_n = ctx.knob(1).clamp(1.0, 10.0);
    let slider_radius = ctx.knob(2).clamp(0.0, 64.0);
    let show_css_overlay = ctx.knob_on(3);

    let is_sharp = preset_idx == 0 || slider_radius <= 0.5;
    let raw_n = match preset_idx {
        0 => CORNER_N_ROUND,
        1 => CORNER_N_BEVEL,
        2 => CORNER_N_ROUND,
        3 => CORNER_N_XIAOMI,
        4 => CORNER_N_IOS_SQUIRCLE,
        _ => slider_n,
    };
    let eff_n = canonicalize_corner_n(raw_n);
    let eff_radius = if is_sharp { 0.0 } else { slider_radius };
    let css_k = corner_n_to_css_k(eff_n);
    let gpu_code = encode_corner_n_u6(eff_n);

    // 左右分栏：左侧为小米 Alive 风格大尺寸主样本，右侧为数学读数 + 5 枚迷你样本。
    let gap = 16.0;
    let left_w = (rect.size.x * 0.38).clamp(210.0, 290.0);
    let left_panel = Rect::new(rect.origin.x, rect.origin.y, left_w, rect.size.y);
    let right_x = left_panel.max().x + gap;
    let right_w = (rect.size.x - left_w - gap).max(200.0);

    // 左侧底板。
    ctx.canvas.rect_exempt(
        left_panel,
        8.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );

    let hero_title = if is_zh {
        "Alive 主样本（实时超椭圆）"
    } else {
        "Alive Hero Specimen"
    };
    ctx.canvas.text(
        hero_title,
        Rect::new(
            left_panel.origin.x + 12.0,
            left_panel.origin.y + 10.0,
            left_panel.size.x - 24.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Center,
    );

    // 大尺寸主样本（受小米 2021 原研哉 Alive Logo 启发）。
    let hero_size = (left_panel.size.x - 56.0)
        .min(left_panel.size.y - 86.0)
        .clamp(112.0, 172.0);
    let hero_rect = Rect::new(
        left_panel.origin.x + (left_panel.size.x - hero_size) * 0.5,
        left_panel.origin.y + 36.0 + ((left_panel.size.y - 86.0) - hero_size).max(0.0) * 0.5,
        hero_size,
        hero_size,
    );
    let hero_radius = eff_radius.min(hero_size * 0.5);

    ctx.canvas.rect_with_corner_n(
        hero_rect,
        hero_radius,
        eff_n,
        palette.warning,
        palette.border,
        1.0,
        10.0,
    );

    // 内部居中品牌徽标胶囊（保证亮暗主题下高对比度可读性）。
    let badge_w = (hero_size * 0.66).clamp(78.0, 118.0);
    let badge_h = 40.0;
    let badge_rect = Rect::new(
        hero_rect.origin.x + (hero_size - badge_w) * 0.5,
        hero_rect.origin.y + (hero_size - badge_h) * 0.5,
        badge_w,
        badge_h,
    );
    ctx.canvas.rect_with_corner_n(
        badge_rect,
        (hero_radius * 0.35).min(14.0),
        eff_n,
        palette.surface,
        palette.card_border,
        1.0,
        0.0,
    );
    let badge_label = if is_sharp {
        "r = 0 px".to_owned()
    } else {
        format!("n = {eff_n:.2}")
    };
    ctx.canvas.text(
        &badge_label,
        Rect::new(
            badge_rect.origin.x,
            badge_rect.origin.y + 4.0,
            badge_w,
            18.0,
        ),
        14.0,
        palette.text,
        AlignX::Center,
        AlignY::Center,
    );
    let sub_badge = format!("r = {hero_radius:.0}px");
    ctx.canvas.text(
        &sub_badge,
        Rect::new(
            badge_rect.origin.x,
            badge_rect.origin.y + 22.0,
            badge_w,
            14.0,
        ),
        10.5,
        palette.text_muted,
        AlignX::Center,
        AlignY::Center,
    );

    // 叠加标准 CSS n=2 圆弧参考线，清晰凸显超椭圆肩部曲率差异。
    if show_css_overlay && hero_radius > 0.5 {
        ctx.canvas.stroke_with_corner_n(
            hero_rect,
            hero_radius,
            CORNER_N_ROUND,
            palette.primary,
            2.0,
        );
    }

    // 底部图例说明。
    let legend = if show_css_overlay && hero_radius > 0.5 {
        if is_zh {
            "实心：当前超椭圆  ·  蓝线：CSS n=2 参考"
        } else {
            "Fill: active superellipse · Blue: CSS n=2 ref"
        }
    } else if is_zh {
        "实心：当前超椭圆（未叠加参考线）"
    } else {
        "Fill: active superellipse (overlay off)"
    };
    ctx.canvas.text(
        legend,
        Rect::new(
            left_panel.origin.x + 8.0,
            left_panel.max().y - 28.0,
            left_panel.size.x - 16.0,
            18.0,
        ),
        11.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Center,
    );

    // 右上：实时数学与 6-bit 编解码读数卡片。
    let readout_h = 152.0;
    let readout_rect = Rect::new(right_x, rect.origin.y, right_w, readout_h);
    ctx.canvas.rect_exempt(
        readout_rect,
        8.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );

    let eq_header = if is_zh {
        "超椭圆方程  |x|^n + |y|^n = 1"
    } else {
        "Superellipse Equation  |x|^n + |y|^n = 1"
    };
    ctx.canvas.text(
        eq_header,
        Rect::new(
            readout_rect.origin.x + 14.0,
            readout_rect.origin.y + 10.0,
            readout_rect.size.x - 28.0,
            20.0,
        ),
        13.0,
        palette.primary,
        AlignX::Start,
        AlignY::Center,
    );

    let rows: [(&str, String); 4] = [
        (
            if is_zh {
                "有效指数 n（6-bit 归一）"
            } else {
                "Effective n (6-bit canonical)"
            },
            if is_sharp {
                "Sharp (r = 0, n = 2.00)".to_owned()
            } else {
                format!("{eff_n:.3}  (raw {raw_n:.1})")
            },
        ),
        ("CSS superellipse(K)", format!("K = log2(n) = {css_k:.3}")),
        (
            "6-bit GPU code",
            format!("#{gpu_code}  ({})", codec_slot_desc(gpu_code, is_zh)),
        ),
        (
            if is_zh {
                "几何连续性"
            } else {
                "Continuity"
            },
            continuity_label(is_sharp, eff_n, is_zh).to_owned(),
        ),
    ];

    for (idx, (label, value)) in rows.iter().enumerate() {
        let row_y = readout_rect.origin.y + 38.0 + idx as f32 * 26.0;
        let label_w = (readout_rect.size.x * 0.44).clamp(110.0, 195.0);
        ctx.canvas.text(
            label,
            Rect::new(readout_rect.origin.x + 14.0, row_y, label_w, 20.0),
            11.5,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            value,
            Rect::new(
                readout_rect.origin.x + 14.0 + label_w,
                row_y,
                (readout_rect.size.x - 28.0 - label_w).max(60.0),
                20.0,
            ),
            12.0,
            palette.text,
            AlignX::End,
            AlignY::Center,
        );
    }

    // 右下：5 枚并排迷你样本（Sharp / n=1 / n=2 / n=3 / n=4.5）。
    let strip_y = readout_rect.max().y + 12.0;
    let strip_h = (rect.max().y - strip_y).max(96.0);
    let strip_rect = Rect::new(right_x, strip_y, right_w, strip_h);
    ctx.canvas.rect_exempt(
        strip_rect,
        8.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );

    let strip_title = if is_zh {
        "同帧 5 档曲率并排对比（各自豁免全局覆写）"
    } else {
        "Same-frame 5-preset comparison (CORNER_EXEMPT)"
    };
    ctx.canvas.text(
        strip_title,
        Rect::new(
            strip_rect.origin.x + 14.0,
            strip_rect.origin.y + 8.0,
            strip_rect.size.x - 28.0,
            18.0,
        ),
        11.5,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let swatches: [(&str, f32, f32, bool); 5] = [
        ("Sharp", 0.0, CORNER_N_ROUND, is_sharp),
        (
            "n=1",
            18.0,
            CORNER_N_BEVEL,
            !is_sharp && (eff_n - CORNER_N_BEVEL).abs() < 0.05,
        ),
        (
            "n=2",
            18.0,
            CORNER_N_ROUND,
            !is_sharp && (eff_n - CORNER_N_ROUND).abs() < 0.05,
        ),
        (
            "n=3",
            18.0,
            CORNER_N_XIAOMI,
            !is_sharp && (eff_n - CORNER_N_XIAOMI).abs() < 0.05,
        ),
        (
            "n=4.5",
            18.0,
            CORNER_N_IOS_SQUIRCLE,
            !is_sharp && (eff_n - CORNER_N_IOS_SQUIRCLE).abs() < 0.05,
        ),
    ];

    let inner_pad = 12.0;
    let swatch_gap = 10.0;
    let cell_w = ((strip_rect.size.x - inner_pad * 2.0 - swatch_gap * 4.0) / 5.0).max(36.0);
    let box_size = cell_w
        .min((strip_rect.size.y - 58.0).max(32.0))
        .clamp(32.0, 56.0);
    let box_y = strip_rect.origin.y + 30.0;

    for (i, &(label, r, n, active)) in swatches.iter().enumerate() {
        let cx = strip_rect.origin.x + inner_pad + i as f32 * (cell_w + swatch_gap);
        let sq = Rect::new(cx + (cell_w - box_size) * 0.5, box_y, box_size, box_size);
        let fill = if active {
            palette.primary
        } else {
            palette.primary_soft
        };
        let border = if active {
            palette.text
        } else {
            palette.primary
        };
        let bw = if active { 2.0 } else { 1.0 };
        ctx.canvas
            .rect_with_corner_n(sq, r.min(box_size * 0.45), n, fill, border, bw, 0.0);
        ctx.canvas.text(
            label,
            Rect::new(cx, box_y + box_size + 6.0, cell_w, 16.0),
            11.0,
            if active {
                palette.primary
            } else {
                palette.text_muted
            },
            AlignX::Center,
            AlignY::Center,
        );
    }
}

/// 卡片 2：全局控件联动墙与一键应用到全局外观。
pub fn component_wall(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let is_zh = ctx.state.locale.is_zh();

    let preset_idx = (ctx.knob(0).round() as usize).min(3);
    let scale_idx = (ctx.knob(1).round() as usize).min(3);
    let current_global =
        unbound_settings::store_corner_settings(ctx.state.settings_controller.store());
    let preview_settings = wall_settings_from_knobs(preset_idx, scale_idx, current_global.custom_n);
    let corner_ctx = CornerContext::new(preview_settings);

    let card_c = corner_ctx.resolve_role(CornerRole::Card);
    let ctrl_c = corner_ctx.resolve_role(CornerRole::Control);
    let overlay_c = corner_ctx.resolve_role(CornerRole::Overlay);

    let bar_h = 54.0;
    let wall_h = (rect.size.y - bar_h - 12.0).max(150.0);
    let wall_rect = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, wall_h);

    // 预览容器底板（使用当前预览配置的 Card 圆角）。
    ctx.canvas.rect_with_corner_n(
        wall_rect,
        card_c.radii[0] * 2.0,
        card_c.corner_n,
        palette.card_bg,
        palette.card_border,
        1.0,
        4.0,
    );

    let pad = 16.0;
    let col_gap = 16.0;
    let left_w = ((wall_rect.size.x - pad * 2.0 - col_gap) * 0.56).max(180.0);
    let right_w = (wall_rect.size.x - pad * 2.0 - col_gap - left_w).max(150.0);
    let col_y = wall_rect.origin.y + pad;

    // 左列：卡片、主/次按钮、带焦点环的输入框。
    let col_title = if is_zh {
        format!(
            "语义角色预览 · Card {:.0}px / Control {:.0}px / Overlay {:.0}px (n={:.2})",
            card_c.radii[0], ctrl_c.radii[0], overlay_c.radii[0], card_c.corner_n
        )
    } else {
        format!(
            "Semantic Roles · Card {:.0}px / Control {:.0}px / Overlay {:.0}px (n={:.2})",
            card_c.radii[0], ctrl_c.radii[0], overlay_c.radii[0], card_c.corner_n
        )
    };
    ctx.canvas.text(
        &col_title,
        Rect::new(
            wall_rect.origin.x + pad,
            col_y,
            wall_rect.size.x - pad * 2.0,
            18.0,
        ),
        11.5,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let inner_card = Rect::new(
        wall_rect.origin.x + pad,
        col_y + 26.0,
        left_w,
        wall_rect.size.y - pad * 2.0 - 26.0,
    );
    ctx.canvas.rect_with_corner_n(
        inner_card,
        overlay_c.radii[0],
        overlay_c.corner_n,
        palette.surface,
        palette.border,
        1.0,
        6.0,
    );

    // 按钮行：主按钮 + 次按钮。
    let btn_y = inner_card.origin.y + 14.0;
    let btn_h = 34.0;
    let btn_w = ((inner_card.size.x - 36.0) * 0.5).clamp(80.0, 140.0);
    let primary_btn = Rect::new(inner_card.origin.x + 14.0, btn_y, btn_w, btn_h);
    ctx.canvas.rect_with_corner_n(
        primary_btn,
        ctrl_c.radii[0],
        ctrl_c.corner_n,
        palette.primary,
        0,
        0.0,
        0.0,
    );
    ctx.canvas.text(
        if is_zh { "主按钮" } else { "Primary" },
        primary_btn,
        12.5,
        palette.on_primary,
        AlignX::Center,
        AlignY::Center,
    );

    let secondary_btn = Rect::new(primary_btn.max().x + 10.0, btn_y, btn_w, btn_h);
    ctx.canvas.rect_with_corner_n(
        secondary_btn,
        ctrl_c.radii[0],
        ctrl_c.corner_n,
        palette.card_bg,
        palette.border,
        1.0,
        0.0,
    );
    ctx.canvas.text(
        if is_zh { "次按钮" } else { "Secondary" },
        secondary_btn,
        12.5,
        palette.text,
        AlignX::Center,
        AlignY::Center,
    );

    // 输入框 + 外扩焦点环（同源跟随超椭圆曲率）。
    let input_y = primary_btn.max().y + 16.0;
    let input_rect = Rect::new(
        inner_card.origin.x + 14.0,
        input_y,
        (inner_card.size.x - 28.0).max(120.0),
        34.0,
    );
    let focus_rect = Rect::new(
        input_rect.origin.x - 3.0,
        input_rect.origin.y - 3.0,
        input_rect.size.x + 6.0,
        input_rect.size.y + 6.0,
    );
    let focus_radius = if ctrl_c.radii[0] <= 0.0 {
        0.0
    } else {
        ctrl_c.radii[0] + 3.0
    };
    ctx.canvas.stroke_with_corner_n(
        focus_rect,
        focus_radius,
        ctrl_c.corner_n,
        palette.focus_ring,
        2.0,
    );
    ctx.canvas.rect_with_corner_n(
        input_rect,
        ctrl_c.radii[0],
        ctrl_c.corner_n,
        palette.background,
        palette.primary,
        1.0,
        0.0,
    );
    ctx.canvas.text(
        if is_zh {
            "聚焦输入框（焦点环同步曲率）"
        } else {
            "Focused input (synced focus ring)"
        },
        Rect::new(
            input_rect.origin.x + 10.0,
            input_rect.origin.y,
            input_rect.size.x - 20.0,
            input_rect.size.y,
        ),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    // 右列：CORNER_EXEMPT 圆形单选点与胶囊开关（直角模式下依然保持正圆！）。
    let exempt_card = Rect::new(
        inner_card.max().x + col_gap,
        col_y + 26.0,
        right_w,
        inner_card.size.y,
    );
    ctx.canvas.rect_with_corner_n(
        exempt_card,
        card_c.radii[0],
        card_c.corner_n,
        palette.surface,
        palette.border,
        1.0,
        0.0,
    );

    ctx.canvas.text(
        if is_zh {
            "CORNER_EXEMPT 豁免样本"
        } else {
            "CORNER_EXEMPT Controls"
        },
        Rect::new(
            exempt_card.origin.x + 12.0,
            exempt_card.origin.y + 10.0,
            exempt_card.size.x - 24.0,
            18.0,
        ),
        12.0,
        palette.primary,
        AlignX::Start,
        AlignY::Center,
    );

    // 圆形单选按钮样本。
    let radio_y = exempt_card.origin.y + 38.0;
    let radio_outer = Rect::new(exempt_card.origin.x + 14.0, radio_y, 20.0, 20.0);
    ctx.canvas
        .rect_exempt(radio_outer, 10.0, palette.primary, 0, 0.0, 0.0);
    let radio_inner = Rect::new(
        radio_outer.origin.x + 6.0,
        radio_outer.origin.y + 6.0,
        8.0,
        8.0,
    );
    ctx.canvas
        .rect_exempt(radio_inner, 4.0, palette.on_primary, 0, 0.0, 0.0);
    ctx.canvas.text(
        if is_zh {
            "单选圆点（始终正圆）"
        } else {
            "Radio dot (always circular)"
        },
        Rect::new(
            radio_outer.max().x + 10.0,
            radio_y,
            (exempt_card.size.x - 48.0).max(60.0),
            20.0,
        ),
        11.5,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    // 胶囊开关轨道与圆滑块样本。
    let sw_y = radio_y + 32.0;
    let sw_track = Rect::new(exempt_card.origin.x + 14.0, sw_y, 40.0, 20.0);
    ctx.canvas
        .rect_exempt(sw_track, 10.0, palette.primary, 0, 0.0, 0.0);
    let sw_thumb = Rect::new(sw_track.max().x - 17.0, sw_y + 3.0, 14.0, 14.0);
    ctx.canvas
        .rect_exempt(sw_thumb, 7.0, palette.on_primary, 0, 0.0, 0.0);
    ctx.canvas.text(
        if is_zh {
            "开关胶囊（始终圆润）"
        } else {
            "Switch pill (always round)"
        },
        Rect::new(
            sw_track.max().x + 10.0,
            sw_y,
            (exempt_card.size.x - 68.0).max(60.0),
            20.0,
        ),
        11.5,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    ctx.canvas.text(
        if is_zh {
            "即便切换 Sharp / None，豁免位仍锁定正圆"
        } else {
            "Immune to Sharp / None global overrides"
        },
        Rect::new(
            exempt_card.origin.x + 12.0,
            exempt_card.max().y - 24.0,
            exempt_card.size.x - 24.0,
            16.0,
        ),
        10.5,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    // 底部联动栏：「应用到全局外观」按钮 + 实时全局状态与 Win11 DWM 档位说明。
    let bar_y = wall_rect.max().y + 12.0;
    let bar_rect = Rect::new(rect.origin.x, bar_y, rect.size.x, bar_h);
    ctx.canvas.rect_exempt(
        bar_rect,
        8.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );

    let already_applied = current_global.preset == preview_settings.preset
        && current_global.radius_scale == preview_settings.radius_scale;
    let apply_btn_w = if is_zh { 168.0 } else { 216.0 };
    let apply_btn_rect = Rect::new(
        bar_rect.origin.x + 12.0,
        bar_rect.origin.y + (bar_h - 34.0) * 0.5,
        apply_btn_w,
        34.0,
    );
    let apply_label = if is_zh {
        "应用到全局外观"
    } else {
        "Apply to Global Appearance"
    };
    let node = ctx.control(
        PART_APPLY_GLOBAL,
        apply_btn_rect,
        Role::Button,
        apply_label,
        already_applied,
    );
    let vis = ctx.canvas.visual(node, false);
    let btn_fill = if vis.is_pressed() {
        palette.primary_pressed
    } else if vis.is_hovered() {
        palette.primary_hover
    } else {
        palette.primary
    };
    ctx.canvas.rect_with_corner_n(
        apply_btn_rect,
        ctrl_c.radii[0],
        ctrl_c.corner_n,
        btn_fill,
        0,
        0.0,
        0.0,
    );
    ctx.canvas.text(
        apply_label,
        apply_btn_rect,
        12.5,
        palette.on_primary,
        AlignX::Center,
        AlignY::Center,
    );

    // 右侧状态回读 + Win11 DWM 离散档位边界标注。
    let info_x = apply_btn_rect.max().x + 14.0;
    let info_w = (bar_rect.max().x - info_x - 12.0).max(120.0);
    let global_line = if is_zh {
        format!(
            "当前全局：{} · {}（DWM：{}）",
            preset_short_label(current_global.preset, true),
            scale_short_label(current_global.radius_scale, true),
            dwm_tier_label(current_global.window_corner_tier()),
        )
    } else {
        format!(
            "Global: {} · {} (DWM: {})",
            preset_short_label(current_global.preset, false),
            scale_short_label(current_global.radius_scale, false),
            dwm_tier_label(current_global.window_corner_tier()),
        )
    };
    ctx.canvas.text(
        &global_line,
        Rect::new(info_x, bar_rect.origin.y + 8.0, info_w, 18.0),
        11.5,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    let dwm_note = if is_zh {
        "注：OS 原生窗口边框受 Win11 DWM 3 档离散枚举约束，客户区内部全量走超椭圆 SDF。"
    } else {
        "Note: OS window frame uses Win11 DWM's 3 discrete tiers; client UI uses full superellipse SDF."
    };
    ctx.canvas.text(
        dwm_note,
        Rect::new(info_x, bar_rect.origin.y + 28.0, info_w, 16.0),
        10.5,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

/// 卡片 3：粗描边、阴影与圆角裁剪三联放大检视台。
pub fn fidelity_lab(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let is_zh = ctx.state.locale.is_zh();

    let eff_n = canonicalize_corner_n(ctx.knob(0).clamp(1.0, 8.0));
    let border_w = ctx.knob(1).clamp(1.0, 12.0);
    let shadow_blur = ctx.knob(2).clamp(0.0, 32.0);

    let gap = 14.0;
    let col_w = ((rect.size.x - gap * 2.0) / 3.0).max(120.0);
    let radius = 28.0_f32;

    let titles = if is_zh {
        [
            "1. 梯度归一化等宽粗描边",
            "2. 远场钳制各向同性阴影",
            "3. 超椭圆圆角裁剪贴合",
        ]
    } else {
        [
            "1. Uniform Thick Border",
            "2. Isotropic Box Shadow",
            "3. Superellipse Clip Fit",
        ]
    };

    let captions = [
        if is_zh {
            format!("n={eff_n:.2} · 描边 {border_w:.0}px（内缩超椭圆）")
        } else {
            format!("n={eff_n:.2} · stroke {border_w:.0}px (inset SDF)")
        },
        if is_zh {
            let shadow_n = eff_n.min(CORNER_N_IOS_SQUIRCLE);
            format!("blur={shadow_blur:.0}px · 阴影指数钳制 {shadow_n:.2}")
        } else {
            let shadow_n = eff_n.min(CORNER_N_IOS_SQUIRCLE);
            format!("blur={shadow_blur:.0}px · shadow n clamped {shadow_n:.2}")
        },
        if is_zh {
            "80B GpuClipNode · 裁剪与 2px 描边贴合".to_owned()
        } else {
            "80B GpuClipNode · clip matches 2px stroke".to_owned()
        },
    ];

    for (i, (title, caption)) in titles.iter().zip(captions.iter()).enumerate() {
        let tile = Rect::new(
            rect.origin.x + i as f32 * (col_w + gap),
            rect.origin.y,
            col_w,
            rect.size.y,
        );
        ctx.canvas
            .rect_exempt(tile, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);
        ctx.canvas.text(
            title,
            Rect::new(
                tile.origin.x + 10.0,
                tile.origin.y + 10.0,
                tile.size.x - 20.0,
                18.0,
            ),
            12.0,
            palette.text,
            AlignX::Center,
            AlignY::Center,
        );

        let box_w = (tile.size.x - 44.0).clamp(80.0, 152.0);
        let box_h = (tile.size.y - 96.0).clamp(80.0, 144.0);
        let sample_rect = Rect::new(
            tile.origin.x + (tile.size.x - box_w) * 0.5,
            tile.origin.y + 38.0 + ((tile.size.y - 96.0) - box_h).max(0.0) * 0.5,
            box_w,
            box_h,
        );
        let sample_r = radius.min(box_w.min(box_h) * 0.42);

        match i {
            0 => {
                // (1) 梯度归一化等宽粗描边。
                ctx.canvas.rect_with_corner_n(
                    sample_rect,
                    sample_r,
                    eff_n,
                    palette.primary_soft,
                    palette.primary,
                    border_w,
                    0.0,
                );
                ctx.canvas.text(
                    &format!("{border_w:.0}px"),
                    sample_rect,
                    14.0,
                    palette.text,
                    AlignX::Center,
                    AlignY::Center,
                );
            }
            1 => {
                // (2) 远场钳制各向同性盒阴影。
                ctx.canvas.rect_with_corner_n(
                    sample_rect,
                    sample_r,
                    eff_n,
                    palette.surface,
                    palette.border,
                    1.0,
                    shadow_blur,
                );
                ctx.canvas.text(
                    &format!("blur {shadow_blur:.0}"),
                    sample_rect,
                    13.0,
                    palette.text_muted,
                    AlignX::Center,
                    AlignY::Center,
                );
            }
            _ => {
                // (3) 超椭圆圆角裁剪容器 + 内部条纹子块 + 外轮廓验证贴合。
                ctx.canvas.rect_with_corner_n(
                    sample_rect,
                    sample_r,
                    eff_n,
                    palette.surface,
                    0,
                    0.0,
                    0.0,
                );
                ctx.canvas
                    .begin_clip_rounded_with_corner_n(sample_rect, sample_r, eff_n);
                let stripe_colors = [
                    palette.primary,
                    palette.warning,
                    palette.success,
                    palette.secondary,
                    palette.danger,
                ];
                let stripe_count = 6usize;
                let stripe_h = (sample_rect.size.y + 16.0) / stripe_count as f32;
                for s in 0..stripe_count {
                    let stripe = Rect::new(
                        sample_rect.origin.x - 10.0,
                        sample_rect.origin.y - 8.0 + s as f32 * stripe_h,
                        sample_rect.size.x + 20.0,
                        stripe_h - 3.0,
                    );
                    ctx.canvas.rect_exempt(
                        stripe,
                        0.0,
                        stripe_colors[s % stripe_colors.len()],
                        0,
                        0.0,
                        0.0,
                    );
                }
                ctx.canvas.end_clip();
                ctx.canvas
                    .stroke_with_corner_n(sample_rect, sample_r, eff_n, palette.text, 2.0);
            }
        }

        ctx.canvas.text(
            caption,
            Rect::new(
                tile.origin.x + 8.0,
                tile.max().y - 26.0,
                tile.size.x - 16.0,
                16.0,
            ),
            10.5,
            palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }
}
