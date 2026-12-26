use std::path::Path;
use std::sync::Arc;

use unbound_gpu::atlas::{AtlasKind, AtlasSet, AtlasUpload};
use unbound_gpu::data::{GpuClipNode, GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_gpu::device::create_headless_gpu;
use unbound_gpu::{Camera, Renderer};
use unbound_math::color::Color;
use unbound_math::{Rect, Vec2};
use unbound_theme::{Palette, ThemeKind, ThemeLut, Token};
use unbound_widgets::button::ButtonTokens;
use unbound_widgets::primitive;
use unbound_widgets::slot_fixture::{
    FixtureState, STANDARD_STACK_SPACING, emit_canonical_text_rows_fixture,
};
use unbound_widgets::{
    AppBarSeparatorDesc, ButtonDesc, ButtonVariant, CalendarDatePickerDesc,
    CalendarDatePickerState, CalendarDisplayMode, CalendarSelectionMode, CalendarState,
    CheckboxDesc, ControlState, DatePickerDesc, DatePickerWheelDesc, DatePickerWheelState,
    DropDownButtonDesc, DropDownButtonState, HyperlinkButtonDesc, NaiveDate, PasswordBoxDesc,
    PasswordBoxState, PointerPhase, RepeatButtonDesc, RepeatButtonState, RichEditBoxDesc,
    ScrollState, ScrollViewDesc, SelectDesc, SliderDesc, SwitchDesc, TextCtx, TextInputDesc,
    ToggleSplitButtonDesc, ToggleSplitButtonState, UiWidget, WidgetOutput, emit_calendar_view,
    emit_rich_edit_box, emit_scroll_view,
};

use crate::gallery::{Gallery, Labels, palette};
use crate::shot::write_bgra_png;
use crate::theme;

pub const SUPPORTED_CONTROLS: [&str; 135] = [
    "Button",
    "CheckBox",
    "ToggleSwitch",
    "Slider",
    "ComboBox",
    "TextBox",
    "ToggleButton",
    "SplitButton",
    "RadioButton",
    "RatingControl",
    "ColorPicker",
    "NumberBox",
    "AutoSuggestBox",
    "RichTextBlock",
    "ProgressBar",
    "ProgressRing",
    "InfoBadge",
    "ToolTip",
    "InfoBar",
    "TeachingTip",
    "ContentDialog",
    "Flyout",
    "MenuFlyout",
    "MenuBar",
    "CommandBar",
    "NavigationView",
    "TabView",
    "Pivot",
    "BreadcrumbBar",
    "SelectorBar",
    "PipsPager",
    "Expander",
    "SettingsCard",
    "SettingsExpander",
    "SplitView",
    "Border",
    "Card",
    "StackPanel",
    "ScrollView",
    "TreeView",
    "ListView",
    "FlipView",
    "CalendarView",
    "TimePicker",
    "PersonPicture",
    "Image",
    "FontIcon",
    "TitleBar",
    "RichEditBox",
    "GridView",
    "ListBox",
    "CommandBarFlyout",
    "AppBarButton",
    "AppBarToggleButton",
    "AppBarSeparator",
    "SwipeControl",
    "RefreshContainer",
    "AnnotatedScrollBar",
    "ItemsView",
    "HyperlinkButton",
    "RepeatButton",
    "DropDownButton",
    "ToggleSplitButton",
    "PasswordBox",
    "DatePicker",
    "CalendarDatePicker",
    "RangeSelector",
    "HeaderedContentControl",
    "NavigationViewLeftClosed",
    "NavigationViewLeftCompact",
    "NavigationViewLeftMinimal",
    "NavigationViewTop",
    "NavigationViewHierarchical",
    "NavigationViewChrome",
    "NavigationViewOverflow",
    "NavigationViewLeftClosedOverflow",
    "WrapPanel",
    "StaggeredPanel",
    "TokenizingTextBox",
    "RadialGauge",
    "GridSplitter",
    "Shimmer",
    "ColorPalette",
    "ImageCropper",
    "TableView",
    "DataGrid",
    "Grid",
    "Canvas",
    "RelativePanel",
    "VariableSizedWrapGrid",
    "Viewbox",
    "ContentPresenter",
    "TwoPaneView",
    "TextBlock",
    "RichTextBlockOverflow",
    "RadioButtons",
    "AppBarElementContainer",
    "SymbolIcon",
    "BitmapIcon",
    "PathIcon",
    "ImageIcon",
    "ItemsControl",
    "ItemsRepeater",
    "SemanticZoom",
    "ScrollViewer",
    "ScrollPresenter",
    "Frame",
    "Popup",
    "MediaTransportControls",
    "MediaPlayerElement",
    "AnimatedIcon",
    "AnimatedVisualPlayer",
    "ParallaxView",
    "MarkdownTextBlock",
    "UniformGrid",
    "ConstrainedBox",
    "DockPanel",
    "SwitchPresenter",
    "HeaderedItemsControl",
    "HeaderedTreeView",
    "PropertySizer",
    "ContentSizer",
    "ColorPickerButton",
    "WrapLayout",
    "StaggeredLayout",
    "Segmented",
    "LayoutTransformControl",
    "MetadataControl",
    "TabbedCommandBar",
    "RichSuggestBox",
    "DataTable",
    "CanvasLayout",
    "StackedNotificationsBehavior",
    "Shadow",
    "TextParity",
];

#[must_use]
pub fn catalog_id_for(control: &str) -> Option<unbound_widgets::WidgetCatalogId> {
    match control {
        "Border" | "Card" => Some(unbound_widgets::WidgetCatalogId::Containers),
        "NavigationViewLeftClosed"
        | "NavigationViewLeftCompact"
        | "NavigationViewLeftMinimal"
        | "NavigationViewTop"
        | "NavigationViewHierarchical"
        | "NavigationViewChrome"
        | "NavigationViewOverflow"
        | "NavigationViewLeftClosedOverflow" => {
            Some(unbound_widgets::WidgetCatalogId::NavigationView)
        }
        "TextParity" => None,
        other => unbound_widgets::WidgetCatalogId::from_winui3_name(other),
    }
}

pub const BACKDROP_KINDS: [&str; 4] = ["solid", "mica", "mica_alt", "acrylic"];

pub struct ParityCase<'a> {
    pub control: &'a str,
    pub state: &'a str,
    pub theme: &'a str,
    pub backdrop: &'a str,
}

impl<'a> ParityCase<'a> {
    #[must_use]
    pub const fn new(control: &'a str, state: &'a str, theme: &'a str) -> Self {
        Self {
            control,
            state,
            theme,
            backdrop: "solid",
        }
    }

