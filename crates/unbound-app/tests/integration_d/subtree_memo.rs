//! 子树级记忆化（`ViewBuilder::memo`）集成测试。
//!
//! 覆盖缓存命中/世代失效、消失节点回收安全、`use_state` 状态保活、悬停/焦点交互失效、
//! ADR-0066 声明序保持、嵌套 `memo` 复用、非纯浮层回退与匿名（`key == 0`）节点自动键提升。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_abi::RawNodeDesc;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, LifecycleEvent,
    ViewBuilder,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::overlay::OverlayEntry;
use unbound_world::{NodeId, UiWorld};

fn find_node_rect(world: &UiWorld, key: u64) -> Option<Rect> {
    fn walk(world: &UiWorld, id: NodeId, key: u64) -> Option<Rect> {
        if let Some(node) = world.get(id) {
            if node.desc.key == key {
                return Some(node.world_rect);
            }
        }
        world.children(id).find_map(|child| walk(world, child, key))
    }
    walk(world, world.root(), key)
}

#[derive(Default)]
struct CounterState {
    generation: u64,
    show_memo: bool,
    show_outside_sibling: bool,
}

struct BasicMemoApp {
    builds: Arc<AtomicUsize>,
    last_hit: Arc<AtomicUsize>,
}

impl Application for BasicMemoApp {
    type State = CounterState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        CounterState {
            generation: 1,
            show_memo: true,
            show_outside_sibling: true,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.column(10, |col| {
            if state.show_outside_sibling {
                col.button(11, ButtonDesc::label("Outside"));
            }
            if state.show_memo {
                let hit = col.memo(100, state.generation, |ui| {
                    self.builds.fetch_add(1, Ordering::Relaxed);
                    ui.container(101, RawNodeDesc::container(), |card| {
                        card.button(102, ButtonDesc::label("Memo Button"));
                    });
                });
                self.last_hit.store(usize::from(hit), Ordering::Relaxed);
            }
        });
    }
}

#[test]
fn memo_hits_on_unchanged_generation_and_misses_on_generation_bump() {
    let builds = Arc::new(AtomicUsize::new(0));
    let last_hit = Arc::new(AtomicUsize::new(0));
    let app = BasicMemoApp {
        builds: Arc::clone(&builds),
        last_hit: Arc::clone(&last_hit),
    };
    let mut runtime = AppRuntime::new(app, Vec2::new(600.0, 400.0));

    // 首帧（force = true）：未命中并执行 build
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(last_hit.load(Ordering::Relaxed), 0);
    let stats1 = runtime.memo_stats();
    assert_eq!(stats1.hits, 0);
    assert_eq!(stats1.misses, 1);
    assert_eq!(stats1.cached_entries, 1);
    assert!(find_node_rect(runtime.world(), 102).is_some());

    // 第 2 帧：世代未变 -> 命中缓存，不调用 build 闭包
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);
    let stats2 = runtime.memo_stats();
    assert_eq!(stats2.hits, 1);
    assert_eq!(stats2.hits_last_frame, 1);
    assert_eq!(stats2.misses_last_frame, 0);
    assert!(find_node_rect(runtime.world(), 102).is_some());

    // 第 3 帧：推进世代号 -> 失效并重建
    runtime.state_mut().generation = 2;
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    assert_eq!(last_hit.load(Ordering::Relaxed), 0);
    let stats3 = runtime.memo_stats();
    assert_eq!(stats3.misses, 2);
    assert_eq!(stats3.misses_last_frame, 1);

    // 第 4 帧：新世代保持不变 -> 再次命中
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);
    assert_eq!(runtime.memo_stats().hits, 2);
}

#[test]
fn memo_vanished_node_safety_and_unmount_eviction() {
    let builds = Arc::new(AtomicUsize::new(0));
    let last_hit = Arc::new(AtomicUsize::new(0));
    let app = BasicMemoApp {
        builds: Arc::clone(&builds),
        last_hit: Arc::clone(&last_hit),
    };
    let mut runtime = AppRuntime::new(app, Vec2::new(600.0, 400.0));

    let _ = runtime.frame(0.016);
    assert!(find_node_rect(runtime.world(), 11).is_some());
    assert!(find_node_rect(runtime.world(), 102).is_some());

    // 外部兄弟节点卸载，触发消失节点回收路径；记忆化子树必须完好存活
    runtime.state_mut().show_outside_sibling = false;
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);
    assert!(find_node_rect(runtime.world(), 11).is_none());
    assert!(find_node_rect(runtime.world(), 101).is_some());
    assert!(find_node_rect(runtime.world(), 102).is_some());

    // 父级停止调用 memo -> 节点应被回收且缓存条目在帧末淘汰
    runtime.state_mut().show_memo = false;
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert!(find_node_rect(runtime.world(), 101).is_none());
    assert!(find_node_rect(runtime.world(), 102).is_none());
    let stats = runtime.memo_stats();
    assert_eq!(stats.cached_entries, 0);
    assert!(stats.evictions >= 1);
}

