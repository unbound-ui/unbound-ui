//! `ViewBuilder` 标准确认弹窗、通用模态框与自动折行多行文本契约回归测试（#644）。
//!
//! 覆盖以下端到端无头与几何契约：
//! 1. 超长无空格路径与中英文混排文本在 380dp 卡片内自动折行，全部字形图元绝不溢出右边界；
//! 2. `alert_dialog` 高危（`Destructive`）默认焦点严格落于安全取消项，即使显式请求 `Confirm` 也不得偏移，
//!    按 `Enter` 绝不误触发高危确认；
//! 3. 模态焦点陷阱（`Tab` 循环严格锁在弹窗作用域内）、2/3 按钮与可选底部勾选槽位、`Esc` 开关控制；
//! 4. `modal` 在桌面与窄视口（360×480 / 320×300）下的居中钳制（`viewport - 32px`）与关闭按钮布局。

use unbound_abi::{Dim, Edges, LayerTier, RawNodeDesc};
use unbound_app::{
    AlertDialogAction, AlertDialogCheckbox, AlertDialogSeverity, AlertFocus, AppContext, AppEvent,
    AppKey, AppRuntime, Application, ConfirmTone, DIALOG_VIEWPORT_INSET, DirtyFlags, EventOutcome,
    Locale, ModalPlacement, ModalSizePreset, Modifiers, PROMPT_ACTION_WINDOW_CLOSE_EXIT,
    PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY, PROMPT_ID_WINDOW_CLOSE, PromptDecisionError,
    PromptDecisionRegistry, PromptDecisionStore, PromptDescriptor, PromptDisplayPlacement,
    PromptSuppressionScope, ResizableSpec, ResizeEdges, ResizeHandle, StandardAlertDialog,
    StandardModal, UiStateScope, ViewBuilder, WindowCloseDialogKeys, wrap_text_lines,
};
use unbound_gpu::data::PrimType;
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine, TextStyle};
use unbound_widgets::TextCtx;
use unbound_widgets::button::{ButtonDesc, ButtonVariant};

const CARD_KEY: u64 = 0x6440_0001;
const WRAPPED_ASCII_KEY: u64 = 0x6440_0002;
const WRAPPED_MIXED_KEY: u64 = 0x6440_0003;

const BG_BUTTON_KEY: u64 = 0x6440_0100;
const ALERT_KEY: u64 = 0x6440_0200;
const ALERT_CANCEL_KEY: u64 = 0x6440_0201;
const ALERT_SECONDARY_KEY: u64 = 0x6440_0202;
const ALERT_CONFIRM_KEY: u64 = 0x6440_0203;
const ALERT_CHECKBOX_KEY: u64 = 0x6440_0204;

const MODAL_KEY: u64 = 0x6440_0300;
const MODAL_CARD_KEY: u64 = 0x6440_0301;
const MODAL_CLOSE_KEY: u64 = 0x6440_0302;
const MODAL_BODY_TEXT_KEY: u64 = 0x6440_0303;

fn make_cjk_mixed_unspaced_text() -> String {
    // 使用 Unicode 转义构造真实中英文混排无空格长串，用于验证 UTF-8 字符边界折行。
    let cjk_chunk = "\u{6587}\u{4EF6}\u{8DEF}\u{5F84}\u{6821}\u{9A8C}\u{5931}\u{8D25}";
    let code = "ERR_0xDEADBEEF_0123456789ABCDEF";
    format!("{cjk_chunk}/mnt/storage/archive_2026_12_04/{cjk_chunk}_{code}_{cjk_chunk}")
}

fn with_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    f(&mut text_ctx)
}

#[test]
fn wrap_text_lines_breaks_unspaced_ascii_cjk_and_preserves_newlines() {
    let style = TextStyle::sized(14.0);
    let max_width = 340.0;
    let long_unspaced = format!(
        "/volumes/media/assets/{}",
        "segment_without_spaces_0123456789".repeat(5)
    );
    let mixed = make_cjk_mixed_unspaced_text();

    with_text_ctx(|ctx| {
        let lines_ascii = wrap_text_lines(ctx, &long_unspaced, &style, max_width);
        assert!(
            lines_ascii.len() >= 2,
            "unspaced long ASCII path must wrap into multiple lines"
        );
        assert_eq!(lines_ascii.concat(), long_unspaced);
        for line in &lines_ascii {
            let w = ctx.engine.shape(line, &style).width;
            assert!(
                w <= max_width + 0.5,
                "wrapped ASCII line width {w} exceeded limit {max_width}"
            );
        }

        let lines_mixed = wrap_text_lines(ctx, &mixed, &style, max_width);
        assert!(
            lines_mixed.len() >= 2,
            "mixed CJK/ASCII unspaced string must wrap into multiple lines"
        );
        assert_eq!(lines_mixed.concat(), mixed);
        for line in &lines_mixed {
            let w = ctx.engine.shape(line, &style).width;
            assert!(
                w <= max_width + 0.5,
                "wrapped mixed line width {w} exceeded limit {max_width}"
            );
        }

        // 保留显式换行与空行。
        let explicit = wrap_text_lines(ctx, "line1\n\nline3", &style, max_width);
        assert_eq!(explicit, vec!["line1", "", "line3"]);

        // 边界：空文本、0 宽度与 NaN 宽度安全返回，绝不死循环。
        assert!(wrap_text_lines(ctx, "", &style, max_width).is_empty());
        let degenerate = wrap_text_lines(ctx, "ABC", &style, 0.0);
        assert_eq!(degenerate.concat(), "ABC");
        let nan_lines = wrap_text_lines(ctx, "XY", &style, f32::NAN);
        assert_eq!(nan_lines.concat(), "XY");
    });
}

// ============================================================================
// 380dp 卡片内自动折行右边界零溢出端到端测试
// ============================================================================

struct WrapCardApp {
    unspaced_ascii: String,
    mixed_cjk: String,
}

impl Application for WrapCardApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(380.0))
            .padding(Edges::all(20.0))
            .gap(12.0);
        ui.container(CARD_KEY, card_desc, |card| {
            card.text_wrapped(WRAPPED_ASCII_KEY, self.unspaced_ascii.as_str(), 14.0, 500);
            card.text_wrapped_muted(WRAPPED_MIXED_KEY, self.mixed_cjk.as_str(), 14.0);
        });
    }
}

#[test]
fn wrapped_text_inside_380dp_card_never_overflows_right_edge() {
    let app = WrapCardApp {
        unspaced_ascii: "https://example.invalid/very_long_unspaced_segment/".repeat(4),
        mixed_cjk: make_cjk_mixed_unspaced_text(),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let card_rect = rt.widget_rect(CARD_KEY).expect("380dp card must lay out");
    assert!((card_rect.width() - 380.0).abs() <= 0.5);
    let inner_right = card_rect.max().x - 20.0;

    let ascii_rect = rt
        .widget_rect(WRAPPED_ASCII_KEY)
        .expect("wrapped ASCII text must lay out");
    let mixed_rect = rt
        .widget_rect(WRAPPED_MIXED_KEY)
        .expect("wrapped mixed text must lay out");

    assert!(
        ascii_rect.max().x <= inner_right + 0.5,
        "ASCII text right {} exceeded card inner right {}",
        ascii_rect.max().x,
        inner_right
    );
    assert!(
        mixed_rect.max().x <= inner_right + 0.5,
        "mixed text right {} exceeded card inner right {}",
        mixed_rect.max().x,
        inner_right
    );
    assert!(
        ascii_rect.height() >= 36.0,
        "long unspaced ASCII text must expand vertically across multiple lines, got {}",
        ascii_rect.height()
    );
    assert!(
        mixed_rect.height() >= 36.0,
        "long mixed text must expand vertically across multiple lines, got {}",
        mixed_rect.height()
    );

    // 检查场景中实际发射的每一个字形图元右边界均不得穿出卡片内容右边界。
    let mut glyph_count = 0usize;
    for prim in &rt.scene().primitives {
        if matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor) {
            glyph_count += 1;
            let glyph_right = prim.local_pos[0] + prim.size[0];
            assert!(
                glyph_right <= inner_right + 2.0,
                "emitted glyph right {glyph_right} overflowed 380dp card inner right {inner_right}"
            );
        }
    }
    assert!(glyph_count > 0, "wrapped text must emit glyph primitives");
}

// ============================================================================
// StandardAlertDialog：高危安全默认焦点、焦点陷阱、2/3 按钮、勾选框与 Esc 控制
// ============================================================================

#[test]
fn alert_dialog_destructive_initial_focus_strictly_avoids_confirm() {
    // 即使调用方显式指定 initial_focus(Confirm)，Destructive 仍必须强制回落至安全项。
    let d1 = StandardAlertDialog::new(ALERT_KEY, "Delete item", "This cannot be undone.")
        .destructive()
        .cancel_action(ALERT_CANCEL_KEY, "Cancel")
        .confirm_action(ALERT_CONFIRM_KEY, "Delete")
        .initial_focus(AlertFocus::Confirm);
    assert!(d1.is_destructive());
    assert_eq!(d1.resolved_initial_focus(), AlertFocus::Cancel);
    assert_eq!(d1.resolved_initial_focus_key(), Some(ALERT_CANCEL_KEY));

    // 通过 ConfirmTone::Destructive 设置同样生效。
    let d2 = StandardAlertDialog::new(ALERT_KEY, "Purge", "Irreversible.")
        .tone(ConfirmTone::Destructive)
        .cancel_action(ALERT_CANCEL_KEY, "Cancel")
        .confirm_action(ALERT_CONFIRM_KEY, "Purge")
        .initial_focus(AlertFocus::Confirm);
    assert!(d2.is_destructive());
    assert_eq!(d2.severity, AlertDialogSeverity::Destructive);
    assert_eq!(d2.resolved_initial_focus_key(), Some(ALERT_CANCEL_KEY));

    // 当 cancel 禁用且存在启用的 secondary 时，退回 secondary 安全操作。
    let d3 = StandardAlertDialog::new(ALERT_KEY, "Delete", "Irreversible.")
        .destructive()
        .with_actions(
            AlertDialogAction::new(ALERT_CANCEL_KEY, "Cancel").disabled(true),
            AlertDialogAction::new(ALERT_CONFIRM_KEY, "Delete"),
        )
        .secondary_action(ALERT_SECONDARY_KEY, "Review");
    assert_eq!(d3.resolved_initial_focus_key(), Some(ALERT_SECONDARY_KEY));

    // 当所有安全操作均禁用时返回 None，绝不落到危险 confirm 上。
    let d4 = StandardAlertDialog::new(ALERT_KEY, "Delete", "Irreversible.")
        .destructive()
        .with_actions(
            AlertDialogAction::new(ALERT_CANCEL_KEY, "Cancel").disabled(true),
            AlertDialogAction::new(ALERT_CONFIRM_KEY, "Delete"),
        );
    assert_eq!(d4.resolved_initial_focus_key(), None);

    // 非高危 Info 默认落于 Confirm，但尊重显式 Cancel 偏好。
    let info_default = StandardAlertDialog::new(ALERT_KEY, "Save", "Save changes?")
        .info()
        .cancel_action(ALERT_CANCEL_KEY, "Cancel")
        .confirm_action(ALERT_CONFIRM_KEY, "Save");
    assert_eq!(
        info_default.resolved_initial_focus_key(),
        Some(ALERT_CONFIRM_KEY)
    );

    let info_cancel = info_default.initial_focus(AlertFocus::Cancel);
    assert_eq!(
        info_cancel.resolved_initial_focus_key(),
        Some(ALERT_CANCEL_KEY)
    );
}

struct AlertHarnessState {
    open: bool,
    destructive: bool,
    with_third_action: bool,
    with_checkbox: bool,
    checkbox_checked: bool,
    escape_dismissible: bool,
    clicked_nodes: Vec<u64>,
    dismissed_overlays: Vec<u64>,
}

struct AlertHarnessApp;

