//! 虚拟树形视图、可调宽表头与停靠面板树的延迟发射逻辑。

use super::EmitCtx;
use super::ZResolver;
use crate::AppRuntime;
use crate::Application;
use crate::DagTableScrollSync;
use crate::PendingWidget;
use crate::TextOverflow;
use crate::TreeViewScrollSync;
use crate::WidgetSpec;
use crate::push_resolved_widget_output;
use crate::push_resolved_widget_output_with_owner;
use crate::resolve_widget_icon;
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuClipNode;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_widgets::ControlState;

/// 树形行标签塑形参数（收拢图标占位、水平滚动偏移与字号，避免参数列表过长）。
#[derive(Clone, Copy)]
struct TreeRowLabelShapeParams {
    has_icon: bool,
    has_trailing_icon: bool,
    scroll_x: f32,
    font_size: f32,
}

/// 树形行标签塑形结果（携带字形列表与是否发生截断/视口裁剪标记）。
struct ShapedTreeRowLabel {
    glyphs: Vec<unbound_text::GlyphQuad>,
    truncated: bool,
}

/// 计算并塑形树形行标签文本（供常规可见行与折叠快照行共享，消除重复截断与排版逻辑）。
///
/// - 当 `desc.horizontal_scroll` 开启时，按完整文本真实测量宽度塑形并应用 `scroll_x` 水平偏移，
///   彻底消除深层级节点因容器剩余宽度归零导致的空字形消失；当文本左右边界超出可视视口时标记 `truncated = true`。
/// - 当 `desc.horizontal_scroll` 关闭时，严格维持既有按容器可用宽度省略号截断行为。
fn shape_tree_row_label(
    desc: &unbound_widgets::TreeViewDesc,
    row: &unbound_widgets::TreeViewRow,
    raw_label: &str,
    params: TreeRowLabelShapeParams,
    text_ctx: &mut unbound_widgets::TextCtx<'_>,
) -> ShapedTreeRowLabel {
    if desc.horizontal_scroll {
        if raw_label.is_empty() {
            return ShapedTreeRowLabel {
                glyphs: Vec::new(),
                truncated: false,
            };
        }
        let label_x = unbound_widgets::tree_row_label_x_with_scroll(
            desc,
            row.row.depth,
            params.has_icon,
            params.scroll_x,
        );
        let measured_width = text_ctx
            .measure_line(raw_label, params.font_size, 400)
            .x
            .max(0.0);
        let label_rect = Rect::new(
            label_x,
            row.rect.origin.y,
            measured_width.max(1.0),
            row.rect.height(),
        );
        let glyphs = text_ctx.shape_line(
            raw_label,
            label_rect,
            params.font_size,
            400,
            unbound_widgets::AlignX::Left,
            unbound_widgets::AlignY::Middle,
        );
        let truncated = label_x < desc.rect.origin.x - 0.5
            || label_x + measured_width > desc.rect.max().x + 0.5;
        return ShapedTreeRowLabel { glyphs, truncated };
    }

    let label_x = unbound_widgets::tree_row_label_x(desc, row.row.depth, params.has_icon);
    let avail_width = unbound_widgets::tree_row_label_max_width(
        desc,
        row.row.depth,
        params.has_icon,
        params.has_trailing_icon,
    );
    let elided = unbound_widgets::elide_text_with_measure(
        raw_label,
        avail_width,
        unbound_widgets::ElideMode::End,
        |candidate| text_ctx.measure_line(candidate, params.font_size, 400).x,
    );
    let label_rect = Rect::new(label_x, row.rect.origin.y, avail_width, row.rect.height());
    let glyphs = if avail_width > 0.0 && !elided.display.is_empty() {
        text_ctx.shape_line(
            &elided.display,
            label_rect,
            params.font_size,
            400,
            unbound_widgets::AlignX::Left,
            unbound_widgets::AlignY::Middle,
        )
    } else {
        Vec::new()
    };
    ShapedTreeRowLabel {
        glyphs,
        truncated: elided.was_elided,
    }
}