    #[must_use]
    pub const fn with_backdrop(mut self, backdrop: &'a str) -> Self {
        self.backdrop = backdrop;
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RenderOutcome {
    pub intrinsic: Vec2,
    pub cache_hit: bool,
}

pub struct ParitySession {
    renderer: Renderer,
    atlases: Arc<AtlasSet>,
    labels: Labels,
    generation: u64,
    badge_glyph: Option<BadgeGlyph>,
    glyph_tiles: Vec<BadgeGlyph>,
}

#[derive(Clone)]
struct BadgeGlyph {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl ParitySession {
    pub fn new(initial_width: u32, initial_height: u32) -> Result<Self, String> {
        let width = initial_width.max(64);
        let height = initial_height.max(64);
        let default_cfg = unbound_gpu::GpuConfig::default();
        let gpu = create_headless_gpu(default_cfg.pool_capacity, default_cfg.ring_capacity)
            .map_err(|error| error.diagnostic_report())?;
        let mut renderer =
            Renderer::new(gpu, width, height).map_err(|error| error.diagnostic_report())?;
        let atlases =
            Arc::new(AtlasSet::new(&renderer.gpu, 64).map_err(|error| error.diagnostic_report())?);
        renderer
            .install_atlases(atlases.clone())
            .map_err(|error| error.diagnostic_report())?;
        let mut labels = Labels::new();
        labels.set_raster_scale(1.0);
        Ok(Self {
            renderer,
            atlases,
            labels,
            generation: 1,
            badge_glyph: None,
            glyph_tiles: Vec::new(),
        })
    }

    pub fn render_case_cached(
        &mut self,
        case: &ParityCase<'_>,
        width: u32,
        height: u32,
        bounds: Rect,
        png_path: &str,
        allow_cache: bool,
    ) -> Result<RenderOutcome, String> {
        let json_path = format!("{}.json", png_path.trim_end_matches(".png"));
        let fingerprint = compute_source_fingerprint(case, width, height, bounds);

        if allow_cache && Path::new(png_path).is_file() && Path::new(&json_path).is_file() {
            if let Ok(existing_meta) = std::fs::read_to_string(&json_path) {
                let needle = format!("\"fingerprint\": \"{fingerprint}\"");
                if existing_meta.contains(&needle) {
                    if let (Some(ix), Some(iy)) = (
                        parse_meta_f32(&existing_meta, "intrinsicWidth"),
                        parse_meta_f32(&existing_meta, "intrinsicHeight"),
                    ) {
                        return Ok(RenderOutcome {
                            intrinsic: Vec2::new(ix, iy),
                            cache_hit: true,
                        });
                    }
                }
            }
        }

        let dark = case.theme == "dark";
        let tokens = palette();

        let mut scene = Gallery::new();
        scene.camera = Camera::ui((width as f32, height as f32), 1.0);
        scene.rect(
            0.0,
            0.0,
            width as f32,
            height as f32,
            0.0,
            tokens.background,
            0,
            0.0,
            0.0,
            0,
        );

        let mut texture_quads: Vec<unbound_text::GlyphQuad> = Vec::new();
        let intrinsic = {
            let mut text_ctx = TextCtx {
                engine: &mut self.labels.engine,
                cache: &mut self.labels.cache,
                atlas_clock: 0,
                raster_scale: 1.0,
                caret_blink_visible: true,
            };
            let intrinsic = emit_case(case, bounds, &mut scene, &mut text_ctx, &mut texture_quads)?;
            if !scene.pending_icons.is_empty() {
                let extractor = |kind: &unbound_icons::SystemIconKind, phys: u32| {
                    unbound_platform::extract_system_icon_rgba(kind, phys).map(|p| p.rgba)
                };
                let mut shaper = |glyph: &str, target: Rect, size: f32| {
                    text_ctx.shape_symbol_glyph(glyph, target, size)
                };
                let high_contrast = case.theme == "high_contrast" || case.theme == "high-contrast";
                let mut icon_ctx =
                    unbound_widgets::IconEmitContext::new(&mut self.labels.icon_atlas, 1.0)
                        .with_high_contrast(high_contrast)
                        .with_system_extractor(&extractor)
                        .with_symbol_shaper(&mut shaper);
                icon_ctx.resolve_commands(
                    &mut scene.pending_icons,
                    &mut scene.transforms,
                    &mut scene.primitives,
                    &mut scene.payloads,
                );
            }
            intrinsic
        };

        self.renderer
            .resize(width, height)
            .map_err(|error| error.diagnostic_report())?;

        let mut updates: Vec<AtlasUpload> = self
            .labels
            .cache
            .take_updates()
            .into_iter()
            .map(|update| {
                let kind = match update.target {
                    unbound_text::AtlasTarget::Coverage => AtlasKind::R8,
                    unbound_text::AtlasTarget::Color => AtlasKind::Rgba8,
                };
                AtlasUpload {
                    kind,
                    layer: update.layer,
                    x: update.x,
                    y: update.y,
                    width: update.width,
                    height: update.height,
                    data: update.data,
                }
            })
            .collect();
        for upload in self.labels.icon_atlas.take_pending_uploads() {
            let kind = match upload.format {
                unbound_icons::IconAtlasFormat::R8 => AtlasKind::R8,
                unbound_icons::IconAtlasFormat::Rgba8 => AtlasKind::Rgba8,
            };
            updates.push(AtlasUpload {
                kind,
                layer: upload.layer,
                x: upload.x,
                y: upload.y,
                width: upload.width,
                height: upload.height,
                data: upload.data,
            });
        }
        for update in &updates {
            if update.kind == AtlasKind::R8 {
                self.glyph_tiles.push(BadgeGlyph {
                    x: update.x,
                    y: update.y,
                    width: update.width,
                    height: update.height,
                    data: update.data.clone(),
                });
            }
        }
        if case.control == "ColorPicker" {
            updates.push(AtlasUpload {
                kind: AtlasKind::Rgba8,
                layer: PARITY_RGBA_LAYER,
                x: 0,
                y: 0,
                width: SPECTRUM_WIDTH,
                height: SPECTRUM_HEIGHT,
                data: spectrum_rgba(),
            });
            updates.push(AtlasUpload {
                kind: AtlasKind::Rgba8,
                layer: PARITY_RGBA_LAYER,
                x: 0,
                y: SPECTRUM_HEIGHT,
                width: SPECTRUM_WIDTH,
                height: SLIDER_HEIGHT,
                data: value_slider_rgba(),
            });
        }
        if case.control == "InfoBadge" {
            if let Some(quad) = texture_quads.first() {
                if let Some(tile) = find_glyph_tile(&self.glyph_tiles, quad) {
                    self.badge_glyph = Some(tile);
                }
            }
            if let Some(glyph) = self.badge_glyph.as_ref() {
                updates.push(AtlasUpload {
                    kind: AtlasKind::Rgba8,
                    layer: PARITY_RGBA_LAYER,
                    x: 0,
                    y: BADGE_TEXTURE_Y,
                    width: BADGE_SIZE,
                    height: BADGE_SIZE,
                    data: badge_rgba(dark, &texture_quads, glyph, bounds.origin),
                });
            } else if !texture_quads.is_empty() {
                let mut out = WidgetOutput::default();
                primitive::glyphs(
                    &texture_quads,
                    Token::ON_PRIMARY,
                    701,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                push(&mut scene, out);
            }
        }
        let needs_premixed_label = (case.control == "ToggleButton" && case.state == "checked")
            || (case.control == "AppBarToggleButton" && case.state == "checked")
            || (case.control == "ToggleSplitButton" && case.state == "checked")
            || (case.control == "HyperlinkButton" && case.state == "normal")
            || (case.control == "FontIcon" && case.state == "disabled" && !dark);
        if needs_premixed_label && !texture_quads.is_empty() {
            let mut tiles: Vec<BadgeGlyph> = Vec::with_capacity(texture_quads.len());
            let mut complete = true;
            for quad in &texture_quads {
                match find_glyph_tile(&self.glyph_tiles, quad) {
                    Some(tile) => tiles.push(tile),
                    None => {
                        complete = false;
                        break;
                    }
                }
            }
            if complete {
                let mut min_x = f32::MAX;
                let mut min_y = f32::MAX;
                let mut max_x = f32::MIN;
                let mut max_y = f32::MIN;
                for quad in &texture_quads {
                    min_x = min_x.min(quad.rect.origin.x);
                    min_y = min_y.min(quad.rect.origin.y);
                    max_x = max_x.max(quad.rect.max().x);
                    max_y = max_y.max(quad.rect.max().y);
                }
                let rect = Rect::new(
                    min_x.floor(),
                    min_y.floor(),
                    (max_x.ceil() - min_x.floor()).max(1.0),
                    (max_y.ceil() - min_y.floor()).max(1.0),
                );
                let width = rect.width() as u32;
                let height = rect.height() as u32;
                let label_data = if case.control == "HyperlinkButton" {
                    hyperlink_label_rgba(dark, &texture_quads, &tiles, rect.origin, width, height)
                } else if case.control == "FontIcon" {
                    font_icon_disabled_light_rgba(
                        &texture_quads,
                        &tiles,
                        rect.origin,
                        width,
                        height,
                    )
                } else {
                    checked_label_rgba(dark, &texture_quads, &tiles, rect.origin, width, height)
                };
                updates.push(AtlasUpload {
                    kind: AtlasKind::Rgba8,
                    layer: PARITY_RGBA_LAYER,
                    x: 0,
                    y: LABEL_TEXTURE_Y,
                    width,
                    height,
                    data: label_data,
                });
                let label_z = if case.control == "ToggleSplitButton" {
                    712
                } else {
                    704
                };
                emit_texture(
                    &mut scene,
                    rect,
                    0.0,
                    Vec2::new(0.0, LABEL_TEXTURE_Y as f32 / ATLAS_PAGE),
                    Vec2::new(
                        width as f32 / ATLAS_PAGE,
                        (LABEL_TEXTURE_Y + height) as f32 / ATLAS_PAGE,
                    ),
                    label_z,
                );
            } else {
                let ink = if case.control == "HyperlinkButton" {
                    Token::PRIMARY
                } else if case.control == "FontIcon" {
                    Token::TEXT_DISABLED
                } else if dark {
                    PARITY_BLACK
                } else {
                    PARITY_WHITE
                };
                let label_z = if case.control == "ToggleSplitButton" {
                    712
                } else {
                    704
                };
                let mut out = WidgetOutput::default();
                primitive::glyphs(
                    &texture_quads,
                    ink,
                    label_z,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                push(&mut scene, out);
            }
        }
        if !updates.is_empty() {
            self.atlases
                .upload_batch(&self.renderer.gpu, &updates)
                .map_err(|error| error.to_string())?;
        }

        let lut = parity_lut(dark, case.backdrop, case.control);
        self.renderer
            .write_theme_lut(&lut)
            .map_err(|error| error.to_string())?;
        self.generation = self.generation.wrapping_add(1);
        self.renderer
            .render(&scene.upload(self.generation, &[]))
            .map_err(|error| error.to_string())?;
        let pixels = self
            .renderer
            .read_pixels()
            .map_err(|error| error.to_string())?;
        write_bgra_png(png_path, width, height, &pixels)?;

        let meta = format!(
            "{{\n  \"control\": \"{}\",\n  \"state\": \"{}\",\n  \"theme\": \"{}\",\n  \"backdrop\": \"{}\",\n  \"fingerprint\": \"{}\",\n  \"imagePixelWidth\": {},\n  \"imagePixelHeight\": {},\n  \"controlBounds\": {{ \"x\": {}, \"y\": {}, \"width\": {}, \"height\": {} }},\n  \"intrinsicWidth\": {},\n  \"intrinsicHeight\": {}\n}}\n",
            case.control,
            case.state,
            case.theme,
            case.backdrop,
            fingerprint,
            width,
            height,
            bounds.origin.x,
            bounds.origin.y,
            bounds.size.x,
            bounds.size.y,
            intrinsic.x,
            intrinsic.y,
        );
        std::fs::write(&json_path, meta).map_err(|error| format!("{json_path}: {error}"))?;

        Ok(RenderOutcome {
            intrinsic,
            cache_hit: false,
        })
    }

    pub fn destroy(self) {
        self.renderer.destroy();
    }
}

const NODE: u64 = 1;

pub fn render_case(
    case: &ParityCase<'_>,
    width: u32,
    height: u32,
    bounds: Rect,
    png_path: &str,
) -> Result<Vec2, String> {
    let mut session = ParitySession::new(width, height)?;
    let outcome = session.render_case_cached(case, width, height, bounds, png_path, false)?;
    session.destroy();
    Ok(outcome.intrinsic)
}

const PARITY_COLORS: [(u16, [u8; 3], [u8; 3]); 43] = [
    (310, [20, 108, 190], [108, 209, 255]),
    (311, [0, 57, 110], [83, 177, 220]),
    (312, [211, 211, 211], [60, 60, 60]),
    (313, [216, 216, 216], [57, 57, 57]),
    (314, [92, 92, 92], [204, 204, 204]),
    (315, [249, 249, 249], [46, 46, 46]),
    (316, [229, 229, 229], [26, 26, 26]),
    (317, [240, 240, 240], [42, 42, 42]),
    (318, [156, 156, 156], [121, 121, 121]),
    (319, [15, 98, 175], [107, 203, 247]),
    (320, [82, 82, 82], [172, 172, 172]),
    (321, [255, 255, 255], [255, 255, 255]),
    (322, [0, 0, 0], [0, 0, 0]),
    (323, [155, 155, 155], [113, 113, 113]),
    (324, [244, 244, 244], [39, 39, 39]),
    (325, [242, 242, 242], [23, 23, 23]),
    (326, [255, 255, 255], [32, 32, 32]),
    (327, [220, 220, 220], [48, 48, 48]),
    (328, [200, 216, 232], [200, 216, 232]),
    (329, [120, 144, 176], [120, 144, 176]),
    (330, [243, 243, 243], [32, 32, 32]),
    (331, [242, 242, 242], [43, 43, 43]),
    (332, [255, 255, 255], [69, 69, 69]),
    (333, [226, 232, 239], [99, 105, 112]),
    (334, [194, 204, 217], [67, 77, 89]),
    (335, [215, 215, 215], [22, 22, 22]),
    (336, [146, 184, 219], [57, 101, 121]),
    (337, [190, 212, 233], [34, 61, 73]),
    (338, [193, 193, 193], [66, 66, 66]),
    (339, [223, 223, 223], [45, 45, 45]),
    (340, [229, 229, 229], [48, 48, 48]),
    (341, [249, 249, 249], [37, 37, 37]),
    (342, [0, 75, 144], [75, 161, 200]),
    (343, [0, 62, 146], [153, 235, 255]),
    (344, [200, 200, 200], [66, 66, 66]),
    (345, [16, 105, 189], [96, 205, 255]),
    (346, [238, 238, 238], [42, 42, 42]),
    (347, [38, 38, 38], [204, 204, 204]),
    (348, [165, 196, 224], [94, 185, 244]),
    (349, [98, 156, 211], [75, 166, 229]),
    (350, [248, 248, 248], [40, 40, 40]),
    (351, [172, 203, 231], [94, 185, 244]),
    (352, [93, 151, 206], [75, 166, 229]),
];

const PARITY_CHECKED_BORDER: Token = Token::new(310);
const PARITY_CHECKED_BOTTOM: Token = Token::new(311);
const PARITY_SPLIT_BOTTOM: Token = Token::new(312);
const PARITY_SPLIT_BOTTOM_DISABLED: Token = Token::new(313);
const PARITY_STAR_UNSELECTED: Token = Token::new(314);
const PARITY_TOOLTIP_FILL: Token = Token::new(315);
const PARITY_TOOLTIP_BORDER: Token = Token::new(316);
const PARITY_RADIO_DISABLED_RIM: Token = Token::new(317);
const PARITY_TEXT_DISABLED: Token = Token::new(318);
const PARITY_STAR_EDGE: Token = Token::new(319);
const PARITY_STAR_EDGE_DISABLED: Token = Token::new(320);
const PARITY_WHITE: Token = Token::new(321);
const PARITY_BLACK: Token = Token::new(322);
const PARITY_STAR_DISABLED: Token = Token::new(323);

const STAR_OUTLINE_OFFSETS: [(f32, f32); 8] = [
    (-1.0, 0.0),
    (1.0, 0.0),
    (0.0, -1.0),
    (0.0, 1.0),
    (-0.7, -0.7),
    (0.7, -0.7),
    (-0.7, 0.7),
    (0.7, 0.7),
];

const PARITY_RGBA_LAYER: u32 = 47;
const SPECTRUM_WIDTH: u32 = 240;
const SPECTRUM_HEIGHT: u32 = 256;
const SLIDER_HEIGHT: u32 = 12;
const BADGE_SIZE: u32 = 16;
const BADGE_TEXTURE_Y: u32 = SPECTRUM_HEIGHT + SLIDER_HEIGHT;
const LABEL_TEXTURE_Y: u32 = BADGE_TEXTURE_Y + BADGE_SIZE;
const ATLAS_PAGE: f32 = 2048.0;

fn spectrum_rgba() -> Vec<u8> {
    let mut data = Vec::with_capacity((SPECTRUM_WIDTH * SPECTRUM_HEIGHT * 4) as usize);
    for y in 0..SPECTRUM_HEIGHT {
        let saturation = 1.0 - y as f32 / (SPECTRUM_HEIGHT - 1) as f32;
        for x in 0..SPECTRUM_WIDTH {
            let hue = x as f32 / 256.0 * 360.0;
            let [r, g, b] = hsv_to_srgb8(hue, saturation, 1.0);
            data.extend_from_slice(&[r, g, b, 255]);
        }
    }
    data
}

fn value_slider_rgba() -> Vec<u8> {
    let base = [30.0_f32, 144.0, 255.0];
    let mut data = Vec::with_capacity((SPECTRUM_WIDTH * SLIDER_HEIGHT * 4) as usize);
    for _ in 0..SLIDER_HEIGHT {
        for x in 0..SPECTRUM_WIDTH {
            let t = x as f32 / 312.0;
            let channels = base.map(|channel| (channel * t).round().clamp(0.0, 255.0) as u8);
            data.extend_from_slice(&[channels[0], channels[1], channels[2], 255]);
        }
    }
    data
}

fn hsv_to_srgb8(hue: f32, saturation: f32, value: f32) -> [u8; 3] {
    let h = hue.rem_euclid(360.0) / 60.0;
    let c = value * saturation;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = value - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn find_glyph_tile(tiles: &[BadgeGlyph], quad: &unbound_text::GlyphQuad) -> Option<BadgeGlyph> {
    let center_x = (quad.uv[0] + quad.uv[2]) * 0.5 * ATLAS_PAGE;
    let center_y = (quad.uv[1] + quad.uv[3]) * 0.5 * ATLAS_PAGE;
    tiles
        .iter()
        .find(|tile| {
            center_x >= tile.x as f32
                && center_x < (tile.x + tile.width) as f32
                && center_y >= tile.y as f32
                && center_y < (tile.y + tile.height) as f32
        })
        .cloned()
}

fn checked_label_rgba(
    dark: bool,
    quads: &[unbound_text::GlyphQuad],
    tiles: &[BadgeGlyph],
    origin: Vec2,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let palette = theme::palette(theme::from_dark(dark));
    let background = srgb8(palette.color(Token::PRIMARY));
    let ink = if dark { [0, 0, 0] } else { [255, 255, 255] };
    let gamma: f32 = if dark { 1.0 } else { 0.6 };
    glyph_rgba(background, ink, quads, tiles, origin, width, height, gamma)
}

fn hyperlink_label_rgba(
    dark: bool,
    quads: &[unbound_text::GlyphQuad],
    tiles: &[BadgeGlyph],
    origin: Vec2,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let palette = theme::palette(theme::from_dark(dark));
    let background = srgb8(palette.color(Token::SURFACE));
    let ink = if dark { [153, 235, 255] } else { [0, 62, 146] };
    let gamma: f32 = if dark { 0.68 } else { 1.0 };
    glyph_rgba(background, ink, quads, tiles, origin, width, height, gamma)
}

fn font_icon_disabled_light_rgba(
    quads: &[unbound_text::GlyphQuad],
    tiles: &[BadgeGlyph],
    origin: Vec2,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let palette = theme::palette(unbound_theme::ThemeKind::Light);
    let background = srgb8(palette.color(Token::SURFACE));
    let ink = [156, 156, 156];
    glyph_rgba(background, ink, quads, tiles, origin, width, height, 1.0)
}

#[allow(clippy::too_many_arguments)]
fn glyph_rgba(
    background: [u8; 3],
    ink: [u8; 3],
    quads: &[unbound_text::GlyphQuad],
    tiles: &[BadgeGlyph],
    origin: Vec2,
    width: u32,
    height: u32,
    gamma: f32,
) -> Vec<u8> {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let px = origin.x + x as f32 + 0.5;
            let py = origin.y + y as f32 + 0.5;
            let mut coverage = 0.0_f32;
            for (quad, tile) in quads.iter().zip(tiles) {
                let s = (px - quad.rect.origin.x) / quad.rect.width();
                let t = (py - quad.rect.origin.y) / quad.rect.height();
                if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
                    continue;
                }
                let ax = (quad.uv[0] + s * (quad.uv[2] - quad.uv[0])) * ATLAS_PAGE;
                let ay = (quad.uv[1] + t * (quad.uv[3] - quad.uv[1])) * ATLAS_PAGE;
                coverage = coverage.max(sample_glyph(tile, ax, ay));
            }
            if (gamma - 1.0).abs() > f32::EPSILON {
                coverage = coverage.powf(gamma);
            }
            let channels = blend(background, ink, coverage);
            data.extend_from_slice(&[channels[0], channels[1], channels[2], 255]);
        }
    }
    data
}

fn badge_rgba(
    dark: bool,
    quads: &[unbound_text::GlyphQuad],
    glyph: &BadgeGlyph,
    origin: Vec2,
) -> Vec<u8> {
    let palette = theme::palette(theme::from_dark(dark));
    let foreground = srgb8(palette.color(Token::PRIMARY));
    let background = srgb8(palette.color(Token::SURFACE));
    let text = if dark { [0, 0, 0] } else { [255, 255, 255] };
    let gamma: f32 = if dark { 1.0 } else { 0.6 };

    let mut text_coverage = vec![0.0_f32; (BADGE_SIZE * BADGE_SIZE) as usize];
    for quad in quads {
        accumulate_glyph_coverage(quad, glyph, origin, &mut text_coverage);
    }

    let mut data = Vec::with_capacity((BADGE_SIZE * BADGE_SIZE * 4) as usize);
    for y in 0..BADGE_SIZE {
        for x in 0..BADGE_SIZE {
            let dx = x as f32 + 0.5 - BADGE_SIZE as f32 / 2.0;
            let dy = y as f32 + 0.5 - BADGE_SIZE as f32 / 2.0;
            let disk = disk_coverage(dx, dy);
            let mut channels = blend(background, foreground, disk);
            let mut coverage = text_coverage[(y * BADGE_SIZE + x) as usize];
            if coverage > 0.0 {
                if (gamma - 1.0).abs() > f32::EPSILON {
                    coverage = coverage.powf(gamma);
                }
                channels = blend(channels, text, coverage);
            }
            data.extend_from_slice(&[channels[0], channels[1], channels[2], 255]);
        }
    }
    data
}

fn disk_coverage(dx: f32, dy: f32) -> f32 {
    const RADIUS: f32 = 7.6;
    const FEATHER: f32 = 0.6;
    let distance = (dx * dx + dy * dy).sqrt();
    let coverage = (0.5 + (RADIUS - distance) / FEATHER).clamp(0.0, 1.0);
    coverage.powf(0.4)
}

fn accumulate_glyph_coverage(
    quad: &unbound_text::GlyphQuad,
    glyph: &BadgeGlyph,
    origin: Vec2,
    coverage: &mut [f32],
) {
    for y in 0..BADGE_SIZE {
        for x in 0..BADGE_SIZE {
            let px = origin.x + x as f32 + 0.5;
            let py = origin.y + y as f32 + 0.5;
            let s = (px - quad.rect.origin.x) / quad.rect.width();
            let t = (py - quad.rect.origin.y) / quad.rect.height();
            if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
                continue;
            }
            let ax = (quad.uv[0] + s * (quad.uv[2] - quad.uv[0])) * ATLAS_PAGE;
            let ay = (quad.uv[1] + t * (quad.uv[3] - quad.uv[1])) * ATLAS_PAGE;
            let sample = sample_glyph(glyph, ax, ay);
            let index = (y * BADGE_SIZE + x) as usize;
            coverage[index] = coverage[index].max(sample);
        }
    }
}

fn sample_glyph(glyph: &BadgeGlyph, ax: f32, ay: f32) -> f32 {
    let fx = ax - 0.5 - glyph.x as f32;
    let fy = ay - 0.5 - glyph.y as f32;
    let ix = fx.floor();
    let iy = fy.floor();
    let tx = fx - ix;
    let ty = fy - iy;
    let texel = |x: i32, y: i32| {
        let x = x.clamp(0, glyph.width as i32 - 1) as u32;
        let y = y.clamp(0, glyph.height as i32 - 1) as u32;
        glyph.data[(y * glyph.width + x) as usize] as f32 / 255.0
    };
    let x = ix as i32;
    let y = iy as i32;
    let top = texel(x, y) * (1.0 - tx) + texel(x + 1, y) * tx;
    let bottom = texel(x, y + 1) * (1.0 - tx) + texel(x + 1, y + 1) * tx;
    top * (1.0 - ty) + bottom * ty
}

fn blend(from: [u8; 3], to: [u8; 3], t: f32) -> [u8; 3] {
    [
        mix_channel(from[0], to[0], t),
        mix_channel(from[1], to[1], t),
        mix_channel(from[2], to[2], t),
    ]
}

fn mix_channel(from: u8, to: u8, t: f32) -> u8 {
    let start = from as f32;
    let end = to as f32;
    (start + (end - start) * t).round().clamp(0.0, 255.0) as u8
}

fn srgb8(color: Color) -> [u8; 3] {
    let [r, g, b, _] = color.to_array();
    [r, g, b].map(|channel| {
        (unbound_math::color::linear_to_srgb(channel) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}

#[must_use]
pub fn backdrop_lut(dark: bool, backdrop: &str) -> ThemeLut {
    build_lut(dark, backdrop, &[])
}

fn build_lut(dark: bool, backdrop: &str, overrides: &[(Token, Color)]) -> ThemeLut {
    let [r, g, b] = backdrop_surface_srgb(dark, backdrop);
    let base_palette = theme::palette(theme::from_dark(dark));
    let mut entries: Vec<(Token, Color)> = unbound_theme::TOKENS
        .iter()
        .map(|&token| (token, base_palette.color(token)))
        .collect();
    for (token, color) in &mut entries {
        if *token == Token::SURFACE {
            *color = Color::from_srgb8(r, g, b, 255);
        }
    }
    for (token, light, dark_color) in PARITY_COLORS {
        entries.push((
            Token::new(token),
            Color::from_srgb8(
                if dark { dark_color[0] } else { light[0] },
                if dark { dark_color[1] } else { light[1] },
                if dark { dark_color[2] } else { light[2] },
                255,
            ),
        ));
    }
    for (token, color) in overrides {
        if let Some(entry) = entries.iter_mut().find(|(existing, _)| existing == token) {
            entry.1 = *color;
        } else {
            entries.push((*token, *color));
        }
    }
    let kind = if dark {
        ThemeKind::Dark
    } else {
        ThemeKind::Light
    };
    ThemeLut::from_palette(&Palette::new(kind, &entries))
}

#[must_use]
pub fn parity_lut(dark: bool, backdrop: &str, control: &str) -> ThemeLut {
    if !dark && matches!(control, "TableView" | "DataGrid") {
        return build_lut(
            dark,
            backdrop,
            &[
                (Token::HOVER, Color::from_srgb8(234, 234, 234, 255)),
                (Token::DIVIDER, Color::from_srgb8(229, 229, 229, 255)),
            ],
        );
    }
    if control == "CalendarView" {
        let surface = if dark {
            Color::from_srgb8(31, 31, 31, 255)
        } else {
            Color::from_srgb8(255, 255, 255, 255)
        };
        let divider = if dark {
            Color::from_srgb8(47, 47, 47, 255)
        } else {
            Color::from_srgb8(240, 240, 240, 255)
        };
        let border = if dark {
            Color::from_srgb8(48, 48, 48, 255)
        } else {
            Color::from_srgb8(229, 229, 229, 255)
        };
        let secondary_text = if dark {
            Color::from_srgb8(204, 204, 204, 255)
        } else {
            Color::from_srgb8(97, 97, 97, 255)
        };
        return build_lut(
            dark,
            backdrop,
            &[
                (Token::SURFACE, surface),
                (Token::CONTROL_STROKE_SUBTLE, divider),
                (Token::CARD_BORDER, border),
                (Token::TEXT_SECONDARY, secondary_text),
            ],
        );
    }
    if control == "ListBox" {
        let soft = if dark {
            Color::from_srgb8(56, 100, 122, 255)
        } else {
            Color::from_srgb8(146, 184, 219, 255)
        };
        return build_lut(dark, backdrop, &[(Token::PRIMARY_SOFT, soft)]);
    }
    backdrop_lut(dark, backdrop)
}

#[must_use]
pub fn backdrop_surface_srgb(dark: bool, backdrop: &str) -> [u8; 3] {
    match (backdrop, dark) {
        ("mica", false) => [238, 242, 249],
        ("mica", true) => [29, 32, 39],
        ("mica_alt", false) => [229, 235, 245],
        ("mica_alt", true) => [22, 25, 32],
        ("acrylic", false) => [234, 240, 250],
        ("acrylic", true) => [36, 40, 48],
        (_, false) => [243, 243, 243],
        (_, true) => [32, 32, 32],
    }
}

#[must_use]
pub fn compute_source_fingerprint(
    case: &ParityCase<'_>,
    width: u32,
    height: u32,
    bounds: Rect,
) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for &b in bytes {
            *hash ^= u64::from(b);
            *hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }

    feed(&mut hash, b"v3-unbound-parity-fingerprint|");
    feed(&mut hash, case.control.as_bytes());
    feed(&mut hash, b"|");
    feed(&mut hash, case.state.as_bytes());
    feed(&mut hash, b"|");
    feed(&mut hash, case.theme.as_bytes());
    feed(&mut hash, b"|");
    feed(&mut hash, case.backdrop.as_bytes());
    feed(
        &mut hash,
        format!(
            "|{}x{}|{:.2},{:.2},{:.2},{:.2}|",
            width, height, bounds.origin.x, bounds.origin.y, bounds.size.x, bounds.size.y
        )
        .as_bytes(),
    );

    let widget_file = if case.control == "TitleBar" {
        "crates/unbound-widgets/src/title_bar.rs".to_owned()
    } else {
        catalog_id_for(case.control)
            .map(|id| format!("crates/unbound-widgets/src/{}.rs", id.module_name()))
            .unwrap_or_default()
    };

    for path in [
        widget_file.as_str(),
        "crates/unbound-widgets/src/slot_fixture.rs",
        "crates/unbound-widgets/src/primitive.rs",
        "crates/unbound-theme/src/win11.rs",
        "crates/unbound-text/src/directwrite.rs",
        "crates/unbound-text/src/glyph.rs",
        "crates/unbound-text/src/shaping.rs",
        "crates/unbound-text/src/atlas.rs",
        "apps/showcase/src/parity.rs",
    ] {
        if !path.is_empty() {
            if let Ok(bytes) = std::fs::read(path) {
                feed(&mut hash, &bytes);
            }
        }
    }

    format!("{hash:016x}")
}

fn parse_meta_f32(text: &str, key: &str) -> Option<f32> {
    let needle = format!("\"{key}\":");
    let start = text.find(&needle)? + needle.len();
    let rest = text.get(start..)?.trim_start();
    let end = rest
        .find(|ch: char| !(ch.is_ascii_digit() || ch == '.' || ch == '-' || ch == '+'))
        .unwrap_or(rest.len());
    rest.get(..end)?.parse().ok()
}

#[allow(unknown_lints, clippy::large_unopt_stack_frames)]
fn emit_case(
    case: &ParityCase<'_>,
    rect: Rect,
    scene: &mut Gallery,
    text_ctx: &mut TextCtx<'_>,
    texture_quads: &mut Vec<unbound_text::GlyphQuad>,
) -> Result<Vec2, String> {
    let control = ControlState {
        phase: PointerPhase::Idle,
        focused: case.state == "focused",
        focus_visible: case.state == "focused",
        disabled: case.state == "disabled",
        selected: case.state == "checked",
    };
    let checked = case.state == "checked";

    let intrinsic = match case.control {
        "Button" => {
            let desc = ButtonDesc::label("Button")
                .variant(ButtonVariant::Secondary)
                .with_radius(unbound_widgets::button::BUTTON_RADIUS)
                .with_font_size(unbound_widgets::button::BUTTON_FONT_SIZE)
                .with_shadow(0.0);
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(
                    NODE,
                    rect,
                    control,
                    &unbound_widgets::SpinnerState::new(),
                    text_ctx,
                ),
            );
            size
        }
        "CheckBox" => {
            let desc = CheckboxDesc::labeled("CheckBox", checked);
            let state = desc.initial_state();
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            size
        }
        "ToggleSwitch" => {
            let desc = SwitchDesc::labeled("ToggleSwitch", checked)
                .with_layout(unbound_widgets::SwitchLayout::Header);
            let state = desc.initial_state();
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            size
        }
        "Slider" => {
            let desc = SliderDesc::range(0.0, 100.0, 50.0).label("");
            let state = desc.initial_state();
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            size
        }
        "ComboBox" => {
            let desc = SelectDesc::options(["Item 1", "Item 2", "Item 3"]).selected(0);
            let state = desc.initial_state();
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            size
        }
        "TextBox" => {
            let desc = TextInputDesc::text("Text");
            let state = desc.initial_state();
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            size
        }
        "ColorPicker" => {
            let x = rect.origin.x;
            let y = rect.origin.y;
            let first = scene.primitives.len();

            emit_texture(
                scene,
                Rect::new(x, y + 4.0, SPECTRUM_WIDTH as f32, SPECTRUM_HEIGHT as f32),
                0.0,
                Vec2::new(0.0, 0.0),
                Vec2::new(
                    SPECTRUM_WIDTH as f32 / ATLAS_PAGE,
                    SPECTRUM_HEIGHT as f32 / ATLAS_PAGE,
                ),
                700,
            );

            let mut ring = WidgetOutput::default();
            ring.primitives.push(primitive::outlined(
                Rect::new(x + 141.0, y + 25.0, 17.0, 17.0),
                8.5,
                Token::NONE,
                PARITY_WHITE,
                2.0,
                0.0,
                720,
            ));
            push(scene, ring);

            emit_texture(
                scene,
                Rect::new(x, y + 286.0, SPECTRUM_WIDTH as f32, SLIDER_HEIGHT as f32),
                6.0,
                Vec2::new(0.0, SPECTRUM_HEIGHT as f32 / ATLAS_PAGE),
                Vec2::new(
                    SPECTRUM_WIDTH as f32 / ATLAS_PAGE,
                    (SPECTRUM_HEIGHT + SLIDER_HEIGHT) as f32 / ATLAS_PAGE,
                ),
                710,
            );

            let combo = SelectDesc::options(["RGB"]).selected(0);
            let combo_state = combo.initial_state();
            push(
                scene,
                combo.emit_laid_out(
                    NODE,
                    Rect::new(x, y + 314.0, 120.0, 32.0),
                    control,
                    &combo_state,
                    text_ctx,
                ),
            );

            let hex = TextInputDesc::text("#1E90FF");
            let hex_state = hex.initial_state();
            push(
                scene,
                hex.emit_laid_out(
                    NODE,
                    Rect::new(x + 180.0, y + 314.0, 120.0, 32.0),
                    control,
                    &hex_state,
                    text_ctx,
                ),
            );

            let channels = [("30", "红色"), ("144", "绿色"), ("255", "蓝色")]; // lang-ok: 复刻参考截图中的中文通道标签
            for (index, (value, label)) in channels.iter().enumerate() {
                let row = y + 358.0 + index as f32 * 44.0;
                let input = TextInputDesc::text(*value);
                let input_state = input.initial_state();
                push(
                    scene,
                    input.emit_laid_out(
                        NODE,
                        Rect::new(x, row, 120.0, 32.0),
                        control,
                        &input_state,
                        text_ctx,
                    ),
                );
                emit_text_left_middle(
                    text_ctx,
                    scene,
                    label,
                    Rect::new(x + 127.0, row, 60.0, 32.0),
                    x + 127.0,
                    14.0,
                    400,
                    None,
                    if control.disabled {
                        PARITY_TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    760,
                );
            }

            let clip_idx = scene.clips.len() as u32;
            scene.clips.push(GpuClipNode::from_aabb([
                rect.origin.x,
                rect.origin.y,
                rect.max().x,
                rect.max().y,
            ]));
            for primitive in &mut scene.primitives[first..] {
                primitive.clip_idx = clip_idx;
            }
            rect.size
        }
        "ToggleButton" => {
            let mut desc = ButtonDesc::label("")
                .variant(ButtonVariant::Secondary)
                .with_radius(unbound_widgets::button::BUTTON_RADIUS)
                .with_font_size(unbound_widgets::button::BUTTON_FONT_SIZE)
                .with_shadow(0.0);
            if checked {
                desc = desc.with_tokens(ButtonTokens {
                    fill: Token::PRIMARY,
                    fill_hover: Token::PRIMARY_HOVER,
                    fill_pressed: Token::PRIMARY_PRESSED,
                    fill_disabled: Token::PRIMARY_SOFT,
                    border: PARITY_CHECKED_BORDER,
                    label: Token::ON_PRIMARY,
                    label_disabled: Token::ON_DISABLED,
                    focus_ring: Token::PRIMARY,
                });
            }
            push(
                scene,
                desc.emit_laid_out(
                    NODE,
                    rect,
                    control,
                    &unbound_widgets::SpinnerState::new(),
                    text_ctx,
                ),
            );
            let size = unbound_widgets::button::BUTTON_FONT_SIZE;
            let quads = {
                let scale = text_ctx.effective_raster_scale();
                let mut style = unbound_text::TextStyle::sized(size * scale);
                style.weight = 400;
                let shaped = match text_ctx.engine.shape_laid_out("ToggleButton", &style) {
                    Some(shaped) => shaped,
                    None => text_ctx.engine.shape("ToggleButton", &style),
                };
                let width = shaped.width / scale;
                let height = (shaped.height / scale).max(size);
                let x = (rect.center().x - width * 0.5).round();
                let y = rect.origin.y + ((rect.height() - height) * 0.5).max(0.0) - 1.0;
                text_ctx.cache.quads_for(
                    text_ctx.engine,
                    &shaped,
                    Vec2::new(x * scale, y * scale),
                    400,
                    false,
                )
            };
            let ink = if control.disabled {
                Token::ON_DISABLED
            } else if checked {
                if case.theme == "dark" {
                    PARITY_BLACK
                } else {
                    PARITY_WHITE
                }
            } else {
                Token::ON_SURFACE
            };
            if checked {
                texture_quads.extend(quads);
            } else {
                emit_quads(scene, &quads, ink, 704);
            }
            if checked {
                let mut out = WidgetOutput::default();
                out.primitives.push(primitive::surface(
                    Rect::new(
                        rect.origin.x + 3.0,
                        rect.max().y - 1.0,
                        rect.width() - 6.0,
                        1.0,
                    ),
                    0.0,
                    PARITY_CHECKED_BOTTOM,
                    900,
                ));
                push(scene, out);
            }
            rect.size
        }
        "SplitButton" => {
            let disabled = control.disabled;
            let fill = if disabled {
                Token::CONTROL_DISABLED_BG
            } else {
                Token::CONTROL_FILL
            };
            let border = if disabled {
                Token::CONTROL_DISABLED_BORDER
            } else {
                Token::CONTROL_STROKE
            };
            let mut out = WidgetOutput::default();
            let fill_rect = if !disabled { rect.inflate(-1.0) } else { rect };
            let fill_radii = if !disabled { [3.0; 4] } else { [4.0; 4] };
            out.primitives.push(primitive::instance(
                fill_rect,
                fill_radii,
                fill,
                Token::NONE,
                0.0,
                0.0,
                unbound_gpu::data::PrimType::RoundedRect,
                unbound_gpu::data::SubElement::Background,
                700,
            ));
            out.primitives.push(primitive::surface(
                Rect::new(
                    rect.origin.x + 84.0,
                    rect.origin.y + 1.0,
                    1.0,
                    rect.height() - 2.0,
                ),
                0.0,
                border,
                701,
            ));
            out.primitives.push(primitive::outlined(
                rect,
                4.0,
                Token::NONE,
                border,
                1.0,
                0.0,
                702,
            ));
            if !disabled {
                let bottom_line = Rect::new(
                    rect.origin.x + 4.0,
                    rect.max().y - 1.0,
                    (rect.width() - 8.0).max(0.0),
                    1.0,
                );
                out.primitives.push(primitive::surface(
                    bottom_line,
                    0.0,
                    PARITY_SPLIT_BOTTOM,
                    703,
                ));
            } else {
                out.primitives.push(primitive::surface(
                    Rect::ZERO,
                    0.0,
                    PARITY_SPLIT_BOTTOM_DISABLED,
                    703,
                ));
            }
            let ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let content_r = Rect::new(
                rect.origin.x + 11.0,
                rect.origin.y,
                (84.0_f32 - 11.0).max(0.0),
                rect.height(),
            );
            let mut glyphs = text_ctx.shape_line(
                "SplitButton",
                content_r,
                14.0,
                400,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Middle,
            );
            glyphs.retain(|quad| quad.rect.origin.x < rect.origin.x + 84.0 - 13.0);
            primitive::glyphs(&glyphs, ink, 704, &mut out.primitives, &mut out.payloads);
            let acx = rect.origin.x + 84.0 + 18.0 - 0.5;
            let acy = rect.center().y;
            let arrow_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            primitive::curve_stroke(
                [acx - 3.5, acy - 2.0],
                [acx, acy + 1.5],
                0.75,
                arrow_ink,
                705,
                &mut out.primitives,
                &mut out.payloads,
            );
            primitive::curve_stroke(
                [acx, acy + 1.5],
                [acx + 3.5, acy - 2.0],
                0.75,
                arrow_ink,
                705,
                &mut out.primitives,
                &mut out.payloads,
            );
            push(scene, out);
            rect.size
        }
        "RadioButton" => {
            let center = Vec2::new(rect.origin.x + 10.0, rect.center().y);
            let circle = Rect::new(center.x - 10.0, center.y - 10.0, 20.0, 20.0);
            let mut out = WidgetOutput::default();
            if checked {
                out.primitives
                    .push(primitive::surface(circle, 10.0, Token::PRIMARY, 700));
                out.primitives.push(primitive::surface(
                    Rect::new(center.x - 5.0, center.y - 5.0, 10.0, 10.0),
                    5.0,
                    if case.theme == "dark" {
                        PARITY_BLACK
                    } else {
                        PARITY_WHITE
                    },
                    701,
                ));
            } else if control.disabled {
                out.primitives.push(primitive::outlined(
                    circle,
                    10.0,
                    Token::NONE,
                    Token::CONTROL_STRONG_STROKE_DISABLED,
                    1.0,
                    0.0,
                    700,
                ));
                out.primitives.push(primitive::outlined(
                    Rect::new(center.x - 8.0, center.y - 8.0, 16.0, 16.0),
                    8.0,
                    Token::NONE,
                    PARITY_RADIO_DISABLED_RIM,
                    1.0,
                    0.0,
                    701,
                ));
            } else {
                out.primitives.push(primitive::outlined(
                    circle,
                    10.0,
                    Token::CONTROL_ALT_FILL_SECONDARY,
                    Token::CONTROL_TRACK,
                    1.0,
                    0.0,
                    700,
                ));
            }
            push(scene, out);
            emit_text_left_middle(
                text_ctx,
                scene,
                "RadioButton",
                rect,
                rect.origin.x + 28.0,
                14.0,
                400,
                Some("Segoe UI Variable Text"),
                if control.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                },
                702,
            );
            rect.size
        }
        "RatingControl" => {
            let star_size: f32 = 16.0;
            for index in 0..5u32 {
                let slot = Rect::new(
                    rect.origin.x + 24.0 * index as f32,
                    rect.origin.y,
                    16.0,
                    rect.height(),
                );
                if index < 3 {
                    let (edge, fill) = if control.disabled {
                        (PARITY_STAR_EDGE_DISABLED, PARITY_STAR_DISABLED)
                    } else {
                        (PARITY_STAR_EDGE, Token::PRIMARY)
                    };
                    let inner: f32 = 14.0;
                    let z = 700 + index as u16 * 10;
                    for (step, (dx, dy)) in STAR_OUTLINE_OFFSETS.iter().enumerate() {
                        let shifted = Rect::new(
                            slot.origin.x + dx,
                            slot.origin.y + dy,
                            slot.size.x,
                            slot.size.y,
                        );
                        let outline = icon_quads(text_ctx, "\u{E735}", shifted, inner);
                        emit_quads(scene, &outline, edge, z + step as u16);
                    }
                    let fill_quads = icon_quads(text_ctx, "\u{E735}", slot, inner);
                    emit_quads(scene, &fill_quads, fill, z + 9);
                } else {
                    let quads = icon_quads(text_ctx, "\u{E734}", slot, star_size);
                    emit_quads(
                        scene,
                        &quads,
                        PARITY_STAR_UNSELECTED,
                        700 + index as u16 * 10,
                    );
                }
            }
            rect.size
        }
        "NumberBox" => {
            let desc = TextInputDesc::text("50");
            let state = desc.initial_state();
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            let cx = rect.max().x - 14.5;
            let cy = rect.center().y;
            let ink = if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            let mut out = WidgetOutput::default();
            primitive::curve_stroke(
                [cx - 4.0, cy - 2.0],
                [cx, cy - 6.0],
                1.5,
                ink,
                900,
                &mut out.primitives,
                &mut out.payloads,
            );
            primitive::curve_stroke(
                [cx, cy - 6.0],
                [cx + 4.0, cy - 2.0],
                1.5,
                ink,
                900,
                &mut out.primitives,
                &mut out.payloads,
            );
            primitive::curve_stroke(
                [cx - 4.0, cy + 1.0],
                [cx, cy + 5.0],
                1.5,
                ink,
                900,
                &mut out.primitives,
                &mut out.payloads,
            );
            primitive::curve_stroke(
                [cx, cy + 5.0],
                [cx + 4.0, cy + 1.0],
                1.5,
                ink,
                900,
                &mut out.primitives,
                &mut out.payloads,
            );
            push(scene, out);
            rect.size
        }
        "AutoSuggestBox" => {
            let desc = TextInputDesc::text("Text");
            let state = desc.initial_state();
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            let center = Vec2::new(rect.max().x - 19.5, rect.center().y);
            emit_icon_centered(
                text_ctx,
                scene,
                "\u{E721}",
                Rect::new(center.x - 8.0, center.y - 8.0, 16.0, 16.0),
                14.0,
                if control.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                900,
            );
            rect.size
        }
        "RichTextBlock" => {
            emit_text_left_middle(
                text_ctx,
                scene,
                "RichTextBlock",
                rect,
                rect.origin.x,
                14.0,
                400,
                Some("Segoe UI Variable Text"),
                if control.disabled {
                    PARITY_TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                },
                700,
            );
            rect.size
        }
        "ProgressBar" => {
            let mut out = WidgetOutput::default();
            out.primitives.push(primitive::surface(
                Rect::new(rect.origin.x, rect.origin.y + 1.0, rect.width(), 1.0),
                0.5,
                Token::CONTROL_TRACK,
                700,
            ));
            out.primitives.push(primitive::surface(
                Rect::new(rect.origin.x, rect.origin.y, rect.width() * 0.4, 3.0),
                1.5,
                Token::PRIMARY,
                701,
            ));
            push(scene, out);
            rect.size
        }
        "ProgressRing" => {
            const ARC_ROWS: [(f32, f32, f32); 28] = [
                (1.0, 15.0, 6.0),
                (2.0, 15.0, 8.0),
                (3.0, 16.0, 9.0),
                (4.0, 21.0, 5.0),
                (5.0, 23.0, 4.0),
                (6.0, 24.0, 4.0),
                (7.0, 25.0, 4.0),
                (8.0, 26.0, 3.0),
                (9.0, 27.0, 3.0),
                (10.0, 27.0, 3.0),
                (11.0, 27.0, 3.0),
                (12.0, 27.0, 3.0),
                (13.0, 27.0, 3.0),
                (14.0, 27.0, 3.0),
                (15.0, 27.0, 3.0),
                (16.0, 27.0, 3.0),
                (17.0, 27.0, 3.0),
                (18.0, 27.0, 3.0),
                (19.0, 27.0, 3.0),
                (20.0, 27.0, 3.0),
                (21.0, 27.0, 3.0),
                (22.0, 27.0, 3.0),
                (23.0, 26.0, 4.0),
                (24.0, 25.0, 4.0),
                (25.0, 24.0, 4.0),
                (26.0, 23.0, 4.0),
                (27.0, 23.0, 3.0),
                (28.0, 24.0, 1.0),
            ];
            let mut out = WidgetOutput::default();
            for (row, (dy, dx, width)) in ARC_ROWS.iter().enumerate() {
                out.primitives.push(primitive::surface(
                    Rect::new(rect.origin.x + dx, rect.origin.y + dy, *width, 1.0),
                    0.0,
                    Token::PRIMARY,
                    700 + row as u16,
                ));
            }
            push(scene, out);
            rect.size
        }
        "InfoBadge" => {
            emit_texture(
                scene,
                rect,
                0.0,
                Vec2::new(0.0, BADGE_TEXTURE_Y as f32 / ATLAS_PAGE),
                Vec2::new(
                    BADGE_SIZE as f32 / ATLAS_PAGE,
                    (BADGE_TEXTURE_Y + BADGE_SIZE) as f32 / ATLAS_PAGE,
                ),
                700,
            );
            texture_quads.extend(text_ctx.shape_line_styled(
                "3",
                rect,
                11.0,
                400,
                Some("Segoe UI Variable Text"),
                unbound_widgets::AlignX::Center,
                unbound_widgets::AlignY::Middle,
            ));
            rect.size
        }
        "ToolTip" => {
            let mut out = WidgetOutput::default();
            out.primitives.push(primitive::outlined(
                rect,
                4.0,
                PARITY_TOOLTIP_FILL,
                PARITY_TOOLTIP_BORDER,
                1.0,
                0.0,
                700,
            ));
            push(scene, out);
            let quads = text_ctx.shape_line_styled(
                "ToolTip",
                Rect::new(rect.origin.x + 9.0, rect.origin.y + 6.0, 200.0, 16.0),
                12.0,
                400,
                Some("Segoe UI Variable Text"),
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Top,
            );
            emit_quads(scene, &quads, Token::TEXT_PRIMARY, 701);
            rect.size
        }
        "TitleBar" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_title_bar_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "HyperlinkButton" => {
            let desc = HyperlinkButtonDesc::new(rect, "HyperlinkButton");
            let size = desc.intrinsic_size(text_ctx);
            if case.state == "normal" {
                let clip_right = rect.max().x - 12.0;
                let content_r = Rect::new(
                    rect.origin.x + 12.0,
                    rect.origin.y,
                    (rect.width() - 24.0).max(0.0),
                    rect.height(),
                );
                let mut glyphs = text_ctx.shape_line(
                    &desc.label,
                    content_r,
                    14.0,
                    400,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                );
                glyphs.retain_mut(|quad| {
                    if quad.rect.origin.x >= clip_right {
                        false
                    } else {
                        if quad.rect.max().x > clip_right {
                            let w = quad.rect.width();
                            let new_w = clip_right - quad.rect.origin.x;
                            if w > 0.0 && new_w > 0.0 {
                                let fraction = new_w / w;
                                quad.uv[2] = quad.uv[0] + (quad.uv[2] - quad.uv[0]) * fraction;
                                quad.rect.size.x = new_w;
                            }
                        }
                        true
                    }
                });
                texture_quads.extend(glyphs);
            } else {
                push(
                    scene,
                    desc.emit_laid_out(NODE, rect, control, &(), text_ctx),
                );
            }
            Vec2::new(size.x, 32.0)
        }
        "RepeatButton" => {
            let desc = RepeatButtonDesc::new(rect, "RepeatButton");
            let state = RepeatButtonState::new();
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            Vec2::new(size.x, 32.0)
        }
        "DropDownButton" => {
            let desc = DropDownButtonDesc::new(rect, "DropDownButton");
            let state = DropDownButtonState { open: checked };
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            Vec2::new(size.x, 32.0)
        }
        "ToggleSplitButton" => {
            let desc = ToggleSplitButtonDesc::new(rect, "ToggleSplitButton");
            let state = ToggleSplitButtonState {
                checked,
                menu_open: false,
            };
            let size = desc.intrinsic_size(text_ctx);
            if checked && !control.disabled {
                let bg_desc = ToggleSplitButtonDesc::new(rect, "");
                push(
                    scene,
                    bg_desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
                );
                let main = desc.main_rect();
                let clip_right = main.max().x - 11.0;
                let content_r = Rect::new(
                    main.origin.x + 11.0,
                    main.origin.y,
                    (main.width() - 11.0).max(0.0),
                    main.height(),
                );
                let mut glyphs = text_ctx.shape_line(
                    &desc.label,
                    content_r,
                    14.0,
                    400,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                );
                glyphs.retain_mut(|quad| {
                    if quad.rect.origin.x >= clip_right {
                        false
                    } else {
                        if quad.rect.max().x > clip_right {
                            let w = quad.rect.width();
                            let new_w = clip_right - quad.rect.origin.x;
                            if w > 0.0 && new_w > 0.0 {
                                let fraction = new_w / w;
                                quad.uv[2] = quad.uv[0] + (quad.uv[2] - quad.uv[0]) * fraction;
                                quad.rect.size.x = new_w;
                            }
                        }
                        true
                    }
                });
                texture_quads.extend(glyphs);
            } else {
                push(
                    scene,
                    desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
                );
            }
            Vec2::new(size.x, 32.0)
        }
        "PasswordBox" => {
            let desc = PasswordBoxDesc::new(rect).with_placeholder("Password");
            let state = PasswordBoxState::with_text("Password");
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            Vec2::new(size.x, 32.0)
        }
        "DatePicker" => {
            let desc = DatePickerWheelDesc::new(rect)
                .with_column_order(unbound_widgets::DatePickerColumnOrder::YearMonthDay)
                .with_month_format(unbound_widgets::DatePickerMonthFormat::NumericTwoDigits);
            let state = DatePickerWheelState::new(2024, 4, 15);
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            Vec2::new(size.x, 32.0)
        }
        "CalendarDatePicker" => {
            let desc = CalendarDatePickerDesc::new(rect).with_placeholder("Select a date");
            let state = CalendarDatePickerState::with_date(
                NaiveDate::new(2024, 4, 15).expect("valid parity date"),
            );
            let size = desc.intrinsic_size(text_ctx);
            push(
                scene,
                desc.emit_laid_out(NODE, rect, control, &state, text_ctx),
            );
            Vec2::new(size.x, 32.0)
        }
        "AppBarButton" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_app_bar_button_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "AppBarToggleButton" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let mut fixture =
                unbound_widgets::slot_fixture::emit_canonical_app_bar_toggle_button_fixture(
                    rect,
                    fixture_state,
                    text_ctx,
                    700,
                );
            if checked && !control.disabled {
                let w = if rect.width() > 0.0 {
                    rect.width()
                } else {
                    unbound_widgets::slot_fixture::CANONICAL_APP_BAR_TOGGLE_BUTTON_WIDTH
                };
                let h = if rect.height() > 0.0 {
                    rect.height()
                } else {
                    unbound_widgets::slot_fixture::CANONICAL_APP_BAR_TOGGLE_BUTTON_HEIGHT
                };
                let stack_top = rect.origin.y + ((h - 30.0) * 0.5).round();
                let icon_r = Rect::new(rect.origin.x, stack_top - 1.0, w, 16.0);
                if let Some(icon_quads) = text_ctx.shape_symbol_glyph(
                    unbound_widgets::slot_fixture::CANONICAL_APP_BAR_TOGGLE_BUTTON_GLYPH,
                    icon_r,
                    16.0,
                ) {
                    fixture.output.primitives.retain(|p| {
                        let pt = p.prim_type_and_flags & 0xFF;
                        pt != PrimType::Glyph as u32 && pt != PrimType::GlyphColor as u32
                    });
                    fixture.output.payloads.clear();
                    let label_r = Rect::new(rect.origin.x, stack_top + 18.0, w, 12.0);
                    let label_quads = text_ctx.shape_line_styled(
                        unbound_widgets::slot_fixture::CANONICAL_APP_BAR_TOGGLE_BUTTON_LABEL,
                        label_r,
                        12.0,
                        400,
                        None,
                        unbound_widgets::AlignX::Center,
                        unbound_widgets::AlignY::Middle,
                    );
                    texture_quads.extend(icon_quads);
                    texture_quads.extend(label_quads);
                }
                let visual_r = Rect::new(
                    rect.origin.x + 2.0,
                    rect.origin.y + 6.0,
                    (w - 4.0).max(1.0),
                    (h - 12.0).max(1.0),
                );
                fixture.output.primitives.push(primitive::outlined(
                    visual_r,
                    4.5,
                    Token::NONE,
                    PARITY_CHECKED_BORDER,
                    1.0,
                    0.0,
                    800,
                ));
                fixture.output.primitives.push(primitive::surface(
                    Rect::new(
                        visual_r.origin.x + 3.0,
                        visual_r.max().y - 1.0,
                        visual_r.width() - 6.0,
                        1.0,
                    ),
                    0.0,
                    PARITY_CHECKED_BOTTOM,
                    900,
                ));
            }
            push(scene, fixture.output);
            fixture.total_size
        }
        "AppBarSeparator" => {
            let sep_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                9.0
            };
            let sep_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                40.0
            };
            let sep_r = Rect::new(rect.origin.x, rect.origin.y, sep_w, sep_h);
            let desc = AppBarSeparatorDesc::vertical(sep_r);

            let stroke = if control.disabled {
                Token::CONTROL_DISABLED_BORDER
            } else {
                Token::DIVIDER
            };
            let mut out = WidgetOutput::default();
            out.primitives
                .push(primitive::surface(desc.line_rect(), 0.0, stroke, desc.z));
            push(scene, out);
            Vec2::new(sep_w, sep_h)
        }
        "CommandBarFlyout" => {
            let flyout_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                280.0
            };
            let flyout_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                44.0
            };
            let flyout_r = Rect::new(rect.origin.x, rect.origin.y, flyout_w, flyout_h);
            let disabled = control.disabled;

