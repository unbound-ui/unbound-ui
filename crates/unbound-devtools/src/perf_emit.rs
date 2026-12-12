//! DevTools `Performance` 顶层面板及三大二级子视图（`Timeline`、`Memory & VRAM`、`Frame Capture`）
//! 的 Direct-Rect 纯函数发射器。
//!
//! 布局遵循响应式自适应原则：
//! * 宽屏（`panel_rect.size.x >= 720.0`）自动采用主副双栏布局，TLSF 显存格子图展开为 `16x8`（128 格）矩阵；
//! * 窄停靠栏（`< 720.0`）自动堆叠为单列流式卡片，TLSF 显存格子图折叠为 `48` 格紧凑色带条。

use unbound_gpu::{TlsfBlockState, TlsfTopologySnapshot};
use unbound_icons::FluentIcon;
use unbound_input::{ClipRect, CursorKind, DEBUG_LAYER, HitRegion};
use unbound_math::Rect;
use unbound_theme::Token;

use unbound_widgets::WidgetOutput;
use unbound_widgets::ergonomics::{AlignX, AlignY};
use unbound_widgets::performance_monitor::{
    DEFAULT_PERF_BUDGET_MS, FrameCaptureSnapshot, MetricAvailability, RamLedger, TelemetryMode,
    VramLedgerSnapshot,
};
use unbound_widgets::primitive::{outlined, surface};

use super::emit::{
    SpanTextEmitter, emit_kv_row, push_fluent_icon, push_rgba_rect, rect_intersects_y,
    truncate_ascii_or_chars,
};
use super::{
    DEVTOOLS_PERF_HISTORY_CAPACITY, DevToolsSnapshot, DevToolsSpanSection, DevToolsState,
    DevToolsStrings, PerformanceSubView, devtools_capture_pass_row_key,
    devtools_capture_primitive_jump_key, devtools_capture_primitive_row_key,
    devtools_perf_capture_frame_key, devtools_perf_open_vram_inspector_key,
    devtools_perf_record_key, devtools_perf_refresh_tlsf_key, devtools_perf_subview_key,
};

/// Performance 子视图工具条高度（逻辑像素）。
pub(super) const PERF_SUB_TOOLBAR_HEIGHT: f32 = 32.0;
/// 宽屏主副双栏布局切换阈值（逻辑像素）。
const PERF_WIDE_THRESHOLD: f32 = 720.0;
/// 宽屏 TLSF 矩阵格子数（`16x8`）。
const TLSF_WIDE_BUCKETS: usize = 128;
/// 窄停靠栏 TLSF 紧凑色带格子数。
const TLSF_NARROW_BUCKETS: usize = 48;
/// Frame Capture 图元列表单帧渲染上限（防超大场景面板掉帧）。
const MAX_DISPLAYED_CAPTURED_PRIMITIVES: usize = 64;

const WORKSPACE_PAD: f32 = 10.0;
const CARD_GAP: f32 = 10.0;
const CARD_PAD: f32 = 8.0;
const HEADER_H: f32 = 22.0;
const ROW_H: f32 = 20.0;
const ROW_GAP: f32 = 4.0;
const CHART_H: f32 = 104.0;
const STAGE_BAR_H: f32 = 16.0;

// 帧耗时柱状图与预算线色板。
const BAR_GOOD_RGBA: [u8; 4] = [34, 197, 94, 224];
const BAR_WARN_RGBA: [u8; 4] = [245, 158, 11, 228];
const BAR_BAD_RGBA: [u8; 4] = [239, 68, 68, 236];
const BUDGET_LINE_RGBA: [u8; 4] = [239, 68, 68, 215];

// CPU 5 阶段堆叠条色板（Tick / View / Layout / Upload / Render）。
const CPU_STAGE_COLORS: [[u8; 4]; 5] = [
    [56, 189, 248, 230],
    [99, 102, 241, 230],
    [168, 85, 247, 230],
    [245, 158, 11, 230],
    [34, 197, 94, 230],
];

// GPU 5 阶段堆叠条色板（Scatter / Cull / Sort / Indirect / Graphics）。
const GPU_STAGE_COLORS: [[u8; 4]; 5] = [
    [14, 165, 233, 230],
    [20, 184, 166, 230],
    [234, 179, 8, 230],
    [249, 115, 22, 230],
    [236, 72, 153, 230],
];

// TLSF 三态格子图色板（Allocated 主题蓝 / Quarantined 琥珀 / Free 中性灰）。
const TLSF_ALLOCATED_RGBA: [u8; 4] = [56, 132, 255, 235];
const TLSF_QUARANTINED_RGBA: [u8; 4] = [245, 158, 11, 235];
const TLSF_FREE_RGBA: [u8; 4] = [110, 116, 128, 92];

