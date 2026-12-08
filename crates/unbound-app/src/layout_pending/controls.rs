//! 标准控件族与声明式 `UiWidget` 的延迟发射逻辑。

use super::EmitCtx;
use super::apply_z_base;
use crate::AppRuntime;
use crate::Application;
use crate::ErasedUiWidget;
use crate::PendingWidget;
use crate::WORKSPACE_CONTENT_OVERLAY_NODE_KEY;
use crate::WidgetSpec;
use crate::push_resolved_widget_output;
use crate::resolve_widget_icon;
use std::sync::Arc;
use unbound_abi::PORTAL_Z_BASE;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_widgets::ControlState;
use unbound_widgets::UiWidget;

impl<A: Application> AppRuntime<A> {
    /// 发射声明式 [`UiWidget`] 控件（含标签页、地址栏与按钮外部纹理图标解析）。
    #[inline(never)]
    pub(super) fn emit_ui_widget(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::UiWidget(widget) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let scrolled_rect = rect.translate(self.collector.active_offset());
        self.mounted_widgets
            .insert(entry.key, (scrolled_rect, Arc::clone(widget)));
        widget.ensure_state_erased(entry.key, &mut self.widget_state.borrow_mut());
        let store = self.widget_state.borrow();
        let raw_output = if let Some(tabs_desc) =
            widget.as_any().downcast_ref::<unbound_widgets::TabsDesc>()
        {
            let mut resolved = tabs_desc.clone();
            resolved.rect = rect;
            for it in &mut resolved.items {
                it.widget_icon =
                    resolve_widget_icon(&self.asset_hub, core::mem::take(&mut it.widget_icon));
            }
            let tabs_state = store
                .get::<unbound_widgets::TabsState>(entry.key)
                .cloned()
                .unwrap_or_default();
            let focused_key = self.ctx.focused.filter(|_| self.ctx.focus_visible);
            let hovered_key = self.ctx.hovered;
            let pressed_key = self.ctx.pressed;
            let resolve_sub = |sub_key: u64| -> ControlState {
                let sub_phase = if pressed_key == Some(sub_key) {
                    unbound_widgets::PointerPhase::Pressed
                } else if hovered_key == Some(sub_key) {
                    unbound_widgets::PointerPhase::Hovered
                } else {
                    unbound_widgets::PointerPhase::Idle
                };
                ControlState {
                    phase: sub_phase,
                    focused: focused_key == Some(sub_key),
                    disabled: state.disabled,
                    selected: false,
                }
            };
            let tabs_out = unbound_widgets::emit_tabs_with_split_add_control_states(
                entry.key,
                &resolved,
                &tabs_state,
                &mut text_ctx,
                |idx| {
                    let item_key = unbound_widgets::tab_item_node(entry.key, idx);
                    let close_key = unbound_widgets::tab_close_node(entry.key, idx);
                    let mut ctrl = resolve_sub(item_key);
                    // 指针悬停或按下所属关闭按钮时，当前标签卡片维持悬停底板，
                    // 绝不影响其他标签页或关闭按钮的独立状态。
                    if ctrl.phase == unbound_widgets::PointerPhase::Idle
                        && (hovered_key == Some(close_key) || pressed_key == Some(close_key))
                    {
                        ctrl.phase = unbound_widgets::PointerPhase::Hovered;
                    }
                    ctrl
                },
                |idx| resolve_sub(unbound_widgets::tab_close_node(entry.key, idx)),
                resolve_sub(unbound_widgets::tab_add_node(entry.key)),
                resolve_sub(unbound_widgets::tab_add_dropdown_node(entry.key)),
            );
            let active_offset = self.collector.active_offset();
            for sub_hit in &tabs_out.sub_hits {
                self.sub_widget_rects
                    .insert(sub_hit.node, sub_hit.bounds.translate(active_offset));
            }
            tabs_out
        } else if let Some(addr_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::AddressBarDesc>()
        {
            if addr_desc
                .segments
                .iter()
                .any(|seg| seg.widget_icon.external_texture_slot().is_some())
                || addr_desc
                    .breadcrumb_dropdown_items
                    .iter()
                    .any(|it| it.widget_icon.external_texture_slot().is_some())
                || addr_desc
                    .history_items
                    .iter()
                    .any(|it| it.widget_icon.external_texture_slot().is_some())
                || addr_desc
                    .completion_items
                    .iter()
                    .any(|it| it.widget_icon.external_texture_slot().is_some())
            {
                let mut resolved = addr_desc.clone();
                for seg in &mut resolved.segments {
                    seg.widget_icon =
                        resolve_widget_icon(&self.asset_hub, core::mem::take(&mut seg.widget_icon));
                }
                for item in &mut resolved.breadcrumb_dropdown_items {
                    item.widget_icon = resolve_widget_icon(
                        &self.asset_hub,
                        core::mem::take(&mut item.widget_icon),
                    );
                }
                for item in &mut resolved.history_items {
                    item.widget_icon = resolve_widget_icon(
                        &self.asset_hub,
                        core::mem::take(&mut item.widget_icon),
                    );
                }
                for item in &mut resolved.completion_items {
                    item.widget_icon = resolve_widget_icon(
                        &self.asset_hub,
                        core::mem::take(&mut item.widget_icon),
                    );
                }
                resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            } else {
                widget.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            }
        } else if let Some(btn_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::ButtonDesc>()
        {
            if btn_desc.widget_icon.external_texture_slot().is_some() {
                let mut resolved = btn_desc.clone();
                resolved.widget_icon = resolve_widget_icon(
                    &self.asset_hub,
                    core::mem::take(&mut resolved.widget_icon),
                );
                resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            } else {
                widget.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            }
        } else {
            widget.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        };
        let mut output = apply_z_base(raw_output, entry.z_base);
        if entry.key == WORKSPACE_CONTENT_OVERLAY_NODE_KEY
            && i32::from(entry.z_base) >= PORTAL_Z_BASE
        {
            // `WorkspaceContentOverlayScrim` 自带 L3 绝对深度（660）；挂载于 Portal 级
            // `window_content_overlay`（`z_base >= PORTAL_Z_BASE`）内时，若再与 `z_base`
            // 相加会跃升至 `1680` 并反向盖死同层 `InteractiveHit` 容器（`z_base + 80..=480`）。
            // 此处将其锚定在 `z_base + 1`（紧贴覆盖层底层遮罩之上、严守所有子交互容器之下）。
            let scrim_z = entry.z_base.saturating_add(1);
            for prim in &mut output.primitives {
                let op = prim.opacity();
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(scrim_z, op);
            }
            if let Some(hit) = output.hit.as_mut() {
                hit.z = u32::from(scrim_z);
            }
            for sub_hit in &mut output.sub_hits {
                sub_hit.z = u32::from(scrim_z);
            }
        }
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射扁平按钮控件。
    #[inline(never)]
    pub(super) fn emit_button(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Button(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        desc.widget_icon =
            resolve_widget_icon(&self.asset_hub, core::mem::take(&mut desc.widget_icon));
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &(), &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射复选框控件。
    #[inline(never)]
    pub(super) fn emit_checkbox(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Checkbox(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &desc.state, &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射切换开关控件。
    #[inline(never)]
    pub(super) fn emit_switch(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Switch(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &desc.on, &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射连续滑动条控件。
    #[inline(never)]
    pub(super) fn emit_slider(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Slider(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &desc.value, &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射进度条或环形进度指示器控件。
    #[inline(never)]
    pub(super) fn emit_progress(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Progress {
            desc,
            state: pstate,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, pstate, &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射胶囊徽章控件。
    #[inline(never)]
    pub(super) fn emit_badge(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Badge(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &(), &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射细分割线控件。
    #[inline(never)]
    pub(super) fn emit_divider(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Divider(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &(), &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }

    /// 发射状态提示横幅控件。
    #[inline(never)]
    pub(super) fn emit_alert(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Alert(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &(), &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
        );
    }
}
