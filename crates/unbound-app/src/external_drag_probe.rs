//! 外部拖拽后台限时异步类型探测、0-ms 语义预览与托管 HUD 状态模块。
//!
//! 严格遵循主线程零同步磁盘 I/O 红线（ADR-0056）：
//! - `DragEnter` 收到本地 `CF_HDROP` 路径列表后，0-ms 首帧仅基于路径字符串提取首项文件名与余项计数，
//!   立即分配单调递增的 `generation_id` 并投递后台线程执行限时批量 `std::fs::symlink_metadata`；
//! - 后台探测严格受上限 `32` 项与总预算 `150ms` 约束，不穿透符号链接/断链，超时或超上限条目归类为未知项目；
//! - 过期世代在探测循环与回写前自动丢弃；完成后写入纯内存快照（暴露非阻塞 `try_lock` 读取接口供宿主/协商层零阻塞消费）
//!   并调用 [`WakeHandle::wake`] 唤醒主事件循环刷新 HUD 精确语义；
//! - 极速 Drop 竞态下主线程绝不回退同步 `is_dir()` / `metadata()`，复用或启动异步探测任务完成后提供延迟校验结果。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use unbound_math::Vec2;
use unbound_platform::PlatformDragPayload;
use unbound_text::utf8::{strip_prefix_ignore_ascii_case, truncate_utf8_bytes};
use unbound_widgets::ExternalDropHint;
use unbound_workspace::DropEffect;

use crate::splash::WakeHandle;

/// 后台异步 `symlink_metadata` 探测单次最大条目上限（单批 ≤ 32 条）。
pub const EXTERNAL_DRAG_PROBE_MAX_ITEMS: usize = 32;

/// 拖拽预览胶囊的窗内/窗外双轨渲染载体（ADR-0126 / #1930）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DragHudCarrier {
    /// 光标位于主窗视口内：走主窗内联浮层（`ZBand::TopMost` + `NodeFlags::POINTER_THROUGH`），
    /// 通过 `SurfaceChrome::overlay` 生成真实应用内两 Pass `BackdropRequest::acrylic` 毛玻璃模糊。
    InWindowOverlay,
    /// 光标跨窗拖出至主窗视口外：回退至 `GhostPurpose::DragProxy` 透明幽灵窗（`SurfaceStyle::Translucent` 降级）。
    GhostDragProxy,
}

/// 根据光标逻辑坐标与主窗视口尺寸裁决拖拽预览载体（视口内走内联亚克力浮层，越界走幽灵窗降级）。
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

/// 后台异步 `symlink_metadata` 探测单次总时间预算（150ms）。
pub const EXTERNAL_DRAG_PROBE_BUDGET: Duration = Duration::from_millis(150);

/// 托管外部拖拽 HUD 在场景收集器中的稳定保留节点键。
pub const MANAGED_EXTERNAL_DRAG_HUD_KEY: u64 = 0xD2A6_E700_0000_0001;

/// URL 摘要提取最大 UTF-8 字节数。
const URL_SUMMARY_MAX_BYTES: usize = 48;

/// 纯文本首行预览最大 UTF-8 字节数。
const TEXT_PREVIEW_MAX_BYTES: usize = 48;

/// 单个本地路径经 `symlink_metadata` 分类后的类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalPathKind {
    /// 本地目录（非符号链接）。
    Directory,
    /// 本地常规文件（非符号链接）。
    File,
    /// 符号链接（不穿透目标，避免网络盘/断链阻塞）。
    Symlink,
    /// 超时、超上限、权限不足或无法判定的未知项目。
    Unknown,
}

/// 单个本地路径的异步探测结果条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalPathProbeEntry {
    /// 原始本地路径。
    pub path: PathBuf,
    /// 探测得到的路径类型。
    pub kind: ExternalPathKind,
}

