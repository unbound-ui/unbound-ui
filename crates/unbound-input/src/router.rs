//! 输入路由：命中测试 → 指针捕获 → 光标栈。
//!
//! [`Router`] 负责将“系统通知指针移动”转化为“节点 42 正在被拖拽”。
//! 它统一持有三个必须保持一致的有状态组件：
//!
//! * 指针状态机（按下 / 拖拽 / 释放 / 双击）；
//! * 悬停目标，源自与按下相同的拾取结果；
//! * 光标栈，每帧根据拾取路径刷新。
//!
//!
//! 将三者集中于一处使光标具有**确定性**：它由决定点击目标的同一条
//! 有序拾取路径重新计算得出，因此缩放手柄在作为点击目标时绝不会错误显示
//! 工字光标。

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

/// 将指针输入路由到各命中区域。
#[derive(Clone, Debug)]
pub struct Router {
    regions: Vec<HitRegion>,
    pointer: PointerState,
    cursors: CursorStack,
    hover: Option<u64>,
    /// 因声明式祖先悬停冒泡而同步处于悬停态的同层祖先节点列表（不含顶层 `hover` 自身）。
    hovered_ancestors: Vec<u64>,
    tool_cursor: CursorKind,
    /// 最近一次观测到的指针画布坐标。
    ///
    /// `PointerState::position` 仅在状态机收到事件时更新；平移、缩放或滚动
    /// 会使其过时。悬停与光标必须基于最新位置解析，因此每次观测——无论来自
    /// 系统事件还是相机驱动的 [`Router::refresh_at`]——都会记录在此处。
    ///
    ///
    /// `None` 表示指针尚未进入窗口：在状态机的原点占位值处拾取会凭空捏造
    /// 悬停目标。
    last_position: Option<Vec2>,
    /// 路由器最近一次收到的滚轮增量。
    ///
    /// 滚轮事件不会移动指针，因此增量需单独记录：依赖滚轮滚动的宿主
    /// 即使在指针静止时也需要知道滚轮转动了多少。
    ///
    last_wheel: Vec2,
    /// 爆炸视图激活态的按层射线求交器（常规 2D 模式下为 `None`，保持零开销）。
    exploded_resolver: Option<ExplodedRaycastResolver>,
    /// 爆炸视图按层 CSR 桶索引（仅在 `exploded_resolver.is_some()` 时维护）。
    exploded_layer_index: Option<ExplodedLayerIndex>,
    /// 爆炸视图下当前指针捕获锁定的逻辑层号（常规 2D 模式下始终为 `None`）。
    exploded_capture_layer: Option<u16>,
    /// 爆炸视图下最近一次解析出的 2D 宿主逻辑坐标（用于单平面锁面回退与上下文同步）。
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

    /// 替换本帧的可拾取区域集合。
    ///
    /// 内部向量会被复用，因此稳态帧无堆分配。由于新集合可能不再包含
    /// 原先位于指针下的节点，此处会重新拾取悬停目标与光标。
    ///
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

    /// 启用、更新或关闭爆炸视图按层射线求交器。
    ///
    /// - 传入 `Some(resolver)` 时构建按层索引并在已记录的 `last_position` 上经由 3D 射线重算 Hover 与光标；
    /// - 传入 `None` 时立即释放按层索引，恢复零开销 2D 热路径并按 2D 坐标重算 Hover 与光标。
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

    /// 当前激活的爆炸视图按层射线求交器（常规 2D 模式下返回 `None`）。
    #[must_use]
    pub fn exploded_resolver(&self) -> Option<&ExplodedRaycastResolver> {
        self.exploded_resolver.as_ref()
    }

    /// 当前维护的爆炸视图按层索引（常规 2D 模式下返回 `None`）。
    #[must_use]
    pub fn exploded_layer_index(&self) -> Option<&ExplodedLayerIndex> {
        self.exploded_layer_index.as_ref()
    }

