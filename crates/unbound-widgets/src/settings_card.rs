//! Win11 Community Toolkit 风格设置卡片（`SettingsCard`）与显式图标槽位策略。
//!
//! 复刻 Windows 11 24H2 实测 `SettingsCard` 的标准几何度量、显式图标槽位与交互状态：
//! - **显式图标槽位策略（[`SettingsIconSlot`] / [`SettingsCardIconPolicy`]）**：
//!   - [`SettingsIconSlot::Standard`]：L3 单色 Fluent 线框图标（`24×20px` 槽位于 `dx = 17px`，`18px` 间隙 → 正文 `dx = 59px`）；
//!   - [`SettingsIconSlot::StatusBadge`]：L2 单色底图（`20px`）+ 右下角 `12×12px` 语义彩色状态徽章 → 正文 `dx = 59px`；
//!   - [`SettingsIconSlot::ExplicitlyIconless`]：L4 显式无图标纯文本卡片 → 正文直接左对齐 `dx = 17px`（绝不留隐式空白占位）；
//! - 中间垂直堆叠的标题（14px `Body`）与副标题描述（12px `Caption`）；
//! - 右侧双基线对齐：无尾随箭头的独立控件距卡右 `17px`；带尾随箭头（`32×32px`）的复合卡内联控件左移 `28px` 至距卡右 `45px`（保留 `4px` 安全间隙，无垂直分割线）；
//! - 严格遵循 Win11 `ControlCornerRadius = 4.0`、最小高度 `69px`（含开关行 `70px`）与悬停物理 `0×0px` 零扩缩。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, KeyName};
use unbound_math::color::linear_to_srgb;
use unbound_math::{Color, Rect, Vec2};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;
use unbound_theme::typography::geometry as theme_geo;

use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{glyphs as emit_glyphs, surface, surface_colored};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::shell::{WidgetIcon, icon_motion_action, push_widget_icon_command};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, IconDrawCommand, PointerPhase, WidgetOutput};

/// 对齐 WinUI `ControlCornerRadius` 的卡片圆角半径（`4px`）。
pub const SETTINGS_CARD_RADIUS: f32 = unbound_theme::CornerRole::Card.base_radius();
/// 水平内边距（不含 `1px` 描边为 `16px`，外框起算 `dx = 17px`）。
pub const SETTINGS_CARD_PADDING_X: f32 = theme_geo::SETTINGS_ROW_ICON_INSET;
/// 垂直内边距（上下各 `12px`）。
pub const SETTINGS_CARD_PADDING_Y: f32 = 12.0;
/// 标准设置卡片最小高度（Phase 1 实测 **`69px`**）。
pub const SETTINGS_CARD_MIN_HEIGHT: f32 = theme_geo::SETTINGS_CARD_MIN_HEIGHT;
/// 含 `ToggleSwitch` 的设置卡片最小高度（Phase 1 实测 **`70px`**）。
pub const SETTINGS_CARD_TOGGLE_MIN_HEIGHT: f32 = theme_geo::SETTINGS_CARD_TOGGLE_MIN_HEIGHT;
/// 紧凑单行模式最小高度（`56px`）。
pub const SETTINGS_CARD_COMPACT_HEIGHT: f32 = 56.0;
/// 默认标准宽度（`360px`）。
pub const SETTINGS_CARD_DEFAULT_WIDTH: f32 = 360.0;
/// 左侧图标槽宽度（Phase 1 实测 `24×20px`）。
pub const SETTINGS_CARD_ICON_SLOT_WIDTH: f32 = theme_geo::SETTINGS_ROW_ICON_SLOT_WIDTH;
/// 左侧图标槽高度（Phase 1 实测 `24×20px`）。
pub const SETTINGS_CARD_ICON_SLOT_HEIGHT: f32 = theme_geo::SETTINGS_ROW_ICON_SLOT_HEIGHT;
/// 左侧图标光学边长（`20px`）。
pub const SETTINGS_CARD_ICON_SIZE: f32 = theme_geo::SETTINGS_ROW_ICON_SIZE;
/// 左侧图标槽与标题区域之间的水平间距（Phase 1 实测 `18px`）。
pub const SETTINGS_CARD_ICON_GAP: f32 = theme_geo::SETTINGS_ROW_ICON_GAP;
/// 带图标行文案相对卡片外框左边缘的缩进（`17 + 24 + 18 = 59px`）。
pub const SETTINGS_CARD_TEXT_INSET: f32 = theme_geo::SETTINGS_ROW_TEXT_INSET;
/// 无图标行文案相对卡片外框左边缘的缩进（`17px`）。
pub const SETTINGS_CARD_ICONLESS_TEXT_INSET: f32 = theme_geo::SETTINGS_ICONLESS_TEXT_INSET;
/// L2 语义状态徽章直径（`12×12px`）。
pub const SETTINGS_CARD_STATUS_BADGE_SIZE: f32 = 12.0;
/// 右侧导航/展开箭头热区尺寸（Phase 1 实测 `32×32px`）。
pub const SETTINGS_CARD_CHEVRON_BUTTON_SIZE: f32 = theme_geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE;
/// 右侧导航箭头光学字形尺寸（`14×14px`）。
pub const SETTINGS_CARD_CHEVRON_SIZE: f32 = 14.0;
/// 右侧内联控件与 `32×32px` 箭头热区之间的安全间隙（Phase 1 实测 `4px`，无垂直分割线）。
pub const SETTINGS_CARD_ACTION_GAP: f32 = theme_geo::SETTINGS_TRAILING_CHEVRON_GAP;
/// 右侧独立控件基线距卡外框右缘距离（`17px`）。
pub const SETTINGS_CARD_TRAILING_INSET: f32 = theme_geo::SETTINGS_TRAILING_INSET;
/// 带尾随箭头复合卡内联控件距卡外框右缘距离（`45px`，较独立基线左移 `28px`）。
pub const SETTINGS_CARD_TRAILING_EXPANDER_INSET: f32 = theme_geo::SETTINGS_TRAILING_EXPANDER_INSET;
/// 标题字体大小（WinUI `BodyTextBlockStyle` = `14px`）。
pub const SETTINGS_CARD_HEADER_FONT_SIZE: f32 = 14.0;
/// 描述字体大小（WinUI `CaptionTextBlockStyle` = `12px`）。
pub const SETTINGS_CARD_DESCRIPTION_FONT_SIZE: f32 = 12.0;

