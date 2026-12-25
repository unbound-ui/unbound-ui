//! 内置界面标识与只读描述符元数据（零默认自动挂载）。
//!
//! 覆盖 4 个 `unbound-surfaces` 内置界面及 `Settings`、`Welcome`、`Updater`
//! 三个可选宿主界面的元数据构造器，由下游宿主自主决定挂载载体与快捷键绑定。

use serde::{Deserialize, Serialize};
use unbound_i18n::LocalizedText;
use unbound_icons::FluentIcon;

use crate::localized_text::SurfaceLocalizedText;

/// 内置界面稳定标识枚举。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltinSurfaceId {
    /// 任务中心面板。
    TaskCenter,
    /// 历史记录面板。
    HistoryPanel,
    /// 性能诊断中心。
    PerformanceCenter,
    /// 命令面板。
    CommandPalette,
    /// 设置中心（可选元数据）。
    Settings,
    /// 开始欢迎页（可选元数据）。
    Welcome,
    /// 更新器界面（可选元数据）。
    Updater,
}

impl BuiltinSurfaceId {
    /// 全部 7 个内置界面标识（顺序稳定）。
    pub const ALL: [Self; 7] = [
        Self::TaskCenter,
        Self::HistoryPanel,
        Self::PerformanceCenter,
        Self::CommandPalette,
        Self::Settings,
        Self::Welcome,
        Self::Updater,
    ];

    /// 由 `unbound-surfaces` 直接承载的 4 个内置界面标识。
    pub const NEW_SURFACES: [Self; 4] = [
        Self::TaskCenter,
        Self::HistoryPanel,
        Self::PerformanceCenter,
        Self::CommandPalette,
    ];

    /// 由其他可选 crate 承载、仅在此提供统一元数据的 3 个界面标识。
    pub const OPTIONAL_HOST_SURFACES: [Self; 3] = [Self::Settings, Self::Welcome, Self::Updater];

    /// 返回用于日志、注册表与序列化键的稳定 ASCII 标识。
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

    /// 构造该界面对应的只读 [`BuiltinSurfaceDescriptor`] 元数据。
    #[must_use]
    pub fn descriptor(self) -> BuiltinSurfaceDescriptor {
        BuiltinSurfaceDescriptor::for_id(self)
    }
}

/// 载体无关的内置界面只读描述符。
///
/// 仅包含 7 语种本地化标题/说明、默认图标与建议快捷键提示（纯展示提示，
/// 不强制注册全局快捷键，也不自动挂载至 `WorkspaceWindowShell` 或标签栏）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinSurfaceDescriptor {
    /// 内置界面唯一标识。
    pub id: BuiltinSurfaceId,
    /// 7 语种本地化标题。
    pub title: LocalizedText,
    /// 7 语种本地化简介。
    pub description: LocalizedText,
    /// 默认 Fluent 图标。
    pub icon: FluentIcon,
    /// 建议快捷键提示（纯可选展示字符串，不强制绑定）。
    pub suggested_shortcut: Option<&'static str>,
}

impl BuiltinSurfaceDescriptor {
    /// 根据 [`BuiltinSurfaceId`] 构造对应的只读描述符。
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

    /// 任务中心只读元数据。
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

    /// 历史记录面板只读元数据。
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

    /// 性能诊断中心只读元数据。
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

    /// 命令面板只读元数据。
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

    /// 设置中心可选只读元数据（不依赖 `unbound-settings`）。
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

    /// 开始欢迎页可选只读元数据（不依赖 `unbound-welcome`）。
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

    /// 更新器界面可选只读元数据（不依赖 `unbound-updater-ui`）。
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

    /// 返回全部 7 个内置界面的只读描述符列表。
    #[must_use]
    pub fn all() -> Vec<Self> {
        BuiltinSurfaceId::ALL
            .into_iter()
            .map(Self::for_id)
            .collect()
    }

    /// 返回 `unbound-surfaces` 直接承载的 4 个内置界面描述符列表。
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
