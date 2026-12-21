//! 标签栏共享声明式操作项（[`TabStripAction`]）与 4px 全圆角微交互图标按钮绘制原语。
//!
//! 供水平 [`crate::tabs::TabsDesc`]、工作区 [`crate::workspace_chrome::WorkspaceTabStripWidget`]
//! 与垂直 [`crate::vertical_tab_strip::VerticalTabStripWidget`] 统一复用，消除三套控件的
//! 手绘按钮分叉、直角/半圆角尖角与常驻实框问题。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, HitRegion, Shape, ShortcutDisplaySpec};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::button::{BUTTON_RADIUS, ButtonVariant};
use crate::primitive::instance;
use crate::shell::{
    WidgetIcon, push_widget_icon_command_with_motion_and_opacity, widget_icon_motion_action,
};
use crate::{ControlState, FocusVisualSpec, PointerPhase, WidgetOutput};

/// 标签栏操作按钮统一全四角圆角半径（对齐 WinUI `ControlCornerRadius = 4`）。
pub const TAB_STRIP_ACTION_RADIUS: f32 = BUTTON_RADIUS;

/// 标签栏操作分隔线（如 `+ | v` 组合态 `1px` 竖线）左右两侧的呼吸间隙（逻辑像素）。
pub const TAB_STRIP_ACTION_DIVIDER_GAP: f32 = 2.0;

/// 标签栏操作分隔线厚度（逻辑像素）。
pub const TAB_STRIP_ACTION_DIVIDER_W: f32 = 1.0;

/// 水平标签栏操作分隔线高度（逻辑像素）。
pub const TAB_STRIP_ACTION_DIVIDER_H: f32 = 16.0;

/// 通用紧凑标签栏图标按钮默认宽度（逻辑像素）。
pub const TAB_STRIP_ACTION_BUTTON_WIDTH: f32 = 28.0;

/// 通用紧凑标签栏图标按钮默认高度（逻辑像素）。
pub const TAB_STRIP_ACTION_BUTTON_HEIGHT: f32 = 28.0;

/// 相邻独立标签栏操作按钮之间的默认水平/垂直间距（逻辑像素）。
pub const TAB_STRIP_ACTION_GAP: f32 = 2.0;

/// 标签栏内置及扩展操作项（水平 `TabsDesc` / `WorkspaceTabStripWidget` 与垂直 `VerticalTabStripWidget` 共用）。
#[derive(Clone, Debug, PartialEq)]
pub enum TabStripAction {
    /// 内置「新建标签页」按钮（[`FluentIcon::Plus`]）。
    NewTab {
        /// 可选快捷键提示（供托管 Tooltip 或无障碍描述展示）。
        tooltip_shortcut: Option<ShortcutDisplaySpec>,
    },
    /// 内置「标签列表 / 选项下拉」按钮（[`FluentIcon::ChevronDown`]），点击回传锚点 [`Rect`]。
    TabListDropdown {
        /// 无障碍名称（如 `"New tab options"` 或 `"Tab actions"`）。
        accessible_name: String,
    },
    /// `1px` 细分隔线（水平栏为 `1×16` 竖线且两侧各留 `2px` 呼吸间隙；垂直栏为 `1px` 横线）。
    Separator,
    /// 下游自定义紧凑图标按钮（如分屏、工作区切换、垂直标签切换、设置等）。
    IconButton {
        /// 动作稳定标识（用于派生确定性子热区键并派发 `ActionClicked` 事件）。
        id: u64,
        /// 按钮图标（支持单色 [`FluentIcon`] 或外部纹理）。
        icon: WidgetIcon,
        /// 无障碍名称。
        accessible_name: String,
        /// 是否处于选中/激活切换态。
        toggled: bool,
        /// 是否禁用该按钮。
        disabled: bool,
        /// 可选快捷键提示。
        tooltip_shortcut: Option<ShortcutDisplaySpec>,
    },
}

impl TabStripAction {
    /// 构造默认「新建标签页」操作项。
    #[must_use]
    pub const fn new_tab() -> Self {
        Self::NewTab {
            tooltip_shortcut: None,
        }
    }

    /// 构造带快捷键提示的「新建标签页」操作项。
    #[must_use]
    pub const fn new_tab_with_shortcut(shortcut: ShortcutDisplaySpec) -> Self {
        Self::NewTab {
            tooltip_shortcut: Some(shortcut),
        }
    }

    /// 构造「标签列表 / 选项下拉」操作项。
    #[must_use]
    pub fn tab_list_dropdown(accessible_name: impl Into<String>) -> Self {
        Self::TabListDropdown {
            accessible_name: accessible_name.into(),
        }
    }