/// 发射 Performance 面板顶部二级子视图工具条（子视图 Tab + TelemetryMode 徽章 + 操作按钮）。
pub(super) fn emit_perf_sub_toolbar(
    bar_rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if bar_rect.size.x <= 2.0 || bar_rect.size.y <= 2.0 {
        return;
    }

    out.primitives
        .push(surface(*bar_rect, 0.0, Token::SURFACE_RAISED, z_bg));
    out.primitives.push(surface(
        Rect::new(
            bar_rect.origin.x,
            bar_rect.max().y - 1.0,
            bar_rect.size.x,
            1.0,
        ),
        0.0,
        Token::DIVIDER,
        z_bg + 1,
    ));

    let strings = DevToolsStrings::for_locale(state.locale);
    let pad_x = 8.0;
    let gap = 4.0;
    let btn_h = (bar_rect.size.y - 8.0).clamp(18.0, 24.0);
    let btn_y = bar_rect.origin.y + (bar_rect.size.y - btn_h) * 0.5;

    // 1. 右侧：TelemetryMode 徽章 + Record/Stop + Capture Frame + Refresh VRAM。
    let (mode_label, mode_fill, mode_border, mode_fg) = match snapshot.telemetry_mode {
        TelemetryMode::Off => (
            strings.perf_mode_off,
            Token::SURFACE_SUNKEN,
            Token::OUTLINE,
            Token::TEXT_SECONDARY,
        ),
        TelemetryMode::Live => (
            strings.perf_mode_live,
            Token::SUCCESS_SOFT,
            Token::SUCCESS,
            Token::SUCCESS,
        ),
        TelemetryMode::Recording => (
            strings.perf_mode_recording,
            Token::ERROR_SOFT,
            Token::ERROR,
            Token::ERROR,
        ),
    };

    let record_label = if snapshot.is_recording {
        strings.perf_stop
    } else {
        strings.perf_record
    };

    let compact = bar_rect.size.x < 560.0;
    let mut right_x = bar_rect.max().x - pad_x;

    // 从右向左排布 Fluent 2 Subtle 风格操作按钮，确保窄屏下不相互覆盖。
    let record_icon = if snapshot.is_recording {
        FluentIcon::Stop
    } else {
        FluentIcon::Dot
    };
    let actions = [
        (
            devtools_perf_refresh_tlsf_key(),
            strings.perf_refresh_vram,
            FluentIcon::Refresh,
            false,
            false,
        ),
        (
            devtools_perf_capture_frame_key(),
            strings.perf_capture_frame,
            FluentIcon::Image,
            false,
            false,
        ),
        (
            devtools_perf_record_key(),
            record_label,
            record_icon,
            snapshot.is_recording,
            true,
        ),
    ];

    for (key, label, icon, recording, is_record_btn) in actions {
        let icon_only = compact && !is_record_btn;
        let desired_w = if icon_only {
            26.0
        } else {
            (emitter.measure_width(label, 11.0, 600) + 30.0)
                .clamp(54.0, if compact { 90.0 } else { 118.0 })
        };
        let btn_x = right_x - desired_w;
        if btn_x < bar_rect.origin.x + 148.0 {
            break;
        }
        let rect = Rect::new(btn_x, btn_y, desired_w, btn_h);
        let hovered = state.hovered_key == Some(key);
        let (icon_fg, text_fg) = if recording {
            out.primitives
                .push(surface(rect, 4.0, Token::ERROR_SOFT, z_bg + 2));
            (Token::ERROR, Token::ERROR)
        } else if hovered {
            out.primitives
                .push(surface(rect, 4.0, Token::CONTROL_HOVER, z_bg + 2));
            (
                if is_record_btn {
                    Token::ERROR
                } else {
                    Token::TEXT_PRIMARY
                },
                Token::TEXT_PRIMARY,
            )
        } else {
            (
                if is_record_btn {
                    Token::ERROR
                } else {
                    Token::TEXT_SECONDARY
                },
                Token::TEXT_PRIMARY,
            )
        };

        if icon_only {
            push_fluent_icon(out, icon, rect, 13.0, icon_fg, z_text);
        } else {
            let icon_rect = Rect::new(rect.origin.x + 6.0, rect.origin.y, 13.0, rect.size.y);
            let label_rect = Rect::new(
                icon_rect.max().x + 4.0,
                rect.origin.y,
                (rect.max().x - icon_rect.max().x - 8.0).max(0.0),
                rect.size.y,
            );
            push_fluent_icon(out, icon, icon_rect, 12.5, icon_fg, z_text);
            emitter.push_plain(
                out,
                label,
                label_rect,
                10.5,
                if recording { 600 } else { 500 },
                AlignX::Left,
                AlignY::Middle,
                text_fg,
                z_text,
            );
        }
        out.sub_hits.push(
            HitRegion::new(key, DEBUG_LAYER, u32::from(z_text + 1), rect)
                .with_cursor(CursorKind::Pointer),
        );
        right_x = btn_x - gap;
    }

    // 紧挨操作按钮左侧放置 TelemetryMode 状态徽章。
    let badge_w = (emitter.measure_width(mode_label, 10.0, 600) + 14.0).clamp(38.0, 80.0);
    if right_x - badge_w > bar_rect.origin.x + 150.0 {
        let badge_rect = Rect::new(right_x - badge_w, btn_y + 1.0, badge_w, btn_h - 2.0);
        out.primitives.push(outlined(
            badge_rect,
            10.0,
            mode_fill,
            mode_border,
            1.0,
            0.0,
            z_bg + 2,
        ));
        emitter.push_plain(
            out,
            mode_label,
            badge_rect,
            10.0,
            600,
            AlignX::Center,
            AlignY::Middle,
            mode_fg,
            z_text,
        );
        right_x = badge_rect.origin.x - gap * 2.0;
    }

    // 2. 左侧：三大子视图 Tab（Timeline | Memory & VRAM | Frame Capture）。
    let left_start = bar_rect.origin.x + pad_x;
    let avail_tabs_w = (right_x - left_start).max(0.0);
    let tab_count = PerformanceSubView::ALL.len() as f32;
    let max_tab_w = ((avail_tabs_w - gap * (tab_count - 1.0)) / tab_count.max(1.0)).max(0.0);
    let mut cur_x = left_start;
    for view in PerformanceSubView::ALL {
        let label = view.localized_label(strings);
        let desired_w = (emitter.measure_width(label, 10.5, 500) + 16.0).clamp(52.0, 126.0);
        let tab_w = desired_w.min(max_tab_w).min((right_x - cur_x).max(0.0));
        if tab_w < 16.0 {
            break;
        }
        let tab_key = devtools_perf_subview_key(view);
        let tab_rect = Rect::new(cur_x, bar_rect.origin.y + 1.0, tab_w, bar_rect.size.y - 2.0);
        let active = state.active_perf_view == view;
        let hovered = state.hovered_key == Some(tab_key);
        if hovered && !active {
            out.primitives.push(surface(
                Rect::new(tab_rect.origin.x, btn_y, tab_w, btn_h),
                4.0,
                Token::CONTROL_HOVER,
                z_bg + 2,
            ));
        }
        if active {
            out.primitives.push(surface(
                Rect::new(
                    tab_rect.origin.x + 4.0,
                    bar_rect.max().y - 2.5,
                    (tab_w - 8.0).max(4.0),
                    2.0,
                ),
                1.0,
                Token::PRIMARY,
                z_bg + 3,
            ));
        }
        emitter.push_plain(
            out,
            label,
            tab_rect,
            11.0,
            if active { 600 } else { 500 },
            AlignX::Center,
            AlignY::Middle,
            if active || hovered {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(tab_key, DEBUG_LAYER, u32::from(z_text + 1), tab_rect)
                .with_cursor(CursorKind::Pointer),
        );
        cur_x += tab_w + gap;
    }
}

/// 发射 Performance 主工作区滚动内容，返回实际内容总高度（用于滚动范围钳制）。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_perf_workspace(
    workspace_rect: &Rect,
    panel_width: f32,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    if workspace_rect.size.x <= 4.0 || workspace_rect.size.y <= 4.0 {
        return 0.0;
    }
    let clip = ClipRect::new(*workspace_rect);
    let strings = DevToolsStrings::for_locale(state.locale);
    let wide = panel_width >= PERF_WIDE_THRESHOLD && workspace_rect.size.x >= 560.0;
    let scroll_y = if state.perf_scroll_y.is_finite() {
        state.perf_scroll_y.max(0.0)
    } else {
        0.0
    };
    let content_x = workspace_rect.origin.x + WORKSPACE_PAD;
    let content_w = (workspace_rect.size.x - WORKSPACE_PAD * 2.0).max(0.0);
    let origin_y = workspace_rect.origin.y + WORKSPACE_PAD - scroll_y;

    let end_y = match state.active_perf_view {
        PerformanceSubView::Timeline => emit_timeline_subview(
            workspace_rect,
            content_x,
            origin_y,
            content_w,
            wide,
            snapshot,
            state,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        ),
        PerformanceSubView::MemoryVram => emit_memory_vram_subview(
            workspace_rect,
            content_x,
            origin_y,
            content_w,
            wide,
            snapshot,
            state,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        ),
        PerformanceSubView::FrameCapture => emit_frame_capture_subview(
            workspace_rect,
            content_x,
            origin_y,
            content_w,
            wide,
            snapshot,
            state,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        ),
    };

    (end_y - origin_y + WORKSPACE_PAD * 2.0).max(0.0)
}