impl<A: Application> AppRuntime<A> {
    /// 发射虚拟树形视图及其可见行与内置滚动条。
    #[inline(never)]
    pub(super) fn emit_tree_view(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::TreeView(spec) = &entry.spec else {
            return;
        };
        let crate::TreeViewSpec {
            desc,
            scroll_x,
            scroll_y,
            content_width,
            content_height,
            hovered_row,
            rows,
            collapsing_rows,
            skeleton_rows,
            has_active_subtree_transitions,
            subtree_transition_settle_revision,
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
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 5);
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
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );

        // 基于最终布局视口钳制有效二维滚动偏移，并反向对齐运行时 `ScrollState` 与同步水位，
        // 确保程序化滚动与后续滚轮增量从同一基线衔接，同时建立严格对齐视口边界的 GPU 裁剪作用域。
        let effective_content_width = if desc.horizontal_scroll {
            content_width.max(desc.rect.width())
        } else {
            desc.rect.width()
        };
        let mut scroll_desc = unbound_widgets::ScrollViewDesc::new(
            desc.rect,
            Vec2::new(effective_content_width, *content_height),
        );
        if desc.horizontal_scroll {
            scroll_desc.axis = unbound_widgets::ScrollAxis::Both;
        }
        let requested_scroll = Vec2::new(
            if desc.horizontal_scroll {
                *scroll_x
            } else {
                0.0
            },
            *scroll_y,
        );
        let effective_scroll = scroll_desc.clamp_offset(requested_scroll);
        let effective_scroll_x = if desc.horizontal_scroll {
            effective_scroll.x
        } else {
            0.0
        };
        let effective_scroll_y = effective_scroll.y;
        {
            let mut store = self.widget_state.borrow_mut();
            let scroll_state = store.use_state_or_init::<unbound_widgets::ScrollState>(
                entry.key,
                unbound_widgets::ScrollState::new,
            );
            let cur = scroll_state.offset();
            if (cur.x - effective_scroll_x).abs() > 0.01
                || (cur.y - effective_scroll_y).abs() > 0.01
            {
                scroll_state.jump_to(
                    &scroll_desc,
                    Vec2::new(effective_scroll_x, effective_scroll_y),
                );
            }
            let sync = store.use_state::<TreeViewScrollSync>(entry.key);
            sync.last_wheel_x = effective_scroll_x;
            sync.last_wheel_y = effective_scroll_y;
        }
        let clip_node = GpuClipNode::from_aabb([
            desc.rect.min().x,
            desc.rect.min().y,
            desc.rect.max().x,
            desc.rect.max().y,
        ]);
        self.collector.push_scroll_clip(clip_node, desc.rect);

        // 接入声明式 FLIP 布局过渡：以稳定节点键 `row.row.id` 对账树行位置并自动抑制滚动帧。
        let tree_scope_origin =
            desc.rect.origin - Vec2::new(effective_scroll_x, effective_scroll_y);
        let tree_lt_items: Vec<unbound_anim::LayoutItemSnapshot> = rows
            .iter()
            .map(|snap| {
                let row_y = desc.rect.origin.y + snap.y_offset - effective_scroll_y;
                let visible =
                    row_y + desc.row_height >= desc.rect.origin.y && row_y <= desc.rect.max().y;
                let local_rect = Rect::new(0.0, snap.y_offset, desc.rect.size.x, desc.row_height);
                let key = unbound_widgets::layout_transition::stable_layout_item_key_u64(
                    "tree_view",
                    snap.row.id,
                );
                unbound_anim::LayoutItemSnapshot::new(key, local_rect, visible)
            })
            .collect();
        // 当原生稀疏子树过渡（`SubtreeTransition`）处于活跃期或刚收敛落位时，
        // 向 FLIP 注入显式抑制信号令其 0ms 对齐基线，彻底消除双动画叠画与兄弟行逐帧重排滞后；
        // 非子树过渡场景（如关闭 `Movement` 瞬切或筛选/重排）仍由 FLIP 按 ADR-0129 契约接管。
        let subtree_suppression = unbound_widgets::layout_transition::ReorderSuppressionSignal::new(
            *has_active_subtree_transitions || !collapsing_rows.is_empty(),
            *subtree_transition_settle_revision,
        );
        let tree_lt_snapshot = unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot {
            viewport_rect: desc.rect,
            scroll_offset: Vec2::new(effective_scroll_x, effective_scroll_y),
            axis: unbound_anim::LayoutTransitionAxis::Vertical,
            items: tree_lt_items,
            suppression: subtree_suppression,
        };
        self.layout_transitions.reconcile_widget_snapshot(
            entry.key,
            &tree_lt_snapshot,
            self.ctx.viewport,
            self.ctx.motion_policy,
        );
        let tree_capture_ghosts = self.layout_transitions.should_capture_ghosts(entry.key);

