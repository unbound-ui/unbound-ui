//! 进程级共享字体库、核心 UI 字体直通冷启与后台全量补全。
//!
//! 传统启动路径每次调用 `cosmic_text::FontSystem::new()` 都会触发全盘系统字体扫描，
//! 耗时约 50–150 ms；在多窗口、调试器窗口或控件局部引擎重复构造场景下会成倍放大。
//!
//! 本模块提供三层优化：
//! 1. **进程级共享**：通过 [`SharedFontDb`] 在进程内共享底层 `fontdb::Database` 快照，
//!    多次创建 `TextEngine` 仅做微秒级内存表克隆，彻底消除重复扫盘；
//! 2. **核心 UI 字体直通冷启**：同步冷启路径仅按已知系统路径直读 3–5 个核心 UI 字体
//!    （Windows：`SegUIVar.ttf`/`segoeui.ttf`、`msyh.ttc`、`SegoeFluentIcons.ttf`/`segmdl2.ttf`、
//!    `CascadiaMono.ttf`/`consola.ttf`、`seguiemj.ttf`；Linux：核心 Sans / CJK / Mono / Emoji），
//!    将主线程字体冷启压至 `<5 ms`；
//! 3. **后台低优先级全量补全与无长锁平滑合并**：First Present 后通过
//!    [`SharedFontDb::trigger_background_full_load`] 在独立后台线程枚举全量系统字体，
//!    全程不持有读写锁，仅在最终交换快照时短暂加写锁，并通过完成通知钩子唤醒界面层，
//!    同时严格保持既有核心字体的 `fontdb::ID` 不变，确保未缺字的常规段落零重排。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use cosmic_text::{FontSystem, fontdb};
use rustc_hash::FxHashSet;

#[cfg(windows)]
use crate::shaping::select_windows_mono_family;
#[cfg(not(windows))]
use crate::shaping::{select_linux_mono_family, select_linux_sans_family};

/// 状态值：仅已加载核心 UI 字体集合。
const STATE_CORE_ONLY: u8 = 0;
/// 状态值：后台线程正在枚举全量系统字体。
const STATE_BACKGROUND_LOADING: u8 = 1;
/// 状态值：全量系统字体已合并就绪。
const STATE_FULL_LOADED: u8 = 2;

/// 共享字体库加载阶段。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FontLoadState {
    /// 仅核心 UI 字体已同步直读就绪。
    CoreOnly,
    /// 后台线程正在异步扫描全量系统字体。
    BackgroundLoading,
    /// 全量系统字体已完成无长锁合并。
    FullLoaded,
}

impl FontLoadState {
    fn from_raw(raw: u8) -> Self {
        match raw {
            STATE_BACKGROUND_LOADING => Self::BackgroundLoading,
            STATE_FULL_LOADED => Self::FullLoaded,
            _ => Self::CoreOnly,
        }
    }
}

/// 进程级共享字体库运行时统计指标（供诊断、性能追踪与测试断言使用）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SharedFontStats {
    /// 当前加载阶段。
    pub state: FontLoadState,
    /// 当前字体代际号（核心字体就绪为 `1`，全量合并完成后递增）。
    pub epoch: u64,
    /// 核心 UI 字体直通加载次数（进程全局实例恒为 `1`）。
    pub core_load_count: u64,
    /// 后台全量系统字体扫描完成次数（进程全局实例至多为 `1`）。
    pub full_scan_count: u64,
    /// 核心 UI 字体冷启耗时（微秒）。
    pub core_load_duration_us: u64,
    /// 后台全量扫描与合并耗时（微秒，未完成时为 `0`）。
    pub full_scan_duration_us: u64,
    /// 核心冷启阶段的字体面数量。
    pub core_face_count: usize,
    /// 当前共享库中的总字体面数量。
    pub total_face_count: usize,
}

/// 单个 `TextEngine` 与共享字体库同步代际后的结果摘要。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FontSyncOutcome {
    /// 本次是否实际合并了更新的字体库代际。
    pub synced: bool,
    /// 同步后引擎所持有的字体代际号。
    pub new_epoch: u64,
    /// 精准标脏并逐出的缺字回退缓存条目数量（常规未缺字段落保持命中、不计入）。
    pub invalidated_fallback_entries: usize,
    /// 是否因存在自定义内存字体而触发了整表缓存清空。
    pub full_reload: bool,
}

impl FontSyncOutcome {
    /// 构造未发生代际变更的快速路径结果。
    #[must_use]
    pub const fn unchanged(epoch: u64) -> Self {
        Self {
            synced: false,
            new_epoch: epoch,
            invalidated_fallback_entries: 0,
            full_reload: false,
        }
    }
}

type FullLoaderFn = Arc<dyn Fn(&mut fontdb::Database, &[PathBuf]) + Send + Sync>;
type CompletionHook = Box<dyn FnOnce() + Send + 'static>;

struct SharedFontSnapshot {
    db: fontdb::Database,
    available_families: Arc<FxHashSet<String>>,
    core_loaded_paths: Vec<PathBuf>,
    total_face_count: usize,
}

struct HookState {
    hooks: Vec<CompletionHook>,
    completed: bool,
    hooks_dispatched: bool,
}

/// 系统已安装字体族摘要信息（用于字体选择器展示、双语搜索过滤与能力判定）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFontFamily {
    /// 规范英文/主家族名（作为配置持久化键，跨系统语言稳定）。
    pub family: String,
    /// 面向当前界面语言的展示名（优先匹配本地化名，缺省等于 `family`）。
    pub display_name: String,
    /// 该字体族全部去重别名（含英文名与各语种本地化名，供搜索匹配器检索）。
    pub aliases: Vec<String>,
    /// 是否为等宽字体族。
    pub monospaced: bool,
    /// 是否具备东亚（CJK）字形支持能力。
    pub supports_cjk: bool,
    /// 该字体族已安装的字重列表（去重升序，例如 `[290, 400, 700]`）。
    pub weights: Vec<u16>,
}

