//! 设置视图自定义交互组件与浮层渲染辅助（搜索下拉浮层、色块选择器与禁用态包装器）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_app::prompt_decisions::PromptSuppressionScope;
use unbound_app::{
    AlertDialogAction, AlertFocus, ModalAction, ModalSizePreset, StandardAlertDialog,
    StandardModal, ViewBuilder,
};
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
};
use unbound_input::{CursorKind, HitLayer, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_settings_core::SettingsStore;
use unbound_theme::Token;
use unbound_widgets::primitive::{instance, outlined};
use unbound_widgets::radio_buttons::radio_button_item_node;
use unbound_widgets::{
    AlignX, AlignY, ColorPickerButtonDesc, ControlState, FocusVisualSpec, InputDropdownDesc,
    InputDropdownState, PointerPhase, RadioButtonsDesc, TextCtx, TextInputDesc, UiWidget,
    WidgetInputEvent, WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
    compute_input_dropdown_layout, emit_color_picker_button_with_shaper,
    emit_input_dropdown_with_shaper, emit_radio_buttons_with_shaper,
};

/// 包装 `ColorPickerButtonDesc` 的轻量设置页拾色按钮组件，点击展开/收起拾色面板。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ColorPickerButtonWidget {
    hex: String,
    label: String,
    z: u16,
}

impl ColorPickerButtonWidget {
    pub(super) fn new(hex: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            hex: hex.into(),
            label: label.into(),
            z: 702,
        }
    }
}

impl UiWidget for ColorPickerButtonWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(112.0, 32.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = ColorPickerButtonDesc::new(rect, self.hex.clone())
            .with_label(self.label.clone())
            .with_z(self.z as f32);
        desc.rect = rect;
        emit_color_picker_button_with_shaper(node, &desc, control, |text, origin, size| {
            text_ctx.shape_line(
                text,
                Rect::new(origin.x, origin.y, 1024.0, (size * 1.4).max(16.0)),
                size,
                400,
                AlignX::Left,
                AlignY::Top,
            )
        })
    }
}

use super::SettingsViewConfig;
use super::header::builtin_module_display_title;
use super::keys::{
    SETTINGS_LEAVE_GUARD_DISCARD_KEY, SETTINGS_LEAVE_GUARD_MODAL_KEY,
    SETTINGS_LEAVE_GUARD_SAVE_KEY, SETTINGS_LEAVE_GUARD_STAY_KEY, SETTINGS_MCP_ADMIN_CANCEL_KEY,
    SETTINGS_MCP_ADMIN_DIALOG_KEY, SETTINGS_MCP_ADMIN_OK_KEY, SETTINGS_MCP_REMOTE_CANCEL_KEY,
    SETTINGS_MCP_REMOTE_DIALOG_KEY, SETTINGS_MCP_REMOTE_OK_KEY, SETTINGS_MCP_UI_CONTROL_CANCEL_KEY,
    SETTINGS_MCP_UI_CONTROL_DIALOG_KEY, SETTINGS_MCP_UI_CONTROL_OK_KEY,
    SETTINGS_PROMPT_CLEAR_CONFIRM_CANCEL_KEY, SETTINGS_PROMPT_CLEAR_CONFIRM_DIALOG_KEY,
    SETTINGS_PROMPT_CLEAR_CONFIRM_OK_KEY, SETTINGS_RESET_ALL_CANCEL_KEY,
    SETTINGS_RESET_ALL_DIALOG_KEY, SETTINGS_RESET_ALL_OK_KEY, SETTINGS_RESET_CONFIRM_CANCEL_KEY,
    SETTINGS_RESET_CONFIRM_DIALOG_KEY, SETTINGS_RESET_CONFIRM_OK_KEY,
    SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY, SETTINGS_RESET_TARGETS_CANCEL_KEY,
    SETTINGS_RESET_TARGETS_DIALOG_KEY, SETTINGS_RESET_TARGETS_OK_KEY,
    SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY, SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY,
    SETTINGS_SHORTCUTS_CONFLICT_OK_KEY, SETTINGS_SHORTCUTS_IMPORT_CANCEL_KEY,
    SETTINGS_SHORTCUTS_IMPORT_CONFIRM_KEY, SETTINGS_SHORTCUTS_IMPORT_JSON_INPUT_KEY,
    SETTINGS_SHORTCUTS_IMPORT_MODAL_KEY, SETTINGS_SHORTCUTS_RESET_CANCEL_KEY,
    SETTINGS_SHORTCUTS_RESET_DIALOG_KEY, SETTINGS_SHORTCUTS_RESET_OK_KEY,
    SETTINGS_STORAGE_MIGRATION_CANCEL_KEY, SETTINGS_STORAGE_MIGRATION_DIALOG_KEY,
    SETTINGS_STORAGE_MIGRATION_OK_KEY, SETTINGS_STORAGE_MIGRATION_STRATEGY_RADIO_KEY,
    SETTINGS_UNKNOWN_FIELDS_ACK_KEY, SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY,
    SETTINGS_UNKNOWN_FIELDS_DISMISS_KEY, SETTINGS_UPDATE_CANCEL_CONFIRM_KEY,
    SETTINGS_UPDATE_CANCEL_DIALOG_KEY, SETTINGS_UPDATE_CANCEL_KEEP_KEY,
};
use crate::bridges::StorageMigrationStrategy;
use crate::event::{SettingsEvent, SettingsViewState};
use crate::module::BuiltinSettingsModule;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct HexColorSwatchWidget {
    rgb: u32,
    size: f32,
    selected: bool,
    label: String,
    z: u16,
}

