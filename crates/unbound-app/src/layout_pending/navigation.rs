//! 虚拟树形视图、可调宽表头与停靠面板树的延迟发射逻辑。

use super::EmitCtx;
use crate::AppRuntime;
use crate::Application;
use crate::PendingWidget;
use crate::TreeViewScrollSync;
use crate::WidgetSpec;
use crate::mix_key;
use crate::push_resolved_widget_output;
use crate::push_resolved_widget_output_with_owner;
use crate::resolve_widget_icon;
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuClipNode;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_widgets::ControlState;
use unbound_widgets::WidgetOutput;

impl<A: Application> AppRuntime<A> {
    /// 发射虚拟树形视图及其可见行与内置滚动条。
    #[inline(never)]
    pub(super) fn emit_tree_view(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::TreeView(spec) = &entry.spec else {
            return;
        };
        let crate::TreeViewSpec {
            desc,
            scroll_y,
            content_height,
            hovered_row,
            rows,
        } = spec.as_ref();
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut desc = desc.clone();
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        desc.z = entry.z_base.saturating_add(desc.z);
        let tokens = if desc.navigation_pane {
            unbound_widgets::TreeViewTokens::navigation_pane()
        } else {
            unbound_widgets::TreeViewTokens::standard()
        };
        let mut bg = if state.disabled {
            unbound_widgets::emit_tree_background(&desc, tokens)
        } else {
            unbound_widgets::emit_tree_background_with_hit(entry.key, &desc, tokens)
        };
        if bg.a11y.is_none() {
            bg.a11y = Some(A11yNode::new(Role::Tree, "TreeView", desc.rect));
        }
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            bg,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );

        // 基于最终布局视口钳制有效滚动偏移，并反向对齐运行时 `ScrollState` 与同步水位，
        // 确保程序化滚动与后续滚轮增量从同一基线衔接，同时建立严格对齐视口边界的 GPU 裁剪作用域。
        let scroll_desc = unbound_widgets::ScrollViewDesc::new(
            desc.rect,
            Vec2::new(desc.rect.width(), *content_height),
        );
        let effective_scroll_y = scroll_desc.clamp_offset(Vec2::new(0.0, *scroll_y)).y;
        {
            let mut store = self.widget_state.borrow_mut();
            let scroll_state = store.use_state_or_init::<unbound_widgets::ScrollState>(
                entry.key,
                unbound_widgets::ScrollState::new,
            );
            if (scroll_state.offset().y - effective_scroll_y).abs() > 0.01 {
                scroll_state.jump_to(&scroll_desc, Vec2::new(0.0, effective_scroll_y));
            }
            store
                .use_state::<TreeViewScrollSync>(entry.key)
                .last_wheel_y = effective_scroll_y;
        }
        let clip_node = GpuClipNode::from_aabb([
            desc.rect.min().x,
            desc.rect.min().y,
            desc.rect.max().x,
            desc.rect.max().y,
        ]);
        self.collector.push_scroll_clip(clip_node, desc.rect);