/// Win11 L2 正常状态徽章颜色（`#128B44`）。
pub const SETTINGS_STATUS_BADGE_OK_RGB: [u8; 3] = [0x12, 0x8B, 0x44];
/// Win11 L2 警告状态徽章颜色（`#FDC214`）。
pub const SETTINGS_STATUS_BADGE_WARNING_RGB: [u8; 3] = [0xFD, 0xC2, 0x14];
/// Win11 L2 错误状态徽章颜色（`#D82429`）。
pub const SETTINGS_STATUS_BADGE_ERROR_RGB: [u8; 3] = [0xD8, 0x24, 0x29];

/// 设置卡片与折叠展开卡头的显式图标槽位策略（对齐 Win11 设置四层图标边界）。
///
/// 彻底消除隐式无图标占位与旧版恒定 `56px` 左缩进：
/// - [`Self::Standard`]（L3 默认单色线框 / 常规 `WidgetIcon`）：图标槽位于 `dx = 17px`（`24×20px`），正文左缩进 `59px`；
/// - [`Self::StatusBadge`]（L2 单色底图 + 右下角 `12×12px` 语义彩色状态徽章）：正文左缩进 `59px`；
/// - [`Self::ExplicitlyIconless`]（L4 显式无图标纯文本卡片）：取消前置槽位，正文直接左对齐 `17px`。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SettingsIconSlot {
    /// L3 默认层级：单色 Fluent 线框图标或通用 [`WidgetIcon`]。
    Standard(WidgetIcon),
    /// 连续动画矢量图标槽（例如更新检查中的 `AnimatedIconPreset::RefreshSpin`）。
    Animated(AnimatedIconSource),
    /// L2 监测/安全层级：单色底图 + 右下角彩色语义状态徽章（可内嵌居中状态字形）。
    StatusBadge {
        /// 单色底图图标。
        base: WidgetIcon,
        /// 状态徽章底圆颜色（线性 RGBA [`Color`]，如 [`Self::status_ok`] / [`Self::status_warning`] / [`Self::status_error`]）。
        badge_color: Color,
        /// 徽章圆圈内部居中的状态字形（如 `FluentIcon::Check` / `Warning` / `Close`）。
        badge_icon: Option<WidgetIcon>,
        /// 徽章内部字形颜色（绿/红徽章默认纯白 `#FFFFFF`，黄/橙徽章默认深色 `#1A1A1A`）。
        badge_ink: Color,
    },
    /// L4 显式声明无图标（纯文本卡片，正文左缩进 `17px`）。
    #[default]
    ExplicitlyIconless,
}

/// [`SettingsIconSlot`] 的语义别名（显式图标槽位策略枚举）。
pub type SettingsCardIconPolicy = SettingsIconSlot;

impl SettingsIconSlot {
    /// 构造 L3 标准单色图标槽位。
    #[must_use]
    pub fn standard(icon: impl Into<WidgetIcon>) -> Self {
        let widget_icon = icon.into();
        if matches!(widget_icon, WidgetIcon::None) {
            Self::ExplicitlyIconless
        } else {
            Self::Standard(widget_icon)
        }
    }

    /// 构造 L3 标准内置 [`FluentIcon`] 槽位。
    #[must_use]
    pub const fn fluent(icon: FluentIcon) -> Self {
        Self::Standard(WidgetIcon::fluent(icon))
    }

    /// 构造连续动画矢量图标槽位（零图集抖动，遵守 `reduced_motion`）。
    #[must_use]
    pub const fn animated(source: AnimatedIconSource) -> Self {
        Self::Animated(source)
    }

    /// 构造连续旋转加载圈槽位（复用 `AnimatedIconPreset::Spinner`，遵循 `reduced_motion`）。
    #[must_use]
    pub const fn spinner() -> Self {
        Self::Animated(AnimatedIconSource {
            preset: AnimatedIconPreset::Spinner,
            progress: 0.0,
            reduced_motion: false,
        })
    }

    /// 构造 L2 单色底图 + 自定义语义颜色徽章槽位（默认无内嵌字形）。
    #[must_use]
    pub fn status_badge(base: impl Into<WidgetIcon>, badge_color: Color) -> Self {
        Self::StatusBadge {
            base: base.into(),
            badge_color,
            badge_icon: None,
            badge_ink: Color::WHITE,
        }
    }

    /// 构造 L2 单色底图 + 带居中状态字形的语义颜色徽章槽位。
    #[must_use]
    pub fn status_badge_with_icon(
        base: impl Into<WidgetIcon>,
        badge_color: Color,
        badge_icon: impl Into<WidgetIcon>,
        badge_ink: Color,
    ) -> Self {
        let glyph = badge_icon.into();
        Self::StatusBadge {
            base: base.into(),
            badge_color,
            badge_icon: if matches!(glyph, WidgetIcon::None) {
                None
            } else {
                Some(glyph)
            },
            badge_ink,
        }
    }

    /// 构造 L2 正常状态徽章图标（`#128B44` 绿底 + 白色 `FluentIcon::Check`）。
    #[must_use]
    pub fn status_ok(base: impl Into<WidgetIcon>) -> Self {
        let [r, g, b] = SETTINGS_STATUS_BADGE_OK_RGB;
        Self::status_badge_with_icon(
            base,
            Color::from_srgb8(r, g, b, 0xFF),
            WidgetIcon::fluent(FluentIcon::Check),
            Color::WHITE,
        )
    }

    /// 构造 L2 建议操作/警告状态徽章图标（`#FDC214` 琥珀底 + 深色高对比 `FluentIcon::Warning`）。
    #[must_use]
    pub fn status_warning(base: impl Into<WidgetIcon>) -> Self {
        let [r, g, b] = SETTINGS_STATUS_BADGE_WARNING_RGB;
        Self::status_badge_with_icon(
            base,
            Color::from_srgb8(r, g, b, 0xFF),
            WidgetIcon::fluent(FluentIcon::Warning),
            Color::from_srgb8(0x1A, 0x1A, 0x1A, 0xFF),
        )
    }

