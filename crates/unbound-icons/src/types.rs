//! 统一图标数据模型：覆盖 8 大主流图标形态（ADR-0078）。
//!
//! 本模块仅定义纯 CPU、无 GPU/平台强耦合的数据描述类型，供 `unbound-icons`、
//! `unbound-widgets`、`unbound-app` 与 `unbound-ui` 共享。

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::duotone::DuotonePreset;
use crate::fluent::FluentIcon;
use crate::fluent_color::FluentColorIcon;
use crate::rig::CustomIconRig;

/// 内置矢量图标视觉变体。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconVariant {
    /// 常规线性轮廓（对齐 Fluent 20px 1.5px 光学线宽）。
    #[default]
    Regular,
    /// 实心填充（用于选中导航项、收藏星标、强调操作等）。
    Filled,
}

/// 多色/位图图标采样滤波策略（ADR-0078）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconFilterMode {
    /// 自适应滤波：静态 1:1 物理像素（`transform_idx == 0`）走最近邻保持锐利，
    /// 发生旋转/缩放等变换（`transform_idx != 0`）自动切换双线性消除锯齿。
    #[default]
    Auto,
    /// 强制最近邻采样。
    Nearest,
    /// 强制双线性采样。
    Bilinear,
}

/// 统一图标渲染选项（与宿主控件状态解耦）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconRenderOptions {
    /// 目标逻辑边长（px）；为 `None` 时取目标矩形短边。
    pub size: Option<f32>,
    /// 主前景色语义令牌（用于单色矢量、Monochrome SVG/Bitmap、Symbol/Font、Layered Foreground 层）。
    pub color: Token,
    /// 辅助强调色语义令牌（用于 SemanticTokens SVG、Duotone Accent 层；默认 `Token::ACCENT`）。
    pub accent_color: Token,
    /// 不透明度（`0.0..=1.0`，默认 `1.0`）。
    pub opacity: f32,
    /// 是否处于禁用态（单色类自动切换 `Token::TEXT_DISABLED`，全彩类应用禁用不透明度）。
    pub disabled: bool,
    /// 系统减少动态效果标志（传给 `AnimatedIconSource` 触发静态关键帧降级）。
    pub reduced_motion: bool,
    /// 多色/位图图标采样滤波策略（默认 `IconFilterMode::Auto`）。
    pub filter: IconFilterMode,
    /// 绘制深度基准键。
    pub z: u16,
}

impl Default for IconRenderOptions {
    fn default() -> Self {
        Self::new(Token::TEXT_PRIMARY)
    }
}

impl IconRenderOptions {
    /// 以主前景色令牌构造默认渲染选项。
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

    /// 设置目标逻辑边长。
    #[must_use]
    pub const fn with_size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    /// 设置辅助强调色语义令牌。
    #[must_use]
    pub const fn with_accent(mut self, accent: Token) -> Self {
        self.accent_color = accent;
        self
    }

    /// 设置不透明度（钳制到 `0.0..=1.0`，`NaN` 安全回退为 `1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        self
    }

    /// 设置禁用态标志。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置减少动态效果标志。
    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    /// 设置多色/位图图标采样滤波策略。
    #[must_use]
    pub const fn with_filter(mut self, filter: IconFilterMode) -> Self {
        self.filter = filter;
        self
    }

    /// 设置绘制深度基准键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 解析当前有效主前景色令牌（禁用态自动切换为 `Token::TEXT_DISABLED`）。
    #[must_use]
    pub const fn effective_color(self) -> Token {
        if self.disabled {
            Token::TEXT_DISABLED
        } else {
            self.color
        }
    }

    /// 解析当前有效强调色令牌（禁用态自动衰减为 `Token::TEXT_DISABLED`）。
    #[must_use]
    pub const fn effective_accent(self) -> Token {
        if self.disabled {
            Token::TEXT_DISABLED
        } else {
            self.accent_color
        }
    }
}

/// SVG 文本数据来源。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SvgData {
    /// 编译期静态 SVG 字符串。
    Static(&'static str),
    /// 运行时共享只读 SVG 字符串。
    Owned(Arc<str>),
}

impl SvgData {
    /// 以字符串切片读取 SVG 内容。
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Static(s) => s,
            Self::Owned(s) => s,
        }
    }
}