        let font_size = unbound_widgets::TREE_FONT_SIZE;
        let mut any_row_hovered = false;
        for snap in rows {
            // 基于布局求解后的最终 `desc.rect` 与独立分区分隔行偏移重算每行世界坐标。
            let row_y = desc.rect.origin.y + snap.y_offset - effective_scroll_y;
            let row_rect = Rect::new(desc.rect.origin.x, row_y, desc.rect.size.x, desc.row_height);
            if row_rect.max().y < desc.rect.origin.y || row_rect.origin.y > desc.rect.max().y {
                continue;
            }
            let row = unbound_widgets::TreeViewRow {
                row: snap.row,
                item: snap.item,
                rect: row_rect,
            };
            if snap.divider_before {
                let divider_out = unbound_widgets::emit_tree_row_divider(&desc, &row, tokens);
                push_resolved_widget_output(
                    &mut self.collector,
                    row.row.id ^ 0x5452_4545_0002,
                    divider_out,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            }
            // 将 `WidgetIcon::ExternalTexture(handle_raw)` 统一桥接至 `AssetHub` 已上传的外部纹理 GPU 槽位；
            // 若句柄尚未驻留则退化为 `WidgetIcon::None`，避免绑定无效纹理槽。
            let resolved_icon = resolve_widget_icon(&self.asset_hub, snap.icon.clone());
            let has_icon = !matches!(resolved_icon, unbound_widgets::TreeRowIcon::None);
            let raw_label = snap
                .label
                .clone()
                .unwrap_or_else(|| format!("Node {}", row.row.id));
            let label_x = unbound_widgets::tree_row_label_x(&desc, row.row.depth, has_icon);
            let avail_width = unbound_widgets::tree_row_label_max_width(
                &desc,
                row.row.depth,
                has_icon,
                snap.options.trailing_icon.is_some(),
            );
            let elided = unbound_widgets::elide_text_with_measure(
                &raw_label,
                avail_width,
                unbound_widgets::ElideMode::End,
                |candidate| text_ctx.measure_line(candidate, font_size, 400).x,
            );
            let label_rect = Rect::new(label_x, row.rect.origin.y, avail_width, row.rect.height());
            let label = if avail_width > 0.0 && !elided.display.is_empty() {
                text_ctx.shape_line(
                    &elided.display,
                    label_rect,
                    font_size,
                    400,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                )
            } else {
                Vec::new()
            };
            let toggle_key = unbound_widgets::tree_toggle_node(row.row.id);
            // 单行悬停与按压态：将展开箭头子热区 `tree_toggle_node(row.row.id)` 归属到所属行，
            // 避免鼠标移入展开箭头时整行高亮闪烁消失，同时兼容业务层手动设置的 `hovered_row`。
            let is_row_hovered = self.ctx.hovered == Some(row.row.id)
                || self.ctx.hovered == Some(toggle_key)
                || *hovered_row == Some(row.row.id);
            if is_row_hovered {
                any_row_hovered = true;
            }
            let is_row_pressed =
                self.ctx.pressed == Some(row.row.id) || self.ctx.pressed == Some(toggle_key);
            let row_phase = if is_row_pressed {
                unbound_widgets::PointerPhase::Pressed
            } else if is_row_hovered {
                unbound_widgets::PointerPhase::Hovered
            } else {
                unbound_widgets::PointerPhase::Idle
            };
            let row_focus = self.ctx.focus_visual(row.row.id);
            let row_state = ControlState {
                phase: row_phase,
                focused: row_focus.focused,
                focus_visible: row_focus.show_focus_ring,
                disabled: state.disabled,
                selected: snap.selected,
            };
            let mut row_out = unbound_widgets::emit_tree_row_with_options(
                &desc,
                &row,
                resolved_icon,
                snap.options
                    .clone()
                    .with_context_target(snap.context_target),
                snap.selected,
                row_state,
                &label,
                tokens,
            );
            if let Some(a11y) = row_out.a11y.as_mut() {
                a11y.label = raw_label;
            }
            push_resolved_widget_output_with_owner(
                &mut self.collector,
                row.row.id,
                entry.key,
                row_out,
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
        self.collector.pop_clip();

        // 内容高度超过视口时注册滚轮区域并复用持久化 `ScrollState` 按需显隐右侧细滚动条。
        if *content_height > desc.rect.height() && desc.rect.height() > 0.0 {
            self.scroll_areas.push(
                unbound_widgets::ScrollableArea::vertical(
                    entry.key,
                    desc.rect,
                    *content_height,
                    unbound_widgets::ScrollPersistence::Ephemeral,
                )
                .with_z(desc.z.saturating_add(5))
                .with_synthesize_scrollbar(false),
            );
            let mut sb_desc = scroll_desc;
            sb_desc.axis = unbound_widgets::ScrollAxis::Vertical;
            sb_desc.z = desc.z.saturating_add(5);
            let v_thumb = unbound_widgets::scrollbar_thumb_node(
                entry.key,
                unbound_widgets::ScrollbarAxis::Vertical,
            );
            let v_track = unbound_widgets::scrollbar_track_node(
                entry.key,
                unbound_widgets::ScrollbarAxis::Vertical,
            );
            let pointer_on_tree_bar = sb_desc
                .scrollbar_desc(Vec2::ZERO, unbound_widgets::ScrollbarAxis::Vertical)
                .track_rect()
                .contains_point(self.ctx.pointer);
            let tree_bar_pressed =
                self.ctx.pressed == Some(v_thumb) || self.ctx.pressed == Some(v_track);
            let tree_hovered = any_row_hovered
                || self.ctx.hovered == Some(entry.key)
                || self.ctx.hovered == Some(v_thumb)
                || self.ctx.hovered == Some(v_track)
                || pointer_on_tree_bar
                || tree_bar_pressed;
            let sb_state = {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                    entry.key,
                    unbound_widgets::ScrollState::new,
                );
                if tree_hovered || st.is_animating() || st.dragging().is_some() {
                    st.reveal_scrollbar();
                }
                st.clone()
            };
            let sb_control = ControlState {
                phase: if tree_bar_pressed || sb_state.dragging().is_some() {
                    unbound_widgets::PointerPhase::Pressed
                } else if tree_hovered {
                    unbound_widgets::PointerPhase::Hovered
                } else {
                    unbound_widgets::PointerPhase::Idle
                },
                focused: state.focused,
                focus_visible: state.focus_visible,
                disabled: state.disabled,
                selected: state.selected,
            };
            let sb_out =
                unbound_widgets::emit_scroll_view(entry.key, &sb_desc, &sb_state, sb_control);
            sb_out.push_into_with_owner(
                &mut self.collector,
                entry.key ^ 0x5452_4545_0003,
                entry.key,
            );
        }
    }

    /// 发射可拖拽调宽与列尾过滤表头控件。
    #[inline(never)]
    pub(super) fn emit_column_header_bar(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::ColumnHeaderBar(spec) = &entry.spec else {
            return;
        };
        let crate::ColumnHeaderBarSpec {
            desc,
            state: header_state,
        } = spec.as_ref();
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut desc = desc.clone();
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        if desc.scroll_x == 0.0 && header_state.scroll_x > 0.0 {
            desc.scroll_x = header_state.scroll_x;
        }
        desc.z = entry.z_base.saturating_add(desc.z);

        let resolve_sub_hit =
            |target: Option<u64>| -> Option<unbound_widgets::ColumnHeaderHitKind> {
                let key = target?;
                use unbound_widgets::{ColumnHeaderHitKind, column_header_sub_node};
                for idx in 0..desc.columns.len() {
                    for kind in [
                        ColumnHeaderHitKind::ResizeHandle(idx),
                        ColumnHeaderHitKind::FilterButton(idx),
                        ColumnHeaderHitKind::Column(idx),
                    ] {
                        if column_header_sub_node(entry.key, kind) == key {
                            return Some(kind);
                        }
                    }
                }
                None
            };

        let mut effective_state = header_state.clone();
        if effective_state.hovered_hit.is_none() {
            effective_state.hovered_hit = resolve_sub_hit(self.ctx.hovered);
        }
        if effective_state.pressed_hit.is_none() {
            effective_state.pressed_hit = resolve_sub_hit(self.ctx.pressed);
        }

        let layout = unbound_widgets::compute_column_header_layout(&desc);
        let bar_clip = GpuClipNode::from_aabb([
            desc.rect.min().x,
            desc.rect.min().y,
            desc.rect.max().x,
            desc.rect.max().y,
        ]);
        self.collector.push_clip(bar_clip, desc.rect);

        let chrome_out = unbound_widgets::emit_column_header_bar_chrome(
            entry.key,
            &desc,
            &effective_state,
            state,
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

        let mut header_glyphs = Vec::new();
        for cell in &layout.cells {
            if let Some(col) = desc.columns.get(cell.index) {
                let avail_w = cell.label_rect.width().max(0.0);
                if avail_w > 0.0 && !col.title.is_empty() {
                    let elided = unbound_widgets::elide_text_with_measure(
                        &col.title,
                        avail_w,
                        unbound_widgets::ElideMode::End,
                        |candidate| text_ctx.measure_line(candidate, desc.font_size, 400).x,
                    );
                    if !elided.display.is_empty() {
                        let align_x = match col.align {
                            unbound_widgets::ColumnHeaderAlign::Left => {
                                unbound_widgets::AlignX::Left
                            }
                            unbound_widgets::ColumnHeaderAlign::Center => {
                                unbound_widgets::AlignX::Center
                            }
                            unbound_widgets::ColumnHeaderAlign::Right => {
                                unbound_widgets::AlignX::Right
                            }
                        };
                        header_glyphs.extend(text_ctx.shape_line(
                            &elided.display,
                            cell.label_rect,
                            desc.font_size,
                            400,
                            align_x,
                            unbound_widgets::AlignY::Middle,
                        ));
                    }
                }
            }
        }
        let text_out = unbound_widgets::emit_column_header_bar_text_layer(
            &header_glyphs,
            state.disabled,
            desc.z,
        );
        push_resolved_widget_output_with_owner(
            &mut self.collector,
            entry.key ^ 0x4348_5458_0001,
            entry.key,
            text_out,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        self.collector.pop_clip();
    }

    /// 发射停靠面板树及其标签栏与拖拽预览。
    #[inline(never)]
    pub(super) fn emit_dock(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Dock { state: dock_state } = &entry.spec else {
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
            caret_blink_visible: true,
        };
        let dock_rect = if rect.width() > 0.0 && rect.height() > 0.0 {
            rect
        } else {
            Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y)
        };
        let tokens = unbound_widgets::DockTokens::standard();
        let z = entry.z_base.saturating_add(300);
        let panes = dock_state.tree.layout(dock_rect);
        let mut root_a11y_pushed = false;
        for pane in &panes {
            let mut pane_out = unbound_widgets::emit_dock_pane(pane, tokens, z);
            if !root_a11y_pushed {
                pane_out.a11y = Some(A11yNode::new(Role::Region, "Dock", dock_rect));
                root_a11y_pushed = true;
            }
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                pane_out,
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
            let tab_count = pane.tabs.len().max(1);
            let tab_w = (pane.tab_bar().width() / tab_count as f32).clamp(64.0, 180.0);
            for (idx, tab) in pane.tabs.iter().enumerate() {
                let tab_rect = pane.tab_rect(idx, tab_w);
                let quads = text_ctx.shape_line(
                    &tab.title,
                    tab_rect,
                    unbound_theme::typography::font_size::BODY,
                    500,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                );
                let tab_out = unbound_widgets::emit_dock_tab(
                    pane,
                    idx,
                    tab_w,
                    state,
                    &quads,
                    tokens,
                    z.saturating_add(2),
                );
                push_resolved_widget_output_with_owner(
                    &mut self.collector,
                    tab.id,
                    entry.key,
                    tab_out,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            }
        }
        if !root_a11y_pushed {
            let out = WidgetOutput {
                a11y: Some(A11yNode::new(Role::Region, "Dock", dock_rect)),
                ..WidgetOutput::default()
            };
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                out,
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
        if let Some(hover) = dock_state.hover {
            let preview = unbound_widgets::emit_dock_preview(hover, tokens, z.saturating_add(20));
            push_resolved_widget_output_with_owner(
                &mut self.collector,
                mix_key(entry.key, 0x444F_434B),
                entry.key,
                preview,
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
    }
}
