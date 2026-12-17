//! 应用外壳与展厅通用高阶组件：统一图标槽、图标按钮、品牌徽标、特性卡片与首屏横幅。
//!
//! 本模块将原本内联在 `apps/showcase` 中的外壳与展厅视觉图元下沉为标准控件层组件，
//! 满足三大核心契约：
//! 1. **跨状态图元数量恒定**：悬停、按压、聚焦与选中仅修改图元字段（颜色槽位或透明度），绝不增删图元。
//! 2. **纯语义令牌着色**：所有表面、描边、图标与字形均引用 [`Token`]，主题切换零上传开销。
//! 3. **统一图标管线**：图标意图统一以 [`IconDrawCommand`] 写入 `WidgetOutput::icons`，由宿主经
//!    共享 `IconAtlas` 与 [`crate::IconEmitContext`] 按 1:1 物理像素光栅化（ADR-0078）。

use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{
    CooldownToken, DurationToken, EasingToken, EnterDelayToken, IconMotionOverride, IconMotionSlot,
    IconMotionSpec, IconMotionTier, InterruptPolicy, MotionCategory, OneShotPlayback,
    OneShotTrigger, SemanticIconMotion,
};
use unbound_gpu::data::{GpuPayload, PrimType, SubElement};
use unbound_icons::{
    AnimatedIconPreset, CustomIconRig, DuotonePreset, FluentColorIcon, FluentIcon, IconImageData,
    IconMotionRig, IconRenderOptions, IconSource,
};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::badge::BadgeVariant;
use crate::button::BUTTON_LAYER;
use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::icon_renderer::{IconDrawCommand, IconMotionBinding};
use crate::primitive::{glyphs, instance, outlined, outset_outline, surface};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 跨控件统一图标变体（支持无图标或任意 [`IconSource`]，ADR-0078）。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum WidgetIcon {
    /// 不渲染图标。
    #[default]
    None,
    /// 任意统一图标源（覆盖全部 8 大图标形态，ADR-0078）。
    Source(IconSource),
}

impl WidgetIcon {
    /// 以内置 [`FluentIcon`] 构造统一图标。
    #[must_use]
    pub const fn fluent(icon: FluentIcon) -> Self {
        Self::Source(IconSource::fluent(icon))
    }

    /// 以内置多色渐变 [`FluentColorIcon`] 构造统一图标。
    #[must_use]
    pub const fn fluent_color(icon: FluentColorIcon) -> Self {
        Self::Source(IconSource::fluent_color(icon))
    }

    /// 以内置双色语义预设构造 [`IconSource`] 形式的统一图标。
    #[must_use]
    pub const fn duotone_source(preset: DuotonePreset) -> Self {
        Self::Source(IconSource::duotone(preset))
    }

    /// 以受限声明式自定义多图层刚体 [`CustomIconRig`] 构造统一图标。
    #[must_use]
    pub fn custom_rig(rig: impl Into<Arc<CustomIconRig>>) -> Self {
        Self::Source(IconSource::rig(rig))
    }

    /// 以外部 Bindless 纹理句柄或槽位号构造统一图标。
    #[must_use]
    pub const fn external_texture(slot: u64) -> Self {
        Self::Source(IconSource::external_texture(slot))
    }

    /// 从直通 Alpha RGBA8 像素缓冲构造统一全彩图像图标。
    #[must_use]
    pub fn inline_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self::Source(IconSource::inline_rgba(width, height, rgba))
    }

    /// 以任意 [`IconSource`] 构造统一图标。
    #[must_use]
    pub const fn source(source: IconSource) -> Self {
        Self::Source(source)
    }

    /// 若当前图标源指向外部纹理句柄或 GPU 槽位，返回其原始 `u64` 值。
    #[must_use]
    pub const fn external_texture_slot(&self) -> Option<u64> {
        match self {
            Self::Source(IconSource::Image(img)) => match img.data {
                IconImageData::ExternalTexture(slot) => Some(slot),
                _ => None,
            },
            Self::Source(IconSource::Bitmap(bmp)) => match bmp.data {
                IconImageData::ExternalTexture(slot) => Some(slot),
                _ => None,
            },
            _ => None,
        }
    }
}

impl From<FluentIcon> for WidgetIcon {
    fn from(icon: FluentIcon) -> Self {
        Self::fluent(icon)
    }
}

impl From<IconSource> for WidgetIcon {
    fn from(source: IconSource) -> Self {
        Self::source(source)
    }
}

impl From<FluentColorIcon> for WidgetIcon {
    fn from(icon: FluentColorIcon) -> Self {
        Self::fluent_color(icon)
    }
}

impl From<DuotonePreset> for WidgetIcon {
    fn from(preset: DuotonePreset) -> Self {
        Self::duotone_source(preset)
    }
}

impl From<CustomIconRig> for WidgetIcon {
    fn from(rig: CustomIconRig) -> Self {
        Self::custom_rig(rig)
    }
}

impl From<Arc<CustomIconRig>> for WidgetIcon {
    fn from(rig: Arc<CustomIconRig>) -> Self {
        Self::custom_rig(rig)
    }
}

/// Default optical size (logical px) for bottom-right overlay badges on 16px icons.
pub const ICON_BADGE_SIZE: f32 = 9.0;

/// Compute the bottom-right overlay badge rect strictly contained within `icon_rect`.
#[must_use]
pub fn icon_badge_rect(icon_rect: Rect) -> Rect {
    let side = ICON_BADGE_SIZE
        .min(icon_rect.width().max(0.0))
        .min(icon_rect.height().max(0.0));
    Rect::new(
        icon_rect.max().x - side,
        icon_rect.max().y - side,
        side,
        side,
    )
}

/// Emit a full-opacity (`1.0`) overlay badge at the bottom-right corner of `icon_rect`.
pub fn push_icon_badge_command(
    badge: Option<(FluentIcon, Option<Token>)>,
    icon_rect: Rect,
    default_color: Token,
    disabled: bool,
    z: u16,
    icons: &mut Vec<IconDrawCommand>,
) {
    let Some((badge_icon, badge_color)) = badge else {
        return;
    };
    let badge_rect = icon_badge_rect(icon_rect);
    if badge_rect.width() <= 0.0 || badge_rect.height() <= 0.0 {
        return;
    }
    let color = if disabled {
        Token::TEXT_DISABLED
    } else {
        badge_color.unwrap_or(default_color)
    };
    icons.push(IconDrawCommand::centered(
        IconSource::fluent(badge_icon),
        badge_rect,
        badge_rect.width(),
        IconRenderOptions::new(color)
            .with_accent(Token::ACCENT)
            .with_opacity(1.0)
            .with_disabled(disabled)
            .with_z(z.saturating_add(1)),
    ));
}

/// Convert a [`WidgetIcon`] into a deferred icon draw command with full opacity (`1.0`).
pub fn push_widget_icon_command(
    icon: &WidgetIcon,
    container_rect: Rect,
    optical_size: f32,
    color: Token,
    disabled: bool,
    z: u16,
    icons: &mut Vec<IconDrawCommand>,
) {
    push_widget_icon_command_with_opacity(
        icon,
        container_rect,
        optical_size,
        color,
        1.0,
        disabled,
        z,
        icons,
    );
}

/// 判断图标源是否命中悬停单次旋转类解析 Rig（`Refresh`/`RotateCw`/`Sync`，按 `PlayOnce` 播一圈，严禁 M4 悬停循环）。
#[must_use]
pub const fn is_hover_one_shot_spin_rig(source: &IconSource) -> bool {
    match source {
        IconSource::Fluent { icon: fluent, .. } => matches!(
            fluent.motion_rig(),
            Some(IconMotionRig::Analytic(
                AnimatedIconPreset::RefreshSpin | AnimatedIconPreset::SyncSpin
            ))
        ),
        IconSource::Duotone(preset) => matches!(
            preset.motion_rig(),
            Some(IconMotionRig::Analytic(
                AnimatedIconPreset::RefreshSpin | AnimatedIconPreset::SyncSpin
            ))
        ),
        _ => false,
    }
}

/// 判断图标源是否命中精选 M3 悬停动作 Rig（Tier B 刚体拆层、自定义 Rig、双色预设 Rig 或悬停单次旋转/眨眼/轻弹，不含 M4 持续循环）。
#[must_use]
pub const fn is_m3_hover_motion_rig(source: &IconSource) -> bool {
    match source {
        IconSource::Rig(_) => true,
        IconSource::Fluent { icon: fluent, .. } => matches!(
            fluent.motion_rig(),
            Some(IconMotionRig::Layered(_))
                | Some(IconMotionRig::Analytic(
                    AnimatedIconPreset::EyeBlink { .. }
                        | AnimatedIconPreset::StarPop
                        | AnimatedIconPreset::HeartBeat
                        | AnimatedIconPreset::RefreshSpin
                        | AnimatedIconPreset::SyncSpin,
                ))
        ),
        IconSource::Duotone(preset) => matches!(
            preset.motion_rig(),
            Some(IconMotionRig::Layered(_))
                | Some(IconMotionRig::Analytic(
                    AnimatedIconPreset::EyeBlink { .. }
                        | AnimatedIconPreset::StarPop
                        | AnimatedIconPreset::HeartBeat
                        | AnimatedIconPreset::RefreshSpin
                        | AnimatedIconPreset::SyncSpin,
                ))
        ),
        _ => false,
    }
}

