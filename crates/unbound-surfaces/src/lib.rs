//! `unbound-surfaces`：载体无关的 Layer 2 内置界面聚合子系统（ADR-0171）。
//!
//! 本 crate 严格位于 Layer 2，依赖 `unbound-app`、`unbound-widgets`、
//! `unbound-workspace`、`unbound-i18n`、`unbound-icons`、`unbound-theme`，
//! 零反向依赖（不依赖 `unbound-settings`、`unbound-welcome`、`unbound-updater-ui`）。
//!
//! 根模块常驻零重依赖的 [`BuiltinSurfaceId`] 与 [`BuiltinSurfaceDescriptor`]
//! 纯只读元数据（零默认自动挂载），4 个可选子模块由对应 Cargo feature 控制并默认全开：
//! - `task-center`：任务中心面板（与 `TaskHudState` 同源真相源）
//! - `history-panel`：历史树投影与双形态只读面板
//! - `perf-center`：性能诊断中心面板
//! - `command-palette`：命令面板宿主封装

/// 编译期生成的 7 语种静态词典文案表（`Copy` + `const fn for_locale`）。
pub mod i18n {
    include!(concat!(env!("OUT_DIR"), "/surfaces_i18n_generated.rs"));
}

/// 编译期生成的 7 语种 [`unbound_i18n::LocalizedText`] 构造集合。
#[cfg_attr(
    not(all(
        feature = "task-center",
        feature = "history-panel",
        feature = "perf-center",
        feature = "command-palette"
    )),
    allow(dead_code)
)]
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