/// SVG 图标着色策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SvgColorMode {
    /// 单色模式：光栅化为 R8 覆盖率掩码，按宿主 `Token` 实时着色（切主题零重光栅化）。
    #[default]
    Monochrome,
    /// 多色模式：保留 SVG 原色与渐变，走 RGBA8 直通 Alpha + 1-pass Alpha Bleeding。
    Multicolor,
    /// 双语义变量模式：绑定 `currentColor`（主色）与 `var(--accent-color)` / `accentColor`（强调色）。
    SemanticTokens {
        /// 主体前景色令牌。
        primary: Token,
        /// 强调色令牌。
        accent: Token,
    },
}

/// 形态 2：SVG 矢量图标源。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SvgIconSource {
    /// SVG 文档文本。
    pub data: SvgData,
    /// 着色策略。
    pub color_mode: SvgColorMode,
}

impl SvgIconSource {
    /// 构造静态单色 SVG 图标源。
    #[must_use]
    pub const fn monochrome_static(svg: &'static str) -> Self {
        Self {
            data: SvgData::Static(svg),
            color_mode: SvgColorMode::Monochrome,
        }
    }

    /// 构造静态多色 SVG 图标源。
    #[must_use]
    pub const fn multicolor_static(svg: &'static str) -> Self {
        Self {
            data: SvgData::Static(svg),
            color_mode: SvgColorMode::Multicolor,
        }
    }

    /// 构造静态双语义变量 SVG 图标源。
    #[must_use]
    pub const fn semantic_static(svg: &'static str, primary: Token, accent: Token) -> Self {
        Self {
            data: SvgData::Static(svg),
            color_mode: SvgColorMode::SemanticTokens { primary, accent },
        }
    }
}

/// 路径填充规则。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// SVG `nonzero` 缠绕规则。
    #[default]
    NonZero,
    /// SVG `evenodd` 奇偶规则。
    EvenOdd,
}

/// 描边端点样式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineCap {
    /// 平头端点。
    Butt,
    /// 圆头端点。
    #[default]
    Round,
    /// 方头端点。
    Square,
}

/// 描边拐角样式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineJoin {
    /// 尖角连接。
    Miter,
    /// 圆角连接。
    #[default]
    Round,
    /// 斜切连接。
    Bevel,
}

/// 矢量路径绘制模式。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PathPaint {
    /// 纯填充。
    Fill {
        /// 填充规则。
        fill_rule: FillRule,
    },
    /// 纯描边。
    Stroke {
        /// 规范视口坐标系下的线宽。
        width: f32,
        /// 端点样式。
        cap: LineCap,
        /// 拐角样式。
        join: LineJoin,
    },
    /// 同时填充与描边。
    FillAndStroke {
        /// 填充规则。
        fill_rule: FillRule,
        /// 规范视口坐标系下的线宽。
        stroke_width: f32,
        /// 端点样式。
        cap: LineCap,
        /// 拐角样式。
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

/// 形态 3：任意 SVG Path 图标源（零 XML 封装）。
#[derive(Clone, Debug, PartialEq)]
pub struct PathIconSource {
    /// 标准 SVG path `d="..."` 字符串。
    pub data: Cow<'static, str>,
    /// 规范视口（默认 `0, 0, 24, 24`）。
    pub view_box: Rect,
    /// 填充或描边模式。
    pub paint: PathPaint,
}

impl PathIconSource {
    /// 以静态 SVG `d` 路径与指定视口构造默认填充路径图标。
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

    /// 切换为圆头圆角描边模式。
    #[must_use]
    pub const fn with_stroke(mut self, width: f32) -> Self {
        self.paint = PathPaint::Stroke {
            width,
            cap: LineCap::Round,
            join: LineJoin::Round,
        };
        self
    }

    /// 设置完整绘制模式。
    #[must_use]
    pub const fn with_paint(mut self, paint: PathPaint) -> Self {
        self.paint = paint;
        self
    }
}

/// 对齐 WinUI 3 `Symbol` 的常用系统符号枚举（映射 Segoe Fluent Icons 码位 + 确定性矢量回退）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Symbol {
    /// 设置（`U+E713`）。
    Settings,
    /// 主页（`U+E80F`）。
    Home,
    /// 搜索（`U+E721`）。
    Search,
    /// 保存（`U+E74E`）。
    Save,
    /// 打开文件（`U+E8E5`）。
    OpenFile,
    /// 文件夹（`U+E8B7`）。
    Folder,
    /// 新建/添加（`U+E710`）。
    Add,
    /// 删除（`U+E74D`）。
    Delete,
    /// 编辑（`U+E70F`）。
    Edit,
    /// 复制（`U+E8C8`）。
    Copy,
    /// 剪切（`U+E8C6`）。
    Cut,
    /// 粘贴（`U+E77F`）。
    Paste,
    /// 刷新（`U+E72C`）。
    Refresh,
    /// 后退（`U+E72B`）。
    Back,
    /// 前进（`U+E72A`）。
    Forward,
    /// 上一级（`U+E74A`）。
    Up,
    /// 更多（`U+E712`）。
    More,
    /// 对勾（`U+E73E`）。
    Checkmark,
    /// 取消/关闭（`U+E711`）。
    Cancel,
    /// 筛选（`U+E71C`）。
    Filter,
    /// 排序（`U+E8CB`）。
    Sort,
    /// 固定（`U+E718`）。
    Pin,
    /// 取消固定（`U+E77A`）。
    UnPin,
    /// 播放（`U+E768`）。
    Play,
    /// 暂停（`U+E769`）。
    Pause,
    /// 停止（`U+E71A`）。
    Stop,
    /// 粗体（`U+E8DD`）。
    Bold,
    /// 斜体（`U+E8DB`）。
    Italic,
    /// 下划线（`U+E8DC`）。
    Underline,
    /// 日历（`U+E787`）。
    Calendar,
    /// 空心星标（`U+E734`）。
    Star,
    /// 实心星标（`U+E735`）。
    StarFilled,
    /// 所有应用（`U+E71D`）。
    AllApps,
}

