//! 语义目标锚点注册表与轻量聚焦脉冲高亮（Guidance Anchor & Focus Pulse）。
//!
//! 面向搜索跳转、深链定位与后续强引导漫游提供统一的纯内存基础设施：
//! - [`TargetAnchorRegistry`]：按稳定语义标识（`target_id`）每帧上报并查询实时 [`Rect`]，
//!   对缺失、已卸载、跨帧过期或退化矩形一律安全降级为 `None`；
//! - [`FocusPulseState`] / [`emit_focus_pulse`]：渲染 `1.5–2.0s` 柔和强调色外框脉冲，
//!   严禁插入全屏遮罩、严禁锁屏、严禁拦截鼠标/键盘命中测试，并在超时、交互目标或切页时自动消退。

use std::collections::BTreeMap;

use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_math::Rect;
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive::outlined;

/// 轻量聚焦脉冲默认持续时长（秒），位于 `1.5–2.0s` 规范区间内。
pub const DEFAULT_FOCUS_PULSE_DURATION_SECS: f32 = 1.8;

/// 轻量聚焦脉冲允许的最短持续时长（秒）。
pub const MIN_FOCUS_PULSE_DURATION_SECS: f32 = 1.5;

/// 轻量聚焦脉冲允许的最长持续时长（秒）。
pub const MAX_FOCUS_PULSE_DURATION_SECS: f32 = 2.0;

/// 轻量聚焦脉冲默认描边线宽（逻辑像素）。
pub const FOCUS_PULSE_BORDER_WIDTH: f32 = 2.5;

/// 轻量聚焦脉冲相对目标矩形向外扩展的间距（逻辑像素）。
pub const FOCUS_PULSE_OUTSET_PX: f32 = 2.0;

/// 轻量聚焦脉冲默认圆角半径（逻辑像素）。
pub const FOCUS_PULSE_CORNER_RADIUS: f32 = 6.0;

/// 轻量聚焦脉冲默认绘制层级（高于常规内容，低于强引导模态浮层 `900`）。
pub const FOCUS_PULSE_DEFAULT_Z: u16 = 850;

/// 单条已上报的语义目标锚点记录。
#[derive(Clone, Copy, Debug, PartialEq)]
struct AnchorEntry {
    /// 最近一次布局阶段上报的实时矩形。
    rect: Rect,
    /// 上报时所属的帧代际号（用于防止跨帧复用过期矩形）。
    frame: u64,
}

/// 校验矩形是否有限且具备正宽高，避免产出零尺寸或 NaN 错位高亮框。
#[inline]
fn is_valid_rect(rect: Rect) -> bool {
    let x = rect.origin.x;
    let y = rect.origin.y;
    let w = rect.width();
    let h = rect.height();
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

/// 语义目标锚点注册表（纯内存、每帧代际隔离）。
///
/// 布局发射阶段通过 [`Self::register`] 上报当前帧可见控件的 [`Rect`]；
/// 查询阶段通过 [`Self::resolve`] 仅返回当前帧有效矩形，缺失或已卸载目标安全返回 `None`。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TargetAnchorRegistry {
    /// 当前帧代际号，每次调用 [`Self::begin_frame`] 递增。
    frame: u64,
    /// `target_id` 到最新锚点记录的有序映射。
    entries: BTreeMap<String, AnchorEntry>,
}

impl TargetAnchorRegistry {
    /// 创建空的语义目标锚点注册表。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回当前帧代际号。
    #[must_use]
    pub const fn frame(&self) -> u64 {
        self.frame
    }

    /// 开启新帧：递增帧代际号，使上一帧未重新上报的目标立即失效并被安全降级。
    pub fn begin_frame(&mut self) {
        self.frame = self.frame.saturating_add(1);
    }