/// 单次外部拖拽会话的纯内存异步探测快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalDragProbeSnapshot {
    /// 单调递增的拖拽会话世代号。
    pub generation_id: u64,
    /// 本次拖拽包含的路径总数。
    pub total_count: usize,
    /// 首个路径的文件/目录名（纯字符串解析，零磁盘 I/O）。
    pub primary_name: Option<String>,
    /// 各路径的分类结果列表。
    pub entries: Vec<ExternalPathProbeEntry>,
    /// 已判定为目录的数量。
    pub directory_count: usize,
    /// 已判定为文件的数量。
    pub file_count: usize,
    /// 符号链接、超时、超上限或失败归类的未知项目数量。
    pub unknown_count: usize,
    /// 后台异步探测是否已完成。
    pub completed: bool,
    /// 是否触发了 150ms 时间预算或 32 项上限截断。
    pub timed_out: bool,
}

impl ExternalDragProbeSnapshot {
    /// 构造 0-ms 首帧零 I/O 初始快照（`completed = false`）。
    #[must_use]
    pub fn pending(generation_id: u64, paths: &[PathBuf]) -> Self {
        let primary_name = paths.first().and_then(|p| extract_path_display_name(p));
        let entries = paths
            .iter()
            .map(|p| ExternalPathProbeEntry {
                path: p.clone(),
                kind: ExternalPathKind::Unknown,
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

    /// 将当前快照映射为 [`ExternalDropHint::LocalFiles`] 供拖拽 HUD 渲染。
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

    /// 查询指定路径在当前快照中的分类结果（未命中时返回 [`ExternalPathKind::Unknown`]）。
    #[must_use]
    pub fn kind_of(&self, path: &Path) -> ExternalPathKind {
        self.entries
            .iter()
            .find(|entry| entry.path == path)
            .map_or(ExternalPathKind::Unknown, |entry| entry.kind)
    }
}

/// 极速 Drop 竞态下，后台异步探测完成后产出的延迟校验结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeferredExternalDropValidation {
    /// 对应的拖拽世代号。
    pub generation_id: u64,
    /// 投放时的原始路径列表。
    pub paths: Vec<PathBuf>,
    /// 已完成的异步类型探测快照。
    pub snapshot: ExternalDragProbeSnapshot,
}

#[derive(Debug, Default)]
struct ExternalDragProbeState {
    active_paths: Vec<PathBuf>,
    snapshot: Option<ExternalDragProbeSnapshot>,
    pending_drop_generation: Option<u64>,
    completed_drop: Option<DeferredExternalDropValidation>,
}

/// 外部拖拽异步探测的只读/非阻塞消费句柄（供宿主或同步协议协商层经 `try_lock` 零阻塞读取）。
#[derive(Clone, Debug)]
pub struct ExternalDragProbeHandle {
    active_generation: Arc<AtomicU64>,
    inner: Arc<Mutex<ExternalDragProbeState>>,
}

impl ExternalDragProbeHandle {
    /// 返回当前活跃的单调世代号。
    #[must_use]
    pub fn active_generation(&self) -> u64 {
        self.active_generation.load(Ordering::Acquire)
    }

    /// 非阻塞读取最新探测快照（锁竞争时立即返回 `None`，绝不阻塞主线程或 OS 同步回调）。
    #[must_use]
    pub fn try_snapshot(&self) -> Option<ExternalDragProbeSnapshot> {
        self.inner.try_lock().ok()?.snapshot.clone()
    }

    /// 非阻塞读取指定世代号的探测快照（世代不匹配或锁竞争时返回 `None`）。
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

    /// 非阻塞取出极速 Drop 延迟校验完成的最新结果（取出后清空槽位）。
    #[must_use]
    pub fn try_take_completed_drop(&self) -> Option<DeferredExternalDropValidation> {
        let mut guard = self.inner.try_lock().ok()?;
        guard.completed_drop.take()
    }
}

/// 外部拖拽后台限时异步类型探测调度器。
#[derive(Debug)]
pub struct ExternalDragProbeCoordinator {
    handle: ExternalDragProbeHandle,
    wake: WakeHandle,
    max_items: usize,
    budget: Duration,
}

impl ExternalDragProbeCoordinator {
    /// 使用默认上限（32 项、150ms）与指定 [`WakeHandle`] 创建探测调度器。
    #[must_use]
    pub fn new(wake: WakeHandle) -> Self {
        Self::with_limits(
            wake,
            EXTERNAL_DRAG_PROBE_MAX_ITEMS,
            EXTERNAL_DRAG_PROBE_BUDGET,
        )
    }

    /// 使用自定义条目上限与时间预算创建探测调度器（便于测试限时截断行为）。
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

    /// 返回可克隆的非阻塞读取句柄。
    #[must_use]
    pub fn handle(&self) -> ExternalDragProbeHandle {
        self.handle.clone()
    }

    /// 绑定或更新主循环 [`WakeHandle`]。
    pub fn set_wake_handle(&mut self, wake: WakeHandle) {
        self.wake = wake;
    }

    /// 在 `DragEnter` / `DragOver` 阶段启动或复用后台异步探测，0-ms 零 I/O 返回当前快照。
    ///
    /// 当 `paths` 为空（例如 Linux 悬停阶段尚未解析路径列表）时直接安全降级：
    /// 取消旧世代、不创建后台线程且不访问磁盘，立即返回已完成的空快照。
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

    /// 在 `Drop` 阶段消费探测结果：若当前世代已完成则零 I/O 立即返回；
    /// 若仍在探测或为极速直落 Drop，则挂起延迟校验并在后台完成后经 [`WakeHandle::wake`] 通知，主线程零阻塞。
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
                    // 后台任务仍在执行：标记为待校验 Drop，待其完成自动写入 `completed_drop` 并唤醒主循环。
                    guard.pending_drop_generation = Some(existing.generation_id);
                    return None;
                }
            }
        }
        // 极速直落 Drop（尚未经历悬停或路径集合已变化）：启动新世代并在后台完成后产出延迟校验结果。
        let _ = self.spawn_generation(paths, true);
        None
    }

    /// 取消当前悬停探测并递增世代号，使所有在途后台任务结果自动作废。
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
            // 线程创建失败时保持纯未知条目并标记完成，绝不在主线程同步访问磁盘。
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