impl Symbol {
    /// 返回对应 Segoe Fluent Icons / Segoe MDL2 Assets 的 Unicode PUA 码位。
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

    /// 返回非 Windows 或系统符号字体不可用时的确定性内置矢量回退图标。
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

    /// 供文档与 Showcase 展示的十六进制码位标签（如 `"U+E713"`）。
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

/// 形态 4a：系统符号图标源（对齐 WinUI 3 `SymbolIcon`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SymbolIconSource {
    /// 语义符号枚举。
    pub symbol: Symbol,
    /// 可选字号（`None` 时随容器短边推导）。
    pub font_size: Option<f32>,
}

impl SymbolIconSource {
    /// 构造系统符号图标源。
    #[must_use]
    pub const fn new(symbol: Symbol) -> Self {
        Self {
            symbol,
            font_size: None,
        }
    }

    /// 指定逻辑字号。
    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }
}

/// 图标字体族来源。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontIconFamily {
    /// 平台符号字体策略（Windows 运行时探测系统符号字体，非 Windows 确定性回退矢量）。
    #[default]
    SystemSymbol,
    /// 自定义已加载字体族名（如应用内置的开源 `.ttf`/`.otf` 图标字体）。
    Custom(Cow<'static, str>),
}

/// 分层叠色图标字体中的单个叠加字形层。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontIconLayer {
    /// 叠加字形字符或码位。
    pub glyph: Cow<'static, str>,
    /// 该层绑定的语义色彩角色。
    pub color: IconLayerColor,
}

/// 形态 4b：字体图标源（对齐 WinUI 3 `FontIcon`，支持双层叠色与确定性矢量回退）。
#[derive(Clone, Debug, PartialEq)]
pub struct FontIconSource {
    /// 主字形字符串（如 `"\u{E713}"`）。
    pub glyph: Cow<'static, str>,
    /// 字体族来源。
    pub family: FontIconFamily,
    /// 可选逻辑字号。
    pub font_size: Option<f32>,
    /// 可选叠加图层（用于 Windows 双层叠色字体字形）。
    pub overlay_layers: Vec<FontIconLayer>,
    /// 字体不可用或非 Windows 时的确定性内置矢量回退。
    pub fallback: Option<FluentIcon>,
}

impl FontIconSource {
    /// 构造基于系统符号字体策略的字体图标源。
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

    /// 构造自定义字体图标源。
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

