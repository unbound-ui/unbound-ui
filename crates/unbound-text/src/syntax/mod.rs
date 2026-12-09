//! 零外部依赖的纯 Rust 多语言增量语法高亮引擎。
//!
//! 统一服务 `CodeBlock`、`CodeEditor` 与 `MarkdownTextBlock`：
//! - 支持 52 种语言（8 大可复用词法家族），关键字表按严格字典序编译期固化并经 `binary_search` 查询；
//! - 跨行状态压缩为 4 字节 [`LineHighlightState`]，十万行仅占 400 KiB；
//! - [`SyntaxHighlightCache`] 以零分配 [`advance_line_state`] 惰性推进至可见行，
//!   并在单行编辑时沿状态收敛即停（均摊 `O(1)`）。

pub mod language;
pub mod lexer;
pub mod tables;
pub mod theme;

pub use language::SyntaxLanguage;
pub use lexer::{
    LineHighlightState, MODE_BLOCK_COMMENT, MODE_FENCE_BODY, MODE_MARKUP_COMMENT, MODE_MARKUP_TAG,
    MODE_MULTILINE_STRING, MODE_NORMAL, MODE_RAW_STRING, advance_line_state, highlight_line_into,
    highlight_line_stateful,
};
pub use theme::{SyntaxSpan, SyntaxToken, spans_to_text_spans};

/// 面向大文件编辑器与代码块的惰性增量行状态缓存。
///
/// `line_states[i]` 存储第 `i` 行的**入口**词法状态（`line_states[0]` 恒为默认状态）；
/// 仅在滚动或渲染到第 `target_line` 行时，才使用零堆分配 [`advance_line_state`]
/// 按需推进状态表，并对可见行调用 [`highlight_line_into`] 生成词法片段。
#[derive(Clone, Debug)]
pub struct SyntaxHighlightCache {
    language: SyntaxLanguage,
    /// 第 `i` 项为进入第 `i` 行时的词法状态。
    line_states: Vec<LineHighlightState>,
    /// 已验证有效的最大行索引（含）；`valid_up_to == 0` 表示仅第 0 行入口态有效。
    valid_up_to: usize,
}

impl Default for SyntaxHighlightCache {
    fn default() -> Self {
        Self::new(SyntaxLanguage::PlainText)
    }
}

impl SyntaxHighlightCache {
    /// 为指定语言创建空的增量语法高亮缓存。
    #[must_use]
    pub fn new(language: SyntaxLanguage) -> Self {
        Self {
            language,
            line_states: vec![LineHighlightState::default()],
            valid_up_to: 0,
        }
    }

    /// 返回当前缓存绑定的语言。
    #[must_use]
    pub const fn language(&self) -> SyntaxLanguage {
        self.language
    }

    /// 切换目标语言；若语言变化则自动失效全表。
    pub fn set_language(&mut self, language: SyntaxLanguage) {
        if self.language != language {
            self.language = language;
            self.invalidate_all();
        }
    }

    /// 失效全部行状态缓存（保留第 0 行默认入口态）。
    pub fn invalidate_all(&mut self) {
        self.line_states.clear();
        self.line_states.push(LineHighlightState::default());
        self.valid_up_to = 0;
    }

    /// 从指定编辑行开始标记后续行状态待重算（`line_idx` 自身入口态依然有效）。
    pub fn invalidate_from_line(&mut self, line_idx: usize) {
        self.valid_up_to = self.valid_up_to.min(line_idx);
    }

    /// 确保第 `0..=target_line` 行的入口状态已计算就绪（零分配状态推进）。
    pub fn ensure_states_up_to<S: AsRef<str>>(&mut self, lines: &[S], target_line: usize) {
        if lines.is_empty() {
            self.invalidate_all();
            return;
        }
        let max_line = target_line.min(lines.len().saturating_sub(1));
        if self.line_states.is_empty() {
            self.line_states.push(LineHighlightState::default());
            self.valid_up_to = 0;
        }
        if self.line_states.len() > lines.len() {
            self.line_states.truncate(lines.len());
            self.valid_up_to = self.valid_up_to.min(lines.len().saturating_sub(1));
        }
        if self.valid_up_to >= max_line {
            return;
        }

        let needed = max_line + 1;
        if self.line_states.len() < needed {
            self.line_states
                .resize(needed, LineHighlightState::default());
        }

        let mut i = self.valid_up_to;
        while i < max_line {
            let entry = self.line_states[i];
            let next = advance_line_state(self.language, entry, lines[i].as_ref());
            self.line_states[i + 1] = next;
            i += 1;
        }
        self.valid_up_to = max_line;
    }

    /// 高亮指定可见行并将结果写入 `out`（必要时自动推进入口状态表）。
    pub fn highlight_visible_line<S: AsRef<str>>(
        &mut self,
        lines: &[S],
        line_idx: usize,
        out: &mut Vec<SyntaxSpan>,
    ) {
        out.clear();
        let Some(line) = lines.get(line_idx) else {
            return;
        };
        self.ensure_states_up_to(lines, line_idx);
        let entry = self.line_state(line_idx);
        let next = highlight_line_into(self.language, line.as_ref(), entry, out);
        if line_idx + 1 < lines.len() {
            if self.line_states.len() <= line_idx + 1 {
                self.line_states
                    .resize(line_idx + 2, LineHighlightState::default());
            }
            self.line_states[line_idx + 1] = next;
            if self.valid_up_to == line_idx {
                self.valid_up_to = line_idx + 1;
            }
        }
    }

