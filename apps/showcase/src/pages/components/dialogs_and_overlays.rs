//! `dialogs_and_overlays` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_widgets::button::BUTTON_LAYER;
use unbound_widgets::overlay::place_adaptive_popup;
use unbound_widgets::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use unbound_widgets::stacked_notifications_behavior::StackedNotificationItem;
use unbound_widgets::{
    AlertDialogDesc, HoverCardDesc, ModalDesc, NoticeAction, NoticeAnchor, NoticeControlStates,
    NoticeEntry, NoticeGlyphSet, NoticeRenderOptions, NoticeStackLayout, NotificationHistoryStore,
    OverlayElevationTier, Placement, PopconfirmDesc, PopoverDesc, Severity, SplashScreenDesc,
    StackedNotificationsBehaviorDesc, SurfaceChrome, TeachingTipDesc, TeachingTipTail, TooltipDesc,
    TourDesc, TransitionHelperDesc, WINUI_DISABLED_OPACITY, WidgetCatalogId, WidgetOutput,
    emit_alert_dialog, emit_hover_card, emit_modal, emit_notice, emit_popconfirm, emit_popover,
    emit_splash_screen_with_shaper, emit_stacked_notifications_behavior_with_shaper,
    emit_teaching_tip, emit_tour, emit_transition_helper_with_shaper, layout_notice_card,
    measure_notice_size,
};

use crate::canvas::{AlignX, AlignY, Canvas};
use crate::pages::{DemoCtx, KnobSpec};
use crate::widgets::{self, ButtonVariant};

/// `TextStyle::sized` 对应的默认行高系数。
const TEXT_LINE_HEIGHT_RATIO: f32 = 1.4;

/// 与 `tour.rs` 保持一致的引导气泡几何常量，用于精确对齐标题与按钮文本。
const TOUR_BUBBLE_MIN_WIDTH: f32 = 240.0;
const TOUR_BUBBLE_HEIGHT: f32 = 72.0;
const TOUR_BUBBLE_GAP: f32 = 8.0;
const TOUR_BUBBLE_PADDING: f32 = 16.0;
const TOUR_BUTTON_WIDTH: f32 = 56.0;
const TOUR_BUTTON_HEIGHT: f32 = 32.0;
const TOUR_BUTTON_GAP: f32 = 8.0;

