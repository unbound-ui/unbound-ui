//! 设置视图自定义交互组件与浮层渲染辅助（搜索下拉浮层、色块选择器与禁用态包装器）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_app::{AlertFocus, StandardAlertDialog, ViewBuilder, mix_key};
use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_settings_core::SettingsStore;
use unbound_theme::Token;
use unbound_widgets::primitive::{instance, outlined};
use unbound_widgets::{
    AlignX, AlignY, ButtonDesc, ControlState, FocusVisualSpec, InputDropdownDesc,
    InputDropdownState, PointerPhase, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome, compute_input_dropdown_layout,
    emit_input_dropdown_with_shaper,
};

use super::SettingsViewConfig;
use super::header::builtin_module_section_title;
use super::keys::{
    SETTINGS_MCP_REMOTE_CANCEL_KEY, SETTINGS_MCP_REMOTE_DIALOG_KEY, SETTINGS_MCP_REMOTE_OK_KEY,
    SETTINGS_MCP_UI_CONTROL_CANCEL_KEY, SETTINGS_MCP_UI_CONTROL_DIALOG_KEY,
    SETTINGS_MCP_UI_CONTROL_OK_KEY, SETTINGS_RESET_CONFIRM_CANCEL_KEY,
    SETTINGS_RESET_CONFIRM_DIALOG_KEY, SETTINGS_RESET_CONFIRM_OK_KEY,
    SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY, SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY,
    SETTINGS_SHORTCUTS_CONFLICT_OK_KEY, SETTINGS_SHORTCUTS_RESET_CANCEL_KEY,
    SETTINGS_SHORTCUTS_RESET_DIALOG_KEY, SETTINGS_SHORTCUTS_RESET_OK_KEY,
    SETTINGS_STORAGE_MIGRATION_CANCEL_KEY, SETTINGS_STORAGE_MIGRATION_DIALOG_KEY,
    SETTINGS_STORAGE_MIGRATION_OK_KEY, SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
    SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY,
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
            HitRegion::new(node, 1, u32::from(z), rect)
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

/// 返回内置模块在复合设置页中的权威本地化分节标题。

#[derive(Clone, Debug)]
pub(super) struct DisabledButtonWidget {
    inner: ButtonDesc,
    disabled: bool,
}

impl DisabledButtonWidget {
    pub(super) fn new(inner: ButtonDesc, disabled: bool) -> Self {
        Self { inner, disabled }
    }
}

impl UiWidget for DisabledButtonWidget {
    type State = <ButtonDesc as UiWidget>::State;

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
                    HitRegion::new(node, 1, z, rect)
                        .with_shape(Shape::Rect)
                        .with_cursor(CursorKind::Default),
                );
            }
            out.focusable = false;
        }
        out
    }
}

/// 渲染更新页 Win11「更多选项（More options）」分节（`8px` 标题下距 + `3px` 同节卡距 + 扩展插槽）。

#[derive(Clone, Debug)]
pub(super) struct DisabledAwareWidget<W> {
    pub(super) inner: W,
    pub(super) disabled: bool,
}

impl<W: UiWidget> UiWidget for DisabledAwareWidget<W> {
    type State = W::State;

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
                    HitRegion::new(node, 1, z, rect)
                        .with_shape(Shape::Rect)
                        .with_cursor(CursorKind::Default),
                );
            }
            out.focusable = false;
        }
        out
    }
}

