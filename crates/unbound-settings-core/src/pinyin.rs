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
        let lower = syllable.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return Vec::new();
        }
        let (initial, final_part) = split_pinyin_syllable(&lower);

        if initial.is_empty() {
            // 零声母音节处理。
            return encode_zero_initial(&lower, scheme);
        }

        let Some(init_key) = map_initial(initial, scheme) else {
            return Vec::new();
        };
        let final_keys = map_final(final_part, scheme);
        let mut results = Vec::with_capacity(final_keys.len());
        for fk in final_keys {
            let mut code = String::with_capacity(2);
            code.push(init_key);
            code.push(fk);
            results.push(code);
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
        let c_lower = candidate.to_ascii_lowercase();
        let q_lower = q_trim.to_ascii_lowercase();

        // 1. 原文精确 / 前缀 / 子串匹配（兼容英文与中文原文）。
        if c_lower == q_lower {
            return Some(MatchResult {
                kind: MatchKind::Exact,
                score: 1000,
            });
        }
        if c_lower.starts_with(&q_lower) {
            return Some(MatchResult {
                kind: MatchKind::DirectPrefix,
                score: 900,
            });
        }
        if c_lower.contains(&q_lower) {
            return Some(MatchResult {
                kind: MatchKind::DirectSubstring,
                score: 800,
            });
        }

        // 仅当查询由 ASCII 字母/分号/空格组成时才进入拼音/双拼/首字母匹配。
        let q_compact: String = q_lower
            .chars()
            .filter(|ch| !ch.is_ascii_whitespace())
            .collect();
        if q_compact.is_empty()
            || !q_compact
                .chars()
                .all(|ch| ch.is_ascii_alphabetic() || ch == ';')
        {
            return None;
        }

        // 为候选文本的每个字符提取拼音变体序列。
        let char_readings = extract_candidate_readings(candidate);
        if char_readings.is_empty() {
            return None;
        }

        // 2. 全拼匹配（按字符边界前缀或连续子串匹配）。
        if self.config.enable_quanpin
            && matches_syllable_stream(&char_readings, &q_compact, |s| vec![s.to_owned()])
        {
            return Some(MatchResult {
                kind: MatchKind::Quanpin,
                score: 700,
            });
        }

        // 3. 双拼匹配（6 套主流方案）。
        if self.config.enable_shuangpin {
            let scheme = self.config.shuangpin_scheme;
            if matches_syllable_stream(&char_readings, &q_compact, |s| {
                Self::encode_shuangpin_syllable(s, scheme)
            }) {
                return Some(MatchResult {
                    kind: MatchKind::Shuangpin,
                    score: 650,
                });
            }
        }

        // 4. 拼音首字母匹配。
        if self.config.enable_initials
            && matches_syllable_stream(&char_readings, &q_compact, |s| {
                s.chars()
                    .next()
                    .map(|c| vec![c.to_string()])
                    .unwrap_or_default()
            })
        {
            return Some(MatchResult {
                kind: MatchKind::Initials,
                score: 600,
            });
        }

        None
    }
}

/// 将候选文本拆分为每个有效字符的候选读音切片（汉字返回多音字列表，ASCII 字母返回单字符）。
fn extract_candidate_readings(candidate: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for ch in candidate.chars() {
        if let Some(readings) = lookup_hanzi_pinyin(ch) {
            out.push(readings.iter().map(|s| (*s).to_owned()).collect());
        } else if ch.is_ascii_alphanumeric() {
            out.push(vec![ch.to_ascii_lowercase().to_string()]);
        }
    }
    out
}

/// 在多音字读音流中尝试从任意起始字符位置连续匹配查询字符串 `query`。
///
/// 支持最后一个音节的前缀匹配（例如 `"waigu"` 匹配 `"waiguan"`）。
fn matches_syllable_stream<F>(readings: &[Vec<String>], query: &str, encode: F) -> bool
where
    F: Fn(&str) -> Vec<String>,
{
    let encoded_per_char: Vec<Vec<String>> = readings
        .iter()
        .map(|variants| {
            let mut codes = Vec::new();
            for v in variants {
                for code in encode(v) {
                    if !code.is_empty() && !codes.contains(&code) {
                        codes.push(code);
                    }
                }
            }
            codes
        })
        .collect();

    for start in 0..encoded_per_char.len() {
        if match_from_index(&encoded_per_char, start, query) {
            return true;
        }
    }
    false
}

