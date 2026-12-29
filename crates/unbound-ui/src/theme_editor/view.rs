use unbound_app::Edges;
use unbound_app::prelude::{Align, Dim, Justify, RawNodeDesc};
use unbound_app::theme_editor_window::{
    ThemeEditorAppFactory, ThemeEditorBoxedApp, ThemeEditorBridge,
};
use unbound_app::{
    AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ScrollViewConfig, ViewBuilder,
    WindowCommand,
};
use unbound_icons::{FluentIcon, IconSource};
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::{
    FloatingSpacingPreset, FloatingTintPreset, SurfaceStyle, TabActiveStyle, Token,
};
use unbound_widgets::{
    AlignX, AlignY, BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, ControlState,
    DividerDesc, FocusContract, IconDrawCommand, IconRenderOptions, ScrollPersistence,
    SegmentedDesc, SliderDesc, TextBlockDesc, TextCtx, TextInputDesc, UiWidget, WidgetOutput,
    emit_text_block_with_shaper,
};

use crate::theme_editor::model::{
    AccentColorPreset, PaletteOverrideSlot, SLIDER_BLUR_RADIUS_MAX, SLIDER_BLUR_RADIUS_MIN,
    SLIDER_BORDER_OPACITY_MAX, SLIDER_BORDER_OPACITY_MIN, SLIDER_BORDER_WIDTH_MAX,
    SLIDER_BORDER_WIDTH_MIN, SLIDER_CTRL_HEIGHT_MAX, SLIDER_CTRL_HEIGHT_MIN, SLIDER_DOCK_WIDTH_MAX,
    SLIDER_DOCK_WIDTH_MIN, SLIDER_LUMINOSITY_OPACITY_MAX, SLIDER_LUMINOSITY_OPACITY_MIN,
    SLIDER_NOISE_OPACITY_MAX, SLIDER_NOISE_OPACITY_MIN, SLIDER_PANEL_ALPHA_DELTA_MIN,
    SLIDER_PANEL_WIDTH_MAX, SLIDER_PANEL_WIDTH_MIN, SLIDER_SATURATION_MAX, SLIDER_SATURATION_MIN,
    SLIDER_SEG_HEIGHT_MAX, SLIDER_SEG_HEIGHT_MIN, SLIDER_SHADOW_SCALE_MAX, SLIDER_SHADOW_SCALE_MIN,
    SLIDER_SPACING_MAX, SLIDER_SPACING_MIN, SLIDER_SURFACE_OPACITY_MAX, SLIDER_SURFACE_OPACITY_MIN,
    ThemeEditorAction, ThemeEditorController, ThemeEditorNoticeTone, ThemeEditorSection,
    format_srgb_hex,
};

const KEY_ROOT: u64 = 0x5445_0001;
const KEY_TITLE_BAR: u64 = 0x5445_0002;
const KEY_TITLE_DRAG: u64 = 0x5445_0003;
const KEY_TITLE_MINIMIZE: u64 = 0x5445_0004;
const KEY_TITLE_CLOSE: u64 = 0x5445_0005;
const KEY_TOOLBAR: u64 = 0x5445_0010;
const KEY_PRESET_ROW: u64 = 0x5445_0011;
const KEY_UNDO_BTN: u64 = 0x5445_0012;
const KEY_REDO_BTN: u64 = 0x5445_0013;
const KEY_KEEP_ACTIVE_BTN: u64 = 0x5445_0014;
const KEY_DIAG_BADGE_BTN: u64 = 0x5445_0015;
const KEY_DIAG_DRAWER: u64 = 0x5445_0016;
const KEY_DIAG_FIX_ALL: u64 = 0x5445_0017;
const KEY_CLOSE_CONFIRM_BAR: u64 = 0x5445_0020;
const KEY_CLOSE_SAVE_BTN: u64 = 0x5445_0021;
const KEY_CLOSE_DISCARD_BTN: u64 = 0x5445_0022;
const KEY_CLOSE_CANCEL_BTN: u64 = 0x5445_0023;
const KEY_NOTICE_BAR: u64 = 0x5445_0028;
const KEY_SCROLL_BODY: u64 = 0x5445_0030;
const KEY_FOOTER_BAR: u64 = 0x5445_0040;
const KEY_RESET_BTN: u64 = 0x5445_0041;
const KEY_DISCARD_BTN: u64 = 0x5445_0042;
const KEY_APPLY_BTN: u64 = 0x5445_0043;

const KEY_SURFACE_STYLE_SEG: u64 = 0x5445_0100;
const KEY_SLIDER_SURFACE_OPACITY: u64 = 0x5445_0101;
const KEY_SLIDER_BLUR_RADIUS: u64 = 0x5445_0102;
const KEY_SLIDER_SATURATION: u64 = 0x5445_0103;
const KEY_SLIDER_PANEL_DELTA: u64 = 0x5445_0104;
const KEY_SLIDER_LUMINOSITY: u64 = 0x5445_0105;
const KEY_SLIDER_NOISE: u64 = 0x5445_0106;

const KEY_SLIDER_BORDER_OPACITY: u64 = 0x5445_0201;
const KEY_SLIDER_BORDER_WIDTH: u64 = 0x5445_0202;
const KEY_SLIDER_SHADOW_SCALE: u64 = 0x5445_0203;

const KEY_SPACING_PRESET_ROW: u64 = 0x5445_0300;
pub(super) const KEY_SPACING_PRESET_BASE: u64 = 0x5445_0310;
const KEY_SLIDER_EDGE_INSET: u64 = 0x5445_0301;
const KEY_SLIDER_BAR_PAD: u64 = 0x5445_0302;
const KEY_SLIDER_CTRL_H: u64 = 0x5445_0303;
const KEY_SLIDER_PANEL_PAD: u64 = 0x5445_0304;
const KEY_SLIDER_SECTION_GAP: u64 = 0x5445_0305;
const KEY_SLIDER_PANEL_W: u64 = 0x5445_0306;
const KEY_SLIDER_DOCK_W: u64 = 0x5445_0307;
const KEY_SLIDER_SEG_H: u64 = 0x5445_0308;
const KEY_SLIDER_BTN_GAP: u64 = 0x5445_0309;
const KEY_SLIDER_CLUSTER_GAP: u64 = 0x5445_030A;

