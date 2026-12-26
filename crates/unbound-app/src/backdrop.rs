use std::time::Instant;

use unbound_asset::AssetId;
use unbound_backdrop::{
    BackdropGenerator, DEFAULT_BACKDROP_STRENGTH, MicaRequest, UvRect, WallpaperQuery,
    WallpaperStamp, WallpaperTexture, sanitize_backdrop_strength,
};
use unbound_math::Rect;
use unbound_widgets::ImageAssetResolver;

use crate::{AppEventSender, ViewBuilder};

pub mod controller;
pub use controller::{
    WindowBackdropController, fallback_reason_zh, material_name_zh, plan_summary_zh,
};

pub const MICA_READY_EVENT_ID: u64 = unbound_backdrop::MICA_READY_EVENT_ID;

#[must_use]
pub const fn is_mica_ready_event(id: u64) -> bool {
    id == MICA_READY_EVENT_ID
}

pub const MIN_BACKDROP_CROSSFADE_SECS: f32 = 0.15;

pub const SELF_DRAWN_OPACITY_SKIP_THRESHOLD: f32 = 0.001;

#[derive(Debug)]
pub struct MicaBackdrop {
    generator: BackdropGenerator,
    asset: Option<AssetId>,
    previous_asset: Option<AssetId>,
    crossfade_start: Option<Instant>,
    crossfade_duration_secs: f32,
    pending: Option<AssetId>,
    visible: bool,
    enabled: bool,
    strength: f32,
    uv: Rect,
    wallpaper_generation: u64,
    wallpaper_query: WallpaperQuery,
}

impl Default for MicaBackdrop {
    fn default() -> Self {
        Self {
            generator: BackdropGenerator::new(),
            asset: None,
            previous_asset: None,
            crossfade_start: None,
            crossfade_duration_secs: MIN_BACKDROP_CROSSFADE_SECS,
            pending: None,
            visible: false,
            enabled: true,
            strength: DEFAULT_BACKDROP_STRENGTH,
            uv: Rect::new(0.0, 0.0, 1.0, 1.0),
            wallpaper_generation: 0,
            wallpaper_query: WallpaperQuery::default(),
        }
    }
}

impl MicaBackdrop {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        self.visible = false;
        if enabled && self.asset.is_none() {
            self.generator = BackdropGenerator::new();
        }
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_strength(&mut self, strength: f32) {
        self.strength = sanitize_backdrop_strength(strength);
        if self.strength <= SELF_DRAWN_OPACITY_SKIP_THRESHOLD {
            self.visible = false;
        }
    }

    #[must_use]
    pub const fn strength(&self) -> f32 {
        self.strength
    }

    pub fn notify_wallpaper_invalidated(&mut self) {
        self.wallpaper_generation = self.wallpaper_generation.wrapping_add(1);
    }

    pub fn set_wallpaper_query(&mut self, query: WallpaperQuery) {
        if self.wallpaper_query != query {
            self.wallpaper_query = query;
            self.notify_wallpaper_invalidated();
        }
    }

    #[must_use]
    pub const fn wallpaper_generation(&self) -> u64 {
        self.wallpaper_generation
    }

    pub fn sync(
        &mut self,
        texture: Option<WallpaperTexture>,
        uv: UvRect,
        wake: Option<AppEventSender>,
    ) -> bool {
        if !self.enabled {
            return false;
        }
        if let Some(texture) = texture {
            let event_stamp = Some(WallpaperStamp {
                path_hash: self.wallpaper_generation,
                modified_secs: 0,
                modified_nanos: 0,
                len: 0,
            });
            self.generator.sync(
                MicaRequest::from_texture(&texture, event_stamp).with_query(self.wallpaper_query),
                move || {
                    if let Some(sender) = wake {
                        sender.send_custom(MICA_READY_EVENT_ID, "");
                    }
                },
            );
        }
        let next = Rect::new(uv.x, uv.y, uv.width, uv.height);
        let changed = next != self.uv;
        self.uv = next;
        changed
    }

