use unbound_app::prelude::*;
use unbound_app::{AppContext, AppEvent, AppRuntime, Application, EventOutcome, ViewBuilder};

const CONTROLS_KEY: u64 = 0x5500_0001;
const PROGRESS_KEY: u64 = 0x5500_0002;
const SIBLING_CHROME_KEY: u64 = 0x5500_0003;

struct MediaControlsState {
    clicked_parts: Vec<u64>,
    last_hover_ratio: Option<f32>,
    last_seek_ratio: f32,
    auto_hide: IdleAutoHideController,
}

struct MediaControlsApp {
    desc: MediaTransportControlsDesc,
    initial_duration: f64,
    audio_tracks: Vec<String>,
}

impl MediaControlsApp {
    fn new(desc: MediaTransportControlsDesc, duration: f64) -> Self {
        Self {
            desc,
            initial_duration: duration,
            audio_tracks: vec!["Track 1".to_owned(), "Track 2".to_owned()],
        }
    }
}

impl Application for MediaControlsApp {
    type State = MediaControlsState;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        let mut st = MediaTransportControlsState::new(self.initial_duration);
        st.set_audio_tracks(self.audio_tracks.clone());
        ctx.set_media_transport_state(CONTROLS_KEY, st);
        MediaControlsState {
            clicked_parts: Vec::new(),
            last_hover_ratio: None,
            last_seek_ratio: 0.0,
            auto_hide: IdleAutoHideController::new(IdleAutoHideConfig {
                enabled: true,
                idle_delay_ms: 500,
                fade_out_ms: 100,
                fade_in_ms: 50,
                move_deadzone_dp: 2.0,
                hide_cursor: true,
            }),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let mut dirty = DirtyFlags::NONE;
        if let AppEvent::Click { node, .. } = event {
            state.clicked_parts.push(node);
            dirty = dirty.merge(DirtyFlags::PAINT);
        }
        if let AppEvent::Tick { dt } = event {
            let suppressors = ctx.media_transport_auto_hide_suppressors(CONTROLS_KEY, &self.desc);
            state
                .auto_hide
                .set_suppressors(suppressors, ctx.motion_policy());
            if state.auto_hide.tick(dt, ctx.motion_policy()) {
                dirty = dirty.merge(DirtyFlags::PAINT);
            }
        }
        state.last_hover_ratio = ctx.media_transport_hover_ratio(CONTROLS_KEY);
        if let Some(seek) = ctx.media_transport_seek_ratio(CONTROLS_KEY) {
            state.last_seek_ratio = seek;
        }
        let suppressors = ctx.media_transport_auto_hide_suppressors(CONTROLS_KEY, &self.desc);
        state
            .auto_hide
            .set_suppressors(suppressors, ctx.motion_policy());
        EventOutcome::new(dirty)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder) {
        let layout = RawNodeDesc::container().size(self.desc.rect.size.x, self.desc.rect.size.y);
        ui.media_transport_controls_with_layout(CONTROLS_KEY, layout, self.desc.clone());
    }
}

struct StandaloneProgressApp {
    desc: MediaProgressBarDesc,
    duration: f64,
}

impl Application for StandaloneProgressApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.set_media_progress_state(PROGRESS_KEY, MediaProgressBarState::new(self.duration));
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder) {
        let layout = RawNodeDesc::container().size(self.desc.rect.size.x, self.desc.rect.size.y);
        ui.media_progress_bar_with_layout(PROGRESS_KEY, layout, self.desc.clone());
    }
}

