//! 扁平按钮（Button）：首个标准控件。
//!
//! 按钮仅由三部分组成：
//!
//! * 纯数据描述符 [`ButtonDesc`]，
//! * 派生自指针路由器的视觉状态（[`ControlState`]），
//! * 纯发射器 [`emit_button`]：`(descriptor, state) -> 图元 + 命中区域 + 语义节点`。
//!
//! 交互瞬态（悬停 / 按下）绝不落入 `bool` 字段：每帧从路由器派生，
//! 因此“按下、拖出、释放”不会导致两个状态相互冲突。
//!
//! 图元通过 [`SubElement`] 分层
//! （`Shadow -> Background -> Content -> Border -> FocusRing`），而非手动调整
//! `z` 偏移，因此由 64 位排序键决定绘制顺序。

use accesskit::Role;
use slotmap::Key as _;
use unbound_a11y::A11yNode;
use unbound_abi::{NodeFlags, RawNodeDesc};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CommandId, CommandRegistry, CursorKind, HitRegion, KeymapOverrides, Shape, ShortcutDisplaySpec,
    parse_shortcut_str,
};
use unbound_math::{Rect, Vec2, f16};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_world::{NodeId, UiWorld};

use crate::icon_renderer::IconDrawCommand;
use crate::shell::{
    WidgetIcon, icon_motion_state_morph, push_widget_icon_command_with_motion,
    widget_icon_motion_action,
};
use crate::{ControlState, PointerPhase, WidgetDesc, WidgetOutput};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

/// 按钮标签字体大小。字形预热必须使用相同字号，否则数字会被光栅化两次。
pub const BUTTON_FONT_SIZE: f32 = 14.0;

/// 按钮圆角半径。对齐 WinUI `ControlCornerRadius`（4）。
pub const BUTTON_RADIUS: f32 = 4.0;

/// 按钮标准内边距（左右、上、下），对齐 WinUI `ButtonPadding = 11,5,11,6`。
///
/// 垂直方向不对称：文字基线略偏上，是 Win11 按钮的排版特征。
pub const BUTTON_PADDING: (f32, f32, f32, f32) = (11.0, 5.0, 11.0, 6.0);

/// 按钮描边宽度，对齐 WinUI `ButtonBorderThemeThickness = 1`。
pub const BUTTON_BORDER: f32 = 1.0;

/// 标签与前置/后置图标之间的间距。
pub const BUTTON_CONTENT_GAP: f32 = 8.0;

/// 加载指示器直径。
pub const BUTTON_LOADING_SIZE: f32 = 12.0;

/// 按钮内加载弧扫掠角度（约 108°，对齐 `SpinnerDesc` 解析矢量圆弧比例）。
const BUTTON_LOADING_SWEEP: f32 = core::f32::consts::TAU * 0.30;

/// 按钮内原生矢量图标（[`FluentIcon`]）的标准占位边长（逻辑像素）。
pub const BUTTON_SHELL_ICON_SIZE: f32 = 16.0;

/// 按钮后置下拉箭头（[`FluentIcon::ChevronDown`]）的标准占位边长（逻辑像素）。
pub const BUTTON_DROPDOWN_CHEVRON_SIZE: f32 = 12.0;

/// 按钮内容与后置下拉箭头之间的紧凑水平间距（逻辑像素）。
pub const BUTTON_DROPDOWN_CHEVRON_GAP: f32 = 4.0;

/// 按钮高度（逻辑像素）。
///
/// 尺寸属于元数据：已完成布局的调用方保留自身矩形，但工具栏可请求标准高度而非硬编码数值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    /// 紧凑操作按钮，高 28 px。
    Sm,
    /// 标准操作按钮，高 32 px（WinUI `Button` 的标准高度）。
    #[default]
    Md,
    /// 醒目操作按钮，高 44 px。
    Lg,
}

impl ButtonSize {
    /// 该尺寸对应的控件高度。
    #[must_use]
    pub const fn height(self) -> f32 {
        match self {
            Self::Sm => 28.0,
            Self::Md => 32.0,
            Self::Lg => 44.0,
        }
    }
}

/// 按钮命中区域所在的 UI 层级（`0` 画布、`1` UI、`2..` 浮层）。
pub const BUTTON_LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

/// 默认按钮阴影模糊半径（Win11 Fluent 扁平按钮默认无阴影）。
const BUTTON_SHADOW: f32 = 0.0;

/// 焦点环向按钮外侧延伸的距离。
const FOCUS_RING_GAP: f32 = 3.0;

/// 按钮的视觉角色。
///
/// 变体决定按钮使用*哪些*颜色槽位；主题决定这些槽位的外观。因此新增变体无需改动任何图元。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    /// 主行动号召：实心高对比度表面。
    #[default]
    Primary,
    /// 辅助操作：描边表面。
    Secondary,
    /// 低强调操作：无填充、无边框。
    Subtle,
    /// 紧凑的纯图标操作。
    Icon,
    /// 绘制在主视觉渐变背景上的按钮。
    OnHero,
    /// 破坏性或高风险确认操作：错误语义实心填充。
    Danger,
}

impl ButtonVariant {
    /// 此变体绘制使用的颜色槽位。
    ///
    /// 每种状态都有独立槽位，因此悬停按钮不会重写实例数据——仅改变槽位解析出的颜色。
    #[must_use]
    pub fn tokens(self) -> ButtonTokens {
        match self {
            ButtonVariant::Primary => ButtonTokens {
                fill: Token::PRIMARY,
                fill_hover: Token::PRIMARY_HOVER,
                fill_pressed: Token::PRIMARY_PRESSED,
                fill_disabled: Token::DISABLED,
                border: Token::PRIMARY_PRESSED,
                label: Token::ON_PRIMARY,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            },
            ButtonVariant::Secondary => ButtonTokens {
                // WinUI 默认按钮：`ButtonBackground` = `ControlFillColorDefault`
                // 的 70% 白薄纱（浅色）/ 6% 白薄纱（深色），描边为
                // `ControlStrokeColorDefault`，禁用填充为 `ControlFillColorDisabled`。
                // 它比卡片背景亮一档，因此必须用 `CONTROL_FILL` 而不是 `CARD_BG`。
                fill: Token::CONTROL_FILL,
                fill_hover: Token::CONTROL_HOVER,
                fill_pressed: Token::CONTROL_PRESSED,
                fill_disabled: Token::CONTROL_DISABLED_BG,
                border: Token::CONTROL_STROKE,
                label: Token::ON_SURFACE,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            },
            ButtonVariant::Subtle => ButtonTokens {
                fill: Token::NONE,
                fill_hover: Token::HOVER,
                fill_pressed: Token::PRESSED,
                fill_disabled: Token::NONE,
                border: Token::NONE,
                label: Token::ON_SURFACE_MUTED,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            },
            ButtonVariant::Icon => ButtonTokens {
                fill: Token::NONE,
                fill_hover: Token::HOVER,
                fill_pressed: Token::PRESSED,
                fill_disabled: Token::NONE,
                border: Token::NONE,
                label: Token::ON_SURFACE,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            },
            ButtonVariant::OnHero => ButtonTokens {
                fill: Token::HERO_SCRIM,
                fill_hover: Token::ON_HERO,
                fill_pressed: Token::HERO_START,
                fill_disabled: Token::HERO_SCRIM,
                border: Token::ON_HERO,
                label: Token::ON_HERO,
                label_disabled: Token::ON_HERO,
                focus_ring: Token::ON_HERO,
            },
            ButtonVariant::Danger => ButtonTokens {
                fill: Token::ERROR,
                fill_hover: Token::CAPTION_CLOSE_HOVER,
                fill_pressed: Token::CAPTION_CLOSE_PRESSED,
                fill_disabled: Token::DISABLED,
                border: Token::ERROR,
                label: Token::ON_ERROR,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            },
        }
    }
}

/// 按钮绘制使用的颜色槽位。
///
/// 发射器只认槽位，主题决定颜色。每种状态在扁平颜色表中占据独立槽位，
/// 因此切换主题与悬停状态均无需重新上传任何图元。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonTokens {
    /// 静息状态填充色。
    pub fill: Token,
    /// 悬停状态填充色。
    pub fill_hover: Token,
    /// 按下状态填充色。
    pub fill_pressed: Token,
    /// 禁用状态填充色。
    pub fill_disabled: Token,
    /// 轮廓线颜色。
    pub border: Token,
    /// 标签文字颜色。
    pub label: Token,
    /// 禁用状态下的标签文字颜色。
    pub label_disabled: Token,
    /// 键盘焦点环颜色。
    pub focus_ring: Token,
}

/// 按钮的纯数据描述符。
///
/// 无任何可变方法，不携带闭包或类型擦除：这是 `RawNodeDesc` 收敛的目标形态，
/// 第二个控件只需编写同类结构体即可。
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonDesc {
    /// 按钮矩形区域。
    pub rect: Rect,
    /// 按钮标签文本。
    pub label: String,
    /// 圆角半径。
    pub radius: f32,
    /// 标签字号。
    pub font_size: f32,
    /// 绘制顺序键。
    pub z: u16,
    /// 视觉角色。
    pub variant: ButtonVariant,
    /// 标准尺寸（28 / 36 / 44 px）。
    pub size: ButtonSize,
    /// 绘制在标签旁的内置 Fluent 图标（统一经共享图标图集按物理像素光栅化）。
    pub shell_icon: Option<FluentIcon>,
    /// 统一图标槽（支持内置矢量与外部彩色纹理，优先于 `shell_icon`）。
    pub widget_icon: WidgetIcon,
    /// 可选图标渲染边长（逻辑像素）；为 `None` 时默认使用 [`BUTTON_SHELL_ICON_SIZE`]（16.0）。
    pub icon_size: Option<f32>,
    /// 将图标绘制在标签之后而非之前。
    pub icon_trailing: bool,
    /// 是否在按钮右侧独立绘制 `12px` 下拉箭头（[`FluentIcon::ChevronDown`]）。
    pub dropdown_chevron: bool,
    /// 显示加载指示器并禁用交互。
    pub loading: bool,
    /// 加载指示器归一化旋转相位 `[0.0, 1.0)`（由 `UiWidget::tick` 推进；`reduced_motion` 下固定为 `0.0` 静态弧）。
    pub loading_phase: f32,
    /// 是否在空闲态也为无图标按钮预留加载指示器槽位（避免加载态并排显示时产生水平抖动）。
    pub reserve_loading_slot: bool,
    /// 解析投影模糊半径。`0.0` 表示不绘制阴影。
    pub shadow: f32,
    /// 按墨水边界居中标签。
    pub centre_label: bool,
    /// 焦点环向按钮外侧延伸的距离。
    pub focus_ring_gap: f32,
    /// 文本左对齐（适用于侧边栏菜单项、列表行按钮与下拉触发器）。
    pub left_align: bool,
    /// 是否处于激活/选中态（渲染选中高亮表面）。
    pub active_selected: bool,
    /// 选中态时是否在左侧绘制 3px 强调色指示条（仅导航项/单选列表项显式启用，默认 `false`）。
    pub show_selection_indicator: bool,
    /// 左对齐时标签与按钮左沿的间距。
    pub label_inset: f32,
    /// 覆盖变体默认的颜色槽位。
    ///
    /// 变体只决定「用哪一组槽位」，主题决定「槽位长什么样」；
    /// 但 Win11 的下拉列表项并不属于任何现成变体——它的选中态是
    /// 「浅一档的高亮块 + 左侧强调条」，而不是按钮的填充/描边。
    /// 因此这里允许调用方直接给出槽位集合。
    pub tokens_override: Option<ButtonTokens>,
    /// 可选托管工具提示快捷键展示规格（由托管 ToolTip 消费，不影响按钮自身 24 态图元）。
    pub tooltip_shortcut: Option<ShortcutDisplaySpec>,
    /// 可选关联命令标识（供托管 ToolTip 运行时动态解析快捷键）。
    pub shortcut_command: Option<CommandId>,
    /// 可选无障碍名称覆盖（纯图标按钮无可见 `label` 时向屏幕阅读器与自动化暴露语义名称）。
    pub accessible_name: Option<String>,
    /// 图标交互微动效覆写模式（默认 [`IconMotionOverride::Default`]）。
    pub icon_motion: IconMotionOverride,
    /// 控件级稀疏样式覆写补丁（最高优先级，同字段冲突优先于 `tokens_override`）。
    pub style_patch: crate::style_patch::StylePatch,
}

