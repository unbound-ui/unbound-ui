//! 模态对话框（Modal）：遮罩层、卡片与焦点作用域。
//!
//! 模态框不仅是一张浮动卡片。它同时拥有三项要素：
//!
//! * 覆盖全视口的**遮罩层（scrim）**命中区域，吞掉所有指向底层 UI 的指针事件，
//! * 接收正常输入的**卡片**及其子控件，
//! * **焦点作用域**，由调用方安装到 [`unbound_input::FocusManager::push_trap`]，防止 `Tab` 键逃逸到背景。
//!
//! 将三者置于同一发射器中使其绝不会彼此脱节：没有遮罩层或没有焦点作用域的模态框在此无法构造。

use accesskit::Role;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{
    FocusId, FocusManager, FocusTrapLevel, FocusTree, HitRegion, PORTAL_LAYER, ScopeId,
};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::overlay::{BackdropRequest, OverlayEntry};
use crate::primitive::{instance, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome, SurfaceOverride};
use crate::{ControlState, WidgetDesc, WidgetOutput};

/// 模态框的命中测试层级：高于普通浮层。
pub const MODAL_LAYER: u8 = PORTAL_LAYER + 1;
/// 模态对话框海拔阴影模糊半径。对齐 WinUI 3 `DialogElevation`（40px 解析阴影）。
pub const MODAL_SHADOW: f32 = OverlayElevationTier::Modal.shadow_radius();
/// 模态对话框默认圆角半径。对齐 WinUI 3 `OverlayCornerRadius = 8`（ContentDialog 标准圆角）。
pub const MODAL_RADIUS: f32 = 8.0;
/// 模态对话框外描边厚度。对齐 WinUI 3 `SurfaceStroke`（1px 微描边）。
pub const MODAL_BORDER_WIDTH: f32 = 1.0;
/// 标准标题栏关闭按钮尺寸。
pub const MODAL_CLOSE_SIZE: f32 = 24.0;
/// 默认底部操作按钮宽度。
pub const MODAL_ACTION_WIDTH: f32 = 88.0;
/// 两个底部操作按钮之间的间距。对齐 WinUI `ContentDialogButtonSpacing = 8`。
pub const MODAL_ACTION_GAP: f32 = 8.0;
/// 底部栏水平内边距。对齐 WinUI `ContentDialogPadding = 24`。
pub const MODAL_FOOTER_PADDING: f32 = 24.0;

/// 模态框与视口边界之间的默认安全留白总和（上下 / 左右各 16px，合计 32px）。
pub const MODAL_VIEWPORT_INSET: f32 = 32.0;

/// 标准模态框尺寸档位（`sm`/`md`/`lg`/`xl` 为宽度预设加自适应高度，`full` 为近全屏工作台）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModalSizePreset {
    /// 小宽弹窗（宽度 420dp，高度随内容自适应至视口安全区上限）。
    Sm,
    /// 默认中宽弹窗（宽度 560dp，高度随内容自适应至视口安全区上限）。
    #[default]
    Md,
    /// 大宽弹窗（宽度 760dp，高度随内容自适应至视口安全区上限）。
    Lg,
    /// 超宽弹窗（宽度 960dp，高度随内容自适应至视口安全区上限）。
    Xl,
    /// 近全屏工作台弹窗（占视口 92% × 90%）。
    Full,
}

impl ModalSizePreset {
    /// 返回宽度预设值；[`Self::Full`] 按视口比例计算故返回 `None`。
    #[must_use]
    pub const fn preset_width(self) -> Option<f32> {
        match self {
            Self::Sm => Some(420.0),
            Self::Md => Some(560.0),
            Self::Lg => Some(760.0),
            Self::Xl => Some(960.0),
            Self::Full => None,
        }
    }

    /// 判断当前档位是否采用内容自适应高度模型（`Full` 除外）。
    #[must_use]
    pub const fn is_adaptive_height(self) -> bool {
        !matches!(self, Self::Full)
    }

