//! 文本测量指纹重排、多块折行防重叠与控件局部/全局缩放叠加无头集成回归测试。

use unbound_abi::{Align, Dim, Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    combine_widget_zoom,
};
use unbound_math::{Rect, Vec2};
use unbound_text::{SpanColor, TextSpan, TextStyle};
use unbound_theme::Token;
use unbound_widgets::{AlignX, AlignY, CodeBlockDesc, RichTextLineDesc};

const VIEWPORT: Vec2 = Vec2::new(360.0, 1400.0);

const ROOT_KEY: u64 = 0x7A00_0001;
const HEADING_KEY: u64 = 0x7A00_0002;
const PARAGRAPH_KEY: u64 = 0x7A00_0003;
const QUOTE_KEY: u64 = 0x7A00_0004;
const LIST_ITEM_KEY: u64 = 0x7A00_0005;
const FOOTER_TEXT_KEY: u64 = 0x7A00_0006;

const HEADING_TEXT: &str =
    "Section Overview: Dynamic Text Zoom Reflow Without Overlapping Wrapped Blocks";
const PARAGRAPH_TEXT: &str = "This paragraph intentionally stays completely identical across frames while font size or global font scale increases. Every wrapped line must expand vertically and push subsequent blocks down cleanly.";
const QUOTE_TEXT: &str = "Quoted insight: emphasis span scaling must invalidate layout measurement caches even when the underlying string is unchanged.";
const LIST_ITEM_TEXT: &str = "1. Multi-line list entry verifying that rich text line wrapping recalculates height accurately when zoomed in or restored back to 1.0x.";
const FOOTER_TEXT: &str = "Trailing summary paragraph ensuring the bottom block never overlaps the preceding list item at any zoom factor.";

const BLOCK_KEYS: [u64; 5] = [
    HEADING_KEY,
    PARAGRAPH_KEY,
    QUOTE_KEY,
    LIST_ITEM_KEY,
    FOOTER_TEXT_KEY,
];

#[derive(Clone, Debug)]
struct ZoomDocState {
    /// 局部正文字号缩放倍率。
    local_scale: f32,
    /// 仅针对引用块高亮片段的额外字号倍率。
    quote_span_scale: f32,
    /// 期望应用到 `AppContext::set_font_scale` 的全局缩放倍率。
    pending_global_font_scale: Option<f32>,
}

impl Default for ZoomDocState {
    fn default() -> Self {
        Self {
            local_scale: 1.0,
            quote_span_scale: 1.0,
            pending_global_font_scale: None,
        }
    }
}

struct ZoomDocApp;

impl Application for ZoomDocApp {
    type State = ZoomDocState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ZoomDocState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::Tick { .. }) {
            if let Some(scale) = state.pending_global_font_scale.take() {
                ctx.set_font_scale(scale);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let s = state.local_scale;
        let heading_style = TextStyle::sized(18.0 * s);
        let body_style = TextStyle::sized(14.0 * s);
        let quote_base = TextStyle::sized(14.0 * s);
        let quote_emph = TextStyle::sized(14.0 * s * state.quote_span_scale);
        let list_style = TextStyle::sized(14.0 * s);

        let quote_spans = vec![TextSpan {
            range: 0..15,
            style: quote_emph,
            color: SpanColor::Token(Token::PRIMARY),
            underline: false,
            strikethrough: false,
            background: None,
            dim: false,
            link_id: None,
        }];
        let list_spans = vec![TextSpan {
            range: 0..2,
            style: list_style.clone(),
            color: SpanColor::Token(Token::TEXT_SECONDARY),
            underline: false,
            strikethrough: false,
            background: None,
            dim: false,
            link_id: None,
        }];

        let mut root_desc = RawNodeDesc::container()
            .column()
            .align(Align::Stretch)
            .width(Dim::px(320.0))
            .padding(Edges::all(12.0));
        root_desc.gap_row = 8.0;

        view.container(ROOT_KEY, root_desc, |col| {
            // 块 1：标题（自动换行 RichTextLine）
            col.rich_text_line(
                HEADING_KEY,
                RichTextLineDesc::new(Rect::ZERO, HEADING_TEXT, Vec::new())
                    .with_base_style(heading_style)
                    .with_word_wrap(true)
                    .with_align(AlignX::Left, AlignY::Top),
            );
            // 块 2：长段落（自动换行 Text）
            col.text(PARAGRAPH_KEY, PARAGRAPH_TEXT, body_style.clone());
            // 块 3：引用（含独立样式 span 的自动换行 RichTextLine）
            col.rich_text_line(
                QUOTE_KEY,
                RichTextLineDesc::new(Rect::ZERO, QUOTE_TEXT, quote_spans)
                    .with_base_style(quote_base)
                    .with_word_wrap(true)
                    .with_align(AlignX::Left, AlignY::Top),
            );
            // 块 4：列表项（自动换行 RichTextLine）
            col.rich_text_line(
                LIST_ITEM_KEY,
                RichTextLineDesc::new(Rect::ZERO, LIST_ITEM_TEXT, list_spans)
                    .with_base_style(list_style)
                    .with_word_wrap(true)
                    .with_align(AlignX::Left, AlignY::Top),
            );
            // 块 5：尾部段落（自动换行 Text）
            col.text_wrap_colored(
                FOOTER_TEXT_KEY,
                FOOTER_TEXT,
                body_style,
                Token::TEXT_PRIMARY,
            );
        });
    }
}