impl Application for AlertHarnessApp {
    type State = AlertHarnessState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AlertHarnessState {
            open: false,
            destructive: true,
            with_third_action: false,
            with_checkbox: false,
            checkbox_checked: false,
            escape_dismissible: true,
            clicked_nodes: Vec::new(),
            dismissed_overlays: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } => {
                state.clicked_nodes.push(node);
                if node == ALERT_CHECKBOX_KEY {
                    state.checkbox_checked = !state.checkbox_checked;
                }
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            AppEvent::OverlayDismissed { node } => {
                state.dismissed_overlays.push(node);
                if node == ALERT_KEY {
                    state.open = false;
                }
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            BG_BUTTON_KEY,
            ButtonDesc::label("Background Action").variant(ButtonVariant::Secondary),
        );

        if state.open {
            let mut dialog = StandardAlertDialog::new(
                ALERT_KEY,
                "Confirm Permanent Deletion",
                "Deleting this catalog removes all local index entries.",
            )
            .cancel_action(ALERT_CANCEL_KEY, "Cancel")
            .confirm_action(ALERT_CONFIRM_KEY, "Delete Forever")
            .escape_dismissible(state.escape_dismissible)
            .initial_focus(AlertFocus::Confirm);

            if state.destructive {
                dialog = dialog.destructive();
            } else {
                dialog = dialog.info();
            }
            if state.with_third_action {
                dialog = dialog.secondary_action(ALERT_SECONDARY_KEY, "Move to Trash");
            }
            if state.with_checkbox {
                dialog = dialog.with_checkbox(AlertDialogCheckbox::new(
                    ALERT_CHECKBOX_KEY,
                    "Also clean cache files",
                    state.checkbox_checked,
                ));
            }
            ui.alert_dialog(dialog);
        }
    }
}

#[test]
fn alert_dialog_destructive_enter_triggers_safe_cancel_and_tab_traps_focus() {
    let mut rt = AppRuntime::new(AlertHarnessApp, Vec2::new(960.0, 640.0));
    let _ = rt.frame(1.0 / 60.0);

    // 先把焦点放到弹窗外的背景按钮。
    rt.focus_node(Some(BG_BUTTON_KEY));
    assert_eq!(rt.context().focused_raw(), Some(BG_BUTTON_KEY));

    // 打开高危 3 按钮 + 勾选框弹窗。
    {
        let st = rt.state_mut();
        st.open = true;
        st.destructive = true;
        st.with_third_action = true;
        st.with_checkbox = true;
        st.escape_dismissible = false;
    }
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    // 初始焦点必须严格落于安全取消按钮，绝不落于危险确认按钮。
    assert_eq!(rt.context().focused_raw(), Some(ALERT_CANCEL_KEY));

    // 3 个按钮与勾选框均完成布局，且彼此互不重叠。
    let sec_rect = rt
        .widget_rect(ALERT_SECONDARY_KEY)
        .expect("secondary button must lay out");
    let cancel_rect = rt
        .widget_rect(ALERT_CANCEL_KEY)
        .expect("cancel button must lay out");
    let confirm_rect = rt
        .widget_rect(ALERT_CONFIRM_KEY)
        .expect("confirm button must lay out");
    let cb_rect = rt
        .widget_rect(ALERT_CHECKBOX_KEY)
        .expect("checkbox must lay out");
    assert!(sec_rect.width() > 0.0 && cancel_rect.width() > 0.0 && confirm_rect.width() > 0.0);
    assert!(cb_rect.width() > 0.0);
    assert!(sec_rect.max().x <= cancel_rect.origin.x + 0.5);
    assert!(cancel_rect.max().x <= confirm_rect.origin.x + 0.5);

    // 立即按下 Enter：必须触发安全 Cancel，绝不能误触发危险 Confirm。
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.key(AppKey::Enter, false, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.state().clicked_nodes.contains(&ALERT_CONFIRM_KEY),
        "pressing Enter immediately on a destructive alert must never trigger confirm"
    );

    // 焦点陷阱：连续按 Tab 必须始终停留在弹窗焦点作用域内，绝不逃逸到 BG_BUTTON_KEY。
    let allowed_scope = [
        ALERT_CHECKBOX_KEY,
        ALERT_SECONDARY_KEY,
        ALERT_CANCEL_KEY,
        ALERT_CONFIRM_KEY,
    ];
    for _ in 0..8 {
        let _ = rt.key(AppKey::Tab, true, Modifiers::default());
        let _ = rt.key(AppKey::Tab, false, Modifiers::default());
        let _ = rt.frame(1.0 / 60.0);
        let focused = rt.context().focused_raw();
        assert!(
            focused.is_some_and(|id| allowed_scope.contains(&id)),
            "focus {focused:?} escaped modal trap scope {allowed_scope:?}"
        );
        assert_ne!(focused, Some(BG_BUTTON_KEY));
    }

    // escape_dismissible == false 时按 Esc 不得关闭弹窗。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.key(AppKey::Escape, false, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.state().open,
        "escape_dismissible(false) must block Esc dismissal"
    );

    // 切换为 escape_dismissible == true 后按 Esc 正常关闭。
    rt.state_mut().escape_dismissible = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.key(AppKey::Escape, false, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.state().open, "Esc must dismiss alert when enabled");
    assert!(rt.state().dismissed_overlays.contains(&ALERT_KEY));
}

