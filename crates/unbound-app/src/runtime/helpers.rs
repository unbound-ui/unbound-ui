//! lang-allow: 中文注释与文档
//! 运行时图标解析、滚动条几何、屏幕脏矩形与 VRAM 回读辅助函数。

use crate::assets::AssetHub;
use crate::assets::ExternalTextureHandle;
use crate::icon_motion::IconMotionController;
use crate::state_store::WidgetStateStore;
use unbound_anim::MotionPolicy;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::GpuTransform;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_widgets::ControlState;
use unbound_widgets::SceneCollector;
use unbound_widgets::WidgetOutput;


/// 将平台 `HMONITOR` 有符号句柄归一化为无符号显示器标识（`0` 视为无有效显示器）。
#[inline]
pub(crate) const fn normalize_monitor_id(monitor_id: isize) -> Option<u64> {
    if monitor_id == 0 {
        None
    } else {
        Some(monitor_id as usize as u64)
    }
}

/// 在 Windows 上根据有效 `HWND` 只读查询所在显示器句柄 `HMONITOR`。
#[cfg(windows)]
pub(crate) fn query_win32_monitor_id(hwnd: isize) -> Option<u64> {
    if hwnd == 0 {
        return None;
    }
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MonitorFromWindow(hwnd: isize, dw_flags: u32) -> isize;
    }
    // SAFETY: `hwnd` 来自有效 Win32 窗口句柄，`MonitorFromWindow` 为只读句柄查询。
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    normalize_monitor_id(hmon)
}

/// 从平台原生窗口提取 Windows `HWND` 与所在显示器 `HMONITOR` 标识（非 Windows 恒为 `(None, None)`）。
#[must_use]
pub(crate) fn extract_platform_window_handles(
    window: &unbound_platform::NativeWindow,
) -> (Option<isize>, Option<u64>) {
    #[cfg(windows)]
    {
        if let Some(raw_window_handle::RawWindowHandle::Win32(handle)) =
            unbound_platform::backend::raw_window_handle(window)
        {
            let hwnd = handle.hwnd.get();
            if hwnd != 0 {
                return (Some(hwnd), query_win32_monitor_id(hwnd));
            }
        }
        (None, None)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        (None, None)
    }
}

/// 使用共享 [`unbound_icons::IconAtlas`]、系统符号字体塑形器与原生系统图标提取回调，
/// 统一解析 [`WidgetOutput`] 自身及其所有 [`unbound_widgets::OverlaySurface`] 的延迟图标指令（ADR-0078）。
/// 侧边导航栏统一图标槽控件（支持 `FluentColorIcon` / `DuotonePreset` / `FluentIcon`）。
#[derive(Clone, Debug)]
pub(crate) struct NavSidebarIconWidget {
    icon: unbound_widgets::WidgetIcon,
    size: f32,
    color: unbound_theme::Token,
    z: u16,
}

impl unbound_widgets::UiWidget for NavSidebarIconWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        Vec2::new(self.size.max(12.0), self.size.max(12.0))
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        let optical_size = rect.width().min(rect.height()).max(10.0);
        unbound_widgets::push_widget_icon_command(
            &self.icon,
            rect,
            optical_size,
            self.color,
            control.disabled,
            self.z,
            &mut out.icons,
        );
        out
    }
}

