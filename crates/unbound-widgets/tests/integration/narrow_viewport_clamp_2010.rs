//! 工单 #2010：窄视口与非法范围下 `VerticalTabStrip`、`TooltipDesc` 与 `SchemaForm` 防崩溃回归测试。

use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::ergonomics::{TextCtx, UiWidget};
use unbound_widgets::schema_form::{
    SchemaFieldKind, SchemaFieldSpec, SchemaFormDesc, SchemaFormState, SchemaValue,
};
use unbound_widgets::tooltip::TooltipDesc;
use unbound_widgets::vertical_tab_strip::VerticalTabStripLayout;
use unbound_widgets::workspace_chrome::{
    WorkspaceTabColorGroupTag, WorkspaceTabVisualItem, workspace_color_group_preset_rgba,
};
use unbound_widgets::{WidgetInputEvent, WidgetReduceCtx};

#[test]
fn vertical_tab_strip_color_group_pill_survives_narrow_widths() {
    let cg = WorkspaceTabColorGroupTag {
        color_group_id: 7,
        title: "Workspace Group".to_owned(),
        rgba: workspace_color_group_preset_rgba(1, true),
        collapsed: false,
    };
    let mut t1 = WorkspaceTabVisualItem::new(1, "Alpha").with_color_group(Some(cg.clone()));
    t1.active = true;
    let t2 = WorkspaceTabVisualItem::new(2, "Beta").with_color_group(Some(cg));
    let items = vec![t1, t2];

    // 触发旧版 `inner_w - act_sz * 2.0 - 10.0 < 40.0` 导致 `.clamp(40.0, max_pill_w)` panic 的极窄宽度。
    for width in [0.0_f32, 12.0, 32.0, 48.0, 64.0, 88.0] {
        let layout = VerticalTabStripLayout::compute(
            Rect::new(0.0, 0.0, width, 240.0),
            &items,
            0.0,
            true,
            false,
            false,
            true,
            true,
            true,
        );
        assert_eq!(layout.color_group_controls.len(), 1);
        let pill_w = layout.color_group_controls[0].pill_rect.size.x;
        assert!(
            pill_w.is_finite() && pill_w >= 0.0,
            "width={width}: pill_w={pill_w} must be finite and non-negative"
        );
    }
}

#[test]
fn tooltip_measured_and_shaper_survive_tiny_max_width() {
    let viewport = Rect::new(0.0, 0.0, 320.0, 180.0);
    let anchor = Rect::new(16.0, 16.0, 32.0, 24.0);

    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };

    // 使 `max_content_width()` 落在 `[1.0, 16.0)`，覆盖 `TooltipDesc::measured_with_text_ctx` 与 `measured_with_shaper` 全部 6 处钳制。
    for max_w in [0.0_f32, 4.0, 18.0, 24.0, 30.0] {
        let plain = TooltipDesc::labeled(anchor, viewport, "Save Workspace").with_max_width(max_w);
        let m_plain = plain.measured_with_text_ctx(&mut text_ctx);
        assert!(m_plain.size.x.is_finite() && m_plain.size.y.is_finite());

        let s_plain = plain.measured_with_shaper(|s, _| Vec2::new(s.len() as f32 * 7.0, 16.0));
        assert!(s_plain.size.x.is_finite() && s_plain.size.y.is_finite());

        let with_shortcut = TooltipDesc::labeled(anchor, viewport, "Command Palette")
            .with_max_width(max_w)
            .with_shortcut_str("Ctrl+Shift+P");
        let m_sc = with_shortcut.measured_with_text_ctx(&mut text_ctx);
        assert!(m_sc.size.x.is_finite() && m_sc.size.y.is_finite());

        let s_sc = with_shortcut.measured_with_shaper(|s, _| Vec2::new(s.len() as f32 * 7.0, 16.0));
        assert!(s_sc.size.x.is_finite() && s_sc.size.y.is_finite());

        let multi_line = TooltipDesc::labeled(anchor, viewport, "Line 1\nLine 2")
            .with_max_width(max_w)
            .with_shortcut_str("Ctrl+Shift+P");
        let m_ml = multi_line.measured_with_text_ctx(&mut text_ctx);
        assert!(m_ml.size.x.is_finite() && m_ml.size.y.is_finite());

        let s_ml = multi_line.measured_with_shaper(|s, _| Vec2::new(s.len() as f32 * 7.0, 16.0));
        assert!(s_ml.size.x.is_finite() && s_ml.size.y.is_finite());
    }
}

#[test]
fn schema_form_number_field_survives_inverted_and_nan_bounds() {
    for (min, max) in [(100.0_f64, 10.0_f64), (f64::NAN, 10.0), (10.0, f64::NAN)] {
        let field = SchemaFieldSpec::new(
            "zoom_ratio",
            "Zoom Ratio",
            "Display",
            SchemaFieldKind::Number {
                min,
                max,
                step: 1.0,
                unit: "x",
            },
            SchemaValue::Number(50.0),
        );
        let rect = Rect::new(0.0, 0.0, 400.0, 120.0);
        let fields = vec![field];
        let desc = SchemaFormDesc::new(rect, fields.clone());
        let rows = desc.layout_rows();
        assert_eq!(rows.len(), 1);

        let mut state = SchemaFormState::from_schema(&fields);
        let click_pos = Vec2::new(
            rows[0].control_rect.center().x + 4.0,
            rows[0].control_rect.center().y,
        );
        let event = WidgetInputEvent::PointerDown {
            pos: click_pos,
            button: PointerButton::Left,
            click_count: 1,
            shift: false,
        };
        let outcome = desc.reduce(&mut state, rect, &event, &WidgetReduceCtx::default());
        assert!(outcome.is_consumed());
        let Some(SchemaValue::Number(next)) = state.get("zoom_ratio") else {
            panic!("expected numeric schema value after click");
        };
        assert!(
            next.is_finite(),
            "min={min}, max={max}: updated value {next} must be finite"
        );
    }
}
