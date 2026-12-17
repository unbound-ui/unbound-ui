//! DevTools 原生组件适配器（零 `UiWorld` 污染，遵循 ADR-0080）。
//!
//! 统一封装 `unbound-widgets` 原生纯发射器（`emit_button`、`emit_toggle_button`、
//! `emit_tabs_*`、`emit_text_input`、`shape_and_emit_select`、`emit_menu_with_text_ctx`、
//! `emit_badge`、`emit_tooltip`、`emit_toast`、`emit_scrollbar` 等）的输出合流：
//! 1. 通过 [`WidgetOutput::primitive_uses_payload`] 重定位全部载荷索引（覆盖 `Glyph`、
//!    `GlyphColor`、`Image`、`Curve`、`ProceduralGrid`、`Triangle`、`GRADIENT_ANY`、
//!    `CHECKERBOARD`）；
//! 2. 重定位并合流 `clips`、`transforms`、`inspector_params`、`icons` 与 `overlays`；
//! 3. 将图元、图标与浮层 `z` 平移映射并钳制进 [`DEVTOOLS_PANEL_Z_BASE`]..=[`DEVTOOLS_PANEL_Z_MAX`]
//!    （`65_200..=65_535`）保留区间；
//! 4. 将 `hit`、`sub_hits` 与浮层热区统一抬升至 [`DEBUG_LAYER`]（`255`），并强制所有合流
//!    `scroll_areas` 显式声明 [`ScrollPersistence::Ephemeral`]（ADR-0062）；
//! 5. 提供基于 `&mut TextCtx`（以及无头测试下的 CJK 双宽感知回退）的单行/多行文本测量、
//!    省略截断与塑形辅助函数。

use unbound_gpu::data::{GpuPrimitiveInstance, TRANSFORM_INDEX_MASK};
use unbound_gpu::{CLIP_NONE, TRANSFORM_ANIMATED_BIT};
use unbound_input::{ClipRect, DEBUG_LAYER, FocusId, FocusNode, FocusScope, FocusTree};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use unbound_widgets::button::{ButtonTokens, emit_button, emit_button_with_tokens};
use unbound_widgets::ergonomics::{AlignX, AlignY, TextCtx};
use unbound_widgets::menu::{
    MenuItemRenderRow, emit_menu_with_rows, emit_menu_with_text_ctx, menu_item_node,
};
use unbound_widgets::overlay::Placement;
use unbound_widgets::primitive::glyphs as emit_glyphs;
use unbound_widgets::scroll::{ScrollBarDesc, ScrollBarOutput, ScrollPersistence, emit_scrollbar};
use unbound_widgets::select::{emit_select_with_glyphs, shape_and_emit_select};
use unbound_widgets::surface_chrome::SurfaceContext;
use unbound_widgets::tooltip::{TOOLTIP_FONT_SIZE, TOOLTIP_LINE_HEIGHT, TOOLTIP_MAX_WIDTH};
use unbound_widgets::{
    BadgeDesc, ButtonDesc, ControlState, FocusEmit, FocusVisualSpec, MenuDesc, MenuState,
    OverlayEntry, PointerPhase, SelectDesc, SelectState, TabsDesc, TabsState, TabsTokens,
    TextEditState, TextInputDesc, TextInputVisual, ToastEntry, ToggleButtonDesc, ToggleButtonState,
    TooltipDesc, WidgetOutput, emit_badge, emit_menu, emit_tabs_strip,
    emit_tabs_with_control_states, emit_text_input, emit_toast, emit_toggle_button,
    emit_toggle_button_with_glyphs, emit_tooltip,
};

use super::emit::{DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX};

/// 判断字符是否属于 CJK、全角标点、韩文或日文假名等双宽显示字符。
#[must_use]
pub const fn is_cjk_wide_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}

/// 无头模式下的 CJK 双宽感知单字符逻辑宽度估算（逻辑像素）。
#[must_use]
pub fn estimate_headless_char_width(ch: char, font_size: f32) -> f32 {
    let size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        11.0
    };
    if is_cjk_wide_char(ch) {
        size
    } else if matches!(
        ch,
        ' ' | '.' | ',' | ':' | ';' | '!' | '|' | 'i' | 'l' | 'I' | '1' | '\''
    ) {
        size * 0.38
    } else if ch.is_ascii_uppercase() || matches!(ch, 'm' | 'w' | '@' | '#' | '%') {
        size * 0.68
    } else {
        size * 0.56
    }
}

/// 无头模式下的 CJK 双宽感知单行文本逻辑宽度估算（逻辑像素）。
#[must_use]
pub fn estimate_headless_text_width(text: &str, font_size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    text.chars()
        .map(|ch| estimate_headless_char_width(ch, font_size))
        .sum()
}

/// 无头模式下的 CJK 双宽感知单行文本尺寸估算 `(width, line_height)`。
#[must_use]
pub fn estimate_headless_text_size(text: &str, font_size: f32) -> Vec2 {
    let size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        11.0
    };
    Vec2::new(estimate_headless_text_width(text, size), size * 1.35)
}

/// 基于真实 [`TextCtx`]（或无头 CJK 双宽感知回退）测量单行文本逻辑尺寸。
#[must_use]
pub fn measure_text_line(
    text_ctx: Option<&mut TextCtx<'_>>,
    text: &str,
    font_size: f32,
    weight: u16,
) -> Vec2 {
    let size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        11.0
    };
    if let Some(ctx) = text_ctx {
        ctx.measure_line(text, size, weight)
    } else {
        estimate_headless_text_size(text, size)
    }
}

/// 基于真实 [`TextCtx`]（或无头 CJK 双宽感知回退）测量在 `max_width` 内软折行后的多行文本尺寸。
#[must_use]
pub fn measure_text_multiline(
    mut text_ctx: Option<&mut TextCtx<'_>>,
    text: &str,
    font_size: f32,
    weight: u16,
    max_width: f32,
) -> Vec2 {
    let size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        11.0
    };
    let line_h = size * 1.35;
    if text.is_empty() {
        return Vec2::new(0.0, line_h);
    }
    let wrap_w = if max_width.is_finite() && max_width > size {
        max_width
    } else {
        f32::INFINITY
    };

    let mut total_lines = 0usize;
    let mut widest = 0.0_f32;
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            total_lines += 1;
            continue;
        }
        let full_w = measure_text_line(text_ctx.as_deref_mut(), raw_line, size, weight).x;
        if full_w <= wrap_w {
            total_lines += 1;
            widest = widest.max(full_w);
            continue;
        }
        let mut line_w = 0.0_f32;
        let mut lines_in_para = 1usize;
        for ch in raw_line.chars() {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            let cw = if let Some(ctx) = text_ctx.as_deref_mut() {
                ctx.measure_line(s, size, weight).x
            } else {
                estimate_headless_char_width(ch, size)
            };
            if line_w > 0.0 && line_w + cw > wrap_w {
                widest = widest.max(line_w);
                line_w = cw;
                lines_in_para += 1;
            } else {
                line_w += cw;
            }
        }
        widest = widest.max(line_w);
        total_lines += lines_in_para;
    }

    Vec2::new(widest, (total_lines.max(1) as f32) * line_h)
}