/// 判断单个字体面是否属于被系统字体选择器排除的符号/图标/表情字体或竖排字体。
pub(crate) fn is_excluded_ui_font_family(family: &str) -> bool {
    let trimmed = family.trim();
    if trimmed.is_empty() || trimmed.starts_with('@') {
        return true;
    }
    const EXCLUDED_EXACT: &[&str] = &[
        "Segoe Fluent Icons",
        "Segoe MDL2 Assets",
        "HoloLens MDL2 Assets",
        "Segoe UI Symbol",
        "Segoe UI Emoji",
        "Noto Color Emoji",
        "Apple Color Emoji",
        "Symbol",
        "Webdings",
        "Wingdings",
        "Wingdings 2",
        "Wingdings 3",
        "Marlett",
        "Bookshelf Symbol 7",
        "MS Reference Specialty",
        "MT Extra",
    ];
    EXCLUDED_EXACT
        .iter()
        .any(|excluded| trimmed.eq_ignore_ascii_case(excluded))
}

/// 判断字体面是否具备东亚（CJK）字形支持能力（优先依据 `fontdb` 多语种族名标签，辅以常见 CJK 字体族特征）。
pub(crate) fn face_supports_cjk(face: &fontdb::FaceInfo) -> bool {
    for (name, lang) in &face.families {
        if matches!(
            *lang,
            fontdb::Language::Chinese_PeoplesRepublicOfChina
                | fontdb::Language::Chinese_Taiwan
                | fontdb::Language::Chinese_HongKongSAR
                | fontdb::Language::Chinese_Singapore
                | fontdb::Language::Chinese_MacaoSAR
                | fontdb::Language::Japanese_Japan
                | fontdb::Language::Korean_Korea
        ) {
            return true;
        }
        if family_name_hints_cjk(name) {
            return true;
        }
    }
    false
}

/// 通过常见东亚字体族关键词识别仅含英文族名记录的 CJK 字体（例如 `Noto Sans CJK SC`、`Sarasa Gothic`）。
pub(crate) fn family_name_hints_cjk(family: &str) -> bool {
    let lower = family.to_ascii_lowercase();
    const CJK_KEYWORDS: &[&str] = &[
        "cjk",
        "yahei",
        "jhenghei",
        "simsun",
        "nsimsun",
        "simhei",
        "kaiti",
        "fangsong",
        "dengxian",
        "yu gothic",
        "yu mincho",
        "meiryo",
        "ms gothic",
        "ms pgothic",
        "ms mincho",
        "ms pmincho",
        "malgun",
        "pingfang",
        "hiragino",
        "wenquanyi",
        "wenkai",
        "sarasa",
        "source han",
        "noto sans sc",
        "noto sans tc",
        "noto sans jp",
        "noto sans kr",
        "noto serif sc",
        "noto serif tc",
        "noto serif jp",
        "noto serif kr",
        "harmonyos sans sc",
        "harmonyos sans tc",
        "misans",
        "alibaba puhuiti",
        "lxgw",
        "mingliu",
        "pmingliu",
        "dfkai",
        "batang",
        "gulim",
        "dotum",
        "gungsuh",
        "biz ud",
        "stsong",
        "stkaiti",
        "stheiti",
        "stfangsong",
    ];
    CJK_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// 从 `fontdb::FaceInfo` 的多语种名称列表中提取规范英文主家族名。
fn canonical_family_name(face: &fontdb::FaceInfo) -> Option<&str> {
    face.families
        .iter()
        .find(|(_, lang)| *lang == fontdb::Language::English_UnitedStates)
        .or_else(|| {
            face.families
                .iter()
                .find(|(name, _)| name.is_ascii() && !name.trim().is_empty())
        })
        .or_else(|| face.families.first())
        .map(|(name, _)| name.as_str())
}

/// 根据目标界面语言标签为字体面挑选本地化展示名。
fn localized_family_name<'a>(face: &'a fontdb::FaceInfo, locale: &str) -> Option<&'a str> {
    let tag = locale.trim().to_ascii_lowercase();
    let preferred_langs: &[fontdb::Language] = if tag.starts_with("zh") {
        if tag.contains("tw") || tag.contains("hk") || tag.contains("mo") || tag.contains("hant") {
            &[
                fontdb::Language::Chinese_Taiwan,
                fontdb::Language::Chinese_HongKongSAR,
                fontdb::Language::Chinese_MacaoSAR,
                fontdb::Language::Chinese_PeoplesRepublicOfChina,
            ]
        } else {
            &[
                fontdb::Language::Chinese_PeoplesRepublicOfChina,
                fontdb::Language::Chinese_Singapore,
                fontdb::Language::Chinese_Taiwan,
                fontdb::Language::Chinese_HongKongSAR,
            ]
        }
    } else if tag.starts_with("ja") {
        &[fontdb::Language::Japanese_Japan]
    } else if tag.starts_with("ko") {
        &[fontdb::Language::Korean_Korea]
    } else {
        &[fontdb::Language::English_UnitedStates]
    };

    for target_lang in preferred_langs {
        if let Some((name, _)) = face
            .families
            .iter()
            .find(|(name, lang)| lang == target_lang && !name.trim().is_empty())
        {
            return Some(name.as_str());
        }
    }
    None
}

/// 从给定 `fontdb::Database` 枚举并聚合系统可用 UI 字体族列表。
///
/// 自动按规范家族名去重、排除 `@` 竖排字体及纯符号/表情字体、汇总字重/等宽/CJK 能力，
/// 并按展示名升序稳定排序。
#[must_use]
pub fn enumerate_font_families(db: &fontdb::Database, locale: &str) -> Vec<SystemFontFamily> {
    use rustc_hash::FxHashMap;

    struct Acc {
        family: String,
        display_name: Option<String>,
        aliases: Vec<String>,
        monospaced: bool,
        supports_cjk: bool,
        weights: Vec<u16>,
    }

    let mut by_key: FxHashMap<String, Acc> = FxHashMap::default();
    for face in db.faces() {
        let Some(canonical) = canonical_family_name(face) else {
            continue;
        };
        if is_excluded_ui_font_family(canonical) {
            continue;
        }
        let key = canonical.to_ascii_lowercase();
        let entry = by_key.entry(key).or_insert_with(|| Acc {
            family: canonical.to_owned(),
            display_name: None,
            aliases: Vec::new(),
            monospaced: false,
            supports_cjk: false,
            weights: Vec::new(),
        });
        if entry.display_name.is_none() {
            if let Some(local) = localized_family_name(face, locale) {
                if !is_excluded_ui_font_family(local) {
                    entry.display_name = Some(local.to_owned());
                }
            }
        }
        for (alias, _) in &face.families {
            if is_excluded_ui_font_family(alias) {
                continue;
            }
            if !entry
                .aliases
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(alias))
            {
                entry.aliases.push(alias.clone());
            }
        }
        if face.monospaced {
            entry.monospaced = true;
        }
        if face_supports_cjk(face) {
            entry.supports_cjk = true;
        }
        let w = face.weight.0;
        if !entry.weights.contains(&w) {
            entry.weights.push(w);
        }
    }

    let mut result: Vec<SystemFontFamily> = by_key
        .into_values()
        .map(|mut acc| {
            acc.weights.sort_unstable();
            let display_name = acc.display_name.unwrap_or_else(|| acc.family.clone());
            SystemFontFamily {
                family: acc.family,
                display_name,
                aliases: acc.aliases,
                monospaced: acc.monospaced,
                supports_cjk: acc.supports_cjk,
                weights: acc.weights,
            }
        })
        .collect();

    result.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
            .then_with(|| a.family.cmp(&b.family))
    });
    result
}