#[test]
fn alert_dialog_two_button_click_dispatches_expected_action() {
    let mut rt = AppRuntime::new(AlertHarnessApp, Vec2::new(800.0, 600.0));
    {
        let st = rt.state_mut();
        st.open = true;
        st.destructive = false;
        st.with_third_action = false;
        st.with_checkbox = false;
    }
    let _ = rt.frame(1.0 / 60.0);

    // 2 按钮模式：不存在 secondary，存在 cancel 与 confirm。
    assert!(rt.widget_rect(ALERT_SECONDARY_KEY).is_none());
    let confirm_rect = rt
        .widget_rect(ALERT_CONFIRM_KEY)
        .expect("confirm button must exist in 2-button mode");
    let center = confirm_rect.center();
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_up(center, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    assert!(rt.state().clicked_nodes.contains(&ALERT_CONFIRM_KEY));
}

// ============================================================================
// StandardModal：窄视口居中钳制（vp - 32px）与关闭按钮/Esc 契约
// ============================================================================

#[test]
fn modal_resolve_card_rect_centers_and_clamps_in_narrow_viewports() {
    let narrow_viewports = [Vec2::new(360.0, 480.0), Vec2::new(320.0, 300.0)];
    let presets = [
        ModalSizePreset::Sm,
        ModalSizePreset::Md,
        ModalSizePreset::Lg,
        ModalSizePreset::Xl,
        ModalSizePreset::Full,
    ];

    for vp in narrow_viewports {
        let max_allowed_w = (vp.x - DIALOG_VIEWPORT_INSET).max(200.0);
        let max_allowed_h = (vp.y - DIALOG_VIEWPORT_INSET).max(160.0);

        for preset in presets {
            let modal = StandardModal::new(MODAL_KEY, preset);
            let rect = modal.resolve_card_rect(vp);
            assert!(
                rect.width() <= max_allowed_w + 0.5,
                "preset {preset:?} width {} exceeded narrow clamp {max_allowed_w}",
                rect.width()
            );
            assert!(
                rect.height() <= max_allowed_h + 0.5,
                "preset {preset:?} height {} exceeded narrow clamp {max_allowed_h}",
                rect.height()
            );
            assert!(
                ((rect.origin.x + rect.max().x) * 0.5 - vp.x * 0.5).abs() <= 0.5,
                "preset {preset:?} must be horizontally centered in {vp:?}"
            );
            assert!(
                ((rect.origin.y + rect.max().y) * 0.5 - vp.y * 0.5).abs() <= 0.5,
                "preset {preset:?} must be vertically centered in {vp:?}"
            );
        }

        // 超大自定义尺寸也必须严格钳制在 vp - 32px 内并居中。
        let custom = StandardModal::new(MODAL_KEY, ModalSizePreset::Lg).fixed_size(1400.0, 1000.0);
        let custom_rect = custom.resolve_card_rect(vp);
        assert!((custom_rect.width() - max_allowed_w).abs() <= 0.5);
        assert!((custom_rect.height() - max_allowed_h).abs() <= 0.5);
        assert!(((custom_rect.origin.x + custom_rect.max().x) * 0.5 - vp.x * 0.5).abs() <= 0.5);
        assert!(((custom_rect.origin.y + custom_rect.max().y) * 0.5 - vp.y * 0.5).abs() <= 0.5);
    }
}

struct ModalHarnessState {
    open: bool,
    escape_dismissible: bool,
    close_clicked: bool,
}

struct ModalHarnessApp;

impl Application for ModalHarnessApp {
    type State = ModalHarnessState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ModalHarnessState {
            open: true,
            escape_dismissible: true,
            close_clicked: false,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == MODAL_CLOSE_KEY => {
                state.close_clicked = true;
                state.open = false;
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            AppEvent::OverlayDismissed { node } if node == MODAL_KEY => {
                state.open = false;
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        if state.open {
            let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Xl)
                .title("Inspector Settings")
                .card_key(MODAL_CARD_KEY)
                .close_key(MODAL_CLOSE_KEY)
                .escape_dismissible(state.escape_dismissible);
            ui.modal(modal, |body| {
                body.text_wrapped(
                    MODAL_BODY_TEXT_KEY,
                    "Long_unspaced_setting_identifier_0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ_end",
                    14.0,
                    400,
                );
            });
        }
    }
}

#[test]
fn modal_in_narrow_viewport_lays_out_centered_clamped_with_close_button() {
    let vp = Vec2::new(380.0, 420.0);
    let mut rt = AppRuntime::new(ModalHarnessApp, vp);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let card = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("modal card must lay out");
    assert!(
        card.width() <= vp.x - DIALOG_VIEWPORT_INSET + 0.5,
        "modal card width {} exceeded narrow viewport clamp",
        card.width()
    );
    assert!(
        card.height() <= vp.y - DIALOG_VIEWPORT_INSET + 0.5,
        "modal card height {} exceeded narrow viewport clamp",
        card.height()
    );
    assert!(card.origin.x >= 15.5 && card.max().x <= vp.x - 15.5);
    assert!(card.origin.y >= 15.5 && card.max().y <= vp.y - 15.5);

    // 关闭按钮位于卡片内部且可点击关闭。
    let close_btn = rt
        .widget_rect(MODAL_CLOSE_KEY)
        .expect("modal close button must lay out");
    assert!(close_btn.origin.x >= card.origin.x && close_btn.max().x <= card.max().x + 0.5);
    assert!(close_btn.origin.y >= card.origin.y && close_btn.max().y <= card.max().y + 0.5);

    let center = close_btn.center();
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_up(center, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.state().close_clicked);
    assert!(!rt.state().open);
}

#[test]
fn modal_escape_dismissible_flag_is_respected() {
    let mut rt = AppRuntime::new(ModalHarnessApp, Vec2::new(800.0, 600.0));
    rt.state_mut().escape_dismissible = false;
    let _ = rt.frame(1.0 / 60.0);

    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.key(AppKey::Escape, false, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.state().open,
        "modal with escape_dismissible(false) must remain open on Esc"
    );

    rt.state_mut().escape_dismissible = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.key(AppKey::Escape, false, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.state().open,
        "modal with escape_dismissible(true) must close on Esc"
    );
}

// ============================================================================
// ADR-0060 LayerTier::ModalStack 回归：模态弹窗与确认框严格盖过悬浮亚克力浮岛子控件
// ============================================================================

#[test]
fn alert_dialog_renders_and_blocks_hits_above_floating_acrylic_island() {
    const ISLAND_KEY: u64 = 0x7280_0001;
    const ISLAND_BTN_KEY: u64 = 0x7280_0002;
    const ISLAND_TEXT_KEY: u64 = 0x7280_0003;
    const DLG_SCRIM_KEY: u64 = 0x7280_0010;
    const DLG_CARD_KEY: u64 = 0x7280_0011;
    const DLG_CONFIRM_KEY: u64 = 0x7280_0012;
    const DLG_CANCEL_KEY: u64 = 0x7280_0013;

    #[derive(Default)]
    struct IslandModalState {
        island_btn_clicks: usize,
        confirm_clicks: usize,
    }

    struct IslandModalApp;

    impl Application for IslandModalApp {
        type State = IslandModalState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            IslandModalState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } if node == ISLAND_BTN_KEY => {
                    state.island_btn_clicks += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::Click { node, .. } if node == DLG_CONFIRM_KEY => {
                    state.confirm_clicks += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 1. 底层悬浮亚克力浮岛（位于 WindowOverlay 层，严格低于 POPUP_BASE 与 MODAL_BASE）。
            ui.flyout_simple(
                ISLAND_KEY,
                unbound_app::FlyoutDesc::floating(unbound_math::Vec2::new(40.0, 40.0), 620.0)
                    .with_height(unbound_app::FlyoutExtent::fixed(400.0))
                    .with_kind(unbound_widgets::overlay::OverlayKind::WindowOverlay)
                    .with_padding(unbound_app::FlyoutPadding::Comfortable)
                    .with_gap(12.0),
                |island| {
                    island.text_primary(ISLAND_TEXT_KEY, "Floating Acrylic Island", 16.0, 600);
                    island.button(
                        ISLAND_BTN_KEY,
                        unbound_widgets::ButtonDesc::label("Background Island Action")
                            .variant(unbound_widgets::ButtonVariant::Primary),
                    );
                },
            );

            // 2. 居中模态确认框（必须完整落入 LayerTier::ModalStack >= 50_000，完全压住浮岛内容）。
            let dialog = StandardAlertDialog::new(
                DLG_SCRIM_KEY,
                "Confirm Bulk Operation",
                "This dialog must render completely above floating acrylic islands.",
            )
            .scrim_key(DLG_SCRIM_KEY)
            .card_key(DLG_CARD_KEY)
            .warning()
            .confirm_action(DLG_CONFIRM_KEY, "Continue")
            .cancel_action(DLG_CANCEL_KEY, "Cancel")
            .scrim_dismissible(false);
            ui.alert_dialog(dialog);
        }
    }

    let mut rt = AppRuntime::new(IslandModalApp, Vec2::new(800.0, 560.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let island_btn_rect = rt
        .widget_rect(ISLAND_BTN_KEY)
        .expect("floating acrylic island button must lay out");
    let dialog_card_rect = rt
        .widget_rect(DLG_CARD_KEY)
        .expect("alert dialog card must lay out");

    // 1. 浮岛内按钮与文本图元深度严格低于 LayerTier::TRANSIENT_POPUP_BASE。
    let island_max_z = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| {
            let z = p.depth_u16();
            (unbound_abi::LayerTier::GLOBAL_ISLAND_BASE
                ..unbound_abi::LayerTier::TRANSIENT_POPUP_BASE)
                .contains(&z)
        })
        .map(|p| p.depth_u16())
        .max()
        .expect("floating acrylic island must emit primitives");
    assert!(
        island_max_z < unbound_abi::LayerTier::TRANSIENT_POPUP_BASE,
        "floating acrylic island max z ({island_max_z}) must stay below LayerTier::TRANSIENT_POPUP_BASE"
    );

    // 2. 模态遮罩与卡片底板图元全部落入 LayerTier::ModalStack（>= 50_000），严格高于浮岛全部子图元。
    let modal_min_z = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| p.depth_u16() >= unbound_abi::LayerTier::MODAL_STACK_BASE)
        .map(|p| p.depth_u16())
        .min()
        .expect("alert dialog must emit primitives in LayerTier::ModalStack");
    assert!(
        modal_min_z >= unbound_abi::LayerTier::MODAL_STACK_BASE && modal_min_z > island_max_z,
        "modal min z ({modal_min_z}) must be >= MODAL_BASE and strictly > island max z ({island_max_z})"
    );

    // 3. 命中测试同样被模态遮罩截断：点击浮岛按钮所在坐标不得穿透触发底层按钮。
    assert!(
        dialog_card_rect.width() > 0.0 && dialog_card_rect.height() > 0.0,
        "alert dialog card must have non-zero size"
    );
    let click_pt = island_btn_rect.center();
    let _ = rt.pointer_down(click_pt, PointerButton::Left);
    let _ = rt.pointer_up(click_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state().island_btn_clicks,
        0,
        "clicking over floating acrylic island button while alert_dialog is open must not pierce modal scrim"
    );
}

#[test]
fn modal_scrim_dismissible_real_click_delivers_declared_scrim_key() {
    const ROOT_MODAL_KEY: u64 = 0x7300_0001;
    const SCRIM_KEY: u64 = 0x7300_0002;
    const CARD_KEY: u64 = 0x7300_0003;

    #[derive(Default)]
    struct ScrimClickState {
        scrim_clicked: usize,
        open: bool,
    }

    struct ScrimClickApp;

    impl Application for ScrimClickApp {
        type State = ScrimClickState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ScrimClickState {
                scrim_clicked: 0,
                open: true,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event
                && node == SCRIM_KEY
            {
                state.scrim_clicked += 1;
                state.open = false;
                return EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT));
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            if state.open {
                let modal = StandardModal::new(ROOT_MODAL_KEY, ModalSizePreset::Sm)
                    .scrim_key(SCRIM_KEY)
                    .card_key(CARD_KEY)
                    .fixed_size(320.0, 220.0)
                    .close_button(false)
                    .scrim_dismissible(true);
                ui.modal(modal, |body| {
                    body.text_primary(0x7300_0004, "Scrim Click Test", 14.0, 600);
                });
            }
        }
    }

    let mut rt = AppRuntime::new(ScrimClickApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    // 点击卡片外左上角遮罩空白区，必须回传声明的 SCRIM_KEY 并关闭模态框。
    let outside = Vec2::new(16.0, 16.0);
    let _ = rt.pointer_down(outside, PointerButton::Left);
    let _ = rt.pointer_up(outside, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    assert_eq!(rt.state().scrim_clicked, 1);
    assert!(!rt.state().open);
}

// ============================================================================
// StandardModal LayerTier::ModalStack 深化契约、双层嵌套递增与 ModalPlacement 几何测试
// ============================================================================

#[test]
fn standard_modal_z_order_stays_in_modal_band_and_above_high_z_content_overlay() {
    const CONTENT_OVERLAY_KEY: u64 = 0x7550_0001;
    const CONTENT_OVERLAY_TEXT_KEY: u64 = 0x7550_0002;
    const MODAL_ROOT_KEY: u64 = 0x7550_0010;
    const MODAL_CARD_KEY: u64 = 0x7550_0011;
    const MODAL_BODY_KEY: u64 = 0x7550_0012;

    struct HighZOverlayModalApp;

    impl Application for HighZOverlayModalApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 1. 高 Z 序内容覆盖层（z_index = 1800，位于 LayerTier::GlobalIsland 高位）。
            let overlay_desc = RawNodeDesc::container()
                .column()
                .absolute()
                .bounds(24.0, 24.0, 420.0, 320.0)
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    1_800,
                )))
                .portal_root()
                .fill_token(u32::from(unbound_theme::Token::SURFACE_RAISED.raw()));
            ui.container(CONTENT_OVERLAY_KEY, overlay_desc, |ov| {
                ov.text_primary(
                    CONTENT_OVERLAY_TEXT_KEY,
                    "High Z Content Overlay",
                    14.0,
                    600,
                );
            });

            // 2. 标准通用模态框（必须完整落入 LayerTier::ModalStack >= 50_000，严格高于内容覆盖层）。
            let modal = StandardModal::new(MODAL_ROOT_KEY, ModalSizePreset::Md)
                .card_key(MODAL_CARD_KEY)
                .title("Modal Above Content Overlay");
            ui.modal(modal, |body| {
                body.text_wrapped(MODAL_BODY_KEY, "Modal body text", 14.0, 400);
            });
        }
    }

    let mut rt = AppRuntime::new(HighZOverlayModalApp, Vec2::new(960.0, 640.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let card_rect = rt
        .widget_rect(MODAL_CARD_KEY)
        .expect("standard modal card must lay out");

    let content_overlay_max_z = rt
        .scene()
        .primitives
        .iter()
        .map(|p| p.depth_u16())
        .filter(|&z| (1800..LayerTier::TRANSIENT_POPUP_BASE).contains(&z))
        .max()
        .expect("high-z content overlay must emit primitives in 1800..POPUP_BASE");

    let modal_min_z = rt
        .scene()
        .primitives
        .iter()
        .map(|p| p.depth_u16())
        .filter(|&z| z >= LayerTier::MODAL_STACK_BASE)
        .min()
        .expect("standard modal must emit primitives in LayerTier::ModalStack");

    assert!(
        modal_min_z >= LayerTier::MODAL_STACK_BASE && modal_min_z > content_overlay_max_z,
        "modal min z ({modal_min_z}) must be >= MODAL_BASE and strictly > content overlay max z ({content_overlay_max_z})"
    );

    // 验证卡片内所有高于 Popup 的图元全部落入 LayerTier::ModalStack，不发生层带泄漏。
    let mut modal_card_prim_count = 0usize;
    for prim in &rt.scene().primitives {
        let within_card = prim.local_pos[0] >= card_rect.origin.x - 0.5
            && prim.local_pos[0] + prim.size[0] <= card_rect.max().x + 0.5
            && prim.local_pos[1] >= card_rect.origin.y - 0.5
            && prim.local_pos[1] + prim.size[1] <= card_rect.max().y + 0.5;
        if within_card && prim.depth_u16() >= LayerTier::TRANSIENT_POPUP_BASE {
            modal_card_prim_count += 1;
            assert!(
                prim.depth_u16() >= LayerTier::MODAL_STACK_BASE,
                "modal card primitive z ({}) leaked below LayerTier::MODAL_STACK_BASE",
                prim.depth_u16()
            );
        }
    }
    assert!(
        modal_card_prim_count > 0,
        "standard modal card must emit primitives within its laid-out rect"
    );
}

#[test]
fn nested_standard_modals_assign_strictly_increasing_modal_z_order() {
    const MODAL_1_KEY: u64 = 0x7550_0100;
    const MODAL_1_CARD_KEY: u64 = 0x7550_0101;
    const MODAL_1_BODY_KEY: u64 = 0x7550_0102;
    const MODAL_2_KEY: u64 = 0x7550_0200;
    const MODAL_2_CARD_KEY: u64 = 0x7550_0201;
    const MODAL_2_BODY_KEY: u64 = 0x7550_0202;

    struct NestedModalsApp;

    impl Application for NestedModalsApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 第一层模态框贴左、第二层模态框贴右，确保两层卡片坐标互不重叠，便于精准核验各层 Z 序与落点。
            let first = StandardModal::new(MODAL_1_KEY, ModalSizePreset::Sm)
                .card_key(MODAL_1_CARD_KEY)
                .fixed_size(280.0, 220.0)
                .placement(ModalPlacement::DockedLeft { margin: 20.0 })
                .title("Primary Modal");
            ui.modal(first, |body| {
                body.text_primary(MODAL_1_BODY_KEY, "Layer 1", 14.0, 500);
            });

            let second = StandardModal::new(MODAL_2_KEY, ModalSizePreset::Sm)
                .card_key(MODAL_2_CARD_KEY)
                .fixed_size(280.0, 220.0)
                .docked_right(20.0)
                .title("Nested Modal");
            ui.modal(second, |body| {
                body.text_primary(MODAL_2_BODY_KEY, "Layer 2", 14.0, 500);
            });
        }
    }

    let vp = Vec2::new(960.0, 640.0);
    let mut rt = AppRuntime::new(NestedModalsApp, vp);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    let card1 = rt
        .widget_rect(MODAL_1_CARD_KEY)
        .expect("first modal card must lay out");
    let card2 = rt
        .widget_rect(MODAL_2_CARD_KEY)
        .expect("second modal card must lay out");

    // 验证非居中定位的渲染坐标与 resolve_card_rect 完全一致。
    let expected_card1 = StandardModal::new(MODAL_1_KEY, ModalSizePreset::Sm)
        .fixed_size(280.0, 220.0)
        .placement(ModalPlacement::DockedLeft { margin: 20.0 })
        .resolve_card_rect(vp);
    let expected_card2 = StandardModal::new(MODAL_2_KEY, ModalSizePreset::Sm)
        .fixed_size(280.0, 220.0)
        .docked_right(20.0)
        .resolve_card_rect(vp);
    assert!((card1.origin.x - expected_card1.origin.x).abs() <= 0.5);
    assert!((card1.origin.y - expected_card1.origin.y).abs() <= 0.5);
    assert!((card2.origin.x - expected_card2.origin.x).abs() <= 0.5);
    assert!((card2.origin.y - expected_card2.origin.y).abs() <= 0.5);

    let collect_card_z = |card: Rect| -> Vec<u16> {
        rt.scene()
            .primitives
            .iter()
            .filter(|prim| {
                prim.depth_u16() >= LayerTier::MODAL_STACK_BASE
                    && prim.local_pos[0] >= card.origin.x - 0.5
                    && prim.local_pos[0] + prim.size[0] <= card.max().x + 0.5
                    && prim.local_pos[1] >= card.origin.y - 0.5
                    && prim.local_pos[1] + prim.size[1] <= card.max().y + 0.5
            })
            .map(|prim| prim.depth_u16())
            .collect()
    };

    let layer1_zs = collect_card_z(card1);
    let layer2_zs = collect_card_z(card2);
    let layer1_min = *layer1_zs
        .iter()
        .min()
        .expect("first modal card must emit modal-band primitives");
    let layer1_max = *layer1_zs
        .iter()
        .max()
        .expect("first modal card must emit modal-band primitives");
    let layer2_min = *layer2_zs
        .iter()
        .min()
        .expect("second modal card must emit modal-band primitives");

    assert!(
        layer1_min >= LayerTier::MODAL_STACK_BASE
            && layer1_max < LayerTier::MODAL_STACK_BASE + LayerTier::MODAL_STACK_STRIDE,
        "first modal layer z range [{layer1_min}, {layer1_max}] must stay in first modal slot"
    );
    assert!(
        layer2_min >= LayerTier::MODAL_STACK_BASE + LayerTier::MODAL_STACK_STRIDE
            && layer2_min > layer1_max,
        "second modal min z ({layer2_min}) must be >= MODAL_BASE + 1000 and strictly > first modal max z ({layer1_max})"
    );
}