pub(crate) fn resolve_widget_output_icons(
    output: &mut WidgetOutput,
    icon_atlas: &mut unbound_icons::IconAtlas,
    text_ctx: &mut unbound_widgets::TextCtx<'_>,
    transforms: &mut Vec<unbound_gpu::GpuTransform>,
    icon_motion: Option<(
        u64,
        &mut crate::icon_motion::IconMotionController,
        Option<unbound_math::Affine2>,
        unbound_anim::MotionPolicy,
    )>,
    scale: f32,
    high_contrast: bool,
) {
    if output.icons.is_empty() && output.overlays.iter().all(|ov| ov.icons.is_empty()) {
        return;
    }
    if let Some((owner_key, controller, parent_transform, motion_policy)) = icon_motion {
        controller.apply_to_commands(
            owner_key,
            &mut output.icons,
            transforms,
            parent_transform,
            motion_policy,
        );
        for ov in &mut output.overlays {
            controller.apply_to_commands(
                owner_key,
                &mut ov.icons,
                transforms,
                parent_transform,
                motion_policy,
            );
        }
    }
    let extractor = |kind: &unbound_icons::SystemIconKind, phys: u32| {
        unbound_platform::extract_system_icon_rgba(kind, phys).map(|p| p.rgba)
    };
    let mut shaper =
        |glyph: &str, rect: Rect, size: f32| text_ctx.shape_symbol_glyph(glyph, rect, size);
    let mut icon_ctx = unbound_widgets::IconEmitContext::new(icon_atlas, scale)
        .with_high_contrast(high_contrast)
        .with_system_extractor(&extractor)
        .with_symbol_shaper(&mut shaper);
    icon_ctx.resolve_widget_output(output, transforms);
}

/// 解析延迟图标指令后将 [`WidgetOutput`] 推入 [`SceneCollector`]。
#[expect(clippy::too_many_arguments)]
pub(crate) fn push_resolved_widget_output(
    collector: &mut SceneCollector,
    key: u64,
    mut output: WidgetOutput,
    icon_atlas: &mut unbound_icons::IconAtlas,
    text_ctx: &mut unbound_widgets::TextCtx<'_>,
    icon_motions: &mut crate::icon_motion::IconMotionController,
    motion_policy: unbound_anim::MotionPolicy,
    scale: f32,
    high_contrast: bool,
) {
    let parent_transform =
        (collector.active_transform_index() != 0).then(|| collector.active_transform());
    resolve_widget_output_icons(
        &mut output,
        icon_atlas,
        text_ctx,
        &mut collector.transforms,
        Some((key, icon_motions, parent_transform, motion_policy)),
        scale,
        high_contrast,
    );
    collector.push(key, output);
}

/// 解析延迟图标指令后以显式归属键将 [`WidgetOutput`] 推入 [`SceneCollector`]。
#[expect(clippy::too_many_arguments)]
pub(crate) fn push_resolved_widget_output_with_owner(
    collector: &mut SceneCollector,
    span_key: u64,
    owner_key: u64,
    mut output: WidgetOutput,
    icon_atlas: &mut unbound_icons::IconAtlas,
    text_ctx: &mut unbound_widgets::TextCtx<'_>,
    icon_motions: &mut crate::icon_motion::IconMotionController,
    motion_policy: unbound_anim::MotionPolicy,
    scale: f32,
    high_contrast: bool,
) {
    let parent_transform =
        (collector.active_transform_index() != 0).then(|| collector.active_transform());
    resolve_widget_output_icons(
        &mut output,
        icon_atlas,
        text_ctx,
        &mut collector.transforms,
        Some((owner_key, icon_motions, parent_transform, motion_policy)),
        scale,
        high_contrast,
    );
    collector.push_with_owner(span_key, owner_key, output);
}

/// 将 [`unbound_widgets::WidgetIcon`] 中的外部纹理逻辑句柄解析为
/// [`crate::assets::AssetHub`] 已上传的 GPU Bindless 纹理槽位；
/// 若句柄尚未驻留或已释放，则安全降级为 [`unbound_widgets::WidgetIcon::None`]，避免绑定无效纹理槽。
#[must_use]
pub fn resolve_widget_icon(
    asset_hub: &crate::assets::AssetHub,
    icon: unbound_widgets::WidgetIcon,
) -> unbound_widgets::WidgetIcon {
    if let Some(handle_raw) = icon.external_texture_slot() {
        asset_hub
            .external_texture_slot(ExternalTextureHandle(handle_raw))
            .map(|(slot, _, _)| unbound_widgets::WidgetIcon::external_texture(u64::from(slot)))
            .unwrap_or(unbound_widgets::WidgetIcon::None)
    } else {
        icon
    }
}

