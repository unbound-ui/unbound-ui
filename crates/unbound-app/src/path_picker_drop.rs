//! 框架级 `PathPicker` 外部拖放目标收集、只读查询句柄与严格边缘语义校验模块。
//!
//! 严格遵循主线程零同步磁盘 I/O 红线（ADR-0056）与模态隔离契约：
//! - 每帧布局求解后自动收集可见、非禁用、非只读且启用拖放的 `PathPicker` 命中矩形、绘制深度 `z`、
//!   选择模式、扩展名白名单与所属浮层/模态层级；
//! - 暴露 [`PathPickerDropTargetsHandle`] 非阻塞只读句柄（`try_lock`）供宿主同步协议协商层与模态隔离消费；
//! - 仅接受本地 `CF_HDROP` 单项路径：严格拒绝多选、类型不匹配、扩展名不命中及虚拟文件/文本/URL/图片；
//! - 消费异步探测内存快照：探测未完成前乐观返回接受态，极速 Drop 时挂起延迟校验，绝不在主线程同步读盘。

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

/// `PathPicker` 所属的浮层或模态层级归属快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathPickerOverlayLayer {
    /// 位于主文档流（非任何浮层或模态子树内）。
    #[default]
    Flow,
    /// 位于非模态浮层子树内（如 `Flyout`、`Popover`、`Menu`、`FloatingChrome`）。
    Overlay {
        /// 所属浮层根节点键。
        overlay_key: u64,
        /// 浮层类型。
        kind: OverlayKind,
    },
    /// 位于模态弹窗或停靠抽屉子树内（`OverlayKind::Modal`）。
    Modal {
        /// 所属模态根节点键。
        overlay_key: u64,
    },
}

impl PathPickerOverlayLayer {
    /// 返回用于重叠命中排序的 Z 序层级优先级（`Modal > Popup > WindowOverlay > Flow`）。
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

/// 单帧收集到的可见、可编辑 `PathPicker` 外部拖放目标只读快照。
#[derive(Clone, Debug, PartialEq)]
pub struct PathPickerDropTargetInfo {
    /// 作用域解析后的 `PathPicker` 根键。
    pub root_key: u64,
    /// 内部输入框派生键。
    pub input_key: u64,
    /// 组件在窗口逻辑坐标系下的命中矩形。
    pub rect: Rect,
    /// 组件有效绘制深度键 `z`（用于重叠热区顶层优先命中）。
    pub z: u16,
    /// 路径选择模式（`Directory` / `File` / `SaveFile`）。
    pub mode: PathPickerMode,
    /// 允许的文件扩展名白名单（归一化小写无前导点；为空表示不限扩展名）。
    pub accept_extensions: Vec<String>,
    /// 所属浮层/模态层级。
    pub overlay_layer: PathPickerOverlayLayer,
    /// 是否被当前顶层模态阻断（`true` 表示位于活跃模态下方，严禁变形与接收投放）。
    pub blocked_by_modal: bool,
    /// 当前生效的本地化文案集合（便于宿主直接格式化拒绝原因）。
    pub labels: PathPickerLabels,
}

/// 外部拖拽载荷针对单个 `PathPicker` 的校验判定结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerDropEvaluation {
    /// 明确接受单个本地路径。
    Accept(PathBuf),
    /// 后台异步探测尚未完成，乐观返回接受态（待探测完成后在主循环校验回填或拒绝）。
    OptimisticAccept(PathBuf),
    /// 严格拒绝并附带可本地化格式化的拒绝原因。
    Reject(PathPickerDropRejection),
}

impl PathPickerDropEvaluation {
    /// 是否处于接受态（含异步探测未完成前的乐观接受态）。
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accept(_) | Self::OptimisticAccept(_))
    }

    /// 映射为拖拽协商效果（接受返回 `Copy`，拒绝返回 `None`）。
    #[must_use]
    pub const fn drop_effect(&self) -> DropEffect {
        if self.is_accepted() {
            DropEffect::Copy
        } else {
            DropEffect::None
        }
    }

    /// 返回拒绝原因（接受时返回 `None`）。
    #[must_use]
    pub const fn rejection(&self) -> Option<&PathPickerDropRejection> {
        match self {
            Self::Reject(reason) => Some(reason),
            Self::Accept(_) | Self::OptimisticAccept(_) => None,
        }
    }

    /// 映射为跨层统一的 [`DropAcceptance`]（供阶段 1 `Standby` 前置兼容过滤使用）。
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

