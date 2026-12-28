pub mod naming;
pub mod registry;
pub mod theme;
pub mod types;

#[cfg(test)]
mod tests;

pub use crate::control_plane_types::CommandRisk;
pub use naming::{
    APP_ALIAS_NAMESPACE, capability_namespace, capability_verb, is_app_alias_name,
    is_valid_capability_name, is_valid_segment, normalize_legacy_command_name, to_mcp_tool_name,
    try_to_mcp_tool_name, validate_capability_name,
};
pub use registry::{CapabilityFilter, CapabilityRegistry};
pub use theme::{
    CAPABILITY_THEME_DIAGNOSTICS, CAPABILITY_THEME_GET, CAPABILITY_THEME_PATCH,
    CAPABILITY_THEME_RESET, THEME_CAPABILITY_GROUP, THEME_CAPABILITY_PROVIDER_ID,
    ThemeCapabilityMutationEvent, ThemeCapabilityService, ThemeDirtyFlagsView,
    ThemeMutationListener, VisibilityFloorReport, register_theme_capabilities,
    theme_capability_specs,
};
pub use types::{
    CapabilityError, CapabilityExposure, CapabilityHandler, CapabilityProvider, CapabilityResult,
    CapabilityRisk, CapabilitySpec, ExecutionMode, InvocationActor, InvocationContext,
};
