//! 双模路径地址栏及其下拉/补全/历史弹层的延迟发射逻辑。

use super::EmitCtx;
use crate::AppRuntime;
use crate::Application;
use crate::PendingWidget;
use crate::WidgetSpec;
use crate::push_resolved_widget_output;
use crate::resolve_widget_icon;
use unbound_gpu::data::GpuClipNode;
use unbound_math::Rect;

impl<A: Application> AppRuntime<A> {
    /// 发射双模路径地址栏并同步本帧交互几何缓存。
    #[inline(never)]
    pub(super) fn emit_address_bar(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::AddressBar {
            desc,
            state: bar_state,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let now_ms = self.now_ms();
        let window_focused = self.ctx.window_focused;
        let edit_blink_visible = if bar_state.editing {
            self.caret_blink.report_active(
                crate::CaretBlinkSnapshot {
                    target: entry.key,
                    cursor: bar_state.edit_core.cursor(),
                    selection_is_some: bar_state.edit_core.selection().is_some(),
                    text_len: bar_state.edit_core.text().len(),
                    preedit_is_some: bar_state.edit_core.preedit().is_some(),
                    editable: !state.disabled,
                },
                window_focused,
                now_ms,
            )
        } else {
            true
        };
        let search_blink_visible = if !bar_state.editing && bar_state.search_focused {
            self.caret_blink.report_active(
                crate::CaretBlinkSnapshot {
                    target: entry.key ^ 0x4142_5352_4348,
                    cursor: bar_state.search_core.cursor(),
                    selection_is_some: bar_state.search_core.selection().is_some(),
                    text_len: bar_state.search_core.text().len(),
                    preedit_is_some: bar_state.search_core.preedit().is_some(),
                    editable: !state.disabled,
                },
                window_focused,
                now_ms,
            )
        } else {
            true
        };
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: if bar_state.editing {
                edit_blink_visible
            } else {
                search_blink_visible
            },
        };
        let mut desc = desc.clone();
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        if desc.viewport.is_none() && self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0 {
            desc.viewport = Some(Rect::new(
                0.0,
                0.0,
                self.ctx.viewport.x,
                self.ctx.viewport.y,
            ));
        }
        desc.z = entry.z_base.saturating_add(desc.z);
        for seg in &mut desc.segments {
            seg.widget_icon =
                resolve_widget_icon(&self.asset_hub, core::mem::take(&mut seg.widget_icon));
        }
        for item in &mut desc.breadcrumb_dropdown_items {
            item.widget_icon =
                resolve_widget_icon(&self.asset_hub, core::mem::take(&mut item.widget_icon));
        }
        for item in &mut desc.history_items {
            item.widget_icon =
                resolve_widget_icon(&self.asset_hub, core::mem::take(&mut item.widget_icon));
        }
        for item in &mut desc.completion_items {
            item.widget_icon =
                resolve_widget_icon(&self.asset_hub, core::mem::take(&mut item.widget_icon));
        }
        let layout = unbound_widgets::compute_layout(&desc);
        // 按 `address_bar_sub_node(entry.key, kind)` 自动反解悬停与按压子热区，
        // 兼顾业务层手动覆写的 `hovered_hit` / `pressed_hit`。
        let resolve_sub_hit = |target: Option<u64>| -> Option<unbound_widgets::AddressBarHitKind> {
            let key = target?;
            use unbound_widgets::{AddressBarHitKind, address_bar_sub_node};
            for kind in [
                AddressBarHitKind::NavBack,
                AddressBarHitKind::NavForward,
                AddressBarHitKind::NavUp,
                AddressBarHitKind::Refresh,
                AddressBarHitKind::RootChevron,
                AddressBarHitKind::OverflowButton,
                AddressBarHitKind::EditTrigger,
                AddressBarHitKind::EditClear,
                AddressBarHitKind::HistoryDropdownButton,
                AddressBarHitKind::SearchBox,
                AddressBarHitKind::SearchClear,
            ] {
                if address_bar_sub_node(entry.key, kind) == key {
                    return Some(kind);
                }
            }
            for seg in &layout.segments {
                let seg_kind = AddressBarHitKind::Segment(seg.index);
                if address_bar_sub_node(entry.key, seg_kind) == key {
                    return Some(seg_kind);
                }
                if seg.chevron_rect.is_some() {
                    let chev_kind = AddressBarHitKind::SegmentChevron(seg.index);
                    if address_bar_sub_node(entry.key, chev_kind) == key {
                        return Some(chev_kind);
                    }
                }
            }
            if let Some(bdd) = layout.compute_breadcrumb_dropdown_layout(
                &desc,
                bar_state.breadcrumb_dropdown_anchor,
                bar_state.breadcrumb_dropdown_scroll,
                bar_state.editing,
            ) {
                for &(item_idx, _) in &bdd.visible_items {
                    let item_kind = AddressBarHitKind::BreadcrumbDropdownItem(item_idx);
                    if address_bar_sub_node(entry.key, item_kind) == key {
                        return Some(item_kind);
                    }
                }
            }
            if let Some(dd) =
                layout.compute_dropdown_layout(&desc, bar_state.editing, bar_state.dropdown_open)
            {
                for idx in 0..dd.item_rects.len() {
                    let item_kind = AddressBarHitKind::DropdownItem(idx);
                    if address_bar_sub_node(entry.key, item_kind) == key {
                        return Some(item_kind);
                    }
                }
            }
            None
        };
        let mut effective_state = (**bar_state).clone();
        if effective_state.hovered_hit.is_none() {
            effective_state.hovered_hit = resolve_sub_hit(self.ctx.hovered);
        }
        if effective_state.pressed_hit.is_none() {
            effective_state.pressed_hit = resolve_sub_hit(self.ctx.pressed);
        }
        let active_overlays = Self::track_address_bar_overlay(
            &mut self.address_bar_hover_popovers,
            &mut self.active_address_bars,
            self.ctx.viewport,
            entry.key,
            &desc,
            &layout,
            &mut effective_state,
        );
        for (overlay_key, layer_kind) in active_overlays.into_iter().flatten() {
            self.overlays
                .register_hub_overlay_with_escape(overlay_key, layer_kind, 0, true);
            self.frame_address_bar_overlays.insert(overlay_key);
        }

        // 先发射地址栏外框、导航按钮、图标、子热区与无障碍节点，并为下拉 Footer 与二级快捷键浮层接入真实文本塑形（主文本与光标/选区/IME 层仍在独立裁剪作用域内绘制）
        let chrome_out = Self::emit_address_bar_chrome_shaped(
            entry.key,
            &desc,
            &effective_state,
            state,
            &mut text_ctx,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            chrome_out,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );

        // Path region with independent GPU clip scope and per-segment opacity runs.
        let mut addr_glyphs = Vec::new();
        let mut addr_segment_runs: Vec<(Vec<unbound_text::GlyphQuad>, f32)> = Vec::new();
        let mut addr_ghost_glyphs = Vec::new();
        let mut edit_visual = unbound_widgets::AddressBarTextVisual::default().edit_visual;
        if bar_state.editing {
            let edit_text = bar_state.current_edit_text();
            let show_edit_clear = !state.disabled && !edit_text.is_empty();
            let edit_rect = layout.edit_text_rect(show_edit_clear);
            let edit_w = edit_rect.size.x;
            let scroll_x = bar_state.edit_core.scroll_x();
            let scrolled_edit_rect = Rect::new(
                edit_rect.origin.x - scroll_x,
                edit_rect.origin.y,
                edit_rect.size.x + scroll_x.max(0.0),
                edit_rect.size.y,
            );
            if edit_w > 0.0 && !edit_text.is_empty() {
                addr_glyphs.extend(text_ctx.shape_line(
                    edit_text,
                    scrolled_edit_rect,
                    unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                    400,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                ));
                if let Some(suffix) = desc.inline_completion_suffix(edit_text) {
                    let prefix_w = text_ctx
                        .measure_line(edit_text, unbound_widgets::ADDRESS_BAR_FONT_SIZE, 400)
                        .x;
                    let ghost_x = scrolled_edit_rect.origin.x + prefix_w;
                    let ghost_w = (edit_rect.max().x - ghost_x).max(0.0);
                    if ghost_w > 0.0 {
                        addr_ghost_glyphs.extend(text_ctx.shape_line(
                            suffix,
                            Rect::new(ghost_x, edit_rect.origin.y, ghost_w, edit_rect.size.y),
                            unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                            400,
                            unbound_widgets::AlignX::Left,
                            unbound_widgets::AlignY::Middle,
                        ));
                    }
                }
            }
            edit_visual = unbound_widgets::compute_text_edit_visual_with_blink(
                &bar_state.edit_core,
                edit_rect,
                !state.disabled,
                edit_blink_visible,
                |candidate| {
                    text_ctx
                        .measure_line(candidate, unbound_widgets::ADDRESS_BAR_FONT_SIZE, 400)
                        .x
                },
            );
        } else {
            for seg_layout in &layout.segments {
                if let Some(seg) = desc.segments.get(seg_layout.index) {
                    let seg_text_rect = seg_layout.text_rect();
                    let avail_w = (seg_text_rect.width() - 8.0).max(0.0);
                    if avail_w > 0.0 && !seg.label.is_empty() {
                        let elided = unbound_widgets::elide_text_with_measure(
                            &seg.label,
                            avail_w,
                            unbound_widgets::ElideMode::End,
                            |candidate| {
                                text_ctx
                                    .measure_line(
                                        candidate,
                                        unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                        400,
                                    )
                                    .x
                            },
                        );
                        if !elided.display.is_empty() {
                            let shaped = text_ctx.shape_line(
                                &elided.display,
                                seg_text_rect,
                                unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                400,
                                unbound_widgets::AlignX::Center,
                                unbound_widgets::AlignY::Middle,
                            );
                            if !shaped.is_empty() {
                                addr_segment_runs.push((shaped, seg.opacity));
                            }
                        }
                    }
                }
            }
        }
        let addr_clip = GpuClipNode::from_aabb([
            layout.address_rect.min().x,
            layout.address_rect.min().y,
            layout.address_rect.max().x,
            layout.address_rect.max().y,
        ]);
        self.collector.push_clip(addr_clip, layout.address_rect);
        let addr_text_out = if bar_state.editing {
            unbound_widgets::emit_address_bar_text_layer(
                &addr_glyphs,
                &addr_ghost_glyphs,
                &edit_visual,
                bar_state.editing,
                bar_state.edit_core.preedit().is_some(),
                state.disabled,
                desc.z,
            )
        } else {
            let run_slices: Vec<(&[unbound_text::GlyphQuad], f32)> = addr_segment_runs
                .iter()
                .map(|(quads, opacity)| (quads.as_slice(), *opacity))
                .collect();
            unbound_widgets::emit_address_bar_text_layer_with_runs(
                &run_slices,
                &addr_ghost_glyphs,
                &edit_visual,
                bar_state.editing,
                bar_state.edit_core.preedit().is_some(),
                state.disabled,
                desc.z,
            )
        };
        push_resolved_widget_output(
            &mut self.collector,
            entry.key ^ 0x4142_5458_0001,
            addr_text_out,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        self.collector.pop_clip();

        // 面包屑内置子目录/命名空间下拉浮层文本：按独立裁剪作用域绘制，支持当前段加粗与空态提示
        if !state.disabled {
            if let Some(bdd) = layout.compute_breadcrumb_dropdown_layout(
                &desc,
                effective_state.breadcrumb_dropdown_anchor,
                effective_state.breadcrumb_dropdown_scroll,
                effective_state.editing,
            ) {
                let mut bdd_runs: Vec<(Vec<unbound_text::GlyphQuad>, f32)> = Vec::new();
                if let Some(empty_r) = bdd.empty_rect {
                    let text_r = Rect::new(
                        empty_r.origin.x + 8.0,
                        empty_r.origin.y,
                        (empty_r.width() - 16.0).max(0.0),
                        empty_r.height().max(0.0),
                    );
                    if text_r.width() > 0.0 && !desc.breadcrumb_dropdown_empty_label.is_empty() {
                        let shaped = text_ctx.shape_line(
                            &desc.breadcrumb_dropdown_empty_label,
                            text_r,
                            unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                            400,
                            unbound_widgets::AlignX::Left,
                            unbound_widgets::AlignY::Middle,
                        );
                        if !shaped.is_empty() {
                            bdd_runs.push((shaped, 1.0));
                        }
                    }
                } else {
                    let bdd_has_any_icon = desc
                        .breadcrumb_dropdown_items
                        .iter()
                        .any(|item| item.widget_icon != unbound_widgets::WidgetIcon::None);
                    for &(item_idx, row_r) in &bdd.visible_items {
                        if let Some(item) = desc.breadcrumb_dropdown_items.get(item_idx) {
                            let row_layout = unbound_widgets::compute_dropdown_row_content_layout(
                                row_r,
                                bdd_has_any_icon,
                                item.trailing_icon.is_some(),
                                false,
                            );
                            let text_r = row_layout.text_rect;
                            if text_r.width() > 0.0 && !item.label.is_empty() {
                                let weight = if item.is_current { 600 } else { 400 };
                                let elided = unbound_widgets::elide_text_with_measure(
                                    &item.label,
                                    text_r.width(),
                                    unbound_widgets::ElideMode::End,
                                    |candidate| {
                                        text_ctx
                                            .measure_line(
                                                candidate,
                                                unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                                weight,
                                            )
                                            .x
                                    },
                                );
                                if !elided.display.is_empty() {
                                    let shaped = text_ctx.shape_line(
                                        &elided.display,
                                        text_r,
                                        unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                        weight,
                                        unbound_widgets::AlignX::Left,
                                        unbound_widgets::AlignY::Middle,
                                    );
                                    if !shaped.is_empty() {
                                        bdd_runs.push((shaped, item.opacity));
                                    }
                                }
                            }
                        }
                    }
                }
                let bdd_run_slices: Vec<(&[unbound_text::GlyphQuad], f32)> = bdd_runs
                    .iter()
                    .map(|(quads, opacity)| (quads.as_slice(), *opacity))
                    .collect();
                let bdd_text_out = unbound_widgets::emit_address_bar_dropdown_text_overlay_runs(
                    unbound_widgets::address_bar_breadcrumb_dropdown_overlay_key(entry.key),
                    bdd.popup_rect,
                    &bdd_run_slices,
                    state.disabled || bdd.empty_rect.is_some(),
                );
                push_resolved_widget_output(
                    &mut self.collector,
                    entry.key ^ 0x4142_5458_0004,
                    bdd_text_out,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            }
        }

        // 下拉浮层条目文本：仅在历史或补全浮层展开时按独立裁剪作用域绘制
        if !state.disabled {
            if let Some(dd) = layout.compute_dropdown_layout(
                &desc,
                effective_state.editing,
                effective_state.dropdown_open,
            ) {
                if let Some((dd_mode, items)) = desc.active_dropdown_items(effective_state.editing)
                {
                    let structured = desc.active_dropdown_structured_items(dd_mode);
                    let dd_has_any_icon = structured.is_some_and(|list| {
                        list.iter()
                            .any(|item| item.widget_icon != unbound_widgets::WidgetIcon::None)
                    });
                    let has_delete = dd_mode == unbound_widgets::AddressBarDropdownMode::History;
                    let mut dd_runs: Vec<(Vec<unbound_text::GlyphQuad>, f32)> = Vec::new();
                    for (idx, &row_r) in dd.item_rects.iter().enumerate() {
                        let structured_item = structured.and_then(|list| list.get(idx));
                        let label_opt = structured_item
                            .map(|item| {
                                if item.label.is_empty() {
                                    item.path.as_str()
                                } else {
                                    item.label.as_str()
                                }
                            })
                            .or_else(|| items.get(idx).map(String::as_str));
                        if let Some(label) = label_opt {
                            let row_layout = unbound_widgets::compute_dropdown_row_content_layout(
                                row_r,
                                dd_has_any_icon,
                                structured_item.is_some_and(|it| it.trailing_icon.is_some()),
                                has_delete,
                            );
                            let text_r = row_layout.text_rect;
                            let row_opacity = structured_item.map_or(1.0, |item| item.opacity);
                            if text_r.width() > 0.0 && !label.is_empty() {
                                let elided = unbound_widgets::elide_text_with_measure(
                                    label,
                                    text_r.width(),
                                    unbound_widgets::ElideMode::End,
                                    |candidate| {
                                        text_ctx
                                            .measure_line(
                                                candidate,
                                                unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                                400,
                                            )
                                            .x
                                    },
                                );
                                if !elided.display.is_empty() {
                                    let shaped = text_ctx.shape_line(
                                        &elided.display,
                                        text_r,
                                        unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                        400,
                                        unbound_widgets::AlignX::Left,
                                        unbound_widgets::AlignY::Middle,
                                    );
                                    if !shaped.is_empty() {
                                        dd_runs.push((shaped, row_opacity));
                                    }
                                }
                            }
                        }
                    }
                    let dd_run_slices: Vec<(&[unbound_text::GlyphQuad], f32)> = dd_runs
                        .iter()
                        .map(|(quads, opacity)| (quads.as_slice(), *opacity))
                        .collect();
                    let dd_text_out = unbound_widgets::emit_address_bar_dropdown_text_overlay_runs(
                        unbound_widgets::address_bar_dropdown_overlay_key(entry.key),
                        dd.popup_rect,
                        &dd_run_slices,
                        state.disabled,
                    );
                    push_resolved_widget_output(
                        &mut self.collector,
                        entry.key ^ 0x4142_5458_0003,
                        dd_text_out,
                        &mut self.icon_atlas,
                        &mut text_ctx,
                        raster_scale,
                        self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                    );
                }
            }
        }

        // 搜索区：施加独立 GPU 裁剪作用域，区分主文本与次级占位色字形，并绘制搜索态光标/选区/IME
        if let Some(sr) = layout.search_rect {
            if !layout.search_collapsed {
                let mut search_primary_glyphs = Vec::new();
                let mut search_placeholder_glyphs = Vec::new();
                let mut search_visual =
                    unbound_widgets::AddressBarTextVisual::default().search_visual;
                let search_text = bar_state.search_core.text();
                let is_placeholder = search_text.is_empty();
                let display = if is_placeholder {
                    desc.search_placeholder.as_str()
                } else {
                    search_text
                };
                let show_clear = !state.disabled && !is_placeholder;
                let search_text_rect = layout.search_text_rect(show_clear).unwrap_or_else(|| {
                    Rect::new(sr.origin.x + 8.0, sr.origin.y, 0.0, sr.size.y.max(0.0))
                });
                let search_w = search_text_rect.size.x;
                if search_w > 0.0 && !display.is_empty() {
                    if bar_state.search_focused && !is_placeholder {
                        // 搜索聚焦输入态保留未省略原文并按 `scroll_x` 平移，避免与光标/选区错位。
                        let scroll_x = bar_state.search_core.scroll_x();
                        let scrolled_search_rect = Rect::new(
                            search_text_rect.origin.x - scroll_x,
                            search_text_rect.origin.y,
                            search_text_rect.size.x + scroll_x.max(0.0),
                            search_text_rect.size.y,
                        );
                        search_primary_glyphs.extend(text_ctx.shape_line(
                            search_text,
                            scrolled_search_rect,
                            unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                            400,
                            unbound_widgets::AlignX::Left,
                            unbound_widgets::AlignY::Middle,
                        ));
                    } else {
                        let elided = unbound_widgets::elide_text_with_measure(
                            display,
                            search_w,
                            unbound_widgets::ElideMode::End,
                            |candidate| {
                                text_ctx
                                    .measure_line(
                                        candidate,
                                        unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                        400,
                                    )
                                    .x
                            },
                        );
                        if !elided.display.is_empty() {
                            let shaped = text_ctx.shape_line(
                                &elided.display,
                                search_text_rect,
                                unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                400,
                                unbound_widgets::AlignX::Left,
                                unbound_widgets::AlignY::Middle,
                            );
                            if is_placeholder {
                                search_placeholder_glyphs.extend(shaped);
                            } else {
                                search_primary_glyphs.extend(shaped);
                            }
                        }
                    }
                }
                if bar_state.search_focused {
                    search_visual = unbound_widgets::compute_text_edit_visual_with_blink(
                        &bar_state.search_core,
                        search_text_rect,
                        !state.disabled,
                        search_blink_visible,
                        |candidate| {
                            text_ctx
                                .measure_line(
                                    candidate,
                                    unbound_widgets::ADDRESS_BAR_FONT_SIZE,
                                    400,
                                )
                                .x
                        },
                    );
                }
                let search_clip =
                    GpuClipNode::from_aabb([sr.min().x, sr.min().y, sr.max().x, sr.max().y]);
                self.collector.push_clip(search_clip, sr);
                let search_text_out = unbound_widgets::emit_address_bar_text_layer(
                    &search_primary_glyphs,
                    &search_placeholder_glyphs,
                    &search_visual,
                    bar_state.search_focused,
                    bar_state.search_core.preedit().is_some(),
                    state.disabled,
                    desc.z,
                );
                push_resolved_widget_output(
                    &mut self.collector,
                    entry.key ^ 0x4142_5458_0002,
                    search_text_out,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
                self.collector.pop_clip();
            }
        }
    }
}