/// 发射 `Timeline` 子视图（KPI 卡片、120 帧柱状图 + 预算红线、CPU/GPU 5 阶段堆叠条与最近录制摘要）。
#[expect(clippy::too_many_arguments)]
fn emit_timeline_subview(
    viewport: &Rect,
    x: f32,
    mut y: f32,
    w: f32,
    wide: bool,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let stats = &state.perf_stats;
    let perf = snapshot.perf;
    let avg_work = if stats.avg_frame_ms > 0.0 {
        stats.avg_frame_ms
    } else {
        perf.frame_ms
    };
    let gpu_text = stats.gpu_timing.map_or_else(
        || strings.perf_na.to_owned(),
        |g| format!("{:.2} ms", g.total_ms),
    );
    let kpis = [
        (strings.perf_fps, format!("{:.1}", perf.fps)),
        (
            strings.perf_fps_1_low,
            if stats.fps_1_percent_low > 0.0 {
                format!("{:.1}", stats.fps_1_percent_low)
            } else {
                "-".to_owned()
            },
        ),
        (
            strings.perf_p95_work,
            format!("{:.2} ms", stats.p95_frame_ms),
        ),
        (strings.perf_avg_work, format!("{avg_work:.2} ms")),
        (strings.perf_gpu_total, gpu_text),
    ];

    // 1. 顶部 KPI 指标卡行（宽屏 5 列横排，窄栏自动折为 2 列）。
    let cols = if wide {
        5
    } else if w >= 320.0 {
        3
    } else {
        2
    };
    let kpi_gap = 6.0;
    let kpi_h = 46.0;
    let kpi_w = ((w - kpi_gap * ((cols - 1) as f32)) / (cols as f32)).max(40.0);
    for (idx, (label, value)) in kpis.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cx = x + (col as f32) * (kpi_w + kpi_gap);
        let cy = y + (row as f32) * (kpi_h + kpi_gap);
        let card = Rect::new(cx, cy, kpi_w, kpi_h);
        if rect_intersects_y(card, *viewport) {
            out.primitives.push(outlined(
                card,
                5.0,
                Token::CARD_BG,
                Token::CARD_BORDER,
                1.0,
                0.0,
                z_base,
            ));
            emitter.push_plain(
                out,
                label,
                Rect::new(cx + 8.0, cy + 5.0, (kpi_w - 16.0).max(0.0), 14.0),
                9.5,
                500,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            emitter.push_plain(
                out,
                value,
                Rect::new(cx + 8.0, cy + 21.0, (kpi_w - 16.0).max(0.0), 20.0),
                13.0,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
            );
        }
    }
    let kpi_rows = kpis.len().div_ceil(cols);
    y += (kpi_rows as f32) * kpi_h + (kpi_rows.saturating_sub(1) as f32) * kpi_gap + CARD_GAP;

    // 2. 主副双栏或单列堆叠：左侧帧历史图 + CPU/GPU 5 阶段堆叠条，右侧最近录制摘要。
    if wide {
        let left_w = ((w - CARD_GAP) * 0.62).floor();
        let right_w = (w - CARD_GAP - left_w).max(0.0);
        let left_end = emit_timeline_charts_and_stages(
            viewport, x, y, left_w, snapshot, state, strings, z_base, z_text, out, emitter,
        );
        let right_end = emit_last_recording_card(
            viewport,
            x + left_w + CARD_GAP,
            y,
            right_w,
            snapshot,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        left_end.max(right_end)
    } else {
        y = emit_timeline_charts_and_stages(
            viewport, x, y, w, snapshot, state, strings, z_base, z_text, out, emitter,
        );
        y += CARD_GAP;
        emit_last_recording_card(
            viewport, x, y, w, snapshot, strings, clip, z_base, z_text, out, emitter,
        )
    }
}

/// 发射 120 帧耗时柱状图（带预算红线）以及 CPU 5 阶段 + GPU 5 阶段堆叠分解条。
#[expect(clippy::too_many_arguments)]
fn emit_timeline_charts_and_stages(
    viewport: &Rect,
    x: f32,
    mut y: f32,
    w: f32,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let stats = &state.perf_stats;
    let budget_ms = if stats.budget_ms.is_finite() && stats.budget_ms > 0.1 {
        stats.budget_ms
    } else {
        DEFAULT_PERF_BUDGET_MS
    };

    // 120 帧耗时柱状图卡片。
    let chart_card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + CHART_H;
    let chart_card = Rect::new(x, y, w, chart_card_h);
    if rect_intersects_y(chart_card, *viewport) {
        out.primitives.push(outlined(
            chart_card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        emitter.push_plain(
            out,
            strings.perf_frame_chart,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );

        let plot_rect = Rect::new(
            x + CARD_PAD,
            y + CARD_PAD + HEADER_H + 6.0,
            (w - CARD_PAD * 2.0).max(0.0),
            CHART_H,
        );
        out.primitives.push(outlined(
            plot_rect,
            4.0,
            Token::SURFACE_SUNKEN,
            Token::DIVIDER,
            1.0,
            0.0,
            z_base + 1,
        ));

        let plot_x = plot_rect.origin.x + 4.0;
        let plot_y = plot_rect.origin.y + 4.0;
        let plot_w = (plot_rect.size.x - 8.0).max(0.0);
        let plot_h = (plot_rect.size.y - 8.0).max(0.0);
        if plot_w > 4.0 && plot_h > 4.0 {
            let max_scale = (budget_ms * 2.0).max(stats.max_frame_ms * 1.15).max(16.7);
            let samples: Vec<f32> = if stats.frame_time_history_ms.is_empty() {
                if snapshot.perf.frame_ms > 0.0 {
                    vec![snapshot.perf.frame_ms]
                } else {
                    Vec::new()
                }
            } else {
                stats.frame_time_history_ms.iter().copied().collect()
            };
            let cap = DEVTOOLS_PERF_HISTORY_CAPACITY.max(samples.len()).max(1);
            let slot_w = plot_w / (cap as f32);
            let bar_w = (slot_w * 0.78).max(1.0);
            let start_slot = cap.saturating_sub(samples.len());
            for (idx, &ms) in samples.iter().enumerate() {
                let ratio = (ms / max_scale).clamp(0.0, 1.0);
                let bh = (plot_h * ratio).max(1.5);
                let bx = plot_x + ((start_slot + idx) as f32) * slot_w;
                let by = plot_y + plot_h - bh;
                let rgba = if ms <= budget_ms * 0.55 {
                    BAR_GOOD_RGBA
                } else if ms <= budget_ms {
                    BAR_WARN_RGBA
                } else {
                    BAR_BAD_RGBA
                };
                push_rgba_rect(
                    &mut out.primitives,
                    Rect::new(bx, by, bar_w, bh),
                    rgba,
                    0.0,
                    z_base + 2,
                );
            }

            // 目标预算红线。
            let budget_y = plot_y + plot_h * (1.0 - (budget_ms / max_scale).clamp(0.0, 1.0));
            push_rgba_rect(
                &mut out.primitives,
                Rect::new(plot_x, budget_y, plot_w, 1.5),
                BUDGET_LINE_RGBA,
                0.0,
                z_base + 3,
            );
            let budget_tag = format!("{} {budget_ms:.1}ms", strings.perf_budget_prefix);
            emitter.push_plain(
                out,
                &budget_tag,
                Rect::new(plot_x + 4.0, (budget_y - 13.0).max(plot_y), 96.0, 12.0),
                8.5,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::ERROR,
                z_text,
            );
        }
    }
    y += chart_card_h + CARD_GAP;

    // CPU 5 阶段堆叠分解条卡片。
    let cpu = stats.cpu_timing;
    let cpu_stages = [
        ("Tick", cpu.tick_ms.max(0.0), CPU_STAGE_COLORS[0]),
        ("View", cpu.view_ms.max(0.0), CPU_STAGE_COLORS[1]),
        ("Layout", cpu.layout_ms.max(0.0), CPU_STAGE_COLORS[2]),
        ("Upload", cpu.upload_ms.max(0.0), CPU_STAGE_COLORS[3]),
        ("Render", cpu.render_ms.max(0.0), CPU_STAGE_COLORS[4]),
    ];
    y = emit_stage_breakdown_card(
        viewport,
        x,
        y,
        w,
        strings.perf_cpu_stages,
        &cpu_stages,
        None,
        z_base,
        z_text,
        out,
        emitter,
    );
    y += CARD_GAP;

    // GPU 5 阶段堆叠分解条卡片。
    if let Some(gpu) = stats.gpu_timing {
        let gpu_stages = [
            ("Scatter", gpu.scatter_ms.max(0.0), GPU_STAGE_COLORS[0]),
            ("Cull", gpu.cull_ms.max(0.0), GPU_STAGE_COLORS[1]),
            ("Sort", gpu.sort_ms.max(0.0), GPU_STAGE_COLORS[2]),
            ("Indirect", gpu.indirect_ms.max(0.0), GPU_STAGE_COLORS[3]),
            ("Graphics", gpu.graphics_ms.max(0.0), GPU_STAGE_COLORS[4]),
        ];
        emit_stage_breakdown_card(
            viewport,
            x,
            y,
            w,
            strings.perf_gpu_stages,
            &gpu_stages,
            None,
            z_base,
            z_text,
            out,
            emitter,
        )
    } else {
        emit_stage_breakdown_card(
            viewport,
            x,
            y,
            w,
            strings.perf_gpu_stages,
            &[],
            Some(strings.perf_no_gpu_timing),
            z_base,
            z_text,
            out,
            emitter,
        )
    }
}

/// 发射单个 CPU / GPU 5 阶段堆叠条与图例卡片。
#[expect(clippy::too_many_arguments)]
fn emit_stage_breakdown_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    stages: &[(&str, f32, [u8; 4])],
    empty_hint: Option<&str>,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let total_ms: f32 = stages.iter().map(|(_, v, _)| *v).sum();
    let legend_rows = if stages.is_empty() { 1 } else { 2 };
    let card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + STAGE_BAR_H + 8.0 + (legend_rows as f32) * 16.0;
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        let header_title = if stages.is_empty() {
            title.to_owned()
        } else {
            format!("{title} ({total_ms:.2} ms)")
        };
        emitter.push_plain(
            out,
            &header_title,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );

        let bar_rect = Rect::new(
            x + CARD_PAD,
            y + CARD_PAD + HEADER_H + 6.0,
            (w - CARD_PAD * 2.0).max(0.0),
            STAGE_BAR_H,
        );
        out.primitives
            .push(surface(bar_rect, 3.0, Token::SURFACE_SUNKEN, z_base + 1));

        if let Some(hint) = empty_hint {
            emitter.push_plain(
                out,
                hint,
                Rect::new(
                    bar_rect.origin.x,
                    bar_rect.max().y + 6.0,
                    bar_rect.size.x,
                    16.0,
                ),
                10.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
        } else {
            if total_ms > 1e-4 && bar_rect.size.x > 2.0 {
                let mut cur_x = bar_rect.origin.x;
                for &(_, ms, rgba) in stages {
                    if ms <= 0.0 {
                        continue;
                    }
                    let seg_w = (bar_rect.size.x * (ms / total_ms))
                        .min((bar_rect.max().x - cur_x).max(0.0));
                    if seg_w > 0.5 {
                        push_rgba_rect(
                            &mut out.primitives,
                            Rect::new(cur_x, bar_rect.origin.y, seg_w, bar_rect.size.y),
                            rgba,
                            0.0,
                            z_base + 2,
                        );
                        cur_x += seg_w;
                    }
                }
            }

            // 两行紧凑图例（每行最多 3 项）。
            let legend_y = bar_rect.max().y + 6.0;
            let cols = 3usize;
            let item_w = (bar_rect.size.x / (cols as f32)).max(48.0);
            for (idx, &(name, ms, rgba)) in stages.iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let ix = bar_rect.origin.x + (col as f32) * item_w;
                let iy = legend_y + (row as f32) * 16.0;
                push_rgba_rect(
                    &mut out.primitives,
                    Rect::new(ix, iy + 4.0, 8.0, 8.0),
                    rgba,
                    2.0,
                    z_base + 2,
                );
                let text = format!("{name} {ms:.2}ms");
                emitter.push_plain(
                    out,
                    &text,
                    Rect::new(ix + 12.0, iy, (item_w - 14.0).max(0.0), 16.0),
                    9.5,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
            }
        }
    }
    y + card_h
}

/// 发射最近一次录制摘要卡片。
#[expect(clippy::too_many_arguments)]
fn emit_last_recording_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    snapshot: &DevToolsSnapshot,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let rows: Vec<(&str, String)> = if let Some(rec) = snapshot.last_recording.as_ref() {
        let gpu_avg = rec
            .avg_gpu_ms
            .map_or_else(|| strings.perf_na.to_owned(), |v| format!("{v:.2} ms"));
        vec![
            (
                strings.perf_rec_duration,
                format!("{:.0} ms", rec.duration_ms),
            ),
            (
                strings.perf_rec_frames,
                format!(
                    "{} {} / {} {}",
                    rec.active_frame_count,
                    strings.perf_rec_active_word,
                    rec.frame_count,
                    strings.perf_rec_total_word,
                ),
            ),
            (
                strings.perf_rec_dropped,
                format!(
                    "{} ({}: {})",
                    rec.dropped_frame_count,
                    strings.perf_rec_spikes_word,
                    rec.spikes.len()
                ),
            ),
            (
                strings.perf_rec_fps_1_low,
                format!("{:.1} / {:.1}", rec.avg_fps, rec.fps_1_percent_low),
            ),
            (
                strings.perf_rec_avg_p95_max,
                format!(
                    "{:.2} / {:.2} / {:.2} ms",
                    rec.avg_work_ms, rec.p95_work_ms, rec.max_work_ms
                ),
            ),
            (strings.perf_rec_avg_gpu, gpu_avg),
            (
                strings.perf_rec_peak_prims_draws,
                format!("{} / {}", rec.peak_primitives, rec.peak_draw_calls),
            ),
            (
                strings.perf_rec_total_upload,
                format_bytes(rec.total_upload_bytes),
            ),
        ]
    } else {
        Vec::new()
    };

    let body_h = if rows.is_empty() {
        28.0
    } else {
        (rows.len() as f32) * (ROW_H + ROW_GAP)
    };
    let card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + body_h;
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        emitter.push_plain(
            out,
            strings.perf_last_recording,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        let mut cur_y = y + CARD_PAD + HEADER_H + 6.0;
        if rows.is_empty() {
            emitter.push_plain(
                out,
                strings.perf_rec_empty_hint,
                Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), 22.0),
                10.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
        } else {
            for (k, v) in &rows {
                let row_rect = Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), ROW_H);
                emit_kv_row(
                    row_rect,
                    k,
                    v,
                    DevToolsSpanSection::Perf,
                    clip,
                    z_text,
                    out,
                    emitter,
                );
                cur_y += ROW_H + ROW_GAP;
            }
        }
    }
    y + card_h
}

