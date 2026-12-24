//! Release Notes 渲染前二次防呆净化器（纯内存、确定性、零外部依赖）。
//!
//! 在更新页面渲染变更日志前对原始 Markdown 或预解析分组执行严格净化：
//! - 整行剔除 `Full Changelog` 与 compare 链接行；
//! - 禁用原始 HTML 标签与 Markdown 外链图片（`![alt](url)`）；
//! - 剥离行内 `by @<handle>`、独立 `@<handle>` 提及以及内部单号 `(#\d+)`；
//! - 仅放行 `https://` 外链，且对指向非当前配置公开 release 仓库的
//!   `/pull/`、`/issues/`、`/commit/`、`/compare/` 链接自动降级剥离 URL。

use super::state::ReleaseNotesGroup;

/// 对预分组的 [`ReleaseNotesGroup`] 执行渲染前二次防呆净化，自动丢弃净化后为空的条目与分组。
#[must_use]
pub fn sanitize_release_notes_groups(
    groups: &[ReleaseNotesGroup],
    allowed_release_repo: Option<&str>,
) -> Vec<ReleaseNotesGroup> {
    let mut sanitized = Vec::new();
    for group in groups {
        let heading = sanitize_heading(&group.heading);
        let items: Vec<String> = group
            .items
            .iter()
            .filter_map(|line| sanitize_release_notes_line(line, allowed_release_repo))
            .collect();
        if !items.is_empty() {
            sanitized.push(ReleaseNotesGroup { heading, items });
        }
    }
    sanitized
}

/// 将原始 Release Notes Markdown 文本解析为结构化分组并执行严格净化。
#[must_use]
pub fn sanitize_release_notes_markdown(
    raw: &str,
    allowed_release_repo: Option<&str>,
) -> Vec<ReleaseNotesGroup> {
    let mut groups: Vec<ReleaseNotesGroup> = Vec::new();
    let mut current_heading = String::new();
    let mut current_items: Vec<String> = Vec::new();

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_full_changelog_or_compare_line(trimmed) {
            continue;
        }
        if let Some(heading_text) = parse_markdown_heading(trimmed) {
            if !current_items.is_empty() {
                groups.push(ReleaseNotesGroup {
                    heading: core::mem::take(&mut current_heading),
                    items: core::mem::take(&mut current_items),
                });
            }
            current_heading = sanitize_heading(heading_text);
            continue;
        }
        let stripped_bullet = strip_bullet_prefix(trimmed);
        if let Some(clean) = sanitize_release_notes_line(stripped_bullet, allowed_release_repo) {
            current_items.push(clean);
        }
    }

    if !current_items.is_empty() {
        groups.push(ReleaseNotesGroup {
            heading: current_heading,
            items: current_items,
        });
    }

    groups
}

/// 对单行 Release Notes 条目执行确定性净化；若整行应丢弃或净化后为空则返回 `None`。
#[must_use]
pub fn sanitize_release_notes_line(
    raw_line: &str,
    allowed_release_repo: Option<&str>,
) -> Option<String> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || is_full_changelog_or_compare_line(trimmed) {
        return None;
    }

    // 1. 剥离 Markdown 外链图片 `![alt](url)`（禁止自动加载外部图片）。
    let no_images = strip_markdown_images(trimmed);
    // 2. 剥离原始 HTML 标签（禁止原始 HTML 注入）。
    let no_html = strip_html_tags(&no_images);
    // 3. 处理 Markdown 链接 `[label](url)`：仅放行合规 `https://` 链接，其余降级为纯文本。
    let links_cleaned = sanitize_markdown_links(&no_html, allowed_release_repo);
    // 4. 剥离裸露的 `in https://.../pull/123` 及不合规裸 URL。
    let urls_cleaned = sanitize_bare_urls(&links_cleaned, allowed_release_repo);
    // 5. 剥离 `by @handle` 与独立 `@handle` 提及。
    let handles_cleaned = strip_at_handles(&urls_cleaned);
    // 6. 剥离内部单号 `(#123)`。
    let pr_nums_cleaned = strip_parenthesized_issue_numbers(&handles_cleaned);
    // 7. 规范化空白与残留标点。
    let normalized = normalize_whitespace_and_tail(&pr_nums_cleaned);

    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// 判断整行是否为 `Full Changelog` 或 `/compare/` 对比链接行。
fn is_full_changelog_or_compare_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("full changelog") || lower.contains("/compare/")
}