#[test]
fn capability_modes_trim_parts_and_emit_waveform_in_headless_tree() {
    let rect = Rect::new(0.0, 0.0, 640.0, MEDIA_TRANSPORT_FULL_HEIGHT);

    // 1. Video 模式：完整发射全部 11 个子部件。
    let video_desc = MediaTransportControlsDesc::new(rect).with_mode(MediaTransportMode::Video);
    assert!(video_desc.effective_step_buttons());
    assert!(video_desc.effective_volume());
    assert!(video_desc.effective_audio_track());
    assert!(video_desc.effective_preview_popup());
    assert!(!video_desc.effective_waveform());

    let mut video_rt = AppRuntime::new(
        MediaControlsApp::new(video_desc, 120.0),
        Vec2::new(800.0, 200.0),
    );
    let _video_frame = video_rt.frame(0.0);
    let video_hits: Vec<u64> = video_rt.router().regions().iter().map(|r| r.node).collect();
    for part in [
        MediaTransportPart::PlayPause,
        MediaTransportPart::StepBackward,
        MediaTransportPart::StepForward,
        MediaTransportPart::ProgressBar,
        MediaTransportPart::TimeLabel,
        MediaTransportPart::VolumeToggle,
        MediaTransportPart::VolumeSlider,
        MediaTransportPart::PlaybackRate,
        MediaTransportPart::AudioTrack,
        MediaTransportPart::RepeatMode,
        MediaTransportPart::Fullscreen,
    ] {
        let part_id = media_transport_part_node(CONTROLS_KEY, part);
        assert!(
            video_hits.contains(&part_id),
            "Video mode should emit hit region for {part:?}"
        );
    }

    // 2. Audio 模式：隐藏逐帧/步进与音轨切换，支持内嵌波形底轨插槽。
    let audio_no_wave = MediaTransportControlsDesc::new(rect)
        .with_mode(MediaTransportMode::Audio)
        .with_waveform(false);
    let mut audio_no_wave_rt = AppRuntime::new(
        MediaControlsApp::new(audio_no_wave, 120.0),
        Vec2::new(800.0, 200.0),
    );
    let audio_no_wave_frame = audio_no_wave_rt.frame(0.0);

    let audio_desc = MediaTransportControlsDesc::new(rect)
        .with_mode(MediaTransportMode::Audio)
        .with_waveform(true)
        .with_waveform_peaks(vec![0.2, 0.8, 0.5, 0.9, 0.3, 0.7, 0.4, 0.6]);
    assert!(!audio_desc.effective_step_buttons());
    assert!(audio_desc.effective_volume());
    assert!(!audio_desc.effective_audio_track());
    assert!(!audio_desc.effective_preview_popup());
    assert!(audio_desc.effective_waveform());
    assert!(audio_desc.compute_layout().waveform_slot.is_some());

    let mut audio_rt = AppRuntime::new(
        MediaControlsApp::new(audio_desc, 120.0),
        Vec2::new(800.0, 200.0),
    );
    let audio_frame = audio_rt.frame(0.0);
    // 启用波形插槽后应发射波形底轨 + 8 个峰值柱图元。
    assert!(
        audio_frame.primitives >= audio_no_wave_frame.primitives + 9,
        "Audio waveform slot should emit background and peak bars ({} vs {})",
        audio_frame.primitives,
        audio_no_wave_frame.primitives
    );

    let audio_hits: Vec<u64> = audio_rt.router().regions().iter().map(|r| r.node).collect();
    for hidden_part in [
        MediaTransportPart::StepBackward,
        MediaTransportPart::StepForward,
        MediaTransportPart::AudioTrack,
    ] {
        assert!(
            !audio_hits.contains(&media_transport_part_node(CONTROLS_KEY, hidden_part)),
            "Audio mode must hide {hidden_part:?}"
        );
    }
    for kept_part in [
        MediaTransportPart::PlayPause,
        MediaTransportPart::ProgressBar,
        MediaTransportPart::VolumeToggle,
        MediaTransportPart::VolumeSlider,
        MediaTransportPart::PlaybackRate,
        MediaTransportPart::RepeatMode,
        MediaTransportPart::Fullscreen,
    ] {
        assert!(
            audio_hits.contains(&media_transport_part_node(CONTROLS_KEY, kept_part)),
            "Audio mode must keep {kept_part:?}"
        );
    }

    // 3. AnimatedImage 模式：隐藏音量、音轨与视频抽帧预览，保留播停、逐帧、倍速、循环。
    let anim_desc =
        MediaTransportControlsDesc::new(rect).with_mode(MediaTransportMode::AnimatedImage);
    assert!(anim_desc.effective_step_buttons());
    assert!(!anim_desc.effective_volume());
    assert!(!anim_desc.effective_audio_track());
    assert!(!anim_desc.effective_preview_popup());
    assert!(!anim_desc.effective_waveform());

    let mut anim_rt = AppRuntime::new(
        MediaControlsApp::new(anim_desc, 10.0),
        Vec2::new(800.0, 200.0),
    );
    let _anim_frame = anim_rt.frame(0.0);
    let anim_hits: Vec<u64> = anim_rt.router().regions().iter().map(|r| r.node).collect();
    for hidden_part in [
        MediaTransportPart::VolumeToggle,
        MediaTransportPart::VolumeSlider,
        MediaTransportPart::AudioTrack,
    ] {
        assert!(
            !anim_hits.contains(&media_transport_part_node(CONTROLS_KEY, hidden_part)),
            "AnimatedImage mode must hide {hidden_part:?}"
        );
    }
    for kept_part in [
        MediaTransportPart::PlayPause,
        MediaTransportPart::StepBackward,
        MediaTransportPart::StepForward,
        MediaTransportPart::ProgressBar,
        MediaTransportPart::PlaybackRate,
        MediaTransportPart::RepeatMode,
    ] {
        assert!(
            anim_hits.contains(&media_transport_part_node(CONTROLS_KEY, kept_part)),
            "AnimatedImage mode must keep {kept_part:?}"
        );
    }
}