/// 发射 `Memory & VRAM` 子视图（进程 RAM 卡片、GPU VRAM 分类账卡片与交互式 TLSF 显存格子图）。
#[expect(clippy::too_many_arguments)]
fn emit_memory_vram_subview(
    viewport: &Rect,
    x: f32,
    mut y: f32,
    w: f32,
    wide: bool,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    if wide {
        let left_w = ((w - CARD_GAP) * 0.46).floor();
        let right_w = (w - CARD_GAP - left_w).max(0.0);
        let left_end = emit_ram_card(
            viewport,
            x,
            y,
            left_w,
            snapshot.ram_ledger.as_ref(),
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        let vram_end = emit_vram_card(
            viewport,
            x + left_w + CARD_GAP,
            y,
            right_w,
            snapshot.vram_ledger.as_ref(),
            state,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        let tlsf_end = emit_tlsf_grid_card(
            viewport,
            x + left_w + CARD_GAP,
            vram_end + CARD_GAP,
            right_w,
            true,
            snapshot.tlsf_topology.as_ref(),
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        left_end.max(tlsf_end)
    } else {
        y = emit_ram_card(
            viewport,
            x,
            y,
            w,
            snapshot.ram_ledger.as_ref(),
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        y += CARD_GAP;
        y = emit_vram_card(
            viewport,
            x,
            y,
            w,
            snapshot.vram_ledger.as_ref(),
            state,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        y += CARD_GAP;
        emit_tlsf_grid_card(
            viewport,
            x,
            y,
            w,
            false,
            snapshot.tlsf_topology.as_ref(),
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        )
    }
}

/// 发射进程 RAM 与框架子系统账本卡片（不可用时显式展示 `Unavailable (reason)`）。
#[expect(clippy::too_many_arguments)]
fn emit_ram_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    ram_opt: Option<&RamLedger>,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let default_ram = RamLedger::default();
    let ram = ram_opt.unwrap_or(&default_ram);

    let mut rows: Vec<(&str, String)> = Vec::new();
    if let Some(unavail) = format_unavailable(&ram.process_availability, strings) {
        rows.push((strings.perf_process_ram, unavail));
    } else {
        rows.push((
            strings.perf_working_set,
            format_opt_bytes(ram.working_set_bytes),
        ));
        rows.push((
            strings.perf_private_bytes,
            format_opt_bytes(ram.private_bytes),
        ));
        rows.push((
            strings.perf_peak_bytes,
            format_opt_bytes(ram.peak_working_set_bytes),
        ));
    }

    // 框架可控子系统账本明细。
    rows.push((strings.perf_ram_ui_world, format_bytes(ram.ui_world_bytes)));
    rows.push((
        strings.perf_ram_layout_cache,
        format_bytes(ram.layout_cache_bytes),
    ));
    rows.push((
        strings.perf_ram_glyph_cache,
        format_bytes(ram.glyph_cache_bytes),
    ));
    rows.push((
        strings.perf_ram_scene_buffer,
        format_bytes(ram.scene_buffer_bytes),
    ));
    rows.push((
        strings.perf_ram_resource_cache,
        format_bytes(ram.resource_cache_bytes),
    ));
    rows.push((
        strings.perf_framework_ledger,
        format_bytes(ram.framework_tracked_total_bytes()),
    ));

    // 宿主分配器状态。
    if let Some(unavail) = format_unavailable(&ram.allocator.availability, strings) {
        rows.push((strings.perf_allocator, unavail));
    } else {
        let name = ram
            .allocator
            .allocator_name
            .as_deref()
            .unwrap_or(strings.perf_ram_custom_alloc);
        let alloc_str = format!(
            "{name}: {} / {} {}",
            format_opt_bytes(ram.allocator.allocated_bytes),
            strings.perf_ram_peak_word,
            format_opt_bytes(ram.allocator.peak_allocated_bytes)
        );
        rows.push((strings.perf_allocator, alloc_str));
    }

    let card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + (rows.len() as f32) * (ROW_H + ROW_GAP);
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        emitter.push_plain(
            out,
            strings.perf_process_ram,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        let mut cur_y = y + CARD_PAD + HEADER_H + 6.0;
        for (k, v) in &rows {
            let row_rect = Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), ROW_H);
            emit_kv_row(
                row_rect,
                k,
                v,
                DevToolsSpanSection::Perf,
                clip,
                z_text,
                out,
                emitter,
            );
            cur_y += ROW_H + ROW_GAP;
        }
    }
    y + card_h
}

/// 发射 GPU VRAM 驱动预算与 `GpuMemoryLedger` 分类账卡片。
#[expect(clippy::too_many_arguments)]
fn emit_vram_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    vram_opt: Option<&VramLedgerSnapshot>,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let default_vram = VramLedgerSnapshot::default();
    let snap = vram_opt.unwrap_or(&default_vram);
    let ledger = &snap.ledger;

    let mut rows: Vec<(&str, String)> = Vec::new();
    if let Some(unavail) = format_unavailable(&snap.availability, strings) {
        rows.push((strings.perf_driver_budget, unavail));
    } else {
        rows.push((
            strings.perf_driver_budget,
            format!(
                "{} / {}",
                format_bytes(snap.vram.usage_bytes),
                format_bytes(snap.vram.budget_bytes)
            ),
        ));
        rows.push((
            strings.perf_vram_device_local,
            format_bytes(snap.vram.device_local_total_bytes),
        ));
    }
    rows.push((
        strings.perf_vram_persistent_pool,
        format!(
            "{} / {}",
            format_bytes(ledger.persistent_pool_used_bytes),
            format_bytes(ledger.persistent_pool_bytes)
        ),
    ));
    rows.push((
        strings.perf_quarantined,
        format_bytes(ledger.quarantined_bytes),
    ));
    rows.push((
        strings.perf_vram_transient_ring,
        format!(
            "{} / {}",
            format_bytes(ledger.transient_ring_used_bytes),
            format_bytes(ledger.transient_ring_bytes)
        ),
    ));
    rows.push((
        strings.perf_vram_staging,
        format_bytes(ledger.staging_bytes),
    ));
    rows.push((
        strings.perf_vram_atlases,
        format_bytes(
            ledger
                .glyph_atlas_bytes
                .saturating_add(ledger.image_atlas_bytes)
                .saturating_add(ledger.tile_atlas_bytes)
                .saturating_add(ledger.bc7_atlas_bytes),
        ),
    ));
    rows.push((
        strings.perf_vram_surfaces,
        format_bytes(
            ledger
                .external_texture_bytes
                .saturating_add(ledger.custom_viewport_bytes)
                .saturating_add(ledger.backdrop_blur_bytes)
                .saturating_add(ledger.video_surface_bytes)
                .saturating_add(ledger.swapchain_bytes),
        ),
    ));
    rows.push((
        strings.perf_vram_tracked_total,
        format_bytes(snap.tracked_total_bytes()),
    ));

    let sw_banner_h = if snap.is_software_rasterizer {
        24.0
    } else {
        0.0
    };
    let card_h =
        CARD_PAD * 2.0 + HEADER_H + 6.0 + sw_banner_h + (rows.len() as f32) * (ROW_H + ROW_GAP);
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        let open_label = if w < 340.0 {
            strings.perf_open_vram_short
        } else {
            strings.perf_open_vram_inspector
        };
        let open_btn_w = (emitter.measure_width(open_label, 10.5, 600) + 26.0)
            .clamp(78.0, (w - CARD_PAD * 2.0).max(78.0) * 0.65);
        let open_btn_rect = Rect::new(
            x + w - CARD_PAD - open_btn_w,
            y + CARD_PAD + (HEADER_H - 20.0) * 0.5,
            open_btn_w,
            20.0,
        );
        let title_w = (open_btn_rect.origin.x - (x + CARD_PAD) - 6.0).max(0.0);
        emitter.push_plain(
            out,
            strings.perf_gpu_vram,
            Rect::new(x + CARD_PAD, y + CARD_PAD, title_w, HEADER_H),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        if open_btn_w >= 48.0 && open_btn_rect.origin.x > x + CARD_PAD {
            let open_key = devtools_perf_open_vram_inspector_key();
            let hovered = state.hovered_key == Some(open_key);
            out.primitives.push(outlined(
                open_btn_rect,
                4.0,
                if hovered {
                    Token::CONTROL_HOVER
                } else {
                    Token::PRIMARY_SOFT
                },
                Token::PRIMARY,
                1.0,
                0.0,
                z_base + 1,
            ));
            let icon_rect = Rect::new(
                open_btn_rect.origin.x + 6.0,
                open_btn_rect.origin.y,
                11.0,
                open_btn_rect.size.y,
            );
            push_fluent_icon(
                out,
                FluentIcon::ExternalLink,
                icon_rect,
                11.0,
                Token::PRIMARY,
                z_text,
            );
            emitter.push_plain(
                out,
                open_label,
                Rect::new(
                    icon_rect.max().x + 4.0,
                    open_btn_rect.origin.y,
                    (open_btn_rect.max().x - icon_rect.max().x - 8.0).max(0.0),
                    open_btn_rect.size.y,
                ),
                9.5,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::PRIMARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(open_key, DEBUG_LAYER, u32::from(z_text + 1), open_btn_rect)
                    .with_cursor(CursorKind::Pointer)
                    .with_clip(clip),
            );
        }

        let mut cur_y = y + CARD_PAD + HEADER_H + 6.0;
        if snap.is_software_rasterizer {
            let banner = Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), 20.0);
            out.primitives.push(outlined(
                banner,
                4.0,
                Token::WARNING_SOFT,
                Token::WARNING,
                1.0,
                0.0,
                z_base + 1,
            ));
            emitter.push_plain(
                out,
                strings.perf_software_rasterizer,
                Rect::new(
                    banner.origin.x + 6.0,
                    banner.origin.y,
                    (banner.size.x - 12.0).max(0.0),
                    20.0,
                ),
                9.5,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::WARNING,
                z_text,
            );
            cur_y += sw_banner_h;
        }

        for (k, v) in &rows {
            let row_rect = Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), ROW_H);
            emit_kv_row(
                row_rect,
                k,
                v,
                DevToolsSpanSection::Perf,
                clip,
                z_text,
                out,
                emitter,
            );
            cur_y += ROW_H + ROW_GAP;
        }
    }
    y + card_h
}

