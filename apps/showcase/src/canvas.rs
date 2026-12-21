//! 展厅外壳的绘制表面。
//!
//! [`Canvas`] 是唯一了解图元发射、裁剪、命中区域与语义的模块。
//! 页面调用其高层方法，从不直接接触 `GpuPrimitiveInstance`，从而使外壳代码
//! 保持清晰，并将事件/几何连线集中在一处。
//!

use accesskit::Role;
use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{A11yNode, Semantics};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{ClipRect, CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphQuad, TextStyle};
use unbound_widgets::{ControlState, PointerPhase, WidgetCatalogId, WidgetOutput};

use crate::gallery::{Gallery, Labels, Palette};
use crate::target::{self, ROOT, Target};

/// 框内水平对齐方式。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AlignX {
    Start,
    Center,
    End,
}

/// 框内垂直对齐方式。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AlignY {
    Top,
    Center,
    Bottom,
}

/// 单个标识的悬停 / 按压状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Visual {
    Idle,
    Hover,
    Pressed,
    Disabled,
}

impl Visual {
    #[must_use]
    pub fn is_hovered(self) -> bool {
        matches!(self, Self::Hover)
    }
    #[must_use]
    pub fn is_pressed(self) -> bool {
        matches!(self, Self::Pressed)
    }
    #[must_use]
    pub fn is_disabled(self) -> bool {
        matches!(self, Self::Disabled)
    }
}

/// 单次页面构建的产出。
pub struct CanvasOutput {
    pub regions: Vec<HitRegion>,
    pub semantics: Semantics,
    pub focus_order: Vec<u64>,
    pub focus_emits: Vec<unbound_widgets::FocusEmit>,
    pub scroll_zones: Vec<(Rect, u8)>,
    pub ranges: Vec<RangeZone>,
    pub glyph_count: usize,
    /// 每个控件拥有的图元范围 `[start, end)`。
    ///
    /// 控件的图元是连续发射的，因此该跨度使上传路径能够识别脏切片属于*哪个控件*——
    /// 这也是悬停修补能够被证明为局部更新的原因。
    ///
    pub node_spans: FxHashMap<u64, (u32, u32)>,
    /// 本帧实际运行的真实控件发射器（覆盖率门禁）。
    pub emitted_widgets: FxHashSet<WidgetCatalogId>,
    /// 本帧经官方浮层栈登记并按 `ZBand` 分区发射的托管浮层条目（供 `Esc` 退栈与 Tooltip 仲裁）。
    pub overlay_entries: Vec<(u64, unbound_widgets::overlay::OverlayKind)>,
    /// 本帧绘制文本的连续 UTF-8 原文缓冲（供 `AppRuntime::last_frame_text_arena` 右键复制反查）。
    pub text_arena: String,
    /// 与 `text_arena` 字节偏移对应的文本命中区间列表。
    pub text_spans: Vec<unbound_app::TextHitSpan>,
    /// 本帧场景裁剪节点对应的逻辑 AABB 列表（与 `scene.clips` 下标一一对应）。
    pub clip_aabbs: Vec<[f32; 4]>,
}

/// 类似滑块的区域，其值由指针的 x 坐标推导。
#[derive(Copy, Clone, Debug)]
pub struct RangeZone {
    pub node: u64,
    pub rect: Rect,
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

/// 圆角裁剪形状：矩形及其圆角半径。
///
/// 这是 `GpuClipNode` 所携带的两个圆角槽位在 CPU 侧的孪生结构。
///
#[derive(Copy, Clone, Debug)]
struct RoundedSlot {
    rect: Rect,
    radii: [f32; 4],
    corner_n: f32,
    corner_exempt: bool,
}

/// 场景绘制器。
pub struct Canvas<'a> {
    pub scene: &'a mut Gallery,
    pub labels: &'a mut Labels,
    /// 运行时注入的单窗口共享图标图集（ADR-0078）；为空时回退到 `labels.icon_atlas`（仅供独立单测）。
    shared_icon_atlas: Option<&'a mut unbound_icons::IconAtlas>,
    /// 运行时稀疏托管的图标交互微动效控制器（ADR-0134）；为空时静态零开销解析。
    icon_motions: Option<&'a mut unbound_app::IconMotionController>,
    /// 当前帧生效的图标动效策略（由 `ShowcaseShell` 或专题区旋钮显式注入）。
    icon_motion_policy: unbound_anim::MotionPolicy,
    pub palette: &'a Palette,
    pub viewport: Rect,
    regions: Vec<HitRegion>,
    semantics: Semantics,
    focus_order: Vec<u64>,
    focus_emits: Vec<unbound_widgets::FocusEmit>,
    focus_visuals: Vec<unbound_widgets::FocusVisualSpec>,
    a11y_nodes: Vec<u64>,
    scroll_zones: Vec<(Rect, u8)>,
    ranges: Vec<RangeZone>,
    glyphs_emitted: usize,
    focused: Option<u64>,
    focus_visible: bool,
    hover: Option<u64>,
    pressed: Option<u64>,
    z: u16,
    clips: Vec<u32>,
    clip_rects: Vec<ClipRect>,
    /// 当前层级继承的圆角裁剪槽位。
    ///
    /// 槽位 0 为最内层的圆角祖先，槽位 1 为其上一层——与着色器评估的双槽位模型一致。
    /// 将它们保存在栈中（而非塞进 CPU 镜像的单个 `ClipRect` 中），意味着中间插入的
    /// 普通轴对齐裁剪不再会抹除圆角祖先。
    ///
    ///
    rounded_stack: Vec<[Option<RoundedSlot>; 2]>,
    scale: f32,
    snap: bool,
    /// 当前是否启用高对比度主题（透传至 `IconEmitContext::with_high_contrast`）。
    high_contrast: bool,
    /// 当前帧表面材质解析上下文（透传至 `SurfaceChrome::resolve`，ADR-0085）。
    surface_context: unbound_widgets::SurfaceContext,
    static_ids: u64,
    /// 本帧 `LayerTier::TransientPopup` 已分配槽位计数。
    popup_slot: u16,
    /// 本帧 `LayerTier::ModalStack` 已分配槽位计数。
    modal_slot: u16,
    /// 本帧 `LayerTier::TopMost` 已分配槽位计数。
    top_most_slot: u16,
    /// 本帧已登记的托管浮层条目（记录稳定性键与语义类别）。
    overlay_entries: Vec<(u64, unbound_widgets::overlay::OverlayKind)>,
    /// 每个控件拥有的图元范围。
    node_spans: FxHashMap<u64, (u32, u32)>,
    /// 本帧实际运行的真实 `unbound-widgets` 发射器。
    ///
    /// 编译期覆盖率门禁将每个 [`WidgetCatalogId`] 映射到演示；该集合则是运行时的半边证明——
    /// 仅手绘矩形的演示绝不会插入其 ID，因此覆盖率测试能够区分真实发射与伪造。
    ///
    ///
    emitted_widgets: FxHashSet<WidgetCatalogId>,
    /// 本帧绘制文本的连续 UTF-8 原文缓冲。
    text_arena_buf: String,
    /// 与 `text_arena_buf` 偏移一一对应的文本命中区间列表。
    text_spans_buf: Vec<unbound_app::TextHitSpan>,
}