impl ButtonDesc {
    /// 使用默认度量的主按钮。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            radius: BUTTON_RADIUS,
            font_size: BUTTON_FONT_SIZE,
            z: 703,
            variant: ButtonVariant::default(),
            size: ButtonSize::default(),
            shell_icon: None,
            widget_icon: WidgetIcon::None,
            icon_size: None,
            icon_trailing: false,
            dropdown_chevron: false,
            loading: false,
            loading_phase: 0.0,
            reserve_loading_slot: false,
            shadow: BUTTON_SHADOW,
            centre_label: true,
            focus_ring_gap: FOCUS_RING_GAP,
            left_align: false,
            active_selected: false,
            show_selection_indicator: false,
            label_inset: 12.0,
            tokens_override: None,
            tooltip_shortcut: None,
            shortcut_command: None,
            accessible_name: None,
            icon_motion: IconMotionOverride::Default,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    /// 设置控件级稀疏样式覆写补丁（优先级高于 `tokens_override` 与应用级默认表）。
    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    /// 覆写按钮图标的交互微动效模式（默认 [`IconMotionOverride::Default`]）。
    #[must_use]
    pub const fn with_icon_motion(mut self, icon_motion: IconMotionOverride) -> Self {
        self.icon_motion = icon_motion;
        self
    }

    /// 为托管工具提示声明一等快捷键展示规格（空规格自动退化为 `None`）。
    #[must_use]
    pub fn with_tooltip_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        self.tooltip_shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self
    }

    /// 为托管工具提示声明可选快捷键展示规格。
    #[must_use]
    pub fn with_tooltip_shortcut_opt(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.tooltip_shortcut = shortcut.filter(|spec| !spec.is_empty());
        self
    }

    /// 通过安全字符串解析器为托管工具提示声明快捷键（空串或无效语法静默忽略）。
    #[must_use]
    pub fn with_tooltip_shortcut_str(self, raw: &str) -> Self {
        self.with_tooltip_shortcut_opt(parse_shortcut_str(raw).ok())
    }

    /// 绑定关联命令标识，供托管工具提示运行时动态求值当前快捷键。
    #[must_use]
    pub fn with_shortcut_command(mut self, command_id: impl Into<CommandId>) -> Self {
        self.shortcut_command = Some(command_id.into());
        self
    }

    /// 设置按钮的无障碍名称（空串退化为 `None`，此时回退到可见 `label`）。
    #[must_use]
    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.accessible_name = (!name.is_empty()).then_some(name);
        self
    }

    /// 返回当前生效的无障碍名称（优先使用非空 `accessible_name`，否则回退到 `label`）。
    #[must_use]
    pub fn effective_accessible_name(&self) -> &str {
        self.accessible_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.label)
    }

    /// 解析当前生效的托管工具提示快捷键（优先从 `CommandRegistry` 动态求值，否则回退静态声明）。
    #[must_use]
    pub fn resolved_tooltip_shortcut(
        &self,
        registry: &CommandRegistry,
        overrides: &KeymapOverrides,
    ) -> Option<ShortcutDisplaySpec> {
        if let Some(cmd_id) = &self.shortcut_command {
            return registry.display_spec_for(cmd_id, overrides);
        }
        self.tooltip_shortcut
            .clone()
            .filter(|spec| !spec.is_empty())
    }

    /// 将标签设为左对齐。
    #[must_use]
    pub fn left_align(mut self) -> Self {
        self.left_align = true;
        self.centre_label = false;
        self
    }

    /// 设置按钮激活/选中高亮态。
    #[must_use]
    pub fn selected(mut self, selected: bool) -> Self {
        self.active_selected = selected;
        self
    }

    /// 控制选中态是否在左侧绘制 3px 强调色指示条。
    #[must_use]
    pub fn with_selection_indicator(mut self, show: bool) -> Self {
        self.show_selection_indicator = show;
        self
    }

    /// 紧凑无阴影按钮样式（28px 高，统一 `CONTROL_RADIUS = 4px` 圆角）。
    #[must_use]
    pub fn compact(mut self) -> Self {
        self.size = ButtonSize::Sm;
        self.radius = unbound_theme::CornerRole::Control.base_radius();
        self.font_size = 12.5;
        self.shadow = 0.0;
        self
    }

    /// 自定义圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// 自定义字体大小。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// 侧边栏一级导航菜单项（Win11 风格：选中态使用柔和 `NAV_SELECTED` 底色 + 无强调色外框 + 左侧 3×16px 垂直指示条）。
    #[must_use]
    pub fn nav_item(label: impl Into<String>, active: bool) -> Self {
        Self::new(Rect::ZERO, label)
            .with_variant(ButtonVariant::Subtle)
            .with_size(ButtonSize::Sm)
            .with_shadow(0.0)
            .with_radius(unbound_theme::CornerRole::Control.base_radius())
            .with_font_size(12.5)
            .left_align()
            .selected(active)
            .with_selection_indicator(true)
    }

    /// 侧边栏二级子菜单项。
    #[must_use]
    pub fn nav_sub_item(label: impl Into<String>, active: bool) -> Self {
        Self::nav_item(label, active).with_font_size(12.0)
    }

    /// 顶部/页内分段标签页按钮。
    #[must_use]
    pub fn tab_item(label: impl Into<String>, active: bool) -> Self {
        Self::new(Rect::ZERO, label)
            .with_variant(if active {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Subtle
            })
            .with_size(ButtonSize::Sm)
            .with_shadow(0.0)
            .with_radius(6.0)
            .with_font_size(12.5)
            .selected(active)
    }

    /// 单选列表项（WinUI `ListViewItem` 选中态）。
    ///
    /// Win11 的单选列表用**浅底 + 左侧 3px 强调条**标出当前项，
    /// 文字始终是正文色；它不是实心填充的按钮，也不是胶囊。
    #[must_use]
    pub fn list_item(label: impl Into<String>, active: bool) -> Self {
        let slot = if active {
            ButtonTokens {
                fill: Token::NAV_SELECTED,
                fill_hover: Token::HOVER,
                fill_pressed: Token::PRESSED,
                fill_disabled: Token::NONE,
                border: Token::NONE,
                label: Token::TEXT_PRIMARY,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::NONE,
            }
        } else {
            ButtonTokens {
                fill: Token::NONE,
                fill_hover: Token::HOVER,
                fill_pressed: Token::PRESSED,
                fill_disabled: Token::NONE,
                border: Token::NONE,
                label: Token::TEXT_PRIMARY,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::NONE,
            }
        };
        Self::new(Rect::ZERO, label)
            .variant(ButtonVariant::Subtle)
            .with_size(ButtonSize::Sm)
            .with_shadow(0.0)
            .with_radius(4.0)
            .left_align()
            .selected(active)
            .with_selection_indicator(true)
            .with_tokens(slot)
    }

    /// Win11 切换按钮（`ToggleButton`）。
    ///
    /// Win11 的 ToggleButton 有两副面孔：
    /// - **未按下**：透明底 + 一圈淡描边，正文色文字；
    /// - **按下**：整颗按钮被强调色填满，文字换成强调色的反色。
    ///
    /// 用普通按钮的 Secondary 变体冒充它，会丢掉「当前处于开启态」这层信息——
    /// 开关按下去之后看上去和按之前一模一样。
    #[must_use]
    pub fn toggle_button(label: impl Into<String>, on: bool) -> Self {
        let slot = if on {
            ButtonTokens {
                fill: Token::PRIMARY,
                fill_hover: Token::PRIMARY_HOVER,
                fill_pressed: Token::PRIMARY_PRESSED,
                fill_disabled: Token::DISABLED,
                border: Token::NONE,
                label: Token::ON_PRIMARY,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            }
        } else {
            ButtonTokens {
                fill: Token::NONE,
                fill_hover: Token::HOVER,
                fill_pressed: Token::PRESSED,
                fill_disabled: Token::NONE,
                border: Token::CONTROL_STROKE,
                label: Token::TEXT_PRIMARY,
                label_disabled: Token::ON_DISABLED,
                focus_ring: Token::FOCUS_RING,
            }
        };
        Self::new(Rect::ZERO, label)
            .variant(ButtonVariant::Subtle)
            .with_size(ButtonSize::Sm)
            .with_shadow(0.0)
            .with_radius(4.0)
            .with_tokens(slot)
    }

    /// 紧凑图标/工具栏按钮（统一 `CONTROL_RADIUS = 4px` 圆角）。
    #[must_use]
    pub fn icon_btn(label: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, label)
            .with_variant(ButtonVariant::Subtle)
            .with_size(ButtonSize::Sm)
            .with_shadow(0.0)
            .with_radius(unbound_theme::CornerRole::Control.base_radius())
            .with_font_size(12.0)
    }

    /// 修改标签的同款按钮：点击计数器只需重建描述符，无需重建标识。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 切换视觉角色的同款按钮。
    #[must_use]
    pub fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 切换标准尺寸的同款按钮。
    #[must_use]
    pub fn with_size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// 在标签旁附加内置 Fluent 图标（[`FluentIcon`]）的同款按钮。
    #[must_use]
    pub fn with_shell_icon(mut self, icon: FluentIcon) -> Self {
        self.shell_icon = Some(icon);
        self
    }

    /// 在标签旁附加统一图标（[`WidgetIcon`]，支持内置矢量或外部彩色纹理）。
    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = icon;
        self
    }

    /// 解析按钮实际生效的统一图标：优先返回 `widget_icon`，其次回退至 `shell_icon`。
    #[must_use]
    pub fn effective_widget_icon(&self) -> WidgetIcon {
        match &self.widget_icon {
            WidgetIcon::None => match self.shell_icon {
                Some(icon) => WidgetIcon::fluent(icon),
                None => WidgetIcon::None,
            },
            other => other.clone(),
        }
    }

    /// 显式指定按钮内图标的渲染边长（逻辑像素，如命令栏 `20.0` 对齐 Fluent 20px 视口）。
    ///
    /// 非正或非有限值自动忽略并回退至 [`BUTTON_SHELL_ICON_SIZE`]。
    #[must_use]
    pub fn with_icon_size(mut self, size: f32) -> Self {
        self.icon_size = (size.is_finite() && size > 0.0).then_some(size);
        self
    }

    /// 解析按钮当前生效的图标渲染边长（逻辑像素）。
    #[must_use]
    pub fn effective_icon_size(&self) -> f32 {
        self.icon_size
            .filter(|size| size.is_finite() && *size > 0.0)
            .unwrap_or(BUTTON_SHELL_ICON_SIZE)
    }

    /// 显式指定按钮最小布局尺寸（宽 × 高，逻辑像素）；固有尺寸测量时取与内容尺寸的最大值。
    #[must_use]
    pub fn with_min_size(mut self, width: f32, height: f32) -> Self {
        let w = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        let h = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        self.rect = Rect::new(self.rect.origin.x, self.rect.origin.y, w, h);
        self
    }

    /// 将图标置于标签之后而非之前。
    #[must_use]
    pub fn with_icon_trailing(mut self, trailing: bool) -> Self {
        self.icon_trailing = trailing;
        self
    }

    /// 将原生矢量图标置于标签之后而非之前（与 [`Self::with_icon_trailing`] 共用位置标志）。
    #[must_use]
    pub fn with_shell_icon_trailing(mut self, trailing: bool) -> Self {
        self.icon_trailing = trailing;
        self
    }

    /// 控制是否在按钮右侧独立绘制 `12px` 下拉箭头（[`FluentIcon::ChevronDown`]）。
    #[must_use]
    pub fn with_dropdown_chevron(mut self, enabled: bool) -> Self {
        self.dropdown_chevron = enabled;
        self
    }

    /// 处于加载状态的同款按钮：不可点击，左侧显示指示器。
    #[must_use]
    pub fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// 显式指定加载圆弧的归一化旋转相位 `[0.0, 1.0)`（非有限值归零）。
    #[must_use]
    pub fn with_loading_phase(mut self, phase: f32) -> Self {
        self.loading_phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        self
    }

    /// 是否在空闲态也为无图标按钮预留加载指示器槽位（`BUTTON_LOADING_SIZE + BUTTON_CONTENT_GAP`）。
    ///
    /// 默认 `false`：无图标按钮加载态不扩宽固有尺寸，分配宽度不足时居中绘制 spinner 并隐藏文案以实现零布局抖动。
    #[must_use]
    pub fn reserve_loading_slot(mut self, reserve: bool) -> Self {
        self.reserve_loading_slot = reserve;
        self
    }

    /// 修改阴影模糊半径的同款按钮（`0.0` 表示无阴影）。
    #[must_use]
    pub fn with_shadow(mut self, shadow: f32) -> Self {
        self.shadow = shadow;
        self
    }

    /// 按调用方布局位置绘制标签，不重新居中。
    #[must_use]
    pub fn with_centre_label(mut self, centre: bool) -> Self {
        self.centre_label = centre;
        self
    }

    /// 修改焦点环外扩间距的同款按钮。
    #[must_use]
    pub fn with_focus_ring_gap(mut self, gap: f32) -> Self {
        self.focus_ring_gap = gap;
        self
    }

    /// 此按钮绘制使用的颜色槽位。
    #[must_use]
    pub fn tokens(&self) -> ButtonTokens {
        if let Some(override_tokens) = self.tokens_override {
            return override_tokens;
        }
        let mut t = self.variant.tokens();
        if self.active_selected {
            match self.variant {
                ButtonVariant::Primary | ButtonVariant::Danger => {}
                // Win11 工具栏幽灵切换态：中性薄纱填充且不强加亮蓝 `PRIMARY` 边框
                ButtonVariant::Subtle | ButtonVariant::Icon => {
                    t.fill = Token::NAV_SELECTED;
                    t.fill_hover = Token::HOVER;
                    t.fill_pressed = Token::PRESSED;
                    t.border = Token::NONE;
                    t.label = Token::TEXT_PRIMARY;
                }
                ButtonVariant::Secondary | ButtonVariant::OnHero => {
                    t.fill = Token::NAV_SELECTED;
                    t.fill_hover = Token::CONTROL_HOVER;
                    t.border = Token::PRIMARY;
                    t.label = Token::TEXT_PRIMARY;
                }
            }
        }
        t
    }

    /// 覆盖颜色槽位（绕过变体默认）。
    #[must_use]
    pub fn with_tokens(mut self, tokens: ButtonTokens) -> Self {
        self.tokens_override = Some(tokens);
        self
    }

    /// 设置左对齐标签与按钮左沿的间距。
    #[must_use]
    pub fn with_label_inset(mut self, inset: f32) -> Self {
        self.label_inset = inset;
        self
    }

    fn effective_label_inset(&self) -> f32 {
        if self.show_selection_indicator {
            self.label_inset
                .max(crate::selection_indicator::SELECTION_INDICATOR_MIN_TEXT_INSET)
        } else {
            self.label_inset
        }
    }

    fn loading_rect_at(&self, cursor_x: f32) -> Rect {
        Rect::new(
            cursor_x,
            self.rect.origin.y + (self.rect.size.y - BUTTON_LOADING_SIZE) * 0.5,
            BUTTON_LOADING_SIZE,
            BUTTON_LOADING_SIZE,
        )
    }

    /// 指示器矩形：左对齐态贴有效内边距，居中态与内容行坐标系一致且垂直居中。
    #[must_use]
    pub fn loading_rect(&self) -> Rect {
        let cursor_x = if self.left_align {
            self.rect.origin.x + self.effective_label_inset()
        } else {
            self.rect.center().x - BUTTON_LOADING_SIZE * 0.5
        };
        self.loading_rect_at(cursor_x)
    }
}