/// 发射交互式 TLSF 显存块级格子图卡片（宽屏 `16x8` 128 格矩阵，窄栏 `48` 格紧凑色带条）。
#[expect(clippy::too_many_arguments)]
fn emit_tlsf_grid_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    wide: bool,
    tlsf_opt: Option<&TlsfTopologySnapshot>,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let Some(tlsf) = tlsf_opt else {
        let card_h = CARD_PAD * 2.0 + HEADER_H + 56.0;
        let card = Rect::new(x, y, w, card_h);
        if rect_intersects_y(card, *viewport) {
            out.primitives.push(outlined(
                card,
                6.0,
                Token::CARD_BG,
                Token::CARD_BORDER,
                1.0,
                0.0,
                z_base,
            ));
            emitter.push_plain(
                out,
                strings.perf_tlsf_map,
                Rect::new(
                    x + CARD_PAD,
                    y + CARD_PAD,
                    (w - CARD_PAD * 2.0).max(0.0),
                    HEADER_H,
                ),
                11.0,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
            );
            emitter.push_plain(
                out,
                strings.perf_tlsf_empty,
                Rect::new(
                    x + CARD_PAD,
                    y + CARD_PAD + HEADER_H + 6.0,
                    (w - CARD_PAD * 2.0).max(0.0),
                    18.0,
                ),
                10.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            let btn_rect = Rect::new(
                x + CARD_PAD,
                y + CARD_PAD + HEADER_H + 28.0,
                116.0_f32.min((w - CARD_PAD * 2.0).max(0.0)),
                22.0,
            );
            out.primitives.push(outlined(
                btn_rect,
                4.0,
                Token::PRIMARY_SOFT,
                Token::PRIMARY,
                1.0,
                0.0,
                z_base + 1,
            ));
            emitter.push_plain(
                out,
                strings.perf_refresh_vram,
                btn_rect,
                10.5,
                600,
                AlignX::Center,
                AlignY::Middle,
                Token::PRIMARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_perf_refresh_tlsf_key(),
                    DEBUG_LAYER,
                    u32::from(z_text + 1),
                    btn_rect,
                )
                .with_cursor(CursorKind::Pointer)
                .with_clip(clip),
            );
        }
        return y + card_h;
    };

    let (bucket_count, cols, rows_cnt, grid_h) = if wide {
        (TLSF_WIDE_BUCKETS, 16usize, 8usize, 112.0_f32)
    } else {
        (TLSF_NARROW_BUCKETS, TLSF_NARROW_BUCKETS, 1usize, 26.0_f32)
    };
    let cells = tlsf.project_buckets(bucket_count);

    let metrics = [
        (
            strings.perf_tlsf_capacity_used,
            format!(
                "{} / {}",
                format_bytes(tlsf.capacity_bytes),
                format_bytes(tlsf.used_bytes)
            ),
        ),
        (
            strings.perf_quarantined,
            format_bytes(tlsf.quarantined_bytes),
        ),
        (
            strings.perf_largest_free,
            format_bytes(tlsf.largest_free_bytes),
        ),
        (
            strings.perf_fragmentation,
            format!(
                "{:.1}% ({} {} / {} {})",
                tlsf.fragmentation_ratio * 100.0,
                tlsf.free_block_count,
                strings.perf_tlsf_free_word,
                tlsf.block_count,
                strings.perf_tlsf_blocks_word,
            ),
        ),
    ];

    let legend_h = 18.0;
    let card_h = CARD_PAD * 2.0
        + HEADER_H
        + 6.0
        + grid_h
        + 8.0
        + legend_h
        + 6.0
        + (metrics.len() as f32) * (ROW_H + ROW_GAP);
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        let title = format!("{} (gen #{})", strings.perf_tlsf_map, tlsf.generation);
        emitter.push_plain(
            out,
            &title,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );

        let grid_rect = Rect::new(
            x + CARD_PAD,
            y + CARD_PAD + HEADER_H + 6.0,
            (w - CARD_PAD * 2.0).max(0.0),
            grid_h,
        );
        out.primitives.push(outlined(
            grid_rect,
            4.0,
            Token::SURFACE_SUNKEN,
            Token::DIVIDER,
            1.0,
            0.0,
            z_base + 1,
        ));

        let inner_x = grid_rect.origin.x + 3.0;
        let inner_y = grid_rect.origin.y + 3.0;
        let inner_w = (grid_rect.size.x - 6.0).max(0.0);
        let inner_h = (grid_rect.size.y - 6.0).max(0.0);
        if inner_w > 2.0 && inner_h > 2.0 && cols > 0 && rows_cnt > 0 {
            let cell_gap = if wide { 2.0 } else { 1.0 };
            let cell_w = ((inner_w - cell_gap * ((cols - 1) as f32)) / (cols as f32)).max(1.0);
            let cell_h =
                ((inner_h - cell_gap * ((rows_cnt - 1) as f32)) / (rows_cnt as f32)).max(2.0);
            for (idx, cell) in cells.iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let cx = inner_x + (col as f32) * (cell_w + cell_gap);
                let cy = inner_y + (row as f32) * (cell_h + cell_gap);
                let rgba = match cell.dominant_state {
                    TlsfBlockState::Allocated => TLSF_ALLOCATED_RGBA,
                    TlsfBlockState::Quarantined => TLSF_QUARANTINED_RGBA,
                    TlsfBlockState::Free => TLSF_FREE_RGBA,
                };
                push_rgba_rect(
                    &mut out.primitives,
                    Rect::new(cx, cy, cell_w, cell_h),
                    rgba,
                    if wide { 1.5 } else { 0.0 },
                    z_base + 2,
                );
            }
        }

        // 三态图例行。
        let legend_y = grid_rect.max().y + 8.0;
        let legend_items = [
            (strings.perf_allocated, TLSF_ALLOCATED_RGBA),
            (strings.perf_quarantined, TLSF_QUARANTINED_RGBA),
            (strings.perf_free, TLSF_FREE_RGBA),
        ];
        let seg_w = (grid_rect.size.x / 3.0).max(64.0);
        for (idx, (label, rgba)) in legend_items.iter().enumerate() {
            let lx = grid_rect.origin.x + (idx as f32) * seg_w;
            push_rgba_rect(
                &mut out.primitives,
                Rect::new(lx, legend_y + 4.0, 9.0, 9.0),
                *rgba,
                2.0,
                z_base + 2,
            );
            emitter.push_plain(
                out,
                label,
                Rect::new(lx + 13.0, legend_y, (seg_w - 16.0).max(0.0), legend_h),
                9.5,
                500,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
        }

        let mut cur_y = legend_y + legend_h + 6.0;
        for (k, v) in &metrics {
            let row_rect = Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), ROW_H);
            emit_kv_row(
                row_rect,
                k,
                v,
                DevToolsSpanSection::Perf,
                clip,
                z_text,
                out,
                emitter,
            );
            cur_y += ROW_H + ROW_GAP;
        }
    }
    y + card_h
}

