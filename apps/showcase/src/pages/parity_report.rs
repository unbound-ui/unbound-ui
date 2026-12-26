// lang-allow: bilingual page metadata; Chinese is the zh-CN half

use std::path::{Path, PathBuf};

use accesskit::Role;
use unbound_app::AssetHub;
use unbound_asset::AssetId;
use unbound_input::CursorKind;
use unbound_math::{Rect, Vec2};
use unbound_widgets::image::{ImageDesc, ObjectFit, emit_image_with_assets};
use unbound_widgets::{ControlState, WidgetCatalogId};

use super::{DemoCtx, DemoKind, ExampleDef, PageId, PageInfo};
use crate::canvas::{AlignX, AlignY, Canvas};
use crate::state::GalleryState;
use crate::target::{self, Target};
use crate::widgets::{self, ButtonVariant};

pub const PARITY_INFO: PageInfo = PageInfo {
    title: "WinUI 3 pixel parity",
    short: "Pixel parity",
    description: "Master-detail parity inspector with status/theme/backdrop filtering, ΔE sorting, and Side-by-Side / Curtain / Overlay comparison views.",
    crates: &["tools/winui-reference", "apps/showcase/src/png_diff.rs"],
    keywords: "winui parity delta e screenshot pixel comparison heatmap reference roi curtain overlay filter",
};

pub const PARITY_EXAMPLES: &[ExampleDef] = &[ExampleDef::new(
    "Reference / unbound-ui / ROI ΔE",
    "Interactive master-detail parity inspector rendered without ExampleCard chrome.",
    &["tools/winui-reference", "apps/showcase/src/png_diff.rs"],
    r#"just parity diff --only-failed"#,
    "Master-detail parity report with status filter, sorting, Side-by-Side, Curtain wipe, and Overlay comparison views.",
    &[],
    DemoKind::ParityReport,
)
.with_height(640.0)];

const REPORT_DIR: &str = "target/parity";
const REFERENCE_FALLBACK: &str = "tools/winui-reference/captures";

pub const REFRESH_PART: u16 = 9_000;
pub const STATUS_FILTER_BASE: u16 = 9_010;
pub const THEME_FILTER_PART: u16 = 9_020;
pub const BACKDROP_FILTER_PART: u16 = 9_021;
pub const SORT_MODE_PART: u16 = 9_022;
pub const RESET_FILTER_PART: u16 = 9_023;
pub const DISABLED_TOGGLE_PART: u16 = 9_024;
pub const VIEW_MODE_BASE: u16 = 9_030;
pub const ZOOM_BASE: u16 = 9_040;
pub const CURTAIN_STAGE_PART: u16 = 9_050;
pub const CURTAIN_LOCK_PART: u16 = 9_051;
pub const CURTAIN_AUTO_PART: u16 = 9_052;
pub const CURTAIN_DIR_PART: u16 = 9_053;
pub const OVERLAY_SOURCE_BASE: u16 = 9_060;
pub const OVERLAY_SPLIT_BASE: u16 = 9_065;
pub const CASE_ROW_BASE: u16 = 1_000;

const TOOLBAR_HEIGHT: f32 = 96.0;
const TOOLBAR_GAP: f32 = 12.0;
const SPLIT_GAP: f32 = 12.0;
const LIST_PAD: f32 = 8.0;
const LIST_ROW_H: f32 = 52.0;
const LIST_ROW_GAP: f32 = 6.0;
const LIST_SCROLLBAR_W: f32 = 6.0;
const LIST_SCROLLBAR_INSET_RIGHT: f32 = 5.0;
const LIST_SCROLLBAR_GAP: f32 = 5.0;
const LIST_SCROLLBAR_MIN_THUMB: f32 = 24.0;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ParityListScrollbar {
    pub track: Rect,
    pub hit_rect: Rect,
    pub thumb_h: f32,
    pub max_scroll: f32,
}