/// 在后台线程中按条目上限、时间预算与单调世代号执行限时 `symlink_metadata` 探测。
///
/// 若在执行期间世代已过期，直接中止并返回 `None`。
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
                kind: ExternalPathKind::Unknown,
            });
            continue;
        }

        let kind = classify_path_no_follow(path);
        match kind {
            ExternalPathKind::Directory => directory_count += 1,
            ExternalPathKind::File => file_count += 1,
            ExternalPathKind::Symlink | ExternalPathKind::Unknown => unknown_count += 1,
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

/// 仅通过 `std::fs::symlink_metadata` 判定路径类型（严禁穿透符号链接或断链）。
fn classify_path_no_follow(path: &Path) -> ExternalPathKind {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            let ft = meta.file_type();
            if ft.is_symlink() {
                ExternalPathKind::Symlink
            } else if ft.is_dir() {
                ExternalPathKind::Directory
            } else if ft.is_file() {
                ExternalPathKind::File
            } else {
                ExternalPathKind::Unknown
            }
        }
        Err(_) => ExternalPathKind::Unknown,
    }
}

/// 仅基于路径字符串提取展示用文件名或目录名（零磁盘 I/O）。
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

/// 从 URL 字符串中安全提取域名或紧凑链接摘要（零裸切片、UTF-8 字节安全）。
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

/// 根据平台层 [`PlatformDragPayload`] 与可选异步探测快照构造 0-ms 语义 [`ExternalDropHint`]。
///
/// 绝不执行任何同步磁盘 I/O：
/// - 本地文件优先消费匹配的异步探测快照，否则返回 `probing = true` 的首项文件名 + 余项计数；
/// - 虚拟文件直接读取 `PlatformVirtualFileDescriptor::is_directory` 零 I/O 位；
/// - 图片、URL、纯文本均直接基于内存载荷生成精确语义预览。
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

/// 外部拖入托管 HUD 的宿主覆写结果。
///
/// 允许宿主在 `Application::override_external_drag_hud` 中按业务落点覆写目标区域文案、
/// 拒绝原因、操作效果，或在完全自绘场景下抑制框架默认托管 HUD。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalDragHudOverride {
    /// 可选覆写目标容器/区域名称（如当前悬停的目录或输入区域名）。
    pub target_label: Option<String>,
    /// 可选覆写拒绝原因（非空时 HUD 切换为禁止态配色并展示原因）。
    pub reject_reason: Option<String>,
    /// 可选覆写操作效果（`None` 时沿用事件协商效果）。
    pub effect: Option<DropEffect>,
    /// 为 `true` 时抑制框架默认托管外部拖拽 HUD。
    pub suppress_default_hud: bool,
}

