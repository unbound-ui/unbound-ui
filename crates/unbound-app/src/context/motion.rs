use crate::AppContext;

impl AppContext {
    pub fn request_animation_frame(&self) {
        self.animation_requested.set(true);
    }

    #[must_use]
    pub fn is_animation_requested(&self) -> bool {
        self.animation_requested.get()
    }

    #[must_use]
    pub fn take_animation_requested(&self) -> bool {
        self.animation_requested.replace(false)
    }

    pub fn set_theme_transition(&mut self, config: unbound_theme::ThemeTransitionConfig) {
        self.theme_transition = config;
    }

    pub fn set_theme_transition_millis(&mut self, ms: u32) {
        self.theme_transition = unbound_theme::ThemeTransitionConfig::from_millis(ms);
    }

    #[must_use]
    pub const fn motion_policy(&self) -> unbound_anim::MotionPolicy {
        self.motion_policy
    }

    pub fn apply_motion_settings(&mut self, settings: &unbound_theme::MotionSettings) {
        let os_reduced = unbound_platform::prefers_reduced_motion();
        self.motion_policy = settings.resolve_policy(os_reduced);
    }

    pub fn set_motion_policy(&mut self, policy: unbound_anim::MotionPolicy) {
        self.motion_policy = unbound_anim::MotionPolicy::with_categories(
            policy.enabled,
            policy.reduced_motion,
            policy.speed_scale,
            policy.categories,
        );
    }

    #[must_use]
    pub const fn reduced_motion(&self) -> bool {
        self.motion_policy.reduced_motion
    }

    #[must_use]
    pub const fn background_settings(&self) -> &unbound_theme::BackgroundSettings {
        &self.background_settings
    }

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

    #[must_use]
    pub fn resolve_effective_background_picture_path(&self) -> Option<std::path::PathBuf> {
        resolve_background_picture_path(
            &self.background_settings,
            unbound_platform::resolve_desktop_wallpaper_path,
        )
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.motion_policy.reduced_motion = reduced_motion;
    }

    pub fn set_motion_speed_scale(&mut self, speed_scale: f32) {
        let clamped =
            unbound_anim::MotionPolicy::new(self.motion_policy.reduced_motion, speed_scale)
                .speed_scale;
        self.motion_policy.speed_scale = clamped;
        for category in &mut self.motion_policy.categories {
            category.speed_scale = clamped;
        }
    }

    #[must_use]
    pub fn is_scale_osd_animating(&self) -> bool {
        self.scale_osd.needs_animation()
    }
}

pub fn resolve_background_picture_path<F>(
    settings: &unbound_theme::BackgroundSettings,
    desktop_resolver: F,
) -> Option<std::path::PathBuf>
where
    F: FnOnce() -> Option<std::path::PathBuf>,
{
    if settings.mode != unbound_theme::BackgroundMode::Picture {
        return None;
    }
    match settings.picture_source {
        unbound_theme::BackgroundSource::FollowDesktop => desktop_resolver(),
        unbound_theme::BackgroundSource::Custom => settings
            .picture_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use unbound_theme::{BackgroundMode, BackgroundSettings, BackgroundSource};

    #[test]
    fn resolve_background_picture_path_handles_follow_desktop_and_custom() {
        let mut bg = BackgroundSettings {
            mode: BackgroundMode::SolidColor,
            ..Default::default()
        };
        assert_eq!(
            resolve_background_picture_path(&bg, || Some(PathBuf::from("/sys/wp.jpg"))),
            None
        );

        bg.mode = BackgroundMode::Picture;
        bg.picture_source = BackgroundSource::Custom;
        bg.picture_path = Some("/user/custom.png".to_owned());
        assert_eq!(
            resolve_background_picture_path(&bg, || Some(PathBuf::from("/sys/wp.jpg"))),
            Some(PathBuf::from("/user/custom.png"))
        );

        bg.picture_source = BackgroundSource::FollowDesktop;
        assert_eq!(
            resolve_background_picture_path(&bg, || Some(PathBuf::from("/sys/wp.jpg"))),
            Some(PathBuf::from("/sys/wp.jpg"))
        );
        assert_eq!(resolve_background_picture_path(&bg, || None), None);
        assert_eq!(bg.picture_path.as_deref(), Some("/user/custom.png"));
    }

    #[test]
    fn live_motion_active_gate_respects_all_power_saving_conditions() {
        use crate::core_types::is_live_motion_actively_rendering;

        assert!(is_live_motion_actively_rendering(
            BackgroundMode::LiveMotion,
            false,
            true,
            false,
            true,
        ));
        assert!(!is_live_motion_actively_rendering(
            BackgroundMode::SolidColor,
            false,
            true,
            false,
            true,
        ));
        assert!(!is_live_motion_actively_rendering(
            BackgroundMode::Picture,
            false,
            true,
            false,
            true,
        ));
        assert!(!is_live_motion_actively_rendering(
            BackgroundMode::LiveMotion,
            true,
            true,
            false,
            true,
        ));
        assert!(!is_live_motion_actively_rendering(
            BackgroundMode::LiveMotion,
            false,
            false,
            false,
            true,
        ));
        assert!(!is_live_motion_actively_rendering(
            BackgroundMode::LiveMotion,
            false,
            true,
            true,
            true,
        ));
        assert!(!is_live_motion_actively_rendering(
            BackgroundMode::LiveMotion,
            false,
            true,
            false,
            false,
        ));
    }
}