    /// 上报指定语义目标在当前帧的布局矩形。
    ///
    /// - 若矩形合法（坐标有限且宽高均大于 `0`），写入或覆盖记录并返回 `true`；
    /// - 若矩形非法/退化，移除该目标的旧记录（避免残留错位框）并返回 `false`。
    pub fn register(&mut self, target_id: impl Into<String>, rect: Rect) -> bool {
        let id = target_id.into();
        if !is_valid_rect(rect) {
            self.entries.remove(&id);
            return false;
        }
        self.entries.insert(
            id,
            AnchorEntry {
                rect,
                frame: self.frame,
            },
        );
        true
    }

    /// 查询指定语义目标在当前帧的实时矩形。
    ///
    /// 目标不存在、已卸载、未在当前帧重新上报或矩形非法时返回 `None`。
    #[must_use]
    pub fn resolve(&self, target_id: &str) -> Option<Rect> {
        let entry = self.entries.get(target_id)?;
        if entry.frame == self.frame && is_valid_rect(entry.rect) {
            Some(entry.rect)
        } else {
            None
        }
    }

    /// 判断指定语义目标在当前帧是否具备有效矩形。
    #[must_use]
    pub fn contains(&self, target_id: &str) -> bool {
        self.resolve(target_id).is_some()
    }

    /// 显式移除指定语义目标的锚点记录。
    pub fn remove(&mut self, target_id: &str) -> Option<Rect> {
        self.entries.remove(target_id).map(|e| e.rect)
    }

    /// 清理所有早于当前帧代际号的过期锚点记录。
    pub fn clear_stale(&mut self) {
        let current = self.frame;
        self.entries.retain(|_, entry| entry.frame == current);
    }

    /// 清空全部已注册锚点。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// 返回当前帧有效的锚点数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.frame == self.frame && is_valid_rect(entry.rect))
            .count()
    }

    /// 判断当前帧是否没有任何有效锚点。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 轻量聚焦脉冲的视觉与时长配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusPulseConfig {
    /// 总持续时长（秒），会自动钳制在 `1.5..=2.0` 区间。
    pub duration_secs: f32,
    /// 外框相对目标矩形的外扩间距（逻辑像素）。
    pub outset_px: f32,
    /// 外框描边线宽（逻辑像素）。
    pub border_width: f32,
    /// 外框圆角半径（逻辑像素）。
    pub corner_radius: f32,
    /// 总时长内的脉冲呼吸周期数。
    pub cycles: f32,
    /// 脉冲描边使用的主题令牌（默认 `Token::ACCENT`）。
    pub token: Token,
    /// 脉冲描边的 z-index。
    pub z: u16,
}

impl Default for FocusPulseConfig {
    fn default() -> Self {
        Self {
            duration_secs: DEFAULT_FOCUS_PULSE_DURATION_SECS,
            outset_px: FOCUS_PULSE_OUTSET_PX,
            border_width: FOCUS_PULSE_BORDER_WIDTH,
            corner_radius: FOCUS_PULSE_CORNER_RADIUS,
            cycles: 2.0,
            token: Token::ACCENT,
            z: FOCUS_PULSE_DEFAULT_Z,
        }
    }
}

impl FocusPulseConfig {
    /// 设置脉冲持续时长（非有限值回退默认 `1.8s`，有限值钳制至 `1.5..=2.0s`）。
    #[must_use]
    pub fn with_duration_secs(mut self, duration_secs: f32) -> Self {
        self.duration_secs = clamp_pulse_duration(duration_secs);
        self
    }

    /// 设置脉冲主题颜色令牌。
    #[must_use]
    pub const fn with_token(mut self, token: Token) -> Self {
        self.token = token;
        self
    }

    /// 设置脉冲描边线宽（非有限值或非正数时保持原值）。
    #[must_use]
    pub fn with_border_width(mut self, border_width: f32) -> Self {
        if border_width.is_finite() && border_width > 0.0 {
            self.border_width = border_width;
        }
        self
    }