    pub fn draw(&mut self, view: &mut ViewBuilder<'_>, key: u64) -> bool {
        if !self.enabled {
            self.visible = false;
            return false;
        }
        if let Some(image) = self.generator.take() {
            self.pending = Some(view.request_png(image.png));
        }

        let mut just_promoted = false;
        if let Some(pending) = self.pending {
            if view.assets.resolve(pending).is_some() {
                let transition_enabled = view
                    .ctx
                    .theme_transition
                    .effective_duration_for_policy(view.ctx.motion_policy)
                    > 0.0;
                if transition_enabled && self.asset.is_some() && self.asset != Some(pending) {
                    self.previous_asset = self.asset;
                    self.crossfade_start = Some(Instant::now());
                    self.crossfade_duration_secs = view
                        .ctx
                        .theme_transition_remaining_secs
                        .max(MIN_BACKDROP_CROSSFADE_SECS);
                } else {
                    self.previous_asset = None;
                    self.crossfade_start = None;
                }
                self.asset = Some(pending);
                self.pending = None;
                just_promoted = true;
            }
        }

        if self.strength <= SELF_DRAWN_OPACITY_SKIP_THRESHOLD {
            if let Some(start) = self.crossfade_start {
                let elapsed = if just_promoted {
                    0.0
                } else {
                    start.elapsed().as_secs_f32()
                };
                if self.sample_crossfade_alpha(elapsed).is_none() {
                    self.previous_asset = None;
                    self.crossfade_start = None;
                }
            }
            self.visible = false;
            return false;
        }

        if let (Some(prev), Some(start)) = (self.previous_asset, self.crossfade_start) {
            let elapsed = if just_promoted {
                0.0
            } else {
                start.elapsed().as_secs_f32()
            };
            if let Some(alpha) = self.sample_crossfade_alpha(elapsed) {
                let base_key = key ^ 0x517C_C1B7_2722_0A95;
                let base_ok = view.backdrop_image_sampled_with_opacity(
                    base_key,
                    prev,
                    Some(self.uv),
                    self.strength,
                );
                let top_ok = self.asset.is_some_and(|asset| {
                    view.backdrop_image_sampled_with_opacity(
                        key,
                        asset,
                        Some(self.uv),
                        alpha * self.strength,
                    )
                });
                self.visible = base_ok || top_ok;
                return self.visible;
            }
            self.previous_asset = None;
            self.crossfade_start = None;
        }

        self.visible = self.asset.is_some_and(|asset| {
            view.backdrop_image_sampled_with_opacity(key, asset, Some(self.uv), self.strength)
        });
        self.visible
    }

    pub fn has_ready_image_or_settle_empty(&mut self) -> bool {
        if self.generator.has_ready_image() {
            return true;
        }
        if self.generator.has_result() {
            let _ = self.generator.take();
        }
        false
    }

    #[must_use]
    pub fn visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub fn needs_frame(&self) -> bool {
        if !self.enabled || self.strength <= SELF_DRAWN_OPACITY_SKIP_THRESHOLD {
            return false;
        }
        if self.pending.is_some()
            || self.crossfade_start.is_some()
            || self.generator.is_pending()
            || self.generator.has_result()
        {
            return true;
        }
        self.asset.is_some() && !self.visible
    }

    #[must_use]
    pub fn asset(&self) -> Option<AssetId> {
        self.asset
    }

    #[must_use]
    pub fn previous_asset(&self) -> Option<AssetId> {
        self.previous_asset
    }

    #[must_use]
    pub fn sample_crossfade_alpha(&self, elapsed_secs: f32) -> Option<f32> {
        let dur = self
            .crossfade_duration_secs
            .max(MIN_BACKDROP_CROSSFADE_SECS);
        if elapsed_secs >= dur {
            None
        } else {
            let raw = (elapsed_secs / dur).clamp(0.0, 1.0);
            Some(unbound_theme::ease_out_cubic_bezier(raw))
        }
    }

    pub fn begin_crossfade_for_test(
        &mut self,
        previous: AssetId,
        next: AssetId,
        foreground_remaining_secs: f32,
    ) {
        self.previous_asset = Some(previous);
        self.asset = Some(next);
        self.crossfade_start = Some(Instant::now());
        self.crossfade_duration_secs = foreground_remaining_secs.max(MIN_BACKDROP_CROSSFADE_SECS);
    }