impl HexColorSwatchWidget {
    pub(super) fn new(rgb: u32, size: f32, selected: bool, label: impl Into<String>) -> Self {
        Self {
            rgb: rgb & 0x00FF_FFFF,
            size: size.max(16.0),
            selected,
            label: label.into(),
            z: 702,
        }
    }
}

impl UiWidget for HexColorSwatchWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.size, self.size)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let z = self.z;
        let radius = 4.0_f32;
        let rgba = [
            ((self.rgb >> 16) & 0xFF) as u8,
            ((self.rgb >> 8) & 0xFF) as u8,
            (self.rgb & 0xFF) as u8,
            255,
        ];

        let mut primitives = Vec::with_capacity(3);
        let payloads = vec![GpuPayload::gradient_linear_rgba(
            [0.0, 0.5],
            [1.0, 0.5],
            rgba,
            rgba,
            1.0,
        )];

        // 1. 色块本体（直接 RGBA8 纯色圆角矩形）。
        let mut body = instance(
            rect,
            [radius; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            z,
        );
        body.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::GRADIENT_LINEAR).bits(),
        );
        body.extra_payload_idx = 0;
        body.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 1.0);
        primitives.push(body);

        // 2. 悬停描边。
        let hover_opacity = if control.phase == PointerPhase::Hovered && !control.disabled {
            1.0
        } else {
            0.0
        };
        let mut hover = outlined(
            rect,
            radius,
            Token::NONE,
            Token::OUTLINE_STRONG,
            1.0,
            0.0,
            z + 1,
        );
        hover.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, hover_opacity);
        primitives.push(hover);

        // 3. 选中态强调色外环。
        let ring = rect.inflate(2.5);
        let mut selection = outlined(
            ring,
            radius + 2.5,
            Token::NONE,
            Token::PRIMARY,
            2.0,
            0.0,
            z + 2,
        );
        selection.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(z + 2, if self.selected { 1.0 } else { 0.0 });
        primitives.push(selection);

        let hit = (!control.disabled).then(|| {
            HitRegion::new(node, HitLayer::Flow, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        });
        let mut a11y = A11yNode::new(Role::Button, self.label.clone(), rect)
            .clickable()
            .disabled(control.disabled);
        a11y.selected = self.selected;

        WidgetOutput {
            primitives,
            payloads,
            hit,
            a11y: Some(a11y),
            focusable: !control.disabled,
            focus_visual: (control.focus_visible && !control.disabled)
                .then(|| FocusVisualSpec::standard(ring, radius + 2.5)),
            ..WidgetOutput::default()
        }
    }
}

pub(super) fn monotonic_now_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// 包装共享 [`InputDropdownDesc`] 为零占位的锚定浮层 [`UiWidget`]，承载设置全局搜索联想。
#[derive(Clone, Debug)]
pub(super) struct SettingsSearchDropdownWidget {
    desc: InputDropdownDesc,
}

impl SettingsSearchDropdownWidget {
    pub(super) const fn new(desc: InputDropdownDesc) -> Self {
        Self { desc }
    }
}