    /// 构造 `1px` 细分隔线操作项。
    #[must_use]
    pub const fn separator() -> Self {
        Self::Separator
    }

    /// 构造自定义紧凑图标按钮操作项。
    #[must_use]
    pub fn icon_button(
        id: u64,
        icon: impl Into<WidgetIcon>,
        accessible_name: impl Into<String>,
    ) -> Self {
        Self::IconButton {
            id,
            icon: icon.into(),
            accessible_name: accessible_name.into(),
            toggled: false,
            disabled: false,
            tooltip_shortcut: None,
        }
    }

    /// 便捷构造基于单色 [`FluentIcon`] 的自定义紧凑图标按钮操作项。
    #[must_use]
    pub fn fluent_icon_button(
        id: u64,
        icon: FluentIcon,
        accessible_name: impl Into<String>,
    ) -> Self {
        Self::icon_button(id, WidgetIcon::fluent(icon), accessible_name)
    }

    /// 设置自定义图标按钮的切换态（对非 [`TabStripAction::IconButton`] 变体无操作）。
    #[must_use]
    pub fn with_toggled(mut self, toggled: bool) -> Self {
        if let Self::IconButton { toggled: slot, .. } = &mut self {
            *slot = toggled;
        }
        self
    }

    /// 设置自定义图标按钮的禁用态（对非 [`TabStripAction::IconButton`] 变体无操作）。
    #[must_use]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        if let Self::IconButton { disabled: slot, .. } = &mut self {
            *slot = disabled;
        }
        self
    }

    /// 设置操作项的快捷键提示（对 `NewTab` 与 `IconButton` 生效）。
    #[must_use]
    pub fn with_tooltip_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        match &mut self {
            Self::NewTab { tooltip_shortcut }
            | Self::IconButton {
                tooltip_shortcut, ..
            } => {
                *tooltip_shortcut = Some(shortcut);
            }
            Self::TabListDropdown { .. } | Self::Separator => {}
        }
        self
    }
}

/// 标签栏共享图标按钮绘制原语的输入参数。
#[derive(Clone, Debug)]
pub struct TabStripActionButtonSpec<'a> {
    /// 确定性子热区节点键。
    pub node: u64,
    /// 按钮外框逻辑矩形。
    pub rect: Rect,
    /// 按钮图标源。
    pub icon: &'a WidgetIcon,
    /// 图标光学尺寸（逻辑像素）。
    pub icon_size: f32,
    /// 无障碍名称。
    pub accessible_name: &'a str,
    /// 按钮五态交互状态。
    pub control: ControlState,
    /// 是否处于激活切换态。
    pub toggled: bool,
    /// 图元基础 Z 序。
    pub z: u16,
    /// 命中热区图层（如 `CONTROL_LAYER` 或工作区热区层）。
    pub hit_layer: unbound_input::HitLayer,
    /// 整体视觉不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 图标微动效槽位号。
    pub motion_slot: u16,
    /// 图标微动效触发节点键（`None` 时由宿主按钮自身驱动）。
    pub trigger_node: Option<u64>,
    /// 可选图标前景色覆写（`None` 时复用 [`ButtonVariant::Icon`] 默认前景色）。
    pub icon_color: Option<Token>,
}