    /// 设置脉冲 z-index。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

/// 将脉冲时长规范化到 `[1.5, 2.0]` 秒区间。
#[inline]
fn clamp_pulse_duration(secs: f32) -> f32 {
    if !secs.is_finite() {
        return DEFAULT_FOCUS_PULSE_DURATION_SECS;
    }
    secs.clamp(MIN_FOCUS_PULSE_DURATION_SECS, MAX_FOCUS_PULSE_DURATION_SECS)
}

/// 轻量聚焦脉冲的消退原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FocusPulseDismissReason {
    /// 脉冲已播放达到时长上限，自然消退。
    Timeout,
    /// 用户与目标控件发生交互，提前打断消退。
    TargetInteraction,
    /// 页面或子页面路由发生切换，立即消退。
    RouteChanged,
    /// 由调用方显式清除。
    Cleared,
}

/// 轻量聚焦脉冲的生命周期状态机。
///
/// 状态流转：
/// 1. [`Self::arm`]：导航或搜索命中后挂起目标，等待目标锚点 `Rect` 就绪；
/// 2. [`Self::start_if_ready`]：从 [`TargetAnchorRegistry`] 解析到有效 `Rect` 后正式启动计时；
/// 3. [`Self::tick`]：仅在已启动后推进时间，达到时长上限自动消退；
/// 4. [`Self::on_target_interaction`] / [`Self::on_route_changed`] / [`Self::clear`]：立即消退。
#[derive(Clone, Debug, PartialEq)]
pub struct FocusPulseState {
    /// 当前挂起或正在脉冲的目标语义 ID。
    target_id: Option<String>,
    /// 挂起/启动时绑定的路由标识（用于检测切页自动消退）。
    route_id: Option<u64>,
    /// 已播放时长（秒）。
    elapsed_secs: f32,
    /// 本次脉冲总持续时长（秒，保证落在 `1.5..=2.0`）。
    duration_secs: f32,
    /// 目标矩形就绪并已正式开始计时。
    started: bool,
    /// 最近一次消退原因（便于测试与诊断观察）。
    last_dismiss_reason: Option<FocusPulseDismissReason>,
}

impl Default for FocusPulseState {
    fn default() -> Self {
        Self {
            target_id: None,
            route_id: None,
            elapsed_secs: 0.0,
            duration_secs: DEFAULT_FOCUS_PULSE_DURATION_SECS,
            started: false,
            last_dismiss_reason: None,
        }
    }
}

impl FocusPulseState {
    /// 创建空闲的聚焦脉冲状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 挂起一次轻量聚焦脉冲请求，等待目标锚点 `Rect` 就绪后再开始计时。
    pub fn arm(
        &mut self,
        target_id: impl Into<String>,
        route_id: Option<u64>,
        config: &FocusPulseConfig,
    ) {
        self.target_id = Some(target_id.into());
        self.route_id = route_id;
        self.elapsed_secs = 0.0;
        self.duration_secs = clamp_pulse_duration(config.duration_secs);
        self.started = false;
        self.last_dismiss_reason = None;
    }

    /// 查询当前挂起/激活目标在 `registry` 中的实时矩形；
    /// 若矩形就绪且尚未开始计时，则自动启动脉冲并返回 `Some(rect)`。
    pub fn start_if_ready(&mut self, registry: &TargetAnchorRegistry) -> Option<Rect> {
        let target_id = self.target_id.as_deref()?;
        let rect = registry.resolve(target_id)?;
        self.started = true;
        Some(rect)
    }

    /// 直接以已知矩形标记脉冲就绪并启动计时（若矩形非法则安全返回 `false`）。
    pub fn start_with_rect(&mut self, rect: Rect) -> bool {
        if self.target_id.is_none() || !is_valid_rect(rect) {
            return false;
        }
        self.started = true;
        true
    }

    /// 推进脉冲动画时钟。
    ///
    /// - 未启动（等待目标矩形就绪）时不消耗播放时长，返回 `false`；
    /// - 已启动且仍在时长内，返回 `true`；
    /// - 达到或超过 `duration_secs` 时立即清零状态并记录 [`FocusPulseDismissReason::Timeout`]，返回 `false`。
    pub fn tick(&mut self, dt_secs: f32) -> bool {
        if !self.started || self.target_id.is_none() {
            return false;
        }
        if dt_secs.is_finite() && dt_secs > 0.0 {
            self.elapsed_secs += dt_secs;
        }
        if self.elapsed_secs >= self.duration_secs {
            self.dismiss(FocusPulseDismissReason::Timeout);
            return false;
        }
        true
    }