impl UiWidget for SettingsSearchDropdownWidget {
    type State = InputDropdownState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        let mut state = InputDropdownState::new();
        state.open = true;
        state.selected_index = self.desc.selected_index;
        state
    }

    fn sync_state(&self, state: &mut Self::State) {
        state.open = true;
        state.selected_index = self.desc.selected_index;
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::ZERO
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let layout = compute_input_dropdown_layout(&self.desc);
        state.popup_rect = layout.popup_rect;
        state.footer_keyboard_rect = layout.footer_keyboard_rect.unwrap_or(Rect::ZERO);
        state.shortcut_popover.trigger_rect = state.footer_keyboard_rect;
        state.shortcut_popover.popover_rect = layout.shortcut_popover_rect.unwrap_or(Rect::ZERO);
        match event {
            WidgetInputEvent::PointerMove { pos } => {
                let prev_hovered = state.hovered_index;
                if layout.list_viewport.contains_point(*pos) {
                    let rel_y = pos.y - layout.list_viewport.origin.y + state.scroll_offset;
                    let row_h = self.desc.row_height.max(1.0);
                    let idx = (rel_y / row_h).floor() as usize;
                    state.hovered_index = (idx < self.desc.items.len()
                        && self.desc.items[idx].enabled)
                        .then_some(idx);
                } else {
                    state.hovered_index = None;
                }
                let popover_changed = state.update_pointer(*pos, monotonic_now_ms());
                if state.hovered_index != prev_hovered || popover_changed {
                    return WidgetReduceOutcome::consumed();
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::Wheel { delta } => {
                let total_h = self.desc.items.len() as f32 * self.desc.row_height.max(1.0);
                let max_scroll = (total_h - layout.list_viewport.height()).max(0.0);
                let next = (state.scroll_offset - delta.y).clamp(0.0, max_scroll);
                if (next - state.scroll_offset).abs() > f32::EPSILON {
                    state.scroll_offset = next;
                    return WidgetReduceOutcome::consumed();
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        _rect: Rect,
        _control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut local_state = state.clone();
        local_state.open = true;
        local_state.selected_index = self.desc.selected_index;
        emit_input_dropdown_with_shaper(node, &self.desc, &mut local_state, |text, origin, size| {
            text_ctx.shape_line(
                text,
                Rect::new(origin.x, origin.y, 1024.0, (size * 1.4).max(16.0)),
                size,
                400,
                AlignX::Left,
                AlignY::Top,
            )
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct DisabledAwareWidget<W> {
    pub(super) inner: W,
    pub(super) disabled: bool,
}

impl<W: UiWidget> UiWidget for DisabledAwareWidget<W> {
    type State = W::State;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract = W::FOCUS_CONTRACT;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.inner.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        let mut out = self
            .inner
            .emit_laid_out(node, rect, effective, state, text_ctx);
        if effective.disabled {
            // 保留默认光标只读悬停热区，确保挂载在禁用控件上的托管 Tooltip 可由指针悬停稳定触发，
            // 同时保持不可聚焦且禁止可点击交互。
            if out.hit.is_none() {
                let z = out
                    .primitives
                    .iter()
                    .map(|p| u32::from(p.depth_u16()))
                    .max()
                    .unwrap_or(0);
                out.hit = Some(
                    HitRegion::new(node, HitLayer::Flow, z, rect)
                        .with_shape(Shape::Rect)
                        .with_cursor(CursorKind::Default),
                );
            }
            out.focusable = false;
        }
        out
    }
}

/// 包装 [`RadioButtonsDesc`] 为标准 [`UiWidget`]，用于 `StandardModal` 内嵌互斥单选策略组（G2 `ui-gap-02` 降级）。
#[derive(Clone, Debug, PartialEq)]
struct RadioButtonsWidget {
    header: String,
    items: Vec<String>,
    selected_index: usize,
    z: f32,
}

impl RadioButtonsWidget {
    fn new(header: impl Into<String>, items: Vec<String>, selected_index: usize) -> Self {
        Self {
            header: header.into(),
            items,
            selected_index,
            z: 702.0,
        }
    }
}

impl UiWidget for RadioButtonsWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Vertical,
            activation: unbound_input::RovingActivation::FollowFocus,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let header_h = if self.header.is_empty() { 0.0 } else { 22.0 };
        let items_h = self.items.len() as f32 * 28.0;
        Vec2::new(420.0, header_h + items_h + 8.0)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let desc = RadioButtonsDesc::new(rect, self.header.clone(), self.items.clone())
            .with_selected_index(self.selected_index)
            .with_z(self.z);
        emit_radio_buttons_with_shaper(node, &desc, control, |text, origin, size| {
            text_ctx.shape_line(
                text,
                Rect::new(
                    origin.x,
                    origin.y,
                    rect.width().max(240.0),
                    (size * 1.4).max(16.0),
                ),
                size,
                400,
                AlignX::Left,
                AlignY::Top,
            )
        })
    }
}

const fn storage_migration_strategy_to_index(strategy: StorageMigrationStrategy) -> usize {
    match strategy {
        StorageMigrationStrategy::MigrateCurrent => 0,
        StorageMigrationStrategy::UseExisting => 1,
    }
}

const fn storage_migration_index_to_strategy(index: usize) -> StorageMigrationStrategy {
    match index {
        1 => StorageMigrationStrategy::UseExisting,
        _ => StorageMigrationStrategy::MigrateCurrent,
    }
}

/// 渲染设置视图内置标准浮层弹窗（未知字段双语义提示、本页/全部重置、MCP 高危确认、
/// 已记忆决策清空确认、离开守卫三钮弹窗、更新下载取消确认、快捷键 JSON 导入与存储迁移策略弹窗）。
///
/// 全部 [`StandardAlertDialog`] 弹窗采用不透明表面、`show_severity_badge(false)`、
/// 本地化文案与默认焦点落在安全/取消项；需要 `RadioButtons` 或 3 按钮底栏的弹窗按
/// `ledger.md` 规范降级使用 [`StandardModal`]。
pub fn render_overlays(
    view: &mut ViewBuilder<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    config: &SettingsViewConfig<'_>,
) {
    let strings = config.resolved_strings();

    // G2 BG-04：未知字段弹窗双语义——Cancel/Esc 仅本会话延后提醒，Confirm 才永久抑制。
    if store.unknown_fields().should_warn_first_time() && !view_state.unknown_fields_acknowledged {
        let paths = store.unknown_fields().paths();
        let count = paths.len();
        let preview = if paths.len() <= 5 {
            paths.join(", ")
        } else {
            format!("{}, ...", paths[..5].join(", "))
        };
        let message = strings.format_dialog_unknown_fields_message(count, &preview);
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_UNKNOWN_FIELDS_DISMISS_KEY,
                SettingsEvent::UnknownFieldsDismissed,
            );
            ui.bind_action(
                SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
                SettingsEvent::UnknownFieldsAcknowledged,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY,
                strings.dialog_unknown_fields_title,
                message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_UNKNOWN_FIELDS_DISMISS_KEY,
                strings.dialog_unknown_fields_cancel,
            )
            .confirm_action(SETTINGS_UNKNOWN_FIELDS_ACK_KEY, strings.dialog_btn_ok);
            ui.alert_dialog(dialog);
        });
        return;
    }

    if let Some(domain) = view_state.reset_confirm_domain() {
        let domain_owned = domain.to_owned();
        let domain_display = BuiltinSettingsModule::from_id(domain)
            .map(|builtin| builtin_module_display_title(builtin, &strings, config.locale))
            .unwrap_or(domain);
        let title = strings.format_dialog_reset_domain_title(domain_display);
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_RESET_CONFIRM_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_RESET_CONFIRM_OK_KEY,
                SettingsEvent::ResetDomainConfirmed(domain_owned),
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_RESET_CONFIRM_DIALOG_KEY,
                title,
                strings.dialog_reset_domain_message,
            )
            .destructive()
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(SETTINGS_RESET_CONFIRM_CANCEL_KEY, strings.dialog_btn_cancel)
            .confirm_action(SETTINGS_RESET_CONFIRM_OK_KEY, strings.header_btn_reset_page);
            ui.alert_dialog(dialog);
        });
        return;
    }

    // G2 BG-08：全部重置拆分独立 Dialog Key 并启用 `.destructive()` 语义。
    if view_state.is_reset_all_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(SETTINGS_RESET_ALL_CANCEL_KEY, SettingsEvent::ModalClosed);
            ui.bind_action(SETTINGS_RESET_ALL_OK_KEY, SettingsEvent::ResetAllConfirmed);
            let dialog = StandardAlertDialog::new(
                SETTINGS_RESET_ALL_DIALOG_KEY,
                strings.dialog_reset_all_title,
                strings.dialog_reset_all_message,
            )
            .destructive()
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(SETTINGS_RESET_ALL_CANCEL_KEY, strings.dialog_btn_cancel)
            .confirm_action(SETTINGS_RESET_ALL_OK_KEY, strings.header_btn_reset_all);
            ui.alert_dialog(dialog);
        });
        return;
    }

    if view_state.is_mcp_ui_control_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_MCP_UI_CONTROL_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_MCP_UI_CONTROL_OK_KEY,
                SettingsEvent::McpEnableUiControlConfirmed,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_MCP_UI_CONTROL_DIALOG_KEY,
                strings.dialog_mcp_ui_control_title,
                strings.dialog_mcp_ui_control_message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_MCP_UI_CONTROL_CANCEL_KEY,
                strings.dialog_btn_cancel,
            )
            .confirm_action(
                SETTINGS_MCP_UI_CONTROL_OK_KEY,
                strings.dialog_mcp_ui_control_confirm,
            );
            ui.alert_dialog(dialog);
        });
        return;
    }

    if view_state.is_mcp_remote_exposure_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(SETTINGS_MCP_REMOTE_CANCEL_KEY, SettingsEvent::ModalClosed);
            ui.bind_action(
                SETTINGS_MCP_REMOTE_OK_KEY,
                SettingsEvent::McpEnableRemoteExposureConfirmed,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_MCP_REMOTE_DIALOG_KEY,
                strings.dialog_mcp_remote_title,
                strings.dialog_mcp_remote_message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(SETTINGS_MCP_REMOTE_CANCEL_KEY, strings.dialog_btn_cancel)
            .confirm_action(
                SETTINGS_MCP_REMOTE_OK_KEY,
                strings.dialog_mcp_remote_confirm,
            );
            ui.alert_dialog(dialog);
        });
        return;
    }

    // G2 BG-03：MCP 管理员能力高危确认弹窗（默认聚焦取消、禁用 Enter 误确认）。
    if view_state.is_mcp_admin_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(SETTINGS_MCP_ADMIN_CANCEL_KEY, SettingsEvent::ModalClosed);
            ui.bind_action(
                SETTINGS_MCP_ADMIN_OK_KEY,
                SettingsEvent::McpEnableAdminConfirmed,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_MCP_ADMIN_DIALOG_KEY,
                strings.mcp_cap_admin_title,
                strings.mcp_cap_admin_desc,
            )
            .destructive()
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(SETTINGS_MCP_ADMIN_CANCEL_KEY, strings.dialog_btn_cancel)
            .confirm_action(SETTINGS_MCP_ADMIN_OK_KEY, strings.dialog_btn_ok);
            ui.alert_dialog(dialog);
        });
        return;
    }

    // G2 BG-05：已记忆决策「全部清除」破坏性二次确认弹窗。
    if view_state.is_prompt_clear_all_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_PROMPT_CLEAR_CONFIRM_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_PROMPT_CLEAR_CONFIRM_OK_KEY,
                SettingsEvent::PromptClearAllConfirmed,
            );
            let count = view_state.pending_prompt_clear_ids.len();
            let message = format!("{} ({count})", strings.prompts_btn_clear_all);
            let dialog = StandardAlertDialog::new(
                SETTINGS_PROMPT_CLEAR_CONFIRM_DIALOG_KEY,
                strings.prompts_btn_clear_all,
                message,
            )
            .destructive()
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_PROMPT_CLEAR_CONFIRM_CANCEL_KEY,
                strings.dialog_btn_cancel,
            )
            .confirm_action(
                SETTINGS_PROMPT_CLEAR_CONFIRM_OK_KEY,
                strings.prompts_btn_clear_all,
            );
            ui.alert_dialog(dialog);
        });
        return;
    }

    // G2 BG-16：脏草稿离开守卫三钮弹窗（StandardModal：留在当前页 / 放弃并离开 / 保存并离开）。
    if view_state.is_leave_guard_open() {
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_LEAVE_GUARD_STAY_KEY,
                SettingsEvent::NavigationGuardStay,
            );
            ui.bind_action(
                SETTINGS_LEAVE_GUARD_DISCARD_KEY,
                SettingsEvent::NavigationGuardDiscardAndLeave,
            );
            ui.bind_action(
                SETTINGS_LEAVE_GUARD_SAVE_KEY,
                SettingsEvent::NavigationGuardSaveAndLeave,
            );
            let modal = StandardModal::new(SETTINGS_LEAVE_GUARD_MODAL_KEY, ModalSizePreset::Md)
                .title(strings.network_unsaved_banner)
                .close_key(SETTINGS_LEAVE_GUARD_STAY_KEY)
                .escape_dismissible(true)
                .scrim_dismissible(false)
                .actions([
                    ModalAction::secondary(
                        SETTINGS_LEAVE_GUARD_STAY_KEY,
                        strings.dialog_btn_cancel,
                    ),
                    ModalAction::secondary(
                        SETTINGS_LEAVE_GUARD_DISCARD_KEY,
                        strings.network_btn_discard,
                    )
                    .with_destructive(true),
                    ModalAction::primary(SETTINGS_LEAVE_GUARD_SAVE_KEY, strings.network_btn_save),
                ]);
            ui.modal(modal, |body| {
                body.text_muted_wrap(
                    SETTINGS_LEAVE_GUARD_MODAL_KEY ^ 0x1001,
                    strings.network_unsaved_banner,
                    unbound_app::prelude::TextStyle::sized(
                        unbound_theme::typography::font_size::BODY,
                    ),
                );
            });
        });
        return;
    }

    // G2 BG-12：更新下载取消二次确认弹窗（默认聚焦继续下载）。
    if view_state.is_update_cancel_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(SETTINGS_UPDATE_CANCEL_KEEP_KEY, SettingsEvent::ModalClosed);
            ui.bind_action(
                SETTINGS_UPDATE_CANCEL_CONFIRM_KEY,
                SettingsEvent::UpdateCancelConfirmed,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_UPDATE_CANCEL_DIALOG_KEY,
                strings.dialog_update_cancel_confirm,
                strings.dialog_update_cancel_message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_UPDATE_CANCEL_KEEP_KEY,
                strings.dialog_update_cancel_keep,
            )
            .confirm_action(
                SETTINGS_UPDATE_CANCEL_CONFIRM_KEY,
                strings.dialog_update_cancel_confirm,
            );
            ui.alert_dialog(dialog);
        });
        return;
    }

    if view_state.is_shortcuts_conflict_confirm_open()
        && let Some(conflict) = view_state.shortcuts_runtime.pending_conflict.as_ref()
    {
        let conflicting = conflict.conflicting_commands.join(", ");
        let message = strings.format_dialog_shortcuts_conflict_message(
            &conflict.chord,
            &conflicting,
            &conflict.command_id,
        );
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_SHORTCUTS_CONFLICT_OK_KEY,
                SettingsEvent::ShortcutsConflictOverrideConfirmed,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY,
                strings.dialog_shortcuts_conflict_title,
                message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY,
                strings.dialog_btn_cancel,
            )
            .confirm_action(
                SETTINGS_SHORTCUTS_CONFLICT_OK_KEY,
                strings.dialog_shortcuts_conflict_confirm,
            );
            ui.alert_dialog(dialog);
        });
        return;
    }

    if view_state.is_shortcuts_reset_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_SHORTCUTS_RESET_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_SHORTCUTS_RESET_OK_KEY,
                SettingsEvent::ShortcutsResetDefaultConfirmed,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_SHORTCUTS_RESET_DIALOG_KEY,
                strings.dialog_shortcuts_reset_title,
                strings.dialog_shortcuts_reset_message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_SHORTCUTS_RESET_CANCEL_KEY,
                strings.dialog_btn_cancel,
            )
            .confirm_action(
                SETTINGS_SHORTCUTS_RESET_OK_KEY,
                strings.dialog_shortcuts_reset_confirm,
            );
            ui.alert_dialog(dialog);
        });
        return;
    }

    // G1 BG-02：快捷键 JSON 导入标准模态框（输入框 + 解析失败行内报错 + 取消/导入）。
    if view_state.is_shortcuts_import_modal_open() {
        let json_payload = view_state.shortcuts_import_json_input.clone();
        let error_text = view_state.shortcuts_import_error.clone();
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_SHORTCUTS_IMPORT_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_SHORTCUTS_IMPORT_CONFIRM_KEY,
                SettingsEvent::ShortcutsImportJsonRequested(json_payload),
            );
            let modal =
                StandardModal::new(SETTINGS_SHORTCUTS_IMPORT_MODAL_KEY, ModalSizePreset::Md)
                    .title(strings.header_btn_import)
                    .close_key(SETTINGS_SHORTCUTS_IMPORT_CANCEL_KEY)
                    .escape_dismissible(true)
                    .actions([
                        ModalAction::secondary(
                            SETTINGS_SHORTCUTS_IMPORT_CANCEL_KEY,
                            strings.dialog_btn_cancel,
                        ),
                        ModalAction::primary(
                            SETTINGS_SHORTCUTS_IMPORT_CONFIRM_KEY,
                            strings.header_btn_import,
                        ),
                    ]);
            ui.modal(modal, |body| {
                body.unscoped(|inner| {
                    inner.text_input(
                        SETTINGS_SHORTCUTS_IMPORT_JSON_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO).placeholder("{\"bindings\": [...]}"),
                    );
                });
                if let Some(err) = error_text.as_deref()
                    && !err.is_empty()
                {
                    body.text_muted_wrap(
                        SETTINGS_SHORTCUTS_IMPORT_MODAL_KEY ^ 0x1002,
                        err,
                        unbound_app::prelude::TextStyle::sized(
                            unbound_theme::typography::font_size::CAPTION,
                        ),
                    );
                }
            });
        });
        return;
    }

    // G2 BG-02（ui-gap-02 降级）：StandardAlertDialog 缺原生 RadioButtons 槽，改用 StandardModal + RadioButtonsWidget。
    if view_state.is_storage_migration_confirm_open()
        && let Some(conflict) = view_state.pending_storage_migration.as_ref()
    {
        let target_label = if conflict.target_path.trim().is_empty() {
            match conflict.target_mode {
                unbound_settings_core::DataRootMode::Standard => {
                    strings.storage_data_root_standard.to_owned()
                }
                unbound_settings_core::DataRootMode::Portable => {
                    strings.storage_data_root_portable.to_owned()
                }
                unbound_settings_core::DataRootMode::Custom => {
                    strings.storage_data_root_custom.to_owned()
                }
            }
        } else {
            conflict.target_path.clone()
        };
        let message = if conflict.existing_entries > 0 {
            strings
                .format_dialog_storage_migration_existing(&target_label, conflict.existing_entries)
        } else {
            strings.format_dialog_storage_migration_empty(&target_label)
        };
        let selected_strategy = view_state.selected_storage_migration_strategy;
        let selected_idx = storage_migration_strategy_to_index(selected_strategy);
        let strategy_items = vec![
            strings.dialog_storage_migration_strategy_migrate.to_owned(),
            strings
                .dialog_storage_migration_strategy_use_existing
                .to_owned(),
        ];
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_STORAGE_MIGRATION_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_STORAGE_MIGRATION_OK_KEY,
                SettingsEvent::StorageMigrationConfirmed(selected_strategy),
            );
            for idx in 0..strategy_items.len() {
                ui.bind_action(
                    radio_button_item_node(SETTINGS_STORAGE_MIGRATION_STRATEGY_RADIO_KEY, idx),
                    SettingsEvent::StorageMigrationStrategySelected(
                        storage_migration_index_to_strategy(idx),
                    ),
                );
            }
            let modal =
                StandardModal::new(SETTINGS_STORAGE_MIGRATION_DIALOG_KEY, ModalSizePreset::Md)
                    .title(strings.dialog_storage_migration_title)
                    .close_key(SETTINGS_STORAGE_MIGRATION_CANCEL_KEY)
                    .escape_dismissible(true)
                    .actions([
                        ModalAction::secondary(
                            SETTINGS_STORAGE_MIGRATION_CANCEL_KEY,
                            strings.dialog_btn_cancel,
                        ),
                        ModalAction::primary(
                            SETTINGS_STORAGE_MIGRATION_OK_KEY,
                            strings.dialog_storage_migration_confirm,
                        ),
                    ]);
            ui.modal(modal, |body| {
                body.text_muted_wrap(
                    SETTINGS_STORAGE_MIGRATION_DIALOG_KEY ^ 0x1001,
                    message,
                    unbound_app::prelude::TextStyle::sized(
                        unbound_theme::typography::font_size::BODY,
                    ),
                );
                body.unscoped(|inner| {
                    inner.add(
                        SETTINGS_STORAGE_MIGRATION_STRATEGY_RADIO_KEY,
                        RadioButtonsWidget::new("", strategy_items, selected_idx),
                    );
                });
            });
        });
        return;
    }

    if view_state.is_reset_targets_confirm_open()
        && let Some(pending) = view_state.reset_runtime.pending_confirmation.as_ref()
    {
        let dialog = build_reset_targets_confirm_dialog(view_state, &strings, config.locale);
        let confirm_ids = pending.target_ids.clone();
        let next_acked = !pending.irreversible_acked;
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_RESET_TARGETS_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_RESET_TARGETS_OK_KEY,
                SettingsEvent::ResetTargetsConfirmed(confirm_ids),
            );
            if pending.requires_irreversible_ack {
                ui.bind_action(
                    SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY,
                    SettingsEvent::ResetIrreversibleAckToggled(next_acked),
                );
            }
            ui.alert_dialog(dialog);
        });
    }
}

