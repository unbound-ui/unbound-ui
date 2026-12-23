//! 单窗口同宿启动画面生命周期（Launch Splash）。
//!
//! 解决桌面应用冷启动首帧白屏、闪烁与异步初始化等待体验：
//! - 主窗口初始隐藏，待首帧启动画面渲染提交后再显示，彻底消除白屏；
//! - 支持双阶段就绪：线程安全 [`StartupHandle::mark_ready`] 或应用层首帧就绪回调；
//! - 内置最短防闪烁驻留（`min_duration`）、最大超时兜底（`max_timeout`）与平滑淡出（`fade_duration`）；
//! - 尊重操作系统减弱动态效果偏好（`unbound_platform::prefers_reduced_motion()`）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use unbound_anim::{MotionCategory, MotionPolicy};

use unbound_gpu::ImageChannelMask;
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform, PrimFlags,
    PrimType, SubElement,
};
use unbound_math::{Vec2, f16};
use unbound_theme::Token;

use crate::i18n::global_locale;

#[allow(dead_code)]
mod app_strings {
    include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));
}

type WakerFn = Arc<dyn Fn() + Send + Sync>;

/// 跨线程事件循环唤醒句柄，用于从后台初始化线程唤醒窗口推进启动画面或重绘。
#[derive(Clone, Default)]
pub struct WakeHandle {
    inner: Arc<Mutex<Option<WakerFn>>>,
}

impl std::fmt::Debug for WakeHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WakeHandle").finish_non_exhaustive()
    }
}

impl WakeHandle {
    /// 创建一个尚未绑定事件循环的唤醒句柄。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 绑定底层平台唤醒回调。
    pub fn set(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = Some(waker);
        }
    }

    /// 从任意线程唤醒窗口事件循环并调度重绘。
    pub fn wake(&self) {
        if let Ok(guard) = self.inner.lock() {
            if let Some(waker) = guard.as_ref() {
                waker();
            }
        }
    }
}

/// 启动画面背景呈现策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplashBackground {
    /// 继承窗口当前后景（Mica 生效时透出云母材质，不支持时自动退回不透明主题底色）。
    #[default]
    InheritBackdrop,
    /// 强制使用不透明主题表面底色（`Token::SURFACE`）。
    OpaqueSurface,
}

/// 单窗口同宿启动画面配置。
#[derive(Clone, Debug, PartialEq)]
pub struct SplashConfig {
    /// 是否启用框架默认启动画面（ADR-0070：默认关闭 `false`，需 opt-in 显式调用 [`SplashConfig::enabled`] 开启）。
    pub enabled: bool,
    /// 默认居中应用图标的逻辑像素边长（默认 `128.0`）。
    pub icon_size: f32,
    /// 防闪烁最短展示时长（默认 `180ms`）。
    pub min_duration: Duration,
    /// 防止遗漏就绪信号导致永久卡死的最大超时兜底（默认 `5s`）。
    pub max_timeout: Duration,
    /// 启动画面向主界面切换的淡出过渡时长（默认 `180ms`）。
    pub fade_duration: Duration,
    /// 可选的底部状态副标题文本。
    pub subtitle: Option<String>,
    /// 是否在默认启动画面下方绘制轻量进度指示环。
    pub show_progress_ring: bool,
    /// 启动画面背景策略。
    pub background: SplashBackground,
}

impl Default for SplashConfig {
    fn default() -> Self {
        Self::disabled()
    }
}

impl SplashConfig {
    /// 构造禁用启动画面的默认配置（ADR-0070 演进：零白屏延迟显窗，首帧直出真实主壳）。
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            icon_size: 128.0,
            min_duration: Duration::from_millis(180),
            max_timeout: Duration::from_secs(5),
            fade_duration: Duration::from_millis(180),
            subtitle: None,
            show_progress_ring: false,
            background: SplashBackground::InheritBackdrop,
        }
    }

    /// 显式开启启动画面（保留 opt-in 能力，供需要长耗时异步启动初始化的应用使用）。
    #[must_use]
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            ..Self::disabled()
        }
    }
}

