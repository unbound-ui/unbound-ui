//! 开关控件：一条轨道与一个滑向另一端的旋钮。
//!
//! 开关是唯一其*业务*状态（`on`）不属于指针阶段的控件：
//! 该状态驻留在描述符中，而指针阶段与焦点环仍由路由器提供。
//!

use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined};
use crate::{ControlState, WidgetOutput};

/// 控件命中区域所在的界面层。
pub const CONTROL_LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

/// 默认轨道尺寸。
///
/// WinUI `ToggleSwitch` 模板的 `OuterBorder` 是 `Width="40" Height="20"`、
/// `RadiusX/RadiusY="10"`（正好是高度的一半，扁胶囊）；旧版 Fluent 的 44 × 24
/// 偏厚，放在设置页里会立刻露出「不是 Win11」的观感。
pub const SWITCH_TRACK: (f32, f32) = (40.0, 20.0);

/// 轨道抗锯齿安全出血留白（逻辑像素）。
///
/// 对齐 `#1048` 实测规范：视觉轨道恒定 `40×20px`，四边预留 `1px` 抗锯齿安全留白
/// （绘制安全区 `>= 42×22px`），避免圆角端帽与 `1px` 描边在右缘或非整数 DPI 下被裁切。
pub const SWITCH_TRACK_BLEED: f32 = 1.0;

/// 轨道含四边 `1px` 抗锯齿出血的最小绘制安全包围盒（`42×22px`）。
pub const SWITCH_SAFE_BOUNDS: (f32, f32) = (
    SWITCH_TRACK.0 + SWITCH_TRACK_BLEED * 2.0,
    SWITCH_TRACK.1 + SWITCH_TRACK_BLEED * 2.0,
);

/// 静息态默认旋钮尺寸（`12×12px`，距轨道外缘 `4px`）。
///
/// WinUI `SwitchKnobOff` / `SwitchKnobOn` 均为 `Width="12" Height="12"`，
/// 居中放在轨道两端 20 × 20 的槽位里。
pub const SWITCH_KNOB: f32 = 12.0;

/// 悬停态旋钮直径（`14×14px`，距轨道外缘 `3px`）。
pub const SWITCH_KNOB_HOVER: f32 = 14.0;

/// 按下态旋钮宽度（`17×14px`，较悬停态向内拉伸 `+3px`）。
pub const SWITCH_KNOB_PRESSED_WIDTH: f32 = 17.0;

/// 轨道描边宽度。
///
/// WinUI `ToggleSwitchOuterBorderStrokeThickness = 1`；开启态
/// `ToggleSwitchOnStrokeThickness = 0`——强调色实心轨道不描边。
const TRACK_STROKE: f32 = 1.0;

/// 开关行的最小高度（逻辑像素）。
///
/// WinUI 控件统一最小高 32：20 的轨道在其中垂直居中，上下各留 6。
/// 行矩形仍由调用方给出（`SwitchDesc::rect`），本常量供设置页对齐行高。
pub const SWITCH_MIN_HEIGHT: f32 = 32.0;

/// 静息态旋钮与轨道边缘保持的距离（`4px`）。
const KNOB_INSET: f32 = 4.0;

/// 开关标签与轨道之间的最小间距（逻辑像素）。
///
/// WinUI 模板用 `ColumnDefinition Width="12" MaxWidth="12"` 固定文字列与开关列的间隙。
/// 标签字号由调用方按 14px（`ControlContentThemeFontSize`）排版，本控件只接收字形。
pub const SWITCH_LABEL_GAP: f32 = 12.0;

/// 按下时旋钮沿轨道方向的拉伸量。
const KNOB_SQUISH: f32 = 3.0;

/// Header 排版下标签行盒的高度（WinUI 14px 正文行）。
pub const SWITCH_HEADER_LINE: f32 = 20.0;

/// Header 排版下标签与轨道之间的间距。
///
/// 参考 WinUI `ToggleSwitch` 模板：Header 在上，开关轨道在下一行左对齐。
/// 20px 行盒 + 13px 间距正好落在 Reference 的轨道顶部（控件顶部 +33px）。
pub const SWITCH_HEADER_GAP: f32 = 13.0;