    /// 指定逻辑字号。
    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }

    /// 设置字体不可用时的确定性回退矢量图标。
    #[must_use]
    pub const fn with_fallback(mut self, fallback: FluentIcon) -> Self {
        self.fallback = Some(fallback);
        self
    }

    /// 追加一层叠加字形（用于双层叠色字体图标）。
    #[must_use]
    pub fn with_overlay(mut self, glyph: &'static str, color: IconLayerColor) -> Self {
        self.overlay_layers.push(FontIconLayer {
            glyph: Cow::Borrowed(glyph),
            color,
        });
        self
    }
}

/// 位图与图像图标的像素数据来源。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconImageData {
    /// 已上传至 GPU 的外部 Bindless 纹理槽位。
    ExternalTexture(u64),
    /// 内联直通 RGBA8 像素数据。
    InlineRgba {
        /// 图像宽度（px）。
        width: u32,
        /// 图像高度（px）。
        height: u32,
        /// 直通 Alpha RGBA8 像素数组（长度 `width * height * 4`）。
        pixels: Arc<[u8]>,
    },
    /// 内联 PNG 编码字节流（首次使用时解码并缓存入图标图集）。
    InlinePng(Cow<'static, [u8]>),
}

/// 形态 5a：位图图标源（对齐 WinUI 3 `BitmapIcon`，支持单色 Alpha Mask 着色）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitmapIconSource {
    /// 像素数据源。
    pub data: IconImageData,
    /// 对齐 WinUI 3 `BitmapIcon.ShowAsMonochrome`（默认 `true`）。
    pub show_as_monochrome: bool,
}

impl BitmapIconSource {
    /// 从静态 PNG 字节构造位图图标（默认开启单色遮罩模式）。
    #[must_use]
    pub const fn inline_png(bytes: &'static [u8]) -> Self {
        Self {
            data: IconImageData::InlinePng(Cow::Borrowed(bytes)),
            show_as_monochrome: true,
        }
    }

    /// 从外部 Bindless 纹理槽位构造位图图标。
    #[must_use]
    pub const fn external_texture(slot: u64, show_as_monochrome: bool) -> Self {
        Self {
            data: IconImageData::ExternalTexture(slot),
            show_as_monochrome,
        }
    }

    /// 设置是否以单色遮罩模式渲染。
    #[must_use]
    pub const fn with_monochrome(mut self, monochrome: bool) -> Self {
        self.show_as_monochrome = monochrome;
        self
    }
}

/// 图像图标容器适配策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconObjectFit {
    /// 等比完整包含（默认）。
    #[default]
    Contain,
    /// 等比铺满裁剪。
    Cover,
    /// 拉伸铺满目标矩形。
    Fill,
}

/// 形态 5b：全彩图像图标源（对齐 WinUI 3 `ImageIcon`，始终保持原彩）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageIconSource {
    /// 像素数据源。
    pub data: IconImageData,
    /// 适配策略。
    pub fit: IconObjectFit,
}

impl ImageIconSource {
    /// 从静态 PNG 字节构造全彩图像图标。
    #[must_use]
    pub const fn inline_png(bytes: &'static [u8]) -> Self {
        Self {
            data: IconImageData::InlinePng(Cow::Borrowed(bytes)),
            fit: IconObjectFit::Contain,
        }
    }

    /// 从直通 Alpha RGBA8 像素缓冲构造全彩图像图标。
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

    /// 从外部 Bindless 纹理槽位构造全彩图像图标。
    #[must_use]
    pub const fn external_texture(slot: u64) -> Self {
        Self {
            data: IconImageData::ExternalTexture(slot),
            fit: IconObjectFit::Contain,
        }
    }

    /// 设置容器适配策略。
    #[must_use]
    pub const fn with_fit(mut self, fit: IconObjectFit) -> Self {
        self.fit = fit;
        self
    }
}

/// 分层/双色图标单层的语义色彩角色。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconLayerColor {
    /// 跟随宿主当前交互态主前景色。
    #[default]
    Foreground,
    /// 图标次级中性/弱化辅助层（默认绑定 `Token::ICON_SECONDARY`，禁用态衰减）。
    Secondary,
    /// 跟随渲染选项中的 `accent_color`（禁用态自动衰减）。
    Accent,
    /// 双色图标柔和填充面（默认绑定 `Token::ICON_ACCENT_SOFT`，禁用态衰减）。
    AccentSoft,
    /// 绑定固定语义令牌（如 `Token::ICON_PRIMARY` / `Token::ICON_ACCENT` / `Token::WARNING`）。
    Token(Token),
}