/// 构造受 `disabled` 抑制的静默 M0 绑定（保持槽位存在以满足 Stable Shape）。
#[must_use]
pub const fn icon_motion_disabled_m0(slot_id: u16, trigger_node: Option<u64>) -> IconMotionBinding {
    let binding = IconMotionBinding::new(
        slot_id,
        IconMotionSlot::new(IconMotionTier::M0),
        SemanticIconMotion::SubtlePress.default_spec(),
    )
    .with_override(IconMotionOverride::Disabled);
    match trigger_node {
        Some(node) => binding.with_trigger_node(node),
        None => binding,
    }
}

/// 为高频重复行/菜单快捷/标签关闭小按钮构造 M1 硬封顶绑定（悬停强制 `EnterDelayToken::Intent`，按压零延迟）。
#[must_use]
pub const fn icon_motion_m1_dense(
    slot_id: u16,
    trigger_node: Option<u64>,
    disabled: bool,
    suppressed_hover: bool,
) -> IconMotionBinding {
    if disabled {
        return icon_motion_disabled_m0(slot_id, trigger_node);
    }
    let (trigger, enter_delay) = if suppressed_hover {
        (OneShotTrigger::Press, EnterDelayToken::None)
    } else {
        (OneShotTrigger::HoverEnter, EnterDelayToken::Intent)
    };
    let spec = IconMotionSpec::OneShot {
        category: MotionCategory::Decorative,
        trigger,
        playback: OneShotPlayback::PlayOnce,
        duration: DurationToken::PopupSlide,
        easing: EasingToken::Linear,
        enter_delay,
        cooldown: CooldownToken::Standard,
        interrupt: InterruptPolicy::FinishCurrent,
    };
    let binding = IconMotionBinding::new(slot_id, IconMotionSlot::new(IconMotionTier::M1), spec);
    match trigger_node {
        Some(node) => binding.with_trigger_node(node),
        None => binding,
    }
}

/// 为标准交互按钮/顶层导航/内嵌按钮构造 M3 封顶绑定（未命中 Rig 且走默认 `Lift` 时按 M2 幅度求值）。
#[must_use]
pub fn icon_motion_action(
    slot_id: u16,
    source: &IconSource,
    trigger_node: Option<u64>,
    enter_delay: EnterDelayToken,
    disabled: bool,
    suppressed_hover: bool,
    override_mode: IconMotionOverride,
) -> IconMotionBinding {
    if disabled {
        return icon_motion_disabled_m0(slot_id, trigger_node);
    }
    let (trigger, effective_enter_delay) = if suppressed_hover {
        (OneShotTrigger::Press, EnterDelayToken::None)
    } else {
        (OneShotTrigger::HoverEnter, enter_delay)
    };
    let is_hover_spin = is_hover_one_shot_spin_rig(source);
    let is_m3 = is_m3_hover_motion_rig(source);
    let (playback, duration, easing) = if let IconSource::Rig(rig) = source {
        // 自定义刚体优先读取 `preferred_duration()`，缺失时回退 M3 基线 `Expressive (400ms)`，并经槽位档位硬钳制。
        let preferred = rig
            .preferred_duration()
            .unwrap_or(DurationToken::Expressive);
        (
            OneShotPlayback::PlayOnce,
            IconMotionTier::M3.clamp_duration(preferred, false),
            EasingToken::Linear,
        )
    } else if is_hover_spin {
        (
            OneShotPlayback::PlayOnce,
            DurationToken::Expressive,
            EasingToken::FastOutSlowIn,
        )
    } else if is_m3 {
        match SemanticIconMotion::SemanticRig.default_spec() {
            IconMotionSpec::OneShot {
                playback,
                duration,
                easing,
                ..
            } => (playback, duration, easing),
            _ => (
                OneShotPlayback::PlayOnce,
                DurationToken::Moderate,
                EasingToken::Linear,
            ),
        }
    } else if matches!(override_mode, IconMotionOverride::Default) {
        let default_profile = match source {
            IconSource::Fluent { icon, .. } => Some(icon.default_motion_profile()),
            IconSource::Duotone(preset) => Some(preset.default_motion_profile()),
            _ => None,
        };
        match default_profile {
            Some(profile) => match profile.default_spec() {
                IconMotionSpec::OneShot {
                    playback,
                    duration,
                    easing,
                    ..
                } => (playback, duration, easing),
                _ => (
                    OneShotPlayback::PlayOnce,
                    DurationToken::Gentle,
                    EasingToken::Linear,
                ),
            },
            None => (
                OneShotPlayback::PlayOnce,
                DurationToken::Gentle,
                EasingToken::Linear,
            ),
        }
    } else {
        (
            OneShotPlayback::PlayOnce,
            DurationToken::Gentle,
            EasingToken::Linear,
        )
    };
    let spec = IconMotionSpec::OneShot {
        category: MotionCategory::Decorative,
        trigger,
        playback,
        duration,
        easing,
        enter_delay: effective_enter_delay,
        cooldown: CooldownToken::Standard,
        interrupt: InterruptPolicy::FinishCurrent,
    };
    let binding = IconMotionBinding::new(slot_id, IconMotionSlot::new(IconMotionTier::M3), spec)
        .with_override(override_mode);
    match trigger_node {
        Some(node) => binding.with_trigger_node(node),
        None => binding,
    }
}

/// 为展开/折叠/下拉箭头与状态切换图标构造 M2 `StateMorph` 绑定（`disabled` 归零 M0）。
#[must_use]
pub const fn icon_motion_state_morph(
    slot_id: u16,
    trigger_node: Option<u64>,
    target: f32,
    disabled: bool,
    override_mode: IconMotionOverride,
) -> IconMotionBinding {
    if disabled {
        return icon_motion_disabled_m0(slot_id, trigger_node);
    }
    let binding = IconMotionBinding::new(
        slot_id,
        IconMotionSlot::new(IconMotionTier::M2),
        SemanticIconMotion::ExpandRotate.default_spec(),
    )
    .with_spring_profile(SemanticIconMotion::ExpandRotate.spring_profile())
    .with_state_target(target)
    .with_override(override_mode);
    match trigger_node {
        Some(node) => binding.with_trigger_node(node),
        None => binding,
    }
}

/// 为真实业务进行态构造 M4 `ActiveStateLoop` 绑定（严禁绑定悬停，`disabled` 归零 M0）。
#[must_use]
pub const fn icon_motion_active_loop(
    slot_id: u16,
    trigger_node: Option<u64>,
    disabled: bool,
) -> IconMotionBinding {
    if disabled {
        return icon_motion_disabled_m0(slot_id, trigger_node);
    }
    let binding = IconMotionBinding::new(
        slot_id,
        IconMotionSlot::new(IconMotionTier::M4),
        SemanticIconMotion::ActiveSpin.default_spec(),
    )
    .with_state_target(1.0);
    match trigger_node {
        Some(node) => binding.with_trigger_node(node),
        None => binding,
    }
}

/// Convert a [`WidgetIcon`] into a deferred icon draw command with explicit opacity in `0.0..=1.0`.
#[allow(clippy::too_many_arguments)]
pub fn push_widget_icon_command_with_opacity(
    icon: &WidgetIcon,
    container_rect: Rect,
    optical_size: f32,
    color: Token,
    opacity: f32,
    disabled: bool,
    z: u16,
    icons: &mut Vec<IconDrawCommand>,
) {
    push_widget_icon_command_with_motion_and_opacity(
        icon,
        container_rect,
        optical_size,
        color,
        opacity,
        disabled,
        z,
        None,
        icons,
    );
}

/// Convert a [`WidgetIcon`] into a deferred icon draw command with optional [`IconMotionBinding`].
#[expect(clippy::too_many_arguments)]
pub fn push_widget_icon_command_with_motion(
    icon: &WidgetIcon,
    container_rect: Rect,
    optical_size: f32,
    color: Token,
    disabled: bool,
    z: u16,
    motion_slot: Option<IconMotionBinding>,
    icons: &mut Vec<IconDrawCommand>,
) {
    push_widget_icon_command_with_motion_and_opacity(
        icon,
        container_rect,
        optical_size,
        color,
        1.0,
        disabled,
        z,
        motion_slot,
        icons,
    );
}