        let font_size = unbound_widgets::TREE_FONT_SIZE;
        let mut any_row_hovered = false;
        let mut truncated_row_labels = rustc_hash::FxHashSet::default();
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
                    &mut self.icon_motions,
                    self.ctx.motion_policy,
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
            let shaped_label = shape_tree_row_label(
                &desc,
                &row,
                &raw_label,
                TreeRowLabelShapeParams {
                    has_icon,
                    has_trailing_icon: snap.options.trailing_icon.is_some(),
                    scroll_x: effective_scroll_x,
                    font_size,
                },
                &mut text_ctx,
            );
            if shaped_label.truncated {
                truncated_row_labels.insert(row.row.id);
            }
            let label = shaped_label.glyphs;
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
            let row_clip = snap.clip_content_y_range.map(|(min_y, max_y)| {
                Rect::new(
                    desc.rect.origin.x,
                    desc.rect.origin.y + min_y - effective_scroll_y,
                    desc.rect.size.x,
                    (max_y - min_y).max(0.0),
                )
            });
            let mut row_out = unbound_widgets::emit_tree_row_with_options(
                &desc,
                &row,
                resolved_icon,
                snap.options
                    .clone()
                    .with_scroll_x(effective_scroll_x)
                    .with_context_target(snap.context_target)
                    .with_clip_rect(row_clip),
                snap.selected,
                row_state,
                &label,
                tokens,
            );
            if let Some(a11y) = row_out.a11y.as_mut() {
                a11y.label = raw_label;
            }
            let row_lt_key = unbound_widgets::layout_transition::stable_layout_item_key_u64(
                "tree_view",
                row.row.id,
            );
            let mut row_pushed_tx = false;
            let mut row_pushed_op = false;
            let mut row_op_val = 1.0_f32;
            if let Some(tr) = self
                .layout_transitions
                .item_transform(entry.key, row_lt_key)
            {
                if !tr.is_spatial_identity() {
                    let affine = tr.to_affine_around_rect(row.rect);
                    self.collector
                        .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
                    row_pushed_tx = true;
                }
                if (tr.opacity - 1.0).abs() > 1e-4 {
                    self.collector.push_opacity(tr.opacity);
                    row_pushed_op = true;
                    row_op_val = tr.opacity;
                }
            }
            let row_prims_start = self.collector.primitives.len();
            push_resolved_widget_output_with_owner(
                &mut self.collector,
                row.row.id,
                entry.key,
                row_out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
            if row_pushed_op {
                self.collector.pop_opacity();
            }
            if row_pushed_tx {
                self.collector.pop_transform();
            }
            if tree_capture_ghosts && self.collector.primitives.len() > row_prims_start {
                let prim_slice = &self.collector.primitives[row_prims_start..];
                self.layout_transitions.capture_item_snapshot(
                    entry.key,
                    row_lt_key,
                    tree_scope_origin,
                    row.rect,
                    prim_slice,
                    &[],
                    row_op_val,
                );
            }
        }
        {
            let mut store = self.widget_state.borrow_mut();
            store
                .use_state::<TreeViewScrollSync>(entry.key)
                .truncated_row_labels = truncated_row_labels;
        }
        self.layout_transitions.emit_exiting_ghosts(
            entry.key,
            tree_scope_origin,
            &mut self.collector,
        );