impl IconLayerColor {
    /// 结合渲染选项解析出最终语义令牌。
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

/// 单个图层源（避免无限递归嵌套，保持确定性图元数）。
#[derive(Clone, Debug, PartialEq)]
pub enum IconLayerSource {
    /// 内置语义矢量图层。
    Fluent {
        /// 图标语义枚举。
        icon: FluentIcon,
        /// 视觉变体。
        variant: IconVariant,
    },
    /// 任意矢量路径图层。
    Path(PathIconSource),
    /// SVG 图层。
    Svg(SvgIconSource),
    /// 字体字形图层。
    Font(FontIconSource),
    /// 位图图层。
    Bitmap(BitmapIconSource),
}

/// Tier B 子层动态刚体变换（归一化至图标矩形，运动期绝不改动 `sub_rect` 光栅尺寸）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconLayerTransform {
    /// 相对图标矩形的归一化平移偏移（默认 `Vec2::ZERO`）。
    pub translate: Vec2,
    /// 绕 `pivot` 旋转弧度（默认 `0.0`）。
    pub rotation_rad: f32,
    /// 非等比缩放因子（默认 `Vec2::ONE`）。
    pub scale_xy: Vec2,
    /// 归一化枢轴点（默认 `(0.5, 0.5)` 居中）。
    pub pivot: Vec2,
}

impl IconLayerTransform {
    /// 恒等变换判定容差（覆盖平移、旋转弧度与缩放偏差）。
    pub const IDENTITY_EPSILON: f32 = 1e-4;

    /// 恒等变换常量（零平移、零旋转、1:1 缩放、中心枢轴）。
    pub const IDENTITY: Self = Self {
        translate: Vec2::ZERO,
        rotation_rad: 0.0,
        scale_xy: Vec2::ONE,
        pivot: Vec2::new(0.5, 0.5),
    };

    /// 以完整参数构造动态刚体变换。
    #[must_use]
    pub const fn new(translate: Vec2, rotation_rad: f32, scale_xy: Vec2, pivot: Vec2) -> Self {
        Self {
            translate,
            rotation_rad,
            scale_xy,
            pivot,
        }
    }

    /// 构造纯平移变换。
    #[must_use]
    pub const fn translation(translate: Vec2) -> Self {
        Self {
            translate,
            ..Self::IDENTITY
        }
    }

    /// 构造绕指定枢轴的纯旋转变换。
    #[must_use]
    pub const fn rotation(rotation_rad: f32, pivot: Vec2) -> Self {
        Self {
            rotation_rad,
            pivot,
            ..Self::IDENTITY
        }
    }

    /// 构造绕指定枢轴的缩放变换。
    #[must_use]
    pub const fn scale(scale_xy: Vec2, pivot: Vec2) -> Self {
        Self {
            scale_xy,
            pivot,
            ..Self::IDENTITY
        }
    }

    /// 判断当前动态变换是否在容差内等价于恒等变换。
    ///
    /// 恒等变换下 `pivot` 不产生视觉变化；包含 `NaN` 或无穷大时恒返回 `false`。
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

/// 分层/双色图标中的单个图层定义（静/动字段严格分离）。
#[derive(Clone, Debug, PartialEq)]
pub struct IconLayer {
    /// 图层图标源。
    pub source: IconLayerSource,
    /// 图层绑定的语义色彩角色。
    pub color: IconLayerColor,
    /// 图层独立不透明度（`0.0..=1.0`，默认 `1.0`）。
    pub opacity: f32,
    /// 静态光栅布局基线偏移（相对图标矩形归一化，默认 `Vec2::ZERO`；运动期绝不改写）。
    pub offset: Vec2,
    /// 静态光栅布局基线缩放（相对图标矩形，默认 `1.0`；运动期绝不改写）。
    pub scale: f32,
    /// Tier B 动态刚体变换（默认 `IconLayerTransform::IDENTITY`，仅驱动 `GpuTransform` 零重光栅化）。
    pub transform: IconLayerTransform,
}

impl IconLayer {
    /// 构造默认不透明、无静态偏移缩放且动态变换恒等的图层。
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