const KEY_TAB_STYLE_SEG: u64 = 0x5445_0400;
const KEY_TAB_PREVIEW_SEG: u64 = 0x5445_0401;

pub(super) const KEY_ACCENT_HEX_INPUT: u64 = 0x5445_0450;
pub(super) const KEY_ACCENT_APPLY_BTN: u64 = 0x5445_0451;
pub(super) const KEY_ACCENT_RESET_BTN: u64 = 0x5445_0452;
const KEY_ACCENT_PRESET_ROW: u64 = 0x5445_0453;
const KEY_ACCENT_PRESET_BASE: u64 = 0x5445_0460;
const KEY_PALETTE_RESET_ALL_BTN: u64 = 0x5445_0470;
const KEY_PALETTE_ROW_BASE: u64 = 0x5445_0480;
pub(super) const KEY_PALETTE_HEX_INPUT_BASE: u64 = 0x5445_04A0;
pub(super) const KEY_PALETTE_APPLY_BASE: u64 = 0x5445_04B0;
pub(super) const KEY_PALETTE_RESET_BASE: u64 = 0x5445_04C0;

const KEY_EXPORT_BTN: u64 = 0x5445_0501;
pub(super) const KEY_SHARE_BTN: u64 = 0x5445_0502;
const KEY_IMPORT_BTN: u64 = 0x5445_0503;
pub(super) const KEY_JSON_INPUT: u64 = 0x5445_0504;

const KEY_PRESET_BASE: u64 = 0x5445_1000;
const KEY_DIAG_ITEM_BASE: u64 = 0x5445_2000;

#[derive(Clone, Debug)]
pub struct ThemeEditorHeaderBarWidget {
    pub title: String,
    pub subtitle: String,
    pub dirty: bool,
}

impl UiWidget for ThemeEditorHeaderBarWidget {
    type State = ();

    const FOCUS_CONTRACT: FocusContract = FocusContract::Decorative;

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(220.0, 32.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        state: ControlState,
        _widget_state: &Self::State,
        text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let label = if self.dirty {
            format!("{} • {}", self.title, self.subtitle)
        } else {
            format!("{} · {}", self.title, self.subtitle)
        };
        let icon_rect = Rect::new(
            rect.origin.x + 4.0,
            rect.origin.y + (rect.size.y - 16.0).max(0.0) * 0.5,
            16.0,
            16.0,
        );
        let text_rect = Rect::new(
            rect.origin.x + 26.0,
            rect.origin.y,
            (rect.size.x - 28.0).max(0.0),
            rect.size.y,
        );
        let desc = TextBlockDesc::new(text_rect, label).with_font_size(13.0);
        let mut output = emit_text_block_with_shaper(node, &desc, state, |s, _origin, size| {
            text.shape_line_ellipsized(s, text_rect, size, 600, AlignX::Left, AlignY::Middle)
        });
        output.icons.push(IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Palette),
            icon_rect,
            16.0,
            IconRenderOptions::new(Token::TEXT_PRIMARY),
        ));
        if let Some(hit) = output.hit.as_mut() {
            hit.bounds = rect;
        }
        output
    }
}

pub struct ThemeEditorApp {
    controller: ThemeEditorController,
    preview_tab_index: usize,
}

impl ThemeEditorApp {
    #[must_use]
    pub fn new(bridge: ThemeEditorBridge) -> Self {
        Self {
            controller: ThemeEditorController::new(bridge),
            preview_tab_index: 0,
        }
    }

    #[must_use]
    pub const fn controller(&self) -> &ThemeEditorController {
        &self.controller
    }

    pub fn controller_mut(&mut self) -> &mut ThemeEditorController {
        &mut self.controller
    }
}

pub fn create_theme_editor_app_factory() -> ThemeEditorAppFactory {
    Box::new(|bridge| ThemeEditorBoxedApp::new(ThemeEditorApp::new(bridge)))
}

