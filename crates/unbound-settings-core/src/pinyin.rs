//! lang-allow: 纯内存中文拼音、六套主流双拼与首字母检索匹配引擎（含常用汉字拼音表）
//! 纯内存中文检索匹配引擎（[`PinyinMatcher`]）。
//!
//! 零磁盘 I/O、零外部词典依赖，支持：
//! - 英文/ASCII 大小写不敏感子串与前缀匹配；
//! - 中文原文子串匹配；
//! - 全拼匹配（连续或空格分隔，如 `"waiguan"` 命中 `"外观"`）；
//! - 6 套主流双拼方案（微软、小鹤、自然码、搜狗、智能 ABC、紫光）；
//! - 拼音首字母缩写匹配（如 `"kjj"` 命中 `"快捷键"`）。

use serde::{Deserialize, Serialize};

use crate::model::ShuangpinScheme;

/// 单次拼音/双拼回溯匹配步数上限，防止极端多音字长串触发指数级回溯。
const MAX_MATCH_STEPS: usize = 4096;

/// 拼音检索配置开关。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinyinSearchConfig {
    /// 启用全拼匹配。
    pub enable_quanpin: bool,
    /// 启用双拼匹配。
    pub enable_shuangpin: bool,
    /// 当前启用的双拼方案。
    pub shuangpin_scheme: ShuangpinScheme,
    /// 启用拼音首字母缩写匹配。
    pub enable_initials: bool,
}

impl Default for PinyinSearchConfig {
    fn default() -> Self {
        Self {
            enable_quanpin: true,
            enable_shuangpin: false,
            shuangpin_scheme: ShuangpinScheme::Microsoft,
            enable_initials: true,
        }
    }
}

/// 匹配命中类型（按相关性优先级排列）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MatchKind {
    /// 精确相等（忽略大小写）。
    Exact,
    /// 原文前缀命中（英文或中文）。
    DirectPrefix,
    /// 原文子串命中（英文或中文）。
    DirectSubstring,
    /// 全拼命中。
    Quanpin,
    /// 双拼命中。
    Shuangpin,
    /// 拼音首字母命中。
    Initials,
}

/// 单次匹配结果与相关性分值（分值越高越靠前）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MatchResult {
    /// 命中方式。
    pub kind: MatchKind,
    /// 相关性分值（`0..=1000`）。
    pub score: u32,
}

/// 候选文本单字符读音（零 per-char 堆分配）。
#[derive(Copy, Clone)]
enum CharReading {
    Hanzi(&'static [&'static str]),
    Ascii(u8),
}

/// 栈上最多容纳 2 组双拼两键码（例如微软/搜狗 `ing` 同时兼容 `;` 与 `y`），零堆分配。
#[derive(Copy, Clone, Default)]
struct SmallShuangpinCodes {
    items: [[u8; 2]; 2],
    len: usize,
}

impl SmallShuangpinCodes {
    #[inline]
    fn push(&mut self, a: u8, b: u8) {
        let pair = [a, b];
        if self.len < 2 && !self.items[..self.len].contains(&pair) {
            self.items[self.len] = pair;
            self.len += 1;
        }
    }

    #[inline]
    fn as_slice(&self) -> &[[u8; 2]] {
        &self.items[..self.len]
    }
}

/// 纯内存中文拼音/双拼/首字母匹配器。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PinyinMatcher {
    config: PinyinSearchConfig,
}

impl PinyinMatcher {
    /// 使用指定配置构造匹配器。
    #[must_use]
    pub const fn new(config: PinyinSearchConfig) -> Self {
        Self { config }
    }

    /// 返回当前匹配配置。
    #[must_use]
    pub const fn config(&self) -> PinyinSearchConfig {
        self.config
    }