fn collect_block_rects(rt: &AppRuntime<ZoomDocApp>) -> [Rect; 5] {
    BLOCK_KEYS.map(|key| {
        rt.widget_rect(key)
            .unwrap_or_else(|| panic!("expected rect for widget key {key:#x}"))
    })
}

fn assert_no_vertical_overlap(rects: &[Rect], label: &str) {
    for pair in rects.windows(2) {
        let prev = pair[0];
        let next = pair[1];
        assert!(
            prev.origin.y + prev.size.y <= next.origin.y + 0.5,
            "{label}: adjacent blocks overlapped: prev={prev:?}, next={next:?}"
        );
    }
}

#[test]
fn wrapped_text_and_rich_text_reflow_on_local_font_zoom_and_recover() {
    let mut rt = AppRuntime::new(ZoomDocApp, VIEWPORT);
    let _ = rt.frame(0.0);
    let rects_1x = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_1x, "1.0x");
    for (idx, r) in rects_1x.iter().enumerate() {
        assert!(
            r.size.y > 10.0,
            "block {idx} at 1.0x must have positive height"
        );
    }

    // 文本内容完全不变，仅将局部字号放大到 2.0x，驱动下一帧重建与布局。
    rt.state_mut().local_scale = 2.0;
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let rects_2x = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_2x, "2.0x");
    for idx in 0..BLOCK_KEYS.len() {
        assert!(
            rects_2x[idx].size.y > rects_1x[idx].size.y + 1.0,
            "block {idx} height must strictly grow at 2.0x: 1x={:.2}, 2x={:.2}",
            rects_1x[idx].size.y,
            rects_2x[idx].size.y
        );
    }

    // 继续放大到 2.5x，高度继续严格增长且保持零重叠。
    rt.state_mut().local_scale = 2.5;
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let rects_2_5x = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_2_5x, "2.5x");
    for idx in 0..BLOCK_KEYS.len() {
        assert!(
            rects_2_5x[idx].size.y > rects_2x[idx].size.y + 1.0,
            "block {idx} height must strictly grow at 2.5x: 2x={:.2}, 2.5x={:.2}",
            rects_2x[idx].size.y,
            rects_2_5x[idx].size.y
        );
    }

    // 缩回 1.0x，所有块高度必须恢复一致。
    rt.state_mut().local_scale = 1.0;
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let rects_restored = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_restored, "restored 1.0x");
    for idx in 0..BLOCK_KEYS.len() {
        assert!(
            (rects_restored[idx].size.y - rects_1x[idx].size.y).abs() <= 0.5,
            "block {idx} height must recover at 1.0x: initial={:.2}, restored={:.2}",
            rects_1x[idx].size.y,
            rects_restored[idx].size.y
        );
    }
}

