use std::ops::{Deref, DerefMut};

use accesskit::Role;
use showcase::pages::PageId;
use showcase::pages::backdrop::{MATERIAL_PART_BASE, SOURCE_PART_BASE};
use showcase::shell::GalleryApp;
use showcase::state::ThemeKind;
use showcase::target::{self, Target};
use unbound_app::{AppKey, AppRuntime, ImeUpdate, Modifiers as AppModifiers};
use unbound_backdrop::{BackdropSource, MaterialKind};
use unbound_headless::Harness;
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_platform::{Modifiers, PlatformKey};
use unbound_widgets::diff::SceneDiff;

const VIEWPORT: (f32, f32) = (1440.0, 900.0);

struct App {
    runtime: AppRuntime<GalleryApp>,
    viewport: (f32, f32),
}

impl Deref for App {
    type Target = GalleryApp;

    fn deref(&self) -> &GalleryApp {
        self.runtime.application()
    }
}

impl DerefMut for App {
    fn deref_mut(&mut self) -> &mut GalleryApp {
        self.runtime.application_mut()
    }
}

impl App {
    fn new() -> Self {
        Self {
            runtime: AppRuntime::new(GalleryApp::new(), Vec2::new(VIEWPORT.0, VIEWPORT.1)),
            viewport: VIEWPORT,
        }
    }

    fn paint(&mut self, dt: f32) {
        if let Some(node) = self.runtime.application_mut().take_focus_request() {
            self.runtime.focus_node(Some(node));
        }
        if self.runtime.application_mut().take_blur_request() {
            self.runtime.focus_node(None);
        }
        self.runtime.frame(dt);
    }

    fn resize(&mut self, viewport: (f32, f32)) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.runtime.resize(Vec2::new(viewport.0, viewport.1));
        }
    }

    fn rebuild(&mut self, viewport: (f32, f32)) {
        self.resize(viewport);
        self.runtime.invalidate();
        self.paint(1.0 / 60.0);
    }

    fn sync(&mut self, viewport: (f32, f32)) -> bool {
        self.resize(viewport);
        self.paint(1.0 / 60.0);
        !matches!(self.runtime.last_diff(), SceneDiff::Identical)
    }

    fn pointer_move(&mut self, pos: Vec2) {
        self.runtime.pointer_move(pos);
    }

    fn pointer_down(&mut self, pos: Vec2, _now: f64) {
        self.runtime.pointer_move(pos);
        self.runtime.advance(0.5);
        self.runtime.pointer_down(pos, PointerButton::Left);
    }

    fn pointer_up(&mut self, pos: Vec2, _now: f64) {
        self.runtime.pointer_up(pos, PointerButton::Left);
    }

    fn right_click(&mut self, pos: Vec2) {
        self.runtime.pointer_move(pos);
        self.runtime.advance(0.5);
        self.runtime.pointer_down(pos, PointerButton::Right);
        self.runtime.pointer_up(pos, PointerButton::Right);
    }

    fn key(&mut self, key: &PlatformKey, modifiers: Modifiers) {
        if let Some(key) = app_key(key) {
            self.runtime.key(key, true, app_modifiers(modifiers));
        }
    }

    fn repeat(&mut self, key: &PlatformKey, modifiers: Modifiers) {
        self.runtime.application_mut().key_repeat(key, modifiers);
    }

    fn pressed(&self) -> Option<u64> {
        self.runtime.context().pressed
    }

    fn hovered(&self) -> Option<u64> {
        self.runtime.context().hovered
    }

    fn cancel_interactions(&mut self) {
        self.runtime.application_mut().cancel_interactions();
        self.runtime.cancel_pointer();
    }
}

fn app_key(key: &PlatformKey) -> Option<AppKey> {
    Some(match key {
        PlatformKey::Named(name) => match name.as_str() {
            "Tab" => AppKey::Tab,
            "Escape" => AppKey::Escape,
            "Enter" => AppKey::Enter,
            "Space" => AppKey::Space,
            "Backspace" => AppKey::Backspace,
            "Delete" => AppKey::Delete,
            "ArrowLeft" => AppKey::Left,
            "ArrowRight" => AppKey::Right,
            "ArrowUp" => AppKey::Up,
            "ArrowDown" => AppKey::Down,
            "Home" => AppKey::Home,
            "End" => AppKey::End,
            _ => return None,
        },
        PlatformKey::Character(text) => {
            let mut chars = text.chars();
            let first = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            AppKey::Character(first)
        }
        PlatformKey::Other(_) => return None,
    })
}

fn app_modifiers(modifiers: Modifiers) -> AppModifiers {
    AppModifiers {
        shift: modifiers.shift,
        ctrl: modifiers.control,
        alt: modifiers.alt,
        meta: modifiers.meta,
    }
}

fn app() -> App {
    let mut app = App::new();
    app.state.theme = ThemeKind::Dark;
    app.rebuild(VIEWPORT);
    app
}

fn rect_of(app: &App, node: u64) -> unbound_math::Rect {
    app.regions
        .iter()
        .find(|region| region.node == node)
        .map(|region| region.bounds)
        .unwrap_or_else(|| panic!("no hit region for node {node:#x}"))
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.origin.x < b.max().x
        && b.origin.x < a.max().x
        && a.origin.y < b.max().y
        && b.origin.y < a.max().y
}

fn click_node(app: &mut App, node: u64) {
    let rect = rect_of(app, node);
    let point = rect.center();
    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    app.pointer_up(point, 0.1);
    app.rebuild(VIEWPORT);
}

fn search_with_text(text: &str) -> App {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    for ch in text.chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    app.rebuild(VIEWPORT);
    app
}

#[test]
fn every_page_passes_the_headless_sanitizers() {
    for page in PageId::ALL {
        let mut app = app();
        app.navigate(page);
        app.rebuild(VIEWPORT);
        let report = Harness::run(&app.frame());
        assert!(
            report.is_clean(),
            "{page:?} produced {} diagnostic(s): {:?}",
            report.diagnostics.len(),
            report.diagnostics
        );
    }
}

#[test]
fn the_hud_passes_contrast_in_both_themes() {
    for theme in [ThemeKind::Light, ThemeKind::Dark] {
        let mut app = App::new();
        app.state.theme = theme;
        app.state.show_hud = true;
        app.rebuild((1440.0, 900.0));
        let report = Harness::run(&app.frame());
        assert!(
            report.is_clean(),
            "{theme:?} HUD produced {} diagnostic(s): {}",
            report.diagnostics.len(),
            report.summary()
        );
    }
}

#[test]
fn layouts_stay_clean_across_themes_zooms_and_sizes() {
    for theme in [ThemeKind::Light, ThemeKind::Dark] {
        for zoom_step in 0..4u8 {
            for (width, height) in [
                (720.0, 450.0),
                (960.0, 600.0),
                (1280.0, 800.0),
                (1920.0, 1080.0),
            ] {
                let mut app = App::new();
                app.state.theme = theme;
                app.state.zoom_step = zoom_step as usize;
                app.rebuild((width, height));
                let report = Harness::run(&app.frame());
                assert!(
                    report.is_clean(),
                    "{theme:?} at {width}×{height} zoom {} produced {} diagnostic(s): {}",
                    app.state.zoom(),
                    report.diagnostics.len(),
                    report.summary()
                );
            }
        }
    }
}

#[test]
fn navigation_updates_the_breadcrumb_and_active_page() {
    let mut app = app();
    assert_eq!(app.state.active_page, PageId::Home);
    app.navigate(PageId::ListView);
    assert_eq!(app.state.active_page, PageId::ListView);
    assert_eq!(app.state.active_page.category().label(), "Collections");
    assert_eq!(app.state.content_scroll, 0.0);
}

#[test]
fn the_navigation_pane_collapses_and_expands() {
    let mut app = app();
    let expanded = app.layout.nav_width;
    assert!(app.nav_view.is_pane_open);
    assert!(app.nav_title_bar_sync().is_pane_open);
    click_node(&mut app, target::id(Target::NavToggle));
    assert!(!app.nav_view.is_pane_open);
    assert!(!app.nav_title_bar_sync().is_pane_open);
    for _ in 0..120 {
        app.tick(1.0 / 60.0);
    }
    app.rebuild(VIEWPORT);
    assert!(app.layout.nav_width < expanded);
    click_node(&mut app, target::id(Target::NavToggle));
    assert!(app.nav_view.is_pane_open);
    assert!(app.nav_title_bar_sync().is_pane_open);
}

#[test]
fn theme_and_zoom_switches_are_one_click() {
    let mut app = app();
    click_node(&mut app, target::id(Target::Theme(0)));
    assert_eq!(app.state.theme, ThemeKind::HighContrast);
    click_node(&mut app, target::id(Target::Theme(0)));
    assert_eq!(app.state.theme, ThemeKind::Light);
    click_node(&mut app, target::id(Target::ZoomMenu));
    assert!(app.state.zoom_dropdown_open);
    click_node(&mut app, target::id(Target::Zoom(2)));
    assert!(!app.state.zoom_dropdown_open);
    assert_eq!(app.state.zoom_step, 2);
    assert!((app.state.zoom() - 1.5).abs() < f32::EPSILON);
}

#[test]
fn ctrl_k_searches_the_catalogue_by_crate_and_tag() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    assert!(app.state.search.focused);
    for ch in "mtsdf".chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    let results = app.state.search_results();
    assert!(
        results.contains(&PageId::Typography),
        "expected Typography, got {results:?}"
    );
    app.key(
        &PlatformKey::Named("Enter".to_string()),
        Modifiers::default(),
    );
    assert_eq!(app.state.active_page, PageId::Typography);
    assert!(!app.state.search.focused);
}

#[test]
fn ime_composition_is_visible_and_commits_exactly_once() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    assert!(app.state.search.focused);

    app.runtime.ime(ImeUpdate {
        enabled: true,
        preedit: "nihao".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.search.text(), "nihao");

    app.runtime.ime(ImeUpdate {
        enabled: false,
        preedit: String::new(),
        cursor_range: None,
        commit: Some("hello".into()),
        cancelled: false,
    });
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.search.text(), "hello");
    assert_eq!(
        app.state.search.edit.preedit(),
        None,
        "a commit must clear the in-progress composition"
    );
}

#[test]
fn escape_cancels_only_the_active_composition() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    app.key(
        &PlatformKey::Character("a".to_string()),
        Modifiers::default(),
    );
    assert_eq!(app.state.search.text(), "a");

    app.runtime.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    assert_eq!(app.state.search.text(), "ani");

    app.key(
        &PlatformKey::Named("Escape".to_string()),
        Modifiers::default(),
    );
    assert_eq!(
        app.state.search.text(),
        "a",
        "escape must drop only the composition and keep committed text"
    );
    assert!(app.state.search.focused);
}

#[test]
fn consecutive_preedits_replace_each_other_without_accumulating() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    assert!(app.state.search.focused);

    for preedit in ["n", "ni", "nihao"] {
        app.runtime.ime(ImeUpdate {
            enabled: true,
            preedit: preedit.into(),
            cursor_range: None,
            commit: None,
            cancelled: false,
        });
    }
    app.rebuild(VIEWPORT);

    assert_eq!(app.state.search.text(), "nihao");
    assert!(
        app.state.search.edit.preedit().is_some(),
        "the composition must remain inline so its underline can be drawn"
    );
}

#[test]
fn losing_focus_discards_the_active_composition() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    app.runtime.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.search.text(), "ni");

    click_node(&mut app, target::id(Target::Theme(0)));

    assert_eq!(app.state.search.text(), "");
    assert_eq!(app.state.search.edit.preedit(), None);
}

#[test]
fn switching_pages_discards_the_active_composition() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    app.runtime.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.search.text(), "ni");

    app.state.navigate(PageId::Typography);
    app.rebuild(VIEWPORT);

    assert_eq!(app.state.search.text(), "");
    assert_eq!(app.state.search.edit.preedit(), None);
}

#[test]
fn clicking_an_editor_then_hovering_keeps_the_caret_and_selection() {
    let mut app = app();
    app.state.search.edit.set_text("hello world");
    app.state.search.edit.set_cursor(0, false);
    app.rebuild(VIEWPORT);

    let rect = rect_of(&app, target::id(Target::Search));
    let press = Vec2::new(rect.origin.x + 40.0, rect.center().y);
    app.pointer_move(press);
    app.pointer_down(press, 0.0);
    app.pointer_up(press, 0.1);
    app.rebuild(VIEWPORT);

    let text = app.state.search.text().to_string();
    let cursor = app.state.search.edit.cursor();
    let anchor = app.state.search.edit.anchor();
    assert!(!app.state.search.edit.has_selection());

    app.pointer_move(Vec2::new(rect.origin.x + rect.size.x - 12.0, press.y));

    assert_eq!(app.state.search.text(), text);
    assert_eq!(app.state.search.edit.cursor(), cursor);
    assert_eq!(app.state.search.edit.anchor(), anchor);
    assert!(
        !app.state.search.edit.has_selection(),
        "plain hover after a click must not form a selection"
    );
}

#[test]
fn hovering_during_a_composition_keeps_the_composition_alive() {
    let mut app = app();
    app.state.search.edit.set_text("hello");
    app.state.search.edit.set_cursor(0, false);
    app.rebuild(VIEWPORT);

    let rect = rect_of(&app, target::id(Target::Search));
    let press = Vec2::new(rect.origin.x + 20.0, rect.center().y);
    app.pointer_move(press);
    app.pointer_down(press, 0.0);
    app.pointer_up(press, 0.1);
    app.rebuild(VIEWPORT);

    app.runtime.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    assert!(app.state.search.edit.preedit().is_some());

    app.pointer_move(Vec2::new(rect.origin.x + rect.size.x - 12.0, press.y));

    assert!(
        app.state.search.edit.preedit().is_some(),
        "plain hover must not cancel an active IME composition"
    );
    assert_eq!(app.state.search.text(), "nihello");
}

#[test]
fn pressing_and_dragging_still_forms_a_selection() {
    let mut app = app();
    app.state.search.edit.set_text("hello world");
    app.state.search.edit.set_cursor(0, false);
    app.rebuild(VIEWPORT);

    let rect = rect_of(&app, target::id(Target::Search));
    let left = Vec2::new(rect.origin.x + 40.0, rect.center().y);
    let right = Vec2::new(rect.origin.x + rect.size.x - 12.0, rect.center().y);

    app.pointer_move(left);
    app.pointer_down(left, 0.0);
    app.pointer_move(right);
    assert!(
        app.state.search.edit.has_selection(),
        "holding the button and dragging must extend a selection"
    );
    app.pointer_up(right, 0.1);

    let frozen = app.state.search.edit.selection();
    assert!(frozen.is_some());
    app.pointer_move(left);
    assert_eq!(
        app.state.search.edit.selection(),
        frozen,
        "the selection must freeze once the button is released"
    );
}

#[test]
fn clicking_outside_collapses_the_selection() {
    let mut app = app();
    app.state.search.edit.set_text("hello world");
    app.state.search.edit.set_cursor(0, false);
    app.rebuild(VIEWPORT);

    let rect = rect_of(&app, target::id(Target::Search));
    let left = Vec2::new(rect.origin.x + 40.0, rect.center().y);
    let right = Vec2::new(rect.origin.x + rect.size.x - 12.0, rect.center().y);
    app.pointer_move(left);
    app.pointer_down(left, 0.0);
    app.pointer_move(right);
    app.pointer_up(right, 0.1);
    assert!(app.state.search.edit.has_selection());

    click_node(&mut app, target::id(Target::Theme(0)));
    assert!(
        !app.state.search.edit.has_selection(),
        "clicking outside the editor must collapse the selection"
    );
    app.pointer_move(right);
    assert!(!app.state.search.edit.has_selection());
}

#[test]
fn losing_the_window_focus_collapses_the_selection() {
    let mut app = app();
    app.state.search.edit.set_text("hello world");
    app.state.search.edit.set_cursor(0, false);
    app.rebuild(VIEWPORT);

    let rect = rect_of(&app, target::id(Target::Search));
    let left = Vec2::new(rect.origin.x + 40.0, rect.center().y);
    let right = Vec2::new(rect.origin.x + rect.size.x - 12.0, rect.center().y);
    app.pointer_move(left);
    app.pointer_down(left, 0.0);
    app.pointer_move(right);
    app.pointer_up(right, 0.1);
    assert!(app.state.search.edit.has_selection());

    app.cancel_interactions();
    assert!(
        !app.state.search.edit.has_selection(),
        "losing the window focus must collapse the selection"
    );
    app.pointer_move(left);
    assert!(!app.state.search.edit.has_selection());
}

#[test]
fn held_character_keys_keep_inserting_at_the_caret() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    app.key(
        &PlatformKey::Character("a".to_string()),
        Modifiers::default(),
    );
    app.key(
        &PlatformKey::Character("c".to_string()),
        Modifiers::default(),
    );
    app.key(
        &PlatformKey::Named("ArrowLeft".to_string()),
        Modifiers::default(),
    );
    for _ in 0..3 {
        app.repeat(
            &PlatformKey::Character("b".to_string()),
            Modifiers::default(),
        );
    }
    assert_eq!(app.state.search.text(), "abbbc");
    assert_eq!(app.state.search.edit.cursor(), 4);
    assert_eq!(app.state.search.edit.anchor(), 4);
}

#[test]
fn held_backspace_and_delete_keep_removing_text() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    for ch in "abcd".chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    for _ in 0..2 {
        app.repeat(
            &PlatformKey::Named("Backspace".to_string()),
            Modifiers::default(),
        );
    }
    assert_eq!(app.state.search.text(), "ab");

    app.key(
        &PlatformKey::Named("Home".to_string()),
        Modifiers::default(),
    );
    for _ in 0..2 {
        app.repeat(
            &PlatformKey::Named("Delete".to_string()),
            Modifiers::default(),
        );
    }
    assert_eq!(
        app.state.search.text(),
        "",
        "held Delete must remove forward"
    );
    assert_eq!(app.state.search.edit.cursor(), 0);
}

#[test]
fn held_ctrl_backspace_deletes_one_word_per_repeat() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    for ch in "hello world".chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    app.repeat(&PlatformKey::Named("Backspace".to_string()), ctrl);
    assert_eq!(app.state.search.text(), "hello ");
    app.repeat(&PlatformKey::Named("Backspace".to_string()), ctrl);
    assert_eq!(app.state.search.text(), "");
}

#[test]
fn held_arrows_and_home_end_keep_moving_the_caret() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    for ch in "abc".chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    app.repeat(
        &PlatformKey::Named("ArrowLeft".to_string()),
        Modifiers::default(),
    );
    app.repeat(
        &PlatformKey::Named("ArrowLeft".to_string()),
        Modifiers::default(),
    );
    assert_eq!(app.state.search.edit.cursor(), 1);
    assert_eq!(app.state.search.edit.anchor(), 1);

    app.repeat(
        &PlatformKey::Named("Home".to_string()),
        Modifiers::default(),
    );
    assert_eq!(app.state.search.edit.cursor(), 0);
    app.repeat(&PlatformKey::Named("End".to_string()), Modifiers::default());
    assert_eq!(app.state.search.edit.cursor(), 3);
}

#[test]
fn held_shift_left_keeps_extending_the_selection() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    for ch in "abc".chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    for _ in 0..2 {
        app.repeat(&PlatformKey::Named("ArrowLeft".to_string()), shift);
    }
    assert_eq!(app.state.search.edit.selected_text(), Some("bc"));
    assert_eq!(app.state.search.edit.anchor(), 3);
    assert_eq!(app.state.search.edit.cursor(), 1);
}

#[test]
fn held_ctrl_commands_do_not_run_again() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    for ch in "abc".chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };

    app.repeat(&PlatformKey::Character("a".to_string()), ctrl);
    assert_eq!(app.state.search.edit.selection(), None);
    app.key(&PlatformKey::Character("a".to_string()), ctrl);
    assert_eq!(app.state.search.edit.selected_text(), Some("abc"));

    app.repeat(&PlatformKey::Character("c".to_string()), ctrl);
    assert!(app.take_clipboard_request().is_none());
    app.repeat(&PlatformKey::Character("x".to_string()), ctrl);
    assert!(app.take_clipboard_request().is_none());
    assert_eq!(app.state.search.text(), "abc", "held Ctrl+X must not cut");
    app.repeat(&PlatformKey::Character("v".to_string()), ctrl);
    assert!(app.take_clipboard_request().is_none());
    app.repeat(&PlatformKey::Character("z".to_string()), ctrl);
    app.repeat(
        &PlatformKey::Character("z".to_string()),
        Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        },
    );
    app.repeat(&PlatformKey::Character("y".to_string()), ctrl);
    assert_eq!(
        app.state.search.text(),
        "abc",
        "held undo and redo must not alter the text"
    );
    assert_eq!(app.state.search.edit.selected_text(), Some("abc"));
}