/// 解析 `##` / `###` Markdown 分组标题。
fn parse_markdown_heading(line: &str) -> Option<&str> {
    if let Some(rest) = line.strip_prefix("###") {
        let text = rest.trim();
        if !text.is_empty() {
            return Some(text);
        }
    } else if let Some(rest) = line.strip_prefix("##") {
        let text = rest.trim();
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

/// 剥离行首常见列表项目符号。
fn strip_bullet_prefix(line: &str) -> &str {
    for prefix in ["- ", "* ", "+ ", "\u{2022} "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    line
}

/// 净化分组标题中的 HTML 与多余空白。
fn sanitize_heading(heading: &str) -> String {
    let no_html = strip_html_tags(heading);
    normalize_whitespace_and_tail(&no_html)
}

/// 在 Markdown 链接或图片目标中查找与开括号匹配的闭括号位置（支持 URL 内嵌平衡括号）。
fn find_matching_close_paren(input: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    return Some(idx);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// 剥离 Markdown 图片语法 `![alt](url)`。
#[expect(
    clippy::string_slice,
    reason = "markdown image scanner slices only at ASCII '![', '](', and ')' find offsets"
)]
fn strip_markdown_images(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("![") {
        out.push_str(&rest[..start]);
        let after_bang = &rest[start + 2..];
        if let Some(close_bracket) = after_bang.find("](") {
            let after_paren = &after_bang[close_bracket + 2..];
            if let Some(close_paren) = find_matching_close_paren(after_paren) {
                rest = &after_paren[close_paren + 1..];
                continue;
            }
        }
        out.push_str("![");
        rest = after_bang;
    }
    out.push_str(rest);
    out
}

/// 剥离原始 HTML 标签 `<...>`（含 `<script>`、`<img ...>` 等）。
fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if in_tag {
            if ch == '>' {
                in_tag = false;
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// 校验外链 URL 是否允许保留：
/// - 仅放行 `https://`，拒绝空白字符、控制字符、空主机与含 `@` userinfo 的 URL；
/// - 含 `/pull/`、`/issues/`、`/commit/`、`/compare/` 的仓库内部链接仅在主机为
///   `github.com` / `www.github.com` 且路径紧跟 `/{allowed_release_repo}/` 时放行，否则剥离 URL。
fn is_url_allowed(url: &str, allowed_release_repo: Option<&str>) -> bool {
    let trimmed = url.trim();
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let (authority, path_and_query) = match rest.find(['/', '?', '#']) {
        Some(idx) => rest.split_at_checked(idx).unwrap_or((rest, "")),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.starts_with(':') || authority.contains('@') {
        return false;
    }
    let lower_path_and_query = path_and_query.to_ascii_lowercase();
    let is_repo_internal_link = lower_path_and_query.contains("/pull/")
        || lower_path_and_query.contains("/issues/")
        || lower_path_and_query.contains("/commit/")
        || lower_path_and_query.contains("/compare/");
    if !is_repo_internal_link {
        return true;
    }
    let host_only = authority
        .split_once(':')
        .map_or(authority, |(h, _)| h)
        .to_ascii_lowercase();
    if host_only != "github.com" && host_only != "www.github.com" {
        return false;
    }
    let Some(repo) = allowed_release_repo
        .map(str::trim)
        .filter(|r| !r.is_empty())
    else {
        return false;
    };
    let path_only = lower_path_and_query
        .split(['?', '#'])
        .next()
        .unwrap_or(&lower_path_and_query);
    let prefix = format!("/{}/", repo.to_ascii_lowercase().trim_matches('/'));
    path_only.starts_with(&prefix)
}

/// 处理 Markdown 链接 `[label](url)`：放行合规链接保留纯文本，其余降级剥离 URL。
#[expect(
    clippy::string_slice,
    reason = "markdown link sanitizer slices only at ASCII '[', '](', ')', and '#' offsets"
)]
fn sanitize_markdown_links(input: &str, allowed_release_repo: Option<&str>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open_bracket) = rest.find('[') {
        out.push_str(&rest[..open_bracket]);
        let after_open = &rest[open_bracket + 1..];
        if let Some(mid) = after_open.find("](") {
            let label = &after_open[..mid];
            let after_mid = &after_open[mid + 2..];
            if let Some(close_paren) = find_matching_close_paren(after_mid) {
                let url = &after_mid[..close_paren];
                let clean_label = label.trim();
                let label_is_issue_ref = clean_label.starts_with('#')
                    && clean_label.len() > 1
                    && clean_label[1..].chars().all(|c| c.is_ascii_digit());
                if is_url_allowed(url, allowed_release_repo) {
                    if !clean_label.is_empty() {
                        out.push_str(clean_label);
                    }
                } else if !clean_label.is_empty()
                    && !label_is_issue_ref
                    && !clean_label.starts_with("http://")
                    && !clean_label.starts_with("https://")
                {
                    out.push_str(clean_label);
                }
                rest = &after_mid[close_paren + 1..];
                continue;
            }
        }
        out.push('[');
        rest = after_open;
    }
    out.push_str(rest);
    out
}

/// 剥离行内不合规裸 URL（如非 `https://` 协议或内部 `/pull/\d+`、`/issues/`、`/commit/`、`/compare/`）。
fn sanitize_bare_urls(input: &str, allowed_release_repo: Option<&str>) -> String {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    let mut out: Vec<&str> = Vec::with_capacity(tokens.len());
    for tok in tokens {
        let trimmed_tok = tok.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | '.'));
        let lower = trimmed_tok.to_ascii_lowercase();
        let looks_like_url = lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("javascript:")
            || lower.starts_with("file:")
            || lower.starts_with("data:");
        if looks_like_url {
            if is_url_allowed(trimmed_tok, allowed_release_repo) {
                out.push(tok);
            } else if out
                .last()
                .is_some_and(|prev| prev.eq_ignore_ascii_case("in"))
            {
                // 同步清理 GitHub 自动生成的 `"in https://.../pull/123"` 前置介词 `"in"`。
                out.pop();
            }
        } else {
            out.push(tok);
        }
    }
    out.join(" ")
}

