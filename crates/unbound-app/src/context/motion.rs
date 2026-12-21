//! lang-allow: 中文注释与文档
//! `AppContext` 的 `motion` 域方法实现。

use crate::AppContext;

impl AppContext {
    /// 请求持续推进一帧过渡动画；通过内部可变性支持在只读 `draw(&self, ...)` 中零破坏调用（ADR-0107）。
    pub fn request_animation_frame(&self) {
        self.animation_requested.set(true);
    }

    /// 返回当前帧是否已收到动画保活请求。
    #[must_use]
    pub fn is_animation_requested(&self) -> bool {
        self.animation_requested.get()
    }

    /// 取出并重置动画保活请求标志。
    #[must_use]
    pub fn take_animation_requested(&self) -> bool {
        self.animation_requested.replace(false)
    }

    /// 配置框架级主题过渡（时长与开关；时长设为 `0` 表示强制瞬切）。
    pub fn set_theme_transition(&mut self, config: unbound_theme::ThemeTransitionConfig) {
        self.theme_transition = config;
    }

    /// 按毫秒数快捷设置框架级主题过渡时长（`0` 表示关闭过渡）。
    pub fn set_theme_transition_millis(&mut self, ms: u32) {
        self.theme_transition = unbound_theme::ThemeTransitionConfig::from_millis(ms);
    }

    /// 返回当前统一治理的全局 [`unbound_anim::MotionPolicy`]。
    #[must_use]
    pub const fn motion_policy(&self) -> unbound_anim::MotionPolicy {
        self.motion_policy
    }

    /// 结合系统减弱动画偏好解析 [`unbound_theme::MotionSettings`] 并注入 [`Self::motion_policy`]（单一注入闭环）。
    pub fn apply_motion_settings(&mut self, settings: &unbound_theme::MotionSettings) {
        let os_reduced = unbound_platform::prefers_reduced_motion();
        self.motion_policy = settings.resolve_policy(os_reduced);
    }

    /// 覆写全局 [`unbound_anim::MotionPolicy`]（保留总开关与四分类开关，自动钳制 `speed_scale` 至合法范围）。
    pub fn set_motion_policy(&mut self, policy: unbound_anim::MotionPolicy) {
        self.motion_policy = unbound_anim::MotionPolicy::with_categories(
            policy.enabled,
            policy.reduced_motion,
            policy.speed_scale,
            policy.categories,
        );
    }

    /// 返回当前是否开启减弱动画。
    #[must_use]
    pub const fn reduced_motion(&self) -> bool {
        self.motion_policy.reduced_motion
    }

    /// 返回当前全局窗口背景设置（含 `BackgroundMode::LiveMotion` 全屏 Vulkan 着色器配置）。
    #[must_use]
    pub const fn background_settings(&self) -> &unbound_theme::BackgroundSettings {
        &self.background_settings
    }

    /// 更新全局窗口背景设置；启用实时动效时自动请求下一帧推进以唤醒渲染节拍器。
    pub fn set_background_settings(&mut self, settings: unbound_theme::BackgroundSettings) {
        let is_live_motion = settings.mode == unbound_theme::BackgroundMode::LiveMotion;
        self.background_settings = settings;
        if is_live_motion
            && self
                .motion_policy
                .effective_enabled(unbound_anim::MotionCategory::Decorative)
        {
            self.request_animation_frame();
        }
    }

    /// 显式覆写减弱动画开关（供无头测试与宿主运行期同步）。
    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.motion_policy.reduced_motion = reduced_motion;
    }

    /// 显式覆写全局默认动画速率倍率并同步更新四分类速率（钳制至 `0.05..=2.0`）。
    pub fn set_motion_speed_scale(&mut self, speed_scale: f32) {
        let clamped =
            unbound_anim::MotionPolicy::new(self.motion_policy.reduced_motion, speed_scale)
                .speed_scale;
        self.motion_policy.speed_scale = clamped;
        for category in &mut self.motion_policy.categories {
            category.speed_scale = clamped;
        }
    }

    /// 返回界面缩放浮层是否仍需帧节拍器保活（倒计时、淡入或淡出进行中）。
    #[must_use]
    pub fn is_scale_osd_animating(&self) -> bool {
        self.scale_osd.needs_animation()
    }
}
