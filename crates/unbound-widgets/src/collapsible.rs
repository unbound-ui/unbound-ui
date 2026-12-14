//! 单分区折叠面板（Collapsible / Disclosure），支持弹簧展开进度。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// [`CollapsibleDesc`] 的交互状态。
#[derive(Clone, Debug, PartialEq)]
pub struct CollapsibleState {
    /// 目标展开状态。
    pub open: bool,
    /// 归一化 `[0.0, 1.0]` 弹簧展开进度。
    pub progress: f32,
}

impl Default for CollapsibleState {
    fn default() -> Self {
        Self {
            open: false,
            progress: 0.0,
        }
    }
}

impl CollapsibleState {
    /// 切换展开/折叠状态。
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// 归约折叠面板标题键盘操作：`Enter`/`Space`（无修饰键）切换展开并产出 `WidgetIntent::Expanded`。
    #[must_use]
    pub fn handle_key(
        &mut self,
        chord: &unbound_input::KeyChord,
    ) -> crate::ergonomics::WidgetReduceOutcome {
        if chord.ctrl || chord.alt || chord.meta {
            return crate::ergonomics::WidgetReduceOutcome::ignored();
        }
        // shortcut-gate: allow: 兼容旧版直接按键调用，命令化入口为 handle_command
        match chord.key {
            unbound_input::KeyName::Named("Enter" | "Space")
            | unbound_input::KeyName::Char(' ') => {
                self.toggle();
                crate::ergonomics::WidgetReduceOutcome::with_intent(
                    crate::ergonomics::WidgetIntent::Expanded(self.open),
                )
            }
            _ => crate::ergonomics::WidgetReduceOutcome::ignored(),
        }
    }

    /// 处理已解析的命令事件（确认切换展开态）。
    #[must_use]
    pub fn handle_command(
        &mut self,
        id: &unbound_input::CommandId,
    ) -> crate::ergonomics::WidgetReduceOutcome {
        if id.as_str() == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            self.toggle();
            crate::ergonomics::WidgetReduceOutcome::with_intent(
                crate::ergonomics::WidgetIntent::Expanded(self.open),
            )
        } else {
            crate::ergonomics::WidgetReduceOutcome::ignored()
        }
    }

    /// 朝目标状态 `open` 步进动画。
    pub fn tick(&mut self, dt: f32) -> bool {
        self.tick_with_policy(dt, MotionPolicy::normal())
    }

    /// 在给定 [`MotionPolicy`] 下按 `MotionCategory::Movement` 朝目标状态 `open` 步进动画。
    pub fn tick_with_policy(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        let target = if self.open { 1.0 } else { 0.0 };
        if policy.should_snap_for(MotionCategory::Movement, false) {
            self.progress = target;
            return false;
        }
        let diff = target - self.progress;
        if diff.abs() <= 0.005 {
            self.progress = target;
            false
        } else {
            let scaled_dt = policy.effective_dt_for(MotionCategory::Movement, dt);
            self.progress += diff * (scaled_dt * 12.0).clamp(0.0, 1.0);
            true
        }
    }
}

/// 单分区 [`Collapsible`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CollapsibleDesc {
    /// 外层边界矩形。
    pub rect: Rect,
    /// 标题栏触发文本。
    pub title: String,
    /// 是否处于展开状态（`progress` 位于 `0.0..=1.0`）。
    pub open: bool,
    /// 归一化展开进度 `[0.0, 1.0]`。
    pub progress: f32,
    /// 基础 z-index。
    pub z: u16,
}

impl CollapsibleDesc {
    /// 创建折叠面板描述符。
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, open: bool) -> Self {
        Self {
            rect,
            title: title.into(),
            open,
            progress: if open { 1.0 } else { 0.0 },
            z: 600,
        }
    }
}

/// 发射固定形状的折叠面板（1 外框 + 1 标题栏 + 1 箭头 + 1 内容区 + 1 焦点环 = 5 个图元）。
#[must_use]
pub fn emit_collapsible(
    node: u64,
    desc: &CollapsibleDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(5 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    let border = if hovered || state.focused {
        Token::FOCUS_RING
    } else {
        Token::CARD_BORDER
    };
    primitives.push(outlined(
        desc.rect,
        4.0,            // ControlCornerRadius = 4
        Token::CARD_BG, // CardBackgroundFillColorDefault
        border,
        1.0,
        0.0,
        desc.z,
    ));

    // ExpanderMinHeight = 48
    let header_h = 48.0_f32.min(desc.rect.height());
    let header_r = Rect::new(
        desc.rect.origin.x,
        desc.rect.origin.y,
        desc.rect.width(),
        header_h,
    );
    primitives.push(surface(
        header_r,
        4.0, // ControlCornerRadius = 4
        if hovered {
            Token::HOVER // SubtleFillColorSecondary
        } else {
            Token::CARD_BG // CardBackgroundFillColorDefault
        },
        desc.z + 1,
    ));

    // ExpanderChevronButtonSize = 32，ExpanderChevronMargin = 20,0,8,0。
    let chev_cx = header_r.max().x - 8.0 - 16.0;
    let chev_cy = header_r.origin.y + header_h * 0.5;
    // ExpanderChevronForeground = TextFillColorPrimary（开关两态同色）。
    let chev_col = Token::TEXT_PRIMARY;
    if desc.open {
        curve_stroke(
            [chev_cx - 4.0, chev_cy - 2.0],
            [chev_cx, chev_cy + 2.0],
            1.5,
            chev_col,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
        curve_stroke(
            [chev_cx, chev_cy + 2.0],
            [chev_cx + 4.0, chev_cy - 2.0],
            1.5,
            chev_col,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    } else {
        curve_stroke(
            [chev_cx - 2.0, chev_cy - 4.0],
            [chev_cx + 2.0, chev_cy],
            1.5,
            chev_col,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
        curve_stroke(
            [chev_cx + 2.0, chev_cy],
            [chev_cx - 2.0, chev_cy + 4.0],
            1.5,
            chev_col,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    let body_h = ((desc.rect.height() - header_h) * desc.progress.clamp(0.0, 1.0)).max(0.0);
    let body_r = Rect::new(
        desc.rect.origin.x + 2.0,
        desc.rect.origin.y + header_h,
        (desc.rect.width() - 4.0).max(1.0),
        body_h.max(1.0),
    );
    let mut body = surface(body_r, 4.0, Token::CARD_BG, desc.z + 1);
    if desc.progress <= 0.01 {
        body.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(body.depth_u16(), 0.0);
    }
    primitives.push(body);

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, 4.0));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 4,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z + 1), header_r)
            .with_cursor(CursorKind::Pointer)
    });
    let title = if desc.title.trim().is_empty() {
        "Collapsible section".to_owned()
    } else {
        desc.title.clone()
    };
    let mut a11y = A11yNode::new(Role::DisclosureTriangle, title, header_r)
        .clickable()
        .disabled(state.disabled)
        .expanded(desc.open);
    if !state.disabled {
        a11y.actions.insert(if desc.open {
            A11yAction::Collapse
        } else {
            A11yAction::Expand
        });
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };
    if !state.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}