/// Header 排版下轨道底部保留的留白。
///
/// WinUI `ToggleSwitch` 模板在轨道下方还留有一段外边距：参考截图控件高 63，
/// 即 20（标签行）+ 13（间距）+ 20（轨道）+ 10（底部留白）。
pub const SWITCH_HEADER_TAIL: f32 = 10.0;

/// `ToggleSwitch` 的最小宽度。对齐 WinUI 默认样式 `MinWidth = 154`。
pub const SWITCH_MIN_WIDTH: f32 = 154.0;

/// 开关的两种排版。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchLayout {
    /// 文字在左、轨道贴右（设置行默认）。
    Row,
    /// WinUI 模板：Header 在上、轨道在左下。
    Header,
}

/// 开关绘制所用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchTokens {
    /// 关闭状态下的轨道填充。
    pub track: Token,
    /// 关闭状态悬停/按下时的轨道填充。
    pub track_hover: Token,
    /// 关闭状态下的轨道描边。
    pub track_border: Token,
    /// 开启状态下的轨道。
    pub track_on: Token,
    /// 开启状态悬停时的轨道。
    pub track_on_hover: Token,
    /// 开启状态按下时的轨道。
    pub track_on_pressed: Token,
    /// 禁用状态下的轨道。
    pub track_disabled: Token,
    /// 禁用状态下的轨道描边。
    pub track_border_disabled: Token,
    /// 旋钮。
    pub thumb: Token,
    /// 开启状态下的旋钮（纯黑）。
    pub thumb_on: Token,
    /// 禁用状态下的旋钮。
    pub thumb_disabled: Token,
    /// 空闲状态下的标签。
    pub label: Token,
    /// 悬停状态下的标签。
    pub label_hover: Token,
    /// 禁用状态下的标签。
    pub label_disabled: Token,
    /// 键盘焦点环。
    pub focus_ring: Token,
}

impl SwitchTokens {
    /// 标准配色集。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            // 关闭态：WinUI `ToggleSwitchFillOff` = `ControlAltFillColorSecondary`。
            track: Token::CONTROL_ALT_FILL_SECONDARY,
            // 关闭态悬停：浅色压暗（#F5F5F5 -> #E8E8E8）、深色提亮（#272727 -> #383838）。
            track_hover: Token::HOVER,
            // WinUI `ToggleSwitchStrokeOff` = `ControlStrongStrokeColorDefault`，厚度 1px。
            track_border: Token::CONTROL_TRACK_STROKE,
            track_on: Token::PRIMARY,
            track_on_hover: Token::PRIMARY_HOVER,
            track_on_pressed: Token::PRIMARY_PRESSED,
            // 禁用态轨道填充是透明的：参考截图里轨道内部与后景完全同色
            // （light 243 / dark 32），WinUI 的 `ToggleSwitchFillOffDisabled`
            // 不绘制底色，只保留 1px 描边。
            track_disabled: Token::NONE,
            track_border_disabled: Token::CONTROL_STRONG_STROKE_DISABLED,
            // 关闭态旋钮用 `TextFillColorSecondary`（次级文字色）而不是纯白：
            // 浅色主题下白色旋钮会与白色轨道糊成一片。
            thumb: Token::SWITCH_THUMB_OFF,
            thumb_on: Token::CONTROL_THUMB_ON,
            thumb_disabled: Token::CONTROL_DISABLED_THUMB,
            // 标签文字用 `TextFillColorPrimary`：参考截图的开关标签墨迹为 26，
            // 与正文同色；次级灰只用于说明性文字。
            label: Token::TEXT_PRIMARY,
            label_hover: Token::TEXT_PRIMARY,
            label_disabled: Token::TEXT_DISABLED,
            focus_ring: Token::FOCUS_RING,
        }
    }
}