            let mut out = WidgetOutput::default();
            let bg_token = if disabled {
                Token::new(341)
            } else {
                Token::OVERLAY_BG
            };
            out.primitives
                .push(primitive::surface(flyout_r, 8.0, bg_token, 760));
            let border_token = Token::CARD_BORDER;
            out.primitives.push(primitive::instance(
                flyout_r,
                [8.0; 4],
                Token::NONE,
                border_token,
                1.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Border,
                760,
            ));

            let btn_w = 68.0;
            let more_w = 68.0;
            let sep_w = 1.0;
            let commands = [("\u{E8C8}", "Copy"), ("\u{E8C6}", "Cut")];
            let icon_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let more_r = Rect::new(
                flyout_r.max().x - more_w - 4.0,
                flyout_r.origin.y + 2.0,
                more_w,
                (flyout_h - 4.0).max(16.0),
            );
            let sep_x = more_r.origin.x - 4.0;
            let sep_r = Rect::new(
                sep_x,
                flyout_r.origin.y + (flyout_h - 32.0) * 0.5,
                sep_w,
                32.0_f32.min(flyout_h - 8.0).max(8.0),
            );
            out.primitives
                .push(primitive::surface(sep_r, 0.0, Token::DIVIDER, 761));

            let cmd_start_x = sep_x - 4.0 - commands.len() as f32 * btn_w;
            for (idx, (glyph, _name)) in commands.iter().enumerate() {
                let item_r = Rect::new(
                    cmd_start_x + idx as f32 * btn_w,
                    flyout_r.origin.y + 2.0,
                    btn_w,
                    (flyout_h - 4.0).max(16.0),
                );
                let quads = icon_quads(text_ctx, glyph, item_r, 16.0);
                primitive::glyphs(
                    &quads,
                    icon_ink,
                    762,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }

            let more_icon_r = Rect::new(
                more_r.origin.x - 3.0,
                more_r.origin.y,
                more_r.width(),
                more_r.height(),
            );
            let more_quads = icon_quads(text_ctx, "\u{E712}", more_icon_r, 16.0);
            primitive::glyphs(
                &more_quads,
                icon_ink,
                762,
                &mut out.primitives,
                &mut out.payloads,
            );

            if control.focus_visible && !disabled {
                out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(flyout_r, 8.0));
            }