#[test]
fn repeats_without_a_focused_editor_change_nothing() {
    let mut app = app();
    assert!(app.focused_editor().is_none());
    let before = (
        app.state.search.text().to_owned(),
        app.state.demo.text.text().to_owned(),
        app.state.fps_input.text().to_owned(),
    );

    app.repeat(
        &PlatformKey::Character("x".to_string()),
        Modifiers::default(),
    );
    app.repeat(
        &PlatformKey::Named("Backspace".to_string()),
        Modifiers::default(),
    );
    app.repeat(
        &PlatformKey::Named("ArrowLeft".to_string()),
        Modifiers::default(),
    );
    app.repeat(
        &PlatformKey::Character("a".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    assert_eq!(
        before,
        (
            app.state.search.text().to_owned(),
            app.state.demo.text.text().to_owned(),
            app.state.fps_input.text().to_owned(),
        ),
        "a repeat without focus must not edit any buffer"
    );
    assert!(app.take_clipboard_request().is_none());
}

#[test]
fn fps_input_accepts_only_digits_and_rejects_overflow() {
    let mut app = app();
    app.state.fps_input.edit.set_text("60");
    app.state.fps_input.focus();

    app.key(
        &PlatformKey::Character("a".to_string()),
        Modifiers::default(),
    );
    assert_eq!(app.state.fps_input.text(), "60");

    app.key(
        &PlatformKey::Character("7".to_string()),
        Modifiers::default(),
    );
    assert_eq!(app.state.fps_input.text(), "607");

    app.key(
        &PlatformKey::Character("8".to_string()),
        Modifiers::default(),
    );
    assert_eq!(
        app.state.fps_input.text(),
        "607",
        "the fps buffer is capped at three digits"
    );
}

#[test]
fn editor_menu_actions_respect_selection_and_clipboard_state() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    for ch in "abc".chars() {
        app.key(
            &PlatformKey::Character(ch.to_string()),
            Modifiers::default(),
        );
    }
    app.rebuild(VIEWPORT);
    let target = Target::Search;
    let anchor = rect_of(&app, target::id(target)).center();

    app.open_editor_menu(target, anchor, false);
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::EditorMenuItem(2)));
    assert!(app.take_clipboard_request().is_none());
    assert_eq!(app.state.search.text(), "abc");
    assert!(!app.editor_menu_open());

    app.runtime.context().clipboard_set("xyz");
    app.open_editor_menu(target, anchor, true);
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::EditorMenuItem(2)));
    assert!(app.take_clipboard_request().is_none());
    assert_eq!(app.state.search.text(), "abcxyz");
    assert!(!app.editor_menu_open());

    app.open_editor_menu(target, anchor, true);
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::EditorMenuItem(4)));
    assert_eq!(app.state.search.edit.selected_text(), Some("abcxyz"));

    app.open_editor_menu(target, anchor, true);
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::EditorMenuItem(1)));
    assert!(app.take_clipboard_request().is_none());
    assert_eq!(clipboard_text(&app).as_deref(), Some("abcxyz"));
}

#[test]
fn right_clicking_an_editor_moves_the_caret_without_selecting_a_word() {
    let mut app = search_with_text("abc def");
    app.key(
        &PlatformKey::Named("Home".to_string()),
        Modifiers::default(),
    );
    let rect = rect_of(&app, target::id(Target::Search));
    app.right_click(rect.center());
    app.rebuild(VIEWPORT);

    assert!(
        app.editor_menu_open(),
        "the right click must open the context menu"
    );
    assert_eq!(
        app.state.search.edit.selection(),
        None,
        "opening the menu must never select a word"
    );
    assert!(
        app.state.search.edit.cursor() > 0,
        "the caret must move to the click position"
    );
}

#[test]
fn right_click_keeps_a_selection_inside_it_and_collapses_it_outside() {
    let mut app = search_with_text("abc def");
    app.state.search.edit.set_cursor(0, false);
    app.state.search.edit.set_cursor(3, true);
    assert_eq!(app.state.search.edit.selected_text(), Some("abc"));

    let rect = rect_of(&app, target::id(Target::Search));
    let inside = Vec2::new(rect.origin.x + 36.0 + 1.0, rect.center().y);
    app.open_editor_menu(Target::Search, inside, false);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.search.edit.selected_text(),
        Some("abc"),
        "a right click inside the selection must keep it"
    );

    let outside = Vec2::new(rect.max().x - 1.0, rect.center().y);
    app.open_editor_menu(Target::Search, outside, false);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.search.edit.selection(),
        None,
        "a right click outside the selection must collapse it"
    );
    assert_eq!(
        app.state.search.edit.cursor(),
        "abc def".len(),
        "the caret must land on the clicked position"
    );
}

fn clipboard_text(app: &App) -> Option<String> {
    app.runtime.context().clipboard_get()
}

fn select_all(app: &mut App) {
    app.key(
        &PlatformKey::Character("a".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
}

#[test]
fn context_menu_copy_writes_the_selection_through_the_runtime() {
    let mut app = search_with_text("abc def");
    select_all(&mut app);
    let rect = rect_of(&app, target::id(Target::Search));
    let inside = Vec2::new(rect.origin.x + 40.0, rect.center().y);
    app.right_click(inside);
    app.rebuild(VIEWPORT);

    assert!(app.editor_menu_open(), "the right click must open the menu");
    assert_eq!(
        app.state.search.edit.selected_text(),
        Some("abc def"),
        "a right click inside the selection must keep it"
    );

    click_node(&mut app, target::id(Target::EditorMenuItem(1)));

    assert_eq!(clipboard_text(&app).as_deref(), Some("abc def"));
    assert!(!app.editor_menu_open());
}

#[test]
fn context_menu_cut_writes_the_clipboard_and_removes_the_selection() {
    let mut app = search_with_text("abc def");
    select_all(&mut app);
    let rect = rect_of(&app, target::id(Target::Search));
    let inside = Vec2::new(rect.origin.x + 40.0, rect.center().y);
    app.right_click(inside);
    app.rebuild(VIEWPORT);

    click_node(&mut app, target::id(Target::EditorMenuItem(0)));

    assert_eq!(app.state.search.text(), "");
    assert_eq!(clipboard_text(&app).as_deref(), Some("abc def"));
}

#[test]
fn context_menu_paste_inserts_the_clipboard_through_the_runtime() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    app.runtime.context().clipboard_set("xyz");
    let rect = rect_of(&app, target::id(Target::Search));
    app.right_click(rect.center());
    app.rebuild(VIEWPORT);

    click_node(&mut app, target::id(Target::EditorMenuItem(2)));

    assert_eq!(app.state.search.text(), "xyz");
}

#[test]
fn disabled_context_menu_items_do_nothing_through_the_runtime() {
    let mut app = search_with_text("abc");
    let rect = rect_of(&app, target::id(Target::Search));

    app.right_click(rect.center());
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::EditorMenuItem(1)));
    assert_eq!(clipboard_text(&app), None);
    assert_eq!(app.state.search.text(), "abc");

    app.right_click(rect.center());
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::EditorMenuItem(0)));
    assert_eq!(clipboard_text(&app), None);
    assert_eq!(app.state.search.text(), "abc");

    app.right_click(rect.center());
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::EditorMenuItem(2)));
    assert_eq!(app.state.search.text(), "abc");
}

#[test]
fn context_menu_select_all_on_empty_text_does_nothing() {
    let mut app = app();
    app.key(
        &PlatformKey::Character("k".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    let rect = rect_of(&app, target::id(Target::Search));
    app.right_click(rect.center());
    app.rebuild(VIEWPORT);

    click_node(&mut app, target::id(Target::EditorMenuItem(4)));

    assert_eq!(app.state.search.edit.selection(), None);
}

#[test]
fn right_press_never_starts_a_selection_drag() {
    let mut app = search_with_text("abc def");
    let rect = rect_of(&app, target::id(Target::Search));
    let start = Vec2::new(rect.origin.x + 40.0, rect.center().y);
    let end = Vec2::new(rect.max().x - 10.0, rect.center().y);

    app.runtime.pointer_move(start);
    app.runtime.pointer_down(start, PointerButton::Right);
    app.runtime.pointer_move(end);

    assert_eq!(
        app.state.search.edit.selection(),
        None,
        "holding the right button must not extend a selection"
    );

    app.runtime.pointer_up(end, PointerButton::Right);
}

#[test]
fn context_menu_select_all_works_with_the_mouse() {
    let mut app = search_with_text("abc");
    let anchor = rect_of(&app, target::id(Target::Search)).center();
    app.open_editor_menu(Target::Search, anchor, false);
    app.rebuild(VIEWPORT);

    click_node(&mut app, target::id(Target::EditorMenuItem(4)));

    assert_eq!(app.state.search.edit.selected_text(), Some("abc"));
    assert!(!app.editor_menu_open());
}

#[test]
fn context_menu_select_all_works_with_enter() {
    let mut app = search_with_text("abc");
    let anchor = rect_of(&app, target::id(Target::Search)).center();
    app.open_editor_menu(Target::Search, anchor, false);
    app.rebuild(VIEWPORT);

    app.key(
        &PlatformKey::Named("ArrowDown".to_string()),
        Modifiers::default(),
    );
    app.key(
        &PlatformKey::Named("Enter".to_string()),
        Modifiers::default(),
    );

    assert_eq!(app.state.search.edit.selected_text(), Some("abc"));
    assert!(!app.editor_menu_open());
}

#[test]
fn escape_outside_click_and_scroll_close_the_context_menu() {
    let mut app = search_with_text("abc");
    let anchor = rect_of(&app, target::id(Target::Search)).center();

    app.open_editor_menu(Target::Search, anchor, false);
    app.rebuild(VIEWPORT);
    assert!(app.editor_menu_open());
    app.key(
        &PlatformKey::Named("Escape".to_string()),
        Modifiers::default(),
    );
    assert!(!app.editor_menu_open(), "escape must close the menu");

    app.open_editor_menu(Target::Search, anchor, false);
    app.rebuild(VIEWPORT);
    let outside = rect_of(&app, target::id(Target::Theme(0))).center();
    app.pointer_move(outside);
    app.pointer_down(outside, 0.0);
    app.pointer_up(outside, 0.1);
    app.rebuild(VIEWPORT);
    assert!(
        !app.editor_menu_open(),
        "clicking outside must close the menu"
    );

    app.open_editor_menu(Target::Search, anchor, false);
    app.rebuild(VIEWPORT);
    app.runtime.wheel(anchor, Vec2::new(0.0, -1.0));
    app.rebuild(VIEWPORT);
    assert!(!app.editor_menu_open(), "scrolling must close the menu");
}

#[test]
fn code_panels_change_the_page_extent() {
    let mut app = app();
    app.navigate(PageId::Elevation);
    app.rebuild(VIEWPORT);
    let closed_h = app.page_layout().expect("page layout").content_height;
    let closed_nodes = app.frame().nodes.len();
    app.state.toggle_code(PageId::Elevation, 0);
    app.rebuild(VIEWPORT);
    let open_h = app.page_layout().expect("page layout").content_height;
    assert!(
        open_h > closed_h,
        "expanded code should increase page extent ({open_h} > {closed_h})"
    );
    app.state.toggle_code(PageId::Elevation, 0);
    app.rebuild(VIEWPORT);
    assert_eq!(app.frame().nodes.len(), closed_nodes);
}

#[test]
fn knobs_are_live_and_route_through_the_reducer() {
    let mut app = app();
    app.navigate(PageId::Elevation);
    app.rebuild(VIEWPORT);
    let before = app.state.knob(
        PageId::Elevation,
        0,
        0,
        &PageId::Elevation.examples()[0].knobs[0],
    );
    let node = target::id(Target::Knob(PageId::Elevation.index() as u8, 0, 0));
    let zone = app
        .ranges
        .iter()
        .find(|zone| zone.node == node)
        .copied()
        .expect("radius slider should expose a range");
    let point = Vec2::new(
        zone.rect.origin.x + zone.rect.size.x * 0.85,
        zone.rect.center().y,
    );
    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    app.pointer_up(point, 0.1);
    let after = app.state.knob(
        PageId::Elevation,
        0,
        0,
        &PageId::Elevation.examples()[0].knobs[0],
    );
    assert_ne!(before, after, "dragging the radius slider should update it");
}

#[test]
fn pointer_hits_navigation_rows_without_a_window() {
    let mut app = app();
    app.nav_view
        .expanded_item_ids
        .push(target::id(Target::NavLabGroup(0)));
    app.rebuild(VIEWPORT);
    let node = target::id(Target::NavPage(PageId::Colors.index() as u8));
    let point = rect_of(&app, node).center();
    app.pointer_down(point, 0.0);
    app.pointer_up(point, 0.1);
    assert_eq!(app.state.active_page, PageId::Colors);
}

#[test]
fn clicking_a_button_bumps_scene_generation_immediately() {
    let mut app = app();
    let before = app.generation();
    let node = target::id(Target::Hud);
    let rect = rect_of(&app, node);
    let point = rect.center();

    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    app.pointer_up(point, 0.1);

    assert!(app.state.show_hud, "the click must toggle the HUD");
    assert!(
        app.sync(VIEWPORT),
        "the click must be visible to the renderer"
    );
    assert!(
        app.generation() > before,
        "the scene generation must advance so the frame is re-uploaded"
    );
}

#[test]
fn switching_the_theme_uploads_no_primitives() {
    let mut app = app();
    assert_eq!(app.state.theme, ThemeKind::Dark);

    let before_pure = app.generation();
    for next in [ThemeKind::Light, ThemeKind::HighContrast, ThemeKind::Dark] {
        app.state.theme = next;
        app.state.bump();
        app.rebuild(VIEWPORT);
        assert_eq!(
            app.generation(),
            before_pure,
            "pure LUT theme switch to {next:?} must not re-upload any primitive"
        );
    }

    let before_primitives = app.scene.primitives.len();
    let node = target::id(Target::Theme(0));
    let point = rect_of(&app, node).center();

    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    app.pointer_up(point, 0.1);
    app.rebuild(VIEWPORT);

    assert_eq!(app.state.theme, ThemeKind::HighContrast);
    assert_eq!(
        app.scene.primitives.len(),
        before_primitives,
        "32px four-state theme toggle must preserve primitive count across icon swaps"
    );
    assert!(
        app.dirty_ranges().is_empty() || app.state.demo.upload_bytes < 1024,
        "a theme switch may only repaint the slots that changed"
    );
}

#[test]
fn dragging_off_a_shell_control_cancels_activation() {
    let mut app = app();
    let node = target::id(Target::Theme(0));
    let rect = rect_of(&app, node);
    let point = rect.center();

    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    let away = Vec2::new(point.x + 400.0, point.y + 300.0);
    app.pointer_move(away);
    app.pointer_up(away, 0.1);

    assert_eq!(
        app.state.theme,
        ThemeKind::Dark,
        "a drag off the control must not activate it"
    );
}

#[test]
fn a_press_alone_does_not_activate_a_discrete_control() {
    let mut app = app();
    let node = target::id(Target::Theme(0));
    let rect = rect_of(&app, node);
    let point = rect.center();

    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    assert_eq!(
        app.state.theme,
        ThemeKind::Dark,
        "the press must not commit the toggle"
    );
    app.pointer_up(point, 0.1);
    assert_eq!(app.state.theme, ThemeKind::HighContrast);
}

#[test]
fn a_navigation_click_fires_exactly_once() {
    let mut app = app();
    app.nav_view
        .expanded_item_ids
        .push(target::id(Target::NavLabGroup(0)));
    app.rebuild(VIEWPORT);
    let node = target::id(Target::NavPage(PageId::Colors.index() as u8));
    let rect = rect_of(&app, node);
    let point = rect.center();

    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    assert_eq!(app.state.active_page, PageId::Home);
    app.pointer_up(point, 0.1);
    assert_eq!(app.state.active_page, PageId::Colors);
}

#[test]
fn a_resize_recomputes_the_layout() {
    let mut app = app();
    let before = app.generation();

    assert!(
        app.sync((960.0, 600.0)),
        "a viewport change must be visible to the renderer"
    );
    assert!(
        app.generation() > before,
        "the rebuilt scene must advance the upload generation"
    );

    let node = target::id(Target::Theme(0));
    let resized = rect_of(&app, node);
    assert!(
        resized.size.x > 0.0 && resized.size.y > 0.0,
        "the rebuilt layout must have a hit region"
    );
}

#[test]
fn every_size_of_a_drag_is_laid_out() {
    let mut app = app();
    let mut previous = app.generation();
    for width in [1400.0, 1300.0, 1200.0, 1100.0, 1000.0] {
        assert!(
            app.sync((width, 900.0)),
            "the resize to {width} must be visible to the renderer"
        );
        assert!(
            app.generation() > previous,
            "every size of the drag must rebuild the scene"
        );
        previous = app.generation();
        let report = Harness::run(&app.frame());
        assert!(
            report.is_clean(),
            "the layout at {width} produced {} diagnostic(s): {}",
            report.diagnostics.len(),
            report.summary()
        );
    }
}

#[test]
fn losing_the_focus_cancels_the_pointer_capture() {
    let mut app = app();
    let node = target::id(Target::Theme(0));
    let rect = rect_of(&app, node);
    let point = rect.center();

    app.pointer_move(point);
    app.pointer_down(point, 0.0);
    assert!(app.pressed().is_some());

    app.cancel_interactions();
    assert!(app.pressed().is_none(), "the capture must be released");
    app.pointer_up(point, 0.1);
    assert_eq!(
        app.state.theme,
        ThemeKind::Dark,
        "a cancelled press must not activate the control"
    );
}

#[test]
fn a_wide_card_keeps_its_options_panel_beside_the_stage() {
    let mut app = app();
    app.navigate(PageId::Buttons);
    app.rebuild(VIEWPORT);
    let card = &app.page_layout().expect("page layout").cards[0];
    assert!(
        card.knobs.origin.y <= card.stage.max().y,
        "the options panel should start beside the stage: {:?}",
        card.knobs
    );
    assert!(
        card.knobs.origin.x >= card.stage.max().x - 1.0,
        "the options panel should not overlap the stage"
    );
}

#[test]
fn a_narrow_card_folds_its_options_panel_below_the_stage() {
    let mut app = app();
    app.navigate(PageId::Buttons);
    app.rebuild((560.0, 900.0));
    let card = &app.page_layout().expect("page layout").cards[0];
    assert!(
        card.knobs.origin.y > card.stage.max().y,
        "the options panel should fold below the stage: {:?}",
        card.knobs
    );
    assert!(
        card.knobs.size.x <= card.stage.size.x + 1.0,
        "the folded panel should not be wider than the stage"
    );
}

#[test]
fn the_options_panel_folds_while_the_window_is_resized() {
    let mut app = app();
    app.navigate(PageId::Buttons);
    let mut folded = Vec::new();
    for width in [1440.0, 1200.0, 1000.0, 800.0, 580.0, 500.0, 1440.0] {
        app.rebuild((width, 900.0));
        let card = &app.page_layout().expect("page layout").cards[0];
        folded.push(card.knobs.origin.y > card.stage.max().y);
        let report = Harness::run(&app.frame());
        assert!(
            report.is_clean(),
            "the layout at {width} produced {} diagnostic(s): {}",
            report.diagnostics.len(),
            report.summary()
        );
    }
    assert_eq!(
        folded,
        vec![false, false, false, false, true, true, false],
        "the panel must fold once the card is too narrow and unfold again"
    );
}

#[test]
fn every_card_is_a_relayout_boundary() {
    let mut app = app();
    app.navigate(PageId::Buttons);
    app.rebuild(VIEWPORT);
    let cards = app.page_layout().expect("page layout").cards.len();
    assert!(cards > 0, "the page should have cards");
    assert_eq!(
        app.relayout_boundary_count(),
        cards,
        "every card must be a relayout boundary"
    );
}

#[test]
fn a_hover_repaints_without_relaying_out() {
    let mut app = app();
    let node = target::id(Target::NavPage(PageId::Components.index() as u8));
    let point = rect_of(&app, node).center();
    app.pointer_move(point);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.layout_stats().nodes_visited,
        0,
        "a hover must not visit a single layout node"
    );
    assert!(
        !app.dirty_ranges().is_empty(),
        "a hover must still repaint, so it must name the slices it changed"
    );
}

#[test]
fn a_hover_uploads_a_handful_of_bytes() {
    let mut app = app();
    let node = target::id(Target::NavPage(PageId::Components.index() as u8));
    let point = rect_of(&app, node).center();
    app.pointer_move(point);
    app.rebuild(VIEWPORT);
    let stride = core::mem::size_of::<unbound_gpu::data::GpuPrimitiveInstance>() as u32;
    let bytes: u32 = app
        .dirty_ranges()
        .iter()
        .map(|(start, end)| (end - start) * stride)
        .sum();
    assert!(
        bytes < 1024,
        "a hover over one control must stay under 1 KiB, got {bytes} B in {:?}",
        app.dirty_ranges()
    );
}

#[test]
fn a_paint_only_change_keeps_the_upload_generation() {
    let mut app = app();
    let generation = app.generation();
    let node = target::id(Target::NavPage(PageId::Components.index() as u8));
    let point = rect_of(&app, node).center();
    app.pointer_move(point);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.generation(),
        generation,
        "a paint-only frame patches the pool; it does not replace it"
    );
}

