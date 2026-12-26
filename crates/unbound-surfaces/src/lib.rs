pub mod i18n {
    include!(concat!(env!("OUT_DIR"), "/surfaces_i18n_generated.rs"));
}

#[allow(dead_code)]
pub(crate) mod localized_text {
    include!(concat!(
        env!("OUT_DIR"),
        "/surfaces_localized_text_generated.rs"
    ));
}

pub mod descriptor;

#[cfg(feature = "task-center")]
pub mod task_center;

#[cfg(feature = "history-panel")]
pub mod history_panel;

#[cfg(feature = "perf-center")]
pub mod perf_center;

#[cfg(feature = "command-palette")]
pub mod command_palette;

pub use descriptor::{BuiltinSurfaceDescriptor, BuiltinSurfaceId};
pub use i18n::SurfaceStrings;

#[cfg(test)]
mod tests {
    use unbound_i18n::Locale;

    use super::*;

    #[test]
    fn i18n_catalog_covers_all_seven_locales() {
        for locale in Locale::ALL {
            let strings = SurfaceStrings::for_locale(locale);
            assert!(!strings.descriptor_task_center_title.trim().is_empty());
            assert!(!strings.descriptor_history_panel_title.trim().is_empty());
            assert!(!strings.descriptor_perf_center_title.trim().is_empty());
            assert!(!strings.descriptor_command_palette_title.trim().is_empty());
            assert!(!strings.descriptor_settings_title.trim().is_empty());
            assert!(!strings.descriptor_welcome_title.trim().is_empty());
            assert!(!strings.descriptor_updater_title.trim().is_empty());
        }
    }
}
