//! 多语言字体：文字系统覆盖、曲线锐度与双向文本（BiDi）沙盒。
//! lang-allow: multilingual script specimens; CJK/Arabic/Hebrew sample text is the data
//!
//! 排版页面证明同一套字号阶梯可共享缓存；本页面证明同一套*塑形*管线
//! 能够承载十二种书写系统，包括附标密集的文字（阿拉伯语 harakat、泰语声调符号、
//! 天城文 matras、越南语双变音符号）以及从右到左（RTL）的文字。
//!

use crate::demo_i18n::DemoLocaleExt as _;
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};

pub const FONTS_INFO: PageInfo = PageInfo {
    title: "Multilingual fonts",
    short: "Fonts & Scripts",
    description: "Twelve writing systems shaped by one pipeline: HarfBuzz mark offsets, BiDi levels and the system fallback chain are all live in this page.",
    crates: &["unbound-text", "cosmic-text", "rustybuzz"],
    keywords: "font multilingual script cjk arabic hebrew thai devanagari cyrillic greek rtl fallback shaping",
};

pub const FONTS_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Global script matrix",
        "Twelve writing systems rendered at one size. The badge on the right is not a guess: it is the family the shaped run actually hit, read back from the font database.",
        &["unbound-text", "unicode-bidi"],
        r#"let style = TextStyle { font_size: 15.0, weight: 400, ..Default::default() };
let families = labels.resolved_families("天地玄黄", &style);
canvas.text_styled("天地玄黄", row, &style, palette.text, AlignX::Start, AlignY::Center);"#,
        "A definition list of twelve scripts; each row exposes the resolved fallback families as its description.",
        &[
            KnobSpec::segmented(
                "Script group",
                &[
                    "All (12)",
                    "East Asian (CJK)",
                    "European & Cyrillic",
                    "Complex & RTL",
                ],
                0,
            ),
            KnobSpec::slider("Font size", 11.0, 26.0, 1.0, 15.0, "pt"),
            KnobSpec::segmented("Weight", &["Regular 400", "Medium 500", "Bold 700"], 0),
        ],
        DemoKind::ScriptMatrix,
    )
    .with_height(560.0),
    ExampleDef::new(
        "Curve & stem sharpness",
        "The glyph atlas is a pure transparent gutter around the raster, so a curve's antialiased edge keeps its gradient. This stage is the zoom test: O, G, C, Q, S and their CJK counterparts.",
        &["unbound-text", "swash"],
        r#"// The gutter is transparent; coverage is copied verbatim.
let padding = 2; // texels, never an extruded edge ramp"#,
        "A seven-step size waterfall over corner-sensitive characters, with a five-weight row underneath.",
        &[
            KnobSpec::segmented(
                "Specimen",
                &["O G C Q S 0 8 @", "永 国 回 曲 弯", "Mixed pangram"],
                0,
            ),
            KnobSpec::toggle("Italic slant", false),
            KnobSpec::slider("Tracking / Scale", 100.0, 300.0, 10.0, 100.0, "%"),
        ],
        DemoKind::CurveInspector,
    )
    .with_height(500.0),
    ExampleDef::new(
        "Live multilingual & BiDi sandbox",
        "One run, three sizes. Numbers inside Arabic text keep their own direction and the fallback chain is listed under the line.",
        &["unbound-text", "unicode-bidi"],
        r#"shape("نص حكيم 1234 abc", &style); // UBA resolves levels per run
let families = labels.resolved_families(text, &style);"#,
        "A three-size specimen of the selected preset; the custom preset is a live text input that accepts IME composition.",
        &[KnobSpec::segmented(
            "Preset",
            &[
                "CJK + Latin",
                "Arabic BiDi + numbers",
                "Math & symbols",
                "Custom input",
            ],
            0,
        )],
        DemoKind::BidiSandbox,
    )
    .with_height(330.0),
];

/// 文字系统矩阵中的一行预览。
struct Script {
    tag: &'static str,
    name: &'static str,
    sample: &'static str,
    /// 1 = 东亚文字，2 = 欧洲 / 西里尔文字，3 = 复杂排版 / RTL。
    group: u8,
}