/// 框架级 `PathPicker` 外部 Drop 路由执行的最终结果回执。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathPickerDropOutcome {
    /// 校验通过并已自动回填至输入框且触发 `on_change` / `on_commit` 管道。
    Accepted {
        /// 命中的 `PathPicker` 根键。
        root_key: u64,
        /// 规范化后回填的路径文本。
        path: String,
    },
    /// 校验未通过，未修改原路径值。
    Rejected {
        /// 命中的 `PathPicker` 根键。
        root_key: u64,
        /// 结构化拒绝原因。
        reason: PathPickerDropRejection,
        /// 已按当前语言格式化的本地化提示文案。
        message: String,
    },
}

/// 按严格边缘语义评估外部拖拽载荷是否可投放至指定 `PathPicker`（零磁盘 I/O）。
///
/// 规则：
/// 1. 仅接受本地 `CF_HDROP` 路径（`payload.files` 非空且非提权通用悬停态），拒绝虚拟文件、文本、URL、图片；
/// 2. 严格拒绝多选（`payload.files.len() > 1`），绝不静默截断；
/// 3. 后台异步探测未完成前乐观返回 [`PathPickerDropEvaluation::OptimisticAccept`]；
/// 4. 探测完成后严格校验类型（`Directory` 仅收目录、`File`/`SaveFile` 仅收常规文件）与 `accept_extensions` 白名单，
///    绝不隐式取父目录。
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