/// 基于真实 [`TextCtx`]（或无头 CJK 双宽感知回退）在 `max_width` 内对单行文本执行省略截断。
#[must_use]
pub fn ellipsize_text_line(
    text_ctx: Option<&mut TextCtx<'_>>,
    text: &str,
    font_size: f32,
    weight: u16,
    max_width: f32,
) -> String {
    if !max_width.is_finite() || max_width <= 0.0 || text.is_empty() {
        return String::new();
    }
    let size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        11.0
    };
    if let Some(ctx) = text_ctx {
        return ctx.ellipsize_line(text, size, weight, max_width);
    }
    if estimate_headless_text_width(text, size) <= max_width {
        return text.to_owned();
    }
    let ellipsis_w = estimate_headless_char_width('…', size);
    if ellipsis_w > max_width {
        return String::new();
    }
    let mut acc = 0.0_f32;
    let mut out = String::new();
    for ch in text.chars() {
        let cw = estimate_headless_char_width(ch, size);
        if acc + cw + ellipsis_w > max_width {
            break;
        }
        acc += cw;
        out.push(ch);
    }
    out.push('…');
    out
}

/// 基于真实 [`TextCtx`]（或无头 CJK 双宽感知回退）按 `max_width` 将文本软折行为多行字符串。
#[must_use]
pub fn wrap_text_lines(
    mut text_ctx: Option<&mut TextCtx<'_>>,
    text: &str,
    font_size: f32,
    weight: u16,
    max_width: f32,
) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        11.0
    };
    let wrap_w = if max_width.is_finite() && max_width > size {
        max_width
    } else {
        f32::INFINITY
    };

    let mut lines = Vec::new();
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let full_w = measure_text_line(text_ctx.as_deref_mut(), raw_line, size, weight).x;
        if full_w <= wrap_w {
            lines.push(raw_line.to_owned());
            continue;
        }
        let mut current = String::new();
        let mut current_w = 0.0_f32;
        for ch in raw_line.chars() {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            let cw = if let Some(ctx) = text_ctx.as_deref_mut() {
                ctx.measure_line(s, size, weight).x
            } else {
                estimate_headless_char_width(ch, size)
            };
            if !current.is_empty() && current_w + cw > wrap_w {
                lines.push(current.trim_end().to_owned());
                current.clear();
                current_w = 0.0;
                if ch == ' ' {
                    continue;
                }
            }
            current.push(ch);
            current_w += cw;
        }
        if !current.is_empty() {
            lines.push(current.trim_end().to_owned());
        }
    }
    if lines.is_empty() {
        lines.push(text.to_owned());
    }
    lines
}

/// 基于真实 [`TextCtx`] 在 `rect` 内对齐排版并光栅化单行文本（无头模式下返回空字形切片）。
#[must_use]
pub fn shape_text_line(
    text_ctx: Option<&mut TextCtx<'_>>,
    text: &str,
    rect: Rect,
    font_size: f32,
    weight: u16,
    align_x: AlignX,
    align_y: AlignY,
) -> Vec<GlyphQuad> {
    if text.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Vec::new();
    }
    let Some(ctx) = text_ctx else {
        return Vec::new();
    };
    ctx.shape_line(text, rect, font_size, weight, align_x, align_y)
}

/// 将子组件深度平稳映射到 DevTools 面板保留 Z 区间 `[DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX]`。
#[inline]
#[must_use]
pub fn map_devtools_panel_z(z_base: u16, raw_z: u16, raw_min_z: u16) -> u16 {
    let base = z_base.clamp(DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX);
    base.saturating_add(raw_z.saturating_sub(raw_min_z))
        .clamp(DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX)
}

/// 检查视图无头焦点视觉条目（将焦点节点标识、视觉规格与可选裁剪矩形绑定，供 Focus Adorner Pass 消费）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DevToolsFocusVisualEntry {
    /// 声明该焦点环的节点稳定标识（与 [`FocusTree`] 中节点键一致）。
    pub focus_id: FocusId,
    /// 双层焦点环视觉规格（几何矩形、圆角与外扩/内缩边距）。
    pub spec: FocusVisualSpec,
    /// 可选滚动或面板裁剪矩形（为空时采用 `CLIP_NONE`）。
    pub clip_rect: Option<Rect>,
}

/// 检查视图无头焦点合流载荷（编译期 `#[must_use]` 防静默丢弃，遵循 ADR-0087）。
#[must_use = "FocusPayload must be consumed by the focus tree replay and Focus Adorner pass"]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FocusPayload {
    /// 声明式焦点树发射指令（`BeginScope` / `Node` / `EndScope`）。
    pub focus_emits: Vec<FocusEmit>,
    /// 本次合流产出的控件焦点视觉规格列表。
    pub focus_visuals: Vec<DevToolsFocusVisualEntry>,
}

impl FocusPayload {
    /// 构造空的无头焦点合流载荷。
    pub const fn new() -> Self {
        Self {
            focus_emits: Vec::new(),
            focus_visuals: Vec::new(),
        }
    }