/// 共享 TLSF 块级色带与指标渲染辅助函数（供 `Performance > Memory & VRAM` 与 `VRAM > PersistentPool` 复用）。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_tlsf_block_map(
    x: f32,
    y: f32,
    w: f32,
    wide: bool,
    tlsf: &TlsfTopologySnapshot,
    strings: &DevToolsStrings,
    span_section: DevToolsSpanSection,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let (bucket_count, cols, rows_cnt, grid_h) = if wide {
        (TLSF_WIDE_BUCKETS, 16usize, 8usize, 112.0_f32)
    } else {
        (TLSF_NARROW_BUCKETS, TLSF_NARROW_BUCKETS, 1usize, 26.0_f32)
    };
    let cells = tlsf.project_buckets(bucket_count);

    let grid_rect = Rect::new(x, y, w.max(0.0), grid_h);
    out.primitives.push(outlined(
        grid_rect,
        4.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_base + 1,
    ));

    let inner_x = grid_rect.origin.x + 3.0;
    let inner_y = grid_rect.origin.y + 3.0;
    let inner_w = (grid_rect.size.x - 6.0).max(0.0);
    let inner_h = (grid_rect.size.y - 6.0).max(0.0);
    if inner_w > 2.0 && inner_h > 2.0 && cols > 0 && rows_cnt > 0 {
        let cell_gap = if wide { 2.0 } else { 1.0 };
        let cell_w = ((inner_w - cell_gap * ((cols - 1) as f32)) / (cols as f32)).max(1.0);
        let cell_h = ((inner_h - cell_gap * ((rows_cnt - 1) as f32)) / (rows_cnt as f32)).max(2.0);
        for (idx, cell) in cells.iter().enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let cx = inner_x + (col as f32) * (cell_w + cell_gap);
            let cy = inner_y + (row as f32) * (cell_h + cell_gap);
            let rgba = match cell.dominant_state {
                TlsfBlockState::Allocated => TLSF_ALLOCATED_RGBA,
                TlsfBlockState::Quarantined => TLSF_QUARANTINED_RGBA,
                TlsfBlockState::Free => TLSF_FREE_RGBA,
            };
            push_rgba_rect(
                &mut out.primitives,
                Rect::new(cx, cy, cell_w, cell_h),
                rgba,
                if wide { 1.5 } else { 0.0 },
                z_base + 2,
            );
        }
    }

    let legend_h = 18.0;
    let legend_y = grid_rect.max().y + 8.0;
    let legend_items = [
        (strings.perf_allocated, TLSF_ALLOCATED_RGBA),
        (strings.perf_quarantined, TLSF_QUARANTINED_RGBA),
        (strings.perf_free, TLSF_FREE_RGBA),
    ];
    let seg_w = (grid_rect.size.x / 3.0).max(52.0);
    for (idx, (label, rgba)) in legend_items.iter().enumerate() {
        let lx = grid_rect.origin.x + (idx as f32) * seg_w;
        push_rgba_rect(
            &mut out.primitives,
            Rect::new(lx, legend_y + 4.0, 9.0, 9.0),
            *rgba,
            2.0,
            z_base + 2,
        );
        emitter.push_plain(
            out,
            label,
            Rect::new(lx + 13.0, legend_y, (seg_w - 16.0).max(0.0), legend_h),
            9.5,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
    }

    let metrics = [
        (
            strings.perf_tlsf_capacity_used,
            format!(
                "{} / {}",
                format_bytes(tlsf.capacity_bytes),
                format_bytes(tlsf.used_bytes)
            ),
        ),
        (
            strings.perf_quarantined,
            format_bytes(tlsf.quarantined_bytes),
        ),
        (
            strings.perf_largest_free,
            format_bytes(tlsf.largest_free_bytes),
        ),
        (
            strings.perf_fragmentation,
            format!(
                "{:.1}% ({} {} / {} {})",
                tlsf.fragmentation_ratio * 100.0,
                tlsf.free_block_count,
                strings.perf_tlsf_free_word,
                tlsf.block_count,
                strings.perf_tlsf_blocks_word,
            ),
        ),
    ];

    let mut cur_y = legend_y + legend_h + 6.0;
    for (k, v) in &metrics {
        let row_rect = Rect::new(x, cur_y, w.max(0.0), ROW_H);
        emit_kv_row(row_rect, k, v, span_section, clip, z_text, out, emitter);
        cur_y += ROW_H + ROW_GAP;
    }
    cur_y
}