/// 进程级共享字体库。
///
/// 内部以极短读锁向各 `TextEngine` 分发 `fontdb::Database` 克隆，并在后台全量扫描
/// 完成后以极短写锁原子替换快照，确保核心字体的 `fontdb::ID` 跨代际严格稳定。
pub struct SharedFontDb {
    locale: String,
    state: AtomicU8,
    epoch: AtomicU64,
    core_load_count: AtomicU64,
    full_scan_count: AtomicU64,
    core_load_duration_us: AtomicU64,
    full_scan_duration_us: AtomicU64,
    core_face_count: AtomicUsize,
    snapshot: RwLock<SharedFontSnapshot>,
    hook_state: Mutex<HookState>,
    completion_cv: Condvar,
    full_loader: FullLoaderFn,
}

impl core::fmt::Debug for SharedFontDb {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SharedFontDb")
            .field("locale", &self.locale)
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

static GLOBAL_SHARED_FONT_DB: OnceLock<Arc<SharedFontDb>> = OnceLock::new();

impl SharedFontDb {
    /// 获取进程级全局共享字体库单例（首次访问时同步直读核心 UI 字体）。
    #[must_use]
    pub fn global() -> Arc<Self> {
        Arc::clone(GLOBAL_SHARED_FONT_DB.get_or_init(|| Arc::new(Self::new_system())))
    }

    /// 创建独立于进程单例的系统共享字体库实例（主要用于基准与隔离测试）。
    #[must_use]
    pub fn new_system() -> Self {
        let started = Instant::now();
        let (db, core_loaded_paths) = load_core_ui_fonts();
        let core_duration_us = duration_to_u64_us(started.elapsed());
        let core_face_count = db.faces().count();
        let available_families = Arc::new(collect_available_families(&db));
        Self {
            locale: detect_system_locale(),
            state: AtomicU8::new(STATE_CORE_ONLY),
            epoch: AtomicU64::new(1),
            core_load_count: AtomicU64::new(1),
            full_scan_count: AtomicU64::new(0),
            core_load_duration_us: AtomicU64::new(core_duration_us),
            full_scan_duration_us: AtomicU64::new(0),
            core_face_count: AtomicUsize::new(core_face_count),
            snapshot: RwLock::new(SharedFontSnapshot {
                db,
                available_families,
                core_loaded_paths,
                total_face_count: core_face_count,
            }),
            hook_state: Mutex::new(HookState {
                hooks: Vec::new(),
                completed: false,
                hooks_dispatched: false,
            }),
            completion_cv: Condvar::new(),
            full_loader: Arc::new(merge_system_fonts_into_db),
        }
    }

    /// 使用自定义核心字体库与后台补全加载器创建隔离实例（用于 L1/L2 确定性单测）。
    #[must_use]
    pub fn with_custom_loader(
        locale: impl Into<String>,
        mut core_db: fontdb::Database,
        core_loaded_paths: Vec<PathBuf>,
        full_loader: impl Fn(&mut fontdb::Database, &[PathBuf]) + Send + Sync + 'static,
    ) -> Self {
        configure_default_families(&mut core_db);
        let core_face_count = core_db.faces().count();
        let available_families = Arc::new(collect_available_families(&core_db));
        Self {
            locale: locale.into(),
            state: AtomicU8::new(STATE_CORE_ONLY),
            epoch: AtomicU64::new(1),
            core_load_count: AtomicU64::new(1),
            full_scan_count: AtomicU64::new(0),
            core_load_duration_us: AtomicU64::new(0),
            full_scan_duration_us: AtomicU64::new(0),
            core_face_count: AtomicUsize::new(core_face_count),
            snapshot: RwLock::new(SharedFontSnapshot {
                db: core_db,
                available_families,
                core_loaded_paths,
                total_face_count: core_face_count,
            }),
            hook_state: Mutex::new(HookState {
                hooks: Vec::new(),
                completed: false,
                hooks_dispatched: false,
            }),
            completion_cv: Condvar::new(),
            full_loader: Arc::new(full_loader),
        }
    }

    /// 返回当前字体库代际号（单调递增，零锁原子读取）。
    #[inline]
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// 返回当前加载阶段（零锁原子读取）。
    #[inline]
    #[must_use]
    pub fn load_state(&self) -> FontLoadState {
        FontLoadState::from_raw(self.state.load(Ordering::Acquire))
    }

    /// 全量系统字体是否已完成合并。
    #[inline]
    #[must_use]
    pub fn is_full_loaded(&self) -> bool {
        self.state.load(Ordering::Acquire) == STATE_FULL_LOADED
    }

    /// 返回共享字体库统计快照。
    #[must_use]
    pub fn stats(&self) -> SharedFontStats {
        let total_face_count = self
            .snapshot
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .total_face_count;
        SharedFontStats {
            state: self.load_state(),
            epoch: self.epoch(),
            core_load_count: self.core_load_count.load(Ordering::Acquire),
            full_scan_count: self.full_scan_count.load(Ordering::Acquire),
            core_load_duration_us: self.core_load_duration_us.load(Ordering::Acquire),
            full_scan_duration_us: self.full_scan_duration_us.load(Ordering::Acquire),
            core_face_count: self.core_face_count.load(Ordering::Acquire),
            total_face_count,
        }
    }