    /// 构造 L2 错误/异常状态徽章图标（`#D82429` 红底 + 白色 `FluentIcon::Close`）。
    #[must_use]
    pub fn status_error(base: impl Into<WidgetIcon>) -> Self {
        let [r, g, b] = SETTINGS_STATUS_BADGE_ERROR_RGB;
        Self::status_badge_with_icon(
            base,
            Color::from_srgb8(r, g, b, 0xFF),
            WidgetIcon::fluent(FluentIcon::Close),
            Color::WHITE,
        )
    }

    /// 显式声明无图标（L4 纯文本，正文左对齐 `17px`）。
    #[must_use]
    pub const fn iconless() -> Self {
        Self::ExplicitlyIconless
    }

    /// 是否占据前置图标槽位（`false` 仅当 [`Self::ExplicitlyIconless`] 或内部图标为 [`WidgetIcon::None`]）。
    #[must_use]
    pub fn has_icon(&self) -> bool {
        match self {
            Self::Standard(icon) => !matches!(icon, WidgetIcon::None),
            Self::Animated(_) => true,
            Self::StatusBadge { base, .. } => !matches!(base, WidgetIcon::None),
            Self::ExplicitlyIconless => false,
        }
    }

    /// 返回当前图标策略对应的正文左缩进像素（带图标 `59.0`，显式无图标 `17.0`）。
    #[must_use]
    pub fn text_inset_x(&self) -> f32 {
        if self.has_icon() {
            SETTINGS_CARD_TEXT_INSET
        } else {
            SETTINGS_CARD_ICONLESS_TEXT_INSET
        }
    }
}

impl From<FluentIcon> for SettingsIconSlot {
    fn from(icon: FluentIcon) -> Self {
        Self::fluent(icon)
    }
}

impl From<WidgetIcon> for SettingsIconSlot {
    fn from(icon: WidgetIcon) -> Self {
        Self::standard(icon)
    }
}

/// 将线性 [`Color`] 编码为 sRGB RGBA8（供 `PrimFlags::DIRECT_RGBA_FILL` 使用）。
#[inline]
fn linear_color_to_srgb8(color: Color) -> [u8; 4] {
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_u8(linear_to_srgb(color.r)),
        to_u8(linear_to_srgb(color.g)),
        to_u8(linear_to_srgb(color.b)),
        to_u8(color.a),
    ]
}

/// 将 [`SettingsIconSlot`] 发射至图标指令队列与图元队列（供 `SettingsCard`、`SettingsExpander` 与声明式行复用）。
pub(crate) fn emit_settings_icon_slot(
    slot: &SettingsIconSlot,
    icon_rect: Rect,
    ink: Token,
    disabled: bool,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    icons: &mut Vec<IconDrawCommand>,
) {
    let min_side = icon_rect.width().min(icon_rect.height());
    let (optical_size, badge_size) = if min_side > 28.0 {
        // Hero 大图标槽（如 96×96px 更新状态图标）：主图标 75%（72px）+ 右下角 0.35 倍（上限 34px）状态徽章。
        ((min_side * 0.75).round(), (min_side * 0.35).clamp(14.0, 34.0))
    } else if (min_side - 24.0).abs() <= 0.5 && (icon_rect.width() - icon_rect.height()).abs() <= 0.5 {
        // 列表项 24×24px 图标槽。
        (24.0, SETTINGS_CARD_STATUS_BADGE_SIZE)
    } else {
        (
            min_side.clamp(12.0, SETTINGS_CARD_ICON_SIZE),
            SETTINGS_CARD_STATUS_BADGE_SIZE,
        )
    };
    match slot {
        SettingsIconSlot::Standard(icon) => {
            push_widget_icon_command(icon, icon_rect, optical_size, ink, disabled, z, icons);
        }
        SettingsIconSlot::Animated(anim) => {
            push_widget_icon_command(
                &WidgetIcon::Source(IconSource::Animated(*anim)),
                icon_rect,
                optical_size,
                ink,
                disabled,
                z,
                icons,
            );
        }
        SettingsIconSlot::StatusBadge {
            base,
            badge_color,
            badge_icon,
            badge_ink,
        } => {
            push_widget_icon_command(base, icon_rect, optical_size, ink, disabled, z, icons);
            let badge_rect = if min_side > 28.0 {
                Rect::new(
                    icon_rect.max().x - badge_size,
                    icon_rect.max().y - badge_size,
                    badge_size,
                    badge_size,
                )
            } else {
                Rect::new(
                    icon_rect.max().x - badge_size * 0.75,
                    icon_rect.max().y - badge_size * 0.75,
                    badge_size,
                    badge_size,
                )
            };
            primitives.push(surface_colored(
                badge_rect,
                badge_size * 0.5,
                SpanColor::Rgba(linear_color_to_srgb8(*badge_color)),
                z + 1,
            ));
            if let Some(WidgetIcon::Source(glyph_src)) = badge_icon {
                let glyph_size = (badge_size * 0.54).round().max(6.0);
                let opts = IconRenderOptions::new(ink)
                    .with_size(glyph_size)
                    .with_disabled(disabled)
                    .with_z(z + 2);
                icons.push(
                    IconDrawCommand::centered(glyph_src.clone(), badge_rect, glyph_size, opts)
                        .with_direct_color(*badge_ink),
                );
            }
        }
        SettingsIconSlot::ExplicitlyIconless => {}
    }
}

/// 供声明式布局挂载的 `24×20px` 显式图标槽位控件描述符（支持标准图标与 L2 语义状态徽章）。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsIconSlotWidget {
    /// 显式图标槽位策略。
    pub slot: SettingsIconSlot,
    /// 前景色令牌（默认 `Token::TEXT_PRIMARY`）。
    pub ink: Token,
    /// 基础绘制顺序键。
    pub z: u16,
    /// 可选自定义槽位尺寸（`None` 时采用标准 `24×20px` 槽位）。
    pub slot_size: Option<Vec2>,
}

impl SettingsIconSlotWidget {
    /// 创建 `24×20px` 显式图标槽位描述符。
    #[must_use]
    pub fn new(slot: SettingsIconSlot) -> Self {
        Self {
            slot,
            ink: Token::TEXT_PRIMARY,
            z: 702,
            slot_size: None,
        }
    }

    /// 设置图标前景色令牌。
    #[must_use]
    pub const fn with_ink(mut self, ink: Token) -> Self {
        self.ink = ink;
        self
    }