    /// 将单个全拼音节（如 `"shuang"`, `"pin"`, `"an"`, `"lv"`）编码为指定双拼方案的两键码。
    ///
    /// 返回所有合法的双拼编码变体（例如微软/搜狗方案中 `ing` 同时兼容 `;` 与 `y`）。
    #[must_use]
    pub fn encode_shuangpin_syllable(syllable: &str, scheme: ShuangpinScheme) -> Vec<String> {
        let trimmed = syllable.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let codes = if trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
            let lower = trimmed.to_ascii_lowercase();
            encode_shuangpin_lower(&lower, scheme)
        } else {
            encode_shuangpin_lower(trimmed, scheme)
        };
        let mut results = Vec::with_capacity(codes.len);
        for pair in codes.as_slice() {
            if let Ok(s) = std::str::from_utf8(pair) {
                results.push(s.to_owned());
            }
        }
        results
    }

    /// 判断 `query` 是否命中候选文本 `candidate`，并返回最佳 [`MatchResult`]。
    #[must_use]
    pub fn match_text(&self, candidate: &str, query: &str) -> Option<MatchResult> {
        let q_trim = query.trim();
        if q_trim.is_empty() {
            return None;
        }

        // 1. 原文精确 / 前缀 / 子串匹配（零堆分配快速路径）。
        if candidate.eq_ignore_ascii_case(q_trim) {
            return Some(MatchResult {
                kind: MatchKind::Exact,
                score: 1000,
            });
        }
        if starts_with_ignore_ascii_case(candidate, q_trim) {
            return Some(MatchResult {
                kind: MatchKind::DirectPrefix,
                score: 900,
            });
        }
        if contains_ignore_ascii_case(candidate, q_trim) {
            return Some(MatchResult {
                kind: MatchKind::DirectSubstring,
                score: 800,
            });
        }

        // 仅当查询由 ASCII 字母/分号/空格组成时才进入拼音/双拼/首字母匹配。
        let mut q_compact_buf = [0u8; 64];
        let mut q_compact_heap = Vec::new();
        let q_compact: &[u8] = if q_trim.len() <= q_compact_buf.len() {
            let mut len = 0usize;
            for &b in q_trim.as_bytes() {
                if b.is_ascii_whitespace() {
                    continue;
                }
                if !b.is_ascii_alphabetic() && b != b';' {
                    return None;
                }
                q_compact_buf[len] = b.to_ascii_lowercase();
                len += 1;
            }
            &q_compact_buf[..len]
        } else {
            q_compact_heap.reserve(q_trim.len());
            for &b in q_trim.as_bytes() {
                if b.is_ascii_whitespace() {
                    continue;
                }
                if !b.is_ascii_alphabetic() && b != b';' {
                    return None;
                }
                q_compact_heap.push(b.to_ascii_lowercase());
            }
            q_compact_heap.as_slice()
        };
        if q_compact.is_empty() {
            return None;
        }

        // 为候选文本的每个有效字符提取轻量读音引用（单一扁平 Vec，零 per-char 堆分配）。
        let char_readings = extract_candidate_readings(candidate);
        if char_readings.is_empty() {
            return None;
        }

        // 2. 全拼匹配（按字符边界前缀或连续子串匹配）。
        if self.config.enable_quanpin && matches_quanpin(&char_readings, q_compact) {
            return Some(MatchResult {
                kind: MatchKind::Quanpin,
                score: 700,
            });
        }

        // 3. 双拼匹配（6 套主流方案）。
        if self.config.enable_shuangpin
            && matches_shuangpin(&char_readings, q_compact, self.config.shuangpin_scheme)
        {
            return Some(MatchResult {
                kind: MatchKind::Shuangpin,
                score: 650,
            });
        }

        // 4. 拼音首字母匹配。
        if self.config.enable_initials && matches_initials(&char_readings, q_compact) {
            return Some(MatchResult {
                kind: MatchKind::Initials,
                score: 600,
            });
        }

        None
    }
}

#[inline]
fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    hb.len() >= nb.len() && hb[..nb.len()].eq_ignore_ascii_case(nb)
}