/// 线程安全的启动就绪句柄，可传入后台初始化线程在完成后唤醒主窗口切入主界面。
#[derive(Clone, Debug)]
pub struct StartupHandle {
    ready: Arc<AtomicBool>,
    wake: WakeHandle,
}

impl Default for StartupHandle {
    fn default() -> Self {
        Self::new(WakeHandle::new())
    }
}

impl StartupHandle {
    /// 创建尚未就绪的启动句柄，并绑定窗口唤醒器。
    #[must_use]
    pub fn new(wake: WakeHandle) -> Self {
        Self {
            ready: Arc::new(AtomicBool::new(false)),
            wake,
        }
    }

    /// 绑定底层平台唤醒回调，使外部线程调用 `mark_ready()` 时可立即唤醒窗口。
    pub fn bind_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        self.wake.set(waker);
    }

    /// 标记应用初始化已就绪并立即唤醒事件循环推进启动画面淡出。
    pub fn mark_ready(&self) {
        if !self.ready.swap(true, Ordering::AcqRel) {
            self.wake.wake();
        }
    }

    /// 查询是否已收到就绪标记。
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

/// 启动画面生命周期阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplashPhase {
    /// 正在展示启动画面（等待就绪与最短驻留期）。
    Showing,
    /// 正在从启动画面平滑淡出至主界面。
    FadingOut,
    /// 启动画面已结束，完全呈现主界面。
    Done,
}

/// 传递给自定义启动画面绘制回调的当前帧快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplashFrame {
    /// 当前生命周期阶段。
    pub phase: SplashPhase,
    /// 当前启动画面不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 自启动画面开始以来已经过的时长。
    pub elapsed: Duration,
    /// 已上传至 GPU 外部 Bindless 纹理槽的应用图标槽位（若有）。
    pub icon_slot: Option<u32>,
    /// 推荐的居中图标逻辑尺寸。
    pub icon_size: f32,
    /// 是否由最大超时兜底触发退出。
    pub timed_out: bool,
}

/// 单次状态推进结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SplashTickResult {
    /// 本次推进是否首次触发了最大超时兜底。
    pub just_timed_out: bool,
    /// 启动画面阶段或淡出进度是否要求继续重绘。
    pub needs_redraw: bool,
}

/// 纯 CPU 启动画面状态机（无窗口/GPU 依赖，支持确定性单元测试）。
#[derive(Clone, Debug)]
pub struct SplashController {
    config: SplashConfig,
    start: Instant,
    fade_start: Option<Instant>,
    phase: SplashPhase,
    motion_policy: MotionPolicy,
    timed_out: bool,
}

impl SplashController {
    /// 按显式 [`MotionPolicy`] 构造启动画面状态机（便于纯 CPU 确定性测试）。
    #[must_use]
    pub fn new(config: SplashConfig, start: Instant, motion_policy: MotionPolicy) -> Self {
        let phase = if config.enabled {
            SplashPhase::Showing
        } else {
            SplashPhase::Done
        };
        Self {
            config,
            start,
            fade_start: None,
            phase,
            motion_policy,
            timed_out: false,
        }
    }

    /// 自动读取操作系统减弱动态效果设置并构造状态机。
    #[must_use]
    pub fn with_system_motion(config: SplashConfig, start: Instant) -> Self {
        Self::new(
            config,
            start,
            MotionPolicy::new(unbound_platform::prefers_reduced_motion(), 1.0),
        )
    }

