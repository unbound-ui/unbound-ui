pub use unbound_widgets::button::{
    BUTTON_FONT_SIZE, BUTTON_LAYER, BUTTON_RADIUS, ButtonDesc, ButtonTokens, ButtonVariant,
    ButtonWidget, emit_button, emit_button_with_tokens, ink_bounds, insert_button, node_u64,
};
pub use unbound_widgets::{ControlState, PointerPhase};

use unbound_input::Router;
use unbound_world::NodeId;

pub type ButtonVisualState = ControlState;

#[must_use]
pub fn resolve_state(
    node: NodeId,
    router: &Router,
    focused: Option<NodeId>,
    disabled: bool,
) -> ButtonVisualState {
    ButtonVisualState::resolve(
        node_u64(node),
        router,
        focused.map(node_u64),
        disabled,
        false,
    )
}