    /// 在给定视口内解析目标宽度（受视口扣除安全留白后的上限钳制）。
    #[must_use]
    pub fn resolve_width(self, viewport: Rect) -> f32 {
        let target_w = match self.preset_width() {
            Some(w) => w,
            None => viewport.width() * 0.92,
        };
        let max_w = (viewport.width() - MODAL_VIEWPORT_INSET).max(200.0);
        target_w.min(max_w).min(viewport.width().max(0.0))
    }

    /// 在给定视口内解析允许的最大高度上限（`Sm/Md/Lg/Xl` 为 `vp_h - 32dp`，`Full` 为 `90%` 视口高）。
    #[must_use]
    pub fn resolve_max_height(self, viewport: Rect) -> f32 {
        let safe_max_h = (viewport.height() - MODAL_VIEWPORT_INSET)
            .max(160.0)
            .min(viewport.height().max(0.0));
        match self {
            Self::Full => (viewport.height() * 0.90).min(safe_max_h),
            Self::Sm | Self::Md | Self::Lg | Self::Xl => safe_max_h,
        }
    }

    /// 按内容自然高度在给定视口内解析自适应居中模态框矩形。
    ///
    /// - `Sm / Md / Lg / Xl`：采用对应宽度预设，高度紧贴 `natural_content_height`（最小 120dp），
    ///   高窗下可自然伸展直至 `vp_h - 32dp`，矮窗下严格不超出安全区；
    /// - `Full`：保持 `92% × 90%` 近全屏工作台比例。
    #[must_use]
    pub fn resolve_adaptive_rect(self, viewport: Rect, natural_content_height: f32) -> Rect {
        let w = self.resolve_width(viewport);
        let max_h = self.resolve_max_height(viewport);
        let h = match self {
            Self::Full => max_h,
            Self::Sm | Self::Md | Self::Lg | Self::Xl => {
                let desired = if natural_content_height.is_finite() {
                    natural_content_height.max(120.0)
                } else {
                    max_h
                };
                desired.min(max_h)
            }
        };
        Rect::new(
            viewport.origin.x + (viewport.width() - w) * 0.5,
            viewport.origin.y + (viewport.height() - h) * 0.5,
            w,
            h,
        )
    }

    /// 在给定视口内解析居中模态框最大可用边界矩形（无内容测量值时以视口安全区上限为高度）。
    #[must_use]
    pub fn resolve_centered_rect(self, viewport: Rect) -> Rect {
        let w = self.resolve_width(viewport);
        let h = self.resolve_max_height(viewport);
        Rect::new(
            viewport.origin.x + (viewport.width() - w) * 0.5,
            viewport.origin.y + (viewport.height() - h) * 0.5,
            w,
            h,
        )
    }
}

/// 模态对话框描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ModalDesc {
    /// 对话框卡片矩形。
    pub rect: Rect,
    /// 无障碍标题。
    pub label: String,
    /// 圆角半径。
    pub radius: f32,
    /// 绘制顺序键。
    pub z: u16,
    /// 遮罩层背后的背景模糊半径；`0.0` 表示禁用。
    pub backdrop_blur: f32,
    /// 是否绘制标准标题栏关闭按钮。
    pub close_button: bool,
    /// 关闭按钮在其中居中的标题栏高度。
    pub title_bar_height: f32,
    /// 底部操作栏高度；`0.0` 表示隐藏底部栏。
    pub footer_height: f32,
    /// 可选局部表面材质覆写逃生舱（ADR-0085）。
    pub surface_override: Option<SurfaceOverride>,
}