    /// 从当前共享快照快速克隆一份 `FontSystem` 及其对应的代际号。
    ///
    /// 仅短暂持有读锁克隆内存字体元信息表，不执行任何磁盘扫描。
    #[must_use]
    pub fn clone_font_system(&self) -> (FontSystem, u64) {
        let db = {
            let guard = self.snapshot.read().unwrap_or_else(PoisonError::into_inner);
            guard.db.clone()
        };
        let epoch = self.epoch.load(Ordering::Acquire);
        (
            FontSystem::new_with_locale_and_db(self.locale.clone(), db),
            epoch,
        )
    }

    /// 从当前共享快照快速克隆一份 `FontSystem`、不可变字体族集合快照与代际号。
    ///
    /// `available_families` 仅执行 `O(1)` 的 [`Arc::clone`]，避免各 `TextEngine` 重复遍历字体面。
    #[must_use]
    pub fn clone_font_system_with_families(&self) -> (FontSystem, Arc<FxHashSet<String>>, u64) {
        let (db, available_families) = {
            let guard = self.snapshot.read().unwrap_or_else(PoisonError::into_inner);
            (guard.db.clone(), Arc::clone(&guard.available_families))
        };
        let epoch = self.epoch.load(Ordering::Acquire);
        (
            FontSystem::new_with_locale_and_db(self.locale.clone(), db),
            available_families,
            epoch,
        )
    }

    /// 从当前共享字体快照枚举已安装的系统字体族列表（不阻塞后台扫描）。
    #[must_use]
    pub fn list_system_font_families(&self, locale: &str) -> Vec<SystemFontFamily> {
        let guard = self.snapshot.read().unwrap_or_else(PoisonError::into_inner);
        enumerate_font_families(&guard.db, locale)
    }

    /// 触发后台低优先级线程异步补全全量系统字体。
    ///
    /// 幂等：同一实例仅会启动一次后台扫描线程。首次成功触发返回 `true`，
    /// 若已在扫描中或已完成则返回 `false`。
    pub fn trigger_background_full_load(self: &Arc<Self>) -> bool {
        if self
            .state
            .compare_exchange(
                STATE_CORE_ONLY,
                STATE_BACKGROUND_LOADING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return false;
        }

        let shared = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("unbound-font-scan".to_owned())
            .spawn(move || {
                // 礼让时间片，避免与主线程首帧渲染及交互争抢 CPU。
                std::thread::yield_now();
                shared.run_full_load_worker();
            });

        if spawned.is_err() {
            // 极端情况下创建后台线程失败：回退到同步补全，确保调用方与钩子不永久悬空。
            self.run_full_load_worker();
        }
        true
    }

    /// 注册全量系统字体合并完成通知钩子（例如唤醒 `WakeHandle` 驱动增量重排）。
    ///
    /// 若注册时全量字体已就绪，将立即在当前线程执行钩子，绝不遗漏通知。
    pub fn on_full_fonts_ready(&self, hook: impl FnOnce() + Send + 'static) {
        let invoke_now = {
            let mut guard = self
                .hook_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if guard.completed {
                true
            } else {
                guard.hooks.push(Box::new(hook));
                return;
            }
        };
        if invoke_now {
            hook();
        }
    }

