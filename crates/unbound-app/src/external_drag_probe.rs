use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use unbound_math::Vec2;
use unbound_platform::PlatformDragPayload;
use unbound_text::utf8::{strip_prefix_ignore_ascii_case, truncate_utf8_bytes};
use unbound_widgets::ExternalDropHint;
use unbound_workspace::{DragEntryKind, DropEffect};

use crate::splash::WakeHandle;

pub const EXTERNAL_DRAG_PROBE_MAX_ITEMS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DragHudCarrier {
    InWindowOverlay,
    GhostDragProxy,
}

#[must_use]
pub fn resolve_drag_hud_carrier(cursor: Option<Vec2>, viewport: Vec2) -> DragHudCarrier {
    let Some(pos) = cursor else {
        return DragHudCarrier::InWindowOverlay;
    };
    if !pos.x.is_finite() || !pos.y.is_finite() {
        return DragHudCarrier::InWindowOverlay;
    }
    let vp_w = viewport.x.max(0.0);
    let vp_h = viewport.y.max(0.0);
    if pos.x >= 0.0 && pos.y >= 0.0 && pos.x <= vp_w && pos.y <= vp_h {
        DragHudCarrier::InWindowOverlay
    } else {
        DragHudCarrier::GhostDragProxy
    }
}

pub const EXTERNAL_DRAG_PROBE_BUDGET: Duration = Duration::from_millis(150);

pub const MANAGED_EXTERNAL_DRAG_HUD_KEY: u64 = 0xD2A6_E700_0000_0001;

const URL_SUMMARY_MAX_BYTES: usize = 48;