/// 递归解析菜单项及其子菜单中的外部纹理图标句柄。
pub(crate) fn resolve_menu_item_icons(
    asset_hub: &crate::assets::AssetHub,
    items: &mut [unbound_widgets::MenuItem],
) {
    for item in items {
        item.widget_icon = resolve_widget_icon(asset_hub, core::mem::take(&mut item.widget_icon));
        if let Some(sub) = item.submenu.as_mut() {
            resolve_menu_item_icons(asset_hub, sub);
        }
    }
}

/// 解析顶部横向快捷操作按钮列表中的外部资产图标引用。
pub(crate) fn resolve_quick_action_icons(
    asset_hub: &crate::assets::AssetHub,
    actions: &mut [unbound_widgets::MenuQuickAction],
) {
    for action in actions {
        action.icon = resolve_widget_icon(asset_hub, core::mem::take(&mut action.icon));
    }
}

/// 为上下文菜单顶部横向快捷操作栏推导各按钮指针交互阶段。
pub(crate) fn context_menu_quick_action_phases(
    desc: &unbound_widgets::MenuDesc,
    panel_key: u64,
    disabled: bool,
    hovered: Option<u64>,
    pressed: Option<u64>,
) -> Vec<unbound_widgets::PointerPhase> {
    desc.quick_actions
        .iter()
        .enumerate()
        .map(|(idx, action)| {
            let qa_key = unbound_widgets::menu_quick_action_node(panel_key, idx);
            if disabled || !action.enabled {
                unbound_widgets::PointerPhase::Idle
            } else if pressed == Some(qa_key) {
                unbound_widgets::PointerPhase::Pressed
            } else if hovered == Some(qa_key) {
                unbound_widgets::PointerPhase::Hovered
            } else {
                unbound_widgets::PointerPhase::Idle
            }
        })
        .collect()
}

/// 为单层上下文菜单或级联子菜单面板推导各行指针交互阶段。
pub(crate) fn context_menu_row_phases(
    desc: &unbound_widgets::MenuDesc,
    panel_key: u64,
    disabled: bool,
    hovered: Option<u64>,
    pressed: Option<u64>,
) -> Vec<unbound_widgets::PointerPhase> {
    desc.items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            if item.separator {
                return unbound_widgets::PointerPhase::Idle;
            }
            let item_key = unbound_widgets::menu_item_node(panel_key, idx);
            if disabled || item.disabled {
                unbound_widgets::PointerPhase::Idle
            } else if pressed == Some(item_key) {
                unbound_widgets::PointerPhase::Pressed
            } else if hovered == Some(item_key) {
                unbound_widgets::PointerPhase::Hovered
            } else {
                unbound_widgets::PointerPhase::Idle
            }
        })
        .collect()
}

/// 查询指定滚动区域在给定坐标轴上的可见滚动条描述符（隐藏或未溢出时返回 `None`）。
pub(crate) fn visible_scrollbar_desc_for(
    scroll_areas: &[unbound_widgets::ScrollableArea],
    widget_state: &WidgetStateStore,
    key: u64,
    axis: unbound_widgets::ScrollbarAxis,
) -> Option<unbound_widgets::ScrollBarDesc> {
    let area = scroll_areas.iter().rev().find(|area| area.id == key)?;
    let axis_enabled = match axis {
        unbound_widgets::ScrollbarAxis::Vertical => area.axis.vertical(),
        unbound_widgets::ScrollbarAxis::Horizontal => area.axis.horizontal(),
    };
    if !axis_enabled {
        return None;
    }
    let desc = area.to_scroll_view_desc();
    let offset = widget_state
        .get::<unbound_widgets::ScrollState>(key)
        .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset);
    let bar = desc.scrollbar_desc(offset, axis);
    bar.is_visible().then_some(bar)
}

