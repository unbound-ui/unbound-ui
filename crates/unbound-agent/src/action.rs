use unbound_math::Vec2;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SemanticAction {
    Click { node: u64 },
    Focus { node: u64 },
    Toggle { node: u64 },
    SetText { node: u64, text: String },
    SelectOption { node: u64, option: String },
    SetValue { node: u64, value: f32 },
    Expand { node: u64, expanded: bool },
    ScrollIntoView { node: u64 },
    Scroll { node: u64, delta: Vec2 },
}

impl SemanticAction {
    #[must_use]
    pub fn target(&self) -> u64 {
        match self {
            Self::Click { node }
            | Self::Focus { node }
            | Self::Toggle { node }
            | Self::SetText { node, .. }
            | Self::SelectOption { node, .. }
            | Self::SetValue { node, .. }
            | Self::Expand { node, .. }
            | Self::ScrollIntoView { node }
            | Self::Scroll { node, .. } => *node,
        }
    }

    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::Focus { .. } => "focus",
            Self::Toggle { .. } => "toggle",
            Self::SetText { .. } => "set-text",
            Self::SelectOption { .. } => "select-option",
            Self::SetValue { .. } => "set-value",
            Self::Expand { .. } => "expand",
            Self::ScrollIntoView { .. } => "scroll-into-view",
            Self::Scroll { .. } => "scroll",
        }
    }
}