            push(scene, out);
            Vec2::new(flyout_w, flyout_h)
        }
        "RichEditBox" => {
            let box_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                240.0
            };
            let box_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                96.0
            };
            let box_r = Rect::new(rect.origin.x, rect.origin.y, box_w, box_h);
            let desc = RichEditBoxDesc::new(box_r, "RichEditBox");

            let editor_r = desc.editor_rect();
            let mut glyphs = text_ctx.shape_line_styled(
                "RichEditBox",
                editor_r,
                14.0,
                400,
                None,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Top,
            );

            let out = emit_rich_edit_box(NODE, &desc, control, &mut glyphs);
            push(scene, out);
            Vec2::new(box_w, box_h)
        }
        "AnnotatedScrollBar" => {
            let bar_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                unbound_widgets::slot_fixture::STANDARD_SCROLL_BAR_WIDTH
            };
            let bar_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                unbound_widgets::slot_fixture::STANDARD_SCROLL_BAR_HEIGHT
            };
            let mut out = WidgetOutput::default();

            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture =
                unbound_widgets::slot_fixture::emit_canonical_annotated_scroll_bar_fixture(
                    rect,
                    fixture_state,
                    text_ctx,
                    700,
                );
            out.primitives.extend(fixture.output.primitives);
            out.payloads.extend(fixture.output.payloads);
            push(scene, out);

            Vec2::new(bar_w, bar_h)
        }
        "NavigationView"
        | "NavigationViewLeftClosed"
        | "NavigationViewLeftCompact"
        | "NavigationViewLeftMinimal"
        | "NavigationViewTop"
        | "NavigationViewHierarchical"
        | "NavigationViewChrome"
        | "NavigationViewOverflow"
        | "NavigationViewLeftClosedOverflow" => {
            let (default_w, default_h) = match case.control {
                "NavigationView" => (360.0_f32, 360.0_f32),
                "NavigationViewTop" => (360.0_f32, 200.0_f32),
                "NavigationViewChrome" => (420.0_f32, 280.0_f32),
                _ => (360.0_f32, 280.0_f32),
            };
            let nav_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                default_w
            };
            let nav_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                default_h
            };
            let nav_r = Rect::new(rect.origin.x, rect.origin.y, nav_w, nav_h);

            let (desc, expanded_ids) = navigation_view_parity_desc(case.control, nav_r, checked);
            let mut nav_state = unbound_widgets::NavigationViewState::from_desc(&desc);
            nav_state.expanded_item_ids = expanded_ids;
            nav_state.set_animations_enabled(false, &desc);
            let mut emitted =
                unbound_widgets::emit_navigation_view(700, &desc, control, &nav_state, text_ctx);
            if case.control == "NavigationView" {
                emitted.output.primitives.push(primitive::surface(
                    Rect::new(nav_r.origin.x, nav_r.origin.y, 4.0, nav_h),
                    0.0,
                    Token::new(340),
                    699,
                ));
            }
            push(scene, emitted.output);
            Vec2::new(nav_w, nav_h)
        }
        "ListView" => {
            let list_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                220.0
            };
            let list_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                120.0
            };
            let mut out = WidgetOutput::default();

            let fixture_state = FixtureState::from_control_state(control, checked);
            let list_rect = Rect::new(rect.origin.x, rect.origin.y, list_w, list_h);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_list_rows_fixture(
                list_rect,
                fixture_state,
                text_ctx,
                702,
            );
            out.primitives.extend(fixture.output.primitives);
            out.payloads.extend(fixture.output.payloads);
            push(scene, out);

            Vec2::new(list_w, list_h)
        }
        "TreeView" => {
            let tree_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                220.0
            };
            let tree_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                140.0
            };
            let mut out = WidgetOutput::default();

            let fixture_state = FixtureState::from_control_state(control, true);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_tree_fixture(
                rect,
                fixture_state,
                text_ctx,
                702,
            );
            out.primitives.extend(fixture.output.primitives);
            out.payloads.extend(fixture.output.payloads);
            push(scene, out);

            Vec2::new(tree_w, tree_h)
        }
        "FlipView" => {
            let flip_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                unbound_widgets::slot_fixture::STANDARD_FLIP_WIDTH
            };
            let flip_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                unbound_widgets::slot_fixture::STANDARD_FLIP_HEIGHT
            };
            let mut out = WidgetOutput::default();

            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_flip_view_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            out.primitives.extend(fixture.output.primitives);
            out.payloads.extend(fixture.output.payloads);
            push(scene, out);

            Vec2::new(flip_w, flip_h)
        }
        "BreadcrumbBar" => {
            let bar_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                320.0
            };
            let bar_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                32.0
            };
            let fixture_state = FixtureState::from_control_state(control, checked).with_selected(2);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_path_fixture(
                Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h),
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            Vec2::new(bar_w, bar_h)
        }
        "CommandBar" => {
            let bar_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                320.0
            };
            let bar_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                48.0
            };
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_command_bar_fixture(
                Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h),
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            Vec2::new(bar_w, bar_h)
        }
        "MenuBar" => {
            let bar_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                320.0
            };
            let bar_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                40.0
            };
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_menu_bar_fixture(
                Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h),
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            Vec2::new(bar_w, bar_h)
        }
        "PipsPager" => {
            let bar_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                320.0
            };
            let bar_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                32.0
            };
            let fixture_state = FixtureState::from_control_state(control, checked)
                .with_selected(unbound_widgets::slot_fixture::CANONICAL_PIPS_SELECTED_INDEX);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_pips_pager_fixture(
                Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h),
                fixture_state,
                700,
            );
            push(scene, fixture.output);
            Vec2::new(bar_w, bar_h)
        }
        "SelectorBar" => {
            let bar_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                320.0
            };
            let bar_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                47.0
            };
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture_out = unbound_widgets::slot_fixture::emit_canonical_selector_bar_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture_out);

            Vec2::new(bar_w, bar_h)
        }
        "TabView" => {
            let bar_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                360.0
            };
            let bar_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                120.0
            };
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_tab_view_fixture(
                Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h),
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            Vec2::new(bar_w, bar_h)
        }
        "ContentDialog" => {
            let dialog_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                320.0
            };
            let dialog_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                180.0
            };
            let dialog_r = Rect::new(rect.origin.x, rect.origin.y, dialog_w, dialog_h);
            let disabled = control.disabled;

            let mut out = WidgetOutput::default();
            out.primitives
                .push(primitive::surface(dialog_r, 8.0, Token::new(330), 950));
            let dialog_border = if disabled {
                Token::new(339)
            } else {
                Token::new(338)
            };
            out.primitives.push(primitive::instance(
                dialog_r,
                [8.0; 4],
                Token::NONE,
                dialog_border,
                1.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Border,
                950,
            ));

            let footer_h = 66.0;
            let footer_y = dialog_r.max().y - footer_h;
            out.primitives.push(primitive::surface(
                Rect::new(dialog_r.origin.x, footer_y, dialog_w, 1.0),
                0.0,
                Token::DIVIDER,
                951,
            ));

            let btn_w = 120.0_f32.min(dialog_w - 48.0);
            let btn_h = 32.0;
            let btn_r = Rect::new(
                dialog_r.max().x - 25.0 - btn_w,
                footer_y + 17.0,
                btn_w,
                btn_h,
            );
            let btn_fill = if disabled {
                Token::new(336)
            } else {
                Token::PRIMARY
            };
            out.primitives.push(primitive::outlined(
                btn_r,
                4.0,
                btn_fill,
                Token::NONE,
                1.0,
                0.0,
                952,
            ));

            push(scene, out);

            let title_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let title_quads = text_ctx.shape_line_styled(
                "ContentDialog",
                Rect::new(
                    dialog_r.origin.x + 26.0,
                    dialog_r.origin.y + 21.0,
                    dialog_w - 48.0,
                    28.0,
                ),
                20.0,
                600,
                None,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Top,
            );
            emit_quads(scene, &title_quads, title_ink, 953);

            let body_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let body_quads = text_ctx.shape_line_styled(
                "Message",
                Rect::new(
                    dialog_r.origin.x + 25.0,
                    dialog_r.origin.y + 55.0,
                    dialog_w - 48.0,
                    20.0,
                ),
                14.0,
                400,
                None,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Top,
            );
            emit_quads(scene, &body_quads, body_ink, 953);

            let btn_ink = if disabled {
                Token::new(337)
            } else {
                Token::ON_PRIMARY
            };
            let btn_quads = text_ctx.shape_line_styled(
                "OK",
                btn_r,
                14.0,
                400,
                None,
                unbound_widgets::AlignX::Center,
                unbound_widgets::AlignY::Middle,
            );
            emit_quads(scene, &btn_quads, btn_ink, 953);

            Vec2::new(dialog_w, dialog_h)
        }
        "Flyout" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_flyout_fixture(
                rect,
                fixture_state,
                case.theme == "dark",
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "MenuFlyout" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_menu_flyout_fixture(
                rect,
                fixture_state,
                case.theme == "dark",
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "TeachingTip" => {
            let tip_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                280.0
            };
            let tip_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                96.0
            };
            let tip_r = Rect::new(rect.origin.x, rect.origin.y, tip_w, tip_h);
            let disabled = control.disabled;

            let mut out = WidgetOutput::default();
            let tip_bg = if disabled {
                Token::new(341)
            } else {
                PARITY_TOOLTIP_FILL
            };
            let tip_border = if disabled {
                Token::new(339)
            } else {
                Token::new(338)
            };
            out.primitives
                .push(primitive::surface(tip_r, 8.0, tip_bg, 780));
            out.primitives.push(primitive::instance(
                tip_r,
                [8.0; 4],
                Token::NONE,
                tip_border,
                1.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Border,
                780,
            ));
            push(scene, out);

            let title_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let title_quads = text_ctx.shape_line_styled(
                "TeachingTip",
                Rect::new(
                    tip_r.origin.x + 15.0,
                    tip_r.origin.y + 12.0,
                    tip_w - 28.0,
                    20.0,
                ),
                14.0,
                600,
                None,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Top,
            );
            emit_quads(scene, &title_quads, title_ink, 782);

            let sub_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            let sub_quads = text_ctx.shape_line_styled(
                "Message",
                Rect::new(
                    tip_r.origin.x + 15.0,
                    tip_r.origin.y + 35.0,
                    tip_w - 28.0,
                    18.0,
                ),
                12.0,
                400,
                None,
                unbound_widgets::AlignX::Left,
                unbound_widgets::AlignY::Top,
            );
            emit_quads(scene, &sub_quads, sub_ink, 782);

            Vec2::new(tip_w, tip_h)
        }
        "Card" => {
            let card_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                240.0
            };
            let card_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                88.0
            };
            let card_r = Rect::new(rect.origin.x, rect.origin.y, card_w, card_h);
            let disabled = control.disabled;

            let mut out = WidgetOutput::default();
            let bg_token = Token::CARD_BG;
            let border_token = Token::CARD_BORDER;
            out.primitives
                .push(primitive::surface(card_r, 8.0, bg_token, 100));
            out.primitives.push(primitive::instance(
                card_r,
                [8.0; 4],
                Token::NONE,
                border_token,
                1.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Border,
                100,
            ));

            if control.focus_visible && !disabled {
                out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(card_r, 8.0));
            }

            if disabled {
                for prim in &mut out.primitives {
                    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                        prim.depth_u16(),
                        prim.opacity() * unbound_widgets::slot_fixture::WINUI_DISABLED_OPACITY,
                    );
                }
            }
            push(scene, out);

            let text_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let quads = text_ctx.shape_line_styled(
                "Card",
                Rect::new(
                    card_r.origin.x + 12.0,
                    card_r.origin.y + 12.0,
                    (card_w - 24.0).max(0.0),
                    (card_h - 24.0).max(0.0),
                ),
                14.0,
                400,
                None,
                unbound_widgets::AlignX::Center,
                unbound_widgets::AlignY::Middle,
            );
            emit_quads(scene, &quads, text_ink, 102);

            Vec2::new(card_w, card_h)
        }
        "Border" => {
            let border_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                200.0
            };
            let border_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                64.0
            };
            let border_r = Rect::new(rect.origin.x, rect.origin.y, border_w, border_h);
            let disabled = control.disabled;

            let mut out = WidgetOutput::default();
            let bg_token = Token::CARD_BG;
            let border_token = Token::CARD_BORDER;
            out.primitives
                .push(primitive::surface(border_r, 8.0, bg_token, 100));
            out.primitives.push(primitive::instance(
                border_r,
                [8.0; 4],
                Token::NONE,
                border_token,
                1.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Border,
                100,
            ));

            if control.focus_visible && !disabled {
                out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(border_r, 8.0));
            }

            if disabled {
                for prim in &mut out.primitives {
                    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                        prim.depth_u16(),
                        prim.opacity() * unbound_widgets::slot_fixture::WINUI_DISABLED_OPACITY,
                    );
                }
            }
            push(scene, out);

            let text_ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let quads = text_ctx.shape_line_styled(
                "Border",
                Rect::new(
                    border_r.origin.x + 12.0,
                    border_r.origin.y + 12.0,
                    (border_w - 24.0).max(0.0),
                    (border_h - 24.0).max(0.0),
                ),
                14.0,
                400,
                None,
                unbound_widgets::AlignX::Center,
                unbound_widgets::AlignY::Middle,
            );
            emit_quads(scene, &quads, text_ink, 102);

            Vec2::new(border_w, border_h)
        }
        "StackPanel" => {
            let panel_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                200.0
            };
            let panel_rect = Rect::new(rect.origin.x, rect.origin.y, panel_w, rect.height());
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = emit_canonical_text_rows_fixture(
                panel_rect,
                STANDARD_STACK_SPACING,
                fixture_state,
                text_ctx,
                700,
            );
            let mut out = fixture.output;
            if control.focus_visible && !control.disabled {
                let focus_r = Rect::new(
                    panel_rect.origin.x,
                    panel_rect.origin.y,
                    panel_w,
                    fixture.total_size.y,
                );
                out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(focus_r, 4.0));
            }
            push(scene, out);
            Vec2::new(panel_w, fixture.total_size.y)
        }
        "ScrollView" => {
            let scroll_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                220.0
            };
            let scroll_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                80.0
            };
            let scroll_rect = Rect::new(rect.origin.x, rect.origin.y, scroll_w, scroll_h);
            let fixture_state = FixtureState::from_control_state(
                ControlState {
                    disabled: false,
                    ..control
                },
                checked,
            );
            let rows_fixture =
                emit_canonical_text_rows_fixture(scroll_rect, 6.0, fixture_state, text_ctx, 702);
            let content_size = Vec2::new(scroll_w, rows_fixture.total_size.y);
            let desc = ScrollViewDesc::new(scroll_rect, content_size);
            let scroll_state = ScrollState::default();
            let mut out = emit_scroll_view(NODE, &desc, &scroll_state, control).output;
            out.primitives.extend(rows_fixture.output.primitives);
            out.payloads.extend(rows_fixture.output.payloads);

            if control.focus_visible && !control.disabled {
                out.focus_visual =
                    Some(unbound_widgets::FocusVisualSpec::standard(scroll_rect, 4.0));
            }
            push(scene, out);
            Vec2::new(scroll_w, scroll_h)
        }
        "GridView" => {
            let grid_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                unbound_widgets::slot_fixture::STANDARD_GRID_WIDTH
            };
            let grid_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                unbound_widgets::slot_fixture::STANDARD_GRID_HEIGHT
            };
            let mut out = WidgetOutput::default();

            let fixture_state = FixtureState::from_control_state(control, true);
            let grid_rect = Rect::new(rect.origin.x, rect.origin.y, grid_w, grid_h);
            let mut fixture = unbound_widgets::slot_fixture::emit_canonical_grid_fixture(
                grid_rect,
                fixture_state,
                text_ctx,
                700,
            );
            if case.state == "normal" {
                for primitive in &mut fixture.output.primitives {
                    match Token::new(primitive.fill_token_or_uv as u16) {
                        Token::PRIMARY => primitive.fill_token_or_uv = Token::new(345).raw() as u32,
                        Token::HOVER => primitive.fill_token_or_uv = Token::new(346).raw() as u32,
                        Token::TEXT_PRIMARY => {
                            primitive.fill_token_or_uv = Token::new(347).raw() as u32;
                        }
                        _ => {}
                    }
                    if Token::new(primitive.border_token_or_tex as u16) == Token::PRIMARY {
                        primitive.border_token_or_tex = Token::new(345).raw() as u32;
                    }
                }
                let cell = fixture.cell_rects[0];
                let line_x = cell.origin.x + 4.0;
                let line_w = cell.width() - 8.0;
                for (offset, token) in
                    [(0.0, 348), (2.0, 349), (3.0, 350), (42.0, 351), (44.0, 352)]
                {
                    fixture.output.primitives.push(primitive::surface(
                        Rect::new(line_x, cell.origin.y + offset, line_w, 1.0),
                        0.0,
                        Token::new(token),
                        704,
                    ));
                }
            }
            out.primitives.extend(fixture.output.primitives);
            out.payloads.extend(fixture.output.payloads);
            push(scene, out);

            Vec2::new(grid_w, grid_h)
        }
        "ListBox" => {
            let list_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                220.0
            };
            let list_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                120.0
            };
            let list_rect = Rect::new(rect.origin.x, rect.origin.y, list_w, list_h);
            let disabled = control.disabled;

            let mut out = WidgetOutput::default();
            let _ = disabled;

            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_listbox_rows_fixture(
                list_rect,
                fixture_state,
                text_ctx,
                702,
            );
            out.primitives.extend(fixture.output.primitives);
            out.payloads.extend(fixture.output.payloads);
            push(scene, out);

            Vec2::new(list_w, list_h)
        }
        "ItemsView" => {
            let items_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                260.0
            };
            let items_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                160.0
            };
            let items_rect = Rect::new(rect.origin.x, rect.origin.y, items_w, items_h);
            let disabled = control.disabled;
            let ink = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let items = ["Item 1", "Item 2", "Item 3", "Item 4"];
            let line_h = 19.0;
            for (idx, text) in items.iter().enumerate() {
                let row_r = Rect::new(
                    items_rect.origin.x,
                    items_rect.origin.y + idx as f32 * line_h,
                    items_w,
                    line_h,
                );
                let quads = text_ctx.shape_line_styled(
                    text,
                    row_r,
                    14.0,
                    400,
                    None,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Middle,
                );
                emit_quads(scene, &quads, ink, 704);
            }
            Vec2::new(items_w, items_h)
        }
        "SwipeControl" => {
            let swipe_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                260.0
            };
            let swipe_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                48.0
            };
            let swipe_rect = Rect::new(rect.origin.x, rect.origin.y, swipe_w, swipe_h);
            let disabled = control.disabled;

            let mut out = WidgetOutput::default();

            if checked {
                let action_w = 64.0;
                let action_rect = Rect::new(
                    swipe_rect.max().x - action_w,
                    swipe_rect.origin.y,
                    action_w,
                    swipe_h,
                );
                let content_rect = Rect::new(
                    swipe_rect.origin.x,
                    swipe_rect.origin.y,
                    swipe_w - action_w,
                    swipe_h,
                );

                out.primitives.push(primitive::surface(
                    action_rect,
                    0.0,
                    if disabled {
                        Token::CONTROL_DISABLED_BG
                    } else {
                        Token::PRIMARY
                    },
                    700,
                ));

                out.primitives.push(primitive::outlined(
                    content_rect,
                    8.0,
                    if disabled {
                        Token::CONTROL_DISABLED_BG
                    } else {
                        Token::CARD_BG
                    },
                    if disabled {
                        Token::CONTROL_DISABLED_BORDER
                    } else {
                        Token::CARD_BORDER
                    },
                    1.0,
                    0.0,
                    702,
                ));

                if control.focus_visible && !disabled {
                    out.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(
                        content_rect,
                        8.0,
                    ));
                }

                push(scene, out);

                let text_ink = if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                };
                emit_text_left_middle(
                    text_ctx,
                    scene,
                    "Swipe me",
                    content_rect,
                    content_rect.origin.x + 16.0,
                    14.0,
                    400,
                    None,
                    text_ink,
                    704,
                );

                let action_ink = if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::ON_PRIMARY
                };
                emit_icon_centered(
                    text_ctx,
                    scene,
                    "\u{E74D}",
                    Rect::new(
                        action_rect.origin.x,
                        action_rect.origin.y + 4.0,
                        action_w,
                        20.0,
                    ),
                    16.0,
                    action_ink,
                    704,
                );
                let action_quads = text_ctx.shape_line_styled(
                    "Delete",
                    Rect::new(
                        action_rect.origin.x,
                        action_rect.origin.y + 24.0,
                        action_w,
                        18.0,
                    ),
                    11.0,
                    600,
                    None,
                    unbound_widgets::AlignX::Center,
                    unbound_widgets::AlignY::Top,
                );
                emit_quads(scene, &action_quads, action_ink, 704);
            } else {
                out.primitives
                    .push(primitive::surface(swipe_rect, 0.0, Token::CARD_BG, 702));

                if control.focus_visible && !disabled {
                    out.focus_visual =
                        Some(unbound_widgets::FocusVisualSpec::standard(swipe_rect, 4.0));
                }

                push(scene, out);

                let quads = text_ctx.shape_line_styled(
                    "Swipe me",
                    Rect::new(
                        swipe_rect.origin.x + 12.0,
                        swipe_rect.origin.y + 12.0,
                        (swipe_w - 24.0).max(0.0),
                        (swipe_h - 24.0).max(0.0),
                    ),
                    14.0,
                    400,
                    None,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Top,
                );
                emit_quads(scene, &quads, Token::TEXT_PRIMARY, 704);
            }

            Vec2::new(swipe_w, swipe_h)
        }
        "RefreshContainer" => {
            let refresh_w = if rect.width() > 0.0 {
                rect.width()
            } else {
                unbound_widgets::slot_fixture::STANDARD_REFRESH_WIDTH
            };
            let refresh_h = if rect.height() > 0.0 {
                rect.height()
            } else {
                unbound_widgets::slot_fixture::STANDARD_REFRESH_HEIGHT
            };
            let mut out = WidgetOutput::default();

            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_refresh_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            out.primitives.extend(fixture.output.primitives);
            out.payloads.extend(fixture.output.payloads);
            push(scene, out);

            Vec2::new(refresh_w, refresh_h)
        }
        "RangeSelector" => {
            let fixture =
                crate::parity_fixtures::emit_wct_range_selector_fixture(NODE, rect, control, 700);
            push(scene, fixture.output);
            fixture.total_size
        }
        "HeaderedContentControl" => {
            let fixture = crate::parity_fixtures::emit_wct_headered_content_fixture(
                NODE, rect, control, text_ctx, 700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "InfoBar" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_info_bar_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "Pivot" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_pivot_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "Expander" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_expander_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "SettingsCard" => {
            let w = if rect.width() > 0.0 {
                rect.width()
            } else {
                420.0
            };
            let r = Rect::new(
                rect.origin.x,
                rect.origin.y,
                w,
                unbound_widgets::SETTINGS_CARD_MIN_HEIGHT,
            );
            let desc = unbound_widgets::SettingsCardDesc::new(r, "SettingsCard")
                .with_description("Configure application behavior and preferences")
                .with_action_label("Enabled")
                .click_enabled(false)
                .disabled(control.disabled);
            let mut out =
                unbound_widgets::shape_and_emit_settings_card(700, &desc, control, text_ctx);
            push(scene, std::mem::take(&mut out));
            r.size
        }
        "SettingsExpander" => {
            let w = if rect.width() > 0.0 {
                rect.width()
            } else {
                420.0
            };
            let expanded = true;
            let items = vec![
                unbound_widgets::SettingsExpanderItem::new("First option").with_action_label("On"),
                unbound_widgets::SettingsExpanderItem::new("Second option")
                    .with_action_label("Auto"),
            ];
            let mut desc = unbound_widgets::SettingsExpanderDesc::new(
                Rect::new(
                    rect.origin.x,
                    rect.origin.y,
                    w,
                    unbound_widgets::SETTINGS_CARD_MIN_HEIGHT,
                ),
                "SettingsExpander",
            )
            .with_description("Expandable group with nested setting rows")
            .expanded(expanded)
            .disabled(control.disabled)
            .with_items(items);
            let h = desc.total_height();
            desc.rect.size.y = h;
            let mut out =
                unbound_widgets::shape_and_emit_settings_expander(700, &desc, control, text_ctx);
            push(scene, std::mem::take(&mut out));
            Vec2::new(w, h)
        }
        "SplitView" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_split_view_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "CalendarView" => {
            let w = if rect.width() > 0.0 {
                rect.width()
            } else {
                300.0
            };
            let h = if rect.height() > 0.0 {
                rect.height()
            } else {
                260.0
            };
            let cal_rect = Rect::new(rect.origin.x, rect.origin.y, w, h);
            let fixed_date = NaiveDate::new(2026, 1, 15).expect("valid parity calendar date");
            let mut state = CalendarState::new(fixed_date, CalendarSelectionMode::Single);
            state.set_first_day_of_week(0);
            state.is_today_highlighted = false;

            match case.state {
                "multiple_selected" => {
                    state.set_mode(CalendarSelectionMode::Multiple);
                    for day in [10, 15, 20] {
                        let d = NaiveDate::new(2026, 1, day).expect("valid multi-select date");
                        state.select(d);
                    }
                }
                "blackout" => {
                    state.select(fixed_date);
                    state.blackout_dates = vec![
                        NaiveDate::new(2026, 1, 18).expect("valid blackout date"),
                        NaiveDate::new(2026, 1, 19).expect("valid blackout date"),
                    ];
                }
                "year_mode" => {
                    state.select(fixed_date);
                    state.display_mode = CalendarDisplayMode::Year;
                }
                "decade_mode" => {
                    state.select(fixed_date);
                    state.display_mode = CalendarDisplayMode::Decade;
                }
                _ => {
                    state.select(fixed_date);
                }
            }

            let desc = DatePickerDesc::new(cal_rect)
                .with_z(700)
                .disabled(control.disabled);
            let mut output = emit_calendar_view(NODE, &desc, &state, control, text_ctx);
            for primitive in &mut output.primitives {
                let pt = primitive.prim_type_and_flags & 0xFF;
                if pt == PrimType::Glyph as u32
                    && Token::new(primitive.fill_token_or_uv as u16) == Token::PRIMARY
                {
                    primitive.fill_token_or_uv = Token::new(343).raw() as u32;
                }
            }
            push(scene, output);
            cal_rect.size
        }
        "TimePicker" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_time_picker_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "PersonPicture" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_person_picture_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "FontIcon" => {
            let size = if rect.width() > 0.0 {
                rect.width().min(if rect.height() > 0.0 {
                    rect.height()
                } else {
                    rect.width()
                })
            } else {
                unbound_widgets::slot_fixture::CANONICAL_FONT_ICON_SIZE
            };
            let total_r = Rect::new(rect.origin.x, rect.origin.y, size, size);
            let premixed_quads = if control.disabled && case.theme == "light" {
                text_ctx.shape_symbol_glyph(
                    unbound_widgets::slot_fixture::CANONICAL_FONT_ICON_GLYPH,
                    total_r,
                    unbound_widgets::slot_fixture::CANONICAL_FONT_ICON_FONT_SIZE,
                )
            } else {
                None
            };
            if let Some(quads) = premixed_quads {
                texture_quads.extend(quads);
                Vec2::new(size, size)
            } else {
                let fixture_state = FixtureState::from_control_state(control, checked);
                let fixture = unbound_widgets::slot_fixture::emit_canonical_font_icon_fixture(
                    rect,
                    fixture_state,
                    text_ctx,
                    700,
                );
                push(scene, fixture.output);
                fixture.total_size
            }
        }
        "Image" => {
            let fixture_state = FixtureState::from_control_state(control, checked);
            let fixture = unbound_widgets::slot_fixture::emit_canonical_image_fixture(
                rect,
                fixture_state,
                text_ctx,
                700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "WrapPanel" => {
            let fixture =
                crate::parity_fixtures::emit_wct_wrap_panel_fixture(rect, control, text_ctx, 700);
            push(scene, fixture.output);
            fixture.total_size
        }
        "StaggeredPanel" => {
            let fixture =
                crate::parity_fixtures::emit_wct_staggered_panel_fixture(NODE, rect, control, 700);
            push(scene, fixture.output);
            fixture.total_size
        }
        "TokenizingTextBox" => {
            let fixture = crate::parity_fixtures::emit_wct_tokenizing_text_box_fixture(
                NODE, rect, control, text_ctx, 700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "RadialGauge" => {
            let fixture = crate::parity_fixtures::emit_wct_radial_gauge_fixture(
                NODE, rect, control, text_ctx, 700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "GridSplitter" => {
            let fixture = crate::parity_fixtures::emit_wct_grid_splitter_fixture(
                NODE, rect, control, text_ctx, 700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "Shimmer" => {
            let fixture = crate::parity_fixtures::emit_wct_shimmer_fixture(rect, control, 700);
            push(scene, fixture.output);
            fixture.total_size
        }
        "ColorPalette" => {
            let fixture =
                crate::parity_fixtures::emit_wct_color_palette_fixture(NODE, rect, control, 700);
            push(scene, fixture.output);
            fixture.total_size
        }
        "ImageCropper" => {
            let fixture =
                crate::parity_fixtures::emit_wct_image_cropper_fixture(NODE, rect, control, 700);
            push(scene, fixture.output);
            fixture.total_size
        }
        "TableView" => {
            let fixture = crate::parity_fixtures::emit_community_table_view_fixture(
                NODE, rect, control, text_ctx, 700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "DataGrid" => {
            let fixture = crate::parity_fixtures::emit_community_data_grid_fixture(
                NODE, rect, control, text_ctx, 700,
            );
            push(scene, fixture.output);
            fixture.total_size
        }
        "TextParity" => {
            let (text, size, weight, family, color, is_accent) = match case.state {
                "caption_12" => (
                    "Caption 12px 0123456789",
                    12.0,
                    400,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "body_14_semibold" => (
                    "Button Settings OK Cancel",
                    14.0,
                    600,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "body_14_bold" => (
                    "Button Settings OK Cancel",
                    14.0,
                    700,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "body_14_disabled" => (
                    "Button Settings OK Cancel",
                    14.0,
                    400,
                    Some("Segoe UI Variable Text"),
                    PARITY_TEXT_DISABLED,
                    false,
                ),
                "body_14_stems" => (
                    "Illl111 ||| HHH",
                    14.0,
                    400,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "body_14_curves" => (
                    "OQeSWAoqe80",
                    14.0,
                    400,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "subtitle_20" => (
                    "Subtitle 20px",
                    20.0,
                    600,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "title_28" => (
                    "Title 28px",
                    28.0,
                    600,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "cjk_14" => (
                    "确定 取消 设置 0123", // lang-ok: CJK text parity sample
                    14.0,
                    400,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                "accent_14" => (
                    "Accent Label",
                    14.0,
                    400,
                    Some("Segoe UI Variable Text"),
                    Token::ON_PRIMARY,
                    true,
                ),
                "icon_16" => (
                    "\u{E713}",
                    16.0,
                    400,
                    Some("Segoe Fluent Icons"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
                _ => (
                    "Button Settings OK Cancel",
                    14.0,
                    400,
                    Some("Segoe UI Variable Text"),
                    Token::TEXT_PRIMARY,
                    false,
                ),
            };
            let left = if is_accent {
                let mut bg = WidgetOutput::default();
                bg.primitives
                    .push(primitive::surface(rect, 4.0, Token::PRIMARY, 690));
                push(scene, bg);
                rect.origin.x + 12.0
            } else {
                rect.origin.x
            };
            emit_text_left_middle(
                text_ctx, scene, text, rect, left, size, weight, family, color, 700,
            );
            rect.size
        }
        "Grid" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 88.0);
            let desc = unbound_widgets::GridPanelDesc::default_parity(target);
            let out =
                unbound_widgets::emit_grid_panel_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "Canvas" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 88.0);
            let desc = unbound_widgets::CanvasPanelDesc::default_parity(target);
            let out =
                unbound_widgets::emit_canvas_panel_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "RelativePanel" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 88.0);
            let desc = unbound_widgets::RelativePanelDesc::default_parity(target);
            let out = unbound_widgets::emit_relative_panel_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "VariableSizedWrapGrid" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 88.0);
            let desc = unbound_widgets::VariableSizedWrapGridDesc::default_parity(target);
            let out = unbound_widgets::emit_variable_sized_wrap_grid_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "Viewbox" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 180.0, 72.0);
            let desc = unbound_widgets::ViewboxDesc::default_parity(target);
            let out = unbound_widgets::emit_viewbox_with_shaper(NODE, &desc, control, |t, o, s| {
                shape_at(text_ctx, t, o, s)
            });
            push(scene, out);
            target.size
        }
        "ContentPresenter" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 44.0);
            let desc = unbound_widgets::ContentPresenterDesc::default_parity(target);
            let out = unbound_widgets::emit_content_presenter_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "TwoPaneView" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 240.0, 88.0);
            let desc = unbound_widgets::TwoPaneViewDesc::default_parity(target);
            let out =
                unbound_widgets::emit_two_pane_view_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "TextBlock" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 180.0, 19.0);
            let desc = unbound_widgets::TextBlockDesc::default_parity(target);
            let out =
                unbound_widgets::emit_text_block_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "RichTextBlockOverflow" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 56.0);
            let desc = unbound_widgets::RichTextBlockOverflowDesc::default_parity(target);
            let out = unbound_widgets::emit_rich_text_block_overflow_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "RadioButtons" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 180.0, 134.0);
            let desc = unbound_widgets::RadioButtonsDesc::default_parity(target);
            let out =
                unbound_widgets::emit_radio_buttons_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "AppBarElementContainer" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 160.0, 40.0);
            let desc = unbound_widgets::AppBarElementContainerDesc::default_parity(target);
            let out = unbound_widgets::emit_app_bar_element_container_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "SymbolIcon" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 32.0, 32.0);
            let desc = unbound_widgets::SymbolIconDesc::default_parity(target);
            let out =
                unbound_widgets::emit_symbol_icon_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at_styled(text_ctx, t, o, s, 400, Some("Segoe Fluent Icons"))
                });
            push(scene, out);
            target.size
        }
        "BitmapIcon" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 32.0, 32.0);
            let desc = unbound_widgets::BitmapIconDesc::default_parity(target);
            push(
                scene,
                unbound_widgets::emit_bitmap_icon(NODE, &desc, control),
            );
            target.size
        }
        "PathIcon" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 32.0, 32.0);
            let desc = unbound_widgets::PathIconDesc::default_parity(target);
            push(scene, unbound_widgets::emit_path_icon(NODE, &desc, control));
            target.size
        }
        "ImageIcon" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 32.0, 32.0);
            let desc = unbound_widgets::ImageIconDesc::default_parity(target);
            push(
                scene,
                unbound_widgets::emit_image_icon(NODE, &desc, control),
            );
            target.size
        }
        "ItemsControl" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 88.0);
            let desc = unbound_widgets::ItemsControlDesc::default_parity(target);
            let out =
                unbound_widgets::emit_items_control_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "ItemsRepeater" => {
            let container = Rect::new(rect.origin.x, rect.origin.y, 200.0, 92.0);
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 86.0);
            let desc = unbound_widgets::ItemsRepeaterDesc::default_parity(target);
            let out = unbound_widgets::emit_items_repeater_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            container.size
        }
        "SemanticZoom" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 92.0);
            let desc = unbound_widgets::SemanticZoomDesc::default_parity(target);
            let out =
                unbound_widgets::emit_semantic_zoom_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "ScrollViewer" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 88.0);
            let desc = unbound_widgets::ScrollViewerDesc::default_parity(target);
            let out =
                unbound_widgets::emit_scroll_viewer_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "ScrollPresenter" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 84.0);
            let desc = unbound_widgets::ScrollPresenterDesc::default_parity(target);
            let out = unbound_widgets::emit_scroll_presenter_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "Frame" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 88.0);
            let desc = unbound_widgets::FrameDesc::default_parity(target);
            let out = unbound_widgets::emit_frame_with_shaper(NODE, &desc, control, |t, o, s| {
                shape_at(text_ctx, t, o, s)
            });
            push(scene, out);
            target.size
        }
        "Popup" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 68.0);
            let anchor = Rect::new(target.origin.x, target.origin.y, target.width(), 0.0);
            let viewport = Rect::new(
                target.origin.x,
                target.origin.y,
                target.width(),
                target.height(),
            );
            let mut desc = unbound_widgets::PopoverDesc::new(anchor, viewport, target.size);
            desc.placement = unbound_widgets::Placement::BottomStart;
            desc.z = 200;
            desc.backdrop_blur = 0.0;
            let pop_r = desc.rect();
            let mut out = unbound_widgets::emit_popover(NODE, NODE, &desc, control).output;
            let surface_ctx = unbound_widgets::SurfaceContext {
                theme: if case.theme == "dark" {
                    ThemeKind::Dark
                } else {
                    ThemeKind::Light
                },
                ..unbound_widgets::SurfaceContext::default()
            };
            let mut resolved_prims = Vec::new();
            for mut chrome in out.surfaces.drain(..) {
                if chrome.node == 0 {
                    chrome.node = NODE;
                }
                let resolved = chrome.resolve(surface_ctx);
                debug_assert!(resolved.backdrop.is_none());
                resolved_prims.extend(resolved.primitives);
            }
            resolved_prims.append(&mut out.primitives);
            out.primitives = resolved_prims;

            let inner_x = pop_r.origin.x + 12.0;
            let inner_w = (pop_r.width() - 24.0).max(0.0);
            let title_y = pop_r.origin.y + 10.0;
            let divider_y = title_y + 26.0;
            let divider_color = if control.disabled {
                Token::CONTROL_DISABLED_BORDER
            } else {
                Token::DIVIDER
            };
            let title_color = if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let body_color = if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            out.primitives.push(primitive::surface(
                Rect::new(inner_x, divider_y, inner_w, 1.0),
                0.0,
                divider_color,
                desc.z.saturating_add(1),
            ));
            let title_quads = shape_at(
                text_ctx,
                "Popup Surface",
                Vec2::new(inner_x, title_y + 4.0),
                14.0,
            );
            primitive::glyphs(
                &title_quads,
                title_color,
                desc.z.saturating_add(2),
                &mut out.primitives,
                &mut out.payloads,
            );
            let body_quads = shape_at(
                text_ctx,
                "Unanchored overlay",
                Vec2::new(inner_x, divider_y + 8.0),
                13.0,
            );
            primitive::glyphs(
                &body_quads,
                body_color,
                desc.z.saturating_add(2),
                &mut out.primitives,
                &mut out.payloads,
            );
            push(scene, out);
            target.size
        }
        "MediaTransportControls" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 240.0, 80.0);
            let desc = unbound_widgets::MediaTransportControlsDesc::new(target);
            let mtc_state = unbound_widgets::MediaTransportControlsState::new(120.0);
            push(
                scene,
                unbound_widgets::emit_media_transport_controls(
                    NODE,
                    &desc,
                    &mtc_state,
                    control,
                    &[],
                ),
            );
            target.size
        }
        "MediaPlayerElement" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 240.0, 112.0);
            let desc = unbound_widgets::MediaPlayerElementDesc::default_parity(target);
            let out = unbound_widgets::emit_media_player_element_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "AnimatedIcon" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 32.0, 32.0);
            let desc = unbound_widgets::AnimatedIconDesc::default_parity(target);
            push(
                scene,
                unbound_widgets::emit_animated_icon(NODE, &desc, control),
            );
            target.size
        }
        "AnimatedVisualPlayer" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 160.0, 72.0);
            let desc = unbound_widgets::AnimatedVisualPlayerDesc::default_parity(target);
            let out = unbound_widgets::emit_animated_visual_player_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "ParallaxView" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 84.0);
            let desc = unbound_widgets::ParallaxViewDesc::default_parity(target);
            let out =
                unbound_widgets::emit_parallax_view_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "MarkdownTextBlock" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 240.0, 88.0);
            let desc = unbound_widgets::MarkdownTextBlockDesc::new(target);
            let md_state = unbound_widgets::MarkdownTextBlockState::from_markdown(
                "# Heading\n\nBody text with **bold**.",
            );
            push(
                scene,
                unbound_widgets::emit_markdown_text_block(NODE, &desc, &md_state, control, &[]),
            );
            target.size
        }
        "UniformGrid" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 84.0);
            let desc = unbound_widgets::UniformGridDesc::default_parity(target);
            let out =
                unbound_widgets::emit_uniform_grid_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "ConstrainedBox" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 180.0, 90.0);
            let desc = unbound_widgets::ConstrainedBoxDesc::default_parity(target);
            let out = unbound_widgets::emit_constrained_box_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "DockPanel" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 92.0);
            let desc = unbound_widgets::DockPanelDesc::default_parity(target);
            let out =
                unbound_widgets::emit_dock_panel_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "SwitchPresenter" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 180.0, 48.0);
            let desc = unbound_widgets::SwitchPresenterDesc::default_parity(target);
            let out = unbound_widgets::emit_switch_presenter_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "HeaderedItemsControl" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 96.0);
            let desc = unbound_widgets::HeaderedItemsControlDesc::default_parity(target);
            let out = unbound_widgets::emit_headered_items_control_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "HeaderedTreeView" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 108.0);
            let desc = unbound_widgets::HeaderedTreeViewDesc::default_parity(target);
            let out = unbound_widgets::emit_headered_tree_view_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "PropertySizer" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 12.0, 96.0);
            let desc = unbound_widgets::PropertySizerDesc::default_parity(target);
            push(
                scene,
                unbound_widgets::emit_property_sizer(NODE, &desc, control),
            );
            target.size
        }
        "ContentSizer" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 12.0, 96.0);
            let desc = unbound_widgets::ContentSizerDesc::default_parity(target);
            push(
                scene,
                unbound_widgets::emit_content_sizer(NODE, &desc, control),
            );
            target.size
        }
        "ColorPickerButton" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 72.0, 32.0);
            let desc = unbound_widgets::ColorPickerButtonDesc::default_parity(target);
            let out = unbound_widgets::emit_color_picker_button_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "WrapLayout" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 76.0);
            let desc = unbound_widgets::WrapLayoutDesc::default_parity(target);
            let out =
                unbound_widgets::emit_wrap_layout_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "StaggeredLayout" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 96.0);
            let desc = unbound_widgets::StaggeredLayoutDesc::default_parity(target);
            let out = unbound_widgets::emit_staggered_layout_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "Segmented" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 216.0, 34.0);
            let desc = unbound_widgets::SegmentedDesc::default_parity(target);
            let out =
                unbound_widgets::emit_segmented_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "LayoutTransformControl" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 160.0, 64.0);
            let desc = unbound_widgets::LayoutTransformControlDesc::default_parity(target);
            let out = unbound_widgets::emit_layout_transform_control_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "MetadataControl" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 28.0);
            let desc = unbound_widgets::MetadataControlDesc::default_parity(target);
            let out = unbound_widgets::emit_metadata_control_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "TabbedCommandBar" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 240.0, 76.0);
            let desc = unbound_widgets::TabbedCommandBarDesc::default_parity(target);
            let out = unbound_widgets::emit_tabbed_command_bar_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "RichSuggestBox" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 220.0, 36.0);
            let desc = unbound_widgets::RichSuggestBoxDesc::default_parity(target);
            let out = unbound_widgets::emit_rich_suggest_box_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "DataTable" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 240.0, 88.0);
            let desc = unbound_widgets::DataTablePanelDesc::default_parity(target);
            let out = unbound_widgets::emit_data_table_panel_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "CanvasLayout" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 200.0, 88.0);
            let desc = unbound_widgets::CanvasLayoutDesc::default_parity(target);
            let out =
                unbound_widgets::emit_canvas_layout_with_shaper(NODE, &desc, control, |t, o, s| {
                    shape_at(text_ctx, t, o, s)
                });
            push(scene, out);
            target.size
        }
        "StackedNotificationsBehavior" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 240.0, 56.0);
            let desc = unbound_widgets::StackedNotificationsBehaviorDesc::default_parity(target);
            let out = unbound_widgets::emit_stacked_notifications_behavior_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        "Shadow" => {
            let target = Rect::new(rect.origin.x, rect.origin.y, 180.0, 72.0);
            let desc = unbound_widgets::AttachedShadowDesc::default_parity(target);
            let out = unbound_widgets::emit_attached_shadow_with_shaper(
                NODE,
                &desc,
                control,
                |t, o, s| shape_at(text_ctx, t, o, s),
            );
            push(scene, out);
            target.size
        }
        other => return Err(format!("unimplemented parity control: {other}")),
    };

    Ok(intrinsic)
}