/// 判断给定滚动区域的垂直或水平滚动条轨道/滑块当前是否被指针悬停。
pub(crate) fn scrollbar_is_hovered(
    scroll_areas: &[unbound_widgets::ScrollableArea],
    widget_state: &WidgetStateStore,
    hovered: Option<u64>,
    pointer: Vec2,
    key: u64,
) -> bool {
    if let Some(area) = scroll_areas.iter().rev().find(|area| area.id == key) {
        if area.scrollbar_visibility == unbound_widgets::ScrollBarVisibility::Hidden {
            return false;
        }
    }
    let v_thumb =
        unbound_widgets::scrollbar_thumb_node(key, unbound_widgets::ScrollbarAxis::Vertical);
    let v_track =
        unbound_widgets::scrollbar_track_node(key, unbound_widgets::ScrollbarAxis::Vertical);
    let h_thumb =
        unbound_widgets::scrollbar_thumb_node(key, unbound_widgets::ScrollbarAxis::Horizontal);
    let h_track =
        unbound_widgets::scrollbar_track_node(key, unbound_widgets::ScrollbarAxis::Horizontal);
    if hovered == Some(v_thumb)
        || hovered == Some(v_track)
        || hovered == Some(h_thumb)
        || hovered == Some(h_track)
    {
        return true;
    }
    for axis in [
        unbound_widgets::ScrollbarAxis::Vertical,
        unbound_widgets::ScrollbarAxis::Horizontal,
    ] {
        if let Some(bar) = visible_scrollbar_desc_for(scroll_areas, widget_state, key, axis) {
            if bar.track_rect().contains_point(pointer) {
                return true;
            }
        }
    }
    false
}

/// 查询指定滚动区域在给定坐标轴上的可见滚动条轨道矩形。
pub(crate) fn scrollbar_track_rect_for(
    scroll_areas: &[unbound_widgets::ScrollableArea],
    widget_state: &WidgetStateStore,
    key: u64,
    axis: unbound_widgets::ScrollbarAxis,
) -> Option<Rect> {
    visible_scrollbar_desc_for(scroll_areas, widget_state, key, axis).map(|bar| bar.track_rect())
}

/// 查询指定滚动区域在给定坐标轴上的可见滚动条滑块命中矩形。
pub(crate) fn scrollbar_thumb_rect_for(
    scroll_areas: &[unbound_widgets::ScrollableArea],
    widget_state: &WidgetStateStore,
    key: u64,
    axis: unbound_widgets::ScrollbarAxis,
) -> Option<Rect> {
    visible_scrollbar_desc_for(scroll_areas, widget_state, key, axis).map(|bar| bar.thumb_rect())
}