const SCRIPTS: [Script; 12] = [
    Script {
        tag: "Hans",
        name: "简体中文",
        sample: "天地玄黄，宇宙洪荒。敏捷的棕色狐狸跳过懒狗 0123456789",
        group: 1,
    },
    Script {
        tag: "Hant",
        name: "繁體中文",
        sample: "視野無限，窗明几淨。無界圖形引擎支援多語系文字排版",
        group: 1,
    },
    Script {
        tag: "Jpan",
        name: "日本語",
        sample: "いろはにほへと ちりぬるを。祇園精舎の鐘の声",
        group: 1,
    },
    Script {
        tag: "Hang",
        name: "한국어",
        sample: "다람쥐 헌 쳇바퀴에 타고파. 모든 인류는 자유로우며",
        group: 1,
    },
    Script {
        tag: "Latn",
        name: "English",
        sample: "Sphinx of black quartz, judge my vow. 0123456789 & fi fl",
        group: 2,
    },
    Script {
        tag: "Latn+",
        name: "Français · Deutsch · Español",
        sample: "Voix ambiguë d’un cœur · Zwölf Boxkämpfer · ¡Qué pingüino!",
        group: 2,
    },
    Script {
        tag: "Viet",
        name: "Tiếng Việt",
        sample: "Trăm năm trong cõi người ta, chữ tài chữ mệnh khéo là",
        group: 2,
    },
    Script {
        tag: "Cyrl",
        name: "Русский",
        sample: "Съешь же ещё этих мягких французских булок, да выпей чаю.",
        group: 2,
    },
    Script {
        tag: "Grek",
        name: "Ελληνικά",
        sample: "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία · αβγδεζηθικλμνξοπρστυφχψω",
        group: 2,
    },
    Script {
        tag: "Arab",
        name: "العربية",
        sample: "نص حكيم له سر قاطع وذو شأن عظيم مكتوب على ثوب أخضر",
        group: 3,
    },
    Script {
        tag: "Hebr",
        name: "עברית",
        sample: "דג סקרן שט בים מאוכזב ולפתע מצא חברה — 12345",
        group: 3,
    },
    Script {
        tag: "Deva",
        name: "हिन्दी · ไทย",
        sample: "श्वेतार्क · क्ति · भाषाไทย: เป็นมนุษย์สุดประเสริฐเลิศคุณค่า",
        group: 3,
    },
];

fn style(size: f32, weight: u16, italic: bool) -> TextStyle {
    TextStyle {
        font_size: size,
        weight,
        italic,
        ..TextStyle::default()
    }
}