    /// 等待后台全量系统字体补全完成（带超时保护，供测试与显式同步场景使用）。
    ///
    /// 返回 `true` 表示全量字体已就绪，`false` 表示等待超时。
    #[must_use]
    pub fn wait_for_full_load(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self
            .hook_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !guard.hooks_dispatched {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (next_guard, wait_res) = self
                .completion_cv
                .wait_timeout(guard, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next_guard;
            if wait_res.timed_out() && !guard.hooks_dispatched {
                return false;
            }
        }
        true
    }

    /// 在后台线程中执行全量扫描、无长锁合并快照并触发全部完成通知钩子。
    fn run_full_load_worker(&self) {
        let started = Instant::now();

        // 1. 短暂持有读锁拷贝核心字体基线与已加载路径，立即释放锁。
        let (mut merged_db, core_paths) = {
            let guard = self.snapshot.read().unwrap_or_else(PoisonError::into_inner);
            (guard.db.clone(), guard.core_loaded_paths.clone())
        };

        // 2. 在完全无锁状态下执行耗时的系统字体目录扫描与增量合并，
        //    保留所有既有核心字体的 fontdb::ID 不变。
        (self.full_loader)(&mut merged_db, &core_paths);
        configure_default_families(&mut merged_db);
        let total_faces = merged_db.faces().count();
        let available_families = Arc::new(collect_available_families(&merged_db));

        // 3. 短暂持有写锁原子替换快照，立即释放锁。
        {
            let mut guard = self
                .snapshot
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            guard.db = merged_db;
            guard.available_families = available_families;
            guard.total_face_count = total_faces;
        }

        let elapsed_us = duration_to_u64_us(started.elapsed());
        self.full_scan_duration_us
            .store(elapsed_us, Ordering::Release);
        self.full_scan_count.fetch_add(1, Ordering::AcqRel);
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.state.store(STATE_FULL_LOADED, Ordering::Release);

        // 4. 标记已完成并取出全部完成钩子，在锁外逐一回调后再唤醒等待者，
        //    避免 `wait_for_full_load` 返回时既有完成钩子尚未执行完毕。
        let hooks = {
            let mut guard = self
                .hook_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.completed = true;
            core::mem::take(&mut guard.hooks)
        };
        for hook in hooks {
            hook();
        }
        {
            let mut guard = self
                .hook_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.hooks_dispatched = true;
            self.completion_cv.notify_all();
        }
    }
}

/// 获取进程级全局共享字体库实例。
#[must_use]
pub fn global_shared_font_db() -> Arc<SharedFontDb> {
    SharedFontDb::global()
}

/// 触发进程级全局共享字体库的后台全量系统字体补全（幂等）。
pub fn trigger_background_font_scan() -> bool {
    SharedFontDb::global().trigger_background_full_load()
}

/// 为进程级全局共享字体库注册全量字体就绪通知钩子。
pub fn on_full_fonts_ready(hook: impl FnOnce() + Send + 'static) {
    SharedFontDb::global().on_full_fonts_ready(hook);
}

/// 返回进程级全局共享字体库中当前可用的系统字体族列表（按 `locale` 本地化展示名）。
#[must_use]
pub fn global_system_font_families(locale: &str) -> Vec<SystemFontFamily> {
    SharedFontDb::global().list_system_font_families(locale)
}

/// 返回进程级全局共享字体库的统计指标（若尚未初始化则返回 `None`，绝不触发加载）。
#[must_use]
pub fn shared_font_stats() -> Option<SharedFontStats> {
    GLOBAL_SHARED_FONT_DB.get().map(|db| db.stats())
}

/// 将持续时间安全转换为微秒 `u64`。
fn duration_to_u64_us(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// 解析当前环境 locale 标签（零外部依赖，失败回退 `en-US`）。
fn detect_system_locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(raw) = std::env::var(key) {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed == "C" || trimmed == "POSIX" {
                continue;
            }
            let base = trimmed
                .split('.')
                .next()
                .unwrap_or(trimmed)
                .split('@')
                .next()
                .unwrap_or(trimmed)
                .replace('_', "-");
            if !base.is_empty() {
                return base;
            }
        }
    }
    "en-US".to_owned()
}

/// 从字体库收集所有已登记的字体族名称集合，用于 `O(1)` 可用性查询与跨引擎共享。
pub(crate) fn collect_available_families(db: &fontdb::Database) -> FxHashSet<String> {
    let mut families = FxHashSet::default();
    for face in db.faces() {
        for (name, _) in &face.families {
            families.insert(name.clone());
        }
    }
    families
}

/// 按当前平台配置 `fontdb::Database` 的默认无衬线与等宽字体族。
pub(crate) fn configure_default_families(db: &mut fontdb::Database) {
    #[cfg(windows)]
    {
        // Windows 11 系统 UI 字体为可变字体 `Segoe UI Variable`（`SegUIVar.ttf`），
        // Win10 环境缺失时回退至静态 `Segoe UI`。
        let has_variable_ui_font = db.faces().any(|face| {
            face.families
                .iter()
                .any(|(family, _)| family == "Segoe UI Variable")
        });
        db.set_sans_serif_family(if has_variable_ui_font {
            "Segoe UI Variable"
        } else {
            "Segoe UI"
        });
        let mono = select_windows_mono_family(|candidate| {
            db.faces()
                .any(|face| face.families.iter().any(|(family, _)| family == candidate))
        });
        db.set_monospace_family(mono);
    }
    #[cfg(not(windows))]
    {
        let sans = select_linux_sans_family(|candidate| {
            db.faces()
                .any(|face| face.families.iter().any(|(family, _)| family == candidate))
        });
        let mono = select_linux_mono_family(|candidate| {
            db.faces()
                .any(|face| face.families.iter().any(|(family, _)| family == candidate))
        });
        db.set_sans_serif_family(sans);
        db.set_monospace_family(mono);
    }
}

/// 尝试从候选路径列表中直读首个存在的字体文件，成功时记录路径并返回 `true`。
fn try_load_first_existing(
    db: &mut fontdb::Database,
    candidates: &[PathBuf],
    loaded_paths: &mut Vec<PathBuf>,
) -> Option<PathBuf> {
    for path in candidates {
        if path.is_file() && db.load_font_file(path).is_ok() {
            loaded_paths.push(path.clone());
            return Some(path.clone());
        }
    }
    None
}

/// 同步直读当前平台 3–5 个核心 UI 字体（目标 `<5 ms`）。
///
/// 若当前运行环境极为特殊、所有已知核心路径均不存在，则安全回退到全盘扫描以保证可用性。
fn load_core_ui_fonts() -> (fontdb::Database, Vec<PathBuf>) {
    let mut db = fontdb::Database::new();
    let mut loaded_paths = Vec::with_capacity(6);

    #[cfg(windows)]
    {
        let fonts_dir = std::env::var_os("WINDIR")
            .map(|dir| PathBuf::from(dir).join("Fonts"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));

        // 1. 核心 UI 无衬线字体：Win11 可变体优先，Win10 回退静态 Segoe UI。
        let ui_sans = try_load_first_existing(
            &mut db,
            &[
                fonts_dir.join("SegUIVar.ttf"),
                fonts_dir.join("segoeui.ttf"),
            ],
            &mut loaded_paths,
        );
        if ui_sans
            .as_deref()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n.eq_ignore_ascii_case("segoeui.ttf"))
        {
            let bold_path = fonts_dir.join("segoeuib.ttf");
            if bold_path.is_file() && db.load_font_file(&bold_path).is_ok() {
                loaded_paths.push(bold_path);
            }
        }

        // 2. 核心 CJK 简体中文 UI 字体（Microsoft YaHei UI / Microsoft YaHei）：
        //    必须同步载齐常规体（400）、粗体（700）与细体（290），否则 SemiBold/Bold 标题在冷启阶段
        //    会缺粗体面而退化或触发跨字体回退，造成同一词内粗细分裂或楷体混排。
        let cjk_primary = try_load_first_existing(
            &mut db,
            &[
                fonts_dir.join("msyh.ttc"),
                fonts_dir.join("msyh.ttf"),
                fonts_dir.join("simhei.ttf"),
            ],
            &mut loaded_paths,
        );
        if cjk_primary
            .as_deref()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n.eq_ignore_ascii_case("msyh.ttc"))
        {
            for companion in ["msyhbd.ttc", "msyhl.ttc"] {
                let path = fonts_dir.join(companion);
                if path.is_file() && db.load_font_file(&path).is_ok() {
                    loaded_paths.push(path);
                }
            }
        }

        // 3. 系统符号图标字体（Win11 Segoe Fluent Icons，Win10 回退 Segoe MDL2 Assets）。
        let _ = try_load_first_existing(
            &mut db,
            &[
                fonts_dir.join("SegoeFluentIcons.ttf"),
                fonts_dir.join("segmdl2.ttf"),
            ],
            &mut loaded_paths,
        );

        // 4. 核心等宽字体（Win11 Cascadia Mono，回退 Consolas / Courier New）。
        let _ = try_load_first_existing(
            &mut db,
            &[
                fonts_dir.join("CascadiaMono.ttf"),
                fonts_dir.join("consola.ttf"),
                fonts_dir.join("cour.ttf"),
            ],
            &mut loaded_paths,
        );