#[inline]
fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() {
        return true;
    }
    if nb.len() > hb.len() {
        return false;
    }
    // 仅在 UTF-8 字符边界起始位置做字节窗口比对，零分配且严格 UTF-8 安全。
    let max_start = hb.len() - nb.len();
    for (byte_idx, _) in haystack.char_indices() {
        if byte_idx > max_start {
            break;
        }
        if hb[byte_idx..byte_idx + nb.len()].eq_ignore_ascii_case(nb) {
            return true;
        }
    }
    false
}

/// 将候选文本拆分为每个有效字符的轻量读音（零 per-char 堆分配）。
fn extract_candidate_readings(candidate: &str) -> Vec<CharReading> {
    let mut out = Vec::with_capacity(candidate.chars().count().min(64));
    for ch in candidate.chars() {
        if let Some(readings) = lookup_hanzi_pinyin(ch) {
            out.push(CharReading::Hanzi(readings));
        } else if ch.is_ascii_alphanumeric() {
            out.push(CharReading::Ascii(ch.to_ascii_lowercase() as u8));
        }
    }
    out
}

fn matches_quanpin(readings: &[CharReading], query: &[u8]) -> bool {
    for start in 0..readings.len() {
        let mut budget = MAX_MATCH_STEPS;
        if match_quanpin_from(readings, start, query, &mut budget) {
            return true;
        }
    }
    false
}

fn match_quanpin_from(
    readings: &[CharReading],
    idx: usize,
    remaining: &[u8],
    budget: &mut usize,
) -> bool {
    if remaining.is_empty() {
        return true;
    }
    if idx >= readings.len() || *budget == 0 {
        return false;
    }
    *budget -= 1;
    match readings[idx] {
        CharReading::Hanzi(variants) => {
            for &syllable in variants {
                let sb = syllable.as_bytes();
                if let Some(rest) = remaining.strip_prefix(sb)
                    && match_quanpin_from(readings, idx + 1, rest, budget)
                {
                    return true;
                }
                if sb.starts_with(remaining) {
                    return true;
                }
            }
            false
        }
        CharReading::Ascii(b) => {
            if let Some(rest) = remaining.strip_prefix(&[b]) {
                match_quanpin_from(readings, idx + 1, rest, budget)
            } else {
                false
            }
        }
    }
}

fn matches_shuangpin(readings: &[CharReading], query: &[u8], scheme: ShuangpinScheme) -> bool {
    for start in 0..readings.len() {
        let mut budget = MAX_MATCH_STEPS;
        if match_shuangpin_from(readings, start, query, scheme, &mut budget) {
            return true;
        }
    }
    false
}

fn match_shuangpin_from(
    readings: &[CharReading],
    idx: usize,
    remaining: &[u8],
    scheme: ShuangpinScheme,
    budget: &mut usize,
) -> bool {
    if remaining.is_empty() {
        return true;
    }
    if idx >= readings.len() || *budget == 0 {
        return false;
    }
    *budget -= 1;
    match readings[idx] {
        CharReading::Hanzi(variants) => {
            for &syllable in variants {
                let codes = encode_shuangpin_lower(syllable, scheme);
                for pair in codes.as_slice() {
                    if let Some(rest) = remaining.strip_prefix(pair.as_slice())
                        && match_shuangpin_from(readings, idx + 1, rest, scheme, budget)
                    {
                        return true;
                    }
                    if pair.starts_with(remaining) {
                        return true;
                    }
                }
            }
            false
        }
        CharReading::Ascii(b) => {
            let single = [b];
            if let Ok(s) = std::str::from_utf8(&single) {
                let codes = encode_shuangpin_lower(s, scheme);
                for pair in codes.as_slice() {
                    if let Some(rest) = remaining.strip_prefix(pair.as_slice())
                        && match_shuangpin_from(readings, idx + 1, rest, scheme, budget)
                    {
                        return true;
                    }
                    if pair.starts_with(remaining) {
                        return true;
                    }
                }
            }
            false
        }
    }
}