    /// 设置绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 覆盖槽位固有尺寸（如 `96×96px` Hero 大图标或 `24×24px` 列表项图标）。
    #[must_use]
    pub const fn with_slot_size(mut self, size: Vec2) -> Self {
        self.slot_size = Some(size);
        self
    }
}

impl UiWidget for SettingsIconSlotWidget {
    type State = crate::AnimatedIconState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        self.slot_size.unwrap_or_else(|| {
            Vec2::new(
                SETTINGS_CARD_ICON_SLOT_WIDTH,
                SETTINGS_CARD_ICON_SLOT_HEIGHT,
            )
        })
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
    ) -> crate::ergonomics::WidgetTickOutcome {
        if let SettingsIconSlot::Animated(src) = self.slot
            && src.preset.is_continuous()
            && !src.reduced_motion
        {
            return state.tick(dt, policy);
        }
        crate::ergonomics::WidgetTickOutcome::IDLE
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        matches!(
            self.slot,
            SettingsIconSlot::Animated(src) if src.preset.is_continuous() && !src.reduced_motion
        )
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut primitives = Vec::with_capacity(2);
        let mut icons = Vec::with_capacity(1);
        let ink = if control.disabled {
            Token::TEXT_DISABLED
        } else {
            self.ink
        };
        let resolved_slot = match &self.slot {
            SettingsIconSlot::Animated(src) if src.preset.is_continuous() && !src.reduced_motion => {
                let mut updated = *src;
                updated.progress = (updated.progress + state.phase()).rem_euclid(1.0);
                SettingsIconSlot::Animated(updated)
            }
            other => other.clone(),
        };
        emit_settings_icon_slot(
            &resolved_slot,
            rect,
            ink,
            control.disabled,
            self.z,
            &mut primitives,
            &mut icons,
        );
        WidgetOutput {
            primitives,
            icons,
            ..Default::default()
        }
    }
}

/// [`SettingsCardDesc`] 的交互状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsCardState {
    /// 整行可点击模式下累计触发次数。
    pub click_count: u64,
}

impl SettingsCardState {
    /// 创建初始设置卡片状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 触发一次整行点击，返回递增后的计数。
    pub fn activate(&mut self) -> u64 {
        self.click_count = self.click_count.wrapping_add(1);
        self.click_count
    }

    /// 处理键盘按键：在可点击状态下响应 `Enter` 与 `Space`。
    pub fn handle_key(&mut self, key: KeyName, is_click_enabled: bool, disabled: bool) -> bool {
        if disabled || !is_click_enabled {
            return false;
        }
        match key {
            // shortcut-gate: allow: 兼容旧版直接按键调用，UiWidget::reduce 已走 ActivationPolicy::Button
            KeyName::Named("Enter") | KeyName::Char(' ') => {
                self.activate();
                true
            }
            _ => false,
        }
    }
}

/// Win11 Community Toolkit 风格 [`SettingsCard`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsCardDesc {
    /// 卡片外框矩形。
    pub rect: Rect,
    /// 主标题文本。
    pub header: String,
    /// 副标题描述文本（为空时按单行居中排版）。
    pub description: String,
    /// 左侧图标槽旧版兼容字段（优先以 [`Self::icon_slot`] 为准；若 `icon_slot` 为 `ExplicitlyIconless` 且本字段为 `Some`，兼容映射为 `Standard`）。
    pub icon: Option<FluentIcon>,
    /// 左侧显式图标槽位策略（[`SettingsIconSlot`] / [`SettingsCardIconPolicy`]）。
    pub icon_slot: SettingsIconSlot,
    /// 右侧内容槽辅助文本（如当前值、状态标签或快捷提示）。
    pub action_label: String,
    /// 右侧为外部子控件（如徽标或操作按钮）预留的逻辑像素宽度。
    pub trailing_width: f32,
    /// 是否启用整行可点击导航态（启用时悬停/按下变色并支持整行点击）。
    pub is_click_enabled: bool,
    /// 可点击模式下是否显示右侧导航箭头。
    pub is_action_icon_visible: bool,
    /// 卡片圆角半径（默认 `ControlCornerRadius = 4.0`）。
    pub corner_radius: f32,
    /// 四周内边距 `[left, top, right, bottom]`。
    pub padding: [f32; 4],
    /// 是否禁用卡片交互。
    pub disabled: bool,
    /// 基础绘制顺序键。
    pub z: u16,
    /// 可选局部表面材质覆写逃生舱（ADR-0085）。
    pub surface_override: Option<SurfaceOverride>,
}