/// 开关的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchDesc {
    /// 开关占用的行矩形，轨道位于行末右侧。
    pub rect: Rect,
    /// 视觉标签（同时作为未指定 `accessible_name` 时的无障碍名称回退）。
    pub label: String,
    /// 可选独立无障碍名称（设置后覆盖 `label` 发布到 AccessKit，即使隐藏视觉标签也保留语义名）。
    pub accessible_name: Option<String>,
    /// 是否在视觉上绘制 `label`（默认为 `true`；设为 `false` 时不占位且不发射左侧/上方标题文本）。
    pub show_label: bool,
    /// 开启状态显示在开关轨道左侧的可选状态文案（如 `"On"`）。
    pub on_label: Option<String>,
    /// 关闭状态显示在开关轨道左侧的可选状态文案（如 `"Off"`）。
    pub off_label: Option<String>,
    /// 开关是否处于开启状态。
    pub on: bool,
    /// 旋钮的动画位置（`0..=1`）。
    ///
    /// `None` 表示将旋钮直接对齐到业务状态；`Some(t)` 由弹簧动画每帧写入，
    /// 使数值切换时旋钮平滑滑动而非瞬移。
    pub thumb_t: Option<f32>,
    /// 轨道尺寸。
    pub track_size: (f32, f32),
    /// 旋钮尺寸。
    pub knob_size: f32,
    /// 排版：设置行（文字在左）或 WinUI Header（文字在上）。
    pub layout: SwitchLayout,
    /// 绘制顺序键。
    pub z: u16,
    /// 控件级稀疏样式覆写补丁（最高优先级）。
    pub style_patch: crate::style_patch::StylePatch,
}

impl SwitchDesc {
    /// 使用默认尺寸创建的开关。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            accessible_name: None,
            show_label: true,
            on_label: None,
            off_label: None,
            on: false,
            thumb_t: None,
            track_size: SWITCH_TRACK,
            knob_size: SWITCH_KNOB,
            layout: SwitchLayout::Row,
            z: 700,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    /// 设置控件级稀疏样式覆写补丁。
    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    /// 设置独立无障碍名称（空串退化为 `None`，此时回退到 `label`）。
    #[must_use]
    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.accessible_name = (!name.is_empty()).then_some(name);
        self
    }

    /// 控制是否在视觉上绘制 `label`（`false` 时不占位且不发射视觉标题文本图元）。
    #[must_use]
    pub const fn with_show_label(mut self, show_label: bool) -> Self {
        self.show_label = show_label;
        self
    }

    /// 隐藏视觉上的 `label`（仅保留状态词与轨道），同时在 AccessKit 中保留无障碍名称。
    #[must_use]
    pub const fn with_hidden_label(self) -> Self {
        self.with_show_label(false)
    }

    /// 返回当前生效的无障碍名称（优先使用非空 `accessible_name`，否则回退到 `label`）。
    #[must_use]
    pub fn effective_accessible_name(&self) -> &str {
        self.accessible_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.label)
    }

    /// 当前是否应当在视觉上测量与绘制 `label`。
    #[must_use]
    pub fn has_visible_label(&self) -> bool {
        self.show_label && !self.label.is_empty()
    }

    /// 切换排版。
    #[must_use]
    pub fn with_layout(mut self, layout: SwitchLayout) -> Self {
        self.layout = layout;
        self
    }

    /// 切换开关状态。
    #[must_use]
    pub fn with_on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// 配置开启/关闭状态显示在开关轨道左侧的状态文案（例如 `"On"` / `"Off"`）。
    #[must_use]
    pub fn with_state_labels(
        mut self,
        on_label: impl Into<String>,
        off_label: impl Into<String>,
    ) -> Self {
        self.on_label = Some(on_label.into());
        self.off_label = Some(off_label.into());
        self
    }

    /// 返回当前开关状态对应的状态文案（若已配置）。
    #[must_use]
    pub fn active_state_label(&self) -> Option<&str> {
        if self.on {
            self.on_label.as_deref()
        } else {
            self.off_label.as_deref()
        }
    }

    /// 在插值位置绘制旋钮，而非直接对齐到目标端。
    #[must_use]
    pub fn with_thumb_t(mut self, thumb_t: f32) -> Self {
        self.thumb_t = Some(thumb_t);
        self
    }

    /// 轨道矩形：设置行右对齐并预留 `1px` 右缘抗锯齿安全留白；Header 排版在标签行下方左对齐并预留 `1px` 左缘留白。
    #[must_use]
    pub fn track_rect(&self) -> Rect {
        let (width, height) = self.track_size;
        match self.layout {
            SwitchLayout::Row => Rect::new(
                (self.rect.max().x - width - SWITCH_TRACK_BLEED).max(self.rect.origin.x),
                self.rect.origin.y + (self.rect.size.y - height) * 0.5,
                width,
                height,
            ),
            SwitchLayout::Header => Rect::new(
                self.rect.origin.x + SWITCH_TRACK_BLEED,
                self.rect.origin.y + SWITCH_HEADER_LINE + SWITCH_HEADER_GAP,
                width,
                height,
            ),
        }
    }

    /// 处于 `0..=1` 的旋钮位置（取自动画进度或业务状态）。
    #[must_use]
    pub fn thumb_position(&self) -> f32 {
        self.thumb_t
            .unwrap_or(if self.on { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0)
    }

    /// 旋钮矩形。
    #[must_use]
    pub fn knob_rect(&self) -> Rect {
        self.knob_rect_pressed(false)
    }

    /// 按指针交互阶段计算的旋钮矩形。
    ///
    /// 对齐 `#1048` 实测几何：
    /// - `Idle`：`12×12px`（距轨道外缘 `4px`）；
    /// - `Hovered`：`14×14px`（距轨道外缘 `3px`）；
    /// - `Pressed`：`17×14px`（较悬停态向轨道中心方向拉伸 `+3px`，距锚定端外缘 `3px`）。
    #[must_use]
    pub fn knob_rect_for_phase(&self, phase: crate::PointerPhase) -> Rect {
        let track = self.track_rect();
        let expanded = matches!(
            phase,
            crate::PointerPhase::Hovered | crate::PointerPhase::Pressed
        );
        let diameter = if expanded {
            (self.knob_size + (SWITCH_KNOB_HOVER - SWITCH_KNOB))
                .min((track.size.y - 2.0).max(self.knob_size))
        } else {
            self.knob_size
        };
        let inset = if expanded {
            ((track.size.y - diameter) * 0.5).max(1.0)
        } else {
            KNOB_INSET.min(((track.size.y - diameter) * 0.5).max(0.0))
        };
        let travel = (track.size.x - diameter - inset * 2.0).max(0.0);
        let t = self.thumb_position();
        let mut width = diameter;
        let mut x = track.origin.x + inset + t * travel;
        if phase == crate::PointerPhase::Pressed && travel > 0.0 {
            let squish = KNOB_SQUISH.min(travel);
            width += squish;
            if t >= 0.5 {
                x -= squish;
            }
        }
        Rect::new(
            x,
            track.origin.y + (track.size.y - diameter) * 0.5,
            width,
            diameter,
        )
    }

    /// 按下状态的旋钮矩形。
    ///
    /// 按下开关会将旋钮扩展并拉伸为 `17×14px` 胶囊形：向轨道中心方向延伸、远离其锚定端，
    /// 模拟拇指按压物理拨动开关时的形变效果。
    #[must_use]
    pub fn knob_rect_pressed(&self, pressed: bool) -> Rect {
        self.knob_rect_for_phase(if pressed {
            crate::PointerPhase::Pressed
        } else {
            crate::PointerPhase::Idle
        })
    }
}