    /// 返回载荷是否同时不含焦点树指令与焦点视觉条目。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.focus_emits.is_empty() && self.focus_visuals.is_empty()
    }

    /// 追加单条焦点树发射指令。
    pub fn push_emit(&mut self, emit: FocusEmit) {
        self.focus_emits.push(emit);
    }

    /// 打开一个焦点作用域。
    pub fn begin_scope(&mut self, scope: FocusScope) {
        self.focus_emits.push(FocusEmit::BeginScope(scope));
    }

    /// 关闭当前栈顶焦点作用域。
    pub fn end_scope(&mut self) {
        self.focus_emits.push(FocusEmit::EndScope);
    }

    /// 追加一个焦点节点。
    pub fn push_node(&mut self, node: FocusNode) {
        self.focus_emits.push(FocusEmit::Node(node));
    }

    /// 登记一条焦点视觉规格（若同 `focus_id` 已存在则覆盖为最新规格）。
    pub fn push_visual(
        &mut self,
        focus_id: FocusId,
        spec: FocusVisualSpec,
        clip_rect: Option<Rect>,
    ) {
        if let Some(existing) = self
            .focus_visuals
            .iter_mut()
            .find(|entry| entry.focus_id == focus_id)
        {
            existing.spec = spec;
            existing.clip_rect = clip_rect;
        } else {
            self.focus_visuals.push(DevToolsFocusVisualEntry {
                focus_id,
                spec,
                clip_rect,
            });
        }
    }

    /// 合并另一份 [`FocusPayload`]（按顺序追加指令并去重更新视觉规格）。
    pub fn extend(&mut self, other: Self) {
        self.focus_emits.extend(other.focus_emits);
        for visual in other.focus_visuals {
            self.push_visual(visual.focus_id, visual.spec, visual.clip_rect);
        }
    }

    /// 按声明顺序将 `focus_emits` 回放写入目标 [`FocusTree`]，并自动闭合未配对作用域。
    pub fn replay_into(&self, tree: &mut FocusTree) {
        let mut scope_depth = 0usize;
        for emit in &self.focus_emits {
            match *emit {
                FocusEmit::BeginScope(scope) => {
                    tree.begin_scope(scope);
                    scope_depth = scope_depth.saturating_add(1);
                }
                FocusEmit::EndScope => {
                    if scope_depth > 0 {
                        tree.end_scope();
                        scope_depth -= 1;
                    }
                }
                FocusEmit::Node(node) => {
                    tree.push_node(node);
                }
            }
        }
        while scope_depth > 0 {
            tree.end_scope();
            scope_depth -= 1;
        }
    }

    /// 查询指定焦点节点对应的视觉规格条目。
    #[must_use]
    pub fn find_visual(&self, focus_id: FocusId) -> Option<&DevToolsFocusVisualEntry> {
        self.focus_visuals
            .iter()
            .find(|entry| entry.focus_id == focus_id)
    }
}

/// DevTools 原生组件适配器：零 `UiWorld` 污染（ADR-0080）合流 `unbound-widgets` 纯发射器输出。
pub struct DevToolsWidgetAdapter<'a, 't> {
    target: &'a mut WidgetOutput,
    text_ctx: Option<&'a mut TextCtx<'t>>,
    surface_ctx: SurfaceContext,
}

impl<'a, 't> DevToolsWidgetAdapter<'a, 't> {
    /// 以真实 [`TextCtx`] 构造适配器，所有文本测量与塑形直通框架引擎。
    #[must_use]
    pub fn with_text_ctx(target: &'a mut WidgetOutput, text_ctx: &'a mut TextCtx<'t>) -> Self {
        Self {
            target,
            text_ctx: Some(text_ctx),
            surface_ctx: SurfaceContext::default(),
        }
    }

    /// 构造无头测试适配器（使用 CJK 双宽感知回退宽度估算，零字体光栅化依赖）。
    #[must_use]
    pub fn headless(target: &'a mut WidgetOutput) -> Self {
        Self {
            target,
            text_ctx: None,
            surface_ctx: SurfaceContext::default(),
        }
    }

    /// 从可选 [`TextCtx`] 构造适配器。
    #[must_use]
    pub fn new(target: &'a mut WidgetOutput, text_ctx: Option<&'a mut TextCtx<'t>>) -> Self {
        Self {
            target,
            text_ctx,
            surface_ctx: SurfaceContext::default(),
        }
    }

    /// 设置当前表面材质解析上下文（响应主题模式、[`SurfaceStyle`] 与系统透明策略）。
    #[must_use]
    pub fn with_surface_context(mut self, surface_ctx: SurfaceContext) -> Self {
        self.surface_ctx = surface_ctx;
        self
    }

    /// 访问目标 [`WidgetOutput`] 只读引用。
    #[must_use]
    pub fn output(&self) -> &WidgetOutput {
        self.target
    }

    /// 访问目标 [`WidgetOutput`] 可变引用。
    pub fn output_mut(&mut self) -> &mut WidgetOutput {
        self.target
    }

    /// 测量单行文本逻辑尺寸（优先使用真实 `TextCtx`，否则回退 CJK 双宽感知估算）。
    #[must_use]
    pub fn measure_line(&mut self, text: &str, font_size: f32, weight: u16) -> Vec2 {
        measure_text_line(self.text_ctx.as_deref_mut(), text, font_size, weight)
    }

    /// 测量在 `max_width` 内折行后的多行文本逻辑尺寸。
    #[must_use]
    pub fn measure_multiline(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: f32,
    ) -> Vec2 {
        measure_text_multiline(
            self.text_ctx.as_deref_mut(),
            text,
            font_size,
            weight,
            max_width,
        )
    }

    /// 在 `max_width` 内对单行文本执行省略截断。
    #[must_use]
    pub fn ellipsize_line(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: f32,
    ) -> String {
        ellipsize_text_line(
            self.text_ctx.as_deref_mut(),
            text,
            font_size,
            weight,
            max_width,
        )
    }

