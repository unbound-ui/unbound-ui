use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use unbound_app::capability::CapabilityError;
use unbound_app::control_plane::{
    ControlPlaneGateway, GoldenBackdrop, ThemeVerifyBackdropMode, ThemeVerifyCapturedFrame,
    ThemeVerifyScope, ThemeVerifyVisualBackend, register_theme_verify_visual_capability,
};
use unbound_app::{AppRuntime, Application};
use unbound_theme::ThemeStore;

use crate::pixel::OffscreenPixelSource;

pub const ENV_L3_REQUIRED: &str = "UNBOUND_L3_REQUIRED";
pub const ENV_REQUIRE_VULKAN_VISUAL: &str = "UNBOUND_REQUIRE_VULKAN_VISUAL";

#[must_use]
pub fn parse_truthy_env(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[must_use]
pub fn is_vulkan_visual_required() -> bool {
    std::env::var(ENV_L3_REQUIRED)
        .map(|v| parse_truthy_env(&v))
        .unwrap_or(false)
        || std::env::var(ENV_REQUIRE_VULKAN_VISUAL)
            .map(|v| parse_truthy_env(&v))
            .unwrap_or(false)
}

enum WorkerCommand {
    SetForceInstant {
        enabled: bool,
        reply: mpsc::Sender<Result<(), String>>,
    },
    SetForceActiveAppearance {
        enabled: bool,
        reply: mpsc::Sender<Result<(), String>>,
    },
    CaptureFrame {
        backdrop: Option<GoldenBackdrop>,
        scope: ThemeVerifyScope,
        reply: mpsc::Sender<Result<ThemeVerifyCapturedFrame, String>>,
    },
    Shutdown,
}

pub struct OffscreenThemeVerifyBackend {
    tx: Mutex<Option<mpsc::Sender<WorkerCommand>>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
}

impl OffscreenThemeVerifyBackend {
    pub fn spawn<A, F>(
        width: u32,
        height: u32,
        scale: f32,
        build_runtime: F,
    ) -> Result<Self, String>
    where
        A: Application + 'static,
        F: FnOnce() -> AppRuntime<A> + Send + 'static,
    {
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        let handle = thread::Builder::new()
            .name("unbound-theme-verify-offscreen".to_owned())
            .spawn(move || {
                let mut source = match OffscreenPixelSource::new(width, height, scale) {
                    Ok(src) => src,
                    Err(err) => {
                        let _ = init_tx.send(Err(format!(
                            "failed to initialize offscreen Vulkan renderer: {err}"
                        )));
                        return;
                    }
                };
                let mut runtime = build_runtime();
                let _ = init_tx.send(Ok(()));

                let mut force_instant = false;
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        WorkerCommand::SetForceInstant { enabled, reply } => {
                            force_instant = enabled;
                            if enabled {
                                runtime.invalidate_paint();
                            }
                            let _ = reply.send(Ok(()));
                        }
                        WorkerCommand::SetForceActiveAppearance { enabled, reply } => {
                            let _ = runtime.set_force_active_appearance(enabled);
                            let _ = reply.send(Ok(()));
                        }
                        WorkerCommand::CaptureFrame {
                            backdrop,
                            scope: _scope,
                            reply,
                        } => {
                            if force_instant {
                                runtime.invalidate_paint();
                            }
                            let report = runtime.frame(1.0 / 60.0);
                            let ctx = runtime.context().clone();
                            let result = source
                                .sync(&ctx, &report.atlas_uploads)
                                .and_then(|()| {
                                    source.render_with_compare_diff_and_backdrop(
                                        runtime.scene(),
                                        runtime.compare_diff_params(),
                                        backdrop,
                                    )
                                })
                                .map_err(|err| format!("offscreen render failed: {err}"))
                                .and_then(|()| {
                                    let frame = source.capture().ok_or_else(|| {
                                        "offscreen pixel readback returned None".to_owned()
                                    })?;
                                    Ok(ThemeVerifyCapturedFrame {
                                        width: frame.width,
                                        height: frame.height,
                                        rgba8: frame.to_rgba8(),
                                    })
                                });
                            let _ = reply.send(result);
                        }
                        WorkerCommand::Shutdown => break,
                    }
                }
            })
            .map_err(|err| format!("failed to spawn offscreen verify worker: {err}"))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx: Mutex::new(Some(cmd_tx)),
                worker: Mutex::new(Some(handle)),
            }),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err("offscreen verify worker exited during initialization".to_owned())
            }
        }
    }

    pub fn spawn_or_skip<A, F>(
        width: u32,
        height: u32,
        scale: f32,
        build_runtime: F,
    ) -> Option<Self>
    where
        A: Application + 'static,
        F: FnOnce() -> AppRuntime<A> + Send + 'static,
    {
        match Self::spawn(width, height, scale, build_runtime) {
            Ok(backend) => Some(backend),
            Err(err) if is_vulkan_visual_required() => {
                panic!(
                    "{ENV_L3_REQUIRED}=1 or {ENV_REQUIRE_VULKAN_VISUAL}=1 is set, so OffscreenThemeVerifyBackend cannot skip silently: {err}"
                );
            }
            Err(_) => None,
        }
    }

    fn send_cmd<T>(
        &self,
        make: impl FnOnce(mpsc::Sender<Result<T, String>>) -> WorkerCommand,
    ) -> Result<T, String> {
        let tx = {
            let guard = self
                .tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard
                .clone()
                .ok_or_else(|| "offscreen verify backend has been shut down".to_owned())?
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        tx.send(make(reply_tx))
            .map_err(|_| "offscreen verify worker channel disconnected".to_owned())?;
        reply_rx
            .recv()
            .map_err(|_| "offscreen verify worker dropped reply".to_owned())?
    }
}