/// 将键盘激活折叠进视觉状态。
///
/// 指针路由器不会接收 Space 或 Enter。用这两个键激活聚焦按钮时，
/// 其绘制效果必须与指针按下完全一致，因此调用方在发射按钮前先经由此处路由按键；
/// 发射器只需响应 [`PointerPhase::Pressed`] 即可。
#[must_use]
pub fn keyboard_activation(state: ControlState, space_or_enter_down: bool) -> ControlState {
    if space_or_enter_down && state.focused && !state.disabled {
        ControlState {
            phase: PointerPhase::Pressed,
            ..state
        }
    } else {
        state
    }
}

/// 绑定了身份标识的按钮。
///
/// 描述符是纯数据，不含标识；测试工具与场景收集器操作的是此包装类型。
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonWidget {
    /// 控件标识。
    pub node: u64,
    /// 按钮描述符。
    pub desc: ButtonDesc,
}

impl WidgetDesc for ButtonWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, glyphs: &mut [GlyphQuad]) -> WidgetOutput {
        emit_button(self.node, &self.desc, state, glyphs)
    }
}

/// 在 [`UiWorld`] 中注册按钮标识并返回其 [`NodeId`]。
///
/// 此处仅注册标识与布局意图：第一步直接按描述符确定按钮尺寸，完整布局引擎留待后续。
pub fn insert_button(world: &mut UiWorld, rect: Rect) -> NodeId {
    let desc = RawNodeDesc::container()
        .size(rect.width(), rect.height())
        .radius(BUTTON_RADIUS)
        .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
    let root = world.root();
    world.insert(root, desc, core::panic::Location::caller())
}

/// [`NodeId`] 与输入层、语义层共享的 `u64` 标识之间的桥梁。
#[must_use]
pub fn node_u64(node: NodeId) -> u64 {
    node.data().as_ffi()
}

/// 纯发射器：相同输入始终产出相同的图元、命中区域与语义节点。
///
/// 传入的标签为未排版字形（原点靠近左上角）；发射器将其在按钮矩形内居中，
/// 因此标签宽度变化不会破坏按钮自身布局，调用方仍能获得最终场景坐标。
#[must_use]
pub fn emit_button(
    node: u64,
    desc: &ButtonDesc,
    state: ControlState,
    label: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_button_with_defaults(node, desc, state, label, None)
}

