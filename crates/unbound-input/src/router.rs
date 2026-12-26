#![forbid(unsafe_op_in_unsafe_fn)]

use smallvec::SmallVec;
use unbound_abi::LayerTier;
use unbound_math::Vec2;

use crate::cursor::{CursorKind, CursorSource, CursorStack};
use crate::exploded::{ExplodedLayerIndex, ExplodedRaycastResolver, ExplodedRegionHit};
use crate::hit::{
    DEBUG_LAYER, HitLayer, HitRegion, pick, pick_entry_filtered, pick_stack, pick_stack_filtered,
};
use crate::pointer::{Buttons, PointerButton, PointerConfig, PointerEvent, PointerState};

#[derive(Clone, Debug)]
pub struct Router {
    regions: Vec<HitRegion>,
    pointer: PointerState,
    cursors: CursorStack,
    hover: Option<u64>,
    hovered_ancestors: Vec<u64>,
    tool_cursor: CursorKind,
    last_position: Option<Vec2>,
    last_wheel: Vec2,
    exploded_resolver: Option<ExplodedRaycastResolver>,
    exploded_layer_index: Option<ExplodedLayerIndex>,
    exploded_capture_layer: Option<u16>,
    exploded_last_host_position: Option<Vec2>,
}

impl Default for Router {
    fn default() -> Self {
        Self::new(PointerConfig::default())
    }
}

impl Router {
    #[must_use]
    pub fn new(config: PointerConfig) -> Self {
        Self {
            regions: Vec::new(),
            pointer: PointerState::new(config),
            cursors: CursorStack::new(),
            hover: None,
            hovered_ancestors: Vec::new(),
            tool_cursor: CursorKind::Default,
            last_position: None,
            last_wheel: Vec2::ZERO,
            exploded_resolver: None,
            exploded_layer_index: None,
            exploded_capture_layer: None,
            exploded_last_host_position: None,
        }
    }

    pub fn set_regions(&mut self, regions: Vec<HitRegion>) {
        self.regions = regions;
        if self.exploded_resolver.is_some() {
            self.exploded_layer_index = Some(ExplodedLayerIndex::build(&self.regions));
        }
        match self.last_position {
            Some(position) => self.refresh_at(position),
            None => self.refresh_cursor(),
        }
    }

    pub fn set_exploded_resolver(&mut self, resolver: Option<ExplodedRaycastResolver>) {
        match resolver {
            Some(resolver) => {
                self.exploded_resolver = Some(resolver);
                if self.exploded_layer_index.is_none() {
                    self.exploded_layer_index = Some(ExplodedLayerIndex::build(&self.regions));
                }
            }
            None => {
                self.exploded_resolver = None;
                self.exploded_layer_index = None;
                self.exploded_capture_layer = None;
                self.exploded_last_host_position = None;
            }
        }
        match self.last_position {
            Some(position) => self.refresh_at(position),
            None => self.refresh_cursor(),
        }
    }

    #[must_use]
    pub fn exploded_resolver(&self) -> Option<&ExplodedRaycastResolver> {
        self.exploded_resolver.as_ref()
    }

    #[must_use]
    pub fn exploded_layer_index(&self) -> Option<&ExplodedLayerIndex> {
        self.exploded_layer_index.as_ref()
    }

    #[must_use]
    pub fn exploded_capture_layer(&self) -> Option<u16> {
        self.exploded_capture_layer
    }

    #[must_use]
    pub fn last_exploded_host_position(&self) -> Option<Vec2> {
        self.exploded_last_host_position
    }

