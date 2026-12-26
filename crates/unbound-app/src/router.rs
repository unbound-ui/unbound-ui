use unbound_widgets::breadcrumb::Crumb;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TransitionDirection {
    #[default]
    None,
    Forward,
    Backward,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteEntry {
    pub id: u64,
    pub name: String,
    pub label: String,
    pub params: Vec<(String, String)>,
}

impl RouteEntry {
    #[must_use]
    pub fn new(id: u64, name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            label: label.into(),
            params: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_param(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.push((key.into(), value.into()));
        self
    }

    #[must_use]
    pub fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug)]
pub struct RouterStack {
    back_stack: Vec<RouteEntry>,
    forward_stack: Vec<RouteEntry>,
    transition_direction: TransitionDirection,
    transition_progress: f32,
    transition_duration: f32,
}

impl RouterStack {
    #[must_use]
    pub fn new(root: RouteEntry) -> Self {
        Self {
            back_stack: vec![root],
            forward_stack: Vec::new(),
            transition_direction: TransitionDirection::None,
            transition_progress: 1.0,
            transition_duration: 0.22,
        }
    }

    #[must_use]
    pub fn current(&self) -> &RouteEntry {
        self.back_stack
            .last()
            .expect("RouterStack always contains at least the root route")
    }

    #[must_use]
    pub fn history(&self) -> &[RouteEntry] {
        &self.back_stack
    }

    #[must_use]
    pub fn forward_history(&self) -> &[RouteEntry] {
        &self.forward_stack
    }

    pub fn push(&mut self, entry: RouteEntry) {
        self.back_stack.push(entry);
        self.forward_stack.clear();
        self.transition_direction = TransitionDirection::Forward;
        self.transition_progress = 0.0;
    }

    pub fn replace(&mut self, entry: RouteEntry) {
        if let Some(last) = self.back_stack.last_mut() {
            *last = entry;
        } else {
            self.back_stack.push(entry);
        }
        self.transition_direction = TransitionDirection::Forward;
        self.transition_progress = 0.0;
    }

    pub fn pop(&mut self) -> bool {
        if self.back_stack.len() <= 1 {
            return false;
        }
        if let Some(popped) = self.back_stack.pop() {
            self.forward_stack.push(popped);
            self.transition_direction = TransitionDirection::Backward;
            self.transition_progress = 0.0;
            true
        } else {
            false
        }
    }

    pub fn forward(&mut self) -> bool {
        if let Some(next) = self.forward_stack.pop() {
            self.back_stack.push(next);
            self.transition_direction = TransitionDirection::Forward;
            self.transition_progress = 0.0;
            true
        } else {
            false
        }
    }

    pub fn pop_to_index(&mut self, index: usize) -> bool {
        if index >= self.back_stack.len().saturating_sub(1) {
            return false;
        }
        while self.back_stack.len() - 1 > index {
            if let Some(popped) = self.back_stack.pop() {
                self.forward_stack.push(popped);
            }
        }
        self.transition_direction = TransitionDirection::Backward;
        self.transition_progress = 0.0;
        true
    }

    #[must_use]
    pub fn can_pop(&self) -> bool {
        self.back_stack.len() > 1
    }

    #[must_use]
    pub fn can_forward(&self) -> bool {
        !self.forward_stack.is_empty()
    }

    #[must_use]
    pub fn transition(&self) -> (TransitionDirection, f32) {
        (self.transition_direction, self.transition_progress)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        if self.transition_direction == TransitionDirection::None {
            return false;
        }
        let dur = self.transition_duration.max(0.001);
        self.transition_progress = (self.transition_progress + dt.max(0.0) / dur).min(1.0);
        if self.transition_progress >= 1.0 {
            self.transition_direction = TransitionDirection::None;
        }
        true
    }

    #[must_use]
    pub fn breadcrumb_items(&self) -> Vec<Crumb> {
        self.back_stack
            .iter()
            .map(|entry| Crumb::new(entry.id, entry.label.clone()))
            .collect()
    }
}