#[test]
fn rich_text_span_font_size_change_reflows_without_overlap() {
    let mut rt = AppRuntime::new(ZoomDocApp, VIEWPORT);
    let _ = rt.frame(0.0);
    let rects_before = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_before, "span 1.0x");

    // 仅放大引用块内单个 span 的字号（文本与 base_style 完全不变）。
    rt.state_mut().quote_span_scale = 2.5;
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let rects_after = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_after, "span 2.5x");
    assert!(
        rects_after[2].size.y > rects_before[2].size.y + 1.0,
        "quote block height must grow when span font size increases: before={:.2}, after={:.2}",
        rects_before[2].size.y,
        rects_after[2].size.y
    );
    assert!(
        rects_after[3].origin.y > rects_before[3].origin.y + 1.0,
        "list item below quote must be pushed down: before={:.2}, after={:.2}",
        rects_before[3].origin.y,
        rects_after[3].origin.y
    );

    // 恢复 span 字号后高度一致复原。
    rt.state_mut().quote_span_scale = 1.0;
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let rects_restored = collect_block_rects(&rt);
    assert!(
        (rects_restored[2].size.y - rects_before[2].size.y).abs() <= 0.5,
        "quote block height must recover after span reset: before={:.2}, restored={:.2}",
        rects_before[2].size.y,
        rects_restored[2].size.y
    );
}

#[test]
fn global_ctx_font_scale_reflows_wrapped_blocks_and_recovers() {
    let mut rt = AppRuntime::new(ZoomDocApp, VIEWPORT);
    let _ = rt.frame(0.0);
    let rects_1x = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_1x, "global 1.0x");

    // 仅修改全局 ctx.font_scale() 到 2.0，文本与局部字号均完全不变。
    rt.state_mut().pending_global_font_scale = Some(2.0);
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let rects_2x = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_2x, "global 2.0x");
    for idx in 0..BLOCK_KEYS.len() {
        assert!(
            rects_2x[idx].size.y > rects_1x[idx].size.y + 1.0,
            "block {idx} height must strictly grow under global font_scale=2.0: 1x={:.2}, 2x={:.2}",
            rects_1x[idx].size.y,
            rects_2x[idx].size.y
        );
    }

    // 恢复全局 ctx.font_scale() 到 1.0，所有块高度恢复一致。
    rt.state_mut().pending_global_font_scale = Some(1.0);
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let rects_restored = collect_block_rects(&rt);
    assert_no_vertical_overlap(&rects_restored, "global restored 1.0x");
    for idx in 0..BLOCK_KEYS.len() {
        assert!(
            (rects_restored[idx].size.y - rects_1x[idx].size.y).abs() <= 0.5,
            "block {idx} height must recover after global font_scale reset: initial={:.2}, restored={:.2}",
            rects_1x[idx].size.y,
            rects_restored[idx].size.y
        );
    }
}

// ---------------------------------------------------------------------------
// 控件局部 zoom 与全局 ctx.font_scale() 乘积叠加与安全上限验证
// ---------------------------------------------------------------------------

const COMBINED_ROOT_KEY: u64 = 0x7A10_0001;
const COMBINED_CODE_KEY: u64 = 0x7A10_0002;

struct CombinedZoomState {
    local_zoom: f32,
    pending_global_font_scale: Option<f32>,
}

impl Default for CombinedZoomState {
    fn default() -> Self {
        Self {
            local_zoom: 1.0,
            pending_global_font_scale: None,
        }
    }
}

struct CombinedZoomApp {
    last_observed: std::sync::Arc<std::sync::Mutex<(f32, f32)>>,
}

