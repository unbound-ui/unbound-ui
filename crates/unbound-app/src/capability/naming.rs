use crate::capability::types::CapabilityError;

pub const APP_ALIAS_NAMESPACE: &str = "app";

#[must_use]
pub fn is_valid_segment(segment: &str) -> bool {
    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

pub fn validate_capability_name(name: &str) -> Result<(), CapabilityError> {
    if name.is_empty() {
        return Err(CapabilityError::invalid_input(
            "capability name must not be empty",
        ));
    }
    let mut count = 0usize;
    for segment in name.split('.') {
        count += 1;
        if !is_valid_segment(segment) {
            return Err(CapabilityError::invalid_input(format!(
                "invalid capability name '{name}': segment '{segment}' must match ^[a-z][a-z0-9_]*$"
            )));
        }
    }
    if count < 2 {
        return Err(CapabilityError::invalid_input(format!(
            "invalid capability name '{name}': expected <namespace>.<verb> with at least two dot-separated segments"
        )));
    }
    Ok(())
}

#[must_use]
pub fn is_valid_capability_name(name: &str) -> bool {
    validate_capability_name(name).is_ok()
}

#[must_use]
pub fn capability_namespace(name: &str) -> Option<&str> {
    if !is_valid_capability_name(name) {
        return None;
    }
    name.split('.').next()
}

#[must_use]
pub fn capability_verb(name: &str) -> Option<&str> {
    if !is_valid_capability_name(name) {
        return None;
    }
    let mut parts = name.splitn(2, '.');
    let _namespace = parts.next()?;
    parts.next()
}

#[must_use]
pub fn to_mcp_tool_name(name: &str) -> String {
    name.replace('.', "_")
}

pub fn try_to_mcp_tool_name(name: &str) -> Result<String, CapabilityError> {
    validate_capability_name(name)?;
    Ok(to_mcp_tool_name(name))
}

#[must_use]
pub fn normalize_legacy_command_name(name: &str) -> String {
    if name.contains('.') {
        name.to_owned()
    } else {
        format!("{APP_ALIAS_NAMESPACE}.{name}")
    }
}

#[must_use]
pub fn is_app_alias_name(name: &str) -> bool {
    capability_namespace(name) == Some(APP_ALIAS_NAMESPACE)
}