    /// 在 `rect` 内对齐排版并光栅化单行文本。
    #[must_use]
    pub fn shape_line(
        &mut self,
        text: &str,
        rect: Rect,
        font_size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Vec<GlyphQuad> {
        shape_text_line(
            self.text_ctx.as_deref_mut(),
            text,
            rect,
            font_size,
            weight,
            align_x,
            align_y,
        )
    }

    /// 将任意 `unbound-widgets` 纯发射器产出的 [`WidgetOutput`] 合流至 DevTools 目标输出：
    /// 1. 经 [`WidgetOutput::primitive_uses_payload`] 重定位全部载荷索引；
    /// 2. 重定位并合流 `clips`、`transforms`、`inspector_params`、`icons` 与 `overlays`；
    /// 3. 将所有图元、图标与浮层 `z` 平移映射进 `65_200..=65_535`；
    /// 4. 将 `hit` / `sub_hits` / 浮层热区统一抬升至 [`DEBUG_LAYER`]（`255`）；
    /// 5. 将 `scroll_areas` 统一标记为 [`DEBUG_LAYER`] 与 [`ScrollPersistence::Ephemeral`]。
    pub fn merge_output(&mut self, child: WidgetOutput, z_base: u16) -> FocusPayload {
        self.merge_output_clipped(child, z_base, None)
    }

    /// 将任意 `unbound-widgets` 纯发射器产出的 [`WidgetOutput`] 合流至 DevTools 目标输出，
    /// 并可选对所有热区施加裁剪矩形 `hit_clip`；同时按适配器当前 [`SurfaceContext`]
    /// 解析声明式 [`SurfaceChrome`]（保留标准 `SurfaceChrome::overlay` 材质响应与 `ZBand` 语义分区）；
    /// 强制提取并返回 `#[must_use]` [`FocusPayload`]（包含 `focus_emits` 与 `focus_visual`），
    /// 严禁静默丢弃焦点元数据（ADR-0087）。
    pub fn merge_output_clipped(
        &mut self,
        mut child: WidgetOutput,
        z_base: u16,
        hit_clip: Option<ClipRect>,
    ) -> FocusPayload {
        let mut focus_payload = FocusPayload::new();
        let child_clip_rect = hit_clip.map(|clip| clip.rect);
        let primary_focus_id = child
            .hit
            .as_ref()
            .map(|h| FocusId::new(h.node))
            .or_else(|| {
                child.focus_emits.iter().find_map(|emit| match *emit {
                    FocusEmit::Node(node) => Some(node.id),
                    _ => None,
                })
            })
            .or_else(|| child.sub_hits.first().map(|h| FocusId::new(h.node)));
        focus_payload
            .focus_emits
            .extend(child.focus_emits.drain(..));
        if let Some(spec) = child.focus_visual.take()
            && let Some(fid) = primary_focus_id
        {
            focus_payload.push_visual(fid, spec, child_clip_rect);
        }
        let base_z = z_base.clamp(DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX);
        let payload_base = u32::try_from(self.target.payloads.len()).unwrap_or(u32::MAX);
        let clip_base = u32::try_from(self.target.clips.len()).unwrap_or(CLIP_NONE - 1);
        let transform_base = u32::try_from(self.target.transforms.len()).unwrap_or(u32::MAX);
        let surface_ctx = self.surface_ctx;

        let raw_min_z = child
            .primitives
            .iter()
            .map(GpuPrimitiveInstance::depth_u16)
            .chain(child.icons.iter().map(|cmd| cmd.options.z))
            .chain(child.surfaces.iter().map(|sc| sc.z))
            .min()
            .unwrap_or(0);

        let mut materialized_surfaces = Vec::new();
        for sc in child.surfaces.drain(..) {
            let resolved = sc.resolve(surface_ctx);
            for mut prim in resolved.primitives {
                let mapped_z = map_devtools_panel_z(base_z, prim.depth_u16(), raw_min_z);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(mapped_z, prim.opacity());
                materialized_surfaces.push(prim);
            }
        }

        for prim in &mut child.primitives {
            let mapped_z = map_devtools_panel_z(base_z, prim.depth_u16(), raw_min_z);
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(mapped_z, prim.opacity());
            if payload_base != 0 && WidgetOutput::primitive_uses_payload(prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
            if transform_base != 0 {
                let raw_idx = prim.transform_index();
                if raw_idx != 0 {
                    let anim_bit = prim.transform_idx & TRANSFORM_ANIMATED_BIT;
                    prim.transform_idx =
                        anim_bit | (raw_idx.saturating_add(transform_base) & TRANSFORM_INDEX_MASK);
                }
            }
        }

        if !child.inspector_params.is_empty() {
            let inspector_base =
                u32::try_from(self.target.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_base != 0 {
                for payload in &mut child.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
                for overlay in &mut child.overlays {
                    for payload in &mut overlay.payloads {
                        if let Some(idx) = payload.image_extended_inspector_idx() {
                            *payload = payload
                                .with_extended_inspector_idx(idx.saturating_add(inspector_base));
                        }
                    }
                }
            }
            self.target.inspector_params.extend(child.inspector_params);
        }

        for cmd in &mut child.icons {
            cmd.options.z = map_devtools_panel_z(base_z, cmd.options.z, raw_min_z);
            if clip_base != 0 && cmd.clip_idx != CLIP_NONE {
                cmd.clip_idx = cmd.clip_idx.saturating_add(clip_base);
            }
            if transform_base != 0 {
                let raw_idx = cmd.transform_idx & TRANSFORM_INDEX_MASK;
                if raw_idx != 0 {
                    let anim_bit = cmd.transform_idx & TRANSFORM_ANIMATED_BIT;
                    cmd.transform_idx =
                        anim_bit | (raw_idx.saturating_add(transform_base) & TRANSFORM_INDEX_MASK);
                }
            }
        }

        let hit_min_z = child
            .hit
            .iter()
            .chain(child.sub_hits.iter())
            .map(|r| r.z)
            .min()
            .unwrap_or(0);
        if let Some(mut hit) = child.hit {
            hit.layer = DEBUG_LAYER;
            hit.z = u32::from(base_z)
                .saturating_add(hit.z.saturating_sub(hit_min_z))
                .clamp(
                    u32::from(DEVTOOLS_PANEL_Z_BASE),
                    u32::from(DEVTOOLS_PANEL_Z_MAX),
                );
            if let Some(clip) = hit_clip {
                hit = hit.with_clip(clip);
            }
            self.target.sub_hits.push(hit);
        }
        for mut sub in child.sub_hits {
            sub.layer = DEBUG_LAYER;
            sub.z = u32::from(base_z)
                .saturating_add(sub.z.saturating_sub(hit_min_z))
                .clamp(
                    u32::from(DEVTOOLS_PANEL_Z_BASE),
                    u32::from(DEVTOOLS_PANEL_Z_MAX),
                );
            if let Some(clip) = hit_clip {
                sub = sub.with_clip(clip);
            }
            self.target.sub_hits.push(sub);
        }

        // 合流浮层并统一将浮层图元、图标与热区抬升至 DevTools 保留 Z 段与 DEBUG_LAYER。
        let overlay_z_base = base_z
            .saturating_add(16)
            .clamp(DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX);
        for mut ov in child.overlays {
            let ov_surface = ov.surface_chrome.take();
            let ov_min_z = ov
                .primitives
                .iter()
                .map(GpuPrimitiveInstance::depth_u16)
                .chain(ov.icons.iter().map(|c| c.options.z))
                .chain(ov_surface.iter().map(|sc| sc.z))
                .min()
                .unwrap_or(0);
            for prim in &mut ov.primitives {
                let mapped_z = map_devtools_panel_z(overlay_z_base, prim.depth_u16(), ov_min_z);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(mapped_z, prim.opacity());
                if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                    prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
                }
            }
            if let Some(sc) = ov_surface {
                let resolved = sc.resolve(surface_ctx);
                let mut bg = Vec::with_capacity(resolved.primitives.len());
                for mut prim in resolved.primitives {
                    let mapped_z = map_devtools_panel_z(overlay_z_base, prim.depth_u16(), ov_min_z);
                    prim.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(mapped_z, prim.opacity());
                    bg.push(prim);
                }
                if !bg.is_empty() {
                    bg.extend(ov.primitives);
                    ov.primitives = bg;
                }
            }
            for cmd in &mut ov.icons {
                cmd.options.z = map_devtools_panel_z(overlay_z_base, cmd.options.z, ov_min_z);
                if clip_base != 0 && cmd.clip_idx != CLIP_NONE {
                    cmd.clip_idx = cmd.clip_idx.saturating_add(clip_base);
                }
            }
            let ov_hit_min_z = ov.hits.iter().map(|r| r.z).min().unwrap_or(0);
            for hit in &mut ov.hits {
                hit.layer = DEBUG_LAYER;
                hit.z = u32::from(overlay_z_base)
                    .saturating_add(hit.z.saturating_sub(ov_hit_min_z))
                    .clamp(
                        u32::from(DEVTOOLS_PANEL_Z_BASE),
                        u32::from(DEVTOOLS_PANEL_Z_MAX),
                    );
            }
            focus_payload.focus_emits.extend(ov.focus_emits.drain(..));
            if let Some(ov_spec) = ov.focus_visual.take() {
                let ov_fid = FocusId::new(ov.key);
                focus_payload.push_visual(ov_fid, ov_spec, None);
            }
            self.target.overlays.push(ov);
        }

        // 合流滚动区：强制显式 ScrollPersistence::Ephemeral 与 DEBUG_LAYER（ADR-0062）。
        for mut area in child.scroll_areas {
            area.layer = DEBUG_LAYER;
            area.persistence = ScrollPersistence::Ephemeral;
            area.z = map_devtools_panel_z(base_z, area.z, raw_min_z);
            if clip_base != 0 && area.clip_idx != CLIP_NONE {
                area.clip_idx = area.clip_idx.saturating_add(clip_base);
            }
            self.target.scroll_areas.push(area);
        }

        self.target.primitives.extend(materialized_surfaces);
        self.target.primitives.extend(child.primitives);
        self.target.payloads.extend(child.payloads);
        self.target.clips.extend(child.clips);
        self.target.transforms.extend(child.transforms);
        self.target.icons.extend(child.icons);
        focus_payload
    }

    /// 发射框架原生 `Button` 并合流至 DevTools 输出。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_button(
        &mut self,
        node: u64,
        desc: &ButtonDesc,
        state: ControlState,
        label: &str,
        font_size: f32,
        weight: u16,
        z_base: u16,
    ) -> FocusPayload {
        let mut glyphs = self.shape_line(
            label,
            Rect::new(
                0.0,
                0.0,
                desc.rect.width().max(1.0),
                desc.rect.height().max(1.0),
            ),
            font_size,
            weight,
            AlignX::Left,
            AlignY::Top,
        );
        let out = emit_button(node, desc, state, &mut glyphs);
        self.merge_output(out, z_base)
    }

    /// 发射框架原生 `ToggleButton` 并合流至 DevTools 输出。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_toggle_button(
        &mut self,
        node: u64,
        desc: &ToggleButtonDesc,
        state: &ToggleButtonState,
        control: ControlState,
        label: Option<&str>,
        font_size: f32,
        weight: u16,
        z_base: u16,
    ) -> FocusPayload {
        let out = if let Some(text) = label {
            let glyphs = self.shape_line(
                text,
                desc.rect,
                font_size,
                weight,
                AlignX::Center,
                AlignY::Middle,
            );
            emit_toggle_button_with_glyphs(node, desc, state, control, &glyphs)
        } else {
            emit_toggle_button(node, desc, state, control)
        };
        self.merge_output(out, z_base)
    }