#[test]
fn a_navigation_bumps_the_upload_generation() {
    let mut app = app();
    let generation = app.generation();
    app.navigate(PageId::Sliders);
    app.rebuild(VIEWPORT);
    assert_ne!(
        app.generation(),
        generation,
        "a new page is a new scene and must be uploaded in full"
    );
    assert!(
        app.dirty_ranges().is_empty(),
        "a full upload must not carry stale patch ranges"
    );
}

#[test]
fn hovering_a_control_never_relays_out_the_page() {
    for page in PageId::ALL {
        let mut app = app();
        app.navigate(page);
        app.pointer_move(Vec2::new(2.0, 898.0));
        app.rebuild(VIEWPORT);
        let targets: Vec<u64> = app.regions.iter().map(|region| region.node).collect();
        for node in targets {
            let point = rect_of(&app, node).center();
            app.pointer_move(point);
            app.rebuild(VIEWPORT);
            assert_eq!(
                app.layout_stats().nodes_visited,
                0,
                "{page:?} re-laid the page out for a hover on {node:#x}"
            );
        }
    }
}

#[test]
fn the_window_buttons_are_flush_and_equal() {
    let mut app = App::new();
    app.rebuild((1440.0, 900.0));
    let close = app.layout.window_close;
    let maximize = app.layout.window_maximize;
    let minimize = app.layout.window_minimize;

    assert_eq!(close.max().x, 1440.0, "close must reach the right edge");
    for (name, rect) in [
        ("close", close),
        ("maximize", maximize),
        ("minimize", minimize),
    ] {
        assert_eq!(rect.size.x, 46.0, "{name} must keep its 46 px width");
        assert_eq!(rect.origin.y, 0.0, "{name} must start at the top");
    }
    assert_eq!(maximize.max().x, close.origin.x);
    assert_eq!(minimize.max().x, maximize.origin.x);
    let centre = |rect: unbound_math::Rect| rect.center().y;
    assert!((centre(close) - centre(maximize)).abs() < 0.01);
    assert!((centre(close) - centre(minimize)).abs() < 0.01);
}

#[test]
fn an_identical_rebuild_keeps_the_pending_patch() {
    let mut app = app();
    app.navigate(PageId::Home);
    app.pointer_move(Vec2::new(2.0, 898.0));
    app.rebuild(VIEWPORT);
    app.mark_uploaded();

    let node = app
        .regions
        .iter()
        .map(|region| region.node)
        .find(|node| !target::is_demo(*node))
        .expect("the page should have chrome to hover");
    app.pointer_move(rect_of(&app, node).center());
    app.rebuild(VIEWPORT);
    let pending = app.dirty_ranges().to_vec();
    assert!(!pending.is_empty(), "the hover must produce a patch");

    app.rebuild(VIEWPORT);
    assert_eq!(
        app.dirty_ranges(),
        pending.as_slice(),
        "a rebuild with no changes must keep the pending patch for the host"
    );

    app.mark_uploaded();
    assert!(
        app.dirty_ranges().is_empty(),
        "an upload must clear the pending patch"
    );
}

#[test]
fn a_hover_patches_the_pool_instead_of_reuploading_it() {
    let mut app = app();
    app.navigate(PageId::Home);
    app.pointer_move(Vec2::new(2.0, 898.0));
    app.rebuild(VIEWPORT);
    let targets: Vec<u64> = app
        .regions
        .iter()
        .map(|region| region.node)
        .filter(|node| !target::is_demo(*node))
        .collect();
    assert!(!targets.is_empty(), "the page should have chrome to hover");
    let stride = core::mem::size_of::<unbound_gpu::data::GpuPrimitiveInstance>() as u32;
    for node in targets {
        app.pointer_move(Vec2::new(2.0, 898.0));
        app.rebuild(VIEWPORT);
        app.mark_uploaded();
        let generation = app.generation();
        let point = rect_of(&app, node).center();
        app.pointer_move(point);
        app.rebuild(VIEWPORT);
        assert_eq!(
            app.generation(),
            generation,
            "hovering {node:#x} swapped the whole scene instead of patching it"
        );
        let bytes: u32 = app
            .dirty_ranges()
            .iter()
            .map(|(start, end)| (end - start) * stride)
            .sum();
        assert!(
            bytes < 1024,
            "hovering {node:#x} uploaded {bytes} B, over the 1 KiB patch budget"
        );
    }
}

#[test]
fn a_hover_patch_stays_inside_the_hovered_control() {
    let mut app = app();
    app.navigate(PageId::Home);
    app.pointer_move(Vec2::new(2.0, 898.0));
    app.rebuild(VIEWPORT);
    let targets: Vec<u64> = app
        .regions
        .iter()
        .map(|region| region.node)
        .filter(|node| !target::is_demo(*node))
        .collect();
    let mut spans = 0usize;
    for node in targets {
        app.pointer_move(Vec2::new(2.0, 898.0));
        app.rebuild(VIEWPORT);
        app.mark_uploaded();
        let Some(region) = app
            .regions
            .iter()
            .find(|region| region.node == node)
            .cloned()
        else {
            continue;
        };
        let mut visible = region.bounds;
        if let Some(clip) = &region.clip {
            let x0 = visible.origin.x.max(clip.rect.origin.x);
            let y0 = visible.origin.y.max(clip.rect.origin.y);
            let x1 = visible.max().x.min(clip.rect.max().x);
            let y1 = visible.max().y.min(clip.rect.max().y);
            visible = Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0));
        }
        if visible.size.x < 4.0 || visible.size.y < 6.0 {
            continue;
        }
        let hovered = visible.center();
        app.pointer_move(hovered);
        app.rebuild(VIEWPORT);
        let Some((start, end)) = app.span_of(node) else {
            continue;
        };
        spans += 1;
        for (dirty_start, dirty_end) in app.dirty_ranges() {
            assert!(
                *dirty_start >= start && *dirty_end <= end,
                "{node:#x} owns [{start}, {end}) but the patch is [{dirty_start}, {dirty_end})"
            );
        }
    }
    assert!(
        spans > 20,
        "the span map should cover the page's chrome, covered {spans}"
    );
}

#[test]
fn every_hit_region_has_its_own_identity() {
    for expanded in [true, false] {
        for page in PageId::ALL {
            let mut app = app();
            app.navigate(page);
            if !expanded {
                click_node(&mut app, target::id(Target::NavToggle));
                for _ in 0..120 {
                    app.tick(1.0 / 60.0);
                }
            }
            app.rebuild(VIEWPORT);
            let mut seen: std::collections::HashMap<u64, unbound_math::Rect> =
                std::collections::HashMap::new();
            for region in app.regions.iter() {
                if let Some(first) = seen.insert(region.node, region.bounds) {
                    panic!(
                        "{page:?} (expanded: {expanded}): node {:#x} has two hit regions, {first:?} and {:?}",
                        region.node, region.bounds
                    );
                }
            }
        }
    }
}

#[test]
fn the_footer_shortcuts_navigate_on_their_own_identity() {
    let mut app = app();
    let footer = target::id(Target::Footer(0));
    let row = rect_of(&app, footer);
    let point = row.center();
    app.pointer_move(point);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.hovered(),
        Some(footer),
        "the footer row must own the hover, not the tree row for the same page"
    );
    app.pointer_down(point, 0.0);
    app.pointer_up(point, 0.1);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.active_page,
        PageId::Telemetry,
        "the footer shortcut jumps to its page"
    );
}

#[test]
fn the_maximise_icon_matches_window_caption_buttons_primitive_contract() {
    let mut app = app();
    app.set_window_maximized(false);
    app.rebuild(VIEWPORT);
    let restored = app.scene.primitives.len();

    app.set_window_maximized(true);
    app.rebuild(VIEWPORT);
    let maximized = app.scene.primitives.len();

    assert_eq!(
        maximized,
        restored + 2,
        "WindowCaptionButtons restore icon should add exactly 2 L-edge primitives: {restored} -> {maximized}"
    );
}

#[test]
fn the_atlas_eviction_clock_advances_on_every_rebuild() {
    let mut app = app();
    app.set_external_diff(true);
    app.rebuild(VIEWPORT);
    let first = app.labels.cache.atlas.frame;
    app.rebuild(VIEWPORT);
    let second = app.labels.cache.atlas.frame;
    assert!(
        second > first,
        "the atlas eviction clock is frozen: {first} -> {second}"
    );
}

#[test]
fn dragging_the_content_scrollbar_moves_the_page_across_drag_slop() {
    let mut app = app();
    app.navigate(PageId::Buttons);
    app.rebuild(VIEWPORT);
    let node = target::id(Target::ContentScrollbar);
    let bar = rect_of(&app, node);
    assert_eq!(app.state.content_scroll, 0.0);

    let page = app.page_layout().expect("page layout");
    let content = app.layout.content;
    let max_scroll = (page.content_height - content.size.y + 48.0).max(0.0);
    let track_h = (content.size.y - 16.0).max(1.0);
    let thumb_h = (track_h * content.size.y / page.content_height.max(1.0)).clamp(28.0, track_h);
    let travel = (track_h - thumb_h).max(1.0);
    let ratio = max_scroll / travel;
    let target_scroll = max_scroll * 0.6;
    let drag_px = target_scroll / ratio;

    let grab = Vec2::new(bar.center().x, bar.origin.y + 10.0);
    app.pointer_move(grab);
    app.pointer_down(grab, 0.0);

    let mut previous = 0.0;
    let steps = 10;
    for step in 1..=steps {
        let point = Vec2::new(grab.x, grab.y + drag_px * step as f32 / steps as f32);
        app.pointer_move(point);
        let scroll = app.state.content_scroll;
        assert!(
            scroll > previous,
            "step {step}: scroll {scroll} must advance past {previous}"
        );
        previous = scroll;
    }
    assert!(
        (previous - target_scroll).abs() < 1.0,
        "the drag must track the pointer precisely: {previous} vs {target_scroll}"
    );
    app.pointer_up(Vec2::new(grab.x, grab.y + drag_px), 0.1);
    app.rebuild(VIEWPORT);
    let scrolled = app.state.content_scroll;
    assert!(scrolled > 0.0);

    let bar = rect_of(&app, node);
    let above = Vec2::new(bar.center().x, bar.origin.y + 2.0);
    app.pointer_move(above);
    app.pointer_down(above, 0.0);
    app.pointer_up(above, 0.1);
    assert!(
        app.state.content_scroll < scrolled,
        "clicking above the thumb must scroll up: {} -> {}",
        scrolled,
        app.state.content_scroll
    );
}

#[test]
fn dragging_the_virtual_list_scrollbar_scrolls_to_100k_end() {
    let mut app = app();
    app.navigate(PageId::ListView);
    app.state.set_knob(PageId::ListView, 0, 0, 2.0);
    app.rebuild(VIEWPORT);

    let node = target::id(Target::Demo(PageId::ListView.index() as u8, 0, 200));
    let bar = rect_of(&app, node);
    let row_spec = PageId::ListView.examples()[0].knobs[1];
    let row = app
        .state
        .knob(PageId::ListView, 0, 1, &row_spec)
        .clamp(24.0, 48.0);
    let viewport_h = bar.size.y + 8.0;
    let max_scroll = (100_000.0 * row - viewport_h).max(0.0);
    assert!(
        max_scroll > 1_000_000.0,
        "the list should be huge: {max_scroll}"
    );
    assert_eq!(app.state.demo.list_scroll[0], 0.0);

    let grab = Vec2::new(bar.center().x, bar.origin.y + 4.0);
    app.pointer_move(grab);
    app.pointer_down(grab, 0.0);
    let bottom = bar.max().y - 1.0;
    let steps = 12;
    for step in 1..=steps {
        let y = grab.y + (bottom - grab.y) * step as f32 / steps as f32;
        app.pointer_move(Vec2::new(grab.x, y));
    }
    app.pointer_up(Vec2::new(grab.x, bottom), 0.1);

    let scroll = app.state.demo.list_scroll[0];
    assert!(
        scroll >= max_scroll - row,
        "the last row must be reachable: scroll {scroll}, max {max_scroll}, row {row}"
    );
    assert!(
        scroll <= max_scroll + 0.5,
        "the scroll must clamp at the end: {scroll} > {max_scroll}"
    );
}

#[test]
fn scrolling_the_navigation_pane_updates_nav_view_scroll_offset() {
    let mut app = app();
    app.rebuild((1440.0, 520.0));
    assert!(
        app.nav_view.scroll_max > 0.0,
        "nav pane should overflow at 520px height"
    );
    assert_eq!(app.nav_view.scroll_offset, 0.0);

    let nav_center = app.nav_layout.menu_viewport_rect.center();
    app.pointer_move(nav_center);
    app.wheel(-3.0);
    app.rebuild((1440.0, 520.0));
    assert!(
        app.nav_view.scroll_offset > 0.0,
        "wheel scrolling over NavigationView pane must advance scroll_offset"
    );
}

#[test]
fn the_component_gallery_emits_every_catalog_widget() {
    use unbound_widgets::WidgetCatalogId;

    let mut app = app();
    let mut seen = rustc_hash::FxHashSet::default();
    for &id in WidgetCatalogId::ALL {
        app.navigate_to_component(id);
        app.rebuild(VIEWPORT);
        let page_layout = app.page_layout().expect("page layout");
        assert_eq!(
            page_layout.cards.len(),
            1,
            "single control detail page must render exactly 1 card for {id:?}"
        );
        seen.extend(app.emitted_widgets().iter().copied());
    }

    let missing: Vec<&str> = WidgetCatalogId::ALL
        .iter()
        .filter(|id| !seen.contains(id))
        .map(|id| id.module_name())
        .collect();
    assert!(
        missing.is_empty(),
        "the gallery never emitted these catalog components: {missing:?}"
    );
}

#[test]
fn dragging_the_easing_curve_moves_its_control_point() {
    use unbound_widgets::curve_editor::{CurveEditorDesc, CurveHandle};

    let mut app = app();
    app.navigate(PageId::Springs);
    let viewport = (1440.0, 1100.0);
    app.rebuild(viewport);

    let node = target::id(Target::Demo(PageId::Springs.index() as u8, 1, 1));
    let desc = CurveEditorDesc::new(rect_of(&app, node));

    let before = app.state.demo.curve_editor.p1();
    let grab = desc.to_screen(before);
    app.pointer_move(grab);
    app.pointer_down(grab, 0.0);
    assert_eq!(app.state.demo.curve_editor.active(), Some(CurveHandle::P1));

    let destination = desc.frame().center();
    app.pointer_move(destination);
    let expected = desc.from_screen(destination);
    let after = app.state.demo.curve_editor.p1();
    assert!(
        (after.x - expected.x).abs() < 1e-4 && (after.y - expected.y).abs() < 1e-4,
        "the handle must track the pointer: {after:?} vs {expected:?}"
    );
    assert_ne!(after, before, "the control point must move");

    app.pointer_up(destination, 0.1);
    assert_eq!(app.state.demo.curve_editor.active(), None);
}

#[test]
fn sidebar_collapse_and_expand_converges_cleanly() {
    let mut app = app();
    let initial = app.layout.nav_width;
    assert!((initial - 248.0).abs() < 0.01);

    click_node(&mut app, target::id(Target::NavToggle));
    assert!(!app.nav_view.is_pane_open);
    for _ in 0..120 {
        app.tick(1.0 / 60.0);
        app.rebuild(VIEWPORT);
    }
    assert!(
        (app.layout.nav_width - 48.0).abs() < 0.5,
        "collapsed nav width expected ~48.0, got {}",
        app.layout.nav_width
    );

    click_node(&mut app, target::id(Target::NavToggle));
    assert!(app.nav_view.is_pane_open);
    for _ in 0..120 {
        app.tick(1.0 / 60.0);
        app.rebuild(VIEWPORT);
    }
    assert!(
        (app.layout.nav_width - 248.0).abs() < 0.5,
        "expanded nav width expected ~248.0, got {}",
        app.layout.nav_width
    );
}

#[test]
fn navigation_view_auto_switches_across_expanded_compact_and_minimal_tiers() {
    use unbound_widgets::navigation_view::NavigationViewDisplayMode;

    let mut app = app();

    app.rebuild((1440.0, 900.0));
    assert_eq!(
        app.nav_view.display_mode,
        NavigationViewDisplayMode::Expanded
    );
    assert!(app.nav_view.is_pane_open);
    assert!(app.nav_title_bar_sync().is_pane_toggle_button_visible);
    assert!(app.nav_title_bar_sync().is_pane_open);
    assert!((app.nav_layout.pane_rect.width() - 248.0).abs() < 0.5);
    assert!(app.nav_layout.overlay_rect.is_none());

    app.rebuild((800.0, 720.0));
    assert_eq!(
        app.nav_view.display_mode,
        NavigationViewDisplayMode::Compact
    );
    assert!(!app.nav_view.is_pane_open);
    assert!(!app.nav_title_bar_sync().is_pane_open);
    assert!((app.nav_layout.pane_rect.width() - 48.0).abs() < 0.5);
    assert!(app.nav_layout.overlay_rect.is_none());

    let toggle_center = rect_of(&app, target::id(Target::NavToggle)).center();
    app.pointer_move(toggle_center);
    app.pointer_down(toggle_center, 0.0);
    app.pointer_up(toggle_center, 0.05);
    for _ in 0..90 {
        app.tick(1.0 / 60.0);
    }
    app.rebuild((800.0, 720.0));
    assert!(app.nav_view.is_pane_open);
    assert!(app.nav_title_bar_sync().is_pane_open);
    assert!(
        app.nav_layout.overlay_rect.is_some(),
        "Compact open pane must render as an overlay"
    );

    app.rebuild((560.0, 720.0));
    assert_eq!(
        app.nav_view.display_mode,
        NavigationViewDisplayMode::Minimal
    );
    assert!(!app.nav_view.is_pane_open);
    assert_eq!(app.nav_layout.pane_rect.width(), 0.0);
    assert!(app.nav_layout.overlay_rect.is_none());

    let toggle_center = rect_of(&app, target::id(Target::NavToggle)).center();
    app.pointer_move(toggle_center);
    app.pointer_down(toggle_center, 0.0);
    app.pointer_up(toggle_center, 0.05);
    for _ in 0..90 {
        app.tick(1.0 / 60.0);
    }
    app.rebuild((560.0, 720.0));
    assert!(app.nav_view.is_pane_open);
    let overlay = app
        .nav_layout
        .overlay_rect
        .expect("Minimal open pane must render as an overlay");
    assert!(overlay.width() > 100.0);

    let outside = Vec2::new(500.0, 400.0);
    app.pointer_move(outside);
    app.pointer_down(outside, 0.0);
    app.pointer_up(outside, 0.05);
    app.rebuild((560.0, 720.0));
    assert!(!app.nav_view.is_pane_open);
    assert!(app.nav_layout.overlay_rect.is_none());
}

#[test]
fn window_caption_buttons_hit_contract_exposes_only_maximize_rect() {
    use showcase::shell::WindowCommand;
    use unbound_platform::win32_frame::FrameHitMetrics;

    let mut app = app();
    app.rebuild((1440.0, 900.0));
    let layout = app.window_caption_buttons_layout();
    let contract = app.window_caption_hit_contract();

    assert_eq!(contract.title_bar_height, 0.0);
    assert_eq!(contract.minimize_button_rect, Rect::ZERO);
    assert_eq!(contract.close_button_rect, Rect::ZERO);
    assert_eq!(Some(contract.maximize_button_rect), layout.maximize_rect);
    assert_eq!(contract.maximize_button_rect, app.layout.window_maximize);

    let metrics = FrameHitMetrics::new();
    metrics.apply_caption_hit_contract(layout.maximize_rect, 1.5, 1.0);
    let scaled_max =
        FrameHitMetrics::ui_rect_to_frame_logical(app.layout.window_maximize, 1.5, 1.0);
    assert!((scaled_max.size.x - 46.0 * 1.5).abs() < 0.01);

    click_node(&mut app, target::id(Target::WindowMinimize));
    assert_eq!(app.take_window_command(), Some(WindowCommand::Minimize));
    click_node(&mut app, target::id(Target::WindowClose));
    assert_eq!(app.take_window_command(), Some(WindowCommand::Close));
}