    /// 当用户与 `interacted_target_id` 发生交互时调用。
    ///
    /// 若与当前脉冲目标匹配则立即消退并返回 `true`。
    pub fn on_target_interaction(&mut self, interacted_target_id: &str) -> bool {
        if self.target_id.as_deref() == Some(interacted_target_id) {
            self.dismiss(FocusPulseDismissReason::TargetInteraction);
            return true;
        }
        false
    }

    /// 当当前页面/子页面路由变化时调用。
    ///
    /// 若新路由与绑定路由不同则立即消退并返回 `true`。
    pub fn on_route_changed(&mut self, new_route_id: u64) -> bool {
        if self.target_id.is_some() && self.route_id.is_some_and(|r| r != new_route_id) {
            self.dismiss(FocusPulseDismissReason::RouteChanged);
            return true;
        }
        false
    }

    /// 显式清除当前脉冲状态。
    pub fn clear(&mut self) {
        if self.target_id.is_some() {
            self.dismiss(FocusPulseDismissReason::Cleared);
        }
    }

    /// 是否已挂起（可能正在等待矩形就绪，或正在播放）。
    #[must_use]
    pub const fn is_armed(&self) -> bool {
        self.target_id.is_some()
    }

    /// 是否已启动并处于活跃脉冲播放中。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.target_id.is_some() && self.started && self.elapsed_secs < self.duration_secs
    }

    /// 返回当前挂起或激活的目标语义 ID。
    #[must_use]
    pub fn target_id(&self) -> Option<&str> {
        self.target_id.as_deref()
    }

    /// 返回挂起/启动时绑定的路由标识。
    #[must_use]
    pub const fn route_id(&self) -> Option<u64> {
        self.route_id
    }

    /// 返回已播放时长（秒）。
    #[must_use]
    pub const fn elapsed_secs(&self) -> f32 {
        self.elapsed_secs
    }

    /// 返回总持续时长（秒）。
    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration_secs
    }

    /// 返回最近一次消退原因。
    #[must_use]
    pub const fn last_dismiss_reason(&self) -> Option<FocusPulseDismissReason> {
        self.last_dismiss_reason
    }

    /// 计算当前帧柔和脉冲描边的不透明度（`0.0..=1.0`）。
    ///
    /// 使用平滑正弦呼吸叠加尾部淡出包络，保证启动柔和、末帧自然归零。
    #[must_use]
    pub fn pulse_opacity(&self, config: &FocusPulseConfig) -> f32 {
        if !self.is_active() || self.duration_secs <= 0.0 {
            return 0.0;
        }
        let t = (self.elapsed_secs / self.duration_secs).clamp(0.0, 1.0);
        let cycles = if config.cycles.is_finite() && config.cycles > 0.0 {
            config.cycles
        } else {
            2.0
        };
        let phase = t * cycles * core::f32::consts::TAU;
        // 在 [0.45, 1.0] 之间柔和呼吸，再乘以尾部淡出包络确保结束时平滑消失。
        let breath = 0.725 + 0.275 * phase.sin();
        let fade_out = 1.0 - t * t;
        (breath * fade_out).clamp(0.0, 1.0)
    }

    fn dismiss(&mut self, reason: FocusPulseDismissReason) {
        self.target_id = None;
        self.route_id = None;
        self.elapsed_secs = 0.0;
        self.started = false;
        self.last_dismiss_reason = Some(reason);
    }
}