/// 构建破坏性重置与清理目标的标准化不透明确认弹窗（`StandardAlertDialog`）。
///
/// 安全护栏：
/// - 固定 `.destructive()` 与 `.initial_focus(AlertFocus::Cancel)`（默认焦点落在取消按钮）；
/// - 隐藏彩色圆标 `.show_severity_badge(false)`；
/// - 列出待清理的具体目标清单（按当前 `locale` 解析强类型 [`unbound_i18n::LocalizedText`] 与风险等级展示名）；
/// - 若包含 `requires_irreversible_ack` 高危目标，要求勾选「我已知晓此操作无法撤销」复选框解锁确认按钮
///   （注意：`StandardAlertDialog::suppression_scope(NeverSuppress)` 会清空底部勾选槽位，因此仅在无不可恢复
///   勾选框时显式设置 `NeverSuppress`；重置确认弹窗本身绝不写入抑制决策存储）。
#[must_use]
pub fn build_reset_targets_confirm_dialog(
    view_state: &SettingsViewState,
    strings: &crate::i18n::SettingsStrings,
    locale: unbound_i18n::Locale,
) -> StandardAlertDialog {
    let pending = view_state.reset_runtime.pending_confirmation.as_ref();
    let target_ids: Vec<String> = pending.map(|p| p.target_ids.clone()).unwrap_or_default();
    let requires_ack = pending.is_some_and(|p| p.requires_irreversible_ack);
    let acked = pending.is_some_and(|p| p.irreversible_acked);

    let plan = view_state.reset_runtime.registry.plan_targets(&target_ids);
    let mut lines = Vec::with_capacity(plan.targets.len() + 2);
    lines.push(strings.storage_reset_confirm_intro.to_owned());
    for target in &plan.targets {
        let title = target.title.resolve(locale);
        let tier_label = strings.reset_risk_tier_label(target.risk_tier);
        let line = if target.phase.requires_restart() {
            strings.fmt_storage_reset_confirm_item_restart(tier_label, title)
        } else {
            strings.fmt_storage_reset_confirm_item(tier_label, title)
        };
        lines.push(line);
    }
    if plan.requires_restart {
        lines.push(strings.storage_reset_confirm_restart_note.to_owned());
    }

    let cancel_action =
        AlertDialogAction::new(SETTINGS_RESET_TARGETS_CANCEL_KEY, strings.dialog_btn_cancel);
    let confirm_action = AlertDialogAction::new(
        SETTINGS_RESET_TARGETS_OK_KEY,
        strings.storage_reset_confirm_btn,
    )
    .disabled(requires_ack && !acked);

    let dialog = StandardAlertDialog::new(
        SETTINGS_RESET_TARGETS_DIALOG_KEY,
        strings.storage_reset_confirm_title,
        lines.join("\n"),
    )
    .destructive()
    .show_severity_badge(false)
    .initial_focus(AlertFocus::Cancel)
    .with_actions(cancel_action, confirm_action);

    if requires_ack {
        dialog.checkbox(
            SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY,
            strings.storage_reset_confirm_ack_label,
            acked,
        )
    } else {
        dialog.suppression_scope(PromptSuppressionScope::NeverSuppress)
    }
}