#[test]
fn modal_placement_resolve_card_rect_computes_docked_and_anchored_clamps() {
    let vp = Vec2::new(1000.0, 700.0);

    // 1. DockedRight：贴靠右边缘并垂直居中。
    let right_16 = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(320.0, 260.0)
        .docked_right(16.0)
        .resolve_card_rect(vp);
    assert!((right_16.origin.x - (1000.0 - 320.0 - 16.0)).abs() <= 0.5);
    assert!((right_16.origin.y - (700.0 - 260.0) * 0.5).abs() <= 0.5);
    assert!((right_16.width() - 320.0).abs() <= 0.5);
    assert!((right_16.height() - 260.0).abs() <= 0.5);

    // DockedRight 负 margin 与零 margin 均安全钳制，不越出右边缘。
    let right_neg = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(320.0, 260.0)
        .docked_right(-24.0)
        .resolve_card_rect(vp);
    assert!((right_neg.origin.x - (1000.0 - 320.0)).abs() <= 0.5);
    assert!(right_neg.max().x <= vp.x + 0.5);

    // 2. DockedLeft：贴靠左边缘并垂直居中；超大 margin 自动钳制不越界。
    let left_16 = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(300.0, 240.0)
        .placement(ModalPlacement::DockedLeft { margin: 16.0 })
        .resolve_card_rect(vp);
    assert!((left_16.origin.x - 16.0).abs() <= 0.5);
    assert!((left_16.origin.y - (700.0 - 240.0) * 0.5).abs() <= 0.5);

    let left_clamped = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(300.0, 240.0)
        .placement(ModalPlacement::DockedLeft { margin: 900.0 })
        .resolve_card_rect(vp);
    assert!(left_clamped.max().x <= vp.x + 0.5);

    // 3. DockedBottom：水平居中并贴靠底边缘。
    let bottom_20 = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(400.0, 200.0)
        .placement(ModalPlacement::DockedBottom { margin: 20.0 })
        .resolve_card_rect(vp);
    assert!((bottom_20.origin.x - (1000.0 - 400.0) * 0.5).abs() <= 0.5);
    assert!((bottom_20.origin.y - (700.0 - 200.0 - 20.0)).abs() <= 0.5);

    // 4. Anchored：下方空间充足时落在锚点下方左对齐。
    let top_anchor = Rect::new(120.0, 100.0, 140.0, 36.0);
    let below = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(320.0, 220.0)
        .anchored(top_anchor)
        .resolve_card_rect(vp);
    assert!((below.origin.x - 120.0).abs() <= 0.5);
    assert!(below.origin.y >= top_anchor.max().y);
    assert!(below.max().y <= vp.y - 16.0 + 0.5);

    // 5. Anchored：下方空间不足时自动翻转到锚点上方，且不越过安全区。
    let bottom_anchor = Rect::new(200.0, 620.0, 140.0, 36.0);
    let flipped = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(320.0, 220.0)
        .anchored(bottom_anchor)
        .resolve_card_rect(vp);
    assert!(
        flipped.max().y <= bottom_anchor.origin.y + 0.5,
        "anchored modal must flip above anchor when bottom space is insufficient: {flipped:?}"
    );
    assert!(flipped.origin.y >= 16.0 - 0.5);

    // 6. Anchored：锚点越出左右边界时严格钳制在 [16, vp - 16] 内。
    let far_right_anchor = Rect::new(940.0, 120.0, 100.0, 32.0);
    let clamped_right = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(320.0, 220.0)
        .anchored(far_right_anchor)
        .resolve_card_rect(vp);
    assert!(clamped_right.origin.x >= 16.0 - 0.5);
    assert!(clamped_right.max().x <= vp.x - 16.0 + 0.5);

    let far_left_anchor = Rect::new(-40.0, 120.0, 80.0, 32.0);
    let clamped_left = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .fixed_size(320.0, 220.0)
        .anchored(far_left_anchor)
        .resolve_card_rect(vp);
    assert!((clamped_left.origin.x - 16.0).abs() <= 0.5);
}

// ============================================================================
// 弹窗决策作用域护栏与标准三按钮关窗确认弹窗契约（#1292 / ADR-0092）
// ============================================================================

struct PromptGuardrailState {
    scope: PromptSuppressionScope,
    checkbox_checked: bool,
    clicked_nodes: Vec<u64>,
}

struct PromptGuardrailApp;

impl Application for PromptGuardrailApp {
    type State = PromptGuardrailState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        PromptGuardrailState {
            scope: PromptSuppressionScope::NeverSuppress,
            checkbox_checked: false,
            clicked_nodes: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } => {
                state.clicked_nodes.push(node);
                if node == ALERT_CHECKBOX_KEY {
                    state.checkbox_checked = !state.checkbox_checked;
                }
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let descriptor = PromptDescriptor::new(
            "app.test.guardrail",
            "Guardrail Confirmation",
            "Guardrail Confirmation",
        )
        .scope(state.scope);

        let dialog = StandardAlertDialog::new(
            ALERT_KEY,
            "Delete Production Snapshot",
            "This operation cannot be undone.",
        )
        .cancel_action(ALERT_CANCEL_KEY, "Cancel")
        .confirm_action(ALERT_CONFIRM_KEY, "Confirm")
        .with_descriptor_checkbox(
            &descriptor,
            ALERT_CHECKBOX_KEY,
            "Do not ask again",
            state.checkbox_checked,
        );
        ui.alert_dialog(dialog);
    }
}

#[test]
fn alert_dialog_suppression_scope_never_suppress_hides_checkbox_in_headless_runtime() {
    // 无论链式调用顺序如何，NeverSuppress 均强制清除复选框并排除出焦点作用域。
    let d_before = StandardAlertDialog::new(ALERT_KEY, "Purge", "Irreversible.")
        .checkbox(ALERT_CHECKBOX_KEY, "Do not ask again", true)
        .suppression_scope(PromptSuppressionScope::NeverSuppress);
    assert!(d_before.effective_checkbox().is_none());
    assert!(!d_before.focus_scope().contains(&ALERT_CHECKBOX_KEY));

    let d_after = StandardAlertDialog::new(ALERT_KEY, "Purge", "Irreversible.")
        .suppression_scope(PromptSuppressionScope::NeverSuppress)
        .checkbox(ALERT_CHECKBOX_KEY, "Do not ask again", true);
    assert!(d_after.effective_checkbox().is_none());
    assert!(!d_after.focus_scope().contains(&ALERT_CHECKBOX_KEY));

    // 无头运行时验证：NeverSuppress 绝不渲染复选框节点。
    let mut rt = AppRuntime::new(PromptGuardrailApp, Vec2::new(960.0, 640.0));
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.widget_rect(ALERT_CHECKBOX_KEY).is_none(),
        "NeverSuppress dialog must never lay out or render suppression checkbox"
    );

    // 切换至 Persistent：复选框正常渲染且点击可切换状态。
    rt.state_mut().scope = PromptSuppressionScope::Persistent;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let cb_rect = rt
        .widget_rect(ALERT_CHECKBOX_KEY)
        .expect("Persistent dialog must render suppression checkbox");
    let center = Vec2::new(
        cb_rect.origin.x + cb_rect.width() * 0.5,
        cb_rect.origin.y + cb_rect.height() * 0.5,
    );
    let _ = rt.pointer_move(center);
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_up(center, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.state().checkbox_checked);

    // 切换至 SessionOnly：复选框同样正常渲染。
    rt.state_mut().scope = PromptSuppressionScope::SessionOnly;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.widget_rect(ALERT_CHECKBOX_KEY).is_some(),
        "SessionOnly dialog must render suppression checkbox"
    );
}

struct WindowCloseDialogHarnessState {
    open: bool,
    with_remember_checkbox: bool,
    remember_checked: bool,
    clicked_nodes: Vec<u64>,
    dismissed_overlays: Vec<u64>,
}

struct WindowCloseDialogHarnessApp;

const WINDOW_CLOSE_DIALOG_KEY: u64 = 0x1292_0100;

impl Application for WindowCloseDialogHarnessApp {
    type State = WindowCloseDialogHarnessState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        WindowCloseDialogHarnessState {
            open: true,
            with_remember_checkbox: true,
            remember_checked: false,
            clicked_nodes: Vec::new(),
            dismissed_overlays: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let keys =
            WindowCloseDialogKeys::derived(WINDOW_CLOSE_DIALOG_KEY, state.with_remember_checkbox);
        match event {
            AppEvent::Click { node, .. } => {
                state.clicked_nodes.push(node);
                if keys.remember_checkbox == Some(node) {
                    state.remember_checked = !state.remember_checked;
                }
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            AppEvent::OverlayDismissed { node } => {
                state.dismissed_overlays.push(node);
                if node == WINDOW_CLOSE_DIALOG_KEY {
                    state.open = false;
                }
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            BG_BUTTON_KEY,
            ButtonDesc::label("Background").variant(ButtonVariant::Secondary),
        );
        if state.open {
            let keys = WindowCloseDialogKeys::derived(
                WINDOW_CLOSE_DIALOG_KEY,
                state.with_remember_checkbox,
            );
            let dialog = StandardAlertDialog::window_close_confirm(
                keys,
                Locale::EnUs,
                state.remember_checked,
            );
            ui.alert_dialog(dialog);
        }
    }
}

#[test]
fn alert_dialog_window_close_confirm_renders_three_buttons_and_safe_focus_contract() {
    let keys = WindowCloseDialogKeys::derived(WINDOW_CLOSE_DIALOG_KEY, true);
    let cb_key = keys
        .remember_checkbox
        .expect("derived keys with checkbox must include remember_checkbox");

    let mut rt = AppRuntime::new(WindowCloseDialogHarnessApp, Vec2::new(960.0, 640.0));
    let _ = rt.frame(1.0 / 60.0);

    // 初始焦点必须落在安全 Cancel 按钮，避免误按 Enter 直接退出应用。
    assert_eq!(rt.context().focused_raw(), Some(keys.cancel));

    // 三按钮与勾选槽位均正确布局且互不重叠。
    let tray_rect = rt
        .widget_rect(keys.minimize_to_tray)
        .expect("minimize-to-tray button must lay out");
    let cancel_rect = rt
        .widget_rect(keys.cancel)
        .expect("cancel button must lay out");
    let exit_rect = rt.widget_rect(keys.exit).expect("exit button must lay out");
    let cb_rect = rt
        .widget_rect(cb_key)
        .expect("remember checkbox must lay out");
    assert!(tray_rect.width() > 0.0 && cancel_rect.width() > 0.0 && exit_rect.width() > 0.0);
    assert!(cb_rect.width() > 0.0);
    assert!(tray_rect.max().x <= cancel_rect.origin.x + 0.5);
    assert!(cancel_rect.max().x <= exit_rect.origin.x + 0.5);

    // 立即按 Enter 绝不能触发退出按钮。
    let _ = rt.key(AppKey::Enter, true, Modifiers::default());
    let _ = rt.key(AppKey::Enter, false, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.state().clicked_nodes.contains(&keys.exit),
        "initial Enter on window-close dialog must not immediately trigger exit"
    );

    // 点击复选框与最小化到托盘按钮均能准确派发点击事件。
    for rect in [cb_rect, tray_rect] {
        let pt = Vec2::new(
            rect.origin.x + rect.width() * 0.5,
            rect.origin.y + rect.height() * 0.5,
        );
        let _ = rt.pointer_move(pt);
        let _ = rt.pointer_down(pt, PointerButton::Left);
        let _ = rt.pointer_up(pt, PointerButton::Left);
        let _ = rt.frame(1.0 / 60.0);
    }
    assert!(rt.state().remember_checked);
    assert!(rt.state().clicked_nodes.contains(&keys.minimize_to_tray));

    // 关闭勾选槽位后不再渲染复选框。
    rt.state_mut().with_remember_checkbox = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.widget_rect(cb_key).is_none());

    // Esc 正常关闭关窗确认弹窗。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.key(AppKey::Escape, false, Modifiers::default());
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.state().open);
    assert!(
        rt.state()
            .dismissed_overlays
            .contains(&WINDOW_CLOSE_DIALOG_KEY)
    );
}