#[derive(Default)]
struct MemoLocalCounter {
    value: u32,
}

struct StatePersistenceApp {
    builds: Arc<AtomicUsize>,
    observed_value: Arc<AtomicUsize>,
    unmounted_state_count: Arc<AtomicUsize>,
}

const MEMO_STATE_KEY: u64 = 4040;

impl Application for StatePersistenceApp {
    type State = u64;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        1
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn lifecycle(&mut self, _state: &mut Self::State, event: LifecycleEvent) -> DirtyFlags {
        if event == LifecycleEvent::Unmounted(MEMO_STATE_KEY) {
            self.unmounted_state_count.fetch_add(1, Ordering::Relaxed);
        }
        DirtyFlags::NONE
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.column(20, |col| {
            col.memo(200, *state, |ui| {
                self.builds.fetch_add(1, Ordering::Relaxed);
                let mut local = ui.use_state::<MemoLocalCounter>(MEMO_STATE_KEY);
                if local.value == 0 {
                    local.value = 77;
                }
                self.observed_value
                    .store(local.value as usize, Ordering::Relaxed);
                drop(local);
                ui.button(201, ButtonDesc::label("Stateful"));
            });
        });
    }
}

#[test]
fn memo_preserves_use_state_without_unmount_lifecycle() {
    let builds = Arc::new(AtomicUsize::new(0));
    let observed_value = Arc::new(AtomicUsize::new(0));
    let unmounted_state_count = Arc::new(AtomicUsize::new(0));
    let app = StatePersistenceApp {
        builds: Arc::clone(&builds),
        observed_value: Arc::clone(&observed_value),
        unmounted_state_count: Arc::clone(&unmounted_state_count),
    };
    let mut runtime = AppRuntime::new(app, Vec2::new(600.0, 400.0));

    // 第 1 帧初始化状态为 77
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(observed_value.load(Ordering::Relaxed), 77);
    assert_eq!(unmounted_state_count.load(Ordering::Relaxed), 0);

    // 连续两帧命中缓存：状态键必须通过 retain_key 保活，绝不触发 Unmounted
    for _ in 0..2 {
        runtime.invalidate_paint();
        let _ = runtime.frame(0.016);
    }
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(unmounted_state_count.load(Ordering::Relaxed), 0);

    // 第 4 帧推进世代触发重建：原状态值 77 仍应完好无损
    observed_value.store(0, Ordering::Relaxed);
    *runtime.state_mut() = 2;
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    assert_eq!(observed_value.load(Ordering::Relaxed), 77);
    assert_eq!(unmounted_state_count.load(Ordering::Relaxed), 0);
}

#[test]
fn memo_invalidates_on_hover_and_focus_inside_subtree() {
    let builds = Arc::new(AtomicUsize::new(0));
    let last_hit = Arc::new(AtomicUsize::new(0));
    let app = BasicMemoApp {
        builds: Arc::clone(&builds),
        last_hit: Arc::clone(&last_hit),
    };
    let mut runtime = AppRuntime::new(app, Vec2::new(600.0, 400.0));

    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);

    // 稳态命中
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);

    // 指针移入记忆化子树内的按钮：交互指纹变化，必须失效重建
    let btn_rect = find_node_rect(runtime.world(), 102).expect("memo button must have layout rect");
    let center = Vec2::new(
        btn_rect.origin.x + btn_rect.size.x * 0.5,
        btn_rect.origin.y + btn_rect.size.y * 0.5,
    );
    let _ = runtime.pointer_move(center);
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    assert_eq!(last_hit.load(Ordering::Relaxed), 0);

    // 指针移出记忆化子树：离开交互态也必须重建一次以恢复常态
    let _ = runtime.pointer_move(Vec2::new(580.0, 380.0));
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 3);

    // 恢复稳态后再次命中缓存
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 3);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);

    // 键盘焦点进入记忆化子树：必须失效重建
    runtime.focus_node(Some(102));
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 4);
    assert_eq!(last_hit.load(Ordering::Relaxed), 0);
}

struct OrderApp {
    builds: Arc<AtomicUsize>,
}

impl Application for OrderApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        true
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, show_a: &Self::State, view: &mut ViewBuilder<'_>) {
        view.column(30, |col| {
            if *show_a {
                col.button(31, ButtonDesc::label("A"));
            }
            col.memo(300, 1, |ui| {
                self.builds.fetch_add(1, Ordering::Relaxed);
                ui.button(32, ButtonDesc::label("B"));
            });
            col.button(33, ButtonDesc::label("C"));
        });
    }
}