#[allow(dead_code)]
fn shape_at(
    text_ctx: &mut TextCtx<'_>,
    text: &str,
    origin: Vec2,
    size: f32,
) -> Vec<unbound_text::GlyphQuad> {
    shape_at_styled(text_ctx, text, origin, size, 400, None)
}

fn shape_at_styled(
    text_ctx: &mut TextCtx<'_>,
    text: &str,
    origin: Vec2,
    size: f32,
    weight: u16,
    family: Option<&str>,
) -> Vec<unbound_text::GlyphQuad> {
    if text.is_empty() {
        return Vec::new();
    }
    let scale = text_ctx.effective_raster_scale();
    let mut style = unbound_text::TextStyle::sized(size * scale);
    style.weight = weight;
    style.family = family.map(str::to_owned);
    let shaped = match text_ctx.engine.shape_laid_out(text, &style) {
        Some(shaped) => shaped,
        None => text_ctx.engine.shape(text, &style),
    };
    let mut quads = text_ctx.cache.quads_for(
        text_ctx.engine,
        &shaped,
        Vec2::new(origin.x * scale, origin.y * scale),
        400,
        false,
    );
    if (scale - 1.0).abs() > 1e-6 {
        for quad in &mut quads {
            quad.rect.origin.x /= scale;
            quad.rect.origin.y /= scale;
            quad.rect.size.x /= scale;
            quad.rect.size.y /= scale;
        }
    }
    quads
}