impl<'a> Canvas<'a> {
    /// 在空场景上创建绘制器。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        scene: &'a mut Gallery,
        labels: &'a mut Labels,
        palette: &'a Palette,
        viewport: (f32, f32),
        focused: Option<u64>,
        hover: Option<u64>,
        pressed: Option<u64>,
        scale: f32,
        snap: bool,
    ) -> Self {
        let viewport = Rect::new(0.0, 0.0, viewport.0, viewport.1);
        let mut semantics = Semantics::new(ROOT);
        semantics.upsert(
            ROOT,
            A11yNode::new(Role::Window, "Unbound UI Gallery", viewport),
        );
        Self {
            scene,
            labels,
            shared_icon_atlas: None,
            icon_motions: None,
            icon_motion_policy: unbound_anim::MotionPolicy::normal(),
            palette,
            viewport,
            regions: Vec::new(),
            semantics,
            focus_order: Vec::new(),
            focus_emits: Vec::new(),
            focus_visuals: Vec::new(),
            a11y_nodes: Vec::new(),
            scroll_zones: Vec::new(),
            ranges: Vec::new(),
            glyphs_emitted: 0,
            focused,
            focus_visible: true,
            hover,
            pressed,
            z: 1,
            clips: Vec::new(),
            clip_rects: Vec::new(),
            rounded_stack: Vec::new(),
            scale: scale.max(0.25),
            snap,
            high_contrast: false,
            surface_context: unbound_widgets::SurfaceContext::default(),
            static_ids: 0,
            popup_slot: 0,
            modal_slot: 0,
            top_most_slot: 0,
            overlay_entries: Vec::new(),
            node_spans: FxHashMap::default(),
            emitted_widgets: FxHashSet::default(),
            text_arena_buf: String::new(),
            text_spans_buf: Vec::new(),
        }
    }

    /// 绑定运行时共享图标图集（ADR-0078 单窗口单一图标图集真相源）。
    #[must_use]
    pub fn with_shared_icon_atlas(mut self, icon_atlas: &'a mut unbound_icons::IconAtlas) -> Self {
        self.shared_icon_atlas = Some(icon_atlas);
        self
    }

    /// 绑定稀疏图标交互微动效控制器与显式 `MotionPolicy`（ADR-0134）。
    #[must_use]
    pub fn with_icon_motion(
        mut self,
        controller: &'a mut unbound_app::IconMotionController,
        policy: unbound_anim::MotionPolicy,
    ) -> Self {
        self.icon_motions = Some(controller);
        self.icon_motion_policy = policy;
        self
    }

    /// 设置当前帧表面材质解析上下文（ADR-0085）。
    #[must_use]
    pub const fn with_surface_context(mut self, ctx: unbound_widgets::SurfaceContext) -> Self {
        self.surface_context = ctx;
        self
    }

    /// 仅在无外部共享图集的独立模式推进本地图标图集帧时钟。
    pub fn begin_icon_frame_if_standalone(&mut self) {
        if self.shared_icon_atlas.is_none() {
            self.labels.begin_icon_frame();
        }
    }

    /// 启用或关闭高对比度图标回退模式（默认关闭，由宿主从 `ThemeKind::HighContrast` 透传）。
    #[must_use]
    pub fn with_high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = high_contrast;
        self
    }

    /// 配置当前帧是否应显示键盘焦点可见态（由运行时焦点策略门控）。
    #[must_use]
    pub fn with_focus_visible(mut self, focus_visible: bool) -> Self {
        self.focus_visible = focus_visible;
        self
    }

    /// 开启一个声明式焦点作用域并写入 `focus_emits`。
    pub fn begin_focus_scope(&mut self, scope: unbound_input::FocusScope) {
        self.focus_emits
            .push(unbound_widgets::FocusEmit::BeginScope(scope));
    }

    /// 关闭当前声明式焦点作用域。
    pub fn end_focus_scope(&mut self) {
        self.focus_emits.push(unbound_widgets::FocusEmit::EndScope);
    }

    /// 声明一个参与 `F6` / `Shift+F6` 区域循环的地标焦点作用域。
    pub fn landmark_scope(&mut self, id: unbound_input::ScopeId, build: impl FnOnce(&mut Self)) {
        self.begin_focus_scope(unbound_input::FocusScope::new(id).with_landmark(true));
        build(self);
        self.end_focus_scope();
    }

    /// 返回当前已记录的焦点发射指令数与焦点顺序长度，供壳层在保持绘制 Z 序的同时重排逻辑焦点段。
    #[must_use]
    pub fn focus_cursor(&self) -> (usize, usize) {
        (self.focus_emits.len(), self.focus_order.len())
    }

    /// 将 `[first_start..second_start]` 与 `[second_start..end]` 两段焦点发射与焦点顺序互换位置。
    pub fn swap_focus_segments(
        &mut self,
        first_start: (usize, usize),
        second_start: (usize, usize),
    ) {
        let (e1, o1) = first_start;
        let (e2, o2) = second_start;
        if e1 < e2 && e2 < self.focus_emits.len() {
            self.focus_emits[e1..].rotate_left(e2 - e1);
        }
        if o1 < o2 && o2 < self.focus_order.len() {
            self.focus_order[o1..].rotate_left(o2 - o1);
        }
    }

    /// 查询当前画布是否处于高对比度模式。
    #[must_use]
    pub fn high_contrast(&self) -> bool {
        self.high_contrast
    }

    /// 动态切换当前画布的高对比度图标模式（用于展厅局部实时预览，退出后请恢复原值）。
    pub fn set_high_contrast(&mut self, high_contrast: bool) {
        self.high_contrast = high_contrast;
    }

    /// 下一个图元将占用的索引。
    ///
    /// 手绘控件在发射第一个图元前读取此索引，并在最后一个图元后将其传给
    /// [`record_span`](Self::record_span)，从而与发射器控件一样加入跨度映射表。
    ///
    #[must_use]
    pub fn span_start(&self) -> usize {
        self.scene.primitives.len()
    }

    /// 将自 `start` 起发射的图元记录为属于 `node`。
    pub fn record_span(&mut self, node: u64, start: usize) {
        let end = self.scene.primitives.len();
        if end > start {
            self.node_spans.insert(node, (start as u32, end as u32));
        }
    }

    /// 显式记录精确的 `[start, end)` 图元跨度（用于复合控件子项的逐行悬停归因）。
    pub fn record_exact_span(&mut self, node: u64, start: usize, end: usize) {
        if end > start {
            self.node_spans.insert(node, (start as u32, end as u32));
        }
    }

    /// `node` 当前是否拥有悬停高亮。
    #[must_use]
    pub fn hovered(&self, node: u64) -> bool {
        self.hover == Some(node)
    }

    /// `node` 当前是否拥有按压高亮。
    #[must_use]
    pub fn pressed(&self, node: u64) -> bool {
        self.pressed == Some(node)
    }

    /// 当前绘制深度。
    #[must_use]
    pub fn z(&self) -> u16 {
        self.z
    }

    /// 预留下一个绘制深度。
    pub fn next_z(&mut self) -> u16 {
        let z = self.z;
        self.z = self.z.saturating_add(1);
        z
    }

    /// 在至少为 `min_z` 的浮层深度上执行局部绘制（结束后恢复原 `self.z`），
    /// 确保悬停预览卡等非阻断浮层严格位于 `DEFAULT_PRE_OVERLAY_Z_CUTOFF` 之上（ADR-0133）。
    pub fn with_z_floor(&mut self, min_z: u16, draw: impl FnOnce(&mut Self)) {
        let prev_z = self.z;
        if self.z < min_z {
            self.z = min_z;
        }
        draw(self);
        self.z = prev_z;
    }

    /// 返回指定浮层语义类别对应的官方 [`unbound_abi::LayerTier`] 分区。
    #[must_use]
    pub const fn overlay_z_band(
        kind: unbound_widgets::overlay::OverlayKind,
    ) -> unbound_abi::LayerTier {
        use unbound_abi::LayerTier;
        use unbound_widgets::overlay::OverlayKind;
        match kind {
            OverlayKind::FloatingChrome | OverlayKind::WindowOverlay => LayerTier::PageChrome,
            OverlayKind::Menu | OverlayKind::Popover => LayerTier::TransientPopup,
            OverlayKind::Modal => LayerTier::ModalStack,
            OverlayKind::Tooltip | OverlayKind::HoverPreview => LayerTier::TopMost,
            OverlayKind::Toast => LayerTier::GlobalNotice,
        }
    }

    /// 在当前帧为指定浮层类别分配符合 [`unbound_abi::LayerTier`] 契约的起始绘制深度。
    fn alloc_overlay_z(&mut self, kind: unbound_widgets::overlay::OverlayKind) -> u16 {
        use unbound_abi::LayerTier;
        use unbound_widgets::overlay::OverlayKind;
        match kind {
            OverlayKind::FloatingChrome | OverlayKind::WindowOverlay => LayerTier::PAGE_CHROME_BASE,
            OverlayKind::Menu | OverlayKind::Popover => {
                let slot = self.popup_slot;
                self.popup_slot = self.popup_slot.saturating_add(1);
                LayerTier::TRANSIENT_POPUP_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
                    .min(LayerTier::TRANSIENT_POPUP_MAX.saturating_sub(100))
            }
            OverlayKind::Modal => {
                let slot = self.modal_slot;
                self.modal_slot = self.modal_slot.saturating_add(1);
                LayerTier::MODAL_STACK_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::MODAL_STACK_STRIDE))
                    .min(LayerTier::MODAL_STACK_MAX.saturating_sub(100))
            }
            OverlayKind::Toast => LayerTier::GLOBAL_NOTICE_BASE,
            OverlayKind::Tooltip | OverlayKind::HoverPreview => {
                let slot = self.top_most_slot;
                self.top_most_slot = self.top_most_slot.saturating_add(1);
                LayerTier::TOP_MOST_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::TOP_MOST_STRIDE))
                    .min(LayerTier::TOP_MOST_MAX.saturating_sub(100))
            }
        }
    }

    /// 通过声明式 [`unbound_widgets::SurfaceChrome`] 绘制表面底板（ADR-0085）。
    pub fn surface_chrome(&mut self, chrome: unbound_widgets::SurfaceChrome) {
        let outer_clip_idx = self.clip_index();
        let resolved = chrome.resolve(self.surface_context);
        let mut first_surface_z = None;
        for mut primitive in resolved.primitives {
            let prim_z = self.next_z();
            if first_surface_z.is_none() {
                first_surface_z = Some(prim_z);
            }
            primitive.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(prim_z, primitive.opacity());
            if primitive.clip_idx == CLIP_NONE {
                primitive.clip_idx = outer_clip_idx;
            }
            self.scene.primitives.push(primitive);
        }
        if let Some(mut backdrop) = resolved.backdrop {
            backdrop.z = first_surface_z.unwrap_or(self.z);
            self.scene.backdrops.push(backdrop);
        }
    }

    /// 将阴影模糊半径映射至官方五档 [`unbound_theme::OverlayElevationTier`]。
    #[must_use]
    pub fn elevation_tier_for_blur(blur: f32) -> unbound_theme::OverlayElevationTier {
        use unbound_theme::OverlayElevationTier;
        if blur <= 10.0 {
            OverlayElevationTier::Tooltip
        } else if blur <= 18.0 {
            OverlayElevationTier::Menu
        } else if blur <= 20.0 {
            OverlayElevationTier::Island
        } else if blur <= 30.0 {
            OverlayElevationTier::Flyout
        } else {
            OverlayElevationTier::Modal
        }
    }

    /// 将逻辑坐标对齐到物理像素网格。
    #[must_use]
    pub fn snap_value(&self, value: f32) -> f32 {
        if self.snap {
            (value * self.scale).round() / self.scale
        } else {
            value
        }
    }

    /// 每逻辑单位对应的物理像素数。
    ///
    /// 必须保持精确 1 物理像素粗细的几何体（如窗口控件描边）需要此值来转换线宽。
    ///
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// 当前裁剪矩形（如有）。
    #[must_use]
    pub fn clip_rect(&self) -> Option<Rect> {
        self.clip_rects.last().map(|clip| clip.rect)
    }

    /// 当前裁剪形状（含圆角）。
    #[must_use]
    pub fn clip_shape(&self) -> Option<ClipRect> {
        self.clip_rects.last().copied()
    }

    /// 开启一个裁剪区域。新裁剪会与当前裁剪求交。
    pub fn begin_clip(&mut self, rect: Rect) {
        self.push_clip(rect, None);
    }

    /// 开启一个由圆角矩形界定的裁剪区域。
    ///
    /// 超级着色器（uber shader）会评估两个圆角父级槽位，因此嵌套的 `begin_clip`
    /// （轴对齐卡片）与 `begin_clip_rounded`（其内部的首屏表面）可保留两种形状，
    /// 而不会退化为普通裁剪矩形。
    ///
    pub fn begin_clip_rounded(&mut self, rect: Rect, radius: f32) {
        self.push_clip(rect, Some((radius, unbound_math::CORNER_N_ROUND, false)));
    }

    /// 开启一个显式指定超椭圆指数 `corner_n` 的圆角矩形裁剪区域。
    ///
    /// 供展厅对比实验室在同一帧内展示不同超椭圆曲率的圆角裁剪边界。
    pub fn begin_clip_rounded_with_corner_n(&mut self, rect: Rect, radius: f32, corner_n: f32) {
        self.push_clip(
            rect,
            Some((radius, unbound_math::canonicalize_corner_n(corner_n), true)),
        );
    }

    fn push_clip(&mut self, rect: Rect, rounded: Option<(f32, f32, bool)>) {
        let inherited = self.clip_rects.last().copied();
        let combined = match inherited {
            Some(existing) => existing.rect.intersect(&rect),
            None => rect,
        };
        let mut node = GpuClipNode::from_aabb([
            combined.origin.x,
            combined.origin.y,
            combined.max().x,
            combined.max().y,
        ]);

        // 圆角祖先保存在各自独立的栈中，而非塞进单个 CPU 镜像矩形。
        //
        // 旧代码通过 `ClipRect` 继承父级圆角半径，中间插入普通轴对齐裁剪会将其重置为零——
        // 导致第三层完全丢失第一层的圆角形状。GPU 随后回退为裁剪矩形，圆角卡片便长出了直角。
        //
        // 槽位 0 为最内层圆角祖先，槽位 1 为其上一层：
        // 与着色器的双槽位遮罩评估完全一致，也与 `unbound-world` 使用的顺序相同。
        let mut slots = self.rounded_stack.last().copied().unwrap_or([None, None]);
        if let Some((value, corner_n, corner_exempt)) = rounded {
            if value > 0.0 {
                slots = [
                    Some(RoundedSlot {
                        rect,
                        radii: [value.max(0.0); 4],
                        corner_n,
                        corner_exempt,
                    }),
                    slots[0],
                ];
            }
        }
        if let Some(slot) = slots[0] {
            Self::write_rounded_slot(
                &mut node.rounded_clip_0,
                &mut node.radii_0,
                slot.rect,
                slot.radii,
            );
            node.set_corner_n(0, slot.corner_n);
            if slot.corner_exempt {
                node.set_corner_exempt(true);
            }
        }
        if let Some(slot) = slots[1] {
            Self::write_rounded_slot(
                &mut node.rounded_clip_1,
                &mut node.radii_1,
                slot.rect,
                slot.radii,
            );
            node.set_corner_n(1, slot.corner_n);
            if slot.corner_exempt {
                node.set_corner_exempt(true);
            }
        }

        let radii = match rounded {
            Some((value, _, _)) => [value.max(0.0); 4],
            None => slots[0]
                .filter(|slot| slot.rect == combined)
                .map_or([0.0; 4], |slot| slot.radii),
        };
        let index = self.scene.clips.len() as u32;
        self.scene.clips.push(node);
        self.clips.push(index);
        self.clip_rects.push(ClipRect {
            rect: combined,
            radii,
            corner_n: node.corner_n[0],
        });
        self.rounded_stack.push(slots);
    }

    fn write_rounded_slot(
        center: &mut [f32; 4],
        packed: &mut [u16; 4],
        rect: Rect,
        radii: [f32; 4],
    ) {
        let middle = rect.center();
        *center = [middle.x, middle.y, rect.size.x * 0.5, rect.size.y * 0.5];
        *packed = unbound_math::f16::pack_radii(radii);
    }

    /// 结束最内层裁剪。
    pub fn end_clip(&mut self) {
        self.clips.pop();
        self.clip_rects.pop();
        self.rounded_stack.pop();
    }

    fn clip_index(&self) -> u32 {
        self.clips.last().copied().unwrap_or(CLIP_NONE)
    }

    fn apply_clip(&mut self, from: usize) {
        let index = self.clip_index();
        if index == CLIP_NONE {
            return;
        }
        for primitive in &mut self.scene.primitives[from..] {
            primitive.clip_idx = index;
        }
    }

    /// 解析某个标识的悬停 / 按压状态。
    #[must_use]
    pub fn visual(&self, node: u64, disabled: bool) -> Visual {
        if disabled {
            return Visual::Disabled;
        }
        if self.pressed == Some(node) {
            Visual::Pressed
        } else if self.hover == Some(node) {
            Visual::Hover
        } else {
            Visual::Idle
        }
    }

    /// 某个标识是否拥有键盘焦点。
    #[must_use]
    pub fn focused(&self, node: u64) -> bool {
        self.focused == Some(node)
    }

    /// 绘制圆角矩形并返回其深度。
    #[allow(clippy::too_many_arguments)]
    pub fn rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: u16,
        border: u16,
        border_width: f32,
        shadow: f32,
    ) -> u16 {
        let z = self.next_z();
        // 对两条边同时对齐，绝不分别对原点和尺寸取整：后者可能把 1.0 宽的细线舍入为零。
        //
        let x0 = self.snap_value(rect.origin.x);
        let y0 = self.snap_value(rect.origin.y);
        let x1 = self.snap_value(rect.max().x);
        let y1 = self.snap_value(rect.max().y);
        let start = self.scene.primitives.len();
        self.scene.rect(
            x0,
            y0,
            x1 - x0,
            y1 - y0,
            radius,
            fill,
            border,
            border_width,
            shadow,
            z,
        );
        self.apply_clip(start);
        z
    }

    /// 以指定不透明度绘制圆角矩形。
    ///
    /// 该图元在所有状态下都存在，变化的只是其不透明度。这使控件的图元数量保持恒定，
    /// 从而让状态切换可以通过修补缓冲池中的单个切片来完成，而无需全量重传场景。
    ///
    ///
    pub fn rect_faded(&mut self, rect: Rect, radius: f32, fill: u16, opacity: f32) -> u16 {
        let start = self.scene.primitives.len();
        let z = self.rect(rect, radius, fill, 0, 0.0, 0.0);
        self.fade(start, opacity);
        z
    }

    /// 以指定不透明度绘制描边。
    ///
    /// 键盘焦点环对应的 [`rect_faded`](Self::rect_faded) 伴生方法：
    /// 焦点环始终发射，失去焦点时仅将其淡出，而非移除图元。
    ///
    pub fn stroke_faded(
        &mut self,
        rect: Rect,
        radius: f32,
        color: u16,
        width: f32,
        opacity: f32,
    ) -> u16 {
        let start = self.scene.primitives.len();
        let z = self.stroke(rect, radius, color, width);
        self.fade(start, opacity);
        z
    }

    /// 设置 `start` 处图元的不透明度。
    fn fade(&mut self, start: usize, opacity: f32) {
        if let Some(primitive) = self.scene.primitives.get_mut(start) {
            primitive.z_and_opacity = unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(
                primitive.depth_u16(),
                opacity,
            );
        }
    }

    /// 通过官方 `SurfaceChrome` 与 `OverlayElevationTier` 绘制海拔阴影表面。
    pub fn shadow(&mut self, rect: Rect, radius: f32, blur: f32) -> u16 {
        let x0 = self.snap_value(rect.origin.x);
        let y0 = self.snap_value(rect.origin.y);
        let x1 = self.snap_value(rect.max().x);
        let y1 = self.snap_value(rect.max().y);
        let snapped = Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0));
        let tier = Self::elevation_tier_for_blur(blur);
        let z_before = self.z;
        let chrome = unbound_widgets::SurfaceChrome::overlay(snapped, z_before)
            .with_radius(radius)
            .with_elevation(tier);
        self.surface_chrome(chrome);
        z_before
    }

    /// 绘制空心圆角矩形。
    pub fn stroke(&mut self, rect: Rect, radius: f32, color: u16, width: f32) -> u16 {
        let z = self.next_z();
        let start = self.scene.primitives.len();
        let x0 = self.snap_value(rect.origin.x);
        let y0 = self.snap_value(rect.origin.y);
        let x1 = self.snap_value(rect.max().x);
        let y1 = self.snap_value(rect.max().y);
        self.scene
            .stroke(x0, y0, x1 - x0, y1 - y0, radius, color, z);
        if let Some(prim) = self.scene.primitives.get_mut(start) {
            prim.border_width = unbound_math::f16::f32_to_f16(width);
        }
        self.apply_clip(start);
        z
    }

    /// 显式指定超椭圆曲率指数 `corner_n` 并标记 `CORNER_EXEMPT` 绘制圆角矩形。
    ///
    /// 用于展厅同帧并排对比多种超椭圆曲率，豁免全局圆角设置覆写。
    #[allow(clippy::too_many_arguments)]
    pub fn rect_with_corner_n(
        &mut self,
        rect: Rect,
        radius: f32,
        corner_n: f32,
        fill: u16,
        border: u16,
        border_width: f32,
        shadow_blur: f32,
    ) -> u16 {
        let start = self.scene.primitives.len();
        let z = self.rect(rect, radius, fill, border, border_width, shadow_blur);
        if let Some(prim) = self.scene.primitives.get_mut(start) {
            *prim = prim.with_corner_n(corner_n).with_corner_exempt();
        }
        z
    }

    /// 显式指定超椭圆曲率指数 `corner_n` 并标记 `CORNER_EXEMPT` 绘制空心圆角矩形描边。
    ///
    /// 用于展厅同帧叠加标准 CSS $n = 2$ 参考线或放大检视粗描边，豁免全局圆角设置覆写。
    pub fn stroke_with_corner_n(
        &mut self,
        rect: Rect,
        radius: f32,
        corner_n: f32,
        border: u16,
        border_width: f32,
    ) -> u16 {
        let start = self.scene.primitives.len();
        let z = self.stroke(rect, radius, border, border_width);
        if let Some(prim) = self.scene.primitives.get_mut(start) {
            *prim = prim.with_corner_n(corner_n).with_corner_exempt();
        }
        z
    }

    /// 绘制豁免全局圆角覆写（`CORNER_EXEMPT`）的圆角矩形，供圆形单选点与胶囊滑块样本使用。
    #[allow(clippy::too_many_arguments)]
    pub fn rect_exempt(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: u16,
        border: u16,
        border_width: f32,
        shadow_blur: f32,
    ) -> u16 {
        let start = self.scene.primitives.len();
        let z = self.rect(rect, radius, fill, border, border_width, shadow_blur);
        if let Some(prim) = self.scene.primitives.get_mut(start) {
            *prim = prim.with_corner_exempt();
        }
        z
    }

    /// 在 `rect` 内绘制单行标签。
    ///
    /// 垂直放置遵循**基线（baseline）**而非文本段的墨水框（ink box）：
    /// 两个同字号标签必须共享同一基线，否则一排按钮中的 `"Light"` 会比 `"Dark"`
    /// 高出几个像素——因为墨水框取决于字符串自身最高的字形。
    ///
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        color: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Rect {
        let (quads, ink) = self.layout_text(text, rect, size, align_x, align_y);
        let z = self.next_z();
        let start = self.scene.primitives.len();
        for quad in &quads {
            self.scene.glyph(quad, color, z);
        }
        self.glyphs_emitted += quads.len();
        self.apply_clip(start);
        self.record_text_span(ink, z, text);
        ink
    }

    /// 记录单段未截断文本的逻辑包围盒与裁剪索引，供运行时右键复制反查。
    fn record_text_span(&mut self, rect: Rect, z: u16, text: &str) {
        if text.is_empty() || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return;
        }
        let start = self.text_arena_buf.len();
        self.text_arena_buf.push_str(text);
        let end = self.text_arena_buf.len();
        self.text_spans_buf.push(unbound_app::TextHitSpan {
            rect,
            clip_idx: self.clip_index(),
            z,
            start,
            end,
        });
    }

    /// 在对齐位置塑形一段文本，**不**进行绘制。
    ///
    /// 标准控件自行绘制标签，因此外壳需要精确位于绘制器所用位置上的已塑形字形——
    /// 由基线而非墨水框决定行高位置。
    ///
    #[allow(clippy::too_many_arguments)]
    pub fn layout_text(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        align_x: AlignX,
        align_y: AlignY,
    ) -> (Vec<GlyphQuad>, Rect) {
        let metrics = self.labels.metrics(text, size);
        let x = match align_x {
            AlignX::Start => rect.origin.x,
            AlignX::Center => rect.origin.x + (rect.size.x - metrics.width) * 0.5,
            AlignX::End => rect.max().x - metrics.width,
        };
        // 参与对齐的是行框：其顶部对应框顶，底部对应框底，中心对应框中。
        //
        let y = match align_y {
            AlignY::Top => rect.origin.y,
            AlignY::Center => rect.origin.y + (rect.size.y - metrics.line_height()) * 0.5,
            AlignY::Bottom => rect.max().y - metrics.line_height(),
        };
        // 对齐运行段原点而非每个字形：在相位 0 下笔触步进为整数，
        // 因此对齐一个原点即可在不改变字距的前提下让整行落在像素网格上。
        //
        let x = self.snap_value(x);
        let y = self.snap_value(y);
        let quads = self.labels.layout(text, Vec2::new(x, y), size);
        let ink = quads_bounds(&quads).unwrap_or(Rect::new(x, y, metrics.width, size));
        (quads, ink)
    }

    /// 在对齐位置塑形带样式的文本段，不进行绘制。
    ///
    /// 与 [`Self::layout_text`] 采用相同的对齐规则，但显式指定字重、倾斜与字体族：
    /// 字体检查器的核心目的正是展示它们之间的差异。
    ///
    #[allow(clippy::too_many_arguments)]
    pub fn layout_text_styled(
        &mut self,
        text: &str,
        rect: Rect,
        style: &TextStyle,
        align_x: AlignX,
        align_y: AlignY,
    ) -> (Vec<GlyphQuad>, Rect) {
        let metrics = self.labels.metrics_styled(text, style);
        let x = match align_x {
            AlignX::Start => rect.origin.x,
            AlignX::Center => rect.origin.x + (rect.size.x - metrics.width) * 0.5,
            AlignX::End => rect.max().x - metrics.width,
        };
        let y = match align_y {
            AlignY::Top => rect.origin.y,
            AlignY::Center => rect.origin.y + (rect.size.y - metrics.line_height()) * 0.5,
            AlignY::Bottom => rect.max().y - metrics.line_height(),
        };
        let x = self.snap_value(x);
        let y = self.snap_value(y);
        let quads = self.labels.layout_styled(text, Vec2::new(x, y), style);
        let ink = quads_bounds(&quads).unwrap_or(Rect::new(x, y, metrics.width, style.font_size));
        (quads, ink)
    }

    /// 在 `rect` 内绘制带样式的单行标签。
    #[allow(clippy::too_many_arguments)]
    pub fn text_styled(
        &mut self,
        text: &str,
        rect: Rect,
        style: &TextStyle,
        color: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Rect {
        let (quads, ink) = self.layout_text_styled(text, rect, style, align_x, align_y);
        let z = self.next_z();
        let start = self.scene.primitives.len();
        for quad in &quads {
            self.scene.glyph(quad, color, z);
        }
        self.glyphs_emitted += quads.len();
        self.apply_clip(start);
        self.record_text_span(ink, z, text);
        ink
    }

    /// 标准控件的视觉状态。
    ///
    /// 外壳已从路由器解析出悬停、按压与焦点；控件层只需按其理解的形式接收即可。
    ///
    #[must_use]
    pub fn control_state(&self, node: u64, disabled: bool, selected: bool) -> ControlState {
        let phase = if disabled {
            PointerPhase::Idle
        } else if self.pressed == Some(node) {
            PointerPhase::Pressed
        } else if self.hover == Some(node) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        };
        ControlState {
            phase,
            focused: self.focused == Some(node),
            focus_visible: self.focused == Some(node) && self.focus_visible,
            disabled,
            selected,
        }
    }

    /// 绘制标准控件的输出。
    ///
    /// 控件的图元会重定基准到画布绘制深度——保持其相对顺序——并像其他图元一样接受裁剪。
    /// 其命中区域与语义节点会注册到画布账本中，使外壳在焦点顺序上保持单一事实来源。
    ///
    ///
    ///
    /// 构造与当前画布共享字形引擎和缓存的 [`unbound_widgets::TextCtx`]。
    pub fn text_ctx(&mut self, atlas_clock: u64) -> unbound_widgets::TextCtx<'_> {
        let raster_scale = self.scale;
        unbound_widgets::TextCtx {
            engine: &mut self.labels.engine,
            cache: &mut self.labels.cache,
            atlas_clock,
            raster_scale,
            caret_blink_visible: true,
        }
    }

    pub fn control_output(&mut self, node: u64, output: &WidgetOutput) {
        let _ = self.control_output_with_prim_start(node, output);
    }

    /// 发射控件输出并返回 `output.primitives` 在场景图元表中的真实起始索引（跳过前置 `surfaces`，不含尾部 `icons`）。
    pub fn control_output_with_prim_start(&mut self, node: u64, output: &WidgetOutput) -> usize {
        let start = self.scene.primitives.len();
        let payload_base = self.scene.payloads.len() as u32;
        let outer_clip_idx = self.clip_index();
        let local_clip_base = if output.clips.is_empty() {
            None
        } else {
            let base = self.scene.clips.len() as u32;
            let outer_node = (outer_clip_idx != CLIP_NONE)
                .then(|| self.scene.clips.get(outer_clip_idx as usize).copied())
                .flatten();
            for local_clip in &output.clips {
                let merged = match outer_node {
                    Some(ref outer) => unbound_widgets::intersect_clip_nodes(outer, local_clip),
                    None => *local_clip,
                };
                self.scene.clips.push(merged);
            }
            Some(base)
        };
        // 按与 `SceneCollector::push_with_owner` 一致的顺序前置解析 `output.surfaces`，
        // 将解析出的底板图元写入 `scene.primitives` 并将背板模糊请求记录到 `scene.backdrops`。
        if !output.surfaces.is_empty() {
            for mut chrome in output.surfaces.iter().copied() {
                if chrome.node == 0 {
                    chrome.node = node;
                }
                let resolved = chrome.resolve(self.surface_context);
                let mut first_surface_z = None;
                for mut primitive in resolved.primitives {
                    let prim_z = self.next_z();
                    if first_surface_z.is_none() {
                        first_surface_z = Some(prim_z);
                    }
                    primitive.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(prim_z, primitive.opacity());
                    if primitive.clip_idx == CLIP_NONE {
                        primitive.clip_idx = outer_clip_idx;
                    }
                    self.scene.primitives.push(primitive);
                }
                if let Some(mut backdrop) = resolved.backdrop {
                    backdrop.z = first_surface_z.unwrap_or(self.z);
                    self.scene.backdrops.push(backdrop);
                }
            }
        }
        let primitives_start = self.scene.primitives.len();
        for mut primitive in output.primitives.iter().copied() {
            primitive.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(self.next_z(), primitive.opacity());
            if payload_base != 0 {
                primitive.extra_payload_idx =
                    primitive.extra_payload_idx.saturating_add(payload_base);
            }
            if primitive.clip_idx == CLIP_NONE {
                primitive.clip_idx = outer_clip_idx;
            } else if let Some(clip_base) = local_clip_base {
                primitive.clip_idx = primitive.clip_idx.saturating_add(clip_base);
            }
            self.scene.primitives.push(primitive);
        }
        self.scene.payloads.extend(output.payloads.iter().copied());
        self.glyphs_emitted += output.payloads.len();
        if !output.icons.is_empty() {
            let mut icon_cmds = output.icons.clone();
            let mut icon_prims = Vec::new();
            let mut icon_payloads = Vec::new();
            let scale = self.labels.raster_scale();
            let labels = &mut *self.labels;
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: &mut labels.engine,
                cache: &mut labels.cache,
                atlas_clock: 0,
                raster_scale: scale,
                caret_blink_visible: true,
            };
            let extractor = |kind: &unbound_icons::SystemIconKind, phys: u32| {
                unbound_platform::extract_system_icon_rgba(kind, phys).map(|p| p.rgba)
            };
            let mut shaper = |glyph: &str, target: Rect, size: f32| {
                text_ctx.shape_symbol_glyph(glyph, target, size)
            };
            let icon_atlas = self
                .shared_icon_atlas
                .as_deref_mut()
                .unwrap_or(&mut labels.icon_atlas);
            let mut icon_ctx = unbound_widgets::IconEmitContext::new(icon_atlas, scale)
                .with_high_contrast(self.high_contrast)
                .with_system_extractor(&extractor)
                .with_symbol_shaper(&mut shaper);
            if let Some(controller) = self.icon_motions.as_deref_mut() {
                controller.apply_to_commands(
                    node,
                    &mut icon_cmds,
                    &mut self.scene.transforms,
                    None,
                    self.icon_motion_policy,
                );
            }
            icon_ctx.resolve_commands(
                &mut icon_cmds,
                &mut self.scene.transforms,
                &mut icon_prims,
                &mut icon_payloads,
            );
            let icon_payload_base = self.scene.payloads.len() as u32;
            for mut primitive in icon_prims {
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(self.next_z(), primitive.opacity());
                if icon_payload_base != 0 && WidgetOutput::primitive_uses_payload(&primitive) {
                    primitive.extra_payload_idx = primitive
                        .extra_payload_idx
                        .saturating_add(icon_payload_base);
                }
                if primitive.clip_idx == CLIP_NONE {
                    primitive.clip_idx = outer_clip_idx;
                } else if let Some(clip_base) = local_clip_base {
                    primitive.clip_idx = primitive.clip_idx.saturating_add(clip_base);
                }
                self.scene.primitives.push(primitive);
            }
            self.glyphs_emitted += icon_payloads.len();
            self.scene.payloads.extend(icon_payloads);
        }
        if !output.overlays.is_empty() {
            let mut toast_split_z: Option<u16> = None;
            for ov in &output.overlays {
                let prev_z = self.z;
                // 按官方 `ZBand` 分区抬升浮层深度；Tooltip 始终落入 `TopMost` 且不阻断底层交互。
                let band_z = self.alloc_overlay_z(ov.kind);
                self.z = band_z;
                self.overlay_entries.push((ov.key, ov.kind));
                let ov_clip = outer_clip_idx;
                if let Some(mut chrome) = ov.surface_chrome {
                    if chrome.node == 0 {
                        chrome.node = node;
                    }
                    let resolved = chrome.resolve(self.surface_context);
                    let mut first_surface_z = None;
                    for mut primitive in resolved.primitives {
                        let prim_z = self.next_z();
                        if first_surface_z.is_none() {
                            first_surface_z = Some(prim_z);
                        }
                        primitive.z_and_opacity =
                            GpuPrimitiveInstance::pack_z_opacity(prim_z, primitive.opacity());
                        if primitive.clip_idx == CLIP_NONE {
                            primitive.clip_idx = ov_clip;
                        }
                        self.scene.primitives.push(primitive);
                    }
                    if let Some(mut backdrop) = resolved.backdrop {
                        let z = if ov.kind == unbound_widgets::overlay::OverlayKind::Toast {
                            *toast_split_z.get_or_insert_with(|| first_surface_z.unwrap_or(self.z))
                        } else {
                            first_surface_z.unwrap_or(self.z)
                        };
                        backdrop.z = z;
                        self.scene.backdrops.push(backdrop);
                    }
                }
                let ov_payload_base = self.scene.payloads.len() as u32;
                for mut primitive in ov.primitives.iter().copied() {
                    primitive.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(self.next_z(), primitive.opacity());
                    if ov_payload_base != 0 && WidgetOutput::primitive_uses_payload(&primitive) {
                        primitive.extra_payload_idx =
                            primitive.extra_payload_idx.saturating_add(ov_payload_base);
                    }
                    if primitive.clip_idx == CLIP_NONE {
                        primitive.clip_idx = ov_clip;
                    }
                    self.scene.primitives.push(primitive);
                }
                self.scene.payloads.extend(ov.payloads.iter().copied());
                self.glyphs_emitted += ov.payloads.len();
                if !ov.icons.is_empty() {
                    let mut icon_cmds = ov.icons.clone();
                    let mut icon_prims = Vec::new();
                    let mut icon_payloads = Vec::new();
                    let scale = self.labels.raster_scale();
                    let labels = &mut *self.labels;
                    let mut text_ctx = unbound_widgets::TextCtx {
                        engine: &mut labels.engine,
                        cache: &mut labels.cache,
                        atlas_clock: 0,
                        raster_scale: scale,
                        caret_blink_visible: true,
                    };
                    let extractor = |kind: &unbound_icons::SystemIconKind, phys: u32| {
                        unbound_platform::extract_system_icon_rgba(kind, phys).map(|p| p.rgba)
                    };
                    let mut shaper = |glyph: &str, target: Rect, size: f32| {
                        text_ctx.shape_symbol_glyph(glyph, target, size)
                    };
                    let icon_atlas = self
                        .shared_icon_atlas
                        .as_deref_mut()
                        .unwrap_or(&mut labels.icon_atlas);
                    let mut icon_ctx = unbound_widgets::IconEmitContext::new(icon_atlas, scale)
                        .with_high_contrast(self.high_contrast)
                        .with_system_extractor(&extractor)
                        .with_symbol_shaper(&mut shaper);
                    if let Some(controller) = self.icon_motions.as_deref_mut() {
                        controller.apply_to_commands(
                            node,
                            &mut icon_cmds,
                            &mut self.scene.transforms,
                            None,
                            self.icon_motion_policy,
                        );
                    }
                    icon_ctx.resolve_commands(
                        &mut icon_cmds,
                        &mut self.scene.transforms,
                        &mut icon_prims,
                        &mut icon_payloads,
                    );
                    let icon_payload_base = self.scene.payloads.len() as u32;
                    for mut primitive in icon_prims {
                        primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                            self.next_z(),
                            primitive.opacity(),
                        );
                        if icon_payload_base != 0
                            && WidgetOutput::primitive_uses_payload(&primitive)
                        {
                            primitive.extra_payload_idx = primitive
                                .extra_payload_idx
                                .saturating_add(icon_payload_base);
                        }
                        if primitive.clip_idx == CLIP_NONE {
                            primitive.clip_idx = ov_clip;
                        }
                        self.scene.primitives.push(primitive);
                    }
                    self.glyphs_emitted += icon_payloads.len();
                    self.scene.payloads.extend(icon_payloads);
                }
                for (sub_key, sub_a11y) in ov.a11y.iter().cloned() {
                    self.semantics.upsert(sub_key, sub_a11y);
                    if node != 0 {
                        self.semantics.reparent(sub_key, node);
                    }
                    self.a11y_nodes.push(sub_key);
                }
                self.z = prev_z;
            }
        }
        if node != 0 {
            self.record_span(node, start);
        }

        let clip_shape = self.clip_shape();
        // 计算控件输出内部最小 z 基准，保留主热区与子热区（如关闭按钮、滚动条、Flyout 与菜单行）的相对 Z 序层次。
        let base_min_z = output
            .hit
            .iter()
            .chain(output.sub_hits.iter())
            .map(|region| region.z)
            .min()
            .unwrap_or(0);
        let base_z = u32::from(self.z);
        if let Some(mut region) = output.hit.clone() {
            // 将组件的主命中区域归一化为外壳分配的 `node`，确保多子项组件（如 Accordion/Tabs/Menubar）
            // 主区域点击也能被 `target::decode(node)` 正确路由，同时避免裸小整数 ID 发生热区冲突。
            if node != 0 {
                region.node = node;
            }
            region.z = base_z.saturating_add(region.z.saturating_sub(base_min_z));
            if let Some(clip) = clip_shape {
                let effective = match region.clip {
                    Some(existing) => ClipRect {
                        rect: existing.rect.intersect(&clip.rect),
                        radii: [
                            existing.radii[0].max(clip.radii[0]),
                            existing.radii[1].max(clip.radii[1]),
                            existing.radii[2].max(clip.radii[2]),
                            existing.radii[3].max(clip.radii[3]),
                        ],
                        corner_n: if existing.radii.iter().any(|r| *r > 0.0) {
                            existing.corner_n
                        } else {
                            clip.corner_n
                        },
                    },
                    None => clip,
                };
                region = region.with_clip(effective);
            }
            if !self
                .regions
                .iter()
                .any(|existing| existing.node == region.node)
            {
                self.regions.push(region);
            }
        }
        let demo_parent = match crate::target::decode(node) {
            Some(crate::target::Target::Demo(page, card, _)) => Some((page, card)),
            _ => None,
        };
        for (idx, mut sub_region) in output.sub_hits.iter().cloned().enumerate() {
            if let Some((page, card)) = demo_parent {
                let same_demo = matches!(
                    crate::target::decode(sub_region.node),
                    Some(crate::target::Target::Demo(p, c, _)) if p == page && c == card
                );
                if !same_demo || sub_region.node == node {
                    sub_region.node = crate::target::id(crate::target::Target::Demo(
                        page,
                        card,
                        1000_u16.saturating_add(idx as u16),
                    ));
                }
            }
            sub_region.z = base_z.saturating_add(sub_region.z.saturating_sub(base_min_z));
            if let Some(clip) = clip_shape {
                let effective = match sub_region.clip {
                    Some(existing) => ClipRect {
                        rect: existing.rect.intersect(&clip.rect),
                        radii: [
                            existing.radii[0].max(clip.radii[0]),
                            existing.radii[1].max(clip.radii[1]),
                            existing.radii[2].max(clip.radii[2]),
                            existing.radii[3].max(clip.radii[3]),
                        ],
                        corner_n: if existing.radii.iter().any(|r| *r > 0.0) {
                            existing.corner_n
                        } else {
                            clip.corner_n
                        },
                    },
                    None => clip,
                };
                sub_region = sub_region.with_clip(effective);
            }
            if !self
                .regions
                .iter()
                .any(|existing| existing.node == sub_region.node)
            {
                self.regions.push(sub_region);
            }
        }

        if let Some(a11y) = output.a11y.clone() {
            if output.focusable {
                self.focus_order.push(node);
                if output.focus_emits.is_empty() {
                    self.focus_emits.push(unbound_widgets::FocusEmit::Node(
                        unbound_input::FocusNode::new(unbound_input::FocusId::new(node)),
                    ));
                }
            }
            self.semantics.upsert(node, a11y);
            self.a11y_nodes.push(node);
        }
        for (sub_key, sub_a11y) in output.sub_a11y.iter().cloned() {
            self.semantics.upsert(sub_key, sub_a11y);
            if node != 0 {
                self.semantics.reparent(sub_key, node);
            }
            self.a11y_nodes.push(sub_key);
        }
        for emit in &output.focus_emits {
            self.focus_emits.push(*emit);
            if let unbound_widgets::FocusEmit::Node(focus_node) = emit {
                self.focus_order.push(focus_node.id.raw());
            }
        }
        if let Some(spec) = output.focus_visual {
            self.focus_visuals.push(spec);
        }
        primitives_start
    }

    /// 绘制真实组件的输出并记录其发射器已运行。
    ///
    /// 这是 [`control_output`](Self::control_output) 的已验证版本：
    /// 演示需指明其发射的 [`WidgetCatalogId`]，因此帧中的 `emitted_widgets` 集合能证明
    /// 确实运行了真实的 `unbound-widgets` 发射器而非手绘替身。
    ///
    pub fn widget_output(&mut self, id: WidgetCatalogId, node: u64, output: &WidgetOutput) {
        let _ = self.widget_output_with_prim_start(id, node, output);
    }

    /// 绘制真实组件输出并返回 `output.primitives` 写入前的真实起始索引（跳过前置 `surfaces`，不含尾部 `icons`）。
    pub fn widget_output_with_prim_start(
        &mut self,
        id: WidgetCatalogId,
        node: u64,
        output: &WidgetOutput,
    ) -> usize {
        self.emitted_widgets.insert(id);
        self.control_output_with_prim_start(node, output)
    }

    /// 本帧实际运行的真实组件发射器。
    #[must_use]
    pub fn emitted_widgets(&self) -> &FxHashSet<WidgetCatalogId> {
        &self.emitted_widgets
    }

    /// 对本帧截至目前已构建的实时语义树的只读访问。
    #[must_use]
    pub fn semantics(&self) -> &Semantics {
        &self.semantics
    }

    /// 为组件发射器将单行标签塑形为字形四边形。
    pub fn shape(&mut self, text: &str, origin: Vec2, size: f32) -> Vec<GlyphQuad> {
        self.labels.layout(text, origin, size)
    }

    /// 在 `rect` 内绘制自动换行段落。
    pub fn text_wrapped(&mut self, text: &str, rect: Rect, size: f32, color: u16) -> Rect {
        let x = self.snap_value(rect.origin.x);
        let y = self.snap_value(rect.origin.y);
        let quads = self
            .labels
            .layout_wrapped(text, Vec2::new(x, y), size, rect.size.x.max(1.0));
        let ink = quads_bounds(&quads).unwrap_or(Rect::new(x, y, 0.0, 0.0));
        let z = self.next_z();
        let start = self.scene.primitives.len();
        for quad in &quads {
            self.scene.glyph(quad, color, z);
        }
        self.glyphs_emitted += quads.len();
        self.apply_clip(start);
        self.record_text_span(ink, z, text);
        ink
    }

    /// 在 `rect` 内绘制单行尾省略标签，并在内部施加矩形裁剪兜底防溢出。
    #[allow(clippy::too_many_arguments)]
    pub fn text_elided(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        color: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Rect {
        let scale = self.labels.raster_scale();
        let style = TextStyle::sized(size * scale);
        let max_width = (rect.size.x * scale).max(1.0);
        let shaped = self.labels.engine.shape_elided(text, &style, max_width);
        let width = shaped.width / scale;
        let line_height = (shaped.ascent + shaped.descent) / scale;
        let x = match align_x {
            AlignX::Start => rect.origin.x,
            AlignX::Center => rect.origin.x + (rect.size.x - width) * 0.5,
            AlignX::End => rect.max().x - width,
        };
        let y = match align_y {
            AlignY::Top => rect.origin.y,
            AlignY::Center => rect.origin.y + (rect.size.y - line_height) * 0.5,
            AlignY::Bottom => rect.max().y - line_height,
        };
        let x = self.snap_value(x);
        let y = self.snap_value(y);
        let labels = &mut *self.labels;
        let mut quads = labels.cache.quads_for(
            &mut labels.engine,
            &shaped,
            Vec2::new(x, y) * scale,
            400,
            false,
        );
        if (scale - 1.0).abs() > 1e-6 {
            for quad in &mut quads {
                quad.rect.origin.x /= scale;
                quad.rect.origin.y /= scale;
                quad.rect.size.x /= scale;
                quad.rect.size.y /= scale;
            }
        }
        let ink = quads_bounds(&quads).unwrap_or(Rect::new(x, y, width, size));
        self.begin_clip(rect);
        let z = self.next_z();
        let start = self.scene.primitives.len();
        for quad in &quads {
            self.scene.glyph(quad, color, z);
        }
        self.glyphs_emitted += quads.len();
        self.apply_clip(start);
        self.record_text_span(ink, z, text);
        self.end_clip();
        ink
    }

    /// 在 `rect` 内绘制自动换行并限制最大行数的段落，超出时末行尾省略并在内部施加矩形裁剪兜底防溢出。
    pub fn text_wrapped_clamped(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        color: u16,
        max_lines: usize,
    ) -> Rect {
        let x = self.snap_value(rect.origin.x);
        let y = self.snap_value(rect.origin.y);
        let scale = self.labels.raster_scale();
        let style = TextStyle::sized(size * scale);
        let max_width = (rect.size.x * scale).max(1.0);
        let full_line_count = self.labels.engine.wrap(text, &style, max_width).lines.len();
        let wrapped = self
            .labels
            .engine
            .wrap_clamped(text, &style, max_width, max_lines);
        let was_clamped = max_lines > 0 && full_line_count > max_lines;
        let line_h = wrapped.line_height.max(size * scale * 1.4);
        let mut quads = Vec::new();
        let labels = &mut *self.labels;
        for (idx, line) in wrapped.lines.iter().enumerate() {
            let start = (line.start as usize).min(text.len());
            let end = (line.end as usize).min(text.len()).max(start);
            let slice = text
                .get(start..end)
                .unwrap_or("")
                .trim_end_matches(['\r', '\n']);
            let is_elided_last = was_clamped && idx + 1 == wrapped.lines.len();
            let shaped_line = if is_elided_last {
                let elided = format!("{}\u{2026}", slice.trim_end());
                labels.engine.shape_elided(&elided, &style, max_width)
            } else {
                labels.engine.shape(slice, &style)
            };
            let line_origin = Vec2::new(x * scale, y * scale + idx as f32 * line_h);
            let mut line_quads =
                labels
                    .cache
                    .quads_for(&mut labels.engine, &shaped_line, line_origin, 400, false);
            if (scale - 1.0).abs() > 1e-6 {
                for quad in &mut line_quads {
                    quad.rect.origin.x /= scale;
                    quad.rect.origin.y /= scale;
                    quad.rect.size.x /= scale;
                    quad.rect.size.y /= scale;
                }
            }
            quads.extend(line_quads);
        }
        let ink = quads_bounds(&quads).unwrap_or(Rect::new(x, y, 0.0, 0.0));
        self.begin_clip(rect);
        let z = self.next_z();
        let start = self.scene.primitives.len();
        for quad in &quads {
            self.scene.glyph(quad, color, z);
        }
        self.glyphs_emitted += quads.len();
        self.apply_clip(start);
        self.record_text_span(ink, z, text);
        self.end_clip();
        ink
    }

    /// 使用统一图标渲染管线（ADR-0078）在 `rect` 内绘制任意 [`unbound_icons::IconSource`]。
    pub fn icon(
        &mut self,
        rect: Rect,
        source: &unbound_icons::IconSource,
        mut options: unbound_icons::IconRenderOptions,
    ) {
        let mut out = WidgetOutput::default();
        options.z = 0;
        let scale = self.labels.raster_scale();
        let labels = &mut *self.labels;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut labels.engine,
            cache: &mut labels.cache,
            atlas_clock: 0,
            raster_scale: scale,
            caret_blink_visible: true,
        };
        let extractor = |kind: &unbound_icons::SystemIconKind, phys: u32| {
            unbound_platform::extract_system_icon_rgba(kind, phys).map(|p| p.rgba)
        };
        let mut shaper =
            |glyph: &str, target: Rect, size: f32| text_ctx.shape_symbol_glyph(glyph, target, size);
        let icon_atlas = self
            .shared_icon_atlas
            .as_deref_mut()
            .unwrap_or(&mut labels.icon_atlas);
        let mut icon_ctx = unbound_widgets::IconEmitContext::new(icon_atlas, scale)
            .with_high_contrast(self.high_contrast)
            .with_system_extractor(&extractor)
            .with_symbol_shaper(&mut shaper);
        icon_ctx.emit_icon(
            source,
            rect,
            options,
            &mut out.primitives,
            &mut out.payloads,
        );
        self.control_output(0, &out);
    }

    /// 使用统一图标管线与 `IconMotionController`（ADR-0134）绘制带交互微动效槽位绑定的图标。
    pub fn icon_with_motion(
        &mut self,
        owner_node: u64,
        rect: Rect,
        source: &unbound_icons::IconSource,
        mut options: unbound_icons::IconRenderOptions,
        binding: unbound_widgets::IconMotionBinding,
    ) {
        options.z = 0;
        let mut out = WidgetOutput::default();
        out.icons.push(
            unbound_widgets::IconDrawCommand::new(source.clone(), rect, options)
                .with_motion_slot(binding),
        );
        self.control_output(owner_node, &out);
    }

    /// 强制跳过平台系统图标提取回调，用于演示非 Windows 确定性矢量回退效果。
    pub fn icon_fallback_only(
        &mut self,
        rect: Rect,
        source: &unbound_icons::IconSource,
        mut options: unbound_icons::IconRenderOptions,
    ) {
        let mut out = WidgetOutput::default();
        options.z = 0;
        let scale = self.labels.raster_scale();
        let labels = &mut *self.labels;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut labels.engine,
            cache: &mut labels.cache,
            atlas_clock: 0,
            raster_scale: scale,
            caret_blink_visible: true,
        };
        let mut shaper =
            |glyph: &str, target: Rect, size: f32| text_ctx.shape_symbol_glyph(glyph, target, size);
        let icon_atlas = self
            .shared_icon_atlas
            .as_deref_mut()
            .unwrap_or(&mut labels.icon_atlas);
        let mut icon_ctx = unbound_widgets::IconEmitContext::new(icon_atlas, scale)
            .with_high_contrast(self.high_contrast)
            .with_symbol_shaper(&mut shaper);
        icon_ctx.emit_icon(
            source,
            rect,
            options,
            &mut out.primitives,
            &mut out.payloads,
        );
        self.control_output(0, &out);
    }

    /// 读取当前窗口图标图集的运行期统计快照。
    #[must_use]
    pub fn icon_atlas_stats(&self) -> unbound_icons::IconAtlasStats {
        self.shared_icon_atlas
            .as_deref()
            .unwrap_or(&self.labels.icon_atlas)
            .stats()
    }

    pub fn glyphs(&mut self, quads: &[GlyphQuad], color: u16) {
        let z = self.next_z();
        let start = self.scene.primitives.len();
        for quad in quads {
            self.scene.glyph(quad, color, z);
        }
        self.glyphs_emitted += quads.len();
        self.apply_clip(start);
    }

    /// 绘制二次贝塞尔曲线段。
    pub fn curve(&mut self, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], width: f32, color: u16) {
        let z = self.next_z();
        let start = self.scene.primitives.len();
        self.scene.curve(p0, p1, p2, width, color, z);
        self.apply_clip(start);
    }

    /// 细线分隔符。
    pub fn divider(&mut self, x: f32, y: f32, width: f32) {
        self.rect(
            Rect::new(x, y, width, 1.0),
            0.0,
            self.palette.divider,
            0,
            0.0,
            0.0,
        );
    }

    /// 注册可点击区域及其语义节点。
    #[allow(clippy::too_many_arguments)]
    pub fn control(
        &mut self,
        node: u64,
        rect: Rect,
        role: Role,
        label: impl Into<String>,
        cursor: CursorKind,
        disabled: bool,
        selected: bool,
    ) {
        self.control_on_layer(
            node,
            rect,
            role,
            label,
            cursor,
            disabled,
            selected,
            HitLayer::Flow,
        );
    }

    /// 在显式传送门（portal）层上注册可点击区域。
    #[allow(clippy::too_many_arguments)]
    pub fn control_on_layer(
        &mut self,
        node: u64,
        rect: Rect,
        role: Role,
        label: impl Into<String>,
        cursor: CursorKind,
        disabled: bool,
        selected: bool,
        layer: HitLayer,
    ) {
        let mut region = HitRegion::new(node, layer, u32::from(self.z), rect).with_cursor(cursor);
        if let Some(clip) = self.clip_shape() {
            region = region.with_clip(clip);
        }
        let mut a11y = A11yNode::new(role, label, rect);
        if !disabled {
            a11y = a11y.clickable();
        }
        a11y.disabled = disabled;
        a11y.selected = selected;

        if let Some(existing) = self.regions.iter_mut().find(|r| r.node == node) {
            *existing = region;
            self.semantics.upsert(node, a11y);
        } else {
            self.regions.push(region);
            if !disabled {
                self.focus_order.push(node);
                self.focus_emits.push(unbound_widgets::FocusEmit::Node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(node)),
                ));
            }
            self.semantics.upsert(node, a11y);
            self.a11y_nodes.push(node);
        }
    }

    /// 注册非交互式语义节点。
    pub fn semantic(&mut self, role: Role, label: impl Into<String>, rect: Rect) -> u64 {
        self.static_ids += 1;
        let node = 0x00f0_0000_0000_0000 | self.static_ids;
        let mut a11y = A11yNode::new(role, label, rect);
        a11y.focusable = false;
        self.semantics.upsert(node, a11y);
        self.a11y_nodes.push(node);
        node
    }

    /// 注册标题语义节点。
    pub fn heading(&mut self, label: impl Into<String>, rect: Rect, level: u32) -> u64 {
        self.static_ids += 1;
        let node = 0x00f0_0000_0000_0000 | self.static_ids;
        let mut a11y = A11yNode::new(Role::Heading, label, rect);
        a11y.level = level;
        self.semantics.upsert(node, a11y);
        self.a11y_nodes.push(node);
        node
    }

    /// 注册非标准控件的演示部件。
    #[allow(clippy::too_many_arguments)]
    pub fn demo_control(
        &mut self,
        page: u8,
        card: u8,
        part: u16,
        rect: Rect,
        role: Role,
        label: impl Into<String>,
        selected: bool,
    ) -> u64 {
        let node = target::id(Target::Demo(page, card, part));
        self.control(
            node,
            rect,
            role,
            label,
            CursorKind::Pointer,
            false,
            selected,
        );
        node
    }

    /// 注册带有可展开/折叠状态的演示部件。
    #[allow(clippy::too_many_arguments)]
    pub fn demo_control_expandable(
        &mut self,
        page: u8,
        card: u8,
        part: u16,
        rect: Rect,
        role: Role,
        label: impl Into<String>,
        selected: bool,
        expanded: bool,
    ) -> u64 {
        let node = target::id(Target::Demo(page, card, part));
        self.control_expandable(
            node,
            rect,
            role,
            label,
            CursorKind::Pointer,
            false,
            selected,
            expanded,
        );
        node
    }

    /// 注册带有展开/折叠状态的可点击区域及其语义节点。
    #[allow(clippy::too_many_arguments)]
    pub fn control_expandable(
        &mut self,
        node: u64,
        rect: Rect,
        role: Role,
        label: impl Into<String>,
        cursor: CursorKind,
        disabled: bool,
        selected: bool,
        expanded: bool,
    ) {
        let mut region =
            HitRegion::new(node, HitLayer::Flow, u32::from(self.z), rect).with_cursor(cursor);
        if let Some(clip) = self.clip_shape() {
            region = region.with_clip(clip);
        }
        let mut a11y = A11yNode::new(role, label, rect);
        if !disabled {
            a11y = a11y.clickable();
        }
        a11y.disabled = disabled;
        a11y.selected = selected;
        a11y.expanded = Some(expanded);

        if let Some(existing) = self.regions.iter_mut().find(|r| r.node == node) {
            *existing = region;
            self.semantics.upsert(node, a11y);
        } else {
            self.regions.push(region);
            if !disabled {
                self.focus_order.push(node);
                self.focus_emits.push(unbound_widgets::FocusEmit::Node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(node)),
                ));
            }
            self.semantics.upsert(node, a11y);
            self.a11y_nodes.push(node);
        }
    }

    /// 发射 Win11 Fluent 默认纯文本工具提示（支持自动换行与窗口边界防溢出）。
    ///
    /// 遵循 `OverlayKind::Tooltip` 契约：鼠标穿透（`hit: None`）、不可聚焦，
    /// 统一使用 `4.0px` 圆角、`Token::OVERLAY_BG`、`1.0px Token::CARD_BORDER` 与
    /// WinUI 3 非对称内边距（`9, 6, 9, 8`）。
    pub fn emit_tooltip_plain(
        &mut self,
        node: u64,
        anchor_node: u64,
        anchor: Rect,
        viewport: Rect,
        text: &str,
        placement: unbound_widgets::overlay::Placement,
    ) -> unbound_widgets::tooltip::TooltipLayout {
        use unbound_widgets::tooltip::{
            TOOLTIP_FONT_SIZE, TOOLTIP_LINE_HEIGHT, TOOLTIP_MAX_WIDTH, TOOLTIP_PADDING, TooltipDesc,
        };

        let max_content_w = (TOOLTIP_MAX_WIDTH - TOOLTIP_PADDING.horizontal()).max(1.0);
        let single = self.labels.measure(text, TOOLTIP_FONT_SIZE);
        let needs_wrap = single.x > max_content_w;
        let content_size = if !needs_wrap {
            Vec2::new(
                single.x.clamp(16.0, max_content_w),
                single.y.max(TOOLTIP_LINE_HEIGHT),
            )
        } else {
            let probe =
                self.labels
                    .layout_wrapped(text, Vec2::ZERO, TOOLTIP_FONT_SIZE, max_content_w);
            let bounds = quads_bounds(&probe).unwrap_or(Rect::new(
                0.0,
                0.0,
                max_content_w,
                TOOLTIP_LINE_HEIGHT,
            ));
            Vec2::new(
                bounds.max().x.clamp(16.0, max_content_w),
                bounds.max().y.max(TOOLTIP_LINE_HEIGHT),
            )
        };
        let desc = TooltipDesc::rich(anchor, viewport, content_size)
            .with_label(text)
            .with_placement(placement);
        let layout = desc.layout();
        let quads = if !needs_wrap {
            self.layout_text(
                text,
                layout.content_rect,
                TOOLTIP_FONT_SIZE,
                AlignX::Start,
                AlignY::Center,
            )
            .0
        } else {
            let origin = Vec2::new(
                self.snap_value(layout.content_rect.origin.x),
                self.snap_value(layout.content_rect.origin.y),
            );
            self.labels.layout_wrapped(
                text,
                origin,
                TOOLTIP_FONT_SIZE,
                layout.content_rect.width().max(1.0),
            )
        };
        let (output, _) =
            desc.render_with_glyphs(node, anchor_node, ControlState::default(), &quads);
        self.widget_output(WidgetCatalogId::ToolTip, node, &output);
        layout
    }

    /// 发射富内容工具提示（ADR-0030），将闭包内生成的纯展示图元合并到 Win11 气泡外壳中。
    ///
    /// 底层通过 [`TooltipDesc::render_with_content`] 自动剥离任何子命中区与焦点标记，
    /// 严格保证 `OverlayKind::Tooltip` 鼠标穿透与不抢焦点契约。
    pub fn emit_tooltip_rich(
        &mut self,
        node: u64,
        anchor_node: u64,
        desc: &unbound_widgets::tooltip::TooltipDesc,
        build_content: impl FnOnce(&mut Self, Rect, u16) -> WidgetOutput,
    ) -> unbound_widgets::tooltip::TooltipLayout {
        let layout = desc.layout();
        let (output, _) = desc.render_with_content(
            node,
            anchor_node,
            ControlState::default(),
            |content_rect, content_z| build_content(self, content_rect, content_z),
        );
        self.widget_output(WidgetCatalogId::ToolTip, node, &output);
        layout
    }

    /// 发射带一等 `ShortcutHint` 快捷键槽位的工具提示（文案 + 右侧/下方自适应快捷键提示）。
    #[allow(clippy::too_many_arguments)]
    pub fn emit_tooltip_with_shortcut(
        &mut self,
        node: u64,
        anchor_node: u64,
        anchor: Rect,
        viewport: Rect,
        text: &str,
        shortcut_keys: &[&str],
        placement: unbound_widgets::overlay::Placement,
    ) -> unbound_widgets::tooltip::TooltipLayout {
        use unbound_theme::Token;
        use unbound_widgets::primitive::glyphs as emit_glyphs;
        use unbound_widgets::shortcut_hint::emit_shortcut_hint_with_shaper;
        use unbound_widgets::tooltip::{TOOLTIP_FONT_SIZE, TooltipDesc};

        if shortcut_keys.is_empty() {
            return self.emit_tooltip_plain(node, anchor_node, anchor, viewport, text, placement);
        }

        let raw_shortcut = shortcut_keys.join("+");
        let desc = TooltipDesc::labeled(anchor, viewport, text)
            .with_placement(placement)
            .with_shortcut_str(&raw_shortcut)
            .measured_with_shaper(|t, sz| self.labels.measure(t, sz));
        if desc.shortcut.is_none() {
            return self.emit_tooltip_plain(node, anchor_node, anchor, viewport, text, placement);
        }

        let layout = desc.layout();
        let sc = desc.shortcut_layout(None);
        let text_rect = sc.as_ref().map_or(layout.content_rect, |s| s.text_rect);
        let (text_quads, _) = self.layout_text(
            text,
            text_rect,
            TOOLTIP_FONT_SIZE,
            AlignX::Start,
            AlignY::Center,
        );

        let (mut output, _) =
            desc.render_with_glyphs(node, anchor_node, ControlState::default(), &[]);
        let content_z = desc.z.saturating_add(1);
        emit_glyphs(
            &text_quads,
            Token::TEXT_PRIMARY,
            content_z,
            &mut output.primitives,
            &mut output.payloads,
        );
        if let Some(sc_layout) = sc {
            let hint_out = emit_shortcut_hint_with_shaper(
                node,
                &sc_layout.hint,
                ControlState::default(),
                |t, o, sz| self.shape(t, o, sz),
            );
            output.append_child_primitives(hint_out);
        }
        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        self.widget_output(WidgetCatalogId::ToolTip, node, &output);
        layout
    }

    /// 截至目前发射的字形。
    #[must_use]
    pub fn glyph_count(&self) -> usize {
        self.glyphs_emitted
    }

    /// 声明一个由演示处理滚轮手势的区域。
    pub fn scroll_zone(&mut self, rect: Rect, tag: u8) {
        self.scroll_zones.push((rect, tag));
    }

    /// 声明一个值随指针水平位置变化的水平范围。
    pub fn range(&mut self, node: u64, rect: Rect, min: f32, max: f32, step: f32) {
        self.ranges.push(RangeZone {
            node,
            rect,
            min,
            max,
            step,
        });
    }

    /// 完成绘制并交回交互数据。
    #[must_use]
    pub fn finish(mut self) -> CanvasOutput {
        // 在画布顶层统一发射所有声明式 Win11 双层高对比度 Focus Adorner（逃逸普通布局裁剪）。
        let specs = core::mem::take(&mut self.focus_visuals);
        for spec in specs {
            let z_inner = self.next_z();
            let z_outer = self.next_z();
            let [inner, outer] = unbound_widgets::build_focus_adorner_primitives(
                spec, z_inner, z_outer, CLIP_NONE, 1.0,
            );
            if spec.double_layer {
                self.scene.primitives.push(inner);
            }
            self.scene.primitives.push(outer);
        }
        self.semantics.set_children(ROOT, &self.a11y_nodes);
        self.semantics.set_focus(self.focused.unwrap_or(ROOT));
        let clip_aabbs = self.scene.clips.iter().map(|clip| clip.aabb_clip).collect();
        CanvasOutput {
            regions: self.regions,
            semantics: self.semantics,
            focus_order: self.focus_order,
            focus_emits: self.focus_emits,
            scroll_zones: self.scroll_zones,
            ranges: self.ranges,
            glyph_count: self.glyphs_emitted,
            node_spans: self.node_spans,
            emitted_widgets: self.emitted_widgets,
            overlay_entries: self.overlay_entries,
            text_arena: self.text_arena_buf,
            text_spans: self.text_spans_buf,
            clip_aabbs,
        }
    }
}