impl SettingsCardDesc {
    /// 创建设置卡片描述符。
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            description: String::new(),
            icon: None,
            icon_slot: SettingsIconSlot::ExplicitlyIconless,
            action_label: String::new(),
            trailing_width: 0.0,
            is_click_enabled: false,
            is_action_icon_visible: true,
            corner_radius: SETTINGS_CARD_RADIUS,
            padding: [
                SETTINGS_CARD_PADDING_X,
                SETTINGS_CARD_PADDING_Y,
                SETTINGS_CARD_PADDING_X,
                SETTINGS_CARD_PADDING_Y,
            ],
            disabled: false,
            z: 700,
            surface_override: None,
        }
    }

    /// 使用标准默认矩形便捷构造带标题的设置卡片。
    #[must_use]
    pub fn labeled(header: impl Into<String>) -> Self {
        Self::new(
            Rect::new(
                0.0,
                0.0,
                SETTINGS_CARD_DEFAULT_WIDTH,
                SETTINGS_CARD_MIN_HEIGHT,
            ),
            header,
        )
    }

    /// 设置副标题描述文本。
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// 设置左侧图标槽图标（等价于 `SettingsIconSlot::fluent(icon)`）。
    #[must_use]
    pub fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self.icon_slot = SettingsIconSlot::fluent(icon);
        self
    }

    /// 设置左侧显式图标槽位策略（[`SettingsIconSlot`]）。
    #[must_use]
    pub fn with_icon_slot(mut self, slot: SettingsIconSlot) -> Self {
        self.icon = None;
        self.icon_slot = slot;
        self
    }

    /// [`Self::with_icon_slot`] 的语义别名（显式图标策略）。
    #[must_use]
    pub fn with_icon_policy(self, policy: SettingsCardIconPolicy) -> Self {
        self.with_icon_slot(policy)
    }

    /// 解析当前生效的显式图标槽位策略（兼容直接修改旧版 `icon` 字段的调用方）。
    #[must_use]
    pub fn effective_icon_slot(&self) -> SettingsIconSlot {
        if self.icon_slot.has_icon() {
            self.icon_slot.clone()
        } else if let Some(icon) = self.icon {
            SettingsIconSlot::fluent(icon)
        } else {
            SettingsIconSlot::ExplicitlyIconless
        }
    }

    /// 设置右侧内容槽辅助文本。
    #[must_use]
    pub fn with_action_label(mut self, action_label: impl Into<String>) -> Self {
        self.action_label = action_label.into();
        self
    }

    /// 预留右侧子控件区域宽度，防止标题与描述文本与右侧叠加控件重叠。
    #[must_use]
    pub fn with_trailing_width(mut self, width: f32) -> Self {
        self.trailing_width = width.max(0.0);
        self
    }

    /// 返回右侧控件对齐右缘坐标：无箭头独立基线距右 `17px`，带尾随箭头左移 `28px` 至距右 `45px`。
    #[must_use]
    pub fn trailing_right_x(&self) -> f32 {
        let show_chevron = self.is_click_enabled && self.is_action_icon_visible;
        if show_chevron {
            self.rect.max().x - SETTINGS_CARD_TRAILING_EXPANDER_INSET
        } else {
            self.rect.max().x - self.padding[2]
        }
    }

    /// 返回右侧为外部子控件预留的逻辑矩形区域。
    #[must_use]
    pub fn trailing_rect(&self) -> Rect {
        let right = self.trailing_right_x();
        let max_w = (right - self.text_left_x()).max(0.0);
        let w = self.trailing_width.min(max_w);
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(right - w, top, w, h)
    }

    /// 启用或关闭整行可点击导航模式。
    #[must_use]
    pub fn click_enabled(mut self, enabled: bool) -> Self {
        self.is_click_enabled = enabled;
        self
    }

    /// 控制可点击模式下是否显示右侧导航箭头。
    #[must_use]
    pub fn action_icon_visible(mut self, visible: bool) -> Self {
        self.is_action_icon_visible = visible;
        self
    }

    /// 设置卡片圆角半径。
    #[must_use]
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius.max(0.0);
        self
    }

    /// 设置卡片四周内边距 `[left, top, right, bottom]`。
    #[must_use]
    pub fn with_padding(mut self, padding: [f32; 4]) -> Self {
        self.padding = padding;
        self
    }

    /// 设置禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 附加局部表面材质覆写逃生舱（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 卡片固有高度：有副标题时为 `69px`，无副标题时为 `56px`。
    #[must_use]
    pub fn intrinsic_height(&self) -> f32 {
        if self.description.is_empty() {
            SETTINGS_CARD_COMPACT_HEIGHT
        } else {
            SETTINGS_CARD_MIN_HEIGHT
        }
    }

    /// 左侧图标槽矩形（`24×20px`，起始于 `dx = 17px`，垂直居中）。
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let left = self.rect.origin.x + self.padding[0];
        let cy = self.rect.origin.y + self.rect.height() * 0.5;
        Rect::new(
            left,
            cy - SETTINGS_CARD_ICON_SLOT_HEIGHT * 0.5,
            SETTINGS_CARD_ICON_SLOT_WIDTH,
            SETTINGS_CARD_ICON_SLOT_HEIGHT,
        )
    }

    /// 右侧导航箭头热区矩形（`32×32px`，距外框右缘 `9px`，与左侧内联控件保持 `4px` 间隙）。
    #[must_use]
    pub fn chevron_rect(&self) -> Rect {
        let right = self.rect.max().x - 9.0;
        let cy = self.rect.origin.y + self.rect.height() * 0.5;
        Rect::new(
            right - SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
            cy - SETTINGS_CARD_CHEVRON_BUTTON_SIZE * 0.5,
            SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
            SETTINGS_CARD_CHEVRON_BUTTON_SIZE,
        )
    }

    /// 右侧内容槽可用矩形区域（位于双基线右缘左侧）。
    #[must_use]
    pub fn content_slot_rect(&self) -> Rect {
        let slot_right = self.trailing_right_x();
        let slot_w = (slot_right - self.text_area_rect().max().x).clamp(0.0, 160.0);
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(slot_right - slot_w, top, slot_w, h)
    }

    /// 文本区域左边界：带图标时 `dx = 59px`（`padding[0] + 24 + 18`），显式无图标时直接 `dx = 17px`（`padding[0]`）。
    #[must_use]
    pub fn text_left_x(&self) -> f32 {
        let base = self.rect.origin.x + self.padding[0];
        if self.effective_icon_slot().has_icon() {
            base + SETTINGS_CARD_ICON_SLOT_WIDTH + SETTINGS_CARD_ICON_GAP
        } else {
            base
        }
    }

    /// 主标题与副标题共同占用的文本矩形区域。
    #[must_use]
    pub fn text_area_rect(&self) -> Rect {
        let left = self.text_left_x();
        let mut right = self.trailing_right_x();
        if self.trailing_width > 0.0 {
            right -= self.trailing_width + 12.0;
        } else if !self.action_label.is_empty() {
            right -= 96.0;
        }
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(left, top, (right - left).max(0.0), h)
    }
}

