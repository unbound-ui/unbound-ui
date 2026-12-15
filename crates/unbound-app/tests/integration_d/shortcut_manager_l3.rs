//! L2 五项几何体检与 L3 离屏渲染回归测试：ShortcutManager 可视化面板（#341）。

use unbound_app::prelude::*;
use unbound_app::testing::HeadlessTestHarness;
use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
use unbound_widgets::{
    ConflictResolution, ControlState, ShortcutCommitOutcome, ShortcutManagerDesc,
    ShortcutManagerState, TextCtx, emit_shortcut_manager,
};

struct ShortcutManagerHarnessApp;

struct ShortcutManagerHarnessState {
    registry: CommandRegistry,
    overrides: KeymapOverrides,
    manager: ShortcutManagerState,
}

impl Application for ShortcutManagerHarnessApp {
    type State = ShortcutManagerHarnessState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ShortcutManagerHarnessState {
            registry: CommandRegistry::with_builtin_defaults(),
            overrides: KeymapOverrides::new(),
            manager: ShortcutManagerState::new(),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let desc = ShortcutManagerDesc::new(Rect::new(20.0, 20.0, 720.0, 460.0));
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = emit_shortcut_manager(
            10_000,
            &desc,
            &state.manager,
            &state.registry,
            &state.overrides,
            ControlState::default(),
            &mut text_ctx,
        );
        view.push(10_000, out);
    }
}

#[test]
fn l2_shortcut_manager_passes_headless_geometry_sanitizers() {
    let mut harness = HeadlessTestHarness::new(ShortcutManagerHarnessApp, 760, 520);
    harness.runtime_mut().enable_debug_sanitizers(true);
    let _ = harness.step_frame(1.0 / 60.0);
    let diags = harness.runtime().inspector().violations();
    assert!(
        diags.is_empty(),
        "ShortcutManager normal state geometry violations: {diags:?}"
    );

    // 2. 录制中 + 硬冲突仲裁弹窗态几何体检
    {
        let rt = harness.runtime_mut();
        let st = rt.state_mut();
        let sm_id = CommandId::new(builtin_commands::SHORTCUT_MANAGER_TOGGLE);
        st.manager
            .begin_edit_command(sm_id.clone(), &st.registry, &st.overrides);
        let eff = st.registry.resolve_effective_bindings(&st.overrides);
        st.manager.recorder.handle_input(
            InputChord::character('p').with_ctrl().with_shift(),
            None,
            &eff,
            &sm_id,
        );
        let outcome = st.manager.commit_recording(&st.registry, &mut st.overrides);
        assert!(matches!(
            outcome,
            ShortcutCommitOutcome::NeedsArbitration(_)
        ));
    }
    let _ = harness.step_frame(1.0 / 60.0);
    let conflict_diags = harness.runtime().inspector().violations();
    assert!(
        conflict_diags.is_empty(),
        "ShortcutManager conflict state geometry violations: {conflict_diags:?}"
    );

    // 3. 仲裁替换后恢复常规态
    {
        let rt = harness.runtime_mut();
        let st = rt.state_mut();
        st.manager
            .resolve_conflict(ConflictResolution::Replace, &mut st.overrides);
    }
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(harness.runtime().inspector().violations().is_empty());
}

#[cfg(feature = "offscreen-test")]
mod l3_offscreen {
    use super::*;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    #[test]
    fn l3_offscreen_shortcut_manager_renders_states() {
        let mut harness = match OffscreenTestHarness::try_new(ShortcutManagerHarnessApp, 760, 520) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 offscreen test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err:?}"),
        };

        let frame_normal = harness.render_frame(1.0 / 60.0).expect("render normal");
        assert!(
            !frame_normal.region_is_uniform(Rect::new(20.0, 20.0, 720.0, 460.0)),
            "ShortcutManager panel must render non-uniform pixels"
        );

        // 切换到冲突仲裁态并确认像素输出发生真实变化
        {
            let rt = harness.runtime_mut();
            let st = rt.state_mut();
            let sm_id = CommandId::new(builtin_commands::SHORTCUT_MANAGER_TOGGLE);
            st.manager
                .begin_edit_command(sm_id.clone(), &st.registry, &st.overrides);
            let eff = st.registry.resolve_effective_bindings(&st.overrides);
            st.manager.recorder.handle_input(
                InputChord::character('p').with_ctrl().with_shift(),
                None,
                &eff,
                &sm_id,
            );
            let _ = st.manager.commit_recording(&st.registry, &mut st.overrides);
        }
        harness.runtime_mut().resize(Vec2::new(760.0, 520.0));
        let frame_conflict = harness.render_frame(1.0 / 60.0).expect("render conflict");
        let diff_ratio =
            frame_normal.diff_region_ratio(&frame_conflict, Rect::new(20.0, 20.0, 720.0, 460.0), 4);
        assert!(
            diff_ratio > 0.0,
            "conflict arbitration state must alter rendered pixels"
        );
    }
}
