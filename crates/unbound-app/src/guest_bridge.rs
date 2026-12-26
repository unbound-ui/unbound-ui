use rustc_hash::FxHashMap;

use unbound_abi::action::RawAction;
use unbound_abi::desc::{NodeTag, RawNodeDesc, RawNodeId};
use unbound_host::{GuestHost, NodeArena};
use unbound_math::Rect;
use unbound_text::TextStyle;
use unbound_widgets::{ButtonDesc, ButtonVariant};

use crate::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder, WidgetSpec};

pub struct GuestAppAdapter {
    host: GuestHost,
    actions: FxHashMap<u64, RawAction>,
}

impl GuestAppAdapter {
    #[must_use]
    pub fn new(host: GuestHost) -> Self {
        Self {
            host,
            actions: FxHashMap::default(),
        }
    }

    #[must_use]
    pub fn host(&self) -> &GuestHost {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut GuestHost {
        &mut self.host
    }

    #[must_use]
    pub fn action_for(&self, key: u64) -> Option<&RawAction> {
        self.actions.get(&key)
    }
}

impl Application for GuestAppAdapter {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let AppEvent::Click { node, .. } = event else {
            return EventOutcome::default();
        };
        let Some(action) = self.actions.get(&node).copied() else {
            return EventOutcome::default();
        };
        if self.host.reduce(&action).is_err() {
            return EventOutcome::default();
        }
        EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::A11Y)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let built = self.host.build().is_ok();
        self.actions.clear();
        let arena = self.host.arena();
        if !built || arena.is_empty() {
            view.text(1, "guest not mounted", TextStyle::sized(16.0));
            return;
        }
        if let Some(root) = arena
            .finished_root()
            .or_else(|| arena.roots().first().copied())
        {
            emit_node(arena, root, view, &mut self.actions);
        }
    }
}

fn emit_node(
    arena: &NodeArena,
    id: RawNodeId,
    view: &mut ViewBuilder<'_>,
    actions: &mut FxHashMap<u64, RawAction>,
) {
    let Some(node) = arena.get(id) else {
        return;
    };
    let key = u64::from(node.id.0);
    if let Some(action) = node.action {
        actions.insert(key, action);
    }
    let desc: RawNodeDesc = node.desc;
    let tag = NodeTag::from_u8(desc.tag);
    if tag == NodeTag::Text && node.children.is_empty() {
        if node.action.is_some() {
            let mut button = ButtonDesc::new(Rect::new(0.0, 0.0, 320.0, 28.0), &node.text);
            button.variant = ButtonVariant::Secondary;
            view.widget(key, desc, WidgetSpec::UiWidget(std::sync::Arc::new(button)));
        } else {
            let size = if desc.font_size > 0.0 {
                desc.font_size
            } else {
                14.0
            };
            view.text(key, node.text.clone(), TextStyle::sized(size));
        }
        return;
    }
    let children = node.children.clone();
    view.container(key, desc, |inner| {
        for child in children {
            emit_node(arena, child, inner, actions);
        }
    });
}