#[test]
fn prompt_decision_store_and_registry_contract_integration() {
    let mut reg = PromptDecisionRegistry::with_builtins();
    reg.register(
        PromptDescriptor::new("app.export.overwrite", "Overwrite file", "Overwrite file")
            .action("overwrite", "Overwrite", "Overwrite")
            .scope(PromptSuppressionScope::Persistent)
            .placement(PromptDisplayPlacement::GenericList),
    );
    reg.register(
        PromptDescriptor::new("app.paste.large", "Large paste", "Large paste")
            .action("paste", "Paste", "Paste")
            .scope(PromptSuppressionScope::SessionOnly)
            .placement(PromptDisplayPlacement::GenericList),
    );
    reg.register(
        PromptDescriptor::new("app.workspace.purge", "Purge workspace", "Purge workspace")
            .action("purge", "Purge", "Purge")
            .scope(PromptSuppressionScope::NeverSuppress),
    );

    let mut store = PromptDecisionStore::new();
    store
        .set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY))
        .expect("window close SSOT write should succeed");
    store
        .remember(&reg, "app.export.overwrite", "overwrite")
        .expect("persistent prompt should save");
    store
        .remember(&reg, "app.paste.large", "paste")
        .expect("session prompt should save");
    assert_eq!(
        store.remember(&reg, "app.workspace.purge", "purge"),
        Err(PromptDecisionError::NeverSuppress {
            prompt_id: "app.workspace.purge".to_owned(),
        })
    );

    // serde 往返：仅持久化 Persistent 条目，SessionOnly 不落盘。
    let json = serde_json::to_string(&store).expect("serialize store");
    let mut restored: PromptDecisionStore = serde_json::from_str(&json).expect("deserialize store");
    assert_eq!(
        restored.window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );
    assert_eq!(restored.get("app.export.overwrite"), Some("overwrite"));
    assert_eq!(restored.get("app.paste.large"), None);

    // 所见即所清：清空通用列表绝不影响 DedicatedControl 的 unbound.window.close。
    assert_eq!(restored.generic_list_count(&reg), 1);
    assert_eq!(restored.clear_generic_list(&reg), 1);
    assert_eq!(restored.generic_list_count(&reg), 0);
    assert_eq!(
        restored.get(PROMPT_ID_WINDOW_CLOSE),
        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
    );

    // 显式切回 exit 与 ask（移除）。
    restored
        .set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT))
        .expect("set exit");
    assert_eq!(
        restored.window_close_action(),
        Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
    );
    restored
        .set_window_close_action(None)
        .expect("reset to ask");
    assert_eq!(restored.window_close_action(), None);
}

// ============================================================================
// #1577 三档视口自适应高度几何契约（StandardAlertDialog & StandardModal）
// ============================================================================

#[test]
fn alert_dialog_three_tier_viewport_adaptive_height_contract() {
    const DLG_KEY: u64 = 0x1577_0001;
    const DLG_CARD_KEY: u64 = 0x1577_0002;
    const DLG_CONFIRM_KEY: u64 = 0x1577_0003;
    const DLG_CANCEL_KEY: u64 = 0x1577_0004;

    struct AdaptiveAlertState {
        message: String,
    }

    struct AdaptiveAlertApp {
        initial_message: String,
    }

    impl Application for AdaptiveAlertApp {
        type State = AdaptiveAlertState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            AdaptiveAlertState {
                message: self.initial_message.clone(),
            }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let dialog =
                StandardAlertDialog::new(DLG_KEY, "Adaptive Alert", state.message.as_str())
                    .card_key(DLG_CARD_KEY)
                    .cancel_action(DLG_CANCEL_KEY, "Cancel")
                    .confirm_action(DLG_CONFIRM_KEY, "Confirm");
            ui.alert_dialog(dialog);
        }
    }

    let body_scroll_key = unbound_app::mix_key(DLG_KEY, 5);
    let tall_vp = Vec2::new(1920.0, 1080.0);
    let short_vp = Vec2::new(1280.0, 360.0);

    // 档位 1：短正文 + 高窗（1920×1080）紧贴内容，无留白拉扯，无滚动溢出。
    let mut short_rt = AppRuntime::new(
        AdaptiveAlertApp {
            initial_message: "Proceed with this quick action?".to_owned(),
        },
        tall_vp,
    );
    let _ = short_rt.frame(1.0 / 60.0);
    let _ = short_rt.frame(1.0 / 60.0);

    let short_card = short_rt
        .widget_rect(DLG_CARD_KEY)
        .expect("short alert card must lay out");
    assert!(
        short_card.height() < 320.0,
        "short alert dialog on 1920x1080 must hug content (< 320dp), got {}",
        short_card.height()
    );
    assert!(
        ((short_card.origin.y + short_card.max().y) * 0.5 - tall_vp.y * 0.5).abs() <= 1.0,
        "short alert dialog must stay vertically centered, got {short_card:?}"
    );
    let short_scroll = short_rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == body_scroll_key)
        .expect("short alert body adaptive scroll area must exist");
    assert!(
        short_scroll.content_size.y <= short_scroll.viewport.height() + 0.5,
        "short alert body must not overflow: content={} viewport={}",
        short_scroll.content_size.y,
        short_scroll.viewport.height()
    );

    // 档位 2：长正文 + 高窗（1920×1080）突破原 520dp/600dp 限制自然伸展至安全区（vp_h - 32 = 1048dp）并激活滚动条。
    let long_message = (0..80)
        .map(|i| format!("Line {i:02}: Detailed diagnostic entry explaining why the operation requires review."))
        .collect::<Vec<_>>()
        .join("\n");
    let mut long_tall_rt = AppRuntime::new(
        AdaptiveAlertApp {
            initial_message: long_message.clone(),
        },
        tall_vp,
    );
    let _ = long_tall_rt.frame(1.0 / 60.0);
    let _ = long_tall_rt.frame(1.0 / 60.0);

    let long_tall_card = long_tall_rt
        .widget_rect(DLG_CARD_KEY)
        .expect("long tall alert card must lay out");
    let tall_safe_max = tall_vp.y - DIALOG_VIEWPORT_INSET;
    assert!(
        long_tall_card.height() > 600.0,
        "long alert dialog on 1920x1080 must expand past 600dp (no 520dp cap), got {}",
        long_tall_card.height()
    );
    assert!(
        long_tall_card.height() <= tall_safe_max + 0.5,
        "long alert dialog on 1920x1080 must stay within safe max {tall_safe_max}, got {}",
        long_tall_card.height()
    );
    assert!(long_tall_card.origin.y >= 15.5 && long_tall_card.max().y <= tall_vp.y - 15.5);
    let long_tall_scroll = long_tall_rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == body_scroll_key)
        .expect("long tall alert body scroll area must exist");
    assert!(
        long_tall_scroll.content_size.y > long_tall_scroll.viewport.height() + 1.0,
        "very long alert body on 1920x1080 must activate vertical scrolling: content={} viewport={}",
        long_tall_scroll.content_size.y,
        long_tall_scroll.viewport.height()
    );

    // 档位 3：长正文 + 矮窗（1280×360）严格钳制在安全区（328dp）内零溢出，并激活按需滚动。
    let mut long_short_rt = AppRuntime::new(
        AdaptiveAlertApp {
            initial_message: long_message,
        },
        short_vp,
    );
    let _ = long_short_rt.frame(1.0 / 60.0);
    let _ = long_short_rt.frame(1.0 / 60.0);

    let long_short_card = long_short_rt
        .widget_rect(DLG_CARD_KEY)
        .expect("long short alert card must lay out");
    let short_safe_max = short_vp.y - DIALOG_VIEWPORT_INSET;
    assert!(
        long_short_card.height() <= short_safe_max + 0.5,
        "alert dialog on 1280x360 must clamp to <= {short_safe_max}, got {}",
        long_short_card.height()
    );
    assert!(long_short_card.origin.y >= 15.5 && long_short_card.max().y <= short_vp.y - 15.5);
    let long_short_scroll = long_short_rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == body_scroll_key)
        .expect("long short alert body scroll area must exist");
    assert!(
        long_short_scroll.content_size.y > long_short_scroll.viewport.height() + 1.0,
        "long alert body on 1280x360 must activate scrolling: content={} viewport={}",
        long_short_scroll.content_size.y,
        long_short_scroll.viewport.height()
    );
}