/// Convert a [`WidgetIcon`] into a deferred icon draw command with explicit opacity and optional [`IconMotionBinding`].
#[expect(clippy::too_many_arguments)]
pub fn push_widget_icon_command_with_motion_and_opacity(
    icon: &WidgetIcon,
    container_rect: Rect,
    optical_size: f32,
    color: Token,
    opacity: f32,
    disabled: bool,
    z: u16,
    motion_slot: Option<IconMotionBinding>,
    icons: &mut Vec<IconDrawCommand>,
) {
    let WidgetIcon::Source(source) = icon else {
        return;
    };
    let options = IconRenderOptions::new(color)
        .with_accent(Token::ACCENT)
        .with_opacity(opacity.clamp(0.0, 1.0))
        .with_disabled(disabled)
        .with_z(z);
    let mut cmd = IconDrawCommand::centered(source.clone(), container_rect, optical_size, options);
    if let Some(binding) = motion_slot {
        cmd = cmd.with_motion_slot(binding);
    }
    icons.push(cmd);
}

/// 为 [`WidgetIcon`] 构造 M2/M3 功能动作绑定（当 `icon` 为 [`WidgetIcon::None`] 时返回 `None`）。
#[must_use]
pub fn widget_icon_motion_action(
    icon: &WidgetIcon,
    slot_id: u16,
    trigger_node: Option<u64>,
    enter_delay: EnterDelayToken,
    disabled: bool,
    suppressed_hover: bool,
    override_mode: IconMotionOverride,
) -> Option<IconMotionBinding> {
    let WidgetIcon::Source(source) = icon else {
        return None;
    };
    Some(icon_motion_action(
        slot_id,
        source,
        trigger_node,
        enter_delay,
        disabled,
        suppressed_hover,
        override_mode,
    ))
}

/// 纯装饰性的 [`FluentIcon`] 控件描述符。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShellIconDesc {
    /// 图标种类。
    pub icon: FluentIcon,
    /// 尺寸（正方形边长）。
    pub size: f32,
    /// 前景颜色令牌。
    pub color: Token,
    /// 兼容保留的背景色令牌字段。
    pub background: Token,
    /// 绘制深度。
    pub z: u16,
}

impl ShellIconDesc {
    /// 创建默认 20px 的矢量图标描述符。
    #[must_use]
    pub const fn new(icon: FluentIcon) -> Self {
        Self {
            icon,
            size: 20.0,
            color: Token::TEXT_PRIMARY,
            background: Token::SURFACE_RAISED,
            z: 690,
        }
    }

    /// 设置图标正方形尺寸。
    #[must_use]
    pub const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// 设置图标颜色令牌。
    #[must_use]
    pub const fn color(mut self, color: Token) -> Self {
        self.color = color;
        self
    }

    /// 设置图标背景色令牌。
    #[must_use]
    pub const fn background(mut self, background: Token) -> Self {
        self.background = background;
        self
    }
}

impl UiWidget for ShellIconDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.size.max(12.0), self.size.max(12.0))
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let optical_size = rect.width().min(rect.height()).max(10.0);
        let options = IconRenderOptions::new(self.color).with_z(self.z);
        WidgetOutput {
            icons: vec![IconDrawCommand::centered(
                IconSource::fluent(self.icon),
                rect,
                optical_size,
                options,
            )],
            ..Default::default()
        }
    }
}

/// 可点击的矢量图标按钮描述符（与 Showcase `widgets::icon_button` 像素与跨度契约完全一致）。
#[derive(Clone, Debug, PartialEq)]
pub struct IconButtonDesc {
    /// 边界矩形（声明式模式下由布局引擎填充）。
    pub rect: Rect,
    /// 统一图标槽位（支持 `FluentIcon`、`FluentColorIcon`、`DuotonePreset` 等）。
    pub icon: WidgetIcon,
    /// 无障碍标签。
    pub label: String,
    /// 是否处于激活/选中状态。
    pub selected: bool,
    /// 按钮宽高（声明式固有尺寸）。
    pub size: f32,
    /// 圆角半径。
    pub radius: f32,
    /// 兼容保留的背景色令牌字段。
    pub background: Token,
    /// 绘制深度。
    pub z: u16,
    /// 图标交互微动效覆写模式（默认 [`IconMotionOverride::Default`]）。
    pub icon_motion: IconMotionOverride,
}

impl IconButtonDesc {
    /// 创建带图标与无障碍标签的图标按钮。
    #[must_use]
    pub fn new(icon: impl Into<WidgetIcon>, label: impl Into<String>) -> Self {
        Self {
            rect: Rect::ZERO,
            icon: icon.into(),
            label: label.into(),
            selected: false,
            size: 32.0,
            radius: 4.0,
            background: Token::CARD_BG,
            z: 702,
            icon_motion: IconMotionOverride::Default,
        }
    }

    /// 设置显式矩形。
    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    /// 设置激活选中状态。
    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 设置固有方形边长。
    #[must_use]
    pub const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// 设置圆角半径。
    #[must_use]
    pub const fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// 覆写图标交互微动效模式（默认 [`IconMotionOverride::Default`]）。
    #[must_use]
    pub const fn with_icon_motion(mut self, icon_motion: IconMotionOverride) -> Self {
        self.icon_motion = icon_motion;
        self
    }
}

/// 发射图标按钮（底色胶囊 + 延迟图标指令 + 焦点环，图元与图标指令数量在所有状态间恒定）。
#[must_use]
pub fn emit_icon_button(node: u64, desc: &IconButtonDesc, control: ControlState) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2);
    let active_selected = desc.selected || control.selected;
    let fill = if control.disabled {
        Token::NONE
    } else if active_selected {
        match control.phase {
            PointerPhase::Hovered => Token::PRIMARY_HOVER,
            PointerPhase::Pressed => Token::PRIMARY_PRESSED,
            PointerPhase::Idle => Token::PRIMARY,
        }
    } else {
        match control.phase {
            PointerPhase::Hovered => Token::CONTROL_HOVER,
            PointerPhase::Pressed => Token::NAV_SELECTED,
            PointerPhase::Idle => Token::NONE,
        }
    };
    primitives.push(surface(desc.rect, desc.radius, fill, desc.z));
    let fg = if control.disabled {
        Token::TEXT_DISABLED
    } else if active_selected {
        Token::ON_PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };
    let optical_size = 16.0_f32
        .min(desc.rect.width().min(desc.rect.height()))
        .max(10.0);
    let mut icons = Vec::with_capacity(1);
    let motion = widget_icon_motion_action(
        &desc.icon,
        0,
        None,
        EnterDelayToken::Micro,
        control.disabled,
        active_selected,
        desc.icon_motion,
    );
    push_widget_icon_command_with_motion(
        &desc.icon,
        desc.rect,
        optical_size,
        fg,
        control.disabled,
        desc.z + 1,
        motion,
        &mut icons,
    );
    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, desc.radius));

    let mut a11y = A11yNode::new(Role::Button, desc.label.clone(), desc.rect).clickable();
    a11y.selected = active_selected;
    a11y.disabled = control.disabled;

    let mut out = WidgetOutput {
        primitives,
        icons,
        hit: (!control.disabled).then(|| {
            HitRegion::new(node, BUTTON_LAYER, u32::from(desc.z), desc.rect)
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    };
    if !control.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }
    out
}

impl UiWidget for IconButtonDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let s = self.size.max(self.rect.width()).max(26.0);
        Vec2::new(s, s)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            // 吞掉按压事件以防止在标题栏内使用时误触发窗口拖拽。
            matches!(event, WidgetInputEvent::PointerDown { .. })
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        emit_icon_button(node, &desc, control)
    }
}

/// 顶部栏品牌徽标控件（Showcase 左上角带微光阴影的圆角品牌色方块与中心字母）。
#[derive(Clone, Debug, PartialEq)]
pub struct AppBrandBadgeDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 中心单字母或简短符号（如 `"U"` 或 `"C"`）。
    pub symbol: String,
    /// 边长尺寸。
    pub size: f32,
    /// 圆角半径。
    pub radius: f32,
    /// 绘制深度。
    pub z: u16,
}

impl AppBrandBadgeDesc {
    /// 创建带 `symbol` 的品牌徽标。
    #[must_use]
    pub fn new(symbol: impl Into<String>) -> Self {
        Self {
            rect: Rect::ZERO,
            symbol: symbol.into(),
            size: 26.0,
            radius: 8.0,
            z: 702,
        }
    }

    /// 设置显式尺寸。
    #[must_use]
    pub const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// 设置圆角半径。
    #[must_use]
    pub const fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
}

/// 发射顶部栏品牌徽标。
#[must_use]
pub fn emit_brand_badge(desc: &AppBrandBadgeDesc, symbol_glyphs: &[GlyphQuad]) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2 + symbol_glyphs.len());
    let mut payloads = Vec::with_capacity(symbol_glyphs.len());
    primitives.push(outlined(
        desc.rect,
        desc.radius,
        Token::PRIMARY,
        Token::NONE,
        0.0,
        4.0,
        desc.z,
    ));
    glyphs(
        symbol_glyphs,
        Token::ON_PRIMARY,
        desc.z + 1,
        &mut primitives,
        &mut payloads,
    );
    WidgetOutput {
        primitives,
        payloads,
        ..Default::default()
    }
}