/// 发射轻量聚焦脉冲高亮外框的纯视觉 [`WidgetOutput`]。
///
/// 硬约束：
/// - 零全屏半透明遮罩（仅绘制目标外扩描边）；
/// - 零命中区域（`hit: None`），所有指针事件完全穿透至目标控件；
/// - 不可聚焦（`focusable: false`），不抢夺或锁定键盘焦点；
/// - 目标矩形非法或脉冲未激活时安全返回空 [`WidgetOutput::default()`]。
#[must_use]
pub fn emit_focus_pulse(
    target_rect: Rect,
    state: &FocusPulseState,
    config: &FocusPulseConfig,
) -> WidgetOutput {
    if !state.is_active() || !is_valid_rect(target_rect) {
        return WidgetOutput::default();
    }
    let opacity = state.pulse_opacity(config);
    if opacity <= 0.0 {
        return WidgetOutput::default();
    }
    let outset = if config.outset_px.is_finite() && config.outset_px >= 0.0 {
        config.outset_px
    } else {
        FOCUS_PULSE_OUTSET_PX
    };
    let ring_rect = Rect::new(
        target_rect.origin.x - outset,
        target_rect.origin.y - outset,
        target_rect.width() + outset * 2.0,
        target_rect.height() + outset * 2.0,
    );
    let mut ring = outlined(
        ring_rect,
        config.corner_radius,
        Token::NONE,
        config.token,
        config.border_width,
        0.0,
        config.z,
    );
    ring.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(ring.depth_u16(), opacity);

    WidgetOutput {
        primitives: vec![ring],
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
}

/// 结合锚点注册表与脉冲状态机发射轻量聚焦脉冲高亮。
///
/// 当目标不存在、已卸载、跨帧过期或脉冲已消退时安全返回 `None`。
#[must_use]
pub fn emit_focus_pulse_for_target(
    registry: &TargetAnchorRegistry,
    state: &mut FocusPulseState,
    config: &FocusPulseConfig,
) -> Option<WidgetOutput> {
    let rect = state.start_if_ready(registry)?;
    let out = emit_focus_pulse(rect, state, config);
    if out.primitives.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_registry_registers_overwrites_and_degrades_safely() {
        let mut reg = TargetAnchorRegistry::new();
        assert!(reg.is_empty());
        assert_eq!(reg.resolve("missing.target"), None);

        let r1 = Rect::new(10.0, 20.0, 120.0, 40.0);
        assert!(reg.register("settings.item_a", r1));
        assert_eq!(reg.resolve("settings.item_a"), Some(r1));
        assert_eq!(reg.len(), 1);

        // 覆盖更新
        let r2 = Rect::new(30.0, 50.0, 180.0, 44.0);
        assert!(reg.register("settings.item_a", r2));
        assert_eq!(reg.resolve("settings.item_a"), Some(r2));

        // 退化矩形自动移除旧值并安全降级
        assert!(!reg.register("settings.item_a", Rect::new(0.0, 0.0, 0.0, 20.0)));
        assert_eq!(reg.resolve("settings.item_a"), None);
        assert!(!reg.register("settings.nan", Rect::new(f32::NAN, 0.0, 40.0, 40.0)));
        assert_eq!(reg.resolve("settings.nan"), None);
    }

    #[test]
    fn anchor_registry_invalidates_stale_entries_across_frames() {
        let mut reg = TargetAnchorRegistry::new();
        let rect = Rect::new(16.0, 32.0, 200.0, 48.0);
        assert!(reg.register("item.persisted", rect));
        assert!(reg.register("item.unmounted", rect));

        // 进入下一帧后仅重新上报仍挂载的目标
        reg.begin_frame();
        assert_eq!(reg.resolve("item.unmounted"), None);
        assert_eq!(reg.resolve("item.persisted"), None);
        assert!(reg.register("item.persisted", rect));
        assert_eq!(reg.resolve("item.persisted"), Some(rect));
        assert_eq!(reg.resolve("item.unmounted"), None);
        assert_eq!(reg.len(), 1);

        reg.clear_stale();
        assert_eq!(reg.remove("item.unmounted"), None);
    }

    #[test]
    fn focus_pulse_clamps_duration_and_waits_for_ready_rect() {
        let short_cfg = FocusPulseConfig::default().with_duration_secs(0.5);
        assert_eq!(short_cfg.duration_secs, MIN_FOCUS_PULSE_DURATION_SECS);
        let long_cfg = FocusPulseConfig::default().with_duration_secs(9.0);
        assert_eq!(long_cfg.duration_secs, MAX_FOCUS_PULSE_DURATION_SECS);
        let nan_cfg = FocusPulseConfig::default().with_duration_secs(f32::NAN);
        assert_eq!(nan_cfg.duration_secs, DEFAULT_FOCUS_PULSE_DURATION_SECS);

        let mut reg = TargetAnchorRegistry::new();
        let mut state = FocusPulseState::new();
        let cfg = FocusPulseConfig::default();

        state.arm("settings.target", Some(100), &cfg);
        assert!(state.is_armed());
        assert!(!state.is_active());
        // 目标矩形尚未就绪前 tick 不应消耗播放时长
        assert!(!state.tick(1.0));
        assert!(state.is_armed());
        assert_eq!(state.elapsed_secs(), 0.0);
        assert!(emit_focus_pulse_for_target(&reg, &mut state, &cfg).is_none());

        // 目标挂载并上报矩形后启动脉冲
        let rect = Rect::new(20.0, 40.0, 160.0, 36.0);
        reg.register("settings.target", rect);
        let out = emit_focus_pulse_for_target(&reg, &mut state, &cfg);
        assert!(out.is_some());
        assert!(state.is_active());

        // 自然播完后自动消退
        assert!(state.tick(1.0));
        assert!(state.is_active());
        assert!(!state.tick(1.0));
        assert!(!state.is_armed());
        assert!(!state.is_active());
        assert_eq!(
            state.last_dismiss_reason(),
            Some(FocusPulseDismissReason::Timeout)
        );
    }

    #[test]
    fn focus_pulse_dismisses_on_target_interaction_and_route_change() {
        let cfg = FocusPulseConfig::default();
        let mut state = FocusPulseState::new();
        state.arm("item.alpha", Some(1), &cfg);
        assert!(state.start_with_rect(Rect::new(0.0, 0.0, 100.0, 32.0)));

        // 无关目标交互与相同路由不会打断
        assert!(!state.on_target_interaction("item.beta"));
        assert!(!state.on_route_changed(1));
        assert!(state.is_active());

        // 目标交互立即消退
        assert!(state.on_target_interaction("item.alpha"));
        assert!(!state.is_armed());
        assert_eq!(
            state.last_dismiss_reason(),
            Some(FocusPulseDismissReason::TargetInteraction)
        );

        // 切页立即消退
        state.arm("item.gamma", Some(1), &cfg);
        assert!(state.start_with_rect(Rect::new(0.0, 0.0, 100.0, 32.0)));
        assert!(state.on_route_changed(2));
        assert!(!state.is_armed());
        assert_eq!(
            state.last_dismiss_reason(),
            Some(FocusPulseDismissReason::RouteChanged)
        );
    }

    #[test]
    fn emit_focus_pulse_has_no_scrim_no_hit_and_is_not_focusable() {
        let cfg = FocusPulseConfig::default();
        let mut state = FocusPulseState::new();
        let target = Rect::new(40.0, 60.0, 200.0, 48.0);
        state.arm("settings.card", Some(7), &cfg);
        assert!(state.start_with_rect(target));

        let out = emit_focus_pulse(target, &state, &cfg);
        // 仅绘制一条强调色外框描边，无全屏遮罩
        assert_eq!(out.primitives.len(), 1);
        assert!(out.hit.is_none());
        assert!(out.a11y.is_none());
        assert!(!out.focusable);
        assert!(out.surfaces.is_empty());

        let prim = &out.primitives[0];
        assert_eq!(prim.fill_token_or_uv, u32::from(Token::NONE.raw()));
        assert_eq!(prim.border_token_or_tex, u32::from(Token::ACCENT.raw()));
        assert_eq!(prim.local_pos[0], target.origin.x - cfg.outset_px);
        assert_eq!(prim.local_pos[1], target.origin.y - cfg.outset_px);
        assert_eq!(prim.size[0], target.width() + cfg.outset_px * 2.0);
        assert_eq!(prim.size[1], target.height() + cfg.outset_px * 2.0);
    }
}
