//! 设计指南：统一图标系统专题页（`PageId::Icons`），覆盖全部 8 大主流图标形态与平台/协议边界（ADR-0078）。
//! lang-allow: bilingual showcase page copy; Chinese is the zh-CN half

use std::sync::Arc;

use crate::widgets::{self, ButtonVariant};
use accesskit::Role;
use unbound_anim::{
    CategoryMotionPolicy, DurationToken, EasingToken, EnterDelayToken, FlipAxis,
    IconMotionOverride, IconMotionProfile, IconMotionSlot, IconMotionTier,
    MAX_CONCURRENT_HOVER_ICONS, MotionCategory, MotionPolicy, NudgeDirection, RotationDirection,
    SemanticIconMotion,
};
use unbound_icons::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, CustomIconRig, CustomIconRigLayer,
    DuotonePreset, DuotonePresetCategory, FluentColorCategory, FluentColorIcon, FluentIcon,
    FluentIconCategory, FontIconSource, IconImageData, IconLayerColor, IconObjectFit,
    IconRenderOptions, IconSource, IconVariant, ImageIconSource, PathIconSource, PathPaint,
    RIG_VIEW_BOX_20, RigKeyframe, RigLayerMotion, RigWaveform, StockIconId, SvgIconSource, Symbol,
    SymbolIconSource, SystemIconSource,
};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::shell::icon_motion_action;
use unbound_widgets::{AppBarButtonDesc, IconMotionBinding, emit_app_bar_button};

/// `PageId::Icons`「Icon Motion（图标交互微动效）」专题卡片索引（ADR-0134）。
pub const ICON_MOTION_SECTION: usize = 10;

/// Icon Motion 专题区交互部件 ID（供 `ShowcaseShell::click_demo` 与 `icons.rs` 共享）。
pub const PART_M2_EXPANDER: u16 = 10;
pub const PART_BENCH_PASSWORD_EYE: u16 = 20;
pub const PART_BENCH_SORT: u16 = 21;
pub const PART_BENCH_COPY: u16 = 22;
pub const PART_BENCH_STAR_BASE: u16 = 23;
pub const PART_TIER_B_BASE: u16 = 30;
pub const PART_TIER_A_BASE: u16 = 36;
pub const PART_TABLE_SORT_BASE: u16 = 40;
pub const PART_TABLE_PREV: u16 = 45;
pub const PART_TABLE_NEXT: u16 = 46;
pub const PART_POLICY_SPEED_BASE: u16 = 50;
pub const PART_POLICY_REDUCED: u16 = 55;
pub const PART_POLICY_DECORATIVE: u16 = 56;
pub const PART_POLICY_MOVEMENT: u16 = 57;
pub const PART_DAMAGE_TOGGLE: u16 = 60;
pub const PART_TABLE_ROW_ACTION_BASE: u16 = 100;
pub const PART_TIER_A_PROFILE_BASE: u16 = 200;
pub const PART_TIER_B_EXTRA_BASE: u16 = 220;
pub const PART_DUOTONE_MOTION_BASE: u16 = 250;
pub const PART_CUSTOM_RIG: u16 = 270;

/// 根据专题区 4 个旋钮构造实时生效的 `MotionPolicy`（支持 `1.0x / 0.25x / 0.05x` 慢放与分类开关）。
#[must_use]
pub fn icon_motion_policy_from_knobs(knobs: &[f32]) -> MotionPolicy {
    let speed_idx = knobs.first().copied().unwrap_or(0.0).round() as usize;
    let speed_scale = [1.0_f32, 0.25, 0.05][speed_idx.min(2)];
    let reduced_motion = knobs.get(1).copied().unwrap_or(0.0) > 0.5;
    let decorative_on = knobs.get(2).copied().unwrap_or(1.0) > 0.5;
    let movement_on = knobs.get(3).copied().unwrap_or(1.0) > 0.5;
    let mut policy = MotionPolicy::new(reduced_motion, speed_scale);
    policy = policy.with_category(
        MotionCategory::Decorative,
        CategoryMotionPolicy::new(decorative_on, speed_scale),
    );
    policy = policy.with_category(
        MotionCategory::Movement,
        CategoryMotionPolicy::new(movement_on, speed_scale),
    );
    policy
}

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};

pub const ICONS_INFO: PageInfo = PageInfo {
    title: "Icons",
    short: "Icons",
    description: "Unified icon pipeline across all 8 mainstream icon forms: Built-in Fluent vectors, SVG (Monochrome / Multicolor / SemanticTokens), SVG Path, Font & Symbol, Bitmap & Image, Layered Duotone, Windows Runtime System Icons, and Animated Stateful Icons.",
    crates: &["unbound-icons", "unbound-widgets", "unbound-platform"],
    keywords: "icon fluent svg path font symbol bitmap image duotone layered system animated win11",
};

pub const ICONS_EXAMPLES: &[ExampleDef] = &[
    // 1. 内置语义矢量图标（FluentIcon）
    ExampleDef::new(
        "1. Built-in Semantic Vector (FluentIcon)",
        "MIT-licensed Fluent UI System Icons rasterized at physical pixels into isolated R8 atlas layers (56..64). Zero blurriness across 100%-250% DPI and 0 CPU re-rasterizations on theme switches.",
        &["unbound-icons", "unbound-widgets"],
        r#"let src = IconSource::Fluent {
    icon: FluentIcon::Refresh,
    variant: IconVariant::Regular,
};
let opts = IconRenderOptions::new(Token::TEXT_PRIMARY)
    .with_size(20.0);
canvas.icon(rect, &src, opts);"#,
        "Grid of crisp built-in Fluent icons with live size, Regular/Filled variant, category filter, and disabled controls.",
        &[
            KnobSpec::segmented("Size", &["16px", "20px", "24px", "32px"], 1),
            KnobSpec::segmented("Variant", &["Regular", "Filled"], 0),
            KnobSpec::segmented("Category", &["Core", "Files", "Navigation", "Media"], 0),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 0 },
    )
    .with_height(320.0),
    // 2. SVG 矢量图标（Monochrome / Multicolor / SemanticTokens）
    ExampleDef::new(
        "2. SVG Vector (Monochrome, Multicolor & SemanticTokens)",
        "Pure-Rust resvg + tiny-skia physical-pixel rasterization. Monochrome uses R8 semantic tinting; Multicolor uses straight-alpha RGBA8 + 1-pass alpha bleeding (0 dark halo); SemanticTokens splits currentColor & var(--accent-color) into 2 R8 layers.",
        &["unbound-icons"],
        r#"let mono = IconSource::svg_mono(SVG_STAR);
let multi = IconSource::svg_multicolor(SVG_FOLDER_COLOR);
let sem = IconSource::Svg(SvgIconSource::semantic_static(
    SVG_PANEL, Token::TEXT_PRIMARY, Token::ACCENT,
));"#,
        "Three side-by-side cards comparing Monochrome, Multicolor, and SemanticTokens SVG rendering modes.",
        &[
            KnobSpec::segmented("Accent", &["Accent", "Success", "Warning", "Danger"], 0),
            KnobSpec::slider("Size", 16.0, 48.0, 4.0, 28.0, "px"),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 1 },
    )
    .with_height(250.0),
    // 3. 任意矢量路径图标（PathIconSource）
    ExampleDef::new(
        "3. Vector Path (PathIconSource)",
        "Zero-XML SVG path data (d + viewBox + Fill / Stroke / FillAndStroke). Ideal for custom brand marks, CAD tools, and WinUI 3 PathIcon parity.",
        &["unbound-icons", "unbound-widgets"],
        r#"let path = PathIconSource::new(
    "M12 2L2 7l10 5 10-5-10-5zM2 17l10 5 10-5",
    Rect::new(0.0, 0.0, 24.0, 24.0),
).with_stroke(1.75);
canvas.icon(rect, &IconSource::Path(path), opts);"#,
        "Interactive vector path gallery switching between Fill, Stroke, and FillAndStroke with adjustable stroke width.",
        &[
            KnobSpec::segmented("Paint", &["Fill", "Stroke", "Fill + Stroke"], 1),
            KnobSpec::slider("Stroke", 1.0, 3.0, 0.25, 1.75, "px"),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 2 },
    )
    .with_height(230.0),
    // 4. 字体与符号图标（SymbolIcon & FontIcon）
    ExampleDef::new(
        "4. Font & Symbol Icons (Segoe Fluent Icons + Fallback)",
        "WinUI 3 SymbolIcon & FontIcon support Windows runtime Segoe Fluent Icons / Segoe MDL2 Assets (never bundled for licensing compliance) with deterministic FluentIcon fallback on Linux/macOS — zero tofu boxes.",
        &["unbound-icons", "unbound-widgets"],
        r#"let sym = IconSource::Symbol(
    SymbolIconSource::new(Symbol::Settings)
);
let font = IconSource::Font(
    FontIconSource::system("\u{E71D}")
        .with_fallback(FluentIcon::AllApps)
);"#,
        "Row of SymbolIcon and FontIcon specimens displaying Unicode codepoints and live fallback toggle.",
        &[
            KnobSpec::segmented("Size", &["16px", "20px", "24px", "32px"], 1),
            KnobSpec::toggle("Simulate Fallback", false),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 3 },
    )
    .with_height(240.0),
    // 5. 位图与图像图标（BitmapIcon & ImageIcon）
    ExampleDef::new(
        "5. Bitmap & Image Icons (Monochrome Mask vs Full Color)",
        "BitmapIcon supports WinUI 3 ShowAsMonochrome (extracting alpha into R8 atlas for semantic tinting), while ImageIcon always preserves full sRGB color with Nearest 1:1 sampling.",
        &["unbound-icons", "unbound-widgets"],
        r#"let mask = IconSource::Bitmap(
    BitmapIconSource::inline_png(PNG_BYTES).with_monochrome(true)
);
let color = IconSource::Image(
    ImageIconSource::inline_png(PNG_BYTES)
);"#,
        "Side-by-side comparison of BitmapIcon monochrome mask mode, BitmapIcon color mode, and ImageIcon.",
        &[
            KnobSpec::toggle("ShowAsMonochrome", true),
            KnobSpec::segmented("Accent Tint", &["Text", "Accent", "Success", "Warning"], 1),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 4 },
    )
    .with_height(240.0),
    // 6. 分层 / 双色语义图标（Win11 资源管理器风格 DuotonePreset）
    ExampleDef::new(
        "6. Layered & Duotone Icons (Win11 Explorer Menu Style)",
        "100% legal MIT 2-layer R8 masks (Foreground + Accent) replicating Windows 11 File Explorer View menu aesthetics. Switching Accent or Theme triggers 0 CPU re-rasterizations.",
        &["unbound-icons", "unbound-widgets"],
        r#"let src = IconSource::duotone(DuotonePreset::NavigationPane);
let opts = IconRenderOptions::new(Token::TEXT_PRIMARY)
    .with_accent(Token::ACCENT);
canvas.icon(rect, &src, opts);
// Or in menus/buttons: WidgetIcon::duotone_source(DuotonePreset::HiddenItems)"#,
        "Interactive Windows 11 Explorer View menu preview with all 5 duotone menu items plus 3 extended presets and live zero-reraster counter.",
        &[
            KnobSpec::segmented("Accent", &["Accent", "Success", "Warning", "Danger"], 0),
            KnobSpec::segmented("Size", &["16px", "20px", "24px"], 1),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 5 },
    )
    .with_height(330.0),
    // 7. 平台原生运行时系统图标（Windows Win32 Shell）
    ExampleDef::new(
        "7. Platform Runtime System Icons (Windows Shell API)",
        "On Windows, SHGetStockIconInfo and SHGetFileInfoW extract real OS icons at runtime (100% compliant, zero Microsoft assets bundled). Non-Windows platforms deterministically fall back to FluentIcon.",
        &["unbound-platform", "unbound-icons"],
        r#"let folder = IconSource::system_stock(StockIconId::Folder);
let shield = IconSource::system_stock(StockIconId::Shield);
let rust_file = IconSource::System(
    SystemIconSource::file_extension(".rs")
);"#,
        "Gallery of OS stock icons and file-extension associations with live platform runtime status and fallback toggle.",
        &[
            KnobSpec::segmented("Size", &["16px", "24px", "32px"], 1),
            KnobSpec::toggle("Simulate Non-Windows Fallback", false),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 6 },
    )
    .with_height(260.0),
    // 8. 动态 / 状态矢量图标（AnimatedIconSource）
    ExampleDef::new(
        "8. Animated & Stateful Icons (Reduced Motion Ready)",
        "7 built-in analytic vector animation presets with zero atlas churn at 120Hz. Respects OS Reduced Motion by snapping cleanly to static keyframes.",
        &["unbound-icons", "unbound-widgets"],
        r#"let spin = IconSource::animated(
    AnimatedIconPreset::RefreshSpin,
    progress,
);
let opts = IconRenderOptions::new(Token::ACCENT)
    .with_reduced_motion(reduced_motion);"#,
        "Row of 7 animated icon presets controlled by a live progress slider and Reduced Motion toggle.",
        &[
            KnobSpec::slider("Progress", 0.0, 100.0, 5.0, 35.0, "%"),
            KnobSpec::toggle("Reduced Motion", false),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 7 },
    )
    .with_height(250.0),
    // 9. Fluent Color 彩色图标库（44 项全展示，按 Settings / Files & Workspace 分类）
    ExampleDef::new(
        "9. Fluent Color Icon Library (44 Multicolor Icons)",
        "44 MIT multicolor gradient icons across Settings (21) and Files & Workspace (23). Rasterized into RGBA8 atlas layers with alpha bleeding; switches deterministically to monochrome R8 FluentIcon glyphs under High Contrast.",
        &["unbound-icons", "unbound-widgets"],
        r#"let src = IconSource::fluent_color(FluentColorIcon::Appearance);
let opts = IconRenderOptions::new(Token::ICON_PRIMARY)
    .with_size(24.0)
    .with_disabled(disabled);
// Host passes ThemeKind::HighContrast via IconEmitContext::with_high_contrast
canvas.icon(rect, &src, opts);"#,
        "Full 44-icon Fluent Color gallery with category filter, size selector, live High Contrast monochrome fallback, and Disabled opacity preview.",
        &[
            KnobSpec::segmented(
                "Category",
                &["All (44)", "Settings (21)", "Files & Workspace (23)"],
                0,
            ),
            KnobSpec::segmented("Size", &["16px", "20px", "24px", "32px"], 2),
            KnobSpec::toggle("High Contrast", false),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 8 },
    )
    .with_height(640.0),
    // 10. 命令栏与查看器双色预设全集（46 项全展示 + 真实命令栏控件预览）
    ExampleDef::new(
        "10. Command Bar & Viewer Duotone Presets (46 Dual-Layer R8)",
        "Complete 46-preset dual-layer R8 duotone library spanning Layout & Panes (8), Command Bar (20), and Viewer & Media (18), paired with live AppBarButton controls. Accent/theme switches trigger 0 CPU re-rasterizations.",
        &["unbound-icons", "unbound-widgets"],
        r#"let btn = AppBarButtonDesc::new(rect, "New Folder")
    .with_icon(DuotonePreset::NewFolder)
    .disabled(disabled);
let out = emit_app_bar_button(node, &btn, state, &mut glyphs);
canvas.control_output(node, &out);"#,
        "Interactive 46-item DuotonePreset gallery with live AppBarButton command bar preview, category filter, accent switcher, High Contrast fallback, and Disabled state.",
        &[
            KnobSpec::segmented(
                "Category",
                &[
                    "All (46)",
                    "Layout & Panes (8)",
                    "Command Bar (20)",
                    "Viewer & Media (18)",
                ],
                0,
            ),
            KnobSpec::segmented("Accent", &["Icon Accent", "Success", "Warning", "Danger"], 0),
            KnobSpec::toggle("High Contrast", false),
            KnobSpec::toggle("Disabled", false),
        ],
        DemoKind::Icons { section: 9 },
    )
    .with_height(740.0),
    // 11. Icon Motion（图标交互微动效：M0-M4 克制矩阵、Tier A 预设族、扩编 Tier B Rig、双色动效与自定义 Rig）
    ExampleDef::new(
        "11. Icon Motion (Tier A Profiles, Expanded Tier B Rigs, Duotone & CustomIconRig)",
        "End-to-end showcase of ADR-0134 icon micro-interactions: M0-M4 restraint matrix, Tier A motion profiles (Spin/Turn/Nudge/Flip/Wiggle/Bounce/Pulse), upgraded Sort & 18 featured Tier B multi-part rigs (out of 26 built-in), first-class DuotonePreset motion, CustomIconRig builder (keyframes + opacity_mul), 50-row anti-sweep stress test (cap <= 4), and F12 GPU Damage overlay.",
        &["unbound-anim", "unbound-icons", "unbound-widgets", "unbound-app"],
        r#"let rig = CustomIconRig::builder()
    .with_layer(CustomIconRigLayer::from_path(frame).with_motion(
        RigLayerMotion::new()
            .with_keyframe(RigKeyframe::at(0.35).with_opacity_mul(0.28).with_uniform_scale(1.08))
            .with_keyframe(RigKeyframe::at(1.0)),
    ));
let src = IconSource::Rig(Arc::new(rig));
let duo = IconSource::Duotone(DuotonePreset::Filter);"#,
        "5 interactive panels covering M0-M4 restraint, Tier A profiles, expanded Tier B rigs, DuotonePreset motion, CustomIconRig builder sample, 50-row virtual table concurrency cap <= 4, policy switches, and F12 GPU Damage overlay.",
        &[
            KnobSpec::segmented("Speed", &["1.0x", "0.25x", "0.05x"], 0),
            KnobSpec::toggle("Reduced Motion", false),
            KnobSpec::toggle("Decorative", true),
            KnobSpec::toggle("Movement", true),
        ],
        DemoKind::Icons { section: 10 },
    )
    .with_height(1330.0),
];