#[test]
fn dynamic_aspect_ratio_preview_contain_layout_has_no_crop_or_letterbox() {
    let max_box = Vec2::new(160.0, 120.0);

    // 竖屏 9:16（1080x1920）
    let portrait = compute_contain_preview_size(Vec2::new(1080.0, 1920.0), max_box);
    assert!((portrait.y - 120.0).abs() < 1e-3);
    assert!((portrait.x - 67.5).abs() < 1e-3);
    assert!((portrait.x / portrait.y - 1080.0 / 1920.0).abs() < 1e-4);

    // 超宽 21:9（2520x1080）
    let ultrawide = compute_contain_preview_size(Vec2::new(2520.0, 1080.0), max_box);
    assert!((ultrawide.x - 160.0).abs() < 1e-3);
    assert!((ultrawide.y - (160.0 * 1080.0 / 2520.0)).abs() < 1e-2);
    assert!((ultrawide.x / ultrawide.y - 2520.0 / 1080.0).abs() < 1e-4);

    // 正方形 1:1（500x500）
    let square = compute_contain_preview_size(Vec2::new(500.0, 500.0), max_box);
    assert!((square.x - 120.0).abs() < 1e-3);
    assert!((square.y - 120.0).abs() < 1e-3);

    // 在无头进度条中验证动态尺寸（竖屏 9:16）确实影响发射出的预览浮窗，而非写死 16:9。
    let bar_rect = Rect::new(0.0, 0.0, 400.0, 24.0);
    let viewport = Rect::new(0.0, 0.0, 400.0, 240.0);
    let desc = MediaProgressBarDesc::new(bar_rect)
        .with_preview_size(max_box)
        .with_preview_source_size(Vec2::new(1080.0, 1920.0))
        .with_viewport_bounds(viewport);
    assert_eq!(desc.effective_preview_size(), portrait);

    let mut harness = HeadlessTestHarness::new(
        StandaloneProgressApp {
            desc: desc.clone(),
            duration: 100.0,
        },
        400,
        240,
    );
    let idle_prims = harness.step_frame(1.0 / 60.0).primitives;

    // 悬停到进度条左边缘附近（x = 12.0），触发预览浮窗发射与视口左边界夹紧。
    harness.runtime_mut().pointer_move(Vec2::new(12.0, 12.0));
    let hover_prims = harness.step_frame(1.0 / 60.0).primitives;
    assert!(
        hover_prims >= idle_prims + 2,
        "hovering MediaProgressBar must emit marker + preview popup ({hover_prims} vs {idle_prims})"
    );

    let hover_ratio = harness
        .runtime()
        .context()
        .media_progress_hover_ratio(PROGRESS_KEY)
        .expect("hover_ratio should be populated");
    assert!((0.0..0.05).contains(&hover_ratio));

    // 验证直接发射函数在竖屏 9:16 下的预览槽位图元尺寸与动态 Contain 尺寸一致。
    let mut direct_state = MediaProgressBarState::new(100.0);
    direct_state.update_hover(200.0, desc.track_rect(true));
    let preview_rect = direct_state
        .thumbnail_preview_rect(
            desc.track_rect(true),
            desc.effective_preview_size(),
            viewport,
        )
        .expect("preview rect");
    assert!((preview_rect.size.x - 67.5).abs() < 1e-3);
    assert!((preview_rect.size.y - 120.0).abs() < 1e-3);

    // 验证 AnimatedImage 模式下不发射视频抽帧预览浮窗。
    let anim_desc = MediaTransportControlsDesc::new(Rect::new(0.0, 0.0, 640.0, 88.0))
        .with_mode(MediaTransportMode::AnimatedImage)
        .with_preview_size(max_box)
        .with_preview_source_size(Vec2::new(1080.0, 1920.0));
    let mut anim_state = MediaTransportControlsState::new(20.0);
    anim_state
        .progress
        .update_hover(200.0, anim_desc.compute_layout().progress_bar);
    let anim_out =
        emit_media_transport_controls(1, &anim_desc, &anim_state, ControlState::default(), &[]);
    let mut anim_idle_state = MediaTransportControlsState::new(20.0);
    anim_idle_state.progress.clear_hover();
    let anim_idle_out = emit_media_transport_controls(
        1,
        &anim_desc,
        &anim_idle_state,
        ControlState::default(),
        &[],
    );
    assert_eq!(
        anim_out.primitives.len(),
        anim_idle_out.primitives.len() + 1
    );
}