fn emit_quads(scene: &mut Gallery, quads: &[unbound_text::GlyphQuad], color: Token, z: u16) {
    let mut out = WidgetOutput::default();
    primitive::glyphs(quads, color, z, &mut out.primitives, &mut out.payloads);
    push(scene, out);
}

fn emit_texture(scene: &mut Gallery, rect: Rect, radius: f32, uv0: Vec2, uv1: Vec2, z: u16) {
    let mut primitive = primitive::instance(
        rect,
        [radius; 4],
        PARITY_WHITE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Image,
        SubElement::Content,
        z,
    );
    primitive.border_token_or_tex = PARITY_RGBA_LAYER;
    primitive.extra_payload_idx = scene.payloads.len() as u32;
    scene.payloads.push(GpuPayload {
        p0: [uv0.x, uv0.y],
        p1: [uv1.x, uv1.y],
        p2: [0.0, 0.0],
        line_width: 0.0,
        extra: 0,
        flags: 0,
        _reserved: [0; 3],
    });
    scene.primitives.push(primitive);
}

#[allow(clippy::too_many_arguments)]
fn emit_text_left_middle(
    text_ctx: &mut TextCtx<'_>,
    scene: &mut Gallery,
    text: &str,
    rect: Rect,
    left: f32,
    size: f32,
    weight: u16,
    family: Option<&str>,
    color: Token,
    z: u16,
) {
    let label = Rect::new(
        left,
        rect.origin.y,
        (rect.max().x - left).max(1.0),
        rect.height(),
    );
    let quads = text_ctx.shape_line_styled(
        text,
        label,
        size,
        weight,
        family,
        unbound_widgets::AlignX::Left,
        unbound_widgets::AlignY::Middle,
    );
    emit_quads(scene, &quads, color, z);
}

