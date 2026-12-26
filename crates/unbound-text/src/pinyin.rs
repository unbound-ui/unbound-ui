// lang-allow: 拼音检索引擎的汉字样本与文档用例，汉字是索引键

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::pinyin_data::{
    CJK_EXT_A_SYLLABLES, CJK_POLYPHONES, CJK_UNIFIED_SYLLABLES, INVALID_SYLLABLE,
    SINGLE_SYLLABLE_READINGS, SYLLABLE_STRS,
};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ShuangpinScheme {
    #[default]
    Xiaohe = 0,
    Natural = 1,
    Microsoft = 2,
    Sogou = 3,
    Ziguang = 4,
    SmartAbc = 5,
}

impl ShuangpinScheme {
    pub const ALL: [Self; 6] = [
        Self::Xiaohe,
        Self::Natural,
        Self::Microsoft,
        Self::Sogou,
        Self::Ziguang,
        Self::SmartAbc,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Xiaohe,
            1 => Self::Natural,
            2 => Self::Microsoft,
            3 => Self::Sogou,
            4 => Self::Ziguang,
            5 => Self::SmartAbc,
            _ => Self::Xiaohe,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Xiaohe => "小鹤双拼 (Xiaohe)",
            Self::Natural => "自然码 (Natural)",
            Self::Microsoft => "微软双拼 (Microsoft)",
            Self::Sogou => "搜狗双拼 (Sogou)",
            Self::Ziguang => "紫光双拼 (Ziguang)",
            Self::SmartAbc => "智能 ABC (SmartABC)",
        }
    }

    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Xiaohe => "Xiaohe",
            Self::Natural => "Natural",
            Self::Microsoft => "Microsoft",
            Self::Sogou => "Sogou",
            Self::Ziguang => "Ziguang",
            Self::SmartAbc => "SmartABC",
        }
    }

    #[must_use]
    pub fn encode_syllable(self, syllable: &str) -> Option<[u8; 2]> {
        if syllable.is_empty() {
            return None;
        }
        let zero = match self {
            Self::Xiaohe | Self::Natural => match syllable {
                "a" => Some(*b"aa"),
                "ai" => Some(*b"ai"),
                "an" => Some(*b"an"),
                "ang" => Some(*b"ah"),
                "ao" => Some(*b"ao"),
                "e" => Some(*b"ee"),
                "ei" => Some(*b"ei"),
                "en" => Some(*b"en"),
                "eng" => Some(*b"eg"),
                "er" => Some(*b"er"),
                "o" => Some(*b"oo"),
                "ou" => Some(*b"ou"),
                _ => None,
            },
            Self::Microsoft | Self::Sogou => match syllable {
                "a" => Some(*b"oa"),
                "ai" => Some(*b"ol"),
                "an" => Some(*b"oj"),
                "ang" => Some(*b"oh"),
                "ao" => Some(*b"ok"),
                "e" => Some(*b"oe"),
                "ei" => Some(*b"oz"),
                "en" => Some(*b"of"),
                "eng" => Some(*b"og"),
                "er" => Some(*b"or"),
                "o" => Some(*b"oo"),
                "ou" => Some(*b"ob"),
                _ => None,
            },
            Self::Ziguang => match syllable {
                "a" => Some(*b"oa"),
                "ai" => Some(*b"op"),
                "an" => Some(*b"or"),
                "ang" => Some(*b"os"),
                "ao" => Some(*b"oq"),
                "e" => Some(*b"oe"),
                "ei" => Some(*b"ok"),
                "en" => Some(*b"ow"),
                "eng" => Some(*b"ot"),
                "er" => Some(*b"oj"),
                "o" => Some(*b"oo"),
                "ou" => Some(*b"oz"),
                _ => None,
            },
            Self::SmartAbc => match syllable {
                "a" => Some(*b"oa"),
                "ai" => Some(*b"ol"),
                "an" => Some(*b"oj"),
                "ang" => Some(*b"oh"),
                "ao" => Some(*b"ok"),
                "e" => Some(*b"oe"),
                "ei" => Some(*b"oq"),
                "en" => Some(*b"of"),
                "eng" => Some(*b"og"),
                "er" => Some(*b"or"),
                "o" => Some(*b"oo"),
                "ou" => Some(*b"ob"),
                _ => None,
            },
        };
        if let Some(code) = zero {
            return Some(code);
        }

        let (ini_key, raw_final) = if let Some(rest) = syllable.strip_prefix("zh") {
            let k = match self {
                Self::Xiaohe | Self::Natural | Self::Microsoft | Self::Sogou => b'v',
                Self::Ziguang => b'u',
                Self::SmartAbc => b'a',
            };
            (k, rest)
        } else if let Some(rest) = syllable.strip_prefix("ch") {
            let k = match self {
                Self::Xiaohe | Self::Natural | Self::Microsoft | Self::Sogou => b'i',
                Self::Ziguang => b'a',
                Self::SmartAbc => b'e',
            };
            (k, rest)
        } else if let Some(rest) = syllable.strip_prefix("sh") {
            let k = match self {
                Self::Xiaohe | Self::Natural | Self::Microsoft | Self::Sogou => b'u',
                Self::Ziguang => b'i',
                Self::SmartAbc => b'v',
            };
            (k, rest)
        } else {
            let first = *syllable.as_bytes().first()?;
            if !first.is_ascii_lowercase() {
                return None;
            }
            (first, syllable.get(1..)?)
        };

        let fin = if raw_final == "ue" { "ve" } else { raw_final };

        let fin_key = match fin {
            "a" => b'a',
            "o" => b'o',
            "e" => b'e',
            "i" => b'i',
            "u" => b'u',
            "v" => b'v',
            "ai" => match self {
                Self::Xiaohe => b'd',
                Self::Ziguang => b'p',
                Self::Natural | Self::Microsoft | Self::Sogou | Self::SmartAbc => b'l',
            },
            "ei" => match self {
                Self::Xiaohe => b'w',
                Self::Ziguang => b'k',
                Self::SmartAbc => b'q',
                Self::Natural | Self::Microsoft | Self::Sogou => b'z',
            },
            "ui" => match self {
                Self::SmartAbc => b'm',
                _ => b'v',
            },
            "ao" => match self {
                Self::Xiaohe => b'c',
                Self::Ziguang => b'q',
                _ => b'k',
            },
            "ou" => match self {
                Self::Xiaohe | Self::Ziguang => b'z',
                _ => b'b',
            },
            "iu" => match self {
                Self::Ziguang => b'j',
                Self::SmartAbc => b'r',
                _ => b'q',
            },
            "ie" => match self {
                Self::Xiaohe => b'p',
                Self::Ziguang => b'd',
                _ => b'x',
            },
            "ve" => match self {
                Self::Microsoft | Self::Sogou => b'v',
                _ => b't',
            },
            "an" => match self {
                Self::Ziguang => b'r',
                _ => b'j',
            },
            "en" => match self {
                Self::Ziguang => b'w',
                _ => b'f',
            },
            "in" => match self {
                Self::Xiaohe => b'b',
                Self::Ziguang => b'y',
                Self::SmartAbc => b'c',
                _ => b'n',
            },
            "un" => match self {
                Self::Xiaohe => b'y',
                Self::Ziguang => b'm',
                Self::SmartAbc => b'n',
                _ => b'p',
            },
            "ang" => match self {
                Self::Ziguang => b's',
                _ => b'h',
            },
            "eng" => match self {
                Self::Ziguang => b't',
                _ => b'g',
            },
            "ing" => match self {
                Self::Xiaohe => b'k',
                _ => b'y',
            },
            "ong" | "iong" => match self {
                Self::Ziguang => b'h',
                _ => b's',
            },
            "ia" | "ua" => match self {
                Self::Xiaohe | Self::Ziguang => b'x',
                Self::SmartAbc => b'd',
                _ => b'w',
            },
            "iao" => match self {
                Self::Xiaohe => b'n',
                Self::Ziguang => b'b',
                Self::SmartAbc => b'z',
                _ => b'c',
            },
            "ian" => match self {
                Self::Ziguang => b'f',
                Self::SmartAbc => b'w',
                _ => b'm',
            },
            "iang" | "uang" => match self {
                Self::Xiaohe => b'l',
                Self::Ziguang => b'g',
                Self::SmartAbc => b't',
                _ => b'd',
            },
            "uo" => b'o',
            "uai" => match self {
                Self::Xiaohe => b'k',
                Self::SmartAbc => b'c',
                _ => b'y',
            },
            "uan" => match self {
                Self::Ziguang => b'l',
                Self::SmartAbc => b'p',
                _ => b'r',
            },
            _ => return None,
        };

        Some([ini_key, fin_key])
    }

    #[must_use]
    pub fn initial_key(self, syllable: &str) -> Option<char> {
        self.encode_syllable(syllable).map(|pair| pair[0] as char)
    }

    #[must_use]
    pub fn encode_text(self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            if let Some(&primary) = PinyinMatcher::readings(ch).first() {
                if let Some(pair) = self.encode_syllable(primary) {
                    out.push(pair[0] as char);
                    out.push(pair[1] as char);
                    continue;
                }
            }
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
        out
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PinyinConfig {
    pub shuangpin_scheme: ShuangpinScheme,
    pub enable_full_pinyin: bool,
    pub enable_shuangpin: bool,
    pub enable_full_initials: bool,
    pub enable_shuangpin_initials: bool,
}

impl Default for PinyinConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl PinyinConfig {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            shuangpin_scheme: ShuangpinScheme::Xiaohe,
            enable_full_pinyin: true,
            enable_shuangpin: true,
            enable_full_initials: true,
            enable_shuangpin_initials: true,
        }
    }

    #[must_use]
    pub const fn with_scheme(mut self, scheme: ShuangpinScheme) -> Self {
        self.shuangpin_scheme = scheme;
        self
    }

    #[must_use]
    pub const fn with_full_pinyin(mut self, enabled: bool) -> Self {
        self.enable_full_pinyin = enabled;
        self
    }

    #[must_use]
    pub const fn with_shuangpin(mut self, enabled: bool) -> Self {
        self.enable_shuangpin = enabled;
        self
    }

    #[must_use]
    pub const fn with_full_initials(mut self, enabled: bool) -> Self {
        self.enable_full_initials = enabled;
        self
    }

    #[must_use]
    pub const fn with_shuangpin_initials(mut self, enabled: bool) -> Self {
        self.enable_shuangpin_initials = enabled;
        self
    }

    const fn pack(self) -> u32 {
        let mut bits = (self.shuangpin_scheme as u32) & 0xFF;
        if self.enable_full_pinyin {
            bits |= 1 << 8;
        }
        if self.enable_shuangpin {
            bits |= 1 << 9;
        }
        if self.enable_full_initials {
            bits |= 1 << 10;
        }
        if self.enable_shuangpin_initials {
            bits |= 1 << 11;
        }
        bits
    }

    const fn unpack(bits: u32) -> Self {
        Self {
            shuangpin_scheme: ShuangpinScheme::from_index((bits & 0xFF) as usize),
            enable_full_pinyin: (bits & (1 << 8)) != 0,
            enable_shuangpin: (bits & (1 << 9)) != 0,
            enable_full_initials: (bits & (1 << 10)) != 0,
            enable_shuangpin_initials: (bits & (1 << 11)) != 0,
        }
    }
}