impl ParityListScrollbar {
    #[must_use]
    pub fn thumb_top(&self, scroll: f32) -> f32 {
        let t = if self.max_scroll > 0.0 {
            (scroll / self.max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.track.origin.y + (self.track.size.y - self.thumb_h) * t
    }

    #[must_use]
    pub fn thumb_rect(&self, scroll: f32) -> Rect {
        Rect::new(
            self.track.origin.x,
            self.thumb_top(scroll),
            self.track.size.x,
            self.thumb_h,
        )
    }

    #[must_use]
    pub fn scroll_for(&self, thumb_top: f32) -> f32 {
        let span = (self.track.size.y - self.thumb_h).max(1.0);
        let t = ((thumb_top - self.track.origin.y) / span).clamp(0.0, 1.0);
        t * self.max_scroll
    }
}

#[must_use]
pub fn list_content_height(case_count: usize) -> f32 {
    if case_count == 0 {
        0.0
    } else {
        case_count as f32 * LIST_ROW_H + case_count.saturating_sub(1) as f32 * LIST_ROW_GAP
    }
}

#[must_use]
pub fn list_viewport_height(pane: Rect) -> f32 {
    (pane.size.y - LIST_PAD * 2.0).max(0.0)
}

#[must_use]
pub fn list_max_scroll(pane: Rect, case_count: usize) -> f32 {
    (list_content_height(case_count) - list_viewport_height(pane)).max(0.0)
}

#[must_use]
pub fn list_scrollbar_geometry(pane: Rect, case_count: usize) -> Option<ParityListScrollbar> {
    let viewport_h = list_viewport_height(pane);
    let content_h = list_content_height(case_count);
    let max_scroll = (content_h - viewport_h).max(0.0);
    if max_scroll <= 1.0 || viewport_h <= 1.0 {
        return None;
    }
    let track = Rect::new(
        pane.max().x - LIST_SCROLLBAR_INSET_RIGHT - LIST_SCROLLBAR_W,
        pane.origin.y + LIST_PAD,
        LIST_SCROLLBAR_W,
        viewport_h,
    );
    let hit_w = 14.0_f32.min(pane.size.x);
    let hit_x = (track.origin.x - 4.0)
        .max(pane.origin.x)
        .min(pane.max().x - hit_w);
    let hit_rect = Rect::new(hit_x, track.origin.y, hit_w, track.size.y);
    let thumb_h = (track.size.y * viewport_h / content_h.max(1.0))
        .clamp(LIST_SCROLLBAR_MIN_THUMB, track.size.y);
    Some(ParityListScrollbar {
        track,
        hit_rect,
        thumb_h,
        max_scroll,
    })
}

#[must_use]
pub fn stage_height(_case_count: usize, _stage_width: f32) -> f32 {
    640.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParityStatus {
    Pass,
    Fail,
    Invalid,
    Exempt,
}

impl ParityStatus {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "pass" => Some(Self::Pass),
            "fail" => Some(Self::Fail),
            "invalid" => Some(Self::Invalid),
            "exempt" | "known-aa" => Some(Self::Exempt),
            _ => None,
        }
    }

    #[must_use]
    pub const fn severity_rank(self) -> u8 {
        match self {
            Self::Fail => 0,
            Self::Invalid => 1,
            Self::Exempt => 2,
            Self::Pass => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParityStatusFilter {
    #[default]
    All,
    Issues,
    Fail,
    Invalid,
    Exempt,
    Pass,
}

impl ParityStatusFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Issues,
        Self::Fail,
        Self::Invalid,
        Self::Exempt,
        Self::Pass,
    ];

    #[must_use]
    pub const fn from_index(index: u16) -> Option<Self> {
        match index {
            0 => Some(Self::All),
            1 => Some(Self::Issues),
            2 => Some(Self::Fail),
            3 => Some(Self::Invalid),
            4 => Some(Self::Exempt),
            5 => Some(Self::Pass),
            _ => None,
        }
    }

    #[must_use]
    pub const fn matches(self, status: ParityStatus) -> bool {
        match self {
            Self::All => true,
            Self::Issues => matches!(status, ParityStatus::Fail | ParityStatus::Invalid),
            Self::Fail => matches!(status, ParityStatus::Fail),
            Self::Invalid => matches!(status, ParityStatus::Invalid),
            Self::Exempt => matches!(status, ParityStatus::Exempt),
            Self::Pass => matches!(status, ParityStatus::Pass),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParityThemeFilter {
    #[default]
    All,
    Light,
    Dark,
}

impl ParityThemeFilter {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::All,
        }
    }

    #[must_use]
    pub fn matches(self, theme: &str) -> bool {
        match self {
            Self::All => true,
            Self::Light => theme.eq_ignore_ascii_case("light"),
            Self::Dark => theme.eq_ignore_ascii_case("dark"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParityBackdropFilter {
    #[default]
    All,
    Solid,
    Mica,
    Acrylic,
}

impl ParityBackdropFilter {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Solid,
            Self::Solid => Self::Mica,
            Self::Mica => Self::Acrylic,
            Self::Acrylic => Self::All,
        }
    }

    #[must_use]
    pub fn matches(self, backdrop: &str) -> bool {
        match self {
            Self::All => true,
            Self::Solid => backdrop.eq_ignore_ascii_case("solid"),
            Self::Mica => backdrop.eq_ignore_ascii_case("mica"),
            Self::Acrylic => backdrop.eq_ignore_ascii_case("acrylic"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParitySortMode {
    #[default]
    SeverityThenDeDesc,
    NameAsc,
}

impl ParitySortMode {
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::SeverityThenDeDesc => Self::NameAsc,
            Self::NameAsc => Self::SeverityThenDeDesc,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParityViewMode {
    SideBySide,
    #[default]
    Curtain,
    Overlay,
}

impl ParityViewMode {
    #[must_use]
    pub const fn from_index(index: u16) -> Option<Self> {
        match index {
            0 => Some(Self::SideBySide),
            1 => Some(Self::Curtain),
            2 => Some(Self::Overlay),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParityInspectorState {
    pub status_filter: ParityStatusFilter,
    pub theme_filter: ParityThemeFilter,
    pub backdrop_filter: ParityBackdropFilter,
    pub sort_mode: ParitySortMode,
    pub selected_case: Option<String>,
    pub view_mode: ParityViewMode,
    pub show_disabled: bool,
    pub curtain_ratio: f32,
    pub curtain_locked: bool,
    pub curtain_auto_sweep: bool,
    pub curtain_vertical: bool,
    pub curtain_sweep_dir: f32,
    pub overlay_show_heatmap: bool,
    pub overlay_split: f32,
    pub zoom: u8,
    pub list_scroll: f32,
    pub initialized_for_report: bool,
    pub curtain_stage_rect: core::cell::Cell<Option<Rect>>,
    pub list_pane_rect: core::cell::Cell<Option<Rect>>,
    pub list_scrollbar: core::cell::Cell<Option<ParityListScrollbar>>,
}

impl Default for ParityInspectorState {
    fn default() -> Self {
        Self {
            status_filter: ParityStatusFilter::All,
            theme_filter: ParityThemeFilter::All,
            backdrop_filter: ParityBackdropFilter::All,
            sort_mode: ParitySortMode::SeverityThenDeDesc,
            selected_case: None,
            view_mode: ParityViewMode::Curtain,
            show_disabled: false,
            curtain_ratio: 0.5,
            curtain_locked: false,
            curtain_auto_sweep: false,
            curtain_vertical: false,
            curtain_sweep_dir: 1.0,
            overlay_show_heatmap: true,
            overlay_split: 0.5,
            zoom: 1,
            list_scroll: 0.0,
            initialized_for_report: false,
            curtain_stage_rect: core::cell::Cell::new(None),
            list_pane_rect: core::cell::Cell::new(None),
            list_scrollbar: core::cell::Cell::new(None),
        }
    }
}

impl ParityInspectorState {
    pub fn auto_focus_for_report(&mut self, report: &ParityReport) {
        if !self.initialized_for_report {
            self.status_filter = if report.failed + report.invalid > 0 {
                ParityStatusFilter::Issues
            } else {
                ParityStatusFilter::All
            };
            self.initialized_for_report = true;
        }
    }

    pub fn reset_filters(&mut self) {
        self.status_filter = ParityStatusFilter::All;
        self.theme_filter = ParityThemeFilter::All;
        self.backdrop_filter = ParityBackdropFilter::All;
        self.show_disabled = false;
        self.list_scroll = 0.0;
    }

    #[must_use]
    pub fn has_active_filters(&self) -> bool {
        self.status_filter != ParityStatusFilter::All
            || self.theme_filter != ParityThemeFilter::All
            || self.backdrop_filter != ParityBackdropFilter::All
            || self.show_disabled
    }

    pub fn scrub_curtain(&mut self, pointer: Vec2) -> bool {
        if self.view_mode != ParityViewMode::Curtain
            || self.curtain_locked
            || self.curtain_auto_sweep
        {
            return false;
        }
        let Some(rect) = self.curtain_stage_rect.get() else {
            return false;
        };
        if !rect.contains_point(pointer) || rect.size.x <= 1.0 || rect.size.y <= 1.0 {
            return false;
        }
        let ratio = if self.curtain_vertical {
            (pointer.y - rect.origin.y) / rect.size.y
        } else {
            (pointer.x - rect.origin.x) / rect.size.x
        }
        .clamp(0.02, 0.98);
        if (ratio - self.curtain_ratio).abs() > 0.002 {
            self.curtain_ratio = ratio;
            return true;
        }
        false
    }

    pub fn tick_curtain(&mut self, dt: f32) -> bool {
        if self.view_mode != ParityViewMode::Curtain
            || !self.curtain_auto_sweep
            || self.curtain_locked
        {
            return false;
        }
        let step = dt.clamp(0.0, 0.05) * 2.8;
        if step <= 0.0 {
            return false;
        }
        let mut next = self.curtain_ratio + self.curtain_sweep_dir * step;
        if next >= 0.98 {
            next = 0.98;
            self.curtain_sweep_dir = -1.0;
        } else if next <= 0.02 {
            next = 0.02;
            self.curtain_sweep_dir = 1.0;
        }
        self.curtain_ratio = next;
        true
    }

    pub fn step_selection(&mut self, report: &ParityReport, query: &str, delta: isize) -> bool {
        let filtered = filtered_case_indices(report, self, query);
        if filtered.is_empty() {
            return false;
        }
        let current_pos = self
            .selected_case
            .as_deref()
            .and_then(|name| {
                filtered
                    .iter()
                    .position(|&idx| report.cases[idx].name == name)
            })
            .unwrap_or(0);
        let next_pos =
            (current_pos as isize + delta).clamp(0, filtered.len() as isize - 1) as usize;
        let next_name = report.cases[filtered[next_pos]].name.clone();
        if self.selected_case.as_deref() != Some(next_name.as_str()) {
            self.selected_case = Some(next_name);
            let row_top = next_pos as f32 * (LIST_ROW_H + LIST_ROW_GAP);
            if row_top < self.list_scroll {
                self.list_scroll = row_top;
            } else if let Some(pane) = self.list_pane_rect.get() {
                let viewport_h = list_viewport_height(pane);
                let row_bottom = row_top + LIST_ROW_H;
                if row_bottom > self.list_scroll + viewport_h {
                    self.list_scroll = (row_bottom - viewport_h).max(0.0);
                }
            }
            if let Some(pane) = self.list_pane_rect.get() {
                let max_scroll = list_max_scroll(pane, filtered.len());
                self.list_scroll = self.list_scroll.clamp(0.0, max_scroll);
            }
            return true;
        }
        false
    }
}

#[derive(Debug)]
pub struct ParityCase {
    pub name: String,
    pub control: String,
    pub state: String,
    pub theme: String,
    pub backdrop: String,
    pub mean_de: f32,
    pub p95_de: f32,
    pub p99_de: f32,
    pub over_limit_ratio: f32,
    pub intrinsic_matches: bool,
    pub cache_hit: bool,
    pub bbox_delta: [i64; 4],
    pub status: ParityStatus,
    pub images: [Option<AssetId>; 3],
    pub image_keys: [u64; 3],
}

#[derive(Debug)]
pub struct ParityReport {
    pub cases: Vec<ParityCase>,
    pub passed: usize,
    pub failed: usize,
    pub invalid: usize,
    pub exempt: usize,
    pub cache_hits: usize,
    pub error: Option<String>,
    pub hint: String,
}

impl ParityReport {
    #[must_use]
    pub fn load(hub: &mut AssetHub, previous: Option<&Self>) -> Self {
        let hint = next_step_hint();
        let root = Path::new(REPORT_DIR);
        let json = match std::fs::read_to_string(root.join("report.json")) {
            Ok(text) => text,
            Err(error) => {
                return Self {
                    cases: Vec::new(),
                    passed: 0,
                    failed: 0,
                    invalid: 0,
                    exempt: 0,
                    cache_hits: 0,
                    error: Some(format!("{REPORT_DIR}/report.json: {error}")),
                    hint,
                };
            }
        };
        let reference = reference_dir(root);
        let ours = root.join("ours");
        let heat = root.join("heat");
        let previous_images: std::collections::HashMap<&str, ([u64; 3], [Option<AssetId>; 3])> =
            previous
                .map(|report| {
                    report
                        .cases
                        .iter()
                        .map(|case| (case.name.as_str(), (case.image_keys, case.images)))
                        .collect()
                })
                .unwrap_or_default();
        let mut cases = parse_cases(&json);
        for case in &mut cases {
            for which in 0..3 {
                let dir: &Path = match which {
                    0 => &reference,
                    1 => &ours,
                    _ => &heat,
                };
                let Ok(bytes) = std::fs::read(dir.join(format!("{}.png", case.name))) else {
                    continue;
                };
                let key = content_key(&bytes);
                case.image_keys[which] = key;
                let reused = previous_images
                    .get(case.name.as_str())
                    .filter(|entry| entry.0[which] == key)
                    .map(|entry| entry.1[which]);
                if let Some(image) = reused {
                    case.images[which] = image;
                    continue;
                }
                case.images[which] = Some(hub.request_png(bytes));
            }
        }
        let passed = cases
            .iter()
            .filter(|c| c.status == ParityStatus::Pass)
            .count();
        let failed = cases
            .iter()
            .filter(|c| c.status == ParityStatus::Fail)
            .count();
        let invalid = cases
            .iter()
            .filter(|c| c.status == ParityStatus::Invalid)
            .count();
        let exempt = cases
            .iter()
            .filter(|c| c.status == ParityStatus::Exempt)
            .count();
        let cache_hits = cases.iter().filter(|c| c.cache_hit).count();
        if cases.is_empty() {
            return Self {
                cases,
                passed,
                failed,
                invalid,
                exempt,
                cache_hits,
                error: Some(format!("{REPORT_DIR}/report.json 中没有用例")),
                hint,
            };
        }
        Self {
            cases,
            passed,
            failed,
            invalid,
            exempt,
            cache_hits,
            error: None,
            hint,
        }
    }
}

#[must_use]
pub fn filtered_case_indices(
    report: &ParityReport,
    inspector: &ParityInspectorState,
    query: &str,
) -> Vec<usize> {
    let needle = query.trim().to_ascii_lowercase();
    let mut indices: Vec<usize> = report
        .cases
        .iter()
        .enumerate()
        .filter(|(_, case)| {
            if !inspector.status_filter.matches(case.status) {
                return false;
            }
            if !inspector.theme_filter.matches(&case.theme) {
                return false;
            }
            if !inspector.backdrop_filter.matches(&case.backdrop) {
                return false;
            }
            if !case.state.is_empty() {
                let is_disabled = case.state.eq_ignore_ascii_case("disabled");
                if inspector.show_disabled != is_disabled {
                    return false;
                }
            }
            if !needle.is_empty() {
                let hay = format!(
                    "{} {} {} {} {}",
                    case.name, case.control, case.state, case.theme, case.backdrop
                )
                .to_ascii_lowercase();
                if !hay.contains(&needle) {
                    return false;
                }
            }
            true
        })
        .map(|(idx, _)| idx)
        .collect();

    match inspector.sort_mode {
        ParitySortMode::SeverityThenDeDesc => {
            indices.sort_by(|&a, &b| {
                let ca = &report.cases[a];
                let cb = &report.cases[b];
                ca.status
                    .severity_rank()
                    .cmp(&cb.status.severity_rank())
                    .then_with(|| cb.mean_de.total_cmp(&ca.mean_de))
                    .then_with(|| ca.name.cmp(&cb.name))
            });
        }
        ParitySortMode::NameAsc => {
            indices.sort_by(|&a, &b| report.cases[a].name.cmp(&report.cases[b].name));
        }
    }
    indices
}

fn next_step_hint() -> String {
    if Path::new("justfile").is_file() {
        if Path::new(REFERENCE_FALLBACK).is_dir() {
            "just parity".to_string()
        } else {
            "just parity-capture && just parity".to_string()
        }
    } else {
        r"showcase --parity-run --reference tools\winui-reference\captures --out target\parity"
            .to_string()
    }
}

fn content_key(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn parse_cases(json: &str) -> Vec<ParityCase> {
    let mut cases = Vec::new();
    for line in json.lines() {
        if !line.contains("\"name\"") {
            continue;
        }
        let Some(name) = string_value(line, "name") else {
            continue;
        };
        let reference_bbox = bbox_value(line, "referenceBbox");
        let ours_bbox = bbox_value(line, "oursBbox");
        let bbox_delta = std::array::from_fn(|index| ours_bbox[index] - reference_bbox[index]);
        let pass = bool_value(line, "pass").unwrap_or(false);
        let status = string_value(line, "status")
            .and_then(|text| ParityStatus::parse(&text))
            .unwrap_or(if pass {
                ParityStatus::Pass
            } else {
                ParityStatus::Fail
            });
        cases.push(ParityCase {
            name,
            control: string_value(line, "control").unwrap_or_default(),
            state: string_value(line, "state").unwrap_or_default(),
            theme: string_value(line, "theme").unwrap_or_default(),
            backdrop: string_value(line, "backdrop").unwrap_or_else(|| "solid".into()),
            mean_de: number_value(line, "meanDe").unwrap_or(0.0) as f32,
            p95_de: number_value(line, "p95De").unwrap_or(0.0) as f32,
            p99_de: number_value(line, "p99De").unwrap_or(0.0) as f32,
            over_limit_ratio: number_value(line, "overLimitRatio").unwrap_or(0.0) as f32,
            intrinsic_matches: bool_value(line, "intrinsicMatches").unwrap_or(true),
            cache_hit: bool_value(line, "cacheHit").unwrap_or(false),
            bbox_delta,
            status,
            images: std::array::from_fn(|_| None),
            image_keys: [0; 3],
        });
    }
    cases
}

fn reference_dir(root: &Path) -> PathBuf {
    let packaged = root.join("reference");
    if packaged.is_dir() {
        packaged
    } else {
        PathBuf::from(REFERENCE_FALLBACK)
    }
}

fn parity_node(part: u16) -> u64 {
    target::id(Target::Demo(PageId::Parity.index() as u8, 0, part))
}

pub fn report(ctx: &mut DemoCtx<'_, '_>) {
    draw_inspector(ctx.canvas, ctx.state, ctx.rect);
}

pub fn draw_inspector(canvas: &mut Canvas<'_>, state: &GalleryState, rect: Rect) {
    let zh = state.locale.is_zh();
    state.parity_inspector.curtain_stage_rect.set(None);
    state.parity_inspector.list_pane_rect.set(None);
    state.parity_inspector.list_scrollbar.set(None);

    let Some(report) = state.demo.parity_report.as_ref() else {
        draw_empty_card(
            canvas,
            rect,
            if zh {
                "正在载入差分报告…"
            } else {
                "Loading the parity report…"
            },
            "",
            zh,
            false,
        );
        return;
    };
    if let Some(error) = &report.error {
        let body = if zh {
            format!(
                "未找到可用的差分产物：{error}\n先运行 `{}`，再回到本页。",
                report.hint
            )
        } else {
            format!(
                "No parity artifacts were found: {error}\nRun `{}` first, then reopen this page.",
                report.hint
            )
        };
        draw_empty_card(
            canvas,
            rect,
            if zh {
                "差分报告不可用"
            } else {
                "Parity report unavailable"
            },
            &body,
            zh,
            true,
        );
        return;
    }

    let inspector = &state.parity_inspector;
    let filtered = filtered_case_indices(report, inspector, state.search.text());

    let toolbar = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, TOOLBAR_HEIGHT);
    draw_toolbar(canvas, state, report, toolbar, filtered.len(), zh);

    let body_top = toolbar.max().y + TOOLBAR_GAP;
    let body_h = (rect.max().y - body_top).max(120.0);
    let left_w = (rect.size.x * 0.30)
        .clamp(228.0, 330.0)
        .min((rect.size.x - 280.0).max(180.0));
    let left_rect = Rect::new(rect.origin.x, body_top, left_w, body_h);
    let right_rect = Rect::new(
        left_rect.max().x + SPLIT_GAP,
        body_top,
        (rect.size.x - left_w - SPLIT_GAP).max(260.0),
        body_h,
    );

    inspector.list_pane_rect.set(Some(left_rect));
    let selected_idx = draw_master_list(canvas, state, report, &filtered, left_rect, zh);
    draw_detail_stage(canvas, state, report, selected_idx, right_rect, zh);
}

fn draw_toolbar(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    report: &ParityReport,
    rect: Rect,
    matched_count: usize,
    zh: bool,
) {
    let palette = *canvas.palette;
    let inspector = &state.parity_inspector;
    canvas.rect(rect, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);

    let ratio = (report.passed + report.exempt) as f32 / report.cases.len().max(1) as f32;
    let summary_text = if zh {
        format!(
            "像素对照检视台 · 已收口 {:.0}%（{} / {}）· 显示 {} 条",
            ratio * 100.0,
            report.passed + report.exempt,
            report.cases.len(),
            matched_count
        )
    } else {
        format!(
            "Parity Inspector · {:.0}% settled ({} / {}) · showing {}",
            ratio * 100.0,
            report.passed + report.exempt,
            report.cases.len(),
            matched_count
        )
    };
    canvas.text(
        &summary_text,
        Rect::new(
            rect.origin.x + 14.0,
            rect.origin.y + 10.0,
            (rect.size.x - 260.0).max(180.0),
            22.0,
        ),
        13.5,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    let bar = Rect::new(rect.max().x - 236.0, rect.origin.y + 17.0, 116.0, 8.0);
    canvas.rect(bar, 4.0, palette.control_track, 0, 0.0, 0.0);
    canvas.rect(
        Rect::new(bar.origin.x, bar.origin.y, bar.size.x * ratio, bar.size.y),
        4.0,
        if report.failed + report.invalid > 0 {
            palette.warning
        } else {
            palette.success
        },
        0,
        0.0,
        0.0,
    );

    widgets::button(
        canvas,
        parity_node(REFRESH_PART),
        Rect::new(rect.max().x - 106.0, rect.origin.y + 8.0, 92.0, 26.0),
        if zh { "刷新" } else { "Refresh" },
        ButtonVariant::Secondary,
        true,
    );

    let row_y = rect.origin.y + 52.0;
    let mut x = rect.origin.x + 14.0;
    let status_pills = [
        (
            0u16,
            ParityStatusFilter::All,
            if zh {
                format!("全部 ({})", report.cases.len())
            } else {
                format!("All ({})", report.cases.len())
            },
        ),
        (
            1u16,
            ParityStatusFilter::Issues,
            if zh {
                format!("问题 ({})", report.failed + report.invalid)
            } else {
                format!("Issues ({})", report.failed + report.invalid)
            },
        ),
        (
            2u16,
            ParityStatusFilter::Fail,
            if zh {
                format!("失败 ({})", report.failed)
            } else {
                format!("Fail ({})", report.failed)
            },
        ),
        (
            3u16,
            ParityStatusFilter::Invalid,
            if zh {
                format!("无效 ({})", report.invalid)
            } else {
                format!("Invalid ({})", report.invalid)
            },
        ),
        (
            4u16,
            ParityStatusFilter::Exempt,
            if zh {
                format!("豁免 ({})", report.exempt)
            } else {
                format!("Exempt ({})", report.exempt)
            },
        ),
        (
            5u16,
            ParityStatusFilter::Pass,
            if zh {
                format!("通过 ({})", report.passed)
            } else {
                format!("Pass ({})", report.passed)
            },
        ),
    ];
    for (idx, filter, label) in status_pills {
        let w = canvas.labels.measure(&label, 12.0).x + 18.0;
        if x + w > rect.max().x - 240.0 {
            break;
        }
        let pill = Rect::new(x, row_y, w, 26.0);
        let active = inspector.status_filter == filter;
        draw_filter_pill(
            canvas,
            pill,
            parity_node(STATUS_FILTER_BASE + idx),
            &label,
            active,
        );
        x += w + 6.0;
    }

    let theme_label = match inspector.theme_filter {
        ParityThemeFilter::All => {
            if zh {
                "主题: 全部"
            } else {
                "Theme: All"
            }
        }
        ParityThemeFilter::Light => {
            if zh {
                "主题: 浅色"
            } else {
                "Theme: Light"
            }
        }
        ParityThemeFilter::Dark => {
            if zh {
                "主题: 深色"
            } else {
                "Theme: Dark"
            }
        }
    };
    let backdrop_label = match inspector.backdrop_filter {
        ParityBackdropFilter::All => {
            if zh {
                "后景: 全部"
            } else {
                "Backdrop: All"
            }
        }
        ParityBackdropFilter::Solid => {
            if zh {
                "后景: Solid"
            } else {
                "Backdrop: Solid"
            }
        }
        ParityBackdropFilter::Mica => {
            if zh {
                "后景: Mica"
            } else {
                "Backdrop: Mica"
            }
        }
        ParityBackdropFilter::Acrylic => {
            if zh {
                "后景: Acrylic"
            } else {
                "Backdrop: Acrylic"
            }
        }
    };
    let sort_label = match inspector.sort_mode {
        ParitySortMode::SeverityThenDeDesc => {
            if zh {
                "排序: ΔE ↓"
            } else {
                "Sort: ΔE ↓"
            }
        }
        ParitySortMode::NameAsc => {
            if zh {
                "排序: A-Z"
            } else {
                "Sort: A-Z"
            }
        }
    };

    let mut rx = rect.max().x - 14.0;
    if inspector.has_active_filters() {
        let reset_label = if zh { "重置" } else { "Reset" };
        let w = canvas.labels.measure(reset_label, 12.0).x + 16.0;
        rx -= w;
        draw_filter_pill(
            canvas,
            Rect::new(rx, row_y, w, 26.0),
            parity_node(RESET_FILTER_PART),
            reset_label,
            false,
        );
        rx -= 6.0;
    }
    let disabled_label = if inspector.show_disabled {
        if zh { "禁用态: 开" } else { "Disabled: On" }
    } else if zh {
        "禁用态: 关"
    } else {
        "Disabled: Off"
    };
    for (part, label, active) in [
        (
            SORT_MODE_PART,
            sort_label,
            inspector.sort_mode == ParitySortMode::NameAsc,
        ),
        (
            DISABLED_TOGGLE_PART,
            disabled_label,
            inspector.show_disabled,
        ),
        (
            BACKDROP_FILTER_PART,
            backdrop_label,
            inspector.backdrop_filter != ParityBackdropFilter::All,
        ),
        (
            THEME_FILTER_PART,
            theme_label,
            inspector.theme_filter != ParityThemeFilter::All,
        ),
    ] {
        let w = canvas.labels.measure(label, 12.0).x + 16.0;
        if rx - w < x + 8.0 {
            break;
        }
        rx -= w;
        draw_filter_pill(
            canvas,
            Rect::new(rx, row_y, w, 26.0),
            parity_node(part),
            label,
            active,
        );
        rx -= 6.0;
    }
}

fn draw_filter_pill(canvas: &mut Canvas<'_>, rect: Rect, node: u64, label: &str, active: bool) {
    let palette = *canvas.palette;
    let visual = canvas.visual(node, active);
    let fill = if visual.is_pressed() {
        palette.selection_fill
    } else if active || visual.is_hovered() {
        palette.primary_soft
    } else {
        palette.surface
    };
    let fg = if active {
        palette.primary
    } else {
        palette.text
    };
    canvas.rect(rect, 4.0, fill, palette.card_border, 1.0, 0.0);
    if active {
        let bar_w = (rect.size.x - 12.0).max(8.0);
        let bar_x = rect.origin.x + (rect.size.x - bar_w) * 0.5;
        canvas.rect(
            Rect::new(bar_x, rect.max().y - 2.0, bar_w, 2.0),
            0.0,
            palette.primary,
            0,
            0.0,
            0.0,
        );
    }
    canvas.text(label, rect, 12.0, fg, AlignX::Center, AlignY::Center);
    canvas.control(
        node,
        rect,
        Role::Button,
        label,
        CursorKind::Pointer,
        active,
        false,
    );
}

fn draw_master_list(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    report: &ParityReport,
    filtered: &[usize],
    rect: Rect,
    zh: bool,
) -> Option<usize> {
    let palette = *canvas.palette;
    let inspector = &state.parity_inspector;
    canvas.rect(rect, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);

    if filtered.is_empty() {
        canvas.text_wrapped(
            if zh {
                "当前筛选条件下没有匹配的用例。"
            } else {
                "No parity cases match the current filters."
            },
            Rect::new(
                rect.origin.x + 16.0,
                rect.origin.y + 24.0,
                rect.size.x - 32.0,
                44.0,
            ),
            12.0,
            palette.text_muted,
        );
        widgets::button(
            canvas,
            parity_node(RESET_FILTER_PART),
            Rect::new(rect.origin.x + 16.0, rect.origin.y + 76.0, 120.0, 30.0),
            if zh { "重置筛选" } else { "Reset filters" },
            ButtonVariant::Primary,
            true,
        );
        return None;
    }

    let selected_idx = inspector
        .selected_case
        .as_deref()
        .and_then(|name| {
            filtered
                .iter()
                .copied()
                .find(|&idx| report.cases[idx].name == name)
        })
        .unwrap_or(filtered[0]);

    let inner = Rect::new(
        rect.origin.x + LIST_PAD,
        rect.origin.y + LIST_PAD,
        (rect.size.x - LIST_PAD * 2.0).max(0.0),
        (rect.size.y - LIST_PAD * 2.0).max(0.0),
    );
    let scrollbar = list_scrollbar_geometry(rect, filtered.len());
    inspector.list_scrollbar.set(scrollbar);
    let scroll = scrollbar.map_or(0.0, |bar| inspector.list_scroll.clamp(0.0, bar.max_scroll));
    let row_w = match scrollbar {
        Some(bar) => (bar.track.origin.x - LIST_SCROLLBAR_GAP - inner.origin.x).max(40.0),
        None => inner.size.x,
    };
    canvas.begin_clip(inner);
    let mut y = inner.origin.y - scroll;
    for (pos, &case_idx) in filtered.iter().enumerate() {
        let row = Rect::new(inner.origin.x, y, row_w, LIST_ROW_H);
        y += LIST_ROW_H + LIST_ROW_GAP;
        if row.max().y < inner.origin.y - 4.0 || row.origin.y > inner.max().y + 4.0 {
            continue;
        }
        let case = &report.cases[case_idx];
        let is_selected = case_idx == selected_idx;
        let node = parity_node(CASE_ROW_BASE + pos as u16);
        let visual = canvas.visual(node, is_selected);
        let bg = if is_selected {
            palette.primary_soft
        } else if visual.is_hovered() {
            palette.surface
        } else {
            palette.card_bg
        };
        let border = if is_selected {
            palette.primary
        } else {
            palette.card_border
        };
        canvas.rect(row, 8.0, bg, border, 1.0, 0.0);

        let (status_text, status_fg, _status_bg) = status_style(palette, case.status, zh);
        let badge_w = widgets::measure_status_dot_label(canvas, status_text, 12.0);
        let badge = Rect::new(
            row.max().x - badge_w - 8.0,
            row.origin.y + 6.0,
            badge_w,
            20.0,
        );
        widgets::status_dot_label(
            canvas,
            badge,
            status_text,
            status_fg,
            palette.text_muted,
            12.0,
        );

        let title = if case.control.is_empty() {
            case.name.clone()
        } else {
            format!("{} · {}", case.control, case.state)
        };
        canvas.text(
            &title,
            Rect::new(
                row.origin.x + 10.0,
                row.origin.y + 7.0,
                (row.size.x - badge_w - 24.0).max(40.0),
                18.0,
            ),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        let meta = format!(
            "{} · {} · ΔE {:.2}",
            case.theme, case.backdrop, case.mean_de
        );
        canvas.text(
            &meta,
            Rect::new(
                row.origin.x + 10.0,
                row.origin.y + 28.0,
                row.size.x - 20.0,
                16.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        canvas.control(
            node,
            row,
            Role::ListItem,
            &title,
            CursorKind::Pointer,
            is_selected,
            false,
        );
    }
    canvas.end_clip();

    if let Some(bar) = scrollbar {
        let bar_node = target::id(Target::ParityListScrollbar);
        let visual = canvas.visual(bar_node, false);
        let thumb_fill = if visual.is_pressed() {
            palette.text
        } else if visual.is_hovered() {
            palette.text_muted
        } else {
            unbound_theme::Token::SCROLLBAR_THUMB.raw()
        };
        canvas.rect(bar.track, 3.0, palette.control_track, 0, 0.0, 0.0);
        canvas.rect(bar.thumb_rect(scroll), 3.0, thumb_fill, 0, 0.0, 0.0);
        canvas.control(
            bar_node,
            bar.hit_rect,
            Role::ScrollBar,
            if zh {
                "用例列表滚动条"
            } else {
                "Parity case list scrollbar"
            },
            CursorKind::Pointer,
            false,
            false,
        );
    }

    Some(selected_idx)
}

fn draw_detail_stage(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    report: &ParityReport,
    selected_idx: Option<usize>,
    rect: Rect,
    zh: bool,
) {
    let palette = *canvas.palette;
    let inspector = &state.parity_inspector;
    canvas.rect(rect, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);

    let Some(case_idx) = selected_idx else {
        canvas.text(
            if zh {
                "请选择左侧任意用例进行像素对比"
            } else {
                "Select a case on the left to inspect"
            },
            rect,
            13.0,
            palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
        return;
    };
    let case = &report.cases[case_idx];

    let title = if case.control.is_empty() {
        case.name.clone()
    } else {
        format!(
            "{} · {} · {} · {}",
            case.control, case.state, case.theme, case.backdrop
        )
    };
    let (status_text, status_fg, _status_bg) = status_style(palette, case.status, zh);
    let badge_w = widgets::measure_status_dot_label(canvas, status_text, 12.0);
    let badge = Rect::new(
        rect.max().x - badge_w - 14.0,
        rect.origin.y + 12.0,
        badge_w,
        20.0,
    );
    widgets::status_dot_label(canvas, badge, status_text, status_fg, palette.text, 12.0);

    canvas.text(
        &title,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 10.0,
            (rect.size.x - badge_w - 40.0).max(120.0),
            22.0,
        ),
        14.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    let gates = format!(
        "ROI mean {:.2} · p95 {:.2} · >5ΔE {:.1}% · {} [{}, {}, {}, {}] · intrinsic {}",
        case.mean_de,
        case.p95_de,
        case.over_limit_ratio * 100.0,
        if zh { "包围盒Δ" } else { "bboxΔ" },
        case.bbox_delta[0],
        case.bbox_delta[1],
        case.bbox_delta[2],
        case.bbox_delta[3],
        if case.intrinsic_matches {
            "ok"
        } else {
            "drift"
        }
    );
    canvas.text(
        &gates,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 36.0,
            rect.size.x - 32.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    let ctrl_y = rect.origin.y + 62.0;
    let mut cx = rect.origin.x + 16.0;
    let modes = [
        (
            0u16,
            ParityViewMode::SideBySide,
            if zh { "并排 (1)" } else { "Side-by-Side (1)" },
        ),
        (
            1u16,
            ParityViewMode::Curtain,
            if zh { "卷帘 (2)" } else { "Curtain (2)" },
        ),
        (
            2u16,
            ParityViewMode::Overlay,
            if zh { "叠加 (3)" } else { "Overlay (3)" },
        ),
    ];
    for (idx, mode, label) in modes {
        let w = canvas.labels.measure(label, 12.0).x + 18.0;
        draw_filter_pill(
            canvas,
            Rect::new(cx, ctrl_y, w, 26.0),
            parity_node(VIEW_MODE_BASE + idx),
            label,
            inspector.view_mode == mode,
        );
        cx += w + 6.0;
    }

    let mut rx = rect.max().x - 16.0;
    for &(idx, z, label) in [(2u16, 4u8, "4x"), (1u16, 2u8, "2x"), (0u16, 1u8, "1x")].iter() {
        let w = 34.0;
        rx -= w;
        draw_filter_pill(
            canvas,
            Rect::new(rx, ctrl_y, w, 26.0),
            parity_node(ZOOM_BASE + idx),
            label,
            inspector.zoom == z,
        );
        rx -= 4.0;
    }

    match inspector.view_mode {
        ParityViewMode::Curtain => {
            let lock_label = if inspector.curtain_locked {
                if zh {
                    format!("已锁定 {:.0}%", inspector.curtain_ratio * 100.0)
                } else {
                    format!("Locked {:.0}%", inspector.curtain_ratio * 100.0)
                }
            } else if zh {
                format!("鼠标跟随 {:.0}%", inspector.curtain_ratio * 100.0)
            } else {
                format!("Hover Scrub {:.0}%", inspector.curtain_ratio * 100.0)
            };
            let auto_label = if zh { "自动扫描" } else { "Auto Sweep" };
            let dir_label = if inspector.curtain_vertical {
                if zh { "方向: 上下" } else { "Dir: V" }
            } else if zh {
                "方向: 左右"
            } else {
                "Dir: H"
            };
            let mut ox = cx + 8.0;
            for (part, label, active) in [
                (
                    CURTAIN_LOCK_PART,
                    lock_label.as_str(),
                    inspector.curtain_locked,
                ),
                (CURTAIN_AUTO_PART, auto_label, inspector.curtain_auto_sweep),
                (CURTAIN_DIR_PART, dir_label, inspector.curtain_vertical),
            ] {
                let w = canvas.labels.measure(label, 12.0).x + 16.0;
                if ox + w <= rx {
                    draw_filter_pill(
                        canvas,
                        Rect::new(ox, ctrl_y, w, 26.0),
                        parity_node(part),
                        label,
                        active,
                    );
                    ox += w + 4.0;
                }
            }
        }
        ParityViewMode::Overlay => {
            let src_ours = if zh { "叠加本框架" } else { "Ours" };
            let src_heat = if zh { "叠加热力图" } else { "Heatmap" };
            let mut ox = cx + 8.0;
            for (idx, label, active) in [
                (0u16, src_ours, !inspector.overlay_show_heatmap),
                (1u16, src_heat, inspector.overlay_show_heatmap),
            ] {
                let w = canvas.labels.measure(label, 12.0).x + 14.0;
                if ox + w <= rx {
                    draw_filter_pill(
                        canvas,
                        Rect::new(ox, ctrl_y, w, 26.0),
                        parity_node(OVERLAY_SOURCE_BASE + idx),
                        label,
                        active,
                    );
                    ox += w + 4.0;
                }
            }
            for (idx, pct, label) in [
                (0u16, 0.25f32, "25%"),
                (1u16, 0.50f32, "50%"),
                (2u16, 0.75f32, "75%"),
                (3u16, 1.0f32, "100%"),
            ] {
                let w = 36.0;
                if ox + w <= rx {
                    draw_filter_pill(
                        canvas,
                        Rect::new(ox, ctrl_y, w, 26.0),
                        parity_node(OVERLAY_SPLIT_BASE + idx),
                        label,
                        (inspector.overlay_split - pct).abs() < 0.05,
                    );
                    ox += w + 4.0;
                }
            }
        }
        ParityViewMode::SideBySide => {}
    }

    let stage = Rect::new(
        rect.origin.x + 16.0,
        ctrl_y + 38.0,
        rect.size.x - 32.0,
        (rect.max().y - (ctrl_y + 38.0) - 16.0).max(80.0),
    );
    match inspector.view_mode {
        ParityViewMode::SideBySide => draw_side_by_side(canvas, state, case, stage, zh),
        ParityViewMode::Curtain => draw_curtain_view(canvas, state, case, stage, zh),
        ParityViewMode::Overlay => draw_overlay_view(canvas, state, case, stage, zh),
    }
}

fn draw_side_by_side(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    case: &ParityCase,
    stage: Rect,
    zh: bool,
) {
    let palette = *canvas.palette;
    let gap = 10.0;
    let col_w = (stage.size.x - gap * 2.0) / 3.0;
    let img_h = (stage.size.y - 24.0).max(60.0);
    let zoom = f32::from(state.parity_inspector.zoom.max(1));
    let captions = [
        if zh {
            "WinUI 3 参考"
        } else {
            "WinUI 3 reference"
        },
        "unbound-ui",
        if zh {
            "ROI ΔE2000 热力图"
        } else {
            "ROI ΔE2000 heatmap"
        },
    ];
    for (which, image) in case.images.iter().enumerate() {
        let cell = Rect::new(
            stage.origin.x + which as f32 * (col_w + gap),
            stage.origin.y,
            col_w,
            img_h,
        );
        canvas.rect(cell, 8.0, palette.stage_bg, palette.stage_grid, 1.0, 0.0);
        draw_zoomed_asset(canvas, state, cell, *image, zoom, 200 + which as u16);
        canvas.text(
            captions[which],
            Rect::new(cell.origin.x, cell.max().y + 4.0, cell.size.x, 16.0),
            12.0,
            palette.text_muted,
            AlignX::Center,
            AlignY::Top,
        );
    }
}

fn draw_curtain_view(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    case: &ParityCase,
    stage: Rect,
    zh: bool,
) {
    let palette = *canvas.palette;
    let inspector = &state.parity_inspector;
    let frame = Rect::new(
        stage.origin.x,
        stage.origin.y,
        stage.size.x,
        (stage.size.y - 24.0).max(60.0),
    );
    inspector.curtain_stage_rect.set(Some(frame));

    canvas.rect(frame, 8.0, palette.stage_bg, palette.stage_grid, 1.0, 0.0);
    let zoom = f32::from(inspector.zoom.max(1));
    let ratio = inspector.curtain_ratio.clamp(0.02, 0.98);
    if inspector.curtain_vertical {
        let split_y = frame.origin.y + frame.size.y * ratio;
        let top_clip = Rect::new(
            frame.origin.x,
            frame.origin.y,
            frame.size.x,
            (split_y - frame.origin.y).max(0.0),
        );
        canvas.begin_clip(top_clip);
        draw_zoomed_asset(canvas, state, frame, case.images[0], zoom, 300);
        canvas.end_clip();

        let bottom_clip = Rect::new(
            frame.origin.x,
            split_y,
            frame.size.x,
            (frame.max().y - split_y).max(0.0),
        );
        canvas.begin_clip(bottom_clip);
        draw_zoomed_asset(canvas, state, frame, case.images[1], zoom, 301);
        canvas.end_clip();

        canvas.rect(
            Rect::new(frame.origin.x, split_y - 1.0, frame.size.x, 2.0),
            0.0,
            palette.primary,
            0,
            0.0,
            0.0,
        );
        let handle = Rect::new(
            frame.origin.x + frame.size.x * 0.5 - 14.0,
            split_y - 14.0,
            28.0,
            28.0,
        );
        canvas.rect(handle, 8.0, palette.primary, palette.on_primary, 1.5, 4.0);
        canvas.text(
            "↕",
            handle,
            12.0,
            palette.on_primary,
            AlignX::Center,
            AlignY::Center,
        );
    } else {
        let split_x = frame.origin.x + frame.size.x * ratio;

        let left_clip = Rect::new(
            frame.origin.x,
            frame.origin.y,
            (split_x - frame.origin.x).max(0.0),
            frame.size.y,
        );
        canvas.begin_clip(left_clip);
        draw_zoomed_asset(canvas, state, frame, case.images[0], zoom, 300);
        canvas.end_clip();

        let right_clip = Rect::new(
            split_x,
            frame.origin.y,
            (frame.max().x - split_x).max(0.0),
            frame.size.y,
        );
        canvas.begin_clip(right_clip);
        draw_zoomed_asset(canvas, state, frame, case.images[1], zoom, 301);
        canvas.end_clip();

        canvas.rect(
            Rect::new(split_x - 1.0, frame.origin.y, 2.0, frame.size.y),
            0.0,
            palette.primary,
            0,
            0.0,
            0.0,
        );
        let handle = Rect::new(
            split_x - 14.0,
            frame.origin.y + frame.size.y * 0.5 - 14.0,
            28.0,
            28.0,
        );
        canvas.rect(handle, 8.0, palette.primary, palette.on_primary, 1.5, 4.0);
        canvas.text(
            "↔",
            handle,
            12.0,
            palette.on_primary,
            AlignX::Center,
            AlignY::Center,
        );
    }

    let ref_label = if zh { "WinUI 3 参考" } else { "WinUI 3 ref" };
    let ref_w = widgets::measure_status_dot_label(canvas, ref_label, 12.0) + 14.0;
    let ref_plate = Rect::new(frame.origin.x + 10.0, frame.origin.y + 10.0, ref_w, 22.0);
    canvas.rect(
        ref_plate,
        4.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    widgets::status_dot_label(
        canvas,
        Rect::new(
            ref_plate.origin.x + 7.0,
            ref_plate.origin.y,
            ref_w - 14.0,
            22.0,
        ),
        ref_label,
        palette.primary,
        palette.text,
        12.0,
    );
    let ours_w = widgets::measure_status_dot_label(canvas, "unbound-ui", 12.0) + 14.0;
    let ours_plate = Rect::new(
        frame.max().x - ours_w - 10.0,
        frame.origin.y + 10.0,
        ours_w,
        22.0,
    );
    canvas.rect(
        ours_plate,
        4.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    widgets::status_dot_label(
        canvas,
        Rect::new(
            ours_plate.origin.x + 7.0,
            ours_plate.origin.y,
            ours_w - 14.0,
            22.0,
        ),
        "unbound-ui",
        palette.success,
        palette.text,
        12.0,
    );

    canvas.text(
        if zh {
            "在画布上移动鼠标即可实时对比，点击画布锁定/解锁分界线；按 ↑/↓/←/→ 切换用例"
        } else {
            "Move pointer across the stage to scrub; click to lock/unlock split; press ↑/↓/←/→ to switch cases"
        },
        Rect::new(frame.origin.x, frame.max().y + 5.0, frame.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Top,
    );

    canvas.control(
        parity_node(CURTAIN_STAGE_PART),
        frame,
        Role::Button,
        if zh {
            "卷帘对比画布（点击锁定分界线）"
        } else {
            "Curtain comparison stage (click to lock split)"
        },
        CursorKind::Pointer,
        inspector.curtain_locked,
        false,
    );
}

fn draw_overlay_view(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    case: &ParityCase,
    stage: Rect,
    zh: bool,
) {
    let palette = *canvas.palette;
    let inspector = &state.parity_inspector;
    let frame = Rect::new(
        stage.origin.x,
        stage.origin.y,
        stage.size.x,
        (stage.size.y - 24.0).max(60.0),
    );
    canvas.rect(frame, 8.0, palette.stage_bg, palette.stage_grid, 1.0, 0.0);

    let zoom = f32::from(inspector.zoom.max(1));
    draw_zoomed_asset(canvas, state, frame, case.images[0], zoom, 400);

    let overlay_asset = if inspector.overlay_show_heatmap {
        case.images[2]
    } else {
        case.images[1]
    };
    let ratio = inspector.overlay_split.clamp(0.0, 1.0);
    if ratio > 0.01 {
        let clip = Rect::new(
            frame.origin.x,
            frame.origin.y,
            frame.size.x * ratio,
            frame.size.y,
        );
        canvas.begin_clip(clip);
        draw_zoomed_asset(canvas, state, frame, overlay_asset, zoom, 401);
        canvas.end_clip();
        if ratio < 0.99 {
            canvas.rect(
                Rect::new(clip.max().x - 1.0, frame.origin.y, 2.0, frame.size.y),
                0.0,
                palette.warning,
                0,
                0.0,
                0.0,
            );
        }
    }

    let overlay_label = if inspector.overlay_show_heatmap {
        if zh {
            "ROI ΔE2000 热力图叠层"
        } else {
            "ROI ΔE2000 heatmap layer"
        }
    } else {
        "unbound-ui"
    };
    let ov_w = widgets::measure_status_dot_label(canvas, overlay_label, 12.0) + 14.0;
    let ov_plate = Rect::new(frame.origin.x + 10.0, frame.origin.y + 10.0, ov_w, 22.0);
    canvas.rect(
        ov_plate,
        4.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    widgets::status_dot_label(
        canvas,
        Rect::new(
            ov_plate.origin.x + 7.0,
            ov_plate.origin.y,
            ov_w - 14.0,
            22.0,
        ),
        overlay_label,
        palette.warning,
        palette.text,
        12.0,
    );
    canvas.text(
        if zh {
            "上方可一键切换叠层来源（本框架 / 热力图）与覆盖比例，搭配 2x/4x 排查 1px 偏移"
        } else {
            "Toggle overlay layer (Ours / Heatmap) and coverage ratio above; pair with 2x/4x to inspect 1px drift"
        },
        Rect::new(frame.origin.x, frame.max().y + 5.0, frame.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Top,
    );
}

fn draw_zoomed_asset(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    container: Rect,
    asset: Option<AssetId>,
    zoom: f32,
    part_offset: u16,
) {
    let Some(hub) = state.demo.asset_hub.as_ref() else {
        return;
    };
    let Some(id) = asset else {
        return;
    };
    let zoomed = if zoom > 1.01 {
        let w = container.size.x * zoom;
        let h = container.size.y * zoom;
        Rect::new(
            container.origin.x - (w - container.size.x) * 0.5,
            container.origin.y - (h - container.size.y) * 0.5,
            w,
            h,
        )
    } else {
        container
    };
    canvas.begin_clip(container);
    let node = parity_node(part_offset);
    let mut desc = ImageDesc::new(zoomed, Vec2::new(240.0, 96.0), 0).with_asset(id);
    desc.fit = ObjectFit::Contain;
    desc.radius = [4.0; 4];
    let output = emit_image_with_assets(node, &desc, ControlState::default(), hub);
    canvas.widget_output(WidgetCatalogId::Image, node, &output);
    canvas.end_clip();
}

fn status_style(
    palette: crate::gallery::Palette,
    status: ParityStatus,
    zh: bool,
) -> (&'static str, u16, u16) {
    match status {
        ParityStatus::Pass => (
            if zh { "通过" } else { "pass" },
            palette.success,
            palette.success_soft,
        ),
        ParityStatus::Fail => (
            if zh { "失败" } else { "fail" },
            palette.danger,
            palette.danger_soft,
        ),
        ParityStatus::Invalid => (
            if zh { "无效" } else { "invalid" },
            palette.warning,
            palette.warning_soft,
        ),
        ParityStatus::Exempt => (
            if zh { "豁免" } else { "exempt" },
            palette.primary,
            palette.primary_soft,
        ),
    }
}

fn draw_empty_card(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    title: &str,
    body: &str,
    zh: bool,
    show_refresh: bool,
) {
    let palette = *canvas.palette;
    let height = if show_refresh { 208.0 } else { 180.0 };
    let card = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, height);
    canvas.rect(card, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);
    canvas.text(
        title,
        Rect::new(
            card.origin.x + 20.0,
            card.origin.y + 20.0,
            card.size.x - 40.0,
            26.0,
        ),
        15.0,
        palette.text,
        AlignX::Start,
        AlignY::Top,
    );
    if !body.is_empty() {
        canvas.text_wrapped(
            body,
            Rect::new(
                card.origin.x + 20.0,
                card.origin.y + 54.0,
                card.size.x - 40.0,
                92.0,
            ),
            12.0,
            palette.text_muted,
        );
    }
    if show_refresh {
        widgets::button(
            canvas,
            parity_node(REFRESH_PART),
            Rect::new(card.origin.x + 20.0, card.origin.y + 154.0, 112.0, 32.0),
            if zh { "刷新" } else { "Refresh" },
            ButtonVariant::Primary,
            true,
        );
    }
}

fn find_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = line.find(&needle)? + needle.len();
    line.get(start..).map(str::trim_start)
}

fn string_value(line: &str, key: &str) -> Option<String> {
    let rest = find_value(line, key)?.strip_prefix('"')?;
    let end = rest.find('"')?;
    rest.get(..end).map(str::to_string)
}

fn number_value(line: &str, key: &str) -> Option<f64> {
    let rest = find_value(line, key)?;
    let end = rest
        .find(|character: char| {
            !(character.is_ascii_digit()
                || character == '.'
                || character == '-'
                || character == '+'
                || character == 'e'
                || character == 'E')
        })
        .unwrap_or(rest.len());
    rest.get(..end)?.parse().ok()
}

fn bool_value(line: &str, key: &str) -> Option<bool> {
    let rest = find_value(line, key)?;
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn bbox_value(line: &str, key: &str) -> [i64; 4] {
    let Some(rest) = find_value(line, key).and_then(|rest| rest.strip_prefix('[')) else {
        return [0; 4];
    };
    let Some(end) = rest.find(']') else {
        return [0; 4];
    };
    let mut values = rest
        .get(..end)
        .unwrap_or("")
        .split(',')
        .filter_map(|value| value.trim().parse::<i64>().ok());
    std::array::from_fn(|_| values.next().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MULTI_STATE_REPORT: &str = r#"{
  "cases": [
    { "name": "Button_normal_light", "control": "Button", "state": "normal", "theme": "light", "backdrop": "mica", "status": "pass", "meanDe": 0.4200, "p95De": 1.7500, "p99De": 3.2000, "overLimitRatio": 0.005000, "referenceBbox": [16, 16, 136, 48], "oursBbox": [16, 16, 136, 48], "intrinsicMatches": true, "cacheHit": true, "pass": true },
    { "name": "TextBox_normal_light", "control": "TextBox", "state": "normal", "theme": "light", "backdrop": "solid", "status": "invalid", "meanDe": 0.0000, "p95De": 0.0000, "p99De": 0.0000, "overLimitRatio": 0.000000, "referenceBbox": [0, 0, 0, 0], "oursBbox": [0, 0, 0, 0], "intrinsicMatches": false, "cacheHit": false, "pass": false },
    { "name": "Slider_hover_dark", "control": "Slider", "state": "hover", "theme": "dark", "backdrop": "acrylic", "status": "fail", "meanDe": 4.8500, "p95De": 9.1000, "p99De": 12.0000, "overLimitRatio": 0.140000, "referenceBbox": [10, 10, 190, 42], "oursBbox": [10, 10, 190, 42], "intrinsicMatches": true, "cacheHit": false, "pass": false }
  ]
}"#;

    fn sample_report() -> ParityReport {
        let cases = parse_cases(MULTI_STATE_REPORT);
        ParityReport {
            passed: cases
                .iter()
                .filter(|c| c.status == ParityStatus::Pass)
                .count(),
            failed: cases
                .iter()
                .filter(|c| c.status == ParityStatus::Fail)
                .count(),
            invalid: cases
                .iter()
                .filter(|c| c.status == ParityStatus::Invalid)
                .count(),
            exempt: cases
                .iter()
                .filter(|c| c.status == ParityStatus::Exempt)
                .count(),
            cache_hits: cases.iter().filter(|c| c.cache_hit).count(),
            cases,
            error: None,
            hint: String::new(),
        }
    }

    #[test]
    fn report_lines_expose_four_gates_backdrop_and_three_states() {
        let cases = parse_cases(MULTI_STATE_REPORT);
        assert_eq!(cases.len(), 3);
        let passed = &cases[0];
        assert_eq!(passed.status, ParityStatus::Pass);
        assert_eq!(passed.backdrop, "mica");
        assert!(passed.intrinsic_matches);
        assert!(passed.cache_hit);
        assert!((passed.mean_de - 0.42).abs() < 1e-6);
        assert_eq!(passed.bbox_delta, [0, 0, 0, 0]);
    }

    #[test]
    fn auto_focus_prioritizes_issues_and_sorts_failures_first() {
        let report = sample_report();
        let mut inspector = ParityInspectorState::default();
        inspector.auto_focus_for_report(&report);
        assert_eq!(inspector.status_filter, ParityStatusFilter::Issues);
        let filtered = filtered_case_indices(&report, &inspector, "");
        assert_eq!(filtered.len(), 2);
        assert_eq!(report.cases[filtered[0]].name, "Slider_hover_dark");
        assert_eq!(report.cases[filtered[1]].name, "TextBox_normal_light");
    }

    #[test]
    fn curtain_hover_scrub_respects_lock_state() {
        let mut inspector = ParityInspectorState {
            view_mode: ParityViewMode::Curtain,
            ..Default::default()
        };
        inspector
            .curtain_stage_rect
            .set(Some(Rect::new(100.0, 100.0, 400.0, 200.0)));
        assert!(inspector.scrub_curtain(Vec2::new(400.0, 150.0)));
        assert!((inspector.curtain_ratio - 0.75).abs() < 1e-3);
        inspector.curtain_locked = true;
        assert!(!inspector.scrub_curtain(Vec2::new(200.0, 150.0)));
        assert!((inspector.curtain_ratio - 0.75).abs() < 1e-3);
    }

    #[test]
    fn legacy_report_lines_without_status_fall_back_to_pass_flag() {
        let json = r#"    { "name": "Button_normal_light", "control": "Button", "state": "normal", "theme": "light", "backdrop": "solid", "meanDe": 0.1000, "p95De": 0.2000, "overLimitRatio": 0.000000, "intrinsicMatches": true, "cacheHit": false, "pass": true }"#;
        let cases = parse_cases(json);
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].status, ParityStatus::Pass);
    }

    #[test]
    fn list_scrollbar_geometry_handles_non_overflow_and_clamps_scroll() {
        let pane = Rect::new(20.0, 120.0, 280.0, 320.0);
        assert!(list_scrollbar_geometry(pane, 0).is_none());
        assert!(list_scrollbar_geometry(pane, 4).is_none());

        let bar =
            list_scrollbar_geometry(pane, 24).expect("overflowing list should have scrollbar");
        assert!(bar.max_scroll > 0.0);
        assert!(bar.thumb_h >= LIST_SCROLLBAR_MIN_THUMB);
        assert!(bar.hit_rect.origin.x >= pane.origin.x);
        assert!(bar.hit_rect.max().x <= pane.max().x);
        assert!((bar.thumb_top(0.0) - bar.track.origin.y).abs() < 1e-3);
        let bottom_thumb = bar.thumb_rect(bar.max_scroll);
        assert!((bottom_thumb.max().y - bar.track.max().y).abs() < 1e-3);
        assert_eq!(bar.scroll_for(bar.track.origin.y - 50.0), 0.0);
        assert!((bar.scroll_for(bar.track.max().y + 50.0) - bar.max_scroll).abs() < 1e-3);
    }

    #[test]
    fn step_selection_syncs_and_clamps_list_scroll() {
        let cases: Vec<ParityCase> = (0..20)
            .map(|i| ParityCase {
                name: format!("Control_{i:02}_dark"),
                control: format!("Control{i:02}"),
                state: "normal".into(),
                theme: "dark".into(),
                backdrop: "solid".into(),
                mean_de: 2.0 + i as f32 * 0.1,
                p95_de: 4.0,
                p99_de: 5.0,
                over_limit_ratio: 0.05,
                intrinsic_matches: true,
                cache_hit: false,
                bbox_delta: [0; 4],
                status: ParityStatus::Fail,
                images: [None; 3],
                image_keys: [0; 3],
            })
            .collect();
        let report = ParityReport {
            passed: 0,
            failed: cases.len(),
            invalid: 0,
            exempt: 0,
            cache_hits: 0,
            cases,
            error: None,
            hint: String::new(),
        };
        let pane = Rect::new(0.0, 0.0, 260.0, 240.0);
        let max_scroll = list_max_scroll(pane, report.cases.len());
        let mut inspector = ParityInspectorState::default();
        inspector.list_pane_rect.set(Some(pane));

        for _ in 0..19 {
            assert!(inspector.step_selection(&report, "", 1));
            assert!(inspector.list_scroll >= 0.0);
            assert!(inspector.list_scroll <= max_scroll + 1e-3);
        }
        assert!(inspector.list_scroll > 0.0);

        for _ in 0..19 {
            assert!(inspector.step_selection(&report, "", -1));
        }
        assert!((inspector.list_scroll - 0.0).abs() < 1e-3);
    }
}
