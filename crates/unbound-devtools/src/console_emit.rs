//! DevTools `Console` 顶层面板的 Direct-Rect 纯函数发射器。
//!
//! 职责：
//! * 发射 Console 二级子工具条（Clear、Level 过滤胶囊、Source 过滤胶囊、搜索过滤框、
//!   Follow-tail、Wrap、Timestamps、Copy All）；
//! * 以严格 O(visible_rows) 虚拟化方式发射 ANSI 彩色日志视口，复用 `unbound_text::ansi`
//!   预解析片段，并通过 `primitive::glyphs_colored` 与 `primitive::surface_colored`
//!   同时支持 16 色主题语义令牌与 256/TrueColor 直接 RGBA8 渲染；
//! * 提供 [`emit_console_panel_standalone`] 供 `unbound-ui` 轻量 F12 底部控制台抽屉直接复用。

use std::sync::Arc;

use super::list_transitions::{apply_flip_rect_offset, console_row_stable_key};
use unbound_anim::{LayoutItemSnapshot, LayoutTransitionAxis};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, DEBUG_LAYER, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::SpanColor;
use unbound_text::ansi::AnsiSpan;
use unbound_theme::Token;
use unbound_widgets::layout_transition::{
    ReorderSuppressionSignal, WidgetLayoutTransitionSnapshot, to_container_local_rect,
};

use unbound_widgets::button::{ButtonTokens, ButtonVariant};
use unbound_widgets::ergonomics::{AlignX, AlignY};
use unbound_widgets::primitive::{surface, surface_colored};
use unbound_widgets::rich_text_line::DIM_GLYPH_OPACITY;
use unbound_widgets::terminal_view::TERMINAL_LINE_HEIGHT;
use unbound_widgets::{
    ButtonDesc, ControlState, PointerPhase, TextInputDesc, TextInputVisual, ToggleButtonDesc,
    WidgetOutput,
};

use super::emit::{
    SpanTextEmitter, emit_native_button, emit_native_button_with_tokens, emit_native_text_input,
    emit_native_toggle_button, soft_danger_button_tokens, soft_primary_button_tokens,
};
use super::{
    ConsoleLevel, ConsoleSourceFilter, DEVTOOLS_PANEL_Z_BASE, DevToolsConsoleEntry,
    DevToolsPanelLayout, DevToolsPanelOutput, DevToolsSnapshot, DevToolsState, DevToolsStrings,
    devtools_close_button_key, devtools_console_clear_key, devtools_console_copy_all_key,
    devtools_console_follow_tail_key, devtools_console_level_chip_key, devtools_console_row_key,
    devtools_console_scroll_key, devtools_console_search_box_key,
    devtools_console_search_clear_key, devtools_console_source_chip_key,
    devtools_console_timestamps_key, devtools_console_wrap_key, devtools_panel_key,
};

/// Console 面板二级工具条高度（宽屏单行 32px；窄屏 `< 560px` 自动双行 60px）。
pub const CONSOLE_SUB_TOOLBAR_HEIGHT: f32 = 32.0;
/// Console 窄屏双行二级工具条高度（逻辑像素）。
pub(super) const CONSOLE_SUB_TOOLBAR_COMPACT_HEIGHT: f32 = 60.0;
/// Console 宽/窄工具条切换阈值（逻辑像素）。
pub(super) const CONSOLE_SUB_TOOLBAR_WIDE_THRESHOLD: f32 = 560.0;
/// Console 日志视口单行固定行高（与 `TerminalView` 保持一致）。
pub const CONSOLE_ROW_HEIGHT: f32 = TERMINAL_LINE_HEIGHT;

const CONSOLE_FONT_SIZE: f32 = 12.0;
const CONSOLE_VPAD: f32 = 6.0;
const CONSOLE_HPAD: f32 = 8.0;

/// 按当前可用宽度计算 Console 二级工具条高度。
#[must_use]
pub(super) fn console_sub_toolbar_height(panel_width: f32) -> f32 {
    if panel_width < CONSOLE_SUB_TOOLBAR_WIDE_THRESHOLD {
        CONSOLE_SUB_TOOLBAR_COMPACT_HEIGHT
    } else {
        CONSOLE_SUB_TOOLBAR_HEIGHT
    }
}

/// 按 CJK 双宽感知估算将单条日志正文折分为若干视觉行字节区间 `(byte_start, byte_end)`。
#[must_use]
fn wrap_console_text_ranges(text: &str, max_width: f32) -> Vec<(usize, usize)> {
    if text.is_empty() {
        return vec![(0, 0)];
    }
    let budget = max_width.max(CONSOLE_FONT_SIZE * 4.0);
    let mut ranges = Vec::new();
    let mut line_start = 0usize;
    let mut acc_w = 0.0_f32;
    for (byte_idx, ch) in text.char_indices() {
        let ch_w = super::widget_adapter::estimate_headless_char_width(ch, CONSOLE_FONT_SIZE);
        if byte_idx > line_start && acc_w + ch_w > budget {
            ranges.push((line_start, byte_idx));
            line_start = byte_idx;
            acc_w = ch_w;
        } else {
            acc_w += ch_w;
        }
    }
    ranges.push((line_start, text.len()));
    ranges
}

/// 计算单条日志在给定视口宽度与折行配置下的逻辑行数（CJK 双宽感知）。
#[must_use]
fn entry_visual_line_count(entry: &DevToolsConsoleEntry, max_width: f32, wrap: bool) -> usize {
    if !wrap || entry.plain_text.is_empty() {
        return 1;
    }
    let budget = max_width.max(CONSOLE_FONT_SIZE * 4.0);
    let mut lines = 1usize;
    let mut line_start = 0usize;
    let mut acc_w = 0.0_f32;
    for (byte_idx, ch) in entry.plain_text.char_indices() {
        let ch_w = super::widget_adapter::estimate_headless_char_width(ch, CONSOLE_FONT_SIZE);
        if byte_idx > line_start && acc_w + ch_w > budget {
            lines = lines.saturating_add(1);
            line_start = byte_idx;
            acc_w = ch_w;
        } else {
            acc_w += ch_w;
        }
    }
    lines
}