    /// 读取已缓存的第 `line_idx` 行入口状态；未计算时回退为默认状态。
    #[must_use]
    pub fn line_state(&self, line_idx: usize) -> LineHighlightState {
        if line_idx <= self.valid_up_to {
            self.line_states.get(line_idx).copied().unwrap_or_default()
        } else {
            LineHighlightState::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaping::{SpanColor, TextStyle};

    #[test]
    fn all_52_languages_have_non_empty_display_name_and_round_trip_tags() {
        assert_eq!(SyntaxLanguage::ALL.len(), 52);
        for lang in SyntaxLanguage::ALL {
            assert!(!lang.display_name().is_empty());
        }
        assert_eq!(SyntaxLanguage::from_tag("rs"), SyntaxLanguage::Rust);
        assert_eq!(
            SyntaxLanguage::from_tag("rust,ignore"),
            SyntaxLanguage::Rust
        );
        assert_eq!(SyntaxLanguage::from_tag("c++"), SyntaxLanguage::Cpp);
        assert_eq!(SyntaxLanguage::from_tag("tsx"), SyntaxLanguage::TypeScript);
        assert_eq!(SyntaxLanguage::from_tag("ps1"), SyntaxLanguage::PowerShell);
        assert_eq!(SyntaxLanguage::from_tag("spvasm"), SyntaxLanguage::SpirvAsm);
        assert_eq!(
            SyntaxLanguage::from_extension(".wgsl"),
            SyntaxLanguage::Wgsl
        );
        assert_eq!(
            SyntaxLanguage::from_extension("CMakeLists.txt"),
            SyntaxLanguage::CMake
        );
    }

    #[test]
    fn rust_nested_block_comments_and_raw_strings_span_multiple_lines() {
        let lines = [
            "/* outer /* inner",
            "still inside inner */ still outer",
            "end outer */ let s = r#\"raw",
            "line 2 with \"quote\" inside",
            "end raw\"#; // trailing",
        ];
        let mut cache = SyntaxHighlightCache::new(SyntaxLanguage::Rust);
        let mut spans = Vec::new();

        cache.highlight_visible_line(&lines, 0, &mut spans);
        assert_eq!(cache.line_state(1).mode, MODE_BLOCK_COMMENT);
        assert_eq!(cache.line_state(1).depth_or_count, 2);

        cache.highlight_visible_line(&lines, 1, &mut spans);
        assert_eq!(cache.line_state(2).mode, MODE_BLOCK_COMMENT);
        assert_eq!(cache.line_state(2).depth_or_count, 1);

        cache.highlight_visible_line(&lines, 2, &mut spans);
        assert_eq!(cache.line_state(3).mode, MODE_RAW_STRING);
        assert_eq!(cache.line_state(3).depth_or_count, 1);
        assert!(spans.iter().any(|s| s.token == SyntaxToken::Keyword));

        cache.highlight_visible_line(&lines, 3, &mut spans);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].token, SyntaxToken::String);

        cache.highlight_visible_line(&lines, 4, &mut spans);
        assert!(spans.iter().any(|s| s.token == SyntaxToken::String));
        assert!(spans.iter().any(|s| s.token == SyntaxToken::Comment));
    }

    #[test]
    fn advance_line_state_matches_highlight_line_stateful_across_all_languages() {
        let sample = [
            "/* comment",
            "still comment */ \"hello \\\"world\\\"\"",
            "<!-- html comment",
            "end --> <div class=\"x\">",
            "```rust",
            "fn main() {}",
            "```",
        ];
        for lang in SyntaxLanguage::ALL {
            let mut st_full = LineHighlightState::default();
            let mut st_fast = LineHighlightState::default();
            for line in sample {
                let (_, next_full) = highlight_line_stateful(lang, line, st_full);
                let next_fast = advance_line_state(lang, st_fast, line);
                assert_eq!(
                    next_full, next_fast,
                    "state mismatch for {lang:?} on line {line:?}"
                );
                st_full = next_full;
                st_fast = next_fast;
            }
        }
    }

    #[test]
    fn incremental_invalidation_and_text_span_conversion_work() {
        let mut lines = vec![
            "fn alpha() {".to_owned(),
            "    let x = 42;".to_owned(),
            "    return x;".to_owned(),
            "}".to_owned(),
        ];
        let mut cache = SyntaxHighlightCache::new(SyntaxLanguage::Rust);
        let mut spans = Vec::new();
        cache.highlight_visible_line(&lines, 2, &mut spans);
        assert!(spans.iter().any(|s| s.token == SyntaxToken::ControlFlow));

        // 模拟第 1 行插入未闭合块注释并失效后续状态。
        lines[1] = "    /* open comment".to_owned();
        cache.invalidate_from_line(1);
        cache.highlight_visible_line(&lines, 2, &mut spans);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].token, SyntaxToken::Comment);

        let text_spans = spans_to_text_spans(&spans, &TextStyle::monospace(13.0));
        assert_eq!(text_spans.len(), 1);
        assert!(text_spans[0].style.italic);
        assert_eq!(
            text_spans[0].color,
            SpanColor::Token(SyntaxToken::Comment.to_theme_token())
        );
    }
}