fn matches_initials(readings: &[CharReading], query: &[u8]) -> bool {
    for start in 0..readings.len() {
        let mut budget = MAX_MATCH_STEPS;
        if match_initials_from(readings, start, query, &mut budget) {
            return true;
        }
    }
    false
}

fn match_initials_from(
    readings: &[CharReading],
    idx: usize,
    remaining: &[u8],
    budget: &mut usize,
) -> bool {
    if remaining.is_empty() {
        return true;
    }
    if idx >= readings.len() || *budget == 0 {
        return false;
    }
    *budget -= 1;
    let first = remaining[0];
    let rest = &remaining[1..];
    match readings[idx] {
        CharReading::Hanzi(variants) => {
            for &syllable in variants {
                if syllable.as_bytes().first() == Some(&first)
                    && match_initials_from(readings, idx + 1, rest, budget)
                {
                    return true;
                }
            }
            false
        }
        CharReading::Ascii(b) => b == first && match_initials_from(readings, idx + 1, rest, budget),
    }
}

/// 拆分全拼音节为 `(声母, 韵母)`（纯 UTF-8 安全，零字节索引切片）。
fn split_pinyin_syllable(syllable: &str) -> (&str, &str) {
    for digraph in ["zh", "ch", "sh"] {
        if let Some(rest) = syllable.strip_prefix(digraph) {
            return (digraph, rest);
        }
    }
    for single in [
        "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x", "r", "z", "c", "s",
        "y", "w",
    ] {
        if let Some(rest) = syllable.strip_prefix(single) {
            return (single, rest);
        }
    }
    ("", syllable)
}

fn encode_shuangpin_lower(lower: &str, scheme: ShuangpinScheme) -> SmallShuangpinCodes {
    let mut out = SmallShuangpinCodes::default();
    if lower.is_empty() {
        return out;
    }
    let (initial, final_part) = split_pinyin_syllable(lower);
    if initial.is_empty() {
        return encode_zero_initial(lower, scheme);
    }
    let Some(init_key) = map_initial(initial, scheme) else {
        return out;
    };
    if !init_key.is_ascii() {
        return out;
    }
    let init_byte = init_key as u8;
    for &fk in map_final(final_part, scheme) {
        if fk.is_ascii() {
            out.push(init_byte, fk as u8);
        }
    }
    out
}

fn map_initial(initial: &str, scheme: ShuangpinScheme) -> Option<char> {
    match initial {
        "zh" => Some(match scheme {
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 'v',
            ShuangpinScheme::SmartAbc => 'a',
            ShuangpinScheme::Ziguang => 'u',
        }),
        "ch" => Some(match scheme {
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 'i',
            ShuangpinScheme::SmartAbc => 'e',
            ShuangpinScheme::Ziguang => 'a',
        }),
        "sh" => Some(match scheme {
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 'u',
            ShuangpinScheme::SmartAbc => 'v',
            ShuangpinScheme::Ziguang => 'i',
        }),
        other => other.chars().next(),
    }
}