    pub fn step_crossfade_for_test(&mut self, elapsed_secs: f32) -> Option<f32> {
        self.crossfade_start?;
        match self.sample_crossfade_alpha(elapsed_secs) {
            Some(alpha) => Some(alpha),
            None => {
                self.previous_asset = None;
                self.crossfade_start = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_backdrop::MaterialKind;

    fn texture(material: MaterialKind) -> WallpaperTexture {
        WallpaperTexture {
            width: 1920,
            height: 1080,
            screen_width: 1920,
            screen_height: 1080,
            dpi_scale: 1.0,
            max_width: 640,
            sigma: 18.0,
            dark: false,
            material,
        }
    }

    #[test]
    fn mica_is_enabled_by_default() {
        let backdrop = MicaBackdrop::new();
        assert!(backdrop.is_enabled());
        assert!(!backdrop.visible());
    }

    #[test]
    fn disabling_hides_the_texture_but_keeps_it_for_a_flash_free_reenable() {
        let mut backdrop = MicaBackdrop::new();
        backdrop.asset = Some(AssetId(7));
        backdrop.visible = true;

        backdrop.set_enabled(false);
        assert!(!backdrop.is_enabled());
        assert!(!backdrop.visible());
        assert_eq!(
            backdrop.asset(),
            Some(AssetId(7)),
            "the previous texture must survive so re-enabling can draw it immediately"
        );

        backdrop.set_enabled(true);
        assert!(backdrop.is_enabled());
        assert_eq!(
            backdrop.asset(),
            Some(AssetId(7)),
            "re-enabling must not drop the texture that is about to be drawn again"
        );
    }

    #[test]
    fn a_window_move_only_updates_the_sample_rect() {
        let texture = texture(MaterialKind::Mica);
        let mut backdrop = MicaBackdrop::new();
        assert!(backdrop.sync(Some(texture), UvRect::new(0.25, 0.25, 0.5, 0.5), None));
        assert!(!backdrop.sync(Some(texture), UvRect::new(0.25, 0.25, 0.5, 0.5), None));
        assert!(
            backdrop.sync(None, UvRect::new(0.0, 0.0, 0.5, 0.5), None),
            "moving the window must invalidate the emitted overlay even if the texture is reused"
        );
    }

    #[test]
    fn switching_the_material_keeps_the_old_texture_until_the_new_one_is_ready() {
        let mut backdrop = MicaBackdrop::new();
        backdrop.asset = Some(AssetId(7));
        backdrop.visible = true;

        backdrop.sync(
            Some(texture(MaterialKind::Mica)),
            UvRect::new(0.0, 0.0, 1.0, 1.0),
            None,
        );
        backdrop.sync(
            Some(texture(MaterialKind::MicaAlt)),
            UvRect::new(0.0, 0.0, 1.0, 1.0),
            None,
        );

        assert_eq!(
            backdrop.asset(),
            Some(AssetId(7)),
            "the old texture must survive until the new generation is decoded"
        );
        assert!(
            backdrop.visible(),
            "the window must keep drawing the old texture instead of flashing the solid color"
        );
        assert!(
            backdrop.needs_frame(),
            "the backdrop must keep requesting frames while the new texture is pending"
        );
    }

    #[test]
    fn only_the_ready_event_id_is_recognized() {
        assert!(is_mica_ready_event(MICA_READY_EVENT_ID));
        assert!(!is_mica_ready_event(MICA_READY_EVENT_ID + 1));
    }

    #[test]
    fn self_drawn_crossfade_enforces_150ms_floor_and_releases_previous_asset() {
        let mut mica = MicaBackdrop::new();
        let old_id = AssetId(1);
        let new_id = AssetId(2);
        mica.begin_crossfade_for_test(old_id, new_id, 0.03);
        assert!(mica.needs_frame());
        assert_eq!(mica.previous_asset(), Some(old_id));
        assert_eq!(mica.asset(), Some(new_id));

        let mid = mica
            .step_crossfade_for_test(0.075)
            .expect("mid-crossfade should still be active");
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(mica.previous_asset(), Some(old_id));

        assert!(mica.step_crossfade_for_test(0.15).is_none());
        assert_eq!(mica.previous_asset(), None);
        assert_eq!(mica.asset(), Some(new_id));
    }

    #[test]
    fn event_driven_wallpaper_invalidation_advances_generation_without_polling() {
        let mut mica = MicaBackdrop::new();
        assert_eq!(mica.wallpaper_generation(), 0);

        mica.notify_wallpaper_invalidated();
        assert_eq!(mica.wallpaper_generation(), 1);

        let query = WallpaperQuery::for_window(101).with_monitor(202);
        mica.set_wallpaper_query(query);
        assert_eq!(mica.wallpaper_generation(), 2);

        mica.set_wallpaper_query(query);
        assert_eq!(mica.wallpaper_generation(), 2);
    }

    fn tiny_png() -> Vec<u8> {
        let mut buf = Vec::new();
        let mut encoder = png::Encoder::new(&mut buf, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer
            .write_image_data(&[255u8; 2 * 2 * 4])
            .expect("png data");
        drop(writer);
        buf
    }

    #[test]
    fn self_drawn_draw_scales_steady_and_crossfade_opacity_and_skips_at_zero() {
        use crate::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
        use unbound_math::Vec2;

        struct SelfDrawnApp {
            mica: MicaBackdrop,
            prev: Option<AssetId>,
            next: Option<AssetId>,
            last_visible: bool,
        }

        impl Application for SelfDrawnApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut (),
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &(), view: &mut ViewBuilder<'_>) {
                if self.prev.is_none() {
                    self.prev = Some(view.request_png(tiny_png()));
                    self.next = Some(view.request_png(tiny_png()));
                }
                self.last_visible = self.mica.draw(view, 0xABCD);
            }
        }

        let mut runtime = AppRuntime::new(
            SelfDrawnApp {
                mica: MicaBackdrop::new(),
                prev: None,
                next: None,
                last_visible: false,
            },
            Vec2::new(640.0, 480.0),
        );

        let _ = runtime.frame(0.0);
        let (prev_id, next_id) = (
            runtime.app.prev.expect("prev requested"),
            runtime.app.next.expect("next requested"),
        );
        for _ in 0..200 {
            let _ = runtime.frame(0.016);
            if runtime.asset_hub.resolve(prev_id).is_some()
                && runtime.asset_hub.resolve(next_id).is_some()
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(runtime.asset_hub.resolve(prev_id).is_some());
        assert!(runtime.asset_hub.resolve(next_id).is_some());

        runtime.app.mica.asset = Some(next_id);
        runtime.app.mica.set_strength(0.45);
        runtime.invalidate();
        let _ = runtime.frame(0.032);
        assert!(runtime.app.last_visible);
        assert_eq!(runtime.scene().primitives.len(), 1);
        assert!((runtime.scene().primitives[0].opacity() - 0.45).abs() < 0.01);

        runtime
            .app
            .mica
            .begin_crossfade_for_test(prev_id, next_id, 0.30);
        runtime.app.mica.set_strength(0.5);
        runtime.invalidate();
        let _ = runtime.frame(0.048);
        assert!(runtime.app.last_visible);
        assert_eq!(runtime.scene().primitives.len(), 2);
        let base_op = runtime.scene().primitives[0].opacity();
        let top_op = runtime.scene().primitives[1].opacity();
        assert!((base_op - 0.5).abs() < 0.01);
        assert!(top_op <= 0.5 + 0.01);

        runtime.app.mica.set_strength(0.001);
        assert!(!runtime.app.mica.needs_frame());
        runtime.invalidate();
        let _ = runtime.frame(0.064);
        assert!(!runtime.app.last_visible);
        assert!(!runtime.app.mica.visible());
        assert!(runtime.scene().primitives.is_empty());

        runtime.app.mica.set_strength(0.0);
        runtime.invalidate();
        let _ = runtime.frame(0.080);
        assert!(!runtime.app.last_visible);
        assert!(runtime.scene().primitives.is_empty());
    }
}