    /// 爆炸视图下当前指针捕获所锁定的逻辑层号（未捕获或 2D 模式下返回 `None`）。
    #[must_use]
    pub fn exploded_capture_layer(&self) -> Option<u16> {
        self.exploded_capture_layer
    }

    /// 爆炸视图下最近一次解析出的 2D 宿主逻辑坐标（2D 模式下返回 `None`）。
    #[must_use]
    pub fn last_exploded_host_position(&self) -> Option<Vec2> {
        self.exploded_last_host_position
    }

    /// 使用指定 [`ExplodedRaycastResolver`] 在爆炸视图中按层射线拾取首个命中的宿主区域。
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

    /// 使用指定 [`ExplodedRaycastResolver`] 在爆炸视图中按层射线拾取全部命中区域（自近向远、同层按原序）。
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

    /// 使用指定 [`ExplodedRaycastResolver`] 在屏幕坐标 `screen_pos` 处重算爆炸视图悬停与光标。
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

    /// 当前已注册的可拾取区域列表。
    #[must_use]
    pub fn regions(&self) -> &[HitRegion] {
        &self.regions
    }

    /// 当前位于指针下方的最顶层直接命中节点（若有）。
    #[must_use]
    pub fn hover(&self) -> Option<u64> {
        self.hover
    }

    /// 当前因声明式祖先悬停冒泡而同步进入悬停态的祖先节点集合（按从顶层到底层排序）。
    #[must_use]
    pub fn hovered_ancestors(&self) -> &[u64] {
        &self.hovered_ancestors
    }

    /// 判断 `node` 当前是否处于悬停态（直接命中或通过同层祖先悬停冒泡点亮）。
    #[must_use]
    pub fn is_hovered(&self, node: u64) -> bool {
        self.hover == Some(node) || self.hovered_ancestors.contains(&node)
    }

    /// 基于当前帧解析出的待显示光标。
    #[must_use]
    pub fn cursor(&self) -> CursorKind {
        self.cursors.resolve()
    }

    /// 当前激活的画布工具所请求的光标。
    pub fn set_tool_cursor(&mut self, cursor: CursorKind) {
        self.tool_cursor = cursor;
        self.refresh_cursor();
    }

    /// 同步更新路由器记录的最近指针位置，不触发状态机事件派发。
    ///
    /// 用于 DevTools 等高优先级覆盖层在短路指针移动事件时保持 `last_position`
    /// 与当前真实指针坐标一致，避免后续 `set_regions` 重放陈旧宿主坐标。
    pub fn set_last_position(&mut self, pos: Vec2) {
        if pos.is_finite() {
            self.last_position = Some(pos);
        }
    }

    /// 指针状态，供需要原始捕获/拖拽标志的手势使用。
    #[must_use]
    pub fn pointer(&self) -> &PointerState {
        &self.pointer
    }

    /// 返回底层指针状态机当前生效的 [`PointerConfig`]。
    #[must_use]
    pub const fn pointer_config(&self) -> PointerConfig {
        self.pointer.config()
    }

    /// 运行时更新底层指针状态机的 [`PointerConfig`]。
    pub fn set_pointer_config(&mut self, config: PointerConfig) {
        self.pointer.set_config(config);
    }