        // 5. 核心彩色/单色 Emoji 字体（Segoe UI Emoji）。
        let _ = try_load_first_existing(
            &mut db,
            &[fonts_dir.join("seguiemj.ttf")],
            &mut loaded_paths,
        );
    }

    #[cfg(not(windows))]
    {
        // 1. 核心无衬线字体（Noto Sans / DejaVu Sans / Liberation Sans）。
        let _ = try_load_first_existing(
            &mut db,
            &[
                PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
                PathBuf::from("/usr/share/fonts/opentype/noto/NotoSans-Regular.otf"),
                PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
                PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
                PathBuf::from("/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf"),
            ],
            &mut loaded_paths,
        );

        // 2. 核心 CJK 字体（Noto CJK / WenQuanYi / WSL2 宿主机微软雅黑兜底），同步补齐粗体面。
        let linux_cjk_primary = try_load_first_existing(
            &mut db,
            &[
                PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
                PathBuf::from("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"),
                PathBuf::from("/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc"),
                PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc"),
                PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc"),
                PathBuf::from("/mnt/c/Windows/Fonts/msyh.ttc"),
                PathBuf::from("/mnt/c/Windows/Fonts/simhei.ttf"),
            ],
            &mut loaded_paths,
        );
        if let Some(primary_path) = linux_cjk_primary.as_deref() {
            if let (Some(parent), Some(file_name)) = (
                primary_path.parent(),
                primary_path.file_name().and_then(|n| n.to_str()),
            ) {
                let companions: &[&str] =
                    if file_name.eq_ignore_ascii_case("NotoSansCJK-Regular.ttc") {
                        &["NotoSansCJK-Bold.ttc"]
                    } else if file_name.eq_ignore_ascii_case("msyh.ttc") {
                        &["msyhbd.ttc", "msyhl.ttc"]
                    } else {
                        &[]
                    };
                for companion in companions {
                    let path = parent.join(companion);
                    if path.is_file() && db.load_font_file(&path).is_ok() {
                        loaded_paths.push(path);
                    }
                }
            }
        }

        // 3. 核心等宽字体（Noto Sans Mono / DejaVu Sans Mono / Liberation Mono）。
        let _ = try_load_first_existing(
            &mut db,
            &[
                PathBuf::from("/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf"),
                PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
                PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf"),
                PathBuf::from("/usr/share/fonts/truetype/liberation2/LiberationMono-Regular.ttf"),
            ],
            &mut loaded_paths,
        );

        // 4. 可选彩色 Emoji 字体（若系统已安装）。
        let _ = try_load_first_existing(
            &mut db,
            &[PathBuf::from(
                "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
            )],
            &mut loaded_paths,
        );
    }

    // 兜底保护：若已知核心路径全部缺失（非标准容器或极简环境），自动回退全盘扫描。
    if db.faces().next().is_none() {
        db.load_system_fonts();
    }

    configure_default_families(&mut db);
    (db, loaded_paths)
}

/// 标准化字体文件路径用于去重比较（Windows 大小写不敏感）。
fn normalize_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        raw.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.into_owned()
    }
}

/// 判断路径扩展名是否为受支持的字体文件格式（ASCII 大小写不敏感）。
fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("ttf")
                || ext.eq_ignore_ascii_case("ttc")
                || ext.eq_ignore_ascii_case("otf")
                || ext.eq_ignore_ascii_case("otc")
        })
}

/// 返回当前平台的标准系统字体目录列表。
fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        let win_fonts = std::env::var_os("WINDIR")
            .map(|dir| PathBuf::from(dir).join("Fonts"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));
        dirs.push(win_fonts);
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local_app_data).join(r"Microsoft\Windows\Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            let home_path = PathBuf::from(home);
            dirs.push(home_path.join(".local/share/fonts"));
            dirs.push(home_path.join(".fonts"));
        }
        if let Some(xdg_data_dirs) = std::env::var_os("XDG_DATA_DIRS") {
            for base in std::env::split_paths(&xdg_data_dirs) {
                let candidate = base.join("fonts");
                if !dirs.contains(&candidate) {
                    dirs.push(candidate);
                }
            }
        }
    }
    dirs
}

/// 遍历给定目录收集尚未出现在 `seen_paths` 中的字体文件并直接加载进 `base_db`。
///
/// 全程不构造第二份 `fontdb::Database`，从根源消除后台合并期的双份数据库内存峰值。
/// 返回 `(discovered_any_font_file, loaded_file_count)`。
fn merge_font_dirs_into_db(
    base_db: &mut fontdb::Database,
    dirs: &[PathBuf],
    seen_paths: &mut FxHashSet<String>,
) -> (bool, usize) {
    let mut stack: Vec<PathBuf> = dirs.iter().filter(|d| d.is_dir()).cloned().collect();
    let mut pending_files: Vec<PathBuf> = Vec::new();
    let mut discovered_any_font_file = false;

    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            // 仅递归真实目录，避免符号链接目录环。
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            let is_regular_or_file_link =
                file_type.is_file() || (file_type.is_symlink() && path.is_file());
            if !is_regular_or_file_link || !is_font_file(&path) {
                continue;
            }
            discovered_any_font_file = true;
            let key = normalize_path_key(&path);
            if seen_paths.insert(key) {
                pending_files.push(path);
            }
        }
    }

    pending_files.sort();
    let mut loaded_count = 0usize;
    for path in pending_files {
        if base_db.load_font_file(path).is_ok() {
            loaded_count = loaded_count.saturating_add(1);
        }
    }
    (discovered_any_font_file, loaded_count)
}

type PendingFontBinaries = Vec<Arc<dyn AsRef<[u8]> + Sync + Send>>;
type PendingFontSources = (Vec<PathBuf>, PendingFontBinaries);