impl UiWidget for AppBrandBadgeDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let s = self.size.max(20.0);
        Vec2::new(s, s)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let quads = text_ctx.shape_line(
            &desc.symbol,
            rect,
            (rect.height() * 0.54).clamp(11.0, 16.0),
            700,
            AlignX::Center,
            AlignY::Middle,
        );
        emit_brand_badge(&desc, &quads)
    }
}

/// 展厅特性/能力卡片描述符（下沉自 Showcase `pages/home.rs::capability_grid`）。
///
/// 包含：
/// - 8px 圆角与 4px 阴影的卡片表面（悬停时高亮为 `Token::CONTROL_HOVER`）；
/// - 左上角 `36x36` T0 中性圆角图标底座 + 居中 [`FluentIcon`]；
/// - 标题与副标题；
/// - 右侧可选徽标或 `→` 跳转箭头。
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureCardDesc {
    /// 卡片边界矩形。
    pub rect: Rect,
    /// 标题。
    pub title: String,
    /// 副标题描述。
    pub subtitle: String,
    /// 左侧矢量图标。
    pub icon: FluentIcon,
    /// 图标前景强调色令牌。
    pub accent_fg: Token,
    /// 图标底座底色令牌。
    pub accent_bg: Token,
    /// 是否处于激活选中状态。
    pub selected: bool,
    /// 卡片高度（由布局层写入，声明式挂载时作为固有高度）。
    pub height: f32,
    /// 卡片圆角半径。
    pub radius: f32,
    /// 绘制深度。
    pub z: u16,
    /// 可选局部表面材质覆写逃生舱（ADR-0085）。
    pub surface_override: Option<SurfaceOverride>,
}

impl FeatureCardDesc {
    /// 创建特性卡片描述符（默认 T0 中性图标底座与 8px 圆角）。
    #[must_use]
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>, icon: FluentIcon) -> Self {
        Self {
            rect: Rect::ZERO,
            title: title.into(),
            subtitle: subtitle.into(),
            icon,
            accent_fg: Token::TEXT_PRIMARY,
            accent_bg: Token::SURFACE_SUNKEN,
            selected: false,
            height: 84.0,
            radius: 8.0,
            z: 610,
            surface_override: None,
        }
    }

    /// 设置显式矩形。
    #[must_use]
    pub const fn with_rect(mut self, rect: Rect) -> Self {
        self.rect = rect;
        self
    }

    /// 设置卡片高度。
    #[must_use]
    pub const fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// 设置卡片圆角半径。
    #[must_use]
    pub const fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// 显式指定图标前景与底座色令牌。
    #[must_use]
    pub const fn accent(mut self, foreground: Token, background: Token) -> Self {
        self.accent_fg = foreground;
        self.accent_bg = background;
        self
    }

    /// 按语义色系快捷设置图标底座（底座取浅色填充，图标取饱和文本色）。
    #[must_use]
    pub fn tone(mut self, tone: BadgeVariant) -> Self {
        self.accent_fg = tone.text();
        self.accent_bg = tone.fill();
        self
    }

    /// 设置选中高亮态。
    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 附加局部表面材质覆写逃生舱（ADR-0085）。
    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    /// 左上角 `36x36` 图标底座矩形。
    #[must_use]
    pub fn icon_box_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 14.0,
            self.rect.origin.y + 14.0,
            36.0,
            36.0,
        )
    }

    /// 标题文本矩形（右侧留出 28px 箭头净空）。
    #[must_use]
    pub fn title_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 60.0,
            self.rect.origin.y + 15.0,
            (self.rect.size.x - 104.0).max(0.0),
            20.0,
        )
    }

    /// 副标题文本矩形（可排版在卡片剩余高度内，右侧同样留出箭头净空）。
    #[must_use]
    pub fn subtitle_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 60.0,
            self.rect.origin.y + 38.0,
            (self.rect.size.x - 104.0).max(0.0),
            (self.rect.size.y - 52.0).max(16.0),
        )
    }

    /// 右下角跳转箭头矩形。
    #[must_use]
    pub fn arrow_rect(&self) -> Rect {
        Rect::new(
            self.rect.max().x - 32.0,
            self.rect.max().y - 32.0,
            20.0,
            20.0,
        )
    }
}

/// 发射特性卡片。
#[must_use]
pub fn emit_feature_card(
    node: u64,
    desc: &FeatureCardDesc,
    control: ControlState,
    title_glyphs: &[GlyphQuad],
    subtitle_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let hovered = matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed);
    let selected = desc.selected || control.selected;
    let fill = if hovered {
        Token::CONTROL_HOVER
    } else if selected {
        Token::PRIMARY_SOFT
    } else {
        Token::CARD_BG
    };
    let mut primitives = Vec::with_capacity(5 + title_glyphs.len() + subtitle_glyphs.len());
    let mut payloads = Vec::with_capacity(title_glyphs.len() + subtitle_glyphs.len());
    let mut icons = Vec::with_capacity(2);

    // 卡片主体表面（统一经 SurfaceChrome::card 解析，ADR-0085）：保留静态恒宽 1.0px 结构边。
    let mut chrome = SurfaceChrome::card(desc.rect, desc.z)
        .with_node(node)
        .with_radius(desc.radius)
        .with_shadow(4.0)
        .with_border_width(1.0)
        .with_override_opt(desc.surface_override);
    if fill != Token::CARD_BG {
        chrome = chrome.with_fill_token(fill);
    }
    // 动态选中选框在卡片结构边外侧纯外扩绘制，未选中时保持透明槽位。
    let outline_idx = primitives.len();
    primitives.push(outset_outline(
        desc.rect,
        desc.radius,
        Token::PRIMARY,
        1.5,
        0.0,
        if selected { 1.0 } else { 0.0 },
        desc.z.saturating_add(3),
    ));
    let outset_outlines = vec![crate::OutsetOutlineSpec::uniform(
        outline_idx,
        desc.rect,
        desc.radius,
        crate::OutlineWidthRole::LightFocus,
    )];

    // 左上角 36x36 圆角图标底座 + 居中统一图标指令
    let icon_box = desc.icon_box_rect();
    primitives.push(surface(icon_box, 4.0, desc.accent_bg, desc.z + 1));
    icons.push(IconDrawCommand::centered(
        IconSource::fluent(desc.icon),
        icon_box,
        18.0,
        IconRenderOptions::new(desc.accent_fg).with_z(desc.z + 2),
    ));

    // 标题与副标题字形
    glyphs(
        title_glyphs,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    glyphs(
        subtitle_glyphs,
        Token::TEXT_SECONDARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    // 右下角导航箭头
    let arrow_box = desc.arrow_rect();
    icons.push(IconDrawCommand::centered(
        IconSource::fluent(FluentIcon::ArrowRight),
        arrow_box,
        16.0,
        IconRenderOptions::new(Token::PRIMARY).with_z(desc.z + 2),
    ));

    // 焦点环
    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, desc.radius));

    let mut a11y = A11yNode::new(
        Role::Link,
        format!("{} — {}", desc.title, desc.subtitle),
        desc.rect,
    )
    .clickable();
    a11y.selected = selected;

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: (!control.disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        outset_outlines,
        ..Default::default()
    }
    .with_surface(chrome)
}

impl UiWidget for FeatureCardDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(240.0), self.rect.height().max(84.0))
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::from_consumed(matches!(event, WidgetInputEvent::PointerDown { .. }))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let title_rect = desc.title_rect();
        let subtitle_rect = desc.subtitle_rect();
        // 单行排版不换行也不裁切，超出矩形宽度的文案会直接压到右下角箭头上；
        // 这里先按可用宽度做省略号截断，保证任何语言的文案都不会溢出版面。
        let title = ellipsize(text_ctx, &desc.title, 14.0, 600, title_rect.width());
        let subtitle = ellipsize(text_ctx, &desc.subtitle, 12.0, 400, subtitle_rect.width());
        let title_glyphs =
            text_ctx.shape_line(&title, title_rect, 14.0, 600, AlignX::Left, AlignY::Middle);
        let subtitle_glyphs = text_ctx.shape_line(
            &subtitle,
            subtitle_rect,
            12.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_feature_card(node, &desc, control, &title_glyphs, &subtitle_glyphs)
    }
}

/// 把单行文案截断到 `max_width` 以内，超出时以省略号收尾。
///
/// [`TextCtx::shape_line`] 只负责按矩形原点排版，不做换行与裁剪；控件需要这层
/// 宽度约束才能保证长文案不会覆盖同一行右侧的装饰图元。
fn ellipsize(
    text_ctx: &mut TextCtx<'_>,
    text: &str,
    size: f32,
    weight: u16,
    max_width: f32,
) -> String {
    if max_width <= 0.0 || text.is_empty() {
        return String::new();
    }
    if text_ctx.measure_line(text, size, weight).x <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if text_ctx.measure_line(&candidate, size, weight).x <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut out: String = chars[..low].iter().collect();
    out.push('…');
    out
}