#[test]
fn sidebar_covers_every_page_and_every_catalog_component() {
    use showcase::pages::SIDEBAR_COMPONENT_IDS;
    use showcase::shell::sidebar_all_targets;
    use unbound_widgets::WidgetCatalogId;

    let targets = sidebar_all_targets();
    let unique: std::collections::HashSet<Target> = targets.iter().copied().collect();
    assert_eq!(
        unique.len(),
        targets.len(),
        "sidebar_all_targets must not contain duplicate targets"
    );
    assert!(targets.contains(&Target::NavLabGroup(0)));
    assert!(targets.contains(&Target::NavLabGroup(1)));
    assert!(targets.contains(&Target::Footer(0)));
    assert!(targets.contains(&Target::Footer(1)));
    for page in PageId::ALL {
        match page {
            PageId::Telemetry | PageId::Settings => {
                assert!(
                    !targets.contains(&Target::NavPage(page.index() as u8)),
                    "footer-exclusive PageId::{page:?} must not appear as NavPage in sidebar"
                );
            }
            _ => {
                assert!(
                    targets.contains(&Target::NavPage(page.index() as u8)),
                    "sidebar missing PageId::{page:?}"
                );
            }
        }
    }
    assert_eq!(SIDEBAR_COMPONENT_IDS.len(), WidgetCatalogId::COUNT);
    for &id in WidgetCatalogId::ALL {
        assert!(
            targets.contains(&Target::NavComponent(id as u8)),
            "sidebar missing WidgetCatalogId::{id:?}"
        );
    }

    let mut app = app();
    app.click(
        target::id(Target::NavComponent(WidgetCatalogId::ToolTip as u8)),
        Vec2::ZERO,
    );
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.active_page, PageId::Components);
    assert_eq!(app.state.active_component, Some(WidgetCatalogId::ToolTip));
    assert!(
        app.state.content_scroll.abs() < 1.0,
        "single control detail page must start at scroll 0"
    );
}

#[test]
fn language_selector_and_i18n_page_work_end_to_end() {
    use unbound_app::Locale;

    let mut app = app();
    assert_eq!(app.state.locale, Locale::EnUs);
    assert_eq!(app.state.t("app.title"), "Unbound UI Gallery");

    click_node(&mut app, target::id(Target::LangMenu));
    assert!(app.state.lang_dropdown_open);
    click_node(&mut app, target::id(Target::Lang(1)));
    assert!(!app.state.lang_dropdown_open);
    assert_eq!(app.state.locale, Locale::ZhCn);
    assert_eq!(app.state.t("app.title"), "Unbound UI 组件展厅"); // lang-ok: expected zh-CN translation
    assert_eq!(
        PageId::I18n.localized_info(app.state.locale).short,
        "原生 i18n" // lang-ok: expected zh-CN translation
    );

    for page in PageId::ALL {
        app.navigate(page);
        app.rebuild(VIEWPORT);
        let report = Harness::run(&app.frame());
        assert!(
            report.is_clean(),
            "{page:?} (zh-CN) produced {} diagnostic(s): {:?}",
            report.diagnostics.len(),
            report.diagnostics
        );
    }

    app.navigate(PageId::I18n);
    app.rebuild(VIEWPORT);
    let before_count = app.state.demo.i18n_counter;
    click_node(
        &mut app,
        target::id(Target::Demo(PageId::I18n.index() as u8, 0, 3)),
    );
    assert_eq!(app.state.demo.i18n_counter, before_count + 1);
}

#[test]
fn every_shell_i18n_key_resolves_in_both_locales() {
    use std::collections::BTreeSet;

    use showcase::state::build_showcase_i18n;
    use unbound_app::Locale;

    let sources = [
        include_str!("../../src/shell.rs"),
        include_str!("../../src/pages/home.rs"),
    ];
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for source in sources {
        for rest in source.split("state.t(\"").skip(1) {
            let key = rest.split("\")").next().unwrap_or_default();
            assert!(!key.is_empty(), "state.t call site is missing a key");
            keys.insert(key);
        }
    }
    assert!(
        keys.len() >= 30,
        "scanned too few keys ({}); the scan logic may be broken: {keys:?}",
        keys.len()
    );

    for locale in Locale::ALL {
        let bundle = build_showcase_i18n(locale);
        for key in &keys {
            assert_ne!(
                bundle.t(key),
                *key,
                "{locale:?} bundle is missing `{key}`; the UI will render the raw key"
            );
        }
    }
}

#[test]
fn high_index_component_code_toggles_and_open_modals_keep_unique_hit_regions() {
    let mut app = app();
    app.navigate(PageId::Components);
    app.state.toggle_code(PageId::Components, 64);
    app.state.toggle_code(PageId::Components, 105);
    app.rebuild(VIEWPORT);
    assert!(app.state.code_open(PageId::Components, 64));
    assert!(app.state.code_open(PageId::Components, 105));

    app.navigate(PageId::Overlays);
    app.state.demo.modal_open = true;
    app.rebuild(VIEWPORT);
    let mut seen = rustc_hash::FxHashSet::default();
    for region in app.regions.iter() {
        assert!(
            seen.insert(region.node),
            "duplicate hit region registered for node {:#x} when modal is open",
            region.node
        );
    }
}

#[test]
fn the_native_source_makes_the_root_transparent_without_a_texture() {
    let mut app = app();
    app.set_backdrop_capabilities(Some(26100), true);
    app.state.set_backdrop_source(BackdropSource::Native);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.backdrop_combination.source,
        BackdropSource::Native,
        "an explicit native source must resolve to the native path when the probe allows it"
    );
    assert!(
        app.root_background_transparent(),
        "the root background must be transparent so the DWM material can show through"
    );
    assert!(
        !app.mica.is_enabled(),
        "the native path must not generate the self-drawn texture"
    );
    assert!(!app.mica.visible());

    app.state.set_backdrop_material(MaterialKind::None);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.backdrop_combination.material,
        MaterialKind::None,
        "the None material must leave no backdrop at all"
    );
    assert!(
        !app.root_background_transparent(),
        "the off path must keep the opaque theme background"
    );
    assert!(
        !app.mica.is_enabled(),
        "the off path must not generate the self-drawn texture"
    );

    app.state.set_backdrop_material(MaterialKind::Mica);
    app.state.set_backdrop_source(BackdropSource::SelfDrawn);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.backdrop_combination.source,
        BackdropSource::SelfDrawn,
        "the self-drawn source must resolve to the self-drawn path"
    );
    assert!(
        app.mica.is_enabled(),
        "the self-drawn path must keep generating the wallpaper texture"
    );
}

#[test]
fn the_material_row_updates_the_selection_and_the_readout() {
    let mut app = app();
    app.set_backdrop_capabilities(Some(26100), true);
    app.set_backdrop_accent_capability(true);
    app.navigate(PageId::Backdrop);
    app.rebuild(VIEWPORT);

    for kind in MaterialKind::ALL {
        let part = MATERIAL_PART_BASE + kind.index() as u16;
        let node = target::id(Target::Demo(PageId::Backdrop.index() as u8, 0, part));
        if kind == MaterialKind::Immersive {
            let a11y = app
                .semantics
                .get(node)
                .expect("the disabled material must still be in the accessibility tree");
            assert!(
                a11y.disabled,
                "the unconfirmed immersive tier must be disabled on the auto source"
            );
            click_node(&mut app, node);
            assert_ne!(
                app.state.backdrop_selection.material,
                MaterialKind::Immersive,
                "clicking the disabled immersive tier must not change the selection"
            );
            continue;
        }
        click_node(&mut app, node);
        assert_eq!(
            app.state.backdrop_selection.material, kind,
            "clicking a material button must update the user choice"
        );
        assert_eq!(
            app.state.backdrop_selection.source,
            BackdropSource::Auto,
            "picking a material must not move the source axis"
        );
        assert_eq!(
            app.state.backdrop_combination.material, kind,
            "the host must write back the effective material for {kind:?}"
        );
        let expected_source = if kind == MaterialKind::None {
            BackdropSource::Auto
        } else {
            BackdropSource::Native
        };
        assert_eq!(
            app.state.backdrop_combination.source, expected_source,
            "the effective source must follow the resolved combination for {kind:?}"
        );

        let a11y = app
            .semantics
            .get(node)
            .expect("the material button must be in the accessibility tree");
        assert_eq!(a11y.role, Role::Button);
        assert_eq!(
            a11y.label,
            format!("Material: {} — {}", kind.label(), kind.description()),
            "the material button must be named after its axis and material"
        );
        assert!(
            a11y.selected,
            "the picked material must be marked as selected"
        );
    }
}

#[test]
fn the_source_row_updates_the_selection_and_the_readout() {
    let mut app = app();
    app.set_backdrop_capabilities(Some(26100), true);
    app.navigate(PageId::Backdrop);
    app.rebuild(VIEWPORT);

    for (source, expected) in [
        (BackdropSource::Auto, BackdropSource::Native),
        (BackdropSource::Native, BackdropSource::Native),
        (BackdropSource::SelfDrawn, BackdropSource::SelfDrawn),
    ] {
        let part = SOURCE_PART_BASE + source.index() as u16;
        let node = target::id(Target::Demo(PageId::Backdrop.index() as u8, 0, part));
        click_node(&mut app, node);
        assert_eq!(
            app.state.backdrop_selection.source, source,
            "clicking a source button must update the user choice"
        );
        assert_eq!(
            app.state.backdrop_selection.material,
            MaterialKind::Mica,
            "picking a source must not move the material axis"
        );
        assert_eq!(
            app.state.backdrop_combination.source, expected,
            "the host must write back the effective source for {source:?}"
        );

        let a11y = app
            .semantics
            .get(node)
            .expect("the source button must be in the accessibility tree");
        assert_eq!(a11y.role, Role::Button);
        assert_eq!(
            a11y.label,
            format!("Source: {} — {}", source.label(), source.description()),
            "the source button must be named after its axis and source"
        );
        assert!(
            a11y.selected,
            "the picked source must be marked as selected"
        );
    }
}

#[test]
fn the_two_rows_use_disjoint_parts_and_do_not_overlap() {
    let mut app = app();
    app.navigate(PageId::Backdrop);
    app.rebuild(VIEWPORT);

    let material_rects: Vec<Rect> = MaterialKind::ALL
        .iter()
        .map(|kind| {
            rect_of(
                &app,
                target::id(Target::Demo(
                    PageId::Backdrop.index() as u8,
                    0,
                    MATERIAL_PART_BASE + kind.index() as u16,
                )),
            )
        })
        .collect();
    let source_rects: Vec<Rect> = BackdropSource::ALL
        .iter()
        .map(|source| {
            rect_of(
                &app,
                target::id(Target::Demo(
                    PageId::Backdrop.index() as u8,
                    0,
                    SOURCE_PART_BASE + source.index() as u16,
                )),
            )
        })
        .collect();

    for pair in material_rects.windows(2) {
        assert!(
            !rects_overlap(pair[0], pair[1]),
            "the material row must not overlap itself"
        );
    }
    for pair in source_rects.windows(2) {
        assert!(
            !rects_overlap(pair[0], pair[1]),
            "the source row must not overlap itself"
        );
    }
    for material in &material_rects {
        for source in &source_rects {
            assert!(
                !rects_overlap(*material, *source),
                "the material row and the source row must not overlap"
            );
        }
    }
}

#[test]
fn every_material_and_source_combination_resolves_as_expected() {
    use unbound_backdrop::{BackdropCombination, FallbackReason, UnavailableReason};

    let mut app = app();
    app.set_backdrop_capabilities(Some(22621), true);
    app.set_backdrop_accent_capability(true);
    app.navigate(PageId::Backdrop);
    app.rebuild(VIEWPORT);

    let none = MaterialKind::None;
    let follow = MaterialKind::FollowSystem;
    let mica = MaterialKind::Mica;
    let mica_alt = MaterialKind::MicaAlt;
    let acrylic = MaterialKind::Acrylic;
    let acrylic_tint = MaterialKind::AcrylicTint;
    let immersive = MaterialKind::Immersive;
    let auto = BackdropSource::Auto;
    let native = BackdropSource::Native;
    let self_drawn = BackdropSource::SelfDrawn;
    let no_self_drawn = |material| FallbackReason::NoSelfDrawnVariant { material };
    let plain = |material, source| BackdropCombination {
        material,
        source,
        fallback: None,
        unavailable: None,
    };

    let cases: [(MaterialKind, BackdropSource, BackdropCombination); 21] = [
        (none, auto, plain(none, auto)),
        (none, native, plain(none, native)),
        (none, self_drawn, plain(none, self_drawn)),
        (follow, auto, plain(follow, native)),
        (follow, native, plain(follow, native)),
        (
            follow,
            self_drawn,
            BackdropCombination {
                material: follow,
                source: native,
                fallback: Some(no_self_drawn(follow)),
                unavailable: None,
            },
        ),
        (mica, auto, plain(mica, native)),
        (mica, native, plain(mica, native)),
        (mica, self_drawn, plain(mica, self_drawn)),
        (mica_alt, auto, plain(mica_alt, native)),
        (mica_alt, native, plain(mica_alt, native)),
        (mica_alt, self_drawn, plain(mica_alt, self_drawn)),
        (acrylic, auto, plain(acrylic, native)),
        (acrylic, native, plain(acrylic, native)),
        (
            acrylic,
            self_drawn,
            BackdropCombination {
                material: acrylic,
                source: native,
                fallback: Some(no_self_drawn(acrylic)),
                unavailable: None,
            },
        ),
        (acrylic_tint, auto, plain(acrylic_tint, native)),
        (acrylic_tint, native, plain(acrylic_tint, native)),
        (
            acrylic_tint,
            self_drawn,
            BackdropCombination {
                material: acrylic_tint,
                source: native,
                fallback: Some(no_self_drawn(acrylic_tint)),
                unavailable: None,
            },
        ),
        (
            immersive,
            auto,
            BackdropCombination {
                material: mica,
                source: self_drawn,
                fallback: Some(no_self_drawn(immersive)),
                unavailable: None,
            },
        ),
        (
            immersive,
            native,
            BackdropCombination {
                material: none,
                source: native,
                fallback: None,
                unavailable: Some(UnavailableReason::BuildTooLow { required: 26100 }),
            },
        ),
        (
            immersive,
            self_drawn,
            BackdropCombination {
                material: mica,
                source: self_drawn,
                fallback: Some(no_self_drawn(immersive)),
                unavailable: None,
            },
        ),
    ];

    for (material, source, expected) in cases {
        app.state.set_backdrop_material(material);
        app.state.set_backdrop_source(source);
        app.rebuild(VIEWPORT);
        assert_eq!(
            app.state.backdrop_combination, expected,
            "material {material:?} with source {source:?} must resolve as expected"
        );
    }
}

#[test]
fn the_readout_reports_the_fallback_and_unavailable_reasons() {
    let mut app = app();
    app.set_backdrop_capabilities(Some(19045), true);
    app.state.set_backdrop_material(MaterialKind::Mica);
    app.state.set_backdrop_source(BackdropSource::Auto);
    app.rebuild(VIEWPORT);

    let fallback = app
        .state
        .backdrop_combination
        .fallback
        .expect("the self-drawn fallback must be reported");
    assert_eq!(fallback.label(), "Native unavailable");
    assert_eq!(
        fallback.description(),
        "The system cannot host the Mica material, so the self-drawn source took over"
    );
    assert_eq!(
        app.state.backdrop_combination.unavailable, None,
        "an automatic source must not report an unavailable reason"
    );

    app.state.set_backdrop_source(BackdropSource::Native);
    app.rebuild(VIEWPORT);
    let unavailable = app
        .state
        .backdrop_combination
        .unavailable
        .expect("the build gate must be reported");
    assert_eq!(unavailable.label(), "System build too low");
    assert_eq!(
        unavailable.description(),
        "Requires Windows build 22621 or newer"
    );
    assert_eq!(
        app.state.backdrop_combination.fallback, None,
        "an explicit native source must not report a fallback reason"
    );
}

#[test]
fn switching_material_or_source_keeps_the_swap_chain() {
    use unbound_backdrop::BackdropCompositeAlpha;

    let mut app = app();
    app.set_backdrop_capabilities(Some(26100), true);
    app.rebuild(VIEWPORT);

    let composition = app.state.backdrop_plan.composition;
    assert_eq!(
        composition,
        BackdropCompositeAlpha::PreMultiplied,
        "a premultiplied-capable host must keep the premultiplied surface"
    );
    assert_eq!(app.state.backdrop_plan.clear_alpha, 0.0);
    assert!(app.root_background_transparent());

    app.state.set_backdrop_material(MaterialKind::None);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.backdrop_plan.composition, composition,
        "disabling the backdrop must not rebuild the swapchain"
    );
    assert_eq!(app.state.backdrop_plan.clear_alpha, 1.0);
    assert!(!app.root_background_transparent());

    app.state.set_backdrop_material(MaterialKind::Acrylic);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.backdrop_plan.composition, composition,
        "switching the material must not rebuild the swapchain"
    );
    assert_eq!(app.state.backdrop_plan.clear_alpha, 0.0);
    assert!(app.root_background_transparent());

    app.state.set_backdrop_material(MaterialKind::Mica);
    app.state.set_backdrop_source(BackdropSource::SelfDrawn);
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.backdrop_plan.composition, composition,
        "switching the source must not rebuild the swapchain"
    );
    assert_eq!(app.state.backdrop_plan.clear_alpha, 1.0);
    assert_eq!(
        app.state.backdrop_plan.material,
        unbound_backdrop::DwmMaterial::None,
        "the self-drawn source must not request a system material"
    );
}

#[test]
fn pixel_snap_toggle_updates_active_state_and_tooltip_semantics() {
    let mut app = app();
    let snap_id = target::id(Target::Snap);
    assert!(app.state.pixel_snap, "Pixel Snap should start enabled");
    let snap_a11y = app
        .semantics
        .get(snap_id)
        .expect("Pixel Snap button must expose an accessibility node");
    assert!(
        snap_a11y.selected,
        "enabled Pixel Snap must be marked selected"
    );
    assert!(
        snap_a11y.label.contains("Pixel Snap"),
        "Pixel Snap a11y label should clearly name Pixel Snap, got {:?}",
        snap_a11y.label
    );

    let snap_pos = rect_of(&app, snap_id).center();
    app.pointer_move(snap_pos);
    app.rebuild(VIEWPORT);
    let _ = app.tick(0.5);
    app.rebuild(VIEWPORT);
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::ToolTip),
        "hovering Pixel Snap after delay must emit WidgetCatalogId::ToolTip"
    );
    let tip_on = app
        .semantics
        .iter()
        .find(|(_, node)| node.role == accesskit::Role::Tooltip)
        .map(|(_, node)| node.label.clone())
        .expect("Pixel Snap hover must expose a Tooltip semantic node");
    assert!(
        tip_on.contains("Pixel Snap: On"),
        "Pixel Snap tooltip must reflect enabled state, got {tip_on:?}"
    );

    click_node(&mut app, snap_id);
    assert!(!app.state.pixel_snap, "clicking Pixel Snap must disable it");
    let snap_a11y_off = app
        .semantics
        .get(snap_id)
        .expect("Pixel Snap button must remain in semantics tree");
    assert!(
        !snap_a11y_off.selected,
        "disabled Pixel Snap must clear selected state"
    );
    app.pointer_move(Vec2::new(2.0, 898.0));
    app.rebuild(VIEWPORT);
    app.pointer_move(snap_pos);
    app.rebuild(VIEWPORT);
    let _ = app.tick(0.5);
    app.rebuild(VIEWPORT);
    let tip_off = app
        .semantics
        .iter()
        .find(|(_, node)| node.role == accesskit::Role::Tooltip)
        .map(|(_, node)| node.label.clone())
        .expect("Pixel Snap hover must expose updated Tooltip node");
    assert!(
        tip_off.contains("Pixel Snap: Off"),
        "Pixel Snap tooltip must reflect disabled state, got {tip_off:?}"
    );
}