/// 发射 `SettingsCard` 图元、命中区域与无障碍语义。
///
/// 在任何 [`ControlState`] 组合下保持图元数量恒定，确保局部修补不触发全量重建。
#[must_use]
pub fn emit_settings_card(
    node: u64,
    desc: &SettingsCardDesc,
    control: ControlState,
    header_glyphs: &[GlyphQuad],
    description_glyphs: &[GlyphQuad],
    action_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let disabled = control.disabled || desc.disabled;
    let rect = desc.rect;
    let z = desc.z;

    // Community Toolkit 的 SettingsCard 禁用态只衰减文字，卡片面与描边仍是
    // CardBackgroundFillColorDefault / CardStrokeColorDefault，不能换成通用禁用底板。
    // 悬停/按下态采用语义描边 Token：深色由 `#1D1D1D` 点亮为 `#303030`（顶边 `#353535`），
    // 浅色底边由 `#E5E5E5` 加深至 `#CCCCCC`，物理宽高变化严格为 `0×0px`。
    let (bg_token, border_token) = if desc.is_click_enabled && !disabled {
        match control.phase {
            PointerPhase::Idle => (Token::CARD_BG, Token::CARD_BORDER),
            PointerPhase::Hovered => (Token::CARD_BG_HOVER, Token::CARD_BORDER_HOVER),
            PointerPhase::Pressed => (Token::CARD_BG_PRESSED, Token::CARD_BORDER_HOVER),
        }
    } else {
        (Token::CARD_BG, Token::CARD_BORDER)
    };
    // 单表面所有权（ADR-0132）：外框已携带 1px `CARD_BORDER` / `CARD_BORDER_HOVER` 描边，
    // 顶/底边线保留 0 透明度占位图元以维持 24 态 `stable_shape` 图元数恒定，避免同像素双叠变黑。
    let hover_edge_opacity = 0.0;

    let mut primitives = Vec::with_capacity(
        16 + header_glyphs.len() + description_glyphs.len() + action_glyphs.len(),
    );
    let mut payloads =
        Vec::with_capacity(header_glyphs.len() + description_glyphs.len() + action_glyphs.len() + 8);
    let mut icons = Vec::with_capacity(2);

    // 1. 卡片背景与 1px Win11 边框（统一经 SurfaceChrome::card 解析，ADR-0085）
    let mut chrome = SurfaceChrome::card(rect, z)
        .with_node(node)
        .with_radius(desc.corner_radius)
        .with_border_width(1.0)
        .with_override_opt(desc.surface_override);
    if bg_token != Token::CARD_BG {
        chrome = chrome.with_fill_token(bg_token);
    }
    if border_token != Token::CARD_BORDER {
        chrome = chrome.with_border_token(border_token);
    }
    // 1b. 顶边与底边 0 透明度占位图元（不再绘制可见 1px 浮雕高光线）；
    // 始终发射以保持 24 态 `stable_shape` 图元数严格恒定。
    let edge_inset = desc.corner_radius.min(rect.width() * 0.5);
    let edge_w = (rect.width() - edge_inset * 2.0).max(0.0);
    let mut top_highlight = surface(
        Rect::new(rect.origin.x + edge_inset, rect.origin.y, edge_w, 1.0),
        0.0,
        Token::CARD_BORDER_HOVER_TOP,
        z + 1,
    );
    top_highlight.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.0);
    primitives.push(top_highlight);
    let mut bottom_accent = surface(
        Rect::new(
            rect.origin.x + edge_inset,
            rect.max().y - 1.0,
            edge_w,
            1.0,
        ),
        0.0,
        Token::CARD_BORDER_HOVER_BOTTOM,
        z + 1,
    );
    bottom_accent.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, hover_edge_opacity);
    primitives.push(bottom_accent);

    // 2. 左侧显式图标槽（L3 标准单色 / L2 单色+语义状态徽章 / L4 显式无图标）
    let icon_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let effective_slot = desc.effective_icon_slot();
    if effective_slot.has_icon() {
        emit_settings_icon_slot(
            &effective_slot,
            desc.icon_rect(),
            icon_ink,
            disabled,
            z + 1,
            &mut primitives,
            &mut icons,
        );
    }

    // 3. 右侧导航箭头（仅在可点击且显示操作图标时发射延迟图标指令）
    if desc.is_click_enabled && desc.is_action_icon_visible {
        let chevron_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        };
        let chevron_rect = desc.chevron_rect();
        let chevron_src = IconSource::fluent(FluentIcon::ChevronRight);
        icons.push(
            IconDrawCommand::centered(
                chevron_src.clone(),
                chevron_rect,
                SETTINGS_CARD_CHEVRON_SIZE,
                IconRenderOptions::new(chevron_ink)
                    .with_disabled(disabled)
                    .with_z(z + 1),
            )
            .with_motion_slot(icon_motion_action(
                1,
                &chevron_src,
                None,
                EnterDelayToken::Micro,
                disabled,
                false,
                IconMotionOverride::Default,
            )),
        );
    }

    // 4. 文本字形（主标题 + 副标题描述 + 右侧内容文本）
    let header_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let desc_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    if !header_glyphs.is_empty() {
        emit_glyphs(
            header_glyphs,
            header_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }
    if !description_glyphs.is_empty() {
        emit_glyphs(
            description_glyphs,
            desc_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }
    if !action_glyphs.is_empty() {
        // 右侧值在社区模板里是主文本色，不随副标题走次级文本画笔。
        let action_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(
            action_glyphs,
            action_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    // 5. 声明式键盘焦点视觉（由统一 Focus Adorner Pass 在顶层绘制双层焦点框）。
    let focus_visual = (control.focus_visible && !disabled && desc.is_click_enabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.corner_radius));

    let hit = (!disabled && desc.is_click_enabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z + 1), rect)
            .with_cursor(CursorKind::Pointer)
            .with_ancestor_hover(true)
    });

    let role = if desc.is_click_enabled {
        Role::Button
    } else {
        Role::Group
    };
    let mut a11y = A11yNode::new(role, desc.header.clone(), rect)
        .with_description(desc.description.clone())
        .with_value(desc.action_label.clone())
        .disabled(disabled);
    a11y.focusable = desc.is_click_enabled && !disabled;
    if desc.is_click_enabled && !disabled {
        a11y.actions = A11yActions::from_iter([A11yAction::Click, A11yAction::Focus]);
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: desc.is_click_enabled && !disabled,
        focus_visual,
        ..Default::default()
    }
    .with_surface(chrome);
    if desc.is_click_enabled && !disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