/// 剥离 `by @<handle>` 与独立 `@<handle>` 提及。
fn strip_at_handles(input: &str) -> String {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    let mut out: Vec<&str> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        if tok.eq_ignore_ascii_case("by")
            && i + 1 < tokens.len()
            && is_at_handle_token(tokens[i + 1])
        {
            i += 2;
            continue;
        }
        if is_at_handle_token(tok) {
            i += 1;
            continue;
        }
        out.push(tok);
        i += 1;
    }
    out.join(" ")
}

/// 判断单个分词是否为 `@<handle>` 提及。
fn is_at_handle_token(token: &str) -> bool {
    let core = token.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | ':' | '.'));
    let Some(rest) = core.strip_prefix('@') else {
        return false;
    };
    !rest.is_empty()
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 剥离形如 `(#123)` 的括号内内部单号。
#[expect(
    clippy::string_slice,
    reason = "issue number stripper slices only at ASCII '(#' and ')' find offsets"
)]
fn strip_parenthesized_issue_numbers(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find("(#") {
        let after = &rest[open + 2..];
        if let Some(close) = after.find(')') {
            let digits = &after[..close];
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                out.push_str(&rest[..open]);
                rest = &after[close + 1..];
                continue;
            }
        }
        out.push_str(&rest[..open + 2]);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// 合并多余空格并清理因剥离提及/链接而产生的孤立尾部连接词或空括号。
fn normalize_whitespace_and_tail(input: &str) -> String {
    let collapsed = input
        .replace("()", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut result = collapsed.trim().to_owned();
    loop {
        let trimmed = result
            .strip_suffix(" -")
            .or_else(|| result.strip_suffix(" \u{2014}"))
            .or_else(|| result.strip_suffix(" :"));
        if let Some(next) = trimmed {
            result = next.trim_end().to_owned();
        } else {
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::is_url_allowed;

    #[test]
    fn is_url_allowed_blocks_host_and_query_spoofing_and_controls() {
        let repo = Some("unbound-ui/unbound-ui");
        assert!(is_url_allowed(
            "https://github.com/unbound-ui/unbound-ui/pull/2857",
            repo
        ));
        assert!(is_url_allowed(
            "https://www.github.com/unbound-ui/unbound-ui/commit/abc123",
            repo
        ));
        assert!(!is_url_allowed(
            "https://evil.example/unbound-ui/unbound-ui/pull/123",
            repo
        ));
        assert!(!is_url_allowed(
            "https://github.com/other/repo/pull/123?next=/unbound-ui/unbound-ui/",
            repo
        ));
        assert!(!is_url_allowed(
            "https://user@github.com/unbound-ui/unbound-ui/pull/123",
            repo
        ));
        assert!(!is_url_allowed(
            "https://github.com/unbound-ui/unbound-ui/pull/123\nInjected",
            repo
        ));
        assert!(!is_url_allowed("https://", repo));
    }
}