impl Application for ThemeEditorApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.set_locale_enum(self.controller.locale());
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let mut dirty = if self.controller.sync_from_bridge() {
            ctx.set_locale_enum(self.controller.locale());
            DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        };

        if let Some(action) = ctx.action_from_event::<ThemeEditorAction>(&event) {
            if matches!(action, ThemeEditorAction::ImportJsonFromBuffer)
                && let Some(text) = ctx.text_input_value(KEY_JSON_INPUT)
            {
                let _ = self
                    .controller
                    .handle_action(ThemeEditorAction::UpdateJsonBuffer(text));
            }
            let sync_json_input = matches!(action, ThemeEditorAction::ExportJson);
            let sync_color_inputs = matches!(
                action,
                ThemeEditorAction::SelectPreset(_)
                    | ThemeEditorAction::Undo
                    | ThemeEditorAction::Redo
                    | ThemeEditorAction::ApplySafeFix { .. }
                    | ThemeEditorAction::ApplyAllSafeFixes
                    | ThemeEditorAction::SetAccentSrgb(_)
                    | ThemeEditorAction::ApplyAccentHex(_)
                    | ThemeEditorAction::ResetAccent
                    | ThemeEditorAction::SetPaletteOverride { .. }
                    | ThemeEditorAction::ApplyPaletteOverrideHex { .. }
                    | ThemeEditorAction::ResetPaletteOverride(_)
                    | ThemeEditorAction::ResetAllPaletteOverrides
                    | ThemeEditorAction::ImportJsonFromBuffer
                    | ThemeEditorAction::ResetToSafeDefault
                    | ThemeEditorAction::Discard
            );
            match action {
                ThemeEditorAction::MinimizeWindow => {
                    ctx.push_window_command(WindowCommand::Minimize);
                    return EventOutcome::stopping(DirtyFlags::NONE);
                }
                ThemeEditorAction::StartWindowDrag => {
                    ctx.push_window_command(WindowCommand::StartDrag);
                    return EventOutcome::stopping(DirtyFlags::NONE);
                }
                ThemeEditorAction::RequestClose => {
                    let _ = self
                        .controller
                        .handle_action(ThemeEditorAction::RequestClose);
                    if !self.controller.close_confirm_open() {
                        ctx.push_window_command(WindowCommand::Close);
                    }
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                ThemeEditorAction::ConfirmApplyAndClose => {
                    let _ = self
                        .controller
                        .handle_action(ThemeEditorAction::ConfirmApplyAndClose);
                    ctx.push_window_command(WindowCommand::Close);
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                ThemeEditorAction::ConfirmDiscardAndClose => {
                    let _ = self
                        .controller
                        .handle_action(ThemeEditorAction::ConfirmDiscardAndClose);
                    ctx.push_window_command(WindowCommand::Close);
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                ThemeEditorAction::CopyShareJson => {
                    if self
                        .controller
                        .copy_share_json_to_clipboard(|text| ctx.try_clipboard_set(text))
                    {
                        dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                    ctx.set_text_input_value(
                        KEY_JSON_INPUT,
                        self.controller.json_buffer().to_owned(),
                    );
                    return EventOutcome::stopping(dirty);
                }
                ThemeEditorAction::ApplyAccentHexFromInput => {
                    let hex = ctx
                        .text_input_value(KEY_ACCENT_HEX_INPUT)
                        .unwrap_or_else(|| self.controller.accent_hex_buffer().to_owned());
                    if self
                        .controller
                        .handle_action(ThemeEditorAction::ApplyAccentHex(hex))
                    {
                        sync_color_inputs_to_ctx(ctx, &self.controller);
                    }
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                ThemeEditorAction::ApplyPaletteOverrideHexFromInput(slot) => {
                    let input_key = KEY_PALETTE_HEX_INPUT_BASE + slot.index() as u64;
                    let hex = ctx
                        .text_input_value(input_key)
                        .unwrap_or_else(|| self.controller.palette_hex_buffer(slot).to_owned());
                    if self
                        .controller
                        .handle_action(ThemeEditorAction::ApplyPaletteOverrideHex { slot, hex })
                    {
                        sync_color_inputs_to_ctx(ctx, &self.controller);
                    }
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                other => {
                    if self.controller.handle_action(other) {
                        dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                    if sync_json_input {
                        ctx.set_text_input_value(
                            KEY_JSON_INPUT,
                            self.controller.json_buffer().to_owned(),
                        );
                    }
                    if sync_color_inputs {
                        sync_color_inputs_to_ctx(ctx, &self.controller);
                    }
                    return EventOutcome::stopping(dirty);
                }
            }
        }

        match event {
            AppEvent::PointerDown {
                target: Some(KEY_TITLE_DRAG),
                ..
            } => {
                ctx.push_window_command(WindowCommand::StartDrag);
                return EventOutcome::stopping(DirtyFlags::NONE);
            }
            AppEvent::PointerUp { .. } | AppEvent::PointerCancel { .. } => {
                if self.controller.commit_continuous_edit() {
                    dirty |= DirtyFlags::PAINT;
                }
            }
            AppEvent::CloseRequested => {
                let _ = self
                    .controller
                    .handle_action(ThemeEditorAction::RequestClose);
                if !self.controller.close_confirm_open() {
                    ctx.push_window_command(WindowCommand::Close);
                }
                return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            AppEvent::Command { id, .. } => match id.as_str() {
                "unbound.text_input.undo" => {
                    if self.controller.handle_action(ThemeEditorAction::Undo) {
                        return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                }
                "unbound.text_input.redo" => {
                    if self.controller.handle_action(ThemeEditorAction::Redo) {
                        return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                }
                "unbound.nav.cancel" if self.controller.close_confirm_open() => {
                    let _ = self
                        .controller
                        .handle_action(ThemeEditorAction::CancelClose);
                    return EventOutcome::stopping(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                _ => {}
            },
            AppEvent::Click { node, .. } if node == KEY_TAB_PREVIEW_SEG => {
                self.preview_tab_index = (self.preview_tab_index + 1) % 3;
                dirty |= DirtyFlags::PAINT;
            }
            _ => {}
        }

        EventOutcome::new(dirty)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let recipe = self.controller.clamped_recipe();
        let metrics = self.controller.resolved_metrics();
        let current_preset = self.controller.current_preset();
        let current_surface = self.controller.current_surface_style();
        let current_spacing = self.controller.current_spacing_preset();
        let current_tab_style = self.controller.current_tab_active_style();
        let warn_count = self.controller.warning_count();
        let dirty = self.controller.has_uncommitted_changes();
        let can_undo = self.controller.can_undo();
        let can_redo = self.controller.can_redo();
        let keep_active = self.controller.keep_host_active_preview();
        let strings = self.controller.strings();
        let host_theme_text = strings
            .host_theme_label(self.controller.host_env().host_theme)
            .to_owned();

        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .fill_token(u32::from(Token::SURFACE.raw()));

        view.container(KEY_ROOT, root_desc, |v| {
            let title_bar_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .height(Dim::px(38.0))
                .padding(Edges::ltrb(10.0, 3.0, 10.0, 3.0))
                .gap(6.0)
                .align(Align::Center)
                .justify(Justify::SpaceBetween)
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
            v.container(KEY_TITLE_BAR, title_bar_desc, |bar| {
                let drag_layout = RawNodeDesc::container()
                    .flex_grow(1.0)
                    .height(Dim::px(32.0));
                bar.add_with_layout(
                    KEY_TITLE_DRAG,
                    drag_layout,
                    ThemeEditorHeaderBarWidget {
                        title: strings.window_title.to_owned(),
                        subtitle: host_theme_text.clone(),
                        dirty,
                    },
                );
                bar.row_start(KEY_TITLE_BAR + 100, 4.0, |btns| {
                    btns.button_action(
                        KEY_TITLE_MINIMIZE,
                        ButtonDesc::new(Rect::ZERO, "")
                            .with_variant(ButtonVariant::Subtle)
                            .with_size(ButtonSize::Sm)
                            .with_shell_icon(FluentIcon::Minimize)
                            .with_accessible_name(strings.minimize_accessible_name),
                        ThemeEditorAction::MinimizeWindow,
                    );
                    btns.button_action(
                        KEY_TITLE_CLOSE,
                        ButtonDesc::new(Rect::ZERO, "")
                            .with_variant(ButtonVariant::Subtle)
                            .with_size(ButtonSize::Sm)
                            .with_shell_icon(FluentIcon::Close)
                            .with_accessible_name(strings.close_accessible_name),
                        ThemeEditorAction::RequestClose,
                    );
                });
            });

            v.divider(KEY_TITLE_BAR + 1, DividerDesc::horizontal(Rect::ZERO));

            let toolbar_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .padding(Edges::ltrb(12.0, 8.0, 12.0, 8.0))
                .gap(8.0)
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
            v.container(KEY_TOOLBAR, toolbar_desc, |tb| {
                tb.row_start(KEY_PRESET_ROW, 6.0, |row| {
                    for (idx, preset) in FloatingTintPreset::ALL.iter().copied().enumerate() {
                        let variant = if preset == current_preset {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        };
                        row.button_action(
                            KEY_PRESET_BASE + idx as u64,
                            ButtonDesc::new(Rect::ZERO, strings.preset_label(preset))
                                .with_variant(variant)
                                .with_size(ButtonSize::Sm),
                            ThemeEditorAction::SelectPreset(preset),
                        );
                    }
                });

                tb.row_start(KEY_TOOLBAR + 100, 6.0, |row| {
                    row.button_action(
                        KEY_UNDO_BTN,
                        ButtonDesc::new(Rect::ZERO, strings.undo)
                            .with_variant(if can_undo {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Subtle
                            })
                            .with_size(ButtonSize::Sm)
                            .with_shell_icon(FluentIcon::Undo),
                        ThemeEditorAction::Undo,
                    );
                    row.button_action(
                        KEY_REDO_BTN,
                        ButtonDesc::new(Rect::ZERO, strings.redo)
                            .with_variant(if can_redo {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Subtle
                            })
                            .with_size(ButtonSize::Sm)
                            .with_shell_icon(FluentIcon::Redo),
                        ThemeEditorAction::Redo,
                    );
                    row.button_action(
                        KEY_KEEP_ACTIVE_BTN,
                        ButtonDesc::new(
                            Rect::ZERO,
                            if keep_active {
                                strings.keep_host_active_on
                            } else {
                                strings.keep_host_active_off
                            },
                        )
                        .with_variant(if keep_active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        })
                        .with_size(ButtonSize::Sm)
                        .with_shell_icon(FluentIcon::Eye),
                        ThemeEditorAction::ToggleKeepHostActivePreview,
                    );
                    let diag_label = strings.diagnostics_badge_label(warn_count);
                    row.button_action(
                        KEY_DIAG_BADGE_BTN,
                        ButtonDesc::new(Rect::ZERO, diag_label)
                            .with_variant(if warn_count > 0 {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Subtle
                            })
                            .with_size(ButtonSize::Sm)
                            .with_shell_icon(if warn_count > 0 {
                                FluentIcon::Warning
                            } else {
                                FluentIcon::Check
                            }),
                        ThemeEditorAction::ToggleDiagnosticsDrawer,
                    );
                });

                if self.controller.diagnostics_drawer_open() {
                    let fixes = self.controller.safe_fixes();
                    let drawer_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .padding(Edges::ltrb(8.0, 8.0, 8.0, 8.0))
                        .gap(6.0)
                        .fill_token(u32::from(Token::SURFACE.raw()));
                    tb.container(KEY_DIAG_DRAWER, drawer_desc, |drawer| {
                        if fixes.is_empty() {
                            drawer.text(
                                KEY_DIAG_DRAWER + 1,
                                strings.diagnostics_empty,
                                TextStyle::sized(12.0),
                            );
                        } else {
                            drawer.row_start(KEY_DIAG_DRAWER + 2, 6.0, |hdr| {
                                hdr.button_action(
                                    KEY_DIAG_FIX_ALL,
                                    ButtonDesc::new(Rect::ZERO, strings.diagnostics_fix_all)
                                        .with_variant(ButtonVariant::Primary)
                                        .with_size(ButtonSize::Sm)
                                        .with_shell_icon(FluentIcon::Sparkles),
                                    ThemeEditorAction::ApplyAllSafeFixes,
                                );
                            });
                            for (idx, fix) in fixes.into_iter().enumerate() {
                                let summary = strings.safe_fix_summary(&fix);
                                drawer.row_start(KEY_DIAG_ITEM_BASE + idx as u64 * 2, 6.0, |row| {
                                    row.text(
                                        KEY_DIAG_ITEM_BASE + idx as u64 * 2 + 1,
                                        summary,
                                        TextStyle::sized(12.0),
                                    );
                                    row.button_action(
                                        KEY_DIAG_ITEM_BASE + 500 + idx as u64,
                                        ButtonDesc::new(Rect::ZERO, strings.diagnostics_fix_single)
                                            .with_variant(ButtonVariant::Secondary)
                                            .with_size(ButtonSize::Sm),
                                        ThemeEditorAction::ApplySafeFix {
                                            code: fix.diagnostic_code,
                                            path: fix.path,
                                        },
                                    );
                                });
                            }
                        }
                    });
                }
            });

            if self.controller.close_confirm_open() {
                let confirm_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(Edges::ltrb(12.0, 10.0, 12.0, 10.0))
                    .gap(8.0)
                    .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
                v.container(KEY_CLOSE_CONFIRM_BAR, confirm_desc, |bar| {
                    bar.text(
                        KEY_CLOSE_CONFIRM_BAR + 1,
                        strings.close_confirm_prompt,
                        TextStyle {
                            font_size: 13.0,
                            weight: 600,
                            ..TextStyle::default()
                        },
                    );
                    bar.row_start(KEY_CLOSE_CONFIRM_BAR + 2, 8.0, |btns| {
                        btns.button_action(
                            KEY_CLOSE_SAVE_BTN,
                            ButtonDesc::new(Rect::ZERO, strings.close_confirm_save)
                                .with_variant(ButtonVariant::Primary)
                                .with_size(ButtonSize::Sm),
                            ThemeEditorAction::ConfirmApplyAndClose,
                        );
                        btns.button_action(
                            KEY_CLOSE_DISCARD_BTN,
                            ButtonDesc::new(Rect::ZERO, strings.close_confirm_discard)
                                .with_variant(ButtonVariant::Danger)
                                .with_size(ButtonSize::Sm),
                            ThemeEditorAction::ConfirmDiscardAndClose,
                        );
                        btns.button_action(
                            KEY_CLOSE_CANCEL_BTN,
                            ButtonDesc::new(Rect::ZERO, strings.close_confirm_cancel)
                                .with_variant(ButtonVariant::Secondary)
                                .with_size(ButtonSize::Sm),
                            ThemeEditorAction::CancelClose,
                        );
                    });
                });
            }

            if let Some(notice) = self.controller.notice() {
                let notice_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .padding(Edges::ltrb(12.0, 6.0, 12.0, 6.0))
                    .gap(6.0)
                    .align(Align::Center);
                v.container(KEY_NOTICE_BAR, notice_desc, |bar| {
                    let badge_variant = match notice.tone {
                        ThemeEditorNoticeTone::Info => BadgeVariant::Neutral,
                        ThemeEditorNoticeTone::Success => BadgeVariant::Success,
                        ThemeEditorNoticeTone::Warning => BadgeVariant::Warning,
                        ThemeEditorNoticeTone::Error => BadgeVariant::Error,
                    };
                    bar.badge(
                        KEY_NOTICE_BAR + 1,
                        BadgeDesc::new(Rect::ZERO, notice.message.clone()).variant(badge_variant),
                    );
                });
            }

            let scroll_layout = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .flex_grow(1.0)
                .padding(Edges::ltrb(12.0, 10.0, 12.0, 10.0))
                .gap(12.0);
            let scroll_cfg = ScrollViewConfig::vertical()
                .layout(scroll_layout)
                .persistence(ScrollPersistence::Ephemeral);
            v.scroll_view(KEY_SCROLL_BODY, scroll_cfg, |body| {
                section_card(
                    body,
                    0x5445_3100,
                    strings.section_title(ThemeEditorSection::SurfaceAndOpacity),
                    |sec| {
                        let styles = [
                            SurfaceStyle::Acrylic,
                            SurfaceStyle::Translucent,
                            SurfaceStyle::Solid,
                            SurfaceStyle::Flat,
                        ];
                        let style_labels: [&str; 4] = [
                            strings.surface_style_label(styles[0]),
                            strings.surface_style_label(styles[1]),
                            strings.surface_style_label(styles[2]),
                            strings.surface_style_label(styles[3]),
                        ];
                        let active_idx = styles
                            .iter()
                            .position(|s| *s == current_surface)
                            .unwrap_or(0);
                        sec.segmented_action(
                            KEY_SURFACE_STYLE_SEG,
                            SegmentedDesc::new(Rect::ZERO, &style_labels).with_selected(active_idx),
                            move |idx| {
                                ThemeEditorAction::SetSurfaceStyle(
                                    styles.get(idx).copied().unwrap_or(SurfaceStyle::Acrylic),
                                )
                            },
                        );
                        let panel_delta_max = self.controller.panel_alpha_delta_max();
                        slider_row(
                            sec,
                            KEY_SLIDER_SURFACE_OPACITY,
                            strings.slider_surface_opacity,
                            format!("{:.0}%", recipe.surface_opacity * 100.0),
                            recipe.surface_opacity,
                            SLIDER_SURFACE_OPACITY_MIN,
                            SLIDER_SURFACE_OPACITY_MAX,
                            ThemeEditorAction::SetSurfaceOpacity,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_BLUR_RADIUS,
                            strings.slider_blur_radius,
                            format!("{:.0} px", recipe.blur_radius),
                            recipe.blur_radius,
                            SLIDER_BLUR_RADIUS_MIN,
                            SLIDER_BLUR_RADIUS_MAX,
                            ThemeEditorAction::SetBlurRadius,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_SATURATION,
                            strings.slider_saturation,
                            format!("{:.2}x", recipe.saturation),
                            recipe.saturation,
                            SLIDER_SATURATION_MIN,
                            SLIDER_SATURATION_MAX,
                            ThemeEditorAction::SetSaturation,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_PANEL_DELTA,
                            strings.slider_panel_alpha_delta,
                            format!("{:+.2}", recipe.panel_alpha_delta),
                            recipe.panel_alpha_delta,
                            SLIDER_PANEL_ALPHA_DELTA_MIN,
                            panel_delta_max,
                            ThemeEditorAction::SetPanelAlphaDelta,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_LUMINOSITY,
                            strings.slider_luminosity_opacity,
                            format!("{:.0}%", recipe.luminosity_opacity * 100.0),
                            recipe.luminosity_opacity,
                            SLIDER_LUMINOSITY_OPACITY_MIN,
                            SLIDER_LUMINOSITY_OPACITY_MAX,
                            ThemeEditorAction::SetLuminosityOpacity,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_NOISE,
                            strings.slider_noise_opacity,
                            format!("{:.1}%", recipe.noise_opacity * 100.0),
                            recipe.noise_opacity,
                            SLIDER_NOISE_OPACITY_MIN,
                            SLIDER_NOISE_OPACITY_MAX,
                            ThemeEditorAction::SetNoiseOpacity,
                        );
                    },
                );

                section_card(
                    body,
                    0x5445_3200,
                    strings.section_title(ThemeEditorSection::BorderAndShadow),
                    |sec| {
                        slider_row(
                            sec,
                            KEY_SLIDER_BORDER_OPACITY,
                            strings.slider_border_opacity,
                            format!("{:.0}%", recipe.border_opacity * 100.0),
                            recipe.border_opacity,
                            SLIDER_BORDER_OPACITY_MIN,
                            SLIDER_BORDER_OPACITY_MAX,
                            ThemeEditorAction::SetBorderOpacity,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_BORDER_WIDTH,
                            strings.slider_border_width,
                            format!("{:.1} px", recipe.border_width),
                            recipe.border_width,
                            SLIDER_BORDER_WIDTH_MIN,
                            SLIDER_BORDER_WIDTH_MAX,
                            ThemeEditorAction::SetBorderWidth,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_SHADOW_SCALE,
                            strings.slider_shadow_scale,
                            format!("{:.2}x", recipe.shadow_scale),
                            recipe.shadow_scale,
                            SLIDER_SHADOW_SCALE_MIN,
                            SLIDER_SHADOW_SCALE_MAX,
                            ThemeEditorAction::SetShadowScale,
                        );
                    },
                );

                section_card(
                    body,
                    0x5445_3300,
                    strings.section_title(ThemeEditorSection::CornerAndMetrics),
                    |sec| {
                        sec.row_wrap(KEY_SPACING_PRESET_ROW, 6.0, |row| {
                            for (idx, preset) in
                                FloatingSpacingPreset::ALL.iter().copied().enumerate()
                            {
                                let variant = if preset == current_spacing {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                };
                                row.button_action(
                                    KEY_SPACING_PRESET_BASE + idx as u64,
                                    ButtonDesc::new(
                                        Rect::ZERO,
                                        strings.spacing_preset_label(preset),
                                    )
                                    .with_variant(variant)
                                    .with_size(ButtonSize::Sm),
                                    ThemeEditorAction::SetSpacingPreset(preset),
                                );
                            }
                        });
                        slider_row(
                            sec,
                            KEY_SLIDER_EDGE_INSET,
                            strings.slider_edge_inset,
                            format!("{:.0} px", metrics.edge_inset),
                            metrics.edge_inset,
                            SLIDER_SPACING_MIN,
                            SLIDER_SPACING_MAX,
                            ThemeEditorAction::SetEdgeInset,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_BAR_PAD,
                            strings.slider_bar_pad,
                            format!("{:.0} px", metrics.bar_pad),
                            metrics.bar_pad,
                            SLIDER_SPACING_MIN,
                            SLIDER_SPACING_MAX,
                            ThemeEditorAction::SetBarPad,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_CTRL_H,
                            strings.slider_ctrl_height,
                            format!("{:.0} px", metrics.ctrl_h),
                            metrics.ctrl_h,
                            SLIDER_CTRL_HEIGHT_MIN,
                            SLIDER_CTRL_HEIGHT_MAX,
                            ThemeEditorAction::SetCtrlHeight,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_PANEL_PAD,
                            strings.slider_panel_pad,
                            format!("{:.0} px", metrics.panel_pad),
                            metrics.panel_pad,
                            SLIDER_SPACING_MIN,
                            SLIDER_SPACING_MAX,
                            ThemeEditorAction::SetPanelPad,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_SECTION_GAP,
                            strings.slider_section_gap,
                            format!("{:.0} px", metrics.section_gap),
                            metrics.section_gap,
                            SLIDER_SPACING_MIN,
                            SLIDER_SPACING_MAX,
                            ThemeEditorAction::SetSectionGap,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_PANEL_W,
                            strings.slider_panel_width,
                            format!("{:.0} px", metrics.panel_w),
                            metrics.panel_w,
                            SLIDER_PANEL_WIDTH_MIN,
                            SLIDER_PANEL_WIDTH_MAX,
                            ThemeEditorAction::SetPanelWidth,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_DOCK_W,
                            strings.slider_dock_width,
                            format!("{:.0} px", metrics.dock_w),
                            metrics.dock_w,
                            SLIDER_DOCK_WIDTH_MIN,
                            SLIDER_DOCK_WIDTH_MAX,
                            ThemeEditorAction::SetDockWidth,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_SEG_H,
                            strings.slider_seg_height,
                            format!("{:.0} px", metrics.seg_h),
                            metrics.seg_h,
                            SLIDER_SEG_HEIGHT_MIN,
                            SLIDER_SEG_HEIGHT_MAX,
                            ThemeEditorAction::SetSegHeight,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_BTN_GAP,
                            strings.slider_btn_gap,
                            format!("{:.0} px", metrics.btn_gap),
                            metrics.btn_gap,
                            SLIDER_SPACING_MIN,
                            SLIDER_SPACING_MAX,
                            ThemeEditorAction::SetBtnGap,
                        );
                        slider_row(
                            sec,
                            KEY_SLIDER_CLUSTER_GAP,
                            strings.slider_cluster_gap,
                            format!("{:.0} px", metrics.cluster_gap),
                            metrics.cluster_gap,
                            SLIDER_SPACING_MIN,
                            SLIDER_SPACING_MAX,
                            ThemeEditorAction::SetClusterGap,
                        );
                    },
                );

                section_card(
                    body,
                    0x5445_3400,
                    strings.section_title(ThemeEditorSection::TabActiveStyle),
                    |sec| {
                        let modes = [
                            TabActiveStyle::AdaptiveMonochrome,
                            TabActiveStyle::TranslucentAccentBorder,
                            TabActiveStyle::SolidAccent,
                        ];
                        let labels: [&str; 3] = [
                            strings.tab_active_style_label(modes[0]),
                            strings.tab_active_style_label(modes[1]),
                            strings.tab_active_style_label(modes[2]),
                        ];
                        let active_idx = modes
                            .iter()
                            .position(|m| *m == current_tab_style)
                            .unwrap_or(0);
                        sec.segmented_action(
                            KEY_TAB_STYLE_SEG,
                            SegmentedDesc::new(Rect::ZERO, &labels).with_selected(active_idx),
                            move |idx| {
                                ThemeEditorAction::SetTabActiveStyle(
                                    modes
                                        .get(idx)
                                        .copied()
                                        .unwrap_or(TabActiveStyle::AdaptiveMonochrome),
                                )
                            },
                        );
                        sec.segmented(
                            KEY_TAB_PREVIEW_SEG,
                            SegmentedDesc::new(Rect::ZERO, &strings.preview_tabs)
                                .with_selected(self.preview_tab_index)
                                .with_active_style(current_tab_style),
                        );
                    },
                );

                section_card(
                    body,
                    0x5445_3480,
                    strings.section_title(ThemeEditorSection::AccentAndPalette),
                    |sec| {
                        let accent_overridden = self.controller.has_accent_override();
                        let accent_hex = format_srgb_hex(self.controller.resolved_accent_srgb());
                        sec.row_between(0x5445_3482, |hdr| {
                            hdr.text(
                                0x5445_3483,
                                strings.accent_color_label,
                                TextStyle::sized(12.5),
                            );
                            hdr.text(
                                0x5445_3484,
                                format!(
                                    "{accent_hex} · {}",
                                    if accent_overridden {
                                        strings.color_status_custom
                                    } else {
                                        strings.color_status_default
                                    }
                                ),
                                TextStyle::sized(12.0),
                            );
                        });
                        sec.row_wrap(KEY_ACCENT_PRESET_ROW, 6.0, |row| {
                            for (idx, preset) in AccentColorPreset::ALL.iter().copied().enumerate()
                            {
                                let preset_hex = format_srgb_hex(preset.srgb());
                                let selected = accent_overridden && accent_hex == preset_hex;
                                row.button_action(
                                    KEY_ACCENT_PRESET_BASE + idx as u64,
                                    ButtonDesc::new(
                                        Rect::ZERO,
                                        strings.accent_preset_label(preset),
                                    )
                                    .with_variant(if selected {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .with_size(ButtonSize::Sm),
                                    ThemeEditorAction::SetAccentSrgb(preset.srgb()),
                                );
                            }
                        });
                        sec.row_start(0x5445_3485, 6.0, |row| {
                            row.text_input_fill(
                                KEY_ACCENT_HEX_INPUT,
                                TextInputDesc::text(self.controller.accent_hex_buffer())
                                    .with_placeholder(strings.hex_color_placeholder),
                            );
                            row.button_action(
                                KEY_ACCENT_APPLY_BTN,
                                ButtonDesc::new(Rect::ZERO, strings.btn_apply_color)
                                    .with_variant(ButtonVariant::Secondary)
                                    .with_size(ButtonSize::Sm),
                                ThemeEditorAction::ApplyAccentHexFromInput,
                            );
                            row.button_action(
                                KEY_ACCENT_RESET_BTN,
                                ButtonDesc::new(Rect::ZERO, strings.btn_reset_item)
                                    .with_variant(if accent_overridden {
                                        ButtonVariant::Secondary
                                    } else {
                                        ButtonVariant::Subtle
                                    })
                                    .with_size(ButtonSize::Sm),
                                ThemeEditorAction::ResetAccent,
                            );
                        });

                        sec.divider(0x5445_3486, DividerDesc::horizontal(Rect::ZERO));

                        let any_palette_overrides = self.controller.has_any_palette_overrides();
                        sec.row_between(0x5445_3487, |hdr| {
                            hdr.text(
                                0x5445_3488,
                                strings.palette_overrides_heading,
                                TextStyle {
                                    font_size: 12.5,
                                    weight: 600,
                                    ..TextStyle::default()
                                },
                            );
                            hdr.button_action(
                                KEY_PALETTE_RESET_ALL_BTN,
                                ButtonDesc::new(Rect::ZERO, strings.btn_reset_all_palette)
                                    .with_variant(if any_palette_overrides {
                                        ButtonVariant::Secondary
                                    } else {
                                        ButtonVariant::Subtle
                                    })
                                    .with_size(ButtonSize::Sm),
                                ThemeEditorAction::ResetAllPaletteOverrides,
                            );
                        });

                        for slot in PaletteOverrideSlot::ALL {
                            let idx = slot.index() as u64;
                            let is_overridden =
                                self.controller.has_palette_override(slot.token_name());
                            let resolved_hex =
                                format_srgb_hex(self.controller.resolved_slot_srgb(slot));
                            let row_col = RawNodeDesc::container()
                                .column()
                                .width(Dim::percent(100.0))
                                .gap(4.0);
                            sec.container(KEY_PALETTE_ROW_BASE + idx, row_col, |slot_col| {
                                slot_col.row_between(0x5445_3490 + idx, |hdr| {
                                    hdr.text(
                                        0x5445_34A0 + idx,
                                        strings.palette_slot_label(slot),
                                        TextStyle::sized(12.0),
                                    );
                                    hdr.text(
                                        0x5445_34B0 + idx,
                                        format!(
                                            "{resolved_hex} · {}",
                                            if is_overridden {
                                                strings.color_status_custom
                                            } else {
                                                strings.color_status_default
                                            }
                                        ),
                                        TextStyle::sized(11.5),
                                    );
                                });
                                slot_col.row_start(0x5445_34C0 + idx, 6.0, |row| {
                                    row.text_input_fill(
                                        KEY_PALETTE_HEX_INPUT_BASE + idx,
                                        TextInputDesc::text(
                                            self.controller.palette_hex_buffer(slot),
                                        )
                                        .with_placeholder(strings.hex_color_placeholder),
                                    );
                                    row.button_action(
                                        KEY_PALETTE_APPLY_BASE + idx,
                                        ButtonDesc::new(Rect::ZERO, strings.btn_apply_color)
                                            .with_variant(ButtonVariant::Secondary)
                                            .with_size(ButtonSize::Sm),
                                        ThemeEditorAction::ApplyPaletteOverrideHexFromInput(slot),
                                    );
                                    row.button_action(
                                        KEY_PALETTE_RESET_BASE + idx,
                                        ButtonDesc::new(Rect::ZERO, strings.btn_reset_item)
                                            .with_variant(if is_overridden {
                                                ButtonVariant::Secondary
                                            } else {
                                                ButtonVariant::Subtle
                                            })
                                            .with_size(ButtonSize::Sm),
                                        ThemeEditorAction::ResetPaletteOverride(
                                            slot.token_name().to_owned(),
                                        ),
                                    );
                                });
                            });
                        }
                    },
                );

                section_card(
                    body,
                    0x5445_3500,
                    strings.section_title(ThemeEditorSection::ImportExportShare),
                    |sec| {
                        sec.row_start(0x5445_3510, 6.0, |row| {
                            row.button_action(
                                KEY_EXPORT_BTN,
                                ButtonDesc::new(Rect::ZERO, strings.btn_export)
                                    .with_variant(ButtonVariant::Secondary)
                                    .with_size(ButtonSize::Sm)
                                    .with_shell_icon(FluentIcon::Upload),
                                ThemeEditorAction::ExportJson,
                            );
                            row.button_action(
                                KEY_SHARE_BTN,
                                ButtonDesc::new(Rect::ZERO, strings.btn_copy_share)
                                    .with_variant(ButtonVariant::Secondary)
                                    .with_size(ButtonSize::Sm)
                                    .with_shell_icon(FluentIcon::Share),
                                ThemeEditorAction::CopyShareJson,
                            );
                            row.button_action(
                                KEY_IMPORT_BTN,
                                ButtonDesc::new(Rect::ZERO, strings.btn_import)
                                    .with_variant(ButtonVariant::Primary)
                                    .with_size(ButtonSize::Sm)
                                    .with_shell_icon(FluentIcon::Download),
                                ThemeEditorAction::ImportJsonFromBuffer,
                            );
                        });
                        sec.text_input_fill(
                            KEY_JSON_INPUT,
                            TextInputDesc::text(self.controller.json_buffer())
                                .with_placeholder(strings.json_input_placeholder),
                        );
                    },
                );
            });

            v.divider(KEY_FOOTER_BAR + 1, DividerDesc::horizontal(Rect::ZERO));

            let footer_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .padding(Edges::ltrb(12.0, 10.0, 12.0, 10.0))
                .gap(8.0)
                .align(Align::Center)
                .justify(Justify::SpaceBetween)
                .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
            v.container(KEY_FOOTER_BAR, footer_desc, |footer| {
                footer.row_start(KEY_FOOTER_BAR + 10, 6.0, |left| {
                    left.button_action(
                        KEY_RESET_BTN,
                        ButtonDesc::new(Rect::ZERO, strings.btn_reset_default)
                            .with_variant(ButtonVariant::Subtle)
                            .with_size(ButtonSize::Sm)
                            .with_shell_icon(FluentIcon::RotateCcw),
                        ThemeEditorAction::ResetToSafeDefault,
                    );
                    if dirty {
                        left.text(
                            KEY_FOOTER_BAR + 11,
                            strings.unsaved_changes_hint,
                            TextStyle::sized(12.0),
                        );
                    }
                });
                footer.row_start(KEY_FOOTER_BAR + 20, 6.0, |right| {
                    right.button_action(
                        KEY_DISCARD_BTN,
                        ButtonDesc::new(Rect::ZERO, strings.btn_discard)
                            .with_variant(if dirty {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Subtle
                            })
                            .with_size(ButtonSize::Sm),
                        ThemeEditorAction::Discard,
                    );
                    right.button_action(
                        KEY_APPLY_BTN,
                        ButtonDesc::new(Rect::ZERO, strings.btn_apply)
                            .with_variant(ButtonVariant::Primary)
                            .with_size(ButtonSize::Sm)
                            .with_shell_icon(FluentIcon::Check),
                        ThemeEditorAction::Apply,
                    );
                });
            });
        });
    }
}

fn sync_color_inputs_to_ctx(ctx: &mut AppContext, controller: &ThemeEditorController) {
    ctx.set_text_input_value(
        KEY_ACCENT_HEX_INPUT,
        controller.accent_hex_buffer().to_owned(),
    );
    for slot in PaletteOverrideSlot::ALL {
        ctx.set_text_input_value(
            KEY_PALETTE_HEX_INPUT_BASE + slot.index() as u64,
            controller.palette_hex_buffer(slot).to_owned(),
        );
    }
}

fn section_card(
    parent: &mut ViewBuilder<'_>,
    key: u64,
    title: &str,
    build: impl FnOnce(&mut ViewBuilder<'_>),
) {
    let card_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(12.0, 12.0, 12.0, 12.0))
        .gap(10.0)
        .fill_token(u32::from(Token::SURFACE_RAISED.raw()));
    parent.container(key, card_desc, |card| {
        card.text(
            key + 1,
            title,
            TextStyle {
                font_size: 13.5,
                weight: 600,
                ..TextStyle::default()
            },
        );
        build(card);
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "slider row helper groups label, readout, range, and action callback"
)]
fn slider_row(
    parent: &mut ViewBuilder<'_>,
    key: u64,
    label: &str,
    readout: String,
    value: f32,
    min: f32,
    max: f32,
    on_change: fn(f32) -> ThemeEditorAction,
) {
    let col_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(4.0);
    parent.container(key + 10_000, col_desc, |col| {
        col.row_between(key + 20_000, |hdr| {
            hdr.text(key + 30_000, label, TextStyle::sized(12.5));
            hdr.text(key + 40_000, readout, TextStyle::sized(12.0));
        });
        col.slider_action(
            key,
            SliderDesc::new(Rect::ZERO, label, value, min, max),
            on_change,
        );
    });
}