/// 使用 4 级确定性样式优先级发射按钮：
/// `desc.style_patch` > `desc.tokens_override` > `style_defaults.button()` > Fluent 内置常量。
#[must_use]
pub fn emit_button_with_defaults(
    node: u64,
    desc: &ButtonDesc,
    state: ControlState,
    label: &mut [GlyphQuad],
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let default_slot = style_defaults
        .map(crate::style_patch::WidgetStyleDefaults::button)
        .unwrap_or(crate::style_patch::StylePatch::EMPTY);
    let base_tokens = {
        let mut t = desc.variant.tokens();
        if desc.active_selected {
            match desc.variant {
                ButtonVariant::Primary | ButtonVariant::Danger => {}
                ButtonVariant::Subtle | ButtonVariant::Icon => {
                    t.fill = Token::NAV_SELECTED;
                    t.fill_hover = Token::HOVER;
                    t.fill_pressed = Token::PRESSED;
                    t.border = Token::NONE;
                    t.label = Token::TEXT_PRIMARY;
                }
                ButtonVariant::Secondary | ButtonVariant::OnHero => {
                    t.fill = Token::NAV_SELECTED;
                    t.fill_hover = Token::CONTROL_HOVER;
                    t.border = Token::PRIMARY;
                    t.label = Token::TEXT_PRIMARY;
                }
            }
        }
        t
    };
    let legacy = desc.tokens_override;
    let local = desc.style_patch;
    let tokens = ButtonTokens {
        fill: crate::style_patch::resolve_four_level_token(
            local.bg,
            legacy.map(|t| t.fill),
            default_slot.bg,
            base_tokens.fill,
        ),
        fill_hover: crate::style_patch::resolve_four_level_token(
            local.bg_hover,
            legacy.map(|t| t.fill_hover),
            default_slot.bg_hover,
            base_tokens.fill_hover,
        ),
        fill_pressed: crate::style_patch::resolve_four_level_token(
            local.bg_pressed,
            legacy.map(|t| t.fill_pressed),
            default_slot.bg_pressed,
            base_tokens.fill_pressed,
        ),
        fill_disabled: crate::style_patch::resolve_four_level_token(
            local.bg_disabled,
            legacy.map(|t| t.fill_disabled),
            default_slot.bg_disabled,
            base_tokens.fill_disabled,
        ),
        border: crate::style_patch::resolve_four_level_token(
            local.border,
            legacy.map(|t| t.border),
            default_slot.border,
            base_tokens.border,
        ),
        label: crate::style_patch::resolve_four_level_token(
            local.fg,
            legacy.map(|t| t.label),
            default_slot.fg,
            base_tokens.label,
        ),
        label_disabled: crate::style_patch::resolve_four_level_token(
            local.fg_disabled,
            legacy.map(|t| t.label_disabled),
            default_slot.fg_disabled,
            base_tokens.label_disabled,
        ),
        focus_ring: crate::style_patch::resolve_four_level_token(
            local.focus_ring,
            legacy.map(|t| t.focus_ring),
            default_slot.focus_ring,
            base_tokens.focus_ring,
        ),
    };
    let effective_patch = local.merge(default_slot);
    if effective_patch.radius.is_some() || effective_patch.border_width.is_some() {
        let mut patched = desc.clone();
        if let Some(r) = effective_patch.radius {
            patched.radius = r;
        }
        patched.style_patch = effective_patch;
        emit_button_with_tokens(node, &patched, state, tokens, label)
    } else {
        emit_button_with_tokens(node, desc, state, tokens, label)
    }
}

/// 使用显式颜色槽位集合的纯发射器。
#[must_use]
pub fn emit_button_with_tokens(
    node: u64,
    desc: &ButtonDesc,
    state: ControlState,
    tokens: ButtonTokens,
    label: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let radii = [desc.style_patch.radius.unwrap_or(desc.radius); 4];
    let border_width = desc.style_patch.border_width.unwrap_or(BUTTON_BORDER);
    let z = desc.z;
    let effective_icon = desc.effective_widget_icon();
    let has_widget_icon = effective_icon != WidgetIcon::None;
    let mut primitives = Vec::with_capacity(8 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let mut icons =
        Vec::with_capacity(usize::from(has_widget_icon) + usize::from(desc.dropdown_chevron));

    // 加载中的按钮不是交互目标，也不显示焦点环：旋转指示器表示“请等待”，此时不应再接受第二次激活。
    let blocked = state.disabled || desc.loading;
    let bg_token = state_fill(state, tokens);
    let fg_token = if state.disabled {
        tokens.label_disabled
    } else {
        tokens.label
    };

    // 1. 背景、1px 四边基描边与可选解析阴影合并为单个 `SubElement::Background` 图元：
    //    直接复用 `uber.frag` 的互斥分环合成公式（外环与内填严格互斥、不叠亮、不透底），
    //    消除独立双图元导致的圆弧暗缝、分数 DPI 真空缝与阴影向内缩窄 1px 问题；
    //    无边框变体（`tokens.border == Token::NONE`）由 `primitive::instance` 自动将有效线宽归零。
    let has_border = tokens.border != Token::NONE;
    primitives.push(instance(
        rect,
        radii,
        bg_token,
        tokens.border,
        border_width,
        desc.shadow,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    ));

    // 3. 图标、加载指示器与标签共享同一居中内容行。
    //    - 带前置图标或显式 reserve_loading_slot 的按钮：spinner 原地替换图标槽位，保证零布局抖动。
    //    - 无图标且未预留槽位的按钮：若分配宽度不足以容纳 spinner + gap + 文案，则隐藏文案并居中绘制 spinner。
    let ink = ink_bounds(label);
    let has_label = ink.is_some();
    let label_w = ink.map_or(0.0, |bounds| bounds.width());
    let shell_gap = if has_label { BUTTON_CONTENT_GAP } else { 0.0 };
    let leading_shell_icon = has_widget_icon && !desc.icon_trailing;
    let trailing_shell_icon = has_widget_icon && desc.icon_trailing;
    let icon_size = desc.effective_icon_size();
    let leading_slot_size = if leading_shell_icon {
        icon_size.max(BUTTON_LOADING_SIZE)
    } else if desc.reserve_loading_slot {
        BUTTON_LOADING_SIZE
    } else {
        0.0
    };
    let trailing_extra = if trailing_shell_icon {
        icon_size + shell_gap
    } else {
        0.0
    };
    let has_preceding_content = desc.loading
        || leading_shell_icon
        || desc.reserve_loading_slot
        || has_label
        || trailing_shell_icon;
    let chevron_gap = if has_preceding_content {
        BUTTON_DROPDOWN_CHEVRON_GAP
    } else {
        0.0
    };
    let chevron_extra = if desc.dropdown_chevron {
        BUTTON_DROPDOWN_CHEVRON_SIZE + chevron_gap
    } else {
        0.0
    };
    let pad_x = if desc.left_align {
        desc.effective_label_inset() * 2.0
    } else if desc.size == ButtonSize::Sm {
        18.0
    } else {
        BUTTON_PADDING.0 + BUTTON_PADDING.2
    };
    let hide_label_for_loading = desc.loading
        && !leading_shell_icon
        && !desc.reserve_loading_slot
        && has_label
        && rect.width()
            < BUTTON_LOADING_SIZE + shell_gap + label_w + trailing_extra + chevron_extra + pad_x;

    let mut content_width = if hide_label_for_loading {
        BUTTON_LOADING_SIZE
    } else {
        label_w
            + if desc.loading {
                if leading_slot_size > 0.0 {
                    leading_slot_size + shell_gap
                } else {
                    BUTTON_LOADING_SIZE + shell_gap
                }
            } else if leading_slot_size > 0.0 {
                leading_slot_size + shell_gap
            } else {
                0.0
            }
            + trailing_extra
            + chevron_extra
    };
    if hide_label_for_loading && desc.dropdown_chevron {
        content_width += BUTTON_DROPDOWN_CHEVRON_SIZE + chevron_gap;
    }
    let effective_label_inset = desc.effective_label_inset();
    let mut cursor = if desc.left_align && !hide_label_for_loading {
        rect.origin.x + effective_label_inset
    } else {
        rect.center().x - content_width * 0.5
    };

    if desc.loading {
        let spinner_x = if !hide_label_for_loading && leading_slot_size > BUTTON_LOADING_SIZE {
            cursor + (leading_slot_size - BUTTON_LOADING_SIZE) * 0.5
        } else {
            cursor
        };
        let indicator = desc.loading_rect_at(spinner_x);
        let center = [indicator.center().x, indicator.center().y];
        let stroke = 2.0;
        let radius = (BUTTON_LOADING_SIZE - stroke) * 0.5;
        let phase = if desc.loading_phase.is_finite() {
            desc.loading_phase.rem_euclid(1.0)
        } else {
            0.0
        };
        let start_angle = phase * core::f32::consts::TAU - core::f32::consts::FRAC_PI_2;
        // 背景轨道环 + 解析矢量旋转弧（恒定 2 个 `PrimType::Arc` 图元与 2 条载荷，兼容 Tier 2）。
        crate::primitive::arc_stroke(
            center,
            radius,
            0.0,
            core::f32::consts::TAU,
            stroke,
            fg_token,
            0.25,
            z,
            &mut primitives,
            &mut payloads,
        );
        crate::primitive::arc_stroke(
            center,
            radius,
            start_angle,
            BUTTON_LOADING_SWEEP,
            stroke,
            fg_token,
            1.0,
            z,
            &mut primitives,
            &mut payloads,
        );
        cursor += if hide_label_for_loading {
            BUTTON_LOADING_SIZE
        } else if leading_slot_size > 0.0 {
            leading_slot_size + shell_gap
        } else {
            BUTTON_LOADING_SIZE + shell_gap
        };
    } else if leading_shell_icon {
        let icon_x = if leading_slot_size > icon_size {
            cursor + (leading_slot_size - icon_size) * 0.5
        } else {
            cursor
        };
        widget_icon_at(
            &effective_icon,
            icon_x,
            rect.center().y,
            icon_size,
            fg_token,
            blocked,
            state.selected,
            desc.icon_motion,
            z,
            &mut icons,
        );
        cursor += leading_slot_size + shell_gap;
    } else if desc.reserve_loading_slot {
        cursor += leading_slot_size + shell_gap;
    }

    // 标签：与按钮同 `z`，稍后通过 `SubElement::Content` 绘制。
    // 只要存在前置/后置图元、加载态 Spinner、预留加载槽或下拉箭头，就必须按 `cursor` 重排标签，
    // 防止直调 `emit_button` 且未显式开启 `centre_label` 时图标与文字贴紧或重叠。
    if !hide_label_for_loading && let Some(ink) = ink {
        if desc.centre_label
            || desc.left_align
            || desc.loading
            || desc.reserve_loading_slot
            || leading_shell_icon
            || trailing_shell_icon
            || desc.dropdown_chevron
        {
            let offset = Vec2::new(
                cursor - ink.min().x,
                rect.center().y - (ink.min().y + ink.height() * 0.5),
            );
            for quad in label.iter_mut() {
                quad.rect.origin.x += offset.x;
                quad.rect.origin.y += offset.y;
            }
        }
        for quad in label {
            let payload_idx = payloads.len() as u32;
            payloads.push(GpuPayload {
                p0: [quad.uv[0], quad.uv[1]],
                p1: [quad.uv[2], quad.uv[3]],
                p2: [0.0, 0.0],
                line_width: 0.0,
                extra: 0,
                flags: 0,
                _reserved: [0; 3],
            });
            let mut glyph = instance(
                quad.rect,
                [0.0; 4],
                fg_token,
                Token::NONE,
                0.0,
                0.0,
                if quad.color {
                    PrimType::GlyphColor
                } else {
                    PrimType::Glyph
                },
                SubElement::Content,
                z,
            );
            // 图集层通过边框槽位传递，背景不使用该槽位。
            glyph.border_token_or_tex = quad.layer;
            glyph.extra_payload_idx = payload_idx;
            if quad.msdf {
                glyph.prim_type_and_flags |= u32::from(PrimFlags::MSDF.bits()) << 16;
            }
            primitives.push(glyph);
        }
        cursor += ink.width();
    }

    if trailing_shell_icon {
        widget_icon_at(
            &effective_icon,
            cursor + shell_gap,
            rect.center().y,
            icon_size,
            fg_token,
            blocked,
            state.selected,
            desc.icon_motion,
            z,
            &mut icons,
        );
        cursor += shell_gap + icon_size;
    }

    if desc.dropdown_chevron {
        let chevron_x = if desc.left_align {
            (rect.max().x - desc.label_inset - BUTTON_DROPDOWN_CHEVRON_SIZE)
                .max(cursor + chevron_gap)
        } else {
            cursor + chevron_gap
        };
        icons.push(
            IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::ChevronDown),
                Rect::new(
                    chevron_x,
                    rect.center().y - BUTTON_DROPDOWN_CHEVRON_SIZE * 0.5,
                    BUTTON_DROPDOWN_CHEVRON_SIZE,
                    BUTTON_DROPDOWN_CHEVRON_SIZE,
                ),
                BUTTON_DROPDOWN_CHEVRON_SIZE,
                IconRenderOptions::new(fg_token)
                    .with_disabled(blocked)
                    .with_z(z),
            )
            .with_motion_slot(icon_motion_state_morph(
                1,
                None,
                if state.selected { 1.0 } else { 0.0 },
                blocked,
                IconMotionOverride::Default,
            )),
        );
    }

    // 4. 底边层次增强：WinUI 的 `ControlElevationBorderBrush` 在底边换用更深的
    // `ControlStrokeColorSecondary`（浅 204 / 深 48），形成轻微浮起感。
    // 禁用态与按下态（Pressed）均撤除底边 elevation，恢复四边均匀描边；
    // 叠在四边基描边之上时使用残差 alpha 系数（0.67）抵消双层叠加，避免浅色底边过黑（ADR-0128 / #1984）。
    if has_border {
        // 禁用/按下态用透明令牌占位以保持 24 态图元数量恒定（状态切换时不会重排绘制列表）。
        let suppress_bottom_elevation = state.disabled || state.phase == PointerPhase::Pressed;
        let accent = if suppress_bottom_elevation {
            Token::NONE
        } else {
            Token::CONTROL_STROKE_SECONDARY
        };
        let inset = desc.radius.min(rect.size.x * 0.5);
        let mut bottom_accent = instance(
            Rect::new(
                rect.origin.x + inset,
                rect.max().y - BUTTON_BORDER,
                (rect.size.x - inset * 2.0).max(0.0),
                BUTTON_BORDER,
            ),
            [0.0; 4],
            accent,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Border,
            z,
        );
        if !suppress_bottom_elevation {
            bottom_accent.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 0.67);
        }
        primitives.push(bottom_accent);
    }

    if desc.show_selection_indicator {
        // 恒定 1 图元槽位：通过不透明度控制显隐，确保选中态与 24 态图元数恒定，
        // 同时支持按下 16px -> 10px 微缩与禁用态 0.30 不透明度。
        let indicator_state = crate::selection_indicator::SelectionIndicatorState::new(
            desc.active_selected,
            matches!(state.phase, PointerPhase::Pressed),
            blocked,
            false,
        );
        crate::selection_indicator::push_selection_indicator(
            &mut primitives,
            rect,
            indicator_state,
            z,
        );
    }

    // 5. 焦点环：外扩描边，位于最顶层。它始终被发射——聚焦仅改变其不透明度——
    //    因此聚焦按钮只需重绘一个图元，而不会打乱图元池。
    let focus_visual = (state.focus_visible && !desc.loading)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    let hit = (!blocked).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let a11y_label = {
        let name = desc.effective_accessible_name();
        if name.is_empty() {
            "Button".to_owned()
        } else {
            name.to_owned()
        }
    };
    let mut a11y = A11yNode::new(Role::Button, a11y_label, rect)
        .clickable()
        .disabled(blocked);
    // 选中态必须进入语义：药丸筛选、分段「多选一」这类按钮，Agent 需要知道
    // 「当前选的是哪一个」。丢掉它，Agent 就只能靠读视觉样式去猜。
    a11y.selected = desc.active_selected;

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !blocked,
        focus_visual,
        ..Default::default()
    };
    if !blocked {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }
    out
}