    /// 返回当前生效的左键单击误触冷却时长（毫秒，`0` 表示关闭）。
    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.pointer.single_click_cooldown_ms()
    }

    /// 运行时热更新左键单击误触冷却时长（毫秒，`0` 表示关闭）。
    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        self.pointer.set_single_click_cooldown_ms(cooldown_ms);
    }

    /// 前置判定当前单调时间戳 `now`（秒）是否处于左键单击误触冷却窗口内。
    #[must_use]
    pub fn is_left_click_in_cooldown(&self, now: f64) -> bool {
        self.pointer.is_left_click_in_cooldown(now)
    }

    /// 记录一次由外部管线消费完成的有效非拖拽左键释放锚点。
    pub fn record_left_click_release(&mut self, now: f64) {
        self.pointer.record_left_click_release(now);
    }

    /// `point` 处最顶层的命中区域。
    #[must_use]
    pub fn pick(&self, point: Vec2) -> Option<&HitRegion> {
        pick(&self.regions, point)
    }

    /// `point` 处的所有命中区域，按从顶层到底层排序。
    ///
    /// 即“拾取路径”：首项是点击将命中的目标，其余项是其祖先节点。
    /// 滚轮事件会沿该路径查找最近的可滚动容器。
    ///
    #[must_use]
    pub fn pick_all(&self, point: Vec2) -> Vec<&HitRegion> {
        pick_stack(&self.regions, point)
    }

    /// 按 2D 宿主逻辑坐标拾取最顶层命中区域（3D 爆炸模式下若已解析宿主坐标，
    /// 直接命中对应层，同时过滤不可见层）。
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

    /// 将滚轮事件路由到指针下方的区域。
    ///
    /// 返回的路径按从顶层到底层排序，宿主可沿其向上查找最近的可滚动祖先
    /// 并执行滚动。3D 爆炸模式下保持 `last_position` 为原始屏幕坐标并按层可见性拾取。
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

    /// 3D 爆炸视图下已由宿主单次射线解析的滚轮路由入口：
    /// `screen_point` 写入 `last_position` 供后续 `set_regions` 重放避免二次投影，
    /// `host_point` 直接按可见层执行 2D 拾取栈查询。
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

    /// 路由器最近一次收到的滚轮增量。
    #[must_use]
    pub fn last_wheel(&self) -> Vec2 {
        self.last_wheel
    }

    /// 主键按下。
    ///
    /// 为不区分按键的宿主提供的便捷方法；需要支持上下文菜单或中键拖拽的
    /// 宿主应调用 [`Self::pointer_down_button`]。
    ///
    pub fn pointer_down(&mut self, position: Vec2, now: f64) -> Option<PointerEvent> {
        self.pointer_down_button(position, PointerButton::Left, now)
    }

    /// 任意按键按下。
    ///
    /// - 常规 2D 模式（`exploded_resolver == None`）：零开销原样透传 `position`；
    /// - 3D 爆炸模式（`exploded_resolver == Some(..)`）：将 `position` 视为原始屏幕坐标执行单次
    ///   3D 射线求交，并将命中层平面的 2D 宿主逻辑坐标写入 `PointerEvent::Down.position`，
    ///   同时锁定该层用于后续拖拽求交。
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

    /// 显式分离原始屏幕坐标与已解析 2D 宿主逻辑坐标的按键按下入口（零二次投影）。
    ///
    /// 供已在上游完成单次 3D 射线解析的调用方使用：`screen_pos` 仅用于更新悬停/光标与
    /// 命中目标，`resolved_host_pos` 直接写入 `PointerEvent.position`；`locked_layer`
    /// 指定捕获期间锁定的逻辑层号。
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

    /// 指针移动。当存在活跃捕获时跳过命中测试——这正是捕获的意义所在。
    ///
    /// - 非捕获移动时将真实命中目标回填到 `PointerEvent::Move.target`，
    ///   避免下游只看到 `None` 导致悬停状态与路由脱节；
    /// - 3D 爆炸模式下 `position` 为原始屏幕坐标：捕获中在锁定层做单平面求交，非捕获时做单次
    ///   3D 射线求交，派发的 `Move`/`DragStart`/`Drag` 坐标均为 2D 宿主逻辑坐标。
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

    /// 显式分离原始屏幕坐标与已解析 2D 宿主逻辑坐标的指针移动入口（零二次投影）。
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

    /// 主键释放。
    ///
    /// 若释放位置落在原按下区域之外，则不会产生点击，即使指针移动距离
    /// 尚未达到拖拽阈值亦然：当用户在其他元素上松手时，按钮不应被激活。
    ///
    ///
    pub fn pointer_up(&mut self, position: Vec2, now: f64) -> Vec<PointerEvent> {
        self.pointer_up_button(position, PointerButton::Left, now)
    }

    /// 任意按键释放。
    ///
    /// - 常规 2D 模式（`exploded_resolver == None`）：零开销原样透传 `position`；
    /// - 3D 爆炸模式（`exploded_resolver == Some(..)`）：将 `position` 视为原始屏幕坐标，
    ///   仅对其执行单次 3D 射线求交以校验 `released_on == pressed`（杜绝将已投影 2D 坐标再次
    ///   送入射线求交导致误丢弃 `Click`/`DoubleClick`），同时派发的 `Up`/`DragEnd`/`Click`/`DoubleClick`
    ///   均携带对应层平面的 2D 宿主逻辑坐标。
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

    /// 显式分离原始屏幕坐标与已解析 2D 宿主逻辑坐标的按键释放入口（零二次投影）。
    ///
    /// `resolved_host_pos` 直接写入 `Up`/`DragEnd`/`Click`/`DoubleClick` 事件坐标；
    /// `screen_pos` 仅用于单次 3D 射线求交校验 `released_on == pressed` 并刷新悬停与光标。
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
                // 仅左键点击被扣留时重置左键点击序列与冷却状态，避免右键/中键/侧键释放清空左键冷却锚点。
                if button == PointerButton::Left {
                    self.pointer.reset_click_sequence();
                }
            } else if !clicked && button == PointerButton::Left {
                // 在原目标上结束的左键拖拽同样不派发点击；
                // 它绝不能与下一次左键按下配对构成双击，且次键释放不得清空左键冷却锚点。
                self.pointer.reset_click_sequence();
            }
        }
        if self.pointer.capture().is_none() {
            self.exploded_capture_layer = None;
        }
        self.apply_cursor_from_top_hit(top_hit);
    }

    /// 受控接管指针捕获至指定节点（委托至 [`PointerState::grab`]）。
    ///
    /// 若此前已有其他节点持有捕获，会返回原持有者的 [`PointerEvent::CaptureLost`]
    /// 并立即刷新光标栈，避免原持有者卡死在拖拽状态中。
    pub fn grab_capture(&mut self, target: u64) -> Option<PointerEvent> {
        let event = self.pointer.grab(target);
        self.refresh_cursor();
        event
    }

    /// 受控释放当前指针捕获（委托至 [`PointerState::release_capture`]）。
    ///
    /// 若此前存在捕获持有者，会返回对应的 [`PointerEvent::CaptureLost`]，并在上次指针位置
    /// 重新拾取悬停目标与光标。
    pub fn release_capture(&mut self) -> Option<PointerEvent> {
        let event = self.pointer.release_capture();
        self.exploded_capture_layer = None;
        match self.last_position {
            Some(position) => self.refresh_at(position),
            None => self.refresh_cursor(),
        }
        event
    }

    /// 按物理按键位掩码同步指针状态；若主导按压键物理上已松开，则自愈取消捕获并刷新悬停。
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

    /// 中止当前交互。
    pub fn cancel(&mut self) -> Option<PointerEvent> {
        let event = self.pointer.cancel();
        self.exploded_capture_layer = None;
        match self.last_position {
            // 捕获期间悬停检测被冻结；现在指针可能位于任何位置，必须重新拾取。
            //
            Some(position) => self.refresh_at(position),
            None => self.refresh_cursor(),
        }
        event
    }

    /// 在不移动状态机的前提下，于 `position` 处重新拾取悬停目标与光标。
    ///
    /// 平移、缩放或场景重建会移动静止指针下方的几何体。命中区域位于画布空间，
    /// 因此必须在新的画布坐标处解析悬停与光标，而不能干等下一次系统光标事件。
    ///
    ///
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

    /// 在 `position` 处单趟解析顶层直接命中节点、同层同 `LayerTier` 声明式祖先悬停集合及顶层光标摘要。
    ///
    /// 三重遮挡隔离不变量（详见 ADR-0086）：
    /// 1. 跨 `layer` 绝不穿透：`PORTAL_LAYER` / `DEBUG_LAYER` 浮层命中时立即阻断下层 `UI_LAYER`；
    /// 2. 同 `layer` 跨 `LayerTier` 绝不穿透：`TransientPopup` / `GlobalNotice` / `ModalStack` / `TopMost` / `ImmersiveStage` 绝不穿透至 `Flow`；
    /// 3. 显式 `block_ancestor_hover` 屏障立即截断，防止同层浮岛背板或遮罩穿透。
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
            // 悬停、祖先悬停冒泡与光标解析均严格限于最高命中 `layer`，
            // 遇到低层区域时在几何精测前直接剪枝跳过。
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
        // `stack` 已按最高 `layer` 内的 `(z, order, idx)` 降序排列，首个声明光标的区域即为胜者。
        let cursor = stack.iter().find_map(|&(_, region)| region.cursor);
        Some(TopCursorHit { layer, cursor })
    }

    /// 复用单趟命中测试产出的 [`TopCursorHit`] 更新光标栈，避免二次遍历区域切片。
    fn apply_cursor_from_top_hit(&mut self, top_hit: Option<TopCursorHit>) {
        self.cursors.clear();
        if let Some(kind) = self.resolve_capture_cursor() {
            // `CursorSource::Capture` 拥有最高优先级，存在捕获时无需再推入低优先级槽位。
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
                // 浮层或调试层覆盖了指针但未显式声明光标时，压入 Default 阻止工具光标穿透。
                self.cursors
                    .push(CursorSource::Overlay, CursorKind::Default);
            }
        }
        // 仅当工具确实请求了光标且未被浮层/调试层遮挡时才占领工具槽位：
        // 在此处推入 `Default` 会压过普通悬停控件的光标。
        if self.tool_cursor != CursorKind::Default && top_layer.is_none_or(|l| !l.is_above_flow()) {
            self.cursors
                .push(CursorSource::CanvasTool, self.tool_cursor);
        }
    }

    /// 根据当前拾取路径重新计算光标栈。
    fn refresh_cursor(&mut self) {
        self.refresh_cursor_at(self.last_position.unwrap_or(Vec2::ZERO));
    }

    /// 根据 `position` 处的拾取路径重新计算光标栈。
    ///
    /// 单趟扫描并按最高命中 `layer` 早停剪枝，零临时堆分配；若当前处于指针捕获态，
    /// 直接命中最高优先级 `CursorSource::Capture` 槽位并跳过全场景命中测试。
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
        // 单趟找出最高命中 `layer` 及其内按 `(z, order, index)` 胜出的显式光标，
        // 遇到低层区域在调用 `hit(position)` 前即跳过，避免二次扫描与无效精测。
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

    /// 解析当前指针捕获槽位的光标形状。
    ///
    /// 捕获只说明事件归属，形状仍由被捕获区域声明：未声明或未找到捕获区域时兜底为
    /// `CursorKind::Default`；仅当区域显式声明 `CursorKind::Grab` 且进入拖拽态时才切换为
    /// `CursorKind::Grabbing`，其余声明光标在按下与拖动期间均保持不变。见 ADR 0012。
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