/// 渲染设置视图内置标准浮层弹窗（未知字段首次提示弹窗、本页/全部重置及高危确认弹窗）。
///
/// 全部弹窗采用不透明 [`StandardAlertDialog`] 表面、`show_severity_badge(false)`、
/// 五语种本地化文案与默认焦点落在安全/取消项。
pub fn render_overlays(
    view: &mut ViewBuilder<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    config: &SettingsViewConfig<'_>,
) {
    let strings = config.resolved_strings();

    if store.unknown_fields().should_warn_first_time() && !view_state.unknown_fields_acknowledged {
        let paths = store.unknown_fields().paths();
        let count = paths.len();
        let preview = if paths.len() <= 5 {
            paths.join(", ")
        } else {
            format!("{}, ...", paths[..5].join(", "))
        };
        let message = strings.format_dialog_unknown_fields_message(count, &preview);
        let confirm_key = mix_key(SETTINGS_UNKNOWN_FIELDS_ACK_KEY, 0x1);
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
                SettingsEvent::UnknownFieldsAcknowledged,
            );
            ui.bind_action(confirm_key, SettingsEvent::UnknownFieldsAcknowledged);
            let dialog = StandardAlertDialog::new(
                SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY,
                strings.dialog_unknown_fields_title,
                message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_UNKNOWN_FIELDS_ACK_KEY,
                strings.dialog_unknown_fields_cancel,
            )
            .confirm_action(confirm_key, strings.dialog_btn_ok);
            ui.alert_dialog(dialog);
        });
        return;
    }

    if let Some(domain) = view_state.reset_confirm_domain() {
        let domain_owned = domain.to_owned();
        let domain_display = BuiltinSettingsModule::from_id(domain)
            .map(|builtin| builtin_module_section_title(builtin, &strings, config.locale))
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
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(SETTINGS_RESET_CONFIRM_CANCEL_KEY, strings.dialog_btn_cancel)
            .confirm_action(SETTINGS_RESET_CONFIRM_OK_KEY, strings.header_btn_reset_page);
            ui.alert_dialog(dialog);
        });
        return;
    }

    if view_state.is_reset_all_confirm_open() {
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_RESET_CONFIRM_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_RESET_CONFIRM_OK_KEY,
                SettingsEvent::ResetAllConfirmed,
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_RESET_CONFIRM_DIALOG_KEY,
                strings.dialog_reset_all_title,
                strings.dialog_reset_all_message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(SETTINGS_RESET_CONFIRM_CANCEL_KEY, strings.dialog_btn_cancel)
            .confirm_action(SETTINGS_RESET_CONFIRM_OK_KEY, strings.header_btn_reset_all);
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

    if view_state.is_storage_migration_confirm_open()
        && let Some(conflict) = view_state.pending_storage_migration.as_ref()
    {
        let target_label = if conflict.target_path.trim().is_empty() {
            format!("{:?}", conflict.target_mode)
        } else {
            conflict.target_path.clone()
        };
        let message = if conflict.existing_entries > 0 {
            strings
                .format_dialog_storage_migration_existing(&target_label, conflict.existing_entries)
        } else {
            strings.format_dialog_storage_migration_empty(&target_label)
        };
        let strategy = if conflict.existing_entries > 0 {
            StorageMigrationStrategy::UseExisting
        } else {
            StorageMigrationStrategy::MigrateCurrent
        };
        view.unscoped(|ui| {
            ui.bind_action(
                SETTINGS_STORAGE_MIGRATION_CANCEL_KEY,
                SettingsEvent::ModalClosed,
            );
            ui.bind_action(
                SETTINGS_STORAGE_MIGRATION_OK_KEY,
                SettingsEvent::StorageMigrationConfirmed(strategy),
            );
            let dialog = StandardAlertDialog::new(
                SETTINGS_STORAGE_MIGRATION_DIALOG_KEY,
                strings.dialog_storage_migration_title,
                message,
            )
            .show_severity_badge(false)
            .initial_focus(AlertFocus::Cancel)
            .cancel_action(
                SETTINGS_STORAGE_MIGRATION_CANCEL_KEY,
                strings.dialog_btn_cancel,
            )
            .confirm_action(
                SETTINGS_STORAGE_MIGRATION_OK_KEY,
                strings.dialog_storage_migration_confirm,
            );
            ui.alert_dialog(dialog);
        });
    }
}