/// 首屏渐变光斑与贝塞尔丝带装饰背景控件（下沉自 Showcase `pages/home.rs::hero`）。
///
/// 挂载为绝对定位背景层时，可在上方自由组合声明式标题、胶囊徽标与 `OnHero` 按钮。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HeroBackdropDesc {
    /// 圆角半径。
    pub radius: f32,
    /// 绘制深度。
    pub z: u16,
}

impl Default for HeroBackdropDesc {
    fn default() -> Self {
        Self::new(16.0)
    }
}

impl HeroBackdropDesc {
    /// 创建首屏横幅装饰背景描述符。
    #[must_use]
    pub const fn new(radius: f32) -> Self {
        Self { radius, z: 120 }
    }
}

/// 在 `rect` 内发射 Showcase 首屏渐变光斑与 4 条装饰贝塞尔丝带。
#[must_use]
pub fn emit_hero_backdrop(rect: Rect, desc: &HeroBackdropDesc) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8);
    let mut payloads = Vec::with_capacity(4);
    let z = desc.z;

    // 1. 品牌渐变主底色表面
    primitives.push(outlined(
        rect,
        desc.radius,
        Token::HERO_START,
        Token::NONE,
        0.0,
        18.0,
        z,
    ));

    // 2. 右侧柔和大光斑（控制在 rect 内部或柔和贴边）
    let blob1_w = (rect.size.x * 0.46).max(80.0);
    let blob1_h = (rect.size.y * 0.88).max(40.0);
    let blob1 = Rect::new(
        rect.max().x - blob1_w - 6.0,
        rect.origin.y + 6.0,
        blob1_w,
        blob1_h,
    );
    primitives.push(surface(blob1, blob1_h * 0.48, Token::HERO_END, z + 1));

    let blob2_w = (rect.size.x * 0.24).max(48.0);
    let blob2_h = (rect.size.y * 0.44).max(24.0);
    let blob2 = Rect::new(
        rect.max().x - blob2_w - 18.0,
        rect.max().y - blob2_h - 6.0,
        blob2_w,
        blob2_h,
    );
    primitives.push(surface(blob2, blob2_h * 0.5, Token::SECONDARY, z + 2));

    // 3. 右下角 4 条解析贝塞尔装饰丝带
    for index in 0..4 {
        let f = index as f32;
        let p0 = [
            rect.origin.x + rect.size.x * (0.58 + f * 0.03),
            rect.max().y - 4.0,
        ];
        let p1 = [
            rect.origin.x + rect.size.x * 0.82,
            rect.origin.y + rect.size.y * 0.42 + f * 10.0,
        ];
        let p2 = [
            rect.max().x - 8.0,
            rect.origin.y + rect.size.y * 0.78 - f * 9.0,
        ];
        let min_x = p0[0].min(p1[0]).min(p2[0]) - 3.0;
        let min_y = p0[1].min(p1[1]).min(p2[1]) - 3.0;
        let max_x = p0[0].max(p1[0]).max(p2[0]) + 3.0;
        let max_y = p0[1].max(p1[1]).max(p2[1]) + 3.0;
        let bounds = Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        );
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload::curve(
            [p0[0] - bounds.origin.x, p0[1] - bounds.origin.y],
            [p1[0] - bounds.origin.x, p1[1] - bounds.origin.y],
            [p2[0] - bounds.origin.x, p2[1] - bounds.origin.y],
            1.75,
        ));
        let mut prim = instance(
            bounds,
            [0.0; 4],
            Token::ON_HERO,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Curve,
            SubElement::Content,
            z + 3,
        );
        prim.extra_payload_idx = payload_idx;
        primitives.push(prim);
    }

    WidgetOutput {
        primitives,
        payloads,
        ..Default::default()
    }
}