/// 整形文本并直接发射 `SettingsCard` 输出。
#[must_use]
pub fn shape_and_emit_settings_card(
    node: u64,
    desc: &SettingsCardDesc,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let text_area = desc.text_area_rect();
    let has_desc = !desc.description.is_empty();

    let header_rect = if has_desc {
        // WinUI 模板的标题基线比“padding 顶边”低 4px（参考字形从 y=38 起）。
        Rect::new(
            text_area.origin.x,
            text_area.origin.y + 4.0,
            text_area.width(),
            20.0,
        )
    } else {
        text_area
    };
    let header_quads = text_ctx.shape_line_ellipsized(
        &desc.header,
        header_rect,
        SETTINGS_CARD_HEADER_FONT_SIZE,
        400,
        AlignX::Left,
        if has_desc {
            AlignY::Top
        } else {
            AlignY::Middle
        },
    );

    let description_quads = if has_desc {
        let desc_rect = Rect::new(
            text_area.origin.x,
            text_area.origin.y + 24.0,
            text_area.width(),
            (text_area.height() - 24.0).max(16.0),
        );
        text_ctx.shape_line_ellipsized(
            &desc.description,
            desc_rect,
            SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
            400,
            AlignX::Left,
            AlignY::Top,
        )
    } else {
        Vec::new()
    };

    let action_quads = if !desc.action_label.is_empty() {
        let action_right = desc.trailing_right_x();
        let action_left = (action_right - 120.0).max(text_area.origin.x);
        let action_rect = Rect::new(
            action_left,
            desc.rect.origin.y + desc.padding[1] + 1.0,
            (action_right - action_left).max(0.0),
            (desc.rect.height() - desc.padding[1] - desc.padding[3]).max(0.0),
        );
        text_ctx.shape_line_ellipsized(
            &desc.action_label,
            action_rect,
            SETTINGS_CARD_HEADER_FONT_SIZE,
            400,
            AlignX::Right,
            AlignY::Middle,
        )
    } else {
        Vec::new()
    };

    emit_settings_card(
        node,
        desc,
        control,
        &header_quads,
        &description_quads,
        &action_quads,
    )
}

