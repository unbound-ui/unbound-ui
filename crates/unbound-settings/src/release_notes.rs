use super::state::ReleaseNotesGroup;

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

#[must_use]
pub fn sanitize_release_notes_line(
    raw_line: &str,
    allowed_release_repo: Option<&str>,
) -> Option<String> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || is_full_changelog_or_compare_line(trimmed) {
        return None;
    }

    let no_images = strip_markdown_images(trimmed);
    let no_html = strip_html_tags(&no_images);
    let links_cleaned = sanitize_markdown_links(&no_html, allowed_release_repo);
    let urls_cleaned = sanitize_bare_urls(&links_cleaned, allowed_release_repo);
    let handles_cleaned = strip_at_handles(&urls_cleaned);
    let pr_nums_cleaned = strip_parenthesized_issue_numbers(&handles_cleaned);
    let normalized = normalize_whitespace_and_tail(&pr_nums_cleaned);

    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

fn is_full_changelog_or_compare_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("full changelog") || lower.contains("/compare/")
}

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

fn strip_bullet_prefix(line: &str) -> &str {
    for prefix in ["- ", "* ", "+ ", "\u{2022} "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    line
}

fn sanitize_heading(heading: &str) -> String {
    let no_html = strip_html_tags(heading);
    normalize_whitespace_and_tail(&no_html)
}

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
                out.pop();
            }
        } else {
            out.push(tok);
        }
    }
    out.join(" ")
}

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