static GLOBAL_PINYIN_CONFIG: AtomicU32 = AtomicU32::new(PinyinConfig::new().pack());

static GLOBAL_PINYIN_EPOCH: AtomicU64 = AtomicU64::new(1);

#[must_use]
pub fn global_pinyin_config() -> PinyinConfig {
    PinyinConfig::unpack(GLOBAL_PINYIN_CONFIG.load(Ordering::Relaxed))
}

#[must_use]
pub fn global_pinyin_epoch() -> u64 {
    GLOBAL_PINYIN_EPOCH.load(Ordering::Relaxed)
}

pub fn set_global_pinyin_config(config: PinyinConfig) {
    GLOBAL_PINYIN_CONFIG.store(config.pack(), Ordering::Relaxed);
    GLOBAL_PINYIN_EPOCH.fetch_add(1, Ordering::Relaxed);
}

#[must_use]
pub fn global_shuangpin_scheme() -> ShuangpinScheme {
    global_pinyin_config().shuangpin_scheme
}

pub fn set_global_shuangpin_scheme(scheme: ShuangpinScheme) {
    let mut cfg = global_pinyin_config();
    cfg.shuangpin_scheme = scheme;
    set_global_pinyin_config(cfg);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinyinMatch {
    pub score: u32,
    pub char_ranges: Vec<(usize, usize)>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PinyinMatcher {
    config: Option<PinyinConfig>,
}

impl PinyinMatcher {
    #[must_use]
    pub const fn new() -> Self {
        Self { config: None }
    }

    #[must_use]
    pub const fn with_config(config: PinyinConfig) -> Self {
        Self {
            config: Some(config),
        }
    }

    #[must_use]
    pub const fn with_scheme(scheme: ShuangpinScheme) -> Self {
        Self {
            config: Some(PinyinConfig::new().with_scheme(scheme)),
        }
    }

    #[must_use]
    pub fn config(&self) -> PinyinConfig {
        self.config.unwrap_or_else(global_pinyin_config)
    }

    #[must_use]
    pub fn scheme(&self) -> ShuangpinScheme {
        self.config().shuangpin_scheme
    }

    pub fn set_config(&mut self, config: PinyinConfig) {
        self.config = Some(config);
    }

    pub fn set_scheme(&mut self, scheme: ShuangpinScheme) {
        let mut cfg = self.config();
        cfg.shuangpin_scheme = scheme;
        self.config = Some(cfg);
    }

    #[must_use]
    pub fn readings(ch: char) -> &'static [&'static str] {
        if ch == '〇' {
            return &["ling"];
        }
        if let Ok(idx) = CJK_POLYPHONES.binary_search_by_key(&ch, |&(c, _)| c) {
            return CJK_POLYPHONES[idx].1;
        }
        let cp = ch as u32;
        if (0x4E00..=0x9FFF).contains(&cp) {
            let syl_idx = CJK_UNIFIED_SYLLABLES[(cp - 0x4E00) as usize];
            if syl_idx != INVALID_SYLLABLE {
                return SINGLE_SYLLABLE_READINGS[syl_idx as usize];
            }
        }
        if (0x3400..=0x4DBF).contains(&cp) {
            let syl_idx = CJK_EXT_A_SYLLABLES[(cp - 0x3400) as usize];
            if syl_idx != INVALID_SYLLABLE {
                return SINGLE_SYLLABLE_READINGS[syl_idx as usize];
            }
        }
        &[]
    }

    #[must_use]
    pub fn primary_reading(ch: char) -> Option<&'static str> {
        let cp = ch as u32;
        if (0x4E00..=0x9FFF).contains(&cp) {
            let syl_idx = CJK_UNIFIED_SYLLABLES[(cp - 0x4E00) as usize];
            if syl_idx != INVALID_SYLLABLE {
                return Some(SYLLABLE_STRS[syl_idx as usize]);
            }
        }
        Self::readings(ch).first().copied()
    }

    #[must_use]
    pub fn shuangpin_codes(ch: char, scheme: ShuangpinScheme) -> Vec<[u8; 2]> {
        let mut out = Vec::new();
        for &py in Self::readings(ch) {
            if let Some(code) = scheme.encode_syllable(py) {
                if !out.contains(&code) {
                    out.push(code);
                }
            }
        }
        out
    }

    #[must_use]
    pub fn match_text(&self, text: &str, query: &str) -> Option<PinyinMatch> {
        let q_trimmed = query.trim();
        if q_trimmed.is_empty() {
            return Some(PinyinMatch {
                score: 100,
                char_ranges: Vec::new(),
            });
        }
        let cfg = self.config();
        let q_lower: String = q_trimmed.chars().flat_map(char::to_lowercase).collect();
        let text_chars: Vec<char> = text.chars().collect();
        let text_lower: Vec<char> = text
            .chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect();
        let q_chars: Vec<char> = q_lower.chars().collect();

        if q_chars.len() <= text_lower.len() {
            for start in 0..=(text_lower.len() - q_chars.len()) {
                if text_lower[start..start + q_chars.len()] == q_chars[..] {
                    let bonus = if start == 0 {
                        1000
                    } else {
                        800 - (start as u32).min(200)
                    };
                    return Some(PinyinMatch {
                        score: bonus,
                        char_ranges: vec![(start, start + q_chars.len())],
                    });
                }
            }
        }

        for start in 0..text_chars.len() {
            if let Some(end) = Self::match_from(&text_chars, start, &q_lower, cfg) {
                let is_prefix = start == 0;
                let span_len = (end - start).max(1);
                let base_score = if q_lower.len() > span_len {
                    if is_prefix { 700 } else { 550 }
                } else if is_prefix {
                    600
                } else {
                    450
                };
                return Some(PinyinMatch {
                    score: base_score - (start as u32).min(100),
                    char_ranges: vec![(start, end)],
                });
            }
        }

        if cfg.enable_full_initials || cfg.enable_shuangpin_initials {
            let mut matched_indices = Vec::new();
            let mut q_idx = 0;
            let mut pinyin_initial_hits = 0usize;
            for (c_idx, &ch) in text_chars.iter().enumerate() {
                if q_idx >= q_chars.len() {
                    break;
                }
                let target_q = q_chars[q_idx];
                let target_byte = target_q.is_ascii().then_some(target_q as u8);
                let readings = Self::readings(ch);
                let full_initial_hit = cfg.enable_full_initials
                    && readings
                        .iter()
                        .any(|py| py.as_bytes().first().copied() == target_byte);
                let shuangpin_initial_hit = cfg.enable_shuangpin_initials
                    && readings
                        .iter()
                        .any(|py| cfg.shuangpin_scheme.initial_key(py) == Some(target_q));
                let pinyin_hit = full_initial_hit || shuangpin_initial_hit;
                let at_word_start = c_idx == 0 || !text_chars[c_idx - 1].is_ascii_alphanumeric();
                let direct_hit = at_word_start && ch.to_lowercase().next() == Some(target_q);
                if pinyin_hit || direct_hit {
                    matched_indices.push(c_idx);
                    q_idx += 1;
                    if pinyin_hit {
                        pinyin_initial_hits += 1;
                    }
                }
            }
            if q_idx == q_chars.len() && pinyin_initial_hits > 0 {
                return Some(PinyinMatch {
                    score: 300,
                    char_ranges: coalesce_indices(&matched_indices),
                });
            }
        }

        None
    }

    fn match_from(
        chars: &[char],
        char_idx: usize,
        remaining_query: &str,
        cfg: PinyinConfig,
    ) -> Option<usize> {
        if remaining_query.is_empty() {
            return Some(char_idx);
        }
        if char_idx >= chars.len() {
            return None;
        }
        let ch = chars[char_idx];

        let mut buf = [0u8; 4];
        let lower_ch = ch.to_lowercase().next().unwrap_or(ch);
        let ch_str: &str = lower_ch.encode_utf8(&mut buf);
        if let Some(rest) = remaining_query.strip_prefix(ch_str) {
            if let Some(end) = Self::match_from(chars, char_idx + 1, rest, cfg) {
                return Some(end);
            }
        }

        let readings = Self::readings(ch);
        if readings.is_empty() {
            return None;
        }

        if cfg.enable_full_pinyin {
            for &py in readings {
                if let Some(rest) = remaining_query.strip_prefix(py) {
                    if let Some(end) = Self::match_from(chars, char_idx + 1, rest, cfg) {
                        return Some(end);
                    }
                }
                if py.starts_with(remaining_query) {
                    return Some(char_idx + 1);
                }
            }
        }

        if cfg.enable_shuangpin {
            for &py in readings {
                if let Some(pair) = cfg.shuangpin_scheme.encode_syllable(py) {
                    let sp_str = core::str::from_utf8(&pair).unwrap_or("");
                    if !sp_str.is_empty() {
                        if let Some(rest) = remaining_query.strip_prefix(sp_str) {
                            if let Some(end) = Self::match_from(chars, char_idx + 1, rest, cfg) {
                                return Some(end);
                            }
                        }
                        if sp_str.starts_with(remaining_query) {
                            return Some(char_idx + 1);
                        }
                    }
                    if matches!(
                        cfg.shuangpin_scheme,
                        ShuangpinScheme::Microsoft
                            | ShuangpinScheme::Sogou
                            | ShuangpinScheme::Ziguang
                    ) && py.ends_with("ing")
                    {
                        let alt_pair = [pair[0], b';'];
                        if let Ok(alt_str) = core::str::from_utf8(&alt_pair) {
                            if let Some(rest) = remaining_query.strip_prefix(alt_str) {
                                if let Some(end) = Self::match_from(chars, char_idx + 1, rest, cfg)
                                {
                                    return Some(end);
                                }
                            }
                        }
                    }
                }
            }
        }

        if cfg.enable_full_initials {
            for &py in readings {
                if let Some(&first_byte) = py.as_bytes().first() {
                    let first_char = first_byte as char;
                    if let Some(rest) = remaining_query.strip_prefix(first_char) {
                        if let Some(end) = Self::match_from(chars, char_idx + 1, rest, cfg) {
                            return Some(end);
                        }
                    }
                }
            }
        }

        if cfg.enable_shuangpin_initials {
            for &py in readings {
                if let Some(ini_char) = cfg.shuangpin_scheme.initial_key(py) {
                    if let Some(rest) = remaining_query.strip_prefix(ini_char) {
                        if let Some(end) = Self::match_from(chars, char_idx + 1, rest, cfg) {
                            return Some(end);
                        }
                    }
                }
            }
        }

        None
    }
}