        // 发射折叠过渡期的视口封顶快照行（非交互纯视觉收敛）。
        for snap in collapsing_rows {
            let row_y = desc.rect.origin.y + snap.y_offset - effective_scroll_y;
            let row_rect = Rect::new(desc.rect.origin.x, row_y, desc.rect.size.x, desc.row_height);
            if row_rect.max().y < desc.rect.origin.y || row_rect.origin.y > desc.rect.max().y {
                continue;
            }
            let row = unbound_widgets::TreeViewRow {
                row: snap.row,
                item: 0,
                rect: row_rect,
            };
            let resolved_icon = resolve_widget_icon(&self.asset_hub, snap.icon.clone());
            let has_icon = !matches!(resolved_icon, unbound_widgets::TreeRowIcon::None);
            // 折叠动画期严禁回退 `format!("Node {}", row.row.id)` 裸露 64 位内部哈希 ID；
            // 优先消费快照固化的标签文本，若快照确无标签则安全省略为空文本。
            let label = match snap.label.as_deref() {
                Some(raw_label) if !raw_label.is_empty() => {
                    shape_tree_row_label(
                        &desc,
                        &row,
                        raw_label,
                        TreeRowLabelShapeParams {
                            has_icon,
                            has_trailing_icon: snap.options.trailing_icon.is_some(),
                            scroll_x: effective_scroll_x,
                            font_size,
                        },
                        &mut text_ctx,
                    )
                    .glyphs
                }
                _ => Vec::new(),
            };
            let clip_rect = Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y + snap.clip_content_y_range.0 - effective_scroll_y,
                desc.rect.size.x,
                (snap.clip_content_y_range.1 - snap.clip_content_y_range.0).max(0.0),
            );
            let mut row_out = unbound_widgets::emit_tree_row_with_options(
                &desc,
                &row,
                resolved_icon,
                snap.options
                    .clone()
                    .with_scroll_x(effective_scroll_x)
                    .with_clip_rect(Some(clip_rect)),
                false,
                ControlState::default(),
                &label,
                tokens,
            );
            row_out.hit = None;
            row_out.sub_hits.clear();
            row_out.a11y = None;
            push_resolved_widget_output(
                &mut self.collector,
                row.row.id ^ 0x5452_4545_0003,
                row_out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }

        // 发射慢加载节点虚拟注入的 3 行等高骨架行（复用全局同相 shimmer_phase 与三层正交 MotionPolicy）。
        let motion_policy = self.ctx.motion_policy;
        let shared_shimmer = Some(self.shimmer_phase);
        for sk in skeleton_rows {
            let row_y = desc.rect.origin.y + sk.y_offset - effective_scroll_y;
            let row_rect = Rect::new(desc.rect.origin.x, row_y, desc.rect.size.x, desc.row_height);
            if row_rect.max().y < desc.rect.origin.y || row_rect.origin.y > desc.rect.max().y {
                continue;
            }
            let sk_out = unbound_widgets::emit_tree_skeleton_row(
                &desc,
                row_rect,
                sk.depth,
                sk.width_ratio,
                sk.opacity,
                shared_shimmer,
                &sk.skeleton_state,
                motion_policy,
            );
            let sk_key = sk.parent_id ^ (0x5452_4545_1000u64 + sk.index as u64);
            push_resolved_widget_output(
                &mut self.collector,
                sk_key,
                sk_out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
        self.collector.pop_clip();

        // 内容高度或（启用水平滚动时的）内容宽度超过视口时注册滚动区域并按需显隐叠加细滚动条；
        // 未开启 `horizontal_scroll` 时严格保持单轴纵向行为零回归，且显式声明 `ScrollPersistence::Ephemeral`（ADR-0062）。
        let has_v_overflow = *content_height > desc.rect.height() && desc.rect.height() > 0.0;
        let has_h_overflow =
            desc.horizontal_scroll && *content_width > desc.rect.width() && desc.rect.width() > 0.0;
        if has_v_overflow || has_h_overflow {
            let area = if has_h_overflow {
                unbound_widgets::ScrollableArea::both(
                    entry.key,
                    desc.rect,
                    Vec2::new(effective_content_width, *content_height),
                    unbound_widgets::ScrollPersistence::Ephemeral,
                )
            } else {
                unbound_widgets::ScrollableArea::vertical(
                    entry.key,
                    desc.rect,
                    *content_height,
                    unbound_widgets::ScrollPersistence::Ephemeral,
                )
            };
            self.scroll_areas.push(
                area.with_z(desc.z.saturating_add(5))
                    .with_synthesize_scrollbar(false),
            );
            let mut sb_desc = scroll_desc;
            sb_desc.axis = if has_h_overflow {
                unbound_widgets::ScrollAxis::Both
            } else {
                unbound_widgets::ScrollAxis::Vertical
            };
            sb_desc.z = desc.z.saturating_add(5);
            let v_thumb = unbound_widgets::scrollbar_thumb_node(
                entry.key,
                unbound_widgets::ScrollbarAxis::Vertical,
            );
            let v_track = unbound_widgets::scrollbar_track_node(
                entry.key,
                unbound_widgets::ScrollbarAxis::Vertical,
            );
            let h_thumb = unbound_widgets::scrollbar_thumb_node(
                entry.key,
                unbound_widgets::ScrollbarAxis::Horizontal,
            );
            let h_track = unbound_widgets::scrollbar_track_node(
                entry.key,
                unbound_widgets::ScrollbarAxis::Horizontal,
            );
            let v_bar_desc = sb_desc.scrollbar_desc(
                Vec2::new(effective_scroll_x, effective_scroll_y),
                unbound_widgets::ScrollbarAxis::Vertical,
            );
            let h_bar_desc = sb_desc.scrollbar_desc(
                Vec2::new(effective_scroll_x, effective_scroll_y),
                unbound_widgets::ScrollbarAxis::Horizontal,
            );
            let pointer_on_v_bar = v_bar_desc.is_overflowing()
                && v_bar_desc.track_rect().contains_point(self.ctx.pointer);
            let pointer_on_h_bar = has_h_overflow
                && h_bar_desc.is_overflowing()
                && h_bar_desc.track_rect().contains_point(self.ctx.pointer);
            let tree_bar_pressed = self.ctx.pressed == Some(v_thumb)
                || self.ctx.pressed == Some(v_track)
                || (has_h_overflow
                    && (self.ctx.pressed == Some(h_thumb) || self.ctx.pressed == Some(h_track)));
            // 仅当指针命中溢出滚动条的轨道或滑块时进入滚动条悬停展开态；
            // 树行与树视口背景悬停仅唤醒 2px 细指示条，不触发轨道胶囊与粗滑块展开。
            let tree_bar_hovered = self.ctx.hovered == Some(v_thumb)
                || self.ctx.hovered == Some(v_track)
                || pointer_on_v_bar
                || (has_h_overflow
                    && (self.ctx.hovered == Some(h_thumb)
                        || self.ctx.hovered == Some(h_track)
                        || pointer_on_h_bar));
            let tree_area_hovered = any_row_hovered
                || self.ctx.hovered == Some(entry.key)
                || tree_bar_hovered
                || tree_bar_pressed;
            let sb_state = {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                    entry.key,
                    unbound_widgets::ScrollState::new,
                );
                if tree_area_hovered || st.is_animating() || st.dragging().is_some() {
                    st.reveal_scrollbar();
                }
                st.clone()
            };
            let sb_control = ControlState {
                phase: if tree_bar_pressed || sb_state.dragging().is_some() {
                    unbound_widgets::PointerPhase::Pressed
                } else if tree_bar_hovered {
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
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 5);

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
        let chb_lt_snapshot = desc.layout_transition_snapshot(Some(&effective_state));
        self.layout_transitions.reconcile_widget_snapshot(
            entry.key,
            &chb_lt_snapshot,
            self.ctx.viewport,
            self.ctx.motion_policy,
        );
        self.collector.push_clip(bar_clip, desc.rect);
        let chb_prims_start = self.collector.primitives.len();
        let chb_base_tx = self.collector.active_transform_index();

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
            &mut self.icon_motions,
            self.ctx.motion_policy,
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
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        self.layout_transitions
            .apply_widget_snapshot_transforms_and_ghosts(
                entry.key,
                &chb_lt_snapshot,
                chb_prims_start,
                chb_base_tx,
                &mut self.collector,
            );
        self.collector.pop_clip();
    }

    /// 发射单滚动宿主虚拟化 DAG 泳道表格（复用 `unbound_widgets::emit_dag_table`）。
    ///
    /// - 冻结第 0 列泳道列与右侧数据列共享单一 `ScrollState`（显式 `ScrollPersistence`）。
    /// - 文本列默认按 `TextOverflow::Ellipsis` 执行省略裁剪，并在行级 A11y `label` 中保留完整原文。
    /// - 可选行内徽标条（`DagTableRowInput::badges`）在无溢出时纯装饰穿透，不拦断父行 hover/点击。
    #[inline(never)]
    pub(super) fn emit_dag_table(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::DagTable(spec) = &entry.spec else {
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
        let mut desc = spec.desc.clone();
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        // `emit_dag_table` 内部子图元与拖拽手柄最高使用 `desc.z + 9`，预留 10 层余量。
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 10);
        let mut table_state = spec.state.clone();
        let _ = table_state.jump_to_offset_f64(&desc, spec.total_rows, table_state.scroll_y_f64());

        // 对齐运行时 `ScrollState` 与滚轮同步水位，保证滚轮与程序化滚动衔接一致。
        let body = desc.body_rect();
        let total_h = desc.virtual_list(spec.total_rows).total_height();
        let scroll_desc =
            unbound_widgets::ScrollViewDesc::new(body, Vec2::new(body.size.x, total_h));
        let effective_scroll_y = table_state.scroll_y_f64() as f32;
        {
            let mut store = self.widget_state.borrow_mut();
            let scroll_state = store.use_state_or_init::<unbound_widgets::ScrollState>(
                entry.key,
                unbound_widgets::ScrollState::new,
            );
            if (scroll_state.offset().y - effective_scroll_y).abs() > 0.01 {
                scroll_state.jump_to(&scroll_desc, Vec2::new(0.0, effective_scroll_y));
            }
            let sync = store.use_state::<DagTableScrollSync>(entry.key);
            sync.last_wheel_y = effective_scroll_y;
        }

        let font_scale = self.ctx.font_scale();
        let scaled_font_size = (spec.font_size * font_scale).max(1.0);
        let badge_font_size = (unbound_widgets::badge::BADGE_FONT_SIZE * font_scale).max(1.0);
        let lane_col_w = table_state.lane_column_width(&desc, spec.max_lanes);
        let header = desc.header_rect();
        let pad_x = spec.cell_padding_x.max(0.0);

        // 1. 塑形固定表头文字（第 0 列冻结泳道列 + 右侧数据列，默认省略防越界）。
        let mut header_glyphs = Vec::new();
        if !desc.lane_column_title.is_empty() && lane_col_w > pad_x * 2.0 {
            let lane_header_rect = Rect::new(
                header.origin.x + pad_x,
                header.origin.y,
                (lane_col_w - pad_x * 2.0).max(0.0),
                header.size.y,
            );
            header_glyphs.extend(text_ctx.shape_line_ellipsized(
                &desc.lane_column_title,
                lane_header_rect,
                scaled_font_size,
                600,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Middle,
            ));
        }
        let mut col_cursor_x = header.origin.x + lane_col_w;
        for col in &desc.data_columns {
            let text_w = (col.width - pad_x * 2.0).max(0.0);
            if text_w > 0.0 && !col.title.is_empty() {
                let col_header_rect =
                    Rect::new(col_cursor_x + pad_x, header.origin.y, text_w, header.size.y);
                let align_x = match col.align {
                    unbound_widgets::table::AlignX::Start => unbound_widgets::AlignX::Left,
                    unbound_widgets::table::AlignX::Center => unbound_widgets::AlignX::Center,
                    unbound_widgets::table::AlignX::End => unbound_widgets::AlignX::Right,
                };
                header_glyphs.extend(text_ctx.shape_line_ellipsized(
                    &col.title,
                    col_header_rect,
                    scaled_font_size,
                    600,
                    align_x,
                    unbound_widgets::AlignY::Middle,
                ));
            }
            col_cursor_x += col.width;
        }

        // 2. 塑形可见行单元格文本与可选嵌入式行内徽标条。
        let mut row_cell_glyphs: Vec<Vec<unbound_text::GlyphQuad>> =
            Vec::with_capacity(spec.rows.len());
        let mut row_badge_outputs: Vec<(u64, unbound_widgets::WidgetOutput)> = Vec::new();
        let mut row_a11y_labels: Vec<(u64, String)> = Vec::with_capacity(spec.rows.len());
        let mut table_rows = Vec::with_capacity(spec.rows.len());

        for row in &spec.rows {
            let row_rect = desc.row_rect(row.index, table_state.scroll_y_f64());
            let mut glyphs_buf = Vec::new();
            let visible = row_rect.max().y > body.origin.y && row_rect.origin.y < body.max().y;
            if visible {
                let weight = if row.emphasis.is_bold() { 600 } else { 400 };
                let row_key = unbound_widgets::dag_row_node(entry.key, row.index);
                for (col_idx, col) in desc.data_columns.iter().enumerate() {
                    let Some(cell_rect) = desc.data_cell_rect(
                        row.index,
                        col_idx,
                        table_state.scroll_y_f64(),
                        lane_col_w,
                    ) else {
                        continue;
                    };
                    let inner_w = (cell_rect.size.x - pad_x * 2.0).max(0.0);
                    let mut text_start_x = cell_rect.origin.x + pad_x;
                    let mut text_max_w = inner_w;

                    if row.badge_column == col_idx && !row.badges.is_empty() && inner_w > 0.0 {
                        let strip_rect =
                            Rect::new(text_start_x, cell_rect.origin.y, inner_w, cell_rect.size.y);
                        let strip_desc = unbound_widgets::InlineBadgeStripDesc::new(
                            strip_rect,
                            row.badges.clone(),
                        )
                        .with_max_column_ratio(spec.badge_max_column_ratio)
                        .with_z(desc.z + 6);
                        let strip_layout =
                            unbound_widgets::measure_inline_badge_strip(&strip_desc, |label| {
                                text_ctx.measure_line(label, badge_font_size, 500).x
                            });
                        let mut vis_glyphs: Vec<Vec<unbound_text::GlyphQuad>> =
                            Vec::with_capacity(strip_layout.visible.len());
                        for placed in &strip_layout.visible {
                            let label_rect = Rect::new(
                                placed.text_origin.x,
                                placed.rect.origin.y,
                                (placed.rect.max().x - placed.text_origin.x).max(0.0),
                                placed.rect.size.y,
                            );
                            vis_glyphs.push(text_ctx.shape_line(
                                &placed.display_text,
                                label_rect,
                                badge_font_size,
                                500,
                                unbound_widgets::AlignX::Left,
                                unbound_widgets::AlignY::Middle,
                            ));
                        }
                        let vis_refs: Vec<&[unbound_text::GlyphQuad]> =
                            vis_glyphs.iter().map(Vec::as_slice).collect();
                        let overflow_glyphs = strip_layout
                            .overflow
                            .as_ref()
                            .map(|ov| {
                                let ov_rect = Rect::new(
                                    ov.text_origin.x,
                                    ov.rect.origin.y,
                                    (ov.rect.max().x - ov.text_origin.x).max(0.0),
                                    ov.rect.size.y,
                                );
                                text_ctx.shape_line(
                                    &ov.label,
                                    ov_rect,
                                    badge_font_size,
                                    500,
                                    unbound_widgets::AlignX::Left,
                                    unbound_widgets::AlignY::Middle,
                                )
                            })
                            .unwrap_or_default();
                        let strip_key =
                            crate::derive_focus_id(crate::FocusId::new(row_key), col_idx as u64)
                                .raw();
                        let strip_out = unbound_widgets::emit_inline_badge_strip(
                            strip_key,
                            &strip_desc,
                            &strip_layout,
                            &vis_refs,
                            &overflow_glyphs,
                        );
                        if !strip_out.primitives.is_empty()
                            || !strip_out.sub_hits.is_empty()
                            || !strip_out.sub_a11y.is_empty()
                        {
                            row_badge_outputs.push((strip_key, strip_out));
                        }
                        let consumed = (strip_layout.remaining_text_x - text_start_x).max(0.0);
                        text_start_x = strip_layout.remaining_text_x;
                        text_max_w = (inner_w - consumed).max(0.0);
                    }

                    if let Some(cell_text) = row.cells.get(col_idx)
                        && !cell_text.is_empty()
                        && text_max_w > 0.0
                    {
                        let text_rect = Rect::new(
                            text_start_x,
                            cell_rect.origin.y,
                            text_max_w,
                            cell_rect.size.y,
                        );
                        let align_x = match col.align {
                            unbound_widgets::table::AlignX::Start => unbound_widgets::AlignX::Left,
                            unbound_widgets::table::AlignX::Center => {
                                unbound_widgets::AlignX::Center
                            }
                            unbound_widgets::table::AlignX::End => unbound_widgets::AlignX::Right,
                        };
                        let shaped = match row.text_overflow {
                            TextOverflow::Ellipsis => text_ctx.shape_line_ellipsized(
                                cell_text,
                                text_rect,
                                scaled_font_size,
                                weight,
                                align_x,
                                unbound_widgets::AlignY::Middle,
                            ),
                            TextOverflow::Clip => {
                                let mut quads = text_ctx.shape_line(
                                    cell_text,
                                    text_rect,
                                    scaled_font_size,
                                    weight,
                                    align_x,
                                    unbound_widgets::AlignY::Middle,
                                );
                                let min_x = text_rect.origin.x;
                                let max_x = text_rect.max().x;
                                quads.retain(|q| {
                                    let q_min = q.rect.origin.x;
                                    let q_max = q.rect.max().x;
                                    q_max > min_x && q_min < max_x
                                });
                                quads
                            }
                        };
                        glyphs_buf.extend(shaped);
                    }
                }

                // 保留完整原文到行级 A11y 标签，确保视觉省略不丢失屏幕阅读器语义。
                let full_label = row
                    .cells
                    .iter()
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                if !full_label.is_empty() {
                    row_a11y_labels.push((row_key, full_label));
                }
            }
            row_cell_glyphs.push(glyphs_buf);
        }

        for (row, cell_glyphs) in spec.rows.iter().zip(row_cell_glyphs.iter()) {
            table_rows.push(unbound_widgets::DagTableRow {
                index: row.index,
                layout: &row.layout,
                emphasis: row.emphasis,
                cell_glyphs: cell_glyphs.as_slice(),
            });
        }

        let mut output = unbound_widgets::emit_dag_table(
            entry.key,
            &desc,
            &table_state,
            spec.total_rows,
            spec.max_lanes,
            &table_rows,
            &header_glyphs,
            state,
        );

        // 将行级完整原文回填到对应 Row 的无障碍节点标签中。
        for (row_key, full_label) in row_a11y_labels {
            if let Some((_, a11y)) = output.sub_a11y.iter_mut().find(|(k, _)| *k == row_key) {
                a11y.label = full_label;
            }
        }

        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );

        if !row_badge_outputs.is_empty() {
            let body_clip = GpuClipNode::from_aabb(body.to_min_max_array());
            self.collector.push_clip(body_clip, body);
            for (strip_key, strip_out) in row_badge_outputs {
                push_resolved_widget_output_with_owner(
                    &mut self.collector,
                    strip_key,
                    entry.key,
                    strip_out,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    &mut self.icon_motions,
                    self.ctx.motion_policy,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            }
            self.collector.pop_clip();
        }
    }

    /// 发射独立行内多徽标溢出折叠条（无溢出时纯装饰穿透，不拦断父容器 hover/点击）。
    #[inline(never)]
    pub(super) fn emit_inline_badge_strip(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::InlineBadgeStrip(spec) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut desc = spec.desc.clone();
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.container_rect = rect;
        }
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 4);
        let badge_font_size = (spec.font_size * self.ctx.font_scale()).max(1.0);
        let layout = unbound_widgets::measure_inline_badge_strip(&desc, |label| {
            text_ctx.measure_line(label, badge_font_size, 500).x
        });
        let mut vis_glyphs: Vec<Vec<unbound_text::GlyphQuad>> =
            Vec::with_capacity(layout.visible.len());
        for placed in &layout.visible {
            let label_rect = Rect::new(
                placed.text_origin.x,
                placed.rect.origin.y,
                (placed.rect.max().x - placed.text_origin.x).max(0.0),
                placed.rect.size.y,
            );
            vis_glyphs.push(text_ctx.shape_line(
                &placed.display_text,
                label_rect,
                badge_font_size,
                500,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Middle,
            ));
        }
        let vis_refs: Vec<&[unbound_text::GlyphQuad]> =
            vis_glyphs.iter().map(Vec::as_slice).collect();
        let overflow_glyphs = layout
            .overflow
            .as_ref()
            .map(|ov| {
                let ov_rect = Rect::new(
                    ov.text_origin.x,
                    ov.rect.origin.y,
                    (ov.rect.max().x - ov.text_origin.x).max(0.0),
                    ov.rect.size.y,
                );
                text_ctx.shape_line(
                    &ov.label,
                    ov_rect,
                    badge_font_size,
                    500,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                )
            })
            .unwrap_or_default();
        let output = unbound_widgets::emit_inline_badge_strip(
            entry.key,
            &desc,
            &layout,
            &vis_refs,
            &overflow_glyphs,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }
}