    /// 运行期同步四分类 [`MotionPolicy`]（消费 `MotionCategory::SurfaceFade`）。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
        if matches!(self.phase, SplashPhase::FadingOut)
            && policy.should_snap_for(MotionCategory::SurfaceFade, false)
        {
            self.phase = SplashPhase::Done;
        }
    }

    /// 返回当前生效的 [`MotionPolicy`]。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    /// 返回当前配置只读引用。
    #[must_use]
    pub const fn config(&self) -> &SplashConfig {
        &self.config
    }

    /// 返回当前阶段。
    #[must_use]
    pub const fn phase(&self) -> SplashPhase {
        self.phase
    }

    /// 启动画面是否仍处于活跃态（`Showing` 或 `FadingOut`）。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self.phase, SplashPhase::Done)
    }

    /// 是否处于纯启动等待阶段（尚未进入淡出）。
    #[must_use]
    pub const fn is_showing(&self) -> bool {
        matches!(self.phase, SplashPhase::Showing)
    }

    /// 当不透明启动画面（`SplashPhase::Showing`）完整覆盖屏幕时，跳过底层主界面帧构建与排版。
    #[must_use]
    pub const fn should_skip_underlying_frame(&self) -> bool {
        matches!(self.phase, SplashPhase::Showing)
    }

    /// 是否由最大超时兜底触发退出。
    #[must_use]
    pub const fn timed_out(&self) -> bool {
        self.timed_out
    }

    /// 当启动画面因最大超时兜底退出时，返回当前语种的可读提示文案；否则返回 `None`。
    #[must_use]
    pub fn timeout_message(&self) -> Option<&'static str> {
        if self.timed_out {
            Some(app_strings::AppDialogStrings::for_locale(global_locale()).splash_timeout_hint)
        } else {
            None
        }
    }

    /// 计算当前时刻的启动画面不透明度（`0.0..=1.0`）。
    #[must_use]
    pub fn opacity(&self, now: Instant) -> f32 {
        match self.phase {
            SplashPhase::Showing => 1.0,
            SplashPhase::Done => 0.0,
            SplashPhase::FadingOut => {
                let snap_fade = self
                    .motion_policy
                    .should_snap_for(MotionCategory::SurfaceFade, false);
                if snap_fade || self.config.fade_duration.is_zero() {
                    return 0.0;
                }
                let Some(fade_start) = self.fade_start else {
                    return 1.0;
                };
                let speed = self
                    .motion_policy
                    .effective_speed_for(MotionCategory::SurfaceFade);
                let elapsed = now.saturating_duration_since(fade_start).as_secs_f32() * speed;
                let total = self.config.fade_duration.as_secs_f32().max(f32::EPSILON);
                let t = (elapsed / total).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
                (1.0 - eased).clamp(0.0, 1.0)
            }
        }
    }

    /// 当窗口采用首帧延迟显示（`deferred_show_on_first_frame`）时，在窗口真正变为可见的时刻
    /// 重置最短驻留计时起点，避免 GPU 初始化与首帧渲染耗尽 `min_duration`。
    pub fn on_window_revealed(&mut self, now: Instant) {
        if matches!(self.phase, SplashPhase::Showing) {
            self.start = now;
        }
    }

    /// 推进一次启动画面状态机。
    pub fn tick(&mut self, now: Instant, handle_ready: bool, app_ready: bool) -> SplashTickResult {
        match self.phase {
            SplashPhase::Done => SplashTickResult::default(),
            SplashPhase::Showing => {
                let elapsed = now.saturating_duration_since(self.start);
                let ready = handle_ready || app_ready;
                let min_elapsed = elapsed >= self.config.min_duration;
                let timed_out_now =
                    !self.config.max_timeout.is_zero() && elapsed >= self.config.max_timeout;

                if (ready && min_elapsed) || timed_out_now {
                    let just_timed_out = timed_out_now && !ready && !self.timed_out;
                    if just_timed_out {
                        self.timed_out = true;
                        if self.config.subtitle.is_none() {
                            self.config.subtitle = Some(
                                app_strings::AppDialogStrings::for_locale(global_locale())
                                    .splash_timeout_hint
                                    .to_owned(),
                            );
                        }
                    }
                    if self
                        .motion_policy
                        .should_snap_for(MotionCategory::SurfaceFade, false)
                        || self.config.fade_duration.is_zero()
                    {
                        self.phase = SplashPhase::Done;
                    } else {
                        self.phase = SplashPhase::FadingOut;
                        self.fade_start = Some(now);
                    }
                    SplashTickResult {
                        just_timed_out,
                        needs_redraw: true,
                    }
                } else {
                    SplashTickResult {
                        just_timed_out: false,
                        needs_redraw: self.config.show_progress_ring,
                    }
                }
            }
            SplashPhase::FadingOut => {
                let speed = self
                    .motion_policy
                    .effective_speed_for(MotionCategory::SurfaceFade);
                let effective_dur = if (speed - 1.0).abs() <= f32::EPSILON {
                    self.config.fade_duration
                } else if speed > 0.0 {
                    Duration::from_secs_f64(
                        self.config.fade_duration.as_secs_f64() / f64::from(speed),
                    )
                } else {
                    Duration::ZERO
                };
                let done = self
                    .motion_policy
                    .should_snap_for(MotionCategory::SurfaceFade, false)
                    || self.config.fade_duration.is_zero()
                    || self
                        .fade_start
                        .is_none_or(|start| now.saturating_duration_since(start) >= effective_dur);
                if done {
                    self.phase = SplashPhase::Done;
                }
                SplashTickResult {
                    just_timed_out: false,
                    needs_redraw: true,
                }
            }
        }
    }

    /// 返回距离下一次状态迁移所需的等待时长（`None` 表示无需定时唤醒）。
    #[must_use]
    pub fn next_wake_delay(&self, now: Instant) -> Option<Duration> {
        match self.phase {
            SplashPhase::Done => None,
            SplashPhase::FadingOut => Some(Duration::from_millis(8)),
            SplashPhase::Showing => {
                let elapsed = now.saturating_duration_since(self.start);
                let mut soonest: Option<Duration> = None;
                if elapsed < self.config.min_duration {
                    soonest = Some(self.config.min_duration.saturating_sub(elapsed));
                }
                if !self.config.max_timeout.is_zero() && elapsed < self.config.max_timeout {
                    let rem = self.config.max_timeout.saturating_sub(elapsed);
                    soonest = Some(soonest.map_or(rem, |cur| cur.min(rem)));
                }
                if self.config.show_progress_ring {
                    let frame_step = Duration::from_millis(16);
                    soonest = Some(soonest.map_or(frame_step, |cur| cur.min(frame_step)));
                }
                soonest
            }
        }
    }

    /// 构造供绘制层消费的当前帧快照。
    #[must_use]
    pub fn frame_snapshot(&self, now: Instant, icon_slot: Option<u32>) -> SplashFrame {
        SplashFrame {
            phase: self.phase,
            opacity: self.opacity(now),
            elapsed: now.saturating_duration_since(self.start),
            icon_slot,
            icon_size: self.config.icon_size,
            timed_out: self.timed_out,
        }
    }

    /// 构造带最小图标边长保护（`>= 32.0`）的当前帧快照（兼容门面调用入口）。
    #[must_use]
    pub fn frame(&self, now: Instant, icon_slot: Option<u32>) -> SplashFrame {
        let mut snap = self.frame_snapshot(now, icon_slot);
        snap.icon_size = snap.icon_size.max(32.0);
        snap
    }
}