/// 发射 `Frame Capture` 子视图（空态引导 / 帧摘要 / Pass 筛选列表 / 有界图元列表 / 中间资源列表）。
#[expect(clippy::too_many_arguments)]
fn emit_frame_capture_subview(
    viewport: &Rect,
    x: f32,
    mut y: f32,
    w: f32,
    wide: bool,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let Some(capture) = snapshot.frame_capture.as_ref() else {
        let card_h = 88.0;
        let card = Rect::new(x, y, w, card_h);
        if rect_intersects_y(card, *viewport) {
            out.primitives.push(outlined(
                card,
                6.0,
                Token::CARD_BG,
                Token::CARD_BORDER,
                1.0,
                0.0,
                z_base,
            ));
            emitter.push_plain(
                out,
                strings.perf_capture_empty,
                Rect::new(x + CARD_PAD, y + 14.0, (w - CARD_PAD * 2.0).max(0.0), 22.0),
                11.0,
                500,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            let btn_w = 132.0_f32.min((w - CARD_PAD * 2.0).max(0.0));
            let btn_rect = Rect::new(x + (w - btn_w) * 0.5, y + 46.0, btn_w, 26.0);
            out.primitives.push(outlined(
                btn_rect,
                5.0,
                Token::PRIMARY,
                Token::PRIMARY,
                1.0,
                0.0,
                z_base + 1,
            ));
            emitter.push_plain(
                out,
                strings.perf_capture_frame,
                btn_rect,
                11.0,
                600,
                AlignX::Center,
                AlignY::Middle,
                Token::ON_PRIMARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_perf_capture_frame_key(),
                    DEBUG_LAYER,
                    u32::from(z_text + 1),
                    btn_rect,
                )
                .with_cursor(CursorKind::Pointer)
                .with_clip(clip),
            );
        }
        return y + card_h;
    };

    // 1. 顶部帧摘要卡片。
    y = emit_capture_summary_card(
        viewport, x, y, w, capture, strings, clip, z_base, z_text, out, emitter,
    );
    y += CARD_GAP;

    // 2. 宽屏左右双栏（左：Pass + 资源，右：图元明细）；窄栏垂直堆叠。
    if wide {
        let left_w = ((w - CARD_GAP) * 0.42).floor();
        let right_w = (w - CARD_GAP - left_w).max(0.0);
        let passes_end = emit_capture_passes_card(
            viewport, x, y, left_w, capture, state, strings, clip, z_base, z_text, out, emitter,
        );
        let res_end = emit_capture_resources_card(
            viewport,
            x,
            passes_end + CARD_GAP,
            left_w,
            capture,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        let prims_end = emit_capture_primitives_card(
            viewport,
            x + left_w + CARD_GAP,
            y,
            right_w,
            capture,
            state,
            strings,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
        res_end.max(prims_end)
    } else {
        y = emit_capture_passes_card(
            viewport, x, y, w, capture, state, strings, clip, z_base, z_text, out, emitter,
        );
        y += CARD_GAP;
        y = emit_capture_primitives_card(
            viewport, x, y, w, capture, state, strings, clip, z_base, z_text, out, emitter,
        );
        y += CARD_GAP;
        emit_capture_resources_card(
            viewport, x, y, w, capture, strings, clip, z_base, z_text, out, emitter,
        )
    }
}

/// 发射单帧捕获摘要卡片。
#[expect(clippy::too_many_arguments)]
fn emit_capture_summary_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    capture: &FrameCaptureSnapshot,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let gpu_ms_text = capture
        .gpu_total_ms
        .map_or_else(|| strings.perf_na.to_owned(), |v| format!("{v:.2} ms"));
    let rows = [
        (
            strings.perf_cap_frame_viewport,
            format!(
                "#{} ({:.0}x{:.0})",
                capture.frame_id, capture.viewport[0], capture.viewport[1]
            ),
        ),
        (
            strings.perf_cap_prims_vis_cull,
            format!(
                "{} ({} / {})",
                capture.total_primitives, capture.visible_primitives, capture.culled_primitives
            ),
        ),
        (
            strings.perf_cap_draws_indirect,
            format!(
                "{} / {}",
                capture.recorded_draw_calls, capture.indirect_draw_runs
            ),
        ),
        (
            strings.perf_cap_cpu_gpu_time,
            format!("{:.2} ms / {gpu_ms_text}", capture.cpu_total_ms),
        ),
        (
            strings.perf_overdraw,
            format!(
                "{} {:.2}x / {} {}x",
                strings.perf_cap_avg_word,
                capture.overdraw.avg_overdraw,
                strings.perf_cap_max_word,
                capture.overdraw.max_overdraw
            ),
        ),
    ];

    let card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + (rows.len() as f32) * (ROW_H + ROW_GAP);
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        emitter.push_plain(
            out,
            strings.perf_capture_summary,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        let mut cur_y = y + CARD_PAD + HEADER_H + 6.0;
        for (k, v) in &rows {
            let row_rect = Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), ROW_H);
            emit_kv_row(
                row_rect,
                k,
                v,
                DevToolsSpanSection::Perf,
                clip,
                z_text,
                out,
                emitter,
            );
            cur_y += ROW_H + ROW_GAP;
        }
    }
    y + card_h
}

/// 发射可点击筛选的 Pass 列表卡片。
#[expect(clippy::too_many_arguments)]
fn emit_capture_passes_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    capture: &FrameCaptureSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let pass_row_h = 24.0;
    let body_h = if capture.passes.is_empty() {
        22.0
    } else {
        (capture.passes.len() as f32) * (pass_row_h + ROW_GAP)
    };
    let card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + body_h;
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        let title = format!("{} ({})", strings.perf_passes, capture.passes.len());
        emitter.push_plain(
            out,
            &title,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        let mut cur_y = y + CARD_PAD + HEADER_H + 6.0;
        for (idx, pass) in capture.passes.iter().enumerate() {
            let row_rect = Rect::new(
                x + CARD_PAD,
                cur_y,
                (w - CARD_PAD * 2.0).max(0.0),
                pass_row_h,
            );
            let selected = state.selected_capture_pass == Some(idx);
            if rect_intersects_y(row_rect, *viewport) {
                out.primitives.push(outlined(
                    row_rect,
                    4.0,
                    if selected {
                        Token::PRIMARY_SOFT
                    } else {
                        Token::SURFACE_RAISED
                    },
                    if selected {
                        Token::PRIMARY
                    } else {
                        Token::DIVIDER
                    },
                    1.0,
                    0.0,
                    z_base + 1,
                ));
                let text = format!(
                    "{} [{}] - {} {}, {} {}",
                    pass.name,
                    pass.layer,
                    pass.primitive_count,
                    strings.perf_cap_prims_unit,
                    pass.draw_calls,
                    strings.perf_cap_draws_unit,
                );
                emitter.push_plain(
                    out,
                    &text,
                    Rect::new(
                        row_rect.origin.x + 6.0,
                        row_rect.origin.y,
                        (row_rect.size.x - 12.0).max(0.0),
                        pass_row_h,
                    ),
                    10.0,
                    if selected { 600 } else { 400 },
                    AlignX::Left,
                    AlignY::Middle,
                    if selected {
                        Token::PRIMARY
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    z_text,
                );
                out.sub_hits.push(
                    HitRegion::new(
                        devtools_capture_pass_row_key(idx),
                        DEBUG_LAYER,
                        u32::from(z_text + 1),
                        row_rect,
                    )
                    .with_cursor(CursorKind::Pointer)
                    .with_clip(clip),
                );
            }
            cur_y += pass_row_h + ROW_GAP;
        }
    }
    y + card_h
}