/// Rasterizes a composed [`unbound_widgets::DragSnapshotComposite`] into a device-local
/// [`unbound_gpu::SharedSnapshotTexture`] with transparent `RGBA(0, 0, 0, 0)` clear
/// and right/bottom alpha feathering when the content exceeds the safe envelope.
///
/// # Errors
/// Returns [`unbound_gpu::GpuError`] if GPU allocation or offscreen rendering fails.
/// 计算单个图元在物理像素空间中的最小包围脏区矩形。
pub(crate) fn primitive_screen_damage_rect(
    prim: &unbound_gpu::GpuPrimitiveInstance,
    transforms: &[unbound_gpu::GpuTransform],
    scale: f32,
    phys_w: u32,
    phys_h: u32,
) -> unbound_gpu::damage::DamageRect {
    let x = prim.local_pos[0];
    let y = prim.local_pos[1];
    let w = prim.size[0].max(0.0);
    let h = prim.size[1].max(0.0);
    let (min_x, min_y, max_x, max_y) = if let Some(t) = transforms.get(prim.transform_idx as usize)
    {
        let [m00, m10, m01, m11] = t.linear;
        let [tx, ty] = t.translation;
        let corners = [
            (m00 * x + m01 * y + tx, m10 * x + m11 * y + ty),
            (m00 * (x + w) + m01 * y + tx, m10 * (x + w) + m11 * y + ty),
            (m00 * x + m01 * (y + h) + tx, m10 * x + m11 * (y + h) + ty),
            (
                m00 * (x + w) + m01 * (y + h) + tx,
                m10 * (x + w) + m11 * (y + h) + ty,
            ),
        ];
        let mut x0 = f32::INFINITY;
        let mut y0 = f32::INFINITY;
        let mut x1 = f32::NEG_INFINITY;
        let mut y1 = f32::NEG_INFINITY;
        for (cx, cy) in corners {
            x0 = x0.min(cx);
            y0 = y0.min(cy);
            x1 = x1.max(cx);
            y1 = y1.max(cy);
        }
        (x0, y0, x1, y1)
    } else {
        (x, y, x + w, y + h)
    };
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let px0 = (min_x * s).floor().clamp(0.0, phys_w as f32) as u32;
    let py0 = (min_y * s).floor().clamp(0.0, phys_h as f32) as u32;
    let px1 = (max_x * s).ceil().clamp(0.0, phys_w as f32) as u32;
    let py1 = (max_y * s).ceil().clamp(0.0, phys_h as f32) as u32;
    unbound_gpu::damage::DamageRect::new(px0, py0, px1, py1)
}

pub fn rasterize_drag_snapshot_composite(
    renderer: &mut unbound_gpu::Renderer,
    composite: &unbound_widgets::DragSnapshotComposite,
    dpi_scale: f32,
) -> Result<unbound_gpu::SharedSnapshotTexture, unbound_gpu::GpuError> {
    let scene = composite.to_scene_upload(1, dpi_scale);
    renderer.rasterize_primitives_offscreen(
        &scene,
        [composite.envelope_size.x, composite.envelope_size.y],
        dpi_scale,
        composite.feather,
    )
}

/// 从单条显存资源摘要与当前通道过滤构建只读纹理回读请求与代际号。
///
/// 统一复用 `unbound_gpu::vram_format_needs_linear_source` 判定线性采样标志，
/// 确保 `R8G8B8A8_UNORM` / `BC7_UNORM_BLOCK` 不跳过软件 `srgb_to_linear`，
/// 而 `*_SRGB` / HDR 浮点 / 单通道 `R8_*` 正确置位 `linear_source = true`。
pub(crate) fn build_vram_readback_request_for_resource(
    res: &unbound_gpu::vram_inventory::VramResourceSummary,
    channel: unbound_devtools::VramChannelFilter,
) -> Result<(unbound_gpu::vram_inventory::TextureReadbackRequest, u64), String> {
    use unbound_gpu::vram_inventory::{
        ReadbackTextureSource, TextureReadbackRequest, VramResourceKind,
    };

    if !res.previewable {
        return Err("Selected VRAM resource is not sampleable".to_string());
    }
    let source = match res.kind {
        VramResourceKind::GlyphAtlasPage => {
            ReadbackTextureSource::AtlasR8Layer(res.layer_index.ok_or("Missing R8 layer index")?)
        }
        VramResourceKind::ImageAtlasPage => ReadbackTextureSource::AtlasRgba8Layer(
            res.layer_index.ok_or("Missing RGBA8 layer index")?,
        ),
        _ => ReadbackTextureSource::ExternalSlot(res.bindless_slot.ok_or("Missing Bindless slot")?),
    };
    let mut req = TextureReadbackRequest::full(source, res.width.max(1), res.height.max(1));
    let (mask, enable_alpha) = channel.to_shader_params();
    req.channel_mask = mask;
    req.disable_alpha = !enable_alpha;
    req.linear_source = unbound_gpu::vram_format_needs_linear_source(&res.format);
    Ok((req, res.generation))
}