#[cfg(test)]
mod t04_overlays_tests {
    use super::*;

    #[test]
    fn storage_migration_strategy_roundtrip() {
        for strategy in [
            StorageMigrationStrategy::MigrateCurrent,
            StorageMigrationStrategy::UseExisting,
        ] {
            let idx = storage_migration_strategy_to_index(strategy);
            assert_eq!(storage_migration_index_to_strategy(idx), strategy);
        }
        assert_eq!(
            storage_migration_index_to_strategy(99),
            StorageMigrationStrategy::MigrateCurrent
        );
    }

    #[test]
    fn modal_action_keys_are_distinct() {
        let keys = [
            SETTINGS_UNKNOWN_FIELDS_DISMISS_KEY,
            SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
            SETTINGS_RESET_CONFIRM_DIALOG_KEY,
            SETTINGS_RESET_ALL_DIALOG_KEY,
            SETTINGS_MCP_ADMIN_DIALOG_KEY,
            SETTINGS_PROMPT_CLEAR_CONFIRM_DIALOG_KEY,
            SETTINGS_LEAVE_GUARD_MODAL_KEY,
            SETTINGS_UPDATE_CANCEL_DIALOG_KEY,
            SETTINGS_SHORTCUTS_IMPORT_MODAL_KEY,
            SETTINGS_STORAGE_MIGRATION_DIALOG_KEY,
            SETTINGS_STORAGE_MIGRATION_STRATEGY_RADIO_KEY,
        ];
        let unique: std::collections::BTreeSet<u64> = keys.into_iter().collect();
        assert_eq!(unique.len(), keys.len());
    }
}
