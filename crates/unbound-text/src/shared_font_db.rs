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

const STATE_CORE_ONLY: u8 = 0;
const STATE_BACKGROUND_LOADING: u8 = 1;
const STATE_FULL_LOADED: u8 = 2;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FontLoadState {
    CoreOnly,
    BackgroundLoading,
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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SharedFontStats {
    pub state: FontLoadState,
    pub epoch: u64,
    pub core_load_count: u64,
    pub full_scan_count: u64,
    pub core_load_duration_us: u64,
    pub full_scan_duration_us: u64,
    pub core_face_count: usize,
    pub total_face_count: usize,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FontSyncOutcome {
    pub synced: bool,
    pub new_epoch: u64,
    pub invalidated_fallback_entries: usize,
    pub full_reload: bool,
}

impl FontSyncOutcome {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFontFamily {
    pub family: String,
    pub display_name: String,
    pub aliases: Vec<String>,
    pub monospaced: bool,
    pub supports_cjk: bool,
    pub weights: Vec<u16>,
}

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
    #[must_use]
    pub fn global() -> Arc<Self> {
        Arc::clone(GLOBAL_SHARED_FONT_DB.get_or_init(|| Arc::new(Self::new_system())))
    }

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

    #[inline]
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    #[inline]
    #[must_use]
    pub fn load_state(&self) -> FontLoadState {
        FontLoadState::from_raw(self.state.load(Ordering::Acquire))
    }

    #[inline]
    #[must_use]
    pub fn is_full_loaded(&self) -> bool {
        self.state.load(Ordering::Acquire) == STATE_FULL_LOADED
    }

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

    #[must_use]
    pub fn list_system_font_families(&self, locale: &str) -> Vec<SystemFontFamily> {
        let guard = self.snapshot.read().unwrap_or_else(PoisonError::into_inner);
        enumerate_font_families(&guard.db, locale)
    }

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
                std::thread::yield_now();
                shared.run_full_load_worker();
            });

        if spawned.is_err() {
            self.run_full_load_worker();
        }
        true
    }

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

    fn run_full_load_worker(&self) {
        let started = Instant::now();

        let (mut merged_db, core_paths) = {
            let guard = self.snapshot.read().unwrap_or_else(PoisonError::into_inner);
            (guard.db.clone(), guard.core_loaded_paths.clone())
        };

        (self.full_loader)(&mut merged_db, &core_paths);
        configure_default_families(&mut merged_db);
        let total_faces = merged_db.faces().count();
        let available_families = Arc::new(collect_available_families(&merged_db));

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

#[must_use]
pub fn global_shared_font_db() -> Arc<SharedFontDb> {
    SharedFontDb::global()
}

pub fn trigger_background_font_scan() -> bool {
    SharedFontDb::global().trigger_background_full_load()
}

pub fn on_full_fonts_ready(hook: impl FnOnce() + Send + 'static) {
    SharedFontDb::global().on_full_fonts_ready(hook);
}

#[must_use]
pub fn global_system_font_families(locale: &str) -> Vec<SystemFontFamily> {
    SharedFontDb::global().list_system_font_families(locale)
}

#[must_use]
pub fn shared_font_stats() -> Option<SharedFontStats> {
    GLOBAL_SHARED_FONT_DB.get().map(|db| db.stats())
}

fn duration_to_u64_us(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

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

pub(crate) fn collect_available_families(db: &fontdb::Database) -> FxHashSet<String> {
    let mut families = FxHashSet::default();
    for face in db.faces() {
        for (name, _) in &face.families {
            families.insert(name.clone());
        }
    }
    families
}

pub(crate) fn configure_default_families(db: &mut fontdb::Database) {
    #[cfg(windows)]
    {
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

fn load_core_ui_fonts() -> (fontdb::Database, Vec<PathBuf>) {
    let mut db = fontdb::Database::new();
    let mut loaded_paths = Vec::with_capacity(6);

    #[cfg(windows)]
    {
        let fonts_dir = std::env::var_os("WINDIR")
            .map(|dir| PathBuf::from(dir).join("Fonts"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));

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

        let _ = try_load_first_existing(
            &mut db,
            &[
                fonts_dir.join("SegoeFluentIcons.ttf"),
                fonts_dir.join("segmdl2.ttf"),
            ],
            &mut loaded_paths,
        );

        let _ = try_load_first_existing(
            &mut db,
            &[
                fonts_dir.join("CascadiaMono.ttf"),
                fonts_dir.join("consola.ttf"),
                fonts_dir.join("cour.ttf"),
            ],
            &mut loaded_paths,
        );

        let _ = try_load_first_existing(
            &mut db,
            &[fonts_dir.join("seguiemj.ttf")],
            &mut loaded_paths,
        );
    }

    #[cfg(not(windows))]
    {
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

        let _ = try_load_first_existing(
            &mut db,
            &[PathBuf::from(
                "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
            )],
            &mut loaded_paths,
        );
    }

    if db.faces().next().is_none() {
        db.load_system_fonts();
    }

    configure_default_families(&mut db);
    (db, loaded_paths)
}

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

fn merge_system_fonts_into_db(base_db: &mut fontdb::Database, core_loaded_paths: &[PathBuf]) {
    let mut seen_paths: FxHashSet<String> = core_loaded_paths
        .iter()
        .map(|p| normalize_path_key(p))
        .collect();

    let dirs = system_font_dirs();
    let (discovered_any_font_file, _loaded) =
        merge_font_dirs_into_db(base_db, &dirs, &mut seen_paths);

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
        assert!(!shared.trigger_background_full_load());

        gate_enter.wait();
        assert_eq!(shared.load_state(), FontLoadState::BackgroundLoading);

        let (_fs, epoch_during_scan) = shared.clone_font_system();
        assert_eq!(epoch_during_scan, 1);
        assert!(!hook_before.load(Ordering::Acquire));

        gate_release.wait();
        assert!(shared.wait_for_full_load(Duration::from_secs(5)));
        assert_eq!(shared.load_state(), FontLoadState::FullLoaded);
        assert_eq!(shared.epoch(), 2);
        assert_eq!(shared.stats().full_scan_count, 1);
        assert!(hook_before.load(Ordering::Acquire));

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

        let core_dirs: Vec<PathBuf> = core_paths
            .iter()
            .filter_map(|p| p.parent().map(Path::to_path_buf))
            .collect();
        let (_discovered, _loaded) =
            merge_font_dirs_into_db(&mut base_db, &core_dirs, &mut seen_paths);

        assert!(base_db.faces().count() >= initial_faces);
        for (id, ps_name) in &core_ids {
            let face = base_db
                .face(*id)
                .expect("existing core fontdb::ID must remain valid after direct dir merge");
            assert_eq!(&face.post_script_name, ps_name);
        }

        let (_discovered_again, loaded_again) =
            merge_font_dirs_into_db(&mut base_db, &core_dirs, &mut seen_paths);
        assert_eq!(loaded_again, 0);
    }

    #[test]
    fn extract_pending_font_sources_deduplicates_paths_and_releases_temp_db() {
        let (core_db, core_paths) = load_core_ui_fonts();
        let mut seen_paths: FxHashSet<String> =
            core_paths.iter().map(|p| normalize_path_key(p)).collect();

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