    /// 设置图层独立不透明度（`NaN` 安全回退为 `1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        self
    }

    /// 设置静态光栅布局基线偏移（仅用于静态布局，运动期请改用 [`Self::with_transform`]）。
    #[must_use]
    pub const fn with_offset(mut self, offset: Vec2) -> Self {
        self.offset = offset;
        self
    }

    /// 设置静态光栅布局基线缩放（仅用于静态布局，运动期请改用 [`Self::with_transform`]）。
    #[must_use]
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// 设置 Tier B 动态刚体变换（运动期不改变静态光栅尺寸）。
    #[must_use]
    pub const fn with_transform(mut self, transform: IconLayerTransform) -> Self {
        self.transform = transform;
        self
    }
}

/// 形态 6：分层/双色语义图标源（2+ 图层独立着色，切主题零重光栅化）。
#[derive(Clone, Debug, PartialEq)]
pub struct LayeredIconSource {
    /// 按索引顺序从底到顶绘制的图层列表。
    pub layers: Vec<IconLayer>,
}

impl LayeredIconSource {
    /// 以指定图层列表构造分层图标。
    #[must_use]
    pub const fn new(layers: Vec<IconLayer>) -> Self {
        Self { layers }
    }

    /// 快速构造双层（底层 Foreground + 顶层 Accent）双色图标。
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

/// 映射 Win32 `SHSTOCKICONID` 的常用系统库存图标枚举。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StockIconId {
    /// 标准文件夹（`SIID_FOLDER`）。
    Folder,
    /// 打开的文件夹（`SIID_FOLDEROPEN`）。
    FolderOpen,
    /// 空回收站（`SIID_RECYCLER`）。
    Recycler,
    /// 非空回收站（`SIID_RECYCLERFULL`）。
    RecyclerFull,
    /// UAC 安全盾牌（`SIID_SHIELD`）。
    Shield,
    /// 信息提示（`SIID_INFO`）。
    Info,
    /// 警告提示（`SIID_WARNING`）。
    Warning,
    /// 错误提示（`SIID_ERROR`）。
    Error,
    /// 帮助（`SIID_HELP`）。
    Help,
    /// 查找（`SIID_FIND`）。
    Find,
    /// 设置（`SIID_SETTINGS`）。
    Settings,
    /// 锁定（`SIID_LOCK`）。
    Lock,
    /// 本地磁盘（`SIID_DRIVEFIXED`）。
    DriveFixed,
    /// 可移动磁盘（`SIID_DRIVEREMOVE`）。
    DriveRemovable,
    /// 光驱（`SIID_DRIVECD`）。
    DriveOptical,
    /// 网络驱动器（`SIID_DRIVENET`）。
    DriveNet,
    /// 此电脑（`SIID_DESKTOPPC`）。
    DesktopPc,
    /// 未关联文档（`SIID_DOCNOASSOC`）。
    DocumentNoAssoc,
    /// 应用程序（`SIID_APPLICATION`）。
    Application,
    /// 快捷方式叠加标（`SIID_LINK`）。
    LinkOverlay,
}

impl StockIconId {
    /// 返回非 Windows 平台下的确定性内置 Fluent 图标回退。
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

/// 平台原生系统图标查询种类。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SystemIconKind {
    /// 系统库存图标（Windows 运行时走 `SHGetStockIconInfo`）。
    Stock(StockIconId),
    /// 文件扩展名关联图标（如 `".rs"`、`".pdf"`，Windows 运行时走 `SHGetFileInfoW`）。
    FileExtension(Cow<'static, str>),
    /// 文件或目录路径图标（Windows 运行时走 `IShellItemImageFactory` / `SHGetFileInfoW`）。
    FilePath(PathBuf),
}

impl SystemIconKind {
    /// 返回非 Windows 或提取失败时的确定性内置矢量回退。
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

/// 形态 7：平台原生系统图标源（Windows 运行时按需提取，零静态资产再分发）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SystemIconSource {
    /// 查询种类。
    pub kind: SystemIconKind,
    /// 可选自定义回退图标（未指定时使用 `kind.default_fallback_fluent()`）。
    pub fallback: Option<FluentIcon>,
}

impl SystemIconSource {
    /// 构造系统库存图标源。
    #[must_use]
    pub const fn stock(id: StockIconId) -> Self {
        Self {
            kind: SystemIconKind::Stock(id),
            fallback: None,
        }
    }

