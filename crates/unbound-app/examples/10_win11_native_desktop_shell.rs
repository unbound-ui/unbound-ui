use unbound_app::prelude::*;
use unbound_input::PointerButton;
use unbound_math::Vec2;

#[derive(Default)]
pub struct Win11ShellApp;

pub struct Win11ShellState {
    pub is_maximized: bool,
    pub dropped_files: usize,
}

impl Application for Win11ShellApp {
    type State = Win11ShellState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Win11ShellState {
            is_maximized: false,
            dropped_files: 0,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == TITLE_BAR_MAXIMIZE_ID => {
                state.is_maximized = !state.is_maximized;
                EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
            }
            AppEvent::FileDrop { paths, .. } => {
                state.dropped_files += paths.len();
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::InboundDragPayload {
                payload,
                dropped: true,
                ..
            } => {
                state.dropped_files += payload.files.len() + payload.virtual_files.len();
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.column(ui_key!("shell_root"), |col| {
            col.title_bar_with(
                TitleBarDesc::new("Unbound UI Desktop Shell").maximized(state.is_maximized),
            );

            col.divider(ui_key!("div_title"), DividerDesc::rule());

            col.add(ui_key!("banner"), WidgetCatalogId::Banner);

            col.card(ui_key!("main_card"), CardDesc::default(), |card| {
                card.badge(
                    ui_key!("drop_info"),
                    BadgeDesc::label(format!("Dropped Files: {}", state.dropped_files)),
                );

                card.add(ui_key!("file_drop"), WidgetCatalogId::FileDrop);

                card.add(ui_key!("watermark"), WidgetCatalogId::Watermark);
            });
        });
    }
}

pub fn run_headless_check() {
    let mut runtime = AppRuntime::new(Win11ShellApp, Vec2::new(800.0, 600.0));
    let initial_report = runtime.frame(0.0);
    assert!(initial_report.primitives > 0);
    assert!(!runtime.state().is_maximized);

    let btn_rect = runtime
        .widget_rect(TITLE_BAR_MAXIMIZE_ID)
        .expect("Maximize button mounted");
    let click_pos = btn_rect.center();
    runtime.pointer_move(click_pos);
    let _ = runtime.pointer_down(click_pos, PointerButton::Left);
    let _ = runtime.pointer_up(click_pos, PointerButton::Left);

    let _ = runtime.frame(1.0 / 60.0);
    assert!(
        runtime.state().is_maximized,
        "Should toggle maximized state"
    );
}

#[test]
fn test_10_win11_native_desktop_shell_headless() {
    run_headless_check();
}

fn main() -> Result<(), PlatformError> {
    if std::env::args().any(|arg| arg == "--headless-check") {
        run_headless_check();
        println!("10_win11_native_desktop_shell: headless check passed cleanly!");
        return Ok(());
    }

    let config = WindowConfig {
        title: "10_win11_native_desktop_shell - Unbound UI".to_string(),
        width: 900,
        height: 650,
        backdrop: Some(WindowBackdropMaterial::Mica),
        ..Default::default()
    };
    run_windowed_with_host(HostProfile::DesktopApp, Win11ShellApp, config)
}
