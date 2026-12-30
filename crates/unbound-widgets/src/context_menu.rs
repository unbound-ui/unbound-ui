
use core::sync::atomic::{AtomicU8, Ordering};

use unbound_math::{Rect, Vec2};
use unbound_theme::SurfaceOverride;

use accesskit::Role;
use unbound_a11y::A11yNode;

use crate::menu::{
    MENU_QUICK_ACTION_MIN_WIDTH, MenuDesc, MenuFooter, MenuItem, MenuItemId,
    MenuQuickAction, MenuState, find_menu_item_by_id, find_menu_item_by_path,
    find_menu_item_by_path_mut, measure_menu_width, menu_item_node, sanitize_menu_separators,
    set_menu_item_checked_by_id, set_menu_item_segment_by_id,
};
use crate::overlay::{Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextClose {
    Escape,
    ClickOutside,
    Selection,
    Scroll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionToken(pub u64);

impl SessionToken {
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContextMenuDismissReason {
    Escape,
    ClickOutside,
    Activated,
    Scroll,
    FocusLost,
    DockMutation,
    Replaced,
    HostGone,
}

impl From<ContextClose> for ContextMenuDismissReason {
    fn from(value: ContextClose) -> Self {
        match value {
            ContextClose::Escape => Self::Escape,
            ContextClose::ClickOutside => Self::ClickOutside,
            ContextClose::Selection => Self::Activated,
            ContextClose::Scroll => Self::Scroll,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuInteraction {
    Activated {
        id: MenuItemId,
        token: SessionToken,
    },
    Toggled {
        id: MenuItemId,
        checked: bool,
        token: SessionToken,
    },
    SegmentSelected {
        id: MenuItemId,
        value: String,
        token: SessionToken,
    },
}

#[derive(Clone, Debug, Default)]
pub struct ContextMenuService {
    open: bool,
    session_token: SessionToken,
    last_dismiss_reason: Option<ContextMenuDismissReason>,
    quick_actions: Vec<MenuQuickAction>,
    items: Vec<MenuItem>,
    state: ContextMenuState,
    surface_override: Option<SurfaceOverride>,
    style_patch: crate::style_patch::StylePatch,
    footer: Option<MenuFooter>,
}

impl ContextMenuService {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_surface_override(&mut self, surface_override: Option<SurfaceOverride>) {
        self.surface_override = surface_override;
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    pub fn set_style_patch(&mut self, style_patch: crate::style_patch::StylePatch) {
        self.style_patch = style_patch;
    }

    #[must_use]
    pub const fn with_style_patch(mut self, style_patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = style_patch;
        self
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    #[must_use]
    pub const fn session_token(&self) -> SessionToken {
        self.session_token
    }

    #[must_use]
    pub const fn last_dismiss_reason(&self) -> Option<ContextMenuDismissReason> {
        self.last_dismiss_reason
    }

    #[must_use]
    pub const fn open_anchor(&self) -> Vec2 {
        self.state.anchor
    }

    #[must_use]
    pub const fn state(&self) -> &ContextMenuState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut ContextMenuState {
        &mut self.state
    }

    #[must_use]
    pub fn quick_actions(&self) -> &[MenuQuickAction] {
        &self.quick_actions
    }

    #[must_use]
    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    #[must_use]
    pub const fn footer(&self) -> Option<&MenuFooter> {
        self.footer.as_ref()
    }

    pub fn set_footer(&mut self, footer: Option<MenuFooter>) {
        self.footer = footer;
    }

    pub fn open(
        &mut self,
        anchor: Vec2,
        target: u64,
        return_focus: Option<u64>,
        items: Vec<MenuItem>,
    ) -> Option<SessionToken> {
        self.open_with_quick_actions(anchor, target, return_focus, Vec::new(), items)
    }

    pub fn open_with_quick_actions(
        &mut self,
        anchor: Vec2,
        target: u64,
        return_focus: Option<u64>,
        quick_actions: Vec<MenuQuickAction>,
        items: Vec<MenuItem>,
    ) -> Option<SessionToken> {
        let cleaned = sanitize_menu_separators(items);
        if quick_actions.is_empty() && !cleaned.iter().any(|item| !item.separator) {
            return None;
        }
        if self.open {
            self.last_dismiss_reason = Some(ContextMenuDismissReason::Replaced);
            self.state.close(ContextClose::ClickOutside);
        }
        self.session_token = SessionToken(self.session_token.0.saturating_add(1).max(1));
        self.open = true;
        self.quick_actions = quick_actions;
        self.items = cleaned;
        self.footer = None;
        self.state.open_at(anchor, target, return_focus);
        self.state.set_session_token(self.session_token);
        Some(self.session_token)
    }

    pub fn open_with_footer(
        &mut self,
        anchor: Vec2,
        target: u64,
        return_focus: Option<u64>,
        items: Vec<MenuItem>,
        footer: Option<MenuFooter>,
    ) -> Option<SessionToken> {
        let token = self.open(anchor, target, return_focus, items)?;
        self.footer = footer;
        Some(token)
    }

    pub fn open_anchored(
        &mut self,
        anchor_rect: Rect,
        placement: Placement,
        target: u64,
        return_focus: Option<u64>,
        items: Vec<MenuItem>,
    ) -> Option<SessionToken> {
        let cleaned = sanitize_menu_separators(items);
        if !cleaned.iter().any(|item| !item.separator) {
            return None;
        }
        if self.open {
            self.last_dismiss_reason = Some(ContextMenuDismissReason::Replaced);
            self.state.close(ContextClose::ClickOutside);
        }
        self.session_token = SessionToken(self.session_token.0.saturating_add(1).max(1));
        self.open = true;
        self.quick_actions = Vec::new();
        self.items = cleaned;
        self.footer = None;
        self.state
            .open_anchored(anchor_rect, placement, target, return_focus);
        self.state.set_session_token(self.session_token);
        Some(self.session_token)
    }

    pub fn patch_items(&mut self, token: SessionToken, items: Vec<MenuItem>) -> bool {
        if !self.open || token != self.session_token {
            return false;
        }
        let cleaned = sanitize_menu_separators(items);
        if self.quick_actions.is_empty() && !cleaned.iter().any(|item| !item.separator) {
            return false;
        }
        self.items = cleaned;
        true
    }

    pub fn patch_submenu(
        &mut self,
        token: SessionToken,
        parent_id: &MenuItemId,
        items: Vec<MenuItem>,
    ) -> bool {
        if !self.open || token != self.session_token {
            return false;
        }
        let cleaned = sanitize_menu_separators(items);
        patch_submenu_by_id(&mut self.items, parent_id.as_str(), cleaned)
    }

    pub fn dismiss(&mut self, reason: ContextMenuDismissReason) -> Option<SessionToken> {
        if !self.open {
            return None;
        }
        self.open = false;
        self.last_dismiss_reason = Some(reason);
        self.quick_actions.clear();
        self.items.clear();
        self.footer = None;
        let close = match reason {
            ContextMenuDismissReason::Escape => ContextClose::Escape,
            ContextMenuDismissReason::Activated => ContextClose::Selection,
            ContextMenuDismissReason::Scroll => ContextClose::Scroll,
            ContextMenuDismissReason::ClickOutside
            | ContextMenuDismissReason::FocusLost
            | ContextMenuDismissReason::DockMutation
            | ContextMenuDismissReason::Replaced
            | ContextMenuDismissReason::HostGone => ContextClose::ClickOutside,
        };
        self.state.close(close);
        Some(self.session_token)
    }

    pub fn activate_by_id(&mut self, id: &str, token: SessionToken) -> Option<MenuInteraction> {
        if !self.open || token != self.session_token {
            return None;
        }
        if let Some(qa) = self.quick_actions.iter().find(|qa| qa.id.as_str() == id) {
            if !qa.enabled {
                return None;
            }
            let semantic_id = qa.id.clone();
            let _ = self.dismiss(ContextMenuDismissReason::Activated);
            return Some(MenuInteraction::Activated {
                id: semantic_id,
                token,
            });
        }
        let target = find_menu_item_by_id(&self.items, id)?;
        if !target.is_leaf() || target.disabled {
            return None;
        }
        let semantic_id = target.id.clone()?;
        let keep_open = target.is_keep_open();
        let checked_now = target.checked;
        let is_switch = target.is_switch;

        if is_switch || keep_open {
            if let Some(cur) = checked_now {
                let next = !cur;
                set_menu_item_checked_by_id(&mut self.items, id, next);
                return Some(MenuInteraction::Toggled {
                    id: semantic_id,
                    checked: next,
                    token,
                });
            }
        }

        if keep_open {
            return Some(MenuInteraction::Activated {
                id: semantic_id,
                token,
            });
        }

        let _ = self.dismiss(ContextMenuDismissReason::Activated);
        Some(MenuInteraction::Activated {
            id: semantic_id,
            token,
        })
    }

    pub fn activate_by_path(
        &mut self,
        path: &[usize],
        token: SessionToken,
    ) -> Option<MenuInteraction> {
        if !self.open || token != self.session_token {
            return None;
        }
        let id = find_menu_item_by_path(&self.items, path)?
            .id
            .as_ref()?
            .as_str()
            .to_owned();
        self.activate_by_id(&id, token)
    }

    pub fn toggle_by_id(
        &mut self,
        id: &str,
        checked: bool,
        token: SessionToken,
    ) -> Option<MenuInteraction> {
        if !self.open || token != self.session_token {
            return None;
        }
        let target = find_menu_item_by_id(&self.items, id)?;
        if !target.is_leaf() || target.disabled {
            return None;
        }
        let semantic_id = target.id.clone()?;
        set_menu_item_checked_by_id(&mut self.items, id, checked);
        Some(MenuInteraction::Toggled {
            id: semantic_id,
            checked,
            token,
        })
    }

    pub fn select_segment(
        &mut self,
        id: &str,
        value: impl Into<String>,
        token: SessionToken,
    ) -> Option<MenuInteraction> {
        if !self.open || token != self.session_token {
            return None;
        }
        let val = value.into();
        let target = find_menu_item_by_id(&self.items, id)?;
        if target.disabled || target.separator {
            return None;
        }
        let semantic_id = target.id.clone()?;
        if !set_menu_item_segment_by_id(&mut self.items, id, val.clone()) {
            return None;
        }
        Some(MenuInteraction::SegmentSelected {
            id: semantic_id,
            value: val,
            token,
        })
    }

    pub fn set_slider_value_by_path(
        &mut self,
        path: &[usize],
        value: f32,
        token: SessionToken,
    ) -> Option<f32> {
        if !self.open || token != self.session_token {
            return None;
        }
        let item = find_menu_item_by_path_mut(&mut self.items, path)?;
        if item.disabled || item.separator {
            return None;
        }
        let spec = item.slider.as_mut()?;
        let quantized = spec.quantize(value);
        spec.value = quantized;
        Some(quantized)
    }

    #[must_use]
    pub fn current_desc(&self, min_width: f32, max_width: f32, viewport: Rect) -> Option<MenuDesc> {
        self.current_desc_with_theme(min_width, max_width, viewport, None)
    }

    #[must_use]
    pub fn current_desc_with_theme(
        &self,
        min_width: f32,
        max_width: f32,
        viewport: Rect,
        theme: Option<&unbound_theme::ResolvedTheme>,
    ) -> Option<MenuDesc> {
        if !self.open || (self.items.is_empty() && self.quick_actions.is_empty()) {
            return None;
        }
        let mut base =
            MenuDesc::context_menu(Rect::new(0.0, 0.0, min_width, 0.0), self.items.clone())
                .with_quick_actions(self.quick_actions.clone())
                .with_footer_opt(self.footer.clone())
                .with_style_patch(self.style_patch);
        base.surface_override = self.surface_override;
        if let Some(resolved) = theme {
            base = base.apply_resolved_theme(resolved);
        }
        Some(
            self.state
                .desc_at_auto_width(base, min_width, max_width, viewport),
        )
    }

    #[must_use]
    pub fn current_a11y_nodes(
        &self,
        root_node: u64,
        min_width: f32,
        max_width: f32,
        viewport: Rect,
    ) -> Vec<(u64, A11yNode)> {
        let Some(desc) = self.current_desc(min_width, max_width, viewport) else {
            return Vec::new();
        };
        let selectable_count = desc
            .items
            .iter()
            .filter(|it| !it.separator && !it.loading)
            .count();
        let mut root_a11y = A11yNode::new(Role::Menu, "Context menu", desc.rect)
            .with_size_of_set(selectable_count);
        if let Some(hl) = self
            .state
            .menu
            .highlighted
            .filter(|&i| i < desc.items.len())
        {
            root_a11y = root_a11y.with_active_descendant(menu_item_node(root_node, hl));
        }
        let mut nodes = Vec::with_capacity(1 + desc.items.len());
        nodes.push((root_node, root_a11y));
        for index in 0..desc.items.len() {
            if let Some(item_node) = desc.item_a11y(index) {
                nodes.push((menu_item_node(root_node, index), item_node));
            }
        }
        nodes
    }
}

fn patch_submenu_by_id(items: &mut [MenuItem], parent_id: &str, new_sub: Vec<MenuItem>) -> bool {
    for item in items {
        if item
            .id
            .as_ref()
            .is_some_and(|item_id| item_id.as_str() == parent_id)
        {
            item.submenu = Some(new_sub);
            return true;
        }
        if let Some(sub) = item.submenu.as_deref_mut() {
            if patch_submenu_by_id(sub, parent_id, new_sub.clone()) {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MenuSection {
    pub id: &'static str,
    pub order: i32,
}

impl MenuSection {
    #[must_use]
    pub const fn new(id: &'static str, order: i32) -> Self {
        Self { id, order }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuContribution {
    pub section: MenuSection,
    pub order: i32,
    pub item: MenuItem,
}

impl MenuContribution {
    #[must_use]
    pub fn new(section: MenuSection, order: i32, item: MenuItem) -> Self {
        Self {
            section,
            order,
            item,
        }
    }
}

pub trait MenuContributor<Ctx> {
    fn contribute(&self, ctx: &Ctx, out: &mut Vec<MenuContribution>);
}

struct FnContributor<Ctx, F> {
    func: F,
    _marker: core::marker::PhantomData<fn(&Ctx)>,
}

impl<Ctx, F> MenuContributor<Ctx> for FnContributor<Ctx, F>
where
    F: Fn(&Ctx, &mut Vec<MenuContribution>),
{
    fn contribute(&self, ctx: &Ctx, out: &mut Vec<MenuContribution>) {
        (self.func)(ctx, out);
    }
}

pub struct MenuComposer<'a, Ctx> {
    contributors: Vec<Box<dyn MenuContributor<Ctx> + 'a>>,
}

impl<'a, Ctx: 'a> Default for MenuComposer<'a, Ctx> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, Ctx: 'a> MenuComposer<'a, Ctx> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            contributors: Vec::new(),
        }
    }

    pub fn register<C>(&mut self, contributor: C) -> &mut Self
    where
        C: MenuContributor<Ctx> + 'a,
    {
        self.contributors.push(Box::new(contributor));
        self
    }

    pub fn register_fn<F>(&mut self, func: F) -> &mut Self
    where
        F: Fn(&Ctx, &mut Vec<MenuContribution>) + 'a,
    {
        self.contributors.push(Box::new(FnContributor {
            func,
            _marker: core::marker::PhantomData,
        }));
        self
    }

    #[must_use]
    pub fn contributor_count(&self) -> usize {
        self.contributors.len()
    }

    #[must_use]
    pub fn compose(&self, ctx: &Ctx) -> Vec<MenuItem> {
        let mut raw: Vec<MenuContribution> = Vec::new();
        for contributor in &self.contributors {
            contributor.contribute(ctx, &mut raw);
        }
        compose_contributions(raw)
    }
}

#[must_use]
pub fn compose_contributions(contributions: Vec<MenuContribution>) -> Vec<MenuItem> {
    if contributions.is_empty() {
        return Vec::new();
    }

    let mut indexed: Vec<(usize, MenuContribution)> =
        contributions.into_iter().enumerate().collect();
    indexed.sort_by(|(idx_a, a), (idx_b, b)| {
        a.section
            .order
            .cmp(&b.section.order)
            .then_with(|| a.section.id.cmp(b.section.id))
            .then_with(|| a.order.cmp(&b.order))
            .then_with(|| idx_a.cmp(idx_b))
    });

    let mut assembled: Vec<MenuItem> = Vec::with_capacity(indexed.len() + 8);
    let mut last_section_id: Option<&'static str> = None;

    for (_, contrib) in indexed {
        if let Some(prev_sec) = last_section_id {
            if prev_sec != contrib.section.id
                && !assembled.last().is_some_and(|item| item.separator)
            {
                assembled.push(MenuItem::separator());
            }
        }
        last_section_id = Some(contrib.section.id);
        assembled.push(contrib.item);
    }

    sanitize_menu_separators(assembled)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextKey {
    Up,
    Down,
    Home,
    End,
    Right,
    Left,
    Enter,
    Space,
    Escape,
    Char(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuKeyAction {
    Moved(Option<usize>),
    SubmenuOpened {
        open_path: Vec<usize>,
        highlighted: Option<usize>,
    },
    SubmenuClosed {
        open_path: Vec<usize>,
        highlighted: Option<usize>,
    },
    Activated {
        open_path: Vec<usize>,
        item_index: usize,
    },
    Dismissed,
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuHorizontalDirection {
    Right,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuVerticalDirection {
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MenuDirectionLock {
    pub horizontal: MenuHorizontalDirection,
    pub vertical: MenuVerticalDirection,
}

impl MenuDirectionLock {
    const fn encode(lock: Option<Self>) -> u8 {
        match lock {
            None => 0,
            Some(Self {
                horizontal: MenuHorizontalDirection::Right,
                vertical: MenuVerticalDirection::Down,
            }) => 1,
            Some(Self {
                horizontal: MenuHorizontalDirection::Right,
                vertical: MenuVerticalDirection::Up,
            }) => 2,
            Some(Self {
                horizontal: MenuHorizontalDirection::Left,
                vertical: MenuVerticalDirection::Down,
            }) => 3,
            Some(Self {
                horizontal: MenuHorizontalDirection::Left,
                vertical: MenuVerticalDirection::Up,
            }) => 4,
        }
    }

    const fn decode(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self {
                horizontal: MenuHorizontalDirection::Right,
                vertical: MenuVerticalDirection::Down,
            }),
            2 => Some(Self {
                horizontal: MenuHorizontalDirection::Right,
                vertical: MenuVerticalDirection::Up,
            }),
            3 => Some(Self {
                horizontal: MenuHorizontalDirection::Left,
                vertical: MenuVerticalDirection::Down,
            }),
            4 => Some(Self {
                horizontal: MenuHorizontalDirection::Left,
                vertical: MenuVerticalDirection::Up,
            }),
            _ => None,
        }
    }
}

#[derive(Default)]
struct DirectionLockCell(AtomicU8);

impl DirectionLockCell {
    const fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    fn get(&self) -> Option<MenuDirectionLock> {
        MenuDirectionLock::decode(self.0.load(Ordering::Relaxed))
    }

    fn set(&self, lock: Option<MenuDirectionLock>) {
        self.0
            .store(MenuDirectionLock::encode(lock), Ordering::Relaxed);
    }
}

impl Clone for DirectionLockCell {
    fn clone(&self) -> Self {
        Self(AtomicU8::new(self.0.load(Ordering::Relaxed)))
    }
}

impl core::fmt::Debug for DirectionLockCell {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("DirectionLockCell")
            .field(&self.get())
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub open: bool,
    pub anchor: Vec2,
    pub anchor_rect: Option<Rect>,
    pub placement: Placement,
    pub target: Option<u64>,
    pub return_focus: Option<u64>,
    pub menu: MenuState,
    pub close_reason: Option<ContextClose>,
    pub session_token: SessionToken,
    direction_lock: DirectionLockCell,
}

impl Default for ContextMenuState {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextMenuState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            open: false,
            anchor: Vec2::ZERO,
            anchor_rect: None,
            placement: Placement::BottomStart,
            target: None,
            return_focus: None,
            menu: MenuState::new(),
            close_reason: None,
            session_token: SessionToken(0),
            direction_lock: DirectionLockCell::new(),
        }
    }

    pub fn open_at(&mut self, anchor: Vec2, target: u64, return_focus: Option<u64>) {
        self.open = true;
        self.anchor = anchor;
        self.anchor_rect = None;
        self.placement = Placement::BottomStart;
        self.target = Some(target);
        self.return_focus = return_focus;
        self.menu = MenuState::new();
        self.close_reason = None;
        self.session_token = SessionToken(self.session_token.0.saturating_add(1).max(1));
        self.direction_lock.set(None);
    }

    pub fn open_anchored(
        &mut self,
        anchor_rect: Rect,
        placement: Placement,
        target: u64,
        return_focus: Option<u64>,
    ) {
        self.open = true;
        self.anchor = anchor_rect.origin;
        self.anchor_rect = Some(anchor_rect);
        self.placement = placement;
        self.target = Some(target);
        self.return_focus = return_focus;
        self.menu = MenuState::new();
        self.close_reason = None;
        self.session_token = SessionToken(self.session_token.0.saturating_add(1).max(1));
        self.direction_lock.set(None);
    }

    pub fn set_session_token(&mut self, token: SessionToken) {
        self.session_token = token;
    }

    #[must_use]
    pub fn direction_lock(&self) -> Option<MenuDirectionLock> {
        self.direction_lock.get()
    }

    pub fn set_direction_lock(&mut self, lock: Option<MenuDirectionLock>) {
        self.direction_lock.set(lock);
    }

    pub fn reset_direction_lock(&mut self) {
        self.direction_lock.set(None);
    }

    pub fn close(&mut self, reason: ContextClose) {
        if !self.open {
            return;
        }
        self.open = false;
        self.anchor_rect = None;
        self.placement = Placement::BottomStart;
        self.close_reason = Some(reason);
        self.menu = MenuState::new();
        self.direction_lock.set(None);
    }

    pub fn take_close_reason(&mut self) -> Option<ContextClose> {
        self.close_reason.take()
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    #[must_use]
    pub fn place(&self, size: Vec2, viewport: Rect) -> Rect {
        self.place_with_min_height(
            size,
            crate::menu::CONTEXT_MENU_ITEM_HEIGHT * 3.0 + 8.0,
            viewport,
        )
    }

    #[must_use]
    pub fn place_with_min_height(&self, size: Vec2, min_height: f32, viewport: Rect) -> Rect {
        if let Some(anchor_rect) = self.anchor_rect {
            let width = size.x.max(0.0).min(viewport.size.x.max(0.0));
            let natural_h = size.y.max(0.0);
            let min_h = min_height.max(0.0).min(natural_h);
            return place_adaptive_popup(
                anchor_rect,
                Vec2::new(width, natural_h),
                Vec2::new(width, min_h),
                viewport,
                self.placement,
                TOOLTIP_VIEWPORT_MARGIN,
            )
            .rect;
        }
        let max = viewport.max();
        let width = size.x.max(0.0).min(viewport.size.x.max(0.0));
        let natural_h = size.y.max(0.0);

        let m = TOOLTIP_VIEWPORT_MARGIN.min(viewport.size.y.max(0.0) * 0.5);
        let safe_top = viewport.origin.y + m;
        let safe_bottom = (max.y - m).max(safe_top);
        let safe_h = (safe_bottom - safe_top).max(0.0);
        let space_below = (safe_bottom - self.anchor.y).max(0.0);
        let space_above = (self.anchor.y - safe_top).max(0.0);

        let lock = if let Some(existing) = self.direction_lock.get() {
            existing
        } else {
            let horizontal = if self.anchor.x + width <= max.x {
                MenuHorizontalDirection::Right
            } else if self.anchor.x - width >= viewport.origin.x
                || (self.anchor.x - viewport.origin.x) > (max.x - self.anchor.x)
            {
                MenuHorizontalDirection::Left
            } else {
                MenuHorizontalDirection::Right
            };

            let fits_below = self.anchor.y + natural_h <= max.y;
            let fits_above = self.anchor.y - natural_h >= viewport.origin.y;
            let vertical = if fits_below {
                MenuVerticalDirection::Down
            } else if fits_above {
                MenuVerticalDirection::Up
            } else if space_below >= space_above {
                MenuVerticalDirection::Down
            } else {
                MenuVerticalDirection::Up
            };

            let computed = MenuDirectionLock {
                horizontal,
                vertical,
            };
            if self.open {
                self.direction_lock.set(Some(computed));
            }
            computed
        };

        let max_x = (max.x - width).max(viewport.origin.x);
        let x = match lock.horizontal {
            MenuHorizontalDirection::Right => self.anchor.x.clamp(viewport.origin.x, max_x),
            MenuHorizontalDirection::Left => {
                (self.anchor.x - width).clamp(viewport.origin.x, max_x)
            }
        };

        let (y, height) = match lock.vertical {
            MenuVerticalDirection::Down => {
                if self.anchor.y + natural_h <= max.y {
                    let y = self.anchor.y.clamp(
                        viewport.origin.y,
                        (max.y - natural_h).max(viewport.origin.y),
                    );
                    (y, natural_h)
                } else if space_below > 0.0 {
                    let h = space_below.min(natural_h);
                    let y = self
                        .anchor
                        .y
                        .clamp(safe_top, (safe_bottom - h).max(safe_top));
                    (y, h)
                } else {
                    let h = safe_h.min(natural_h);
                    (safe_top, h)
                }
            }
            MenuVerticalDirection::Up => {
                if self.anchor.y - natural_h >= viewport.origin.y {
                    let y = (self.anchor.y - natural_h).clamp(
                        viewport.origin.y,
                        (max.y - natural_h).max(viewport.origin.y),
                    );
                    (y, natural_h)
                } else if space_above > 0.0 {
                    let h = space_above.min(natural_h);
                    let y = (self.anchor.y - h).clamp(safe_top, (safe_bottom - h).max(safe_top));
                    (y, h)
                } else {
                    let h = safe_h.min(natural_h);
                    (safe_top, h)
                }
            }
        };

        Rect::new(x, y, width, height)
    }

    #[must_use]
    pub fn desc_at(&self, mut desc: MenuDesc, viewport: Rect) -> MenuDesc {
        let size = Vec2::new(desc.rect.size.x, desc.content_height());
        let min_h =
            desc.item_height * 3.0 + desc.effective_panel_padding() * 2.0 + desc.footer_height();
        desc.rect = self.place_with_min_height(size, min_h, viewport);
        desc.viewport = Some(viewport);
        desc
    }

    #[must_use]
    pub fn desc_at_auto_width(
        &self,
        mut desc: MenuDesc,
        min_width: f32,
        max_width: f32,
        viewport: Rect,
    ) -> MenuDesc {
        let min_w = min_width.max(1.0);
        let max_w = max_width.max(min_w);
        let mut width = measure_menu_width(&desc.items, min_w, max_w);
        let pad_x = desc.effective_panel_padding();
        if !desc.quick_actions.is_empty() {
            let per_cell_min_w = desc
                .quick_actions
                .iter()
                .map(|action| {
                    let label_w = crate::menu::measure_quick_action_label_width(&action.label);
                    MENU_QUICK_ACTION_MIN_WIDTH.max(label_w + 16.0)
                })
                .fold(MENU_QUICK_ACTION_MIN_WIDTH, f32::max);
            let qa_min_w = desc.quick_actions.len() as f32 * per_cell_min_w + pad_x * 2.0;
            width = width.max(qa_min_w).clamp(min_w, max_w);
        }
        let size = Vec2::new(width, desc.content_height());
        let min_h = desc.item_height * 3.0 + pad_x * 2.0 + desc.footer_height();
        desc.rect = self.place_with_min_height(size, min_h, viewport);
        desc.viewport = Some(viewport);
        desc
    }

    #[must_use]
    pub fn placed(&self, size: Vec2, viewport: Rect) -> Rect {
        let min_h = (crate::menu::CONTEXT_MENU_ITEM_HEIGHT * 3.0 + 8.0).min(size.y.max(0.0));
        let anchor_rect = self
            .anchor_rect
            .unwrap_or_else(|| Rect::new(self.anchor.x, self.anchor.y, 0.0, 0.0));
        place_adaptive_popup(
            anchor_rect,
            size,
            Vec2::new(size.x, min_h),
            viewport,
            self.placement,
            TOOLTIP_VIEWPORT_MARGIN,
        )
        .rect
    }

    pub fn handle_keyboard_session(
        &mut self,
        desc: &MenuDesc,
        key: ContextKey,
    ) -> ContextMenuKeyAction {
        match key {
            ContextKey::Up => {
                let hl = self.menu.move_highlight(desc, false);
                ContextMenuKeyAction::Moved(hl)
            }
            ContextKey::Down => {
                let hl = self.menu.move_highlight(desc, true);
                ContextMenuKeyAction::Moved(hl)
            }
            ContextKey::Home => {
                let first = self
                    .menu
                    .open_items(desc)
                    .iter()
                    .position(crate::menu::MenuItem::selectable);
                self.menu.highlighted = first;
                ContextMenuKeyAction::Moved(first)
            }
            ContextKey::End => {
                let last = self
                    .menu
                    .open_items(desc)
                    .iter()
                    .rposition(crate::menu::MenuItem::selectable);
                self.menu.highlighted = last;
                ContextMenuKeyAction::Moved(last)
            }
            ContextKey::Char(ch) => {
                let hl = self.menu.typeahead(desc, ch);
                ContextMenuKeyAction::Moved(hl)
            }
            ContextKey::Right => {
                if self.menu.expand(desc) {
                    let highlighted = self.menu.move_highlight(desc, true);
                    ContextMenuKeyAction::SubmenuOpened {
                        open_path: self.menu.open_path.clone(),
                        highlighted,
                    }
                } else {
                    ContextMenuKeyAction::Ignored
                }
            }
            ContextKey::Left | ContextKey::Escape => {
                if self.menu.collapse() {
                    ContextMenuKeyAction::SubmenuClosed {
                        open_path: self.menu.open_path.clone(),
                        highlighted: self.menu.highlighted,
                    }
                } else {
                    self.close(ContextClose::Escape);
                    ContextMenuKeyAction::Dismissed
                }
            }
            ContextKey::Enter | ContextKey::Space => {
                if let Some(hl) = self.menu.highlighted {
                    let is_submenu = self
                        .menu
                        .open_items(desc)
                        .get(hl)
                        .is_some_and(crate::menu::MenuItem::has_submenu);
                    if is_submenu && self.menu.expand(desc) {
                        let highlighted = self.menu.move_highlight(desc, true);
                        return ContextMenuKeyAction::SubmenuOpened {
                            open_path: self.menu.open_path.clone(),
                            highlighted,
                        };
                    }
                }
                let open_path = self.menu.open_path.clone();
                if let Some(item_index) = self.menu.activate(desc) {
                    self.close(ContextClose::Selection);
                    ContextMenuKeyAction::Activated {
                        open_path,
                        item_index,
                    }
                } else {
                    ContextMenuKeyAction::Ignored
                }
            }
        }
    }

    pub fn key_with_path(
        &mut self,
        desc: &MenuDesc,
        key: ContextKey,
    ) -> Option<(Vec<usize>, usize)> {
        match self.handle_keyboard_session(desc, key) {
            ContextMenuKeyAction::Activated {
                open_path,
                item_index,
            } => Some((open_path, item_index)),
            _ => None,
        }
    }

    pub fn key(&mut self, desc: &MenuDesc, key: ContextKey) -> Option<usize> {
        self.key_with_path(desc, key).map(|(_, index)| index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::MenuItem;

    fn desc() -> MenuDesc {
        MenuDesc::new(
            Rect::new(0.0, 0.0, 200.0, 0.0),
            vec![
                MenuItem::action("Cut").with_shortcut("Ctrl+X"),
                MenuItem::separator(),
                MenuItem::action("Copy").with_shortcut("Ctrl+C"),
            ],
        )
    }

    #[test]
    fn opening_records_the_anchor_target_and_focus() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::new(40.0, 50.0), 9, Some(3));
        assert!(state.is_open());
        assert_eq!(state.target, Some(9));
        assert_eq!(state.return_focus, Some(3));
        assert!(state.close_reason.is_none());
    }

    #[test]
    fn closing_records_the_reason_once() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::ZERO, 1, None);
        state.close(ContextClose::ClickOutside);
        assert!(!state.is_open());
        assert_eq!(state.take_close_reason(), Some(ContextClose::ClickOutside));
        assert_eq!(state.take_close_reason(), None);
    }

    #[test]
    fn a_menu_near_the_bottom_right_flips_inside_the_viewport() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::new(780.0, 700.0), 1, None);
        let placed = state.place(Vec2::new(200.0, 160.0), Rect::new(0.0, 0.0, 800.0, 600.0));
        assert!(placed.max().x <= 800.0);
        assert!(placed.max().y <= 600.0);
        assert!(placed.origin.x >= 0.0 && placed.origin.y >= 0.0);
        assert_eq!(placed.origin.x, 580.0, "the menu flips left of the pointer");
        assert_eq!(placed.origin.y, 440.0, "the menu flips above the pointer");
    }

    #[test]
    fn service_rejects_empty_or_separator_only_menus() {
        let mut svc = ContextMenuService::new();
        assert!(svc.open(Vec2::ZERO, 1, None, vec![]).is_none());
        assert!(
            svc.open(Vec2::ZERO, 1, None, vec![MenuItem::separator()])
                .is_none()
        );
        assert!(!svc.is_open());
        assert_eq!(svc.session_token(), SessionToken(0));
    }

    #[test]
    fn service_replaces_atomically_and_rejects_stale_tokens() {
        let mut svc = ContextMenuService::new();
        let t1 = svc
            .open(
                Vec2::new(10.0, 20.0),
                1,
                None,
                vec![MenuItem::action("Open").with_id("open")],
            )
            .expect("first open succeeds");
        let t2 = svc
            .open(
                Vec2::new(30.0, 40.0),
                2,
                None,
                vec![MenuItem::action("Copy").with_id("copy")],
            )
            .expect("second open replaces first");
        assert!(t2 > t1);
        assert_eq!(
            svc.last_dismiss_reason(),
            Some(ContextMenuDismissReason::Replaced)
        );
        assert!(
            svc.activate_by_id("copy", t1).is_none(),
            "stale token must be silently ignored"
        );
        assert!(svc.is_open());
        assert_eq!(
            svc.activate_by_id("copy", t2),
            Some(MenuInteraction::Activated {
                id: MenuItemId::new("copy"),
                token: t2,
            })
        );
        assert!(!svc.is_open());
        assert_eq!(
            svc.last_dismiss_reason(),
            Some(ContextMenuDismissReason::Activated)
        );
    }

    #[test]
    fn service_keeps_menu_open_on_switch_and_segment_and_resolves_nested_leaf() {
        use crate::menu::SegmentOption;
        let mut svc = ContextMenuService::new();
        let token = svc
            .open(
                Vec2::new(12.0, 24.0),
                7,
                None,
                vec![
                    MenuItem::action("Generate")
                        .with_id("gen")
                        .with_submenu(vec![
                            MenuItem::switch("gen.sub", "Include subfolders", false),
                            MenuItem::segment(
                                "gen.quality",
                                "Quality",
                                vec![
                                    SegmentOption::new("fast", "Fast"),
                                    SegmentOption::new("high", "High"),
                                ],
                                "fast",
                            ),
                            MenuItem::separator(),
                            MenuItem::action("Run").with_id("gen.run"),
                        ]),
                ],
            )
            .expect("open submenu");

        assert!(svc.activate_by_id("gen", token).is_none());
        assert!(svc.is_open());

        assert_eq!(
            svc.activate_by_path(&[0, 0], token),
            Some(MenuInteraction::Toggled {
                id: MenuItemId::new("gen.sub"),
                checked: true,
                token,
            })
        );
        assert!(svc.is_open());

        assert_eq!(
            svc.select_segment("gen.quality", "high", token),
            Some(MenuInteraction::SegmentSelected {
                id: MenuItemId::new("gen.quality"),
                value: "high".to_owned(),
                token,
            })
        );
        assert!(svc.is_open());

        assert_eq!(
            svc.activate_by_path(&[0, 3], token),
            Some(MenuInteraction::Activated {
                id: MenuItemId::new("gen.run"),
                token,
            })
        );
        assert!(!svc.is_open());
    }

    #[test]
    fn the_descriptor_gets_the_placed_rectangle_and_its_content_height() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::new(10.0, 20.0), 1, None);
        let placed = state.desc_at(desc(), Rect::new(0.0, 0.0, 800.0, 600.0));
        assert_eq!(placed.rect.origin, Vec2::new(10.0, 20.0));
        assert!(placed.rect.size.y >= 60.0);
    }

    #[test]
    fn escape_closes_and_restores_nothing_but_the_reason() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::ZERO, 1, Some(4));
        let desc = desc();
        assert_eq!(state.key(&desc, ContextKey::Escape), None);
        assert!(!state.is_open());
        assert_eq!(state.take_close_reason(), Some(ContextClose::Escape));
    }

    #[test]
    fn enter_activates_the_highlighted_item_and_closes() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::ZERO, 1, None);
        let desc = desc();
        state.key(&desc, ContextKey::Down);
        let activated = state.key(&desc, ContextKey::Enter);
        assert!(activated.is_some());
        assert!(!state.is_open());
        assert_eq!(state.take_close_reason(), Some(ContextClose::Selection));
    }

    #[test]
    fn up_and_down_skip_separators() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::ZERO, 1, None);
        let desc = desc();
        state.key(&desc, ContextKey::Down);
        state.key(&desc, ContextKey::Down);
        assert_eq!(state.menu.highlighted, Some(2));
    }

    const SEC_NAV: MenuSection = MenuSection::new("navigation", 10);
    const SEC_EDIT: MenuSection = MenuSection::new("edit", 20);
    const SEC_META: MenuSection = MenuSection::new("meta", 30);

    #[derive(Clone, Copy)]
    struct ViewCtx {
        is_tree: bool,
        allow_delete: bool,
    }

    #[test]
    fn composer_merges_shared_contributors_and_inserts_section_separators() {
        let mut composer = MenuComposer::<ViewCtx>::new();
        composer.register_fn(|_ctx, out| {
            out.push(MenuContribution::new(
                SEC_NAV,
                10,
                MenuItem::action("Open").with_id("nav.open"),
            ));
            out.push(MenuContribution::new(
                SEC_META,
                10,
                MenuItem::action("Properties").with_id("meta.props"),
            ));
        });
        composer.register_fn(|ctx, out| {
            if ctx.is_tree {
                out.push(MenuContribution::new(
                    SEC_NAV,
                    20,
                    MenuItem::action("Expand").with_id("nav.expand"),
                ));
            }
            if ctx.allow_delete {
                out.push(MenuContribution::new(
                    SEC_EDIT,
                    10,
                    MenuItem::action("Delete")
                        .with_id("edit.delete")
                        .danger(true),
                ));
            }
        });

        let tree_items = composer.compose(&ViewCtx {
            is_tree: true,
            allow_delete: false,
        });
        let ids: Vec<Option<&str>> = tree_items
            .iter()
            .map(|i| {
                if i.separator {
                    Some("---")
                } else {
                    i.id.as_ref().map(|id| id.as_str())
                }
            })
            .collect();
        assert_eq!(
            ids,
            vec![
                Some("nav.open"),
                Some("nav.expand"),
                Some("---"),
                Some("meta.props"),
            ],
            "empty middle section must not leave duplicate separators"
        );

        let full_items = composer.compose(&ViewCtx {
            is_tree: false,
            allow_delete: true,
        });
        let full_ids: Vec<Option<&str>> = full_items
            .iter()
            .map(|i| {
                if i.separator {
                    Some("---")
                } else {
                    i.id.as_ref().map(|id| id.as_str())
                }
            })
            .collect();
        assert_eq!(
            full_ids,
            vec![
                Some("nav.open"),
                Some("---"),
                Some("edit.delete"),
                Some("---"),
                Some("meta.props"),
            ]
        );
    }

    #[test]
    fn composer_sanitizes_leading_trailing_and_adjacent_separators() {
        let items = compose_contributions(vec![
            MenuContribution::new(SEC_NAV, 0, MenuItem::separator()),
            MenuContribution::new(SEC_NAV, 10, MenuItem::action("Copy").with_id("copy")),
            MenuContribution::new(SEC_NAV, 20, MenuItem::separator()),
            MenuContribution::new(SEC_EDIT, 0, MenuItem::separator()),
            MenuContribution::new(SEC_EDIT, 10, MenuItem::action("Paste").with_id("paste")),
            MenuContribution::new(SEC_META, 0, MenuItem::separator()),
        ]);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].id.as_ref().map(|id| id.as_str()), Some("copy"));
        assert!(items[1].separator);
        assert_eq!(items[2].id.as_ref().map(|id| id.as_str()), Some("paste"));
    }

    #[test]
    fn service_patch_items_and_patch_submenu_validate_session_without_closing() {
        let mut svc = ContextMenuService::new();
        let token = svc
            .open(
                Vec2::new(40.0, 40.0),
                1,
                None,
                vec![
                    MenuItem::loading_placeholder("shell.loading", "Loading..."),
                    MenuItem::action("Open with")
                        .with_id("open_with")
                        .with_lazy_submenu(true),
                ],
            )
            .expect("open succeeds");

        assert!(!svc.patch_items(
            SessionToken(token.raw() + 99),
            vec![MenuItem::action("Bad")]
        ));
        assert!(!svc.patch_submenu(
            SessionToken(token.raw() + 99),
            &MenuItemId::new("open_with"),
            vec![MenuItem::action("Editor").with_id("editor")],
        ));

        assert!(svc.patch_items(
            token,
            vec![
                MenuItem::action("Open").with_id("open"),
                MenuItem::action("Open with")
                    .with_id("open_with")
                    .with_lazy_submenu(true),
            ],
        ));
        assert!(svc.is_open());
        assert_eq!(svc.session_token(), token);
        assert_eq!(svc.items().len(), 2);
        assert_eq!(svc.items()[0].label, "Open");

        assert!(svc.patch_submenu(
            token,
            &MenuItemId::new("open_with"),
            vec![
                MenuItem::action("Code").with_id("app.code"),
                MenuItem::action("Notepad").with_id("app.notepad"),
            ],
        ));
        assert!(svc.is_open());
        assert_eq!(svc.session_token(), token);
        let parent = &svc.items()[1];
        assert!(!parent.needs_lazy_submenu_load());
        assert_eq!(parent.submenu.as_ref().map(Vec::len), Some(2));

        assert!(!svc.patch_submenu(
            token,
            &MenuItemId::new("missing"),
            vec![MenuItem::action("X")],
        ));

        let interaction = svc.activate_by_id("app.code", token);
        assert_eq!(
            interaction,
            Some(MenuInteraction::Activated {
                id: MenuItemId::new("app.code"),
                token,
            })
        );
        assert!(!svc.is_open());
    }

    #[test]
    fn direction_lock_prevents_flipping_above_cursor_after_patch_items_grows_height() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut svc = ContextMenuService::new();
        let token = svc
            .open(
                Vec2::new(120.0, 400.0),
                1,
                None,
                vec![
                    MenuItem::action("Open").with_id("open"),
                    MenuItem::loading_placeholder("loading", "Loading..."),
                ],
            )
            .expect("open succeeds");

        let initial_desc = svc
            .current_desc(200.0, 320.0, viewport)
            .expect("initial desc");
        assert_eq!(initial_desc.rect.origin.y, 400.0);
        assert_eq!(
            svc.state().direction_lock(),
            Some(MenuDirectionLock {
                horizontal: MenuHorizontalDirection::Right,
                vertical: MenuVerticalDirection::Down,
            })
        );

        let expanded: Vec<MenuItem> = (0..10)
            .map(|i| MenuItem::action(format!("Action {i}")).with_id(format!("act.{i}")))
            .collect();
        assert!(svc.patch_items(token, expanded));
        let patched_desc = svc
            .current_desc(200.0, 320.0, viewport)
            .expect("patched desc");
        assert_eq!(
            patched_desc.rect.origin.y, 400.0,
            "direction lock must keep menu anchored below cursor instead of flipping upward"
        );
        assert!(
            patched_desc.rect.max().y <= viewport.max().y,
            "clamped menu must stay inside viewport bottom"
        );
        assert!(
            patched_desc.content_height() > patched_desc.rect.height(),
            "overflowing patched menu should clamp height to enable scrolling"
        );

        let _ = svc.dismiss(ContextMenuDismissReason::Escape);
        assert_eq!(svc.state().direction_lock(), None);
        let _ = svc
            .open(
                Vec2::new(760.0, 560.0),
                2,
                None,
                vec![
                    MenuItem::action("A").with_id("a"),
                    MenuItem::action("B").with_id("b"),
                    MenuItem::action("C").with_id("c"),
                ],
            )
            .expect("reopen succeeds");
        let reopened = svc
            .current_desc(200.0, 320.0, viewport)
            .expect("reopened desc");
        assert!(reopened.rect.origin.y < 560.0);
        assert_eq!(
            svc.state().direction_lock(),
            Some(MenuDirectionLock {
                horizontal: MenuHorizontalDirection::Left,
                vertical: MenuVerticalDirection::Up,
            })
        );
    }

    #[test]
    fn service_quick_actions_activate_enabled_and_reject_disabled() {
        let mut svc = ContextMenuService::new();
        let token = svc
            .open_with_quick_actions(
                Vec2::new(50.0, 60.0),
                1,
                None,
                vec![
                    MenuQuickAction::new("qa.copy", "Copy", crate::WidgetIcon::None),
                    MenuQuickAction::new("qa.paste", "Paste", crate::WidgetIcon::None)
                        .with_enabled(false),
                ],
                vec![MenuItem::action("Properties").with_id("props")],
            )
            .expect("open with quick actions");

        let desc = svc
            .current_desc(180.0, 320.0, Rect::new(0.0, 0.0, 800.0, 600.0))
            .expect("current desc");
        assert_eq!(desc.quick_actions.len(), 2);

        assert_eq!(svc.activate_by_id("qa.paste", token), None);
        assert!(svc.is_open());

        assert_eq!(
            svc.activate_by_id("qa.copy", token),
            Some(MenuInteraction::Activated {
                id: MenuItemId::new("qa.copy"),
                token,
            })
        );
        assert!(!svc.is_open());
        assert_eq!(
            svc.last_dismiss_reason(),
            Some(ContextMenuDismissReason::Activated)
        );
    }

    #[test]
    fn desc_at_auto_width_enforces_win11_quick_bar_floor_and_label_padding() {
        let mut state = ContextMenuState::new();
        state.open_at(Vec2::new(40.0, 40.0), 1, None);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        let short_actions = vec![
            MenuQuickAction::new("qa.cut", "Cut", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.copy", "Copy", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.ren", "Edit", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.pin", "Pin", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.del", "Del", crate::WidgetIcon::None),
        ];
        let short_desc = state.desc_at_auto_width(
            MenuDesc::context_menu(Rect::ZERO, vec![MenuItem::action("Open").with_id("open")])
                .with_quick_actions(short_actions),
            180.0,
            480.0,
            viewport,
        );
        assert!(
            (short_desc.rect.width() - 308.0).abs() < 0.01,
            "5 short quick actions must enforce 308px floor, got {}",
            short_desc.rect.width()
        );

        let cjk_four = "\u{590D}\u{5236}\u{8DEF}\u{5F84}";
        let cjk_actions = vec![
            MenuQuickAction::new("qa.1", "\u{526A}\u{5207}", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.2", "\u{590D}\u{5236}", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.3", "\u{91CD}\u{547D}\u{540D}", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.4", cjk_four, crate::WidgetIcon::None),
            MenuQuickAction::new("qa.5", "\u{5220}\u{9664}", crate::WidgetIcon::None),
        ];
        let cjk_desc = state.desc_at_auto_width(
            MenuDesc::context_menu(Rect::ZERO, vec![MenuItem::action("Open").with_id("open")])
                .with_quick_actions(cjk_actions),
            180.0,
            480.0,
            viewport,
        );
        assert!(
            cjk_desc.rect.width() >= 328.0 - 0.01,
            "4-char CJK quick label must expand panel to >= 328px, got {}",
            cjk_desc.rect.width()
        );
        let cjk_cell = cjk_desc.quick_action_rect(3).expect("4th quick action cell");
        let usable_label_w = cjk_cell.width() - 8.0;
        let measured_cjk_w = crate::menu::measure_quick_action_label_width(cjk_four);
        assert!(
            usable_label_w >= measured_cjk_w + 8.0 - 0.01,
            "4-char CJK label must fit without ellipsis: usable={usable_label_w}, measured={measured_cjk_w}"
        );

        let wide_label = "Copy Full Path";
        let wide_actions = vec![
            MenuQuickAction::new("qa.a", "Cut", crate::WidgetIcon::None),
            MenuQuickAction::new("qa.b", wide_label, crate::WidgetIcon::None),
            MenuQuickAction::new("qa.c", "Delete", crate::WidgetIcon::None),
        ];
        let wide_desc = state.desc_at_auto_width(
            MenuDesc::context_menu(Rect::ZERO, vec![MenuItem::action("Open").with_id("open")])
                .with_quick_actions(wide_actions),
            180.0,
            600.0,
            viewport,
        );
        let wide_cell = wide_desc.quick_action_rect(1).expect("wide quick action cell");
        let measured_wide_w = crate::menu::measure_quick_action_label_width(wide_label);
        assert!(
            wide_cell.width() >= measured_wide_w + 16.0 - 0.01,
            "wide ASCII quick label must expand cell width: cell={}, measured={measured_wide_w}",
            wide_cell.width()
        );
    }

    #[test]
    fn service_footer_lifecycle_preserves_across_patch_and_clears_on_dismiss() {
        let mut svc = ContextMenuService::new();
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);

        let t0 = svc
            .open(
                Vec2::new(100.0, 100.0),
                1,
                None,
                vec![MenuItem::action("Open").with_id("open")],
            )
            .expect("open");
        assert!(svc.footer().is_none());
        let desc0 = svc.current_desc(180.0, 320.0, viewport).expect("desc0");
        assert!(desc0.footer.is_none());
        assert_eq!(desc0.footer_height(), 0.0);

        let footer = MenuFooter::new()
            .with_shortcut_popover_title("Shortcuts")
            .with_shortcuts(vec![crate::ShortcutHintItem::new("Open", "Enter")]);
        svc.set_footer(Some(footer.clone()));
        assert_eq!(svc.footer(), Some(&footer));
        let desc1 = svc.current_desc(180.0, 320.0, viewport).expect("desc1");
        assert_eq!(desc1.footer.as_ref(), Some(&footer));
        assert!((desc1.footer_height() - 37.0).abs() < 0.01);

        let t1 = svc
            .open_with_footer(
                Vec2::new(120.0, 120.0),
                2,
                None,
                vec![
                    MenuItem::action("Group")
                        .with_id("group")
                        .with_submenu(vec![MenuItem::action("Sub 1").with_id("sub.1")]),
                    MenuItem::switch("exclusive", "Single-Expand Mode", false),
                ],
                Some(footer.clone()),
            )
            .expect("open_with_footer");
        assert_ne!(t1, t0);
        assert_eq!(svc.footer(), Some(&footer));

        assert!(svc.patch_items(
            t1,
            vec![
                MenuItem::action("Group")
                    .with_id("group")
                    .with_submenu(vec![MenuItem::action("Sub 1").with_id("sub.1")]),
                MenuItem::switch("exclusive", "Single-Expand Mode", true),
            ],
        ));
        assert_eq!(svc.footer(), Some(&footer));
        assert!(svc.patch_submenu(
            t1,
            &MenuItemId::new("group"),
            vec![MenuItem::action("Sub 2").with_id("sub.2")],
        ));
        assert_eq!(svc.footer(), Some(&footer));

        assert_eq!(svc.dismiss(ContextMenuDismissReason::Escape), Some(t1));
        assert!(svc.footer().is_none());
    }

    #[test]
    fn context_menu_service_current_desc_with_theme_honors_density_and_style_patch() {
        let mut svc = ContextMenuService::new().with_style_patch(
            crate::style_patch::StylePatch::new().with_radius(11.0),
        );
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let _ = svc
            .open(
                Vec2::new(60.0, 80.0),
                1,
                None,
                vec![
                    MenuItem::action("Cut").with_id("cut"),
                    MenuItem::action("Copy").with_id("copy"),
                    MenuItem::action("Paste").with_id("paste"),
                ],
            )
            .expect("open");

        let mut compact_file = unbound_theme::ThemeFile::new(unbound_theme::ThemeMeta::new(
            "cm-compact",
            "CM Compact",
        ));
        compact_file.density.preset = Some(unbound_theme::ThemeDensityPreset::Compact);
        let resolve_ctx = unbound_theme::ThemeResolveContext::new(
            unbound_theme::AccessibilityContext::new(unbound_theme::ThemeKind::Dark, true),
            unbound_theme::CornerContext::default(),
            1.0,
        );
        let (compact_theme, _) = unbound_theme::resolve_theme_file(
            &compact_file,
            &unbound_theme::ThemeSet::default_set(),
            resolve_ctx,
        );

        let mut comfy_file = unbound_theme::ThemeFile::new(unbound_theme::ThemeMeta::new(
            "cm-comfy",
            "CM Comfy",
        ));
        comfy_file.density.preset = Some(unbound_theme::ThemeDensityPreset::Comfortable);
        let (comfy_theme, _) = unbound_theme::resolve_theme_file(
            &comfy_file,
            &unbound_theme::ThemeSet::default_set(),
            resolve_ctx,
        );

        let compact_desc = svc
            .current_desc_with_theme(180.0, 320.0, viewport, Some(&compact_theme))
            .expect("compact desc");
        let comfy_desc = svc
            .current_desc_with_theme(180.0, 320.0, viewport, Some(&comfy_theme))
            .expect("comfy desc");

        assert!((compact_desc.radius - 11.0).abs() < 0.01);
        assert!(compact_desc.rect.height() < comfy_desc.rect.height());
    }
}