/// 基于统一 [`DragPayloadSummary`] 评估载荷是否可投放至指定 `PathPicker`（零磁盘 I/O）。
///
/// 统一服务 OS 外部拖入（异步探测快照回填）与进程内数据拖拽（0-ms 精确类型声明）：
/// 1. 仅接受本地路径（`files` 非空且非提权通用悬停态），拒绝虚拟文件、文本、URL、图片；
/// 2. 严格拒绝多选（`files.len() > 1 || total_count > 1`），绝不静默截断；
/// 3. OS 后台异步探测未完成（`probe_pending == true`）时乐观返回 [`PathPickerDropEvaluation::OptimisticAccept`]；
/// 4. 探测完成或进程内已标注类型时严格校验 `PathPickerMode` 与 `accept_extensions` 白名单。
#[must_use]
pub fn evaluate_path_picker_drop_summary(
    mode: PathPickerMode,
    accept_extensions: &[String],
    summary: &DragPayloadSummary,
) -> PathPickerDropEvaluation {
    if summary.elevated_mode || summary.files.is_empty() {
        return PathPickerDropEvaluation::Reject(PathPickerDropRejection::NonLocalPayload);
    }
    if summary.files.len() > 1 || summary.total_count > 1 {
        return PathPickerDropEvaluation::Reject(PathPickerDropRejection::MultipleItems);
    }

    let entry = &summary.files[0];
    if summary.probe_pending {
        return PathPickerDropEvaluation::OptimisticAccept(entry.path.clone());
    }

    match mode {
        PathPickerMode::Directory => match entry.kind {
            DragEntryKind::Directory => PathPickerDropEvaluation::Accept(entry.path.clone()),
            DragEntryKind::File | DragEntryKind::Symlink | DragEntryKind::Unknown => {
                PathPickerDropEvaluation::Reject(PathPickerDropRejection::RequiresDirectory)
            }
        },
        PathPickerMode::File | PathPickerMode::SaveFile => match entry.kind {
            DragEntryKind::File => {
                if path_matches_accept_extensions(&entry.path, accept_extensions) {
                    PathPickerDropEvaluation::Accept(entry.path.clone())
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

/// 在单帧收集到的 `PathPicker` 命中表中查找覆盖 `pos` 且未被模态阻断的最顶层目标。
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

/// 供宿主 OS `IDropTarget` 同步返回准确 `*pdwEffect` 与查询消费状态的只读 `PathPicker` 拖放快照。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathPickerDropTargetSnapshot {
    /// 当前帧可见、非禁用、非只读且经 `widget_clipped_rect` 裁剪后的全部候选目标。
    pub targets: Vec<PathPickerDropTargetInfo>,
    /// 当前光标命中的最顶层 `PathPicker` 根键（若有）。
    pub hovered_target_root: Option<u64>,
    /// 当前悬停命中目标对应的建议 OS 拖放效果（未命中时为 `None`）。
    pub hovered_drop_effect: Option<DropEffect>,
    /// 当前悬停命中目标的拒绝原因（未命中或合法时为 `None`）。
    pub hovered_rejection: Option<PathPickerDropRejection>,
    /// 最近一次 `InboundDragEvent` 是否已被框架级 `PathPicker` 命中消费。
    pub consumed_by_widget: bool,
}

impl PathPickerDropTargetSnapshot {
    /// 按 `Modal > Popup > WindowOverlay > Flow` Z 序命中测试覆盖 `pos` 的最顶层目标。
    #[must_use]
    pub fn hit_test(&self, pos: Vec2) -> Option<&PathPickerDropTargetInfo> {
        hit_test_path_picker_targets(&self.targets, pos)
    }

    /// 对覆盖 `pos` 的最顶层 `PathPicker` 执行零 I/O 载荷校验（未命中时返回 `None`）。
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

/// 跨线程非阻塞只读句柄：供宿主 Win32 同步协商与模态隔离零阻塞查询最新一帧 `PathPicker` 命中表与快照。
#[derive(Clone, Debug, Default)]
pub struct PathPickerDropTargetsHandle {
    inner: Arc<Mutex<PathPickerDropTargetSnapshot>>,
}

impl PathPickerDropTargetsHandle {
    /// 创建空的只读命中表句柄。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 非阻塞读取最新只读 [`PathPickerDropTargetSnapshot`]（锁竞争时返回 `None`，绝不阻塞）。
    #[must_use]
    pub fn try_snapshot(&self) -> Option<PathPickerDropTargetSnapshot> {
        self.inner.try_lock().ok().map(|guard| guard.clone())
    }

    /// 非阻塞读取最新一帧 `PathPicker` 命中表快照（锁竞争时返回 `None`，绝不阻塞）。
    #[must_use]
    pub fn try_targets(&self) -> Option<Vec<PathPickerDropTargetInfo>> {
        self.inner
            .try_lock()
            .ok()
            .map(|guard| guard.targets.clone())
    }

    /// 非阻塞命中查询：返回覆盖 `pos` 且未被模态阻断的最顶层 `PathPicker` 目标。
    #[must_use]
    pub fn try_hit_test(&self, pos: Vec2) -> Option<PathPickerDropTargetInfo> {
        let guard = self.inner.try_lock().ok()?;
        hit_test_path_picker_targets(&guard.targets, pos).cloned()
    }

    /// 由 `AppRuntime` 在每帧布局求解完成后刷新目标列表（主线程统一使用非阻塞 `try_lock`）。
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

    /// 更新最近一次外部拖拽事件命中的悬停目标、拖放效果与消费标志。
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

    /// 清空悬停态与消费标志（用于 `DragLeave`、`Esc`、失焦复位）。
    pub(crate) fn clear_hover_state(&self) {
        self.update_hover_state(None, None, None, false);
    }
}

/// 单帧构建阶段记录的 `PathPicker` 元数据（供布局求解后生成 [`PathPickerDropTargetInfo`]）。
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

/// 极速 Drop 竞态下挂起等待后台异步探测完成的 `PathPicker` 延迟回填请求。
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

        // 探测未完成前乐观接受。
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

        // Directory 仅收目录、拒文件（不隐式取父目录）。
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

        // File 与 SaveFile 均仅收单文件、拒目录，并校验扩展名白名单。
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
        // 严格验证 Modal > Popup > WindowOverlay > Flow 四层 Z 序。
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