#[test]
fn memo_preserves_adr0066_child_declaration_order() {
    let builds = Arc::new(AtomicUsize::new(0));
    let mut runtime = AppRuntime::new(
        OrderApp {
            builds: Arc::clone(&builds),
        },
        Vec2::new(600.0, 400.0),
    );

    // 第 1 帧：[A, memo(B), C]
    let _ = runtime.frame(0.016);
    let a1 = find_node_rect(runtime.world(), 31).expect("A exists");
    let b1 = find_node_rect(runtime.world(), 32).expect("B exists");
    let c1 = find_node_rect(runtime.world(), 33).expect("C exists");
    assert!(a1.origin.y < b1.origin.y && b1.origin.y < c1.origin.y);

    // 第 2 帧：隐藏 A，memo(B) 命中，顺序为 [B, C]
    *runtime.state_mut() = false;
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    let b2 = find_node_rect(runtime.world(), 32).expect("B exists");
    let c2 = find_node_rect(runtime.world(), 33).expect("C exists");
    assert!(b2.origin.y < c2.origin.y);

    // 第 3 帧：重新显示 A，memo(B) 仍命中，ADR-0066 必须恢复 [A, B, C] 声明序
    *runtime.state_mut() = true;
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    let a3 = find_node_rect(runtime.world(), 31).expect("A restored");
    let b3 = find_node_rect(runtime.world(), 32).expect("B exists");
    let c3 = find_node_rect(runtime.world(), 33).expect("C exists");
    assert!(
        a3.origin.y < b3.origin.y && b3.origin.y < c3.origin.y,
        "expected A < B < C, got a={a3:?}, b={b3:?}, c={c3:?}"
    );
}

#[derive(Default)]
struct NestedState {
    outer_gen: u64,
    inner_gen: u64,
}

struct NestedMemoApp {
    outer_builds: Arc<AtomicUsize>,
    inner_builds: Arc<AtomicUsize>,
}

impl Application for NestedMemoApp {
    type State = NestedState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        NestedState {
            outer_gen: 1,
            inner_gen: 1,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.column(40, |col| {
            col.memo(400, state.outer_gen, |outer| {
                self.outer_builds.fetch_add(1, Ordering::Relaxed);
                outer.container(401, RawNodeDesc::container(), |card| {
                    card.memo(410, state.inner_gen, |inner| {
                        self.inner_builds.fetch_add(1, Ordering::Relaxed);
                        inner.button(411, ButtonDesc::label("Inner"));
                    });
                });
            });
        });
    }
}

#[test]
fn memo_nested_outer_and_inner_reuse() {
    let outer_builds = Arc::new(AtomicUsize::new(0));
    let inner_builds = Arc::new(AtomicUsize::new(0));
    let mut runtime = AppRuntime::new(
        NestedMemoApp {
            outer_builds: Arc::clone(&outer_builds),
            inner_builds: Arc::clone(&inner_builds),
        },
        Vec2::new(600.0, 400.0),
    );

    // 第 1 帧：外层与内层均重建
    let _ = runtime.frame(0.016);
    assert_eq!(outer_builds.load(Ordering::Relaxed), 1);
    assert_eq!(inner_builds.load(Ordering::Relaxed), 1);
    assert_eq!(runtime.memo_stats().cached_entries, 2);

    // 第 2 帧：外层直接命中，同时保活内层缓存条目不被淘汰
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(outer_builds.load(Ordering::Relaxed), 1);
    assert_eq!(inner_builds.load(Ordering::Relaxed), 1);
    assert_eq!(runtime.memo_stats().cached_entries, 2);

    // 第 3 帧：仅外层世代递增 -> 外层重建，内层直接命中缓存
    runtime.state_mut().outer_gen = 2;
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(outer_builds.load(Ordering::Relaxed), 2);
    assert_eq!(inner_builds.load(Ordering::Relaxed), 1);
    assert!(find_node_rect(runtime.world(), 411).is_some());

    // 第 4 帧：外层与内层均保持不变 -> 外层再次命中
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(outer_builds.load(Ordering::Relaxed), 2);
    assert_eq!(inner_builds.load(Ordering::Relaxed), 1);
}

struct ImpureMemoApp {
    builds: Arc<AtomicUsize>,
}

impl Application for ImpureMemoApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.column(50, |col| {
            col.memo(500, 1, |ui| {
                self.builds.fetch_add(1, Ordering::Relaxed);
                ui.button(501, ButtonDesc::label("Trigger"));
                let popover = OverlayEntry::popover(
                    502,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(501),
                    ),
                    Rect::new(40.0, 80.0, 200.0, 90.0),
                );
                ui.overlay_layer(502, popover, |host| {
                    host.button(503, ButtonDesc::label("Popover Action"));
                });
            });
        });
    }
}