impl Application for CombinedZoomApp {
    type State = CombinedZoomState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        CombinedZoomState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::Tick { .. }) {
            if let Some(scale) = state.pending_global_font_scale.take() {
                ctx.set_font_scale(scale);
                return EventOutcome::new(DirtyFlags::ALL);
            }
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let g = view.ctx.font_scale();
        let eff = view.ctx.effective_widget_zoom(state.local_zoom);
        if let Ok(mut guard) = self.last_observed.lock() {
            *guard = (g, eff);
        }
        let code = CodeBlockDesc::new(
            Rect::ZERO,
            "fn main() {\n    let x = 1;\n    let y = 2;\n    println!(\"{}\", x + y);\n}",
            "rust",
        )
        .with_zoom(state.local_zoom);
        view.container(
            COMBINED_ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .align(Align::FlexStart)
                .width(Dim::px(500.0))
                .height(Dim::px(800.0)),
            |col| {
                col.add(COMBINED_CODE_KEY, code);
            },
        );
    }
}

#[test]
fn widget_local_zoom_and_global_font_scale_multiply_and_clamp_safely() {
    // 1. 纯函数契约：乘积叠加、安全上下限与非有限值兜底。
    assert!((combine_widget_zoom(1.0, 1.0) - 1.0).abs() < 1e-5);
    assert!((combine_widget_zoom(1.5, 1.5) - 2.25).abs() < 1e-5);
    assert!((combine_widget_zoom(3.0, 2.0) - 4.0).abs() < 1e-5);
    assert!((combine_widget_zoom(0.5, 0.5) - 0.5).abs() < 1e-5);
    assert!((combine_widget_zoom(f32::NAN, 1.5) - 1.5).abs() < 1e-5);
    assert!((combine_widget_zoom(1.5, f32::INFINITY) - 1.5).abs() < 1e-5);
    assert!((combine_widget_zoom(1.5, -2.0) - 1.5).abs() < 1e-5);

    // 2. 运行时端到端：局部 zoom 与全局 ctx.font_scale() 乘积叠加并在极限倍率下触发安全上限。
    let observed = std::sync::Arc::new(std::sync::Mutex::new((1.0_f32, 1.0_f32)));
    let mut rt = AppRuntime::new(
        CombinedZoomApp {
            last_observed: std::sync::Arc::clone(&observed),
        },
        Vec2::new(600.0, 900.0),
    );
    let _ = rt.frame(0.0);
    let rect_1x = rt
        .widget_rect(COMBINED_CODE_KEY)
        .expect("code block rect at 1x");

    // local = 1.5, global = 1.5 -> 乘积 = 2.25，代码块固有高度严格增大。
    rt.state_mut().local_zoom = 1.5;
    rt.state_mut().pending_global_font_scale = Some(1.5);
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let (obs_g, obs_eff) = *observed.lock().expect("observed lock");
    assert!((obs_g - 1.5).abs() < 1e-4);
    assert!((obs_eff - 2.25).abs() < 1e-4);
    let rect_2_25x = rt
        .widget_rect(COMBINED_CODE_KEY)
        .expect("code block rect at 2.25x");
    assert!(
        rect_2_25x.size.y > rect_1x.size.y + 10.0,
        "code block height must grow when local_zoom * font_scale = 2.25: 1x={:.2}, 2.25x={:.2}",
        rect_1x.size.y,
        rect_2_25x.size.y
    );

    // local = 3.0, global = 5.0（全局钳制到 2.0，乘积 6.0 钳制到 4.0，控件内钳制到 3.0）。
    rt.state_mut().local_zoom = 3.0;
    rt.state_mut().pending_global_font_scale = Some(5.0);
    let _ = rt.tick(0.016);
    let _ = rt.frame(0.016);
    let (obs_g_clamped, obs_eff_clamped) = *observed.lock().expect("observed lock");
    assert!((obs_g_clamped - 2.0).abs() < 1e-4);
    assert!((obs_eff_clamped - 4.0).abs() < 1e-4);
    let rect_max = rt
        .widget_rect(COMBINED_CODE_KEY)
        .expect("code block rect at max clamp");
    assert!(
        rect_max.size.y >= rect_2_25x.size.y,
        "code block height at max clamp must stay >= 2.25x height"
    );
    assert!(
        rect_max.size.y.is_finite() && rect_max.size.y < 1000.0,
        "code block height must remain safely bounded: {:.2}",
        rect_max.size.y
    );
}