/// 将单个统一图标（[`WidgetIcon`]）以延迟绘制指令形式锚定于 `left` 并垂直居中。
#[allow(clippy::too_many_arguments)]
fn widget_icon_at(
    icon: &WidgetIcon,
    left: f32,
    center_y: f32,
    side: f32,
    fg_token: Token,
    disabled: bool,
    selected: bool,
    icon_motion: IconMotionOverride,
    z: u16,
    icons: &mut Vec<IconDrawCommand>,
) {
    let icon_rect = Rect::new(left, center_y - side * 0.5, side, side);
    let motion = widget_icon_motion_action(
        icon,
        0,
        None,
        EnterDelayToken::Micro,
        disabled,
        selected,
        icon_motion,
    );
    push_widget_icon_command_with_motion(
        icon, icon_rect, side, fg_token, disabled, z, motion, icons,
    );
}

/// 状态绘制使用的填充槽位。
fn state_fill(state: ControlState, tokens: ButtonTokens) -> Token {
    if state.disabled {
        return tokens.fill_disabled;
    }
    match state.phase {
        PointerPhase::Idle => tokens.fill,
        PointerPhase::Hovered => tokens.fill_hover,
        PointerPhase::Pressed => tokens.fill_pressed,
    }
}

/// 字形串的墨水边界框，用于居中计算及无头文本测试。
#[must_use]
pub fn ink_bounds(glyphs: &[GlyphQuad]) -> Option<Rect> {
    let mut bounds = glyphs.first()?.rect;
    for glyph in &glyphs[1..] {
        bounds = bounds.union(&glyph.rect);
    }
    Some(bounds)
}