/// 计算当前过滤后日志列表的总内容高度（逻辑像素）。
#[must_use]
pub fn compute_console_content_height(
    entries: &[Arc<DevToolsConsoleEntry>],
    state: &DevToolsState,
    viewport_width: f32,
) -> f32 {
    let prefix_w = if state.console_show_timestamps {
        132.0
    } else {
        54.0
    };
    let text_w = (viewport_width - CONSOLE_HPAD * 2.0 - prefix_w).max(60.0);
    let query_lower = state.console_search_query_lower();

    let mut total_lines = 0usize;
    for entry in entries {
        if state.console_matches_entry_with_query(entry.as_ref(), query_lower.as_deref()) {
            total_lines = total_lines.saturating_add(entry_visual_line_count(
                entry.as_ref(),
                text_w,
                state.console_wrap_lines,
            ));
        }
    }
    if total_lines == 0 {
        0.0
    } else {
        total_lines as f32 * CONSOLE_ROW_HEIGHT + CONSOLE_VPAD * 2.0
    }
}

/// 发射 Console 面板二级子工具条。
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_console_sub_toolbar(
    bar_rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltip_targets: &mut Vec<(u64, Rect, &'static str)>,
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

    let strings = &DevToolsStrings::for_locale(state.locale);
    let two_rows = bar_rect.size.y >= CONSOLE_SUB_TOOLBAR_COMPACT_HEIGHT - 4.0;
    let row1_h = if two_rows {
        bar_rect.size.y * 0.5
    } else {
        bar_rect.size.y
    };
    let row1_rect = Rect::new(
        bar_rect.origin.x,
        bar_rect.origin.y,
        bar_rect.size.x,
        row1_h,
    );
    let row2_rect = if two_rows {
        Rect::new(
            bar_rect.origin.x,
            bar_rect.origin.y + row1_h,
            bar_rect.size.x,
            (bar_rect.size.y - row1_h).max(0.0),
        )
    } else {
        row1_rect
    };

    let btn_h = (row1_h - 8.0).clamp(18.0, 22.0);
    let row1_y = row1_rect.origin.y + (row1_rect.size.y - btn_h) * 0.5;
    let row2_y = row2_rect.origin.y + (row2_rect.size.y - btn_h) * 0.5;
    let gap = 4.0;
    let pad_x = 8.0;

    let mut cur_x = row1_rect.origin.x + pad_x;
    let right_limit = row1_rect.max().x - pad_x;

    // 1. 清空按钮（Clear）。
    let clear_key = devtools_console_clear_key();
    let clear_w = 24.0;
    if cur_x + clear_w <= right_limit {
        let rect = Rect::new(cur_x, row1_y, clear_w, btn_h);
        emit_small_icon_btn(
            out,
            emitter,
            clear_key,
            rect,
            FluentIcon::Trash,
            false,
            state.hovered_key == Some(clear_key),
            z_bg + 2,
            z_text,
        );
        tooltip_targets.push((clear_key, rect, strings.tooltip_console_clear));
        cur_x += clear_w + gap;
    }

    // 2. 级别过滤胶囊（E / W / I / D / T），纳入水平 Roving 导航作用域。
    emitter.focus_payload.begin_scope(
        unbound_input::FocusScope::new(super::DEVTOOLS_CONSOLE_CHIPS_SCOPE_ID).with_roving(
            unbound_input::RovingPolicy::Linear {
                orientation: unbound_input::RovingOrientation::Horizontal,
                wrap: true,
                activation: unbound_input::RovingActivation::ManualActivate,
            },
        ),
    );
    for level in ConsoleLevel::ALL {
        let chip_key = devtools_console_level_chip_key(level);
        let active = (state.console_level_mask & level.bit()) != 0;
        let hovered = state.hovered_key == Some(chip_key);
        let count_suffix = match level {
            ConsoleLevel::Error if snapshot.console_stats.error_count > 0 => {
                format!(" {}", snapshot.console_stats.error_count.min(999))
            }
            ConsoleLevel::Warn if snapshot.console_stats.warn_count > 0 => {
                format!(" {}", snapshot.console_stats.warn_count.min(999))
            }
            _ => String::new(),
        };
        let label = format!("{}{count_suffix}", level.short_tag());
        let chip_w = (emitter.measure_width(&label, 10.0, 600) + 12.0).clamp(22.0, 56.0);
        if cur_x + chip_w > right_limit {
            break;
        }
        let rect = Rect::new(cur_x, row1_y, chip_w, btn_h);
        let chip_desc = ButtonDesc::new(rect, &label)
            .with_variant(ButtonVariant::Secondary)
            .with_radius(4.0);
        // 激活态采用克制柔底 + 中性微描边，去除高饱和彩色外框以降低工具条视觉噪声。
        let tokens = if active {
            match level {
                ConsoleLevel::Error => {
                    let mut t = soft_danger_button_tokens();
                    t.border = Token::CONTROL_STROKE_SUBTLE;
                    t
                }
                ConsoleLevel::Warn => ButtonTokens {
                    fill: Token::WARNING_SOFT,
                    fill_hover: Token::WARNING_SOFT,
                    fill_pressed: Token::WARNING_SOFT,
                    fill_disabled: Token::DISABLED,
                    border: Token::CONTROL_STROKE_SUBTLE,
                    label: Token::WARNING,
                    label_disabled: Token::ON_DISABLED,
                    focus_ring: Token::FOCUS_RING,
                },
                _ => {
                    let mut t = soft_primary_button_tokens();
                    t.border = Token::CONTROL_STROKE_SUBTLE;
                    t
                }
            }
        } else {
            ButtonTokens {
                fill: Token::SURFACE_SUNKEN,
                fill_hover: Token::CONTROL_HOVER,
                fill_pressed: Token::CONTROL_HOVER,
                fill_disabled: Token::DISABLED,
                border: Token::DIVIDER,
                label: if hovered {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_DISABLED
                },
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            }
        };
        emit_native_button_with_tokens(
            out,
            emitter,
            chip_key,
            &chip_desc,
            ControlState {
                phase: if hovered {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            tokens,
            &label,
            10.5,
            if active { 600 } else { 500 },
            z_bg + 2,
            None,
        );
        cur_x += chip_w + gap;
    }
    emitter.focus_payload.end_scope();

    // 3. 右侧控制开关组：Copy All / Timestamps / Wrap / Follow-tail。
    let mut rx = right_limit;
    let right_toggles: [(u64, FluentIcon, bool, &'static str); 4] = [
        (
            devtools_console_copy_all_key(),
            FluentIcon::Copy,
            false,
            strings.tooltip_console_copy_all,
        ),
        (
            devtools_console_timestamps_key(),
            FluentIcon::Clock,
            state.console_show_timestamps,
            strings.tooltip_console_timestamps,
        ),
        (
            devtools_console_wrap_key(),
            FluentIcon::Filter,
            state.console_wrap_lines,
            strings.tooltip_console_wrap,
        ),
        (
            devtools_console_follow_tail_key(),
            FluentIcon::ArrowDown,
            state.console_follow_tail,
            strings.tooltip_console_follow,
        ),
    ];
    for (key, icon, active, tip) in right_toggles {
        let w = 24.0;
        if rx - w < cur_x + 4.0 && !two_rows {
            break;
        }
        rx -= w;
        let rect = Rect::new(rx, row1_y, w, btn_h);
        emit_small_icon_btn(
            out,
            emitter,
            key,
            rect,
            icon,
            active,
            state.hovered_key == Some(key),
            z_bg + 2,
            z_text,
        );
        tooltip_targets.push((key, rect, tip));
        rx -= gap;
    }

    // 4. 第二行（或宽屏中段）：来源过滤胶囊 + 搜索框。
    let (mut sx, sy, s_limit) = if two_rows {
        (
            row2_rect.origin.x + pad_x,
            row2_y,
            row2_rect.max().x - pad_x,
        )
    } else {
        (cur_x + 4.0, row1_y, rx)
    };

    emitter.focus_payload.begin_scope(
        unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
            super::DEVTOOLS_CONSOLE_CHIPS_SCOPE_ID.raw() + 1,
        ))
        .with_roving(unbound_input::RovingPolicy::Linear {
            orientation: unbound_input::RovingOrientation::Horizontal,
            wrap: true,
            activation: unbound_input::RovingActivation::ManualActivate,
        }),
    );
    for source in ConsoleSourceFilter::ALL {
        let key = devtools_console_source_chip_key(source);
        let label = source.localized_label(strings);
        let w = (emitter.measure_width(label, 10.0, 500) + 12.0).clamp(32.0, 62.0);
        if sx + w + 76.0 > s_limit && !two_rows {
            break;
        }
        if sx + w > s_limit {
            break;
        }
        let rect = Rect::new(sx, sy, w, btn_h);
        let active = state.console_source_filter == source;
        let hovered = state.hovered_key == Some(key);
        let toggle_desc = ToggleButtonDesc::new(rect, label, active);
        emit_native_toggle_button(
            out,
            emitter,
            key,
            &toggle_desc,
            active,
            ControlState {
                phase: if hovered {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            label,
            10.5,
            if active { 600 } else { 500 },
            z_bg + 2,
            None,
        );
        sx += w + gap;
    }
    emitter.focus_payload.end_scope();

    // 5. 搜索过滤框（占据剩余空间）。
    let search_w = (s_limit - sx).max(0.0);
    if search_w >= 64.0 {
        let search_key = devtools_console_search_box_key();
        let search_rect = Rect::new(sx, sy, search_w, btn_h);
        let has_query = !state.console_search_query().is_empty();
        let clear_btn_w = if has_query { 18.0 } else { 0.0 };
        let text_rect = Rect::new(
            search_rect.origin.x + 6.0,
            search_rect.origin.y,
            (search_rect.size.x - 10.0 - clear_btn_w).max(0.0),
            search_rect.size.y,
        );
        let edit_text = state.console_search_edit.text();
        let display_text = if edit_text.is_empty() {
            strings.console_search_placeholder
        } else {
            edit_text
        };
        let search_desc =
            TextInputDesc::new(search_rect).with_placeholder(strings.console_search_placeholder);
        emit_native_text_input(
            out,
            emitter,
            search_key,
            &search_desc,
            ControlState {
                phase: if state.hovered_key == Some(search_key) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                focused: state.console_search_focused,
                ..ControlState::default()
            },
            &state.console_search_edit,
            &TextInputVisual::default(),
            display_text,
            text_rect,
            11.0,
            400,
            z_bg + 2,
            None,
        );

        if has_query {
            let clear_search_key = devtools_console_search_clear_key();
            let clear_rect = Rect::new(
                search_rect.max().x - clear_btn_w - 2.0,
                search_rect.origin.y + 2.0,
                clear_btn_w,
                (search_rect.size.y - 4.0).max(0.0),
            );
            let clear_desc = ButtonDesc::new(clear_rect, "")
                .with_variant(ButtonVariant::Subtle)
                .with_shell_icon(FluentIcon::Close)
                .with_icon_size(11.0)
                .with_radius(4.0);
            emit_native_button(
                out,
                emitter,
                clear_search_key,
                &clear_desc,
                ControlState {
                    phase: if state.hovered_key == Some(clear_search_key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                "",
                11.0,
                600,
                z_text + 1,
                None,
            );
        }
    }
}

/// 构建 Console 过滤日志视口的 ADR-0129 FLIP 布局快照（使用单调 `entry.seq` 作为稳定业务键）。
pub(crate) fn build_console_layout_snapshot(
    panel_rect: Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> Option<WidgetLayoutTransitionSnapshot> {
    if panel_rect.size.x <= 2.0 || panel_rect.size.y <= 2.0 {
        return None;
    }
    let header_h = 26.0_f32.min(panel_rect.size.y);
    let sub_h =
        console_sub_toolbar_height(panel_rect.size.x).min((panel_rect.size.y - header_h).max(0.0));
    let viewport_rect = Rect::new(
        panel_rect.origin.x,
        panel_rect.origin.y + header_h + sub_h,
        panel_rect.size.x,
        (panel_rect.size.y - header_h - sub_h).max(0.0),
    );
    if viewport_rect.size.x <= 2.0 || viewport_rect.size.y <= 2.0 {
        return None;
    }
    let query_lower = state.console_search_query_lower();
    let filtered: Vec<&DevToolsConsoleEntry> = snapshot
        .console_entries
        .iter()
        .map(Arc::as_ref)
        .filter(|e| state.console_matches_entry_with_query(e, query_lower.as_deref()))
        .collect();
    if filtered.is_empty() {
        return Some(WidgetLayoutTransitionSnapshot::empty(
            viewport_rect,
            LayoutTransitionAxis::Vertical,
        ));
    }

    let prefix_w = if state.console_show_timestamps {
        132.0
    } else {
        54.0
    };
    let text_w = (viewport_rect.size.x - CONSOLE_HPAD * 2.0 - prefix_w).max(60.0);
    let mut items = Vec::new();
    let scroll_y;

    if !state.console_wrap_lines {
        let content_height = filtered.len() as f32 * CONSOLE_ROW_HEIGHT + CONSOLE_VPAD * 2.0;
        let max_scroll = (content_height - viewport_rect.size.y).max(0.0);
        scroll_y = if state.console_follow_tail {
            max_scroll
        } else {
            state.console_scroll.offset().y.clamp(0.0, max_scroll)
        };
        let scroll_offset = Vec2::new(0.0, scroll_y);
        let first_idx = ((scroll_y - CONSOLE_VPAD).max(0.0) / CONSOLE_ROW_HEIGHT).floor() as usize;
        let visible_count = (viewport_rect.size.y / CONSOLE_ROW_HEIGHT).ceil() as usize + 2;
        let end_idx = (first_idx + visible_count).min(filtered.len());
        for (filtered_idx, entry) in filtered.iter().enumerate().take(end_idx).skip(first_idx) {
            let row_y =
                viewport_rect.origin.y + CONSOLE_VPAD + filtered_idx as f32 * CONSOLE_ROW_HEIGHT
                    - scroll_y;
            if row_y + CONSOLE_ROW_HEIGHT < viewport_rect.origin.y || row_y > viewport_rect.max().y
            {
                continue;
            }
            let row_rect = Rect::new(
                viewport_rect.origin.x,
                row_y,
                viewport_rect.size.x,
                CONSOLE_ROW_HEIGHT,
            );
            items.push(LayoutItemSnapshot::new(
                console_row_stable_key(entry.seq),
                to_container_local_rect(row_rect, viewport_rect.origin, scroll_offset),
                true,
            ));
        }
    } else {
        let mut row_heights: Vec<f32> = Vec::with_capacity(filtered.len());
        let mut total_h = CONSOLE_VPAD * 2.0;
        for entry in &filtered {
            let lines = entry_visual_line_count(entry, text_w, true);
            let h = lines as f32 * CONSOLE_ROW_HEIGHT;
            row_heights.push(h);
            total_h += h;
        }
        let max_scroll = (total_h - viewport_rect.size.y).max(0.0);
        scroll_y = if state.console_follow_tail {
            max_scroll
        } else {
            state.console_scroll.offset().y.clamp(0.0, max_scroll)
        };
        let scroll_offset = Vec2::new(0.0, scroll_y);
        let mut cur_y = viewport_rect.origin.y + CONSOLE_VPAD - scroll_y;
        for (entry, &h) in filtered.iter().zip(row_heights.iter()) {
            let next_y = cur_y + h;
            if next_y < viewport_rect.origin.y {
                cur_y = next_y;
                continue;
            }
            if cur_y > viewport_rect.max().y {
                break;
            }
            let row_rect = Rect::new(viewport_rect.origin.x, cur_y, viewport_rect.size.x, h);
            items.push(LayoutItemSnapshot::new(
                console_row_stable_key(entry.seq),
                to_container_local_rect(row_rect, viewport_rect.origin, scroll_offset),
                true,
            ));
            cur_y = next_y;
        }
    }

    Some(WidgetLayoutTransitionSnapshot {
        viewport_rect,
        scroll_offset: Vec2::new(0.0, scroll_y),
        axis: LayoutTransitionAxis::Vertical,
        items,
        suppression: ReorderSuppressionSignal::none(),
    })
}

/// 发射 Console 虚拟化 ANSI 日志视口，返回内容总高度（逻辑像素）。
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_console_workspace(
    viewport_rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    if viewport_rect.size.x <= 2.0 || viewport_rect.size.y <= 2.0 {
        return 0.0;
    }

    let strings = &DevToolsStrings::for_locale(state.locale);

    // 1. 过滤当前可见日志引用列表（搜索词在循环外仅小写化一次）。
    let query_lower = state.console_search_query_lower();
    let filtered: Vec<&DevToolsConsoleEntry> = snapshot
        .console_entries
        .iter()
        .map(Arc::as_ref)
        .filter(|e| state.console_matches_entry_with_query(e, query_lower.as_deref()))
        .collect();

    if filtered.is_empty() {
        let all_levels_hidden = state.console_level_mask == 0;
        let hint = if all_levels_hidden {
            strings.console_all_levels_hidden
        } else if !snapshot.console_stats.capture_active && snapshot.console_entries.is_empty() {
            strings.console_capture_inactive
        } else {
            strings.console_empty
        };
        let hint_rect = Rect::new(
            viewport_rect.origin.x + 12.0,
            viewport_rect.origin.y + 16.0,
            (viewport_rect.size.x - 24.0).max(0.0),
            24.0,
        );
        emitter.push_plain(
            out,
            hint,
            hint_rect,
            12.0,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_DISABLED,
            z_text,
        );
        if all_levels_hidden {
            let restore_key = crate::devtools_console_restore_levels_key();
            let btn_w = (emitter.measure_width(strings.console_restore_levels, 11.0, 600) + 20.0)
                .ceil()
                .max(96.0);
            let btn_rect = Rect::new(
                viewport_rect.origin.x + 12.0,
                hint_rect.max().y + 8.0,
                btn_w,
                26.0,
            );
            let btn_desc = ButtonDesc::new(btn_rect, strings.console_restore_levels)
                .with_variant(ButtonVariant::Subtle);
            emit_native_button(
                out,
                emitter,
                restore_key,
                &btn_desc,
                ControlState {
                    phase: if state.hovered_key == Some(restore_key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                strings.console_restore_levels,
                11.0,
                600,
                z_chrome + 1,
                None,
            );
        }
        return 0.0;
    }

    let prefix_w = if state.console_show_timestamps {
        132.0
    } else {
        54.0
    };
    let text_w = (viewport_rect.size.x - CONSOLE_HPAD * 2.0 - prefix_w).max(60.0);

    // 2. O(visible_rows) 虚拟化切片：非折行模式 O(1) 定位，折行模式按行高累计前缀。

    if !state.console_wrap_lines {
        let content_height = filtered.len() as f32 * CONSOLE_ROW_HEIGHT + CONSOLE_VPAD * 2.0;
        let max_scroll = (content_height - viewport_rect.size.y).max(0.0);
        let scroll_y = if state.console_follow_tail {
            max_scroll
        } else {
            state.console_scroll.offset().y.clamp(0.0, max_scroll)
        };

        let first_idx = ((scroll_y - CONSOLE_VPAD).max(0.0) / CONSOLE_ROW_HEIGHT).floor() as usize;
        let visible_count = (viewport_rect.size.y / CONSOLE_ROW_HEIGHT).ceil() as usize + 2;
        let end_idx = (first_idx + visible_count).min(filtered.len());

        for (filtered_idx, entry) in filtered.iter().enumerate().take(end_idx).skip(first_idx) {
            let row_y =
                viewport_rect.origin.y + CONSOLE_VPAD + filtered_idx as f32 * CONSOLE_ROW_HEIGHT
                    - scroll_y;
            if row_y + CONSOLE_ROW_HEIGHT < viewport_rect.origin.y || row_y > viewport_rect.max().y
            {
                continue;
            }
            let row_rect = apply_flip_rect_offset(
                Rect::new(
                    viewport_rect.origin.x,
                    row_y,
                    viewport_rect.size.x,
                    CONSOLE_ROW_HEIGHT,
                ),
                state.console_row_transform(entry.seq),
            );
            let is_selected = state.console_is_seq_selected(entry.seq);
            emit_console_row(
                filtered_idx,
                entry,
                row_rect,
                prefix_w,
                state.console_show_timestamps,
                is_selected,
                state.hovered_key == Some(devtools_console_row_key(filtered_idx)),
                z_bg,
                z_text,
                out,
                emitter,
            );
        }

        return content_height;
    }

    // 折行模式：统计每条记录折行数，仅发射与视口相交的行。
    let mut row_heights: Vec<f32> = Vec::with_capacity(filtered.len());
    let mut total_h = CONSOLE_VPAD * 2.0;
    for entry in &filtered {
        let lines = entry_visual_line_count(entry, text_w, true);
        let h = lines as f32 * CONSOLE_ROW_HEIGHT;
        row_heights.push(h);
        total_h += h;
    }

    let max_scroll = (total_h - viewport_rect.size.y).max(0.0);
    let scroll_y = if state.console_follow_tail {
        max_scroll
    } else {
        state.console_scroll.offset().y.clamp(0.0, max_scroll)
    };

    let mut cur_y = viewport_rect.origin.y + CONSOLE_VPAD - scroll_y;
    for (filtered_idx, (entry, &h)) in filtered.iter().zip(row_heights.iter()).enumerate() {
        let next_y = cur_y + h;
        if next_y < viewport_rect.origin.y {
            cur_y = next_y;
            continue;
        }
        if cur_y > viewport_rect.max().y {
            break;
        }
        let row_rect = apply_flip_rect_offset(
            Rect::new(viewport_rect.origin.x, cur_y, viewport_rect.size.x, h),
            state.console_row_transform(entry.seq),
        );
        let is_selected = state.console_is_seq_selected(entry.seq);
        emit_console_row_wrapped(
            filtered_idx,
            entry,
            row_rect,
            prefix_w,
            text_w,
            state.console_show_timestamps,
            is_selected,
            state.hovered_key == Some(devtools_console_row_key(filtered_idx)),
            z_bg,
            z_text,
            out,
            emitter,
        );
        cur_y = next_y;
    }

    total_h
}

/// 发射单行非折行 ANSI 日志记录。
#[allow(clippy::too_many_arguments)]
fn emit_console_row(
    filtered_idx: usize,
    entry: &DevToolsConsoleEntry,
    row_rect: Rect,
    prefix_w: f32,
    show_timestamps: bool,
    is_selected: bool,
    is_hovered: bool,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    emit_console_row_chrome(
        filtered_idx,
        entry,
        row_rect,
        show_timestamps,
        is_selected,
        is_hovered,
        z_bg,
        z_text,
        out,
        emitter,
    );

    let msg_x = row_rect.origin.x + CONSOLE_HPAD + prefix_w;
    let msg_w = (row_rect.max().x - msg_x - CONSOLE_HPAD).max(0.0);
    if msg_w <= 4.0 {
        return;
    }
    let default_fg = level_default_fg(entry.level);
    emit_ansi_spans_single_line(
        &entry.plain_text,
        &entry.spans,
        Rect::new(msg_x, row_rect.origin.y, msg_w, CONSOLE_ROW_HEIGHT),
        default_fg,
        z_bg + 2,
        z_text,
        out,
        emitter,
    );
}

/// 发射自动折行模式的日志记录（按 `max_chars` 切分多视觉行，保留纯文本可读性）。
#[allow(clippy::too_many_arguments)]
fn emit_console_row_wrapped(
    filtered_idx: usize,
    entry: &DevToolsConsoleEntry,
    row_rect: Rect,
    prefix_w: f32,
    wrap_width: f32,
    show_timestamps: bool,
    is_selected: bool,
    is_hovered: bool,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    emit_console_row_chrome(
        filtered_idx,
        entry,
        row_rect,
        show_timestamps,
        is_selected,
        is_hovered,
        z_bg,
        z_text,
        out,
        emitter,
    );

    let msg_x = row_rect.origin.x + CONSOLE_HPAD + prefix_w;
    let msg_w = (row_rect.max().x - msg_x - CONSOLE_HPAD).max(0.0);
    if msg_w <= 4.0 {
        return;
    }

    let default_fg = level_default_fg(entry.level);
    let line_ranges = wrap_console_text_ranges(&entry.plain_text, wrap_width);
    if line_ranges.len() <= 1 {
        emit_ansi_spans_single_line(
            &entry.plain_text,
            &entry.spans,
            Rect::new(msg_x, row_rect.origin.y, msg_w, CONSOLE_ROW_HEIGHT),
            default_fg,
            z_bg + 2,
            z_text,
            out,
            emitter,
        );
        return;
    }

    let mut chunk_spans: Vec<AnsiSpan> = Vec::new();
    for (line_idx, (byte_start, byte_end)) in line_ranges.into_iter().enumerate() {
        let sub_text = entry.plain_text.get(byte_start..byte_end).unwrap_or("");
        chunk_spans.clear();
        for span in &entry.spans {
            let s = span.range.start.max(byte_start);
            let e = span.range.end.min(byte_end);
            if e > s {
                chunk_spans.push(AnsiSpan {
                    range: (s - byte_start)..(e - byte_start),
                    style: span.style,
                });
            }
        }
        let line_rect = Rect::new(
            msg_x,
            row_rect.origin.y + line_idx as f32 * CONSOLE_ROW_HEIGHT,
            msg_w,
            CONSOLE_ROW_HEIGHT,
        );
        emit_ansi_spans_single_line(
            sub_text,
            &chunk_spans,
            line_rect,
            default_fg,
            z_bg + 2,
            z_text,
            out,
            emitter,
        );
    }
}

/// 发射单条日志行的语义底色、左侧状态色条、时间戳、级别徽标与命中热区。
#[allow(clippy::too_many_arguments)]
fn emit_console_row_chrome(
    filtered_idx: usize,
    entry: &DevToolsConsoleEntry,
    row_rect: Rect,
    show_timestamps: bool,
    is_selected: bool,
    is_hovered: bool,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let row_key = devtools_console_row_key(filtered_idx);

    if is_selected {
        out.primitives
            .push(surface(row_rect, 0.0, Token::SELECTION, z_bg + 1));
    } else if matches!(entry.level, ConsoleLevel::Error) {
        out.primitives
            .push(surface(row_rect, 0.0, Token::ERROR_SOFT, z_bg + 1));
    } else if matches!(entry.level, ConsoleLevel::Warn) {
        out.primitives
            .push(surface(row_rect, 0.0, Token::WARNING_SOFT, z_bg + 1));
    } else if is_hovered {
        out.primitives
            .push(surface(row_rect, 0.0, Token::HOVER, z_bg + 1));
    }

    if let Some(accent) = match entry.level {
        ConsoleLevel::Error => Some(Token::ERROR),
        ConsoleLevel::Warn => Some(Token::WARNING),
        _ => None,
    } {
        out.primitives.push(surface(
            Rect::new(row_rect.origin.x, row_rect.origin.y, 2.0, row_rect.size.y),
            0.0,
            accent,
            z_bg + 2,
        ));
    }

    // 底部 1px 轻分隔线。
    out.primitives.push(surface(
        Rect::new(
            row_rect.origin.x,
            row_rect.max().y - 1.0,
            row_rect.size.x,
            1.0,
        ),
        0.0,
        Token::DIVIDER,
        z_bg + 1,
    ));

    let mut x = row_rect.origin.x + CONSOLE_HPAD;
    if show_timestamps {
        let total_secs = entry.timestamp_ms / 1000;
        let mins = (total_secs / 60) % 60;
        let secs = total_secs % 60;
        let ms = entry.timestamp_ms % 1000;
        let ts = format!("{mins:02}:{secs:02}.{ms:03}");
        let ts_rect = Rect::new(x, row_rect.origin.y, 74.0, CONSOLE_ROW_HEIGHT);
        emitter.push_plain(
            out,
            &ts,
            ts_rect,
            11.0,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_DISABLED,
            z_text,
        );
        x += 78.0;
    }

    let badge_color = match entry.level {
        ConsoleLevel::Error => Token::ERROR,
        ConsoleLevel::Warn => Token::WARNING,
        ConsoleLevel::Info => Token::PRIMARY,
        ConsoleLevel::Debug => Token::TEXT_SECONDARY,
        ConsoleLevel::Trace => Token::TEXT_DISABLED,
    };
    let badge_rect = Rect::new(x, row_rect.origin.y, 16.0, CONSOLE_ROW_HEIGHT);
    emitter.push_plain(
        out,
        entry.level.short_tag(),
        badge_rect,
        11.0,
        600,
        AlignX::Center,
        AlignY::Middle,
        badge_color,
        z_text,
    );
    x += 18.0;

    let src_tag = match entry.source {
        super::ConsoleSource::Stdout => "out",
        super::ConsoleSource::Stderr => "err",
        super::ConsoleSource::Log => "log",
        super::ConsoleSource::Tracing => "trc",
    };
    let src_rect = Rect::new(x, row_rect.origin.y, 28.0, CONSOLE_ROW_HEIGHT);
    emitter.push_plain(
        out,
        src_tag,
        src_rect,
        10.5,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_DISABLED,
        z_text,
    );

    out.sub_hits.push(
        HitRegion::new(row_key, DEBUG_LAYER, u32::from(z_text + 1), row_rect)
            .with_cursor(CursorKind::Pointer),
    );
}

/// 按预解析 `AnsiSpan` 列表在单行内分段发射彩色字形与可选 ANSI 背景块。
#[allow(clippy::too_many_arguments)]
fn emit_ansi_spans_single_line(
    plain: &str,
    spans: &[AnsiSpan],
    line_rect: Rect,
    default_fg: SpanColor,
    z_span_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if plain.is_empty() || line_rect.size.x <= 2.0 {
        return;
    }
    if spans.is_empty() {
        let display = super::widget_adapter::ellipsize_text_line(
            emitter.text_ctx_mut(),
            plain,
            CONSOLE_FONT_SIZE,
            400,
            line_rect.size.x,
        );
        emitter.push_colored(
            out,
            &display,
            line_rect,
            CONSOLE_FONT_SIZE,
            400,
            AlignX::Left,
            AlignY::Middle,
            default_fg,
            1.0,
            z_text,
        );
        return;
    }

    let mut cur_x = line_rect.origin.x;
    let right_edge = line_rect.max().x;
    let mut byte_cursor = 0usize;
    let plain_len = plain.len();

    let mut emit_segment = |seg: &str,
                            fg: SpanColor,
                            bg: Option<SpanColor>,
                            weight: u16,
                            opacity: f32,
                            underline: bool,
                            strikethrough: bool| {
        if seg.is_empty() || cur_x >= right_edge - 2.0 {
            return;
        }
        let avail_w = (right_edge - cur_x).max(0.0);
        let seg_rect = Rect::new(cur_x, line_rect.origin.y, avail_w, line_rect.size.y);
        let est_w = emitter.measure_width(seg, 11.0, 400).min(avail_w);
        if let Some(bg_color) = bg {
            out.primitives.push(surface_colored(
                Rect::new(
                    cur_x,
                    line_rect.origin.y + 1.0,
                    est_w,
                    (line_rect.size.y - 2.0).max(1.0),
                ),
                2.0,
                bg_color,
                z_span_bg,
            ));
        }
        let advance = emitter.push_colored(
            out,
            seg,
            seg_rect,
            CONSOLE_FONT_SIZE,
            weight,
            AlignX::Left,
            AlignY::Middle,
            fg,
            opacity,
            z_text,
        );
        let seg_w = if advance > 0.5 { advance } else { est_w };
        if underline && seg_w > 0.5 {
            out.primitives.push(surface_colored(
                Rect::new(
                    cur_x,
                    (line_rect.max().y - 3.0).max(line_rect.origin.y),
                    seg_w,
                    1.0,
                ),
                0.0,
                fg,
                z_text,
            ));
        }
        if strikethrough && seg_w > 0.5 {
            out.primitives.push(surface_colored(
                Rect::new(
                    cur_x,
                    line_rect.origin.y + line_rect.size.y * 0.52,
                    seg_w,
                    1.0,
                ),
                0.0,
                fg,
                z_text,
            ));
        }
        cur_x += seg_w;
    };

    for span in spans {
        let start = span.range.start.min(plain_len);
        let end = span.range.end.min(plain_len);
        if end <= start || !plain.is_char_boundary(start) || !plain.is_char_boundary(end) {
            continue;
        }
        if start > byte_cursor && plain.is_char_boundary(byte_cursor) {
            emit_segment(
                plain.get(byte_cursor..start).unwrap_or(""),
                default_fg,
                None,
                400,
                1.0,
                false,
                false,
            );
        }
        let st = span.style;
        let weight = if st.is_bold() { 700 } else { 400 };
        let opacity = if st.is_dim() { DIM_GLYPH_OPACITY } else { 1.0 };
        let (fg, bg) = if st.is_inverse() {
            let rfg = st.fg.unwrap_or(default_fg);
            let rbg = st.bg.unwrap_or(SpanColor::Token(Token::CODE_BG));
            (rbg, Some(rfg))
        } else {
            (st.fg.unwrap_or(default_fg), st.bg)
        };
        emit_segment(
            plain.get(start..end).unwrap_or(""),
            fg,
            bg,
            weight,
            opacity,
            st.is_underline(),
            st.is_strikethrough(),
        );
        byte_cursor = end;
    }

    if byte_cursor < plain_len && plain.is_char_boundary(byte_cursor) {
        emit_segment(
            plain.get(byte_cursor..).unwrap_or(""),
            default_fg,
            None,
            400,
            1.0,
            false,
            false,
        );
    }
}

/// 返回日志级别对应的默认前景色令牌。
#[must_use]
const fn level_default_fg(level: ConsoleLevel) -> SpanColor {
    match level {
        ConsoleLevel::Error => SpanColor::Token(Token::ERROR),
        ConsoleLevel::Warn => SpanColor::Token(Token::WARNING),
        ConsoleLevel::Info => SpanColor::Token(Token::CODE_TEXT),
        ConsoleLevel::Debug => SpanColor::Token(Token::TEXT_SECONDARY),
        ConsoleLevel::Trace => SpanColor::Token(Token::TEXT_DISABLED),
    }
}

/// 通过原生 `Button` 发射紧凑图标开关按钮。
#[expect(clippy::too_many_arguments)]
fn emit_small_icon_btn(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    rect: Rect,
    icon: FluentIcon,
    active: bool,
    hovered: bool,
    z_bg: u16,
    _z_text: u16,
) {
    let desc = ButtonDesc::new(rect, "")
        .with_variant(ButtonVariant::Secondary)
        .with_shell_icon(icon)
        .with_icon_size(13.0)
        .with_radius(4.0);
    let tokens = if active {
        let mut t = soft_primary_button_tokens();
        t.border = Token::CONTROL_STROKE_SUBTLE;
        t
    } else {
        ButtonTokens {
            fill: Token::SURFACE_SUNKEN,
            fill_hover: Token::CONTROL_HOVER,
            fill_pressed: Token::CONTROL_HOVER,
            fill_disabled: Token::DISABLED,
            border: Token::DIVIDER,
            label: if hovered {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            label_disabled: Token::ON_DISABLED,
            focus_ring: Token::FOCUS_RING,
        }
    };
    emit_native_button_with_tokens(
        out,
        emitter,
        key,
        &desc,
        ControlState {
            phase: if hovered {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            ..ControlState::default()
        },
        tokens,
        "",
        10.5,
        500,
        z_bg,
        None,
    );
}

/// 独立发射轻量 Console 抽屉（无 `Elements`/`Performance` 顶栏依赖，供 `unbound-ui` F12 底部抽屉复用）。
#[must_use]
pub fn emit_console_panel_standalone<F>(
    panel_rect: Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    mut shaper: F,
) -> DevToolsPanelOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<unbound_text::GlyphQuad>,
{
    let mut out = WidgetOutput::default();
    if panel_rect.size.x <= 2.0 || panel_rect.size.y <= 2.0 {
        return DevToolsPanelOutput {
            output: out,
            layout: DevToolsPanelLayout::default(),
            tree_clip_rect: Rect::ZERO,
            detail_clip_rect: Rect::ZERO,
            tree_primitive_range: 0..0,
            detail_primitive_range: 0..0,
            tree_content_height: 0.0,
            detail_content_height: 0.0,
            selectable_spans: Vec::new(),
            context_menu_rect: Rect::ZERO,
            context_menu_item_rects: Vec::new(),
            context_submenu_rect: None,
            context_submenu_item_rects: Vec::new(),
            vram_preview_binding: None,
            vram_preview_primitive_index: None,
            preview_slots: [None, None],
            preview_primitive_indices: [None, None],
            frame_events_content_height: 0.0,
            frame_inspector_content_height: 0.0,
            frame_layout: None,
            focus_payload: super::FocusPayload::new(),
        };
    }

    let z_bg = DEVTOOLS_PANEL_Z_BASE;
    let z_chrome = z_bg + 6;
    let z_chrome_text = z_bg + 10;
    let z_content = z_bg + 4;
    let z_content_text = z_bg + 8;

    out.primitives
        .push(surface(panel_rect, 0.0, Token::CODE_BG, z_bg));
    out.primitives.push(surface(
        Rect::new(
            panel_rect.origin.x,
            panel_rect.origin.y,
            panel_rect.size.x,
            1.0,
        ),
        0.0,
        Token::DIVIDER,
        z_bg + 1,
    ));
    out.sub_hits.push(HitRegion::new(
        devtools_panel_key(),
        DEBUG_LAYER,
        u32::from(z_bg),
        panel_rect,
    ));

    let header_h = 26.0_f32.min(panel_rect.size.y);
    let header_rect = Rect::new(
        panel_rect.origin.x,
        panel_rect.origin.y,
        panel_rect.size.x,
        header_h,
    );
    let sub_h =
        console_sub_toolbar_height(panel_rect.size.x).min((panel_rect.size.y - header_h).max(0.0));
    let sub_rect = Rect::new(
        panel_rect.origin.x,
        header_rect.max().y,
        panel_rect.size.x,
        sub_h,
    );
    let detail_rect = Rect::new(
        panel_rect.origin.x,
        sub_rect.max().y,
        panel_rect.size.x,
        (panel_rect.max().y - sub_rect.max().y).max(0.0),
    );

    let mut emitter = SpanTextEmitter::with_shaper(None, &mut shaper);
    let mut tooltip_targets: Vec<(u64, Rect, &'static str)> = Vec::new();

    // 标题条：Console 标签 + 关闭按钮。
    out.primitives
        .push(surface(header_rect, 0.0, Token::SURFACE_RAISED, z_chrome));
    let strings = &DevToolsStrings::for_locale(state.locale);
    emitter.push_plain(
        &mut out,
        strings.panel_console,
        Rect::new(
            header_rect.origin.x + 10.0,
            header_rect.origin.y,
            (header_rect.size.x - 40.0).max(0.0),
            header_rect.size.y,
        ),
        11.5,
        600,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_chrome_text,
    );
    let close_key = devtools_close_button_key();
    let close_rect = Rect::new(
        header_rect.max().x - 24.0,
        header_rect.origin.y + 3.0,
        20.0,
        (header_rect.size.y - 6.0).max(0.0),
    );
    let close_desc = ButtonDesc::new(close_rect, "")
        .with_variant(ButtonVariant::Subtle)
        .with_shell_icon(FluentIcon::Close)
        .with_icon_size(12.0)
        .with_radius(4.0);
    emit_native_button(
        &mut out,
        &mut emitter,
        close_key,
        &close_desc,
        ControlState {
            phase: if state.hovered_key == Some(close_key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            ..ControlState::default()
        },
        "",
        12.0,
        600,
        z_chrome_text,
        None,
    );

    emit_console_sub_toolbar(
        &sub_rect,
        snapshot,
        state,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
        &mut tooltip_targets,
    );

    let detail_start = out.primitives.len();
    let content_height = emit_console_workspace(
        &detail_rect,
        snapshot,
        state,
        z_content,
        z_content_text,
        &mut out,
        &mut emitter,
    );
    let detail_end = out.primitives.len();

    out.scroll_areas.push(state.console_scrollable_area(
        devtools_console_scroll_key(),
        detail_rect,
        content_height,
    ));
    let effective_scroll_y = if state.console_follow_tail {
        (content_height - detail_rect.size.y).max(0.0)
    } else {
        state.console_scroll.offset().y
    };
    emitter
        .focus_payload
        .extend(super::emit::emit_devtools_vertical_scrollbar(
            &mut out,
            devtools_console_scroll_key(),
            detail_rect,
            content_height,
            effective_scroll_y,
            state.hovered_key,
            z_content_text + 6,
        ));

    let layout = DevToolsPanelLayout {
        panel_rect,
        resize_handle_rect: Rect::ZERO,
        toolbar_rect: header_rect,
        search_rect: Rect::ZERO,
        tree_rect: Rect::ZERO,
        splitter_rect: Rect::ZERO,
        tab_bar_rect: sub_rect,
        detail_rect,
        breadcrumb_rect: Rect::ZERO,
    };

    let focus_payload =
        super::emit::finalize_devtools_focus_payload(&layout, state, &out, emitter.focus_payload);
    DevToolsPanelOutput {
        output: out,
        layout,
        tree_clip_rect: Rect::ZERO,
        detail_clip_rect: detail_rect,
        tree_primitive_range: 0..0,
        detail_primitive_range: detail_start..detail_end,
        tree_content_height: 0.0,
        detail_content_height: content_height,
        selectable_spans: Vec::new(),
        context_menu_rect: Rect::ZERO,
        context_menu_item_rects: Vec::new(),
        context_submenu_rect: None,
        context_submenu_item_rects: Vec::new(),
        vram_preview_binding: None,
        vram_preview_primitive_index: None,
        preview_slots: [None, None],
        preview_primitive_indices: [None, None],
        frame_events_content_height: 0.0,
        frame_inspector_content_height: 0.0,
        frame_layout: None,
        focus_payload,
    }
}