const SVG_DEMO_MONO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 15.1 8.3 22 9.3 17 14.1 18.2 21 12 17.8 5.8 21 7 14.1 2 9.3 8.9 8.3 12 2"/></svg>"#;

const SVG_DEMO_MULTI: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#F5B942" d="M3 6.5A2.5 2.5 0 0 1 5.5 4h4.1l2 2h6.9A2.5 2.5 0 0 1 21 8.5v9A2.5 2.5 0 0 1 18.5 20h-13A2.5 2.5 0 0 1 3 17.5v-11z"/><path fill="#FFD666" d="M3 9h18v8.5A2.5 2.5 0 0 1 18.5 20h-13A2.5 2.5 0 0 1 3 17.5V9z"/><circle cx="17.5" cy="15.5" r="3.2" fill="#2B88D8"/></svg>"##;

const SVG_DEMO_SEMANTIC: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2.5" fill="none" stroke="currentColor" stroke-width="1.8"/><rect x="5" y="6" width="5" height="12" rx="1" fill="var(--accent-color)"/><path d="M12.5 9.5h6M12.5 14h4.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>"#;

fn pick_accent_token(idx: usize) -> Token {
    match idx {
        1 => Token::SUCCESS,
        2 => Token::WARNING,
        3 => Token::ERROR,
        _ => Token::ACCENT,
    }
}

/// 生成 32×32 程序化彩色徽标 RGBA8 像素，供 BitmapIcon / ImageIcon 实时演示（零外部文件依赖）。
fn sample_badge_rgba() -> (u32, u32, Arc<[u8]>) {
    let w = 32u32;
    let h = 32u32;
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let i = ((y * w + x) * 4) as usize;
            if dist <= 13.5 {
                let aa = (13.5 - dist).clamp(0.0, 1.0);
                // 中心菱形高光 + 渐变底色。
                let in_star = dx.abs() + dy.abs() <= 6.5;
                if in_star {
                    px[i] = 255;
                    px[i + 1] = 244;
                    px[i + 2] = 214;
                    px[i + 3] = (aa * 255.0) as u8;
                } else {
                    px[i] = (46 + x * 5).min(255) as u8;
                    px[i + 1] = (128 + y * 3).min(255) as u8;
                    px[i + 2] = 235;
                    px[i + 3] = (aa * 255.0) as u8;
                }
            }
        }
    }
    (w, h, Arc::from(px))
}

/// 渲染 `PageId::Icons` 全部 10 个交互式专题卡片。
pub fn draw_icons(ctx: &mut DemoCtx<'_, '_>, section: u8) {
    ctx.canvas.begin_icon_frame_if_standalone();
    match section {
        0 => draw_section_fluent(ctx),
        1 => draw_section_svg(ctx),
        2 => draw_section_path(ctx),
        3 => draw_section_font_symbol(ctx),
        4 => draw_section_bitmap_image(ctx),
        5 => draw_section_duotone(ctx),
        6 => draw_section_system(ctx),
        7 => draw_section_animated(ctx),
        8 => draw_section_fluent_color(ctx),
        9 => draw_section_duotone_catalog(ctx),
        _ => draw_section_icon_motion(ctx),
    }
}