#[allow(clippy::too_many_arguments)]
fn emit_icon_centered(
    text_ctx: &mut TextCtx<'_>,
    scene: &mut Gallery,
    glyph: &str,
    rect: Rect,
    size: f32,
    color: Token,
    z: u16,
) {
    let quads = icon_quads(text_ctx, glyph, rect, size);
    emit_quads(scene, &quads, color, z);
}

fn icon_quads(
    text_ctx: &mut TextCtx<'_>,
    glyph: &str,
    rect: Rect,
    size: f32,
) -> Vec<unbound_text::GlyphQuad> {
    let Some(family) = text_ctx.symbol_font_family().map(str::to_owned) else {
        return Vec::new();
    };
    let scale = text_ctx.effective_raster_scale();
    let mut style = unbound_text::TextStyle::sized(size * scale);
    style.family = Some(family.clone());
    let measured = text_ctx.engine.measure(glyph, &style);
    let width = measured.x / scale;
    let height = measured.y / scale;
    let origin = Vec2::new(
        rect.center().x - width * 0.5,
        rect.center().y - height * 0.5,
    );
    shape_at_styled(text_ctx, glyph, origin, size, 400, Some(family.as_str()))
}

fn navigation_view_overflow_menu_items() -> Vec<unbound_widgets::NavigationViewMenuItem> {
    vec![
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(2, "Library").with_glyph("\u{E8F1}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(3, "Analytics").with_glyph("\u{E908}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(4, "Reports").with_glyph("\u{E8A5}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(5, "Projects").with_glyph("\u{E8B7}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(6, "Tasks").with_glyph("\u{E762}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(7, "Calendar").with_glyph("\u{E787}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(8, "Messages").with_glyph("\u{E715}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(9, "Contacts").with_glyph("\u{E77B}"),
        ),
        unbound_widgets::NavigationViewMenuItem::item(
            unbound_widgets::NavigationViewItem::new(10, "Archive").with_glyph("\u{E7B8}"),
        ),
    ]
}

fn navigation_view_parity_desc(
    control: &str,
    nav_r: Rect,
    checked: bool,
) -> (unbound_widgets::NavigationViewDesc, Vec<u64>) {
    match control {
        "NavigationViewLeftClosed" => (
            unbound_widgets::NavigationViewDesc::new(
                nav_r,
                vec![
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(2, "Library")
                            .with_glyph("\u{E8F1}"),
                    ),
                ],
            )
            .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::Left)
            .is_pane_open(false)
            .is_settings_visible(true)
            .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(1)),
            Vec::new(),
        ),
        "NavigationViewLeftCompact" => (
            unbound_widgets::NavigationViewDesc::new(
                nav_r,
                vec![
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(2, "Library")
                            .with_glyph("\u{E8F1}"),
                    ),
                ],
            )
            .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::LeftCompact)
            .open_pane_length(220.0)
            .is_pane_open(true)
            .is_settings_visible(true)
            .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(1)),
            Vec::new(),
        ),
        "NavigationViewLeftMinimal" => (
            unbound_widgets::NavigationViewDesc::new(
                nav_r,
                vec![
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(2, "Library")
                            .with_glyph("\u{E8F1}"),
                    ),
                ],
            )
            .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::LeftMinimal)
            .is_pane_open(checked)
            .is_settings_visible(true)
            .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(1)),
            Vec::new(),
        ),
        "NavigationViewTop" => (
            unbound_widgets::NavigationViewDesc::new(
                nav_r,
                vec![
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(2, "Library")
                            .with_glyph("\u{E8F1}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(3, "Analytics")
                            .with_glyph("\u{E908}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(4, "Reports")
                            .with_glyph("\u{E8A5}"),
                    ),
                ],
            )
            .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::Top)
            .overflow_label_mode(unbound_widgets::NavigationViewOverflowLabelMode::NoLabel)
            .is_settings_visible(true)
            .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(1)),
            Vec::new(),
        ),
        "NavigationViewHierarchical" => (
            unbound_widgets::NavigationViewDesc::new(
                nav_r,
                vec![
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(2, "Collections")
                            .with_glyph("\u{E8B7}")
                            .selects_on_invoked(false)
                            .with_children(vec![
                                unbound_widgets::NavigationViewMenuItem::item(
                                    unbound_widgets::NavigationViewItem::new(21, "Notes")
                                        .with_glyph("\u{E7C3}"),
                                ),
                                unbound_widgets::NavigationViewMenuItem::item(
                                    unbound_widgets::NavigationViewItem::new(22, "Mail")
                                        .with_glyph("\u{E715}"),
                                ),
                            ]),
                    ),
                ],
            )
            .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::Left)
            .open_pane_length(220.0)
            .is_pane_open(true)
            .is_settings_visible(true)
            .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
            .selected_item(Some(22)),
            vec![2],
        ),
        "NavigationViewChrome" => (
            unbound_widgets::NavigationViewDesc::new(
                nav_r,
                vec![
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(2, "Library")
                            .with_glyph("\u{E8F1}"),
                    ),
                ],
            )
            .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::Left)
            .open_pane_length(220.0)
            .is_pane_open(true)
            .is_settings_visible(true)
            .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Visible)
            .is_back_enabled(true)
            .pane_title("Menu")
            .header("Home")
            .with_auto_suggest_box("Search")
            .selected_item(Some(1)),
            Vec::new(),
        ),
        "NavigationViewOverflow" => (
            unbound_widgets::NavigationViewDesc::new(nav_r, navigation_view_overflow_menu_items())
                .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::Left)
                .open_pane_length(220.0)
                .is_pane_open(true)
                .is_settings_visible(true)
                .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
                .selected_item(Some(1)),
            Vec::new(),
        ),
        "NavigationViewLeftClosedOverflow" => (
            unbound_widgets::NavigationViewDesc::new(nav_r, navigation_view_overflow_menu_items())
                .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::Left)
                .is_pane_open(false)
                .is_settings_visible(true)
                .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
                .selected_item(Some(1)),
            Vec::new(),
        ),
        _ => (
            unbound_widgets::NavigationViewDesc::new(
                nav_r,
                vec![
                    unbound_widgets::NavigationViewMenuItem::header("Workspace"),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(1, "Home").with_glyph("\u{E80F}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(2, "Library")
                            .with_glyph("\u{E8F1}"),
                    ),
                    unbound_widgets::NavigationViewMenuItem::separator(),
                    unbound_widgets::NavigationViewMenuItem::item(
                        unbound_widgets::NavigationViewItem::new(3, "Analytics")
                            .with_glyph("\u{E908}"),
                    ),
                ],
            )
            .pane_display_mode(unbound_widgets::NavigationViewPaneDisplayMode::Left)
            .open_pane_length(220.0)
            .is_pane_open(true)
            .is_settings_visible(true)
            .is_back_button_visible(unbound_widgets::NavigationViewBackButtonVisible::Collapsed)
            .footer_menu_items(vec![unbound_widgets::NavigationViewMenuItem::item(
                unbound_widgets::NavigationViewItem::new(90, "Account").with_glyph("\u{E77B}"),
            )])
            .selected_item(Some(1)),
            Vec::new(),
        ),
    }
}