    /// 发射框架原生 `Tabs` 背景条与指示器并合流至 DevTools 输出。
    pub fn emit_tabs_strip(
        &mut self,
        desc: &TabsDesc,
        state: &TabsState,
        tokens: TabsTokens,
        z_base: u16,
    ) -> FocusPayload {
        let out = emit_tabs_strip(desc, state, tokens);
        self.merge_output(out, z_base)
    }

    /// 发射框架原生 `Tabs`（含各标签页控制态）并合流至 DevTools 输出。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_tabs_with_control_states(
        &mut self,
        node: u64,
        desc: &TabsDesc,
        state: &TabsState,
        resolve_tab_control: impl FnMut(usize) -> ControlState,
        resolve_close_control: impl FnMut(usize) -> ControlState,
        add_control: ControlState,
        z_base: u16,
    ) -> FocusPayload {
        let out = if let Some(ctx) = self.text_ctx.as_deref_mut() {
            emit_tabs_with_control_states(
                node,
                desc,
                state,
                ctx,
                resolve_tab_control,
                resolve_close_control,
                add_control,
            )
        } else {
            emit_tabs_strip(desc, state, TabsTokens::standard())
        };
        self.merge_output(out, z_base)
    }

    /// 发射框架原生 `TextInput` 并合流至 DevTools 输出。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_text_input(
        &mut self,
        node: u64,
        desc: &TextInputDesc,
        state: ControlState,
        edit: &TextEditState,
        visual: &TextInputVisual,
        display_text: &str,
        font_size: f32,
        weight: u16,
        z_base: u16,
    ) -> FocusPayload {
        let mut glyphs = self.shape_line(
            display_text,
            Rect::new(
                desc.rect.origin.x + 8.0,
                desc.rect.origin.y,
                (desc.rect.width() - 16.0).max(1.0),
                desc.rect.height().max(1.0),
            ),
            font_size,
            weight,
            AlignX::Left,
            AlignY::Middle,
        );
        let out = emit_text_input(node, desc, state, edit, visual, &mut glyphs);
        self.merge_output(out, z_base)
    }

    /// 发射框架原生 `Select`（有 `TextCtx` 时自动走 `shape_and_emit_select`）并合流至 DevTools 输出。
    pub fn emit_select(
        &mut self,
        node: u64,
        desc: &SelectDesc,
        state: &SelectState,
        control: ControlState,
        z_base: u16,
    ) -> FocusPayload {
        let out = if let Some(ctx) = self.text_ctx.as_deref_mut() {
            shape_and_emit_select(node, desc, state, control, ctx)
        } else {
            emit_select_with_glyphs(node, desc, state, control, &[])
        };
        self.merge_output(out, z_base)
    }

    /// 发射框架原生 `Menu` / 上下文菜单并合流至 DevTools 输出，返回伴随 [`OverlayEntry`]。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_context_menu(
        &mut self,
        node: u64,
        anchor_node: u64,
        desc: &MenuDesc,
        state: &MenuState,
        control: ControlState,
        row_phases: &[PointerPhase],
        label_font_size: f32,
        z_base: u16,
    ) -> (OverlayEntry, FocusPayload) {
        let (out, entry) = if let Some(ctx) = self.text_ctx.as_deref_mut() {
            emit_menu_with_text_ctx(
                node,
                anchor_node,
                desc,
                state,
                control,
                row_phases,
                label_font_size,
                ctx,
            )
        } else {
            emit_menu(node, anchor_node, desc, state, control)
        };
        let fp = self.merge_output(out, z_base);
        (entry, fp)
    }

    /// 发射框架原生 `Badge` 并合流至 DevTools 输出。
    pub fn emit_badge(
        &mut self,
        desc: &BadgeDesc,
        label: &str,
        font_size: f32,
        weight: u16,
        z_base: u16,
    ) -> FocusPayload {
        let glyphs = self.shape_line(
            label,
            desc.rect,
            font_size,
            weight,
            AlignX::Center,
            AlignY::Middle,
        );
        let out = emit_badge(desc, &glyphs);
        self.merge_output(out, z_base)
    }

    /// 发射框架原生 `Tooltip` 并合流至 DevTools 输出，返回伴随 [`OverlayEntry`]。
    pub fn emit_tooltip(
        &mut self,
        node: u64,
        anchor_node: u64,
        desc: &TooltipDesc,
        state: ControlState,
        z_base: u16,
    ) -> (OverlayEntry, FocusPayload) {
        let (out, entry) = emit_tooltip(node, anchor_node, desc, state);
        let fp = self.merge_output(out, z_base);
        (entry, fp)
    }

    /// 发射框架原生 `Toast` 并合流至 DevTools 输出。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_toast(
        &mut self,
        node: u64,
        entry: &ToastEntry,
        rect: Rect,
        text: &str,
        font_size: f32,
        weight: u16,
        control: ControlState,
        z_base: u16,
    ) -> FocusPayload {
        let glyphs = self.shape_line(text, rect, font_size, weight, AlignX::Left, AlignY::Middle);
        let toast_out = emit_toast(node, entry, rect, &glyphs, control);
        self.merge_output(toast_out.output, z_base)
    }

    /// 以调用方预塑形字形发射框架原生 `Toast` 并合流至 DevTools 输出。
    pub fn emit_toast_with_glyphs(
        &mut self,
        node: u64,
        entry: &ToastEntry,
        rect: Rect,
        glyphs: &[GlyphQuad],
        control: ControlState,
        z_base: u16,
    ) -> FocusPayload {
        let toast_out = emit_toast(node, entry, rect, glyphs, control);
        self.merge_output(toast_out.output, z_base)
    }

    /// 发射框架原生按需叠加 `ScrollBar`（[`emit_scrollbar`]）并合流至 DevTools 输出，
    /// 统一抬升图元 Z 至 `65_200..=65_535` 并将轨道/滑块命中热区抬升至 [`DEBUG_LAYER`]。
    pub fn emit_scrollbar(
        &mut self,
        owner_node: u64,
        desc: &ScrollBarDesc,
        z_base: u16,
    ) -> (ScrollBarOutput, FocusPayload) {
        let mut bar_out = emit_scrollbar(owner_node, desc);
        if bar_out.is_empty() {
            return (bar_out, FocusPayload::new());
        }
        let mut out = core::mem::take(&mut bar_out.output);
        out.sub_hits.extend(bar_out.hits.iter().cloned());
        let fp = self.merge_output(out, z_base);
        (bar_out, fp)
    }

    /// 以调用方预塑形字形发射框架原生 `Button`（兼容 `TextCtx` 与测试 `shaper` 探针）。
    pub fn emit_button_with_glyphs(
        &mut self,
        node: u64,
        desc: &ButtonDesc,
        state: ControlState,
        glyphs: &mut [GlyphQuad],
        z_base: u16,
        hit_clip: Option<ClipRect>,
    ) -> FocusPayload {
        let out = emit_button(node, desc, state, glyphs);
        self.merge_output_clipped(out, z_base, hit_clip)
    }

    /// 以显式颜色令牌与调用方预塑形字形发射框架原生 `Button`（用于激活态软主色等语义覆写）。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_button_with_tokens_and_glyphs(
        &mut self,
        node: u64,
        desc: &ButtonDesc,
        state: ControlState,
        tokens: ButtonTokens,
        glyphs: &mut [GlyphQuad],
        z_base: u16,
        hit_clip: Option<ClipRect>,
    ) -> FocusPayload {
        let out = emit_button_with_tokens(node, desc, state, tokens, glyphs);
        self.merge_output_clipped(out, z_base, hit_clip)
    }

    /// 以调用方预塑形字形发射框架原生 `ToggleButton`（兼容 `TextCtx` 与测试 `shaper` 探针）。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_toggle_button_with_glyphs(
        &mut self,
        node: u64,
        desc: &ToggleButtonDesc,
        state: &ToggleButtonState,
        control: ControlState,
        glyphs: &[GlyphQuad],
        z_base: u16,
        hit_clip: Option<ClipRect>,
    ) -> FocusPayload {
        let out = emit_toggle_button_with_glyphs(node, desc, state, control, glyphs);
        self.merge_output_clipped(out, z_base, hit_clip)
    }

    /// 以调用方预塑形字形发射框架原生 `Badge`（兼容 `TextCtx` 与测试 `shaper` 探针）。
    pub fn emit_badge_with_glyphs(
        &mut self,
        desc: &BadgeDesc,
        glyphs: &[GlyphQuad],
        z_base: u16,
    ) -> FocusPayload {
        let out = emit_badge(desc, glyphs);
        self.merge_output(out, z_base)
    }

    /// 以调用方预塑形字形发射框架原生 `TextInput`（兼容 `TextCtx` 与测试 `shaper` 探针）。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_text_input_with_glyphs(
        &mut self,
        node: u64,
        desc: &TextInputDesc,
        state: ControlState,
        edit: &TextEditState,
        visual: &TextInputVisual,
        glyphs: &mut [GlyphQuad],
        z_base: u16,
        hit_clip: Option<ClipRect>,
    ) -> FocusPayload {
        let out = emit_text_input(node, desc, state, edit, visual, glyphs);
        self.merge_output_clipped(out, z_base, hit_clip)
    }

    /// 以调用方预塑形行字形与 DevTools 稳定热区键发射框架原生不透明 `Menu`。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_menu_with_rows_and_keys(
        &mut self,
        node: u64,
        anchor_node: u64,
        desc: &MenuDesc,
        state: &MenuState,
        control: ControlState,
        rows: &[MenuItemRenderRow<'_>],
        item_keys: &[Option<u64>],
        z_base: u16,
    ) -> (OverlayEntry, FocusPayload) {
        let (mut out, entry) = emit_menu_with_rows(node, anchor_node, desc, state, control, rows);
        for sub in &mut out.sub_hits {
            for (idx, custom_key) in item_keys.iter().enumerate() {
                if let Some(key) = *custom_key {
                    if sub.node == menu_item_node(node, idx) {
                        sub.node = key;
                        break;
                    }
                }
            }
        }
        let fp = self.merge_output(out, z_base);
        (entry, fp)
    }

    /// 通过框架原生 [`emit_tooltip`] + 自动软折行发射多行不越框 `Tooltip`。
    #[expect(clippy::too_many_arguments)]
    pub fn emit_tooltip_wrapped(
        &mut self,
        node: u64,
        anchor_node: u64,
        anchor_rect: Rect,
        bounds: Rect,
        text: &str,
        z_base: u16,
        mut shape_line: impl FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
    ) -> Option<(Rect, OverlayEntry, FocusPayload)> {
        if text.is_empty() || bounds.size.x <= 8.0 || bounds.size.y <= 8.0 {
            return None;
        }
        let max_bubble_w = (bounds.size.x - 16.0).clamp(96.0, TOOLTIP_MAX_WIDTH);
        let max_text_w = (max_bubble_w - 18.0).max(64.0);
        let lines = wrap_text_lines(
            self.text_ctx.as_deref_mut(),
            text,
            TOOLTIP_FONT_SIZE,
            500,
            max_text_w,
        );
        if lines.is_empty() {
            return None;
        }
        let mut widest = 0.0_f32;
        for line in &lines {
            let w = self.measure_line(line, TOOLTIP_FONT_SIZE, 500).x;
            widest = widest.max(w);
        }
        let content_w = widest.ceil().clamp(24.0, max_text_w);
        let content_h = (lines.len() as f32) * TOOLTIP_LINE_HEIGHT;
        let desc = TooltipDesc::rich(anchor_rect, bounds, Vec2::new(content_w, content_h))
            .with_label(text)
            .with_placement(Placement::Bottom)
            .with_max_width(max_bubble_w);
        let layout = desc.layout();
        let (out, entry) = emit_tooltip(node, anchor_node, &desc, ControlState::default());
        let fp = self.merge_output(out, z_base);

        let text_z = z_base
            .saturating_add(4)
            .clamp(DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX);
        for (idx, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let line_rect = Rect::new(
                layout.content_rect.origin.x,
                layout.content_rect.origin.y + (idx as f32) * TOOLTIP_LINE_HEIGHT,
                layout.content_rect.size.x,
                TOOLTIP_LINE_HEIGHT,
            );
            let glyphs = shape_line(
                line,
                line_rect,
                TOOLTIP_FONT_SIZE,
                500,
                AlignX::Left,
                AlignY::Middle,
            );
            if !glyphs.is_empty() {
                emit_glyphs(
                    &glyphs,
                    Token::TEXT_PRIMARY,
                    text_z,
                    &mut self.target.primitives,
                    &mut self.target.payloads,
                );
            }
        }
        Some((layout.outer_rect, entry, fp))
    }
}