/// 单次命中测试提取的顶层光标摘要，供悬停与光标栈刷新共享以消除重复遍历。
#[derive(Copy, Clone, Debug)]
struct TopCursorHit {
    layer: HitLayer,
    cursor: Option<CursorKind>,
}

struct ExplodedPointerResolution {
    hover: Option<u64>,
    ancestors: Vec<u64>,
    /// 派发给 `PointerState` 与宿主 `PointerEvent.position` 的 2D 逻辑坐标。
    event_pos: Vec2,
    /// 命中宿主区域时对应的逻辑层号（命中 `DEBUG_LAYER` 或空白区时为 `None`）。
    hit_layer: Option<u16>,
    /// 本次射线求交同步解析出的顶层光标摘要，避免随后再跑一次 3D 射线求交。
    top_cursor_hit: Option<TopCursorHit>,
}

fn resolve_exploded_pointer_parts(
    regions: &[HitRegion],
    index: Option<&ExplodedLayerIndex>,
    resolver: &ExplodedRaycastResolver,
    screen_pos: Vec2,
) -> ExplodedPointerResolution {
    // 2D 调试层（DevTools 抽屉与悬浮 HUD）始终在原始屏幕坐标优先拦截。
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

    // 2D 调试层优先拦截光标。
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

    /// 滚轮事件必须送达指针下方的区域。
    ///
    /// 若没有滚轮路由，输入层无法告知宿主滚轮在**何处**转动，
    /// 每个可滚动区域就只能自行猜测。
    #[test]
    fn wheel_events_are_routed_to_the_regions_under_the_pointer() {
        let mut router = Router::new(PointerConfig::default());
        router.set_regions(vec![
            region(1, rect(0.0, 0.0, 100.0, 100.0)),
            region(2, rect(0.0, 0.0, 50.0, 50.0)),
        ]);
        let path = router.wheel(Vec2::new(0.0, 40.0), Vec2::new(10.0, 10.0));
        assert_eq!(path.len(), 2, "both regions are under the pointer");
        // 最顶层区域排在最前：即点击会命中的区域。
        assert_eq!(path[0].node, 2);
        assert_eq!(path[1].node, 1);
        assert_eq!(router.last_wheel(), Vec2::new(0.0, 40.0));
        // 滚轮不会移动指针，但路由器会记住滚轮发生的位置。
        //
        assert_eq!(router.pointer().position(), Vec2::new(10.0, 10.0));
    }

    /// 在空白处滚动滚轮返回空路径。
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
        // 划过文本区域：捕获依然拥有光标控制权。
        r.pointer_move(Vec2::new(250.0, 250.0));
        assert_eq!(r.cursor(), CursorKind::Grabbing);
        r.pointer_up(Vec2::new(250.0, 250.0), 0.5);
        assert_eq!(r.cursor(), CursorKind::Text);
    }

    /// 文本区域被捕获后必须全程保持工字：按下、拖选、松开都不该出现小手。
    ///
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

    /// 缩放手柄或分割条被捕获后，在按下、拖拽及移出热区期间必须保持原声明的缩放光标，
    /// 松开指针后正常恢复为当前指针下方区域的光标。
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

            // 拖动超过默认 drag_slop 进入拖拽态，但指针仍在热区附近。
            r.pointer_move(Vec2::new(6.0, 80.0));
            assert!(r.pointer().is_dragging());
            assert_eq!(
                r.cursor(),
                expected,
                "dragging a resize handle must not override the cursor with Grabbing"
            );

            // 指针移出缩放热区并移动到声明了 Default 光标的其他区域上。
            r.pointer_move(Vec2::new(160.0, 80.0));
            assert!(r.pointer().is_dragging());
            assert_eq!(
                r.cursor(),
                expected,
                "leaving the resize handle while dragging must still keep the declared resize cursor"
            );

            // 松开指针后，捕获释放，光标恢复为指针当前所在区域声明的 Default。
            r.pointer_up(Vec2::new(160.0, 80.0), 0.5);
            assert!(!r.pointer().is_dragging());
            assert_eq!(r.cursor(), CursorKind::Default);
        }
    }

    /// 仅显式声明 Grab 的捕获在拖拽中切换为抓取手，其余声明光标与未声明兜底均保持不变。
    ///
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

    /// 空白背景（CursorKind::Default）在按下与拖动超过 drag_slop 后均应保持 Default。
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

        // 划过 Pointer 区域时捕获仍保持 Default，松开后恢复悬停区域光标。
        r.pointer_move(Vec2::new(220.0, 10.0));
        assert_eq!(r.cursor(), CursorKind::Default);

        r.pointer_up(Vec2::new(220.0, 10.0), 0.5);
        assert_eq!(r.cursor(), CursorKind::Pointer);
    }

    /// 未声明光标（None）或捕获节点已从 regions 中移除时，兜底应为 Default 而非 Pointer 或 Grabbing。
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

        // 捕获节点被替换移除后，缺失区域兜底仍保持 Default。
        r.set_regions(vec![
            HitRegion::new(2, HitLayer::Flow, 0, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Pointer),
        ]);
        assert_eq!(r.pointer().capture(), Some(1));
        assert_eq!(r.cursor(), CursorKind::Default);
    }

    /// 可点击控件（CursorKind::Pointer）在按下与拖动期间应保持 Pointer，不应变成 Grabbing。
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

    /// 除 Grab 外的所有声明光标在捕获按下与拖动期间都必须保持原状。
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

    /// 3D 爆炸视图捕获路径复用同一解析规则：仅 Grab 拖动切为 Grabbing，其余与未声明兜底均为原值或 Default。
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
        // 超出边界两像素：低于三像素的拖拽阈值，因此除非路由器检查
        // 释放落点，否则状态机仍会将其视为点击。
        //
        let events = r.pointer_up(Vec2::new(101.0, 50.0), 0.1);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, PointerEvent::Click { .. })),
            "releasing outside the target must not activate it: {events:?}"
        );
        assert_eq!(r.hover(), None);

        // 被扣留的点击绝不能污染下一次点击序列。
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

        // 相机平移：同一个窗口坐标点现在对应画布坐标 (500, 500)。
        r.refresh_at(Vec2::new(500.0, 500.0));
        assert_eq!(r.hover(), None);

        // 重建场景时必须在刷新后的坐标处重新拾取，而非指针曾经所在的
        // 过时状态机坐标。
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

        // 画布在被捕获的指针下方移动。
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

        // 切换到新捕获节点时必须向原持有者派发 CaptureLost。
        assert_eq!(
            r.grab_capture(20),
            Some(PointerEvent::CaptureLost { target: 10 })
        );
        assert_eq!(r.pointer().capture(), Some(20));

        // 释放捕获返回 CaptureLost，并在上次指针位置重新拾取悬停目标。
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
        // 高层调试遮挡区（cursor: None）覆盖低层按钮，绝不能穿透出 Pointer。
        let debug_panel_no_cursor = HitRegion::new(
            10,
            crate::hit::DEBUG_LAYER,
            100,
            rect(50.0, 0.0, 150.0, 200.0),
        );
        r.set_regions(vec![lower_button.clone(), debug_panel_no_cursor]);

        r.pointer_move(Vec2::new(100.0, 100.0));
        assert_eq!(r.cursor(), CursorKind::Default);

        // 高层显式声明 Default，且同层高 z_index 手柄声明 ResizeEastWest 时，手柄优先胜出。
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

        // 落在手柄区域内：必须稳定为 ResizeEastWest。
        r.pointer_move(Vec2::new(54.0, 100.0));
        assert_eq!(r.cursor(), CursorKind::ResizeEastWest);

        // 落在面板空白区：阻断底层 Pointer，稳定为 Default。
        r.pointer_move(Vec2::new(120.0, 100.0));
        assert_eq!(r.cursor(), CursorKind::Default);

        // 通过 set_last_position 同步位置后重设区域，不回放陈旧坐标。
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

        // 悬停在可点击父卡的内部子控件上：顶层命中仍为子控件，父卡同步进入祖先悬停。
        r.pointer_move(Vec2::new(340.0, 32.0));
        assert_eq!(r.hover(), Some(101));
        assert_eq!(r.hovered_ancestors(), &[100]);
        assert!(r.is_hovered(101));
        assert!(r.is_hovered(100));
        assert!(!r.is_hovered(200));

        // 点击仍由子控件独占消费，绝不误击父卡。
        let down = r.pointer_down(Vec2::new(340.0, 32.0), 0.1).unwrap();
        assert_eq!(down.target(), Some(101));
        let up = r.pointer_up(Vec2::new(340.0, 32.0), 0.2);
        assert!(
            up.iter()
                .any(|e| matches!(e, PointerEvent::Click { target: 101, .. }))
        );

        // 悬停在静态承载卡的子控件上：静态卡未声明 receive_ancestor_hover，保持静止不高亮。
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

        // 1. 高层浮层（TransientPopup）覆盖在卡片上方：跨 layer 严格阻断，绝不误亮底层卡片。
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

        // 2. 同 UI_LAYER 但更高 LayerTier（TransientPopup/ModalStack）：跨 LayerTier 严格阻断，绝不穿透到 Flow 卡片。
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

        // 3. 同 UI_LAYER 同 LayerTier 的显式遮挡屏障（block_ancestor_hover = true）：严格截断。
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

        // 冷却期内滚轮事件完全豁免。
        let wheel_hits = r.wheel(Vec2::new(0.0, -3.0), pt);
        assert_eq!(wheel_hits.len(), 1);
        assert_eq!(wheel_hits[0].node, 10);

        // 冷却期内左键微动被拦截且配对释放成对吞噬。
        assert_eq!(r.pointer_down(pt, 1.040), None);
        assert!(r.pointer_up(pt, 1.045).is_empty());

        // 冷却外且在双击窗口内正常触发 DoubleClick。
        assert!(!r.is_left_click_in_cooldown(1.100));
        assert!(r.pointer_down(pt, 1.100).is_some());
        let second_up = r.pointer_up(pt, 1.110);
        assert!(
            second_up
                .iter()
                .any(|e| matches!(e, PointerEvent::DoubleClick { target: 10, .. }))
        );

        // cancel() 清理冷却锚点。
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
        // 1. 首次有效左键点击写入冷却锚点（t=1.010，冷却覆盖至 1.110）。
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

        // 2. 冷却期内发生右键、中键、侧键点击：均正常放行且绝不得清空左键冷却锚点。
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

        // 3. 紧随其后的左键微动（t=1.070 < 1.110）仍必须处于冷却期并被拦截与成对吞噬。
        assert!(r.is_left_click_in_cooldown(1.070));
        assert_eq!(r.pointer_down(pt, 1.070), None);
        assert!(r.pointer_up(pt, 1.075).is_empty());
    }
    #[test]
    fn fused_hover_and_cursor_resolution_respects_layer_pruning_and_tool_cursor() {
        let mut r = router();
        r.set_tool_cursor(CursorKind::Crosshair);
        r.set_regions(vec![
            // 高层区域位于切片前部，验证单趟扫描中低层区域被剪枝且不穿透光标与祖先悬停。
            HitRegion::new(10, HitLayer::TransientPopup, 5, rect(0.0, 0.0, 60.0, 60.0)),
            HitRegion::new(1, HitLayer::Flow, 10, rect(0.0, 0.0, 100.0, 100.0))
                .with_cursor(CursorKind::Pointer)
                .with_ancestor_hover(true),
            HitRegion::new(2, HitLayer::Flow, 20, rect(60.0, 0.0, 40.0, 100.0))
                .with_cursor(CursorKind::Text),
        ]);

        // 命中无显式光标的高层浮层：必须遮断底层 Pointer 光标与工具 Crosshair 光标。
        r.pointer_move(Vec2::new(30.0, 30.0));
        assert_eq!(r.hover(), Some(10));
        assert!(r.hovered_ancestors().is_empty());
        assert_eq!(r.cursor(), CursorKind::Default);

        // 移至仅常规流覆盖处：顶层为 node 2（Text），祖先冒泡点亮 node 1，工具光标压过 Text。
        r.pointer_move(Vec2::new(80.0, 30.0));
        assert_eq!(r.hover(), Some(2));
        assert_eq!(r.hovered_ancestors(), &[1]);
        assert_eq!(r.cursor(), CursorKind::Crosshair);

        // 工具光标重置后立即恢复 Text 光标。
        r.set_tool_cursor(CursorKind::Default);
        assert_eq!(r.cursor(), CursorKind::Text);
    }
}