fn map_final(final_part: &str, scheme: ShuangpinScheme) -> &'static [char] {
    match final_part {
        "a" => &['a'],
        "o" | "uo" => &['o'],
        "e" => &['e'],
        "i" => &['i'],
        "u" => &['u'],
        "v" | "ü" => &['v'],
        "ai" => match scheme {
            ShuangpinScheme::Xiaohe => &['d'],
            ShuangpinScheme::Ziguang => &['p'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['l'],
        },
        "ei" => match scheme {
            ShuangpinScheme::Xiaohe => &['w'],
            ShuangpinScheme::SmartAbc => &['q'],
            ShuangpinScheme::Ziguang => &['k'],
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => {
                &['z']
            }
        },
        "ui" => match scheme {
            ShuangpinScheme::SmartAbc => &['m'],
            ShuangpinScheme::Ziguang => &['n'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => &['v'],
        },
        "ao" => match scheme {
            ShuangpinScheme::Xiaohe => &['c'],
            ShuangpinScheme::Ziguang => &['q'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['k'],
        },
        "ou" => match scheme {
            ShuangpinScheme::Xiaohe | ShuangpinScheme::Ziguang => &['z'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['b'],
        },
        "iu" => match scheme {
            ShuangpinScheme::SmartAbc => &['r'],
            ShuangpinScheme::Ziguang => &['j'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => &['q'],
        },
        "ie" => match scheme {
            ShuangpinScheme::Xiaohe => &['p'],
            ShuangpinScheme::Ziguang => &['d'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['x'],
        },
        "ve" | "ue" => match scheme {
            ShuangpinScheme::SmartAbc => &['m'],
            ShuangpinScheme::Ziguang => &['n'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => &['t'],
        },
        "er" => match scheme {
            ShuangpinScheme::Ziguang => &['j'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['r'],
        },
        "an" => match scheme {
            ShuangpinScheme::Ziguang => &['r'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['j'],
        },
        "en" => match scheme {
            ShuangpinScheme::Ziguang => &['w'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['f'],
        },
        "in" => match scheme {
            ShuangpinScheme::Xiaohe => &['b'],
            ShuangpinScheme::SmartAbc => &['c'],
            ShuangpinScheme::Ziguang => &['y'],
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => {
                &['n']
            }
        },
        "un" => match scheme {
            ShuangpinScheme::Xiaohe => &['y'],
            ShuangpinScheme::SmartAbc => &['n'],
            ShuangpinScheme::Ziguang => &['m'],
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => {
                &['p']
            }
        },
        "ang" => match scheme {
            ShuangpinScheme::Ziguang => &['s'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['h'],
        },
        "eng" => match scheme {
            ShuangpinScheme::Ziguang => &['t'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['g'],
        },
        "ing" => match scheme {
            ShuangpinScheme::Microsoft | ShuangpinScheme::Sogou => &[';', 'y'],
            ShuangpinScheme::Xiaohe => &['k'],
            ShuangpinScheme::Ziranma | ShuangpinScheme::SmartAbc => &['y'],
            ShuangpinScheme::Ziguang => &[';'],
        },
        "ong" | "iong" => match scheme {
            ShuangpinScheme::Ziguang => &['h'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => &['s'],
        },
        "ia" | "ua" => match scheme {
            ShuangpinScheme::Xiaohe | ShuangpinScheme::Ziguang => &['x'],
            ShuangpinScheme::SmartAbc => &['d'],
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => {
                &['w']
            }
        },
        "ian" => match scheme {
            ShuangpinScheme::SmartAbc => &['w'],
            ShuangpinScheme::Ziguang => &['f'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => &['m'],
        },
        "iang" | "uang" => match scheme {
            ShuangpinScheme::Xiaohe => &['l'],
            ShuangpinScheme::SmartAbc => &['t'],
            ShuangpinScheme::Ziguang => &['g'],
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => {
                &['d']
            }
        },
        "iao" => match scheme {
            ShuangpinScheme::Xiaohe => &['n'],
            ShuangpinScheme::SmartAbc => &['z'],
            ShuangpinScheme::Ziguang => &['b'],
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => {
                &['c']
            }
        },
        "uai" => match scheme {
            ShuangpinScheme::Xiaohe => &['k'],
            ShuangpinScheme::SmartAbc => &['c'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::Ziguang => &['y'],
        },
        "uan" => match scheme {
            ShuangpinScheme::SmartAbc => &['p'],
            ShuangpinScheme::Ziguang => &['l'],
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => &['r'],
        },
        _ => &[],
    }
}

fn encode_zero_initial(syllable: &str, scheme: ShuangpinScheme) -> SmallShuangpinCodes {
    let mut out = SmallShuangpinCodes::default();
    match scheme {
        ShuangpinScheme::Xiaohe | ShuangpinScheme::Ziranma => match syllable {
            "a" => out.push(b'a', b'a'),
            "e" => out.push(b'e', b'e'),
            "o" => out.push(b'o', b'o'),
            "ai" | "an" | "ao" | "ei" | "en" | "er" | "ou" => {
                let bytes = syllable.as_bytes();
                if bytes.len() == 2 {
                    out.push(bytes[0], bytes[1]);
                }
            }
            "ang" => out.push(b'a', b'h'),
            "eng" => out.push(b'e', b'g'),
            _ => {}
        },
        ShuangpinScheme::Microsoft
        | ShuangpinScheme::Sogou
        | ShuangpinScheme::SmartAbc
        | ShuangpinScheme::Ziguang => {
            for &fk in map_final(syllable, scheme) {
                if fk.is_ascii() {
                    out.push(b'o', fk as u8);
                }
            }
        }
    }
    out
}

/// 常用设置与桌面界面汉字拼音映射表（纯内存零 I/O，支持常见多音字）。
fn lookup_hanzi_pinyin(ch: char) -> Option<&'static [&'static str]> {
    let readings: &'static [&'static str] = match ch {
        '外' => &["wai"],
        '观' => &["guan"],
        '主' => &["zhu"],
        '题' => &["ti"],
        '浅' => &["qian"],
        '色' => &["se"],
        '深' => &["shen"],
        '高' => &["gao"],
        '对' => &["dui"],
        '比' => &["bi"],
        '度' => &["du"],
        '跟' => &["gen"],
        '随' => &["sui"],
        '系' => &["xi"],
        '统' => &["tong"],
        '表' => &["biao"],
        '面' => &["mian"],
        '材' => &["cai"],
        '质' => &["zhi"],
        '强' => &["qiang"],
        '调' => &["diao", "tiao"],
        '标' => &["biao"],
        '栏' => &["lan"],
        '圆' => &["yuan"],
        '角' => &["jiao"],
        '框' => &["kuang"],
        '焦' => &["jiao"],
        '点' => &["dian"],
        '动' => &["dong"],
        '画' => &["hua"],
        '效' => &["xiao"],
        '果' => &["guo"],
        '背' => &["bei"],
        '景' => &["jing"],
        '壁' => &["bi"],
        '纸' => &["zhi"],
        '图' => &["tu"],
        '片' => &["pian"],
        '纯' => &["chun"],
        '幻' => &["huan"],
        '灯' => &["deng"],
        '视' => &["shi"],
        '频' => &["pin"],
        '模' => &["mo"],
        '糊' => &["hu"],
        '透' => &["tou"],
        '明' => &["ming"],
        '显' => &["xian"],
        '示' => &["shi"],
        '缩' => &["suo"],
        '放' => &["fang"],
        '字' => &["zi"],
        '体' => &["ti"],
        '等' => &["deng"],
        '宽' => &["kuan"],
        '号' => &["hao"],
        '语' => &["yu"],
        '言' => &["yan"],
        '区' => &["qu"],
        '域' => &["yu"],
        '日' => &["ri"],
        '期' => &["qi"],
        '时' => &["shi"],
        '间' => &["jian"],
        '格' => &["ge"],
        '式' => &["shi"],
        '工' => &["gong"],
        '作' => &["zuo"],
        '会' => &["hui"],
        '话' => &["hua"],
        '恢' => &["hui"],
        '复' => &["fu"],
        '签' => &["qian"],
        '页' => &["ye"],
        '垂' => &["chui"],
        '直' => &["zhi"],
        '悬' => &["xuan"],
        '停' => &["ting"],
        '预' => &["yu"],
        '览' => &["lan"],
        '欢' => &["huan"],
        '迎' => &["ying"],
        '输' => &["shu"],
        '入' => &["ru"],
        '搜' => &["sou"],
        '索' => &["suo"],
        '滚' => &["gun"],
        '轮' => &["lun"],
        '倍' => &["bei"],
        '率' => &["lv"],
        '鼠' => &["shu"],
        '拖' => &["tuo"],
        '拽' => &["zhuai"],
        '单' => &["dan"],
        '击' => &["ji"],
        '冷' => &["leng"],
        '却' => &["que"],
        '右' => &["you"],
        '键' => &["jian"],
        '菜' => &["cai"],
        '拼' => &["pin"],
        '音' => &["yin"],
        '全' => &["quan"],
        '双' => &["shuang"],
        '首' => &["shou"],
        '母' => &["mu"],
        '快' => &["kuai"],
        '捷' => &["jie"],
        '冲' => &["chong"],
        '突' => &["tu"],
        '录' => &["lu"],
        '制' => &["zhi"],
        '网' => &["wang"],
        '络' => &["luo"],
        '代' => &["dai"],
        '理' => &["li"],
        '镜' => &["jing"],
        '像' => &["xiang"],
        '超' => &["chao"],
        '密' => &["mi"],
        '码' => &["ma"],
        '端' => &["duan"],
        '口' => &["kou"],
        '提' => &["ti"],
        '行' => &["xing", "hang"],
        '为' => &["wei"],
        '窗' => &["chuang"],
        '关' => &["guan"],
        '闭' => &["bi"],
        '弹' => &["tan"],
        '决' => &["jue"],
        '策' => &["ce"],
        '加' => &["jia"],
        '载' => &["zai"],
        '延' => &["yan"],
        '迟' => &["chi"],
        '存' => &["cun"],
        '储' => &["chu"],
        '缓' => &["huan"],
        '目' => &["mu"],
        '清' => &["qing"],
        '数' => &["shu"],
        '据' => &["ju"],
        '根' => &["gen"],
        '迁' => &["qian"],
        '移' => &["yi"],
        '诊' => &["zhen"],
        '断' => &["duan"],
        '性' => &["xing"],
        '能' => &["neng"],
        '志' => &["zhi"],
        '级' => &["ji"],
        '别' => &["bie"],
        '遥' => &["yao"],
        '测' => &["ce"],
        '服' => &["fu"],
        '务' => &["wu"],
        '权' => &["quan"],
        '限' => &["xian"],
        '令' => &["ling"],
        '牌' => &["pai"],
        '鉴' => &["jian"],
        '隐' => &["yin"],
        '私' => &["si"],
        '保' => &["bao"],
        '护' => &["hu"],
        '开' => &["kai"],
        '机' => &["ji"],
        '自' => &["zi"],
        '启' => &["qi"],
        '托' => &["tuo"],
        '盘' => &["pan"],
        '安' => &["an"],
        '装' => &["zhuang"],
        '产' => &["chan"],
        '物' => &["wu"],
        '更' => &["geng"],
        '新' => &["xin"],
        '通' => &["tong"],
        '道' => &["dao"],
        '检' => &["jian"],
        '查' => &["cha"],
        '设' => &["she"],
        '置' => &["zhi"],
        '重' => &["chong", "zhong"],
        '默' => &["mo"],
        '认' => &["ren"],
        '导' => &["dao"],
        '出' => &["chu"],
        '脱' => &["tuo"],
        '敏' => &["min"],
        '软' => &["ruan"],
        '微' => &["wei"],
        '小' => &["xiao"],
        '鹤' => &["he"],
        '然' => &["ran"],
        '狗' => &["gou"],
        '智' => &["zhi"],
        '紫' => &["zi"],
        '光' => &["guang"],
        '与' => &["yu"],
        '和' => &["he"],
        '的' => &["de"],
        '中' => &["zhong"],
        '心' => &["xin"],
        '控' => &["kong"],
        '件' => &["jian"],
        '版' => &["ban"],
        '本' => &["ben"],
        '未' => &["wei"],
        '知' => &["zhi"],
        '段' => &["duan"],
        '告' => &["gao"],
        '警' => &["jing"],
        '文' => &["wen"],
        '路' => &["lu"],
        '径' => &["jing"],
        '配' => &["pei"],
        _ => return None,
    };
    Some(readings)
}