#[test]
fn hud_toggle_and_engine_telemetry_footer_have_distinct_tooltip_semantics() {
    let mut app = app();
    let hud_id = target::id(Target::Hud);
    let footer_id = target::id(Target::Footer(0));

    let hud_label = app
        .semantics
        .get(hud_id)
        .expect("HUD toggle must have a11y node")
        .label
        .clone();
    let footer_label = app
        .semantics
        .get(footer_id)
        .expect("Engine Telemetry footer must have a11y node")
        .label
        .clone();
    assert_ne!(hud_label, footer_label);
    assert!(
        hud_label.contains("FPS HUD"),
        "top bar HUD button must mention FPS HUD overlay, got {hud_label:?}"
    );
    assert!(
        footer_label.contains("Engine Telemetry"),
        "sidebar footer must name Engine Telemetry, got {footer_label:?}"
    );

    app.pointer_move(rect_of(&app, hud_id).center());
    app.rebuild(VIEWPORT);
    let _ = app.tick(0.5);
    app.rebuild(VIEWPORT);
    let hud_tip = app
        .semantics
        .iter()
        .find(|(_, node)| node.role == accesskit::Role::Tooltip)
        .map(|(_, node)| node.label.clone())
        .expect("HUD toggle hover must show Tooltip");
    assert!(
        hud_tip.contains("FPS HUD Overlay"),
        "HUD tooltip must describe floating FPS HUD overlay, got {hud_tip:?}"
    );

    app.pointer_move(rect_of(&app, footer_id).center());
    app.rebuild(VIEWPORT);
    let _ = app.tick(0.5);
    app.rebuild(VIEWPORT);
    let footer_tip = app
        .semantics
        .iter()
        .find(|(_, node)| node.role == accesskit::Role::Tooltip)
        .map(|(_, node)| node.label.clone())
        .expect("Engine Telemetry footer hover must show Tooltip");
    assert!(
        footer_tip.contains("Engine Telemetry page"),
        "Engine Telemetry footer tooltip must describe opening the full page, got {footer_tip:?}"
    );
    assert_ne!(hud_tip, footer_tip);
}

#[test]
fn top_bar_dropdown_and_editor_context_menu_emit_real_menu_widget() {
    let mut app = app();
    assert!(
        !app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::BreadcrumbBar),
        "Home page must hide redundant BreadcrumbBar in top bar"
    );
    app.navigate(PageId::ListView);
    app.rebuild(VIEWPORT);
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::BreadcrumbBar),
        "wide top bar must emit real BreadcrumbBar widget on non-Home pages"
    );
    assert!(
        !app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::InfoBadge),
        "static home header must not emit decorative InfoBadge widget"
    );

    click_node(&mut app, target::id(Target::LangMenu));
    assert!(app.state.lang_dropdown_open);
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::MenuFlyout),
        "language dropdown must emit real MenuFlyout widget"
    );
    click_node(&mut app, target::id(Target::Lang(1)));
    assert!(!app.state.lang_dropdown_open);
    assert_eq!(app.state.locale, unbound_app::Locale::ZhCn);

    click_node(&mut app, target::id(Target::ZoomMenu));
    assert!(app.state.zoom_dropdown_open);
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::MenuFlyout),
        "zoom dropdown must emit real MenuFlyout widget"
    );
    click_node(&mut app, target::id(Target::Zoom(1)));
    assert!(!app.state.zoom_dropdown_open);
    assert_eq!(app.state.zoom_step, 1);

    let search_rect = rect_of(&app, target::id(Target::Search));
    click_node(&mut app, target::id(Target::Search));
    app.type_text("menu");
    app.rebuild(VIEWPORT);
    app.open_editor_menu(Target::Search, search_rect.center(), false);
    app.rebuild(VIEWPORT);
    assert!(app.editor_menu_open());
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::ContextMenu),
        "editor context menu must emit real ContextMenu widget"
    );
    click_node(&mut app, target::id(Target::EditorMenuItem(4)));
    assert!(!app.editor_menu_open());
    assert_eq!(app.state.search.edit.selected_text(), Some("menu"));

    app.navigate_to_component(unbound_widgets::WidgetCatalogId::InfoBadge);
    app.rebuild(VIEWPORT);
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::InfoBadge),
        "InfoBadge component showcase must emit real InfoBadge widget"
    );
}

#[test]
fn collapsible_code_bar_emits_expander_and_code_block_on_toggle() {
    let mut app = app();
    app.navigate(PageId::Buttons);
    app.rebuild(VIEWPORT);

    let code_node = target::id(Target::Code(PageId::Buttons.index() as u8, 0));
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::Expander),
        "collapsible code bar must emit real Expander widget"
    );
    let collapsed = app
        .semantics
        .get(code_node)
        .expect("code bar must expose an accessibility node");
    assert_eq!(collapsed.role, accesskit::Role::DisclosureTriangle);
    assert_eq!(collapsed.expanded, Some(false));
    assert!(!app.state.code_open(PageId::Buttons, 0));

    click_node(&mut app, code_node);
    assert!(app.state.code_open(PageId::Buttons, 0));
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::CodeBlock),
        "expanded code panel must emit real CodeBlock widget"
    );
    let expanded = app
        .semantics
        .get(code_node)
        .expect("expanded code bar must remain in semantics tree");
    assert_eq!(expanded.expanded, Some(true));

    click_node(&mut app, code_node);
    assert!(!app.state.code_open(PageId::Buttons, 0));
    let collapsed_again = app
        .semantics
        .get(code_node)
        .expect("collapsed code bar must remain in semantics tree");
    assert_eq!(collapsed_again.expanded, Some(false));
}

fn hover_and_expect_tooltip(app: &mut App, viewport: (f32, f32), node: u64) -> String {
    app.pointer_move(Vec2::new(2.0, 2.0));
    let _ = app.tick(0.35);
    app.rebuild(viewport);
    let pos = rect_of(app, node).center();
    app.pointer_move(pos);
    app.rebuild(viewport);
    assert!(
        !app.semantics
            .iter()
            .any(|(_, item)| item.role == accesskit::Role::Tooltip),
        "tooltip must wait for delay on initial hover frame for node {node:#x}"
    );
    let _ = app.tick(0.5);
    app.rebuild(viewport);
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::ToolTip),
        "delayed hover on node {node:#x} must emit WidgetCatalogId::ToolTip"
    );
    app.semantics
        .iter()
        .find(|(_, item)| item.role == accesskit::Role::Tooltip)
        .map(|(_, item)| item.label.clone())
        .unwrap_or_else(|| panic!("expected Tooltip semantic node for {node:#x}"))
}

#[test]
fn shell_tooltip_full_coverage_supports_delay_rich_kbd_and_bilingual_switch() {
    let mut app = app();

    let lang_en = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::LangMenu));
    assert_eq!(lang_en, app.state.t("tooltip.lang_menu"));

    let zoom_en = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::ZoomMenu));
    assert_eq!(zoom_en, app.state.t("tooltip.zoom_menu"));

    let sys_en = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::Theme(0)));
    assert_eq!(sys_en, app.state.t("tooltip.theme.cycle_system_dark"));

    let search_en = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::Search));
    assert!(
        search_en.contains(app.state.t("tooltip.search.label")) && search_en.contains("Ctrl+K"),
        "wide search tooltip must show command palette text and Ctrl+K shortcut, got {search_en:?}"
    );

    let min_en = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::WindowMinimize));
    assert_eq!(min_en, app.state.t("tooltip.window.minimize"));

    app.window_maximized = false;
    app.rebuild(VIEWPORT);
    let max_en = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::WindowMaximize));
    assert_eq!(max_en, app.state.t("tooltip.window.maximize"));

    app.window_maximized = true;
    app.rebuild(VIEWPORT);
    let restore_en =
        hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::WindowMaximize));
    assert_eq!(restore_en, app.state.t("tooltip.window.restore"));

    let close_en = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::WindowClose));
    assert!(
        close_en.contains(app.state.t("tooltip.window.close")) && close_en.contains("Alt+F4"),
        "close tooltip must show close text and Alt+F4 shortcut, got {close_en:?}"
    );

    app.navigate(PageId::Buttons);
    app.rebuild(VIEWPORT);
    let code_node = target::id(Target::Code(PageId::Buttons.index() as u8, 0));
    let code_expand = hover_and_expect_tooltip(&mut app, VIEWPORT, code_node);
    assert_eq!(code_expand, app.state.t("tooltip.code.expand"));
    click_node(&mut app, code_node);
    app.pointer_move(Vec2::new(2.0, 2.0));
    app.rebuild(VIEWPORT);
    let code_collapse = hover_and_expect_tooltip(&mut app, VIEWPORT, code_node);
    assert_eq!(code_collapse, app.state.t("tooltip.code.collapse"));

    let compact_viewport = (900.0, 760.0);
    app.nav_view.is_pane_open = false;
    app.rebuild(compact_viewport);
    let nav_btn = target::id(Target::NavPage(PageId::Components.index() as u8));
    let nav_tip = hover_and_expect_tooltip(&mut app, compact_viewport, nav_btn);
    assert_eq!(
        nav_tip,
        PageId::Components.localized_info(app.state.locale).short
    );

    app.state.set_locale(unbound_app::Locale::ZhCn);
    app.rebuild(VIEWPORT);
    let lang_zh = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::LangMenu));
    assert_eq!(lang_zh, app.state.t("tooltip.lang_menu"));
    assert_ne!(lang_zh, lang_en);

    let close_zh = hover_and_expect_tooltip(&mut app, VIEWPORT, target::id(Target::WindowClose));
    assert!(
        close_zh.contains(app.state.t("tooltip.window.close")) && close_zh.contains("Alt+F4"),
        "zh-CN close tooltip must contain localized label and Alt+F4, got {close_zh:?}"
    );
}

#[test]
fn tooltip_demo_page_uses_win11_shell_and_renders_plain_and_rich_content_bilingually() {
    use unbound_theme::Token;

    let mut app = app();
    app.navigate(PageId::Overlays);
    app.rebuild(VIEWPORT);

    let page_idx = PageId::Overlays.index() as u8;
    let plain_trigger = target::id(Target::Demo(page_idx, 1, 31));
    let rich_trigger = target::id(Target::Demo(page_idx, 1, 32));
    let tip_node = target::id(Target::Demo(page_idx, 1, 40));

    let mut scroll = 0.0_f32;
    while !app.regions.iter().any(|r| r.node == rich_trigger) && scroll < 1200.0 {
        scroll += 120.0;
        app.state.content_scroll = scroll;
        app.rebuild(VIEWPORT);
    }

    let plain_pos = rect_of(&app, plain_trigger).center();
    app.pointer_move(plain_pos);
    app.rebuild(VIEWPORT);
    assert!(
        app.emitted_widgets()
            .contains(&unbound_widgets::WidgetCatalogId::ToolTip)
    );
    let plain_a11y = app
        .semantics
        .get(tip_node)
        .expect("plain demo tooltip must expose Tooltip semantic node");
    assert_eq!(plain_a11y.role, accesskit::Role::Tooltip);
    assert!(
        plain_a11y
            .label
            .contains(app.state.t("tooltip.demo.tr.plain")),
        "plain tooltip must use localized plain text, got {:?}",
        plain_a11y.label
    );

    let has_overlay_shell = app.scene.primitives.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
            && p.border_token_or_tex == u32::from(Token::FLYOUT_STROKE.raw())
            && (unbound_math::f16::unpack_radii(p.corner_radii)[0] - 4.0).abs() < 0.05
    });
    assert!(
        has_overlay_shell,
        "demo tooltip shell must resolve through unified overlay chrome (FLYOUT_STROKE + 4px radius)"
    );

    let rich_pos = rect_of(&app, rich_trigger).center();
    app.pointer_move(rich_pos);
    app.rebuild(VIEWPORT);
    let rich_a11y = app
        .semantics
        .get(tip_node)
        .expect("rich demo tooltip must expose Tooltip semantic node");
    assert_eq!(rich_a11y.role, accesskit::Role::Tooltip);
    assert!(
        rich_a11y
            .label
            .contains(app.state.t("tooltip.demo.center.title"))
            && rich_a11y
                .label
                .contains(app.state.t("tooltip.demo.center.desc"))
            && rich_a11y.label.contains("Space"),
        "rich tooltip a11y must include title, description and Kbd shortcut, got {:?}",
        rich_a11y.label
    );

    let (span_start, span_end) = app
        .node_spans()
        .get(&tip_node)
        .copied()
        .expect("demo tooltip must record primitive span");
    let tip_prims = &app.scene.primitives[span_start as usize..span_end as usize];
    assert!(
        !tip_prims
            .iter()
            .any(|p| p.border_token_or_tex == u32::from(Token::PRIMARY.raw())),
        "demo tooltip must never emit bright blue PRIMARY border"
    );
    assert!(
        tip_prims.iter().any(|p| {
            p.border_token_or_tex == u32::from(Token::FLYOUT_STROKE.raw())
                && (unbound_math::f16::unpack_radii(p.corner_radii)[0] - 4.0).abs() < 0.05
        }),
        "rich demo tooltip shell must resolve through unified overlay chrome (FLYOUT_STROKE + 4.0px radius)"
    );
    assert!(
        !tip_prims.iter().any(|p| {
            p.prim_type() == unbound_gpu::PrimType::RoundedRect
                && p.border_token_or_tex == u32::from(Token::CONTROL_STROKE.raw())
        }),
        "rich demo tooltip shortcut must use Plain variant without keycap RoundedRect boxes"
    );
    assert!(
        tip_prims.iter().any(|p| {
            p.prim_type() == unbound_gpu::PrimType::Glyph
                && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())
        }),
        "rich demo tooltip must render Plain shortcut and secondary description glyphs"
    );

    app.state.set_locale(unbound_app::Locale::ZhCn);
    app.rebuild(VIEWPORT);
    let rich_zh = app
        .semantics
        .get(tip_node)
        .expect("zh-CN rich demo tooltip must expose Tooltip semantic node");
    assert!(
        rich_zh
            .label
            .contains(app.state.t("tooltip.demo.center.title"))
            && rich_zh
                .label
                .contains(app.state.t("tooltip.demo.center.desc"))
            && rich_zh.label.contains(app.state.t("tooltip.placement.top")),
        "zh-CN rich tooltip must translate title, body and placement label, got {:?}",
        rich_zh.label
    );
}

#[test]
fn nav_view_scrollbar_supports_hover_expand_track_page_thumb_drag_and_compact_auto_hide() {
    use showcase::shell::{NAV_SCROLLBAR_THUMB_NODE, NAV_SCROLLBAR_TRACK_NODE};
    use unbound_theme::Token;
    use unbound_widgets::scroll::{SCROLLBAR_THUMB_IDLE_WIDTH, SCROLLBAR_THUMB_WIDTH};

    let mut app = app();
    app.nav_view.animations_enabled = false;
    app.nav_view.expanded_item_ids.extend([
        target::id(Target::NavLabGroup(0)),
        target::id(Target::NavLabGroup(1)),
    ]);
    app.rebuild(VIEWPORT);
    assert!(
        app.nav_view.scroll_max > 0.0,
        "expanded showcase navigation menu must overflow vertically"
    );

    let thumb_rect = rect_of(&app, NAV_SCROLLBAR_THUMB_NODE);
    let track_rect = rect_of(&app, NAV_SCROLLBAR_TRACK_NODE);
    assert!(
        track_rect.contains_rect(&thumb_rect),
        "nav scrollbar thumb hit must lie within track hit"
    );
    let find_thumb_width = |app: &App, track: Rect| -> f32 {
        app.scene
            .primitives
            .iter()
            .find(|p| {
                p.fill_token_or_uv == u32::from(Token::SCROLLBAR_THUMB.raw())
                    && p.local_pos[0] >= track.origin.x - 0.5
                    && p.local_pos[0] + p.size[0] <= track.max().x + 0.5
                    && p.local_pos[1] >= track.origin.y - 0.5
                    && p.local_pos[1] + p.size[1] <= track.max().y + 0.5
            })
            .expect("nav scrollbar thumb primitive must be emitted within track")
            .size[0]
    };
    assert!(
        (find_thumb_width(&app, track_rect) - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.05,
        "idle nav scrollbar thumb must render at 2px"
    );

    app.pointer_move(track_rect.center());
    assert!(app.nav_view.scrollbar_hovered);
    app.sync(VIEWPORT);
    assert!(
        (find_thumb_width(&app, track_rect) - SCROLLBAR_THUMB_WIDTH).abs() < 0.05,
        "hovering nav scrollbar must expand thumb to 6px"
    );

    app.pointer_move(Vec2::new(800.0, 200.0));
    assert!(!app.nav_view.scrollbar_hovered);
    app.sync(VIEWPORT);
    assert!(
        (find_thumb_width(&app, track_rect) - SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.05,
        "leaving nav scrollbar must collapse thumb back to 2px"
    );

    let page_before = app.state.active_page;
    let below_thumb = Vec2::new(track_rect.center().x, track_rect.center().y);
    app.pointer_down(below_thumb, 1.0);
    app.pointer_up(below_thumb, 1.1);
    app.sync(VIEWPORT);
    assert!(
        app.nav_view.scroll_offset > 0.0,
        "clicking nav scrollbar track below thumb must page down"
    );
    assert_eq!(
        app.state.active_page, page_before,
        "clicking nav scrollbar track must not activate underlying nav row"
    );

    let thumb_after_page = rect_of(&app, NAV_SCROLLBAR_THUMB_NODE);
    app.pointer_down(thumb_after_page.center(), 2.0);
    assert!(app.nav_view.scrollbar_drag.is_some());
    let offset_before_drag = app.nav_view.scroll_offset;
    app.pointer_move(Vec2::new(
        thumb_after_page.center().x,
        track_rect.max().y + 120.0,
    ));
    assert!(
        app.nav_view.scroll_offset > offset_before_drag,
        "dragging nav scrollbar thumb down must advance scroll offset"
    );
    app.pointer_up(
        Vec2::new(thumb_after_page.center().x, track_rect.max().y),
        2.1,
    );
    assert!(app.nav_view.scrollbar_drag.is_none());
    app.sync(VIEWPORT);

    let thumb_at_bottom = rect_of(&app, NAV_SCROLLBAR_THUMB_NODE);
    app.pointer_down(thumb_at_bottom.center(), 3.0);
    assert!(app.nav_view.scrollbar_drag.is_some());
    app.cancel_interactions();
    assert!(app.nav_view.scrollbar_drag.is_none());
    let offset_after_cancel = app.nav_view.scroll_offset;
    app.pointer_move(Vec2::new(thumb_at_bottom.center().x, track_rect.origin.y));
    assert_eq!(app.nav_view.scroll_offset, offset_after_cancel);

    let compact_vp = (900.0, 520.0);
    app.pointer_move(Vec2::new(500.0, 260.0));
    app.nav_view.scrollbar_recent_scroll_timer = 0.0;
    app.rebuild(compact_vp);
    assert!(app.nav_view.scroll_max > 0.0);
    assert!(
        !app.regions
            .iter()
            .any(|r| r.node == NAV_SCROLLBAR_THUMB_NODE || r.node == NAV_SCROLLBAR_TRACK_NODE),
        "compact collapsed showcase pane must hide scrollbar when unhovered"
    );

    let compact_pane_center = app.nav_layout.pane_rect.center();
    app.pointer_move(compact_pane_center);
    assert!(app.nav_view.pane_hovered);
    app.sync(compact_vp);
    assert!(
        app.regions
            .iter()
            .any(|r| r.node == NAV_SCROLLBAR_TRACK_NODE),
        "hovering compact collapsed showcase pane must reveal scrollbar track hit"
    );

    app.pointer_move(Vec2::new(500.0, 260.0));
    app.sync(compact_vp);
    assert!(
        !app.regions
            .iter()
            .any(|r| r.node == NAV_SCROLLBAR_THUMB_NODE || r.node == NAV_SCROLLBAR_TRACK_NODE),
        "leaving compact collapsed showcase pane must hide scrollbar again"
    );
}

#[test]
fn home_landing_uses_frameless_template_and_exposes_all_10_categories() {
    use showcase::pages::PageTemplate;
    use unbound_widgets::ControlCategory;

    let mut app = app();
    app.navigate(PageId::Home);
    app.rebuild(VIEWPORT);
    let layout = app.page_layout().expect("home page layout");
    assert_eq!(layout.template, PageTemplate::Landing);
    assert!(
        layout.cards.is_empty(),
        "home landing must not use ExampleCard chrome"
    );

    app.navigate_to_category(Some(ControlCategory::BasicInput));
    app.rebuild(VIEWPORT);
    let cat_layout = app.page_layout().expect("category hub layout");
    assert_eq!(cat_layout.template, PageTemplate::CategoryHub);
    assert!(cat_layout.cards.is_empty());
    assert_eq!(app.state.active_category, Some(ControlCategory::BasicInput));
}

#[test]
fn category_hub_and_single_control_detail_track_recents_and_favorites() {
    use unbound_widgets::{ControlClass, WidgetCatalogId};

    let mut app = app();
    app.navigate_to_category(None);
    app.state.control_origin_filter = Some(ControlClass::Exclusive);
    let filtered = showcase::pages::components::filtered_hub_controls(&app.state);
    assert_eq!(filtered.len(), unbound_widgets::EXCLUSIVE_COUNT);

    app.navigate_to_component(WidgetCatalogId::NodeGraph);
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.active_component, Some(WidgetCatalogId::NodeGraph));
    assert_eq!(
        app.state.recent_controls.front(),
        Some(&WidgetCatalogId::NodeGraph)
    );
    app.state.toggle_favorite(WidgetCatalogId::NodeGraph);
    assert!(app.state.is_favorite(WidgetCatalogId::NodeGraph));
}

#[test]
fn parity_inspector_uses_inspector_template_and_supports_view_modes() {
    use showcase::pages::PageTemplate;
    use showcase::pages::parity_report::{
        ParityCase, ParityReport, ParityStatus, ParityStatusFilter, ParityViewMode,
    };

    let mut app = app();
    app.state.demo.parity_report = Some(ParityReport {
        cases: vec![
            ParityCase {
                name: "Button_normal_light".into(),
                control: "Button".into(),
                state: "normal".into(),
                theme: "light".into(),
                backdrop: "solid".into(),
                mean_de: 0.3,
                p95_de: 0.8,
                p99_de: 1.0,
                over_limit_ratio: 0.0,
                intrinsic_matches: true,
                cache_hit: true,
                bbox_delta: [0; 4],
                status: ParityStatus::Pass,
                images: [None; 3],
                image_keys: [0; 3],
            },
            ParityCase {
                name: "Slider_hover_dark".into(),
                control: "Slider".into(),
                state: "hover".into(),
                theme: "dark".into(),
                backdrop: "mica".into(),
                mean_de: 5.2,
                p95_de: 9.4,
                p99_de: 11.0,
                over_limit_ratio: 0.12,
                intrinsic_matches: true,
                cache_hit: false,
                bbox_delta: [0; 4],
                status: ParityStatus::Fail,
                images: [None; 3],
                image_keys: [0; 3],
            },
        ],
        passed: 1,
        failed: 1,
        invalid: 0,
        exempt: 0,
        cache_hits: 1,
        error: None,
        hint: String::new(),
    });
    app.navigate(PageId::Parity);
    app.rebuild(VIEWPORT);

    let layout = app.page_layout().expect("parity layout");
    assert_eq!(layout.template, PageTemplate::Inspector);
    assert_eq!(
        app.state.parity_inspector.status_filter,
        ParityStatusFilter::Issues
    );
    assert_eq!(
        app.state.parity_inspector.view_mode,
        ParityViewMode::Curtain
    );

    let stage = app
        .state
        .parity_inspector
        .curtain_stage_rect
        .get()
        .expect("curtain stage rect");
    let target_x = stage.origin.x + stage.size.x * 0.72;
    let target_y = stage.origin.y + stage.size.y * 0.5;
    app.pointer_move(unbound_math::Vec2::new(target_x, target_y));
    assert!((app.state.parity_inspector.curtain_ratio - 0.72).abs() < 0.02);
}

#[test]
fn showcase_origin_badges_and_community_filter_match_canonical_provenance() {
    use unbound_widgets::{ControlClass, ControlOrigin, WidgetCatalogId};

    let mut app = app();
    app.navigate_to_category(None);
    app.state.control_origin_filter = Some(ControlClass::Community);
    let filtered = showcase::pages::components::filtered_hub_controls(&app.state);
    assert_eq!(filtered.len(), unbound_widgets::COMMUNITY_COUNT);
    assert!(filtered.contains(&WidgetCatalogId::SettingsCard));
    assert!(filtered.contains(&WidgetCatalogId::SettingsExpander));
    assert_eq!(
        showcase::pages::control_origin_badge(WidgetCatalogId::SettingsCard.origin()),
        ControlOrigin::WindowsCommunityToolkit.badge_label()
    );
    assert_eq!(
        showcase::pages::control_origin_badge(WidgetCatalogId::Button.origin()),
        ControlOrigin::WinUi3Official.badge_label()
    );
}

#[test]
fn sidebar_nav_mode_switch_and_origin_filtering_cover_all_implemented_controls() {
    use showcase::state::NavTreeMode;
    use showcase::target::{self, Target};
    use unbound_widgets::{ControlOrigin, WidgetCatalogId};

    let mut app = app();
    assert_eq!(app.state.nav_tree_mode, NavTreeMode::ByCategory);

    click_node(&mut app, target::id(Target::NavTreeModeToggle(1)));
    assert_eq!(app.state.nav_tree_mode, NavTreeMode::ByOrigin);

    click_node(
        &mut app,
        target::id(Target::NavOrigin(
            ControlOrigin::WindowsCommunityToolkit as u8,
        )),
    );
    assert_eq!(
        app.state.active_origin,
        Some(ControlOrigin::WindowsCommunityToolkit)
    );
    let wct_items = showcase::pages::components::filtered_hub_controls(&app.state);
    assert_eq!(
        wct_items.len(),
        WidgetCatalogId::ids_in_origin(ControlOrigin::WindowsCommunityToolkit).count()
    );

    click_node(&mut app, target::id(Target::NavTreeModeToggle(0)));
    assert_eq!(app.state.nav_tree_mode, NavTreeMode::ByCategory);
    app.navigate_to_category(None);
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::ControlOriginFilter(1)));
    let winui_items = showcase::pages::components::filtered_hub_controls(&app.state);
    assert_eq!(winui_items.len(), unbound_widgets::BASELINE_COUNT);

    let mut seen = rustc_hash::FxHashSet::default();
    for &id in WidgetCatalogId::ALL {
        app.navigate_to_component(id);
        app.rebuild(VIEWPORT);
        assert_eq!(app.state.active_component, Some(id));
        seen.extend(app.emitted_widgets().iter().copied());
    }
    assert_eq!(seen.len(), WidgetCatalogId::COUNT);
}