fn coalesce_indices(indices: &[usize]) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for &idx in indices {
        if let Some(last) = ranges.last_mut() {
            if last.1 == idx {
                last.1 = idx + 1;
                continue;
            }
        }
        ranges.push((idx, idx + 1));
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_all_20992_unified_cjk_ideographs_and_rare_chars() {
        for cp in 0x4E00u32..=0x9FFF {
            let ch = char::from_u32(cp).unwrap();
            let readings = PinyinMatcher::readings(ch);
            assert!(
                !readings.is_empty(),
                "character U+{cp:04X} ({ch}) must have at least one pinyin reading"
            );
        }
        let matcher = PinyinMatcher::with_config(PinyinConfig::new());
        assert!(matcher.match_text("魑魅魍魉", "chimeiwangliang").is_some());
        assert!(matcher.match_text("魑魅魍魉", "cmwl").is_some());
        assert!(matcher.match_text("饕餮盛宴", "taotieshengyan").is_some());
        assert!(
            matcher
                .match_text("鑫森淼焱垚", "xinsenmiaoyanyao")
                .is_some()
        );
    }

    #[test]
    fn full_pinyin_and_initialism_match_chinese_terms() {
        let matcher = PinyinMatcher::with_config(PinyinConfig::new());

        let m1 = matcher
            .match_text("着色器管线", "zhuoseqi")
            .expect("full pinyin");
        assert_eq!(m1.char_ranges, vec![(0, 3)]);

        let m2 = matcher
            .match_text("着色器管线", "zsqgx")
            .expect("initialism");
        assert_eq!(m2.char_ranges, vec![(0, 5)]);

        assert!(matcher.match_text("重命名文件", "chongming").is_some());
        assert!(matcher.match_text("重命名文件", "cmmwj").is_some());
        assert!(matcher.match_text("重要材质球", "zhongyaoczq").is_some());
    }

    #[test]
    fn xiaohe_shuangpin_is_default_and_matches_codes_and_initials() {
        let matcher = PinyinMatcher::with_config(PinyinConfig::new());
        assert_eq!(matcher.scheme(), ShuangpinScheme::Xiaohe);

        assert!(matcher.match_text("着色器管线", "voseqi").is_some());
        assert!(matcher.match_text("着色器管线", "veseqi").is_some());
        let sp_init = matcher
            .match_text("着色器管线", "vsqgx")
            .expect("xiaohe shuangpin initialism");
        assert_eq!(sp_init.char_ranges, vec![(0, 5)]);

        let czq = matcher
            .match_text("材质球_PBR", "cdviqq")
            .expect("xiaohe cdviqq");
        assert_eq!(czq.char_ranges, vec![(0, 3)]);

        assert!(matcher.match_text("重命名文件", "ismkmk").is_some());
        assert!(matcher.match_text("重命名文件", "immwj").is_some());
    }

    #[test]
    fn runtime_switching_across_all_six_shuangpin_schemes_works() {
        let mut matcher = PinyinMatcher::with_config(PinyinConfig::new());

        matcher.set_scheme(ShuangpinScheme::Natural);
        assert!(matcher.match_text("材质球", "clviqq").is_some());

        matcher.set_scheme(ShuangpinScheme::Microsoft);
        assert!(matcher.match_text("安全策略", "ojqrcelv").is_some());

        matcher.set_scheme(ShuangpinScheme::Sogou);
        assert!(matcher.match_text("安定", "ojdy").is_some());
        assert!(matcher.match_text("安定", "ojd;").is_some());

        matcher.set_scheme(ShuangpinScheme::Ziguang);
        assert!(matcher.match_text("着色器", "uoseqi").is_some());
        assert!(matcher.match_text("着色器", "usq").is_some());

        matcher.set_scheme(ShuangpinScheme::SmartAbc);
        assert!(matcher.match_text("着色器", "aoseqi").is_some());
        assert!(matcher.match_text("着色器", "asq").is_some());

        set_global_shuangpin_scheme(ShuangpinScheme::Ziguang);
        let global_matcher = PinyinMatcher::new();
        assert_eq!(global_matcher.scheme(), ShuangpinScheme::Ziguang);
        assert!(global_matcher.match_text("着色器", "uoseqi").is_some());
        set_global_shuangpin_scheme(ShuangpinScheme::Xiaohe);
        assert_eq!(global_shuangpin_scheme(), ShuangpinScheme::Xiaohe);
    }

    #[test]
    fn direct_substring_scores_higher_than_pinyin() {
        let matcher = PinyinMatcher::new();
        let direct = matcher.match_text("材质球_PBR", "材质").unwrap();
        let pinyin = matcher.match_text("材质球_PBR", "caizhi").unwrap();
        assert!(direct.score > pinyin.score);
        assert_eq!(direct.char_ranges, vec![(0, 2)]);
    }
}
