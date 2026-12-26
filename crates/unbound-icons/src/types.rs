use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::duotone::DuotonePreset;
use crate::fluent::FluentIcon;
use crate::fluent_color::FluentColorIcon;
use crate::rig::CustomIconRig;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconVariant {
    #[default]
    Regular,
    Filled,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconFilterMode {
    #[default]
    Auto,
    Nearest,
    Bilinear,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconRenderOptions {
    pub size: Option<f32>,
    pub color: Token,
    pub accent_color: Token,
    pub opacity: f32,
    pub disabled: bool,
    pub reduced_motion: bool,
    pub filter: IconFilterMode,
    pub z: u16,
}

impl Default for IconRenderOptions {
    fn default() -> Self {
        Self::new(Token::TEXT_PRIMARY)
    }
}

impl IconRenderOptions {
    #[must_use]
    pub const fn new(color: Token) -> Self {
        Self {
            size: None,
            color,
            accent_color: Token::ACCENT,
            opacity: 1.0,
            disabled: false,
            reduced_motion: false,
            filter: IconFilterMode::Auto,
            z: 0,
        }
    }

    #[must_use]
    pub const fn with_size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    #[must_use]
    pub const fn with_accent(mut self, accent: Token) -> Self {
        self.accent_color = accent;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    #[must_use]
    pub const fn with_filter(mut self, filter: IconFilterMode) -> Self {
        self.filter = filter;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn effective_color(self) -> Token {
        if self.disabled {
            Token::TEXT_DISABLED
        } else {
            self.color
        }
    }

    #[must_use]
    pub const fn effective_accent(self) -> Token {
        if self.disabled {
            Token::TEXT_DISABLED
        } else {
            self.accent_color
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SvgData {
    Static(&'static str),
    Owned(Arc<str>),
}

impl SvgData {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Static(s) => s,
            Self::Owned(s) => s,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SvgColorMode {
    #[default]
    Monochrome,
    Multicolor,
    SemanticTokens {
        primary: Token,
        accent: Token,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SvgIconSource {
    pub data: SvgData,
    pub color_mode: SvgColorMode,
}

impl SvgIconSource {
    #[must_use]
    pub const fn monochrome_static(svg: &'static str) -> Self {
        Self {
            data: SvgData::Static(svg),
            color_mode: SvgColorMode::Monochrome,
        }
    }

    #[must_use]
    pub const fn multicolor_static(svg: &'static str) -> Self {
        Self {
            data: SvgData::Static(svg),
            color_mode: SvgColorMode::Multicolor,
        }
    }

    #[must_use]
    pub const fn semantic_static(svg: &'static str, primary: Token, accent: Token) -> Self {
        Self {
            data: SvgData::Static(svg),
            color_mode: SvgColorMode::SemanticTokens { primary, accent },
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineCap {
    Butt,
    #[default]
    Round,
    Square,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineJoin {
    Miter,
    #[default]
    Round,
    Bevel,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PathPaint {
    Fill {
        fill_rule: FillRule,
    },
    Stroke {
        width: f32,
        cap: LineCap,
        join: LineJoin,
    },
    FillAndStroke {
        fill_rule: FillRule,
        stroke_width: f32,
        cap: LineCap,
        join: LineJoin,
    },
}

impl Default for PathPaint {
    fn default() -> Self {
        Self::Fill {
            fill_rule: FillRule::NonZero,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathIconSource {
    pub data: Cow<'static, str>,
    pub view_box: Rect,
    pub paint: PathPaint,
}

impl PathIconSource {
    #[must_use]
    pub const fn new(data: &'static str, view_box: Rect) -> Self {
        Self {
            data: Cow::Borrowed(data),
            view_box,
            paint: PathPaint::Fill {
                fill_rule: FillRule::NonZero,
            },
        }
    }

    #[must_use]
    pub const fn with_stroke(mut self, width: f32) -> Self {
        self.paint = PathPaint::Stroke {
            width,
            cap: LineCap::Round,
            join: LineJoin::Round,
        };
        self
    }

    #[must_use]
    pub const fn with_paint(mut self, paint: PathPaint) -> Self {
        self.paint = paint;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Symbol {
    Settings,
    Home,
    Search,
    Save,
    OpenFile,
    Folder,
    Add,
    Delete,
    Edit,
    Copy,
    Cut,
    Paste,
    Refresh,
    Back,
    Forward,
    Up,
    More,
    Checkmark,
    Cancel,
    Filter,
    Sort,
    Pin,
    UnPin,
    Play,
    Pause,
    Stop,
    Bold,
    Italic,
    Underline,
    Calendar,
    Star,
    StarFilled,
    AllApps,
}

impl Symbol {
    #[must_use]
    pub const fn glyph(self) -> &'static str {
        match self {
            Self::Settings => "\u{E713}",
            Self::Home => "\u{E80F}",
            Self::Search => "\u{E721}",
            Self::Save => "\u{E74E}",
            Self::OpenFile => "\u{E8E5}",
            Self::Folder => "\u{E8B7}",
            Self::Add => "\u{E710}",
            Self::Delete => "\u{E74D}",
            Self::Edit => "\u{E70F}",
            Self::Copy => "\u{E8C8}",
            Self::Cut => "\u{E8C6}",
            Self::Paste => "\u{E77F}",
            Self::Refresh => "\u{E72C}",
            Self::Back => "\u{E72B}",
            Self::Forward => "\u{E72A}",
            Self::Up => "\u{E74A}",
            Self::More => "\u{E712}",
            Self::Checkmark => "\u{E73E}",
            Self::Cancel => "\u{E711}",
            Self::Filter => "\u{E71C}",
            Self::Sort => "\u{E8CB}",
            Self::Pin => "\u{E718}",
            Self::UnPin => "\u{E77A}",
            Self::Play => "\u{E768}",
            Self::Pause => "\u{E769}",
            Self::Stop => "\u{E71A}",
            Self::Bold => "\u{E8DD}",
            Self::Italic => "\u{E8DB}",
            Self::Underline => "\u{E8DC}",
            Self::Calendar => "\u{E787}",
            Self::Star => "\u{E734}",
            Self::StarFilled => "\u{E735}",
            Self::AllApps => "\u{E71D}",
        }
    }

    #[must_use]
    pub const fn fallback_fluent(self) -> FluentIcon {
        match self {
            Self::Settings => FluentIcon::Settings,
            Self::Home => FluentIcon::Home,
            Self::Search => FluentIcon::Search,
            Self::Save => FluentIcon::Save,
            Self::OpenFile => FluentIcon::FolderOpen,
            Self::Folder => FluentIcon::Folder,
            Self::Add => FluentIcon::Plus,
            Self::Delete => FluentIcon::Delete,
            Self::Edit => FluentIcon::Edit,
            Self::Copy => FluentIcon::Copy,
            Self::Cut => FluentIcon::Cut,
            Self::Paste => FluentIcon::Paste,
            Self::Refresh => FluentIcon::Refresh,
            Self::Back => FluentIcon::Back,
            Self::Forward => FluentIcon::ArrowRight,
            Self::Up => FluentIcon::ArrowUp,
            Self::More => FluentIcon::MoreHorizontal,
            Self::Checkmark => FluentIcon::Check,
            Self::Cancel => FluentIcon::Close,
            Self::Filter => FluentIcon::Filter,
            Self::Sort => FluentIcon::Sort,
            Self::Pin => FluentIcon::Pin,
            Self::UnPin => FluentIcon::Unpin,
            Self::Play => FluentIcon::Play,
            Self::Pause => FluentIcon::Pause,
            Self::Stop => FluentIcon::Stop,
            Self::Bold => FluentIcon::Bold,
            Self::Italic => FluentIcon::Italic,
            Self::Underline => FluentIcon::Underline,
            Self::Calendar => FluentIcon::Calendar,
            Self::Star => FluentIcon::Star,
            Self::StarFilled => FluentIcon::StarFilled,
            Self::AllApps => FluentIcon::AllApps,
        }
    }

    #[must_use]
    pub const fn codepoint_label(self) -> &'static str {
        match self {
            Self::Settings => "U+E713",
            Self::Home => "U+E80F",
            Self::Search => "U+E721",
            Self::Save => "U+E74E",
            Self::OpenFile => "U+E8E5",
            Self::Folder => "U+E8B7",
            Self::Add => "U+E710",
            Self::Delete => "U+E74D",
            Self::Edit => "U+E70F",
            Self::Copy => "U+E8C8",
            Self::Cut => "U+E8C6",
            Self::Paste => "U+E77F",
            Self::Refresh => "U+E72C",
            Self::Back => "U+E72B",
            Self::Forward => "U+E72A",
            Self::Up => "U+E74A",
            Self::More => "U+E712",
            Self::Checkmark => "U+E73E",
            Self::Cancel => "U+E711",
            Self::Filter => "U+E71C",
            Self::Sort => "U+E8CB",
            Self::Pin => "U+E718",
            Self::UnPin => "U+E77A",
            Self::Play => "U+E768",
            Self::Pause => "U+E769",
            Self::Stop => "U+E71A",
            Self::Bold => "U+E8DD",
            Self::Italic => "U+E8DB",
            Self::Underline => "U+E8DC",
            Self::Calendar => "U+E787",
            Self::Star => "U+E734",
            Self::StarFilled => "U+E735",
            Self::AllApps => "U+E71D",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SymbolIconSource {
    pub symbol: Symbol,
    pub font_size: Option<f32>,
}

impl SymbolIconSource {
    #[must_use]
    pub const fn new(symbol: Symbol) -> Self {
        Self {
            symbol,
            font_size: None,
        }
    }

    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontIconFamily {
    #[default]
    SystemSymbol,
    Custom(Cow<'static, str>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontIconLayer {
    pub glyph: Cow<'static, str>,
    pub color: IconLayerColor,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontIconSource {
    pub glyph: Cow<'static, str>,
    pub family: FontIconFamily,
    pub font_size: Option<f32>,
    pub overlay_layers: Vec<FontIconLayer>,
    pub fallback: Option<FluentIcon>,
}

impl FontIconSource {
    #[must_use]
    pub const fn system(glyph: &'static str) -> Self {
        Self {
            glyph: Cow::Borrowed(glyph),
            family: FontIconFamily::SystemSymbol,
            font_size: None,
            overlay_layers: Vec::new(),
            fallback: None,
        }
    }

    #[must_use]
    pub const fn custom(family: &'static str, glyph: &'static str) -> Self {
        Self {
            glyph: Cow::Borrowed(glyph),
            family: FontIconFamily::Custom(Cow::Borrowed(family)),
            font_size: None,
            overlay_layers: Vec::new(),
            fallback: None,
        }
    }

    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }

    #[must_use]
    pub const fn with_fallback(mut self, fallback: FluentIcon) -> Self {
        self.fallback = Some(fallback);
        self
    }

    #[must_use]
    pub fn with_overlay(mut self, glyph: &'static str, color: IconLayerColor) -> Self {
        self.overlay_layers.push(FontIconLayer {
            glyph: Cow::Borrowed(glyph),
            color,
        });
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconImageData {
    ExternalTexture(u64),
    InlineRgba {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
    },
    InlinePng(Cow<'static, [u8]>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitmapIconSource {
    pub data: IconImageData,
    pub show_as_monochrome: bool,
}

impl BitmapIconSource {
    #[must_use]
    pub const fn inline_png(bytes: &'static [u8]) -> Self {
        Self {
            data: IconImageData::InlinePng(Cow::Borrowed(bytes)),
            show_as_monochrome: true,
        }
    }

    #[must_use]
    pub const fn external_texture(slot: u64, show_as_monochrome: bool) -> Self {
        Self {
            data: IconImageData::ExternalTexture(slot),
            show_as_monochrome,
        }
    }

    #[must_use]
    pub const fn with_monochrome(mut self, monochrome: bool) -> Self {
        self.show_as_monochrome = monochrome;
        self
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconObjectFit {
    #[default]
    Contain,
    Cover,
    Fill,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageIconSource {
    pub data: IconImageData,
    pub fit: IconObjectFit,
}

impl ImageIconSource {
    #[must_use]
    pub const fn inline_png(bytes: &'static [u8]) -> Self {
        Self {
            data: IconImageData::InlinePng(Cow::Borrowed(bytes)),
            fit: IconObjectFit::Contain,
        }
    }

    #[must_use]
    pub fn inline_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            data: IconImageData::InlineRgba {
                width,
                height,
                pixels: Arc::from(rgba),
            },
            fit: IconObjectFit::Contain,
        }
    }

    #[must_use]
    pub const fn external_texture(slot: u64) -> Self {
        Self {
            data: IconImageData::ExternalTexture(slot),
            fit: IconObjectFit::Contain,
        }
    }

    #[must_use]
    pub const fn with_fit(mut self, fit: IconObjectFit) -> Self {
        self.fit = fit;
        self
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconLayerColor {
    #[default]
    Foreground,
    Secondary,
    Accent,
    AccentSoft,
    Token(Token),
}

impl IconLayerColor {
    #[must_use]
    pub const fn resolve(self, options: IconRenderOptions) -> Token {
        match self {
            Self::Foreground => options.effective_color(),
            Self::Secondary => {
                if options.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::ICON_SECONDARY
                }
            }
            Self::Accent => options.effective_accent(),
            Self::AccentSoft => {
                if options.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::ICON_ACCENT_SOFT
                }
            }
            Self::Token(tok) => {
                if options.disabled {
                    Token::TEXT_DISABLED
                } else {
                    tok
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconLayerSource {
    Fluent {
        icon: FluentIcon,
        variant: IconVariant,
    },
    Path(PathIconSource),
    Svg(SvgIconSource),
    Font(FontIconSource),
    Bitmap(BitmapIconSource),
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconLayerTransform {
    pub translate: Vec2,
    pub rotation_rad: f32,
    pub scale_xy: Vec2,
    pub pivot: Vec2,
}

impl IconLayerTransform {
    pub const IDENTITY_EPSILON: f32 = 1e-4;

    pub const IDENTITY: Self = Self {
        translate: Vec2::ZERO,
        rotation_rad: 0.0,
        scale_xy: Vec2::ONE,
        pivot: Vec2::new(0.5, 0.5),
    };

    #[must_use]
    pub const fn new(translate: Vec2, rotation_rad: f32, scale_xy: Vec2, pivot: Vec2) -> Self {
        Self {
            translate,
            rotation_rad,
            scale_xy,
            pivot,
        }
    }

    #[must_use]
    pub const fn translation(translate: Vec2) -> Self {
        Self {
            translate,
            ..Self::IDENTITY
        }
    }

    #[must_use]
    pub const fn rotation(rotation_rad: f32, pivot: Vec2) -> Self {
        Self {
            rotation_rad,
            pivot,
            ..Self::IDENTITY
        }
    }

    #[must_use]
    pub const fn scale(scale_xy: Vec2, pivot: Vec2) -> Self {
        Self {
            scale_xy,
            pivot,
            ..Self::IDENTITY
        }
    }

    #[must_use]
    pub fn is_identity(self) -> bool {
        if !self.translate.x.is_finite()
            || !self.translate.y.is_finite()
            || !self.rotation_rad.is_finite()
            || !self.scale_xy.x.is_finite()
            || !self.scale_xy.y.is_finite()
        {
            return false;
        }
        self.translate.x.abs() <= Self::IDENTITY_EPSILON
            && self.translate.y.abs() <= Self::IDENTITY_EPSILON
            && self.rotation_rad.abs() <= Self::IDENTITY_EPSILON
            && (self.scale_xy.x - 1.0).abs() <= Self::IDENTITY_EPSILON
            && (self.scale_xy.y - 1.0).abs() <= Self::IDENTITY_EPSILON
    }
}

impl Default for IconLayerTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct IconLayer {
    pub source: IconLayerSource,
    pub color: IconLayerColor,
    pub opacity: f32,
    pub offset: Vec2,
    pub scale: f32,
    pub transform: IconLayerTransform,
}

impl IconLayer {
    #[must_use]
    pub const fn new(source: IconLayerSource, color: IconLayerColor) -> Self {
        Self {
            source,
            color,
            opacity: 1.0,
            offset: Vec2::ZERO,
            scale: 1.0,
            transform: IconLayerTransform::IDENTITY,
        }
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        self
    }

    #[must_use]
    pub const fn with_offset(mut self, offset: Vec2) -> Self {
        self.offset = offset;
        self
    }

    #[must_use]
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    #[must_use]
    pub const fn with_transform(mut self, transform: IconLayerTransform) -> Self {
        self.transform = transform;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayeredIconSource {
    pub layers: Vec<IconLayer>,
}

impl LayeredIconSource {
    #[must_use]
    pub const fn new(layers: Vec<IconLayer>) -> Self {
        Self { layers }
    }

    #[must_use]
    pub fn duotone(base: IconLayerSource, accent: IconLayerSource) -> Self {
        Self {
            layers: vec![
                IconLayer::new(base, IconLayerColor::Foreground),
                IconLayer::new(accent, IconLayerColor::Accent),
            ],
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StockIconId {
    Folder,
    FolderOpen,
    Recycler,
    RecyclerFull,
    Shield,
    Info,
    Warning,
    Error,
    Help,
    Find,
    Settings,
    Lock,
    DriveFixed,
    DriveRemovable,
    DriveOptical,
    DriveNet,
    DesktopPc,
    DocumentNoAssoc,
    Application,
    LinkOverlay,
}

impl StockIconId {
    #[must_use]
    pub const fn default_fallback_fluent(self) -> FluentIcon {
        match self {
            Self::Folder => FluentIcon::Folder,
            Self::FolderOpen => FluentIcon::FolderOpen,
            Self::Recycler | Self::RecyclerFull => FluentIcon::Delete,
            Self::Shield => FluentIcon::Shield,
            Self::Info => FluentIcon::Info,
            Self::Warning => FluentIcon::Warning,
            Self::Error => FluentIcon::Error,
            Self::Help => FluentIcon::Help,
            Self::Find => FluentIcon::Search,
            Self::Settings => FluentIcon::Settings,
            Self::Lock => FluentIcon::Lock,
            Self::DriveFixed | Self::DriveRemovable | Self::DriveOptical | Self::DriveNet => {
                FluentIcon::Drive
            }
            Self::DesktopPc => FluentIcon::Computer,
            Self::DocumentNoAssoc => FluentIcon::File,
            Self::Application => FluentIcon::Window,
            Self::LinkOverlay => FluentIcon::Link,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SystemIconKind {
    Stock(StockIconId),
    FileExtension(Cow<'static, str>),
    FilePath(PathBuf),
}

impl SystemIconKind {
    #[must_use]
    pub fn default_fallback_fluent(&self) -> FluentIcon {
        match self {
            Self::Stock(id) => id.default_fallback_fluent(),
            Self::FileExtension(ext) => FluentIcon::from_extension(ext),
            Self::FilePath(path) => {
                if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
                    FluentIcon::from_extension(ext)
                } else {
                    FluentIcon::Folder
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SystemIconSource {
    pub kind: SystemIconKind,
    pub fallback: Option<FluentIcon>,
}

impl SystemIconSource {
    #[must_use]
    pub const fn stock(id: StockIconId) -> Self {
        Self {
            kind: SystemIconKind::Stock(id),
            fallback: None,
        }
    }

    #[must_use]
    pub const fn file_extension(ext: &'static str) -> Self {
        Self {
            kind: SystemIconKind::FileExtension(Cow::Borrowed(ext)),
            fallback: None,
        }
    }

    #[must_use]
    pub fn file_path(path: impl Into<PathBuf>) -> Self {
        Self {
            kind: SystemIconKind::FilePath(path.into()),
            fallback: None,
        }
    }

    #[must_use]
    pub fn effective_fallback(&self) -> FluentIcon {
        self.fallback
            .unwrap_or_else(|| self.kind.default_fallback_fluent())
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum AnimatedIconPreset {
    RefreshSpin,
    SyncSpin,
    Spinner,
    ChevronRotate { from_deg: f32, to_deg: f32 },
    CheckmarkDraw,
    Pulse,
    MenuToBack,
    MenuToClose,
    EyeBlink { slash_progress: f32 },
    StarPop,
    HeartBeat,
}

impl AnimatedIconPreset {
    #[must_use]
    pub const fn is_continuous(self) -> bool {
        matches!(
            self,
            Self::RefreshSpin | Self::SyncSpin | Self::Spinner | Self::Pulse
        )
    }

    #[must_use]
    pub fn effective_slash_progress(self, reduced_motion: bool) -> Option<f32> {
        match self {
            Self::EyeBlink { slash_progress } => {
                let s = if slash_progress.is_nan() {
                    0.0
                } else {
                    slash_progress.clamp(0.0, 1.0)
                };
                if reduced_motion {
                    Some(if s >= 0.5 { 1.0 } else { 0.0 })
                } else {
                    Some(s)
                }
            }
            _ => None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AnimatedIconSource {
    pub preset: AnimatedIconPreset,
    pub progress: f32,
    pub reduced_motion: bool,
}

impl AnimatedIconSource {
    #[must_use]
    pub fn new(preset: AnimatedIconPreset, progress: f32) -> Self {
        Self {
            preset,
            progress: if progress.is_nan() {
                0.0
            } else {
                progress.clamp(0.0, 1.0)
            },
            reduced_motion: false,
        }
    }

    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    #[must_use]
    pub fn effective_progress(self, parent_reduced_motion: bool) -> f32 {
        let p = if self.progress.is_nan() {
            0.0
        } else {
            self.progress.clamp(0.0, 1.0)
        };
        if self.reduced_motion || parent_reduced_motion {
            match self.preset {
                AnimatedIconPreset::RefreshSpin
                | AnimatedIconPreset::SyncSpin
                | AnimatedIconPreset::Spinner
                | AnimatedIconPreset::Pulse
                | AnimatedIconPreset::EyeBlink { .. }
                | AnimatedIconPreset::StarPop
                | AnimatedIconPreset::HeartBeat => 0.0,
                AnimatedIconPreset::ChevronRotate { .. }
                | AnimatedIconPreset::CheckmarkDraw
                | AnimatedIconPreset::MenuToBack
                | AnimatedIconPreset::MenuToClose => {
                    if p >= 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                }
            }
        } else {
            p
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconSource {
    Fluent {
        icon: FluentIcon,
        variant: IconVariant,
    },
    FluentColor(FluentColorIcon),
    Svg(SvgIconSource),
    Path(PathIconSource),
    Symbol(SymbolIconSource),
    Font(FontIconSource),
    Bitmap(BitmapIconSource),
    Image(ImageIconSource),
    Layered(LayeredIconSource),
    Duotone(DuotonePreset),
    System(SystemIconSource),
    Animated(AnimatedIconSource),
    Rig(Arc<CustomIconRig>),
}

impl IconSource {
    #[must_use]
    pub const fn fluent(icon: FluentIcon) -> Self {
        Self::Fluent {
            icon,
            variant: IconVariant::Regular,
        }
    }

    #[must_use]
    pub const fn fluent_filled(icon: FluentIcon) -> Self {
        Self::Fluent {
            icon,
            variant: IconVariant::Filled,
        }
    }

    #[must_use]
    pub const fn fluent_color(icon: FluentColorIcon) -> Self {
        Self::FluentColor(icon)
    }

    #[must_use]
    pub const fn duotone(preset: DuotonePreset) -> Self {
        Self::Duotone(preset)
    }

    #[must_use]
    pub fn rig(rig: impl Into<Arc<CustomIconRig>>) -> Self {
        Self::Rig(rig.into())
    }

    #[must_use]
    pub fn duotone_custom(base: IconLayerSource, accent: IconLayerSource) -> Self {
        Self::Layered(LayeredIconSource::duotone(base, accent))
    }

    #[must_use]
    pub const fn svg_mono(svg: &'static str) -> Self {
        Self::Svg(SvgIconSource::monochrome_static(svg))
    }

    #[must_use]
    pub const fn svg_multicolor(svg: &'static str) -> Self {
        Self::Svg(SvgIconSource::multicolor_static(svg))
    }

    #[must_use]
    pub const fn system_stock(id: StockIconId) -> Self {
        Self::System(SystemIconSource::stock(id))
    }

    #[must_use]
    pub fn animated(preset: AnimatedIconPreset, progress: f32) -> Self {
        Self::Animated(AnimatedIconSource::new(preset, progress))
    }

    #[must_use]
    pub const fn external_texture(slot: u64) -> Self {
        Self::Image(ImageIconSource::external_texture(slot))
    }

    #[must_use]
    pub fn inline_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self::Image(ImageIconSource::inline_rgba(width, height, rgba))
    }
}

impl From<FluentIcon> for IconSource {
    fn from(icon: FluentIcon) -> Self {
        Self::fluent(icon)
    }
}

impl From<FluentColorIcon> for IconSource {
    fn from(icon: FluentColorIcon) -> Self {
        Self::fluent_color(icon)
    }
}

impl From<DuotonePreset> for IconSource {
    fn from(preset: DuotonePreset) -> Self {
        Self::duotone(preset)
    }
}

impl From<CustomIconRig> for IconSource {
    fn from(rig: CustomIconRig) -> Self {
        Self::rig(rig)
    }
}

impl From<Arc<CustomIconRig>> for IconSource {
    fn from(rig: Arc<CustomIconRig>) -> Self {
        Self::Rig(rig)
    }
}