    /// 构造文件扩展名关联图标源。
    #[must_use]
    pub const fn file_extension(ext: &'static str) -> Self {
        Self {
            kind: SystemIconKind::FileExtension(Cow::Borrowed(ext)),
            fallback: None,
        }
    }

    /// 构造文件路径图标源。
    #[must_use]
    pub fn file_path(path: impl Into<PathBuf>) -> Self {
        Self {
            kind: SystemIconKind::FilePath(path.into()),
            fallback: None,
        }
    }

    /// 解析当前生效的回退图标。
    #[must_use]
    pub fn effective_fallback(&self) -> FluentIcon {
        self.fallback
            .unwrap_or_else(|| self.kind.default_fallback_fluent())
    }
}

/// 形态 8：动态/状态矢量图标预设。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum AnimatedIconPreset {
    /// 刷新箭头顺时针旋转（`progress` 0..1 对应 0°..360°）。
    RefreshSpin,
    /// 双对向同步箭头顺时针旋转（Win11 更新状态风格，与静态 `FluentIcon::Sync` 无缝衔接）。
    SyncSpin,
    /// Fluent 环形加载弧动态扫角与旋转。
    Spinner,
    /// 展开/收起箭头角度插值（如 `0° → 90°` 或 `0° → 180°`）。
    ChevronRotate {
        /// 起始角度（度）。
        from_deg: f32,
        /// 结束角度（度）。
        to_deg: f32,
    },
    /// 对勾路径沿弧长 `0→1` 渐进绘制。
    CheckmarkDraw,
    /// 呼吸脉冲（缩放 + 不透明度平滑周期）。
    Pulse,
    /// WinUI 3 汉堡菜单 → 返回箭头变形。
    MenuToBack,
    /// WinUI 3 汉堡菜单 → 关闭叉号变形。
    MenuToClose,
    /// Tier C 小眼睛双通道解析形变：`AnimatedIconSource::progress` 驱动眨眼，
    /// `slash_progress` 驱动明/密文斜杠渐进绘制（`0.0` 明文睁眼，`1.0` 密文斜杠）。
    EyeBlink {
        /// 明/密文斜杠渐进绘制进度（`0.0..=1.0`）。
        slash_progress: f32,
    },
    /// Tier C 收藏星标轻弹微缩放过渡（阻尼过冲 `<= 8%`）。
    StarPop,
    /// Tier C 喜欢爱心轻搏微缩放过渡（阻尼过冲 `<= 8%`）。
    HeartBeat,
}

impl AnimatedIconPreset {
    /// 是否为持续循环类动态图标预设（在 `reduced_motion` 下退化为静止首帧）。
    #[must_use]
    pub const fn is_continuous(self) -> bool {
        matches!(
            self,
            Self::RefreshSpin | Self::SyncSpin | Self::Spinner | Self::Pulse
        )
    }

    /// 解析 `EyeBlink` 在考虑 `reduced_motion` 降级后的斜杠通道进度（其余预设返回 `None`）。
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

/// 形态 8：动态/状态图标源。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AnimatedIconSource {
    /// 动画预设种类。
    pub preset: AnimatedIconPreset,
    /// 归一化动画进度（自动钳制至 `0.0..=1.0`）。
    pub progress: f32,
    /// 是否强制遵守减少动态效果（与 `IconRenderOptions::reduced_motion` 取逻辑或）。
    pub reduced_motion: bool,
}

impl AnimatedIconSource {
    /// 构造动态图标源。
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

