#![forbid(unsafe_op_in_unsafe_fn)]

pub const REQUIRED_SWAPCHAIN_EXTENSIONS: [&str; 2] =
    ["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"];

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresentSyncMode {
    #[default]
    Auto,
    StrictVSync,
    LowLatencyTearing,
}

impl PresentSyncMode {
    #[must_use]
    pub const fn allows_tearing(self) -> bool {
        matches!(self, Self::LowLatencyTearing)
    }

    #[must_use]
    pub const fn is_strict_vsync(self) -> bool {
        matches!(self, Self::StrictVSync)
    }

    #[must_use]
    pub const fn from_allow_tearing(allow_tearing: bool) -> Self {
        if allow_tearing {
            Self::LowLatencyTearing
        } else {
            Self::Auto
        }
    }

    #[must_use]
    pub const fn needs_swapchain_recreate(self, target: Self) -> bool {
        !matches!(
            (self, target),
            (Self::Auto, Self::Auto)
                | (Self::StrictVSync, Self::StrictVSync)
                | (Self::LowLatencyTearing, Self::LowLatencyTearing)
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeBehaviour {
    Stretch,
    PreserveAspect,
    OneToOne,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresentGravityAxis {
    #[default]
    Min,
    Max,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PresentGravity {
    pub x: PresentGravityAxis,
    pub y: PresentGravityAxis,
}

impl PresentGravity {
    pub const TOP_LEFT: Self = Self {
        x: PresentGravityAxis::Min,
        y: PresentGravityAxis::Min,
    };
    pub const TOP_RIGHT: Self = Self {
        x: PresentGravityAxis::Max,
        y: PresentGravityAxis::Min,
    };
    pub const BOTTOM_LEFT: Self = Self {
        x: PresentGravityAxis::Min,
        y: PresentGravityAxis::Max,
    };
    pub const BOTTOM_RIGHT: Self = Self {
        x: PresentGravityAxis::Max,
        y: PresentGravityAxis::Max,
    };

    #[must_use]
    pub const fn new(x: PresentGravityAxis, y: PresentGravityAxis) -> Self {
        Self { x, y }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CompositeAlphaMode {
    #[default]
    Opaque,
    PreMultiplied,
}

impl CompositeAlphaMode {
    #[must_use]
    pub const fn resolve(self, supports_premultiplied: bool) -> Self {
        match self {
            Self::PreMultiplied if supports_premultiplied => Self::PreMultiplied,
            Self::PreMultiplied | Self::Opaque => Self::Opaque,
        }
    }

    #[must_use]
    pub const fn allows_present_scaling(self) -> bool {
        matches!(self, Self::Opaque)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentMode {
    FifoLatestReady,
    Mailbox,
    Fifo,
    Immediate,
}

impl PresentMode {
    #[must_use]
    pub const fn choose_for_sync(
        sync_mode: PresentSyncMode,
        _has_latest_ready_candidate: bool,
    ) -> Self {
        match sync_mode {
            PresentSyncMode::Auto => Self::Mailbox,
            PresentSyncMode::StrictVSync => Self::Fifo,
            PresentSyncMode::LowLatencyTearing => Self::Immediate,
        }
    }

    #[must_use]
    pub fn choose(has_maintenance1: bool, allow_tearing: bool) -> Self {
        Self::choose_for_sync(
            PresentSyncMode::from_allow_tearing(allow_tearing),
            have_extension(&["VK_EXT_swapchain_maintenance1"], has_maintenance1),
        )
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::FifoLatestReady => "VK_PRESENT_MODE_FIFO_LATEST_READY_EXT",
            Self::Mailbox => "VK_PRESENT_MODE_MAILBOX_KHR",
            Self::Fifo => "VK_PRESENT_MODE_FIFO_KHR",
            Self::Immediate => "VK_PRESENT_MODE_IMMEDIATE_KHR",
        }
    }
}

fn have_extension(_names: &[&str], available: bool) -> bool {
    available
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PresentConfig {
    pub sync_mode: PresentSyncMode,
    pub mode: PresentMode,
    pub resize: ResizeBehaviour,
    pub present_gravity: PresentGravity,
    pub composite_alpha: CompositeAlphaMode,
    pub present_fence: bool,
    pub wait_for_present: bool,
}

impl PresentConfig {
    #[must_use]
    pub fn from_sync_mode(extensions: &[String], sync_mode: PresentSyncMode) -> Self {
        let has_maintenance1 = extensions
            .iter()
            .any(|name| name == "VK_EXT_swapchain_maintenance1");
        let has_latest_ready = extensions.iter().any(|name| {
            name == "VK_KHR_present_mode_fifo_latest_ready"
                || name == "VK_EXT_present_mode_fifo_latest_ready"
        });
        let has_present_wait = extensions.iter().any(|name| name == "VK_KHR_present_wait");
        Self {
            sync_mode,
            mode: PresentMode::choose_for_sync(sync_mode, has_maintenance1 || has_latest_ready),
            resize: ResizeBehaviour::OneToOne,
            present_gravity: PresentGravity::default(),
            composite_alpha: CompositeAlphaMode::Opaque,
            present_fence: has_maintenance1,
            wait_for_present: sync_mode.is_strict_vsync() && has_present_wait,
        }
    }

    #[deprecated(note = "use PresentConfig::from_sync_mode instead")]
    #[must_use]
    pub fn from_capabilities(extensions: &[String], allow_tearing: bool) -> Self {
        let sync_mode = PresentSyncMode::from_allow_tearing(allow_tearing);
        let mut config = Self::from_sync_mode(extensions, sync_mode);
        let has_maintenance1 = extensions
            .iter()
            .any(|name| name == "VK_EXT_swapchain_maintenance1");
        let has_latest_ready = extensions.iter().any(|name| {
            name == "VK_KHR_present_mode_fifo_latest_ready"
                || name == "VK_EXT_present_mode_fifo_latest_ready"
        });
        let has_present_wait = extensions.iter().any(|name| name == "VK_KHR_present_wait");
        if !allow_tearing && (has_maintenance1 || has_latest_ready) {
            config.mode = PresentMode::FifoLatestReady;
        }
        config.wait_for_present = has_present_wait && !allow_tearing;
        config
    }

    #[must_use]
    pub const fn with_composite_alpha(mut self, alpha: CompositeAlphaMode) -> Self {
        self.composite_alpha = alpha;
        self
    }

    #[must_use]
    pub const fn with_present_gravity(mut self, gravity: PresentGravity) -> Self {
        self.present_gravity = gravity;
        self
    }

    #[must_use]
    pub const fn needs_swapchain_recreate(&self, target: &Self) -> bool {
        self.sync_mode.needs_swapchain_recreate(target.sync_mode)
            || !matches!(
                (self.mode, target.mode),
                (PresentMode::FifoLatestReady, PresentMode::FifoLatestReady)
                    | (PresentMode::Mailbox, PresentMode::Mailbox)
                    | (PresentMode::Fifo, PresentMode::Fifo)
                    | (PresentMode::Immediate, PresentMode::Immediate)
            )
            || !matches!(
                (self.resize, target.resize),
                (ResizeBehaviour::Stretch, ResizeBehaviour::Stretch)
                    | (
                        ResizeBehaviour::PreserveAspect,
                        ResizeBehaviour::PreserveAspect
                    )
                    | (ResizeBehaviour::OneToOne, ResizeBehaviour::OneToOne)
            )
            || !matches!(
                (self.composite_alpha, target.composite_alpha),
                (CompositeAlphaMode::Opaque, CompositeAlphaMode::Opaque)
                    | (
                        CompositeAlphaMode::PreMultiplied,
                        CompositeAlphaMode::PreMultiplied
                    )
            )
            || self.wait_for_present != target.wait_for_present
    }

    #[must_use]
    pub fn missing_extensions(extensions: &[String]) -> Vec<&'static str> {
        REQUIRED_SWAPCHAIN_EXTENSIONS
            .iter()
            .copied()
            .filter(|required| !extensions.iter().any(|name| name == required))
            .collect()
    }
}

#[must_use]
pub fn is_supported(extensions: &[String]) -> bool {
    PresentConfig::missing_extensions(extensions).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exts(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn present_sync_mode_defaults_to_auto_and_classifies_modes() {
        assert_eq!(PresentSyncMode::default(), PresentSyncMode::Auto);

        assert!(!PresentSyncMode::Auto.allows_tearing());
        assert!(!PresentSyncMode::Auto.is_strict_vsync());

        assert!(!PresentSyncMode::StrictVSync.allows_tearing());
        assert!(PresentSyncMode::StrictVSync.is_strict_vsync());

        assert!(PresentSyncMode::LowLatencyTearing.allows_tearing());
        assert!(!PresentSyncMode::LowLatencyTearing.is_strict_vsync());

        assert_eq!(
            PresentSyncMode::from_allow_tearing(false),
            PresentSyncMode::Auto
        );
        assert_eq!(
            PresentSyncMode::from_allow_tearing(true),
            PresentSyncMode::LowLatencyTearing
        );
    }

    #[test]
    fn present_sync_mode_matrix_across_extension_capabilities() {
        let bare = exts(&["VK_KHR_swapchain"]);
        let with_maint = exts(&["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]);
        let with_ext_latest = exts(&["VK_KHR_swapchain", "VK_EXT_present_mode_fifo_latest_ready"]);
        let with_khr_latest = exts(&["VK_KHR_swapchain", "VK_KHR_present_mode_fifo_latest_ready"]);
        let with_wait = exts(&["VK_KHR_swapchain", "VK_KHR_present_wait"]);
        let full = exts(&[
            "VK_KHR_swapchain",
            "VK_EXT_swapchain_maintenance1",
            "VK_KHR_present_mode_fifo_latest_ready",
            "VK_KHR_present_wait",
        ]);

        let auto_bare = PresentConfig::from_sync_mode(&bare, PresentSyncMode::Auto);
        assert_eq!(auto_bare.sync_mode, PresentSyncMode::Auto);
        assert_eq!(auto_bare.mode, PresentMode::Mailbox);
        assert!(!auto_bare.wait_for_present);
        assert!(!auto_bare.present_fence);

        let auto_maint = PresentConfig::from_sync_mode(&with_maint, PresentSyncMode::Auto);
        assert_eq!(auto_maint.mode, PresentMode::Mailbox);
        assert!(!auto_maint.wait_for_present);
        assert!(auto_maint.present_fence);

        let auto_ext = PresentConfig::from_sync_mode(&with_ext_latest, PresentSyncMode::Auto);
        assert_eq!(auto_ext.mode, PresentMode::Mailbox);
        assert!(!auto_ext.wait_for_present);

        let auto_khr = PresentConfig::from_sync_mode(&with_khr_latest, PresentSyncMode::Auto);
        assert_eq!(auto_khr.mode, PresentMode::Mailbox);
        assert!(!auto_khr.wait_for_present);

        let auto_full = PresentConfig::from_sync_mode(&full, PresentSyncMode::Auto);
        assert_eq!(auto_full.mode, PresentMode::Mailbox);
        assert!(!auto_full.wait_for_present);
        assert!(auto_full.present_fence);

        for (stack, expected_wait) in [
            (&bare, false),
            (&with_maint, false),
            (&with_ext_latest, false),
            (&with_khr_latest, false),
            (&with_wait, true),
            (&full, true),
        ] {
            let strict = PresentConfig::from_sync_mode(stack, PresentSyncMode::StrictVSync);
            assert_eq!(strict.sync_mode, PresentSyncMode::StrictVSync);
            assert_eq!(strict.mode, PresentMode::Fifo);
            assert_eq!(strict.wait_for_present, expected_wait);
        }

        for stack in [
            &bare,
            &with_maint,
            &with_ext_latest,
            &with_khr_latest,
            &with_wait,
            &full,
        ] {
            let tearing = PresentConfig::from_sync_mode(stack, PresentSyncMode::LowLatencyTearing);
            assert_eq!(tearing.sync_mode, PresentSyncMode::LowLatencyTearing);
            assert_eq!(tearing.mode, PresentMode::Immediate);
            assert!(!tearing.wait_for_present);
        }
    }

    #[test]
    fn sync_mode_change_triggers_recreate_while_auto_stays_zero_recreate() {
        let modes = [
            PresentSyncMode::Auto,
            PresentSyncMode::StrictVSync,
            PresentSyncMode::LowLatencyTearing,
        ];
        for current in modes {
            for target in modes {
                assert_eq!(
                    current.needs_swapchain_recreate(target),
                    current != target,
                    "sync mode transition {current:?} -> {target:?}"
                );
            }
        }

        let stack = exts(&[
            "VK_KHR_swapchain",
            "VK_EXT_swapchain_maintenance1",
            "VK_KHR_present_wait",
        ]);
        let auto_base = PresentConfig::from_sync_mode(&stack, PresentSyncMode::Auto);
        let auto_interactive = PresentConfig::from_sync_mode(&stack, PresentSyncMode::Auto);
        let strict = PresentConfig::from_sync_mode(&stack, PresentSyncMode::StrictVSync);
        let tearing = PresentConfig::from_sync_mode(&stack, PresentSyncMode::LowLatencyTearing);

        assert!(
            !auto_base.needs_swapchain_recreate(&auto_interactive),
            "switching between base and interactive budgets in Auto must not recreate swapchain"
        );
        assert!(auto_base.needs_swapchain_recreate(&strict));
        assert!(auto_base.needs_swapchain_recreate(&tearing));
        assert!(strict.needs_swapchain_recreate(&auto_base));
        assert!(strict.needs_swapchain_recreate(&tearing));
        assert!(tearing.needs_swapchain_recreate(&auto_base));
        assert!(tearing.needs_swapchain_recreate(&strict));

        let auto_transparent = auto_base.with_composite_alpha(CompositeAlphaMode::PreMultiplied);
        assert!(auto_base.needs_swapchain_recreate(&auto_transparent));
    }

    #[test]
    #[expect(deprecated)]
    fn maintenance1_enables_the_low_latency_mode() {
        let config = PresentConfig::from_capabilities(
            &exts(&["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]),
            false,
        );
        assert_eq!(config.sync_mode, PresentSyncMode::Auto);
        assert_eq!(config.mode, PresentMode::FifoLatestReady);
        assert!(config.present_fence);
        assert_eq!(config.resize, ResizeBehaviour::OneToOne);
    }

    #[test]
    #[expect(deprecated)]
    fn without_maintenance1_it_falls_back_to_mailbox() {
        let config = PresentConfig::from_capabilities(&exts(&["VK_KHR_swapchain"]), false);
        assert_eq!(config.mode, PresentMode::Mailbox);
        assert!(!config.present_fence);
    }

    #[test]
    #[expect(deprecated)]
    fn fifo_latest_ready_extension_enables_low_latency_mode() {
        let config = PresentConfig::from_capabilities(
            &exts(&["VK_KHR_swapchain", "VK_EXT_present_mode_fifo_latest_ready"]),
            false,
        );
        assert_eq!(config.mode, PresentMode::FifoLatestReady);
    }

    #[test]
    #[expect(deprecated)]
    fn the_present_wait_path_needs_its_extension() {
        let without = PresentConfig::from_capabilities(&exts(&["VK_KHR_swapchain"]), false);
        assert!(!without.wait_for_present);

        let with = PresentConfig::from_capabilities(
            &exts(&["VK_KHR_swapchain", "VK_KHR_present_wait"]),
            false,
        );
        assert!(with.wait_for_present);
    }

    #[test]
    fn tearing_is_only_used_when_allowed() {
        assert_eq!(PresentMode::choose(false, true), PresentMode::Immediate);
        assert_eq!(PresentMode::choose(false, false), PresentMode::Mailbox);
        assert_eq!(PresentMode::choose(true, false), PresentMode::Mailbox);
        assert_eq!(
            PresentMode::choose_for_sync(PresentSyncMode::Auto, true),
            PresentMode::Mailbox
        );
        assert_eq!(
            PresentMode::choose_for_sync(PresentSyncMode::Auto, false),
            PresentMode::Mailbox
        );
    }

    #[test]
    fn missing_extensions_are_reported() {
        let missing = PresentConfig::missing_extensions(&exts(&["VK_KHR_surface"]));
        assert_eq!(
            missing,
            vec!["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]
        );
        assert!(!is_supported(&exts(&["VK_KHR_surface"])));
    }

    #[test]
    fn a_complete_stack_is_supported() {
        let extensions = exts(&[
            "VK_KHR_surface",
            "VK_KHR_swapchain",
            "VK_EXT_swapchain_maintenance1",
        ]);
        assert!(is_supported(&extensions));
        assert!(PresentConfig::missing_extensions(&extensions).is_empty());
    }

    #[test]
    fn present_mode_names_are_vulkan_strings() {
        assert_eq!(
            PresentMode::FifoLatestReady.name(),
            "VK_PRESENT_MODE_FIFO_LATEST_READY_EXT"
        );
        assert_eq!(PresentMode::Mailbox.name(), "VK_PRESENT_MODE_MAILBOX_KHR");
        assert_eq!(PresentMode::Fifo.name(), "VK_PRESENT_MODE_FIFO_KHR");
        assert_eq!(
            PresentMode::Immediate.name(),
            "VK_PRESENT_MODE_IMMEDIATE_KHR"
        );
    }

    #[test]
    #[expect(deprecated)]
    fn the_default_composition_is_opaque() {
        let config = PresentConfig::from_capabilities(&exts(&["VK_KHR_swapchain"]), false);
        assert_eq!(config.composite_alpha, CompositeAlphaMode::Opaque);
    }

    #[test]
    fn premultiplied_composition_falls_back_without_surface_support() {
        assert_eq!(
            CompositeAlphaMode::PreMultiplied.resolve(false),
            CompositeAlphaMode::Opaque,
            "a surface without premultiplied support must stay opaque"
        );
        assert_eq!(
            CompositeAlphaMode::PreMultiplied.resolve(true),
            CompositeAlphaMode::PreMultiplied,
            "a capable surface must honour the premultiplied request"
        );
        assert_eq!(
            CompositeAlphaMode::Opaque.resolve(true),
            CompositeAlphaMode::Opaque,
            "an opaque request must never switch to premultiplied"
        );
    }

    #[test]
    fn premultiplied_composition_forbids_present_scaling() {
        assert!(
            !CompositeAlphaMode::PreMultiplied.allows_present_scaling(),
            "transparent presentation must not request present scaling"
        );
        assert!(
            CompositeAlphaMode::Opaque.allows_present_scaling(),
            "opaque presentation keeps the existing scaling behaviour"
        );
    }

    #[test]
    fn present_gravity_defaults_to_min_min_and_does_not_trigger_recreate() {
        assert_eq!(PresentGravityAxis::default(), PresentGravityAxis::Min);
        assert_eq!(
            PresentGravity::default(),
            PresentGravity::new(PresentGravityAxis::Min, PresentGravityAxis::Min)
        );
        assert_eq!(PresentGravity::default(), PresentGravity::TOP_LEFT);
        assert_eq!(
            PresentGravity::TOP_RIGHT,
            PresentGravity::new(PresentGravityAxis::Max, PresentGravityAxis::Min)
        );
        assert_eq!(
            PresentGravity::BOTTOM_LEFT,
            PresentGravity::new(PresentGravityAxis::Min, PresentGravityAxis::Max)
        );
        assert_eq!(
            PresentGravity::BOTTOM_RIGHT,
            PresentGravity::new(PresentGravityAxis::Max, PresentGravityAxis::Max)
        );

        let stack = exts(&["VK_KHR_swapchain", "VK_EXT_swapchain_maintenance1"]);
        let base = PresentConfig::from_sync_mode(&stack, PresentSyncMode::Auto);
        assert_eq!(base.present_gravity, PresentGravity::TOP_LEFT);

        let updated = base.with_present_gravity(PresentGravity::BOTTOM_RIGHT);
        assert_eq!(updated.present_gravity, PresentGravity::BOTTOM_RIGHT);
        assert!(
            !base.needs_swapchain_recreate(&updated),
            "changing present gravity must not trigger an extra swapchain recreate"
        );
    }
}