#[test]
fn planned_roadmap_toggle_and_placeholder_pages_keep_full_coverage() {
    use showcase::target::{self, Target};
    use unbound_widgets::{ControlRoadmap, WidgetCatalogId};

    let mut app = app();
    app.navigate_to_category(None);
    app.rebuild(VIEWPORT);
    assert!(app.state.include_planned_controls);
    assert_eq!(
        showcase::pages::components::filtered_hub_entries(&app.state).len(),
        WidgetCatalogId::COUNT + ControlRoadmap::COUNT
    );

    click_node(&mut app, target::id(Target::RoadmapFilterToggle(0)));
    assert!(!app.state.include_planned_controls);
    assert_eq!(
        showcase::pages::components::filtered_hub_entries(&app.state).len(),
        WidgetCatalogId::COUNT
    );
    let baseline_emitted = app.emitted_widgets().clone();

    click_node(&mut app, target::id(Target::RoadmapFilterToggle(1)));
    assert!(app.state.include_planned_controls);
    assert_eq!(
        showcase::pages::components::filtered_hub_entries(&app.state).len(),
        WidgetCatalogId::COUNT + ControlRoadmap::COUNT
    );
    assert!(
        app.emitted_widgets().is_subset(&baseline_emitted),
        "All Components with planned cards must not pollute emitted_widgets: {:?} vs baseline {:?}",
        app.emitted_widgets(),
        baseline_emitted
    );

    for (idx, _) in ControlRoadmap::ALL.iter().enumerate() {
        app.state.navigate_to_roadmap(idx);
        app.rebuild(VIEWPORT);
        assert_eq!(app.state.active_roadmap, Some(idx));
        assert!(app.state.active_component.is_none());
        assert!(
            app.emitted_widgets().is_subset(&baseline_emitted),
            "planned placeholder page {idx} must not pollute emitted_widgets: {:?} vs baseline {:?}",
            app.emitted_widgets(),
            baseline_emitted
        );
    }
}