impl ModalDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            // 对齐 WinUI `OverlayCornerRadius = 8`（ContentDialog 的 CornerRadius）。
            radius: 8.0,
            z: 950,
            backdrop_blur: 0.0,
            close_button: false,
            title_bar_height: 44.0,
            footer_height: 0.0,
            surface_override: None,
        }
    }

    /// 附加局部表面材质覆写逃生舱（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 设置无障碍标题。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 启用标准标题栏关闭按钮。
    #[must_use]
    pub fn with_close_button(mut self) -> Self {
        self.close_button = true;
        self
    }

    /// 启用指定高度的底部操作栏。
    #[must_use]
    pub fn with_footer(mut self, height: f32) -> Self {
        self.footer_height = height;
        self
    }

    /// 标题栏矩形。
    #[must_use]
    pub fn title_bar_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.rect.width(),
            self.title_bar_height,
        )
    }

    /// 关闭按钮矩形（若已启用）。
    #[must_use]
    pub fn close_button_rect(&self) -> Option<Rect> {
        self.close_button.then(|| {
            Rect::new(
                self.rect.max().x - 12.0 - MODAL_CLOSE_SIZE,
                self.rect.origin.y + (self.title_bar_height - MODAL_CLOSE_SIZE) * 0.5,
                MODAL_CLOSE_SIZE,
                MODAL_CLOSE_SIZE,
            )
        })
    }

    /// 底部栏矩形（若配置了底部栏高度）。
    #[must_use]
    pub fn footer_rect(&self) -> Option<Rect> {
        (self.footer_height > 0.0).then(|| {
            Rect::new(
                self.rect.origin.x,
                self.rect.max().y - self.footer_height,
                self.rect.width(),
                self.footer_height,
            )
        })
    }

    /// `count` 个等宽底部操作按钮的矩形列表。
    ///
    /// 操作按钮在底部栏中右对齐，按调用方发射顺序从左到右排列，因此主操作位于最后一个矩形。
    #[must_use]
    pub fn footer_actions(&self, count: usize) -> Vec<Rect> {
        let Some(footer) = self.footer_rect() else {
            return Vec::new();
        };
        if count == 0 {
            return Vec::new();
        }
        let total = count as f32 * MODAL_ACTION_WIDTH + (count - 1) as f32 * MODAL_ACTION_GAP;
        let first_x = footer.max().x - MODAL_FOOTER_PADDING - total;
        let y = footer.origin.y + (footer.height() - 32.0) * 0.5;
        (0..count)
            .map(|index| {
                Rect::new(
                    first_x + index as f32 * (MODAL_ACTION_WIDTH + MODAL_ACTION_GAP),
                    y,
                    MODAL_ACTION_WIDTH,
                    32.0,
                )
            })
            .collect()
    }
}

/// 一个或多个打开模态框的焦点栈。
///
/// 打开时压入原焦点节点；关闭时弹出并恢复。该栈支持嵌套，
/// 因此从另一个对话框打开“确定要继续吗？”对话框后关闭时，键盘焦点会回到第一个对话框。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModalFocus {
    scopes: Vec<ScopeId>,
}

impl ModalFocus {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 安装作用域级模态焦点陷阱并向恢复栈压入当前焦点。
    pub fn open(&mut self, focus: &mut FocusManager, scope: ScopeId) {
        self.scopes.push(scope);
        focus.push_return_focus_for(scope);
        focus.push_trap(scope, FocusTrapLevel::Modal);
    }

    /// 移除栈顶模态陷阱并从恢复栈还原先前焦点。
    ///
    /// 返回恢复后的聚焦节点（若存在）。
    pub fn close(&mut self, focus: &mut FocusManager, tree: &FocusTree) -> Option<FocusId> {
        let scope = self.scopes.pop()?;
        focus.pop_trap(scope);
        focus.restore_return_focus(tree, scope, false);
        focus.focused()
    }

    /// 当前活跃的模态作用域栈，最外层在前。
    #[must_use]
    pub fn scopes(&self) -> &[ScopeId] {
        &self.scopes
    }

    /// 当前打开的模态框数量。
    #[must_use]
    pub fn depth(&self) -> usize {
        self.scopes.len()
    }
}

/// 绑定了身份标识的模态框描述符。
#[derive(Clone, Debug)]
pub struct ModalWidget {
    /// 卡片节点。
    pub node: u64,
    /// 遮罩层覆盖的视口。
    pub viewport: Rect,
    /// 模态框描述符。
    pub desc: ModalDesc,
    /// 对话框对应的声明式焦点作用域标识。
    pub focus_scope: ScopeId,
}

impl WidgetDesc for ModalWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, _glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        emit_modal(
            self.node,
            self.viewport,
            &self.desc,
            self.focus_scope,
            state,
        )
        .output
    }
}