/// 从兜底扫描得到的临时 `fontdb::Database` 中按值提取待追加字体源，
/// 在返回前立即释放临时数据库，确保合并加载阶段绝不同时常驻两份完整 `fontdb::Database`。
fn extract_pending_font_sources(
    scanned: fontdb::Database,
    seen_paths: &mut FxHashSet<String>,
) -> PendingFontSources {
    let mut pending_files: Vec<PathBuf> = Vec::new();
    let mut pending_binaries: PendingFontBinaries = Vec::new();
    let mut seen_binaries: FxHashSet<usize> = FxHashSet::default();

    for face in scanned.faces() {
        match &face.source {
            fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                let key = normalize_path_key(path);
                if seen_paths.insert(key) {
                    pending_files.push(path.clone());
                }
            }
            fontdb::Source::Binary(bytes) => {
                let ptr = Arc::as_ptr(bytes) as *const () as usize;
                if seen_binaries.insert(ptr) {
                    pending_binaries.push(Arc::clone(bytes));
                }
            }
        }
    }

    drop(scanned);
    (pending_files, pending_binaries)
}

/// 在后台线程中枚举全量系统字体，并将尚未加载的字体文件追加到 `base_db` 中。
///
/// 通过仅追加未在 `core_loaded_paths` 中的新文件，保证所有既有核心字体的
/// `fontdb::ID` 在合并前后保持 100% 一致；优先直扫平台字体目录，避免构造
/// 第二份完整 `fontdb::Database` 产生合并期内存双峰。
fn merge_system_fonts_into_db(base_db: &mut fontdb::Database, core_loaded_paths: &[PathBuf]) {
    let mut seen_paths: FxHashSet<String> = core_loaded_paths
        .iter()
        .map(|p| normalize_path_key(p))
        .collect();

    let dirs = system_font_dirs();
    let (discovered_any_font_file, _loaded) =
        merge_font_dirs_into_db(base_db, &dirs, &mut seen_paths);

    // 兜底：若标准系统字体目录未发现任何字体文件（非标准容器等），
    // 回退到 fontdb 系统枚举，并在追加写入前显式释放临时数据库。
    if !discovered_any_font_file {
        let mut scanned = fontdb::Database::new();
        scanned.load_system_fonts();
        let (pending_files, pending_binaries) =
            extract_pending_font_sources(scanned, &mut seen_paths);
        for path in pending_files {
            let _ = base_db.load_font_file(path);
        }
        for bytes in pending_binaries {
            let _ = base_db.load_font_source(fontdb::Source::Binary(bytes));
        }
    }

    // 非 Windows WSL2 兜底：若系统仍无 CJK 字体，按需补充宿主机微软雅黑。
    #[cfg(not(windows))]
    {
        use crate::shaping::{
            MS_JHENGHEI_UI, MS_YAHEI_UI, NOTO_SANS_CJK_JP, NOTO_SANS_CJK_KR, NOTO_SANS_CJK_SC,
            NOTO_SANS_CJK_TC,
        };
        let has_cjk = base_db.faces().any(|face| {
            face.families.iter().any(|(family, _)| {
                matches!(
                    family.as_str(),
                    NOTO_SANS_CJK_SC
                        | NOTO_SANS_CJK_TC
                        | NOTO_SANS_CJK_JP
                        | NOTO_SANS_CJK_KR
                        | "WenQuanYi Zen Hei"
                        | "WenQuanYi Micro Hei"
                        | MS_YAHEI_UI
                        | "Microsoft YaHei"
                        | MS_JHENGHEI_UI
                        | "SimHei"
                )
            })
        });
        if !has_cjk {
            for candidate in [
                "/mnt/c/Windows/Fonts/msyh.ttc",
                "/mnt/c/Windows/Fonts/msyhbd.ttc",
                "/mnt/c/Windows/Fonts/msyhl.ttc",
                "/mnt/c/Windows/Fonts/simhei.ttf",
            ] {
                let path = Path::new(candidate);
                if path.is_file() && seen_paths.insert(normalize_path_key(path)) {
                    let _ = base_db.load_font_file(path);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn core_cold_start_loads_core_fonts_without_full_system_scan() {
        let shared = Arc::new(SharedFontDb::new_system());
        let stats = shared.stats();
        assert_eq!(stats.state, FontLoadState::CoreOnly);
        assert_eq!(stats.epoch, 1);
        assert_eq!(stats.core_load_count, 1);
        assert_eq!(stats.full_scan_count, 0);
        assert!(
            stats.core_face_count > 0,
            "core UI fonts must provide at least one face"
        );
    }

    #[test]
    fn repeated_font_system_clones_share_db_without_rescanning() {
        let shared = Arc::new(SharedFontDb::new_system());
        let started = Instant::now();
        let mut epochs = Vec::new();
        for _ in 0..8 {
            let (fs, epoch) = shared.clone_font_system();
            assert!(fs.db().faces().next().is_some());
            epochs.push(epoch);
        }
        let elapsed = started.elapsed();
        assert!(epochs.iter().all(|&e| e == 1));
        assert_eq!(shared.stats().core_load_count, 1);
        assert_eq!(shared.stats().full_scan_count, 0);
        assert!(
            elapsed < Duration::from_secs(2),
            "cloning shared core font db 8 times should be fast, took {elapsed:?}"
        );
    }

    #[test]
    fn background_full_load_is_idempotent_non_blocking_and_invokes_hooks() {
        let gate_enter = Arc::new(Barrier::new(2));
        let gate_release = Arc::new(Barrier::new(2));
        let enter_bg = Arc::clone(&gate_enter);
        let release_bg = Arc::clone(&gate_release);

        let shared = Arc::new(SharedFontDb::with_custom_loader(
            "en-US",
            fontdb::Database::new(),
            Vec::new(),
            move |_db, _core_paths| {
                enter_bg.wait();
                release_bg.wait();
            },
        ));

        let hook_before = Arc::new(AtomicBool::new(false));
        let hook_before_flag = Arc::clone(&hook_before);
        shared.on_full_fonts_ready(move || {
            hook_before_flag.store(true, Ordering::Release);
        });

        assert!(shared.trigger_background_full_load());
        // 重复触发必须幂等返回 false。
        assert!(!shared.trigger_background_full_load());

        // 等待后台线程进入加载回调。
        gate_enter.wait();
        assert_eq!(shared.load_state(), FontLoadState::BackgroundLoading);

        // 后台扫描期间，主线程仍可无阻塞地读取快照（证明后台扫描不持锁）。
        let (_fs, epoch_during_scan) = shared.clone_font_system();
        assert_eq!(epoch_during_scan, 1);
        assert!(!hook_before.load(Ordering::Acquire));

        // 放行后台线程并等待完成。
        gate_release.wait();
        assert!(shared.wait_for_full_load(Duration::from_secs(5)));
        assert_eq!(shared.load_state(), FontLoadState::FullLoaded);
        assert_eq!(shared.epoch(), 2);
        assert_eq!(shared.stats().full_scan_count, 1);
        assert!(hook_before.load(Ordering::Acquire));

        // 已完成后再注册钩子应立即同步触发，绝不遗漏。
        let hook_after = Arc::new(AtomicBool::new(false));
        let hook_after_flag = Arc::clone(&hook_after);
        shared.on_full_fonts_ready(move || {
            hook_after_flag.store(true, Ordering::Release);
        });
        assert!(hook_after.load(Ordering::Acquire));
    }

    #[test]
    fn background_merge_preserves_existing_core_face_ids() {
        let shared = Arc::new(SharedFontDb::new_system());
        let (core_fs, _) = shared.clone_font_system();
        let core_ids: Vec<(fontdb::ID, String)> = core_fs
            .db()
            .faces()
            .map(|f| (f.id, f.post_script_name.clone()))
            .collect();
        assert!(!core_ids.is_empty());

        assert!(shared.trigger_background_full_load());
        assert!(shared.wait_for_full_load(Duration::from_secs(15)));

        let (full_fs, full_epoch) = shared.clone_font_system();
        assert_eq!(full_epoch, 2);
        for (id, ps_name) in &core_ids {
            let face = full_fs
                .db()
                .face(*id)
                .expect("core fontdb::ID must stay valid after background merge");
            assert_eq!(
                &face.post_script_name, ps_name,
                "core fontdb::ID must keep pointing to the same face"
            );
        }
    }

    #[test]
    fn is_font_file_matches_supported_extensions_case_insensitively() {
        assert!(is_font_file(Path::new("/fonts/NotoSans.ttf")));
        assert!(is_font_file(Path::new("/fonts/MSYH.TTC")));
        assert!(is_font_file(Path::new("/fonts/SourceHan.otf")));
        assert!(is_font_file(Path::new("/fonts/Example.OTC")));
        assert!(!is_font_file(Path::new("/fonts/readme.txt")));
        assert!(!is_font_file(Path::new("/fonts/no_ext")));
    }

    #[test]
    fn merge_font_dirs_skips_core_paths_and_preserves_face_ids() {
        let (mut base_db, core_paths) = load_core_ui_fonts();
        let core_ids: Vec<(fontdb::ID, String)> = base_db
            .faces()
            .map(|f| (f.id, f.post_script_name.clone()))
            .collect();
        let mut seen_paths: FxHashSet<String> =
            core_paths.iter().map(|p| normalize_path_key(p)).collect();
        let initial_faces = base_db.faces().count();

        // 仅传入核心字体所在目录并再次合并：已加载路径应全部跳过，不重复追加。
        let core_dirs: Vec<PathBuf> = core_paths
            .iter()
            .filter_map(|p| p.parent().map(Path::to_path_buf))
            .collect();
        let (_discovered, _loaded) =
            merge_font_dirs_into_db(&mut base_db, &core_dirs, &mut seen_paths);

        // 既有核心字体 ID 必须保持 100% 稳定且未被覆写。
        assert!(base_db.faces().count() >= initial_faces);
        for (id, ps_name) in &core_ids {
            let face = base_db
                .face(*id)
                .expect("existing core fontdb::ID must remain valid after direct dir merge");
            assert_eq!(&face.post_script_name, ps_name);
        }

        // 若再次用同一个 seen_paths 调用，所有路径已去重，loaded 必为 0。
        let (_discovered_again, loaded_again) =
            merge_font_dirs_into_db(&mut base_db, &core_dirs, &mut seen_paths);
        assert_eq!(loaded_again, 0);
    }

    #[test]
    fn extract_pending_font_sources_deduplicates_paths_and_releases_temp_db() {
        let (core_db, core_paths) = load_core_ui_fonts();
        let mut seen_paths: FxHashSet<String> =
            core_paths.iter().map(|p| normalize_path_key(p)).collect();

        // 按值传入临时数据库，函数返回前即完成释放，不会与合并写入阶段重叠常驻。
        let (pending_files, pending_binaries) =
            extract_pending_font_sources(core_db, &mut seen_paths);
        assert!(
            pending_files.is_empty(),
            "already-loaded core font paths must be deduplicated out"
        );
        assert!(pending_binaries.is_empty());
    }

    #[test]
    fn excluded_ui_font_filter_and_cjk_hint_behave_as_expected() {
        assert!(is_excluded_ui_font_family("@SimSun"));
        assert!(is_excluded_ui_font_family("Segoe Fluent Icons"));
        assert!(is_excluded_ui_font_family("Segoe MDL2 Assets"));
        assert!(is_excluded_ui_font_family("Wingdings 2"));
        assert!(is_excluded_ui_font_family("Segoe UI Emoji"));
        assert!(!is_excluded_ui_font_family("Microsoft YaHei UI"));
        assert!(!is_excluded_ui_font_family("Cascadia Mono"));

        assert!(family_name_hints_cjk("Microsoft YaHei UI"));
        assert!(family_name_hints_cjk("Noto Sans CJK SC"));
        assert!(family_name_hints_cjk("PingFang SC"));
        assert!(!family_name_hints_cjk("Segoe UI Variable"));
        assert!(!family_name_hints_cjk("JetBrains Mono"));
    }

    #[test]
    fn enumerate_font_families_deduplicates_and_localizes() {
        let (db, _) = load_core_ui_fonts();
        let zh_list = enumerate_font_families(&db, "zh-CN");
        let en_list = enumerate_font_families(&db, "en-US");
        assert!(!zh_list.is_empty());
        assert_eq!(zh_list.len(), en_list.len());
        let mut seen = FxHashSet::default();
        for item in &zh_list {
            assert!(!is_excluded_ui_font_family(&item.family));
            assert!(
                seen.insert(item.family.to_ascii_lowercase()),
                "duplicate family enumerated: {}",
                item.family
            );
            assert!(!item.display_name.is_empty());
            assert!(!item.weights.is_empty());
        }
    }
}