#[test]
fn zero_impl_community_origins_visible_in_sidebar_and_all_components_by_default() {
    use showcase::pages::components::HubEntry;
    use showcase::state::NavTreeMode;
    use showcase::target::{self, Target};
    use unbound_widgets::navigation_view::NavigationViewRowKind;
    use unbound_widgets::{ControlOrigin, ControlRoadmap, WidgetCatalogId};

    const COMMUNITY_ORIGINS: [ControlOrigin; 5] = [
        ControlOrigin::DevWinUI,
        ControlOrigin::WinUITableView,
        ControlOrigin::WinUIEx,
        ControlOrigin::LiveCharts2,
        ControlOrigin::PowerToys,
    ];

    let mut app = app();
    assert!(
        app.state.include_planned_controls,
        "include_planned_controls must default to true"
    );

    app.navigate_to_category(None);
    app.rebuild(VIEWPORT);
    click_node(&mut app, target::id(Target::RoadmapFilterToggle(0)));
    let baseline_emitted = app.emitted_widgets().clone();
    click_node(&mut app, target::id(Target::RoadmapFilterToggle(1)));

    click_node(&mut app, target::id(Target::NavTreeModeToggle(1)));
    assert_eq!(app.state.nav_tree_mode, NavTreeMode::ByOrigin);

    let winui_impl = WidgetCatalogId::ids_in_origin(ControlOrigin::WinUi3Official).count();
    let winui_total = winui_impl + ControlRoadmap::by_origin(ControlOrigin::WinUi3Official).count();
    let winui_row_label = app
        .nav_layout
        .rows
        .iter()
        .find_map(|row| match &row.kind {
            NavigationViewRowKind::Item { item, .. }
                if item.id
                    == target::id(Target::NavOrigin(ControlOrigin::WinUi3Official as u8)) =>
            {
                Some(item.content.clone())
            }
            _ => None,
        })
        .expect("WinUI 3 origin group must exist in ByOrigin sidebar");
    assert_eq!(
        winui_row_label,
        format!(
            "{} ({winui_impl}/{winui_total})",
            ControlOrigin::WinUi3Official.badge_label()
        )
    );

    for origin in COMMUNITY_ORIGINS {
        click_node(&mut app, target::id(Target::NavTreeModeToggle(1)));
        let impl_count = WidgetCatalogId::ids_in_origin(origin).count();
        let planned_count = ControlRoadmap::by_origin(origin).count();
        let total = impl_count + planned_count;
        assert!(
            total > 0,
            "community origin {origin:?} must have implemented or roadmap entries"
        );
        let nav_id = target::id(Target::NavOrigin(origin as u8));
        let row_label = app
            .nav_layout
            .rows
            .iter()
            .find_map(|row| match &row.kind {
                NavigationViewRowKind::Item { item, .. } if item.id == nav_id => {
                    Some(item.content.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!("community origin {origin:?} must remain visible in ByOrigin sidebar")
            });
        assert_eq!(
            row_label,
            format!("{} ({impl_count}/{total})", origin.badge_label())
        );

        click_node(&mut app, nav_id);
        assert_eq!(app.state.active_origin, Some(origin));
        let expected_heading = format!("{} ({impl_count}/{total})", origin.label());
        assert!(
            app.semantics
                .iter()
                .any(|(_, node)| node.role == accesskit::Role::Heading
                    && node.label == expected_heading),
            "origin page heading for {origin:?} must equal {expected_heading:?}"
        );
        let entries = showcase::pages::components::filtered_hub_entries(&app.state);
        assert_eq!(entries.len(), total);
        let actual_impl = entries
            .iter()
            .filter(|entry| matches!(entry, HubEntry::Implemented(_)))
            .count();
        let actual_planned = entries
            .iter()
            .filter(|entry| matches!(entry, HubEntry::Planned(_)))
            .count();
        assert_eq!(actual_impl, impl_count);
        assert_eq!(actual_planned, planned_count);

        match entries[0] {
            HubEntry::Implemented(first_id) => {
                click_node(
                    &mut app,
                    target::id(Target::ContentNavComponent(first_id as u8)),
                );
                assert_eq!(app.state.active_component, Some(first_id));
                assert!(app.state.active_roadmap.is_none());
            }
            HubEntry::Planned(first_idx) => {
                click_node(
                    &mut app,
                    target::id(Target::ContentNavRoadmap(first_idx as u8)),
                );
                assert_eq!(app.state.active_roadmap, Some(first_idx));
                assert!(app.state.active_component.is_none());
                assert!(
                    app.emitted_widgets().is_subset(&baseline_emitted),
                    "planned detail page for {origin:?} must not pollute emitted_widgets: {:?} vs baseline {:?}",
                    app.emitted_widgets(),
                    baseline_emitted
                );
            }
        }
    }

    app.navigate_to_category(None);
    app.rebuild(VIEWPORT);
    for origin in COMMUNITY_ORIGINS {
        let pill_id = target::id(Target::ControlOriginFilter(origin as u8 + 1));
        assert!(
            app.regions.iter().any(|r| r.node == pill_id),
            "ControlOriginFilter pill for {origin:?} must be rendered in All Components"
        );
        click_node(&mut app, pill_id);
        let entries = showcase::pages::components::filtered_hub_entries(&app.state);
        let impl_count = WidgetCatalogId::ids_in_origin(origin).count();
        let planned_count = ControlRoadmap::by_origin(origin).count();
        assert_eq!(entries.len(), impl_count + planned_count);
        let actual_impl = entries
            .iter()
            .filter(|entry| matches!(entry, HubEntry::Implemented(_)))
            .count();
        let actual_planned = entries
            .iter()
            .filter(|entry| matches!(entry, HubEntry::Planned(_)))
            .count();
        assert_eq!(actual_impl, impl_count);
        assert_eq!(actual_planned, planned_count);
        match entries[0] {
            HubEntry::Implemented(first_id) => {
                click_node(
                    &mut app,
                    target::id(Target::ContentNavComponent(first_id as u8)),
                );
                assert_eq!(app.state.active_component, Some(first_id));
            }
            HubEntry::Planned(first_idx) => {
                click_node(
                    &mut app,
                    target::id(Target::ContentNavRoadmap(first_idx as u8)),
                );
                assert_eq!(app.state.active_roadmap, Some(first_idx));
            }
        }
        app.navigate_to_category(None);
        app.rebuild(VIEWPORT);
    }

    click_node(&mut app, target::id(Target::RoadmapFilterToggle(0)));
    assert!(!app.state.include_planned_controls);
    let impl_entries = showcase::pages::components::filtered_hub_entries(&app.state);
    assert_eq!(impl_entries.len(), WidgetCatalogId::COUNT);
    assert!(
        impl_entries
            .iter()
            .all(|entry| matches!(entry, HubEntry::Implemented(_)))
    );

    for origin in COMMUNITY_ORIGINS {
        let impl_count = WidgetCatalogId::ids_in_origin(origin).count();
        let nav_id = target::id(Target::NavOrigin(origin as u8));
        if impl_count == 0 {
            assert!(
                !app.nav_layout
                    .rows
                    .iter()
                    .any(|row| row.item_id() == Some(nav_id)),
                "zero-impl origin {origin:?} should be hidden when include_planned_controls is false"
            );
        } else {
            let row_label = app
                .nav_layout
                .rows
                .iter()
                .find_map(|row| match &row.kind {
                    NavigationViewRowKind::Item { item, .. } if item.id == nav_id => {
                        Some(item.content.clone())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!(
                        "implemented community origin {origin:?} must stay visible in Implemented Only mode"
                    )
                });
            assert_eq!(
                row_label,
                format!("{} ({impl_count})", origin.badge_label())
            );
        }
    }
    let winui_impl_only_label = app
        .nav_layout
        .rows
        .iter()
        .find_map(|row| match &row.kind {
            NavigationViewRowKind::Item { item, .. }
                if item.id
                    == target::id(Target::NavOrigin(ControlOrigin::WinUi3Official as u8)) =>
            {
                Some(item.content.clone())
            }
            _ => None,
        })
        .expect("WinUI 3 origin group must stay visible in Implemented Only mode");
    assert_eq!(
        winui_impl_only_label,
        format!(
            "{} ({winui_impl})",
            ControlOrigin::WinUi3Official.badge_label()
        )
    );
}

fn synthetic_parity_report(
    fail_count: usize,
    pass_count: usize,
) -> showcase::pages::parity_report::ParityReport {
    use showcase::pages::parity_report::{ParityCase, ParityReport, ParityStatus};

    let mut cases = Vec::with_capacity(fail_count + pass_count);
    for idx in 0..fail_count {
        cases.push(ParityCase {
            name: format!("ControlFail_{idx:02}_dark"),
            control: format!("ControlFail{idx:02}"),
            state: "hover".into(),
            theme: "dark".into(),
            backdrop: "mica".into(),
            mean_de: 5.0 + idx as f32 * 0.1,
            p95_de: 8.5,
            p99_de: 10.0,
            over_limit_ratio: 0.12,
            intrinsic_matches: true,
            cache_hit: false,
            bbox_delta: [0; 4],
            status: ParityStatus::Fail,
            images: [None; 3],
            image_keys: [0; 3],
        });
    }
    for idx in 0..pass_count {
        cases.push(ParityCase {
            name: format!("ControlPass_{idx:02}_light"),
            control: format!("ControlPass{idx:02}"),
            state: "normal".into(),
            theme: "light".into(),
            backdrop: "solid".into(),
            mean_de: 0.25,
            p95_de: 0.6,
            p99_de: 0.9,
            over_limit_ratio: 0.0,
            intrinsic_matches: true,
            cache_hit: true,
            bbox_delta: [0; 4],
            status: ParityStatus::Pass,
            images: [None; 3],
            image_keys: [0; 3],
        });
    }
    ParityReport {
        passed: pass_count,
        failed: fail_count,
        invalid: 0,
        exempt: 0,
        cache_hits: pass_count,
        cases,
        error: None,
        hint: String::new(),
    }
}

#[test]
fn parity_inspector_locks_viewport_without_outer_scrollbar() {
    use showcase::pages::PageTemplate;

    let mut app = app();
    app.state.demo.parity_report = Some(synthetic_parity_report(24, 6));
    app.navigate(PageId::Parity);

    for viewport in [VIEWPORT, (1280.0, 560.0)] {
        app.rebuild(viewport);
        let page = app.page_layout().expect("parity page layout");
        assert_eq!(page.template, PageTemplate::Inspector);
        assert!(
            page.content_height <= app.layout.content.size.y + 0.5,
            "parity page height {} must not exceed content viewport {} at {:?}",
            page.content_height,
            app.layout.content.size.y,
            viewport
        );
        assert!(
            !app.regions
                .iter()
                .any(|r| r.node == target::id(Target::ContentScrollbar)),
            "parity inspector must not emit an outer content scrollbar at {:?}",
            viewport
        );

        let stage_center = app
            .state
            .parity_inspector
            .curtain_stage_rect
            .get()
            .expect("curtain stage rect")
            .center();
        app.pointer_move(stage_center);
        app.wheel(-5.0);
        assert_eq!(
            app.state.content_scroll, 0.0,
            "outer content scroll must stay locked at 0 on parity inspector"
        );
    }
}

#[test]
fn parity_inspector_left_list_scrollbar_supports_drag_track_click_wheel_and_keyboard() {
    use showcase::pages::parity_report::{CASE_ROW_BASE, STATUS_FILTER_BASE};

    let mut app = app();
    app.state.demo.parity_report = Some(synthetic_parity_report(28, 2));
    app.navigate(PageId::Parity);
    app.rebuild(VIEWPORT);

    let bar_node = target::id(Target::ParityListScrollbar);
    let bar_hit = rect_of(&app, bar_node);
    let bar = app
        .state
        .parity_inspector
        .list_scrollbar
        .get()
        .expect("overflowing parity case list must expose scrollbar geometry");
    assert!(bar.max_scroll > 0.0);
    assert_eq!(app.state.parity_inspector.list_scroll, 0.0);

    let first_row = rect_of(
        &app,
        target::id(Target::Demo(PageId::Parity.index() as u8, 0, CASE_ROW_BASE)),
    );
    assert!(
        first_row.max().x <= bar_hit.origin.x + 0.5,
        "list row right edge {} must clear scrollbar hit left {}",
        first_row.max().x,
        bar_hit.origin.x
    );

    let grab = Vec2::new(bar_hit.center().x, bar.track.origin.y + 8.0);
    app.pointer_move(grab);
    app.pointer_down(grab, 0.0);
    let mut previous = 0.0;
    let bottom = bar.track.max().y - 2.0;
    for step in 1..=10 {
        let y = grab.y + (bottom - grab.y) * step as f32 / 10.0;
        app.pointer_move(Vec2::new(grab.x, y));
        let current = app.state.parity_inspector.list_scroll;
        assert!(
            current >= previous,
            "step {step}: scroll {current} must not move backward from {previous}"
        );
        assert!(current <= bar.max_scroll + 0.5);
        previous = current;
    }
    assert!(previous > bar.max_scroll * 0.8);
    app.pointer_up(Vec2::new(grab.x, bottom), 0.1);
    app.rebuild(VIEWPORT);
    let after_drag = app.state.parity_inspector.list_scroll;

    app.pointer_move(Vec2::new(grab.x, bar.track.origin.y + 4.0));
    assert!((app.state.parity_inspector.list_scroll - after_drag).abs() < 0.01);

    let above = Vec2::new(bar_hit.center().x, bar.track.origin.y + 2.0);
    app.pointer_move(above);
    app.pointer_down(above, 0.0);
    app.pointer_up(above, 0.1);
    app.rebuild(VIEWPORT);
    let after_jump = app.state.parity_inspector.list_scroll;
    assert!(
        after_jump < after_drag,
        "clicking track above thumb must jump upward: {after_drag} -> {after_jump}"
    );

    let pane = app
        .state
        .parity_inspector
        .list_pane_rect
        .get()
        .expect("list pane rect");
    app.pointer_move(pane.center());
    app.wheel(-4.0);
    let after_wheel_down = app.state.parity_inspector.list_scroll;
    assert!(after_wheel_down > after_jump);
    assert!(after_wheel_down <= bar.max_scroll + 0.5);
    app.wheel(100.0);
    assert_eq!(app.state.parity_inspector.list_scroll, 0.0);

    for _ in 0..20 {
        app.key(
            &PlatformKey::Named("ArrowDown".to_string()),
            Modifiers::default(),
        );
    }
    assert!(app.state.parity_inspector.list_scroll > 0.0);
    assert!(app.state.parity_inspector.list_scroll <= bar.max_scroll + 0.5);

    let pass_pill = target::id(Target::Demo(
        PageId::Parity.index() as u8,
        0,
        STATUS_FILTER_BASE + 5,
    ));
    click_node(&mut app, pass_pill);
    assert_eq!(app.state.parity_inspector.list_scroll, 0.0);
    assert!(app.state.parity_inspector.list_scrollbar.get().is_none());
    assert!(!app.regions.iter().any(|r| r.node == bar_node));
}

#[test]
fn sidebar_grouping_switcher_decouples_mode_from_navigation_and_syncs_planned() {
    use showcase::state::NavTreeMode;
    use unbound_app::Locale;
    use unbound_widgets::navigation_view::NavigationViewRowKind;
    use unbound_widgets::{ControlCategory, ControlRoadmap, WidgetCatalogId};

    let mut app = app();
    app.nav_view.animations_enabled = false;
    app.navigate_to_category(None);
    app.rebuild(VIEWPORT);

    let cat_toggle_id = target::id(Target::NavTreeModeToggle(0));
    let origin_toggle_id = target::id(Target::NavTreeModeToggle(1));
    for row in &app.nav_layout.rows {
        assert_ne!(
            row.item_id(),
            Some(cat_toggle_id),
            "NavTreeModeToggle(0) must not be a NavigationView menu item"
        );
        assert_ne!(
            row.item_id(),
            Some(origin_toggle_id),
            "NavTreeModeToggle(1) must not be a NavigationView menu item"
        );
        if let NavigationViewRowKind::Item { item, .. } = &row.kind {
            assert!(
                !item.content.contains("By Category") && !item.content.contains("By Origin"),
                "pseudo grouping menu item must be removed, found {:?}",
                item.content
            );
        }
    }

    let planned_off_id = target::id(Target::ControlPlannedToggle(0));
    let cat_rect = app
        .regions
        .iter()
        .find(|r| r.node == cat_toggle_id)
        .expect("Category segment must be rendered in sidebar switcher")
        .bounds;
    let origin_rect = app
        .regions
        .iter()
        .find(|r| r.node == origin_toggle_id)
        .expect("Origin segment must be rendered in sidebar switcher")
        .bounds;
    let planned_rect = app
        .regions
        .iter()
        .find(|r| r.node == planned_off_id)
        .expect("Sidebar Planned toggle must be rendered when include_planned_controls is true")
        .bounds;

    assert!(
        !cat_rect.intersects(&origin_rect),
        "Category and Origin segments must not overlap"
    );
    assert!(
        !origin_rect.intersects(&planned_rect),
        "Origin segment and Planned toggle must not overlap"
    );
    for btn_rect in [cat_rect, origin_rect, planned_rect] {
        assert!(
            btn_rect.max().y <= app.nav_layout.menu_viewport_rect.origin.y + 0.5,
            "sidebar switcher {btn_rect:?} must stay above NavigationView menu viewport {:?}",
            app.nav_layout.menu_viewport_rect
        );
        for row in &app.nav_layout.rows {
            assert!(
                !btn_rect.intersects(&row.rect),
                "sidebar switcher {btn_rect:?} must not overlap nav row {:?}",
                row.rect
            );
        }
    }

    app.navigate(PageId::Telemetry);
    app.rebuild(VIEWPORT);
    let expected_selected = Some(target::id(Target::Footer(0)));
    assert_eq!(app.nav_view.selected_item_id, expected_selected);

    click_node(&mut app, origin_toggle_id);
    assert_eq!(app.state.nav_tree_mode, NavTreeMode::ByOrigin);
    assert_eq!(app.state.active_page, PageId::Telemetry);
    assert_eq!(app.nav_view.selected_item_id, expected_selected);

    click_node(&mut app, cat_toggle_id);
    assert_eq!(app.state.nav_tree_mode, NavTreeMode::ByCategory);
    assert_eq!(app.state.active_page, PageId::Telemetry);
    assert_eq!(app.nav_view.selected_item_id, expected_selected);

    app.navigate_to_category(None);
    app.rebuild(VIEWPORT);
    assert!(app.state.include_planned_controls);

    let basic_cat_id = target::id(Target::NavCategory(
        ControlCategory::BasicInput.index() as u8
    ));
    let basic_impl = ControlCategory::BasicInput.controls().count();
    let basic_planned = ControlRoadmap::ALL
        .iter()
        .filter(|e| e.category == ControlCategory::BasicInput)
        .count();
    let basic_label_with_planned = app
        .nav_layout
        .rows
        .iter()
        .find_map(|row| match &row.kind {
            NavigationViewRowKind::Item { item, .. } if item.id == basic_cat_id => {
                Some(item.content.clone())
            }
            _ => None,
        })
        .expect("BasicInput category must exist in ByCategory sidebar");
    if basic_planned > 0 {
        assert!(
            basic_label_with_planned
                .ends_with(&format!("({basic_impl}/{})", basic_impl + basic_planned)),
            "category label should show impl/total count, got {basic_label_with_planned:?}"
        );
    }

    click_node(&mut app, planned_off_id);
    assert!(!app.state.include_planned_controls);
    assert_eq!(
        showcase::pages::components::filtered_hub_entries(&app.state).len(),
        WidgetCatalogId::COUNT
    );
    let basic_label_impl_only = app
        .nav_layout
        .rows
        .iter()
        .find_map(|row| match &row.kind {
            NavigationViewRowKind::Item { item, .. } if item.id == basic_cat_id => {
                Some(item.content.clone())
            }
            _ => None,
        })
        .expect("BasicInput category must exist in implemented-only mode");
    assert!(
        basic_label_impl_only.ends_with(&format!("({basic_impl})")),
        "category label should show implemented-only count, got {basic_label_impl_only:?}"
    );
    assert!(
        app.regions
            .iter()
            .any(|r| r.node == target::id(Target::ControlPlannedToggle(1))),
        "sidebar Planned toggle must expose enable target when off"
    );

    click_node(&mut app, target::id(Target::RoadmapFilterToggle(1)));
    assert!(app.state.include_planned_controls);
    assert_eq!(
        showcase::pages::components::filtered_hub_entries(&app.state).len(),
        WidgetCatalogId::COUNT + ControlRoadmap::COUNT
    );
    assert!(
        app.regions.iter().any(|r| r.node == planned_off_id),
        "sidebar Planned toggle must sync back to active state after content page toggle"
    );

    app.state.set_locale(Locale::ZhCn);
    app.rebuild(VIEWPORT);
    let zh_cat_rect = app
        .regions
        .iter()
        .find(|r| r.node == cat_toggle_id)
        .expect("zh Category segment")
        .bounds;
    let zh_origin_rect = app
        .regions
        .iter()
        .find(|r| r.node == origin_toggle_id)
        .expect("zh Origin segment")
        .bounds;
    let zh_planned_rect = app
        .regions
        .iter()
        .find(|r| r.node == planned_off_id)
        .expect("zh Planned toggle")
        .bounds;
    assert!(!zh_cat_rect.intersects(&zh_origin_rect));
    assert!(!zh_origin_rect.intersects(&zh_planned_rect));

    click_node(&mut app, target::id(Target::NavToggle));
    assert!(!app.nav_view.is_pane_open);
    assert!(!app.regions.iter().any(|r| r.node == cat_toggle_id));
    assert!(!app.regions.iter().any(|r| r.node == origin_toggle_id));
    assert!(!app.regions.iter().any(|r| r.node == planned_off_id));

    click_node(&mut app, target::id(Target::NavToggle));
    assert!(app.nav_view.is_pane_open);
    assert!(app.regions.iter().any(|r| r.node == cat_toggle_id));
    assert!(app.regions.iter().any(|r| r.node == origin_toggle_id));
    assert!(app.regions.iter().any(|r| r.node == planned_off_id));
}

#[test]
fn performance_hud_buttons_switch_mode_metric_corner_and_pause_without_closing() {
    let mut app = App::new();
    app.state.show_hud = true;
    app.rebuild((1440.0, 900.0));

    let hud_overlay = target::id(Target::HudOverlay);
    assert_eq!(
        app.state.perf.monitor_state.mode,
        unbound_widgets::PerformanceMonitorMode::Compact
    );

    app.click(unbound_widgets::toggle_button_key(hud_overlay), Vec2::ZERO);
    assert!(app.state.show_hud);
    assert_eq!(
        app.state.perf.monitor_state.mode,
        unbound_widgets::PerformanceMonitorMode::Standard
    );

    app.click(hud_overlay, Vec2::ZERO);
    assert!(app.state.show_hud);

    app.click(unbound_widgets::metric_tab_key(hud_overlay, 1), Vec2::ZERO);
    assert_eq!(
        app.state.perf.monitor_state.metric,
        unbound_widgets::PerformanceChartMetric::GpuTimeMs
    );

    app.click(unbound_widgets::pause_button_key(hud_overlay), Vec2::ZERO);
    assert!(app.state.perf.monitor_state.paused);

    let prev_corner = app.state.perf.monitor_state.corner;
    app.click(unbound_widgets::corner_button_key(hud_overlay), Vec2::ZERO);
    assert_ne!(app.state.perf.monitor_state.corner, prev_corner);

    app.click(unbound_widgets::expand_button_key(hud_overlay), Vec2::ZERO);
    assert_eq!(
        app.state.perf.monitor_state.mode,
        unbound_widgets::PerformanceMonitorMode::Expanded
    );
}

#[test]
fn showcase_devtools_top_inset_projected_tree_and_topbar_button() {
    let mut app = showcase::runtime_app::GalleryRuntime::new();
    app.set_external_diff(true);
    let mut rt = unbound_app::AppRuntime::new(app, Vec2::new(1440.0, 900.0));
    rt.set_glyph_base_layer(8);
    let _ = rt.frame(0.0);

    assert!(
        rt.devtools_state().top_inset >= showcase::layout_tree::TOP_BAR_HEIGHT,
        "showcase must report top_inset >= TOP_BAR_HEIGHT, got {}",
        rt.devtools_state().top_inset
    );

    let btn_rect = rt.application().shell().layout.devtools;
    assert!(btn_rect.size.x > 0.0 && btn_rect.size.y > 0.0);
    let center = btn_rect.center();
    rt.pointer_move(center);
    rt.pointer_down(center, unbound_input::PointerButton::Left);
    rt.pointer_up(center, unbound_input::PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);

    assert!(
        rt.inspector().enabled(),
        "clicking topbar Target::DevTools button must open UI DevTools"
    );
    let snap = rt
        .inspector()
        .last_snapshot()
        .expect("showcase DevTools snapshot must be built");
    assert!(
        snap.nodes.len() > 1,
        "showcase Elements tree must be populated via fallback projection, got {} node(s)",
        snap.nodes.len()
    );
}

#[test]
fn showcase_navigation_pane_forwards_overlay_surfaces_and_keeps_docked_transparent() {
    let mut app = showcase::runtime_app::GalleryRuntime::new();
    app.set_external_diff(true);

    let mut rt = unbound_app::AppRuntime::new(app, Vec2::new(1440.0, 900.0));
    rt.context_mut()
        .set_surface_style(unbound_theme::SurfaceStyle::Acrylic);
    rt.set_glyph_base_layer(8);
    let _ = rt.frame(0.0);
    assert!(
        !rt.scene()
            .backdrops
            .iter()
            .any(|b| b.preset == unbound_theme::AcrylicPreset::Pane),
        "docked Left NavigationView must stay transparent without Pane backdrop"
    );

    rt.resize(Vec2::new(720.0, 720.0));
    let _ = rt.frame(1.0 / 60.0);
    let toggle_rect = rt.application().shell().layout.nav_toggle;
    assert!(toggle_rect.size.x > 0.0 && toggle_rect.size.y > 0.0);
    let center = toggle_rect.center();
    rt.pointer_move(center);
    rt.pointer_down(center, unbound_input::PointerButton::Left);
    rt.pointer_up(center, unbound_input::PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.application().shell().nav_layout.overlay_rect.is_some(),
        "narrow viewport NavigationView toggle must open Overlay pane"
    );
    assert!(
        rt.scene()
            .backdrops
            .iter()
            .any(|b| b.preset == unbound_theme::AcrylicPreset::Pane),
        "expanded Overlay NavigationView must forward surfaces and emit Pane backdrop"
    );

    let shell = rt.application().shell();
    let row = shell
        .nav_layout
        .rows
        .iter()
        .find(|r| r.item_id().is_some())
        .expect("expanded Overlay NavigationView must contain at least one menu item row");
    let item_id = row.item_id().expect("row must have item_id");
    let &(start, end) = shell
        .node_spans()
        .get(&item_id)
        .expect("nav item must have an exact node_span entry");
    assert!(
        start < end && (end as usize) <= shell.scene.primitives.len(),
        "nav item span [{start}, {end}) must lie within shell.scene.primitives (len={})",
        shell.scene.primitives.len()
    );
    let first_prim = shell.scene.primitives[start as usize];
    assert!(
        (first_prim.local_pos[0] - row.rect.origin.x).abs() < 0.5
            && (first_prim.local_pos[1] - row.rect.origin.y).abs() < 0.5
            && (first_prim.size[0] - row.rect.size.x).abs() < 0.5
            && (first_prim.size[1] - row.rect.size.y).abs() < 0.5,
        "nav item span start primitive must match row rect {:?}, got pos={:?} size={:?}",
        row.rect,
        first_prim.local_pos,
        first_prim.size
    );
}

#[test]
fn overlays_resizable_popups_demo_supports_anchored_flyout_symmetric_modal_and_scopes() {
    use showcase::pages::layout::{
        RESIZABLE_FLYOUT_DEFAULT_SIZE, RESIZABLE_FLYOUT_KEY, RESIZABLE_MODAL_DEFAULT_SIZE,
        RESIZABLE_MODAL_KEY, RESIZABLE_POPUPS_CARD, RESIZABLE_RELEASE_SCOPED_PART,
        encode_resizable_handle_part, resizable_flyout_spec, resizable_modal_spec,
    };
    use unbound_app::ResizeHandle;

    const OVERLAYS_VIEWPORT: (f32, f32) = (1440.0, 1600.0);
    let mut app = app();
    app.navigate(PageId::Overlays);
    app.rebuild(OVERLAYS_VIEWPORT);
    let page_idx = PageId::Overlays.index() as u8;

    let flyout_tl = target::id(Target::Demo(
        page_idx,
        RESIZABLE_POPUPS_CARD,
        encode_resizable_handle_part(false, ResizeHandle::TopLeft),
    ));
    let flyout_right = target::id(Target::Demo(
        page_idx,
        RESIZABLE_POPUPS_CARD,
        encode_resizable_handle_part(false, ResizeHandle::Right),
    ));
    let modal_right = target::id(Target::Demo(
        page_idx,
        RESIZABLE_POPUPS_CARD,
        encode_resizable_handle_part(true, ResizeHandle::Right),
    ));

    assert!(
        app.regions.iter().any(|r| r.node == flyout_tl),
        "anchored TopEnd flyout must register TopLeft free handle"
    );
    assert!(
        !app.regions.iter().any(|r| r.node == flyout_right),
        "anchored TopEnd flyout must lock Right edge and not register Right handle"
    );
    assert!(
        app.regions.iter().any(|r| r.node == modal_right),
        "centered StandardModal must register 8-way handles including Right"
    );

    let start = rect_of(&app, flyout_tl).center();
    app.pointer_down(start, 0.0);
    app.pointer_move(start + Vec2::new(-30.0, -20.0));
    assert!(app.state.demo.resizable_popups.session.is_dragging());
    assert!(
        !app.state.demo.resizable_popups.store.is_persistent_dirty(),
        "preview drag must not mark persistent popup sizes dirty"
    );
    app.pointer_up(start + Vec2::new(-30.0, -20.0), 0.1);
    app.rebuild(OVERLAYS_VIEWPORT);

    let flyout_spec = resizable_flyout_spec(3);
    let committed_flyout = app
        .state
        .demo
        .resizable_popups
        .store
        .get(RESIZABLE_FLYOUT_KEY, &flyout_spec.scope)
        .expect("committed flyout desired_size must be stored in Persistent scope");
    assert!(
        committed_flyout
            .width
            .is_some_and(|w| (w - (RESIZABLE_FLYOUT_DEFAULT_SIZE.x + 30.0)).abs() < 0.5)
    );
    assert!(
        committed_flyout
            .height
            .is_some_and(|h| (h - (RESIZABLE_FLYOUT_DEFAULT_SIZE.y + 20.0)).abs() < 0.5)
    );
    assert!(app.state.demo.resizable_popups.store.is_persistent_dirty());

    app.double_click_demo(Target::Demo(
        page_idx,
        RESIZABLE_POPUPS_CARD,
        encode_resizable_handle_part(false, ResizeHandle::TopLeft),
    ));
    assert!(
        app.state
            .demo
            .resizable_popups
            .store
            .get(RESIZABLE_FLYOUT_KEY, &flyout_spec.scope)
            .is_none(),
        "double-click handle must reset stored desired_size"
    );
    assert_eq!(app.state.demo.resizable_popups.reset_count, 1);

    let modal_start = rect_of(&app, modal_right).center();
    app.pointer_down(modal_start, 0.2);
    app.pointer_move(modal_start + Vec2::new(20.0, 0.0));
    app.pointer_up(modal_start + Vec2::new(20.0, 0.0), 0.3);
    let modal_spec = resizable_modal_spec(3);
    let committed_modal = app
        .state
        .demo
        .resizable_popups
        .store
        .get(RESIZABLE_MODAL_KEY, &modal_spec.scope)
        .expect("committed modal desired_size must be stored");
    assert!(
        committed_modal
            .width
            .is_some_and(|w| (w - (RESIZABLE_MODAL_DEFAULT_SIZE.x + 40.0)).abs() < 0.5)
    );

    app.state
        .set_knob(PageId::Overlays, RESIZABLE_POPUPS_CARD as usize, 0, 1.0);
    app.rebuild(OVERLAYS_VIEWPORT);
    let scoped_spec = resizable_flyout_spec(1);
    app.state.demo.resizable_popups.store.set(
        RESIZABLE_FLYOUT_KEY,
        &scoped_spec.scope,
        unbound_app::AxisDesiredSize::both(280.0, 180.0),
    );
    assert!(
        app.state
            .demo
            .resizable_popups
            .store
            .get(RESIZABLE_FLYOUT_KEY, &scoped_spec.scope)
            .is_some()
    );
    let release_btn = target::id(Target::Demo(
        page_idx,
        RESIZABLE_POPUPS_CARD,
        RESIZABLE_RELEASE_SCOPED_PART,
    ));
    let release_pos = rect_of(&app, release_btn).center();
    app.click(release_btn, release_pos);
    assert!(
        app.state
            .demo
            .resizable_popups
            .store
            .get(RESIZABLE_FLYOUT_KEY, &scoped_spec.scope)
            .is_none(),
        "Release Scoped button must cascade-clear Scoped(#1) popup sizes"
    );
}

fn runtime_region_rect(app: &showcase::shell::GalleryApp, node: u64) -> unbound_math::Rect {
    app.regions
        .iter()
        .rev()
        .find(|r| r.node == node)
        .map(|r| r.bounds)
        .unwrap_or_else(|| panic!("node {node:#x} missing from GalleryApp hit regions"))
}

#[test]
fn settings_page_visible_single_wide_sidebar_and_backdrop_z_order() {
    use showcase::shell::GalleryApp;
    use unbound_app::AppRuntime;
    use unbound_theme::Token;

    let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    assert!(
        rt.app().nav_view.is_pane_open,
        "outer NavigationView must start expanded on wide Home viewport"
    );
    assert!(
        rt.app().layout.nav.size.x > 100.0,
        "expanded outer nav pane width should exceed 100px, got {}",
        rt.app().layout.nav.size.x
    );

    rt.application_mut().navigate(PageId::Settings);
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert!(
        !rt.app().nav_view.is_pane_open,
        "entering Settings must collapse outer NavigationView (ADR-0114 §6)"
    );
    assert!(
        rt.app().layout.nav.size.x <= 56.0,
        "collapsed outer nav pane on Settings must stay compact icon rail, got {}",
        rt.app().layout.nav.size.x
    );

    let nav_bg_idx = rt
        .app()
        .scene
        .primitives
        .iter()
        .position(|p| {
            p.fill_token_or_uv == u32::from(Token::NAV_CONTENT_BG.raw())
                || p.fill_token_or_uv == u32::from(Token::SURFACE.raw())
        })
        .expect("scene must emit Token::NAV_CONTENT_BG or Token::SURFACE backdrop primitive");
    let theme_span_start = rt
        .app()
        .node_spans()
        .get(&target::id(Target::Theme(0)))
        .expect("top bar theme button must have a primitive span")
        .0 as usize;
    assert!(
        nav_bg_idx < theme_span_start,
        "NAV_CONTENT_BG (idx={nav_bg_idx}) must be emitted before top bar (start={theme_span_start})"
    );

    let content_rect = rt.app().layout.content;
    let visible_settings_prims = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| {
            p.opacity() > 0.5
                && p.size[0] > 4.0
                && p.size[1] > 4.0
                && p.local_pos[0] >= content_rect.origin.x
                && p.local_pos[1] >= content_rect.origin.y
        })
        .count();
    assert!(
        visible_settings_prims >= 20,
        "Settings page must emit visible body primitives without manual tick, got {visible_settings_prims}"
    );

    rt.application_mut().navigate(PageId::Home);
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert!(
        rt.app().nav_view.is_pane_open,
        "leaving Settings must restore previous expanded state of outer NavigationView"
    );
    assert!(
        rt.app().layout.nav.size.x > 100.0,
        "restored outer nav pane width should exceed 100px, got {}",
        rt.app().layout.nav.size.x
    );

    let toggle_pos = runtime_region_rect(rt.app(), target::id(Target::NavToggle)).center();
    let _ = rt.pointer_move(toggle_pos);
    let _ = rt.pointer_down(toggle_pos, unbound_input::PointerButton::Left);
    let _ = rt.pointer_up(toggle_pos, unbound_input::PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(!rt.app().nav_view.is_pane_open);

    rt.application_mut().navigate(PageId::Settings);
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert!(!rt.app().nav_view.is_pane_open);

    rt.application_mut().navigate(PageId::Home);
    rt.invalidate();
    let _ = rt.frame(0.0);
    assert!(
        !rt.app().nav_view.is_pane_open,
        "leaving Settings must preserve pre-existing collapsed state"
    );
}

#[test]
fn top_bar_zoom_bidirectional_sync_and_steady_state_idempotency() {
    use showcase::shell::GalleryApp;
    use unbound_app::{AppEvent, AppRuntime, DirtyFlags};

    let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);
    assert!((rt.context().ui_scale - 1.0).abs() < 1e-4);

    let zoom_menu_pos = runtime_region_rect(rt.app(), target::id(Target::ZoomMenu)).center();
    let _ = rt.pointer_move(zoom_menu_pos);
    let _ = rt.pointer_down(zoom_menu_pos, unbound_input::PointerButton::Left);
    let _ = rt.pointer_up(zoom_menu_pos, unbound_input::PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(rt.app().state.zoom_dropdown_open);

    let zoom_150_pos = runtime_region_rect(rt.app(), target::id(Target::Zoom(2))).center();
    let _ = rt.pointer_move(zoom_150_pos);
    let _ = rt.pointer_down(zoom_150_pos, unbound_input::PointerButton::Left);
    let _ = rt.pointer_up(zoom_150_pos, unbound_input::PointerButton::Left);
    let _ = rt.frame(0.0);

    assert!((rt.context().ui_scale - 1.5).abs() < 1e-4);
    assert_eq!(rt.app().state.zoom_step, 2);
    assert!(
        (rt.app()
            .state
            .settings_controller
            .store()
            .builtin()
            .display
            .ui_scale
            - 1.5)
            .abs()
            < 1e-4
    );
    assert!(
        rt.context().scale_osd_remaining > 0.0,
        "changing zoom from top bar must trigger scale OSD"
    );

    for _ in 0..30 {
        let _ = rt.dispatch(AppEvent::Tick { dt: 0.2 });
        let _ = rt.frame(0.2);
    }
    assert!(
        rt.context().scale_osd_remaining <= 1e-4,
        "scale OSD must decay cleanly without re-triggering on steady-state frames"
    );
    let idle_dirty = rt.dispatch(AppEvent::Tick { dt: 0.016 });
    assert!(
        !idle_dirty.contains(DirtyFlags::LAYOUT),
        "steady-state tick with unchanged zoom must not trigger LAYOUT, got {idle_dirty:?}"
    );
    assert!(rt.context().scale_osd_remaining <= 1e-4);

    let _ = rt.dispatch(AppEvent::UiScaleChanged { scale: 1.25 });
    let _ = rt.frame(0.0);
    assert!((rt.context().ui_scale - 1.25).abs() < 1e-4);
    assert_eq!(rt.app().state.custom_ui_scale, Some(1.25));
    assert_eq!(rt.app().state.zoom_step, 1);
    assert!(
        (rt.app()
            .state
            .settings_controller
            .store()
            .builtin()
            .display
            .ui_scale
            - 1.25)
            .abs()
            < 1e-4
    );
}

#[test]
fn top_bar_four_state_theme_toggle_32px_and_high_contrast_backdrop_suspension() {
    use showcase::shell::GalleryApp;
    use unbound_app::AppRuntime;
    use unbound_backdrop::MaterialKind;
    use unbound_platform::WindowBackdropMaterial;
    use unbound_theme::ThemePreference;

    let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    let wide_rect = runtime_region_rect(rt.app(), target::id(Target::Theme(0)));
    assert!(
        (wide_rect.size.x - 32.0).abs() < 0.5 && (wide_rect.size.y - 32.0).abs() < 0.5,
        "wide top bar theme toggle must be 32x32, got {wide_rect:?}"
    );
    assert!(
        !rt.app()
            .regions
            .iter()
            .any(|r| r.node == target::id(Target::Theme(1))
                || r.node == target::id(Target::Theme(2))),
        "wide top bar must not emit squeezed segmented Theme(1)/Theme(2) targets"
    );

    let persisted_backdrop =
        unbound_settings::store_backdrop_preference(rt.app().state.settings_controller.store());
    assert_eq!(
        showcase::pages::settings::current_theme_preference(&rt.app().state),
        ThemePreference::System
    );
    assert_eq!(rt.app().state.theme, ThemeKind::Dark);
    assert_eq!(rt.context().theme, ThemeKind::Dark);

    let click_theme = |rt: &mut AppRuntime<GalleryApp>| {
        let _ = rt.frame(1.0);
        let pos = runtime_region_rect(rt.app(), target::id(Target::Theme(0))).center();
        let _ = rt.pointer_move(pos);
        let _ = rt.pointer_down(pos, unbound_input::PointerButton::Left);
        let _ = rt.pointer_up(pos, unbound_input::PointerButton::Left);
        let _ = rt.frame(0.0);
    };

    click_theme(&mut rt);
    assert_eq!(
        showcase::pages::settings::current_theme_preference(&rt.app().state),
        ThemePreference::HighContrast
    );
    assert_eq!(rt.app().state.theme, ThemeKind::HighContrast);
    assert_eq!(rt.context().theme, ThemeKind::HighContrast);
    assert_eq!(
        rt.app().state.backdrop_selection.material,
        MaterialKind::None,
        "HighContrast must suspend showcase backdrop material (ADR-0091)"
    );
    assert_eq!(
        rt.context().backdrop(),
        Some(WindowBackdropMaterial::None),
        "HighContrast must suspend window backdrop (ADR-0091)"
    );
    assert_eq!(
        unbound_settings::store_backdrop_preference(rt.app().state.settings_controller.store()),
        persisted_backdrop,
        "HighContrast suspension must not overwrite persisted backdrop preference"
    );

    let mut tooltip_app = app();
    click_node(&mut tooltip_app, target::id(Target::Theme(0)));
    assert_eq!(tooltip_app.state.theme, ThemeKind::HighContrast);
    let hc_tooltip =
        hover_and_expect_tooltip(&mut tooltip_app, VIEWPORT, target::id(Target::Theme(0)));
    assert_eq!(
        hc_tooltip,
        tooltip_app.state.t("tooltip.theme.cycle_high_contrast")
    );

    click_theme(&mut rt);
    assert_eq!(
        showcase::pages::settings::current_theme_preference(&rt.app().state),
        ThemePreference::Light
    );
    assert_eq!(rt.app().state.theme, ThemeKind::Light);
    assert_eq!(rt.context().theme, ThemeKind::Light);
    assert_ne!(
        rt.app().state.backdrop_selection.material,
        MaterialKind::None,
        "leaving HighContrast must restore persisted backdrop material"
    );

    click_theme(&mut rt);
    assert_eq!(
        showcase::pages::settings::current_theme_preference(&rt.app().state),
        ThemePreference::Dark
    );
    assert_eq!(rt.app().state.theme, ThemeKind::Dark);
    assert_eq!(rt.context().theme, ThemeKind::Dark);

    click_theme(&mut rt);
    assert_eq!(
        showcase::pages::settings::current_theme_preference(&rt.app().state),
        ThemePreference::System
    );
    assert_eq!(rt.app().state.theme, ThemeKind::Dark);
    assert_eq!(rt.context().theme, ThemeKind::Dark);

    let mut compact_app = App::new();
    compact_app.rebuild((720.0, 600.0));
    let compact_rect = rect_of(&compact_app, target::id(Target::Theme(0)));
    assert!(
        (compact_rect.size.x - 32.0).abs() < 0.5 && (compact_rect.size.y - 32.0).abs() < 0.5,
        "compact top bar theme toggle must also be 32x32, got {compact_rect:?}"
    );
}

#[test]
fn showcase_overlays_use_official_primitives_z_bands_and_ordered_escape() {
    let mut app = App::new();
    app.rebuild(VIEWPORT);

    app.state.lang_dropdown_open = true;
    app.rebuild(VIEWPORT);
    use unbound_widgets::WidgetCatalogId;
    assert!(
        app.emitted_widgets().contains(&WidgetCatalogId::MenuFlyout),
        "top-bar language dropdown must emit MenuFlyout"
    );
    let lang_item_node = target::id(Target::Lang(0));
    let lang_hit = app
        .regions
        .iter()
        .find(|r| r.node == lang_item_node)
        .expect("language menu item hit region must exist");
    assert!(
        lang_hit.z >= u32::from(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE),
        "language dropdown hit z must lie in LayerTier::TransientPopup, got {}",
        lang_hit.z
    );

    app.state.lang_dropdown_open = false;
    app.navigate(PageId::Overlays);
    app.state.demo.modal_open = true;
    app.state.demo.dropdown_open = true;
    app.rebuild(VIEWPORT);
    assert!(app.emitted_widgets().contains(&WidgetCatalogId::MenuFlyout));
    assert!(
        app.emitted_widgets()
            .contains(&WidgetCatalogId::ContentDialog)
    );

    let page_idx = PageId::Overlays.index() as u8;
    let menu_item_node = target::id(Target::Demo(page_idx, 0, 10));
    let menu_hit = app
        .regions
        .iter()
        .find(|r| r.node == menu_item_node)
        .expect("layout overlay menu item hit region must exist");
    assert!(
        menu_hit.z >= u32::from(unbound_abi::LayerTier::TRANSIENT_POPUP_BASE),
        "layout dropdown hit z must lie in LayerTier::TransientPopup, got {}",
        menu_hit.z
    );
    let cancel_node = target::id(Target::Demo(page_idx, 0, 20));
    let cancel_hit = app
        .regions
        .iter()
        .find(|r| r.node == cancel_node)
        .expect("layout modal Cancel hit region must exist");
    assert!(
        cancel_hit.z >= u32::from(unbound_abi::LayerTier::MODAL_STACK_BASE),
        "layout modal action hit z must lie in LayerTier::ModalStack, got {}",
        cancel_hit.z
    );

    app.key(
        &PlatformKey::Named("Escape".to_string()),
        Modifiers::default(),
    );
    assert!(!app.state.demo.dropdown_open);
    assert!(app.state.demo.modal_open);

    app.key(
        &PlatformKey::Named("Escape".to_string()),
        Modifiers::default(),
    );
    assert!(!app.state.demo.modal_open);
}

#[test]
fn editor_menu_and_search_box_render_plain_shortcuts_with_left_aligned_column() {
    use unbound_gpu::PrimType;
    use unbound_theme::Token;

    let mut app = app();
    app.rebuild(VIEWPORT);

    let search_node = target::id(Target::Search);
    let search_rect = rect_of(&app, search_node);
    let (s_start, s_end) = app
        .node_spans()
        .get(&search_node)
        .copied()
        .expect("search box must record primitive span");
    let search_prims = &app.scene.primitives[s_start as usize..s_end as usize];
    let right_half_x = search_rect.origin.x + search_rect.size.x * 0.5;
    assert!(
        !search_prims.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.local_pos[0] >= right_half_x
                && p.border_token_or_tex == u32::from(Token::CONTROL_STROKE.raw())
        }),
        "search box Plain shortcut must not emit CONTROL_STROKE keycap RoundedRect"
    );
    assert!(
        search_prims.iter().any(|p| {
            p.prim_type() == PrimType::Curve
                && p.local_pos[0] >= right_half_x
                && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())
        }),
        "search box Plain shortcut must emit TEXT_SECONDARY '+' connector curve"
    );
    assert!(
        search_prims.iter().any(|p| {
            p.prim_type() == PrimType::Glyph
                && p.local_pos[0] >= right_half_x
                && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())
        }),
        "search box Plain shortcut must emit TEXT_SECONDARY glyphs"
    );

    let mut app = search_with_text("abc");
    app.key(
        &PlatformKey::Character("a".to_string()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    app.runtime.context().clipboard_set("xyz");
    app.rebuild(VIEWPORT);
    assert_eq!(
        app.state.search.edit.selected_text(),
        Some("abc"),
        "Ctrl+A must keep all text selected before opening editor menu"
    );
    let prim_count_before_menu = app.scene.primitives.len();

    let anchor = rect_of(&app, target::id(Target::Search)).center();
    app.open_editor_menu(Target::Search, anchor, true);
    app.rebuild(VIEWPORT);
    assert!(app.editor_menu_open());
    assert_eq!(
        app.state.search.edit.selected_text(),
        Some("abc"),
        "opening editor menu on selection must preserve selection so Cut/Copy stay enabled"
    );

    assert!(
        app.scene.primitives.len() > prim_count_before_menu,
        "editor context menu must append primitives to scene"
    );
    let menu_prims = &app.scene.primitives[prim_count_before_menu..];
    let item_rects: Vec<Rect> = [0u8, 1, 2, 4]
        .into_iter()
        .map(|idx| rect_of(&app, target::id(Target::EditorMenuItem(idx))))
        .collect();
    assert!(
        !menu_prims.iter().any(|p| {
            p.prim_type() == PrimType::RoundedRect
                && p.border_token_or_tex == u32::from(Token::CONTROL_STROKE.raw())
                && item_rects.iter().any(|r| {
                    p.local_pos[0] >= r.origin.x
                        && p.local_pos[0] <= r.max().x
                        && p.local_pos[1] >= r.origin.y
                        && p.local_pos[1] <= r.max().y
                })
        }),
        "editor context menu shortcuts must use Plain variant without CONTROL_STROKE keycap boxes"
    );

    let mut shortcut_xs = Vec::new();
    for r in &item_rects {
        let min_x = menu_prims
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::Glyph
                    && p.fill_token_or_uv == u32::from(Token::TEXT_SECONDARY.raw())
                    && p.local_pos[0] >= r.origin.x + r.size.x * 0.5
                    && p.local_pos[0] <= r.max().x
                    && p.local_pos[1] >= r.origin.y
                    && p.local_pos[1] <= r.max().y
            })
            .map(|p| p.local_pos[0])
            .reduce(f32::min)
            .expect("each enabled editor menu row must emit Plain TEXT_SECONDARY shortcut glyphs");
        shortcut_xs.push(min_x);
    }
    let first_x = shortcut_xs[0];
    for (idx, x) in shortcut_xs.iter().enumerate() {
        assert!(
            (*x - first_x).abs() < 0.05,
            "editor menu row #{idx} shortcut column origin.x must align with row #0: {shortcut_xs:?}"
        );
    }
}