/// 卡片 1：十二种书写系统矩阵。
pub fn script_matrix(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let group = ctx.knob(0) as usize;
    let size = ctx.knob(1).clamp(11.0, 26.0);
    let weight = match ctx.knob(2) as usize {
        1 => 500,
        2 => 700,
        _ => 400,
    };
    let rows: Vec<&Script> = SCRIPTS
        .iter()
        .filter(|script| group == 0 || script.group as usize == group)
        .collect();
    if rows.is_empty() {
        return;
    }
    let row_h = ((rect.size.y - 8.0) / rows.len() as f32).clamp(26.0, 56.0);
    let label_w = 118.0;
    for (index, script) in rows.iter().enumerate() {
        let y = rect.origin.y + index as f32 * row_h;
        if y + row_h > rect.max().y + 1.0 {
            break;
        }
        if index % 2 == 1 {
            ctx.canvas.rect(
                Rect::new(rect.origin.x, y, rect.size.x, row_h),
                0.0,
                palette.card_bg,
                0,
                0.0,
                0.0,
            );
        }
        let text_style = style(size.min(row_h - 6.0).max(10.0), weight, false);
        ctx.canvas.text(
            &format!("{} · {}", script.tag, script.name),
            Rect::new(rect.origin.x + 8.0, y, label_w, row_h),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        // 在放置示例文本前先测量字体族徽章，避免长回退链
        // 被绘制到标本文字之上。
        let families = ctx
            .canvas
            .labels
            .resolved_families(script.sample, &text_style);
        let badge = match families.len() {
            0 => String::new(),
            1 => families[0].clone(),
            n => format!("{} +{}", families[0], n - 1),
        };
        let badge_w = if badge.is_empty() {
            0.0
        } else {
            ctx.canvas.labels.measure(&badge, 12.0).x + 16.0
        };
        let sample_w = rect.size.x - label_w - badge_w - 26.0;
        let sample = Rect::new(rect.origin.x + 8.0 + label_w, y, sample_w.max(40.0), row_h);
        // 字形四边形不会按塑形时所用的框进行裁剪，因此在较窄（高缩放）的卡片上
        // 较长的示例文本可能会画到徽章上方。
        ctx.canvas.begin_clip(sample);
        ctx.canvas.text_styled(
            script.sample,
            sample,
            &text_style,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.end_clip();
        if !badge.is_empty() {
            ctx.canvas.text(
                &badge,
                Rect::new(
                    rect.max().x - badge_w - 8.0,
                    y + (row_h - 18.0) * 0.5,
                    badge_w,
                    18.0,
                ),
                12.0,
                palette.text_muted,
                AlignX::End,
                AlignY::Center,
            );
        }
    }
}

/// 卡片 2：对边角敏感的字号与字重瀑布流。
pub fn curve_inspector(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let specimen = match ctx.knob(0) as usize {
        1 => "永 国 回 曲 弯",
        2 => "O0Oo 永 Gg Qq 8B 无界",
        _ => "O G C Q S 0 8 @",
    };
    let italic = ctx.knob_on(1);
    let percent = ctx.knob(2).clamp(100.0, 300.0);
    let factor = 0.7 + (percent - 100.0) / 200.0 * 0.6;
    let mut y = rect.origin.y + 4.0;
    for base in [10.0f32, 12.0, 14.0, 18.0, 24.0, 36.0, 48.0] {
        let size = (base * factor).clamp(8.0, 64.0);
        let row = Rect::new(rect.origin.x, y, rect.size.x, size * 1.32);
        if row.max().y > rect.max().y {
            break;
        }
        ctx.canvas.text(
            &format!("{base:.0}pt"),
            Rect::new(rect.origin.x, y, 36.0, size * 1.32),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        let specimen_rect = Rect::new(rect.origin.x + 40.0, y, rect.size.x - 44.0, size * 1.32);
        ctx.canvas.begin_clip(specimen_rect);
        ctx.canvas.text_styled(
            specimen,
            specimen_rect,
            &style(size, 400, italic),
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.end_clip();
        y += size * 1.32 + 2.0;
    }
    if y + 32.0 >= rect.max().y {
        return;
    }
    ctx.canvas.divider(rect.origin.x, y + 4.0, rect.size.x);
    y += 14.0;
    let locale = ctx.state.locale;
    let weights: [(u16, &str); 5] = [
        (300, locale.demo_pick("Light 300", "细体 300")),
        (400, locale.demo_pick("Regular 400", "常规 400")),
        (500, locale.demo_pick("Medium 500", "中等 500")),
        (600, locale.demo_pick("SemiBold 600", "半粗 600")),
        (700, locale.demo_pick("Bold 700", "粗体 700")),
    ];
    let row_h = ((rect.max().y - y) / weights.len() as f32).min(30.0);
    for (weight, name) in weights {
        ctx.canvas.text(
            name,
            Rect::new(rect.origin.x, y, 86.0, row_h),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        let sample_rect = Rect::new(rect.origin.x + 90.0, y, rect.size.x - 94.0, row_h);
        ctx.canvas.begin_clip(sample_rect);
        ctx.canvas.text_styled(
            "Unbound 无界 · Съешь · العربية",
            sample_rect,
            &style(15.0, weight, italic),
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.end_clip();
        y += row_h;
    }
}

/// 卡片 3：三种字号的 BiDi 标本及 IME 输入框。
pub fn bidi_sandbox(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let preset = ctx.knob(0) as usize;
    let custom = preset == 3;
    let text: &str = match preset {
        0 => "无界界面 · Unbound UI · 0123456789",
        1 => "نص حكيم له سر قاطع 1234 abc · שלום עולם",
        2 => "∑ ∫ √ ∞ ≈ ≠ ≤ ≥ → ∀ ∃ ∈ ∇ ∂ © ® ™",
        _ => {
            if ctx.state.demo.text.text().is_empty() {
                ctx.state.locale.demo_pick(
                    "Click below, then type with the IME…",
                    "点击下方输入框并使用输入法键入…",
                )
            } else {
                ctx.state.demo.text.text()
            }
        }
    };
    let placeholder = custom && ctx.state.demo.text.text().is_empty();
    let color = if placeholder {
        palette.text_muted
    } else {
        palette.text
    };
    let mut y = rect.origin.y + 4.0;
    for (size, label) in [(12.0f32, "12 pt"), (15.0, "15 pt"), (28.0, "28 pt")] {
        let row_h = size * 1.5;
        ctx.canvas.text(
            label,
            Rect::new(rect.origin.x, y, 42.0, row_h),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        let row = Rect::new(rect.origin.x + 46.0, y, rect.size.x - 50.0, row_h);
        let (quads, _) = ctx.canvas.layout_text_styled(
            text,
            row,
            &style(size, 400, false),
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.begin_clip(row);
        ctx.canvas.glyphs(&quads, color);
        ctx.canvas.end_clip();
        y += row_h + 2.0;
    }
    let families = ctx
        .canvas
        .labels
        .resolved_families(text, &style(15.0, 400, false));
    let resolved = if families.is_empty() {
        ctx.state
            .locale
            .demo_pick("no system font matched", "未命中系统字体")
            .to_string()
    } else {
        families.join("  +  ")
    };
    let resolved_rect = Rect::new(rect.origin.x, y + 2.0, rect.size.x, 16.0);
    ctx.canvas.begin_clip(resolved_rect);
    ctx.canvas.text(
        &resolved,
        resolved_rect,
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
    ctx.canvas.end_clip();
    if !custom {
        return;
    }
    let field = Rect::new(rect.origin.x, y + 24.0, rect.size.x, 34.0);
    if field.max().y > rect.max().y {
        return;
    }
    let focused = ctx.state.demo.text.focused;
    ctx.canvas.rect(
        field,
        8.0,
        palette.card_bg,
        if focused {
            palette.primary
        } else {
            palette.border
        },
        if focused { 2.0 } else { 1.0 },
        0.0,
    );
    let edit = &ctx.state.demo.text.edit;
    let buffer = edit.text();
    let scroll = edit.scroll_x();
    let view_width = (field.size.x - 24.0).max(24.0);
    ctx.state
        .set_editor_view(crate::state::EditorId::Demo, view_width);
    let line = Rect::new(
        field.origin.x + 12.0,
        field.origin.y + 7.0,
        view_width,
        (field.size.y - 14.0).max(8.0),
    );
    if focused {
        if let Some((from, to)) = crate::editor::selection_span(ctx.canvas.labels, edit, 15.0) {
            ctx.canvas.rect(
                Rect::new(
                    line.origin.x + from - scroll,
                    line.origin.y,
                    (to - from).max(1.0),
                    line.size.y,
                ),
                2.0,
                palette.selection_fill,
                0,
                0.0,
                0.0,
            );
        }
    }
    ctx.canvas.begin_clip(Rect::new(
        line.origin.x,
        field.origin.y,
        view_width,
        field.size.y,
    ));
    let text_width = ctx.canvas.labels.measure(text, 15.0).x.max(view_width);
    let text_rect_used = Rect::new(
        line.origin.x - scroll,
        field.origin.y,
        text_width,
        field.size.y,
    );
    let (quads, _) =
        ctx.canvas
            .layout_text(text, text_rect_used, 15.0, AlignX::Start, AlignY::Center);
    ctx.canvas.glyphs(&quads, color);
    if let Some(underline) =
        crate::editor::preedit_underline(ctx.canvas.labels, edit, 15.0, text_rect_used)
    {
        ctx.canvas
            .rect(underline, 0.0, palette.primary, 0, 0.0, 0.0);
    }
    if focused {
        let caret = line.origin.x - scroll
            + crate::editor::caret_x(ctx.canvas.labels, buffer, edit.cursor(), 15.0);
        if ctx.state.demo.text.caret_visible() {
            ctx.canvas.rect(
                Rect::new(caret, line.origin.y, 1.5, line.size.y),
                0.0,
                palette.primary,
                0,
                0.0,
                0.0,
            );
        }
        ctx.state.set_ime_anchor(Vec2::new(caret, field.max().y));
    }
    ctx.canvas.end_clip();
    ctx.control(
        1,
        field,
        accesskit::Role::TextInput,
        ctx.state
            .locale
            .demo_pick("Font sandbox input", "字体沙盒输入框"),
        false,
    );
}