impl Drop for OffscreenThemeVerifyBackend {
    fn drop(&mut self) {
        if let Some(tx) = self
            .tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = tx.send(WorkerCommand::Shutdown);
        }
        if let Some(handle) = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = handle.join();
        }
    }
}

impl ThemeVerifyVisualBackend for OffscreenThemeVerifyBackend {
    fn backdrop_mode(&self) -> ThemeVerifyBackdropMode {
        ThemeVerifyBackdropMode::GoldenMatrix
    }

    fn set_force_instant(&self, enabled: bool) -> Result<(), String> {
        self.send_cmd(|reply| WorkerCommand::SetForceInstant { enabled, reply })
    }

    fn set_force_active_appearance(&self, enabled: bool) -> Result<(), String> {
        self.send_cmd(|reply| WorkerCommand::SetForceActiveAppearance { enabled, reply })
    }

    fn capture_frame(
        &self,
        backdrop: Option<GoldenBackdrop>,
        scope: ThemeVerifyScope,
    ) -> Result<ThemeVerifyCapturedFrame, String> {
        self.send_cmd(|reply| WorkerCommand::CaptureFrame {
            backdrop,
            scope,
            reply,
        })
    }
}

pub fn register_offscreen_theme_verify_visual(
    gateway: &ControlPlaneGateway,
    store: ThemeStore,
    backend: Arc<OffscreenThemeVerifyBackend>,
) -> Result<(), CapabilityError> {
    register_theme_verify_visual_capability(gateway, store, backend)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use unbound_app::capability::{CapabilityError, InvocationActor, InvocationContext};
    use unbound_app::control_plane::{
        CAPABILITY_THEME_VERIFY_VISUAL, ERR_CODE_THEME_VERIFY_L1_BLOCKED, JobManager, JobState,
        ThemeVerifyVisualService,
    };
    use unbound_app::{AppContext, AppEvent, AppRuntime, Application, EventOutcome, ViewBuilder};
    use unbound_math::Vec2;
    use unbound_theme::{SurfaceStyle, ThemeKind};

    use super::*;

    struct EmptyVerifyApp;

    impl Application for EmptyVerifyApp {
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

        fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
    }

    fn spawn_test_backend() -> Option<OffscreenThemeVerifyBackend> {
        OffscreenThemeVerifyBackend::spawn_or_skip(64, 64, 1.0, || {
            AppRuntime::new(EmptyVerifyApp, Vec2::new(64.0, 64.0))
        })
    }

    #[test]
    fn vulkan_visual_required_env_parsing() {
        assert!(parse_truthy_env("1"));
        assert!(parse_truthy_env("true"));
        assert!(parse_truthy_env("TRUE"));
        assert!(parse_truthy_env(" yes "));
        assert!(parse_truthy_env("On"));
        assert!(!parse_truthy_env("0"));
        assert!(!parse_truthy_env("false"));
        assert!(!parse_truthy_env(""));
        assert!(!parse_truthy_env("off"));
    }

    #[test]
    fn offscreen_theme_verify_backend_captures_golden_matrix_via_job_manager() {
        let Some(backend) = spawn_test_backend() else {
            return;
        };
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let service = ThemeVerifyVisualService::new(store, Arc::new(backend));
        let handler = service.async_handler();
        let jm = JobManager::with_defaults();
        let ctx = InvocationContext::new(InvocationActor::Agent, "req-offscreen-verify");
        let handle = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                handler(&ctx, Default::default(), cancel, progress)
            })
            .expect("submit offscreen verify job");
        let snap = jm
            .wait_for_completion(&handle.job_id, Duration::from_secs(10))
            .expect("wait offscreen verify job");
        assert_eq!(snap.state, JobState::Succeeded);
        let result = snap.result.expect("result");
        assert_eq!(result["l1_passed"], true);
        assert_eq!(result["backdrop_mode"], "golden_matrix");
        let frames = result["frames"].as_array().expect("frames array");
        assert_eq!(frames.len(), 3);
        assert_ne!(frames[0]["stats"]["sha256"], frames[1]["stats"]["sha256"]);
        assert_ne!(frames[1]["stats"]["sha256"], frames[2]["stats"]["sha256"]);
    }

    #[test]
    fn offscreen_theme_verify_backend_blocks_negative_contrast_and_opacity_deterministically() {
        let Some(backend) = spawn_test_backend() else {
            return;
        };
        let store = ThemeStore::safe_default(ThemeKind::Light);
        store
            .update_file(None, |file| {
                file.intents.surface_style = Some(SurfaceStyle::Acrylic);
                file.overlays.surface_opacity = Some(0.35);
                file.palette_overrides
                    .insert("TEXT_PRIMARY".to_owned(), [0.95, 0.95, 0.95, 1.0]);
            })
            .expect("apply negative contrast and opacity patch");
        assert!(store.validate_current().expect("validate").has_errors());

        let service = ThemeVerifyVisualService::new(store, Arc::new(backend));
        let handler = service.async_handler();
        let jm = JobManager::with_defaults();
        let ctx = InvocationContext::new(InvocationActor::Agent, "req-negative-l1-light");
        let handle = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                handler(&ctx, Default::default(), cancel, progress)
            })
            .expect("submit negative verify job");
        let snap = jm
            .wait_for_completion(&handle.job_id, Duration::from_secs(10))
            .expect("wait negative verify job");
        assert_eq!(snap.state, JobState::Failed);
        let err = snap.error.expect("expected l1 failure");
        match err {
            CapabilityError::InvalidInput { details, .. } => {
                let details = details.expect("structured error details");
                assert_eq!(details["code"], ERR_CODE_THEME_VERIFY_L1_BLOCKED);
            }
            other => panic!("expected InvalidInput with L1 block code, got {other:?}"),
        }
    }

    #[test]
    fn offscreen_theme_verify_backend_blocks_low_opacity_dark_surface_deterministically() {
        let Some(backend) = spawn_test_backend() else {
            return;
        };
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        store
            .update_file(None, |file| {
                file.intents.surface_style = Some(SurfaceStyle::Acrylic);
                file.overlays.surface_opacity = Some(0.20);
                file.palette_overrides
                    .insert("TEXT_PRIMARY".to_owned(), [0.05, 0.05, 0.05, 1.0]);
            })
            .expect("apply low opacity dark surface patch");
        assert!(store.validate_current().expect("validate").has_errors());

        let service = ThemeVerifyVisualService::new(store, Arc::new(backend));
        let handler = service.async_handler();
        let jm = JobManager::with_defaults();
        let ctx = InvocationContext::new(InvocationActor::Agent, "req-negative-l1-dark");
        let handle = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                handler(&ctx, Default::default(), cancel, progress)
            })
            .expect("submit negative dark verify job");
        let snap = jm
            .wait_for_completion(&handle.job_id, Duration::from_secs(10))
            .expect("wait negative dark verify job");
        assert_eq!(snap.state, JobState::Failed);
        let err = snap.error.expect("expected l1 failure");
        match err {
            CapabilityError::InvalidInput { details, .. } => {
                let details = details.expect("structured error details");
                assert_eq!(details["code"], ERR_CODE_THEME_VERIFY_L1_BLOCKED);
            }
            other => panic!("expected InvalidInput with L1 block code, got {other:?}"),
        }
    }

    #[test]
    fn offscreen_theme_verify_backend_captures_high_contrast_l2_solid_downgrade() {
        let Some(backend) = spawn_test_backend() else {
            return;
        };
        let store = ThemeStore::safe_default(ThemeKind::HighContrast);
        let service = ThemeVerifyVisualService::new(store, Arc::new(backend));
        let handler = service.async_handler();
        let jm = JobManager::with_defaults();
        let ctx = InvocationContext::new(InvocationActor::Agent, "req-hc-l2");
        let handle = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                handler(&ctx, Default::default(), cancel, progress)
            })
            .expect("submit high contrast verify job");
        let snap = jm
            .wait_for_completion(&handle.job_id, Duration::from_secs(10))
            .expect("wait high contrast verify job");
        assert_eq!(snap.state, JobState::Succeeded);
        let result = snap.result.expect("result");
        assert_eq!(result["l1_passed"], true);
        let frames = result["frames"].as_array().expect("frames array");
        assert_eq!(frames.len(), 3);
    }
}