impl UiWidget for HeroBackdropDesc {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(1.0, 1.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_hero_backdrop(rect, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon_renderer::IconEmitContext;
    use unbound_icons::IconAtlas;

    #[test]
    fn icon_button_keeps_constant_primitive_count_across_states() {
        let desc = IconButtonDesc::new(FluentIcon::Menu, "Toggle navigation")
            .with_rect(Rect::new(0.0, 0.0, 32.0, 32.0));
        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

        let mut idle = emit_icon_button(1, &desc, ControlState::default());
        let mut hovered = emit_icon_button(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
        );
        let mut focused = emit_icon_button(
            1,
            &desc,
            ControlState {
                focused: true,
                ..ControlState::default()
            },
        );
        assert_eq!(idle.icons.len(), 1);
        assert_eq!(hovered.icons.len(), 1);
        assert_eq!(focused.icons.len(), 1);

        icon_ctx.resolve_widget_output(
            &mut idle,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        icon_ctx.resolve_widget_output(
            &mut hovered,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        icon_ctx.resolve_widget_output(
            &mut focused,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );

        assert_eq!(idle.primitives.len(), hovered.primitives.len());
        assert_eq!(idle.primitives.len(), focused.primitives.len());
    }

    #[test]
    fn push_widget_icon_command_covers_none_fluent_duotone_and_external_texture() {
        let rect = Rect::new(8.0, 8.0, 16.0, 16.0);
        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

        let mut none_cmds = Vec::new();
        push_widget_icon_command(
            &WidgetIcon::None,
            rect,
            16.0,
            Token::ON_SURFACE,
            false,
            600,
            &mut none_cmds,
        );
        assert!(none_cmds.is_empty());

        let mut fluent_cmds = Vec::new();
        push_widget_icon_command(
            &WidgetIcon::fluent(FluentIcon::Folder),
            rect,
            16.0,
            Token::ON_SURFACE,
            false,
            600,
            &mut fluent_cmds,
        );
        assert_eq!(fluent_cmds.len(), 1);
        let mut fluent_prims = Vec::new();
        let mut fluent_payloads = Vec::new();
        icon_ctx.resolve_commands(
            &mut fluent_cmds,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            &mut fluent_prims,
            &mut fluent_payloads,
        );
        assert_eq!(fluent_prims.len(), 1);
        assert_eq!(fluent_prims[0].prim_type(), PrimType::Glyph);

        let mut duotone_cmds = Vec::new();
        push_widget_icon_command(
            &WidgetIcon::duotone_source(DuotonePreset::NavigationPane),
            rect,
            16.0,
            Token::ON_SURFACE,
            false,
            600,
            &mut duotone_cmds,
        );
        assert_eq!(duotone_cmds.len(), 1);
        let mut duotone_prims = Vec::new();
        let mut duotone_payloads = Vec::new();
        icon_ctx.resolve_commands(
            &mut duotone_cmds,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            &mut duotone_prims,
            &mut duotone_payloads,
        );
        assert!(duotone_prims.len() >= 2);

        let ext = WidgetIcon::external_texture(77);
        assert_eq!(ext.external_texture_slot(), Some(77));

        let mut enabled_cmds = Vec::new();
        push_widget_icon_command(
            &ext,
            rect,
            16.0,
            Token::ON_SURFACE,
            false,
            600,
            &mut enabled_cmds,
        );
        let mut enabled_prims = Vec::new();
        let mut enabled_payloads = Vec::new();
        icon_ctx.resolve_commands(
            &mut enabled_cmds,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            &mut enabled_prims,
            &mut enabled_payloads,
        );
        assert_eq!(enabled_prims.len(), 1);
        assert_eq!(enabled_payloads.len(), 1);
        let img = enabled_prims[0];
        assert_eq!(img.prim_type(), PrimType::Image);
        assert_eq!(img.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(img.border_token_or_tex, 77);
        assert!((img.opacity() - 1.0).abs() < 0.01);

        let mut disabled_cmds = Vec::new();
        push_widget_icon_command(
            &ext,
            rect,
            16.0,
            Token::TEXT_DISABLED,
            true,
            600,
            &mut disabled_cmds,
        );
        let mut disabled_prims = Vec::new();
        let mut disabled_payloads = Vec::new();
        icon_ctx.resolve_commands(
            &mut disabled_cmds,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            &mut disabled_prims,
            &mut disabled_payloads,
        );
        assert_eq!(disabled_prims.len(), 1);
        assert_eq!(disabled_prims[0].prim_type(), PrimType::Image);
        assert_eq!(
            disabled_prims[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(disabled_prims[0].border_token_or_tex, 77);
        assert!((disabled_prims[0].opacity() - crate::WINUI_DISABLED_OPACITY).abs() < 0.02);
    }

    #[test]
    fn sparkles_sun_palette_keep_constant_primitives_and_tokens_across_24_states() {
        let icons = [FluentIcon::Sparkles, FluentIcon::Sun, FluentIcon::Palette];
        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let disabled_raw = u32::from(Token::TEXT_DISABLED.raw());
        let primary_raw = u32::from(Token::TEXT_PRIMARY.raw());
        let hover_raw = u32::from(Token::CONTROL_HOVER.raw());
        let none_raw = u32::from(Token::NONE.raw());
        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

        for icon in icons {
            let desc = IconButtonDesc::new(icon, "Theme action").with_rect(rect);
            let mut prim_counts = Vec::with_capacity(24);
            let mut payload_counts = Vec::with_capacity(24);

            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let control = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let mut out = emit_icon_button(1, &desc, control);
                            assert_eq!(out.icons.len(), 1);
                            icon_ctx.resolve_widget_output(
                                &mut out,
                                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                            );
                            prim_counts.push(out.primitives.len());
                            payload_counts.push(out.payloads.len());
                        }
                    }
                }
            }

            assert_eq!(prim_counts.len(), 24);
            assert!(
                prim_counts.windows(2).all(|w| w[0] == w[1]),
                "FluentIcon::{icon:?} primitive count drifted across 24 states: {prim_counts:?}"
            );
            assert!(
                payload_counts.windows(2).all(|w| w[0] == w[1]),
                "FluentIcon::{icon:?} payload count drifted across 24 states: {payload_counts:?}"
            );

            let mut idle = emit_icon_button(1, &desc, ControlState::default());
            let mut hovered = emit_icon_button(
                1,
                &desc,
                ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
            );
            let mut disabled = emit_icon_button(
                1,
                &desc,
                ControlState {
                    phase: PointerPhase::Hovered,
                    disabled: true,
                    ..ControlState::default()
                },
            );
            icon_ctx.resolve_widget_output(
                &mut idle,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            icon_ctx.resolve_widget_output(
                &mut hovered,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            icon_ctx.resolve_widget_output(
                &mut disabled,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );

            // 悬停态底色胶囊切换为 CONTROL_HOVER，禁用态抑制底色为 NONE。
            assert_eq!(idle.primitives[0].fill_token_or_uv, none_raw);
            assert_eq!(hovered.primitives[0].fill_token_or_uv, hover_raw);
            assert_eq!(disabled.primitives[0].fill_token_or_uv, none_raw);
            assert!(disabled.hit.is_none());
            assert!(!disabled.focusable);

            // 解析后的单色图标字形在默认态使用 TEXT_PRIMARY，在禁用态切换为 TEXT_DISABLED。
            let idle_icon = idle
                .primitives
                .iter()
                .find(|p| p.prim_type() == PrimType::Glyph)
                .expect("idle icon must resolve to a Glyph primitive");
            let disabled_icon = disabled
                .primitives
                .iter()
                .find(|p| p.prim_type() == PrimType::Glyph)
                .expect("disabled icon must resolve to a Glyph primitive");
            assert_eq!(idle_icon.fill_token_or_uv, primary_raw);
            assert_eq!(disabled_icon.fill_token_or_uv, disabled_raw);
        }
    }

    #[test]
    fn feature_card_and_brand_badge_defaults_follow_fluent2_restraint() {
        let card = FeatureCardDesc::new("Icons", "Unified icon system", FluentIcon::Sparkles);
        assert_eq!(card.radius, 8.0);
        assert_eq!(card.accent_fg, Token::TEXT_PRIMARY);
        assert_eq!(card.accent_bg, Token::SURFACE_SUNKEN);

        let custom_card = card.radius(4.0).accent(Token::PRIMARY, Token::PRIMARY_SOFT);
        assert_eq!(custom_card.radius, 4.0);
        assert_eq!(custom_card.accent_fg, Token::PRIMARY);
        assert_eq!(custom_card.accent_bg, Token::PRIMARY_SOFT);

        let badge = AppBrandBadgeDesc::new("U");
        assert_eq!(badge.radius, 8.0);
        assert_eq!(badge.radius(4.0).radius, 4.0);
    }

    #[test]
    fn feature_card_emits_deferred_leading_and_arrow_icons() {
        let desc = FeatureCardDesc::new("Icons", "Unified icon system", FluentIcon::Sparkles)
            .with_rect(Rect::new(0.0, 0.0, 280.0, 84.0));
        let mut out = emit_feature_card(7, &desc, ControlState::default(), &[], &[]);
        assert_eq!(out.icons.len(), 2);
        assert_eq!(
            out.icons[0].source,
            IconSource::fluent(FluentIcon::Sparkles)
        );
        assert_eq!(
            out.icons[1].source,
            IconSource::fluent(FluentIcon::ArrowRight)
        );

        let mut atlas = IconAtlas::new();
        let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);
        icon_ctx.resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        assert!(out.icons.is_empty());
        let glyph_count = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .count();
        assert_eq!(glyph_count, 2);
    }

    #[test]
    fn runtime_widgets_contain_no_segoe_fluent_icons_hardcoding() {
        let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let entries = std::fs::read_dir(&src_dir).expect("read unbound-widgets/src");
        let mut offenders = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let content = std::fs::read_to_string(&path).expect("read widget source");
            for (idx, line) in content.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                if trimmed.contains("Some(\"Segoe Fluent Icons\")") {
                    offenders.push(format!("{}:{}", path.display(), idx + 1));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "runtime widgets must not hardcode Segoe Fluent Icons: {offenders:?}"
        );
    }

    #[test]
    fn push_widget_icon_with_opacity_and_badge_bounds() {
        let icon_rect = Rect::new(20.0, 10.0, 16.0, 16.0);
        let mut icons = Vec::new();
        push_widget_icon_command_with_opacity(
            &WidgetIcon::fluent(FluentIcon::Folder),
            icon_rect,
            16.0,
            Token::TEXT_PRIMARY,
            0.5,
            false,
            100,
            &mut icons,
        );
        push_icon_badge_command(
            Some((FluentIcon::Lock, Some(Token::ACCENT))),
            icon_rect,
            Token::TEXT_PRIMARY,
            false,
            100,
            &mut icons,
        );
        assert_eq!(icons.len(), 2);
        assert!((icons[0].options.opacity - 0.5).abs() < 0.001);
        assert!((icons[1].options.opacity - 1.0).abs() < 0.001);
        assert_eq!(icons[1].options.color, Token::ACCENT);
        assert_eq!(icons[1].options.z, 101);
        assert!(icons[1].rect.min().x >= icon_rect.min().x);
        assert!(icons[1].rect.max().x <= icon_rect.max().x);
        assert!(icons[1].rect.min().y >= icon_rect.min().y);
        assert!(icons[1].rect.max().y <= icon_rect.max().y);
    }

    #[test]
    fn feature_card_surface_chrome_follows_styles_flat_shadow_and_override() {
        let desc = FeatureCardDesc::new("Canvas", "Floating card", FluentIcon::Sparkles)
            .with_rect(Rect::new(0.0, 0.0, 280.0, 84.0));
        let out = emit_feature_card(50, &desc, ControlState::default(), &[], &[]);
        assert_eq!(out.surfaces.len(), 1);
        assert_eq!(out.surfaces[0].role, crate::SurfaceRole::Card);

        // Acrylic：0 常驻模糊 Pass + 由令牌自带 alpha（ADR-0128 图元 opacity 为 1.0，不再叠加 1px 顶部微高光白线）
        let mut acrylic = crate::SceneCollector::new(0);
        acrylic.set_surface_context(crate::SurfaceContext::default());
        acrylic.push(50, out.clone());
        assert!(acrylic.backdrops.is_empty());
        assert_eq!(acrylic.primitives[0].opacity(), 1.0);
        assert_ne!(acrylic.primitives[0].shadow_blur, 0);
        assert!(
            acrylic
                .primitives
                .iter()
                .all(|p| p.fill_token_or_uv != u32::from(Token::FLYOUT_STROKE.raw()))
        );

        // Flat：阴影归零 + 全不透明
        let mut flat = crate::SceneCollector::new(0);
        flat.set_surface_context(crate::SurfaceContext {
            theme: unbound_theme::ThemeKind::Dark,
            style: crate::SurfaceStyle::Flat,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
        });
        flat.push(50, out);
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].shadow_blur, 0);
        assert_eq!(flat.primitives[0].opacity(), 1.0);

        // 卡片通过 SurfaceOverride::Style(Flat) 局部锁定扁平样式：不受全局 Acrylic 影响且阴影归零
        let flat_override_desc =
            desc.with_surface_override(SurfaceOverride::Style(crate::SurfaceStyle::Flat));
        let flat_override_out =
            emit_feature_card(51, &flat_override_desc, ControlState::default(), &[], &[]);
        let mut flat_override_col = crate::SceneCollector::new(0);
        flat_override_col.set_surface_context(crate::SurfaceContext::default());
        flat_override_col.push(51, flat_override_out);
        assert!(flat_override_col.backdrops.is_empty());
        assert_eq!(flat_override_col.primitives[0].shadow_blur, 0);
        assert_eq!(flat_override_col.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn selected_feature_card_keeps_static_border_and_emits_outset_outline() {
        let rect = Rect::new(20.0, 30.0, 280.0, 84.0);
        let idle_desc = FeatureCardDesc::new("Icons", "Unified icon system", FluentIcon::Sparkles)
            .with_rect(rect);
        let selected_desc = idle_desc.clone().selected(true);

        let idle_out = emit_feature_card(52, &idle_desc, ControlState::default(), &[], &[]);
        let sel_out = emit_feature_card(53, &selected_desc, ControlState::default(), &[], &[]);

        // 选中态与空闲态保持相同的静态 1.0px 结构边，绝不向内增厚。
        assert_eq!(idle_out.surfaces[0].border_width_override, Some(1.0));
        assert_eq!(sel_out.surfaces[0].border_width_override, Some(1.0));
        assert_eq!(
            idle_out.surfaces[0].border_override,
            sel_out.surfaces[0].border_override
        );
        assert_eq!(idle_out.primitives.len(), sel_out.primitives.len());

        // 选中态选框为纯外扩 PrimType::Stroke，内沿紧贴卡片外边界。
        let outline = sel_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::data::PrimType::Stroke)
            .expect("selected feature card must emit outset outline");
        assert_eq!(outline.border_token_or_tex, u32::from(Token::PRIMARY.raw()));
        assert_eq!(outline.border_width, unbound_math::f16::f32_to_f16(1.5));
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (rect.origin.x - 1.5)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (rect.origin.y - 1.5)).abs() < 1e-3);
        assert!((outline.size[0] - (rect.size.x + 3.0)).abs() < 1e-3);
        assert!((outline.size[1] - (rect.size.y + 3.0)).abs() < 1e-3);
        assert_eq!(
            outline.corner_radii,
            unbound_math::f16::pack_radii([selected_desc.radius + 1.5; 4])
        );

        let idle_outline = idle_out
            .primitives
            .iter()
            .find(|p| p.prim_type() == unbound_gpu::data::PrimType::Stroke)
            .expect("idle feature card keeps constant stroke slot");
        assert_eq!(idle_outline.opacity(), 0.0);
    }

    #[test]
    fn icon_button_supports_fluent_color_and_duotone_with_stable_shape_across_24_states() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::{DuotonePreset, FluentColorIcon, IconAtlas, IconSource};

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let color_btn = IconButtonDesc::new(FluentColorIcon::Settings, "Settings").with_rect(rect);
        let duotone_btn =
            IconButtonDesc::new(DuotonePreset::NavigationPane, "Navigation").with_rect(rect);

        assert_eq!(
            color_btn.icon,
            WidgetIcon::fluent_color(FluentColorIcon::Settings)
        );
        assert_eq!(
            duotone_btn.icon,
            WidgetIcon::duotone_source(DuotonePreset::NavigationPane)
        );

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        for (desc, expected_prim_type, expected_resolved_prims) in [
            (&color_btn, PrimType::Image, 2usize),
            (&duotone_btn, PrimType::Glyph, 3usize),
        ] {
            let mut raw_counts = Vec::with_capacity(24);
            let mut icon_counts = Vec::with_capacity(24);
            let mut resolved_counts = Vec::with_capacity(24);

            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let state = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let mut out = emit_icon_button(99, desc, state);
                            raw_counts.push(out.primitives.len());
                            icon_counts.push(out.icons.len());
                            assert_eq!(out.icons.len(), 1);
                            if matches!(expected_prim_type, PrimType::Image) {
                                assert_eq!(
                                    out.icons[0].source,
                                    IconSource::fluent_color(FluentColorIcon::Settings)
                                );
                            }
                            IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                                &mut out,
                                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                            );
                            resolved_counts.push(out.primitives.len());
                            assert_eq!(out.primitives[1].prim_type(), expected_prim_type);
                        }
                    }
                }
            }
            assert!(raw_counts.iter().all(|&c| c == 1));
            assert!(icon_counts.iter().all(|&c| c == 1));
            assert!(
                resolved_counts
                    .iter()
                    .all(|&c| c == expected_resolved_prims)
            );
        }
    }

    #[test]
    fn icon_motion_slot_bindings_enforce_tier_rig_and_four_state_suppression() {
        use unbound_anim::{
            AmbientLoopKind, EnterDelayToken, IconMotionOverride, IconMotionSpec, IconMotionTier,
            OneShotTrigger,
        };

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        // 1. 标准交互按钮统一 M3 封顶，默认按 `default_motion_profile()` 派生生命周期
        let normal_desc = IconButtonDesc::new(FluentIcon::MoreHorizontal, "More").with_rect(rect);
        let normal_out = emit_icon_button(1, &normal_desc, ControlState::default());
        let normal_binding = normal_out.icons[0]
            .motion_slot
            .expect("normal IconButton must carry M3 binding");
        assert_eq!(normal_binding.max_tier(), IconMotionTier::M3);
        assert!(matches!(
            normal_binding.spec,
            IconMotionSpec::OneShot {
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Gentle,
                easing: EasingToken::Linear,
                ..
            }
        ));

        // Home 默认走 Bounce（首尾归零单程包络 -> PlayOnce），RotateCcw 默认走 Spin CCW（PlayOnce）
        for icon in [FluentIcon::Home, FluentIcon::RotateCcw] {
            let desc = IconButtonDesc::new(icon, "Action").with_rect(rect);
            let out = emit_icon_button(11, &desc, ControlState::default());
            let binding = out.icons[0].motion_slot.expect("default profile binding");
            assert_eq!(binding.max_tier(), IconMotionTier::M3);
            assert!(matches!(
                binding.spec,
                IconMotionSpec::OneShot {
                    trigger: OneShotTrigger::HoverEnter,
                    playback: OneShotPlayback::PlayOnce,
                    ..
                }
            ));
        }

        let settings_desc = IconButtonDesc::new(FluentIcon::Settings, "Settings").with_rect(rect);
        let settings_out = emit_icon_button(2, &settings_desc, ControlState::default());
        let settings_binding = settings_out.icons[0]
            .motion_slot
            .expect("Settings IconButton must carry M3 rig binding");
        assert_eq!(settings_binding.max_tier(), IconMotionTier::M3);
        assert!(matches!(
            settings_binding.spec,
            IconMotionSpec::OneShot {
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Moderate,
                easing: EasingToken::Linear,
                ..
            }
        ));

        // Refresh / RotateCw / Sync 放行悬停单次旋转（M3 OneShot::PlayOnce），仍严禁升级为 M4 悬停循环
        for spin_icon in [FluentIcon::Refresh, FluentIcon::RotateCw, FluentIcon::Sync] {
            let spin_src = IconSource::fluent(spin_icon);
            assert!(is_m3_hover_motion_rig(&spin_src));
            assert!(is_hover_one_shot_spin_rig(&spin_src));
            let refresh_desc = IconButtonDesc::new(spin_icon, "Refresh").with_rect(rect);
            let refresh_out = emit_icon_button(3, &refresh_desc, ControlState::default());
            let refresh_binding = refresh_out.icons[0].motion_slot.expect("Refresh binding");
            assert_eq!(refresh_binding.max_tier(), IconMotionTier::M3);
            assert!(matches!(
                refresh_binding.spec,
                IconMotionSpec::OneShot {
                    trigger: OneShotTrigger::HoverEnter,
                    playback: OneShotPlayback::PlayOnce,
                    ..
                }
            ));
        }

        // DuotonePreset 与 CustomIconRig 均放行 M3 悬停 Rig 判定
        assert!(is_m3_hover_motion_rig(&IconSource::duotone(
            DuotonePreset::Sort
        )));
        let custom_rig =
            CustomIconRig::builder().with_layer(unbound_icons::CustomIconRigLayer::from_path(
                unbound_icons::PathIconSource::new("M4 10H16", unbound_icons::RIG_VIEW_BOX_20)
                    .with_stroke(1.5),
            ));
        assert!(is_m3_hover_motion_rig(&IconSource::rig(custom_rig.clone())));
        let rig_desc =
            IconButtonDesc::new(WidgetIcon::custom_rig(custom_rig), "Custom").with_rect(rect);
        let rig_out = emit_icon_button(30, &rig_desc, ControlState::default());
        let rig_binding = rig_out.icons[0].motion_slot.expect("CustomRig binding");
        assert_eq!(rig_binding.max_tier(), IconMotionTier::M3);
        assert!(matches!(
            rig_binding.spec,
            IconMotionSpec::OneShot {
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Expressive,
                easing: EasingToken::Linear,
                ..
            }
        ));

        // 显式 `.with_duration(...)` 优先采用建议时长
        let custom_rig_moderate = CustomIconRig::builder()
            .with_duration(DurationToken::Moderate)
            .with_layer(unbound_icons::CustomIconRigLayer::from_path(
                unbound_icons::PathIconSource::new("M4 10H16", unbound_icons::RIG_VIEW_BOX_20)
                    .with_stroke(1.5),
            ));
        let rig_mod_desc =
            IconButtonDesc::new(WidgetIcon::custom_rig(custom_rig_moderate), "CustomMod")
                .with_rect(rect);
        let rig_mod_out = emit_icon_button(31, &rig_mod_desc, ControlState::default());
        let rig_mod_binding = rig_mod_out.icons[0]
            .motion_slot
            .expect("CustomRig moderate binding");
        assert!(matches!(
            rig_mod_binding.spec,
            IconMotionSpec::OneShot {
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Moderate,
                easing: EasingToken::Linear,
                ..
            }
        ));

        // 2. selected == true 抑制重复悬停入场，保留 Press 触感
        let selected_state = ControlState {
            selected: true,
            ..ControlState::default()
        };
        let selected_out = emit_icon_button(4, &normal_desc, selected_state);
        let selected_binding = selected_out.icons[0].motion_slot.expect("selected binding");
        assert!(matches!(
            selected_binding.spec,
            IconMotionSpec::OneShot {
                trigger: OneShotTrigger::Press,
                ..
            }
        ));

        // 3. disabled == true 100% 强制归零 M0 且保持 Stable Shape
        let disabled_state = ControlState {
            disabled: true,
            ..ControlState::default()
        };
        let disabled_out = emit_icon_button(5, &settings_desc, disabled_state);
        assert_eq!(disabled_out.icons.len(), settings_out.icons.len());
        let disabled_binding = disabled_out.icons[0].motion_slot.expect("disabled M0 slot");
        assert_eq!(disabled_binding.max_tier(), IconMotionTier::M0);
        assert_eq!(disabled_binding.override_mode, IconMotionOverride::Disabled);

        // 4. 高密度行内按钮硬封顶 M1 + EnterDelayToken::Intent
        let m1 = icon_motion_m1_dense(10, Some(99), false, false);
        assert_eq!(m1.max_tier(), IconMotionTier::M1);
        assert_eq!(m1.trigger_node, Some(99));
        assert!(matches!(
            m1.spec,
            IconMotionSpec::OneShot {
                enter_delay: EnterDelayToken::Intent,
                ..
            }
        ));

        // 5. M4 真实进行态严禁悬停，disabled 时强制 M0
        let m4 = icon_motion_active_loop(20, None, false);
        assert_eq!(m4.max_tier(), IconMotionTier::M4);
        assert_eq!(m4.state_target, Some(1.0));
        assert!(matches!(
            m4.spec,
            IconMotionSpec::AmbientLoop {
                kind: AmbientLoopKind::ActiveStateLoop,
                ..
            }
        ));
        let m4_disabled = icon_motion_active_loop(20, None, true);
        assert_eq!(m4_disabled.max_tier(), IconMotionTier::M0);
        assert_eq!(m4_disabled.override_mode, IconMotionOverride::Disabled);
    }

    #[test]
    fn widgets_cross_role_m0_m4_bindings_comply_with_frozen_inventory() {
        use unbound_anim::{
            AmbientLoopKind, EnterDelayToken, IconMotionOverride, IconMotionSpec, IconMotionTier,
        };
        use unbound_icons::AnimatedIconPreset;

        // R4: ThemeModeToggle 走 M2 StateMorph，disabled 强制 M0
        let mut toggle_desc = crate::theme_mode_toggle::ThemeModeToggleDesc::new(
            unbound_theme::ThemePreference::Dark,
            unbound_theme::ThemeKind::Dark,
        );
        let toggle_rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let toggle_out =
            crate::theme_mode_toggle::emit_theme_mode_toggle(10, &toggle_desc, toggle_rect, None);
        let toggle_binding = toggle_out.icons[0].motion_slot.expect("ThemeModeToggle M2");
        assert_eq!(toggle_binding.max_tier(), IconMotionTier::M2);
        assert!(matches!(
            toggle_binding.spec,
            IconMotionSpec::StateMorph { .. }
        ));
        toggle_desc.state.disabled = true;
        let toggle_dis =
            crate::theme_mode_toggle::emit_theme_mode_toggle(10, &toggle_desc, toggle_rect, None);
        assert_eq!(
            toggle_dis.icons[0].motion_slot.unwrap().max_tier(),
            IconMotionTier::M0
        );

        // R5: SettingsCard 左侧图标硬锁 M0，右侧跳转箭头走标准交互槽位 M3 封顶
        let card_desc = crate::settings_card::SettingsCardDesc::new(
            Rect::new(0.0, 0.0, 320.0, 64.0),
            "Appearance",
        )
        .with_icon(FluentIcon::Settings)
        .click_enabled(true);
        let card_out = crate::settings_card::emit_settings_card(
            11,
            &card_desc,
            ControlState::default(),
            &[],
            &[],
            &[],
        );
        assert_eq!(card_out.icons.len(), 2);
        assert!(card_out.icons[0].motion_slot.is_none());
        assert_eq!(
            card_out.icons[1].motion_slot.unwrap().max_tier(),
            IconMotionTier::M3
        );

        // R6: PathPickerDropZone disabled 强制归零 M0
        let pp_desc = crate::path_picker::PathPickerDropZoneDesc {
            rect: Rect::new(0.0, 0.0, 240.0, 32.0),
            mode: crate::path_picker::PathPickerMode::File,
            visual_state: crate::path_picker::PathPickerDropVisualState::Standby,
            description: None,
            placeholder: String::new(),
            labels: crate::path_picker::PathPickerLabels::default(),
            radius: 4.0,
            z: 0,
        };
        let mut pp_glyphs = [];
        let pp_out = crate::path_picker::emit_path_picker_drop_zone(
            12,
            &pp_desc,
            ControlState {
                disabled: true,
                ..ControlState::default()
            },
            &mut pp_glyphs,
        );
        let pp_binding = pp_out.icons[0].motion_slot.expect("PathPicker slot");
        assert_eq!(pp_binding.max_tier(), IconMotionTier::M0);
        assert_eq!(pp_binding.override_mode, IconMotionOverride::Disabled);

        // R9: Alert 严重级别图标硬锁 M0（内置复制按钮独立走 M3）
        let alert_desc = crate::alert::AlertDesc::new(
            Rect::new(0.0, 0.0, 320.0, 48.0),
            crate::alert::Severity::Warning,
            "Warning",
        )
        .with_icon(FluentIcon::Warning);
        let alert_out = crate::alert::emit_alert(13, &alert_desc, &[], ControlState::default());
        assert_eq!(alert_out.icons.len(), 2);
        assert!(alert_out.icons[0].motion_slot.is_none());
        assert_eq!(
            alert_out.icons[1].motion_slot.unwrap().max_tier(),
            IconMotionTier::M3
        );

        // R10: AnimatedIcon Spinner 走 M4 ActiveStateLoop，非循环预设默认 M0
        let mut spin_desc =
            crate::animated_icon::AnimatedIconDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0));
        spin_desc.preset = AnimatedIconPreset::Spinner;
        spin_desc.progress = 0.5;
        let spin_out =
            crate::animated_icon::emit_animated_icon(14, &spin_desc, ControlState::default());
        let spin_binding = spin_out.icons[0].motion_slot.expect("Spinner M4");
        assert_eq!(spin_binding.max_tier(), IconMotionTier::M4);
        assert!(matches!(
            spin_binding.spec,
            IconMotionSpec::AmbientLoop {
                kind: AmbientLoopKind::ActiveStateLoop,
                ..
            }
        ));
        let mut check_desc =
            crate::animated_icon::AnimatedIconDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0));
        check_desc.preset = AnimatedIconPreset::CheckmarkDraw;
        check_desc.progress = 1.0;
        let check_out =
            crate::animated_icon::emit_animated_icon(15, &check_desc, ControlState::default());
        assert!(check_out.icons[0].motion_slot.is_none());

        // R10: BitmapIcon 底层原语硬锁 M0
        let bmp_desc = crate::bitmap_icon::BitmapIconDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0));
        let bmp_out = crate::bitmap_icon::emit_bitmap_icon(16, &bmp_desc, ControlState::default());
        assert!(bmp_out.icons.iter().all(|cmd| cmd.motion_slot.is_none()));

        // R2: Toolbar 按钮带 Intent(40ms) 防抖
        let tb_binding = icon_motion_action(
            0,
            &IconSource::fluent(FluentIcon::Delete),
            None,
            EnterDelayToken::Intent,
            false,
            false,
            IconMotionOverride::Default,
        );
        assert_eq!(tb_binding.max_tier(), IconMotionTier::M3);
        assert!(matches!(
            tb_binding.spec,
            IconMotionSpec::OneShot {
                enter_delay: EnterDelayToken::Intent,
                ..
            }
        ));
    }
}