fn draw_section_fluent(ctx: &mut DemoCtx<'_, '_>) {
    let size_idx = ctx.knob(0).round() as usize;
    let size = [16.0_f32, 20.0, 24.0, 32.0][size_idx.min(3)];
    let variant = if ctx.knob(1).round() as usize == 1 {
        IconVariant::Filled
    } else {
        IconVariant::Regular
    };
    let cat_idx = ctx.knob(2).round() as usize;
    let disabled = ctx.knob(3) > 0.5;

    let icons: &[FluentIcon] = match cat_idx {
        1 => &[
            FluentIcon::Folder,
            FluentIcon::FolderOpen,
            FluentIcon::FolderAdd,
            FluentIcon::File,
            FluentIcon::FileCode,
            FluentIcon::FileText,
            FluentIcon::Drive,
            FluentIcon::Computer,
            FluentIcon::Desktop,
            FluentIcon::Download,
            FluentIcon::Documents,
            FluentIcon::Pictures,
        ],
        2 => &[
            FluentIcon::Home,
            FluentIcon::Back,
            FluentIcon::ArrowLeft,
            FluentIcon::ArrowRight,
            FluentIcon::ArrowUp,
            FluentIcon::ArrowDown,
            FluentIcon::ChevronLeft,
            FluentIcon::ChevronRight,
            FluentIcon::ChevronUp,
            FluentIcon::ChevronDown,
            FluentIcon::PanelLeft,
            FluentIcon::PreviewPane,
        ],
        3 => &[
            FluentIcon::Play,
            FluentIcon::Pause,
            FluentIcon::Stop,
            FluentIcon::Music,
            FluentIcon::Videos,
            FluentIcon::Image,
            FluentIcon::Audio,
            FluentIcon::Eye,
            FluentIcon::EyeOff,
            FluentIcon::Sparkles,
            FluentIcon::Star,
            FluentIcon::StarFilled,
        ],
        _ => &[
            FluentIcon::Refresh,
            FluentIcon::Search,
            FluentIcon::Settings,
            FluentIcon::Menu,
            FluentIcon::Plus,
            FluentIcon::Check,
            FluentIcon::Close,
            FluentIcon::Edit,
            FluentIcon::Copy,
            FluentIcon::Delete,
            FluentIcon::Pin,
            FluentIcon::Shield,
        ],
    };

    let area = ctx.rect;
    let cols = 6usize;
    let gap = 10.0;
    let cell_w = ((area.width() - gap * (cols as f32 - 1.0)) / cols as f32).max(80.0);
    let cell_h = 92.0;

    let opts = IconRenderOptions::new(Token::TEXT_PRIMARY)
        .with_size(size)
        .with_disabled(disabled);

    // ADR-0129 Direct-Rect FLIP：以图标名称为稳定键对账分类切换后的网格布局。
    let mut flip_snapshot =
        crate::list_transitions::new_grid_snapshot(area.size, ctx.state.content_scroll);
    let mut item_keys: Vec<u64> = Vec::with_capacity(icons.len());
    for (idx, &ic) in icons.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let key = crate::list_transitions::fluent_icon_stable_key(ic.name());
        item_keys.push(key);
        crate::list_transitions::push_grid_item(
            &mut flip_snapshot,
            key,
            Rect::new(
                col as f32 * (cell_w + gap),
                row as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            ),
        );
    }
    let mut transitions = ctx.state.list_transitions.borrow_mut();
    let _ = transitions.reconcile_icons_fluent(&flip_snapshot, 0);

    for (idx, &ic) in icons.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let base_x = area.origin.x + col as f32 * (cell_w + gap);
        let base_y = area.origin.y + row as f32 * (cell_h + gap);
        let card = crate::list_transitions::apply_flip_rect_offset(
            Rect::new(base_x, base_y, cell_w, cell_h),
            transitions.icons_fluent.item_transform(item_keys[idx]),
        );
        let x = card.origin.x;
        let y = card.origin.y;
        ctx.canvas.rect(
            card,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas.stroke(card, 8.0, ctx.canvas.palette.border, 1.0);

        let icon_box = Rect::new(x, y + 12.0, cell_w, 44.0);
        ctx.canvas
            .icon(icon_box, &IconSource::Fluent { icon: ic, variant }, opts);
        ctx.canvas.text(
            ic.name(),
            Rect::new(x + 4.0, y + 60.0, cell_w - 8.0, 22.0),
            12.0,
            ctx.canvas.palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    let stats = ctx.canvas.icon_atlas_stats();
    let total_cats = FluentIconCategory::ALL.len();
    let footer = format!(
        "Catalog: {} FluentIcon variants ({total_cats} categories) | Scale: {:.2}x | Atlas R8 slots: {} | Rasterizations: {} | Cache hits: {}",
        FluentIcon::ALL.len(),
        ctx.canvas.labels.raster_scale(),
        stats.r8_entries,
        stats.rasterizations,
        stats.cache_hits
    );
    ctx.canvas.text(
        &footer,
        Rect::new(area.origin.x, area.max().y - 26.0, area.width(), 22.0),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_section_svg(ctx: &mut DemoCtx<'_, '_>) {
    let accent = pick_accent_token(ctx.knob(0).round() as usize);
    let size = ctx.knob(1).clamp(16.0, 48.0);
    let disabled = ctx.knob(2) > 0.5;

    let area = ctx.rect;
    let gap = 14.0;
    let card_w = ((area.width() - gap * 2.0) / 3.0).max(120.0);
    let card_h = 185.0;

    let cards: [(&str, &str, IconSource); 3] = [
        (
            "Monochrome (R8)",
            "Semantic Token tinting, 0 re-raster",
            IconSource::svg_mono(SVG_DEMO_MONO),
        ),
        (
            "Multicolor (RGBA8)",
            "Straight alpha + 1-pass bleeding",
            IconSource::svg_multicolor(SVG_DEMO_MULTI),
        ),
        (
            "SemanticTokens (2x R8)",
            "currentColor + var(--accent-color)",
            IconSource::Svg(SvgIconSource::semantic_static(
                SVG_DEMO_SEMANTIC,
                Token::TEXT_PRIMARY,
                accent,
            )),
        ),
    ];

    let opts = IconRenderOptions::new(Token::TEXT_PRIMARY)
        .with_accent(accent)
        .with_size(size)
        .with_disabled(disabled);

    for (i, (title, subtitle, src)) in cards.iter().enumerate() {
        let x = area.origin.x + i as f32 * (card_w + gap);
        let y = area.origin.y + 8.0;
        let card = Rect::new(x, y, card_w, card_h);
        ctx.canvas.rect(
            card,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas
            .stroke(card, 10.0, ctx.canvas.palette.border, 1.0);
        ctx.canvas
            .icon(Rect::new(x, y + 22.0, card_w, 80.0), src, opts);
        ctx.canvas.text(
            title,
            Rect::new(x + 12.0, y + 114.0, card_w - 24.0, 24.0),
            13.0,
            ctx.canvas.palette.text,
            AlignX::Center,
            AlignY::Center,
        );
        ctx.canvas.text(
            subtitle,
            Rect::new(x + 12.0, y + 142.0, card_w - 24.0, 24.0),
            12.0,
            ctx.canvas.palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }
}

fn draw_section_path(ctx: &mut DemoCtx<'_, '_>) {
    let paint_idx = ctx.knob(0).round() as usize;
    let stroke_w = ctx.knob(1).clamp(1.0, 3.0);
    let disabled = ctx.knob(2) > 0.5;

    let paint = match paint_idx {
        0 => PathPaint::Fill {
            fill_rule: unbound_icons::FillRule::NonZero,
        },
        2 => PathPaint::FillAndStroke {
            fill_rule: unbound_icons::FillRule::NonZero,
            stroke_width: stroke_w,
            cap: unbound_icons::LineCap::Round,
            join: unbound_icons::LineJoin::Round,
        },
        _ => PathPaint::Stroke {
            width: stroke_w,
            cap: unbound_icons::LineCap::Round,
            join: unbound_icons::LineJoin::Round,
        },
    };

    let paths = [
        (
            "Layers Stack",
            "M12 3L2 8l10 5 10-5-10-5zM2 13l10 5 10-5M2 18l10 5 10-5",
        ),
        ("Lightning Bolt", "M13 2L4 14h7l-1 8 9-12h-7l1-8z"),
        ("Diamond Gem", "M6 3h12l4 6-10 12L2 9l4-6z"),
        ("Hexagon Node", "M12 2l8.5 5v10L12 22l-8.5-5V7L12 2z"),
    ];

    let area = ctx.rect;
    let gap = 12.0;
    let card_w = ((area.width() - gap * 3.0) / 4.0).max(110.0);
    let card_h = 165.0;
    let vb = Rect::new(0.0, 0.0, 24.0, 24.0);
    let opts = IconRenderOptions::new(Token::ACCENT)
        .with_size(32.0)
        .with_disabled(disabled);

    for (i, (label, d)) in paths.iter().enumerate() {
        let x = area.origin.x + i as f32 * (card_w + gap);
        let y = area.origin.y + 10.0;
        let card = Rect::new(x, y, card_w, card_h);
        ctx.canvas.rect(
            card,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas
            .stroke(card, 10.0, ctx.canvas.palette.border, 1.0);
        let src = IconSource::Path(PathIconSource::new(d, vb).with_paint(paint));
        ctx.canvas
            .icon(Rect::new(x, y + 24.0, card_w, 72.0), &src, opts);
        ctx.canvas.text(
            label,
            Rect::new(x + 8.0, y + 112.0, card_w - 16.0, 24.0),
            12.0,
            ctx.canvas.palette.text,
            AlignX::Center,
            AlignY::Center,
        );
    }
}

fn draw_section_font_symbol(ctx: &mut DemoCtx<'_, '_>) {
    let size_idx = ctx.knob(0).round() as usize;
    let size = [16.0_f32, 20.0, 24.0, 32.0][size_idx.min(3)];
    let force_fallback = ctx.knob(1) > 0.5;
    let disabled = ctx.knob(2) > 0.5;

    let symbols = [
        ("Settings", Symbol::Settings),
        ("Home", Symbol::Home),
        ("Refresh", Symbol::Refresh),
        ("Folder", Symbol::Folder),
        ("Search", Symbol::Search),
        ("AllApps", Symbol::AllApps),
    ];

    let area = ctx.rect;
    let gap = 10.0;
    let card_w = ((area.width() - gap * 5.0) / 6.0).max(86.0);
    let card_h = 132.0;
    let opts = IconRenderOptions::new(Token::TEXT_PRIMARY)
        .with_size(size)
        .with_disabled(disabled);

    for (i, (name, sym)) in symbols.iter().enumerate() {
        let x = area.origin.x + i as f32 * (card_w + gap);
        let y = area.origin.y + 10.0;
        let card = Rect::new(x, y, card_w, card_h);
        ctx.canvas.rect(
            card,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas.stroke(card, 8.0, ctx.canvas.palette.border, 1.0);

        let src = if force_fallback {
            IconSource::fluent(sym.fallback_fluent())
        } else {
            IconSource::Symbol(SymbolIconSource::new(*sym).with_font_size(size))
        };
        ctx.canvas
            .icon(Rect::new(x, y + 16.0, card_w, 52.0), &src, opts);
        ctx.canvas.text(
            name,
            Rect::new(x + 4.0, y + 76.0, card_w - 8.0, 20.0),
            12.0,
            ctx.canvas.palette.text,
            AlignX::Center,
            AlignY::Center,
        );
        ctx.canvas.text(
            sym.codepoint_label(),
            Rect::new(x + 4.0, y + 98.0, card_w - 8.0, 18.0),
            12.0,
            ctx.canvas.palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    let font_sample = IconSource::Font(
        FontIconSource::system("\u{E71D}")
            .with_fallback(FluentIcon::AllApps)
            .with_overlay("\u{E73E}", IconLayerColor::Accent),
    );
    ctx.canvas.icon(
        Rect::new(area.origin.x, area.origin.y + 158.0, 24.0, 24.0),
        &font_sample,
        opts,
    );
    let status = if force_fallback || !cfg!(windows) {
        "Active mode: Deterministic FluentIcon fallback (zero tofu boxes on Linux/macOS or missing system font)"
    } else {
        "Active mode: Windows runtime system symbol font with automatic FluentIcon fallback"
    };
    ctx.canvas.text(
        status,
        Rect::new(
            area.origin.x + 34.0,
            area.origin.y + 158.0,
            area.width() - 34.0,
            24.0,
        ),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_section_bitmap_image(ctx: &mut DemoCtx<'_, '_>) {
    let mono = ctx.knob(0) > 0.5;
    let tint_idx = ctx.knob(1).round() as usize;
    let disabled = ctx.knob(2) > 0.5;

    let tint = match tint_idx {
        0 => Token::TEXT_PRIMARY,
        2 => Token::SUCCESS,
        3 => Token::WARNING,
        _ => Token::ACCENT,
    };

    let (w, h, pixels) = sample_badge_rgba();
    let data = IconImageData::InlineRgba {
        width: w,
        height: h,
        pixels,
    };

    let bmp_src = IconSource::Bitmap(BitmapIconSource {
        data: data.clone(),
        show_as_monochrome: mono,
    });
    let img_src = IconSource::Image(ImageIconSource {
        data,
        fit: IconObjectFit::Contain,
    });

    let area = ctx.rect;
    let gap = 16.0;
    let card_w = ((area.width() - gap) * 0.5).max(160.0);
    let card_h = 178.0;
    let opts = IconRenderOptions::new(tint)
        .with_size(40.0)
        .with_disabled(disabled);

    let items = [
        (
            "BitmapIcon",
            if mono {
                "ShowAsMonochrome = true (R8 Alpha Mask tinted by Token)"
            } else {
                "ShowAsMonochrome = false (RGBA8 straight alpha)"
            },
            bmp_src,
        ),
        (
            "ImageIcon",
            "Always preserves full sRGB color (Nearest 1:1)",
            img_src,
        ),
    ];

    for (i, (title, sub, src)) in items.iter().enumerate() {
        let x = area.origin.x + i as f32 * (card_w + gap);
        let y = area.origin.y + 10.0;
        let card = Rect::new(x, y, card_w, card_h);
        ctx.canvas.rect(
            card,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas
            .stroke(card, 10.0, ctx.canvas.palette.border, 1.0);
        ctx.canvas
            .icon(Rect::new(x, y + 20.0, card_w, 72.0), src, opts);
        ctx.canvas.text(
            title,
            Rect::new(x + 12.0, y + 104.0, card_w - 24.0, 24.0),
            13.5,
            ctx.canvas.palette.text,
            AlignX::Center,
            AlignY::Center,
        );
        ctx.canvas.text(
            sub,
            Rect::new(x + 12.0, y + 132.0, card_w - 24.0, 24.0),
            12.0,
            ctx.canvas.palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }
}

fn draw_section_duotone(ctx: &mut DemoCtx<'_, '_>) {
    let accent = pick_accent_token(ctx.knob(0).round() as usize);
    let size_idx = ctx.knob(1).round() as usize;
    let size = [16.0_f32, 20.0, 24.0][size_idx.min(2)];
    let disabled = ctx.knob(2) > 0.5;

    let area = ctx.rect;
    let left_w = (area.width() * 0.46).clamp(220.0, 320.0);
    let menu_card = Rect::new(area.origin.x, area.origin.y + 6.0, left_w, 250.0);
    ctx.canvas.rect(
        menu_card,
        8.0,
        ctx.canvas.palette.surface,
        ctx.canvas.palette.border,
        1.0,
        0.0,
    );
    ctx.canvas
        .stroke(menu_card, 10.0, ctx.canvas.palette.border, 1.0);

    ctx.canvas.text(
        "Win11 Explorer View Menu (MIT 2-Layer R8)",
        Rect::new(
            menu_card.origin.x + 14.0,
            menu_card.origin.y + 10.0,
            left_w - 28.0,
            22.0,
        ),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let menu_rows = [
        (
            DuotonePreset::NavigationPane,
            "Navigation pane / 导航窗格",
            true,
        ),
        (DuotonePreset::CompactView, "Compact view / 紧凑视图", false),
        (
            DuotonePreset::ItemCheckboxes,
            "Item check boxes / 项目复选框",
            false,
        ),
        (
            DuotonePreset::FileNameExtensions,
            "File name extensions / 文件扩展名",
            true,
        ),
        (
            DuotonePreset::HiddenItems,
            "Hidden items / 隐藏的项目",
            true,
        ),
    ];

    let opts = IconRenderOptions::new(Token::TEXT_PRIMARY)
        .with_accent(accent)
        .with_size(size)
        .with_disabled(disabled);

    for (idx, (preset, label, checked)) in menu_rows.iter().enumerate() {
        let row_y = menu_card.origin.y + 40.0 + idx as f32 * 40.0;
        let row_r = Rect::new(menu_card.origin.x + 8.0, row_y, left_w - 16.0, 34.0);
        if *checked {
            ctx.canvas
                .rect_faded(row_r, 4.0, ctx.canvas.palette.primary, 0.10);
        }
        ctx.canvas.icon(
            Rect::new(row_r.origin.x + 10.0, row_r.origin.y + 5.0, 24.0, 24.0),
            &IconSource::duotone(*preset),
            opts,
        );
        ctx.canvas.text(
            label,
            Rect::new(
                row_r.origin.x + 42.0,
                row_r.origin.y,
                row_r.width() - 50.0,
                34.0,
            ),
            12.5,
            if disabled {
                ctx.canvas.palette.text_muted
            } else {
                ctx.canvas.palette.text
            },
            AlignX::Start,
            AlignY::Center,
        );
    }

    // 右侧展示全部 8 个双色预设卡片 + 零重光栅化实时计数。
    let right_x = menu_card.max().x + 16.0;
    let right_w = (area.max().x - right_x).max(180.0);
    let cols = 4usize;
    let gap = 10.0;
    let cell_w = ((right_w - gap * (cols as f32 - 1.0)) / cols as f32).max(60.0);
    let cell_h = 114.0;
    for (idx, preset) in DuotonePreset::ALL
        .iter()
        .copied()
        .filter(|preset| preset.category() == DuotonePresetCategory::LayoutAndPanes)
        .enumerate()
    {
        let col = idx % cols;
        let row = idx / cols;
        let cx = right_x + col as f32 * (cell_w + gap);
        let cy = area.origin.y + 6.0 + row as f32 * (cell_h + gap);
        let tile = Rect::new(cx, cy, cell_w, cell_h);
        ctx.canvas.rect(
            tile,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas.stroke(tile, 8.0, ctx.canvas.palette.border, 1.0);
        ctx.canvas.icon(
            Rect::new(cx, cy + 16.0, cell_w, 48.0),
            &IconSource::duotone(preset),
            opts,
        );
        ctx.canvas.text(
            preset.name(),
            Rect::new(cx + 4.0, cy + 72.0, cell_w - 8.0, 30.0),
            12.0,
            ctx.canvas.palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    let stats = ctx.canvas.icon_atlas_stats();
    let proof = format!(
        "Zero-reraster proof: switch Accent above -> R8 rasterizations stays at {} (cache hits: {})",
        stats.rasterizations, stats.cache_hits
    );
    ctx.canvas.text(
        &proof,
        Rect::new(area.origin.x, area.max().y - 26.0, area.width(), 22.0),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_section_system(ctx: &mut DemoCtx<'_, '_>) {
    let size_idx = ctx.knob(0).round() as usize;
    let size = [16.0_f32, 24.0, 32.0][size_idx.min(2)];
    let simulate_fallback = ctx.knob(1) > 0.5;
    let disabled = ctx.knob(2) > 0.5;

    let items: [(&str, IconSource); 8] = [
        ("Folder", IconSource::system_stock(StockIconId::Folder)),
        ("Shield", IconSource::system_stock(StockIconId::Shield)),
        ("Drive", IconSource::system_stock(StockIconId::DriveFixed)),
        (
            "Recycle",
            IconSource::system_stock(StockIconId::RecyclerFull),
        ),
        ("Settings", IconSource::system_stock(StockIconId::Settings)),
        (
            ".rs",
            IconSource::System(SystemIconSource::file_extension(".rs")),
        ),
        (
            ".pdf",
            IconSource::System(SystemIconSource::file_extension(".pdf")),
        ),
        (
            ".zip",
            IconSource::System(SystemIconSource::file_extension(".zip")),
        ),
    ];

    let area = ctx.rect;
    let gap = 10.0;
    let cols = 8usize;
    let card_w = ((area.width() - gap * (cols as f32 - 1.0)) / cols as f32).max(68.0);
    let card_h = 128.0;
    let opts = IconRenderOptions::new(Token::TEXT_PRIMARY)
        .with_size(size)
        .with_disabled(disabled);

    for (i, (label, src)) in items.iter().enumerate() {
        let x = area.origin.x + i as f32 * (card_w + gap);
        let y = area.origin.y + 12.0;
        let card = Rect::new(x, y, card_w, card_h);
        ctx.canvas.rect(
            card,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas.stroke(card, 8.0, ctx.canvas.palette.border, 1.0);
        let icon_r = Rect::new(x, y + 18.0, card_w, 56.0);
        if simulate_fallback {
            ctx.canvas.icon_fallback_only(icon_r, src, opts);
        } else {
            ctx.canvas.icon(icon_r, src, opts);
        }
        ctx.canvas.text(
            label,
            Rect::new(x + 4.0, y + 84.0, card_w - 8.0, 24.0),
            12.0,
            ctx.canvas.palette.text,
            AlignX::Center,
            AlignY::Center,
        );
    }

    let badge = if unbound_platform::system_icons_available() && !simulate_fallback {
        "Platform status: Windows Win32 Shell live extraction (SHGetStockIconInfo / SHGetFileInfoW) — 0 static OS assets bundled"
    } else {
        "Platform status: Deterministic FluentIcon fallback active (safe on Linux/macOS and headless CI)"
    };
    ctx.canvas.text(
        badge,
        Rect::new(area.origin.x, area.origin.y + 162.0, area.width(), 24.0),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_section_animated(ctx: &mut DemoCtx<'_, '_>) {
    let progress = (ctx.knob(0) / 100.0).clamp(0.0, 1.0);
    let reduced_motion = ctx.knob(1) > 0.5;
    let disabled = ctx.knob(2) > 0.5;

    let presets = [
        ("RefreshSpin", AnimatedIconPreset::RefreshSpin),
        ("Spinner", AnimatedIconPreset::Spinner),
        (
            "Chevron",
            AnimatedIconPreset::ChevronRotate {
                from_deg: 0.0,
                to_deg: 180.0,
            },
        ),
        ("Checkmark", AnimatedIconPreset::CheckmarkDraw),
        ("Pulse", AnimatedIconPreset::Pulse),
        ("Menu->Back", AnimatedIconPreset::MenuToBack),
        ("Menu->Close", AnimatedIconPreset::MenuToClose),
    ];

    let area = ctx.rect;
    let gap = 10.0;
    let cols = presets.len();
    let card_w = ((area.width() - gap * (cols as f32 - 1.0)) / cols as f32).max(74.0);
    let card_h = 140.0;
    let opts = IconRenderOptions::new(Token::ACCENT)
        .with_size(32.0)
        .with_disabled(disabled)
        .with_reduced_motion(reduced_motion);

    for (i, (label, preset)) in presets.iter().enumerate() {
        let x = area.origin.x + i as f32 * (card_w + gap);
        let y = area.origin.y + 12.0;
        let card = Rect::new(x, y, card_w, card_h);
        ctx.canvas.rect(
            card,
            8.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas.stroke(card, 8.0, ctx.canvas.palette.border, 1.0);
        let src = IconSource::Animated(
            AnimatedIconSource::new(*preset, progress).with_reduced_motion(reduced_motion),
        );
        ctx.canvas
            .icon(Rect::new(x, y + 20.0, card_w, 60.0), &src, opts);
        ctx.canvas.text(
            label,
            Rect::new(x + 4.0, y + 92.0, card_w - 8.0, 24.0),
            12.0,
            ctx.canvas.palette.text,
            AlignX::Center,
            AlignY::Center,
        );
    }

    let note = if reduced_motion {
        "Reduced Motion ON: continuous animations snap to static keyframes (0.0 or 1.0)"
    } else {
        "Reduced Motion OFF: analytic vector curves animate smoothly with 0 atlas allocations per frame"
    };
    ctx.canvas.text(
        note,
        Rect::new(area.origin.x, area.origin.y + 170.0, area.width(), 24.0),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_section_fluent_color(ctx: &mut DemoCtx<'_, '_>) {
    let cat_idx = ctx.knob(0).round() as usize;
    let size_idx = ctx.knob(1).round() as usize;
    let size = [16.0_f32, 20.0, 24.0, 32.0][size_idx.min(3)];
    let high_contrast_knob = ctx.knob(2) > 0.5;
    let disabled = ctx.knob(3) > 0.5;

    let icons: Vec<FluentColorIcon> = FluentColorIcon::ALL
        .iter()
        .copied()
        .filter(|icon| match cat_idx {
            1 => icon.category() == FluentColorCategory::Settings,
            2 => icon.category() == FluentColorCategory::FilesAndWorkspace,
            _ => true,
        })
        .collect();

    let prev_hc = ctx.canvas.high_contrast();
    let effective_hc = prev_hc || high_contrast_knob;
    ctx.canvas.set_high_contrast(effective_hc);

    let area = ctx.rect;
    let cols = 8usize;
    let gap = 8.0;
    let cell_w = ((area.width() - gap * (cols as f32 - 1.0)) / cols as f32).max(64.0);
    let cell_h = 84.0;
    let opts = IconRenderOptions::new(Token::ICON_PRIMARY)
        .with_size(size)
        .with_disabled(disabled);

    // ADR-0129 Direct-Rect FLIP：以彩色图标名称为稳定键对账分类过滤后的网格。
    let mut flip_snapshot =
        crate::list_transitions::new_grid_snapshot(area.size, ctx.state.content_scroll);
    let mut item_keys: Vec<u64> = Vec::with_capacity(icons.len());
    for (idx, icon) in icons.iter().copied().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let key = crate::list_transitions::fluent_color_icon_stable_key(icon.name());
        item_keys.push(key);
        crate::list_transitions::push_grid_item(
            &mut flip_snapshot,
            key,
            Rect::new(
                col as f32 * (cell_w + gap),
                row as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            ),
        );
    }
    let mut transitions = ctx.state.list_transitions.borrow_mut();
    let _ = transitions.reconcile_icons_fluent_color(&flip_snapshot, 0);

    for (idx, icon) in icons.iter().copied().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let base_x = area.origin.x + col as f32 * (cell_w + gap);
        let base_y = area.origin.y + 4.0 + row as f32 * (cell_h + gap);
        let tile = crate::list_transitions::apply_flip_rect_offset(
            Rect::new(base_x, base_y, cell_w, cell_h),
            transitions
                .icons_fluent_color
                .item_transform(item_keys[idx]),
        );
        let x = tile.origin.x;
        let y = tile.origin.y;
        ctx.canvas.rect(
            tile,
            4.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas.stroke(tile, 7.0, ctx.canvas.palette.border, 1.0);
        ctx.canvas.icon(
            Rect::new(x, y + 8.0, cell_w, 42.0),
            &IconSource::fluent_color(icon),
            opts,
        );
        ctx.canvas.text(
            icon.name(),
            Rect::new(x + 3.0, y + 54.0, cell_w - 6.0, 24.0),
            12.0,
            if disabled {
                ctx.canvas.palette.text_muted
            } else {
                ctx.canvas.palette.text
            },
            AlignX::Center,
            AlignY::Center,
        );
    }

    ctx.canvas.set_high_contrast(prev_hc);

    let mode_text = if effective_hc {
        "HighContrast ON -> monochrome R8 FluentIcon fallback"
    } else {
        "HighContrast OFF -> full-color RGBA8 gradient atlas"
    };
    let footer = format!(
        "Showing {}/{} FluentColorIcon items | {} | Disabled: {}",
        icons.len(),
        FluentColorIcon::ALL.len(),
        mode_text,
        if disabled { "ON (0.38 opacity)" } else { "OFF" }
    );
    ctx.canvas.text(
        &footer,
        Rect::new(area.origin.x, area.max().y - 26.0, area.width(), 22.0),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn draw_section_duotone_catalog(ctx: &mut DemoCtx<'_, '_>) {
    let cat_idx = ctx.knob(0).round() as usize;
    let accent_idx = ctx.knob(1).round() as usize;
    let accent = match accent_idx {
        1 => Token::SUCCESS,
        2 => Token::WARNING,
        3 => Token::ERROR,
        _ => Token::ICON_ACCENT,
    };
    let high_contrast_knob = ctx.knob(2) > 0.5;
    let disabled = ctx.knob(3) > 0.5;

    let presets: Vec<DuotonePreset> = DuotonePreset::ALL
        .iter()
        .copied()
        .filter(|preset| match cat_idx {
            1 => preset.category() == DuotonePresetCategory::LayoutAndPanes,
            2 => preset.category() == DuotonePresetCategory::CommandBar,
            3 => preset.category() == DuotonePresetCategory::ViewerAndMedia,
            _ => true,
        })
        .collect();

    let prev_hc = ctx.canvas.high_contrast();
    let effective_hc = prev_hc || high_contrast_knob;
    ctx.canvas.set_high_contrast(effective_hc);

    let area = ctx.rect;

    // 顶部真实命令栏预览条：直接使用 AppBarButtonDesc::with_icon(DuotonePreset::...) 发射真实控件。
    let bar_rect = Rect::new(area.origin.x, area.origin.y + 4.0, area.width(), 44.0);
    ctx.canvas.rect(
        bar_rect,
        8.0,
        ctx.canvas.palette.surface,
        ctx.canvas.palette.border,
        1.0,
        0.0,
    );
    ctx.canvas
        .stroke(bar_rect, 8.0, ctx.canvas.palette.border, 1.0);

    let live_buttons: [(DuotonePreset, &str); 6] = [
        (DuotonePreset::NewAdd, "New"),
        (DuotonePreset::NewFolder, "Folder"),
        (DuotonePreset::Copy, "Copy"),
        (DuotonePreset::Paste, "Paste"),
        (DuotonePreset::Delete, "Delete"),
        (DuotonePreset::Refresh, "Refresh"),
    ];
    let btn_gap = 8.0;
    let btn_w = ((bar_rect.width() - 16.0 - btn_gap * (live_buttons.len() as f32 - 1.0))
        / live_buttons.len() as f32)
        .max(82.0);
    for (idx, (preset, label)) in live_buttons.iter().copied().enumerate() {
        let bx = bar_rect.origin.x + 8.0 + idx as f32 * (btn_w + btn_gap);
        let by = bar_rect.origin.y + 5.0;
        let btn_r = Rect::new(bx, by, btn_w, 34.0);
        let node = ctx.part(900 + idx as u16);
        let desc = AppBarButtonDesc::new(btn_r, label)
            .with_icon(preset)
            .disabled(disabled);
        let ctrl_state = ctx.canvas.control_state(node, disabled, false);
        let mut glyphs = ctx.canvas.shape(
            label,
            Vec2::new(btn_r.origin.x + 30.0, btn_r.origin.y + 21.0),
            12.0,
        );
        let out = emit_app_bar_button(node, &desc, ctrl_state, &mut glyphs);
        ctx.canvas.control_output(node, &out);
    }

    // 下方完整双色预设网格（全选时展示全部 46 项）。
    let grid_top = bar_rect.max().y + 12.0;
    let cols = 8usize;
    let gap = 8.0;
    let cell_w = ((area.width() - gap * (cols as f32 - 1.0)) / cols as f32).max(64.0);
    let cell_h = 84.0;
    let opts = IconRenderOptions::new(Token::ICON_PRIMARY)
        .with_accent(accent)
        .with_size(22.0)
        .with_disabled(disabled);

    // ADR-0129 Direct-Rect FLIP：以双色预设名称为稳定键对账分类过滤后的网格。
    let mut flip_snapshot =
        crate::list_transitions::new_grid_snapshot(area.size, ctx.state.content_scroll);
    let mut item_keys: Vec<u64> = Vec::with_capacity(presets.len());
    for (idx, preset) in presets.iter().copied().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let key = crate::list_transitions::duotone_preset_stable_key(preset.name());
        item_keys.push(key);
        crate::list_transitions::push_grid_item(
            &mut flip_snapshot,
            key,
            Rect::new(
                col as f32 * (cell_w + gap),
                row as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            ),
        );
    }
    let mut transitions = ctx.state.list_transitions.borrow_mut();
    let _ = transitions.reconcile_icons_duotone(&flip_snapshot, 0);

    for (idx, preset) in presets.iter().copied().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let base_x = area.origin.x + col as f32 * (cell_w + gap);
        let base_y = grid_top + row as f32 * (cell_h + gap);
        let tile = crate::list_transitions::apply_flip_rect_offset(
            Rect::new(base_x, base_y, cell_w, cell_h),
            transitions.icons_duotone.item_transform(item_keys[idx]),
        );
        let x = tile.origin.x;
        let y = tile.origin.y;
        ctx.canvas.rect(
            tile,
            4.0,
            ctx.canvas.palette.surface,
            ctx.canvas.palette.border,
            1.0,
            0.0,
        );
        ctx.canvas.stroke(tile, 7.0, ctx.canvas.palette.border, 1.0);
        ctx.canvas.icon(
            Rect::new(x, y + 8.0, cell_w, 42.0),
            &IconSource::duotone(preset),
            opts,
        );
        ctx.canvas.text(
            preset.name(),
            Rect::new(x + 3.0, y + 54.0, cell_w - 6.0, 24.0),
            12.0,
            if disabled {
                ctx.canvas.palette.text_muted
            } else {
                ctx.canvas.palette.text
            },
            AlignX::Center,
            AlignY::Center,
        );
    }

    ctx.canvas.set_high_contrast(prev_hc);

    let stats = ctx.canvas.icon_atlas_stats();
    let footer = format!(
        "Showing {}/{} DuotonePreset items + 6 live AppBarButtons | HighContrast: {} | R8 rasterizations: {} (hits: {})",
        presets.len(),
        DuotonePreset::ALL.len(),
        if effective_hc {
            "ON (monochrome)"
        } else {
            "OFF"
        },
        stats.rasterizations,
        stats.cache_hits
    );
    ctx.canvas.text(
        &footer,
        Rect::new(area.origin.x, area.max().y - 26.0, area.width(), 22.0),
        12.0,
        ctx.canvas.palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

/// 使用 `CustomIconRig` 链式 Builder 编排的高表现力 3 层自定义信标图标样例（多段关键帧 + 动态 `opacity_mul`）。
fn custom_showcase_beacon_rig() -> CustomIconRig {
    let frame_path = PathIconSource::new(
        "M10 2.4 L16.6 6.2 L16.6 13.8 L10 17.6 L3.4 13.8 L3.4 6.2 Z",
        RIG_VIEW_BOX_20,
    )
    .with_stroke(1.5);
    let core_path = PathIconSource::new("M10 5.8 L14.2 10 L10 14.2 L5.8 10 Z", RIG_VIEW_BOX_20);
    let halo_path = PathIconSource::new(
        "M10 1.4 A8.6 8.6 0 1 0 10 18.6 A8.6 8.6 0 1 0 10 1.4",
        RIG_VIEW_BOX_20,
    )
    .with_stroke(1.2);

    CustomIconRig::builder()
        .with_duration(DurationToken::Expressive)
        .with_layer(
            CustomIconRigLayer::from_path(frame_path)
                .with_color(IconLayerColor::Foreground)
                .with_motion(
                    RigLayerMotion::new()
                        .with_waveform(RigWaveform::BackOut)
                        .with_keyframe(RigKeyframe::at(0.0).with_easing(EasingToken::FastOutSlowIn))
                        .with_keyframe(
                            RigKeyframe::at(0.45)
                                .with_translate(Vec2::new(0.0, -0.05))
                                .with_uniform_scale(1.04)
                                .with_easing(EasingToken::FastOutSlowIn),
                        )
                        .with_keyframe(RigKeyframe::at(1.0)),
                ),
        )
        .with_layer(
            CustomIconRigLayer::from_path(core_path)
                .with_color(IconLayerColor::Accent)
                .with_motion(
                    RigLayerMotion::new()
                        .with_waveform(RigWaveform::Spring)
                        .with_keyframe(RigKeyframe::at(0.0).with_easing(EasingToken::FastOutSlowIn))
                        .with_keyframe(
                            RigKeyframe::at(0.30)
                                .with_rotation_deg(18.0)
                                .with_uniform_scale(1.08)
                                .with_easing(EasingToken::FastOutSlowIn),
                        )
                        .with_keyframe(
                            RigKeyframe::at(0.70)
                                .with_rotation_deg(-12.0)
                                .with_uniform_scale(0.96)
                                .with_easing(EasingToken::FastOutSlowIn),
                        )
                        .with_keyframe(RigKeyframe::at(1.0)),
                ),
        )
        .with_layer(
            CustomIconRigLayer::from_path(halo_path)
                .with_color(IconLayerColor::AccentSoft)
                .with_opacity(0.85)
                .with_motion(
                    RigLayerMotion::new()
                        .with_waveform(RigWaveform::Pulse)
                        .with_keyframe(
                            RigKeyframe::at(0.0)
                                .with_opacity_mul(1.0)
                                .with_easing(EasingToken::FastOutSlowIn),
                        )
                        .with_keyframe(
                            RigKeyframe::at(0.35)
                                .with_uniform_scale(1.08)
                                .with_opacity_mul(0.28)
                                .with_easing(EasingToken::FastOutSlowIn),
                        )
                        .with_keyframe(
                            RigKeyframe::at(0.72)
                                .with_uniform_scale(0.98)
                                .with_opacity_mul(0.85)
                                .with_easing(EasingToken::FastOutSlowIn),
                        )
                        .with_keyframe(RigKeyframe::at(1.0).with_opacity_mul(1.0)),
                ),
        )
}

fn draw_section_icon_motion(ctx: &mut DemoCtx<'_, '_>) {
    let pal = ctx.canvas.palette;
    let rect = ctx.rect;
    let st = ctx.state.demo.icon_motion.clone();
    let speed_idx = ctx.knob(0).round() as usize;
    let speed_label = ["1.0x", "0.25x", "0.05x"][speed_idx.min(2)];
    let reduced_motion = ctx.knob(1) > 0.5;
    let decorative_on = ctx.knob(2) > 0.5;
    let movement_on = ctx.knob(3) > 0.5;

    let mut y = rect.origin.y + 8.0;
    let x = rect.origin.x + 8.0;
    let w = (rect.size.x - 16.0).max(200.0);

    // -----------------------------------------------------------------------
    // 1. M0–M4 五级克制并排对照条（含实体图标与禁用态零动效对照）
    // -----------------------------------------------------------------------
    let p1 = Rect::new(x, y, w, 134.0);
    ctx.canvas
        .rect(p1, 8.0, pal.surface, pal.card_border, 1.0, 0.0);
    ctx.canvas.text(
        ctx.state.locale.pick(
            "1. M0-M4 Restraint Matrix (hover or click tiles — entity & disabled stay strictly M0)",
            "1. M0–M4 五级克制并排对照条（悬停或点击体验；实体图标与禁用态严格 M0 零动效）",
        ),
        Rect::new(
            p1.origin.x + 12.0,
            p1.origin.y + 8.0,
            p1.size.x - 24.0,
            18.0,
        ),
        12.0,
        pal.text,
        AlignX::Start,
        AlignY::Center,
    );

    let m_gap = 8.0;
    let m_w = ((p1.size.x - 24.0 - m_gap * 4.0) / 5.0).max(60.0);
    let m_y = p1.origin.y + 32.0;
    let m_h = 90.0;

    type TierTileSpec<'a> = (
        &'a str,
        &'a str,
        FluentIcon,
        u16,
        Option<IconMotionBinding>,
        bool,
    );
    let m_specs: [TierTileSpec<'_>; 5] = [
        (
            "M0 Silent",
            "Entity / Disabled (0dp)",
            FluentIcon::Folder,
            1,
            None,
            true,
        ),
        (
            "M1 Subtle",
            "Subtle Press (0ms, <=150ms)",
            FluentIcon::Close,
            2,
            Some(IconMotionBinding::new(
                0,
                IconMotionSlot::new(IconMotionTier::M1),
                SemanticIconMotion::SubtlePress.default_spec(),
            )),
            false,
        ),
        (
            "M2 Standard",
            "Expander 180deg (240ms)",
            FluentIcon::ChevronDown,
            PART_M2_EXPANDER,
            Some(
                IconMotionBinding::new(
                    0,
                    IconMotionSlot::new(IconMotionTier::M2),
                    SemanticIconMotion::ExpandRotate.default_spec(),
                )
                .with_spring_profile(SemanticIconMotion::ExpandRotate.spring_profile())
                .with_state_target(if st.expander_open { 1.0 } else { 0.0 }),
            ),
            false,
        ),
        (
            "M3 Semantic Rig",
            "Bell Rig (320ms, <=8%)",
            FluentIcon::Bell,
            4,
            Some(IconMotionBinding::new(
                0,
                IconMotionSlot::new(IconMotionTier::M3),
                SemanticIconMotion::SemanticRig.default_spec(),
            )),
            false,
        ),
        (
            "M4 Active Loop",
            "ActiveSpin 1.2s (no hover)",
            FluentIcon::Refresh,
            5,
            Some(
                IconMotionBinding::new(
                    0,
                    IconMotionSlot::new(IconMotionTier::M4),
                    SemanticIconMotion::ActiveSpin.default_spec(),
                )
                .with_state_target(1.0),
            ),
            false,
        ),
    ];

    for (idx, (title, sub, icon, part, binding, is_disabled_demo)) in m_specs.iter().enumerate() {
        let tile = Rect::new(
            p1.origin.x + 12.0 + idx as f32 * (m_w + m_gap),
            m_y,
            m_w,
            m_h,
        );
        let node = ctx.control(
            *part,
            tile,
            Role::Button,
            title,
            idx == 2 && st.expander_open,
        );
        let hovered = ctx.canvas.hovered(node);
        let bg = if hovered && !is_disabled_demo {
            pal.primary_soft
        } else {
            pal.card_bg
        };
        ctx.canvas.rect(tile, 4.0, bg, pal.card_border, 1.0, 0.0);

        let icon_r = Rect::new(
            tile.origin.x + (tile.size.x - 24.0) * 0.5,
            tile.origin.y + 12.0,
            24.0,
            24.0,
        );
        let source = if idx == 4 {
            IconSource::animated(AnimatedIconPreset::RefreshSpin, 0.0)
        } else {
            IconSource::fluent(*icon)
        };
        let opts = IconRenderOptions::new(if *is_disabled_demo {
            Token::TEXT_DISABLED
        } else if idx >= 3 {
            Token::ACCENT
        } else {
            Token::TEXT_PRIMARY
        })
        .with_size(22.0)
        .with_disabled(*is_disabled_demo)
        .with_reduced_motion(reduced_motion);

        if let Some(bind) = binding {
            ctx.canvas
                .icon_with_motion(node, icon_r, &source, opts, *bind);
            if st.damage_overlay && hovered {
                ctx.canvas.stroke(icon_r.inflate(2.0), 4.0, pal.danger, 1.5);
            }
        } else {
            ctx.canvas.icon(icon_r, &source, opts);
        }

        ctx.canvas.text(
            title,
            Rect::new(
                tile.origin.x + 6.0,
                tile.origin.y + 42.0,
                tile.size.x - 12.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Center,
            AlignY::Center,
        );
        ctx.canvas.text(
            sub,
            Rect::new(
                tile.origin.x + 4.0,
                tile.origin.y + 62.0,
                tile.size.x - 8.0,
                16.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    y += p1.size.y + 10.0;

    // -----------------------------------------------------------------------
    // 2. Tier A 预设族、强化排序与扩编 Tier B Rig、一等双色动效与 CustomIconRig 专题墙
    // -----------------------------------------------------------------------
    let p2 = Rect::new(x, y, w, 516.0);
    ctx.canvas
        .rect(p2, 8.0, pal.surface, pal.card_border, 1.0, 0.0);
    ctx.canvas.text(
        &format!(
            "{}  [Speed: {speed_label}]",
            ctx.state.locale.pick(
                "2. Tier A Profiles, Expanded Tier B Rigs, Duotone Motion & CustomIconRig",
                "2. Tier A 通用预设族、扩编 Tier B 多部件 Rig、一等双色动效与自定义 Rig 专题墙",
            )
        ),
        Rect::new(
            p2.origin.x + 12.0,
            p2.origin.y + 8.0,
            p2.size.x - 24.0,
            18.0,
        ),
        12.0,
        pal.text,
        AlignX::Start,
        AlignY::Center,
    );

    // Row 2A: Tier A 通用动作预设族（旋转/轻推/翻转/摇摆/弹性/脉冲）
    ctx.canvas.text(
        "Tier A Profiles (Spin / QuarterTurn / HalfTurn / Nudge / Flip / Wiggle / Bounce / PulseScale):",
        Rect::new(
            p2.origin.x + 12.0,
            p2.origin.y + 30.0,
            p2.size.x - 24.0,
            16.0,
        ),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let ta_profiles: [(&str, FluentIcon, IconMotionProfile); 9] = [
        (
            "Spin CW",
            FluentIcon::RotateCw,
            IconMotionProfile::Spin {
                direction: RotationDirection::Clockwise,
            },
        ),
        (
            "Spin CCW",
            FluentIcon::RotateCcw,
            IconMotionProfile::Spin {
                direction: RotationDirection::CounterClockwise,
            },
        ),
        (
            "Turn 90",
            FluentIcon::Redo,
            IconMotionProfile::QuarterTurn {
                direction: RotationDirection::Clockwise,
            },
        ),
        (
            "Turn 180",
            FluentIcon::Refresh,
            IconMotionProfile::HalfTurn {
                direction: RotationDirection::Clockwise,
            },
        ),
        (
            "Nudge ->",
            FluentIcon::ArrowRight,
            IconMotionProfile::Nudge {
                direction: NudgeDirection::Right,
            },
        ),
        (
            "Flip H",
            FluentIcon::FlipHorizontal,
            IconMotionProfile::Flip {
                axis: FlipAxis::Horizontal,
            },
        ),
        ("Wiggle", FluentIcon::Edit, IconMotionProfile::Wiggle),
        ("Bounce", FluentIcon::Play, IconMotionProfile::Bounce),
        ("Pulse", FluentIcon::Heart, IconMotionProfile::PulseScale),
    ];
    let ta_gap = 6.0;
    let ta_w = ((p2.size.x - 24.0 - ta_gap * 8.0) / 9.0).max(58.0);
    for (idx, (label, icon, profile)) in ta_profiles.iter().enumerate() {
        let cell = Rect::new(
            p2.origin.x + 12.0 + idx as f32 * (ta_w + ta_gap),
            p2.origin.y + 48.0,
            ta_w,
            60.0,
        );
        let node = ctx.control(
            PART_TIER_A_PROFILE_BASE + idx as u16,
            cell,
            Role::Button,
            label,
            false,
        );
        let hovered = ctx.canvas.hovered(node);
        ctx.canvas.rect(
            cell,
            4.0,
            if hovered {
                pal.primary_soft
            } else {
                pal.card_bg
            },
            pal.card_border,
            1.0,
            0.0,
        );
        let icon_r = Rect::new(
            cell.origin.x + (cell.size.x - 20.0) * 0.5,
            cell.origin.y + 8.0,
            20.0,
            20.0,
        );
        let binding = IconMotionBinding::new(
            0,
            IconMotionSlot::new(IconMotionTier::M3),
            profile.default_spec(),
        )
        .with_override(IconMotionOverride::Profile(*profile));
        ctx.canvas.icon_with_motion(
            node,
            icon_r,
            &IconSource::fluent(*icon),
            IconRenderOptions::new(if hovered {
                Token::ACCENT
            } else {
                Token::TEXT_PRIMARY
            })
            .with_size(18.0)
            .with_reduced_motion(reduced_motion),
            binding,
        );
        if st.damage_overlay && hovered {
            ctx.canvas.stroke(icon_r.inflate(2.0), 4.0, pal.danger, 1.5);
        }
        ctx.canvas.text(
            label,
            Rect::new(
                cell.origin.x + 2.0,
                cell.origin.y + 36.0,
                cell.size.x - 4.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Center,
            AlignY::Center,
        );
    }

    // Row 2B: 强化排序与扩编 Tier B 多部件刚体 Rig（2 行 × 9 项，0 重光栅化）
    ctx.canvas.text(
        "Tier B Expanded Multi-Part Rigs (Upgraded Sort + Filter/Sliders/Lock/Shield/Zoom/Volume/Sparkles/Transfer/Pin/Cut/Layers):",
        Rect::new(
            p2.origin.x + 12.0,
            p2.origin.y + 116.0,
            p2.size.x - 24.0,
            16.0,
        ),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let sort_icon = match st.sort_dir {
        1 => FluentIcon::SortAsc,
        2 => FluentIcon::SortDesc,
        _ => FluentIcon::Sort,
    };
    let tb_icons: [(&str, FluentIcon, u16, bool); 18] = [
        ("Sort", sort_icon, PART_BENCH_SORT, true),
        ("Bell", FluentIcon::Bell, PART_TIER_B_BASE, false),
        ("Delete", FluentIcon::Delete, PART_TIER_B_BASE + 1, false),
        ("Search", FluentIcon::Search, PART_TIER_B_BASE + 2, false),
        (
            "Settings",
            FluentIcon::Settings,
            PART_TIER_B_BASE + 3,
            false,
        ),
        ("Filter", FluentIcon::Filter, PART_TIER_B_EXTRA_BASE, false),
        (
            "Sliders",
            FluentIcon::Sliders,
            PART_TIER_B_EXTRA_BASE + 1,
            false,
        ),
        ("Lock", FluentIcon::Lock, PART_TIER_B_EXTRA_BASE + 2, false),
        (
            "Unlock",
            FluentIcon::Unlock,
            PART_TIER_B_EXTRA_BASE + 3,
            false,
        ),
        (
            "Shield",
            FluentIcon::Shield,
            PART_TIER_B_EXTRA_BASE + 4,
            false,
        ),
        (
            "Fullscr",
            FluentIcon::Fullscreen,
            PART_TIER_B_EXTRA_BASE + 5,
            false,
        ),
        (
            "ZoomIn",
            FluentIcon::ZoomIn,
            PART_TIER_B_EXTRA_BASE + 6,
            false,
        ),
        (
            "Volume",
            FluentIcon::Volume,
            PART_TIER_B_EXTRA_BASE + 7,
            false,
        ),
        (
            "Sparkles",
            FluentIcon::Sparkles,
            PART_TIER_B_EXTRA_BASE + 8,
            false,
        ),
        (
            "Download",
            FluentIcon::Download,
            PART_TIER_B_EXTRA_BASE + 9,
            false,
        ),
        ("Pin", FluentIcon::Pin, PART_TIER_B_EXTRA_BASE + 10, false),
        ("Cut", FluentIcon::Cut, PART_TIER_B_EXTRA_BASE + 11, false),
        (
            "Layers",
            FluentIcon::Layers,
            PART_TIER_B_EXTRA_BASE + 12,
            false,
        ),
    ];
    let tb_cols = 9usize;
    let tb_gap = 6.0;
    let tb_w = ((p2.size.x - 24.0 - tb_gap * (tb_cols as f32 - 1.0)) / tb_cols as f32).max(58.0);
    for (idx, (label, icon, part, is_sort)) in tb_icons.iter().enumerate() {
        let col = idx % tb_cols;
        let row = idx / tb_cols;
        let cell = Rect::new(
            p2.origin.x + 12.0 + col as f32 * (tb_w + tb_gap),
            p2.origin.y + 136.0 + row as f32 * 66.0,
            tb_w,
            60.0,
        );
        let node = ctx.control(
            *part,
            cell,
            Role::Button,
            label,
            *is_sort && st.sort_dir != 0,
        );
        let hovered = ctx.canvas.hovered(node);
        ctx.canvas.rect(
            cell,
            4.0,
            if hovered {
                pal.primary_soft
            } else {
                pal.card_bg
            },
            pal.card_border,
            1.0,
            0.0,
        );
        let icon_r = Rect::new(
            cell.origin.x + (cell.size.x - 20.0) * 0.5,
            cell.origin.y + 8.0,
            20.0,
            20.0,
        );
        let binding = if *is_sort {
            IconMotionBinding::new(
                0,
                IconMotionSlot::new(IconMotionTier::M3),
                SemanticIconMotion::SortArrows.default_spec(),
            )
            .with_state_target(match st.sort_dir {
                1 => 0.0,
                2 => 1.0,
                _ => 0.5,
            })
        } else {
            IconMotionBinding::new(
                0,
                IconMotionSlot::new(IconMotionTier::M3),
                SemanticIconMotion::SemanticRig.default_spec(),
            )
        };
        ctx.canvas.icon_with_motion(
            node,
            icon_r,
            &IconSource::fluent(*icon),
            IconRenderOptions::new(if *is_sort && st.sort_dir != 0 {
                Token::ACCENT
            } else {
                Token::TEXT_PRIMARY
            })
            .with_size(18.0)
            .with_reduced_motion(reduced_motion),
            binding,
        );
        if st.damage_overlay && hovered {
            ctx.canvas.stroke(icon_r.inflate(2.0), 4.0, pal.danger, 1.5);
        }
        let sub_text = if *is_sort {
            match st.sort_dir {
                1 => "Sort: Asc",
                2 => "Sort: Desc",
                _ => "Sort (clk)",
            }
        } else {
            *label
        };
        ctx.canvas.text(
            sub_text,
            Rect::new(
                cell.origin.x + 2.0,
                cell.origin.y + 36.0,
                cell.size.x - 4.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Center,
            AlignY::Center,
        );
    }

    // Row 2C: 一等 DuotonePreset 双色动效 + CustomIconRig 链式 Builder 样例（多段关键帧 + opacity_mul）
    ctx.canvas.text(
        "First-Class DuotonePreset Motion (IconSource::Duotone) & CustomIconRig Builder (Keyframes + opacity_mul):",
        Rect::new(
            p2.origin.x + 12.0,
            p2.origin.y + 272.0,
            p2.size.x - 24.0,
            16.0,
        ),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let duo_y = p2.origin.y + 292.0;
    let duo_h = 90.0;
    let duo_area_w = (p2.size.x - 24.0 - 12.0) * 0.64;
    let custom_x = p2.origin.x + 12.0 + duo_area_w + 12.0;
    let custom_w = (p2.size.x - 24.0 - duo_area_w - 12.0).max(160.0);

    let duo_items: [(&str, DuotonePreset); 6] = [
        ("Sort", DuotonePreset::Sort),
        ("Filter", DuotonePreset::Filter),
        ("Sliders", DuotonePreset::Properties),
        ("Fullscr", DuotonePreset::Fullscreen),
        ("ZoomIn", DuotonePreset::ZoomIn),
        ("Refresh", DuotonePreset::Refresh),
    ];
    let duo_gap = 6.0;
    let duo_cell_w = ((duo_area_w - duo_gap * 5.0) / 6.0).max(58.0);
    for (idx, (label, preset)) in duo_items.iter().enumerate() {
        let cell = Rect::new(
            p2.origin.x + 12.0 + idx as f32 * (duo_cell_w + duo_gap),
            duo_y,
            duo_cell_w,
            duo_h,
        );
        let node = ctx.control(
            PART_DUOTONE_MOTION_BASE + idx as u16,
            cell,
            Role::Button,
            label,
            false,
        );
        let hovered = ctx.canvas.hovered(node);
        ctx.canvas.rect(
            cell,
            4.0,
            if hovered {
                pal.primary_soft
            } else {
                pal.card_bg
            },
            pal.card_border,
            1.0,
            0.0,
        );
        let icon_r = Rect::new(
            cell.origin.x + (cell.size.x - 24.0) * 0.5,
            cell.origin.y + 14.0,
            24.0,
            24.0,
        );
        let duotone_src = IconSource::Duotone(*preset);
        let binding = icon_motion_action(
            0,
            &duotone_src,
            None,
            EnterDelayToken::Micro,
            false,
            false,
            IconMotionOverride::Default,
        );
        ctx.canvas.icon_with_motion(
            node,
            icon_r,
            &duotone_src,
            IconRenderOptions::new(Token::ICON_PRIMARY)
                .with_accent(Token::ICON_ACCENT)
                .with_size(22.0)
                .with_reduced_motion(reduced_motion),
            binding,
        );
        if st.damage_overlay && hovered {
            ctx.canvas.stroke(icon_r.inflate(2.0), 4.0, pal.danger, 1.5);
        }
        ctx.canvas.text(
            label,
            Rect::new(
                cell.origin.x + 2.0,
                cell.origin.y + 46.0,
                cell.size.x - 4.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Center,
            AlignY::Center,
        );
        ctx.canvas.text(
            "Duotone",
            Rect::new(
                cell.origin.x + 2.0,
                cell.origin.y + 66.0,
                cell.size.x - 4.0,
                14.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    // Featured CustomIconRig card (chained Builder + multi-segment keyframes + opacity_mul)
    {
        let card = Rect::new(custom_x, duo_y, custom_w, duo_h);
        let node = ctx.control(
            PART_CUSTOM_RIG,
            card,
            Role::Button,
            "CustomIconRig Beacon",
            false,
        );
        let hovered = ctx.canvas.hovered(node);
        ctx.canvas.rect(
            card,
            4.0,
            if hovered {
                pal.primary_soft
            } else {
                pal.card_bg
            },
            pal.card_border,
            1.0,
            0.0,
        );
        let icon_r = Rect::new(card.origin.x + 14.0, card.origin.y + 27.0, 36.0, 36.0);
        let custom_src = IconSource::Rig(Arc::new(custom_showcase_beacon_rig()));
        let binding = icon_motion_action(
            0,
            &custom_src,
            None,
            EnterDelayToken::Micro,
            false,
            false,
            IconMotionOverride::Default,
        );
        ctx.canvas.icon_with_motion(
            node,
            icon_r,
            &custom_src,
            IconRenderOptions::new(Token::ICON_PRIMARY)
                .with_accent(Token::ICON_ACCENT)
                .with_size(32.0)
                .with_reduced_motion(reduced_motion),
            binding,
        );
        if st.damage_overlay && hovered {
            ctx.canvas.stroke(icon_r.inflate(2.0), 4.0, pal.danger, 1.5);
        }
        ctx.canvas.text(
            "CustomIconRig (Builder)",
            Rect::new(
                card.origin.x + 58.0,
                card.origin.y + 14.0,
                (card.size.x - 66.0).max(80.0),
                18.0,
            ),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            "3 layers · 4 keyframes · 400ms Expressive",
            Rect::new(
                card.origin.x + 58.0,
                card.origin.y + 38.0,
                (card.size.x - 66.0).max(80.0),
                16.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            "Hover: 0 GLSL · 0 re-raster · M3 clamp",
            Rect::new(
                card.origin.x + 58.0,
                card.origin.y + 58.0,
                (card.size.x - 66.0).max(80.0),
                16.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
    }

    // Row 2D: Tier C (3 Analytic Vector Rigs: PasswordBox Eye, Copy->Check, Rating Star) + Tier A Fallback
    ctx.canvas.text(
        "Tier C (3 Analytic Vector Morphs · Stable Shape) & Tier A (Whole-Icon Affine Fallback):",
        Rect::new(
            p2.origin.x + 12.0,
            p2.origin.y + 392.0,
            p2.size.x - 24.0,
            16.0,
        ),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    let tc_w = ((p2.size.x - 24.0 - 24.0) / 4.0).max(90.0);
    let tc_y = p2.origin.y + 412.0;
    let tc_h = 90.0;

    // 2B-1: PasswordBox Eye/EyeOff benchmark
    {
        let card = Rect::new(p2.origin.x + 12.0, tc_y, tc_w, tc_h);
        ctx.canvas
            .rect(card, 4.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        ctx.canvas.text(
            "PasswordBox (Tier C)",
            Rect::new(
                card.origin.x + 8.0,
                card.origin.y + 6.0,
                card.size.x - 16.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        let box_r = Rect::new(
            card.origin.x + 8.0,
            card.origin.y + 28.0,
            card.size.x - 16.0,
            32.0,
        );
        ctx.canvas
            .rect(box_r, 4.0, pal.surface, pal.card_border, 1.0, 0.0);
        ctx.canvas.text(
            if st.password_revealed {
                "Unbound!26"
            } else {
                "••••••••••"
            },
            Rect::new(
                box_r.origin.x + 8.0,
                box_r.origin.y,
                box_r.size.x - 38.0,
                box_r.size.y,
            ),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        let eye_btn = Rect::new(box_r.max().x - 28.0, box_r.origin.y + 3.0, 26.0, 26.0);
        let eye_node = ctx.control(
            PART_BENCH_PASSWORD_EYE,
            eye_btn,
            Role::Button,
            "Toggle Password Reveal",
            st.password_revealed,
        );
        let eye_hovered = ctx.canvas.hovered(eye_node);
        if eye_hovered {
            ctx.canvas
                .rect(eye_btn, 4.0, pal.primary_soft, pal.border, 0.0, 0.0);
        }
        let eye_icon_r = Rect::new(eye_btn.origin.x + 3.0, eye_btn.origin.y + 3.0, 20.0, 20.0);
        let eye_binding = IconMotionBinding::new(
            0,
            IconMotionSlot::new(IconMotionTier::M3),
            SemanticIconMotion::EyeBlink.default_spec(),
        )
        .with_state_target(if st.password_revealed { 1.0 } else { 0.0 });
        ctx.canvas.icon_with_motion(
            eye_node,
            eye_icon_r,
            &IconSource::fluent(if st.password_revealed {
                FluentIcon::EyeOff
            } else {
                FluentIcon::Eye
            }),
            IconRenderOptions::new(Token::TEXT_PRIMARY)
                .with_size(18.0)
                .with_reduced_motion(reduced_motion),
            eye_binding,
        );
        if st.damage_overlay && eye_hovered {
            ctx.canvas
                .stroke(eye_icon_r.inflate(2.0), 4.0, pal.danger, 1.5);
        }
        ctx.canvas.text(
            "Hover eye: blink · Click: slash",
            Rect::new(
                card.origin.x + 8.0,
                card.origin.y + 66.0,
                card.size.x - 16.0,
                16.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
    }

    // 2B-2: CopyButton Copy -> Check benchmark
    {
        let card = Rect::new(p2.origin.x + 12.0 + (tc_w + 8.0), tc_y, tc_w, tc_h);
        let node = ctx.control(
            PART_BENCH_COPY,
            card,
            Role::Button,
            "CopyButton Benchmark",
            st.copied,
        );
        let hovered = ctx.canvas.hovered(node);
        ctx.canvas.rect(
            card,
            4.0,
            if hovered {
                pal.primary_soft
            } else {
                pal.card_bg
            },
            pal.card_border,
            1.0,
            0.0,
        );
        ctx.canvas.text(
            "Copy -> Check (Tier C)",
            Rect::new(
                card.origin.x + 8.0,
                card.origin.y + 6.0,
                card.size.x - 16.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        let icon_r = Rect::new(
            card.origin.x + (card.size.x - 24.0) * 0.5,
            card.origin.y + 30.0,
            24.0,
            24.0,
        );
        let copy_binding = IconMotionBinding::new(
            0,
            IconMotionSlot::new(IconMotionTier::M3),
            SemanticIconMotion::CopyCheck.default_spec(),
        )
        .with_state_target(if st.copied { 1.0 } else { 0.0 });
        ctx.canvas.icon_with_motion(
            node,
            icon_r,
            &IconSource::fluent(if st.copied {
                FluentIcon::Check
            } else {
                FluentIcon::Copy
            }),
            IconRenderOptions::new(if st.copied {
                Token::SUCCESS
            } else {
                Token::TEXT_PRIMARY
            })
            .with_size(20.0)
            .with_reduced_motion(reduced_motion),
            copy_binding,
        );
        ctx.canvas.text(
            if st.copied {
                "Copied! (click reset)"
            } else {
                "Click to morph Check"
            },
            Rect::new(
                card.origin.x + 6.0,
                card.origin.y + 64.0,
                card.size.x - 12.0,
                16.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    // 2B-3: Rating Star benchmark
    {
        let card = Rect::new(p2.origin.x + 12.0 + 2.0 * (tc_w + 8.0), tc_y, tc_w, tc_h);
        ctx.canvas
            .rect(card, 4.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        ctx.canvas.text(
            &format!("Rating Star ({}/5 · Tier C)", st.rating_stars),
            Rect::new(
                card.origin.x + 8.0,
                card.origin.y + 6.0,
                card.size.x - 16.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        let star_gap = 4.0;
        let star_sz = 22.0;
        let total_star_w = 5.0 * star_sz + 4.0 * star_gap;
        let sx0 = card.origin.x + (card.size.x - total_star_w) * 0.5;
        for s_idx in 0..5_u16 {
            let sr = Rect::new(
                sx0 + s_idx as f32 * (star_sz + star_gap),
                card.origin.y + 32.0,
                star_sz,
                star_sz,
            );
            let filled = (s_idx as u8) < st.rating_stars;
            let snode = ctx.control(
                PART_BENCH_STAR_BASE + s_idx,
                sr,
                Role::Button,
                "Rating Star",
                filled,
            );
            let bind = IconMotionBinding::new(
                s_idx,
                IconMotionSlot::new(IconMotionTier::M3),
                SemanticIconMotion::SemanticRig.default_spec(),
            );
            ctx.canvas.icon_with_motion(
                snode,
                sr,
                &IconSource::Fluent {
                    icon: FluentIcon::Star,
                    variant: if filled {
                        IconVariant::Filled
                    } else {
                        IconVariant::Regular
                    },
                },
                IconRenderOptions::new(if filled {
                    Token::WARNING
                } else {
                    Token::TEXT_SECONDARY
                })
                .with_size(18.0)
                .with_reduced_motion(reduced_motion),
                bind,
            );
        }
        ctx.canvas.text(
            "Elastic pop <= 8% overshoot",
            Rect::new(
                card.origin.x + 6.0,
                card.origin.y + 64.0,
                card.size.x - 12.0,
                16.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    // 2B-4: Tier A automatic fallback
    {
        let card = Rect::new(p2.origin.x + 12.0 + 3.0 * (tc_w + 8.0), tc_y, tc_w, tc_h);
        ctx.canvas
            .rect(card, 4.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        ctx.canvas.text(
            "Tier A Fallback (M2)",
            Rect::new(
                card.origin.x + 8.0,
                card.origin.y + 6.0,
                card.size.x - 16.0,
                16.0,
            ),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        for (i, (ico, lbl)) in [(FluentIcon::Pin, "Pin"), (FluentIcon::Refresh, "Refresh")]
            .iter()
            .enumerate()
        {
            let half_w = (card.size.x - 24.0) * 0.5;
            let btn = Rect::new(
                card.origin.x + 8.0 + i as f32 * (half_w + 8.0),
                card.origin.y + 28.0,
                half_w,
                34.0,
            );
            let node = ctx.control(PART_TIER_A_BASE + i as u16, btn, Role::Button, lbl, false);
            let hov = ctx.canvas.hovered(node);
            ctx.canvas.rect(
                btn,
                4.0,
                if hov { pal.primary_soft } else { pal.surface },
                pal.card_border,
                1.0,
                0.0,
            );
            let ir = Rect::new(
                btn.origin.x + (btn.size.x - 20.0) * 0.5,
                btn.origin.y + 7.0,
                20.0,
                20.0,
            );
            ctx.canvas.icon_with_motion(
                node,
                ir,
                &IconSource::fluent(*ico),
                IconRenderOptions::new(Token::TEXT_PRIMARY)
                    .with_size(18.0)
                    .with_reduced_motion(reduced_motion),
                IconMotionBinding::new(
                    0,
                    IconMotionSlot::new(IconMotionTier::M2),
                    SemanticIconMotion::ButtonLift.default_spec(),
                ),
            );
        }
        ctx.canvas.text(
            "Auto whole-icon GpuTransform",
            Rect::new(
                card.origin.x + 6.0,
                card.origin.y + 66.0,
                card.size.x - 12.0,
                16.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
    }

    y += p2.size.y + 10.0;

    // -----------------------------------------------------------------------
    // 3. 高密度 50 行虚拟列表/表格防扫过压测区（M0 前置 + M1 行尾 + M3 列头 + 并发 <= 4）
    // -----------------------------------------------------------------------
    let p3 = Rect::new(x, y, w, 396.0);
    ctx.canvas
        .rect(p3, 8.0, pal.surface, pal.card_border, 1.0, 0.0);
    ctx.canvas.text(
        ctx.state.locale.pick(
            "3. 50-Row Virtual Table Anti-Sweep Stress Test (Leading M0 + Trailing M1 40ms + Header M3)",
            "3. 高密度 50 行虚拟表格防扫过压测区（行前置 M0 + 行尾 M1 40ms 防抖 + 列头 M3 排序）",
        ),
        Rect::new(p3.origin.x + 12.0, p3.origin.y + 8.0, p3.size.x - 240.0, 18.0),
        12.0,
        pal.text,
        AlignX::Start,
        AlignY::Center,
    );

    // Live concurrency telemetry badge (verifying <= MAX_CONCURRENT_HOVER_ICONS)
    let badge_ok = st.active_hover_count <= MAX_CONCURRENT_HOVER_ICONS;
    let badge_r = Rect::new(p3.max().x - 230.0, p3.origin.y + 6.0, 218.0, 22.0);
    ctx.canvas.rect(
        badge_r,
        4.0,
        if badge_ok {
            pal.primary_soft
        } else {
            pal.danger
        },
        pal.card_border,
        1.0,
        0.0,
    );
    ctx.canvas.text(
        &format!(
            "Active Hover: {} / {} (Cap <= {})",
            st.active_hover_count, MAX_CONCURRENT_HOVER_ICONS, MAX_CONCURRENT_HOVER_ICONS
        ),
        badge_r,
        12.0,
        pal.text,
        AlignX::Center,
        AlignY::Center,
    );

    // Sortable Column Header Bar (M3 Sort dual arrows)
    let hdr_r = Rect::new(
        p3.origin.x + 12.0,
        p3.origin.y + 34.0,
        p3.size.x - 24.0,
        28.0,
    );
    ctx.canvas
        .rect(hdr_r, 4.0, pal.card_bg, pal.card_border, 1.0, 0.0);
    let cols = [
        ("Name (M3 Sort)", 0.48_f32),
        ("Category", 0.24),
        ("Updated", 0.16),
    ];
    let mut cx = hdr_r.origin.x;
    for (col_idx, (col_name, frac)) in cols.iter().enumerate() {
        let cw = hdr_r.size.x * *frac;
        let cr = Rect::new(cx, hdr_r.origin.y, cw, hdr_r.size.y);
        let is_sorted = st.sort_col == col_idx && st.sort_dir != 0;
        let cnode = ctx.control(
            PART_TABLE_SORT_BASE + col_idx as u16,
            cr,
            Role::Button,
            col_name,
            is_sorted,
        );
        let chov = ctx.canvas.hovered(cnode);
        if chov {
            ctx.canvas
                .rect(cr, 4.0, pal.primary_soft, pal.border, 0.0, 0.0);
        }
        ctx.canvas.text(
            col_name,
            Rect::new(cr.origin.x + 8.0, cr.origin.y, cr.size.x - 32.0, cr.size.y),
            12.0,
            if is_sorted { pal.primary } else { pal.text },
            AlignX::Start,
            AlignY::Center,
        );
        let sort_icon_r = Rect::new(cr.max().x - 22.0, cr.origin.y + 5.0, 18.0, 18.0);
        let sort_binding = IconMotionBinding::new(
            col_idx as u16,
            IconMotionSlot::new(IconMotionTier::M3),
            SemanticIconMotion::SortArrows.default_spec(),
        )
        .with_state_target(if is_sorted && st.sort_dir == 2 {
            1.0
        } else {
            0.0
        });
        ctx.canvas.icon_with_motion(
            cnode,
            sort_icon_r,
            &IconSource::fluent(FluentIcon::Sort),
            IconRenderOptions::new(if is_sorted {
                Token::ACCENT
            } else {
                Token::TEXT_SECONDARY
            })
            .with_size(16.0)
            .with_opacity(if is_sorted || chov { 1.0 } else { 0.35 })
            .with_reduced_motion(reduced_motion),
            sort_binding,
        );
        cx += cw;
    }
    ctx.canvas.text(
        "M1 Act",
        Rect::new(
            cx,
            hdr_r.origin.y,
            (hdr_r.max().x - cx).max(40.0),
            hdr_r.size.y,
        ),
        12.0,
        pal.text_muted,
        AlignX::Center,
        AlignY::Center,
    );

    // 50 Virtual Rows (10 visible at a time, offset 0..=40)
    let visible_rows = 10_usize;
    let total_rows = 50_usize;
    let offset = st.table_offset.min(total_rows - visible_rows);
    let row_h = 28.0;
    let file_icons = [
        FluentIcon::Folder,
        FluentIcon::FileCode,
        FluentIcon::FileText,
        FluentIcon::Documents,
        FluentIcon::Image,
    ];
    let categories = ["Workspace", "Rust Source", "ADR Doc", "Shader", "Asset"];

    for vis in 0..visible_rows {
        let row_idx = offset + vis;
        let rr = Rect::new(
            p3.origin.x + 12.0,
            hdr_r.max().y + 4.0 + vis as f32 * row_h,
            p3.size.x - 24.0,
            row_h - 2.0,
        );
        ctx.canvas.rect(
            rr,
            4.0,
            if vis % 2 == 0 {
                pal.card_bg
            } else {
                pal.surface
            },
            pal.border,
            0.0,
            0.0,
        );
        // Leading entity icon: M0 HARD-LOCKED (no motion binding!)
        let lead_r = Rect::new(rr.origin.x + 8.0, rr.origin.y + 4.0, 18.0, 18.0);
        ctx.canvas.icon(
            lead_r,
            &IconSource::fluent(file_icons[row_idx % file_icons.len()]),
            IconRenderOptions::new(Token::TEXT_SECONDARY).with_size(16.0),
        );
        ctx.canvas.text(
            &format!("row_{:02}_asset_item.rs  [M0 leading]", row_idx + 1),
            Rect::new(rr.origin.x + 32.0, rr.origin.y, rr.size.x * 0.44, rr.size.y),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            categories[row_idx % categories.len()],
            Rect::new(
                rr.origin.x + rr.size.x * 0.48,
                rr.origin.y,
                rr.size.x * 0.22,
                rr.size.y,
            ),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            &format!("{:02}:15", (row_idx % 24)),
            Rect::new(
                rr.origin.x + rr.size.x * 0.72,
                rr.origin.y,
                rr.size.x * 0.14,
                rr.size.y,
            ),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );

        // Trailing action button: M1 HARD-CAPPED + EnterDelayToken::Intent (40ms)
        let act_r = Rect::new(rr.max().x - 32.0, rr.origin.y + 2.0, 24.0, 22.0);
        let act_node = ctx.control(
            PART_TABLE_ROW_ACTION_BASE + row_idx as u16,
            act_r,
            Role::Button,
            "Row Action M1",
            false,
        );
        let act_hov = ctx.canvas.hovered(act_node);
        if act_hov {
            ctx.canvas
                .rect(act_r, 4.0, pal.primary_soft, pal.border, 0.0, 0.0);
        }
        let act_icon_r = Rect::new(act_r.origin.x + 4.0, act_r.origin.y + 3.0, 16.0, 16.0);
        let m1_binding = IconMotionBinding::new(
            0,
            IconMotionSlot::new(IconMotionTier::M1),
            SemanticIconMotion::SubtlePress.default_spec(),
        );
        ctx.canvas.icon_with_motion(
            act_node,
            act_icon_r,
            &IconSource::fluent(FluentIcon::Pin),
            IconRenderOptions::new(if act_hov {
                Token::ACCENT
            } else {
                Token::TEXT_SECONDARY
            })
            .with_size(14.0)
            .with_reduced_motion(reduced_motion),
            m1_binding,
        );
        if st.damage_overlay && act_hov {
            ctx.canvas
                .stroke(act_icon_r.inflate(2.0), 3.0, pal.danger, 1.5);
        }
    }

    // Window pagination footer for the 50 virtual rows
    let foot_y = p3.max().y - 34.0;
    ctx.canvas.text(
        &format!(
            "Showing rows {}-{} of 50 (M0 leading icons never animate; sweep M1 trailing buttons vertically to verify <= 4 LRU cap)",
            offset + 1,
            offset + visible_rows
        ),
        Rect::new(p3.origin.x + 12.0, foot_y, p3.size.x - 190.0, 26.0),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(PART_TABLE_PREV),
        Rect::new(p3.max().x - 168.0, foot_y, 74.0, 26.0),
        "Prev 10",
        ButtonVariant::Secondary,
        offset > 0,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(PART_TABLE_NEXT),
        Rect::new(p3.max().x - 86.0, foot_y, 74.0, 26.0),
        "Next 10",
        ButtonVariant::Secondary,
        offset + visible_rows < total_rows,
    );

    y += p3.size.y + 10.0;

    // -----------------------------------------------------------------------
    // 4. reduced_motion & Decorative / Movement 分类开关即时切换条
    // -----------------------------------------------------------------------
    let p4 = Rect::new(x, y, w, 108.0);
    ctx.canvas
        .rect(p4, 8.0, pal.surface, pal.card_border, 1.0, 0.0);
    ctx.canvas.text(
        ctx.state.locale.pick(
            "4. Accessibility & MotionPolicy Live Switches (synced with card knobs & ADR-0123)",
            "4. 无障碍 reduced_motion 与 Decorative / Movement 分类开关即时切换条",
        ),
        Rect::new(
            p4.origin.x + 12.0,
            p4.origin.y + 8.0,
            p4.size.x - 24.0,
            18.0,
        ),
        12.0,
        pal.text,
        AlignX::Start,
        AlignY::Center,
    );

    let strip_y = p4.origin.y + 34.0;
    let mut bx = p4.origin.x + 12.0;
    for (i, sp_lbl) in ["1.0x", "0.25x", "0.05x"].iter().enumerate() {
        let br = Rect::new(bx, strip_y, 64.0, 28.0);
        widgets::button(
            ctx.canvas,
            ctx.part(PART_POLICY_SPEED_BASE + i as u16),
            br,
            sp_lbl,
            if speed_idx == i {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Subtle
            },
            true,
        );
        bx += 70.0;
    }
    bx += 8.0;
    widgets::button(
        ctx.canvas,
        ctx.part(PART_POLICY_REDUCED),
        Rect::new(bx, strip_y, 146.0, 28.0),
        if reduced_motion {
            "Reduced Motion: ON"
        } else {
            "Reduced Motion: OFF"
        },
        if reduced_motion {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Subtle
        },
        true,
    );
    bx += 154.0;
    widgets::button(
        ctx.canvas,
        ctx.part(PART_POLICY_DECORATIVE),
        Rect::new(bx, strip_y, 134.0, 28.0),
        if decorative_on {
            "Decorative: ON"
        } else {
            "Decorative: OFF"
        },
        if decorative_on {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Subtle
        },
        true,
    );
    bx += 142.0;
    widgets::button(
        ctx.canvas,
        ctx.part(PART_POLICY_MOVEMENT),
        Rect::new(bx, strip_y, 130.0, 28.0),
        if movement_on {
            "Movement: ON"
        } else {
            "Movement: OFF"
        },
        if movement_on {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Subtle
        },
        true,
    );

    let policy_summary = if reduced_motion {
        "Effective: Reduced Motion ON — all hover OneShot/Dwell silent, StateMorph snaps immediately to final state."
    } else if !decorative_on && !movement_on {
        "Effective: Both Decorative & Movement OFF — all icon micro-interactions snap to 0-FPS static state."
    } else if !decorative_on {
        "Effective: Decorative OFF (hover silent), Movement ON (Expand/Sort/Copy StateMorph active)."
    } else if !movement_on {
        "Effective: Decorative ON (hover micro-motion active), Movement OFF (StateMorph snaps immediately)."
    } else {
        "Effective: Full ADR-0134 motion active (Decorative hover + Movement StateMorph) at selected playback speed."
    };
    ctx.canvas.text(
        policy_summary,
        Rect::new(
            p4.origin.x + 12.0,
            p4.origin.y + 72.0,
            p4.size.x - 24.0,
            22.0,
        ),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    y += p4.size.y + 10.0;

    // -----------------------------------------------------------------------
    // 5. F12 GPU Damage 脏区可视化开关与 0-FPS 休眠核验
    // -----------------------------------------------------------------------
    let p5 = Rect::new(x, y, w, 108.0);
    ctx.canvas
        .rect(p5, 8.0, pal.surface, pal.card_border, 1.0, 0.0);
    ctx.canvas.text(
        ctx.state.locale.pick(
            "5. F12 GPU Damage Overlay & 0-FPS Sleep Verification",
            "5. F12 GPU Damage 脏区可视化开关与 0-FPS 休眠核验",
        ),
        Rect::new(
            p5.origin.x + 12.0,
            p5.origin.y + 8.0,
            p5.size.x - 24.0,
            18.0,
        ),
        12.0,
        pal.text,
        AlignX::Start,
        AlignY::Center,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(PART_DAMAGE_TOGGLE),
        Rect::new(p5.origin.x + 12.0, p5.origin.y + 34.0, 260.0, 30.0),
        if st.damage_overlay {
            "F12 GPU Damage Overlay: ON (click toggle)"
        } else {
            "Enable F12 GPU Damage Overlay"
        },
        if st.damage_overlay {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Subtle
        },
        true,
    );
    let sleep_status = if st.has_continuous {
        format!(
            "Runtime: ANIMATING (local ~24x24px dual-transform damage) · Tracked slots: {}",
            st.tracked_slot_count
        )
    } else {
        format!(
            "Runtime: 0-FPS SLEEP (all settled slots at transform_idx == 0) · Tracked slots: {}",
            st.tracked_slot_count
        )
    };
    ctx.canvas.text(
        &sleep_status,
        Rect::new(
            p5.origin.x + 286.0,
            p5.origin.y + 34.0,
            (p5.size.x - 298.0).max(120.0),
            30.0,
        ),
        12.0,
        if st.has_continuous {
            pal.primary
        } else {
            pal.text
        },
        AlignX::Start,
        AlignY::Center,
    );
    ctx.canvas.text(
        "Press F12 (or click the button above) to open UI DevTools Frame / Damage view and verify ~24x24px local damage rects & 0-FPS convergence.",
        Rect::new(p5.origin.x + 12.0, p5.origin.y + 74.0, p5.size.x - 24.0, 22.0),
        12.0,
        pal.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;
    use crate::gallery::{Gallery, Labels, palette};
    use crate::pages::PageId;
    use crate::state::GalleryState;
    use unbound_gpu::PrimType;

    fn render_icons_section(
        section: u8,
        knobs: &[f32],
        host_high_contrast: bool,
    ) -> (Gallery, usize, usize) {
        let mut scene = Gallery::new();
        let mut labels = Labels::default();
        let pal = palette();
        let state = GalleryState::default();
        let mut canvas = Canvas::new(
            &mut scene,
            &mut labels,
            &pal,
            (960.0, 760.0),
            None,
            None,
            None,
            1.0,
            true,
        )
        .with_high_contrast(host_high_contrast);
        {
            let mut ctx = DemoCtx {
                canvas: &mut canvas,
                state: &state,
                page: PageId::Icons,
                card: section as usize,
                rect: Rect::new(0.0, 0.0, 920.0, 720.0),
                knobs,
            };
            draw_icons(&mut ctx, section);
        }
        let image_prims = scene
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .count();
        let glyph_prims = scene
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .count();
        (scene, image_prims, glyph_prims)
    }

    #[test]
    fn fluent_color_gallery_covers_all_44_and_high_contrast_falls_back() {
        assert_eq!(FluentColorIcon::ALL.len(), 44);
        let settings_count = FluentColorIcon::ALL
            .iter()
            .filter(|i| i.category() == FluentColorCategory::Settings)
            .count();
        let files_count = FluentColorIcon::ALL
            .iter()
            .filter(|i| i.category() == FluentColorCategory::FilesAndWorkspace)
            .count();
        assert_eq!(settings_count, 21);
        assert_eq!(files_count, 23);

        // 正常模式：44 项彩色图标均发射 RGBA8 Image 图元。
        let (_scene_normal, images_normal, _glyphs_normal) =
            render_icons_section(8, &[0.0, 2.0, 0.0, 0.0], false);
        assert_eq!(
            images_normal, 44,
            "all 44 FluentColorIcon items should emit RGBA8 Image primitives in normal mode"
        );

        // 展区旋钮开启高对比度：自动回退单色 R8 Glyph，RGBA8 Image 图元归零。
        let (_scene_hc_knob, images_hc_knob, glyphs_hc_knob) =
            render_icons_section(8, &[0.0, 2.0, 1.0, 0.0], false);
        assert_eq!(
            images_hc_knob, 0,
            "High Contrast toggle must suppress RGBA8 Image primitives"
        );
        assert!(
            glyphs_hc_knob >= 44,
            "High Contrast toggle must emit monochrome R8 Glyph fallbacks"
        );

        // 宿主 ThemeKind::HighContrast 透传同样生效。
        let (_scene_hc_host, images_hc_host, glyphs_hc_host) =
            render_icons_section(8, &[0.0, 2.0, 0.0, 0.0], true);
        assert_eq!(
            images_hc_host, 0,
            "host ThemeKind::HighContrast must propagate into IconEmitContext"
        );
        assert!(glyphs_hc_host >= 44);
    }

    #[test]
    fn duotone_catalog_covers_all_47_and_live_command_bar_controls() {
        assert_eq!(DuotonePreset::ALL.len(), 47);
        let (scene_normal, _images, glyphs_normal) =
            render_icons_section(9, &[0.0, 0.0, 0.0, 0.0], false);
        assert!(
            glyphs_normal >= 47 * 2,
            "all 47 dual-layer DuotonePreset items plus live AppBarButtons should emit R8 glyphs"
        );
        assert!(
            !scene_normal.primitives.is_empty(),
            "section 9 should emit live command bar and duotone grid primitives"
        );

        // 禁用态 + 高对比度组合可确定性渲染且不崩溃。
        let (_scene_hc_disabled, _images_hc, glyphs_hc_disabled) =
            render_icons_section(9, &[0.0, 0.0, 1.0, 1.0], false);
        assert!(glyphs_hc_disabled >= 47);
    }

    #[test]
    fn icon_motion_section_renders_all_five_panels_and_respects_policy_knobs() {
        let policy_slow = icon_motion_policy_from_knobs(&[2.0, 0.0, 1.0, 1.0]);
        assert!((policy_slow.clamped_speed_scale() - 0.05).abs() < 1e-6);
        assert!(!policy_slow.reduced_motion);

        let policy_reduced = icon_motion_policy_from_knobs(&[1.0, 1.0, 0.0, 1.0]);
        assert!(policy_reduced.reduced_motion);
        assert!(!policy_reduced.category(MotionCategory::Decorative).enabled);
        assert!(policy_reduced.category(MotionCategory::Movement).enabled);

        // 验证新契约：1.2s ActiveSpin、双通道弹簧 StateMorph 与非对称悬停/按压延迟。
        assert!(matches!(
            SemanticIconMotion::ActiveSpin.default_spec(),
            unbound_anim::IconMotionSpec::AmbientLoop {
                cycle_duration: unbound_anim::LoopCycleToken::Standard,
                ..
            }
        ));
        assert_eq!(
            SemanticIconMotion::ExpandRotate.spring_profile(),
            unbound_anim::IconSpringProfile::SpatialStandard
        );
        assert_eq!(
            SemanticIconMotion::SortArrows.spring_profile(),
            unbound_anim::IconSpringProfile::SpatialExpressive
        );
        assert!(matches!(
            SemanticIconMotion::ButtonLift.default_spec(),
            unbound_anim::IconMotionSpec::OneShot {
                duration: DurationToken::Gentle,
                enter_delay: EnterDelayToken::Micro,
                ..
            }
        ));
        assert!(matches!(
            SemanticIconMotion::SubtlePress.default_spec(),
            unbound_anim::IconMotionSpec::OneShot {
                duration: DurationToken::PopupSlide,
                enter_delay: EnterDelayToken::None,
                ..
            }
        ));

        // 验证自定义 CustomIconRig Builder 样例具备 3 层、400ms Expressive 时长建议、首尾归零恒等与动态 opacity_mul 调制。
        let beacon = custom_showcase_beacon_rig();
        assert_eq!(beacon.layers().len(), 3);
        assert_eq!(beacon.preferred_duration(), Some(DurationToken::Expressive));
        let at_start = beacon.evaluate(0.0);
        let at_mid = beacon.evaluate(0.35);
        let at_end = beacon.evaluate(1.0);
        assert!((at_start.layers[2].opacity - 0.85).abs() < 1e-4);
        assert!(
            at_mid.layers[2].opacity < 0.40,
            "dynamic opacity_mul keyframe at t=0.35 should attenuate halo opacity, got {}",
            at_mid.layers[2].opacity
        );
        assert!((at_end.layers[2].opacity - 0.85).abs() < 1e-4);

        let (scene, _images, glyphs) =
            render_icons_section(ICON_MOTION_SECTION as u8, &[0.0, 0.0, 1.0, 1.0], false);
        assert!(
            !scene.primitives.is_empty(),
            "Icon Motion showcase section must emit primitives for all 5 interactive panels"
        );
        assert!(
            glyphs >= 40,
            "Icon Motion showcase section should emit icons across M0-M4, Tier A profiles, expanded Tier B rigs, Duotone, CustomIconRig, and 50-row table (got {glyphs})"
        );
    }
}