/// 外部拖入托管 HUD 渲染前提供给宿主覆写钩子的只读上下文快照。
#[derive(Clone, Debug, PartialEq)]
pub struct ExternalDragHudContext<'a> {
    /// 当前窗口客户区内的光标逻辑位置（若有）。
    pub cursor: Option<Vec2>,
    /// 当前活跃的外部拖拽载荷。
    pub payload: &'a PlatformDragPayload,
    /// 框架基于载荷与异步探测状态构造的语义提示。
    pub hint: &'a ExternalDropHint,
    /// 当前协商出的默认拖拽效果。
    pub effect: DropEffect,
    /// 是否处于管理员提权 `WM_DROPFILES` 悬停兼容模式。
    pub elevated_mode: bool,
    /// 当前可用的非阻塞异步探测快照（若有）。
    pub probe_snapshot: Option<&'a ExternalDragProbeSnapshot>,
}

/// 运行时内部维护的外部拖入托管 HUD 活跃会话状态。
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

        // 0-ms 首帧：立即返回 probing = true，包含首项名称且无分类误判。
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
        assert_eq!(completed.kind_of(&dir_path), ExternalPathKind::Directory);
        assert_eq!(completed.kind_of(&file_path), ExternalPathKind::File);
        #[cfg(unix)]
        {
            assert_eq!(completed.kind_of(&broken_link), ExternalPathKind::Symlink);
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

        // 1. max_items = 2：超出上限的 4 项归类为 Unknown。
        let (wake, _) = make_counting_wake();
        let mut coord = ExternalDragProbeCoordinator::with_limits(wake, 2, Duration::from_secs(1));
        let handle = coord.handle();
        let initial = coord.begin_hover(&paths);
        let done = wait_until_completed(&handle, initial.generation_id, Duration::from_secs(2));
        assert!(done.timed_out);
        assert_eq!(done.file_count, 2);
        assert_eq!(done.unknown_count, 4);

        // 2. budget = 0ms：全部条目受预算约束归类为 Unknown。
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

        // 未经历悬停直接触发极速 Drop：主线程立即返回 None（零阻塞），由后台完成后唤醒。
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
        assert_eq!(
            deferred.snapshot.kind_of(&folder),
            ExternalPathKind::Directory
        );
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
        // VirtualFiles 零 I/O is_directory 位。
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

        // Image 尺寸与标签。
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

        // URL 域名/链接摘要。
        let url_payload = PlatformDragPayload::from_url(
            "https://docs.example.org/very/long/path/that/exceeds/forty/eight/bytes/section",
        );
        assert_eq!(
            build_external_drop_hint_from_payload(&url_payload, None),
            ExternalDropHint::Url {
                summary: "docs.example.org".to_owned(),
            }
        );

        // Text 首行安全截断。
        let text_payload = PlatformDragPayload::from_text("\n  Hello world line 1  \nline 2");
        assert_eq!(
            build_external_drop_hint_from_payload(&text_payload, None),
            ExternalDropHint::Text {
                preview: "Hello world line 1".to_owned(),
            }
        );

        // 空载荷回退 ElevatedGenericImport。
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

        // 相同路径批次再次悬停应命中签名去重，保持同一世代号不重复派发。
        let s1 = coord.begin_hover(&paths);
        let s1_dup = coord.begin_hover(&paths);
        assert_eq!(s1.generation_id, s1_dup.generation_id);

        let done = wait_until_completed(&handle, s1.generation_id, Duration::from_secs(2));
        assert!(done.timed_out);
        assert!(done.file_count <= 32);
        assert_eq!(done.file_count + done.unknown_count, 35);
        assert!(done.unknown_count >= 3);

        // 空悬停路径列表安全降级：不 panic、不启线程、立即完成并清理旧快照。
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