#[test]
fn headless_widget_tree_hover_seek_click_routing_and_auto_hide_keep_alive() {
    let rect = Rect::new(0.0, 0.0, 640.0, MEDIA_TRANSPORT_FULL_HEIGHT);
    let desc = MediaTransportControlsDesc::new(rect).with_mode(MediaTransportMode::Video);
    let layout = desc.compute_layout();

    let mut harness =
        HeadlessTestHarness::new(MediaControlsApp::new(desc.clone(), 100.0), 800, 200);
    let _ = harness.step_frame(1.0 / 60.0);

    // 1. 悬停在进度条 75% 位置：触发 hover_ratio 信号与悬停保活。
    let p_track = MediaProgressBarDesc::new(layout.progress_bar).track_rect(true);
    let hover_x = p_track.origin.x + p_track.size.x * 0.75;
    let hover_y = layout.progress_bar.center().y;
    harness
        .runtime_mut()
        .pointer_move(Vec2::new(hover_x, hover_y));
    let _ = harness.step_frame(1.0 / 60.0);

    let ctx = harness.runtime().context();
    let hover_ratio = ctx
        .media_transport_hover_ratio(CONTROLS_KEY)
        .expect("hover_ratio should be set");
    assert!((hover_ratio - 0.75).abs() < 1e-2, "got {hover_ratio}");
    assert!(
        ctx.media_transport_state(CONTROLS_KEY)
            .expect("state")
            .should_keep_alive(&desc)
    );

    // 推进超过空闲延迟 500ms（1.0s）：由于悬停保活生效，auto_hide 应保持 Visible。
    harness.runtime_mut().tick(1.0);
    assert_eq!(
        harness.runtime().state().auto_hide.phase(),
        IdleAutoHidePhase::Visible
    );

    // 2. 点击进度条 25% 位置：验证 seek_ratio 与 Click 子部件路由。
    let click_x = p_track.origin.x + p_track.size.x * 0.25;
    harness.click(Vec2::new(click_x, hover_y));
    let _ = harness.step_frame(1.0 / 60.0);
    let seek_ratio = harness
        .runtime()
        .context()
        .media_transport_seek_ratio(CONTROLS_KEY)
        .expect("seek_ratio");
    assert!((seek_ratio - 0.25).abs() < 1e-2, "got {seek_ratio}");
    assert_eq!(
        harness.runtime().state().clicked_parts.first().copied(),
        Some(media_transport_part_node(
            CONTROLS_KEY,
            MediaTransportPart::ProgressBar
        ))
    );

    // 3. 拖拽进度条至 60%：验证拖拽提交。
    let drag_to_x = p_track.origin.x + p_track.size.x * 0.60;
    harness.drag(
        Vec2::new(click_x, hover_y),
        Vec2::new(drag_to_x, hover_y),
        4,
    );
    let _ = harness.step_frame(1.0 / 60.0);
    let dragged_seek = harness
        .runtime()
        .context()
        .media_transport_seek_ratio(CONTROLS_KEY)
        .expect("seek_ratio after drag");
    assert!((dragged_seek - 0.60).abs() < 1e-2, "got {dragged_seek}");

    // 4. 点击 PlayPause / StepForward / VolumeToggle / PlaybackRate / AudioTrack / RepeatMode / Fullscreen。
    harness.click(layout.play_pause.center());
    assert!(
        harness
            .runtime()
            .context()
            .media_transport_state(CONTROLS_KEY)
            .unwrap()
            .playing
    );

    harness.click(layout.step_forward.unwrap().center());
    let pos_after_step = harness
        .runtime()
        .context()
        .media_transport_state(CONTROLS_KEY)
        .unwrap()
        .progress
        .position_seconds();
    assert!((pos_after_step - 65.0).abs() < 0.5, "got {pos_after_step}");

    harness.click(layout.volume_toggle.unwrap().center());
    assert!(
        harness
            .runtime()
            .context()
            .media_transport_state(CONTROLS_KEY)
            .unwrap()
            .is_muted()
    );

    harness.click(layout.playback_rate.unwrap().center());
    assert!(
        (harness
            .runtime()
            .context()
            .media_transport_state(CONTROLS_KEY)
            .unwrap()
            .playback_rate()
            - 1.25)
            .abs()
            < 1e-3
    );

    harness.click(layout.audio_track.unwrap().center());
    assert_eq!(
        harness
            .runtime()
            .context()
            .media_transport_state(CONTROLS_KEY)
            .unwrap()
            .audio_track_index(),
        1
    );

    harness.click(layout.repeat_mode.unwrap().center());
    assert_eq!(
        harness
            .runtime()
            .context()
            .media_transport_state(CONTROLS_KEY)
            .unwrap()
            .repeat_mode,
        MediaRepeatMode::All
    );

    harness.click(layout.fullscreen.unwrap().center());
    assert!(
        harness
            .runtime()
            .context()
            .media_transport_state(CONTROLS_KEY)
            .unwrap()
            .fullscreen
    );

    // 5. 指针离开控制条区域后，悬停保活解除，tick 超过阈值后自动隐藏至 Hidden，且避让占位保留。
    harness.runtime_mut().pointer_move(Vec2::new(750.0, 180.0));
    let _ = harness.step_frame(1.0 / 60.0);
    assert!(
        !harness
            .runtime()
            .context()
            .media_transport_state(CONTROLS_KEY)
            .unwrap()
            .should_keep_alive(&desc)
    );

    harness.runtime_mut().tick(0.7);
    assert_eq!(
        harness.runtime().state().auto_hide.phase(),
        IdleAutoHidePhase::Hidden
    );

    // 验证避让边界元数据：即使处于 hidden=true，keeps_footprint_when_hidden 仍让同层可移动元素避让。
    let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, 800.0, 200.0));
    let mtc_avoid = desc.avoidance_item(CONTROLS_KEY, rect, true);
    let sibling = AvoidanceItem::movable(
        SIBLING_CHROME_KEY,
        AvoidanceLayerId::CHROME,
        50,
        Rect::new(20.0, 20.0, 120.0, 32.0),
    );
    let solution = LayeredAvoidanceSolver::solve(&cfg, &[mtc_avoid, sibling]);
    let solved_sibling = solution.get(SIBLING_CHROME_KEY).expect("sibling solved");
    assert!(
        !solved_sibling.resolved_rect.intersects(&rect),
        "sibling should avoid hidden media transport footprint: {:?}",
        solved_sibling.resolved_rect
    );
}