    /// 设置减少动态效果标志。
    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    /// 解析考虑 `reduced_motion` 降级后的实际渲染进度。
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

/// 统一图标源：覆盖全部 8 大主流图标形态的单一权威数据抽象（ADR-0078）。
#[derive(Clone, Debug, PartialEq)]
pub enum IconSource {
    /// 1. 内置语义矢量图标（MIT Fluent UI System Icons 光学路径）。
    Fluent {
        /// 图标语义枚举。
        icon: FluentIcon,
        /// 视觉变体（Regular / Filled）。
        variant: IconVariant,
    },
    /// 1b. 内置原创 MIT 多色渐变图标（浅深主题共用一套 SVG，高对比度确定性回退 `fallback_fluent()`）。
    FluentColor(FluentColorIcon),
    /// 2. SVG 矢量图标（单色 / 多色 / 双语义 Token）。
    Svg(SvgIconSource),
    /// 3. 任意 SVG Path 图标（`d` + `viewBox` + `fill`/`stroke`）。
    Path(PathIconSource),
    /// 4a. 系统符号图标（对齐 WinUI 3 `SymbolIcon`）。
    Symbol(SymbolIconSource),
    /// 4b. 字体图标（系统符号字体 / 自定义字体，支持双层叠色与回退）。
    Font(FontIconSource),
    /// 5a. 位图图标（支持 `show_as_monochrome` 单色遮罩着色）。
    Bitmap(BitmapIconSource),
    /// 5b. 全彩图像图标（始终保留原彩）。
    Image(ImageIconSource),
    /// 6. 分层 / 双色语义图标（2+ 图层独立着色，零重光栅化）。
    Layered(LayeredIconSource),
    /// 6b. 内置双色语义预设图标（保留一等双色身份以复用专属 Rig 与默认差异化动效，静止态展开为双色图层）。
    Duotone(DuotonePreset),
    /// 7. 平台原生系统图标（Windows 运行时按需提取 + 非 Windows 确定性回退）。
    System(SystemIconSource),
    /// 8. 动态 / 状态矢量图标（支持 `reduced_motion` 降级）。
    Animated(AnimatedIconSource),
    /// 9. 受限声明式自定义多图层刚体 Rig 图标（静止态按 `progress = 0.0` 求值，运动期由控制器逐层求值并硬钳制）。
    Rig(Arc<CustomIconRig>),
}

impl IconSource {
    /// 构造默认 `Regular` 变体的内置 Fluent 矢量图标。
    #[must_use]
    pub const fn fluent(icon: FluentIcon) -> Self {
        Self::Fluent {
            icon,
            variant: IconVariant::Regular,
        }
    }

    /// 构造 `Filled` 变体的内置 Fluent 矢量图标。
    #[must_use]
    pub const fn fluent_filled(icon: FluentIcon) -> Self {
        Self::Fluent {
            icon,
            variant: IconVariant::Filled,
        }
    }

    /// 构造内置多色渐变 Fluent 图标。
    #[must_use]
    pub const fn fluent_color(icon: FluentColorIcon) -> Self {
        Self::FluentColor(icon)
    }

    /// 构造内置 Win11 菜单/导航风格双色预设图标（保留一等 [`DuotonePreset`] 身份）。
    #[must_use]
    pub const fn duotone(preset: DuotonePreset) -> Self {
        Self::Duotone(preset)
    }

    /// 构造受限声明式自定义多图层刚体 Rig 图标。
    #[must_use]
    pub fn rig(rig: impl Into<Arc<CustomIconRig>>) -> Self {
        Self::Rig(rig.into())
    }

    /// 构造自定义双色分层图标。
    #[must_use]
    pub fn duotone_custom(base: IconLayerSource, accent: IconLayerSource) -> Self {
        Self::Layered(LayeredIconSource::duotone(base, accent))
    }

    /// 构造静态单色 SVG 图标。
    #[must_use]
    pub const fn svg_mono(svg: &'static str) -> Self {
        Self::Svg(SvgIconSource::monochrome_static(svg))
    }

    /// 构造静态多色 SVG 图标。
    #[must_use]
    pub const fn svg_multicolor(svg: &'static str) -> Self {
        Self::Svg(SvgIconSource::multicolor_static(svg))
    }

    /// 构造系统库存图标。
    #[must_use]
    pub const fn system_stock(id: StockIconId) -> Self {
        Self::System(SystemIconSource::stock(id))
    }

    /// 构造动态图标。
    #[must_use]
    pub fn animated(preset: AnimatedIconPreset, progress: f32) -> Self {
        Self::Animated(AnimatedIconSource::new(preset, progress))
    }

    /// 构造外部 Bindless 全彩纹理图标。
    #[must_use]
    pub const fn external_texture(slot: u64) -> Self {
        Self::Image(ImageIconSource::external_texture(slot))
    }

    /// 从直通 Alpha RGBA8 像素缓冲构造全彩图像图标。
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