/// 单个模态框的发射结果。
#[derive(Clone, Debug)]
pub struct ModalOutput {
    /// 卡片及其命中区域。
    pub output: WidgetOutput,
    /// 遮罩层（必须在卡片**之外**单独安装）。
    pub scrim: HitRegion,
    /// 调用方需推入的浮层栈条目。
    pub entry: OverlayEntry,
    /// 当 `backdrop_blur > 0` 时的模糊请求。
    pub backdrop: Option<BackdropRequest>,
}

/// 发射模态对话框。
#[must_use]
pub fn emit_modal(
    node: u64,
    viewport: Rect,
    desc: &ModalDesc,
    focus_scope: ScopeId,
    state: ControlState,
) -> ModalOutput {
    let rect = desc.rect;
    let card_z = desc.z.saturating_add(1);
    let content_z = desc.z.saturating_add(2);
    // 遮罩层位于 `desc.z`，模态卡片经 `SurfaceChrome::dialog`（0 模糊高对比实底）置于 `card_z`，关闭叉号置于 `content_z`。
    let chrome = SurfaceChrome::dialog(rect, card_z)
        .with_node(node)
        .with_radius(desc.radius)
        .with_elevation(OverlayElevationTier::Modal)
        .with_border_width(MODAL_BORDER_WIDTH)
        .with_override_opt(desc.surface_override);
    let mut primitives: Vec<GpuPrimitiveInstance> =
        vec![surface(viewport, 0.0, Token::SCRIM, desc.z)];
    let mut payloads: Vec<GpuPayload> = Vec::new();

    if let Some(button) = desc.close_button_rect() {
        let inset = 6.0;
        let a = (button.origin.x + inset, button.origin.y + inset);
        let b = (button.max().x - inset, button.max().y - inset);
        let c = (button.max().x - inset, button.origin.y + inset);
        let d = (button.origin.x + inset, button.max().y - inset);
        for (from, to) in [(a, b), (c, d)] {
            let (mut primitive, payload) = close_stroke(from, to, Token::TEXT_SECONDARY, content_z);
            primitive.extra_payload_idx = payloads.len() as u32;
            primitives.push(primitive);
            payloads.push(payload);
        }
    }

    let card_hit = HitRegion::new(node, MODAL_LAYER, u32::from(desc.z), rect);
    let scrim = HitRegion::new(node ^ (1 << 63), PORTAL_LAYER, 0, viewport);
    let modal_label = if desc.label.is_empty() {
        "Dialog".to_owned()
    } else {
        desc.label.clone()
    };
    let a11y = unbound_a11y::A11yNode::new(Role::Dialog, modal_label, rect)
        .with_modal(true)
        .disabled(state.disabled);
    let mut sub_a11y = smallvec::SmallVec::new();
    if let Some(button) = desc.close_button_rect() {
        sub_a11y.push((
            node ^ 0x4D4F_444C_434C,
            unbound_a11y::A11yNode::new(
                Role::Button,
                crate::BuiltinWidgetLabels::current().close,
                button,
            )
                .clickable()
                .disabled(state.disabled),
        ));
    }
    let entry = OverlayEntry::modal(node, rect, focus_scope);
    let backdrop = BackdropRequest::new(node, viewport, desc.backdrop_blur);

    ModalOutput {
        output: WidgetOutput {
            primitives,
            payloads,
            hit: Some(card_hit),
            a11y: Some(a11y),
            sub_a11y,
            focusable: false,
            ..Default::default()
        }
        .with_surface(chrome),
        scrim,
        entry,
        backdrop,
    }
}

/// 关闭按钮叉号的单段二次描边。
fn close_stroke(
    from: (f32, f32),
    to: (f32, f32),
    color: Token,
    z: u16,
) -> (GpuPrimitiveInstance, GpuPayload) {
    let pad = 2.5_f32;
    let origin = Rect::new(
        from.0.min(to.0) - pad,
        from.1.min(to.1) - pad,
        (from.0 - to.0).abs() + pad * 2.0,
        (from.1 - to.1).abs() + pad * 2.0,
    );
    let primitive = instance(
        origin,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    let payload = GpuPayload::curve(
        [from.0 - origin.origin.x, from.1 - origin.origin.y],
        [
            (from.0 + to.0) * 0.5 - origin.origin.x,
            (from.1 + to.1) * 0.5 - origin.origin.y,
        ],
        [to.0 - origin.origin.x, to.1 - origin.origin.y],
        1.5,
    );
    (primitive, payload)
}

/// 可拖拽模态框位置状态机。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct DraggableModalState {
    pub offset: unbound_math::Vec2,
    drag_anchor: Option<unbound_math::Vec2>,
}