impl UiWidget for SettingsCardDesc {
    type State = SettingsCardState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            SETTINGS_CARD_DEFAULT_WIDTH
        };
        Vec2::new(w, self.intrinsic_height())
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled || !self.is_click_enabled {
            return WidgetReduceOutcome::ignored();
        }
        // 键盘 `Enter`/`Space` 统一交由 `ActivationPolicy::Button` 驱动，避免双触发。
        if matches!(event, WidgetInputEvent::PointerDown { .. }) {
            state.activate();
            return WidgetReduceOutcome::consumed();
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut placed = self.clone();
        placed.rect = rect;
        shape_and_emit_settings_card(node, &placed, control, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SceneCollector, SurfaceContext, SurfaceRole, SurfaceStyle};
    use unbound_theme::ThemeKind;

    #[test]
    fn settings_card_resolves_card_surface_chrome_across_styles_and_override() {
        let desc = SettingsCardDesc::new(Rect::new(0.0, 0.0, 360.0, 68.0), "Appearance")
            .with_description("Choose global surface material");
        let out = emit_settings_card(10, &desc, ControlState::default(), &[], &[], &[]);
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].role, SurfaceRole::Card);

        // Acrylic：0 常驻模糊 Pass + 由 CARD_BG 令牌自带 alpha（ADR-0128 图元 opacity 为 1.0，不再叠加 1px 顶部微高光白线）
        let mut acrylic = SceneCollector::new(0);
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
        });
        acrylic.push(10, out.clone());
        assert!(acrylic.backdrops.is_empty());
        assert_eq!(acrylic.primitives[0].opacity(), 1.0);
        assert!(
            acrylic
                .primitives
                .iter()
                .all(|p| p.fill_token_or_uv != u32::from(Token::FLYOUT_STROKE.raw()))
        );

        // Flat / Solid / HighContrast：全不透明实色且 0 模糊
        for ctx in [
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Solid,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
            },
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Flat,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
            },
            SurfaceContext {
                theme: ThemeKind::HighContrast,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
            },
        ] {
            let mut collector = SceneCollector::new(0);
            collector.set_surface_context(ctx);
            collector.push(10, out.clone());
            assert!(collector.backdrops.is_empty());
            assert_eq!(collector.primitives[0].opacity(), 1.0);
        }

        // SurfaceOverride::Style(Solid) 锁定纯色不受全局 Acrylic 影响
        let locked = desc.with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid));
        let locked_out = emit_settings_card(11, &locked, ControlState::default(), &[], &[], &[]);
        let mut locked_col = SceneCollector::new(0);
        locked_col.set_surface_context(SurfaceContext::default().with_supports_backdrop(true));
        locked_col.push(11, locked_out);
        assert!(locked_col.backdrops.is_empty());
        assert_eq!(locked_col.primitives[0].opacity(), 1.0);
    }

    fn all_24_control_states() -> Vec<ControlState> {
        let mut states = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        states.push(ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        });
                    }
                }
            }
        }
        states
    }

    #[test]
    fn clickable_card_enables_ancestor_hover_and_zero_size_border_highlight() {
        let rect = Rect::new(16.0, 24.0, 480.0, SETTINGS_CARD_MIN_HEIGHT);
        let desc = SettingsCardDesc::new(rect, "Display").click_enabled(true);

        let idle = emit_settings_card(1, &desc, ControlState::default(), &[], &[], &[]);
        let hovered = emit_settings_card(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            &[],
            &[],
        );
        let pressed = emit_settings_card(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &[],
            &[],
            &[],
        );

        // 可点击卡片命中区自动开启祖先悬停冒泡。
        let hit = hovered.hit.expect("clickable card must emit hit region");
        assert!(hit.receive_ancestor_hover);

        let idle_bg = idle.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let hovered_bg = hovered.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        let pressed_bg = pressed.surfaces[0].resolve(SurfaceContext::default()).primitives[0];

        // 悬停物理尺寸变化严格为 0×0px。
        assert_eq!(idle_bg.size, hovered_bg.size);
        assert_eq!(idle_bg.size, pressed_bg.size);

        // 卡片悬停/按下底色使用专属 CARD_BG_HOVER / CARD_BG_PRESSED（绝不回退为纯黑 Token::HOVER）。
        assert_eq!(
            idle_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            hovered_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG_HOVER.raw())
        );
        assert_eq!(
            pressed_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG_PRESSED.raw())
        );
        let light_pal = unbound_theme::win11::light();
        assert!(
            light_pal.color(Token::CARD_BG_HOVER).r > 0.85,
            "light card hover must resolve to soft white veil, not black Token::HOVER"
        );

        // 描边 Token：Idle = CARD_BORDER，Hovered/Pressed = CARD_BORDER_HOVER。
        assert_eq!(
            idle_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(
            hovered_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );
        assert_eq!(
            pressed_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );

        // 顶边与底边保留 0 透明度占位图元以维持 24 态 stable_shape，不再绘制可见 1px 浮雕高光线。
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(Token::CARD_BORDER_HOVER_TOP.raw())
        );
        assert_eq!(
            hovered.primitives[1].fill_token_or_uv,
            u32::from(Token::CARD_BORDER_HOVER_BOTTOM.raw())
        );
        // 悬停顶/底边线保持 0 透明度占位，消除与外框同像素双叠变黑。
        assert_eq!(idle.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert_eq!(hovered.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert_eq!(hovered.primitives[1].z_and_opacity & 0xFFFF, 0);
        assert_eq!(pressed.primitives[0].z_and_opacity & 0xFFFF, 0);

        // 24 态 stable_shape 图元数严格恒定。
        let expected_len = idle.primitives.len();
        for st in all_24_control_states() {
            let out = emit_settings_card(1, &desc, st, &[], &[], &[]);
            assert_eq!(out.primitives.len(), expected_len);
        }
    }

    #[test]
    fn static_host_card_never_bubbles_or_highlights() {
        let rect = Rect::new(0.0, 0.0, 480.0, SETTINGS_CARD_MIN_HEIGHT);
        let desc = SettingsCardDesc::new(rect, "Static host").click_enabled(false);
        let hovered = emit_settings_card(
            2,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            &[],
            &[],
        );
        assert!(hovered.hit.is_none());
        let hovered_bg = hovered.surfaces[0].resolve(SurfaceContext::default()).primitives[0];
        assert_eq!(
            hovered_bg.fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            hovered_bg.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(hovered.primitives[0].z_and_opacity & 0xFFFF, 0);
        assert!(hovered.focus_visual.is_none());
    }

    #[test]
    fn explicit_icon_slot_enforces_59px_vs_17px_insets_and_status_badge_emission() {
        let rect = Rect::new(0.0, 0.0, 1000.0, SETTINGS_CARD_MIN_HEIGHT);

        // 1. L4 显式无图标：正文严格左对齐 17px，不发射图标。
        let iconless = SettingsCardDesc::new(rect, "Rename this PC")
            .with_icon_policy(SettingsCardIconPolicy::ExplicitlyIconless);
        assert!((iconless.text_left_x() - 17.0).abs() < f32::EPSILON);
        assert!((iconless.trailing_right_x() - (1000.0 - 17.0)).abs() < f32::EPSILON);
        let out_iconless = emit_settings_card(10, &iconless, ControlState::default(), &[], &[], &[]);
        assert!(out_iconless.icons.is_empty());

        // 2. L3 标准单色图标：图标槽 24×20 位于 dx=17，正文严格左缩进 59px。
        let standard = SettingsCardDesc::new(rect, "Display")
            .with_icon_slot(SettingsIconSlot::standard(WidgetIcon::fluent(
                FluentIcon::Settings,
            )))
            .click_enabled(true);
        assert!((standard.icon_rect().origin.x - 17.0).abs() < f32::EPSILON);
        assert!((standard.icon_rect().width() - 24.0).abs() < f32::EPSILON);
        assert!((standard.icon_rect().height() - 20.0).abs() < f32::EPSILON);
        assert!((standard.text_left_x() - 59.0).abs() < f32::EPSILON);
        // 带尾随箭头时右侧双基线左移 28px 至距右 45px。
        assert!((standard.trailing_right_x() - (1000.0 - 45.0)).abs() < f32::EPSILON);
        let out_std = emit_settings_card(11, &standard, ControlState::default(), &[], &[], &[]);
        assert_eq!(out_std.icons.len(), 2); // 左侧标准图标 + 右侧导航箭头

        // 3. L2 单色底图 + 彩色语义状态徽章：正文 59px + 发射 12×12 状态徽章图元且 24 态图元数恒定。
        let badge = SettingsCardDesc::new(rect, "Virus & threat protection")
            .with_icon_slot(SettingsIconSlot::status_ok(WidgetIcon::fluent(
                FluentIcon::Shield,
            )));
        assert!((badge.text_left_x() - 59.0).abs() < f32::EPSILON);
        let out_badge = emit_settings_card(12, &badge, ControlState::default(), &[], &[], &[]);
        // 底图图标（z）+ 徽章内嵌白色打钩字形（z + 2）共 2 条图标指令。
        assert_eq!(out_badge.icons.len(), 2);
        assert_eq!(out_badge.icons[1].direct_color, Some(Color::WHITE));
        assert_eq!(out_badge.icons[1].options.z, out_badge.icons[0].options.z + 2);
        assert!(
            out_badge
                .primitives
                .iter()
                .any(|p| (p.size[0] - 12.0).abs() < f32::EPSILON
                    && (p.size[1] - 12.0).abs() < f32::EPSILON),
            "StatusBadge must emit a 12×12 semantic status badge primitive"
        );
        let badge_prim_len = out_badge.primitives.len();
        for st in all_24_control_states() {
            assert_eq!(
                emit_settings_card(12, &badge, st, &[], &[], &[]).primitives.len(),
                badge_prim_len
            );
        }
    }

    #[test]
    fn settings_icon_slot_spinner_uses_spinner_preset_and_59px_inset() {
        let slot = SettingsIconSlot::spinner();
        assert!(slot.has_icon());
        assert!((slot.text_inset_x() - SETTINGS_CARD_TEXT_INSET).abs() < f32::EPSILON);
        assert_eq!(
            slot,
            SettingsIconSlot::Animated(AnimatedIconSource {
                preset: AnimatedIconPreset::Spinner,
                progress: 0.0,
                reduced_motion: false,
            })
        );

        let rect = Rect::new(0.0, 0.0, 1000.0, SETTINGS_CARD_MIN_HEIGHT);
        let card = SettingsCardDesc::new(rect, "Indexing workspace").with_icon_slot(slot);
        assert!((card.text_left_x() - 59.0).abs() < f32::EPSILON);
        let out = emit_settings_card(13, &card, ControlState::default(), &[], &[], &[]);
        assert_eq!(out.icons.len(), 1);
        assert_eq!(
            out.icons[0].source,
            IconSource::Animated(AnimatedIconSource {
                preset: AnimatedIconPreset::Spinner,
                progress: 0.0,
                reduced_motion: false,
            })
        );
    }
}