#[test]
fn modal_three_tier_viewport_adaptive_height_contract() {
    const MDL_KEY: u64 = 0x1577_0101;
    const MDL_CARD_KEY: u64 = 0x1577_0102;
    const MDL_ITEM_BASE: u64 = 0x1577_0200;

    struct AdaptiveModalState {
        row_count: usize,
    }

    struct AdaptiveModalApp {
        row_count: usize,
    }

    impl Application for AdaptiveModalApp {
        type State = AdaptiveModalState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            AdaptiveModalState {
                row_count: self.row_count,
            }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let modal = StandardModal::new(MDL_KEY, ModalSizePreset::Md)
                .card_key(MDL_CARD_KEY)
                .title("Adaptive Modal");
            ui.modal(modal, |body| {
                for idx in 0..state.row_count {
                    let row_desc = RawNodeDesc::container()
                        .row()
                        .width(unbound_abi::Dim::percent(100.0))
                        .height(unbound_abi::Dim::px(28.0));
                    body.container(MDL_ITEM_BASE + idx as u64, row_desc, |row| {
                        row.text_primary(
                            MDL_ITEM_BASE + 10_000 + idx as u64,
                            format!("Setting row {idx}"),
                            14.0,
                            400,
                        );
                    });
                }
            });
        }
    }

    let body_scroll_key = unbound_app::mix_key(MDL_KEY, 6);
    let tall_vp = Vec2::new(1920.0, 1080.0);
    let short_vp = Vec2::new(1280.0, 360.0);

    // 档位 1：短内容 + 高窗（1920×1080）紧贴内容且宽度保持 Md 预设 560dp，无滚动溢出。
    let mut short_rt = AppRuntime::new(AdaptiveModalApp { row_count: 2 }, tall_vp);
    let _ = short_rt.frame(1.0 / 60.0);
    let _ = short_rt.frame(1.0 / 60.0);

    let short_card = short_rt
        .widget_rect(MDL_CARD_KEY)
        .expect("short modal card must lay out");
    assert!(
        (short_card.width() - 560.0).abs() <= 0.5,
        "Md modal width must match preset 560dp, got {}",
        short_card.width()
    );
    assert!(
        short_card.height() < 300.0,
        "short Md modal on 1920x1080 must hug content (< 300dp), got {}",
        short_card.height()
    );
    let short_scroll = short_rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == body_scroll_key)
        .expect("short modal body adaptive scroll area must exist");
    assert!(
        short_scroll.content_size.y <= short_scroll.viewport.height() + 0.5,
        "short modal body must not overflow: content={} viewport={}",
        short_scroll.content_size.y,
        short_scroll.viewport.height()
    );

    // 档位 2：长内容 + 高窗（1920×1080）突破 600dp 伸展至安全区上限（1048dp）并激活滚动条。
    let mut long_tall_rt = AppRuntime::new(AdaptiveModalApp { row_count: 35 }, tall_vp);
    let _ = long_tall_rt.frame(1.0 / 60.0);
    let _ = long_tall_rt.frame(1.0 / 60.0);

    let long_tall_card = long_tall_rt
        .widget_rect(MDL_CARD_KEY)
        .expect("long tall modal card must lay out");
    let tall_safe_max = tall_vp.y - DIALOG_VIEWPORT_INSET;
    assert!(
        long_tall_card.height() > 600.0,
        "long Md modal on 1920x1080 must expand past 600dp, got {}",
        long_tall_card.height()
    );
    assert!(
        long_tall_card.height() <= tall_safe_max + 0.5,
        "long Md modal on 1920x1080 must stay within safe max {tall_safe_max}, got {}",
        long_tall_card.height()
    );
    let long_tall_scroll = long_tall_rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == body_scroll_key)
        .expect("long tall modal body scroll area must exist");
    assert!(
        long_tall_scroll.content_size.y > long_tall_scroll.viewport.height() + 1.0,
        "long modal body on 1920x1080 must activate scrolling: content={} viewport={}",
        long_tall_scroll.content_size.y,
        long_tall_scroll.viewport.height()
    );

    // 档位 3：长内容 + 矮窗（1280×360）严格钳制在安全区（328dp）内不溢出并激活按需滚动。
    let mut long_short_rt = AppRuntime::new(AdaptiveModalApp { row_count: 20 }, short_vp);
    let _ = long_short_rt.frame(1.0 / 60.0);
    let _ = long_short_rt.frame(1.0 / 60.0);

    let long_short_card = long_short_rt
        .widget_rect(MDL_CARD_KEY)
        .expect("long short modal card must lay out");
    let short_safe_max = short_vp.y - DIALOG_VIEWPORT_INSET;
    assert!(
        long_short_card.height() <= short_safe_max + 0.5,
        "Md modal on 1280x360 must clamp to <= {short_safe_max}, got {}",
        long_short_card.height()
    );
    assert!(long_short_card.origin.y >= 15.5 && long_short_card.max().y <= short_vp.y - 15.5);
    let long_short_scroll = long_short_rt
        .scroll_areas()
        .iter()
        .find(|a| a.id == body_scroll_key)
        .expect("long short modal body scroll area must exist");
    assert!(
        long_short_scroll.content_size.y > long_short_scroll.viewport.height() + 1.0,
        "long modal body on 1280x360 must activate scrolling: content={} viewport={}",
        long_short_scroll.content_size.y,
        long_short_scroll.viewport.height()
    );
}

#[test]
fn modal_with_width_full_and_docked_height_semantics() {
    let vp = Vec2::new(1920.0, 1080.0);

    // 1. with_width(640) 默认启用自适应高度，宽度为 640dp，最大高度受 vp_h - 32 钳制。
    let custom_w = StandardModal::new(MODAL_KEY, ModalSizePreset::Md).with_width(640.0);
    assert!(custom_w.uses_adaptive_height());
    let custom_w_rect = custom_w.resolve_card_rect(vp);
    assert!((custom_w_rect.width() - 640.0).abs() <= 0.5);
    assert!((custom_w_rect.height() - (vp.y - DIALOG_VIEWPORT_INSET)).abs() <= 0.5);

    // 2. Full 保持 92% × 90% 近全屏工作台语义，不启用自适应高度。
    let full = StandardModal::new(MODAL_KEY, ModalSizePreset::Full);
    assert!(!full.uses_adaptive_height());
    let full_rect = full.resolve_card_rect(vp);
    assert!((full_rect.width() - vp.x * 0.92).abs() <= 0.5);
    assert!((full_rect.height() - vp.y * 0.90).abs() <= 0.5);

    // 3. DockedLeft / DockedRight 在未显式指定 fixed_size 时保持全高拉满（vp_h - 32）。
    let docked_left = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm)
        .placement(ModalPlacement::DockedLeft { margin: 16.0 });
    assert!(!docked_left.uses_adaptive_height());
    let left_rect = docked_left.resolve_card_rect(vp);
    assert!((left_rect.width() - 420.0).abs() <= 0.5);
    assert!((left_rect.height() - (vp.y - DIALOG_VIEWPORT_INSET)).abs() <= 0.5);

    let docked_right = StandardModal::new(MODAL_KEY, ModalSizePreset::Sm).docked_right(16.0);
    assert!(!docked_right.uses_adaptive_height());
    let right_rect = docked_right.resolve_card_rect(vp);
    assert!((right_rect.width() - 420.0).abs() <= 0.5);
    assert!((right_rect.height() - (vp.y - DIALOG_VIEWPORT_INSET)).abs() <= 0.5);

    // 4. fixed_size(w, h) 显式固定宽高，不启用自适应高度。
    let fixed = StandardModal::new(MODAL_KEY, ModalSizePreset::Md).fixed_size(480.0, 320.0);
    assert!(!fixed.uses_adaptive_height());
    let fixed_rect = fixed.resolve_card_rect(vp);
    assert!((fixed_rect.width() - 480.0).abs() <= 0.5);
    assert!((fixed_rect.height() - 320.0).abs() <= 0.5);
}

#[test]
fn modal_scrim_card_hit_and_z_order_invariants() {
    use unbound_app::prelude::{SurfaceStyle, ThemeKind};
    const ROOT_KEY: u64 = 0x7900_0001;
    const SCRIM_KEY: u64 = 0x7900_0002;
    const CARD_KEY: u64 = 0x7900_0003;
    const CONFIRM_KEY: u64 = 0x7900_0004;
    const CANCEL_KEY: u64 = 0x7900_0005;

    #[derive(Copy, Clone, PartialEq, Eq)]
    enum Kind {
        AlertDialog,
        Modal,
        ModalScrim,
    }

    struct ZOrderState {
        kind: Kind,
        scrim_clicks: usize,
        confirm_clicks: usize,
        open: bool,
    }

    struct ZOrderApp(Kind);

    impl Application for ZOrderApp {
        type State = ZOrderState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ZOrderState {
                kind: self.0,
                scrim_clicks: 0,
                confirm_clicks: 0,
                open: true,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } if node == SCRIM_KEY => {
                    state.scrim_clicks += 1;
                    state.open = false;
                    EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
                }
                AppEvent::Click { node, .. } if node == CONFIRM_KEY => {
                    state.confirm_clicks += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            if !state.open {
                return;
            }
            match state.kind {
                Kind::AlertDialog => {
                    let dialog = StandardAlertDialog::new(
                        ROOT_KEY,
                        "Confirm Action",
                        "Blank area inside card must block scrim click.",
                    )
                    .scrim_key(SCRIM_KEY)
                    .card_key(CARD_KEY)
                    .cancel_action(CANCEL_KEY, "Cancel")
                    .confirm_action(CONFIRM_KEY, "Apply")
                    .scrim_dismissible(true);
                    ui.alert_dialog(dialog);
                }
                Kind::Modal => {
                    let modal = StandardModal::new(ROOT_KEY, ModalSizePreset::Sm)
                        .scrim_key(SCRIM_KEY)
                        .card_key(CARD_KEY)
                        .fixed_size(360.0, 260.0)
                        .close_button(false)
                        .scrim_dismissible(true);
                    ui.modal(modal, |body| {
                        body.button(CONFIRM_KEY, ButtonDesc::label("Apply"));
                    });
                }
                Kind::ModalScrim => {
                    ui.modal_scrim(SCRIM_KEY, CARD_KEY, 360.0, 260.0, |body| {
                        body.button(CONFIRM_KEY, ButtonDesc::label("Apply"));
                    });
                }
            }
        }
    }

    for kind in [Kind::AlertDialog, Kind::Modal, Kind::ModalScrim] {
        for theme in [ThemeKind::Light, ThemeKind::Dark] {
            let mut rt = AppRuntime::new(ZOrderApp(kind), Vec2::new(1024.0, 768.0));
            rt.set_theme(theme);
            rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
            let _ = rt.frame(1.0 / 60.0);
            let _ = rt.frame(1.0 / 60.0);

            // 1. Scrim 图元与命中区均锁定在 50_000。
            let scrim_key = SCRIM_KEY
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(1);
            let scrim_span = rt
                .scene()
                .node_spans
                .get(&scrim_key)
                .or_else(|| rt.scene().node_spans.get(&SCRIM_KEY))
                .copied()
                .expect("scrim must emit BoxSurface primitive");
            let scrim_prim_z = rt.scene().primitives[scrim_span.0 as usize].depth_u16();
            assert_eq!(scrim_prim_z, unbound_abi::LayerTier::MODAL_STACK_BASE + 1);

            let scrim_hit = rt
                .router()
                .regions()
                .iter()
                .find(|r| r.node == SCRIM_KEY || r.node == scrim_key)
                .expect("scrim must emit HitRegion");
            assert_eq!(
                scrim_hit.z,
                u32::from(unbound_abi::LayerTier::MODAL_STACK_BASE + 1)
            );

            // 2. 卡片 SurfaceChrome 抬升至 MODAL_STACK_BASE + 2，且使用不透明零模糊 SurfaceRole::Dialog。
            let card_span = rt
                .scene()
                .node_spans
                .get(&CARD_KEY)
                .expect("modal card must emit SurfaceChrome primitive");
            let card_prim = &rt.scene().primitives[card_span.0 as usize];
            let card_surface_z = card_prim.depth_u16();
            assert_eq!(card_surface_z, unbound_abi::LayerTier::MODAL_STACK_BASE + 2);
            assert!(
                (card_prim.opacity() - 1.0).abs() < 1e-5,
                "modal card must be opaque (fill_opacity == 1.0) in both Light/Dark themes"
            );
            assert!(
                rt.scene().backdrops.is_empty(),
                "SurfaceRole::Dialog must emit zero backdrop blur passes"
            );

            // 3. 卡片阻断命中区位于 50_011，子控件位于更上层。
            let card_hit = rt
                .router()
                .regions()
                .iter()
                .find(|r| r.node == CARD_KEY)
                .expect("modal card must emit HitRegion");
            assert!(
                card_hit.z >= u32::from(card_surface_z),
                "card_hit_z ({}) must be >= card_surface_z ({})",
                card_hit.z,
                card_surface_z
            );

            let child_span = rt
                .scene()
                .node_spans
                .get(&CONFIRM_KEY)
                .expect("child button must emit primitives");
            let child_z = rt.scene().primitives[child_span.0 as usize].depth_u16();
            let child_hit = rt
                .router()
                .regions()
                .iter()
                .find(|r| r.node == CONFIRM_KEY)
                .expect("child button must emit HitRegion");

            assert!(u32::from(scrim_prim_z) < u32::from(card_surface_z));
            assert!(u32::from(card_surface_z) < card_hit.z);
            assert!(card_hit.z < u32::from(child_z));
            assert!(card_hit.z < child_hit.z);

            // 4. scrim_dismissible = true 时点击卡片空白区域不会误关弹窗。
            let card_rect = rt.widget_rect(CARD_KEY).expect("card rect");
            let blank_inside_card = Vec2::new(card_rect.origin.x + 12.0, card_rect.max().y - 12.0);
            let _ = rt.pointer_move(blank_inside_card);
            let _ = rt.pointer_down(blank_inside_card, PointerButton::Left);
            let _ = rt.pointer_up(blank_inside_card, PointerButton::Left);
            let _ = rt.frame(1.0 / 60.0);
            assert_eq!(
                rt.state().scrim_clicks,
                0,
                "clicking blank area inside modal card must not dismiss via scrim"
            );
            assert!(rt.state().open);

            // 5. 点击卡片外侧遮罩区仍可正常关闭（AlertDialog / Modal）。
            if !matches!(kind, Kind::ModalScrim) {
                let outside = Vec2::new(8.0, 8.0);
                let _ = rt.pointer_move(outside);
                let _ = rt.pointer_down(outside, PointerButton::Left);
                let _ = rt.pointer_up(outside, PointerButton::Left);
                let _ = rt.frame(1.0 / 60.0);
                assert_eq!(rt.state().scrim_clicks, 1);
                assert!(!rt.state().open);
            }
        }
    }
}

