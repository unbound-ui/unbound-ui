use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use unbound_math::{Rect, Vec2};
use unbound_platform::PlatformDragPayload;
use unbound_widgets::overlay::OverlayKind;
use unbound_widgets::{
    PathPickerDropRejection, PathPickerLabels, PathPickerMode, path_matches_accept_extensions,
};
use unbound_workspace::{DragEntryKind, DragPayloadSummary, DropAcceptance, DropEffect};

use crate::external_drag_probe::ExternalDragProbeSnapshot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathPickerOverlayLayer {
    #[default]
    Flow,
    Overlay {
        overlay_key: u64,
        kind: OverlayKind,
    },
    Modal {
        overlay_key: u64,
    },
}

impl PathPickerOverlayLayer {
    #[must_use]
    pub const fn layer_priority(self) -> u8 {
        match self {
            Self::Flow => 0,
            Self::Overlay {
                kind: OverlayKind::WindowOverlay | OverlayKind::FloatingChrome,
                ..
            } => 1,
            Self::Overlay {
                kind:
                    OverlayKind::Popover
                    | OverlayKind::Menu
                    | OverlayKind::HoverPreview
                    | OverlayKind::Tooltip
                    | OverlayKind::Toast,
                ..
            } => 2,
            Self::Overlay {
                kind: OverlayKind::Modal,
                ..
            }
            | Self::Modal { .. } => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerDropTargetInfo {
    pub root_key: u64,
    pub input_key: u64,
    pub rect: Rect,
    pub z: u16,
    pub mode: PathPickerMode,
    pub accept_extensions: Vec<String>,
    pub overlay_layer: PathPickerOverlayLayer,
    pub blocked_by_modal: bool,
    pub labels: PathPickerLabels,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerDropEvaluation {
    Accept(PathBuf),
    OptimisticAccept(PathBuf),
    Reject(PathPickerDropRejection),
}

impl PathPickerDropEvaluation {
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accept(_) | Self::OptimisticAccept(_))
    }

    #[must_use]
    pub const fn drop_effect(&self) -> DropEffect {
        if self.is_accepted() {
            DropEffect::Copy
        } else {
            DropEffect::None
        }
    }

    #[must_use]
    pub const fn rejection(&self) -> Option<&PathPickerDropRejection> {
        match self {
            Self::Reject(reason) => Some(reason),
            Self::Accept(_) | Self::OptimisticAccept(_) => None,
        }
    }

    #[must_use]
    pub fn acceptance(&self, mode: PathPickerMode, labels: &PathPickerLabels) -> DropAcceptance {
        match self {
            Self::Accept(_) => DropAcceptance::Compatible,
            Self::OptimisticAccept(_) => DropAcceptance::Optimistic,
            Self::Reject(reason) => {
                DropAcceptance::Incompatible(labels.format_drop_rejection(mode, reason))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerDropOutcome {
    Accepted {
        root_key: u64,
        path: String,
    },
    Rejected {
        root_key: u64,
        reason: PathPickerDropRejection,
        message: String,
    },
}

#[must_use]
pub fn evaluate_path_picker_drop(
    mode: PathPickerMode,
    accept_extensions: &[String],
    payload: &PlatformDragPayload,
    probe_snapshot: Option<&ExternalDragProbeSnapshot>,
    elevated_mode: bool,
) -> PathPickerDropEvaluation {
    if elevated_mode || payload.files.is_empty() {
        return PathPickerDropEvaluation::Reject(PathPickerDropRejection::NonLocalPayload);
    }
    if payload.files.len() > 1 {
        return PathPickerDropEvaluation::Reject(PathPickerDropRejection::MultipleItems);
    }

    let path = &payload.files[0];
    let Some(snapshot) = probe_snapshot.filter(|snap| snap.completed) else {
        return PathPickerDropEvaluation::OptimisticAccept(path.clone());
    };

    match mode {
        PathPickerMode::Directory => match snapshot.kind_of(path) {
            DragEntryKind::Directory => PathPickerDropEvaluation::Accept(path.clone()),
            DragEntryKind::File | DragEntryKind::Symlink | DragEntryKind::Unknown => {
                PathPickerDropEvaluation::Reject(PathPickerDropRejection::RequiresDirectory)
            }
        },
        PathPickerMode::File | PathPickerMode::SaveFile => match snapshot.kind_of(path) {
            DragEntryKind::File => {
                if path_matches_accept_extensions(path, accept_extensions) {
                    PathPickerDropEvaluation::Accept(path.clone())
                } else {
                    PathPickerDropEvaluation::Reject(PathPickerDropRejection::UnsupportedExtension(
                        accept_extensions.to_vec(),
                    ))
                }
            }
            DragEntryKind::Directory | DragEntryKind::Symlink | DragEntryKind::Unknown => {
                PathPickerDropEvaluation::Reject(PathPickerDropRejection::RequiresFile)
            }
        },
    }
}

#[must_use]
pub fn evaluate_path_picker_drop_summary(
    mode: PathPickerMode,
    accept_extensions: &[String],
    summary: &DragPayloadSummary,
) -> PathPickerDropEvaluation {
    match unbound_widgets::evaluate_path_picker_payload_compatibility(
        mode,
        accept_extensions,
        summary,
    ) {
        unbound_widgets::PathPickerPayloadCompatibility::Compatible(path) => {
            PathPickerDropEvaluation::Accept(path.to_path_buf())
        }
        unbound_widgets::PathPickerPayloadCompatibility::Optimistic(path) => {
            PathPickerDropEvaluation::OptimisticAccept(path.to_path_buf())
        }
        unbound_widgets::PathPickerPayloadCompatibility::Incompatible(reason) => {
            PathPickerDropEvaluation::Reject(reason)
        }
    }
}

#[must_use]
pub fn hit_test_path_picker_targets(
    targets: &[PathPickerDropTargetInfo],
    pos: Vec2,
) -> Option<&PathPickerDropTargetInfo> {
    targets
        .iter()
        .enumerate()
        .filter(|(_, target)| !target.blocked_by_modal && target.rect.contains_point(pos))
        .max_by_key(|(idx, target)| (target.overlay_layer.layer_priority(), target.z, *idx))
        .map(|(_, target)| target)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathPickerDropTargetSnapshot {
    pub targets: Vec<PathPickerDropTargetInfo>,
    pub hovered_target_root: Option<u64>,
    pub hovered_drop_effect: Option<DropEffect>,
    pub hovered_rejection: Option<PathPickerDropRejection>,
    pub consumed_by_widget: bool,
}

impl PathPickerDropTargetSnapshot {
    #[must_use]
    pub fn hit_test(&self, pos: Vec2) -> Option<&PathPickerDropTargetInfo> {
        hit_test_path_picker_targets(&self.targets, pos)
    }

    #[must_use]
    pub fn evaluate_at(
        &self,
        pos: Vec2,
        payload: &PlatformDragPayload,
        probe_snapshot: Option<&ExternalDragProbeSnapshot>,
        elevated_mode: bool,
    ) -> Option<PathPickerDropEvaluation> {
        let target = self.hit_test(pos)?;
        Some(evaluate_path_picker_drop(
            target.mode,
            &target.accept_extensions,
            payload,
            probe_snapshot,
            elevated_mode,
        ))
    }
}

#[derive(Clone, Debug, Default)]
pub struct PathPickerDropTargetsHandle {
    inner: Arc<Mutex<PathPickerDropTargetSnapshot>>,
}

impl PathPickerDropTargetsHandle {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn try_snapshot(&self) -> Option<PathPickerDropTargetSnapshot> {
        self.inner.try_lock().ok().map(|guard| guard.clone())
    }

    #[must_use]
    pub fn try_targets(&self) -> Option<Vec<PathPickerDropTargetInfo>> {
        self.inner
            .try_lock()
            .ok()
            .map(|guard| guard.targets.clone())
    }

    #[must_use]
    pub fn try_hit_test(&self, pos: Vec2) -> Option<PathPickerDropTargetInfo> {
        let guard = self.inner.try_lock().ok()?;
        hit_test_path_picker_targets(&guard.targets, pos).cloned()
    }

    pub(crate) fn update(&self, targets: Vec<PathPickerDropTargetInfo>) {
        if let Ok(mut guard) = self.inner.try_lock() {
            guard.targets = targets;
            if let Some(root) = guard.hovered_target_root
                && !guard
                    .targets
                    .iter()
                    .any(|t| t.root_key == root && !t.blocked_by_modal)
            {
                guard.hovered_target_root = None;
                guard.hovered_drop_effect = None;
                guard.hovered_rejection = None;
            }
        }
    }

    pub(crate) fn update_hover_state(
        &self,
        hovered_target_root: Option<u64>,
        hovered_drop_effect: Option<DropEffect>,
        hovered_rejection: Option<PathPickerDropRejection>,
        consumed_by_widget: bool,
    ) {
        if let Ok(mut guard) = self.inner.try_lock() {
            guard.hovered_target_root = hovered_target_root;
            guard.hovered_drop_effect = hovered_drop_effect;
            guard.hovered_rejection = hovered_rejection;
            guard.consumed_by_widget = consumed_by_widget;
        }
    }

    pub(crate) fn clear_hover_state(&self) {
        self.update_hover_state(None, None, None, false);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RegisteredPathPickerMeta {
    pub root_key: u64,
    pub input_key: u64,
    pub mode: PathPickerMode,
    pub accept_extensions: Vec<String>,
    pub accepts_external_drop: bool,
    pub z: u16,
    pub labels: PathPickerLabels,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingPathPickerDrop {
    pub target: PathPickerDropTargetInfo,
    pub generation_id: u64,
    pub payload: PlatformDragPayload,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external_drag_probe::ExternalPathProbeEntry;
    use unbound_platform::{PlatformImagePayload, PlatformVirtualFileDescriptor};

    fn completed_snapshot(entries: Vec<(PathBuf, DragEntryKind)>) -> ExternalDragProbeSnapshot {
        let mut directory_count = 0;
        let mut file_count = 0;
        let mut unknown_count = 0;
        let mapped: Vec<ExternalPathProbeEntry> = entries
            .into_iter()
            .map(|(path, kind)| {
                match kind {
                    DragEntryKind::Directory => directory_count += 1,
                    DragEntryKind::File => file_count += 1,
                    DragEntryKind::Symlink | DragEntryKind::Unknown => unknown_count += 1,
                }
                ExternalPathProbeEntry { path, kind }
            })
            .collect();
        ExternalDragProbeSnapshot {
            generation_id: 1,
            total_count: mapped.len(),
            primary_name: None,
            entries: mapped,
            directory_count,
            file_count,
            unknown_count,
            completed: true,
            timed_out: false,
        }
    }

    #[test]
    fn evaluate_rejects_non_local_virtual_text_url_image_and_elevated_payloads() {
        let mut vf_payload = PlatformDragPayload::default();
        vf_payload
            .virtual_files
            .push(PlatformVirtualFileDescriptor {
                file_name: "remote.txt".to_owned(),
                is_directory: false,
                file_size: Some(12),
                mime: None,
            });
        let text_payload = PlatformDragPayload::from_text("/tmp/fake.txt");
        let url_payload = PlatformDragPayload::from_url("https://example.com/file.png");
        let image_payload = PlatformDragPayload {
            image: Some(PlatformImagePayload {
                width: 32,
                height: 32,
                mime: "image/png".to_owned(),
                bytes: vec![0; 16],
            }),
            ..Default::default()
        };

        for payload in [vf_payload, text_payload, url_payload, image_payload] {
            assert_eq!(
                evaluate_path_picker_drop(PathPickerMode::File, &[], &payload, None, false),
                PathPickerDropEvaluation::Reject(PathPickerDropRejection::NonLocalPayload)
            );
        }

        let local = PlatformDragPayload::from_files(vec![PathBuf::from("/tmp/a.txt")]);
        assert_eq!(
            evaluate_path_picker_drop(PathPickerMode::File, &[], &local, None, true),
            PathPickerDropEvaluation::Reject(PathPickerDropRejection::NonLocalPayload)
        );
    }

    #[test]
    fn evaluate_rejects_multiple_files_without_truncating() {
        let multi = PlatformDragPayload::from_files(vec![
            PathBuf::from("/tmp/a.txt"),
            PathBuf::from("/tmp/b.txt"),
        ]);
        assert_eq!(
            evaluate_path_picker_drop(PathPickerMode::File, &[], &multi, None, false),
            PathPickerDropEvaluation::Reject(PathPickerDropRejection::MultipleItems)
        );
        assert_eq!(
            evaluate_path_picker_drop(PathPickerMode::Directory, &[], &multi, None, false),
            PathPickerDropEvaluation::Reject(PathPickerDropRejection::MultipleItems)
        );
    }

    #[test]
    fn evaluate_optimistically_accepts_before_probe_completes_then_enforces_exact_type_and_ext() {
        let file = PathBuf::from("/tmp/logo.png");
        let dir = PathBuf::from("/tmp/assets");
        let payload_file = PlatformDragPayload::from_files(vec![file.clone()]);
        let payload_dir = PlatformDragPayload::from_files(vec![dir.clone()]);

        let pending = ExternalDragProbeSnapshot::pending(1, std::slice::from_ref(&file));
        assert_eq!(
            evaluate_path_picker_drop(
                PathPickerMode::Directory,
                &[],
                &payload_file,
                Some(&pending),
                false
            ),
            PathPickerDropEvaluation::OptimisticAccept(file.clone())
        );

        let snap_file = completed_snapshot(vec![(file.clone(), DragEntryKind::File)]);
        let snap_dir = completed_snapshot(vec![(dir.clone(), DragEntryKind::Directory)]);

        assert_eq!(
            evaluate_path_picker_drop(
                PathPickerMode::Directory,
                &[],
                &payload_dir,
                Some(&snap_dir),
                false
            ),
            PathPickerDropEvaluation::Accept(dir.clone())
        );
        assert_eq!(
            evaluate_path_picker_drop(
                PathPickerMode::Directory,
                &[],
                &payload_file,
                Some(&snap_file),
                false
            ),
            PathPickerDropEvaluation::Reject(PathPickerDropRejection::RequiresDirectory)
        );

        let exts = vec!["jpg".to_owned(), "webp".to_owned()];
        for mode in [PathPickerMode::File, PathPickerMode::SaveFile] {
            assert_eq!(
                evaluate_path_picker_drop(mode, &[], &payload_dir, Some(&snap_dir), false),
                PathPickerDropEvaluation::Reject(PathPickerDropRejection::RequiresFile)
            );
            assert_eq!(
                evaluate_path_picker_drop(mode, &exts, &payload_file, Some(&snap_file), false),
                PathPickerDropEvaluation::Reject(PathPickerDropRejection::UnsupportedExtension(
                    exts.clone()
                ))
            );
            assert_eq!(
                evaluate_path_picker_drop(
                    mode,
                    &["png".to_owned()],
                    &payload_file,
                    Some(&snap_file),
                    false
                ),
                PathPickerDropEvaluation::Accept(file.clone())
            );
        }
    }

    #[test]
    fn hit_test_prioritizes_modal_over_overlay_over_flow_and_skips_blocked_targets() {
        let rect = Rect::new(0.0, 0.0, 200.0, 32.0);
        let flow = PathPickerDropTargetInfo {
            root_key: 1,
            input_key: 11,
            rect,
            z: 700,
            mode: PathPickerMode::Directory,
            accept_extensions: Vec::new(),
            overlay_layer: PathPickerOverlayLayer::Flow,
            blocked_by_modal: true,
            labels: PathPickerLabels::default(),
        };
        let modal = PathPickerDropTargetInfo {
            root_key: 2,
            input_key: 22,
            rect,
            z: 50_000,
            mode: PathPickerMode::File,
            accept_extensions: Vec::new(),
            overlay_layer: PathPickerOverlayLayer::Modal { overlay_key: 99 },
            blocked_by_modal: false,
            labels: PathPickerLabels::default(),
        };
        let window_overlay = PathPickerDropTargetInfo {
            root_key: 3,
            input_key: 33,
            rect,
            z: 20_000,
            mode: PathPickerMode::Directory,
            accept_extensions: Vec::new(),
            overlay_layer: PathPickerOverlayLayer::Overlay {
                overlay_key: 70,
                kind: OverlayKind::WindowOverlay,
            },
            blocked_by_modal: false,
            labels: PathPickerLabels::default(),
        };
        let popup = PathPickerDropTargetInfo {
            root_key: 4,
            input_key: 44,
            rect,
            z: 30_000,
            mode: PathPickerMode::File,
            accept_extensions: Vec::new(),
            overlay_layer: PathPickerOverlayLayer::Overlay {
                overlay_key: 80,
                kind: OverlayKind::Popover,
            },
            blocked_by_modal: false,
            labels: PathPickerLabels::default(),
        };
        let mut flow_unblocked = flow.clone();
        flow_unblocked.blocked_by_modal = false;
        assert_eq!(
            hit_test_path_picker_targets(
                &[flow_unblocked.clone(), window_overlay.clone()],
                Vec2::new(50.0, 16.0)
            )
            .map(|t| t.root_key),
            Some(3)
        );
        assert_eq!(
            hit_test_path_picker_targets(
                &[flow_unblocked, window_overlay.clone(), popup.clone()],
                Vec2::new(50.0, 16.0)
            )
            .map(|t| t.root_key),
            Some(4)
        );
        let targets = [flow, window_overlay, popup, modal];
        let hit = hit_test_path_picker_targets(&targets, Vec2::new(50.0, 16.0));
        assert_eq!(hit.map(|t| t.root_key), Some(2));

        let handle = PathPickerDropTargetsHandle::new();
        handle.update(targets.to_vec());
        handle.update_hover_state(Some(2), Some(DropEffect::Copy), None, true);
        let snap = handle.try_snapshot().expect("snapshot available");
        assert_eq!(snap.hovered_target_root, Some(2));
        assert_eq!(snap.hovered_drop_effect, Some(DropEffect::Copy));
        assert!(snap.consumed_by_widget);
        assert_eq!(
            snap.hit_test(Vec2::new(50.0, 16.0)).map(|t| t.root_key),
            Some(2)
        );
        handle.clear_hover_state();
        let cleared = handle.try_snapshot().expect("cleared snapshot");
        assert!(!cleared.consumed_by_widget);
        assert_eq!(cleared.hovered_target_root, None);
    }
}