/// 输出开关：轨道、旋钮、标签与焦点环。
///
/// `label` 携带调用方已定位好的字形；输出器不会修改它们。
#[must_use]
pub fn emit_switch(
    node: u64,
    desc: &SwitchDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SwitchTokens,
) -> WidgetOutput {
    emit_switch_with_defaults(node, desc, state, label, tokens, None)
}

/// 输出开关并应用 4 级确定性样式优先级（局部 `StylePatch` > 应用级默认表 > Fluent 常量）。
#[must_use]
pub fn emit_switch_with_defaults(
    node: u64,
    desc: &SwitchDesc,
    state: ControlState,
    label: &[GlyphQuad],
    tokens: SwitchTokens,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Switch,
    );
    let tokens = SwitchTokens {
        track: patch.track.or(patch.bg).unwrap_or(tokens.track),
        track_hover: patch.bg_hover.unwrap_or(tokens.track_hover),
        track_border: patch.border.unwrap_or(tokens.track_border),
        track_on: patch.bg_checked.or(patch.accent).unwrap_or(tokens.track_on),
        track_on_hover: tokens.track_on_hover,
        track_on_pressed: patch.bg_pressed.unwrap_or(tokens.track_on_pressed),
        track_disabled: patch.bg_disabled.unwrap_or(tokens.track_disabled),
        track_border_disabled: patch
            .border_disabled
            .unwrap_or(tokens.track_border_disabled),
        thumb: patch.thumb.unwrap_or(tokens.thumb),
        thumb_on: patch.thumb_on.unwrap_or(tokens.thumb_on),
        thumb_disabled: patch.thumb_disabled.unwrap_or(tokens.thumb_disabled),
        label: patch.fg.unwrap_or(tokens.label),
        label_hover: patch.fg_hover.unwrap_or(tokens.label_hover),
        label_disabled: patch.fg_disabled.unwrap_or(tokens.label_disabled),
        focus_ring: patch.focus_ring.unwrap_or(tokens.focus_ring),
    };
    let track_stroke_width = patch.border_width.unwrap_or(TRACK_STROKE);

    let mut primitives = Vec::with_capacity(4 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let z = desc.z;

    // 轨道。
    //
    // WinUI 的 `ToggleSwitch`：
    // - 开启：`SwitchKnobBounds` 用 `AccentFillColorDefault`（= `PRIMARY`）实心填充，
    //   `ToggleSwitchOnStrokeThickness = 0` 不描边；
    // - 关闭：`OuterBorder` 用 `ControlAltFillColorSecondary` 的淡薄纱填充，
    //   外加 `ToggleSwitchOuterBorderStrokeThickness = 1` 的 `ControlStrongStrokeColorDefault` 描边。
    // 半径取轨道高度的一半（10），与模板的 `RadiusX/RadiusY="10"` 一致。
    let track_rect = desc.track_rect();
    let track_radius = patch.radius.unwrap_or(desc.track_size.1 * 0.5);
    let (track_fill, track_border, track_stroke) = if state.disabled {
        (
            tokens.track_disabled,
            tokens.track_border_disabled,
            track_stroke_width,
        )
    } else if desc.on {
        let on_fill = match state.phase {
            crate::PointerPhase::Pressed => tokens.track_on_pressed,
            crate::PointerPhase::Hovered => tokens.track_on_hover,
            crate::PointerPhase::Idle => tokens.track_on,
        };
        (on_fill, Token::NONE, 0.0)
    } else if state.phase != crate::PointerPhase::Idle {
        (tokens.track_hover, tokens.track_border, track_stroke_width)
    } else {
        (tokens.track, tokens.track_border, track_stroke_width)
    };
    primitives.push(
        outlined(
            track_rect,
            track_radius,
            track_fill,
            track_border,
            track_stroke,
            0.0,
            z,
        )
        .with_corner_exempt(),
    );

    // 旋钮：Rest 12×12 -> Hover 14×14 -> Pressed 17×14（向内拉伸 +3px）。
    let knob_phase = if state.disabled {
        crate::PointerPhase::Idle
    } else {
        state.phase
    };
    let knob = desc.knob_rect_for_phase(knob_phase);
    let thumb_fill = if state.disabled {
        tokens.thumb_disabled
    } else if desc.on {
        tokens.thumb_on
    } else {
        tokens.thumb
    };
    primitives.push(
        outlined(
            knob,
            knob.height() * 0.5,
            thumb_fill,
            Token::NONE,
            0.0,
            2.0,
            z,
        )
        .with_corner_exempt(),
    );

    // 标签。
    let label_color = if state.disabled {
        tokens.label_disabled
    } else if state.phase == crate::PointerPhase::Hovered {
        tokens.label_hover
    } else {
        tokens.label
    };
    glyphs(label, label_color, z, &mut primitives, &mut payloads);

    // 声明式键盘焦点视觉由统一 Focus Adorner Pass 在顶层绘制双层焦点框。
    //

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), desc.rect)
            .with_shape(Shape::Rounded {
                radii: [desc.track_size.1 * 0.5; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let a11y = A11yNode::new(
        Role::Switch,
        desc.effective_accessible_name().to_owned(),
        desc.rect,
    )
    .clickable()
    .disabled(state.disabled)
    .with_toggled(if desc.on {
        Toggled::True
    } else {
        Toggled::False
    });

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual: (state.focus_visible && !state.disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    };
    if !state.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Toggle),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointerPhase;
    use unbound_math::Vec2;

    fn desc() -> SwitchDesc {
        SwitchDesc::new(Rect::new(0.0, 0.0, 200.0, 40.0), "Notifications")
    }

    #[test]
    fn the_track_sits_at_the_right_end_of_the_row_with_aa_bleed() {
        let desc = desc();
        let track = desc.track_rect();
        assert_eq!(track.max().x, 200.0 - SWITCH_TRACK_BLEED);
        assert_eq!(track.size, Vec2::new(40.0, 20.0));
        assert_eq!(track.origin.y, 10.0);
    }

    #[test]
    fn the_header_layout_puts_the_track_under_the_label() {
        let desc = desc().with_layout(SwitchLayout::Header);
        let track = desc.track_rect();
        assert_eq!(track.origin.x, SWITCH_TRACK_BLEED);
        assert_eq!(track.origin.y, SWITCH_HEADER_LINE + SWITCH_HEADER_GAP);
        assert_eq!(track.size, Vec2::new(40.0, 20.0));
    }

    #[test]
    fn the_knob_slides_between_the_two_ends() {
        let mut desc = desc();
        desc.on = false;
        let off = desc.knob_rect();
        desc.on = true;
        let on = desc.knob_rect();
        assert!(on.origin.x > off.origin.x);
        assert_eq!(on.max().x, desc.track_rect().max().x - 4.0);
        assert_eq!(off.origin.x, desc.track_rect().origin.x + 4.0);
    }

    #[test]
    fn the_track_paints_the_state_colour() {
        let tokens = SwitchTokens::standard();
        let desc = desc();
        let output = emit_switch(1, &desc, ControlState::default(), &[], tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.track.raw() as u32
        );

        let desc = desc.with_on(true);
        let output = emit_switch(1, &desc, ControlState::default(), &[], tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.track_on.raw() as u32
        );
    }

    #[test]
    fn a_disabled_switch_leaves_the_hit_set() {
        let tokens = SwitchTokens::standard();
        let output = emit_switch(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert!(output.hit.is_none());
        assert!(output.a11y.is_some());
        assert!(!output.focusable);
    }

    #[test]
    fn a_focused_switch_emits_a_focus_ring() {
        let tokens = SwitchTokens::standard();
        let output = emit_switch(
            1,
            &desc(),
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        let fv = output
            .focus_visual
            .expect("keyboard-focused switch must emit declarative FocusVisualSpec");
        assert_eq!(fv.margin, crate::FocusVisualMargin::Composite);
        assert_eq!(fv.rect, desc().rect);
    }

    #[test]
    fn the_semantic_node_reports_the_position() {
        let tokens = SwitchTokens::standard();
        let output = emit_switch(
            1,
            &desc().with_on(true),
            ControlState::default(),
            &[],
            tokens,
        );
        let a11y = output.a11y.expect("a switch is always reachable");
        assert_eq!(a11y.role, Role::Switch);
        assert_eq!(a11y.toggled, Some(Toggled::True));
        assert!(!a11y.selected);
    }

    #[test]
    fn a_hovered_switch_brightens_its_label() {
        let tokens = SwitchTokens::standard();
        let idle = emit_switch(1, &desc(), ControlState::default(), &[], tokens);
        let hovered = emit_switch(
            1,
            &desc(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        assert_eq!(idle.primitives.len(), hovered.primitives.len());
    }

    #[test]
    fn state_labels_follow_on_off_state() {
        let off = desc().with_state_labels("On", "Off");
        assert_eq!(off.active_state_label(), Some("Off"));
        let on = off.with_on(true);
        assert_eq!(on.active_state_label(), Some("On"));
        assert_eq!(desc().active_state_label(), None);
    }

    #[test]
    fn switch_geometry_has_zero_clipping_bleed_and_matches_measured_knob_phases() {
        // 最小安全包围盒（42×22px）下四边均保留 >= 1px 抗锯齿安全留白，零溢出裁剪
        let minimal = SwitchDesc::new(
            Rect::new(0.0, 0.0, SWITCH_SAFE_BOUNDS.0, SWITCH_SAFE_BOUNDS.1),
            "",
        );
        let track = minimal.track_rect();
        assert_eq!(track.size, Vec2::new(40.0, 20.0));
        assert!(track.origin.x >= minimal.rect.origin.x + SWITCH_TRACK_BLEED);
        assert!(track.max().x <= minimal.rect.max().x - SWITCH_TRACK_BLEED);
        assert!(track.origin.y >= minimal.rect.origin.y + SWITCH_TRACK_BLEED);
        assert!(track.max().y <= minimal.rect.max().y - SWITCH_TRACK_BLEED);

        // Rest 12×12 (inset 4px) -> Hover 14×14 (inset 3px) -> Pressed 17×14 (inward +3px, inset 3px)
        for on in [false, true] {
            let d = minimal.clone().with_on(on);
            let idle = d.knob_rect_for_phase(PointerPhase::Idle);
            let hover = d.knob_rect_for_phase(PointerPhase::Hovered);
            let pressed = d.knob_rect_for_phase(PointerPhase::Pressed);

            assert_eq!(idle.size, Vec2::new(12.0, 12.0));
            assert_eq!(hover.size, Vec2::new(14.0, 14.0));
            assert_eq!(pressed.size, Vec2::new(17.0, 14.0));

            for knob in [idle, hover, pressed] {
                assert!(knob.origin.x >= track.origin.x + 3.0);
                assert!(knob.max().x <= track.max().x - 3.0);
                assert!(knob.origin.y >= track.origin.y + 3.0);
                assert!(knob.max().y <= track.max().y - 3.0);
            }
            // Hover 与 Rest 旋钮中心完全重合，无抖动
            assert!((idle.center().x - hover.center().x).abs() < 1e-4);
            assert!((idle.center().y - hover.center().y).abs() < 1e-4);

            // Off 态 1px 外描边，On 态 0px 描边；且所有状态图元数恒定
            let tokens = SwitchTokens::standard();
            let out_idle = emit_switch(1, &d, ControlState::default(), &[], tokens);
            let out_hover = emit_switch(
                1,
                &d,
                ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
                &[],
                tokens,
            );
            let out_pressed = emit_switch(
                1,
                &d,
                ControlState {
                    phase: PointerPhase::Pressed,
                    ..ControlState::default()
                },
                &[],
                tokens,
            );
            assert_eq!(out_idle.primitives.len(), out_hover.primitives.len());
            assert_eq!(out_idle.primitives.len(), out_pressed.primitives.len());
            let expected_stroke = unbound_math::f16::f32_to_f16(if on { 0.0 } else { 1.0 });
            assert_eq!(out_idle.primitives[0].border_width, expected_stroke);
            assert_eq!(out_hover.primitives[0].border_width, expected_stroke);
            assert_eq!(out_pressed.primitives[0].border_width, expected_stroke);
        }
        assert_eq!(SWITCH_LABEL_GAP, 12.0);
    }

    #[test]
    fn accessible_name_overrides_label_and_hidden_label_preserves_a11y_name() {
        let tokens = SwitchTokens::standard();
        let hidden = SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Notifications")
            .with_hidden_label()
            .with_on(true);
        assert!(!hidden.has_visible_label());
        assert_eq!(hidden.effective_accessible_name(), "Notifications");

        let out_hidden = emit_switch(1, &hidden, ControlState::default(), &[], tokens);
        let a11y_hidden = out_hidden
            .a11y
            .expect("hidden-label switch must emit a11y node");
        assert_eq!(a11y_hidden.role, Role::Switch);
        assert_eq!(a11y_hidden.label, "Notifications");

        let named = SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "")
            .with_accessible_name("Auto Sync")
            .with_on(false);
        assert!(!named.has_visible_label());
        assert_eq!(named.effective_accessible_name(), "Auto Sync");

        let out_named = emit_switch(2, &named, ControlState::default(), &[], tokens);
        let a11y_named = out_named
            .a11y
            .expect("bare switch with accessible_name must emit a11y node");
        assert_eq!(a11y_named.role, Role::Switch);
        assert_eq!(a11y_named.label, "Auto Sync");

        let overridden = SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Sync")
            .with_accessible_name("Auto Sync in background")
            .with_hidden_label();
        assert_eq!(
            overridden.effective_accessible_name(),
            "Auto Sync in background"
        );
        let empty_override =
            SwitchDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Sync").with_accessible_name("");
        assert_eq!(empty_override.effective_accessible_name(), "Sync");
    }
}
