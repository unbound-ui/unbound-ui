use serde::{Deserialize, Serialize};
use unbound_i18n::LocalizedText;
use unbound_icons::FluentIcon;

use crate::localized_text::SurfaceLocalizedText;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltinSurfaceId {
    TaskCenter,
    HistoryPanel,
    PerformanceCenter,
    CommandPalette,
    Settings,
    Welcome,
    Updater,
}

impl BuiltinSurfaceId {
    pub const ALL: [Self; 7] = [
        Self::TaskCenter,
        Self::HistoryPanel,
        Self::PerformanceCenter,
        Self::CommandPalette,
        Self::Settings,
        Self::Welcome,
        Self::Updater,
    ];

    pub const NEW_SURFACES: [Self; 4] = [
        Self::TaskCenter,
        Self::HistoryPanel,
        Self::PerformanceCenter,
        Self::CommandPalette,
    ];

    pub const OPTIONAL_HOST_SURFACES: [Self; 3] = [Self::Settings, Self::Welcome, Self::Updater];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TaskCenter => "task_center",
            Self::HistoryPanel => "history_panel",
            Self::PerformanceCenter => "perf_center",
            Self::CommandPalette => "command_palette",
            Self::Settings => "settings",
            Self::Welcome => "welcome",
            Self::Updater => "updater",
        }
    }

    #[must_use]
    pub fn descriptor(self) -> BuiltinSurfaceDescriptor {
        BuiltinSurfaceDescriptor::for_id(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinSurfaceDescriptor {
    pub id: BuiltinSurfaceId,
    pub title: LocalizedText,
    pub description: LocalizedText,
    pub icon: FluentIcon,
    pub suggested_shortcut: Option<&'static str>,
}

impl BuiltinSurfaceDescriptor {
    #[must_use]
    pub fn for_id(id: BuiltinSurfaceId) -> Self {
        match id {
            BuiltinSurfaceId::TaskCenter => Self::task_center(),
            BuiltinSurfaceId::HistoryPanel => Self::history_panel(),
            BuiltinSurfaceId::PerformanceCenter => Self::perf_center(),
            BuiltinSurfaceId::CommandPalette => Self::command_palette(),
            BuiltinSurfaceId::Settings => Self::settings(),
            BuiltinSurfaceId::Welcome => Self::welcome(),
            BuiltinSurfaceId::Updater => Self::updater(),
        }
    }

    #[must_use]
    pub fn task_center() -> Self {
        Self {
            id: BuiltinSurfaceId::TaskCenter,
            title: SurfaceLocalizedText::descriptor_task_center_title(),
            description: SurfaceLocalizedText::descriptor_task_center_desc(),
            icon: FluentIcon::List,
            suggested_shortcut: Some("Ctrl+Shift+T"),
        }
    }

    #[must_use]
    pub fn history_panel() -> Self {
        Self {
            id: BuiltinSurfaceId::HistoryPanel,
            title: SurfaceLocalizedText::descriptor_history_panel_title(),
            description: SurfaceLocalizedText::descriptor_history_panel_desc(),
            icon: FluentIcon::History,
            suggested_shortcut: Some("Ctrl+Shift+H"),
        }
    }

    #[must_use]
    pub fn perf_center() -> Self {
        Self {
            id: BuiltinSurfaceId::PerformanceCenter,
            title: SurfaceLocalizedText::descriptor_perf_center_title(),
            description: SurfaceLocalizedText::descriptor_perf_center_desc(),
            icon: FluentIcon::Pulse,
            suggested_shortcut: Some("Ctrl+Shift+O"),
        }
    }

    #[must_use]
    pub fn command_palette() -> Self {
        Self {
            id: BuiltinSurfaceId::CommandPalette,
            title: SurfaceLocalizedText::descriptor_command_palette_title(),
            description: SurfaceLocalizedText::descriptor_command_palette_desc(),
            icon: FluentIcon::Terminal,
            suggested_shortcut: Some("Ctrl+K"),
        }
    }

    #[must_use]
    pub fn settings() -> Self {
        Self {
            id: BuiltinSurfaceId::Settings,
            title: SurfaceLocalizedText::descriptor_settings_title(),
            description: SurfaceLocalizedText::descriptor_settings_desc(),
            icon: FluentIcon::Settings,
            suggested_shortcut: Some("Ctrl+,"),
        }
    }

    #[must_use]
    pub fn welcome() -> Self {
        Self {
            id: BuiltinSurfaceId::Welcome,
            title: SurfaceLocalizedText::descriptor_welcome_title(),
            description: SurfaceLocalizedText::descriptor_welcome_desc(),
            icon: FluentIcon::Home,
            suggested_shortcut: None,
        }
    }

    #[must_use]
    pub fn updater() -> Self {
        Self {
            id: BuiltinSurfaceId::Updater,
            title: SurfaceLocalizedText::descriptor_updater_title(),
            description: SurfaceLocalizedText::descriptor_updater_desc(),
            icon: FluentIcon::Download,
            suggested_shortcut: None,
        }
    }

    #[must_use]
    pub fn all() -> Vec<Self> {
        BuiltinSurfaceId::ALL
            .into_iter()
            .map(Self::for_id)
            .collect()
    }

    #[must_use]
    pub fn new_surfaces() -> Vec<Self> {
        BuiltinSurfaceId::NEW_SURFACES
            .into_iter()
            .map(Self::for_id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use unbound_i18n::Locale;

    use super::*;

    #[test]
    fn all_seven_surface_ids_have_unique_slugs_and_complete_descriptors() {
        let mut seen = HashSet::new();
        for id in BuiltinSurfaceId::ALL {
            assert!(seen.insert(id.as_str()), "duplicate slug: {}", id.as_str());
            let desc = id.descriptor();
            assert_eq!(desc.id, id);
            assert_eq!(desc, BuiltinSurfaceDescriptor::for_id(id));
            for locale in Locale::ALL {
                assert!(!desc.title.resolve(locale).trim().is_empty());
                assert!(!desc.description.resolve(locale).trim().is_empty());
                assert!(desc.title.explicit_translation(locale.tag()).is_some());
                assert!(
                    desc.description
                        .explicit_translation(locale.tag())
                        .is_some()
                );
            }
        }
        assert_eq!(BuiltinSurfaceDescriptor::all().len(), 7);
        assert_eq!(BuiltinSurfaceDescriptor::new_surfaces().len(), 4);
    }

    #[test]
    fn optional_host_surfaces_provide_readonly_metadata_without_cross_crate_deps() {
        let settings = BuiltinSurfaceDescriptor::settings();
        assert_eq!(settings.id, BuiltinSurfaceId::Settings);
        assert_eq!(settings.icon, FluentIcon::Settings);
        assert_eq!(settings.suggested_shortcut, Some("Ctrl+,"));

        let welcome = BuiltinSurfaceDescriptor::welcome();
        assert_eq!(welcome.id, BuiltinSurfaceId::Welcome);
        assert_eq!(welcome.icon, FluentIcon::Home);
        assert_eq!(welcome.suggested_shortcut, None);

        let updater = BuiltinSurfaceDescriptor::updater();
        assert_eq!(updater.id, BuiltinSurfaceId::Updater);
        assert_eq!(updater.icon, FluentIcon::Download);
        assert_eq!(updater.suggested_shortcut, None);
    }
}