const TEXT_PREVIEW_MAX_BYTES: usize = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalPathProbeEntry {
    pub path: PathBuf,
    pub kind: DragEntryKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalDragProbeSnapshot {
    pub generation_id: u64,
    pub total_count: usize,
    pub primary_name: Option<String>,
    pub entries: Vec<ExternalPathProbeEntry>,
    pub directory_count: usize,
    pub file_count: usize,
    pub unknown_count: usize,
    pub completed: bool,
    pub timed_out: bool,
}

impl ExternalDragProbeSnapshot {
    #[must_use]
    pub fn pending(generation_id: u64, paths: &[PathBuf]) -> Self {
        let primary_name = paths.first().and_then(|p| extract_path_display_name(p));
        let entries = paths
            .iter()
            .map(|p| ExternalPathProbeEntry {
                path: p.clone(),
                kind: DragEntryKind::Unknown,
            })
            .collect();
        Self {
            generation_id,
            total_count: paths.len(),
            primary_name,
            entries,
            directory_count: 0,
            file_count: 0,
            unknown_count: paths.len(),
            completed: false,
            timed_out: false,
        }
    }

    #[must_use]
    pub fn to_drop_hint(&self) -> ExternalDropHint {
        ExternalDropHint::LocalFiles {
            item_count: self.total_count,
            primary_name: self.primary_name.clone(),
            directory_count: self.directory_count,
            file_count: self.file_count,
            unknown_count: self.unknown_count,
            probing: !self.completed,
        }
    }

    #[must_use]
    pub fn kind_of(&self, path: &Path) -> DragEntryKind {
        self.entries
            .iter()
            .find(|entry| entry.path == path)
            .map_or(DragEntryKind::Unknown, |entry| entry.kind)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeferredExternalDropValidation {
    pub generation_id: u64,
    pub paths: Vec<PathBuf>,
    pub snapshot: ExternalDragProbeSnapshot,
}

#[derive(Debug, Default)]
struct ExternalDragProbeState {
    active_paths: Vec<PathBuf>,
    snapshot: Option<ExternalDragProbeSnapshot>,
    pending_drop_generation: Option<u64>,
    completed_drop: Option<DeferredExternalDropValidation>,
}

#[derive(Clone, Debug)]
pub struct ExternalDragProbeHandle {
    active_generation: Arc<AtomicU64>,
    inner: Arc<Mutex<ExternalDragProbeState>>,
}

impl ExternalDragProbeHandle {
    #[must_use]
    pub fn active_generation(&self) -> u64 {
        self.active_generation.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn try_snapshot(&self) -> Option<ExternalDragProbeSnapshot> {
        self.inner.try_lock().ok()?.snapshot.clone()
    }

    #[must_use]
    pub fn try_snapshot_for_generation(
        &self,
        generation_id: u64,
    ) -> Option<ExternalDragProbeSnapshot> {
        let guard = self.inner.try_lock().ok()?;
        guard
            .snapshot
            .as_ref()
            .filter(|snap| snap.generation_id == generation_id)
            .cloned()
    }

    #[must_use]
    pub fn try_take_completed_drop(&self) -> Option<DeferredExternalDropValidation> {
        let mut guard = self.inner.try_lock().ok()?;
        guard.completed_drop.take()
    }
}

#[derive(Debug)]
pub struct ExternalDragProbeCoordinator {
    handle: ExternalDragProbeHandle,
    wake: WakeHandle,
    max_items: usize,
    budget: Duration,
}

impl ExternalDragProbeCoordinator {
    #[must_use]
    pub fn new(wake: WakeHandle) -> Self {
        Self::with_limits(
            wake,
            EXTERNAL_DRAG_PROBE_MAX_ITEMS,
            EXTERNAL_DRAG_PROBE_BUDGET,
        )
    }

    #[must_use]
    pub fn with_limits(wake: WakeHandle, max_items: usize, budget: Duration) -> Self {
        Self {
            handle: ExternalDragProbeHandle {
                active_generation: Arc::new(AtomicU64::new(0)),
                inner: Arc::new(Mutex::new(ExternalDragProbeState::default())),
            },
            wake,
            max_items,
            budget,
        }
    }

    #[must_use]
    pub fn handle(&self) -> ExternalDragProbeHandle {
        self.handle.clone()
    }

    pub fn set_wake_handle(&mut self, wake: WakeHandle) {
        self.wake = wake;
    }

    pub fn begin_hover(&mut self, paths: &[PathBuf]) -> ExternalDragProbeSnapshot {
        if paths.is_empty() {
            self.cancel();
            return ExternalDragProbeSnapshot {
                generation_id: self.handle.active_generation(),
                total_count: 0,
                primary_name: None,
                entries: Vec::new(),
                directory_count: 0,
                file_count: 0,
                unknown_count: 0,
                completed: true,
                timed_out: false,
            };
        }
        if let Ok(guard) = self.handle.inner.try_lock() {
            if guard.active_paths == paths {
                if let Some(existing) = &guard.snapshot {
                    return existing.clone();
                }
            }
        }
        self.spawn_generation(paths, false)
    }

    pub fn on_drop(&mut self, paths: &[PathBuf]) -> Option<ExternalDragProbeSnapshot> {
        if paths.is_empty() {
            return None;
        }
        if let Ok(mut guard) = self.handle.inner.try_lock() {
            if guard.active_paths == paths {
                if let Some(existing) = &guard.snapshot {
                    if existing.completed {
                        let done = existing.clone();
                        guard.pending_drop_generation = None;
                        guard.completed_drop = None;
                        return Some(done);
                    }
                    guard.pending_drop_generation = Some(existing.generation_id);
                    return None;
                }
            }
        }
        let _ = self.spawn_generation(paths, true);
        None
    }

    pub fn cancel(&mut self) {
        self.handle.active_generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.handle.inner.try_lock() {
            guard.active_paths.clear();
            guard.snapshot = None;
            guard.pending_drop_generation = None;
        }
    }

    fn spawn_generation(
        &mut self,
        paths: &[PathBuf],
        pending_drop: bool,
    ) -> ExternalDragProbeSnapshot {
        let gen_id = self
            .handle
            .active_generation
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        let initial = ExternalDragProbeSnapshot::pending(gen_id, paths);

        if let Ok(mut guard) = self.handle.inner.try_lock() {
            guard.active_paths = paths.to_vec();
            guard.snapshot = Some(initial.clone());
            guard.pending_drop_generation = pending_drop.then_some(gen_id);
            if !pending_drop {
                guard.completed_drop = None;
            }
        }

        let owned_paths = paths.to_vec();
        let active_gen = Arc::clone(&self.handle.active_generation);
        let inner = Arc::clone(&self.handle.inner);
        let wake = self.wake.clone();
        let max_items = self.max_items;
        let budget = self.budget;

        let spawn_result = std::thread::Builder::new()
            .name(format!("unbound-dnd-probe-{gen_id}"))
            .spawn(move || {
                let Some(snapshot) =
                    probe_paths_bounded(&owned_paths, gen_id, max_items, budget, &active_gen)
                else {
                    return;
                };

                let mut should_wake = false;
                if let Ok(mut guard) = inner.lock() {
                    let is_current = active_gen.load(Ordering::Acquire) == gen_id;
                    let is_pending_drop = guard.pending_drop_generation == Some(gen_id);
                    if is_current || is_pending_drop {
                        if is_current {
                            guard.snapshot = Some(snapshot.clone());
                        }
                        if is_pending_drop {
                            guard.pending_drop_generation = None;
                            guard.completed_drop = Some(DeferredExternalDropValidation {
                                generation_id: gen_id,
                                paths: owned_paths,
                                snapshot,
                            });
                        }
                        should_wake = true;
                    }
                }
                if should_wake {
                    wake.wake();
                }
            });

        if spawn_result.is_err() {
            let mut fallback = initial.clone();
            fallback.completed = true;
            fallback.timed_out = true;
            if let Ok(mut guard) = self.handle.inner.try_lock() {
                if self.handle.active_generation.load(Ordering::Acquire) == gen_id {
                    guard.snapshot = Some(fallback.clone());
                }
                if guard.pending_drop_generation == Some(gen_id) {
                    guard.pending_drop_generation = None;
                    guard.completed_drop = Some(DeferredExternalDropValidation {
                        generation_id: gen_id,
                        paths: paths.to_vec(),
                        snapshot: fallback.clone(),
                    });
                }
            }
            self.wake.wake();
            return fallback;
        }

        initial
    }
}

fn probe_paths_bounded(
    paths: &[PathBuf],
    generation_id: u64,
    max_items: usize,
    budget: Duration,
    active_generation: &AtomicU64,
) -> Option<ExternalDragProbeSnapshot> {
    let started = Instant::now();
    let primary_name = paths.first().and_then(|p| extract_path_display_name(p));
    let mut entries = Vec::with_capacity(paths.len());
    let mut directory_count = 0usize;
    let mut file_count = 0usize;
    let mut unknown_count = 0usize;
    let mut timed_out = false;

    for (idx, path) in paths.iter().enumerate() {
        if active_generation.load(Ordering::Acquire) != generation_id {
            return None;
        }
        if idx >= max_items || started.elapsed() >= budget {
            timed_out = true;
            unknown_count += 1;
            entries.push(ExternalPathProbeEntry {
                path: path.clone(),
                kind: DragEntryKind::Unknown,
            });
            continue;
        }

        let kind = classify_path_no_follow(path);
        match kind {
            DragEntryKind::Directory => directory_count += 1,
            DragEntryKind::File => file_count += 1,
            DragEntryKind::Symlink | DragEntryKind::Unknown => unknown_count += 1,
        }
        entries.push(ExternalPathProbeEntry {
            path: path.clone(),
            kind,
        });
    }

    if active_generation.load(Ordering::Acquire) != generation_id {
        return None;
    }

    Some(ExternalDragProbeSnapshot {
        generation_id,
        total_count: paths.len(),
        primary_name,
        entries,
        directory_count,
        file_count,
        unknown_count,
        completed: true,
        timed_out,
    })
}

fn classify_path_no_follow(path: &Path) -> DragEntryKind {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            let ft = meta.file_type();
            if ft.is_symlink() {
                DragEntryKind::Symlink
            } else if ft.is_dir() {
                DragEntryKind::Directory
            } else if ft.is_file() {
                DragEntryKind::File
            } else {
                DragEntryKind::Unknown
            }
        }
        Err(_) => DragEntryKind::Unknown,
    }
}

#[must_use]
pub fn extract_path_display_name(path: &Path) -> Option<String> {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    let lossy = path.to_string_lossy();
    let trimmed = lossy.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let last = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed).trim();
    if last.is_empty() {
        None
    } else {
        Some(last.to_owned())
    }
}

#[must_use]
pub fn extract_url_summary(raw_url: &str) -> String {
    let first_line = raw_url
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if first_line.is_empty() {
        return String::new();
    }
    let without_scheme = strip_prefix_ignore_ascii_case(first_line, "https://")
        .or_else(|| strip_prefix_ignore_ascii_case(first_line, "http://"))
        .or_else(|| strip_prefix_ignore_ascii_case(first_line, "file:///"))
        .or_else(|| strip_prefix_ignore_ascii_case(first_line, "file://"))
        .unwrap_or(first_line);
    let trimmed = without_scheme.trim_end_matches('/');
    let host = trimmed.split(['/', '?', '#']).next().unwrap_or(trimmed);
    let candidate =
        if !host.is_empty() && host.contains('.') && trimmed.len() > URL_SUMMARY_MAX_BYTES {
            host
        } else {
            trimmed
        };
    let head = truncate_utf8_bytes(candidate, URL_SUMMARY_MAX_BYTES);
    if head.len() < candidate.len() {
        format!("{head}...")
    } else {
        head.to_owned()
    }
}

#[must_use]
pub fn build_external_drop_hint_from_payload(
    payload: &PlatformDragPayload,
    probe_snapshot: Option<&ExternalDragProbeSnapshot>,
) -> ExternalDropHint {
    if !payload.files.is_empty() {
        if let Some(snap) = probe_snapshot {
            if snap.total_count == payload.files.len() {
                return snap.to_drop_hint();
            }
        }
        return ExternalDropHint::LocalFiles {
            item_count: payload.files.len(),
            primary_name: payload
                .files
                .first()
                .and_then(|p| extract_path_display_name(p)),
            directory_count: 0,
            file_count: 0,
            unknown_count: payload.files.len(),
            probing: true,
        };
    }

    if !payload.virtual_files.is_empty() {
        let mut directory_count = 0usize;
        let mut file_count = 0usize;
        for vf in &payload.virtual_files {
            if vf.is_directory {
                directory_count += 1;
            } else {
                file_count += 1;
            }
        }
        let primary_name = payload
            .virtual_files
            .first()
            .and_then(|vf| extract_path_display_name(Path::new(&vf.file_name)));
        return ExternalDropHint::VirtualFiles {
            item_count: payload.virtual_files.len(),
            primary_name,
            directory_count,
            file_count,
        };
    }

    if let Some(image) = &payload.image {
        let label = (!image.mime.trim().is_empty()).then(|| image.mime.trim().to_owned());
        return ExternalDropHint::Image {
            width: (image.width > 0).then_some(image.width),
            height: (image.height > 0).then_some(image.height),
            label,
        };
    }

    if let Some(url) = payload.url.as_deref() {
        let summary = extract_url_summary(url);
        if !summary.is_empty() {
            return ExternalDropHint::Url { summary };
        }
    }

    if let Some(text) = payload.text.as_deref() {
        if let Some(first_line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
            let head = truncate_utf8_bytes(first_line, TEXT_PREVIEW_MAX_BYTES);
            let preview = if head.len() < first_line.len() {
                format!("{head}...")
            } else {
                head.to_owned()
            };
            return ExternalDropHint::Text { preview };
        }
    }

    ExternalDropHint::ElevatedGenericImport
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalDragHudOverride {
    pub target_label: Option<String>,
    pub reject_reason: Option<String>,
    pub effect: Option<DropEffect>,
    pub suppress_default_hud: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExternalDragHudContext<'a> {
    pub cursor: Option<Vec2>,
    pub payload: &'a PlatformDragPayload,
    pub hint: &'a ExternalDropHint,
    pub effect: DropEffect,
    pub elevated_mode: bool,
    pub probe_snapshot: Option<&'a ExternalDragProbeSnapshot>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ManagedExternalDragHudState {
    pub payload: PlatformDragPayload,
    pub cursor: Option<Vec2>,
    pub effect: DropEffect,
    pub elevated_mode: bool,
    pub virtual_files_rejected_reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use unbound_platform::{PlatformImagePayload, PlatformVirtualFileDescriptor};

    struct TestTempDir(PathBuf);

    impl TestTempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "unbound_dnd_probe_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create test temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn make_counting_wake() -> (WakeHandle, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let wake = WakeHandle::new();
        let count_cloned = Arc::clone(&count);
        wake.set(Arc::new(move || {
            count_cloned.fetch_add(1, Ordering::AcqRel);
        }));
        (wake, count)
    }

    fn wait_until_completed(
        handle: &ExternalDragProbeHandle,
        gen_id: u64,
        timeout: Duration,
    ) -> ExternalDragProbeSnapshot {
        let start = Instant::now();
        loop {
            if let Some(snap) = handle.try_snapshot_for_generation(gen_id) {
                if snap.completed {
                    return snap;
                }
            }
            assert!(
                start.elapsed() < timeout,
                "timed out waiting for async external drag probe generation {gen_id}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn async_probe_returns_zero_ms_pending_and_classifies_dir_file_and_symlink_without_following() {
        let tmp = TestTempDir::new("case");
        let dir_path = tmp.path().join("docs");
        let file_path = tmp.path().join("notes.txt");
        #[cfg(unix)]
        let broken_link = tmp.path().join("broken_link");
        std::fs::create_dir(&dir_path).expect("create dir");
        std::fs::write(&file_path, b"hello").expect("write file");

        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("nonexistent_target"), &broken_link)
            .expect("create broken symlink");

        #[cfg(unix)]
        let paths = vec![dir_path.clone(), file_path.clone(), broken_link.clone()];
        #[cfg(not(unix))]
        let paths = vec![dir_path.clone(), file_path.clone()];

        let (wake, wake_count) = make_counting_wake();
        let mut coord = ExternalDragProbeCoordinator::new(wake);
        let handle = coord.handle();

        let initial = coord.begin_hover(&paths);
        assert!(!initial.completed);
        assert_eq!(initial.primary_name.as_deref(), Some("docs"));
        assert_eq!(initial.total_count, paths.len());
        assert_eq!(
            initial.to_drop_hint(),
            ExternalDropHint::LocalFiles {
                item_count: paths.len(),
                primary_name: Some("docs".to_owned()),
                directory_count: 0,
                file_count: 0,
                unknown_count: paths.len(),
                probing: true,
            }
        );

        let completed =
            wait_until_completed(&handle, initial.generation_id, Duration::from_secs(2));
        assert!(completed.completed);
        assert!(!completed.timed_out);
        assert_eq!(completed.directory_count, 1);
        assert_eq!(completed.file_count, 1);
        assert_eq!(completed.kind_of(&dir_path), DragEntryKind::Directory);
        assert_eq!(completed.kind_of(&file_path), DragEntryKind::File);
        #[cfg(unix)]
        {
            assert_eq!(completed.kind_of(&broken_link), DragEntryKind::Symlink);
            assert_eq!(completed.unknown_count, 1);
        }
        assert!(
            wake_count.load(Ordering::Acquire) >= 1,
            "completed probe must invoke WakeHandle::wake()"
        );
    }

    #[test]
    fn async_probe_enforces_max_items_and_zero_budget_timeout_as_unknown() {
        let tmp = TestTempDir::new("case");
        let mut paths = Vec::new();
        for idx in 0..6 {
            let p = tmp.path().join(format!("item_{idx}.txt"));
            std::fs::write(&p, b"x").expect("write");
            paths.push(p);
        }

        let (wake, _) = make_counting_wake();
        let mut coord = ExternalDragProbeCoordinator::with_limits(wake, 2, Duration::from_secs(1));
        let handle = coord.handle();
        let initial = coord.begin_hover(&paths);
        let done = wait_until_completed(&handle, initial.generation_id, Duration::from_secs(2));
        assert!(done.timed_out);
        assert_eq!(done.file_count, 2);
        assert_eq!(done.unknown_count, 4);

        let (wake_zero, _) = make_counting_wake();
        let mut coord_zero =
            ExternalDragProbeCoordinator::with_limits(wake_zero, 64, Duration::ZERO);
        let handle_zero = coord_zero.handle();
        let init_zero = coord_zero.begin_hover(&paths);
        let done_zero = wait_until_completed(
            &handle_zero,
            init_zero.generation_id,
            Duration::from_secs(2),
        );
        assert!(done_zero.timed_out);
        assert_eq!(done_zero.file_count, 0);
        assert_eq!(done_zero.unknown_count, paths.len());
    }

    #[test]
    fn fast_drop_defers_validation_without_blocking_main_thread() {
        let tmp = TestTempDir::new("case");
        let folder = tmp.path().join("drop_folder");
        std::fs::create_dir(&folder).expect("create dir");
        let paths = vec![folder.clone()];

        let (wake, wake_count) = make_counting_wake();
        let mut coord = ExternalDragProbeCoordinator::new(wake);
        let handle = coord.handle();

        let immediate = coord.on_drop(&paths);
        assert!(immediate.is_none());

        let start = Instant::now();
        let deferred = loop {
            if let Some(res) = handle.try_take_completed_drop() {
                break res;
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "deferred fast-drop validation did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(deferred.paths, paths);
        assert!(deferred.snapshot.completed);
        assert_eq!(deferred.snapshot.directory_count, 1);
        assert_eq!(deferred.snapshot.kind_of(&folder), DragEntryKind::Directory);
        assert!(wake_count.load(Ordering::Acquire) >= 1);
    }

    #[test]
    fn stale_generation_is_discarded_after_cancel_or_new_hover() {
        let tmp = TestTempDir::new("case");
        let p1 = tmp.path().join("first.txt");
        let p2 = tmp.path().join("second_dir");
        std::fs::write(&p1, b"1").expect("write");
        std::fs::create_dir(&p2).expect("mkdir");

        let (wake, _) = make_counting_wake();
        let mut coord = ExternalDragProbeCoordinator::new(wake);
        let handle = coord.handle();

        let s1 = coord.begin_hover(std::slice::from_ref(&p1));
        let s2 = coord.begin_hover(std::slice::from_ref(&p2));
        assert!(s2.generation_id > s1.generation_id);
        let done2 = wait_until_completed(&handle, s2.generation_id, Duration::from_secs(2));
        assert_eq!(done2.directory_count, 1);
        assert_eq!(done2.primary_name.as_deref(), Some("second_dir"));
        assert!(
            handle
                .try_snapshot_for_generation(s1.generation_id)
                .is_none()
        );

        coord.cancel();
        assert!(handle.try_snapshot().is_none());
    }

    #[test]
    fn payload_hint_builder_handles_virtual_files_text_url_image_and_elevated() {
        let vf_payload = PlatformDragPayload {
            virtual_files: vec![
                PlatformVirtualFileDescriptor {
                    file_name: "src/assets".to_owned(),
                    file_size: None,
                    is_directory: true,
                    mime: None,
                },
                PlatformVirtualFileDescriptor {
                    file_name: "src/readme.md".to_owned(),
                    file_size: Some(128),
                    is_directory: false,
                    mime: None,
                },
            ],
            ..PlatformDragPayload::default()
        };
        assert_eq!(
            build_external_drop_hint_from_payload(&vf_payload, None),
            ExternalDropHint::VirtualFiles {
                item_count: 2,
                primary_name: Some("assets".to_owned()),
                directory_count: 1,
                file_count: 1,
            }
        );

        let img_payload = PlatformDragPayload {
            image: Some(PlatformImagePayload {
                width: 800,
                height: 600,
                mime: "image/png".to_owned(),
                bytes: vec![1, 2, 3],
            }),
            ..PlatformDragPayload::default()
        };
        assert_eq!(
            build_external_drop_hint_from_payload(&img_payload, None),
            ExternalDropHint::Image {
                width: Some(800),
                height: Some(600),
                label: Some("image/png".to_owned()),
            }
        );

        let url_payload = PlatformDragPayload::from_url(
            "https://docs.example.org/very/long/path/that/exceeds/forty/eight/bytes/section",
        );
        assert_eq!(
            build_external_drop_hint_from_payload(&url_payload, None),
            ExternalDropHint::Url {
                summary: "docs.example.org".to_owned(),
            }
        );

        let text_payload = PlatformDragPayload::from_text("\n  Hello world line 1  \nline 2");
        assert_eq!(
            build_external_drop_hint_from_payload(&text_payload, None),
            ExternalDropHint::Text {
                preview: "Hello world line 1".to_owned(),
            }
        );

        assert_eq!(
            build_external_drop_hint_from_payload(&PlatformDragPayload::default(), None),
            ExternalDropHint::ElevatedGenericImport
        );
    }

    #[test]
    fn default_max_items_caps_batch_at_32_and_empty_hover_degrades_safely() {
        assert_eq!(EXTERNAL_DRAG_PROBE_MAX_ITEMS, 32);

        let tmp = TestTempDir::new("cap32");
        let mut paths = Vec::with_capacity(35);
        for idx in 0..35 {
            let p = tmp.path().join(format!("f_{idx:02}.txt"));
            std::fs::write(&p, b"ok").expect("write");
            paths.push(p);
        }

        let (wake, _) = make_counting_wake();
        let mut coord = ExternalDragProbeCoordinator::new(wake);
        let handle = coord.handle();

        let s1 = coord.begin_hover(&paths);
        let s1_dup = coord.begin_hover(&paths);
        assert_eq!(s1.generation_id, s1_dup.generation_id);

        let done = wait_until_completed(&handle, s1.generation_id, Duration::from_secs(2));
        assert!(done.timed_out);
        assert!(done.file_count <= 32);
        assert_eq!(done.file_count + done.unknown_count, 35);
        assert!(done.unknown_count >= 3);

        let empty = coord.begin_hover(&[]);
        assert!(empty.completed);
        assert!(!empty.timed_out);
        assert_eq!(empty.total_count, 0);
        assert!(handle.try_snapshot().is_none());
    }

    #[test]
    fn resolve_drag_hud_carrier_switches_between_in_window_and_ghost() {
        let viewport = Vec2::new(1280.0, 720.0);
        assert_eq!(
            resolve_drag_hud_carrier(None, viewport),
            DragHudCarrier::InWindowOverlay
        );
        assert_eq!(
            resolve_drag_hud_carrier(Some(Vec2::new(0.0, 0.0)), viewport),
            DragHudCarrier::InWindowOverlay
        );
        assert_eq!(
            resolve_drag_hud_carrier(Some(Vec2::new(640.0, 360.0)), viewport),
            DragHudCarrier::InWindowOverlay
        );
        assert_eq!(
            resolve_drag_hud_carrier(Some(Vec2::new(-1.0, 360.0)), viewport),
            DragHudCarrier::GhostDragProxy
        );
        assert_eq!(
            resolve_drag_hud_carrier(Some(Vec2::new(1281.0, 360.0)), viewport),
            DragHudCarrier::GhostDragProxy
        );
        assert_eq!(
            resolve_drag_hud_carrier(Some(Vec2::new(640.0, 725.0)), viewport),
            DragHudCarrier::GhostDragProxy
        );
    }
}