/// 字形运行段的墨水边界。
#[must_use]
pub fn quads_bounds(quads: &[GlyphQuad]) -> Option<Rect> {
    let first = quads.first()?;
    let mut bounds = first.rect;
    for quad in &quads[1..] {
        bounds = bounds.union(&quad.rect);
    }
    Some(bounds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gallery::{Gallery, Labels, palette};

    /// 基于空场景的画布。
    fn canvas<'a>(
        scene: &'a mut Gallery,
        labels: &'a mut Labels,
        palette: &'a Palette,
    ) -> Canvas<'a> {
        Canvas::new(
            scene,
            labels,
            palette,
            (400.0, 400.0),
            None,
            None,
            None,
            1.0,
            false,
        )
    }

    /// `index` 处裁剪节点的圆角半径。
    fn radii_of(node: &GpuClipNode, slot: usize) -> [f32; 4] {
        let packed = if slot == 0 {
            node.radii_0
        } else {
            node.radii_1
        };
        unbound_math::f16::unpack_radii(packed)
    }

    /// `index` 处裁剪节点的圆角矩形。
    fn rounded_of(node: &GpuClipNode, slot: usize) -> [f32; 4] {
        if slot == 0 {
            node.rounded_clip_0
        } else {
            node.rounded_clip_1
        }
    }

    #[test]
    fn a_third_level_plain_clip_keeps_the_rounded_ancestor() {
        let mut scene = Gallery::new();
        let mut labels = Labels::new();
        let palette = palette();
        let mut canvas = canvas(&mut scene, &mut labels, &palette);

        let outer = Rect::new(10.0, 10.0, 120.0, 120.0);
        canvas.begin_clip_rounded(outer, 12.0);
        canvas.begin_clip(Rect::new(20.0, 20.0, 80.0, 80.0));
        canvas.begin_clip(Rect::new(30.0, 30.0, 40.0, 40.0));

        let node = canvas.scene.clips.last().expect("three clip nodes");
        assert_eq!(
            radii_of(node, 0),
            [12.0; 4],
            "the innermost clip lost the rounded ancestor"
        );
        assert_eq!(
            rounded_of(node, 0),
            [70.0, 70.0, 60.0, 60.0],
            "the rounded slot must describe the outer rounded rectangle"
        );
    }

    #[test]
    fn a_nested_rounded_clip_keeps_both_shapes() {
        let mut scene = Gallery::new();
        let mut labels = Labels::new();
        let palette = palette();
        let mut canvas = canvas(&mut scene, &mut labels, &palette);

        canvas.begin_clip_rounded(Rect::new(0.0, 0.0, 100.0, 100.0), 12.0);
        canvas.begin_clip_rounded(Rect::new(10.0, 10.0, 40.0, 40.0), 4.0);

        let node = canvas.scene.clips.last().expect("two clip nodes");
        assert_eq!(
            radii_of(node, 0),
            [4.0; 4],
            "the inner shape is the first slot"
        );
        assert_eq!(
            radii_of(node, 1),
            [12.0; 4],
            "the outer shape is the second slot"
        );
    }

    #[test]
    fn emit_tooltip_rich_preserves_win11_shell_and_pointer_passthrough() {
        use unbound_theme::Token;
        use unbound_widgets::overlay::Placement;
        use unbound_widgets::tooltip::TooltipDesc;

        let mut scene = Gallery::new();
        let mut labels = Labels::new();
        let palette = palette();
        let mut canvas = canvas(&mut scene, &mut labels, &palette).with_surface_context(
            unbound_widgets::SurfaceContext::default().with_supports_backdrop(true),
        );
        let anchor = Rect::new(120.0, 140.0, 80.0, 28.0);
        let viewport = canvas.viewport;
        let desc = TooltipDesc::rich(anchor, viewport, Vec2::new(140.0, 32.0))
            .with_label("Rich Tooltip")
            .with_placement(Placement::Top);

        let layout = canvas.emit_tooltip_rich(999, 1, &desc, |_c, content_r, z| {
            let mut child = WidgetOutput::default();
            child.primitives.push(unbound_widgets::primitive::surface(
                content_r,
                2.0,
                Token::SURFACE_RAISED,
                z,
            ));
            child.hit = Some(HitRegion::ui(777, u32::from(z), content_r));
            child.focusable = true;
            child
        });
        assert!(viewport.contains_rect(&layout.outer_rect));
        let out = canvas.finish();
        assert!(
            out.regions.is_empty(),
            "rich tooltip must never register any hit region"
        );
        assert!(
            out.focus_order.is_empty(),
            "rich tooltip must never enter focus order"
        );
        assert!(out.emitted_widgets.contains(&WidgetCatalogId::ToolTip));
        // ADR-0126：气泡外壳统一经 `SurfaceChrome::overlay` 解析，默认 Acrylic 下为
        // `ACRYLIC_TINT_TRANSIENT` 底板 + 1px `FLYOUT_STROKE` 描边 + 4.0px 圆角，不再手写纯色外壳。
        let has_overlay_shell = scene.primitives.iter().any(|p| {
            p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
                && p.border_token_or_tex == u32::from(Token::FLYOUT_STROKE.raw())
                && (unbound_math::f16::unpack_radii(p.corner_radii)[0] - 4.0).abs() < 0.05
        });
        assert!(
            has_overlay_shell,
            "tooltip shell must resolve through unified overlay chrome (FLYOUT_STROKE + 4px radius)"
        );
    }

    #[test]
    fn control_output_intersects_local_clips_with_outer_clip_stack() {
        let mut scene = Gallery::new();
        let mut labels = Labels::new();
        let palette = palette();
        let mut canvas = canvas(&mut scene, &mut labels, &palette);

        let outer = Rect::new(10.0, 10.0, 200.0, 200.0);
        canvas.begin_clip_rounded(outer, 8.0);

        let mut widget_out = WidgetOutput::default();
        let local_idx = widget_out.push_clip(GpuClipNode::from_aabb([0.0, 40.0, 180.0, 150.0]));
        widget_out.primitives.push(GpuPrimitiveInstance {
            clip_idx: local_idx,
            ..Default::default()
        });
        widget_out.primitives.push(GpuPrimitiveInstance {
            clip_idx: CLIP_NONE,
            ..Default::default()
        });

        canvas.control_output(0, &widget_out);
        canvas.end_clip();

        assert_eq!(canvas.scene.clips.len(), 2);
        assert_eq!(canvas.scene.primitives[0].clip_idx, 1);
        assert_eq!(canvas.scene.clips[1].aabb_clip, [10.0, 40.0, 180.0, 150.0]);
        assert_eq!(radii_of(&canvas.scene.clips[1], 0), [8.0; 4]);
        assert_eq!(canvas.scene.primitives[1].clip_idx, 0);
    }

    #[test]
    fn shadow_uses_surface_chrome_and_elevation_tier() {
        let mut scene = Gallery::new();
        let mut labels = Labels::new();
        let palette = palette();
        let mut canvas = canvas(&mut scene, &mut labels, &palette);

        let rect = Rect::new(20.0, 20.0, 120.0, 60.0);
        canvas.shadow(rect, 8.0, 20.0);

        assert!(!canvas.scene.primitives.is_empty());
        assert!(
            canvas
                .scene
                .primitives
                .iter()
                .all(|p| p.prim_type() != unbound_gpu::data::PrimType::Shadow)
        );
        assert_eq!(
            Canvas::elevation_tier_for_blur(8.0),
            unbound_theme::OverlayElevationTier::Tooltip
        );
        assert_eq!(
            Canvas::elevation_tier_for_blur(18.0),
            unbound_theme::OverlayElevationTier::Menu
        );
        assert_eq!(
            Canvas::elevation_tier_for_blur(20.0),
            unbound_theme::OverlayElevationTier::Island
        );
        assert_eq!(
            Canvas::elevation_tier_for_blur(24.0),
            unbound_theme::OverlayElevationTier::Flyout
        );
        assert_eq!(
            Canvas::elevation_tier_for_blur(40.0),
            unbound_theme::OverlayElevationTier::Modal
        );
    }

    #[test]
    fn overlay_surfaces_partition_by_z_band_and_tooltip_coexists() {
        use unbound_abi::LayerTier;
        use unbound_widgets::OverlaySurface;
        use unbound_widgets::overlay::OverlayKind;

        let mut scene = Gallery::new();
        let mut labels = Labels::new();
        let palette = palette();
        let mut canvas = canvas(&mut scene, &mut labels, &palette);

        let mut out = WidgetOutput::default();
        out.overlays
            .push(OverlaySurface::menu(1, Rect::new(10.0, 10.0, 100.0, 80.0)));
        out.overlays.push(OverlaySurface::modal(
            2,
            Rect::new(40.0, 40.0, 200.0, 120.0),
        ));
        out.overlays.push(OverlaySurface::tooltip(
            3,
            Rect::new(12.0, 12.0, 60.0, 24.0),
        ));
        canvas.control_output(0, &out);

        let finished = canvas.finish();
        assert_eq!(finished.overlay_entries.len(), 3);
        assert_eq!(
            Canvas::overlay_z_band(OverlayKind::Menu),
            LayerTier::TransientPopup
        );
        assert_eq!(
            Canvas::overlay_z_band(OverlayKind::Modal),
            LayerTier::ModalStack
        );
        assert_eq!(
            Canvas::overlay_z_band(OverlayKind::Tooltip),
            LayerTier::TopMost
        );
        let menu_z = finished.overlay_entries[0];
        let modal_z = finished.overlay_entries[1];
        let tip_z = finished.overlay_entries[2];
        assert_eq!(menu_z.1, OverlayKind::Menu);
        assert_eq!(modal_z.1, OverlayKind::Modal);
        assert_eq!(tip_z.1, OverlayKind::Tooltip);
        assert!(finished.regions.is_empty());
    }
}