#[allow(clippy::too_many_arguments)]
fn instance(
    rect: Rect,
    radii: [f32; 4],
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    kind: PrimType,
    sub: SubElement,
    z: u16,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [rect.origin.x, rect.origin.y],
        size: [rect.size.x, rect.size.y],
        corner_radii: f16::pack_radii(radii),
        border_width: f16::f32_to_f16(if border == Token::NONE {
            0.0
        } else {
            border_width
        }),
        shadow_blur: f16::f32_to_f16(shadow),
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(fill.raw()),
        border_token_or_tex: u32::from(border.raw()),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(kind, BlendMode::Normal, sub as u16),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WidgetHarness;

    /// 位于视口中央的按钮描述符。
    fn desc() -> ButtonDesc {
        ButtonDesc::new(Rect::new(100.0, 100.0, 160.0, 44.0), "Press me")
    }

    /// 背景图元的填充令牌。
    fn fill_token(output: &WidgetOutput) -> u16 {
        output
            .primitives
            .iter()
            .find(|primitive| primitive.prim_type() == PrimType::RoundedRect)
            .map(|primitive| primitive.fill_token_or_uv as u16)
            .expect("the button always paints a background")
    }

    #[test]
    fn a_button_paints_the_slot_of_its_state() {
        let tokens = ButtonVariant::Primary.tokens();
        let mut glyphs: Vec<GlyphQuad> = Vec::new();

        let idle = emit_button(1, &desc(), ControlState::default(), &mut glyphs);
        assert_eq!(fill_token(&idle), tokens.fill.raw());

        let hovered = emit_button(
            1,
            &desc(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut glyphs,
        );
        assert_eq!(fill_token(&hovered), tokens.fill_hover.raw());

        let pressed = emit_button(
            1,
            &desc(),
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut glyphs,
        );
        assert_eq!(fill_token(&pressed), tokens.fill_pressed.raw());
    }

    #[test]
    fn a_disabled_button_leaves_the_hit_set() {
        let mut glyphs: Vec<GlyphQuad> = Vec::new();
        let output = emit_button(
            1,
            &desc(),
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut glyphs,
        );
        assert!(
            output.hit.is_none(),
            "non-interactive controls must disappear from the hit set"
        );
        assert!(output.a11y.is_some());
        assert!(!output.focusable);
    }

    #[test]
    fn every_variant_paints_a_distinguishable_combination() {
        let variants = [
            ButtonVariant::Primary,
            ButtonVariant::Secondary,
            ButtonVariant::Subtle,
            ButtonVariant::Icon,
            ButtonVariant::OnHero,
            ButtonVariant::Danger,
        ];
        let mut seen: Vec<ButtonTokens> = Vec::new();
        for variant in variants {
            let tokens = variant.tokens();
            assert!(
                !seen.contains(&tokens),
                "{:?} shares its palette with another variant and cannot be told apart",
                variant
            );
            seen.push(tokens);
        }
    }

    #[test]
    fn a_state_never_paints_the_resting_fill() {
        for variant in [
            ButtonVariant::Primary,
            ButtonVariant::Secondary,
            ButtonVariant::Subtle,
            ButtonVariant::Icon,
            ButtonVariant::OnHero,
            ButtonVariant::Danger,
        ] {
            let tokens = variant.tokens();
            assert_ne!(
                tokens.fill_hover, tokens.fill,
                "{:?} hover fill must differ from the resting fill, otherwise hover gives no feedback",
                variant
            );
            assert_ne!(
                tokens.fill_pressed, tokens.fill_hover,
                "{:?} pressed fill must differ from the hover fill",
                variant
            );
        }
    }

    #[test]
    fn the_harness_drives_a_button_through_the_router() {
        let widget = ButtonWidget {
            node: 42,
            desc: desc(),
        };
        let mut harness = WidgetHarness::new(widget, Vec::new());
        assert_eq!(harness.state().phase, PointerPhase::Idle);

        harness.hover();
        assert_eq!(harness.state().phase, PointerPhase::Hovered);
        assert_eq!(
            fill_token(&harness.output),
            ButtonVariant::Primary.tokens().fill_hover.raw()
        );

        harness.press();
        assert_eq!(harness.state().phase, PointerPhase::Pressed);

        // 指针已被捕获，因此即使移出较远仍保持按下状态。
        harness.hover_at(Vec2::new(0.0, 0.0));
        assert_eq!(harness.state().phase, PointerPhase::Pressed);

        harness.release();
        assert_eq!(harness.state().phase, PointerPhase::Idle);
    }

    #[test]
    fn a_focused_button_emits_an_outer_stroke() {
        let widget = ButtonWidget {
            node: 7,
            desc: desc(),
        };
        let mut harness = WidgetHarness::new(widget, Vec::new());
        harness.focus();
        assert!(harness.state().focused);
        assert!(
            harness.output.focus_visual.is_some(),
            "keyboard-focused button must emit declarative FocusVisualSpec"
        );
    }

    #[test]
    fn left_aligned_button_anchors_label_near_left_edge() {
        let mut glyphs = vec![GlyphQuad {
            rect: Rect::new(0.0, 0.0, 30.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }];
        let d = desc().left_align();
        let _ = emit_button(1, &d, ControlState::default(), &mut glyphs);
        assert!(
            (glyphs[0].rect.origin.x - (d.rect.origin.x + 12.0)).abs() < 0.01,
            "left_align button should place label at rect.origin.x + 12.0, got {}",
            glyphs[0].rect.origin.x
        );
    }

    #[test]
    fn subtle_and_icon_selected_use_win11_ghost_toggle_without_primary_border() {
        for variant in [ButtonVariant::Subtle, ButtonVariant::Icon] {
            let tokens = desc().with_variant(variant).selected(true).tokens();
            assert_eq!(tokens.fill, Token::NAV_SELECTED);
            assert_eq!(tokens.fill_hover, Token::HOVER);
            assert_eq!(tokens.fill_pressed, Token::PRESSED);
            assert_eq!(tokens.border, Token::NONE);
            assert_eq!(tokens.label, Token::TEXT_PRIMARY);
        }

        // Secondary 选中态仍保留既有兼容语义
        let secondary = desc()
            .with_variant(ButtonVariant::Secondary)
            .selected(true)
            .tokens();
        assert_eq!(secondary.border, Token::PRIMARY);
        assert_eq!(secondary.fill, Token::NAV_SELECTED);
    }

    #[test]
    fn dropdown_chevron_coexists_with_leading_shell_icon_and_keeps_24_state_count_constant() {
        let base_desc = desc()
            .with_variant(ButtonVariant::Subtle)
            .with_shell_icon(FluentIcon::Folder);
        let dropdown_desc = base_desc.clone().with_dropdown_chevron(true);
        assert!(!base_desc.dropdown_chevron);
        assert!(dropdown_desc.dropdown_chevron);

        let make_glyph = || {
            vec![GlyphQuad {
                rect: Rect::new(0.0, 0.0, 28.0, 14.0),
                uv: [0.0, 0.0, 1.0, 1.0],
                layer: 0,
                color: false,
                msdf: false,
                phase: 0,
            }]
        };

        let base_out = emit_button(1, &base_desc, ControlState::default(), &mut make_glyph());
        let drop_out = emit_button(
            1,
            &dropdown_desc,
            ControlState::default(),
            &mut make_glyph(),
        );
        // `FluentIcon::ChevronDown` 追加 1 条延迟图标指令，不覆盖前置图标
        assert_eq!(drop_out.primitives.len(), base_out.primitives.len());
        assert_eq!(drop_out.icons.len(), base_out.icons.len() + 1);
        assert_eq!(
            drop_out.icons.last().map(|c| &c.source),
            Some(&IconSource::fluent(FluentIcon::ChevronDown))
        );
        assert_eq!(
            drop_out.icons.last().and_then(|c| c.options.size),
            Some(BUTTON_DROPDOWN_CHEVRON_SIZE)
        );

        let expected_count = drop_out.primitives.len();
        let expected_icons = drop_out.icons.len();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let out = emit_button(1, &dropdown_desc, st, &mut make_glyph());
                        assert_eq!(
                            out.primitives.len(),
                            expected_count,
                            "dropdown_chevron button primitive count drifted for {st:?}"
                        );
                        assert_eq!(
                            out.icons.len(),
                            expected_icons,
                            "dropdown_chevron button icon count drifted for {st:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn button_widget_icon_external_texture_and_precedence() {
        let base = ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Open")
            .with_shell_icon(FluentIcon::Folder);
        assert_eq!(
            base.effective_widget_icon(),
            WidgetIcon::fluent(FluentIcon::Folder)
        );

        let tex_desc = base.with_widget_icon(WidgetIcon::external_texture(91));
        assert_eq!(
            tex_desc.effective_widget_icon(),
            WidgetIcon::external_texture(91)
        );

        let enabled = emit_button(1, &tex_desc, ControlState::default(), &mut []);
        let cmd = enabled
            .icons
            .first()
            .expect("button external texture icon command");
        assert_eq!(cmd.source, IconSource::external_texture(91));
        assert_eq!(cmd.options.size, Some(BUTTON_SHELL_ICON_SIZE));
        assert!(!cmd.options.disabled);

        let disabled = emit_button(
            1,
            &tex_desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut [],
        );
        let disabled_cmd = disabled
            .icons
            .first()
            .expect("disabled button external texture icon command");
        assert_eq!(disabled_cmd.source, IconSource::external_texture(91));
        assert!(disabled_cmd.options.disabled);
        assert_eq!(enabled.primitives.len(), disabled.primitives.len());
        assert_eq!(enabled.icons.len(), disabled.icons.len());
    }

    #[test]
    fn left_aligned_selected_button_omits_left_accent_bar_unless_opted_in() {
        let has_visible_left_accent_bar = |d: &ButtonDesc| {
            let out = emit_button(1, d, ControlState::default(), &mut []);
            out.primitives.iter().any(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[0] - 3.0).abs() < 0.01
                    && p.opacity() > 0.01
            })
        };

        // 普通左对齐选中态按钮不应误画左侧 3px 强调色指示条
        let plain = desc()
            .with_variant(ButtonVariant::Subtle)
            .left_align()
            .selected(true);
        assert!(!has_visible_left_accent_bar(&plain));

        // 显式开启指示条或导航/列表项预设仍保留左侧 3px 强调条
        assert!(has_visible_left_accent_bar(
            &plain.clone().with_selection_indicator(true)
        ));
        let mut nav = ButtonDesc::nav_item("Home", true);
        nav.rect = Rect::new(0.0, 0.0, 160.0, 32.0);
        assert!(has_visible_left_accent_bar(&nav));
        let mut item = ButtonDesc::list_item("Item", true);
        item.rect = Rect::new(0.0, 0.0, 160.0, 32.0);
        assert!(has_visible_left_accent_bar(&item));
    }

    #[test]
    fn selection_indicator_uses_constant_slot_pressed_shrink_and_disabled_opacity() {
        let mut unselected = ButtonDesc::list_item("Item", false);
        unselected.rect = Rect::new(0.0, 0.0, 160.0, 32.0);
        let mut selected = ButtonDesc::list_item("Item", true);
        selected.rect = Rect::new(0.0, 0.0, 160.0, 32.0);

        let find_bar = |out: &WidgetOutput| {
            out.primitives
                .iter()
                .find(|p| {
                    p.prim_type() == PrimType::RoundedRect
                        && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                        && (p.size[0] - 3.0).abs() < 0.01
                })
                .copied()
                .expect("show_selection_indicator must always emit 1 constant indicator slot")
        };

        let out_unselected = emit_button(1, &unselected, ControlState::default(), &mut []);
        let out_hovered = emit_button(
            1,
            &unselected,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        let out_selected = emit_button(1, &selected, ControlState::default(), &mut []);
        let out_pressed = emit_button(
            1,
            &selected,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut [],
        );
        let out_disabled = emit_button(
            1,
            &selected,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut [],
        );

        // 恒定图元数量：未选 / 悬停 / 选中 / 按下 / 禁用完全一致
        assert_eq!(
            out_unselected.primitives.len(),
            out_selected.primitives.len()
        );
        assert_eq!(out_hovered.primitives.len(), out_selected.primitives.len());
        assert_eq!(out_pressed.primitives.len(), out_selected.primitives.len());
        assert_eq!(out_disabled.primitives.len(), out_selected.primitives.len());

        // 未选与纯悬停：槽位存在但不透明度为 0.0
        assert_eq!(find_bar(&out_unselected).opacity(), 0.0);
        assert_eq!(find_bar(&out_hovered).opacity(), 0.0);

        // 选中静息：3x16、opacity = 1.0
        let bar_selected = find_bar(&out_selected);
        assert!((bar_selected.opacity() - 1.0).abs() < 0.01);
        assert!((bar_selected.size[1] - 16.0).abs() < 0.01);

        // 选中按下：收缩至 10px 且垂直居中
        let bar_pressed = find_bar(&out_pressed);
        assert!((bar_pressed.opacity() - 1.0).abs() < 0.01);
        assert!((bar_pressed.size[1] - 10.0).abs() < 0.01);
        assert!((bar_pressed.local_pos[1] - 11.0).abs() < 0.01);

        // 选中禁用：压低至 0.30 不透明度且保持 16px 不收缩
        let bar_disabled = find_bar(&out_disabled);
        assert!((bar_disabled.opacity() - 0.30).abs() < 0.02);
        assert!((bar_disabled.size[1] - 16.0).abs() < 0.01);
    }

    #[test]
    fn selection_indicator_preserves_constant_label_inset_without_horizontal_jump() {
        let mut unselected = ButtonDesc::list_item("Option", false).with_label_inset(14.0);
        unselected.rect = Rect::new(20.0, 10.0, 180.0, 32.0);
        let mut selected = ButtonDesc::list_item("Option", true).with_label_inset(14.0);
        selected.rect = Rect::new(20.0, 10.0, 180.0, 32.0);

        let sample_quad = || {
            vec![GlyphQuad {
                rect: Rect::new(0.0, 0.0, 40.0, 14.0),
                uv: [0.0, 0.0, 1.0, 1.0],
                layer: 0,
                msdf: false,
                color: false,
                phase: 0,
            }]
        };
        let mut q_unselected = sample_quad();
        let mut q_selected = sample_quad();
        let _ = emit_button(1, &unselected, ControlState::default(), &mut q_unselected);
        let _ = emit_button(1, &selected, ControlState::default(), &mut q_selected);
        assert!((q_unselected[0].rect.origin.x - 34.0).abs() < 1e-4);
        assert!(
            (q_unselected[0].rect.origin.x - q_selected[0].rect.origin.x).abs() < 1e-4,
            "toggling selection state must not shift label horizontally"
        );

        // 过小 label_inset 在开启指示条时自动钳制至 >= 11px
        let mut tight = ButtonDesc::list_item("Option", false).with_label_inset(6.0);
        tight.rect = Rect::new(20.0, 10.0, 180.0, 32.0);
        let mut q_tight = sample_quad();
        let _ = emit_button(1, &tight, ControlState::default(), &mut q_tight);
        assert!(
            q_tight[0].rect.origin.x >= 20.0 + 11.0 - 1e-4,
            "label inset must be at least 11px when selection indicator is enabled"
        );
    }

    #[test]
    fn nav_item_active_uses_win11_indicator_without_primary_border_and_unified_radii() {
        let nav = ButtonDesc::nav_item("System", true);
        let tokens = nav.tokens();
        assert_eq!(tokens.fill, Token::NAV_SELECTED);
        assert_eq!(tokens.border, Token::NONE);
        assert_eq!(nav.radius, 4.0);
        assert_eq!(desc().compact().radius, 4.0);
        assert_eq!(ButtonDesc::icon_btn("X").radius, 4.0);
    }

    #[test]
    fn default_buttons_emit_zero_shadow_across_all_variants() {
        let variants = [
            ButtonVariant::Primary,
            ButtonVariant::Secondary,
            ButtonVariant::Subtle,
            ButtonVariant::Icon,
            ButtonVariant::OnHero,
            ButtonVariant::Danger,
        ];
        for variant in variants {
            let d = desc().with_variant(variant);
            assert_eq!(d.shadow, 0.0, "{variant:?} default shadow must be 0.0");
            let out = emit_button(1, &d, ControlState::default(), &mut []);
            assert!(
                out.primitives
                    .iter()
                    .all(|p| p.prim_type() != PrimType::Shadow),
                "{variant:?} must not emit handwritten PrimType::Shadow"
            );
            let bg_prim = out
                .primitives
                .iter()
                .find(|p| p.prim_type() == PrimType::RoundedRect)
                .expect("button emits rounded rect background");
            assert_eq!(
                bg_prim.shadow_blur(),
                0.0,
                "{variant:?} emitted shadow blur must be 0.0"
            );
        }
    }

    #[test]
    fn custom_icon_size_and_min_size_flow_into_emission_and_intrinsic_layout() {
        use crate::UiWidget;

        let default_btn = ButtonDesc::label("")
            .with_variant(ButtonVariant::Icon)
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::Cut));
        assert_eq!(default_btn.effective_icon_size(), BUTTON_SHELL_ICON_SIZE);

        // 非法图标尺寸应安全回退至默认 16.0
        assert_eq!(
            default_btn
                .clone()
                .with_icon_size(0.0)
                .effective_icon_size(),
            BUTTON_SHELL_ICON_SIZE
        );
        assert_eq!(
            default_btn
                .clone()
                .with_icon_size(-4.0)
                .effective_icon_size(),
            BUTTON_SHELL_ICON_SIZE
        );
        assert_eq!(
            default_btn
                .clone()
                .with_icon_size(f32::NAN)
                .effective_icon_size(),
            BUTTON_SHELL_ICON_SIZE
        );

        // 自定义 20px 图标 + 38×38 方正最小热区
        let toolbar_btn = ButtonDesc::label("")
            .with_variant(ButtonVariant::Icon)
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::Cut))
            .with_icon_size(20.0)
            .with_min_size(38.0, 38.0);
        assert_eq!(toolbar_btn.effective_icon_size(), 20.0);

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let size = toolbar_btn.intrinsic_size(&mut text_ctx);
        assert_eq!(size.x, 38.0);
        assert_eq!(size.y, 38.0);

        let out = emit_button(99, &toolbar_btn, ControlState::default(), &mut []);
        assert_eq!(out.icons.len(), 1);
        assert!((out.icons[0].rect.width() - 20.0).abs() < 0.01);
        assert!((out.icons[0].rect.height() - 20.0).abs() < 0.01);
        assert!((out.icons[0].rect.origin.x - 9.0).abs() < 0.01);
        assert!((out.icons[0].rect.origin.y - 9.0).abs() < 0.01);
    }

    #[test]
    fn loading_button_emits_analytic_rotating_arcs_and_ticks_with_tier2_and_reduced_motion() {
        use crate::{UiWidget, WidgetTickOutcome};
        use unbound_anim::MotionPolicy;

        let idle_btn = desc();
        assert!(!idle_btn.supports_tier2_direct_patch());
        let mut state = idle_btn.initial_state();
        assert_eq!(
            idle_btn.tick(&mut state, 0.016, MotionPolicy::normal()),
            WidgetTickOutcome::IDLE
        );

        let loading_btn = desc().with_loading(true);
        assert!(loading_btn.supports_tier2_direct_patch());

        // 正常动效下推进旋转相位并保活重绘，且不触发布局。
        let outcome = loading_btn.tick(&mut state, 0.12, MotionPolicy::normal());
        assert_eq!(
            outcome,
            WidgetTickOutcome {
                repaint: true,
                relayout: false,
                keep_animating: true,
            }
        );
        assert!(state.phase() > 0.0);

        // 相位变化时图元数与载荷数严格恒定（兼容 Tier 2），仅旋转弧中角更新。
        let out0 = emit_button(
            1,
            &loading_btn.clone().with_loading_phase(0.0),
            ControlState::default(),
            &mut [],
        );
        let out1 = emit_button(
            1,
            &loading_btn.clone().with_loading_phase(state.phase()),
            ControlState::default(),
            &mut [],
        );
        assert_eq!(out0.primitives.len(), out1.primitives.len());
        assert_eq!(out0.payloads.len(), out1.payloads.len());
        let arc_count = out0
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Arc)
            .count();
        assert_eq!(arc_count, 2);
        assert_ne!(out0.payloads[1].p2[0], out1.payloads[1].p2[0]);

        // 减弱动效下复位为静态弧（相位归零）并停止连续帧。
        let reduced_first = loading_btn.tick(&mut state, 0.016, MotionPolicy::reduced());
        assert_eq!(reduced_first, WidgetTickOutcome::repaint_once());
        assert_eq!(state.phase(), 0.0);
        let reduced_next = loading_btn.tick(&mut state, 0.016, MotionPolicy::reduced());
        assert_eq!(reduced_next, WidgetTickOutcome::IDLE);
    }

    #[test]
    fn secondary_pressed_uses_control_pressed_and_subtle_hover_uses_subtle_tokens() {
        let sec = ButtonVariant::Secondary.tokens();
        assert_eq!(sec.fill, Token::CONTROL_FILL);
        assert_eq!(sec.fill_hover, Token::CONTROL_HOVER);
        assert_eq!(sec.fill_pressed, Token::CONTROL_PRESSED);

        for variant in [ButtonVariant::Subtle, ButtonVariant::Icon] {
            let t = variant.tokens();
            assert_eq!(t.fill, Token::NONE);
            assert_eq!(t.fill_hover, Token::HOVER);
            assert_eq!(t.fill_pressed, Token::PRESSED);
        }

        let composite = |fg: unbound_math::color::Color, bg: unbound_math::color::Color| {
            let inv = 1.0 - fg.a;
            unbound_math::color::Color::new(
                fg.r * fg.a + bg.r * inv,
                fg.g * fg.a + bg.g * inv,
                fg.b * fg.a + bg.b * inv,
                fg.a + bg.a * inv,
            )
        };
        let light = unbound_theme::win11::light();
        let l_bg = light.color(Token::SURFACE);
        let l_subtle_hover = composite(light.color(Token::HOVER), l_bg);
        assert!(
            l_subtle_hover.luminance() < l_bg.luminance(),
            "light Subtle/Icon button hover must darken relative to canvas"
        );
        let l_sec_rest = composite(light.color(sec.fill), l_bg);
        let l_sec_hover = composite(light.color(sec.fill_hover), l_bg);
        let l_sec_pressed = composite(light.color(sec.fill_pressed), l_bg);
        assert!(
            l_sec_rest.luminance() > l_sec_hover.luminance()
                && l_sec_hover.luminance() > l_sec_pressed.luminance(),
            "light Secondary button must darken monotonically across rest/hover/pressed"
        );

        let dark = unbound_theme::win11::dark();
        let d_bg = dark.color(Token::SURFACE);
        let d_sec_rest = composite(dark.color(sec.fill), d_bg);
        let d_sec_hover = composite(dark.color(sec.fill_hover), d_bg);
        let d_sec_pressed = composite(dark.color(sec.fill_pressed), d_bg);
        assert!(
            d_sec_hover.luminance() > d_sec_rest.luminance()
                && d_sec_pressed.luminance() < d_sec_rest.luminance(),
            "dark Secondary button must brighten on hover and drop below rest on pressed"
        );
    }

    #[test]
    fn button_bottom_elevation_uses_residual_opacity_and_clears_on_pressed() {
        let desc = ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Apply")
            .with_variant(ButtonVariant::Secondary);
        let rest = emit_button(1, &desc, ControlState::default(), &mut []);
        let pressed = emit_button(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut [],
        );
        // 保持 24 态恒定图元数
        assert_eq!(rest.primitives.len(), pressed.primitives.len());

        let rest_bottom = rest
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_STROKE_SECONDARY.raw()))
            .expect("rest secondary button must emit bottom elevation accent");
        let expected_opacity = GpuPrimitiveInstance::pack_z_opacity(rest_bottom.depth_u16(), 0.67);
        assert_eq!(
            rest_bottom.z_and_opacity & 0xFFFF,
            expected_opacity & 0xFFFF,
            "rest button bottom elevation must use residual opacity to prevent double-darkening"
        );

        assert!(
            !pressed
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_STROKE_SECONDARY.raw())),
            "pressed button must suppress bottom elevation stroke"
        );
    }

    #[test]
    fn single_primitive_background_carries_fill_border_and_shadow_without_inset() {
        let capsule_rect = Rect::new(10.0, 20.0, 38.0, 32.0);
        let primary = ButtonDesc::new(capsule_rect, "Play")
            .with_variant(ButtonVariant::Primary)
            .with_radius(16.0)
            .with_shadow(8.0);
        let out = emit_button(1, &primary, ControlState::default(), &mut []);
        // 仅 1 个背景图元 + 1 个底边增强图元，不再存在独立空心边框图元。
        assert_eq!(out.primitives.len(), 2);
        let bg = &out.primitives[0];
        assert_eq!(bg.prim_type(), PrimType::RoundedRect);
        assert_eq!(bg.local_pos, [capsule_rect.origin.x, capsule_rect.origin.y]);
        assert_eq!(bg.size, [capsule_rect.size.x, capsule_rect.size.y]);
        assert_eq!(bg.radii(), [16.0; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(primary.tokens().fill.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(primary.tokens().border.raw())
        );
        assert_eq!(bg.border_width(), BUTTON_BORDER);
        assert_eq!(bg.shadow_blur(), 8.0);

        // 无边框变体（Subtle / Icon）自动归零有效描边宽度，且跨 24 态图元数恒定。
        for variant in [ButtonVariant::Subtle, ButtonVariant::Icon] {
            let borderless = ButtonDesc::new(capsule_rect, "More").with_variant(variant);
            let b_out = emit_button(2, &borderless, ControlState::default(), &mut []);
            assert_eq!(b_out.primitives.len(), 1);
            assert_eq!(
                b_out.primitives[0].border_token_or_tex,
                u32::from(Token::NONE.raw())
            );
            assert_eq!(b_out.primitives[0].border_width(), 0.0);
        }
    }

    #[test]
    fn loading_button_centers_indicator_and_label_without_overlap() {
        let btn_rect = Rect::new(20.0, 10.0, 200.0, 36.0);
        let loading_btn = ButtonDesc::new(btn_rect, "Testing").with_loading(true);
        let label_w = 50.0;
        let mut glyphs = vec![GlyphQuad {
            rect: Rect::new(0.0, 0.0, label_w, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }];
        let out = emit_button(1, &loading_btn, ControlState::default(), &mut glyphs);
        let arcs: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Arc)
            .collect();
        assert_eq!(arcs.len(), 2);

        let content_w = BUTTON_LOADING_SIZE + BUTTON_CONTENT_GAP + label_w;
        let expected_start = btn_rect.center().x - content_w * 0.5;
        let expected_cx = expected_start + BUTTON_LOADING_SIZE * 0.5;
        let expected_cy = btn_rect.center().y;
        for arc in &arcs {
            let cx = arc.local_pos[0] + arc.size[0] * 0.5;
            let cy = arc.local_pos[1] + arc.size[1] * 0.5;
            assert!((cx - expected_cx).abs() < 1e-3);
            assert!((cy - expected_cy).abs() < 1e-3);
        }
        let spinner_right = expected_start + BUTTON_LOADING_SIZE;
        let label_left = glyphs[0].rect.origin.x;
        let label_right = glyphs[0].rect.max().x;
        assert!(
            spinner_right + BUTTON_CONTENT_GAP <= label_left + 1e-3,
            "spinner right ({spinner_right}) + gap must not overlap label left ({label_left})"
        );
        assert!(expected_start >= btn_rect.origin.x);
        assert!(label_right <= btn_rect.max().x);
        assert!(
            ((expected_start + label_right) * 0.5 - btn_rect.center().x).abs() < 1e-3,
            "spinner + gap + label group must be centered in button rect"
        );
        // No-label loading_rect() matches button center.
        let solo_rect = loading_btn.loading_rect();
        assert!((solo_rect.center().x - btn_rect.center().x).abs() < 1e-3);
        assert!((solo_rect.center().y - btn_rect.center().y).abs() < 1e-3);
    }

    #[test]
    fn loading_button_left_align_anchors_indicator_at_effective_inset_without_overlap() {
        let btn_rect = Rect::new(20.0, 10.0, 200.0, 36.0);
        let label_w = 50.0;
        let cases = [
            (
                ButtonDesc::new(btn_rect, "Testing")
                    .left_align()
                    .with_label_inset(14.0)
                    .with_loading(true),
                14.0,
            ),
            (
                ButtonDesc::new(btn_rect, "Testing")
                    .left_align()
                    .with_label_inset(4.0)
                    .with_selection_indicator(true)
                    .with_loading(true),
                crate::selection_indicator::SELECTION_INDICATOR_MIN_TEXT_INSET,
            ),
        ];

        for (loading_btn, expected_inset) in cases {
            let mut glyphs = vec![GlyphQuad {
                rect: Rect::new(0.0, 0.0, label_w, 14.0),
                uv: [0.0, 0.0, 1.0, 1.0],
                layer: 0,
                color: false,
                msdf: false,
                phase: 0,
            }];
            let expected_rect = loading_btn.loading_rect();
            assert!((expected_rect.origin.x - (btn_rect.origin.x + expected_inset)).abs() < 1e-3);

            let out = emit_button(1, &loading_btn, ControlState::default(), &mut glyphs);
            let arcs: Vec<_> = out
                .primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Arc)
                .collect();
            assert_eq!(arcs.len(), 2);
            for arc in &arcs {
                let cx = arc.local_pos[0] + arc.size[0] * 0.5;
                let cy = arc.local_pos[1] + arc.size[1] * 0.5;
                assert!((cx - expected_rect.center().x).abs() < 1e-3);
                assert!((cy - expected_rect.center().y).abs() < 1e-3);
            }
            let expected_label_x = expected_rect.max().x + BUTTON_CONTENT_GAP;
            assert!(
                (glyphs[0].rect.origin.x - expected_label_x).abs() < 1e-3,
                "label left ({}) must follow spinner + gap ({expected_label_x})",
                glyphs[0].rect.origin.x
            );
            assert!(glyphs[0].rect.max().x <= btn_rect.max().x);
        }
    }

    #[test]
    fn loading_button_intrinsic_size_has_zero_layout_shift() {
        use crate::ergonomics::{TextCtx, UiWidget};
        use unbound_text::{GlyphCache, TextEngine};

        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        // 1. 无图标按钮默认零抖动
        let idle_btn = ButtonDesc::label("Probe").size(ButtonSize::Sm);
        let loading_btn = ButtonDesc::label("Probe")
            .size(ButtonSize::Sm)
            .with_loading(true);
        let idle_w = idle_btn.intrinsic_size(&mut text_ctx).x;
        let loading_w = loading_btn.intrinsic_size(&mut text_ctx).x;
        assert!(
            (loading_w - idle_w).abs() < 1e-3,
            "icon-less loading intrinsic width ({loading_w}) must equal idle ({idle_w})"
        );

        // 2. 带图标按钮：spinner 原地替换图标，零抖动
        let idle_icon_btn = ButtonDesc::label("Probe")
            .size(ButtonSize::Sm)
            .shell_icon(FluentIcon::Refresh);
        let loading_icon_btn = ButtonDesc::label("Probe")
            .size(ButtonSize::Sm)
            .shell_icon(FluentIcon::Refresh)
            .with_loading(true);
        let idle_icon_w = idle_icon_btn.intrinsic_size(&mut text_ctx).x;
        let loading_icon_w = loading_icon_btn.intrinsic_size(&mut text_ctx).x;
        assert!(
            (loading_icon_w - idle_icon_w).abs() < 1e-3,
            "icon loading intrinsic width ({loading_icon_w}) must equal idle ({idle_icon_w})"
        );

        // 3. 无图标按钮显式开启 reserve_loading_slot：空闲态预留槽位，零抖动
        let idle_reserved = ButtonDesc::label("Probe")
            .size(ButtonSize::Sm)
            .reserve_loading_slot(true);
        let loading_reserved = ButtonDesc::label("Probe")
            .size(ButtonSize::Sm)
            .reserve_loading_slot(true)
            .with_loading(true);
        let idle_reserved_w = idle_reserved.intrinsic_size(&mut text_ctx).x;
        let loading_reserved_w = loading_reserved.intrinsic_size(&mut text_ctx).x;
        assert!(
            (loading_reserved_w - idle_reserved_w).abs() < 1e-3,
            "reserved loading intrinsic width ({loading_reserved_w}) must equal idle ({idle_reserved_w})"
        );
        assert!(
            (idle_reserved_w - (idle_w + BUTTON_LOADING_SIZE + BUTTON_CONTENT_GAP)).abs() < 1e-3,
            "reserve_loading_slot must reserve spinner + gap in idle state"
        );

        // 4. 带图标加载态 spinner 与文字间距 >= BUTTON_CONTENT_GAP (8.0px) 且无重叠
        let btn_rect = Rect::new(0.0, 0.0, loading_icon_w, ButtonSize::Sm.height());
        let icon_loading = ButtonDesc::new(btn_rect, "Probe")
            .size(ButtonSize::Sm)
            .shell_icon(FluentIcon::Refresh)
            .with_loading(true);
        let mut glyphs = vec![GlyphQuad {
            rect: Rect::new(0.0, 0.0, 36.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }];
        let out = emit_button(1, &icon_loading, ControlState::default(), &mut glyphs);
        let arcs: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Arc)
            .collect();
        assert_eq!(arcs.len(), 2);
        let spinner_right = arcs[0].local_pos[0] + arcs[0].size[0];
        let label_left = glyphs[0].rect.origin.x;
        assert!(
            label_left - spinner_right >= BUTTON_CONTENT_GAP - 1e-3,
            "icon loading spinner right ({spinner_right}) and label left ({label_left}) must be separated by >= {BUTTON_CONTENT_GAP}px"
        );
    }

    #[test]
    fn iconless_loading_button_centers_spinner_and_hides_label_when_narrow() {
        let btn_rect = Rect::new(10.0, 10.0, 60.0, 28.0);
        let loading_btn = ButtonDesc::new(btn_rect, "Probe")
            .size(ButtonSize::Sm)
            .with_loading(true);
        let mut glyphs = vec![GlyphQuad {
            rect: Rect::new(0.0, 0.0, 40.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }];
        let out = emit_button(1, &loading_btn, ControlState::default(), &mut glyphs);
        let glyph_prims = out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .count();
        assert_eq!(
            glyph_prims, 0,
            "label must be hidden when narrow icon-less button loads"
        );
        let arcs: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Arc)
            .collect();
        assert_eq!(arcs.len(), 2);
        let cx = arcs[0].local_pos[0] + arcs[0].size[0] * 0.5;
        let cy = arcs[0].local_pos[1] + arcs[0].size[1] * 0.5;
        assert!((cx - btn_rect.center().x).abs() < 1e-3);
        assert!((cy - btn_rect.center().y).abs() < 1e-3);
    }

    #[test]
    fn loading_button_keeps_content_gap_between_spinner_and_label() {
        // 宽按钮（无前置图标）进入加载态时，即便未显式设置 centre_label，Spinner 与文字也必须保持 BUTTON_CONTENT_GAP 间距。
        let btn_rect = Rect::new(0.0, 0.0, 180.0, 40.0);
        let mut loading_btn = ButtonDesc::new(btn_rect, "Running...")
            .with_size(ButtonSize::Lg)
            .with_loading(true);
        loading_btn.centre_label = false;

        let mut glyphs = vec![GlyphQuad {
            rect: Rect::new(60.0, 12.0, 60.0, 16.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }];
        let out = emit_button(1, &loading_btn, ControlState::default(), &mut glyphs);
        let arc = out
            .primitives
            .iter()
            .find(|p| p.prim_type() == PrimType::Arc)
            .expect("loading spinner arc must be emitted");
        let glyph = out
            .primitives
            .iter()
            .find(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .expect("label glyph must be emitted on wide loading button");
        let spinner_center_x = arc.local_pos[0] + arc.size[0] * 0.5;
        let spinner_visual_right = spinner_center_x + BUTTON_LOADING_SIZE * 0.5;
        let label_left = glyph.local_pos[0];
        let gap = label_left - spinner_visual_right;
        assert!(
            (gap - BUTTON_CONTENT_GAP).abs() < 0.5,
            "spinner visual right ({spinner_visual_right}) and label left ({label_left}) must keep BUTTON_CONTENT_GAP ({BUTTON_CONTENT_GAP}), got {gap}"
        );
    }
}