#[cfg(test)]
mod tests {
    use unbound_gpu::data::{GpuClipNode, GpuPayload, PrimFlags};
    use unbound_input::{DEBUG_LAYER, HitRegion};
    use unbound_math::Rect;
    use unbound_theme::Token;
    use unbound_widgets::OverlaySurface;
    use unbound_widgets::primitive::surface;
    use unbound_widgets::scroll::{
        ScrollBarDesc, ScrollPersistence, ScrollableArea, ScrollbarAxis, scrollbar_thumb_node,
        scrollbar_track_node,
    };
    use unbound_widgets::{BadgeDesc, ButtonDesc, ControlState, WidgetOutput};

    use super::{
        DevToolsWidgetAdapter, ellipsize_text_line, estimate_headless_text_width,
        measure_text_multiline,
    };
    use crate::{DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX};

    #[test]
    fn adapter_relocates_all_payload_types_clips_overlays_and_lifts_z_and_hits() {
        let mut target = WidgetOutput::default();
        target
            .payloads
            .push(GpuPayload::curve([0.0, 0.0], [1.0, 1.0], [2.0, 2.0], 1.0));
        target
            .payloads
            .push(GpuPayload::curve([0.0, 0.0], [1.0, 1.0], [2.0, 2.0], 1.0));
        target
            .clips
            .push(GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]));

        let mut child = WidgetOutput::default();
        let child_clip = child.push_clip(GpuClipNode::from_aabb([10.0, 10.0, 80.0, 80.0]));
        assert_eq!(child_clip, 0);

        let mut img_prim = surface(Rect::new(12.0, 12.0, 48.0, 48.0), 0.0, Token::SURFACE, 10);
        img_prim.prim_type_and_flags = (img_prim.prim_type_and_flags & 0xFFFF_0000)
            | (unbound_gpu::data::PrimType::Image as u32);
        img_prim.extra_payload_idx = child.payloads.len() as u32;
        child
            .payloads
            .push(GpuPayload::curve([0.0, 0.0], [1.0, 1.0], [2.0, 2.0], 1.0));
        img_prim.clip_idx = child_clip;
        child.primitives.push(img_prim);

        let mut checker_prim = surface(Rect::new(12.0, 12.0, 48.0, 48.0), 0.0, Token::SURFACE, 12);
        checker_prim.prim_type_and_flags |= u32::from(PrimFlags::CHECKERBOARD.bits()) << 16;
        checker_prim.extra_payload_idx = child.payloads.len() as u32;
        child
            .payloads
            .push(GpuPayload::curve([0.0, 0.0], [1.0, 1.0], [2.0, 2.0], 1.0));
        child.primitives.push(checker_prim);

        child.hit = Some(HitRegion::ui(9001, 5, Rect::new(10.0, 10.0, 50.0, 50.0)));
        child.sub_hits.push(HitRegion::new(
            9002,
            1,
            10,
            Rect::new(60.0, 10.0, 12.0, 50.0),
        ));
        child.scroll_areas.push(ScrollableArea::vertical(
            9003,
            Rect::new(10.0, 10.0, 50.0, 50.0),
            200.0,
            ScrollPersistence::Ephemeral,
        ));
        let mut ov = OverlaySurface::default();
        let mut ov_prim = surface(Rect::new(0.0, 0.0, 40.0, 20.0), 4.0, Token::SURFACE, 2);
        ov_prim.clip_idx = child_clip;
        ov.primitives.push(ov_prim);
        let mut ov_icon = unbound_widgets::IconDrawCommand::new(
            unbound_widgets::IconSource::fluent(unbound_widgets::FluentIcon::Close),
            Rect::new(4.0, 4.0, 12.0, 12.0),
            unbound_widgets::IconRenderOptions {
                size: Some(12.0),
                color: Token::TEXT_PRIMARY,
                z: 4,
                ..unbound_widgets::IconRenderOptions::default()
            },
        );
        ov_icon.clip_idx = child_clip;
        ov.icons.push(ov_icon);
        ov.hits
            .push(HitRegion::ui(9004, 2, Rect::new(0.0, 0.0, 40.0, 20.0)));
        child.overlays.push(ov);

        let mut adapter = DevToolsWidgetAdapter::headless(&mut target);
        let focus_payload = adapter.merge_output(child, DEVTOOLS_PANEL_Z_BASE + 20);
        assert!(focus_payload.is_empty());

        assert_eq!(target.payloads.len(), 4);
        assert_eq!(target.clips.len(), 2);
        assert_eq!(target.primitives.len(), 2);
        // Image 与 CHECKERBOARD 载荷索引均偏移 +2。
        assert_eq!(target.primitives[0].extra_payload_idx, 2);
        assert_eq!(target.primitives[1].extra_payload_idx, 3);
        // 局部裁剪索引偏移 +1。
        assert_eq!(target.primitives[0].clip_idx, 1);
        // 全部图元 Z 落入 DevTools 保留区间且保持相对顺序。
        assert!(target.primitives[0].depth_u16() >= DEVTOOLS_PANEL_Z_BASE);
        assert!(
            (DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX)
                .contains(&target.primitives[1].depth_u16())
        );
        assert!(target.primitives[1].depth_u16() > target.primitives[0].depth_u16());
        // 所有热区均抬升至 DEBUG_LAYER (255)。
        assert_eq!(target.sub_hits.len(), 2);
        for hit in &target.sub_hits {
            assert_eq!(hit.layer, DEBUG_LAYER);
            assert!(hit.z >= u32::from(DEVTOOLS_PANEL_Z_BASE));
            assert!(hit.z <= u32::from(DEVTOOLS_PANEL_Z_MAX));
        }
        // 浮层合流且浮层热区与图元同样抬升。
        assert_eq!(target.overlays.len(), 1);
        assert_eq!(target.overlays[0].hits[0].layer, DEBUG_LAYER);
        assert!(target.overlays[0].primitives[0].depth_u16() >= DEVTOOLS_PANEL_Z_BASE);
        assert_eq!(target.overlays[0].primitives[0].clip_idx, 1);
        assert_eq!(target.overlays[0].icons[0].clip_idx, 1);
        // 滚动区合流且强制 Ephemeral 与 DEBUG_LAYER。
        assert_eq!(target.scroll_areas.len(), 1);
        assert_eq!(target.scroll_areas[0].layer, DEBUG_LAYER);
        assert_eq!(
            target.scroll_areas[0].persistence,
            ScrollPersistence::Ephemeral
        );
    }

    #[test]
    fn adapter_emits_native_button_badge_and_scrollbar_in_debug_layer() {
        let mut target = WidgetOutput::default();
        let mut adapter = DevToolsWidgetAdapter::headless(&mut target);

        let btn = ButtonDesc::new(Rect::new(8.0, 8.0, 80.0, 26.0), "Refresh");
        let _btn_fp = adapter.emit_button(
            0xDEAD_7001_0000_0001,
            &btn,
            ControlState::default(),
            "Refresh",
            11.0,
            500,
            DEVTOOLS_PANEL_Z_BASE + 8,
        );

        let badge = BadgeDesc::new(Rect::new(96.0, 10.0, 50.0, 20.0), "INFO");
        let _badge_fp = adapter.emit_badge(&badge, "SW", 10.0, 600, DEVTOOLS_PANEL_Z_BASE + 12);

        let owner = 0xDEAD_7001_0000_0089;
        let bar = ScrollBarDesc::vertical(Rect::new(0.0, 40.0, 200.0, 120.0), 600.0, 20.0);
        let (bar_out, _bar_fp) = adapter.emit_scrollbar(owner, &bar, DEVTOOLS_PANEL_Z_BASE + 36);
        assert!(!bar_out.is_empty());

        let has_thumb = target.sub_hits.iter().any(|h| {
            h.node == scrollbar_thumb_node(owner, ScrollbarAxis::Vertical) && h.layer == DEBUG_LAYER
        });
        let has_track = target.sub_hits.iter().any(|h| {
            h.node == scrollbar_track_node(owner, ScrollbarAxis::Vertical) && h.layer == DEBUG_LAYER
        });
        assert!(has_thumb && has_track);
        assert!(target.primitives.iter().all(|p| {
            let z = p.depth_u16();
            (DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX).contains(&z)
        }));
    }

    #[test]
    fn headless_text_measurement_is_cjk_double_width_aware() {
        let ascii_w = estimate_headless_text_width("ab", 12.0);
        let cjk_w = estimate_headless_text_width("\u{4E2D}\u{6587}", 12.0);
        assert!(
            cjk_w > ascii_w * 1.4,
            "CJK width {cjk_w} should exceed ASCII width {ascii_w}"
        );

        let wrapped = measure_text_multiline(
            None,
            "\u{4E2D}\u{6587}\u{6D4B}\u{8BD5}\u{6587}\u{672C}",
            12.0,
            400,
            30.0,
        );
        assert!(wrapped.y > 12.0 * 1.35 * 2.0);

        let elided = ellipsize_text_line(
            None,
            "\u{4E2D}\u{6587}\u{6D4B}\u{8BD5}\u{957F}\u{6807}\u{9898}",
            12.0,
            400,
            40.0,
        );
        assert!(elided.ends_with('…'));
        assert!(estimate_headless_text_width(&elided, 12.0) <= 40.0 + 0.1);
    }

    #[test]
    fn adapter_resolves_overlay_surface_chrome_according_to_surface_context() {
        use unbound_theme::ThemeKind;
        use unbound_widgets::surface_chrome::{
            OverlayElevationTier, SurfaceChrome, SurfaceContext, SurfaceStyle,
        };

        let rect = Rect::new(10.0, 10.0, 160.0, 96.0);
        for (theme, style, sys_tx, expected_token, expected_opacity) in [
            (
                ThemeKind::Dark,
                SurfaceStyle::Acrylic,
                true,
                Token::ACRYLIC_TINT_TRANSIENT,
                0.38_f32,
            ),
            (
                ThemeKind::Light,
                SurfaceStyle::Acrylic,
                true,
                Token::ACRYLIC_TINT_TRANSIENT,
                0.08_f32,
            ),
            (
                ThemeKind::Dark,
                SurfaceStyle::Solid,
                true,
                Token::ACRYLIC_FALLBACK,
                1.0_f32,
            ),
            (
                ThemeKind::HighContrast,
                SurfaceStyle::Acrylic,
                true,
                Token::ACRYLIC_FALLBACK,
                1.0_f32,
            ),
        ] {
            let mut child = WidgetOutput::default();
            child.surfaces.push(
                SurfaceChrome::overlay(rect, 10)
                    .with_radius(8.0)
                    .with_elevation(OverlayElevationTier::Menu),
            );
            let mut target = WidgetOutput::default();
            let ctx = SurfaceContext {
                theme,
                style,
                system_transparency_enabled: sys_tx,
                ..SurfaceContext::default()
            };
            let _ = DevToolsWidgetAdapter::headless(&mut target)
                .with_surface_context(ctx)
                .merge_output(child, DEVTOOLS_PANEL_Z_BASE);
            assert!(target.surfaces.is_empty());
            assert!(
                !target.primitives.is_empty(),
                "expected resolved SurfaceChrome primitive for {theme:?}/{style:?}"
            );
            let bg = target.primitives[0];
            assert_eq!(bg.fill_token_or_uv, u32::from(expected_token.raw()));
            assert!((bg.opacity() - expected_opacity).abs() < 0.01);
        }
    }
}