#[test]
fn alert_dialog_show_severity_badge_false_hides_header_badge() {
    use unbound_app::mix_key;
    const ALERT_KEY: u64 = 0x7910_0001;
    let badge_key = mix_key(ALERT_KEY, 2);

    struct BadgeToggleApp(bool);

    impl Application for BadgeToggleApp {
        type State = bool;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            self.0
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, show_badge: &Self::State, ui: &mut ViewBuilder<'_>) {
            let dialog = StandardAlertDialog::new(
                ALERT_KEY,
                "Save changes?",
                "Your document has unsaved edits.",
            )
            .show_severity_badge(*show_badge);
            ui.alert_dialog(dialog);
        }
    }

    let mut rt_with_badge = AppRuntime::new(BadgeToggleApp(true), Vec2::new(800.0, 600.0));
    let _ = rt_with_badge.frame(1.0 / 60.0);
    assert!(
        rt_with_badge.scene().node_spans.contains_key(&badge_key),
        "default StandardAlertDialog must render header AlertSeverityBadge"
    );

    let mut rt_without_badge = AppRuntime::new(BadgeToggleApp(false), Vec2::new(800.0, 600.0));
    let _ = rt_without_badge.frame(1.0 / 60.0);
    assert!(
        !rt_without_badge.scene().node_spans.contains_key(&badge_key),
        "StandardAlertDialog::show_severity_badge(false) must hide header AlertSeverityBadge"
    );
}

// ============================================================================
// #2002 WinUI 3 双区沉降操作托盘、材质分层、透明关闭钮与单主 CTA 自动降级契约
// ============================================================================

#[test]
fn standard_modal_actions_and_footer_render_sunken_tray_with_top_divider() {
    use unbound_app::{ModalAction, mix_key};
    use unbound_theme::Token;

    const MDL_ACTIONS_KEY: u64 = 0x2002_0001;
    const ACT_CANCEL_KEY: u64 = 0x2002_0002;
    const ACT_SAVE_KEY: u64 = 0x2002_0003;
    const MDL_FOOTER_KEY: u64 = 0x2002_0010;
    const FOOTER_BTN_KEY: u64 = 0x2002_0011;

    struct DualZoneModalApp {
        use_footer: bool,
        clicked: Vec<u64>,
    }

    impl Application for DualZoneModalApp {
        type State = Vec<u64>;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Vec::new()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.push(node);
                self.clicked.push(node);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            if !self.use_footer {
                let modal = StandardModal::new(MDL_ACTIONS_KEY, ModalSizePreset::Md)
                    .title("Preferences")
                    .actions(vec![
                        ModalAction::secondary(ACT_CANCEL_KEY, "Cancel"),
                        ModalAction::primary(ACT_SAVE_KEY, "Save"),
                    ]);
                ui.modal(modal, |body| {
                    body.text_wrapped_muted(
                        mix_key(MDL_ACTIONS_KEY, 90),
                        "Configure application settings.",
                        14.0,
                    );
                });
            } else {
                let modal = StandardModal::new(MDL_FOOTER_KEY, ModalSizePreset::Md)
                    .title("Custom Footer")
                    .footer(|tray| {
                        tray.button(FOOTER_BTN_KEY, ButtonDesc::label("Apply Custom"));
                    });
                ui.modal(modal, |body| {
                    body.text_wrapped_muted(
                        mix_key(MDL_FOOTER_KEY, 90),
                        "Custom footer modal body.",
                        14.0,
                    );
                });
            }
        }
    }

    // 1. 结构化 `.actions(Vec<ModalAction>)` 渲染 1px Token::DIVIDER + Token::SURFACE_SUNKEN 托盘，且按钮可点击。
    let mut rt = AppRuntime::new(
        DualZoneModalApp {
            use_footer: false,
            clicked: Vec::new(),
        },
        Vec2::new(960.0, 640.0),
    );
    let _ = rt.frame(1.0 / 60.0);

    let div_node = rt
        .world()
        .find_key(mix_key(MDL_ACTIONS_KEY, 7))
        .expect("StandardModal::actions must emit top 1px divider node");
    let div_desc = rt.world().get(div_node).expect("divider node").desc;
    assert_eq!(
        div_desc.fill,
        u32::from(Token::DIVIDER.raw()),
        "footer divider must use Token::DIVIDER"
    );
    assert_eq!(div_desc.height, Dim::px(1.0));

    let tray_node = rt
        .world()
        .find_key(mix_key(MDL_ACTIONS_KEY, 8))
        .expect("StandardModal::actions must emit sunken tray node");
    let tray_desc = rt.world().get(tray_node).expect("tray node").desc;
    assert_eq!(
        tray_desc.fill,
        u32::from(Token::SURFACE_SUNKEN.raw()),
        "StandardModal action tray must use Token::SURFACE_SUNKEN"
    );

    let save_rect = rt
        .widget_rect(ACT_SAVE_KEY)
        .expect("Save action button must lay out");
    let click_pt = Vec2::new(
        save_rect.origin.x + save_rect.width() * 0.5,
        save_rect.origin.y + save_rect.height() * 0.5,
    );
    let _ = rt.pointer_down(click_pt, PointerButton::Left);
    let _ = rt.pointer_up(click_pt, PointerButton::Left);
    assert!(
        rt.state().contains(&ACT_SAVE_KEY),
        "clicking Save action inside StandardModal tray must dispatch Click event"
    );

    // 2. `.footer(...)` 兜底插槽同样渲染 1px Token::DIVIDER + Token::SURFACE_SUNKEN 托盘。
    let mut rt_footer = AppRuntime::new(
        DualZoneModalApp {
            use_footer: true,
            clicked: Vec::new(),
        },
        Vec2::new(960.0, 640.0),
    );
    let _ = rt_footer.frame(1.0 / 60.0);

    let footer_div = rt_footer
        .world()
        .find_key(mix_key(MDL_FOOTER_KEY, 7))
        .expect("StandardModal::footer must emit top 1px divider node");
    assert_eq!(
        rt_footer.world().get(footer_div).expect("div").desc.fill,
        u32::from(Token::DIVIDER.raw())
    );
    let footer_tray = rt_footer
        .world()
        .find_key(mix_key(MDL_FOOTER_KEY, 8))
        .expect("StandardModal::footer must emit sunken tray node");
    assert_eq!(
        rt_footer.world().get(footer_tray).expect("tray").desc.fill,
        u32::from(Token::SURFACE_SUNKEN.raw())
    );
    assert!(
        rt_footer.widget_rect(FOOTER_BTN_KEY).is_some(),
        "custom footer child button must lay out inside sunken tray"
    );
}

#[test]
fn standard_alert_dialog_footer_uses_sunken_tray_and_modal_elevation() {
    use unbound_app::{collect_backdrops, mix_key};
    use unbound_theme::{OverlayElevationTier, SurfaceStyle, Token};

    const DLG_KEY: u64 = 0x2002_0020;

    struct AlertTrayApp;

    impl Application for AlertTrayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.alert_dialog(StandardAlertDialog::new(
                DLG_KEY,
                "Confirm Export",
                "Export all selected assets to disk?",
            ));
        }
    }

    let mut rt = AppRuntime::new(AlertTrayApp, Vec2::new(960.0, 640.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt.frame(1.0 / 60.0);

    // 底部操作托盘具备顶部 1px Token::DIVIDER 与 Token::SURFACE_SUNKEN 沉降底色。
    let div_node = rt
        .world()
        .find_key(mix_key(DLG_KEY, 7))
        .expect("alert dialog divider node");
    assert_eq!(
        rt.world().get(div_node).expect("div").desc.fill,
        u32::from(Token::DIVIDER.raw())
    );
    let footer_node = rt
        .world()
        .find_key(mix_key(DLG_KEY, 8))
        .expect("alert dialog footer tray node");
    assert_eq!(
        rt.world().get(footer_node).expect("footer").desc.fill,
        u32::from(Token::SURFACE_SUNKEN.raw()),
        "StandardAlertDialog footer tray must use Token::SURFACE_SUNKEN"
    );

    // SurfaceChrome::dialog 在 Acrylic 下保持 0 模糊实底，阴影归口至 OverlayElevationTier::Modal (40.0)。
    let backdrops = collect_backdrops(&rt.scene().backdrops, 1.0);
    assert!(
        backdrops.is_empty(),
        "StandardAlertDialog must remain opaque SurfaceChrome::dialog with zero backdrop blur"
    );
    let card_key = StandardAlertDialog::new(DLG_KEY, "", "").resolved_card_key();
    let card_span = rt
        .scene()
        .node_spans
        .get(&card_key)
        .copied()
        .expect("alert dialog card span must exist");
    let has_modal_shadow = rt.scene().primitives[card_span.0 as usize..card_span.1 as usize]
        .iter()
        .any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && (p.shadow_blur() - OverlayElevationTier::Modal.shadow_radius()).abs() < 0.5
        });
    assert!(
        has_modal_shadow,
        "StandardAlertDialog card surface must use OverlayElevationTier::Modal (40.0) shadow"
    );
}

#[test]
fn standard_modal_close_button_uses_transparent_ghost_background() {
    use unbound_theme::Token;

    const MDL_KEY: u64 = 0x2002_0030;
    const CLOSE_KEY: u64 = 0x2002_0031;

    struct CloseBtnApp;

    impl Application for CloseBtnApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let modal = StandardModal::new(MDL_KEY, ModalSizePreset::Sm)
                .title("Inspector")
                .close_button(true)
                .close_key(CLOSE_KEY);
            ui.modal(modal, |body| {
                body.text_wrapped_muted(0x2002_0032, "Details", 14.0);
            });
        }
    }

    let mut rt = AppRuntime::new(CloseBtnApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);

    let span = rt
        .scene()
        .node_spans
        .get(&CLOSE_KEY)
        .copied()
        .expect("modal close button span must exist");
    let close_prims = &rt.scene().primitives[span.0 as usize..span.1 as usize];
    let has_overlay_bg_patch = close_prims.iter().any(|p| {
        p.prim_type() == PrimType::RoundedRect
            && p.fill_token_or_uv == u32::from(Token::OVERLAY_BG.raw())
    });
    assert!(
        !has_overlay_bg_patch,
        "StandardModal close button must not emit solid Token::OVERLAY_BG patch"
    );
    let has_ghost_surface = close_prims.iter().any(|p| {
        p.prim_type() == PrimType::RoundedRect && p.fill_token_or_uv == u32::from(Token::NONE.raw())
    });
    assert!(
        has_ghost_surface,
        "StandardModal close button must use Token::NONE ghost background"
    );
}

