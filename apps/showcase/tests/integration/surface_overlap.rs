//! Showcase 帧级同色背景重叠门禁回归测试（ADR-0132 / #1874）。
//!
//! 直接复用 `unbound_app::testing::assert_frame_no_same_color_surface_overlap` 跨仓门禁，
//! 在 Dark / Light 双主题下逐页审计真实 Showcase 场景，拦截任意大面积同色不透明底板叠压回归。

use showcase::pages::PageId;
use showcase::runtime_app::GalleryRuntime;
use unbound_app::AppRuntime;
use unbound_app::testing::{
    assert_frame_no_same_color_surface_overlap, check_frame_surface_overlaps,
};
use unbound_math::Vec2;
use unbound_theme::ThemeKind;

#[test]
fn showcase_representative_pages_have_no_same_color_surface_overlap_across_themes() {
    let pages = [
        PageId::Home,
        PageId::Buttons,
        PageId::Toggles,
        PageId::Sliders,
        PageId::TextField,
        PageId::ListView,
        PageId::Telemetry,
        PageId::Settings,
    ];

    let mut rt = AppRuntime::new(GalleryRuntime::new(), Vec2::new(1280.0, 800.0));
    let _ = rt.frame(0.0);

    for theme in [ThemeKind::Dark, ThemeKind::Light] {
        let _ = rt.set_theme(theme);
        rt.application_mut().shell_mut().state.theme = theme;
        for page in pages {
            rt.application_mut().shell_mut().navigate(page);
            rt.invalidate();
            let _ = rt.frame(0.016);
            assert_eq!(rt.context().theme, theme);

            let report = check_frame_surface_overlaps(&rt);
            assert!(
                report.checked_surfaces > 0,
                "Showcase {page:?} ({theme:?}) must produce audited opaque surfaces"
            );
            assert_frame_no_same_color_surface_overlap(&rt);
        }
    }
}