const KNOBS_CONTENT_DIALOG: &[KnobSpec] = &[
    KnobSpec::toggle("Open", true),
    KnobSpec::segmented("Size", &["Sm", "Md", "Lg"], 1),
    KnobSpec::toggle("Close Button", true),
    KnobSpec::toggle("Footer", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_ALERT_DIALOG: &[KnobSpec] = &[
    KnobSpec::segmented("Tone", &["Primary", "Destructive"], 1),
    KnobSpec::slider("Radius", 0.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_FLYOUT: &[KnobSpec] = &[
    KnobSpec::toggle("Open", true),
    KnobSpec::segmented("Placement", &["Bottom", "Top", "Right", "Left"], 0),
    KnobSpec::toggle("Show Arrow", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_HOVER_CARD: &[KnobSpec] = &[
    KnobSpec::toggle("Open", true),
    KnobSpec::segmented("Placement", &["Bottom", "Top", "Right", "Left"], 0),
    KnobSpec::slider("Radius", 0.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TOOLTIP: &[KnobSpec] = &[
    KnobSpec::toggle("Open", true),
    KnobSpec::segmented("Placement", &["Top", "Bottom", "Right", "Left"], 0),
    KnobSpec::toggle("Show Shortcut", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TEACHING_TIP: &[KnobSpec] = &[
    KnobSpec::toggle("Open", true),
    KnobSpec::segmented("Tail", &["Top", "Bottom", "Left", "Right"], 0),
    KnobSpec::toggle("Close Button", true),
    KnobSpec::toggle("Secondary Action", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_POPCONFIRM: &[KnobSpec] = &[
    KnobSpec::segmented("Action", &["Delete", "Archive", "Reset"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TOAST: &[KnobSpec] = &[
    KnobSpec::segmented("Severity", &["Info", "Success", "Warning", "Error"], 1),
    KnobSpec::segmented(
        "Layout",
        &["StandardCard", "CompactPill", "SystemBannerCard", "History"],
        0,
    ),
    KnobSpec::toggle("Copyable", true),
    KnobSpec::toggle("Action Button", true),
    KnobSpec::slider("Opacity", 0.2, 1.0, 0.1, 1.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TOUR: &[KnobSpec] = &[
    KnobSpec::segmented("Step", &["1 / 3", "2 / 3", "3 / 3"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_OVERLAY: &[KnobSpec] = &[
    KnobSpec::segmented("Placement", &["Bottom", "Top", "Right", "Left"], 0),
    KnobSpec::segmented("Anchor", &["Center", "Top-Left", "Bottom-Right"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_POPUP: &[KnobSpec] = &[
    KnobSpec::slider("Depth Z", 100.0, 900.0, 100.0, 200.0, ""),
    KnobSpec::slider("Width", 240.0, 440.0, 20.0, 340.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_STACKED_NOTIFICATIONS: &[KnobSpec] = &[
    KnobSpec::slider("Queued", 0.0, 5.0, 1.0, 2.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TRANSITION_HELPER: &[KnobSpec] = &[
    KnobSpec::slider("Progress", 0.0, 1.0, 0.05, 0.5, ""),
    KnobSpec::segmented("Preset", &["From / To", "List / Grid", "Min / Max"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SPLASH_SCREEN: &[KnobSpec] = &[
    KnobSpec::slider("Progress", 0.0, 1.0, 0.05, 0.6, ""),
    KnobSpec::toggle("Disabled", false),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::ContentDialog => Some(KNOBS_CONTENT_DIALOG),
        WidgetCatalogId::AlertDialog => Some(KNOBS_ALERT_DIALOG),
        WidgetCatalogId::Flyout => Some(KNOBS_FLYOUT),
        WidgetCatalogId::HoverCard => Some(KNOBS_HOVER_CARD),
        WidgetCatalogId::ToolTip => Some(KNOBS_TOOLTIP),
        WidgetCatalogId::TeachingTip => Some(KNOBS_TEACHING_TIP),
        WidgetCatalogId::Popconfirm => Some(KNOBS_POPCONFIRM),
        WidgetCatalogId::Toast => Some(KNOBS_TOAST),
        WidgetCatalogId::Tour => Some(KNOBS_TOUR),
        WidgetCatalogId::Overlay => Some(KNOBS_OVERLAY),
        WidgetCatalogId::Popup => Some(KNOBS_POPUP),
        WidgetCatalogId::StackedNotificationsBehavior => Some(KNOBS_STACKED_NOTIFICATIONS),
        WidgetCatalogId::TransitionHelper => Some(KNOBS_TRANSITION_HELPER),
        WidgetCatalogId::SplashScreen => Some(KNOBS_SPLASH_SCREEN),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::ContentDialog => Some(
            "let desc = ModalDesc::new(card_rect)\n    .with_label(\"Save changes to workspace?\")\n    .with_close_button()\n    .with_footer(48.0);\nlet modal = emit_modal(node, viewport, &desc, &[10, 11], state);",
        ),
        WidgetCatalogId::AlertDialog => Some(
            "let mut desc = AlertDialogDesc::new(card_rect, \"Delete workspace?\")\n    .with_message(\"Local shader caches and snapshots will be removed.\")\n    .with_actions(\"Cancel\", \"Delete\")\n    .destructive();\ndesc.radius = 8.0;\nlet dlg = emit_alert_dialog(node, viewport, &desc, &glyphs, state);",
        ),
        WidgetCatalogId::Flyout => Some(
            "let mut desc = PopoverDesc::new(anchor_rect, viewport, Vec2::new(248.0, 100.0));\ndesc.placement = Placement::BottomStart;\ndesc.show_arrow = true;\nlet popover = emit_popover(node, anchor_node, &desc, state);",
        ),
        WidgetCatalogId::HoverCard => Some(
            "let mut desc = HoverCardDesc::new(anchor_rect, viewport, Vec2::new(260.0, 104.0))\n    .with_placement(Placement::BottomStart);\ndesc.radius = 8.0;\nlet (output, entry) = emit_hover_card(node, anchor_node, &desc, &glyphs, state);",
        ),
        WidgetCatalogId::ToolTip => Some(
            "let desc = TooltipDesc::labeled(anchor_rect, viewport, \"Save current workspace\")\n    .with_placement(Placement::Top)\n    .with_shortcut_str(\"Ctrl+S\");\nlet (output, entry) = desc.render_with_text_ctx(node, anchor_node, state, &mut text_ctx);",
        ),
        WidgetCatalogId::TeachingTip => Some(
            "let desc = TeachingTipDesc::new(rect, \"Pin the property inspector\", \"Keep layout and token settings visible.\")\n    .tail(TeachingTipTail::Top)\n    .with_actions(\"Pin now\", \"Later\");\nlet output = emit_teaching_tip(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::Popconfirm => Some(
            "let mut desc = PopconfirmDesc::new(rect, \"Delete shader preset?\");\ndesc.confirm_label = \"Delete\".to_owned();\nlet output = emit_popconfirm(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::Toast => Some(
            "let entry = NoticeEntry::standard_card(1, \"Workspace saved\", \"All 14 layout files written.\")\n    .with_severity(Severity::Success)\n    .with_action(NoticeAction::primary(\"undo\", \"Undo\"));\nmanager.push(entry);\nview.notice_host(ui_key!(\"notice_host\"), &mut manager);",
        ),
        WidgetCatalogId::Tour => Some(
            "let mut desc = TourDesc::new(viewport, target_rect, \"1/3 • Create a workspace\");\ndesc.step = 1;\ndesc.total_steps = 3;\nlet output = emit_tour(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::Overlay => Some(
            "let placed = place_adaptive_popup(\n    anchor_rect,\n    Vec2::new(248.0, 72.0),\n    Vec2::new(160.0, 48.0),\n    viewport,\n    Placement::BottomStart,\n    0.0,\n);",
        ),
        WidgetCatalogId::Popup => Some(
            "let mut desc = PopoverDesc::new(anchor_rect, viewport, Vec2::new(320.0, 128.0));\ndesc.placement = Placement::BottomStart;\nlet popover = emit_popover(node, anchor_node, &desc, state);",
        ),
        WidgetCatalogId::StackedNotificationsBehavior => Some(
            "let desc = StackedNotificationsBehaviorDesc::new(\n    rect,\n    StackedNotificationItem::new(\"Project exported\", \"release-v2.4.zip ready • 2 more queued\"),\n    2,\n);\nlet output = emit_stacked_notifications_behavior_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::TransitionHelper => Some(
            "let desc = TransitionHelperDesc::new(rect, \"From\", \"To\").with_progress(0.5);\nlet output = emit_transition_helper_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::SplashScreen => Some(
            "let desc = SplashScreenDesc::new(rect, \"Unbound Studio\")\n    .with_status(\"Warming glyph atlas (60%)...\")\n    .with_progress(0.6);\nlet output = emit_splash_screen_with_shaper(node, &desc, state, shaper);",
        ),
        _ => None,
    }
}

/// 辅助函数：将单行文本居中排版在目标矩形内。
fn shape_centered(
    canvas: &mut Canvas<'_>,
    text: &str,
    rect: Rect,
    font_size: f32,
) -> Vec<GlyphQuad> {
    let line_h = font_size * TEXT_LINE_HEIGHT_RATIO;
    let origin = Vec2::new(
        rect.origin.x + 8.0,
        rect.origin.y + (rect.size.y - line_h) * 0.5,
    );
    let mut quads = canvas.shape(text, origin, font_size);
    if let (Some(first), Some(last)) = (quads.first(), quads.last()) {
        let text_w = (last.rect.max().x - first.rect.origin.x).max(0.0);
        let target_x = rect.origin.x + ((rect.size.x - text_w) * 0.5).max(4.0);
        let dx = target_x - first.rect.origin.x;
        for q in &mut quads {
            q.rect.origin.x += dx;
        }
    }
    quads
}

/// 辅助函数：以指定水平起点排版文本，并在目标矩形内垂直居中。
fn shape_centered_y(
    canvas: &mut Canvas<'_>,
    text: &str,
    rect: Rect,
    x: f32,
    font_size: f32,
) -> Vec<GlyphQuad> {
    let line_h = font_size * TEXT_LINE_HEIGHT_RATIO;
    let origin = Vec2::new(x, rect.origin.y + (rect.size.y - line_h) * 0.5);
    canvas.shape(text, origin, font_size)
}

/// 辅助函数：将字形切片追加到 [`WidgetOutput`] 中。
fn push_glyphs(out: &mut WidgetOutput, quads: &[GlyphQuad], color: Token, z: u16) {
    emit_glyphs(quads, color, z, &mut out.primitives, &mut out.payloads);
}

/// 辅助函数：在浮层收起态绘制可点击重开的触发按钮（带真实命中区与无障碍节点）。
fn emit_reopen_trigger(
    canvas: &mut Canvas<'_>,
    node: u64,
    rect: Rect,
    label: &str,
    disabled: bool,
    z: u16,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    out.primitives.push(outlined(
        rect,
        4.0,
        if disabled {
            Token::CONTROL_DISABLED_BG
        } else {
            Token::SURFACE_RAISED
        },
        if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else {
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        z,
    ));
    let glyphs = shape_centered(canvas, label, rect, 12.5);
    push_glyphs(
        &mut out,
        &glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 1,
    );
    out.hit = (!disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [4.0; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    out.a11y = Some(
        A11yNode::new(Role::Button, label.to_owned(), rect)
            .clickable()
            .disabled(disabled),
    );
    out.focusable = !disabled;
    out
}

/// 辅助函数：在舞台顶部左侧绘制模块名与可选真实状态标签。
fn draw_stage_header(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId, status: Option<&str>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let title_text = match status {
        Some(s) if !s.is_empty() => format!("{} • {s}", id.module_name()),
        _ => id.module_name().to_string(),
    };
    ctx.canvas.text(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            rect.size.x - 32.0,
            18.0,
        ),
        11.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
}

/// 将旋钮索引映射为四向放置策略。
const fn placement_from_idx(idx: usize, top_first: bool) -> Placement {
    if top_first {
        match idx % 4 {
            0 => Placement::Top,
            1 => Placement::Bottom,
            2 => Placement::Right,
            _ => Placement::Left,
        }
    } else {
        match idx % 4 {
            0 => Placement::BottomStart,
            1 => Placement::TopStart,
            2 => Placement::RightStart,
            _ => Placement::LeftStart,
        }
    }
}

/// 将旋钮索引映射为通知严重级别。
const fn severity_from_idx(idx: usize) -> Severity {
    match idx % 4 {
        0 => Severity::Info,
        1 => Severity::Success,
        2 => Severity::Warning,
        _ => Severity::Error,
    }
}

/// 读取旋钮分段索引。
fn knob_index(ctx: &DemoCtx<'_, '_>, idx: usize) -> usize {
    ctx.knob(idx).round().max(0.0) as usize
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    if !matches!(
        id,
        WidgetCatalogId::ContentDialog
            | WidgetCatalogId::AlertDialog
            | WidgetCatalogId::Flyout
            | WidgetCatalogId::HoverCard
            | WidgetCatalogId::ToolTip
            | WidgetCatalogId::TeachingTip
            | WidgetCatalogId::Popconfirm
            | WidgetCatalogId::Toast
            | WidgetCatalogId::Tour
            | WidgetCatalogId::Overlay
            | WidgetCatalogId::Popup
            | WidgetCatalogId::StackedNotificationsBehavior
            | WidgetCatalogId::TransitionHelper
            | WidgetCatalogId::SplashScreen
    ) {
        return false;
    }

    let rect = ctx.rect;
    let stage = Rect::new(
        rect.origin.x + 24.0,
        rect.origin.y + 42.0,
        (rect.size.x - 48.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);

    let node = ctx.part(1);
    let toggled = ctx.state.sandbox.get_toggle(id);
    let selected_idx = ctx.state.sandbox.get_selected(id);
    let selected = selected_idx > 0;
    let o = stage.origin;

    match id {
        WidgetCatalogId::ContentDialog => {
            let open = ctx.knob_on(0) ^ toggled;
            let size_idx = knob_index(ctx, 1);
            let close_btn = ctx.knob_on(2);
            let show_footer = ctx.knob_on(3);
            let disabled = ctx.knob_on(4);
            let size_label = match size_idx % 3 {
                0 => "Sm",
                1 => "Md",
                _ => "Lg",
            };
            let status = if open {
                format!("Open ({size_label})")
            } else {
                "Closed".to_owned()
            };
            draw_stage_header(ctx, id, Some(&status));

            if !open {
                let trig_w = 168.0_f32.min(stage.size.x);
                let trig_r = Rect::new(
                    o.x + (stage.size.x - trig_w) * 0.5,
                    o.y + (stage.size.y - 36.0) * 0.5,
                    trig_w,
                    36.0,
                );
                let out = emit_reopen_trigger(
                    ctx.canvas,
                    node,
                    trig_r,
                    "Open ContentDialog",
                    disabled,
                    200,
                );
                ctx.canvas.widget_output(id, node, &out);
                return true;
            }

            let state = ctx.canvas.control_state(node, disabled, selected);
            let (target_w, target_h) = match size_idx % 3 {
                0 => (300.0_f32, 184.0_f32),
                1 => (380.0_f32, 220.0_f32),
                _ => (460.0_f32, 260.0_f32),
            };
            let w = target_w.min((stage.size.x - 24.0).max(240.0));
            let h = target_h.min((stage.size.y - 24.0).max(160.0));
            let card_rect = Rect::new(
                o.x + (stage.size.x - w) * 0.5,
                o.y + (stage.size.y - h) * 0.5,
                w,
                h,
            );
            let mut desc = ModalDesc::new(card_rect).with_label("Save changes to workspace?");
            if close_btn {
                desc = desc.with_close_button();
            }
            if show_footer {
                desc = desc.with_footer(52.0);
            }
            let mut out = emit_modal(
                node,
                stage,
                &desc,
                unbound_input::ScopeId::from_raw(node),
                state,
            )
            .output;
            let title_r = desc.title_bar_rect();
            let title_g = shape_centered_y(
                ctx.canvas,
                "Save changes to workspace?",
                title_r,
                title_r.origin.x + 24.0,
                14.5,
            );
            let body_1 = ctx.canvas.shape(
                "You have unsaved shader graph edits.",
                Vec2::new(card_rect.origin.x + 24.0, card_rect.origin.y + 54.0),
                12.5,
            );
            let body_2 = ctx.canvas.shape(
                "Save before closing, or discard them.",
                Vec2::new(card_rect.origin.x + 24.0, card_rect.origin.y + 76.0),
                12.5,
            );
            let ink_primary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let ink_secondary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            push_glyphs(&mut out, &title_g, ink_primary, desc.z + 2);
            push_glyphs(&mut out, &body_1, ink_secondary, desc.z + 2);
            push_glyphs(&mut out, &body_2, ink_secondary, desc.z + 2);

            if let Some(footer_r) = desc.footer_rect() {
                out.primitives.push(surface(
                    Rect::new(footer_r.origin.x, footer_r.origin.y, footer_r.size.x, 1.0),
                    0.0,
                    Token::DIVIDER,
                    desc.z + 1,
                ));
                let actions = desc.footer_actions(2);
                if let Some(&discard_r) = actions.first() {
                    out.primitives.push(outlined(
                        discard_r,
                        4.0,
                        if disabled {
                            Token::CONTROL_DISABLED_BG
                        } else {
                            Token::CONTROL_FILL
                        },
                        if disabled {
                            Token::CONTROL_DISABLED_BORDER
                        } else {
                            Token::CONTROL_STROKE
                        },
                        1.0,
                        0.0,
                        desc.z + 1,
                    ));
                    let dg = shape_centered(ctx.canvas, "Discard", discard_r, 12.0);
                    push_glyphs(&mut out, &dg, ink_primary, desc.z + 2);
                }
                if let Some(&save_r) = actions.get(1) {
                    out.primitives.push(surface(
                        save_r,
                        4.0,
                        if disabled {
                            Token::CONTROL_DISABLED_BG
                        } else {
                            Token::PRIMARY
                        },
                        desc.z + 1,
                    ));
                    let sg = shape_centered(ctx.canvas, "Save", save_r, 12.0);
                    push_glyphs(
                        &mut out,
                        &sg,
                        if disabled {
                            Token::TEXT_DISABLED
                        } else {
                            Token::ON_PRIMARY
                        },
                        desc.z + 2,
                    );
                }
            }
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::AlertDialog => {
            let tone_idx = knob_index(ctx, 0);
            let destructive = tone_idx % 2 == 1;
            let radius = ctx.knob(1).clamp(0.0, 16.0);
            let disabled = ctx.knob_on(2);
            let is_open = ctx.state.sandbox.alert_dialog_open;
            let last_result = ctx.state.sandbox.alert_dialog_result;
            let locale = ctx.state.locale;
            let state = ctx.canvas.control_state(node, disabled, selected);
            let header = format!(
                "{} · {last_result}",
                if destructive {
                    "Destructive"
                } else {
                    "Primary"
                }
            );
            draw_stage_header(ctx, id, Some(&header));

            let w = stage.size.x.min(420.0);
            let h = (stage.size.y - 36.0).clamp(132.0, 198.0);
            let card_rect = Rect::new(
                o.x + (stage.size.x - w) * 0.5,
                o.y + ((stage.size.y - 36.0 - h) * 0.5).max(0.0),
                w,
                h,
            );
            let (title, msg_line1, msg_line2, confirm_label) = if destructive {
                (
                    "Delete workspace?",
                    "Local shader caches and snapshots will be",
                    "removed permanently from this device.",
                    "Delete",
                )
            } else {
                (
                    "Publish release v2.4?",
                    "Compiled artifacts will be uploaded to the",
                    "production release channel immediately.",
                    "Publish",
                )
            };
            let mut desc = AlertDialogDesc::new(card_rect, title)
                .with_message(format!("{msg_line1} {msg_line2}"))
                .with_actions("Cancel", confirm_label);
            if destructive {
                desc = desc.destructive();
            }
            desc.radius = radius;

            let layout = desc.layout();
            if is_open {
                let mut dlg_glyphs = shape_centered_y(
                    ctx.canvas,
                    &desc.title,
                    layout.title,
                    layout.title.origin.x,
                    14.5,
                );
                dlg_glyphs.extend(ctx.canvas.shape(
                    msg_line1,
                    Vec2::new(layout.message.origin.x, layout.message.origin.y + 4.0),
                    12.5,
                ));
                dlg_glyphs.extend(ctx.canvas.shape(
                    msg_line2,
                    Vec2::new(layout.message.origin.x, layout.message.origin.y + 24.0),
                    12.5,
                ));
                dlg_glyphs.extend(shape_centered(
                    ctx.canvas,
                    &desc.cancel_label,
                    layout.cancel,
                    12.5,
                ));
                let confirm_glyphs =
                    shape_centered(ctx.canvas, &desc.confirm_label, layout.confirm, 12.5);
                let mut out = emit_alert_dialog(node, stage, &desc, &dlg_glyphs, state).output;
                push_glyphs(
                    &mut out,
                    &confirm_glyphs,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::ON_PRIMARY
                    },
                    desc.z + 2,
                );
                ctx.canvas.widget_output(id, node, &out);
                // 为 Cancel / Confirm 按钮注册独立点击热区，区分确认与取消决策。
                ctx.control(81, layout.cancel, Role::Button, "Cancel AlertDialog", false);
                ctx.control(
                    82,
                    layout.confirm,
                    Role::Button,
                    &format!("Confirm {confirm_label}"),
                    false,
                );
            } else {
                let empty_out = WidgetOutput::default();
                ctx.canvas.widget_output(id, node, &empty_out);
                let palette = *ctx.canvas.palette;
                let summary_r = Rect::new(
                    o.x + (stage.size.x - 320.0_f32.min(stage.size.x)) * 0.5,
                    o.y + (stage.size.y - 96.0) * 0.5,
                    320.0_f32.min(stage.size.x),
                    96.0,
                );
                ctx.canvas.rect(
                    summary_r,
                    8.0,
                    palette.card_bg,
                    palette.card_border,
                    1.0,
                    4.0,
                );
                let feedback = format!(
                    "{}: {last_result}",
                    locale.pick("Last decision", "最近操作结果")
                );
                ctx.canvas.text(
                    &feedback,
                    Rect::new(
                        summary_r.origin.x + 12.0,
                        summary_r.origin.y + 12.0,
                        summary_r.size.x - 24.0,
                        24.0,
                    ),
                    12.5,
                    palette.text,
                    AlignX::Center,
                    AlignY::Center,
                );
                let trig_w = 172.0_f32.min(summary_r.size.x - 24.0);
                let trig_r = Rect::new(
                    summary_r.center().x - trig_w * 0.5,
                    summary_r.max().y - 40.0,
                    trig_w,
                    30.0,
                );
                let trig_node = ctx.part(80);
                widgets::button(
                    ctx.canvas,
                    trig_node,
                    trig_r,
                    locale.pick("Show AlertDialog", "触发 AlertDialog"),
                    ButtonVariant::Primary,
                    !disabled,
                );
            }
        }
        WidgetCatalogId::Flyout => {
            let open = ctx.knob_on(0) ^ toggled;
            let placement = placement_from_idx(knob_index(ctx, 1), false);
            let show_arrow = ctx.knob_on(2);
            let disabled = ctx.knob_on(3);
            let status = if open {
                format!("Open ({placement:?})")
            } else {
                "Closed".to_owned()
            };
            draw_stage_header(ctx, id, Some(&status));

            let trig_w = 128.0_f32.min(stage.size.x * 0.45);
            let trig_r = Rect::new(
                o.x + (stage.size.x - trig_w) * 0.5,
                o.y + (stage.size.y - 34.0) * 0.5,
                trig_w,
                34.0,
            );
            if !open {
                let out =
                    emit_reopen_trigger(ctx.canvas, node, trig_r, "Empty cart", disabled, 200);
                ctx.canvas.widget_output(id, node, &out);
                return true;
            }

            let state = ctx.canvas.control_state(node, disabled, selected);
            let pop_size = Vec2::new(248.0_f32.min(stage.size.x), 100.0_f32.min(stage.size.y));
            let mut desc = PopoverDesc::new(trig_r, stage, pop_size);
            desc.placement = placement;
            desc.show_arrow = show_arrow;
            let pop_r = desc.rect();
            let mut out = emit_popover(node, 2, &desc, state).output;
            out.primitives.insert(
                0,
                outlined(
                    trig_r,
                    4.0,
                    if disabled {
                        Token::CONTROL_DISABLED_BG
                    } else {
                        Token::SURFACE_RAISED
                    },
                    if disabled {
                        Token::CONTROL_DISABLED_BORDER
                    } else {
                        Token::CONTROL_STROKE
                    },
                    1.0,
                    0.0,
                    desc.z.saturating_sub(1),
                ),
            );
            let ink_primary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let ink_secondary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            let trig_g = shape_centered(ctx.canvas, "Empty cart", trig_r, 12.5);
            let heading_g = ctx.canvas.shape(
                "Remove all items from cart?",
                Vec2::new(pop_r.origin.x + 14.0, pop_r.origin.y + 12.0),
                12.5,
            );
            let sub_g = ctx.canvas.shape(
                "This action cannot be undone.",
                Vec2::new(pop_r.origin.x + 14.0, pop_r.origin.y + 32.0),
                11.5,
            );
            let action_r = Rect::new(
                pop_r.origin.x + 14.0,
                pop_r.max().y - 38.0,
                122.0_f32.min((pop_r.width() - 28.0).max(40.0)),
                28.0,
            );
            out.primitives.push(surface(
                action_r,
                4.0,
                if disabled {
                    Token::CONTROL_DISABLED_BG
                } else {
                    Token::PRIMARY
                },
                desc.z + 1,
            ));
            let action_g = shape_centered(ctx.canvas, "Yes, empty cart", action_r, 11.5);
            push_glyphs(&mut out, &trig_g, ink_primary, desc.z);
            push_glyphs(&mut out, &heading_g, ink_primary, desc.z + 2);
            push_glyphs(&mut out, &sub_g, ink_secondary, desc.z + 2);
            push_glyphs(
                &mut out,
                &action_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::ON_PRIMARY
                },
                desc.z + 2,
            );
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::HoverCard => {
            let open = ctx.knob_on(0) ^ toggled;
            let placement = placement_from_idx(knob_index(ctx, 1), false);
            let radius = ctx.knob(2).clamp(0.0, 16.0);
            let disabled = ctx.knob_on(3);
            let status = if open {
                format!("Open ({placement:?})")
            } else {
                "Closed".to_owned()
            };
            draw_stage_header(ctx, id, Some(&status));

            let trig_w = 136.0_f32.min(stage.size.x * 0.45);
            let trig_r = Rect::new(
                o.x + (stage.size.x - trig_w) * 0.5,
                o.y + (stage.size.y - 32.0) * 0.5,
                trig_w,
                32.0,
            );
            if !open {
                let out =
                    emit_reopen_trigger(ctx.canvas, node, trig_r, "@ada_lovelace", disabled, 200);
                ctx.canvas.widget_output(id, node, &out);
                return true;
            }

            let state = ctx.canvas.control_state(node, disabled, selected);
            let card_size = Vec2::new(260.0_f32.min(stage.size.x), 104.0_f32.min(stage.size.y));
            let mut desc = HoverCardDesc::new(trig_r, stage, card_size).with_placement(placement);
            desc.radius = radius;
            let card_r = desc.rect();

            let (mut out, _) = emit_hover_card(node, 2, &desc, &[], state);
            out.flatten_overlays_for_preview();
            let ink_primary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let ink_secondary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            let avatar_r = Rect::new(card_r.origin.x + 14.0, card_r.origin.y + 14.0, 32.0, 32.0);
            out.primitives.push(surface(
                avatar_r,
                16.0,
                if disabled {
                    Token::CONTROL_DISABLED_BG
                } else {
                    Token::PRIMARY_SOFT
                },
                desc.z + 1,
            ));
            let avatar_g = shape_centered(ctx.canvas, "AL", avatar_r, 12.0);
            let name_g = ctx.canvas.shape(
                "Ada Lovelace",
                Vec2::new(avatar_r.max().x + 10.0, card_r.origin.y + 12.0),
                13.0,
            );
            let role_g = ctx.canvas.shape(
                "Principal Graphics Engineer",
                Vec2::new(avatar_r.max().x + 10.0, card_r.origin.y + 30.0),
                11.0,
            );
            let bio_g = ctx.canvas.shape(
                "Maintains GPU pipeline & glyph atlas.",
                Vec2::new(card_r.origin.x + 14.0, card_r.origin.y + 56.0),
                11.5,
            );
            let meta_g = ctx.canvas.shape(
                "Joined Mar 2024 • 142 commits",
                Vec2::new(card_r.origin.x + 14.0, card_r.origin.y + 78.0),
                10.5,
            );
            push_glyphs(
                &mut out,
                &avatar_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::PRIMARY
                },
                desc.z + 2,
            );
            push_glyphs(&mut out, &name_g, ink_primary, desc.z + 2);
            push_glyphs(&mut out, &role_g, ink_secondary, desc.z + 2);
            push_glyphs(&mut out, &bio_g, ink_secondary, desc.z + 2);
            push_glyphs(&mut out, &meta_g, ink_secondary, desc.z + 2);

            out.primitives.insert(
                0,
                outlined(
                    trig_r,
                    4.0,
                    if disabled {
                        Token::CONTROL_DISABLED_BG
                    } else {
                        Token::SURFACE_RAISED
                    },
                    if disabled {
                        Token::CONTROL_DISABLED_BORDER
                    } else {
                        Token::CONTROL_STROKE
                    },
                    1.0,
                    0.0,
                    desc.z.saturating_sub(1),
                ),
            );
            let trig_g = shape_centered(ctx.canvas, "@ada_lovelace", trig_r, 12.0);
            push_glyphs(&mut out, &trig_g, ink_primary, desc.z);
            out.hit = (!disabled).then(|| {
                HitRegion::new(node, BUTTON_LAYER, u32::from(desc.z), trig_r)
                    .with_shape(Shape::Rounded {
                        radii: [4.0; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer)
            });
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::ToolTip => {
            let open = ctx.knob_on(0) ^ toggled;
            let placement = placement_from_idx(knob_index(ctx, 1), true);
            let show_shortcut = ctx.knob_on(2);
            let disabled = ctx.knob_on(3);
            let status = if open && !disabled {
                format!("Open ({placement:?})")
            } else {
                "Hidden".to_owned()
            };
            draw_stage_header(ctx, id, Some(&status));

            let trig_w = 136.0_f32.min(stage.size.x * 0.45);
            let trig_r = Rect::new(
                o.x + (stage.size.x - trig_w) * 0.5,
                o.y + (stage.size.y - 34.0) * 0.5,
                trig_w,
                34.0,
            );
            if !open || disabled {
                let out =
                    emit_reopen_trigger(ctx.canvas, node, trig_r, "Save workspace", disabled, 200);
                ctx.canvas.widget_output(id, node, &out);
                return true;
            }

            let state = ctx.canvas.control_state(node, disabled, selected);
            let mut desc = TooltipDesc::labeled(trig_r, stage, "Save current workspace")
                .with_placement(placement);
            if show_shortcut {
                desc = desc.with_shortcut_str("Ctrl+S");
            }
            let (mut out, _) = {
                let mut text_ctx = ctx.canvas.text_ctx(1);
                desc.render_with_text_ctx(node, 2, state, &mut text_ctx)
            };
            out.primitives.insert(
                0,
                outlined(
                    trig_r,
                    4.0,
                    Token::SURFACE_RAISED,
                    Token::CONTROL_STROKE,
                    1.0,
                    0.0,
                    desc.z.saturating_sub(1),
                ),
            );
            let trig_g = shape_centered(ctx.canvas, "Save workspace", trig_r, 12.0);
            push_glyphs(&mut out, &trig_g, Token::TEXT_PRIMARY, desc.z);
            out.hit = Some(
                HitRegion::new(node, BUTTON_LAYER, u32::from(desc.z), trig_r)
                    .with_shape(Shape::Rounded {
                        radii: [4.0; 4],
                        corner_n: 2.0,
                    })
                    .with_cursor(CursorKind::Pointer),
            );
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::TeachingTip => {
            let open = ctx.knob_on(0) ^ toggled;
            let tail = match knob_index(ctx, 1) % 4 {
                0 => TeachingTipTail::Top,
                1 => TeachingTipTail::Bottom,
                2 => TeachingTipTail::Left,
                _ => TeachingTipTail::Right,
            };
            let closable = ctx.knob_on(2);
            let secondary_action = ctx.knob_on(3);
            let disabled = ctx.knob_on(4);
            let status = if open {
                format!("Open (Tail: {tail:?})")
            } else {
                "Closed".to_owned()
            };
            draw_stage_header(ctx, id, Some(&status));

            if !open {
                let trig_w = 164.0_f32.min(stage.size.x);
                let trig_r = Rect::new(
                    o.x + (stage.size.x - trig_w) * 0.5,
                    o.y + (stage.size.y - 36.0) * 0.5,
                    trig_w,
                    36.0,
                );
                let out = emit_reopen_trigger(
                    ctx.canvas,
                    node,
                    trig_r,
                    "Show TeachingTip",
                    disabled,
                    200,
                );
                ctx.canvas.widget_output(id, node, &out);
                return true;
            }

            let state = ctx.canvas.control_state(node, disabled, selected);
            let tt_w = 340.0_f32.min((stage.size.x - 28.0).max(200.0));
            let tt_h = 152.0_f32.min((stage.size.y - 28.0).max(120.0));
            let tt_r = Rect::new(
                o.x + (stage.size.x - tt_w) * 0.5,
                o.y + (stage.size.y - tt_h) * 0.5,
                tt_w,
                tt_h,
            );
            let mut desc = TeachingTipDesc::new(
                tt_r,
                "Pin the property inspector",
                "Keep layout and token settings visible while editing components.",
            )
            .tail(tail)
            .disabled(disabled);
            if secondary_action {
                desc = desc.with_actions("Pin now", "Later");
            }
            if !closable {
                desc = desc.without_close();
            }

            let mut glyphs = shape_centered_y(
                ctx.canvas,
                &desc.title,
                Rect::new(
                    tt_r.origin.x + 16.0,
                    tt_r.origin.y + 12.0,
                    (tt_r.width() - 48.0).max(40.0),
                    22.0,
                ),
                tt_r.origin.x + 16.0,
                13.5,
            );
            glyphs.extend(ctx.canvas.shape(
                "Keep layout and token settings visible",
                Vec2::new(tt_r.origin.x + 16.0, tt_r.origin.y + 42.0),
                12.0,
            ));
            glyphs.extend(ctx.canvas.shape(
                "while editing components on canvas.",
                Vec2::new(tt_r.origin.x + 16.0, tt_r.origin.y + 62.0),
                12.0,
            ));
            if secondary_action {
                glyphs.extend(shape_centered(
                    ctx.canvas,
                    "Later",
                    desc.secondary_rect(),
                    11.5,
                ));
            }
            let primary_g =
                shape_centered(ctx.canvas, &desc.primary_label, desc.primary_rect(), 11.5);
            let mut out = emit_teaching_tip(node, &desc, state, &mut glyphs);
            push_glyphs(
                &mut out,
                &primary_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::ON_PRIMARY
                },
                desc.z + 5,
            );
            if closable {
                let cr = desc.close_rect();
                let cx = cr.center().x;
                let cy = cr.center().y;
                let close_color = if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                };
                curve_stroke(
                    [cx - 3.5, cy - 3.5],
                    [cx + 3.5, cy + 3.5],
                    1.35,
                    close_color,
                    desc.z + 5,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                curve_stroke(
                    [cx + 3.5, cy - 3.5],
                    [cx - 3.5, cy + 3.5],
                    1.35,
                    close_color,
                    desc.z + 5,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::Popconfirm => {
            let action_idx = knob_index(ctx, 0);
            let disabled = ctx.knob_on(1);
            let is_open = ctx.state.sandbox.popconfirm_open;
            let last_result = ctx.state.sandbox.popconfirm_result;
            let state = ctx.canvas.control_state(node, disabled, selected);

            let (title, detail, confirm_label, trigger_label) = match action_idx % 3 {
                0 => (
                    "Delete shader preset?",
                    "Referenced graphs will fall back to default.",
                    "Delete",
                    "Delete preset",
                ),
                1 => (
                    "Archive workspace?",
                    "Read-only snapshot stays in history.",
                    "Archive",
                    "Archive project",
                ),
                _ => (
                    "Reset theme tokens?",
                    "Custom overrides will revert to Fluent defaults.",
                    "Reset",
                    "Reset defaults",
                ),
            };
            let header = format!("{confirm_label} · {last_result}");
            draw_stage_header(ctx, id, Some(&header));

            let pc_w = 304.0_f32.min(stage.size.x);
            let pc_h = 104.0_f32.min((stage.size.y - 48.0).max(84.0));
            let total_h = pc_h + 10.0 + 34.0;
            let top_y = o.y + ((stage.size.y - total_h) * 0.5).max(0.0);
            let pc_r = Rect::new(o.x + (stage.size.x - pc_w) * 0.5, top_y, pc_w, pc_h);
            let btn_w = 56.0_f32.min((pc_r.width() - 24.0) * 0.45);
            let btn_h = 32.0_f32.min(pc_r.height() * 0.4);
            let btn_y = pc_r.max().y - btn_h - 8.0;
            let confirm_r = Rect::new(pc_r.max().x - btn_w - 8.0, btn_y, btn_w, btn_h);
            let cancel_r = Rect::new(confirm_r.origin.x - btn_w - 8.0, btn_y, btn_w, btn_h);

            let trig_w = 148.0_f32.min(stage.size.x * 0.55);
            let trig_r = Rect::new(
                o.x + (stage.size.x - trig_w) * 0.5,
                pc_r.max().y + 10.0,
                trig_w,
                34.0,
            );

            if is_open {
                let mut desc = PopconfirmDesc::new(pc_r, title);
                desc.confirm_label = confirm_label.to_owned();
                let mut glyphs = ctx.canvas.shape(
                    title,
                    Vec2::new(pc_r.origin.x + 14.0, pc_r.origin.y + 12.0),
                    13.0,
                );
                glyphs.extend(ctx.canvas.shape(
                    detail,
                    Vec2::new(pc_r.origin.x + 14.0, pc_r.origin.y + 34.0),
                    11.5,
                ));
                glyphs.extend(shape_centered(ctx.canvas, "Cancel", cancel_r, 11.5));
                let confirm_g = shape_centered(ctx.canvas, confirm_label, confirm_r, 11.5);
                let mut out = emit_popconfirm(node, &desc, state, &glyphs);
                push_glyphs(
                    &mut out,
                    &confirm_g,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::ON_PRIMARY
                    },
                    desc.z + 3,
                );
                ctx.canvas.widget_output(id, node, &out);
                ctx.control(84, cancel_r, Role::Button, "Cancel Popconfirm", false);
                ctx.control(85, confirm_r, Role::Button, "Confirm Popconfirm", false);
            } else {
                let empty_out = WidgetOutput::default();
                ctx.canvas.widget_output(id, node, &empty_out);
                let palette = *ctx.canvas.palette;
                ctx.canvas.text(
                    &format!("Last action: {last_result}"),
                    Rect::new(o.x, pc_r.center().y - 12.0, stage.size.x, 24.0),
                    12.0,
                    palette.text_muted,
                    AlignX::Center,
                    AlignY::Center,
                );
            }

            // 锚定触发按钮始终可点击，用于展开或收起 Popconfirm 气泡。
            let trig_node = ctx.part(83);
            widgets::button(
                ctx.canvas,
                trig_node,
                trig_r,
                trigger_label,
                ButtonVariant::Secondary,
                !disabled,
            );
        }
        WidgetCatalogId::Toast => {
            let sev = severity_from_idx(knob_index(ctx, 0));
            let variant_mode = knob_index(ctx, 1) % 4;
            let copyable = ctx.knob_on(2);
            let show_actions = ctx.knob_on(3);
            let opacity = ctx.knob(4).clamp(0.2, 1.0);
            let disabled = ctx.knob_on(5);
            let visible = ctx.state.sandbox.toast_visible;
            let count = ctx.state.sandbox.toast_count;
            let last_action = ctx.state.sandbox.toast_last_action;
            let locale = ctx.state.locale;
            let state = ctx.canvas.control_state(node, disabled, selected);
            let (sev_label, title, message, action_label) = match sev {
                Severity::Info => (
                    "Info",
                    "Update available",
                    "Version 2.5 is ready to install.",
                    "Details",
                ),
                Severity::Success => (
                    "Success",
                    "Workspace saved",
                    "All 14 layout files written to disk.",
                    "Undo",
                ),
                Severity::Warning => (
                    "Warning",
                    "Unsaved changes",
                    "Auto-save paused while offline.",
                    "Retry",
                ),
                Severity::Error => (
                    "Error",
                    "Export failed",
                    "Permission denied on output folder.",
                    "Retry",
                ),
            };
            let mode_label = match variant_mode {
                0 => "StandardCard",
                1 => "CompactPill",
                2 => "SystemBannerCard",
                _ => "History Drawer",
            };
            let header = format!("{sev_label} · {mode_label} · #{count} ({last_action})");
            draw_stage_header(ctx, id, Some(&header));

            // 彩色纹理衬底：铺设高饱和语义色块与背景文本，直观凸显统一通知系统亚克力实时毛玻璃透底效果。
            let backdrop_area = Rect::new(
                o.x + 4.0,
                o.y + 24.0,
                (stage.size.x - 8.0).max(120.0),
                (stage.size.y - 64.0).max(80.0),
            );
            let mut substrate_out = WidgetOutput::default();
            substrate_out
                .primitives
                .push(surface(backdrop_area, 8.0, Token::SURFACE_SUNKEN, 0));
            let swatch_tokens = [Token::PRIMARY, Token::SUCCESS, Token::WARNING, Token::ERROR];
            let swatch_w = (backdrop_area.size.x / 4.0).max(24.0);
            for (idx, tok) in swatch_tokens.into_iter().enumerate() {
                let band_r = Rect::new(
                    backdrop_area.origin.x + idx as f32 * swatch_w + 8.0,
                    backdrop_area.origin.y + 10.0 + (idx % 2) as f32 * 18.0,
                    (swatch_w - 16.0).max(12.0),
                    (backdrop_area.size.y - 38.0).max(24.0),
                );
                substrate_out.primitives.push(surface(band_r, 8.0, tok, 1));
            }
            ctx.canvas.widget_output(id, 0, &substrate_out);
            let palette = *ctx.canvas.palette;
            ctx.canvas.text(
                "UNIFIED FLUENT 2 NOTICE HOST · SURFACECHROME::OVERLAY",
                Rect::new(
                    backdrop_area.origin.x + 12.0,
                    backdrop_area.origin.y + 8.0,
                    backdrop_area.size.x - 24.0,
                    20.0,
                ),
                11.0,
                palette.text,
                AlignX::Start,
                AlignY::Center,
            );

            if visible {
                let mut entries: Vec<NoticeEntry> = match variant_mode {
                    0 => {
                        let mut primary =
                            NoticeEntry::standard_card(u64::from(count), title, message)
                                .with_severity(sev)
                                .with_copyable(copyable);
                        if show_actions {
                            primary = primary
                                .with_action(NoticeAction::primary("primary", action_label))
                                .with_action(NoticeAction::new("logs", "Logs"));
                        }
                        let secondary = NoticeEntry::standard_card(
                            u64::from(count) + 1,
                            "Shader cache warmed",
                            "12 pipelines compiled in 42 ms.",
                        )
                        .with_severity(Severity::Info)
                        .with_copyable(copyable);
                        vec![primary, secondary]
                    }
                    1 => {
                        let pill = NoticeEntry::compact_pill(u64::from(count), title)
                            .with_severity(sev)
                            .with_copyable(false);
                        vec![pill]
                    }
                    2 => {
                        let mut sys = NoticeEntry::system_banner(u64::from(count), title, message)
                            .with_severity(sev)
                            .with_copyable(copyable);
                        if show_actions {
                            sys = sys
                                .with_action(NoticeAction::primary("fix", action_label))
                                .with_action(NoticeAction::new("inspect", "Diagnostics"));
                        }
                        vec![sys]
                    }
                    _ => {
                        let mut history = NotificationHistoryStore::new(16);
                        let archived_a =
                            NoticeEntry::standard_card(u64::from(count) + 10, title, message)
                                .with_severity(sev);
                        let archived_b = NoticeEntry::system_banner(
                            u64::from(count) + 11,
                            "Telemetry sync retried",
                            "Archived in NotificationHistoryStore (drawer_right).",
                        )
                        .with_severity(Severity::Warning);
                        history.archive_notice(&archived_a, core::time::Duration::from_secs(1));
                        history.archive_notice(&archived_b, core::time::Duration::from_secs(2));
                        history
                            .entries_newest_first()
                            .into_iter()
                            .take(2)
                            .map(|h| {
                                NoticeEntry::standard_card(h.id, h.title.clone(), h.body.clone())
                                    .with_severity(h.severity)
                                    .with_copyable(copyable)
                            })
                            .collect()
                    }
                };

                let anchor = match variant_mode {
                    1 => NoticeAnchor::BottomCenter,
                    2 => NoticeAnchor::TopCenter,
                    _ => NoticeAnchor::BottomRight,
                };
                let sizes: Vec<Vec2> = entries
                    .iter()
                    .map(|e| measure_notice_size(e, backdrop_area, false))
                    .collect();
                let slot_rects = NoticeStackLayout::new(backdrop_area, anchor)
                    .with_margin(10.0)
                    .with_gap(8.0)
                    .slots_for_sizes(&sizes);

                let mut merged = WidgetOutput::default();
                let mut primary_action_r = None;
                let mut primary_close_r = None;

                for (idx, (entry, slot_r)) in entries
                    .iter_mut()
                    .zip(slot_rects.iter().copied())
                    .enumerate()
                {
                    if slot_r.origin.y < backdrop_area.origin.y + 4.0 {
                        continue;
                    }
                    let card_layout = layout_notice_card(entry, slot_r, false);
                    let mut content_glyphs = Vec::new();
                    content_glyphs.extend(ctx.canvas.shape(
                        &entry.display_title(),
                        Vec2::new(
                            card_layout.title_rect.origin.x,
                            card_layout.title_rect.origin.y,
                        ),
                        13.5,
                    ));
                    if !entry.body.is_empty() && card_layout.body_rect.height() > 0.0 {
                        content_glyphs.extend(ctx.canvas.shape(
                            &entry.body,
                            Vec2::new(
                                card_layout.body_rect.origin.x,
                                card_layout.body_rect.origin.y,
                            ),
                            12.0,
                        ));
                    }
                    let mut button_glyphs = Vec::new();
                    let mut primary_button_glyphs = Vec::new();
                    for act in &card_layout.actions {
                        if let Some(action) = entry.actions.get(act.index) {
                            let shaped = shape_centered(ctx.canvas, &action.label, act.rect, 12.0);
                            if matches!(
                                act.emphasis,
                                unbound_widgets::NoticeActionEmphasis::Primary
                            ) {
                                primary_button_glyphs.extend(shaped);
                            } else {
                                button_glyphs.extend(shaped);
                            }
                        }
                    }
                    if idx == 0 {
                        primary_action_r = card_layout.actions.first().map(|a| a.rect);
                        primary_close_r = card_layout.close_rect;
                    }
                    let card_node = node.wrapping_add(idx as u64);
                    let card_out = emit_notice(
                        card_node,
                        entry,
                        slot_r,
                        &NoticeGlyphSet {
                            content_glyphs,
                            button_glyphs,
                            primary_button_glyphs,
                        },
                        NoticeControlStates::card_only(state),
                        NoticeRenderOptions {
                            opacity,
                            ..NoticeRenderOptions::default()
                        },
                    )
                    .output;
                    merged.overlays.extend(card_out.overlays);
                    if merged.a11y.is_none() {
                        merged.a11y = card_out.a11y;
                    }
                }
                ctx.canvas.widget_output(id, node, &merged);
                if let Some(act_r) = primary_action_r {
                    ctx.control(87, act_r, Role::Button, "Notice Action", false);
                }
                if let Some(close_r) = primary_close_r {
                    ctx.control(88, close_r, Role::Button, "Dismiss Notice", false);
                }
            } else {
                let empty_out = WidgetOutput::default();
                ctx.canvas.widget_output(id, node, &empty_out);
                ctx.canvas.text(
                    &format!("Notice dismissed ({last_action})"),
                    backdrop_area,
                    12.0,
                    palette.text_muted,
                    AlignX::Center,
                    AlignY::Center,
                );
            }

            // 底部控制条：支持随时重新触发通知或一键关闭。
            let bar_y = stage.max().y - 32.0;
            let show_r = Rect::new(o.x + (stage.size.x - 246.0) * 0.5, bar_y, 128.0, 28.0);
            let dismiss_r = Rect::new(show_r.max().x + 10.0, bar_y, 108.0, 28.0);
            let show_node = ctx.part(86);
            widgets::button(
                ctx.canvas,
                show_node,
                show_r,
                locale.pick("Show Notice", "触发通知"),
                ButtonVariant::Primary,
                !disabled,
            );
            let dismiss_node = ctx.part(88);
            widgets::button(
                ctx.canvas,
                dismiss_node,
                dismiss_r,
                locale.pick("Dismiss", "关闭通知"),
                ButtonVariant::Secondary,
                !disabled && visible,
            );
        }
        WidgetCatalogId::Tour => {
            let step_idx = ctx
                .state
                .sandbox
                .selected_indices
                .get(&(id as u8))
                .copied()
                .map_or_else(|| knob_index(ctx, 0) % 3, |i| i % 3);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, selected);
            let step_header = format!("Step {} / 3", step_idx + 1);
            draw_stage_header(ctx, id, Some(&step_header));

            let tr_r = stage;
            let item_w = 104.0_f32.min((stage.size.x - 48.0) / 3.0);
            let gap = ((stage.size.x - 32.0 - item_w * 3.0) * 0.5).max(8.0);
            let bar_y = o.y + 20.0;
            let targets = [
                (
                    Rect::new(o.x + 16.0, bar_y, item_w, 34.0),
                    "New Project",
                    "1/3 • Create a workspace",
                ),
                (
                    Rect::new(o.x + 16.0 + item_w + gap, bar_y, item_w, 34.0),
                    "Inspector",
                    "2/3 • Tune token props",
                ),
                (
                    Rect::new(o.x + 16.0 + (item_w + gap) * 2.0, bar_y, item_w, 34.0),
                    "Export",
                    "3/3 • Export release",
                ),
            ];
            let (target_r, _, title) = targets[step_idx];
            let mut desc = TourDesc::new(tr_r, target_r, title);
            desc.step = step_idx + 1;
            desc.total_steps = 3;

            let bubble_w = TOUR_BUBBLE_MIN_WIDTH
                .min(tr_r.width() - TOUR_BUBBLE_GAP * 2.0)
                .max(216.0);
            let bubble_h =
                TOUR_BUBBLE_HEIGHT.min((tr_r.height() - TOUR_BUBBLE_GAP * 2.0).max(48.0));
            let bubble_x = target_r
                .origin
                .x
                .min(tr_r.max().x - bubble_w - TOUR_BUBBLE_GAP)
                .max(tr_r.origin.x + TOUR_BUBBLE_GAP);
            let below_y = target_r.max().y + TOUR_BUBBLE_GAP;
            let above_y = tr_r.origin.y + TOUR_BUBBLE_GAP;
            let bubble_y = if below_y + bubble_h <= tr_r.max().y - TOUR_BUBBLE_GAP {
                below_y
            } else if above_y + bubble_h <= target_r.origin.y - TOUR_BUBBLE_GAP {
                above_y
            } else {
                below_y
            };
            let bubble_r = Rect::new(bubble_x, bubble_y, bubble_w, bubble_h);
            let button_y = bubble_r.max().y - TOUR_BUBBLE_PADDING - TOUR_BUTTON_HEIGHT;
            let skip_r = Rect::new(
                bubble_r.origin.x + TOUR_BUBBLE_PADDING,
                button_y,
                TOUR_BUTTON_WIDTH,
                TOUR_BUTTON_HEIGHT,
            );
            let next_r = Rect::new(
                bubble_r.max().x - TOUR_BUBBLE_PADDING - TOUR_BUTTON_WIDTH,
                button_y,
                TOUR_BUTTON_WIDTH,
                TOUR_BUTTON_HEIGHT,
            );
            let prev_r = Rect::new(
                next_r.origin.x - TOUR_BUTTON_GAP - TOUR_BUTTON_WIDTH,
                button_y,
                TOUR_BUTTON_WIDTH,
                TOUR_BUTTON_HEIGHT,
            );

            let mut glyphs = ctx.canvas.shape(
                title,
                Vec2::new(
                    bubble_r.origin.x + TOUR_BUBBLE_PADDING,
                    bubble_r.origin.y + 5.0,
                ),
                11.5,
            );
            glyphs.extend(shape_centered(ctx.canvas, "Skip", skip_r, 11.5));
            glyphs.extend(shape_centered(ctx.canvas, "Prev", prev_r, 11.5));
            let next_label = if step_idx == 2 { "Done" } else { "Next" };
            let next_g = shape_centered(ctx.canvas, next_label, next_r, 11.5);

            let mut out = emit_tour(node, &desc, state, &glyphs);
            // 在遮罩底层绘制真实工具栏按钮，使聚光灯挖空精确露出当前步骤目标。
            for (idx, (btn_r, btn_label, _)) in targets.iter().enumerate() {
                out.primitives.insert(
                    0,
                    outlined(
                        *btn_r,
                        4.0,
                        Token::SURFACE_RAISED,
                        Token::CONTROL_STROKE,
                        1.0,
                        0.0,
                        desc.z.saturating_sub(2),
                    ),
                );
                let btn_g = shape_centered(ctx.canvas, btn_label, *btn_r, 12.0);
                let label_z = if idx == step_idx {
                    desc.z + 2
                } else {
                    desc.z.saturating_sub(1)
                };
                push_glyphs(
                    &mut out,
                    &btn_g,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    label_z,
                );
            }
            push_glyphs(
                &mut out,
                &next_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::ON_PRIMARY
                },
                desc.z + 5,
            );
            out.sub_hits
                .push(HitRegion::new(ctx.part(10), 0, 0, skip_r));
            out.sub_hits
                .push(HitRegion::new(ctx.part(11), 0, 0, prev_r));
            out.sub_hits
                .push(HitRegion::new(ctx.part(12), 0, 0, next_r));
            if out.hit.is_none() {
                out.hit = Some(HitRegion::new(node, 0, 0, tr_r));
            }
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::Overlay => {
            let placement = placement_from_idx(knob_index(ctx, 0), false);
            let anchor_idx = knob_index(ctx, 1) % 3;
            let disabled = ctx.knob_on(2);
            let _state = ctx.canvas.control_state(node, disabled, selected);

            let anchor_w = 132.0_f32.min(stage.size.x * 0.45);
            let anchor_h = 32.0;
            let anchor_r = match anchor_idx {
                1 => Rect::new(o.x + 12.0, o.y + 12.0, anchor_w, anchor_h),
                2 => Rect::new(
                    stage.max().x - anchor_w - 12.0,
                    stage.max().y - anchor_h - 12.0,
                    anchor_w,
                    anchor_h,
                ),
                _ => Rect::new(
                    o.x + (stage.size.x - anchor_w) * 0.5,
                    o.y + (stage.size.y - anchor_h) * 0.5,
                    anchor_w,
                    anchor_h,
                ),
            };
            let natural = Vec2::new(248.0_f32.min(stage.size.x), 72.0_f32.min(stage.size.y));
            let min_size = Vec2::new(160.0_f32.min(natural.x), 48.0_f32.min(natural.y));
            let placed = place_adaptive_popup(anchor_r, natural, min_size, stage, placement, 0.0);
            let flipped = placed.chosen_placement != placement;
            let status = if flipped {
                format!("{placement:?} → {:?} (flipped)", placed.chosen_placement)
            } else {
                format!("{:?}", placed.chosen_placement)
            };
            draw_stage_header(ctx, id, Some(&status));

            let ink_primary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let ink_secondary = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            // 先发射舞台边框与锚点按钮，确保后续浮层表面（`output.surfaces`）严格绘制在其上方。
            let mut base_out = WidgetOutput::default();
            base_out.primitives.push(outlined(
                stage,
                6.0,
                Token::NONE,
                Token::CARD_BORDER,
                1.0,
                0.0,
                888,
            ));
            base_out.primitives.push(outlined(
                anchor_r,
                4.0,
                if disabled {
                    Token::CONTROL_DISABLED_BG
                } else {
                    Token::SURFACE_RAISED
                },
                Token::OUTLINE,
                1.0,
                0.0,
                890,
            ));
            let g_anchor = shape_centered(ctx.canvas, "Anchor Target", anchor_r, 12.0);
            push_glyphs(&mut base_out, &g_anchor, ink_primary, 891);
            ctx.canvas.control_output(node, &base_out);

            let mut out = WidgetOutput::default();
            out.surfaces.push(
                SurfaceChrome::overlay(placed.rect, 895)
                    .with_node(node)
                    .with_radius(8.0)
                    .with_elevation(OverlayElevationTier::Flyout)
                    .with_border_token(if disabled {
                        Token::CONTROL_DISABLED_BORDER
                    } else {
                        Token::PRIMARY
                    })
                    .with_border_width(1.0)
                    .with_opacity(if disabled {
                        WINUI_DISABLED_OPACITY
                    } else {
                        1.0
                    }),
            );
            let g_title = ctx.canvas.shape(
                "Overlay Layer",
                Vec2::new(placed.rect.origin.x + 14.0, placed.rect.origin.y + 14.0),
                12.5,
            );
            let placement_detail = format!("Placed: {:?}", placed.chosen_placement);
            let g_detail = ctx.canvas.shape(
                &placement_detail,
                Vec2::new(placed.rect.origin.x + 14.0, placed.rect.origin.y + 38.0),
                11.5,
            );
            push_glyphs(&mut out, &g_title, ink_primary, 896);
            push_glyphs(&mut out, &g_detail, ink_secondary, 896);
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::Popup => {
            let z_val = ctx.knob(0).clamp(100.0, 900.0);
            let width_val = ctx.knob(1).clamp(240.0, 440.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, selected);
            let status = format!("z={z_val:.0} • {width_val:.0}px");
            draw_stage_header(ctx, id, Some(&status));

            let pop_w = width_val.min(stage.size.x);
            let pop_h = 128.0_f32.min(stage.size.y);
            let pop_size = Vec2::new(pop_w, pop_h);
            // 通过居中占位锚点接入官方 `PopoverDesc` 与 `emit_popover`，统一走 `SurfaceChrome::overlay` 通道。
            let anchor_r = Rect::new(
                o.x + (stage.size.x - pop_w) * 0.5,
                o.y + (stage.size.y - pop_h) * 0.5 - 8.0,
                pop_w,
                0.0,
            );
            let mut desc = PopoverDesc::new(anchor_r, stage, pop_size);
            desc.placement = Placement::BottomStart;
            desc.z = z_val as u16;
            let pop_r = desc.rect();
            let mut out = emit_popover(node, 2, &desc, state).output;

            let inner_x = pop_r.origin.x + 12.0;
            let inner_w = (pop_r.width() - 24.0).max(0.0);
            let title_y = pop_r.origin.y + 10.0;
            let divider_y = title_y + 26.0;
            let divider_color = if disabled {
                Token::CONTROL_DISABLED_BORDER
            } else {
                Token::DIVIDER
            };
            let title_color = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let body_color = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            out.primitives.push(surface(
                Rect::new(inner_x, divider_y, inner_w, 1.0),
                0.0,
                divider_color,
                desc.z.saturating_add(1),
            ));
            let title_g =
                ctx.canvas
                    .shape("Quick Inspector", Vec2::new(inner_x, title_y + 4.0), 14.0);
            let body = format!("Unanchored overlay surface • z-index {z_val:.0}");
            let body_g = ctx
                .canvas
                .shape(&body, Vec2::new(inner_x, divider_y + 8.0), 13.0);
            push_glyphs(&mut out, &title_g, title_color, desc.z.saturating_add(2));
            push_glyphs(&mut out, &body_g, body_color, desc.z.saturating_add(2));
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::StackedNotificationsBehavior => {
            let queued = knob_index(ctx, 0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, selected);
            let status = format!("{queued} queued");
            draw_stage_header(ctx, id, Some(&status));

            let (title, summary) = if queued == 0 {
                (
                    "Workspace synced",
                    "No additional notifications queued".to_owned(),
                )
            } else {
                (
                    "Project exported",
                    format!("release-v2.4.zip ready • {queued} more queued"),
                )
            };
            let snb_w = stage.size.x.min(392.0);
            let snb_h = 76.0_f32.min(stage.size.y);
            let snb_r = Rect::new(
                o.x + (stage.size.x - snb_w) * 0.5,
                o.y + (stage.size.y - snb_h) * 0.5,
                snb_w,
                snb_h,
            );
            let desc = StackedNotificationsBehaviorDesc::new(
                snb_r,
                StackedNotificationItem::new(title, summary),
                queued,
            );
            let out = emit_stacked_notifications_behavior_with_shaper(
                node,
                &desc,
                state,
                |text, origin, size| ctx.canvas.shape(text, origin, size),
            );
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::TransitionHelper => {
            let progress = ctx.knob(0).clamp(0.0, 1.0);
            let preset_idx = knob_index(ctx, 1) % 3;
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, selected);
            let (from_label, to_label) = match preset_idx {
                0 => ("From", "To"),
                1 => ("List", "Grid"),
                _ => ("Min", "Max"),
            };
            let status = format!("{from_label} → {to_label} ({:.0}%)", progress * 100.0);
            draw_stage_header(ctx, id, Some(&status));

            let th_w = stage.size.x.min(420.0);
            let th_h = 84.0_f32.min(stage.size.y);
            let th_r = Rect::new(
                o.x + (stage.size.x - th_w) * 0.5,
                o.y + (stage.size.y - th_h) * 0.5,
                th_w,
                th_h,
            );
            let desc =
                TransitionHelperDesc::new(th_r, from_label, to_label).with_progress(progress);
            let out =
                emit_transition_helper_with_shaper(node, &desc, state, |text, origin, size| {
                    ctx.canvas.shape(text, origin, size)
                });
            ctx.canvas.widget_output(id, node, &out);
        }
        WidgetCatalogId::SplashScreen => {
            let progress = ctx.knob(0).clamp(0.0, 1.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, selected);
            let pct = (progress * 100.0).round() as u32;
            let header_status = format!("{pct}%");
            draw_stage_header(ctx, id, Some(&header_status));

            let boot_status = if progress < 0.25 {
                format!("Initializing GPU adapter ({pct}%)...")
            } else if progress < 0.55 {
                format!("Compiling WGSL pipelines ({pct}%)...")
            } else if progress < 0.85 {
                format!("Warming glyph atlas ({pct}%)...")
            } else if progress < 1.0 {
                format!("Restoring workspace layout ({pct}%)...")
            } else {
                "Ready — launching Unbound Studio (100%)".to_owned()
            };
            let sp_w = stage.size.x.min(420.0);
            let sp_h = 156.0_f32.min(stage.size.y);
            let sp_r = Rect::new(
                o.x + (stage.size.x - sp_w) * 0.5,
                o.y + (stage.size.y - sp_h) * 0.5,
                sp_w,
                sp_h,
            );
            let desc = SplashScreenDesc::new(sp_r, "Unbound Studio")
                .with_status(boot_status)
                .with_progress(progress);
            let out = emit_splash_screen_with_shaper(node, &desc, state, |text, origin, size| {
                ctx.canvas.shape(text, origin, size)
            });
            ctx.canvas.widget_output(id, node, &out);
        }
        _ => return false,
    }

    true
}