impl DraggableModalState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            offset: unbound_math::Vec2::ZERO,
            drag_anchor: None,
        }
    }

    pub fn begin_drag(&mut self, pointer: unbound_math::Vec2) {
        self.drag_anchor = Some(pointer - self.offset);
    }

    pub fn drag_to(
        &mut self,
        pointer: unbound_math::Vec2,
        viewport: Rect,
        modal_size: unbound_math::Vec2,
    ) -> Rect {
        if let Some(anchor) = self.drag_anchor {
            self.offset = pointer - anchor;
        }
        let base_x = viewport.center().x - modal_size.x * 0.5 + self.offset.x;
        let base_y = viewport.center().y - modal_size.y * 0.5 + self.offset.y;
        let clamped_x = base_x.clamp(
            viewport.origin.x,
            (viewport.max().x - modal_size.x).max(viewport.origin.x),
        );
        let clamped_y = base_y.clamp(
            viewport.origin.y,
            (viewport.max().y - modal_size.y).max(viewport.origin.y),
        );
        Rect::new(clamped_x, clamped_y, modal_size.x, modal_size.y)
    }

    pub fn end_drag(&mut self) {
        self.drag_anchor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 1280.0, 720.0)
    }

    #[test]
    fn a_modal_paints_a_scrim_card_and_border() {
        let desc = ModalDesc::new(Rect::new(340.0, 160.0, 600.0, 400.0)).with_label("Settings");
        let output = emit_modal(
            5,
            viewport(),
            &desc,
            ScopeId::from_raw(5),
            ControlState::default(),
        );
        assert_eq!(output.output.primitives.len(), 1);
        assert_eq!(output.output.surfaces.len(), 1);
        assert_eq!(output.output.surfaces[0].role, crate::SurfaceRole::Dialog);
        assert_eq!(
            output.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Modal.shadow_radius()
        );
        assert_eq!(output.scrim.bounds, viewport());
        assert_eq!(output.scrim.layer, PORTAL_LAYER);
        assert_eq!(output.output.hit.as_ref().unwrap().layer, MODAL_LAYER);
        assert_eq!(output.entry.focus_scope, Some(ScopeId::from_raw(5)));
        assert_eq!(
            output.output.a11y.as_ref().map(|node| node.role),
            Some(Role::Dialog)
        );
        let mut collector = crate::SceneCollector::new(0);
        collector.push(5, output.output);
        assert_eq!(collector.primitives.len(), 2);
        assert!(
            collector.backdrops.is_empty(),
            "Modal uses SurfaceChrome::dialog (0-blur opaque solid)"
        );
    }

    #[test]
    fn a_blur_request_is_only_emitted_when_asked_for() {
        let desc = ModalDesc::new(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!(
            emit_modal(
                1,
                viewport(),
                &desc,
                ScopeId::from_raw(1),
                ControlState::default(),
            )
            .backdrop
            .is_none()
        );
        let blurred = ModalDesc {
            backdrop_blur: 12.0,
            ..desc
        };
        let output = emit_modal(
            1,
            viewport(),
            &blurred,
            ScopeId::from_raw(1),
            ControlState::default(),
        );
        assert_eq!(output.backdrop.map(|request| request.blur), Some(12.0));
    }

    #[test]
    fn modal_exposes_dialog_role_and_modal_flag() {
        let desc = ModalDesc::new(Rect::new(100.0, 100.0, 400.0, 240.0));
        let out = emit_modal(
            1,
            viewport(),
            &desc,
            ScopeId::from_raw(1),
            ControlState::default(),
        );
        let a11y = out.output.a11y.expect("modal a11y");
        assert_eq!(a11y.role, Role::Dialog);
        assert!(a11y.modal);
        assert!(!a11y.label.is_empty());
    }
}