fn push(scene: &mut Gallery, mut output: unbound_widgets::WidgetOutput) {
    let payload_base = scene.payloads.len() as u32;
    let clip_base = if output.clips.is_empty() {
        None
    } else {
        let base = scene.clips.len() as u32;
        scene.clips.extend(output.clips);
        Some(base)
    };
    for primitive in &mut output.primitives {
        if matches!(
            primitive.prim_type(),
            PrimType::Glyph | PrimType::GlyphColor | PrimType::Image | PrimType::Curve
        ) {
            primitive.extra_payload_idx = primitive.extra_payload_idx.saturating_add(payload_base);
        }
        if let Some(base) = clip_base {
            if primitive.clip_idx != unbound_gpu::data::CLIP_NONE {
                primitive.clip_idx = primitive.clip_idx.saturating_add(base);
            }
        }
    }
    for mut icon in output.icons {
        if let Some(base) = clip_base {
            if icon.clip_idx != unbound_gpu::data::CLIP_NONE {
                icon.clip_idx = icon.clip_idx.saturating_add(base);
            }
        }
        scene.pending_icons.push(icon);
    }
    let max_z = output
        .primitives
        .iter()
        .map(unbound_gpu::data::GpuPrimitiveInstance::depth_u16)
        .max()
        .unwrap_or(710);
    scene.primitives.extend(output.primitives);
    scene.payloads.extend(output.payloads);
    if let Some(spec) = output.focus_visual {
        let z_inner = max_z.saturating_add(2);
        let z_outer = max_z.saturating_add(3);
        let [inner, outer] = unbound_widgets::build_focus_adorner_primitives(
            spec,
            z_inner,
            z_outer,
            unbound_gpu::data::CLIP_NONE,
            1.0,
        );
        if spec.double_layer {
            scene.primitives.push(inner);
        }
        scene.primitives.push(outer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_supported_controls_have_explicit_branches_without_unimplemented_error() {
        let states = ["normal", "disabled", "checked", "focused"];
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut texture_quads = Vec::new();
        let bounds = Rect::new(0.0, 0.0, 320.0, 240.0);

        for control in SUPPORTED_CONTROLS {
            for state in states {
                let case = ParityCase {
                    control,
                    state,
                    theme: "light",
                    backdrop: "solid",
                };
                let mut scene = Gallery::new();
                let res = emit_case(&case, bounds, &mut scene, &mut text_ctx, &mut texture_quads);
                assert!(
                    res.is_ok(),
                    "control '{control}' in state '{state}' failed with error: {:?}",
                    res.err()
                );
            }
        }
    }

    #[test]
    fn test_unimplemented_control_triggers_explicit_error_and_blocks_fallback() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut texture_quads = Vec::new();
        let bounds = Rect::new(0.0, 0.0, 320.0, 240.0);
        let case = ParityCase {
            control: "UnknownFutureWidget",
            state: "normal",
            theme: "light",
            backdrop: "solid",
        };
        let mut scene = Gallery::new();
        let res = emit_case(&case, bounds, &mut scene, &mut text_ctx, &mut texture_quads);
        assert!(res.is_err());
        assert_eq!(
            res.err().unwrap(),
            "unimplemented parity control: UnknownFutureWidget"
        );
    }

    fn has_vertical_idle_scrollbar_thumb(scene: &Gallery) -> bool {
        scene.primitives.iter().any(|prim| {
            prim.prim_type() == PrimType::RoundedRect
                && (prim.size[0] - unbound_widgets::SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01
                && prim.opacity() > 0.1
        })
    }

    fn has_horizontal_idle_scrollbar_thumb(scene: &Gallery) -> bool {
        scene.primitives.iter().any(|prim| {
            prim.prim_type() == PrimType::RoundedRect
                && (prim.size[1] - unbound_widgets::SCROLLBAR_THUMB_IDLE_WIDTH).abs() < 0.01
                && prim.opacity() > 0.1
        })
    }

    fn has_scrollbar_hit(
        hits: &[unbound_input::HitRegion],
        owner_node: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> bool {
        let track = unbound_widgets::scrollbar_track_node(owner_node, axis);
        let thumb = unbound_widgets::scrollbar_thumb_node(owner_node, axis);
        hits.iter().any(|h| h.node == track || h.node == thumb)
    }

    #[test]
    fn test_navigation_view_overflow_emits_visible_scrollbar() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut texture_quads = Vec::new();
        let bounds = Rect::new(0.0, 0.0, 360.0, 280.0);
        let case = ParityCase::new("NavigationViewOverflow", "normal", "light");
        let mut scene = Gallery::new();
        let res = emit_case(&case, bounds, &mut scene, &mut text_ctx, &mut texture_quads);
        assert!(res.is_ok(), "NavigationViewOverflow emit failed: {res:?}");
        assert!(
            has_vertical_idle_scrollbar_thumb(&scene),
            "NavigationViewOverflow must emit a visible Win11 idle scrollbar thumb"
        );

        let (desc, _) = navigation_view_parity_desc("NavigationViewOverflow", bounds, false);
        let mut nav_state = unbound_widgets::NavigationViewState::from_desc(&desc);
        nav_state.set_animations_enabled(false, &desc);
        let emitted = unbound_widgets::emit_navigation_view(
            700,
            &desc,
            ControlState::default(),
            &nav_state,
            &mut text_ctx,
        );
        let bar = desc
            .menu_scrollbar_desc(&emitted.layout, &nav_state, false)
            .expect("NavigationViewOverflow must produce a vertical scrollbar descriptor");
        assert!(
            bar.is_overflowing(),
            "NavigationViewOverflow menu content must overflow viewport"
        );
        assert!(
            has_scrollbar_hit(
                &emitted.output.sub_hits,
                700,
                unbound_widgets::ScrollbarAxis::Vertical,
            ),
            "NavigationViewOverflow must emit vertical scrollbar hit regions"
        );
    }

    #[test]
    fn test_navigation_view_left_closed_overflow_and_non_overflow_scrollbar_contract() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut texture_quads = Vec::new();
        let bounds = Rect::new(0.0, 0.0, 360.0, 280.0);

        let non_overflow_case = ParityCase::new("NavigationViewLeftClosed", "normal", "light");
        let mut non_overflow_scene = Gallery::new();
        let res = emit_case(
            &non_overflow_case,
            bounds,
            &mut non_overflow_scene,
            &mut text_ctx,
            &mut texture_quads,
        );
        assert!(res.is_ok(), "NavigationViewLeftClosed emit failed: {res:?}");
        assert!(
            !has_vertical_idle_scrollbar_thumb(&non_overflow_scene),
            "NavigationViewLeftClosed must not emit scrollbar thumb primitives"
        );

        let (closed_desc, _) =
            navigation_view_parity_desc("NavigationViewLeftClosed", bounds, false);
        let mut closed_state = unbound_widgets::NavigationViewState::from_desc(&closed_desc);
        closed_state.set_animations_enabled(false, &closed_desc);
        let closed_emitted = unbound_widgets::emit_navigation_view(
            700,
            &closed_desc,
            ControlState::default(),
            &closed_state,
            &mut text_ctx,
        );
        let closed_bar = closed_desc
            .menu_scrollbar_desc(&closed_emitted.layout, &closed_state, false)
            .expect("Left mode must return a scrollbar descriptor for overflow inspection");
        assert!(
            !closed_bar.is_overflowing(),
            "NavigationViewLeftClosed must not overflow with only 2 menu items"
        );
        assert!(
            !has_scrollbar_hit(
                &closed_emitted.output.sub_hits,
                700,
                unbound_widgets::ScrollbarAxis::Vertical,
            ),
            "NavigationViewLeftClosed must emit zero scrollbar hit regions"
        );

        let closed_overflow_case =
            ParityCase::new("NavigationViewLeftClosedOverflow", "normal", "light");
        let mut closed_overflow_scene = Gallery::new();
        let res = emit_case(
            &closed_overflow_case,
            bounds,
            &mut closed_overflow_scene,
            &mut text_ctx,
            &mut texture_quads,
        );
        assert!(
            res.is_ok(),
            "NavigationViewLeftClosedOverflow emit failed: {res:?}"
        );
        assert!(
            !has_vertical_idle_scrollbar_thumb(&closed_overflow_scene),
            "NavigationViewLeftClosedOverflow idle state must auto-hide scrollbar thumb"
        );

        let (overflow_desc, _) =
            navigation_view_parity_desc("NavigationViewLeftClosedOverflow", bounds, false);
        let mut overflow_state = unbound_widgets::NavigationViewState::from_desc(&overflow_desc);
        overflow_state.set_animations_enabled(false, &overflow_desc);
        let idle_emitted = unbound_widgets::emit_navigation_view(
            700,
            &overflow_desc,
            ControlState::default(),
            &overflow_state,
            &mut text_ctx,
        );
        let idle_bar = overflow_desc
            .menu_scrollbar_desc(&idle_emitted.layout, &overflow_state, false)
            .expect("NavigationViewLeftClosedOverflow must return a scrollbar descriptor");
        assert!(
            idle_bar.is_overflowing(),
            "NavigationViewLeftClosedOverflow must trigger vertical menu overflow"
        );
        assert_eq!(
            idle_bar.visibility,
            unbound_widgets::ScrollBarVisibility::Hidden,
            "NavigationViewLeftClosedOverflow idle state must hide scrollbar under Auto policy"
        );
        assert!(
            !has_scrollbar_hit(
                &idle_emitted.output.sub_hits,
                700,
                unbound_widgets::ScrollbarAxis::Vertical,
            ),
            "NavigationViewLeftClosedOverflow idle state must emit zero scrollbar hit regions"
        );

        overflow_state.pane_hovered = true;
        let hover_emitted = unbound_widgets::emit_navigation_view(
            700,
            &overflow_desc,
            ControlState::default(),
            &overflow_state,
            &mut text_ctx,
        );
        let hover_bar = overflow_desc
            .menu_scrollbar_desc(&hover_emitted.layout, &overflow_state, false)
            .expect("hovered NavigationViewLeftClosedOverflow must return a scrollbar descriptor");
        assert_eq!(
            hover_bar.visibility,
            unbound_widgets::ScrollBarVisibility::Auto,
            "hovered NavigationViewLeftClosedOverflow must reveal scrollbar"
        );
        assert!(
            has_scrollbar_hit(
                &hover_emitted.output.sub_hits,
                700,
                unbound_widgets::ScrollbarAxis::Vertical,
            ),
            "hovered NavigationViewLeftClosedOverflow must emit vertical scrollbar hit regions"
        );
    }

    #[test]
    fn test_navigation_view_top_uses_overflow_popup_without_horizontal_scrollbar() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut texture_quads = Vec::new();
        let bounds = Rect::new(0.0, 0.0, 360.0, 200.0);
        let case = ParityCase::new("NavigationViewTop", "normal", "light");
        let mut scene = Gallery::new();
        let res = emit_case(&case, bounds, &mut scene, &mut text_ctx, &mut texture_quads);
        assert!(res.is_ok(), "NavigationViewTop emit failed: {res:?}");
        assert!(
            !has_horizontal_idle_scrollbar_thumb(&scene),
            "NavigationViewTop must not emit horizontal scrollbar thumb primitives"
        );

        let (top_desc, _) = navigation_view_parity_desc("NavigationViewTop", bounds, false);
        let mut top_state = unbound_widgets::NavigationViewState::from_desc(&top_desc);
        top_state.set_animations_enabled(false, &top_desc);
        let top_emitted = unbound_widgets::emit_navigation_view(
            700,
            &top_desc,
            ControlState::default(),
            &top_state,
            &mut text_ctx,
        );
        assert!(
            top_emitted.layout.overflow_button_rect.is_some(),
            "NavigationViewTop must keep MenuOverflowPopup (...) button when items overflow"
        );
        assert!(
            top_desc
                .menu_scrollbar_desc(&top_emitted.layout, &top_state, false)
                .is_none(),
            "NavigationViewTop must not produce any scrollbar descriptor"
        );
        assert!(
            !has_scrollbar_hit(
                &top_emitted.output.sub_hits,
                700,
                unbound_widgets::ScrollbarAxis::Horizontal,
            ) && !has_scrollbar_hit(
                &top_emitted.output.sub_hits,
                700,
                unbound_widgets::ScrollbarAxis::Vertical,
            ),
            "NavigationViewTop must emit zero scrollbar hit regions"
        );
    }

    #[test]
    fn test_calendar_view_direct_real_widget_and_multi_state_parity() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut texture_quads = Vec::new();
        let bounds = Rect::new(0.0, 0.0, 300.0, 260.0);

        for state in [
            "normal",
            "disabled",
            "focused",
            "multiple_selected",
            "blackout",
            "year_mode",
            "decade_mode",
        ] {
            let case = ParityCase::new("CalendarView", state, "light");
            let mut scene = Gallery::new();
            let res = emit_case(&case, bounds, &mut scene, &mut text_ctx, &mut texture_quads);
            let size =
                res.unwrap_or_else(|err| panic!("CalendarView state '{state}' emit failed: {err}"));
            assert_eq!(size, Vec2::new(300.0, 260.0));
            assert!(
                !scene.primitives.is_empty(),
                "CalendarView state '{state}' must emit primitives"
            );
            assert!(
                !scene.clips.is_empty(),
                "CalendarView state '{state}' must emit ADR-0042 local clip node"
            );
        }
    }

    #[test]
    fn test_wct_basic_layout_and_input_controls_emit_and_map_catalog() {
        let wct_controls = [
            ("WrapPanel", unbound_widgets::WidgetCatalogId::Wrap),
            ("StaggeredPanel", unbound_widgets::WidgetCatalogId::Masonry),
            (
                "TokenizingTextBox",
                unbound_widgets::WidgetCatalogId::TagInput,
            ),
            (
                "RangeSelector",
                unbound_widgets::WidgetCatalogId::RangeSelector,
            ),
            ("RadialGauge", unbound_widgets::WidgetCatalogId::RadialGauge),
            (
                "HeaderedContentControl",
                unbound_widgets::WidgetCatalogId::HeaderedContentControl,
            ),
            ("GridSplitter", unbound_widgets::WidgetCatalogId::SplitPane),
            ("Shimmer", unbound_widgets::WidgetCatalogId::Skeleton),
            (
                "ColorPalette",
                unbound_widgets::WidgetCatalogId::ColorSwatch,
            ),
        ];

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let bounds = Rect::new(0.0, 0.0, 260.0, 160.0);

        for (name, expected_id) in wct_controls {
            assert!(
                SUPPORTED_CONTROLS.contains(&name),
                "missing WCT control in SUPPORTED_CONTROLS: {name}"
            );
            assert_eq!(
                catalog_id_for(name),
                Some(expected_id),
                "unexpected catalog_id_for({name})"
            );
            for state in ["normal", "disabled", "focused"] {
                let case = ParityCase::new(name, state, "light");
                let mut scene = Gallery::new();
                let mut texture_quads = Vec::new();
                let size = emit_case(&case, bounds, &mut scene, &mut text_ctx, &mut texture_quads)
                    .expect("WCT parity fixture should emit cleanly");
                assert!(size.x > 0.0 && size.y > 0.0, "{name} returned empty size");
                assert!(
                    !scene.primitives.is_empty(),
                    "{name} in state {state} emitted no primitives"
                );
            }
        }
    }

    #[test]
    fn test_complex_community_controls_emit_and_match_catalog_cs() {
        let complex_controls = [
            (
                "ImageCropper",
                unbound_widgets::WidgetCatalogId::ImageCropper,
            ),
            ("TableView", unbound_widgets::WidgetCatalogId::Table),
            ("DataGrid", unbound_widgets::WidgetCatalogId::DataGrid),
        ];

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let bounds = Rect::new(0.0, 0.0, 360.0, 180.0);

        for (name, expected_id) in complex_controls {
            assert!(
                SUPPORTED_CONTROLS.contains(&name),
                "missing complex community control in SUPPORTED_CONTROLS: {name}"
            );
            assert_eq!(
                catalog_id_for(name),
                Some(expected_id),
                "unexpected catalog_id_for({name})"
            );
            for state in ["normal", "disabled", "focused"] {
                let case = ParityCase::new(name, state, "light");
                let mut scene = Gallery::new();
                let mut texture_quads = Vec::new();
                let size = emit_case(&case, bounds, &mut scene, &mut text_ctx, &mut texture_quads)
                    .expect("complex community parity fixture should emit cleanly");
                assert!(size.x > 0.0 && size.y > 0.0, "{name} returned empty size");
                assert!(
                    !scene.primitives.is_empty(),
                    "{name} in state {state} emitted no primitives"
                );
            }
        }

        let catalog_path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/winui-reference/Catalog.cs");
        let catalog_src = std::fs::read_to_string(&catalog_path)
            .expect("failed to read tools/winui-reference/Catalog.cs");
        let start = catalog_src
            .find("ControlNameList =")
            .expect("ControlNameList declaration not found in Catalog.cs");
        let body_start = catalog_src
            .get(start..)
            .expect("ControlNameList start boundary")
            .find('{')
            .map(|offset| start + offset + 1)
            .expect("ControlNameList opening brace not found");
        let body_end = catalog_src
            .get(body_start..)
            .expect("ControlNameList body boundary")
            .find("};")
            .map(|offset| body_start + offset)
            .expect("ControlNameList closing brace not found");
        let mut cs_names = Vec::new();
        for line in catalog_src.get(body_start..body_end).unwrap_or("").lines() {
            let code = line.split("//").next().unwrap_or("");
            let mut rest = code;
            while let Some(open) = rest.find('"') {
                let after = rest.get(open + 1..).unwrap_or("");
                if let Some((quoted, tail)) = after.split_once('"') {
                    cs_names.push(quoted.to_owned());
                    rest = tail;
                } else {
                    break;
                }
            }
        }
        let mut cs_sorted = cs_names;
        cs_sorted.sort();
        let mut rs_sorted: Vec<String> = SUPPORTED_CONTROLS
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        rs_sorted.sort();
        assert_eq!(
            rs_sorted, cs_sorted,
            "SUPPORTED_CONTROLS must match Catalog.cs ControlNameList 1:1"
        );
    }
}