/// 将启动画面覆盖层图元（背景遮罩 + 居中双态应用图标）叠加到当前帧场景数据末尾。
///
/// 返回追加后的图元/变换/裁剪/载荷切片，不破坏底层应用增量缓存。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn compose_splash_overlay(
    base_primitives: &[GpuPrimitiveInstance],
    base_transforms: &[GpuTransform],
    base_clips: &[GpuClipNode],
    base_payloads: &[GpuPayload],
    viewport_logical: Vec2,
    backdrop_active: bool,
    config: &SplashConfig,
    opacity: f32,
    icon_slot: Option<u32>,
) -> (
    Vec<GpuPrimitiveInstance>,
    Vec<GpuTransform>,
    Vec<GpuClipNode>,
    Vec<GpuPayload>,
) {
    compose_splash_phase_overlay(
        base_primitives,
        base_transforms,
        base_clips,
        base_payloads,
        viewport_logical,
        backdrop_active,
        config,
        SplashPhase::FadingOut,
        opacity,
        icon_slot,
    )
}

/// 按当前启动画面阶段合成场景图元：
/// - `SplashPhase::Showing`：完全隔离底层主界面图元，仅绘制纯净启动背景与居中应用图标，避免主界面提前透出；
/// - `SplashPhase::FadingOut`：保留底层已就绪主界面，在上层将启动遮罩与居中图标按 `opacity`（`1.0 -> 0.0`）平滑淡出显露主界面。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn compose_splash_phase_overlay(
    base_primitives: &[GpuPrimitiveInstance],
    base_transforms: &[GpuTransform],
    base_clips: &[GpuClipNode],
    base_payloads: &[GpuPayload],
    viewport_logical: Vec2,
    backdrop_active: bool,
    config: &SplashConfig,
    phase: SplashPhase,
    opacity: f32,
    icon_slot: Option<u32>,
) -> (
    Vec<GpuPrimitiveInstance>,
    Vec<GpuTransform>,
    Vec<GpuClipNode>,
    Vec<GpuPayload>,
) {
    let showing_only = matches!(phase, SplashPhase::Showing);
    let mut primitives = if showing_only {
        Vec::with_capacity(2)
    } else {
        base_primitives.to_vec()
    };
    let mut transforms = if showing_only {
        Vec::with_capacity(1)
    } else {
        base_transforms.to_vec()
    };
    let clips = if showing_only {
        Vec::new()
    } else {
        base_clips.to_vec()
    };
    let mut payloads = if showing_only {
        Vec::with_capacity(1)
    } else {
        base_payloads.to_vec()
    };

    let alpha = opacity.clamp(0.0, 1.0);
    if alpha <= 0.001 || viewport_logical.x <= 1.0 || viewport_logical.y <= 1.0 {
        return (primitives, transforms, clips, payloads);
    }

    if transforms.is_empty() {
        transforms.push(GpuTransform::from_affine(unbound_math::Affine2::IDENTITY));
    }

    let z_base: u16 = 60_000;
    // 在 Showing 与 FadingOut 阶段保持一致：
    // - OpaqueSurface：始终绘制主题表面底色遮罩并随 opacity 平滑淡出；
    // - InheritBackdrop：窗口云母/后景材质激活时完全不绘制背景遮罩，让云母效果直接透出且淡出零黑/白闪；
    //   当窗口未启用或不支持后景材质时，自动退回主题表面底色并随 opacity 平滑淡出。
    let draw_bg = match config.background {
        SplashBackground::OpaqueSurface => true,
        SplashBackground::InheritBackdrop => !backdrop_active,
    };
    if draw_bg {
        let bg_alpha = alpha;
        primitives.push(GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [viewport_logical.x, viewport_logical.y],
            corner_radii: f16::pack_radii([0.0; 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: u32::from(Token::SURFACE.raw()),
            border_token_or_tex: u32::from(Token::NONE.raw()),
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z_base, bg_alpha),
            extra_payload_idx: 0,
        });
    }

    if let Some(slot) = icon_slot {
        let max_side = (viewport_logical.x.min(viewport_logical.y) * 0.6).max(0.0);
        let base_side = unbound_math::clamp_safe(config.icon_size, 32.0, max_side);
        let fade_scale = if matches!(phase, SplashPhase::FadingOut) {
            1.0 + (1.0 - alpha) * 0.06
        } else {
            1.0
        };
        let side = (base_side * fade_scale).round();
        let x = ((viewport_logical.x - side) * 0.5).round();
        let y = ((viewport_logical.y - side) * 0.5).round();
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload::image_with_channel(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
        ));
        primitives.push(GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [side, side],
            corner_radii: f16::pack_radii([0.0; 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: u32::from(Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::Image,
                BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z_base + 1, alpha),
            extra_payload_idx: payload_idx,
        });
    }

    (primitives, transforms, clips, payloads)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_respects_min_duration_and_fades_out() {
        let t0 = Instant::now();
        let cfg = SplashConfig {
            min_duration: Duration::from_millis(180),
            fade_duration: Duration::from_millis(180),
            ..SplashConfig::enabled()
        };
        let mut ctrl = SplashController::new(cfg, t0, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), SplashPhase::Showing);
        assert!((ctrl.opacity(t0) - 1.0).abs() < 1e-6);

        let _ = ctrl.tick(t0 + Duration::from_millis(50), true, false);
        assert_eq!(ctrl.phase(), SplashPhase::Showing);

        let t_fade = t0 + Duration::from_millis(180);
        let r = ctrl.tick(t_fade, true, false);
        assert!(r.needs_redraw);
        assert_eq!(ctrl.phase(), SplashPhase::FadingOut);

        let mid = ctrl.opacity(t_fade + Duration::from_millis(90));
        assert!(mid > 0.0 && mid < 1.0);

        let _ = ctrl.tick(t_fade + Duration::from_millis(180), true, false);
        assert_eq!(ctrl.phase(), SplashPhase::Done);
    }

    #[test]
    fn splash_on_window_revealed_resets_min_duration_start() {
        let t0 = Instant::now();
        let cfg = SplashConfig {
            min_duration: Duration::from_millis(200),
            fade_duration: Duration::from_millis(180),
            ..SplashConfig::enabled()
        };
        let mut ctrl = SplashController::new(cfg, t0, MotionPolicy::normal());
        let t_reveal = t0 + Duration::from_millis(350);
        ctrl.on_window_revealed(t_reveal);

        // 显窗后 100ms 仍未满 min_duration(200ms)，必须继续保持 Showing
        let early = ctrl.tick(t_reveal + Duration::from_millis(100), true, false);
        assert_eq!(ctrl.phase(), SplashPhase::Showing);
        assert!(!early.just_timed_out);

        // 显窗后满 200ms 才允许进入 FadingOut
        let after_min = ctrl.tick(t_reveal + Duration::from_millis(200), true, false);
        assert!(after_min.needs_redraw);
        assert_eq!(ctrl.phase(), SplashPhase::FadingOut);
    }

    #[test]
    fn splash_showing_phase_hides_base_primitives_and_fading_out_reveals_them() {
        let dummy = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [10.0, 10.0],
            size: [100.0, 40.0],
            corner_radii: f16::pack_radii([0.0; 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: u32::from(Token::SURFACE.raw()),
            border_token_or_tex: u32::from(Token::NONE.raw()),
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                PrimFlags::EMPTY.bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
            extra_payload_idx: 0,
        };
        let cfg = SplashConfig {
            background: SplashBackground::OpaqueSurface,
            ..SplashConfig::default()
        };

        // Showing 阶段严禁把主界面 base_primitives 混入场景
        let (showing_prims, _, _, _) = compose_splash_phase_overlay(
            &[dummy],
            &[],
            &[],
            &[],
            Vec2::new(1280.0, 800.0),
            true,
            &cfg,
            SplashPhase::Showing,
            1.0,
            Some(9),
        );
        assert_eq!(showing_prims.len(), 2);
        assert_eq!(showing_prims[1].border_token_or_tex, 9);

        // FadingOut 阶段保留底层主界面并在顶层叠加半透明遮罩与微放大图标
        let (fade_prims, _, _, _) = compose_splash_phase_overlay(
            &[dummy],
            &[],
            &[],
            &[],
            Vec2::new(1280.0, 800.0),
            true,
            &cfg,
            SplashPhase::FadingOut,
            0.5,
            Some(9),
        );
        assert_eq!(fade_prims.len(), 3);
        assert!(fade_prims[2].size[0] > cfg.icon_size);
    }

    #[test]
    fn splash_inherit_backdrop_omits_background_when_backdrop_active() {
        let dummy = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [10.0, 10.0],
            size: [100.0, 40.0],
            corner_radii: f16::pack_radii([0.0; 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: CLIP_NONE,
            fill_token_or_uv: u32::from(Token::SURFACE.raw()),
            border_token_or_tex: u32::from(Token::NONE.raw()),
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                PrimFlags::EMPTY.bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
            extra_payload_idx: 0,
        };
        let cfg = SplashConfig {
            background: SplashBackground::InheritBackdrop,
            ..SplashConfig::default()
        };

        // 云母/后景激活时，Showing 阶段仅绘制居中图标，不绘制黑/白背景遮罩
        let (showing_prims, _, _, _) = compose_splash_phase_overlay(
            &[dummy],
            &[],
            &[],
            &[],
            Vec2::new(2560.0, 1400.0),
            true,
            &cfg,
            SplashPhase::Showing,
            1.0,
            Some(9),
        );
        assert_eq!(showing_prims.len(), 1);
        assert_eq!(showing_prims[0].border_token_or_tex, 9);

        // 云母/后景激活时，FadingOut 阶段同样不绘制背景遮罩，仅保留主界面图元与淡出图标
        let (fade_prims, _, _, _) = compose_splash_phase_overlay(
            &[dummy],
            &[],
            &[],
            &[],
            Vec2::new(2560.0, 1400.0),
            true,
            &cfg,
            SplashPhase::FadingOut,
            0.5,
            Some(9),
        );
        assert_eq!(fade_prims.len(), 2);
        assert_eq!(fade_prims[1].border_token_or_tex, 9);

        // 窗口未启用云母/后景时，自动退回主题表面底色遮罩
        let (fallback_showing, _, _, _) = compose_splash_phase_overlay(
            &[dummy],
            &[],
            &[],
            &[],
            Vec2::new(1280.0, 800.0),
            false,
            &cfg,
            SplashPhase::Showing,
            1.0,
            Some(9),
        );
        assert_eq!(fallback_showing.len(), 2);
        assert_eq!(fallback_showing[1].border_token_or_tex, 9);
    }

    #[test]
    fn splash_overlay_appends_background_and_centered_icon() {
        let (prims, transforms, _, payloads) = compose_splash_overlay(
            &[],
            &[],
            &[],
            &[],
            Vec2::new(1280.0, 800.0),
            false,
            &SplashConfig::default(),
            1.0,
            Some(7),
        );
        assert_eq!(prims.len(), 2);
        assert_eq!(transforms.len(), 1);
        assert_eq!(payloads.len(), 1);
        assert_eq!(prims[1].border_token_or_tex, 7);
        assert_eq!(prims[1].size, [128.0, 128.0]);
    }

    #[test]
    fn default_splash_is_disabled_and_opt_in_skips_underlying_frame_while_showing() {
        let t0 = Instant::now();
        let default_cfg = SplashConfig::default();
        assert!(!default_cfg.enabled);
        let default_ctrl = SplashController::new(default_cfg, t0, MotionPolicy::normal());
        assert_eq!(default_ctrl.phase(), SplashPhase::Done);
        assert!(!default_ctrl.should_skip_underlying_frame());

        let opt_in_cfg = SplashConfig::enabled();
        assert!(opt_in_cfg.enabled);
        let mut opt_in_ctrl = SplashController::new(opt_in_cfg, t0, MotionPolicy::normal());
        assert_eq!(opt_in_ctrl.phase(), SplashPhase::Showing);
        assert!(opt_in_ctrl.should_skip_underlying_frame());

        let _ = opt_in_ctrl.tick(t0 + Duration::from_millis(180), true, false);
        assert_eq!(opt_in_ctrl.phase(), SplashPhase::FadingOut);
        assert!(!opt_in_ctrl.should_skip_underlying_frame());
    }

    #[test]
    fn splash_narrow_viewport_never_panics_on_icon_clamp() {
        let cfg = SplashConfig::enabled();
        for vp in [
            Vec2::new(64.0, 64.0),
            Vec2::new(32.0, 32.0),
            Vec2::new(10.0, 10.0),
            Vec2::ZERO,
        ] {
            let (prims, _, _, _) =
                compose_splash_overlay(&[], &[], &[], &[], vp, false, &cfg, 1.0, Some(7));
            if vp.x > 1.0 && vp.y > 1.0 {
                assert!(!prims.is_empty());
            } else {
                assert!(prims.is_empty());
            }
            for p in &prims {
                assert!(p.size[0].is_finite() && p.size[0] >= 0.0);
                assert!(p.size[1].is_finite() && p.size[1] >= 0.0);
            }
        }
    }

    #[test]
    fn splash_timeout_populates_readable_timeout_message() {
        let start = Instant::now();
        let mut cfg = SplashConfig::enabled();
        cfg.min_duration = Duration::from_millis(50);
        cfg.max_timeout = Duration::from_millis(200);
        cfg.fade_duration = Duration::from_millis(50);
        let mut ctrl = SplashController::new(cfg, start, MotionPolicy::new(false, 1.0));
        assert!(ctrl.timeout_message().is_none());
        assert!(ctrl.config().subtitle.is_none());

        let tick = ctrl.tick(start + Duration::from_millis(250), false, false);
        assert!(tick.just_timed_out);
        assert!(ctrl.timed_out());
        let msg = ctrl
            .timeout_message()
            .expect("timeout message must be present after max_timeout");
        assert!(!msg.trim().is_empty());
        assert_eq!(ctrl.config().subtitle.as_deref(), Some(msg));
    }
}