#[test]
fn memo_bails_out_safely_on_impure_overlay_mutation() {
    let builds = Arc::new(AtomicUsize::new(0));
    let mut runtime = AppRuntime::new(
        ImpureMemoApp {
            builds: Arc::clone(&builds),
        },
        Vec2::new(600.0, 400.0),
    );

    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    let stats1 = runtime.memo_stats();
    assert_eq!(stats1.bails, 1);
    assert_eq!(stats1.cached_entries, 0);

    // 下一帧不能命中不完整缓存，必须安全重建并再次计入 bail
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    let stats2 = runtime.memo_stats();
    assert_eq!(stats2.bails, 2);
    assert_eq!(stats2.hits, 0);
}

struct EphemeralKeyMemoApp {
    builds: Arc<AtomicUsize>,
}

impl Application for EphemeralKeyMemoApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.column(60, |col| {
            col.memo(600, 1, |ui| {
                self.builds.fetch_add(1, Ordering::Relaxed);
                ui.container(0, RawNodeDesc::container(), |anon| {
                    anon.button(0, ButtonDesc::label("Auto Keyed"));
                });
            });
        });
    }
}

#[test]
fn memo_auto_keys_ephemeral_zero_key_nodes() {
    let builds = Arc::new(AtomicUsize::new(0));
    let mut runtime = AppRuntime::new(
        EphemeralKeyMemoApp {
            builds: Arc::clone(&builds),
        },
        Vec2::new(600.0, 400.0),
    );

    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    let world_nodes_frame1 = runtime.world().len();
    assert!(world_nodes_frame1 >= 3);

    // 连续两帧命中缓存：原 key == 0 节点已被提升为确定性非零键，不会被 ephemeral_nodes 清理
    for _ in 0..2 {
        runtime.invalidate_paint();
        let _ = runtime.frame(0.016);
    }
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(runtime.memo_stats().hits, 2);
    assert_eq!(runtime.world().len(), world_nodes_frame1);
}

#[test]
fn memo_invalidates_on_date_time_format_settings_and_system_refresh() {
    use unbound_app::{
        DateFormatPreference, DateTimeFormatSettings, DateTimeRegionPolicy, Locale,
        SystemDateTimeFormat, TimeClockPreference, TimeSecondsPreference,
    };

    let builds = Arc::new(AtomicUsize::new(0));
    let last_hit = Arc::new(AtomicUsize::new(0));
    let app = BasicMemoApp {
        builds: Arc::clone(&builds),
        last_hit: Arc::clone(&last_hit),
    };
    let mut runtime = AppRuntime::new(app, Vec2::new(600.0, 400.0));

    // 先固定为已知系统快照，避免依赖宿主操作系统区域配置。
    let initial_sys = SystemDateTimeFormat::from_locale(Locale::EnUs);
    let _ = runtime.set_system_date_time_format(initial_sys);

    // 第 1 帧：首帧构建。
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(last_hit.load(Ordering::Relaxed), 0);

    // 第 2 帧：日期时间格式未变更 -> O(1) 命中缓存。
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);

    // 第 3 帧：修改用户日期时间四维设置 -> MemoContextStamp 指纹变化并自动失效重建。
    let custom_settings = DateTimeFormatSettings {
        region_policy: DateTimeRegionPolicy::FollowSystem,
        date_format: DateFormatPreference::Iso8601,
        clock_format: TimeClockPreference::Hour24,
        seconds_display: TimeSecondsPreference::Show,
    };
    let dirty_settings = runtime.set_date_time_format_settings(custom_settings);
    assert_ne!(dirty_settings, DirtyFlags::NONE);
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    assert_eq!(last_hit.load(Ordering::Relaxed), 0);

    // 第 4 帧：再次稳态重绘 -> 命中新指纹缓存。
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);

    // 第 5 帧：模拟操作系统 "intl" 热刷新（切换至德语系统快照）-> 自动触发失效重建。
    let de_sys = SystemDateTimeFormat::from_locale(Locale::DeDe);
    let dirty_refresh = runtime.set_system_date_time_format(de_sys.clone());
    assert_ne!(dirty_refresh, DirtyFlags::NONE);
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 3);
    assert_eq!(last_hit.load(Ordering::Relaxed), 0);

    // 第 6 帧：重复写入相同系统快照 -> 返回 DirtyFlags::NONE 且稳态帧继续命中缓存。
    assert_eq!(
        runtime.set_system_date_time_format(de_sys),
        DirtyFlags::NONE
    );
    runtime.invalidate_paint();
    let _ = runtime.frame(0.016);
    assert_eq!(builds.load(Ordering::Relaxed), 3);
    assert_eq!(last_hit.load(Ordering::Relaxed), 1);
}