/// 发射单个标签栏共享 4px 全圆角微交互图标按钮。
///
/// 复用 [`ButtonVariant::Icon`] 五态语义与 [`TAB_STRIP_ACTION_RADIUS`]（`4.0px`）全四角圆角，
/// 恒定输出 1 个背景 `RoundedRect` 图元以严格守住 24 态 `stable_shape` 门禁，
/// 并通过 [`widget_icon_motion_action`] 接入统一图标微动效管线。
#[must_use]
pub fn emit_tab_strip_action_button(spec: &TabStripActionButtonSpec<'_>) -> WidgetOutput {
    let disabled = spec.control.disabled;
    let active_toggle = !disabled && (spec.toggled || spec.control.selected);
    let btn_tokens = ButtonVariant::Icon.tokens();
    let opacity = spec.opacity.clamp(0.0, 1.0);

    let fill = if disabled {
        btn_tokens.fill_disabled
    } else if spec.control.phase == PointerPhase::Pressed {
        btn_tokens.fill_pressed
    } else if spec.control.phase == PointerPhase::Hovered || active_toggle {
        btn_tokens.fill_hover
    } else {
        btn_tokens.fill
    };

    let fg = if disabled {
        Token::TEXT_DISABLED
    } else if active_toggle {
        Token::PRIMARY
    } else {
        spec.icon_color.unwrap_or(btn_tokens.label)
    };

    let mut bg = instance(
        spec.rect,
        [TAB_STRIP_ACTION_RADIUS; 4],
        fill,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        spec.z,
    );
    bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(spec.z, opacity);

    let mut icons = Vec::with_capacity(1);
    let motion = widget_icon_motion_action(
        spec.icon,
        spec.motion_slot,
        spec.trigger_node,
        EnterDelayToken::Micro,
        disabled,
        active_toggle,
        IconMotionOverride::Default,
    );
    push_widget_icon_command_with_motion_and_opacity(
        spec.icon,
        spec.rect,
        spec.icon_size,
        fg,
        opacity,
        disabled,
        spec.z.saturating_add(1),
        motion,
        &mut icons,
    );

    let focus_visual = (spec.control.focus_visible && !disabled)
        .then(|| FocusVisualSpec::standard(spec.rect, 3.0));

    let hit = (!disabled).then(|| {
        HitRegion::new(spec.node, spec.hit_layer, u32::from(spec.z), spec.rect)
            .with_shape(Shape::Rounded {
                radii: [TAB_STRIP_ACTION_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    WidgetOutput {
        primitives: vec![bg],
        icons,
        hit,
        a11y: Some(
            A11yNode::new(Role::Button, spec.accessible_name, spec.rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 发射标签栏操作区 `1px` 细分隔线图元（使用 [`Token::DIVIDER`]）。
#[must_use]
pub fn emit_tab_strip_divider(rect: Rect, z: u16, opacity: f32) -> GpuPrimitiveInstance {
    let mut div = instance(
        rect,
        [0.0; 4],
        Token::DIVIDER,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    );
    div.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    div
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switch::CONTROL_LAYER;

    #[test]
    fn action_button_keeps_24_state_stable_shape_and_full_4px_radii() {
        let icon = WidgetIcon::fluent(FluentIcon::Plus);
        let rect = Rect::new(10.0, 8.0, 28.0, 28.0);
        let mut counts = Vec::with_capacity(24);
        for toggled in [false, true] {
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected: false,
                        };
                        let out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                            node: 101,
                            rect,
                            icon: &icon,
                            icon_size: 12.0,
                            accessible_name: "New tab",
                            control,
                            toggled,
                            z: 620,
                            hit_layer: CONTROL_LAYER,
                            opacity: 1.0,
                            motion_slot: 0,
                            trigger_node: Some(101),
                            icon_color: None,
                        });
                        counts.push(out.primitives.len());
                        assert_eq!(out.primitives.len(), 1);
                        assert_eq!(out.primitives[0].radii(), [TAB_STRIP_ACTION_RADIUS; 4]);
                        assert_eq!(out.icons.len(), 1);
                        assert!(out.icons[0].motion_slot.is_some());
                        if disabled {
                            assert!(out.hit.is_none());
                            assert!(!out.focusable);
                        } else {
                            let hit = out.hit.as_ref().expect("enabled button hit");
                            assert_eq!(
                                hit.shape,
                                Shape::Rounded {
                                    radii: [TAB_STRIP_ACTION_RADIUS; 4],
                                    corner_n: 2.0,
                                }
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn action_button_reuses_button_variant_icon_state_tokens() {
        let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
        let rect = Rect::new(0.0, 0.0, 24.0, 28.0);
        let btn_tokens = ButtonVariant::Icon.tokens();
        let emit = |phase: PointerPhase, disabled: bool, toggled: bool| {
            emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: 202,
                rect,
                icon: &icon,
                icon_size: 12.0,
                accessible_name: "Tab actions",
                control: ControlState {
                    phase,
                    disabled,
                    ..ControlState::default()
                },
                toggled,
                z: 620,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot: 1,
                trigger_node: Some(202),
                icon_color: None,
            })
        };

        let idle = emit(PointerPhase::Idle, false, false);
        let hovered = emit(PointerPhase::Hovered, false, false);
        let pressed = emit(PointerPhase::Pressed, false, false);
        let toggled = emit(PointerPhase::Idle, false, true);
        let disabled = emit(PointerPhase::Hovered, true, true);

        assert_eq!(
            idle.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill.raw())
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_hover.raw())
        );
        assert_eq!(
            pressed.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_pressed.raw())
        );
        assert_eq!(
            toggled.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_hover.raw())
        );
        assert_eq!(toggled.icons[0].options.color, Token::PRIMARY);
        assert_eq!(
            disabled.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_disabled.raw())
        );
        assert_eq!(disabled.icons[0].options.color, Token::TEXT_DISABLED);
    }
}