#[test]
fn settings_page_locks_compact_rail_and_nav_toggle_returns_to_previous_page() {
    let mut app = app();
    assert!(app.nav_view.is_pane_open);
    app.navigate(PageId::ListView);
    app.rebuild(VIEWPORT);

    app.navigate(PageId::Settings);
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.active_page, PageId::Settings);
    assert!(
        !app.nav_view.is_pane_open,
        "Settings page must keep outer NavigationView collapsed to compact rail"
    );
    assert!(
        app.semantics
            .iter()
            .all(|(_, node)| node.label != "SidebarGroupingSwitcher"),
        "Settings page must hide SidebarGroupingSwitcher"
    );

    app.nav_view.is_pane_open = true;
    app.rebuild(VIEWPORT);
    assert!(!app.nav_view.is_pane_open);

    let toggle_id = target::id(Target::NavToggle);
    app.pointer_move(rect_of(&app, toggle_id).center());
    app.rebuild(VIEWPORT);
    let _ = app.tick(0.5);
    app.rebuild(VIEWPORT);
    let back_tip = app
        .semantics
        .iter()
        .find(|(_, node)| node.role == accesskit::Role::Tooltip)
        .map(|(_, node)| node.label.clone())
        .expect("NavToggle hover on Settings page must show return tooltip");
    assert_eq!(back_tip, app.state.t("tooltip.nav_toggle.back"));

    click_node(&mut app, toggle_id);
    app.rebuild(VIEWPORT);
    assert_eq!(app.state.active_page, PageId::ListView);
    assert!(app.nav_view.is_pane_open);

    let mut direct_app = self::app();
    direct_app.state.active_page = PageId::Settings;
    direct_app.rebuild(VIEWPORT);
    assert!(!direct_app.nav_view.is_pane_open);
    click_node(&mut direct_app, toggle_id);
    direct_app.rebuild(VIEWPORT);
    assert_eq!(direct_app.state.active_page, PageId::Home);
}

#[test]
fn collapsed_lab_groups_default_closed_and_footer_is_exclusive() {
    use showcase::shell::sidebar_all_targets;

    let app = app();
    let targets = sidebar_all_targets();
    assert!(targets.contains(&Target::NavLabGroup(0)));
    assert!(targets.contains(&Target::NavLabGroup(1)));
    assert!(
        !app.nav_view
            .expanded_item_ids
            .contains(&target::id(Target::NavLabGroup(0))),
        "Design Guidance group must default to collapsed"
    );
    assert!(
        !app.nav_view
            .expanded_item_ids
            .contains(&target::id(Target::NavLabGroup(1))),
        "Feature Labs group must default to collapsed"
    );
    assert!(!targets.contains(&Target::NavPage(PageId::Settings.index() as u8)));
    assert!(!targets.contains(&Target::NavPage(PageId::Telemetry.index() as u8)));
    assert!(targets.contains(&Target::Footer(0)));
    assert!(targets.contains(&Target::Footer(1)));
}

#[test]
fn top_bar_title_and_breadcrumb_never_overlap_across_viewports() {
    use showcase::shell::compute_top_bar_breadcrumb_rects;

    let (title, crumb) = compute_top_bar_breadcrumb_rects(150.0, 460.0, true, true);
    let title_rect = title.expect("wide viewport must show app title");
    let (sep_rect, crumb_rect) = crumb.expect("wide viewport must show breadcrumb when space fits");
    assert!(title_rect.max().x < sep_rect.origin.x);
    assert!(sep_rect.max().x < crumb_rect.origin.x);
    assert!(crumb_rect.max().x <= 460.0);

    let (home_title, home_crumb) = compute_top_bar_breadcrumb_rects(150.0, 460.0, true, false);
    assert!(home_title.is_some());
    assert!(home_crumb.is_none());

    let (mid_title, mid_crumb) = compute_top_bar_breadcrumb_rects(150.0, 380.0, false, true);
    assert!(mid_title.is_some());
    assert!(mid_crumb.is_none());

    let (narrow_title, narrow_crumb) = compute_top_bar_breadcrumb_rects(190.0, 220.0, true, true);
    let narrow_title_rect = narrow_title.expect("narrow viewport keeps clipped title");
    assert!(narrow_title_rect.max().x <= 220.0);
    assert!(narrow_crumb.is_none());
}