/// 发射有界图元列表卡片（支持按选中 Pass 过滤、点击高亮画布包围盒与跳转 `Elements`）。
#[expect(clippy::too_many_arguments)]
fn emit_capture_primitives_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    capture: &FrameCaptureSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let filter_layer = state
        .selected_capture_pass
        .and_then(|idx| capture.passes.get(idx))
        .map(|p| p.layer.as_str());

    let filtered: Vec<_> = capture
        .primitives
        .iter()
        .filter(|p| filter_layer.is_none_or(|layer| p.layer == layer))
        .take(MAX_DISPLAYED_CAPTURED_PRIMITIVES)
        .collect();

    let prim_row_h = 24.0;
    let body_h = if filtered.is_empty() {
        22.0
    } else {
        (filtered.len() as f32) * (prim_row_h + ROW_GAP)
    };
    let card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + body_h;
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        let title = if let Some(layer) = filter_layer {
            format!(
                "{} [{layer}] ({})",
                strings.perf_primitives_list,
                filtered.len()
            )
        } else {
            format!(
                "{} ({}/{})",
                strings.perf_primitives_list,
                filtered.len(),
                capture.primitives.len()
            )
        };
        emitter.push_plain(
            out,
            &title,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );

        let mut cur_y = y + CARD_PAD + HEADER_H + 6.0;
        let inner_w = (w - CARD_PAD * 2.0).max(0.0);
        for prim in &filtered {
            let row_rect = Rect::new(x + CARD_PAD, cur_y, inner_w, prim_row_h);
            let selected = state.selected_capture_primitive == Some(prim.index);
            if rect_intersects_y(row_rect, *viewport) {
                out.primitives.push(outlined(
                    row_rect,
                    4.0,
                    if selected {
                        Token::PRIMARY_SOFT
                    } else {
                        Token::SURFACE_RAISED
                    },
                    if selected {
                        Token::PRIMARY
                    } else {
                        Token::DIVIDER
                    },
                    1.0,
                    0.0,
                    z_base + 1,
                ));

                let jump_w = if prim.node_key.is_some() && inner_w >= 180.0 {
                    58.0
                } else {
                    0.0
                };
                let label_w = (inner_w - jump_w - 12.0).max(0.0);
                let culled_tag = if prim.culled {
                    format!(" [{}]", strings.perf_culled)
                } else {
                    String::new()
                };
                let key_tag = prim.node_key.map_or_else(String::new, |k| format!(" #{k}"));
                let line = format!(
                    "#{} {} [{}]{key_tag}{culled_tag}",
                    prim.index, prim.prim_type, prim.layer
                );
                let short_line = truncate_ascii_or_chars(&line, 56);
                emitter.push_plain(
                    out,
                    &short_line,
                    Rect::new(
                        row_rect.origin.x + 6.0,
                        row_rect.origin.y,
                        label_w,
                        prim_row_h,
                    ),
                    10.0,
                    if selected { 600 } else { 400 },
                    AlignX::Left,
                    AlignY::Middle,
                    if prim.culled {
                        Token::TEXT_SECONDARY
                    } else if selected {
                        Token::PRIMARY
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    z_text,
                );
                out.sub_hits.push(
                    HitRegion::new(
                        devtools_capture_primitive_row_key(prim.index),
                        DEBUG_LAYER,
                        u32::from(z_text + 1),
                        Rect::new(
                            row_rect.origin.x,
                            row_rect.origin.y,
                            (inner_w - jump_w).max(0.0),
                            prim_row_h,
                        ),
                    )
                    .with_cursor(CursorKind::Pointer)
                    .with_clip(clip),
                );

                if jump_w > 0.0 {
                    let jump_rect = Rect::new(
                        row_rect.max().x - jump_w - 2.0,
                        row_rect.origin.y + 3.0,
                        jump_w,
                        prim_row_h - 6.0,
                    );
                    out.primitives.push(outlined(
                        jump_rect,
                        3.0,
                        Token::CARD_BG,
                        Token::PRIMARY,
                        1.0,
                        0.0,
                        z_base + 2,
                    ));
                    emitter.push_plain(
                        out,
                        strings.perf_jump_element,
                        jump_rect,
                        9.5,
                        600,
                        AlignX::Center,
                        AlignY::Middle,
                        Token::PRIMARY,
                        z_text + 1,
                    );
                    out.sub_hits.push(
                        HitRegion::new(
                            devtools_capture_primitive_jump_key(prim.index),
                            DEBUG_LAYER,
                            u32::from(z_text + 2),
                            jump_rect,
                        )
                        .with_cursor(CursorKind::Pointer)
                        .with_clip(clip),
                    );
                }
            }
            cur_y += prim_row_h + ROW_GAP;
        }
    }
    y + card_h
}

/// 发射中间与池化显存资源列表卡片。
#[expect(clippy::too_many_arguments)]
fn emit_capture_resources_card(
    viewport: &Rect,
    x: f32,
    y: f32,
    w: f32,
    capture: &FrameCaptureSnapshot,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let body_h = if capture.resources.is_empty() {
        22.0
    } else {
        (capture.resources.len() as f32) * (ROW_H + ROW_GAP)
    };
    let card_h = CARD_PAD * 2.0 + HEADER_H + 6.0 + body_h;
    let card = Rect::new(x, y, w, card_h);
    if rect_intersects_y(card, *viewport) {
        out.primitives.push(outlined(
            card,
            6.0,
            Token::CARD_BG,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z_base,
        ));
        let title = format!("{} ({})", strings.perf_resources, capture.resources.len());
        emitter.push_plain(
            out,
            &title,
            Rect::new(
                x + CARD_PAD,
                y + CARD_PAD,
                (w - CARD_PAD * 2.0).max(0.0),
                HEADER_H,
            ),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        let mut cur_y = y + CARD_PAD + HEADER_H + 6.0;
        for res in &capture.resources {
            let row_rect = Rect::new(x + CARD_PAD, cur_y, (w - CARD_PAD * 2.0).max(0.0), ROW_H);
            let value = if res.width > 0 && res.height > 0 {
                format!("{}x{} ({})", res.width, res.height, format_bytes(res.bytes))
            } else {
                format!("[{}] {}", res.category, format_bytes(res.bytes))
            };
            emit_kv_row(
                row_rect,
                &res.name,
                &value,
                DevToolsSpanSection::Perf,
                clip,
                z_text,
                out,
                emitter,
            );
            cur_y += ROW_H + ROW_GAP;
        }
    }
    y + card_h
}

/// 若指标不可用，格式化为显式 `Unavailable (reason)` 字符串；可用时返回 `None`。
fn format_unavailable(avail: &MetricAvailability, strings: &DevToolsStrings) -> Option<String> {
    match avail {
        MetricAvailability::Available => None,
        MetricAvailability::Unavailable { reason } => {
            Some(format!("{} ({reason})", strings.perf_unavailable))
        }
    }
}

/// 格式化可选字节数；缺失时返回 `"-"`。
fn format_opt_bytes(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "-".to_owned(), format_bytes)
}

/// 将字节数格式化为人类可读的 `B` / `KiB` / `MiB` / `GiB` 字符串。
pub(super) fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}