#[test]
fn modal_vs_drawer_surface_role_layering_invariant() {
    use unbound_app::collect_backdrops;
    use unbound_theme::{OverlayElevationTier, SurfaceStyle};

    const MODAL_KEY: u64 = 0x2002_0040;
    const DRAWER_SCRIM_KEY: u64 = 0x2002_0041;
    const DRAWER_CARD_KEY: u64 = 0x2002_0042;

    enum Mode {
        Modal,
        DrawerLeft,
        DrawerRight,
    }

    struct LayeringApp(Mode);

    impl Application for LayeringApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            match self.0 {
                Mode::Modal => {
                    ui.modal(
                        StandardModal::new(MODAL_KEY, ModalSizePreset::Md).title("Solid Modal"),
                        |body| {
                            body.text_wrapped_muted(0x2002_0043, "Modal body", 14.0);
                        },
                    );
                }
                Mode::DrawerLeft => {
                    ui.drawer_left(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 320.0, |body| {
                        body.text_wrapped_muted(0x2002_0044, "Left drawer", 14.0);
                    });
                }
                Mode::DrawerRight => {
                    ui.drawer_right(DRAWER_SCRIM_KEY, DRAWER_CARD_KEY, 320.0, |body| {
                        body.text_wrapped_muted(0x2002_0045, "Right drawer", 14.0);
                    });
                }
            }
        }
    }

    // StandardModal 保持 SurfaceChrome::dialog（0 模糊实底），阴影 40.0。
    let mut rt_modal = AppRuntime::new(LayeringApp(Mode::Modal), Vec2::new(960.0, 640.0));
    rt_modal
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    let _ = rt_modal.frame(1.0 / 60.0);
    assert!(
        collect_backdrops(&rt_modal.scene().backdrops, 1.0).is_empty(),
        "StandardModal must use opaque SurfaceChrome::dialog with zero backdrop blur"
    );
    let modal_card_key = StandardModal::new(MODAL_KEY, ModalSizePreset::Md).resolved_card_key();
    let modal_span = rt_modal
        .scene()
        .node_spans
        .get(&modal_card_key)
        .copied()
        .expect("modal card span");
    assert!(
        rt_modal.scene().primitives[modal_span.0 as usize..modal_span.1 as usize]
            .iter()
            .any(|p| p.prim_type() == PrimType::RoundedRect
                && (p.shadow_blur() - OverlayElevationTier::Modal.shadow_radius()).abs() < 0.5),
        "StandardModal must use OverlayElevationTier::Modal (40.0) shadow"
    );

    // drawer_left / drawer_right 保持 SurfaceRole::Panel 亚克力透底，且阴影同为 OverlayElevationTier::Modal (40.0)。
    for mode in [Mode::DrawerLeft, Mode::DrawerRight] {
        let mut rt_drawer = AppRuntime::new(LayeringApp(mode), Vec2::new(960.0, 640.0));
        rt_drawer
            .context_mut()
            .set_surface_style(SurfaceStyle::Acrylic);
        let _ = rt_drawer.frame(1.0 / 60.0);
        let backdrops = collect_backdrops(&rt_drawer.scene().backdrops, 1.0);
        assert!(
            !backdrops.is_empty(),
            "drawer_left/drawer_right must preserve SurfaceRole::Panel acrylic backdrop"
        );
        let drawer_span = rt_drawer
            .scene()
            .node_spans
            .get(&DRAWER_CARD_KEY)
            .copied()
            .expect("drawer card span");
        assert!(
            rt_drawer.scene().primitives[drawer_span.0 as usize..drawer_span.1 as usize]
                .iter()
                .any(|p| p.prim_type() == PrimType::RoundedRect
                    && (p.shadow_blur() - OverlayElevationTier::Modal.shadow_radius()).abs() < 0.5),
            "drawer must use OverlayElevationTier::Modal (40.0) shadow"
        );
    }
}

#[test]
fn single_primary_cta_demotes_extra_primary_actions_in_modal_and_alert_dialog() {
    use unbound_app::ModalAction;
    use unbound_theme::Token;

    const MDL_KEY: u64 = 0x2002_0050;
    const MDL_PRIMARY_1: u64 = 0x2002_0051;
    const MDL_PRIMARY_2: u64 = 0x2002_0052;
    const MDL_PRIMARY_3: u64 = 0x2002_0053;

    const ALT_KEY: u64 = 0x2002_0060;
    const ALT_SEC: u64 = 0x2002_0061;
    const ALT_CANCEL: u64 = 0x2002_0062;
    const ALT_CONFIRM: u64 = 0x2002_0063;

    fn button_uses_primary_fill(rt: &AppRuntime<impl Application>, key: u64) -> bool {
        let span = rt
            .scene()
            .node_spans
            .get(&key)
            .copied()
            .expect("button span must exist");
        rt.scene().primitives[span.0 as usize..span.1 as usize]
            .iter()
            .any(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            })
    }

    struct MultiPrimaryModalApp;
    impl Application for MultiPrimaryModalApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let modal = StandardModal::new(MDL_KEY, ModalSizePreset::Md)
                .title("Multi Primary Test")
                .actions(vec![
                    ModalAction::primary(MDL_PRIMARY_1, "First Primary"),
                    ModalAction::primary(MDL_PRIMARY_2, "Second Primary"),
                    ModalAction::primary(MDL_PRIMARY_3, "Third Primary"),
                ]);
            ui.modal(modal, |body| {
                body.text_wrapped_muted(0x2002_0054, "Body", 14.0);
            });
        }
    }

    let mut rt_modal = AppRuntime::new(MultiPrimaryModalApp, Vec2::new(960.0, 640.0));
    let _ = rt_modal.frame(1.0 / 60.0);
    assert!(
        button_uses_primary_fill(&rt_modal, MDL_PRIMARY_1),
        "first Primary action in StandardModal::actions must keep Token::PRIMARY fill"
    );
    assert!(
        !button_uses_primary_fill(&rt_modal, MDL_PRIMARY_2),
        "second Primary action in StandardModal::actions must be demoted to Secondary"
    );
    assert!(
        !button_uses_primary_fill(&rt_modal, MDL_PRIMARY_3),
        "third Primary action in StandardModal::actions must be demoted to Secondary"
    );

    struct MultiPrimaryAlertApp;
    impl Application for MultiPrimaryAlertApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let dialog = StandardAlertDialog::new(ALT_KEY, "Multi Primary Alert", "Choose one.")
                .with_secondary_action(
                    AlertDialogAction::new(ALT_SEC, "First Primary")
                        .variant(ButtonVariant::Primary),
                )
                .with_actions(
                    AlertDialogAction::new(ALT_CANCEL, "Cancel Primary")
                        .variant(ButtonVariant::Primary),
                    AlertDialogAction::new(ALT_CONFIRM, "Confirm Primary")
                        .variant(ButtonVariant::Primary),
                );
            ui.alert_dialog(dialog);
        }
    }

    let mut rt_alert = AppRuntime::new(MultiPrimaryAlertApp, Vec2::new(960.0, 640.0));
    let _ = rt_alert.frame(1.0 / 60.0);
    assert!(
        button_uses_primary_fill(&rt_alert, ALT_SEC),
        "first Primary action in StandardAlertDialog must keep Token::PRIMARY fill"
    );
    assert!(
        !button_uses_primary_fill(&rt_alert, ALT_CANCEL),
        "second Primary action in StandardAlertDialog must be demoted to Secondary"
    );
    assert!(
        !button_uses_primary_fill(&rt_alert, ALT_CONFIRM),
        "third Primary action in StandardAlertDialog must be demoted to Secondary"
    );
}

#[test]
fn single_primary_cta_scope_covers_standard_modal_body_footer_and_actions() {
    use unbound_app::ModalAction;
    use unbound_theme::Token;

    const MDL_BODY_KEY: u64 = 0x2002_0070;
    const BODY_PRIMARY: u64 = 0x2002_0071;
    const ACTION_PRIMARY: u64 = 0x2002_0072;

    const MDL_FOOTER_KEY: u64 = 0x2002_0080;
    const FOOTER_PRIMARY_1: u64 = 0x2002_0081;
    const FOOTER_PRIMARY_2: u64 = 0x2002_0082;
    const FOOTER_ACTION_PRIMARY: u64 = 0x2002_0083;

    fn button_uses_primary_fill(rt: &AppRuntime<impl Application>, key: u64) -> bool {
        let span = rt
            .scene()
            .node_spans
            .get(&key)
            .copied()
            .expect("button span must exist");
        rt.scene().primitives[span.0 as usize..span.1 as usize]
            .iter()
            .any(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            })
    }

    struct BodyAndActionsModalApp;
    impl Application for BodyAndActionsModalApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let modal = StandardModal::new(MDL_BODY_KEY, ModalSizePreset::Md)
                .title("Body Primary Scope")
                .actions(vec![ModalAction::primary(ACTION_PRIMARY, "Action Primary")]);
            ui.modal(modal, |body| {
                body.button(
                    BODY_PRIMARY,
                    ButtonDesc::label("Body Primary").variant(ButtonVariant::Primary),
                );
            });
        }
    }

    let mut rt_body = AppRuntime::new(BodyAndActionsModalApp, Vec2::new(960.0, 640.0));
    let _ = rt_body.frame(1.0 / 60.0);
    assert!(
        button_uses_primary_fill(&rt_body, BODY_PRIMARY),
        "first Primary button in StandardModal body must keep Token::PRIMARY fill"
    );
    assert!(
        !button_uses_primary_fill(&rt_body, ACTION_PRIMARY),
        "Primary action in StandardModal::actions must be demoted when body already rendered a Primary CTA"
    );

    struct FooterMultiPrimaryModalApp;
    impl Application for FooterMultiPrimaryModalApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let modal = StandardModal::new(MDL_FOOTER_KEY, ModalSizePreset::Md)
                .title("Footer Primary Scope")
                .actions(vec![ModalAction::primary(
                    FOOTER_ACTION_PRIMARY,
                    "Tray Action Primary",
                )])
                .footer(|tray| {
                    tray.button(
                        FOOTER_PRIMARY_1,
                        ButtonDesc::label("Footer Primary 1").variant(ButtonVariant::Primary),
                    );
                    tray.button(
                        FOOTER_PRIMARY_2,
                        ButtonDesc::label("Footer Primary 2").variant(ButtonVariant::Primary),
                    );
                });
            ui.modal(modal, |body| {
                body.text_wrapped_muted(0x2002_0084, "Modal body text", 14.0);
            });
        }
    }

    let mut rt_footer = AppRuntime::new(FooterMultiPrimaryModalApp, Vec2::new(960.0, 640.0));
    let _ = rt_footer.frame(1.0 / 60.0);
    assert!(
        button_uses_primary_fill(&rt_footer, FOOTER_PRIMARY_1),
        "first Primary button in StandardModal::footer must keep Token::PRIMARY fill"
    );
    assert!(
        !button_uses_primary_fill(&rt_footer, FOOTER_PRIMARY_2),
        "second Primary button in StandardModal::footer must be demoted to Secondary"
    );
    assert!(
        !button_uses_primary_fill(&rt_footer, FOOTER_ACTION_PRIMARY),
        "Primary action after StandardModal::footer Primary must be demoted to Secondary"
    );
}

#[test]
fn resizable_standard_modal_handles_derive_z_within_modal_band() {
    const MODAL_KEY: u64 = 0x2034_0001;

    struct ResizableModalApp;

    impl Application for ResizableModalApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Md)
                .title("Resizable Modal")
                .with_resizable(
                    ResizableSpec::new(UiStateScope::Ephemeral)
                        .with_edges(ResizeEdges::AutoFromPlacement),
                );
            ui.modal(modal, |body| {
                body.text_wrapped_muted(0x2034_0002, "Modal body", 14.0);
            });
        }
    }

    let mut rt = AppRuntime::new(ResizableModalApp, Vec2::new(1024.0, 720.0));
    let _ = rt.frame(1.0 / 60.0);

    let se_handle_key = ResizeHandle::BottomRight.handle_node_key(MODAL_KEY);
    let handle_region = rt
        .router()
        .regions()
        .iter()
        .find(|region| region.node == se_handle_key)
        .expect("resizable StandardModal must register corner resize handle hit region");
    let handle_z = u16::try_from(handle_region.z).expect("resize handle z fits in u16");
    assert_eq!(
        LayerTier::classify(handle_z),
        LayerTier::ModalStack,
        "modal resize handle z={handle_z} must stay inside LayerTier::ModalStack"
    );
    assert!(
        handle_z >= LayerTier::MODAL_STACK_BASE.saturating_add(52)
            && handle_z <= LayerTier::MODAL_STACK_BASE.saturating_add(63),
        "modal resize handle z={handle_z} must sit at atomic envelope top (+52..=+63) above modal card content"
    );
    assert!(
        rt.last_frame_layer_tier_overflows().is_empty(),
        "resizable StandardModal must not trigger LayerTier overflow diagnostics"
    );
}
