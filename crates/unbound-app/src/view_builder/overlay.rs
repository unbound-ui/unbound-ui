//! lang-allow: 中文注释与文档
//! `ViewBuilder` 的 `overlay` 域方法实现。

use crate::ContextMenuSpec;
use crate::KeyDiscriminator;
use crate::PendingWidget;
use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::build_custom_viewport_spec;
use crate::container_depth_z_offset;
use crate::content_transition::LoadingOverlayWidget;
use crate::layout_transition::OverlayFlipOptions;
use crate::mix_key;
use crate::overlay_manager::OverlayManager;
use crate::window_content_overlay::ActiveWindowContentOverlay;
use crate::window_content_overlay::WINDOW_CONTENT_OVERLAY_Z_BASE;
use crate::window_content_overlay::WindowContentOverlayDesc;
use crate::z_band_for_base;
use unbound_abi::Dim;
use unbound_abi::FillColor;
use unbound_abi::LayerTier;
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_input::{FocusScope, ScopeId, TabNavigationMode};
use unbound_math::Rect;
use unbound_world::NodeDebugMeta;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    /// 只读访问当前浮层管理器（供外部设置系统等扩展 crate 查询浮层状态）。
    #[must_use]
    pub fn overlays(&self) -> &OverlayManager {
        self.overlays
    }

    /// 声明全窗覆盖层顶栏原语（零跳变复用主标题栏高度、空白拖拽区与系统三键）。
    ///
    /// 默认继承当前生效主标题栏高度（`self.ctx.title_bar_height()`，未注册时回退至
    /// [`unbound_widgets::TITLE_BAR_HEIGHT`]），采用透明背景、无底边线，并以高 Z 序
    /// （`WorkspaceZLayer::TitleBarControls.z_base()` = 704）登记主标题栏绑定。
    #[track_caller]
    pub fn title_bar_overlay(&mut self, height: Option<f32>) -> NodeId {
        let current_frame_height = self
            .title_bar_bindings
            .values()
            .max_by_key(|b| (b.z_order, b.seq))
            .map(|b| b.height)
            .filter(|&h| h > 0.0);
        let inherited = current_frame_height.unwrap_or_else(|| self.ctx.title_bar_height());
        let fallback_height = if inherited > 0.0 {
            inherited
        } else {
            unbound_widgets::TITLE_BAR_HEIGHT
        };
        let resolved_height = height.unwrap_or(fallback_height);
        let overlay_root = mix_key(unbound_widgets::TITLE_BAR_DRAG_ID, 0x4F56_4C59);
        let mut desc = unbound_widgets::TitleBarDesc::new("")
            .id(overlay_root)
            .height(resolved_height)
            .show_title(false)
            .show_bottom_divider(false)
            .backdrop_mode(unbound_widgets::TitleBarBackdropMode::Transparent)
            .minimize_id(mix_key(overlay_root, 0x11))
            .maximize_id(mix_key(overlay_root, 0x12))
            .close_id(mix_key(overlay_root, 0x13));
        desc.show_bottom_divider = false;
        desc.backdrop_mode = unbound_widgets::TitleBarBackdropMode::Transparent;
        if desc.id == unbound_widgets::TITLE_BAR_DRAG_ID {
            let overlay_root = mix_key(unbound_widgets::TITLE_BAR_DRAG_ID, 0x4F56_4C59);
            desc.id = overlay_root;
            if desc.minimize_id == unbound_widgets::TITLE_BAR_MINIMIZE_ID {
                desc.minimize_id = mix_key(overlay_root, 0x11);
            }
            if desc.maximize_id == unbound_widgets::TITLE_BAR_MAXIMIZE_ID {
                desc.maximize_id = mix_key(overlay_root, 0x12);
            }
            if desc.close_id == unbound_widgets::TITLE_BAR_CLOSE_ID {
                desc.close_id = mix_key(overlay_root, 0x13);
            }
        }
        let is_maximized = desc.resolve_maximized(self.ctx.window_maximized);
        let focused = self.ctx.window_focused;
        let caption_labels = if desc.has_custom_caption_labels() {
            desc.caption_labels
        } else {
            unbound_widgets::WindowCaptionLabels::for_locale(self.ctx.locale)
        };
        let caption = desc
            .caption_buttons(focused)
            .maximized(is_maximized)
            .labels(caption_labels);
        let root_key = desc.id;
        let overlay_z = i32::from(unbound_widgets::WorkspaceZLayer::TitleBarControls.z_base());
        self.register_title_bar_binding_with_caption_width(
            root_key,
            desc.minimize_id,
            desc.maximize_id,
            desc.close_id,
            desc.software_drag,
            overlay_z,
            desc.height,
            caption.total_width(),
        );
        let mut bar_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .height(Dim::px(desc.height))
            .align(unbound_abi::Align::Center)
            .justify(unbound_abi::Justify::FlexEnd)
            .gap(0.0);
        bar_desc.flex_shrink = 0.0;
        bar_desc.min_height = Dim::px(desc.height);
        self.container(root_key, bar_desc, |bar| {
            bar.world.set_debug_meta_if_absent(
                bar.parent,
                NodeDebugMeta::new("TitleBarOverlay").with_role_name("TitleBar"),
            );
            let chrome_desc = RawNodeDesc::container()
                .absolute()
                .inset(unbound_abi::Edges::all(0.0))
                .width(Dim::percent(100.0))
                .height(Dim::px(desc.height));
            bar.add_with_layout(
                mix_key(root_key, 1),
                chrome_desc,
                unbound_widgets::TitleBarChrome::from_desc_with_backdrop(&desc, focused, true),
            );
            bar.window_caption_buttons(mix_key(root_key, 7), caption);
        })
    }

    /// 声明式原生 Overlay-aware FLIP 通道作用域：将内部多波浮层输出按 `overlay_key` 统一归组，
    /// 在祖先容器带变换时正确合成 `overlay_motion` 与单行 FLIP 变换，并在退场 Ghost 重放时严格保留浮层裁切边界。
    #[track_caller]
    pub fn overlay_layout_transition_group(
        &mut self,
        scope_key: u64,
        overlay_key: u64,
        snapshot: unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot,
        options: OverlayFlipOptions,
        build: impl FnOnce(&mut Self),
    ) {
        let z_base = self.z_base;
        self.pending.push(PendingWidget {
            key: scope_key,
            node: unbound_world::no_node(),
            spec: WidgetSpec::OverlayLayoutTransitionBegin {
                scope_key,
                overlay_key,
                snapshot: Box::new(snapshot),
                options,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        build(self);
        self.pending.push(PendingWidget {
            key: scope_key,
            node: unbound_world::no_node(),
            spec: WidgetSpec::OverlayLayoutTransitionEnd {
                scope_key,
                overlay_key,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
    }

    /// 统一声明式覆盖层入口（`#2238` / `#2247`）。
    ///
    /// 根据 [`unbound_abi::LayerSpec`] 计算单一真值 [`unbound_abi::PackedZ`]；
    /// 调试模式下深度越界直接触发断言，发布模式下安全钳制至本档上界。
    #[track_caller]
    pub fn overlay(
        &mut self,
        key: u64,
        spec: unbound_abi::LayerSpec,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let packed =
            unbound_abi::pack_layer_z(spec.tier, 0, spec.local_slot, u16::from(spec.local_offset))
                .unwrap_or_else(|err| {
                    debug_assert!(false, "{err}");
                    unbound_abi::PackedZ(spec.tier.max())
                });
        let effective_key = self.scoped_key(key);
        let desc = RawNodeDesc::container().z_index(unbound_abi::LayerDepth::from_packed(packed));
        self.container(key, desc, |ui| ui.with_owner_scope(effective_key, build))
    }

    /// 统一单容器外部 GPU 视口，支持在同一布局容器内挂载任意覆盖层子控件。
    ///
    /// 容器本身负责承载离屏 GPU 表面与命中边界（自动以祖先 `InteractiveHit` 深度上限为
    /// 保底下限并在当前 `LayerTier` 内封顶），同时将同 `LayerTier` 内的 `overlay` 子树绘制与命中
    /// 顺序相对抬升至视口表面之上并严格封顶于当前 `LayerTier` 上界，确保上层 HUD 按钮与控件
    /// 恒定高于视口表面且绝不跨带压过更高层级。
    #[track_caller]
    pub fn custom_viewport_with_overlay(
        &mut self,
        key: impl KeyDiscriminator,
        mut node_desc: RawNodeDesc,
        desc: unbound_widgets::CustomViewportDesc<'_>,
        overlay: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let effective_z = self.effective_custom_viewport_z(desc.z);
        let vp_abs_z = self.z_base.saturating_add(effective_z);
        node_desc.key = raw_key;
        if node_desc.width == Dim::AUTO && desc.size.x.is_finite() && desc.size.x > 0.0 {
            node_desc.width = Dim::px(desc.size.x);
        }
        if node_desc.height == Dim::AUTO && desc.size.y.is_finite() && desc.size.y > 0.0 {
            node_desc.height = Dim::px(desc.size.y);
        }
        let spec = build_custom_viewport_spec(&desc, effective_z);
        let (effective_key, node) =
            self.reconcile_node(raw_key, node_desc, core::panic::Location::caller());
        if desc.size.x.is_finite()
            && desc.size.y.is_finite()
            && desc.size.x > 0.0
            && desc.size.y > 0.0
        {
            if let Some(data) = self.world.get_mut(node) {
                data.measure = Some(desc.size);
            }
        }
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        let overlay_pending_start = self.pending.len();
        let prev_parent = core::mem::replace(&mut self.parent, node);
        let prev_depth = self.depth;
        self.depth = self.depth.saturating_add(1);
        overlay(self);
        self.depth = prev_depth;
        self.parent = prev_parent;
        self.lift_custom_viewport_overlay_z(overlay_pending_start, vp_abs_z);
        node
    }

    /// 将自定义视口同 `LayerTier` 内的叠加子控件提升至 `vp_abs_z` 之上，并严格封顶于当前 `LayerTier` 上界。
    fn lift_custom_viewport_overlay_z(&mut self, start_idx: usize, vp_abs_z: u16) {
        let vp_band = z_band_for_base(self.z_base);
        let band_max = vp_band.max();
        let surface_floor = vp_abs_z.saturating_add(3).min(band_max);
        let control_floor = vp_abs_z.saturating_add(10).min(band_max);
        for entry in &mut self.pending[start_idx..] {
            if z_band_for_base(entry.z_base) != vp_band {
                continue;
            }
            let z_base = entry.z_base;
            // 同步抬升浮层域内 `depth_z`，确保紧致原子包络下的文本与交互控件同样严格高于自定义视口。
            let min_depth_z = control_floor.saturating_sub(z_base).saturating_sub(1);
            if entry.depth_z < min_depth_z {
                entry.depth_z = min_depth_z;
            }
            match &mut entry.spec {
                WidgetSpec::BoxSurface { local_z_offset, .. }
                | WidgetSpec::InteractiveHit { local_z_offset, .. }
                | WidgetSpec::BoxOutline { local_z_offset, .. } => {
                    let current_abs = z_base.saturating_add(*local_z_offset);
                    if current_abs < surface_floor {
                        let rel = if unbound_abi::LayerTier::classify(z_base)
                            > unbound_abi::LayerTier::Flow
                        {
                            (local_z_offset.saturating_sub(4) / 2).min(6)
                        } else {
                            (local_z_offset.saturating_sub(80) / 6).min(6)
                        };
                        let lifted_abs = surface_floor.saturating_add(rel).min(band_max);
                        *local_z_offset = lifted_abs.saturating_sub(z_base);
                    }
                }
                WidgetSpec::Badge(b) => {
                    if z_base.saturating_add(b.z) < control_floor {
                        b.z = control_floor.saturating_sub(z_base);
                    }
                }
                WidgetSpec::Divider(d) => {
                    if z_base.saturating_add(d.z) < control_floor {
                        d.z = control_floor.saturating_sub(z_base);
                    }
                }
                WidgetSpec::Image(img) => {
                    if z_base.saturating_add(img.z) < control_floor {
                        img.z = control_floor.saturating_sub(z_base);
                    }
                }
                WidgetSpec::ExternalImage(ext) => {
                    if z_base.saturating_add(ext.z) < control_floor {
                        ext.z = control_floor.saturating_sub(z_base);
                    }
                }
                WidgetSpec::Progress { desc, .. }
                    if z_base.saturating_add(desc.z) < control_floor =>
                {
                    desc.z = control_floor.saturating_sub(z_base);
                }
                WidgetSpec::CustomLayoutWidget { z_offset, .. } => {
                    if z_base.saturating_add(*z_offset) < control_floor {
                        *z_offset = control_floor.saturating_sub(z_base);
                    }
                }
                WidgetSpec::RawOutput(out) => {
                    for prim in &mut out.primitives {
                        if prim.depth_u16() < control_floor {
                            prim.z_and_opacity =
                                unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(
                                    control_floor,
                                    prim.opacity(),
                                );
                        }
                    }
                    for cmd in &mut out.icons {
                        if cmd.options.z < control_floor {
                            cmd.options.z = control_floor;
                        }
                    }
                    if let Some(hit) = out.hit.as_mut() {
                        if hit.z < u32::from(control_floor) {
                            hit.z = u32::from(control_floor);
                        }
                    }
                    for sub_hit in &mut out.sub_hits {
                        if sub_hit.z < u32::from(control_floor) {
                            sub_hit.z = u32::from(control_floor);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// 沿 `parent_overlay` 祖先链自顶向下迭代计算有效 Z 基准（最多 16 层防环），
    /// 确保嵌套浮层严格满足 `child_z > parent_z`，且模态内子浮层归入同代 `OwnedPopup`。
    #[must_use]
    pub(crate) fn effective_overlay_z(
        entries: &[unbound_widgets::overlay::OverlayEntry],
        index: usize,
    ) -> u16 {
        const MAX_PARENT_CHAIN: usize = 16;
        let max_z = LayerTier::TOP_MOST_MAX;
        let Some(entry) = entries.get(index) else {
            return 0;
        };
        let mut chain = [0usize; MAX_PARENT_CHAIN];
        let mut chain_len = 0usize;
        let mut cur_parent = entry.parent_overlay;
        while let Some(parent_node) = cur_parent {
            if chain_len >= MAX_PARENT_CHAIN {
                break;
            }
            let Some(parent_idx) = entries.iter().position(|e| e.node == parent_node) else {
                break;
            };
            if parent_idx == index || chain[..chain_len].contains(&parent_idx) {
                break;
            }
            chain[chain_len] = parent_idx;
            chain_len += 1;
            cur_parent = entries[parent_idx].parent_overlay;
        }
        let mut effective_z = 0u16;
        for &anc_idx in chain[..chain_len].iter().rev() {
            let anc_base = Self::resolve_layer_tier_z(entries[anc_idx].kind, anc_idx);
            effective_z = if effective_z == 0 {
                anc_base
            } else if anc_base <= effective_z {
                let eff_tier = LayerTier::classify(effective_z);
                effective_z
                    .saturating_add(eff_tier.stride().min(LayerTier::TRANSIENT_POPUP_STRIDE))
                    .min(eff_tier.max())
            } else {
                anc_base
            };
        }
        let own_base = Self::resolve_layer_tier_z(entry.kind, index);
        if chain_len == 0 {
            own_base
        } else if own_base <= effective_z {
            let eff_tier = LayerTier::classify(effective_z);
            let step = if eff_tier == LayerTier::ModalStack {
                LayerTier::MODAL_OWNED_POPUP_OFFSET
            } else {
                eff_tier.stride().min(LayerTier::TRANSIENT_POPUP_STRIDE)
            };
            effective_z.saturating_add(step).min(max_z)
        } else {
            own_base
        }
    }

    /// 解析节点键对应的强类型 [`unbound_widgets::overlay::OverlayAnchor`]：
    /// 已挂载时返回 `Mounted`，否则回退为 `SelfKey`。
    #[inline]
    #[must_use]
    pub fn overlay_anchor(&self, key: u64) -> unbound_widgets::overlay::OverlayAnchor {
        self.mounted_key(key).map_or(
            unbound_widgets::overlay::OverlayAnchor::SelfKey,
            unbound_widgets::overlay::OverlayAnchor::Mounted,
        )
    }

    /// 统一浮层宿主上下文接缝（`#2609`）：
    /// 强制以 `world.root()` 为宿主挂载带 `PORTAL_ROOT` 与合法 `PackedZ` 深度的浮层根容器，
    /// 集中保存与恢复父节点、基准深度、树深度、工具提示层标记、归属作用域与延迟重排区间。
    #[expect(
        clippy::too_many_arguments,
        reason = "浮层宿主上下文接缝需同时传入键值、容器描述、深度与延迟布局标志"
    )]
    #[track_caller]
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn with_overlay_host_context(
        &mut self,
        key: u64,
        effective_key: u64,
        mut container_desc: RawNodeDesc,
        overlay_z: u16,
        is_tooltip: bool,
        push_pending_range: bool,
        build: impl FnOnce(&mut Self, NodeId),
    ) -> NodeId {
        container_desc = container_desc
            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                overlay_z,
            )))
            .portal_root();
        let parent_saved = core::mem::replace(&mut self.parent, self.world.root());
        let z_saved = core::mem::replace(&mut self.z_base, overlay_z);
        let next_in_tooltip = self.in_tooltip_overlay || is_tooltip;
        let in_tooltip_saved = core::mem::replace(&mut self.in_tooltip_overlay, next_in_tooltip);
        let depth_saved = self.depth;
        self.depth = self.depth.saturating_add(1);

        let (_, overlay_node) =
            self.reconcile_node(key, container_desc, core::panic::Location::caller());
        let pending_start = self.pending.len();
        self.parent = overlay_node;
        self.with_owner_scope(effective_key, |ui| build(ui, overlay_node));
        let pending_end = self.pending.len();

        self.depth = depth_saved;
        self.in_tooltip_overlay = in_tooltip_saved;
        self.z_base = z_saved;
        self.parent = parent_saved;

        if push_pending_range {
            self.overlay_pending_ranges.push((
                effective_key,
                overlay_node,
                pending_start,
                pending_end,
            ));
        }
        overlay_node
    }

    /// 声明式统一浮层容器：接入 [`OverlayManager`] Z 序、焦点陷阱、外部点击与 `Esc` 关闭以及锚点裁剪。
    #[track_caller]
    pub fn overlay_layer(
        &mut self,
        key: u64,
        mut entry: unbound_widgets::overlay::OverlayEntry,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        entry.node = effective_key;
        let overlay_scope_id = match entry.kind {
            unbound_widgets::overlay::OverlayKind::Modal
            | unbound_widgets::overlay::OverlayKind::Menu
            | unbound_widgets::overlay::OverlayKind::Popover
            | unbound_widgets::overlay::OverlayKind::WindowOverlay => {
                let sid = entry
                    .focus_scope
                    .unwrap_or_else(|| ScopeId::from_raw(effective_key));
                entry.focus_scope = Some(sid);
                Some(sid)
            }
            unbound_widgets::overlay::OverlayKind::FloatingChrome
            | unbound_widgets::overlay::OverlayKind::HoverPreview
            | unbound_widgets::overlay::OverlayKind::Tooltip
            | unbound_widgets::overlay::OverlayKind::Toast => {
                entry.focus_scope = None;
                None
            }
        };
        if entry.parent_overlay.is_none() {
            entry.parent_overlay = self.current_owner_scope();
        }
        if let Some(parent_node) = entry.parent_overlay {
            let existing = self.overlays.stack().entries();
            if !existing.iter().any(|e| e.node == parent_node) {
                let scoped_parent = self.scoped_key(parent_node);
                if existing.iter().any(|e| e.node == scoped_parent) {
                    entry.parent_overlay = Some(scoped_parent);
                }
            }
        }
        self.declared_overlays.insert(effective_key);
        if self.overlays.is_dismissed(effective_key) {
            return self.world.root();
        }
        let _ = self.overlays.open_declared(entry.clone(), self.focus);
        let entries = self.overlays.stack().entries();
        let stack_idx = entries
            .iter()
            .position(|e| e.node == effective_key)
            .unwrap_or(0);
        let overlay_z = Self::effective_overlay_z(entries, stack_idx);

        let is_tooltip = entry.kind == unbound_widgets::overlay::OverlayKind::Tooltip;
        let mut container_desc = RawNodeDesc::container().column().absolute().bounds(
            entry.bounds.origin.x,
            entry.bounds.origin.y,
            entry.bounds.width().max(1.0),
            entry.bounds.height().max(1.0),
        );
        let is_passthrough_overlay = is_tooltip
            || (entry.kind == unbound_widgets::overlay::OverlayKind::WindowOverlay
                && entry.pass_through_outside_pointer);
        if is_passthrough_overlay {
            container_desc = container_desc.flags(NodeFlags::POINTER_THROUGH);
        }
        let kind = entry.kind;
        self.with_overlay_host_context(
            key,
            effective_key,
            container_desc,
            overlay_z,
            is_tooltip,
            true,
            |ui, overlay_node| {
                ui.world.set_debug_meta_if_absent(
                    overlay_node,
                    NodeDebugMeta::new("OverlayLayer").with_role_name("OverlayLayer"),
                );
                if let Some(scope_id) = overlay_scope_id {
                    let mut scope = FocusScope::new(scope_id);
                    if kind == unbound_widgets::overlay::OverlayKind::Modal {
                        scope = scope.with_navigation(TabNavigationMode::Cycle);
                    } else if kind == unbound_widgets::overlay::OverlayKind::WindowOverlay {
                        scope = scope.with_landmark(true);
                    }
                    ui.focus_scope(scope, build);
                } else {
                    build(ui);
                }
            },
        )
    }

    /// 声明窗口级内容覆盖层（支持 `BelowTitleBar` 避让标题栏与 `FullWindow` 全窗沉浸模式）。
    #[track_caller]
    pub fn window_content_overlay(
        &mut self,
        desc: WindowContentOverlayDesc,
        build: impl FnOnce(&mut Self, Rect),
    ) -> Option<NodeId> {
        let effective_key = self.scoped_key(desc.key);
        self.declared_overlays.insert(effective_key);
        if self.overlays.is_dismissed(effective_key) {
            return None;
        }
        let bounds = desc.resolve_bounds(self.ctx.viewport);
        let overlay_z = desc.z_index.clamp(
            WINDOW_CONTENT_OVERLAY_Z_BASE,
            crate::flyout::WINDOW_CONTENT_OVERLAY_Z_MAX,
        );
        let overlay_entry =
            unbound_widgets::overlay::OverlayEntry::window_overlay(effective_key, bounds);
        let _ = self.overlays.open_declared_with_escape(
            overlay_entry,
            desc.escape_dismissible,
            self.focus,
        );
        self.window_content_overlay
            .activate(ActiveWindowContentOverlay {
                key: effective_key,
                mode: desc.mode,
                opaque_occludes_background: desc.opaque_occludes_background,
                bounds,
                escape_dismissible: desc.escape_dismissible,
                allow_file_drop: desc.allow_file_drop,
                blocks_unfocused_keys: desc.blocks_unfocused_keys,
                z_index: overlay_z,
            });

        let container_desc = RawNodeDesc::container().column().absolute().bounds(
            bounds.origin.x,
            bounds.origin.y,
            bounds.width().max(1.0),
            bounds.height().max(1.0),
        );
        let overlay_node = self.with_overlay_host_context(
            desc.key,
            effective_key,
            container_desc,
            overlay_z,
            false,
            true,
            |ui, overlay_node| {
                ui.world.set_debug_meta_if_absent(
                    overlay_node,
                    NodeDebugMeta::new("WindowContentOverlay")
                        .with_role_name("WindowContentOverlay"),
                );
                if desc.opaque_occludes_background {
                    ui.pending.push(PendingWidget {
                        key: effective_key
                            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                            .wrapping_add(1),
                        node: overlay_node,
                        spec: WidgetSpec::BoxSurface {
                            fill: FillColor::Token(0),
                            border: FillColor::Token(0),
                            border_width: 0.0,
                            radii: [0.0; 4],
                            shadow_blur: 0.0,
                            opacity: 1.0,
                            local_z_offset: 0,
                            hit_scrim: true,
                        },
                        z_base: overlay_z,
                        depth_z: container_depth_z_offset(overlay_z, ui.depth.saturating_sub(1)),
                    });
                }
                ui.landmark_scope(ScopeId::from_raw(effective_key), |vb| build(vb, bounds));
            },
        );
        Some(overlay_node)
    }

    /// 声明式右键上下文菜单浮层：打开时自动定位并交由 [`OverlayManager`] 管理。
    pub fn context_menu(
        &mut self,
        key: u64,
        desc: unbound_widgets::MenuDesc,
        state: &unbound_widgets::ContextMenuState,
    ) -> NodeId {
        if !state.is_open() {
            return self.world.root();
        }
        let effective_key = self.scoped_key(key);
        let placed_desc = state.desc_at(desc, self.viewport_rect());
        let anchor_key = state.target.map(|t| self.scoped_key(t)).unwrap_or(0);
        let mut entry = unbound_widgets::overlay::OverlayEntry::menu(
            effective_key,
            anchor_key,
            placed_desc.rect,
        );
        // 指针定点右键菜单按点击坐标 `state.anchor` 定位，`state.target` 仅为语义目标元数据而非几何附着锚点；
        // 清除 `entry.anchor` 避免右键命中悬停瞬态子节点后，指针移入菜单导致子节点卸载时被 `prune_anchors` 误裁。
        entry.lifecycle_anchor = None;
        let menu_state = state.menu.clone();
        let session_token = state.session_token;
        self.overlay_layer(key, entry, |ov| {
            let menu_key = mix_key(effective_key, 0x4354_584D);
            let menu_node_desc = RawNodeDesc::container().absolute().bounds(
                0.0,
                0.0,
                placed_desc.rect.width().max(1.0),
                placed_desc.rect.height().max(1.0),
            );
            ov.widget(
                menu_key,
                menu_node_desc,
                WidgetSpec::ContextMenu(Box::new(ContextMenuSpec {
                    owner_key: effective_key,
                    anchor_key,
                    session_token,
                    desc: placed_desc,
                    menu_state,
                })),
            );
        })
    }

    /// 为模态层按 ADR-0060 [`unbound_abi::LayerTier::ModalStack`] 分配绘制基准 Z 序。
    ///
    /// 同一帧存在多层嵌套模态框时按声明顺序步进 `1000`（严格高于内部控件最大局部 Z 偏移，
    /// 避免下层模态框的图标或按钮穿透上层模态遮罩与卡片底板），并钳制在 `LayerTier::MODAL_STACK_MAX` 之内。
    pub(crate) fn resolve_modal_z_index(&self, effective_key: u64) -> u16 {
        let mut modal_count = 0usize;
        let mut found_idx = None;
        for entry in self.overlays.stack().entries() {
            if entry.kind == unbound_widgets::overlay::OverlayKind::Modal {
                if entry.node == effective_key {
                    found_idx = Some(modal_count);
                    break;
                }
                modal_count += 1;
            }
        }
        // 未登记到 `OverlayManager` 的兜底模态容器自动排在现有已入栈模态层之上，
        // 避免与下层 `StandardModal` 发生 Z 序碰撞。
        let modal_idx = found_idx.unwrap_or(modal_count);
        Self::resolve_layer_tier_z(unbound_widgets::overlay::OverlayKind::Modal, modal_idx)
    }

    /// 声明全屏遮罩居中模态弹窗容器（自动开启 `LayerTier::ModalStack` 浮层、`SCRIM` 命中遮罩与 `Escape` 轻闭）。
    #[track_caller]
    pub fn modal_scrim(
        &mut self,
        scrim_key: u64,
        dialog_key: u64,
        width: f32,
        height: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let vp = self.ctx.viewport;
        let effective_scrim = self.scoped_key(scrim_key);
        let dlg_w = width.min((vp.x - 32.0).max(280.0));
        let dlg_h = height.min((vp.y - 32.0).max(200.0));
        let dlg_x = ((vp.x - dlg_w) * 0.5).max(0.0);
        let dlg_y = ((vp.y - dlg_h) * 0.5).max(0.0);
        let dialog_bounds = Rect::new(dlg_x, dlg_y, dlg_w, dlg_h);
        let modal_scope_id = ScopeId::from_raw(effective_scrim);
        let entry = unbound_widgets::overlay::OverlayEntry::modal(
            effective_scrim,
            dialog_bounds,
            modal_scope_id,
        );
        self.declared_overlays.insert(effective_scrim);
        if self.overlays.is_dismissed(effective_scrim) {
            return self.world.root();
        }
        let _ = self
            .overlays
            .open_declared_with_escape(entry, true, self.focus);
        let modal_z = self.resolve_modal_z_index(effective_scrim);
        let scrim_token = u32::from(unbound_theme::Token::SCRIM.raw());
        let scrim_desc = RawNodeDesc::container()
            .absolute()
            .size(vp.x, vp.y)
            .align(unbound_abi::Align::Center)
            .justify(unbound_abi::Justify::Center)
            .fill_token(scrim_token);
        self.with_overlay_host_context(
            scrim_key,
            effective_scrim,
            scrim_desc,
            modal_z,
            false,
            true,
            |overlay, scrim_node| {
                overlay.pending.push(PendingWidget {
                    key: effective_scrim
                        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                        .wrapping_add(1),
                    node: scrim_node,
                    spec: WidgetSpec::BoxSurface {
                        fill: FillColor::Token(unbound_theme::Token::SCRIM.raw()),
                        border: FillColor::Token(0),
                        border_width: 0.0,
                        radii: [0.0; 4],
                        shadow_blur: 0.0,
                        opacity: 1.0,
                        local_z_offset: 1,
                        hit_scrim: true,
                    },
                    z_base: modal_z,
                    depth_z: container_depth_z_offset(modal_z, overlay.depth.saturating_sub(1)),
                });
                let dlg_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(dlg_w))
                    .height(Dim::px(dlg_h))
                    .padding(unbound_abi::Edges::all(18.0))
                    .gap(12.0)
                    .radius(8.0)
                    .flags(NodeFlags::CLIP)
                    .stop_pointer_bubble();
                overlay.focus_scope(
                    FocusScope::new(modal_scope_id).with_navigation(TabNavigationMode::Cycle),
                    |vb| {
                        let surface_insert_idx = vb.pending.len();
                        let effective_dlg_key = vb.scoped_key(dialog_key);
                        let dlg_node = vb.container(dialog_key, dlg_desc, build);
                        vb.insert_modal_card_surface_chrome(
                            surface_insert_idx,
                            dlg_node,
                            effective_dlg_key,
                            unbound_widgets::SurfaceRole::Dialog,
                            8.0,
                            unbound_theme::OverlayElevationTier::Modal,
                            1.0,
                            None,
                        );
                    },
                );
            },
        )
    }

    /// 声明局部加载锁定遮罩快捷方式（`active == false` 时静止零开销，走 Tier 2 直写与全局同步相位）。
    #[track_caller]
    pub fn loading_overlay(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::LoadingOverlayDesc,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let policy = self.ctx.motion_policy;
        let shared_phase = (!policy
            .should_snap_for(unbound_anim::MotionCategory::Decorative, false))
        .then_some(self.ctx.spinner_phase);
        let layout = RawNodeDesc::container()
            .absolute()
            .inset(unbound_abi::Edges::all(0.0))
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        self.add_with_layout(
            raw_key,
            layout,
            LoadingOverlayWidget::new(desc, policy).with_shared_phase(shared_phase),
        )
    }
}