fn match_from_index(encoded: &[Vec<String>], idx: usize, remaining: &str) -> bool {
    if remaining.is_empty() {
        return true;
    }
    if idx >= encoded.len() {
        return false;
    }
    for code in &encoded[idx] {
        // 完整消费当前音节并继续向后匹配。
        if let Some(rest) = remaining.strip_prefix(code.as_str())
            && match_from_index(encoded, idx + 1, rest)
        {
            return true;
        }
        // 查询剩余部分是当前音节的前缀（输入进行中）。
        if code.starts_with(remaining) {
            return true;
        }
    }
    false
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

fn map_final(final_part: &str, scheme: ShuangpinScheme) -> Vec<char> {
    match final_part {
        "a" => vec!['a'],
        "o" | "uo" => vec!['o'],
        "e" => vec!['e'],
        "i" => vec!['i'],
        "u" => vec!['u'],
        "v" | "ü" => vec!['v'],
        "ai" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'd',
            ShuangpinScheme::Ziguang => 'p',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'l',
        }],
        "ei" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'w',
            ShuangpinScheme::SmartAbc => 'q',
            ShuangpinScheme::Ziguang => 'k',
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => 'z',
        }],
        "ui" => vec![match scheme {
            ShuangpinScheme::SmartAbc => 'm',
            ShuangpinScheme::Ziguang => 'n',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 'v',
        }],
        "ao" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'c',
            ShuangpinScheme::Ziguang => 'q',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'k',
        }],
        "ou" => vec![match scheme {
            ShuangpinScheme::Xiaohe | ShuangpinScheme::Ziguang => 'z',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'b',
        }],
        "iu" => vec![match scheme {
            ShuangpinScheme::SmartAbc => 'r',
            ShuangpinScheme::Ziguang => 'j',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 'q',
        }],
        "ie" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'p',
            ShuangpinScheme::Ziguang => 'd',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'x',
        }],
        "ve" | "ue" => vec![match scheme {
            ShuangpinScheme::SmartAbc => 'm',
            ShuangpinScheme::Ziguang => 'n',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 't',
        }],
        "er" => vec![match scheme {
            ShuangpinScheme::Ziguang => 'j',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'r',
        }],
        "an" => vec![match scheme {
            ShuangpinScheme::Ziguang => 'r',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'j',
        }],
        "en" => vec![match scheme {
            ShuangpinScheme::Ziguang => 'w',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'f',
        }],
        "in" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'b',
            ShuangpinScheme::SmartAbc => 'c',
            ShuangpinScheme::Ziguang => 'y',
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => 'n',
        }],
        "un" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'y',
            ShuangpinScheme::SmartAbc => 'n',
            ShuangpinScheme::Ziguang => 'm',
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => 'p',
        }],
        "ang" => vec![match scheme {
            ShuangpinScheme::Ziguang => 's',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'h',
        }],
        "eng" => vec![match scheme {
            ShuangpinScheme::Ziguang => 't',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 'g',
        }],
        "ing" => match scheme {
            ShuangpinScheme::Microsoft | ShuangpinScheme::Sogou => vec![';', 'y'],
            ShuangpinScheme::Xiaohe => vec!['k'],
            ShuangpinScheme::Ziranma | ShuangpinScheme::SmartAbc => vec!['y'],
            ShuangpinScheme::Ziguang => vec![';'],
        },
        "ong" | "iong" => vec![match scheme {
            ShuangpinScheme::Ziguang => 'h',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::SmartAbc => 's',
        }],
        "ia" | "ua" => vec![match scheme {
            ShuangpinScheme::Xiaohe | ShuangpinScheme::Ziguang => 'x',
            ShuangpinScheme::SmartAbc => 'd',
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => 'w',
        }],
        "ian" => vec![match scheme {
            ShuangpinScheme::SmartAbc => 'w',
            ShuangpinScheme::Ziguang => 'f',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 'm',
        }],
        "iang" | "uang" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'l',
            ShuangpinScheme::SmartAbc => 't',
            ShuangpinScheme::Ziguang => 'g',
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => 'd',
        }],
        "iao" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'n',
            ShuangpinScheme::SmartAbc => 'z',
            ShuangpinScheme::Ziguang => 'b',
            ShuangpinScheme::Microsoft | ShuangpinScheme::Ziranma | ShuangpinScheme::Sogou => 'c',
        }],
        "uai" => vec![match scheme {
            ShuangpinScheme::Xiaohe => 'k',
            ShuangpinScheme::SmartAbc => 'c',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou
            | ShuangpinScheme::Ziguang => 'y',
        }],
        "uan" => vec![match scheme {
            ShuangpinScheme::SmartAbc => 'p',
            ShuangpinScheme::Ziguang => 'l',
            ShuangpinScheme::Microsoft
            | ShuangpinScheme::Xiaohe
            | ShuangpinScheme::Ziranma
            | ShuangpinScheme::Sogou => 'r',
        }],
        _ => Vec::new(),
    }
}

fn encode_zero_initial(syllable: &str, scheme: ShuangpinScheme) -> Vec<String> {
    match scheme {
        ShuangpinScheme::Xiaohe | ShuangpinScheme::Ziranma => match syllable {
            "a" => vec!["aa".to_owned()],
            "e" => vec!["ee".to_owned()],
            "o" => vec!["oo".to_owned()],
            "ai" | "an" | "ao" | "ei" | "en" | "er" | "ou" => vec![syllable.to_owned()],
            "ang" => vec!["ah".to_owned()],
            "eng" => vec!["eg".to_owned()],
            _ => Vec::new(),
        },
        ShuangpinScheme::Microsoft
        | ShuangpinScheme::Sogou
        | ShuangpinScheme::SmartAbc
        | ShuangpinScheme::Ziguang => {
            let finals = map_final(syllable, scheme);
            finals.into_iter().map(|fk| format!("o{fk}")).collect()
        }
    }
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