    #[must_use]
    pub fn pick_by_layer_ray(
        &self,
        resolver: &ExplodedRaycastResolver,
        screen_pos: Vec2,
    ) -> Option<ExplodedRegionHit<'_>> {
        resolver.pick_host_region(
            &self.regions,
            self.exploded_layer_index.as_ref(),
            screen_pos,
        )
    }

    #[must_use]
    pub fn pick_stack_by_layer_ray(
        &self,
        resolver: &ExplodedRaycastResolver,
        screen_pos: Vec2,
    ) -> Vec<ExplodedRegionHit<'_>> {
        resolver.pick_host_stack(
            &self.regions,
            self.exploded_layer_index.as_ref(),
            screen_pos,
        )
    }

    pub fn refresh_exploded_at(&mut self, screen_pos: Vec2, resolver: &ExplodedRaycastResolver) {
        self.last_position = Some(screen_pos);
        if self.pointer.capture().is_none() {
            let res = resolve_exploded_pointer_parts(
                &self.regions,
                self.exploded_layer_index.as_ref(),
                resolver,
                screen_pos,
            );
            self.hover = res.hover;
            self.hovered_ancestors = res.ancestors;
            self.apply_cursor_from_top_hit(res.top_cursor_hit);
        } else {
            self.refresh_cursor_exploded_at(screen_pos, resolver);
        }
    }

    #[must_use]
    pub fn regions(&self) -> &[HitRegion] {
        &self.regions
    }

    #[must_use]
    pub fn hover(&self) -> Option<u64> {
        self.hover
    }

    #[must_use]
    pub fn hovered_ancestors(&self) -> &[u64] {
        &self.hovered_ancestors
    }

    #[must_use]
    pub fn is_hovered(&self, node: u64) -> bool {
        self.hover == Some(node) || self.hovered_ancestors.contains(&node)
    }

    #[must_use]
    pub fn cursor(&self) -> CursorKind {
        self.cursors.resolve()
    }

    pub fn set_tool_cursor(&mut self, cursor: CursorKind) {
        self.tool_cursor = cursor;
        self.refresh_cursor();
    }

    pub fn set_last_position(&mut self, pos: Vec2) {
        if pos.is_finite() {
            self.last_position = Some(pos);
        }
    }

    #[must_use]
    pub fn pointer(&self) -> &PointerState {
        &self.pointer
    }

    #[must_use]
    pub const fn pointer_config(&self) -> PointerConfig {
        self.pointer.config()
    }

    pub fn set_pointer_config(&mut self, config: PointerConfig) {
        self.pointer.set_config(config);
    }

    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.pointer.single_click_cooldown_ms()
    }

    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        self.pointer.set_single_click_cooldown_ms(cooldown_ms);
    }

    #[must_use]
    pub fn is_left_click_in_cooldown(&self, now: f64) -> bool {
        self.pointer.is_left_click_in_cooldown(now)
    }

    pub fn record_left_click_release(&mut self, now: f64) {
        self.pointer.record_left_click_release(now);
    }

    #[must_use]
    pub fn pick(&self, point: Vec2) -> Option<&HitRegion> {
        pick(&self.regions, point)
    }

    #[must_use]
    pub fn pick_all(&self, point: Vec2) -> Vec<&HitRegion> {
        pick_stack(&self.regions, point)
    }

    #[must_use]
    pub fn pick_resolved(&self, host_point: Vec2) -> Option<&HitRegion> {
        if let Some(resolver) = self.exploded_resolver.as_ref() {
            pick_entry_filtered(&self.regions, host_point, |r| {
                resolver.is_layer_visible(r.exploded_layer)
            })
            .map(|(_, region)| region)
        } else {
            pick(&self.regions, host_point)
        }
    }

    pub fn wheel(&mut self, delta: Vec2, point: Vec2) -> Vec<&HitRegion> {
        let safe_delta = Vec2::new(
            if delta.x.is_finite() { delta.x } else { 0.0 },
            if delta.y.is_finite() { delta.y } else { 0.0 },
        );
        self.last_wheel = safe_delta;
        if !point.is_finite() {
            return Vec::new();
        }
        self.last_position = Some(point);
        if let Some(resolver) = self.exploded_resolver.as_ref() {
            let stack =
                resolver.pick_host_stack(&self.regions, self.exploded_layer_index.as_ref(), point);
            let host_pt = stack
                .first()
                .map(|hit| hit.plane.window_pos)
                .or(self.exploded_last_host_position)
                .unwrap_or(point);
            self.exploded_last_host_position = Some(host_pt);
            self.pointer.on_move(host_pt);
            return stack.into_iter().map(|hit| hit.region).collect();
        }
        self.pointer.on_move(point);
        self.pick_all(point)
    }

    pub fn wheel_resolved(
        &mut self,
        delta: Vec2,
        screen_point: Vec2,
        host_point: Vec2,
    ) -> Vec<&HitRegion> {
        self.last_wheel = delta;
        self.last_position = Some(screen_point);
        self.exploded_last_host_position = Some(host_point);
        self.pointer.on_move(host_point);
        if let Some(resolver) = self.exploded_resolver.as_ref() {
            pick_stack_filtered(&self.regions, host_point, |r| {
                resolver.is_layer_visible(r.exploded_layer)
            })
        } else {
            self.pick_all(host_point)
        }
    }

    #[must_use]
    pub fn last_wheel(&self) -> Vec2 {
        self.last_wheel
    }

    pub fn pointer_down(&mut self, position: Vec2, now: f64) -> Option<PointerEvent> {
        self.pointer_down_button(position, PointerButton::Left, now)
    }

    pub fn pointer_down_button(
        &mut self,
        position: Vec2,
        button: PointerButton,
        now: f64,
    ) -> Option<PointerEvent> {
        if position.is_finite() {
            self.last_position = Some(position);
        }
        if let Some(resolver) = self.exploded_resolver.as_ref() {
            let res = resolve_exploded_pointer_parts(
                &self.regions,
                self.exploded_layer_index.as_ref(),
                resolver,
                position,
            );
            self.hover = res.hover;
            self.hovered_ancestors = res.ancestors;
            self.exploded_last_host_position = Some(res.event_pos);
            let prev_capture = self.pointer.capture();
            let target = self.hover;
            let event = self.pointer.on_down(target, res.event_pos, button, now);
            let next_capture = self.pointer.capture();
            if next_capture.is_none() {
                self.exploded_capture_layer = None;
            } else if next_capture != prev_capture {
                self.exploded_capture_layer = res.hit_layer;
            }
            self.apply_cursor_from_top_hit(res.top_cursor_hit);
            return event;
        }
        let top_hit = self.resolve_hover_at(position);
        let target = self.hover;
        let event = self.pointer.on_down(target, position, button, now);
        self.apply_cursor_from_top_hit(top_hit);
        event
    }

    pub fn pointer_down_button_resolved(
        &mut self,
        screen_pos: Vec2,
        resolved_host_pos: Vec2,
        locked_layer: Option<u16>,
        button: PointerButton,
        now: f64,
    ) -> Option<PointerEvent> {
        self.last_position = Some(screen_pos);
        let top_hit = self.resolve_hover_at(screen_pos);
        let prev_capture = self.pointer.capture();
        let target = self.hover;
        let event = self.pointer.on_down(target, resolved_host_pos, button, now);
        if self.exploded_resolver.is_some() {
            self.exploded_last_host_position = Some(resolved_host_pos);
            let next_capture = self.pointer.capture();
            if next_capture.is_none() {
                self.exploded_capture_layer = None;
            } else if next_capture != prev_capture {
                self.exploded_capture_layer = locked_layer;
            }
        }
        self.apply_cursor_from_top_hit(top_hit);
        event
    }

    pub fn pointer_move(&mut self, position: Vec2) -> Option<PointerEvent> {
        if !position.is_finite() {
            return None;
        }
        self.last_position = Some(position);
        if let Some(resolver) = self.exploded_resolver.as_ref() {
            let (event_pos, top_hit) = if self.pointer.capture().is_some() {
                let pos = if let Some(locked_layer) = self.exploded_capture_layer {
                    resolver
                        .intersect_locked_plane(
                            position,
                            locked_layer,
                            self.exploded_last_host_position,
                        )
                        .map_or(position - resolver.host_content_vp.origin, |hit| {
                            hit.host_pos
                        })
                } else {
                    position
                };
                (pos, None)
            } else {
                let res = resolve_exploded_pointer_parts(
                    &self.regions,
                    self.exploded_layer_index.as_ref(),
                    resolver,
                    position,
                );
                self.hover = res.hover;
                self.hovered_ancestors = res.ancestors;
                (res.event_pos, Some(res.top_cursor_hit))
            };
            self.exploded_last_host_position = Some(event_pos);
            let mut event = self.pointer.on_move(event_pos);
            if self.pointer.capture().is_none() {
                if let Some(PointerEvent::Move { target, .. }) = event.as_mut() {
                    if target.is_none() {
                        *target = self.hover;
                    }
                }
            }
            match top_hit {
                Some(hit) => self.apply_cursor_from_top_hit(hit),
                None => self.refresh_cursor(),
            }
            return event;
        }
        let mut event = self.pointer.on_move(position);
        if self.pointer.capture().is_none() {
            let top_hit = self.resolve_hover_at(position);
            if let Some(PointerEvent::Move { target, .. }) = event.as_mut() {
                if target.is_none() {
                    *target = self.hover;
                }
            }
            self.apply_cursor_from_top_hit(top_hit);
        } else {
            self.refresh_cursor();
        }
        event
    }

    pub fn pointer_move_resolved(
        &mut self,
        screen_pos: Vec2,
        resolved_host_pos: Vec2,
    ) -> Option<PointerEvent> {
        self.last_position = Some(screen_pos);
        if self.exploded_resolver.is_some() {
            self.exploded_last_host_position = Some(resolved_host_pos);
        }
        let mut event = self.pointer.on_move(resolved_host_pos);
        if self.pointer.capture().is_none() {
            let top_hit = self.resolve_hover_at(screen_pos);
            if let Some(PointerEvent::Move { target, .. }) = event.as_mut() {
                if target.is_none() {
                    *target = self.hover;
                }
            }
            self.apply_cursor_from_top_hit(top_hit);
        } else {
            self.refresh_cursor();
        }
        event
    }

    pub fn pointer_up(&mut self, position: Vec2, now: f64) -> Vec<PointerEvent> {
        self.pointer_up_button(position, PointerButton::Left, now)
    }

    pub fn pointer_up_button(
        &mut self,
        position: Vec2,
        button: PointerButton,
        now: f64,
    ) -> Vec<PointerEvent> {
        if position.is_finite() {
            self.last_position = Some(position);
        }
        let pressed = self.pointer.pressed();
        let (event_pos, pre_resolved_hover) =
            if let Some(resolver) = self.exploded_resolver.as_ref() {
                if let Some(locked_layer) = self.exploded_capture_layer {
                    let host_pos = resolver
                        .intersect_locked_plane(
                            position,
                            locked_layer,
                            self.exploded_last_host_position,
                        )
                        .map_or(position - resolver.host_content_vp.origin, |hit| {
                            hit.host_pos
                        });
                    (host_pos, None)
                } else {
                    let res = resolve_exploded_pointer_parts(
                        &self.regions,
                        self.exploded_layer_index.as_ref(),
                        resolver,
                        position,
                    );
                    (
                        res.event_pos,
                        Some((res.hover, res.ancestors, res.top_cursor_hit)),
                    )
                }
            } else {
                (position, None)
            };
        if self.exploded_resolver.is_some() {
            self.exploded_last_host_position = Some(event_pos);
        }
        let mut events = self.pointer.on_up(event_pos, button, now);
        let top_hit = if let Some((hover, ancestors, top_cursor_hit)) = pre_resolved_hover {
            self.hover = hover;
            self.hovered_ancestors = ancestors;
            top_cursor_hit
        } else {
            self.resolve_hover_at(position)
        };
        let released_on = self.hover;
        self.finalize_pointer_up(button, pressed, released_on, top_hit, &mut events);
        events
    }

    pub fn pointer_up_button_resolved(
        &mut self,
        screen_pos: Vec2,
        resolved_host_pos: Vec2,
        button: PointerButton,
        now: f64,
    ) -> Vec<PointerEvent> {
        self.last_position = Some(screen_pos);
        if self.exploded_resolver.is_some() {
            self.exploded_last_host_position = Some(resolved_host_pos);
        }
        let pressed = self.pointer.pressed();
        let mut events = self.pointer.on_up(resolved_host_pos, button, now);
        let top_hit = self.resolve_hover_at(screen_pos);
        let released_on = self.hover;
        self.finalize_pointer_up(button, pressed, released_on, top_hit, &mut events);
        events
    }

    fn finalize_pointer_up(
        &mut self,
        button: PointerButton,
        pressed: Option<u64>,
        released_on: Option<u64>,
        top_hit: Option<TopCursorHit>,
        events: &mut Vec<PointerEvent>,
    ) {
        if pressed.is_some() {
            let clicked = events
                .iter()
                .any(|event| matches!(event, PointerEvent::Click { .. }));
            if released_on != pressed {
                events.retain(|event| {
                    !matches!(
                        event,
                        PointerEvent::Click { .. } | PointerEvent::DoubleClick { .. }
                    )
                });
                if button == PointerButton::Left {
                    self.pointer.reset_click_sequence();
                }
            } else if !clicked && button == PointerButton::Left {
                self.pointer.reset_click_sequence();
            }
        }
        if self.pointer.capture().is_none() {
            self.exploded_capture_layer = None;
        }
        self.apply_cursor_from_top_hit(top_hit);
    }

    pub fn grab_capture(&mut self, target: u64) -> Option<PointerEvent> {
        let event = self.pointer.grab(target);
        self.refresh_cursor();
        event
    }

    pub fn release_capture(&mut self) -> Option<PointerEvent> {
        let event = self.pointer.release_capture();
        self.exploded_capture_layer = None;
        match self.last_position {
            Some(position) => self.refresh_at(position),
            None => self.refresh_cursor(),
        }
        event
    }

    pub fn sync_pointer_buttons(&mut self, physical: Buttons) -> Option<PointerEvent> {
        let event = self.pointer.sync_buttons(physical);
        if event.is_some() {
            if self.pointer.capture().is_none() {
                self.exploded_capture_layer = None;
            }
            match self.last_position {
                Some(position) => self.refresh_at(position),
                None => self.refresh_cursor(),
            }
        }
        event
    }

    pub fn cancel(&mut self) -> Option<PointerEvent> {
        let event = self.pointer.cancel();
        self.exploded_capture_layer = None;
        match self.last_position {
            Some(position) => self.refresh_at(position),
            None => self.refresh_cursor(),
        }
        event
    }

    pub fn refresh_at(&mut self, position: Vec2) {
        if !position.is_finite() {
            return;
        }
        self.last_position = Some(position);
        if self.pointer.capture().is_none() {
            let top_hit = self.resolve_hover_at(position);
            self.apply_cursor_from_top_hit(top_hit);
        } else {
            self.refresh_cursor_at(position);
        }
    }

    fn resolve_hover_at(&mut self, position: Vec2) -> Option<TopCursorHit> {
        if let Some(resolver) = self.exploded_resolver.as_ref() {
            let res = resolve_exploded_pointer_parts(
                &self.regions,
                self.exploded_layer_index.as_ref(),
                resolver,
                position,
            );
            self.hover = res.hover;
            self.hovered_ancestors = res.ancestors;
            return res.top_cursor_hit;
        }
        self.hovered_ancestors.clear();
        let mut top_layer: Option<HitLayer> = None;
        let mut stack: SmallVec<[(usize, &HitRegion); 8]> = SmallVec::new();
        for (idx, region) in self.regions.iter().enumerate() {
            if top_layer.is_some_and(|cur| region.layer < cur) {
                continue;
            }
            if !region.hit(position) {
                continue;
            }
            if top_layer.is_none_or(|cur| region.layer > cur) {
                top_layer = Some(region.layer);
                stack.clear();
            }
            stack.push((idx, region));
        }
        let Some(layer) = top_layer else {
            self.hover = None;
            return None;
        };
        stack.sort_by_key(|&(idx, r)| core::cmp::Reverse((r.z, r.order, idx)));
        let (_, top) = stack[0];
        self.hover = Some(top.node);
        if !top.block_ancestor_hover {
            let top_tier = LayerTier::classify(u16::try_from(top.z).unwrap_or(u16::MAX));
            for &(_, region) in &stack[1..] {
                let region_tier = LayerTier::classify(u16::try_from(region.z).unwrap_or(u16::MAX));
                if region_tier != top_tier {
                    break;
                }
                if region.receive_ancestor_hover
                    && region.node != top.node
                    && !self.hovered_ancestors.contains(&region.node)
                {
                    self.hovered_ancestors.push(region.node);
                }
                if region.block_ancestor_hover {
                    break;
                }
            }
        }
        let cursor = stack.iter().find_map(|&(_, region)| region.cursor);
        Some(TopCursorHit { layer, cursor })
    }

    fn apply_cursor_from_top_hit(&mut self, top_hit: Option<TopCursorHit>) {
        self.cursors.clear();
        if let Some(kind) = self.resolve_capture_cursor() {
            self.cursors.push(CursorSource::Capture, kind);
            return;
        }
        let top_layer = top_hit.map(|hit| hit.layer);
        if let Some(hit) = top_hit {
            if let Some(kind) = hit.cursor {
                let source = if hit.layer.is_above_flow() {
                    CursorSource::Overlay
                } else {
                    kind.source()
                };
                self.cursors.push(source, kind);
            } else if hit.layer.is_above_flow() {
                self.cursors
                    .push(CursorSource::Overlay, CursorKind::Default);
            }
        }
        if self.tool_cursor != CursorKind::Default && top_layer.is_none_or(|l| !l.is_above_flow()) {
            self.cursors
                .push(CursorSource::CanvasTool, self.tool_cursor);
        }
    }

    fn refresh_cursor(&mut self) {
        self.refresh_cursor_at(self.last_position.unwrap_or(Vec2::ZERO));
    }

    fn refresh_cursor_at(&mut self, position: Vec2) {
        if let Some(kind) = self.resolve_capture_cursor() {
            self.cursors.clear();
            self.cursors.push(CursorSource::Capture, kind);
            return;
        }
        if let Some(resolver) = self.exploded_resolver.as_ref() {
            let overlay_or_host = resolve_exploded_cursor_parts(
                &self.regions,
                self.exploded_layer_index.as_ref(),
                resolver,
                position,
                self.tool_cursor,
            );
            self.cursors.clear();
            for (source, kind) in overlay_or_host {
                self.cursors.push(source, kind);
            }
            return;
        }
        let mut top_layer: Option<HitLayer> = None;
        let mut best: Option<((u32, u32, usize), CursorKind)> = None;
        for (idx, region) in self.regions.iter().enumerate() {
            if top_layer.is_some_and(|cur| region.layer < cur) {
                continue;
            }
            if !region.hit(position) {
                continue;
            }
            if top_layer.is_none_or(|cur| region.layer > cur) {
                top_layer = Some(region.layer);
                best = region
                    .cursor
                    .map(|kind| ((region.z, region.order, idx), kind));
            } else if let Some(kind) = region.cursor {
                let rank = (region.z, region.order, idx);
                if best.is_none_or(|(current, _)| rank > current) {
                    best = Some((rank, kind));
                }
            }
        }
        let top_hit = top_layer.map(|layer| TopCursorHit {
            layer,
            cursor: best.map(|(_, kind)| kind),
        });
        self.apply_cursor_from_top_hit(top_hit);
    }

    fn resolve_capture_cursor(&self) -> Option<CursorKind> {
        let capture = self.pointer.capture()?;
        let declared = self
            .regions
            .iter()
            .find(|region| region.node == capture)
            .and_then(|region| region.cursor)
            .unwrap_or(CursorKind::Default);
        let kind = if declared == CursorKind::Grab && self.pointer.is_dragging() {
            CursorKind::Grabbing
        } else {
            declared
        };
        Some(kind)
    }

    fn refresh_cursor_exploded_at(&mut self, screen_pos: Vec2, resolver: &ExplodedRaycastResolver) {
        self.cursors.clear();
        if let Some(kind) = self.resolve_capture_cursor() {
            self.cursors.push(CursorSource::Capture, kind);
            return;
        }
        let entries = resolve_exploded_cursor_parts(
            &self.regions,
            self.exploded_layer_index.as_ref(),
            resolver,
            screen_pos,
            self.tool_cursor,
        );
        for (source, kind) in entries {
            self.cursors.push(source, kind);
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct TopCursorHit {
    layer: HitLayer,
    cursor: Option<CursorKind>,
}

struct ExplodedPointerResolution {
    hover: Option<u64>,
    ancestors: Vec<u64>,
    event_pos: Vec2,
    hit_layer: Option<u16>,
    top_cursor_hit: Option<TopCursorHit>,
}

fn resolve_exploded_pointer_parts(
    regions: &[HitRegion],
    index: Option<&ExplodedLayerIndex>,
    resolver: &ExplodedRaycastResolver,
    screen_pos: Vec2,
) -> ExplodedPointerResolution {
    let mut debug_hits: SmallVec<[(usize, &HitRegion); 4]> = regions
        .iter()
        .enumerate()
        .filter(|(_, r)| r.layer == DEBUG_LAYER && r.hit(screen_pos))
        .collect();
    if !debug_hits.is_empty() {
        debug_hits.sort_by_key(|&(idx, r)| core::cmp::Reverse((r.layer, r.z, r.order, idx)));
        let (_, top) = debug_hits[0];
        let cursor = debug_hits.iter().find_map(|&(_, r)| r.cursor);
        return ExplodedPointerResolution {
            hover: Some(top.node),
            ancestors: Vec::new(),
            event_pos: screen_pos,
            hit_layer: None,
            top_cursor_hit: Some(TopCursorHit {
                layer: DEBUG_LAYER,
                cursor,
            }),
        };
    }

    let stack = resolver.pick_host_stack(regions, index, screen_pos);
    let Some(first) = stack.first() else {
        return ExplodedPointerResolution {
            hover: None,
            ancestors: Vec::new(),
            event_pos: screen_pos - resolver.host_content_vp.origin,
            hit_layer: None,
            top_cursor_hit: None,
        };
    };
    let top = first.region;
    let event_pos = first.plane.host_pos;
    let hit_layer = Some(first.plane.layer);
    let top_exploded_layer = first.plane.layer;
    let top_layer = top.layer;
    let cursor = stack
        .iter()
        .take_while(|h| h.plane.layer == top_exploded_layer && h.region.layer == top_layer)
        .find_map(|h| h.region.cursor);
    let top_cursor_hit = Some(TopCursorHit {
        layer: top_layer,
        cursor,
    });
    let mut ancestors = Vec::new();
    if top.block_ancestor_hover {
        return ExplodedPointerResolution {
            hover: Some(top.node),
            ancestors,
            event_pos,
            hit_layer,
            top_cursor_hit,
        };
    }
    let top_tier = LayerTier::classify(u16::try_from(top.z).unwrap_or(u16::MAX));
    for hit in &stack[1..] {
        if hit.plane.layer != top_exploded_layer || hit.region.layer != top_layer {
            break;
        }
        let region_tier = LayerTier::classify(u16::try_from(hit.region.z).unwrap_or(u16::MAX));
        if region_tier != top_tier {
            break;
        }
        if hit.region.receive_ancestor_hover
            && hit.region.node != top.node
            && !ancestors.contains(&hit.region.node)
        {
            ancestors.push(hit.region.node);
        }
        if hit.region.block_ancestor_hover {
            break;
        }
    }
    ExplodedPointerResolution {
        hover: Some(top.node),
        ancestors,
        event_pos,
        hit_layer,
        top_cursor_hit,
    }
}

fn resolve_exploded_cursor_parts(
    regions: &[HitRegion],
    index: Option<&ExplodedLayerIndex>,
    resolver: &ExplodedRaycastResolver,
    screen_pos: Vec2,
    tool_cursor: CursorKind,
) -> SmallVec<[(CursorSource, CursorKind); 2]> {
    let mut out: SmallVec<[(CursorSource, CursorKind); 2]> = SmallVec::new();

    let mut debug_hit = false;
    let mut best_debug: Option<((u32, u32, usize), CursorKind)> = None;
    for (idx, region) in regions.iter().enumerate() {
        if region.layer != DEBUG_LAYER || !region.hit(screen_pos) {
            continue;
        }
        debug_hit = true;
        if let Some(kind) = region.cursor {
            let rank = (region.z, region.order, idx);
            if best_debug.is_none_or(|(cur, _)| rank > cur) {
                best_debug = Some((rank, kind));
            }
        }
    }
    if debug_hit {
        let kind = best_debug.map_or(CursorKind::Default, |(_, k)| k);
        out.push((CursorSource::Overlay, kind));
        return out;
    }

    let stack = resolver.pick_host_stack(regions, index, screen_pos);
    let top_layer = stack.first().map(|h| h.region.layer);
    if let Some(first) = stack.first() {
        let win_exploded = first.plane.layer;
        let win_layer = first.region.layer;
        let best_cursor = stack
            .iter()
            .take_while(|h| h.plane.layer == win_exploded && h.region.layer == win_layer)
            .find_map(|h| h.region.cursor);
        if let Some(kind) = best_cursor {
            let source = if win_layer.is_above_flow() {
                CursorSource::Overlay
            } else {
                kind.source()
            };
            out.push((source, kind));
        } else if win_layer.is_above_flow() {
            out.push((CursorSource::Overlay, CursorKind::Default));
        }
    }
    if tool_cursor != CursorKind::Default && top_layer.is_none_or(|l| !l.is_above_flow()) {
        out.push((CursorSource::CanvasTool, tool_cursor));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hit::Shape;
    use unbound_math::Rect;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    fn region(node: u64, bounds: Rect) -> HitRegion {
        HitRegion::new(node, HitLayer::Flow, 0, bounds).with_cursor(CursorKind::Pointer)
    }

    #[test]
    fn wheel_events_are_routed_to_the_regions_under_the_pointer() {
        let mut router = Router::new(PointerConfig::default());
        router.set_regions(vec![
            region(1, rect(0.0, 0.0, 100.0, 100.0)),
            region(2, rect(0.0, 0.0, 50.0, 50.0)),
        ]);
        let path = router.wheel(Vec2::new(0.0, 40.0), Vec2::new(10.0, 10.0));
        assert_eq!(path.len(), 2, "both regions are under the pointer");
        assert_eq!(path[0].node, 2);
        assert_eq!(path[1].node, 1);
        assert_eq!(router.last_wheel(), Vec2::new(0.0, 40.0));
        assert_eq!(router.pointer().position(), Vec2::new(10.0, 10.0));
    }

    #[test]
    fn a_wheel_over_nothing_routes_nowhere() {
        let mut router = Router::new(PointerConfig::default());
        router.set_regions(vec![region(1, rect(0.0, 0.0, 10.0, 10.0))]);
        let path = router.wheel(Vec2::new(0.0, 1.0), Vec2::new(100.0, 100.0));
        assert!(path.is_empty());
    }

    fn router() -> Router {
        Router::default()
    }

    #[test]
    fn a_press_targets_the_topmost_region() {
        let mut r = router();
        r.set_regions(vec![
            region(1, rect(0.0, 0.0, 100.0, 100.0)),
            region(2, rect(50.0, 50.0, 100.0, 100.0)),
        ]);
        let event = r.pointer_down(Vec2::new(60.0, 60.0), 0.0).unwrap();
        assert_eq!(event.target(), Some(2));
        assert_eq!(r.hover(), Some(2));
    }

    #[test]
    fn moving_without_a_press_updates_hover_only() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(r.hover(), Some(1));
        r.pointer_move(Vec2::new(500.0, 500.0));
        assert_eq!(r.hover(), None);
    }

    #[test]
    fn a_hovered_resize_handle_sets_the_resize_cursor() {
        let mut r = router();
        let handle = HitRegion::new(9, HitLayer::Flow, 10, rect(90.0, 40.0, 20.0, 20.0))
            .with_cursor(CursorKind::ResizeEastWest);
        r.set_regions(vec![region(1, rect(0.0, 0.0, 200.0, 200.0)), handle]);
        r.pointer_move(Vec2::new(95.0, 45.0));
        assert_eq!(r.cursor(), CursorKind::ResizeEastWest);
        r.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(r.cursor(), CursorKind::Pointer);
    }

    #[test]
    fn a_portal_overlay_wins_the_cursor_over_the_ui() {
        let mut r = router();
        let portal = HitRegion::new(2, HitLayer::TransientPopup, 0, rect(0.0, 0.0, 50.0, 50.0))
            .with_cursor(CursorKind::Text);
        r.set_regions(vec![region(1, rect(0.0, 0.0, 200.0, 200.0)), portal]);
        r.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(r.cursor(), CursorKind::Text);
    }

    #[test]
    fn a_capture_keeps_the_grabbing_cursor_over_other_regions() {
        let mut r = router();
        r.set_regions(vec![
            HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Grab),
            HitRegion::new(2, HitLayer::Flow, 0, rect(200.0, 200.0, 100.0, 100.0))
                .with_cursor(CursorKind::Text),
        ]);
        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        r.pointer_move(Vec2::new(30.0, 10.0));
        assert!(r.pointer().is_dragging());
        assert_eq!(r.cursor(), CursorKind::Grabbing);
        r.pointer_move(Vec2::new(250.0, 250.0));
        assert_eq!(r.cursor(), CursorKind::Grabbing);
        r.pointer_up(Vec2::new(250.0, 250.0), 0.5);
        assert_eq!(r.cursor(), CursorKind::Text);
    }

    #[test]
    fn a_text_capture_keeps_the_text_cursor_while_selecting() {
        let mut r = router();
        r.set_regions(vec![
            HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 200.0, 40.0))
                .with_cursor(CursorKind::Text),
            region(2, rect(0.0, 100.0, 100.0, 100.0)),
        ]);
        r.pointer_move(Vec2::new(20.0, 20.0));
        assert_eq!(r.cursor(), CursorKind::Text);

        r.pointer_down(Vec2::new(20.0, 20.0), 0.0);
        assert_eq!(
            r.cursor(),
            CursorKind::Text,
            "pressing a text region must not turn the cursor into a hand"
        );

        r.pointer_move(Vec2::new(160.0, 20.0));
        assert!(r.pointer().is_dragging());
        assert_eq!(
            r.cursor(),
            CursorKind::Text,
            "selecting text keeps the I-beam even while dragging"
        );

        r.pointer_up(Vec2::new(160.0, 20.0), 0.5);
        assert_eq!(r.cursor(), CursorKind::Text);
    }

    #[test]
    fn a_resize_capture_keeps_the_declared_resize_cursor_while_dragging() {
        for expected in [
            CursorKind::ResizeEastWest,
            CursorKind::ResizeNorthSouth,
            CursorKind::ResizeNorthWestSouthEast,
            CursorKind::ResizeNorthEastSouthWest,
        ] {
            let mut r = router();
            r.set_regions(vec![
                HitRegion::new(1, HitLayer::Flow, 10, rect(0.0, 0.0, 12.0, 120.0))
                    .with_cursor(expected),
                HitRegion::new(2, HitLayer::Flow, 0, rect(100.0, 0.0, 200.0, 200.0))
                    .with_cursor(CursorKind::Default),
            ]);

            r.pointer_move(Vec2::new(6.0, 40.0));
            assert_eq!(r.cursor(), expected);

            r.pointer_down(Vec2::new(6.0, 40.0), 0.0);
            assert_eq!(
                r.cursor(),
                expected,
                "pressing a resize handle must keep its declared resize cursor"
            );

            r.pointer_move(Vec2::new(6.0, 80.0));
            assert!(r.pointer().is_dragging());
            assert_eq!(
                r.cursor(),
                expected,
                "dragging a resize handle must not override the cursor with Grabbing"
            );

            r.pointer_move(Vec2::new(160.0, 80.0));
            assert!(r.pointer().is_dragging());
            assert_eq!(
                r.cursor(),
                expected,
                "leaving the resize handle while dragging must still keep the declared resize cursor"
            );

            r.pointer_up(Vec2::new(160.0, 80.0), 0.5);
            assert!(!r.pointer().is_dragging());
            assert_eq!(r.cursor(), CursorKind::Default);
        }
    }

    #[test]
    fn a_grab_capture_turns_grabbing_only_while_dragging() {
        let mut r = router();
        r.set_regions(vec![
            HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Grab),
        ]);
        r.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(r.cursor(), CursorKind::Grab);

        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        assert_eq!(
            r.cursor(),
            CursorKind::Grab,
            "a capture without dragging keeps the declared cursor"
        );

        r.pointer_move(Vec2::new(40.0, 10.0));
        assert!(r.pointer().is_dragging());
        assert_eq!(r.cursor(), CursorKind::Grabbing);
    }

    #[test]
    fn a_default_capture_keeps_default_cursor_while_pressed_and_dragging() {
        let mut r = router();
        r.set_regions(vec![
            HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Default),
            HitRegion::new(2, HitLayer::Flow, 0, rect(200.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Pointer),
        ]);
        r.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(r.cursor(), CursorKind::Default);

        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        assert_eq!(r.cursor(), CursorKind::Default);

        r.pointer_move(Vec2::new(40.0, 10.0));
        assert!(r.pointer().is_dragging());
        assert_eq!(r.cursor(), CursorKind::Default);

        r.pointer_move(Vec2::new(220.0, 10.0));
        assert_eq!(r.cursor(), CursorKind::Default);

        r.pointer_up(Vec2::new(220.0, 10.0), 0.5);
        assert_eq!(r.cursor(), CursorKind::Pointer);
    }

    #[test]
    fn an_undeclared_or_missing_capture_falls_back_to_default_cursor() {
        let mut r = router();
        r.set_regions(vec![HitRegion::new(
            1,
            HitLayer::Flow,
            0,
            rect(0.0, 0.0, 100.0, 100.0),
        )]);

        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        assert_eq!(r.cursor(), CursorKind::Default);

        r.pointer_move(Vec2::new(40.0, 10.0));
        assert!(r.pointer().is_dragging());
        assert_eq!(r.cursor(), CursorKind::Default);

        r.set_regions(vec![
            HitRegion::new(2, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Pointer),
        ]);
        assert_eq!(r.pointer().capture(), Some(1));
        assert_eq!(r.cursor(), CursorKind::Default);
    }

    #[test]
    fn a_pointer_capture_keeps_pointer_cursor_while_pressed_and_dragging() {
        let mut r = router();
        r.set_regions(vec![
            region(1, rect(0.0, 0.0, 100.0, 100.0)),
            HitRegion::new(2, HitLayer::Flow, 0, rect(200.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Text),
        ]);

        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        assert_eq!(r.cursor(), CursorKind::Pointer);

        r.pointer_move(Vec2::new(40.0, 10.0));
        assert!(r.pointer().is_dragging());
        assert_eq!(r.cursor(), CursorKind::Pointer);

        r.pointer_move(Vec2::new(220.0, 10.0));
        assert_eq!(r.cursor(), CursorKind::Pointer);

        r.pointer_up(Vec2::new(220.0, 10.0), 0.5);
        assert_eq!(r.cursor(), CursorKind::Text);
    }

    #[test]
    fn non_grab_declared_cursors_stay_unchanged_while_dragging() {
        for expected in [
            CursorKind::Crosshair,
            CursorKind::Move,
            CursorKind::NotAllowed,
            CursorKind::Hidden,
            CursorKind::Custom(7),
        ] {
            let mut r = router();
            r.set_regions(vec![
                HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
                    .with_cursor(expected),
            ]);
            r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
            assert_eq!(r.cursor(), expected);

            r.pointer_move(Vec2::new(40.0, 10.0));
            assert!(r.pointer().is_dragging());
            assert_eq!(r.cursor(), expected);
        }
    }

    #[test]
    fn exploded_capture_shares_default_and_grab_only_cursor_rules() {
        use crate::exploded::{ExplodedCamera, ExplodedCameraPreset};

        let vp = rect(0.0, 0.0, 400.0, 300.0);
        let mut cam = ExplodedCamera::default();
        cam.apply_preset(ExplodedCameraPreset::Top);
        cam.set_z_spacing(0.0);
        let press = cam
            .project_host_point(Vec2::new(100.0, 100.0), 0.0, vp)
            .expect("host point should project");
        let resolver = ExplodedRaycastResolver::new(cam, vp, vec![0]);

        for (declared, expected_drag) in [
            (None, CursorKind::Default),
            (Some(CursorKind::Default), CursorKind::Default),
            (Some(CursorKind::Pointer), CursorKind::Pointer),
            (Some(CursorKind::Grab), CursorKind::Grabbing),
        ] {
            let mut r = router();
            let mut region_hit =
                HitRegion::new(1, crate::hit::UI_LAYER, 10, rect(50.0, 50.0, 150.0, 150.0))
                    .with_exploded_layer(0);
            if let Some(kind) = declared {
                region_hit = region_hit.with_cursor(kind);
            }
            r.set_regions(vec![region_hit]);
            r.set_exploded_resolver(Some(resolver.clone()));

            r.pointer_down(press, 0.0);
            assert_eq!(r.pointer().capture(), Some(1));
            assert_eq!(r.cursor(), declared.unwrap_or(CursorKind::Default));

            r.pointer_move(Vec2::new(press.x + 40.0, press.y));
            assert!(r.pointer().is_dragging());
            assert_eq!(r.cursor(), expected_drag);
        }
    }

    #[test]
    fn a_full_drag_cycle_emits_start_drag_and_up() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        let down = r.pointer_down(Vec2::new(10.0, 10.0), 0.0).unwrap();
        assert!(matches!(down, PointerEvent::Down { .. }));
        let start = r.pointer_move(Vec2::new(20.0, 10.0)).unwrap();
        assert!(matches!(start, PointerEvent::DragStart { target: 1, .. }));
        let drag = r.pointer_move(Vec2::new(40.0, 10.0)).unwrap();
        assert!(matches!(drag, PointerEvent::Drag { target: 1, .. }));
        let up = r.pointer_up(Vec2::new(40.0, 10.0), 0.3);
        assert_eq!(up.len(), 2, "a drag release emits DragEnd and Up");
        assert!(
            !up.iter().any(|e| matches!(e, PointerEvent::Click { .. })),
            "a drag must not emit a click"
        );
    }

    #[test]
    fn a_click_on_a_rounded_button_ignores_the_corner() {
        let mut r = router();
        r.set_regions(vec![
            HitRegion::new(5, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0)).with_shape(
                Shape::Rounded {
                    radii: [30.0; 4],
                    corner_n: 2.0,
                },
            ),
        ]);
        let corner = r.pointer_down(Vec2::new(2.0, 2.0), 0.0).unwrap();
        assert_eq!(corner.target(), None);
        let centre = r.pointer_down(Vec2::new(50.0, 50.0), 0.1).unwrap();
        assert_eq!(centre.target(), Some(5));
    }

    #[test]
    fn cancel_releases_the_capture() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        r.pointer_move(Vec2::new(50.0, 10.0));
        let event = r.cancel().unwrap();
        assert_eq!(event, PointerEvent::CaptureLost { target: 1 });
        assert_eq!(
            r.cursor(),
            CursorKind::Pointer,
            "the capture slot must be gone and the hovered widget takes over"
        );
    }

    #[test]
    fn the_tool_cursor_is_the_floor() {
        let mut r = router();
        r.set_regions(vec![]);
        r.set_tool_cursor(CursorKind::Crosshair);
        r.pointer_move(Vec2::new(1.0, 1.0));
        assert_eq!(r.cursor(), CursorKind::Crosshair);
    }

    #[test]
    fn replacing_the_regions_repicks_the_hover_at_the_same_pointer() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(r.hover(), Some(1));

        r.set_regions(vec![region(2, rect(0.0, 0.0, 100.0, 100.0))]);
        assert_eq!(r.hover(), Some(2), "the pointer stayed, the scene changed");

        r.set_regions(Vec::new());
        assert_eq!(r.hover(), None);
    }

    #[test]
    fn regions_alone_do_not_invent_a_hover() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        assert_eq!(r.hover(), None, "the pointer never entered the window");
    }

    #[test]
    fn a_release_outside_the_press_target_is_not_a_click() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_down(Vec2::new(99.0, 50.0), 0.0);
        let events = r.pointer_up(Vec2::new(101.0, 50.0), 0.1);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, PointerEvent::Click { .. })),
            "releasing outside the target must not activate it: {events:?}"
        );
        assert_eq!(r.hover(), None);

        let down = r.pointer_down(Vec2::new(50.0, 50.0), 0.2).unwrap();
        assert!(matches!(down, PointerEvent::Down { click_count: 1, .. }));
        let events = r.pointer_up(Vec2::new(50.0, 50.0), 0.3);
        assert!(matches!(
            events.last(),
            Some(PointerEvent::Click { count: 1, .. })
        ));
    }

    #[test]
    fn a_drag_does_not_pair_with_the_next_press_as_a_double_click() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        r.pointer_move(Vec2::new(60.0, 60.0));
        let events = r.pointer_up(Vec2::new(60.0, 60.0), 0.1);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, PointerEvent::Click { .. })),
            "a drag must not click even when it ends on the target"
        );

        let down = r.pointer_down(Vec2::new(10.0, 10.0), 0.2).unwrap();
        assert!(
            matches!(down, PointerEvent::Down { click_count: 1, .. }),
            "the drag must reset the click sequence, got {down:?}"
        );
    }

    #[test]
    fn cancelling_repicks_the_hover_after_a_drag() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        r.pointer_move(Vec2::new(300.0, 300.0));
        assert_eq!(r.hover(), Some(1), "hover is frozen while captured");

        r.cancel();
        assert_eq!(r.hover(), None, "the pointer is no longer over the button");
    }

    #[test]
    fn a_scene_rebuild_after_a_camera_move_does_not_resurrect_the_old_hover() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_move(Vec2::new(10.0, 10.0));
        assert_eq!(r.hover(), Some(1));

        r.refresh_at(Vec2::new(500.0, 500.0));
        assert_eq!(r.hover(), None);

        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        assert_eq!(r.hover(), None, "a stale hover must not come back");
        assert_eq!(r.cursor(), CursorKind::Default);
    }

    #[test]
    fn cancelling_after_a_camera_move_uses_the_refreshed_position() {
        let mut r = router();
        r.set_regions(vec![region(1, rect(0.0, 0.0, 100.0, 100.0))]);
        r.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        assert_eq!(r.hover(), Some(1));

        r.refresh_at(Vec2::new(500.0, 500.0));
        assert_eq!(r.hover(), Some(1), "hover stays frozen while captured");

        r.cancel();
        assert_eq!(
            r.hover(),
            None,
            "cancel must use the refreshed point, not the stale press point"
        );
    }

    #[test]
    fn non_captured_pointer_move_reports_hit_target() {
        let mut r = Router::new(PointerConfig::default());
        r.set_regions(vec![
            region(10, Rect::new(0.0, 0.0, 80.0, 28.0)),
            region(20, Rect::new(0.0, 28.0, 80.0, 28.0)),
        ]);
        let ev1 = r.pointer_move(Vec2::new(20.0, 14.0)).unwrap();
        assert!(matches!(
            ev1,
            PointerEvent::Move {
                target: Some(10),
                ..
            }
        ));
        assert_eq!(r.hover(), Some(10));

        let ev2 = r.pointer_move(Vec2::new(20.0, 40.0)).unwrap();
        assert!(matches!(
            ev2,
            PointerEvent::Move {
                target: Some(20),
                ..
            }
        ));
        assert_eq!(r.hover(), Some(20));

        let ev3 = r.pointer_move(Vec2::new(200.0, 200.0)).unwrap();
        assert!(matches!(ev3, PointerEvent::Move { target: None, .. }));
        assert_eq!(r.hover(), None);
    }

    #[test]
    fn controlled_grab_and_release_capture_notify_previous_owner() {
        let mut r = Router::new(PointerConfig::default());
        r.set_regions(vec![
            region(10, Rect::new(0.0, 0.0, 80.0, 80.0)),
            region(20, Rect::new(100.0, 0.0, 80.0, 80.0)),
        ]);

        assert_eq!(r.grab_capture(10), None);
        assert_eq!(r.pointer().capture(), Some(10));

        assert_eq!(
            r.grab_capture(20),
            Some(PointerEvent::CaptureLost { target: 10 })
        );
        assert_eq!(r.pointer().capture(), Some(20));

        let _ = r.pointer_move(Vec2::new(20.0, 20.0));
        assert_eq!(
            r.release_capture(),
            Some(PointerEvent::CaptureLost { target: 20 })
        );
        assert_eq!(r.pointer().capture(), None);
        assert_eq!(r.hover(), Some(10));
    }

    #[test]
    fn interactive_background_hit_region_emits_full_drag_lifecycle() {
        let mut r = Router::new(PointerConfig::default());
        r.set_regions(vec![region(99, Rect::new(0.0, 0.0, 600.0, 400.0))]);

        let down = r.pointer_down(Vec2::new(100.0, 100.0), 0.0).unwrap();
        assert!(matches!(
            down,
            PointerEvent::Down {
                target: Some(99),
                button: PointerButton::Left,
                ..
            }
        ));

        let drag_start = r.pointer_move(Vec2::new(120.0, 120.0)).unwrap();
        assert!(matches!(
            drag_start,
            PointerEvent::DragStart { target: 99, .. }
        ));

        let drag = r.pointer_move(Vec2::new(150.0, 140.0)).unwrap();
        assert!(matches!(drag, PointerEvent::Drag { target: 99, .. }));

        let up_events = r.pointer_up(Vec2::new(150.0, 140.0), 0.2);
        assert!(up_events.iter().any(|ev| matches!(
            ev,
            PointerEvent::Up {
                target: Some(99),
                ..
            }
        )));
        assert!(up_events.iter().any(|ev| matches!(
            ev,
            PointerEvent::DragEnd {
                target: 99,
                button: PointerButton::Left,
                ..
            }
        )));
        assert!(
            !up_events
                .iter()
                .any(|ev| matches!(ev, PointerEvent::Click { .. }))
        );
    }

    #[test]
    fn higher_layer_occludes_lower_layer_pointer_cursor_even_without_explicit_cursor() {
        let mut r = router();
        let lower_button = HitRegion::new(1, HitLayer::Flow, 0, rect(0.0, 0.0, 200.0, 200.0))
            .with_cursor(CursorKind::Pointer);
        let debug_panel_no_cursor = HitRegion::new(
            10,
            crate::hit::DEBUG_LAYER,
            100,
            rect(50.0, 0.0, 150.0, 200.0),
        );
        r.set_regions(vec![lower_button.clone(), debug_panel_no_cursor]);

        r.pointer_move(Vec2::new(100.0, 100.0));
        assert_eq!(r.cursor(), CursorKind::Default);

        let debug_panel_default = HitRegion::new(
            10,
            crate::hit::DEBUG_LAYER,
            100,
            rect(50.0, 0.0, 150.0, 200.0),
        )
        .with_cursor(CursorKind::Default);
        let resize_handle = HitRegion::new(
            11,
            crate::hit::DEBUG_LAYER,
            136,
            rect(50.0, 0.0, 8.0, 200.0),
        )
        .with_cursor(CursorKind::ResizeEastWest);
        r.set_regions(vec![lower_button, debug_panel_default, resize_handle]);

        r.pointer_move(Vec2::new(54.0, 100.0));
        assert_eq!(r.cursor(), CursorKind::ResizeEastWest);

        r.pointer_move(Vec2::new(120.0, 100.0));
        assert_eq!(r.cursor(), CursorKind::Default);

        r.set_last_position(Vec2::new(54.0, 100.0));
        let regions = r.regions().to_vec();
        r.set_regions(regions);
        assert_eq!(r.cursor(), CursorKind::ResizeEastWest);
    }

    #[test]
    fn ancestor_hover_bubbles_to_opted_in_card_but_not_static_card() {
        let mut r = router();
        let clickable_card =
            HitRegion::new(100, crate::hit::UI_LAYER, 100, rect(0.0, 0.0, 400.0, 68.0))
                .with_cursor(CursorKind::Pointer)
                .with_ancestor_hover(true);
        let child_switch = HitRegion::new(
            101,
            crate::hit::UI_LAYER,
            700,
            rect(320.0, 20.0, 44.0, 24.0),
        )
        .with_cursor(CursorKind::Pointer);
        let static_card =
            HitRegion::new(200, crate::hit::UI_LAYER, 100, rect(0.0, 80.0, 400.0, 68.0));
        let static_child = HitRegion::new(
            201,
            crate::hit::UI_LAYER,
            700,
            rect(320.0, 100.0, 44.0, 24.0),
        )
        .with_cursor(CursorKind::Pointer);

        r.set_regions(vec![
            clickable_card,
            child_switch,
            static_card,
            static_child,
        ]);

        r.pointer_move(Vec2::new(340.0, 32.0));
        assert_eq!(r.hover(), Some(101));
        assert_eq!(r.hovered_ancestors(), &[100]);
        assert!(r.is_hovered(101));
        assert!(r.is_hovered(100));
        assert!(!r.is_hovered(200));

        let down = r.pointer_down(Vec2::new(340.0, 32.0), 0.1).unwrap();
        assert_eq!(down.target(), Some(101));
        let up = r.pointer_up(Vec2::new(340.0, 32.0), 0.2);
        assert!(
            up.iter()
                .any(|e| matches!(e, PointerEvent::Click { target: 101, .. }))
        );

        r.pointer_move(Vec2::new(340.0, 112.0));
        assert_eq!(r.hover(), Some(201));
        assert!(r.hovered_ancestors().is_empty());
        assert!(r.is_hovered(201));
        assert!(!r.is_hovered(200));
    }

    #[test]
    fn ancestor_hover_never_leaks_through_portal_zband_or_barrier() {
        let mut r = router();
        let card = HitRegion::new(100, crate::hit::UI_LAYER, 100, rect(0.0, 0.0, 400.0, 68.0))
            .with_cursor(CursorKind::Pointer)
            .with_ancestor_hover(true);
        let child = HitRegion::new(
            101,
            crate::hit::UI_LAYER,
            700,
            rect(300.0, 20.0, 60.0, 28.0),
        )
        .with_cursor(CursorKind::Pointer);

        let portal_popup = HitRegion::new(
            300,
            crate::hit::HitLayer::TransientPopup,
            2100,
            rect(200.0, 0.0, 200.0, 120.0),
        );
        r.set_regions(vec![card.clone(), child.clone(), portal_popup]);
        r.pointer_move(Vec2::new(320.0, 30.0));
        assert_eq!(r.hover(), Some(300));
        assert!(r.hovered_ancestors().is_empty());
        assert!(!r.is_hovered(100));

        let modal_scrim = HitRegion::new(
            301,
            crate::hit::UI_LAYER,
            u32::from(LayerTier::MODAL_STACK_BASE),
            rect(0.0, 0.0, 400.0, 200.0),
        );
        r.set_regions(vec![card.clone(), child.clone(), modal_scrim]);
        r.pointer_move(Vec2::new(320.0, 30.0));
        assert_eq!(r.hover(), Some(301));
        assert!(r.hovered_ancestors().is_empty());
        assert!(!r.is_hovered(100));

        let floating_island = HitRegion::new(
            302,
            crate::hit::UI_LAYER,
            800,
            rect(250.0, 0.0, 150.0, 80.0),
        )
        .with_block_ancestor_hover(true);
        r.set_regions(vec![card, child, floating_island]);
        r.pointer_move(Vec2::new(320.0, 30.0));
        assert_eq!(r.hover(), Some(302));
        assert!(r.hovered_ancestors().is_empty());
        assert!(!r.is_hovered(100));
    }

    #[test]
    fn equal_layer_and_z_tiebreak_follows_registration_order_not_node_hash() {
        let mut r = router();
        let earlier_large_hash = HitRegion::new(
            u64::MAX - 1,
            crate::hit::UI_LAYER,
            120,
            rect(0.0, 0.0, 100.0, 100.0),
        )
        .with_cursor(CursorKind::Move);
        let later_small_hash =
            HitRegion::new(1, crate::hit::UI_LAYER, 120, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::ResizeNorthWestSouthEast);
        r.set_regions(vec![earlier_large_hash, later_small_hash]);

        r.pointer_move(Vec2::new(50.0, 50.0));
        assert_eq!(r.hover(), Some(1));
        assert_eq!(r.cursor(), CursorKind::ResizeNorthWestSouthEast);

        let down = r.pointer_down(Vec2::new(50.0, 50.0), 0.1).unwrap();
        assert_eq!(down.target(), Some(1));
        assert_eq!(
            r.pick_all(Vec2::new(50.0, 50.0))
                .iter()
                .map(|region| region.node)
                .collect::<Vec<_>>(),
            vec![1, u64::MAX - 1]
        );
    }

    #[test]
    fn explicit_order_wins_hover_and_cursor_tiebreak_regardless_of_slice_order() {
        let mut r = router();
        let higher_order =
            HitRegion::new(7, crate::hit::UI_LAYER, 120, rect(0.0, 0.0, 100.0, 100.0))
                .with_order(50)
                .with_cursor(CursorKind::ResizeEastWest);
        let lower_order = HitRegion::new(
            u64::MAX,
            crate::hit::UI_LAYER,
            120,
            rect(0.0, 0.0, 100.0, 100.0),
        )
        .with_order(10)
        .with_cursor(CursorKind::Move);
        r.set_regions(vec![higher_order, lower_order]);

        r.pointer_move(Vec2::new(25.0, 25.0));
        assert_eq!(r.hover(), Some(7));
        assert_eq!(r.cursor(), CursorKind::ResizeEastWest);
    }

    #[test]
    fn router_single_click_cooldown_gates_chatter_and_exempts_wheel() {
        let mut r = router();
        r.set_regions(vec![HitRegion::new(
            10,
            crate::hit::UI_LAYER,
            10,
            rect(0.0, 0.0, 100.0, 100.0),
        )]);
        assert_eq!(r.single_click_cooldown_ms(), 0);
        r.set_single_click_cooldown_ms(75);
        assert_eq!(r.single_click_cooldown_ms(), 75);
        assert_eq!(r.pointer_config().single_click_cooldown_ms, 75);

        let pt = Vec2::new(25.0, 25.0);
        assert!(r.pointer_down(pt, 1.000).is_some());
        let first_up = r.pointer_up(pt, 1.010);
        assert!(first_up.iter().any(|e| matches!(
            e,
            PointerEvent::Click {
                target: 10,
                count: 1,
                ..
            }
        )));
        assert!(r.is_left_click_in_cooldown(1.040));

        let wheel_hits = r.wheel(Vec2::new(0.0, -3.0), pt);
        assert_eq!(wheel_hits.len(), 1);
        assert_eq!(wheel_hits[0].node, 10);

        assert_eq!(r.pointer_down(pt, 1.040), None);
        assert!(r.pointer_up(pt, 1.045).is_empty());

        assert!(!r.is_left_click_in_cooldown(1.100));
        assert!(r.pointer_down(pt, 1.100).is_some());
        let second_up = r.pointer_up(pt, 1.110);
        assert!(
            second_up
                .iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { target: 10, .. }))
        );

        assert!(r.is_left_click_in_cooldown(1.130));
        let _ = r.cancel();
        assert!(!r.is_left_click_in_cooldown(1.130));
    }

    #[test]
    fn router_right_click_during_cooldown_does_not_clear_left_click_cooldown() {
        let mut r = router();
        r.set_regions(vec![HitRegion::new(
            10,
            crate::hit::UI_LAYER,
            10,
            rect(0.0, 0.0, 100.0, 100.0),
        )]);
        r.set_single_click_cooldown_ms(100);

        let pt = Vec2::new(25.0, 25.0);
        assert!(r.pointer_down(pt, 1.000).is_some());
        let first_up = r.pointer_up(pt, 1.010);
        assert!(first_up.iter().any(|e| matches!(
            e,
            PointerEvent::Click {
                target: 10,
                count: 1,
                ..
            }
        )));
        assert!(r.is_left_click_in_cooldown(1.030));

        for (idx, btn) in [
            PointerButton::Right,
            PointerButton::Middle,
            PointerButton::Back,
            PointerButton::Forward,
        ]
        .into_iter()
        .enumerate()
        {
            let t = 1.020 + (idx as f64) * 0.010;
            assert!(r.pointer_down_button(pt, btn, t).is_some());
            let up = r.pointer_up_button(pt, btn, t + 0.005);
            assert!(
                up.iter()
                    .any(|e| matches!(e, PointerEvent::Up { button, .. } if *button == btn))
            );
        }

        assert!(r.is_left_click_in_cooldown(1.070));
        assert_eq!(r.pointer_down(pt, 1.070), None);
        assert!(r.pointer_up(pt, 1.075).is_empty());
    }
    #[test]
    fn fused_hover_and_cursor_resolution_respects_layer_pruning_and_tool_cursor() {
        let mut r = router();
        r.set_tool_cursor(CursorKind::Crosshair);
        r.set_regions(vec![
            HitRegion::new(10, HitLayer::TransientPopup, 5, rect(0.0, 0.0, 60.0, 60.0)),
            HitRegion::new(1, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Pointer)
                .with_ancestor_hover(true),
            HitRegion::new(2, HitLayer::Flow, 20, rect(60.0, 0.0, 40.0, 100.0))
                .with_cursor(CursorKind::Text),
        ]);

        r.pointer_move(Vec2::new(30.0, 30.0));
        assert_eq!(r.hover(), Some(10));
        assert!(r.hovered_ancestors().is_empty());
        assert_eq!(r.cursor(), CursorKind::Default);

        r.pointer_move(Vec2::new(80.0, 30.0));
        assert_eq!(r.hover(), Some(2));
        assert_eq!(r.hovered_ancestors(), &[1]);
        assert_eq!(r.cursor(), CursorKind::Crosshair);

        r.set_tool_cursor(CursorKind::Default);
        assert_eq!(r.cursor(), CursorKind::Text);
    }
}
