//! 单槽防重入增量更新协调器（[`UpdateCoordinator`]）。
//!
//! 基于 `pengj-updater` 增量清单协议（Schema v1）与纯 Rust 二进制差分引擎（`pengj-delta-v1`）实现：
//! - **严格单槽互斥**：任何时刻最多存在 1 个在途更新任务，重复请求直接返回
//!   [`UpdaterError::AlreadyInProgress`]；取消或结束时通过 RAII 守卫与终结回调可靠释放槽位，零僵尸残留；
//! - **四级确定性增量下载链**：
//!   1. 拉取平台增量清单 `update-manifest-<target>.json` 并执行 SHA-256 + 可选 Ed25519 验签；
//!   2. 哈希一致的 `immutable` 组件与未变更文件 100% 走 `Skip`；
//!   3. 变更文件优先 `ApplyDelta`（`.pjdelta`），差分失败或校验不通过自动回退单文件归档（`.pjlz` / raw）；
//!   4. 增量清单不可用时兜底整包下载解压，并显式排除 `.portable` 标记文件；
//! - **隔离暂存与延迟重启交接**：所有产物写入 `updates/staging/<version>/`，校验完成后仅原子落盘
//!   `updates/pending-update.json` 并转入 [`CoordinatorPhase::ReadyToRestart`]，绝不提前拉起外部更新器。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use pengj_updater::{
    ArchiveExtractor, DEFAULT_MAX_OUTPUT_BYTES, ManifestSignatureVerifier, PlanAction,
    SystemArchiveExtractor, UpdateError, UpdateManifest, UpdatePlan, apply_delta, decompress_bytes,
    is_safe_relative_path, plan_update, sha256_hex, verify_sha256,
};

use crate::error::{UpdaterError, UpdaterResult};
use crate::handoff::{
    DEFAULT_HANDOFF_TTL_SECS, DEFAULT_UPDATER_LOG_FILE_NAME, ExternalUpdaterLaunchPlan,
    HANDOFF_SCHEMA_VERSION, InstallCapability, PORTABLE_MARKER_FILE_NAME, PendingUpdateHandoff,
    ProcessLauncher, STAGED_MANIFEST_FILE_NAME, StagedReplacementEntry, StagedTransactionManifest,
    commit_and_launch_updater, current_unix_secs, detect_install_capability, run_exit_handoff,
};
use crate::network::transport::{
    DownloadChunkCallback, HttpDownloadResponse, MirrorHttpClient, MirrorRequestOptions,
};
use crate::progress::{ThrottledProgressReporter, UpdateProgressPhase, UpdateProgressSnapshot};

/// 制品下载抽象接缝（生产环境绑定 [`MirrorHttpClient`]，单测可注入内存/回环桩实现零外网确定性验证）。
pub trait ArtifactFetcher: Send + Sync {
    /// 下载公开只读更新制品并返回字节与命中的镜像名。
    fn fetch_bytes(
        &self,
        url: &str,
        cancel_flag: Option<Arc<AtomicBool>>,
        on_chunk: Option<DownloadChunkCallback<'_>>,
    ) -> UpdaterResult<HttpDownloadResponse>;
}

/// 基于 [`MirrorHttpClient`] 的生产级制品下载适配器（默认开启公开只读镜像重写）。
#[derive(Debug, Clone)]
pub struct MirrorArtifactFetcher {
    client: MirrorHttpClient,
}

impl MirrorArtifactFetcher {
    /// 使用共享网络传输客户端构造制品下载器。
    #[must_use]
    pub fn new(client: MirrorHttpClient) -> Self {
        Self { client }
    }
}

impl ArtifactFetcher for MirrorArtifactFetcher {
    fn fetch_bytes(
        &self,
        url: &str,
        cancel_flag: Option<Arc<AtomicBool>>,
        on_chunk: Option<DownloadChunkCallback<'_>>,
    ) -> UpdaterResult<HttpDownloadResponse> {
        let mut opts = MirrorRequestOptions::public_read_only();
        opts.cancel_flag = cancel_flag;
        self.client.get_bytes(url, &opts, on_chunk)
    }
}

/// 增量下载体积与节省流量统计（供 UI 展示）。
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateDeltaMetrics {
    /// 本次预计或实际需要下载的字节数。
    pub download_bytes: u64,
    /// 等效整包体积（字节）。
    pub full_package_bytes: u64,
    /// 相比整包节省的字节数。
    pub saved_bytes: u64,
    /// 节省比例（`0.0..=1.0`）。
    pub savings_ratio: f64,
    /// 跳过的未变更文件/组件数。
    pub skipped_components: u32,
    /// 是否走了增量更新主路径（整包兜底时为 `false`）。
    pub is_incremental: bool,
}

impl UpdateDeltaMetrics {
    /// 从 `pengj-updater` 规划摘要构造增量流量指标。
    #[must_use]
    pub fn from_plan(plan: &UpdatePlan, manifest: &UpdateManifest) -> Self {
        let full_package_bytes = manifest
            .full_package
            .as_ref()
            .map_or(plan.summary.full_equivalent_bytes, |pkg| pkg.size)
            .max(plan.summary.download_bytes);
        let download_bytes = plan.summary.download_bytes;
        let saved_bytes = full_package_bytes.saturating_sub(download_bytes);
        let savings_ratio = if full_package_bytes == 0 {
            0.0
        } else {
            (saved_bytes as f64 / full_package_bytes as f64).clamp(0.0, 1.0)
        };
        Self {
            download_bytes,
            full_package_bytes,
            saved_bytes,
            savings_ratio,
            skipped_components: plan.summary.skip_count as u32,
            is_incremental: true,
        }
    }
}

/// 整包兜底配置（仅当平台增量清单不可用时启用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullPackageFallback {
    /// 目标版本号。
    pub target_version: String,
    /// 整包下载 URL。
    pub url: String,
    /// 整包预期小写十六进制 SHA-256 摘要。
    pub expected_sha256: String,
    /// 整包字节大小（用于进度显示）。
    pub size: u64,
}

/// 更新检查与下载执行参数。
#[derive(Clone)]
pub struct IncrementalUpdateRequest {
    /// 平台标识（如 `windows-x64`、`linux-x64`），用于拼装 `update-manifest-<target>.json`。
    pub target_platform: String,
    /// 发布资产基址 URL（如 `https://example.org/releases/download/v2.0.0`），
    /// 若已提供 `manifest_url_override` 则优先使用显式地址。
    pub asset_base_url: String,
    /// 可选显式增量清单 URL（覆盖 `<asset_base_url>/update-manifest-<target>.json`）。
    pub manifest_url_override: Option<String>,
    /// 当前已安装版本号。
    pub current_version: String,
    /// 应用当前安装根目录（扫描本地文件哈希基线与最终更新目标目录）。
    pub app_dir: PathBuf,
    /// 更新工作目录（保存 `staging/`、`pending-update.json` 与 `updater.log`）。
    pub updates_dir: PathBuf,
    /// 外部更新器可执行文件路径。
    pub updater_binary: PathBuf,
    /// 更新完成后重启的主程序路径。
    pub relaunch_exe: PathBuf,
    /// 可选 Ed25519 清单签名校验器（配置后强制验签）。
    pub signature_verifier: Option<Arc<dyn ManifestSignatureVerifier + Send + Sync>>,
    /// 当增量清单不可用时的可选整包兜底信息。
    pub full_package_fallback: Option<FullPackageFallback>,
}

impl std::fmt::Debug for IncrementalUpdateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncrementalUpdateRequest")
            .field("target_platform", &self.target_platform)
            .field("asset_base_url", &self.asset_base_url)
            .field("manifest_url_override", &self.manifest_url_override)
            .field("current_version", &self.current_version)
            .field("app_dir", &self.app_dir)
            .field("updates_dir", &self.updates_dir)
            .field("has_signature_verifier", &self.signature_verifier.is_some())
            .field("has_full_fallback", &self.full_package_fallback.is_some())
            .finish()
    }
}

impl IncrementalUpdateRequest {
    /// 拼装平台增量清单 URL（`update-manifest-<target>.json`）。
    #[must_use]
    pub fn manifest_url(&self) -> String {
        if let Some(ref explicit) = self.manifest_url_override {
            return explicit.clone();
        }
        format!(
            "{}/update-manifest-{}.json",
            self.asset_base_url.trim_end_matches('/'),
            self.target_platform
        )
    }
}

/// 在途任务终结状态（传给任务终结回调以清理外部 `TaskHud` 槽位，杜绝僵尸任务）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobTerminalState {
    /// 任务成功完成并转入下一状态。
    Completed,
    /// 任务被显式取消。
    Cancelled,
    /// 任务因错误终止。
    Failed,
}

/// 协调器当前生命周期状态机。
#[derive(Debug, Clone, PartialEq)]
pub enum CoordinatorPhase {
    /// 空闲态。
    Idle,
    /// 当前已是最新版本。
    UpToDate,
    /// 正在检查远端清单。
    Checking {
        /// 当前在途任务 ID。
        job_id: u64,
    },
    /// 正在下载增量补丁或归档。
    Downloading {
        /// 当前在途任务 ID。
        job_id: u64,
        /// 目标版本号。
        target_version: String,
    },
    /// 正在校验哈希与签名。
    Verifying {
        /// 当前在途任务 ID。
        job_id: u64,
        /// 目标版本号。
        target_version: String,
    },
    /// 正在写入隔离暂存目录。
    Staging {
        /// 当前在途任务 ID。
        job_id: u64,
        /// 目标版本号。
        target_version: String,
    },
    /// 隔离暂存与事务落盘已完成，等待显式调用 `commit_and_restart()` 或退出钩子交接。
    ReadyToRestart {
        /// 目标版本号。
        target_version: String,
        /// 是否需要 UAC 提权。
        requires_elevation: bool,
        /// 已落盘的待应用更新事务。
        handoff: PendingUpdateHandoff,
    },
    /// 更新失败（保留诊断摘要与是否网络故障标志）。
    Failed {
        /// 失败摘要。
        summary: String,
        /// 是否属于网络故障。
        is_network_related: bool,
    },
    /// 更新已被取消。
    Cancelled,
}

impl CoordinatorPhase {
    /// 当前是否处于忙碌不可重入状态。
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking { .. }
                | Self::Downloading { .. }
                | Self::Verifying { .. }
                | Self::Staging { .. }
        )
    }
}

/// 增量更新预检报告（不写入磁盘，供 UI 展示增量体积与节省流量）。
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateCheckSummary {
    /// 目标版本号。
    pub target_version: String,
    /// 远端发布时间（RFC 3339）。
    pub published_at: String,
    /// 是否需要更新。
    pub update_available: bool,
    /// 增量下载字节与节省统计。
    pub delta: UpdateDeltaMetrics,
    /// 当前安装目录权限形态。
    pub install_capability: InstallCapability,
}

/// 隔离暂存与延迟重启就绪报告。
#[derive(Debug, Clone, PartialEq)]
pub struct StagedUpdateReport {
    /// 目标版本号。
    pub target_version: String,
    /// 实际下载字节与节省统计。
    pub delta: UpdateDeltaMetrics,
    /// 走差分还原成功的相对路径列表。
    pub delta_applied_paths: Vec<String>,
    /// 差分失败自动回退单文件归档的路径列表。
    pub fallback_single_file_paths: Vec<String>,
    /// 直接下载单文件归档的路径列表。
    pub full_file_downloaded_paths: Vec<String>,
    /// 跳过的未变更文件数。
    pub skipped_count: usize,
    /// 隔离暂存目录路径。
    pub staging_dir: PathBuf,
    /// 已原子落盘的延迟重启交接事务。
    pub handoff: PendingUpdateHandoff,
}

/// 单槽在途任务句柄（供调用方取消或查询在途任务 ID）。
#[derive(Debug, Clone)]
pub struct ActiveJobHandle {
    /// 唯一任务 ID。
    pub job_id: u64,
    cancel_flag: Arc<AtomicBool>,
}

impl ActiveJobHandle {
    /// 请求取消当前任务。
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    /// 检查是否已收到取消请求。
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
    }
}

type FinalizeCallback = Box<dyn FnOnce(u64, JobTerminalState) + Send>;

struct ActiveJobSlot {
    job_id: u64,
    cancel_flag: Arc<AtomicBool>,
    on_finalize: Option<FinalizeCallback>,
}

struct CoordinatorInner {
    active_job: Option<ActiveJobSlot>,
    phase: CoordinatorPhase,
    pending_handoff: Option<PendingUpdateHandoff>,
}

/// 严格单槽互斥的增量更新协调器。
pub struct UpdateCoordinator {
    next_job_id: AtomicU64,
    inner: Arc<Mutex<CoordinatorInner>>,
    reporter: ThrottledProgressReporter,
}

impl std::fmt::Debug for UpdateCoordinator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdateCoordinator")
            .field("phase", &self.phase())
            .finish()
    }
}

impl Default for UpdateCoordinator {
    fn default() -> Self {
        Self::new(ThrottledProgressReporter::noop())
    }
}

impl UpdateCoordinator {
    /// 构造绑定节流进度上报器的增量更新协调器。
    #[must_use]
    pub fn new(reporter: ThrottledProgressReporter) -> Self {
        Self {
            next_job_id: AtomicU64::new(1),
            inner: Arc::new(Mutex::new(CoordinatorInner {
                active_job: None,
                phase: CoordinatorPhase::Idle,
                pending_handoff: None,
            })),
            reporter,
        }
    }

    /// 获取当前状态机阶段快照。
    #[must_use]
    pub fn phase(&self) -> CoordinatorPhase {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .phase
            .clone()
    }

    /// 是否存在在途任务。
    #[must_use]
    pub fn is_busy(&self) -> bool {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.active_job.is_some() || guard.phase.is_busy()
    }

    /// 获取当前已就绪的待应用更新事务（若有）。
    #[must_use]
    pub fn pending_handoff(&self) -> Option<PendingUpdateHandoff> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_handoff
            .clone()
    }

    /// 尝试占用唯一在途槽位；若已有任务运行中，幂等拒绝并返回 [`UpdaterError::AlreadyInProgress`]。
    pub fn try_acquire_slot(
        &self,
        initial_phase_builder: impl FnOnce(u64) -> CoordinatorPhase,
        on_finalize: Option<FinalizeCallback>,
    ) -> UpdaterResult<ActiveJobHandle> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ref existing) = guard.active_job {
            return Err(UpdaterError::AlreadyInProgress {
                active_job_id: existing.job_id,
            });
        }
        let job_id = self.next_job_id.fetch_add(1, Ordering::SeqCst);
        let cancel_flag = Arc::new(AtomicBool::new(false));
        guard.phase = initial_phase_builder(job_id);
        guard.active_job = Some(ActiveJobSlot {
            job_id,
            cancel_flag: Arc::clone(&cancel_flag),
            on_finalize,
        });
        Ok(ActiveJobHandle {
            job_id,
            cancel_flag,
        })
    }

    /// 取消当前在途任务，并立即对旧 `job_id` 触发终结回调、释放单槽互斥锁。
    ///
    /// 返回被取消的旧任务 ID（若当前无在途任务则返回 `None`）。
    pub fn cancel_active(&self) -> Option<u64> {
        let (cancelled_id, callback) = {
            let mut guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(mut slot) = guard.active_job.take() else {
                return None;
            };
            slot.cancel_flag.store(true, Ordering::SeqCst);
            guard.phase = CoordinatorPhase::Cancelled;
            (slot.job_id, slot.on_finalize.take())
        };

        if let Some(cb) = callback {
            cb(cancelled_id, JobTerminalState::Cancelled);
        }
        self.reporter.report(UpdateProgressSnapshot::new(
            cancelled_id,
            UpdateProgressPhase::Cancelled,
            0,
            None,
            0,
            "update cancelled",
            None,
        ));
        Some(cancelled_id)
    }

    fn release_slot(&self, job_id: u64, next_phase: CoordinatorPhase, terminal: JobTerminalState) {
        let callback = {
            let mut guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let cb = if guard
                .active_job
                .as_ref()
                .is_some_and(|slot| slot.job_id == job_id)
            {
                guard
                    .active_job
                    .take()
                    .and_then(|mut s| s.on_finalize.take())
            } else {
                None
            };
            if let CoordinatorPhase::ReadyToRestart { ref handoff, .. } = next_phase {
                guard.pending_handoff = Some(handoff.clone());
            }
            // 若外部已先一步 cancel_active 置为 Cancelled，则保持 Cancelled 不被覆盖
            if guard.phase != CoordinatorPhase::Cancelled {
                guard.phase = next_phase;
            }
            cb
        };

        if let Some(cb) = callback {
            cb(job_id, terminal);
        }
    }

    fn set_phase_if_active(&self, job_id: u64, next_phase: CoordinatorPhase) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard
            .active_job
            .as_ref()
            .is_some_and(|slot| slot.job_id == job_id)
        {
            guard.phase = next_phase;
        }
    }

    /// 仅检查远端增量清单并规划增量收益（不写入本地磁盘）。
    pub fn check_incremental_update(
        &self,
        fetcher: &dyn ArtifactFetcher,
        req: &IncrementalUpdateRequest,
        on_finalize: Option<FinalizeCallback>,
    ) -> UpdaterResult<UpdateCheckSummary> {
        let handle =
            self.try_acquire_slot(|job_id| CoordinatorPhase::Checking { job_id }, on_finalize)?;
        let job_id = handle.job_id;
        self.reporter.report(UpdateProgressSnapshot::new(
            job_id,
            UpdateProgressPhase::Checking,
            0,
            None,
            0,
            "fetching incremental update manifest",
            None,
        ));

        let result = (|| -> UpdaterResult<UpdateCheckSummary> {
            ensure_not_cancelled(&handle)?;
            let manifest = fetch_and_verify_manifest(fetcher, req, &handle)?;
            ensure_not_cancelled(&handle)?;

            let plan = plan_update(&req.app_dir, &manifest, Some(&req.current_version))?;
            let delta = UpdateDeltaMetrics::from_plan(&plan, &manifest);
            let install_capability = detect_install_capability(&req.app_dir);
            let update_available = manifest.version != req.current_version
                || plan.summary.delta_count > 0
                || plan.summary.download_full_count > 0
                || plan.summary.remove_count > 0;

            Ok(UpdateCheckSummary {
                target_version: manifest.version,
                published_at: manifest.published_at,
                update_available,
                delta,
                install_capability,
            })
        })();

        match result {
            Ok(summary) => {
                let next_phase = if summary.update_available {
                    CoordinatorPhase::Idle
                } else {
                    CoordinatorPhase::UpToDate
                };
                if !summary.update_available {
                    self.reporter.report(UpdateProgressSnapshot::new(
                        job_id,
                        UpdateProgressPhase::UpToDate,
                        0,
                        Some(0),
                        0,
                        "already up to date",
                        None,
                    ));
                }
                self.release_slot(job_id, next_phase, JobTerminalState::Completed);
                Ok(summary)
            }
            Err(err) => {
                self.finish_with_error(job_id, &err);
                Err(err)
            }
        }
    }

    /// 执行四级增量下载、校验与隔离暂存，并原子落盘 `pending-update.json` 进入 `ReadyToRestart`。
    ///
    /// **安全契约**：本方法绝不提前 `spawn` 外部更新器进程；需在后续显式调用
    /// [`UpdateCoordinator::commit_and_restart`] 或宿主退出钩子 [`UpdateCoordinator::on_exit`] 时才拉起。
    pub fn stage_incremental_update(
        &self,
        fetcher: &dyn ArtifactFetcher,
        req: &IncrementalUpdateRequest,
        on_finalize: Option<FinalizeCallback>,
    ) -> UpdaterResult<StagedUpdateReport> {
        self.stage_incremental_update_with_extractor(
            fetcher,
            &SystemArchiveExtractor,
            req,
            on_finalize,
        )
    }

    /// 使用自定义归档解压器执行隔离暂存（便于离线单测覆盖整包兜底与 `.portable` 排除逻辑）。
    pub fn stage_incremental_update_with_extractor(
        &self,
        fetcher: &dyn ArtifactFetcher,
        extractor: &dyn ArchiveExtractor,
        req: &IncrementalUpdateRequest,
        on_finalize: Option<FinalizeCallback>,
    ) -> UpdaterResult<StagedUpdateReport> {
        let capability = detect_install_capability(&req.app_dir);
        if !capability.allows_in_place_update() {
            return Err(UpdaterError::ManagedReadOnlyInstall {
                target_dir: req.app_dir.to_string_lossy().into_owned(),
            });
        }

        let handle =
            self.try_acquire_slot(|job_id| CoordinatorPhase::Checking { job_id }, on_finalize)?;
        let job_id = handle.job_id;
        self.reporter.report(UpdateProgressSnapshot::new(
            job_id,
            UpdateProgressPhase::Checking,
            0,
            None,
            0,
            "fetching update manifest",
            None,
        ));

        let result = (|| -> UpdaterResult<StagedUpdateReport> {
            ensure_not_cancelled(&handle)?;
            match fetch_and_verify_manifest(fetcher, req, &handle) {
                Ok(manifest) => {
                    self.stage_from_manifest(fetcher, req, &manifest, capability, &handle)
                }
                Err(manifest_err) => {
                    // 仅当增量清单不可用且配置了整包兜底时才回退整包
                    if let Some(ref fallback) = req.full_package_fallback {
                        self.stage_from_full_package(
                            fetcher, extractor, req, fallback, capability, &handle,
                        )
                    } else {
                        Err(manifest_err)
                    }
                }
            }
        })();

        match result {
            Ok(report) => {
                let next_phase = CoordinatorPhase::ReadyToRestart {
                    target_version: report.target_version.clone(),
                    requires_elevation: report.handoff.requires_elevation,
                    handoff: report.handoff.clone(),
                };
                self.reporter.report(UpdateProgressSnapshot::new(
                    job_id,
                    UpdateProgressPhase::ReadyToRestart,
                    report.delta.download_bytes,
                    Some(report.delta.download_bytes),
                    0,
                    "staged and ready to restart",
                    None,
                ));
                self.release_slot(job_id, next_phase, JobTerminalState::Completed);
                Ok(report)
            }
            Err(err) => {
                self.finish_with_error(job_id, &err);
                Err(err)
            }
        }
    }

    fn stage_from_manifest(
        &self,
        fetcher: &dyn ArtifactFetcher,
        req: &IncrementalUpdateRequest,
        manifest: &UpdateManifest,
        capability: InstallCapability,
        handle: &ActiveJobHandle,
    ) -> UpdaterResult<StagedUpdateReport> {
        let job_id = handle.job_id;
        let plan = plan_update(&req.app_dir, manifest, Some(&req.current_version))?;
        let mut metrics = UpdateDeltaMetrics::from_plan(&plan, manifest);

        self.set_phase_if_active(
            job_id,
            CoordinatorPhase::Downloading {
                job_id,
                target_version: manifest.version.clone(),
            },
        );

        let staging_dir = req.updates_dir.join("staging").join(&manifest.version);
        if staging_dir.exists() {
            fs::remove_dir_all(&staging_dir)?;
        }
        fs::create_dir_all(&staging_dir)?;

        let total_expected = plan.summary.download_bytes;
        let started_at = Instant::now();
        let mut completed_bytes: u64 = 0;
        let mut actual_downloaded_bytes: u64 = 0;

        let mut staged_entries = Vec::new();
        let mut removed_files = Vec::new();
        let mut delta_applied_paths = Vec::new();
        let mut fallback_single_file_paths = Vec::new();
        let mut full_file_downloaded_paths = Vec::new();
        let mut skipped_count: usize = 0;

        let immutable_components: BTreeSet<&str> = manifest
            .components
            .iter()
            .filter(|c| c.immutable)
            .map(|c| c.id.as_str())
            .collect();
        let file_components: BTreeMap<&str, &str> = manifest
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.component.as_str()))
            .collect();

        for action in &plan.actions {
            ensure_not_cancelled(handle)?;
            match action {
                PlanAction::Skip { path, .. } => {
                    skipped_count += 1;
                    let _is_immutable = file_components
                        .get(path.as_str())
                        .is_some_and(|comp| immutable_components.contains(comp));
                }
                PlanAction::Remove { path } => {
                    removed_files.push(path.clone());
                }
                PlanAction::ApplyDelta {
                    path,
                    delta,
                    fallback_full,
                } => {
                    let mut chunk_cb =
                        |chunk_done: u64, _item_total: Option<u64>, mirror: Option<&str>| {
                            let agg = completed_bytes.saturating_add(chunk_done);
                            let speed = compute_speed(agg, started_at);
                            self.reporter.report(UpdateProgressSnapshot::new(
                                job_id,
                                UpdateProgressPhase::Downloading,
                                agg,
                                Some(total_expected.max(agg)),
                                speed,
                                format!("downloading delta for {path}"),
                                mirror.map(ToOwned::to_owned),
                            ));
                        };

                    let delta_attempt = (|| -> UpdaterResult<(Vec<u8>, u64)> {
                        let resp = fetcher.fetch_bytes(
                            &delta.patch_url,
                            Some(Arc::clone(&handle.cancel_flag)),
                            Some(&mut chunk_cb),
                        )?;
                        let patch_len = resp.bytes.len() as u64;
                        verify_sha256(&delta.patch_url, &resp.bytes, &delta.patch_sha256)?;
                        let local_path = req.app_dir.join(path);
                        let old_bytes = fs::read(&local_path)?;
                        let reconstructed = apply_delta(&old_bytes, &resp.bytes)?;
                        verify_sha256(path, &reconstructed, &delta.target_sha256)?;
                        Ok((reconstructed, patch_len))
                    })();

                    match delta_attempt {
                        Ok((reconstructed, patch_len)) => {
                            completed_bytes = completed_bytes.saturating_add(delta.patch_size);
                            actual_downloaded_bytes =
                                actual_downloaded_bytes.saturating_add(patch_len);
                            let entry = write_staged_file(
                                &staging_dir,
                                path,
                                &reconstructed,
                                &fallback_full.sha256,
                                fallback_full.executable,
                            )?;
                            staged_entries.push(entry);
                            delta_applied_paths.push(path.clone());
                        }
                        Err(UpdaterError::Cancelled) => return Err(UpdaterError::Cancelled),
                        Err(_) => {
                            // 差分失败自动降级单文件归档下载
                            let (bytes, dl_len) = self.download_single_file_archive(
                                fetcher,
                                fallback_full,
                                handle,
                                completed_bytes,
                                total_expected,
                                started_at,
                            )?;
                            completed_bytes =
                                completed_bytes.saturating_add(fallback_full.archive_size);
                            actual_downloaded_bytes =
                                actual_downloaded_bytes.saturating_add(dl_len);
                            let entry = write_staged_file(
                                &staging_dir,
                                path,
                                &bytes,
                                &fallback_full.sha256,
                                fallback_full.executable,
                            )?;
                            staged_entries.push(entry);
                            fallback_single_file_paths.push(path.clone());
                        }
                    }
                }
                PlanAction::DownloadFull { file } => {
                    let (bytes, dl_len) = self.download_single_file_archive(
                        fetcher,
                        file,
                        handle,
                        completed_bytes,
                        total_expected,
                        started_at,
                    )?;
                    completed_bytes = completed_bytes.saturating_add(file.archive_size);
                    actual_downloaded_bytes = actual_downloaded_bytes.saturating_add(dl_len);
                    let entry = write_staged_file(
                        &staging_dir,
                        &file.path,
                        &bytes,
                        &file.sha256,
                        file.executable,
                    )?;
                    staged_entries.push(entry);
                    full_file_downloaded_paths.push(file.path.clone());
                }
            }
        }

        ensure_not_cancelled(handle)?;
        self.set_phase_if_active(
            job_id,
            CoordinatorPhase::Staging {
                job_id,
                target_version: manifest.version.clone(),
            },
        );
        self.reporter.report(UpdateProgressSnapshot::new(
            job_id,
            UpdateProgressPhase::Staging,
            actual_downloaded_bytes,
            Some(actual_downloaded_bytes),
            0,
            "writing staged transaction manifest",
            None,
        ));

        metrics.download_bytes = actual_downloaded_bytes;
        metrics.saved_bytes = metrics
            .full_package_bytes
            .saturating_sub(actual_downloaded_bytes);
        metrics.savings_ratio = if metrics.full_package_bytes == 0 {
            0.0
        } else {
            (metrics.saved_bytes as f64 / metrics.full_package_bytes as f64).clamp(0.0, 1.0)
        };

        let staged_manifest_path = staging_dir.join(STAGED_MANIFEST_FILE_NAME);
        let staged_manifest = StagedTransactionManifest {
            schema_version: HANDOFF_SCHEMA_VERSION,
            target_version: manifest.version.clone(),
            entries: staged_entries,
            removed_files,
        };
        staged_manifest.write_to_path(&staged_manifest_path)?;

        let handoff = build_and_persist_handoff(
            req,
            &manifest.version,
            &staging_dir,
            &staged_manifest_path,
            capability,
        )?;

        Ok(StagedUpdateReport {
            target_version: manifest.version.clone(),
            delta: metrics,
            delta_applied_paths,
            fallback_single_file_paths,
            full_file_downloaded_paths,
            skipped_count,
            staging_dir,
            handoff,
        })
    }

    fn download_single_file_archive(
        &self,
        fetcher: &dyn ArtifactFetcher,
        file: &pengj_updater::ManifestFile,
        handle: &ActiveJobHandle,
        base_completed: u64,
        total_expected: u64,
        started_at: Instant,
    ) -> UpdaterResult<(Vec<u8>, u64)> {
        let job_id = handle.job_id;
        let path_label = file.path.clone();
        let mut chunk_cb = |chunk_done: u64, _item_total: Option<u64>, mirror: Option<&str>| {
            let agg = base_completed.saturating_add(chunk_done);
            let speed = compute_speed(agg, started_at);
            self.reporter.report(UpdateProgressSnapshot::new(
                job_id,
                UpdateProgressPhase::Downloading,
                agg,
                Some(total_expected.max(agg)),
                speed,
                format!("downloading {path_label}"),
                mirror.map(ToOwned::to_owned),
            ));
        };

        let resp = fetcher.fetch_bytes(
            &file.archive_url,
            Some(Arc::clone(&handle.cancel_flag)),
            Some(&mut chunk_cb),
        )?;
        let dl_len = resp.bytes.len() as u64;
        verify_sha256(&file.archive_url, &resp.bytes, &file.archive_sha256)?;

        let decoded = match file.compression.as_str() {
            "none" | "" => resp.bytes,
            "lz" => decompress_bytes(&resp.bytes, DEFAULT_MAX_OUTPUT_BYTES)?,
            other => {
                return Err(UpdaterError::CoreUpdate(UpdateError::Extract(format!(
                    "unsupported single-file archive compression `{other}`"
                ))));
            }
        };
        verify_sha256(&file.path, &decoded, &file.sha256)?;
        Ok((decoded, dl_len))
    }

    fn stage_from_full_package(
        &self,
        fetcher: &dyn ArtifactFetcher,
        extractor: &dyn ArchiveExtractor,
        req: &IncrementalUpdateRequest,
        fallback: &FullPackageFallback,
        capability: InstallCapability,
        handle: &ActiveJobHandle,
    ) -> UpdaterResult<StagedUpdateReport> {
        let job_id = handle.job_id;
        self.set_phase_if_active(
            job_id,
            CoordinatorPhase::Downloading {
                job_id,
                target_version: fallback.target_version.clone(),
            },
        );

        let started_at = Instant::now();
        let mut chunk_cb = |done: u64, total: Option<u64>, mirror: Option<&str>| {
            let speed = compute_speed(done, started_at);
            self.reporter.report(UpdateProgressSnapshot::new(
                job_id,
                UpdateProgressPhase::Downloading,
                done,
                total.or(Some(fallback.size)),
                speed,
                "downloading full fallback package",
                mirror.map(ToOwned::to_owned),
            ));
        };

        let resp = fetcher.fetch_bytes(
            &fallback.url,
            Some(Arc::clone(&handle.cancel_flag)),
            Some(&mut chunk_cb),
        )?;
        ensure_not_cancelled(handle)?;

        self.set_phase_if_active(
            job_id,
            CoordinatorPhase::Verifying {
                job_id,
                target_version: fallback.target_version.clone(),
            },
        );
        verify_sha256(&fallback.url, &resp.bytes, &fallback.expected_sha256)?;

        self.set_phase_if_active(
            job_id,
            CoordinatorPhase::Staging {
                job_id,
                target_version: fallback.target_version.clone(),
            },
        );

        let staging_dir = req
            .updates_dir
            .join("staging")
            .join(&fallback.target_version);
        if staging_dir.exists() {
            fs::remove_dir_all(&staging_dir)?;
        }
        let extract_dir = staging_dir.join("extracted");
        fs::create_dir_all(&extract_dir)?;

        let archive_name = fallback
            .url
            .rsplit('/')
            .next()
            .unwrap_or("full-package.tar.gz");
        let archive_path = staging_dir.join(archive_name);
        fs::write(&archive_path, &resp.bytes)?;
        extractor.extract(&archive_path, &extract_dir)?;

        // 收集解压后的所有文件，并显式排除 `.portable` 标记文件
        let mut entries = Vec::new();
        let mut downloaded_paths = Vec::new();
        collect_extracted_entries_excluding_portable(
            &extract_dir,
            &extract_dir,
            &mut entries,
            &mut downloaded_paths,
        )?;

        let staged_manifest_path = staging_dir.join(STAGED_MANIFEST_FILE_NAME);
        let staged_manifest = StagedTransactionManifest {
            schema_version: HANDOFF_SCHEMA_VERSION,
            target_version: fallback.target_version.clone(),
            entries,
            removed_files: Vec::new(),
        };
        staged_manifest.write_to_path(&staged_manifest_path)?;

        let handoff = build_and_persist_handoff(
            req,
            &fallback.target_version,
            &staging_dir,
            &staged_manifest_path,
            capability,
        )?;

        let dl_bytes = resp.bytes.len() as u64;
        let metrics = UpdateDeltaMetrics {
            download_bytes: dl_bytes,
            full_package_bytes: dl_bytes,
            saved_bytes: 0,
            savings_ratio: 0.0,
            skipped_components: 0,
            is_incremental: false,
        };

        Ok(StagedUpdateReport {
            target_version: fallback.target_version.clone(),
            delta: metrics,
            delta_applied_paths: Vec::new(),
            fallback_single_file_paths: Vec::new(),
            full_file_downloaded_paths: downloaded_paths,
            skipped_count: 0,
            staging_dir,
            handoff,
        })
    }

    /// 显式提交并拉起外部更新器进程（仅当处于 `ReadyToRestart` 时允许调用）。
    pub fn commit_and_restart(
        &self,
        updates_dir: &Path,
        launcher: &dyn ProcessLauncher,
    ) -> UpdaterResult<ExternalUpdaterLaunchPlan> {
        let handoff = self.pending_handoff().ok_or_else(|| {
            UpdaterError::Handoff(String::from(
                "no staged ReadyToRestart update handoff is available",
            ))
        })?;
        commit_and_launch_updater(&handoff, updates_dir, launcher)
    }

    /// 宿主退出钩子：若存在有效未过期的 `updates/pending-update.json`，则在退出临界区拉起外部更新器。
    pub fn on_exit(
        &self,
        updates_dir: &Path,
        launcher: &dyn ProcessLauncher,
    ) -> UpdaterResult<Option<ExternalUpdaterLaunchPlan>> {
        run_exit_handoff(updates_dir, launcher)
    }

    fn finish_with_error(&self, job_id: u64, err: &UpdaterError) {
        if matches!(err, UpdaterError::Cancelled) {
            self.release_slot(
                job_id,
                CoordinatorPhase::Cancelled,
                JobTerminalState::Cancelled,
            );
            self.reporter.report(UpdateProgressSnapshot::new(
                job_id,
                UpdateProgressPhase::Cancelled,
                0,
                None,
                0,
                "update cancelled",
                None,
            ));
        } else {
            let phase = CoordinatorPhase::Failed {
                summary: err.to_string(),
                is_network_related: err.is_network_related(),
            };
            self.release_slot(job_id, phase, JobTerminalState::Failed);
            self.reporter.report(UpdateProgressSnapshot::new(
                job_id,
                UpdateProgressPhase::Failed,
                0,
                None,
                0,
                err.to_string(),
                None,
            ));
        }
    }
}

fn fetch_and_verify_manifest(
    fetcher: &dyn ArtifactFetcher,
    req: &IncrementalUpdateRequest,
    handle: &ActiveJobHandle,
) -> UpdaterResult<UpdateManifest> {
    let url = req.manifest_url();
    let resp = fetcher.fetch_bytes(&url, Some(Arc::clone(&handle.cancel_flag)), None)?;
    let raw_json = String::from_utf8(resp.bytes).map_err(|err| {
        UpdaterError::CoreUpdate(UpdateError::InvalidManifest(format!(
            "manifest response is not valid UTF-8: {err}"
        )))
    })?;
    let manifest = UpdateManifest::from_json(&raw_json)?;
    manifest.validate()?;
    if let Some(ref verifier) = req.signature_verifier {
        manifest.verify_signature(verifier.as_ref())?;
    }
    Ok(manifest)
}

fn write_staged_file(
    staging_dir: &Path,
    relative_path: &str,
    content: &[u8],
    expected_sha256: &str,
    executable: bool,
) -> UpdaterResult<StagedReplacementEntry> {
    if !is_safe_relative_path(relative_path) {
        return Err(UpdaterError::CoreUpdate(UpdateError::UnsafePath(
            relative_path.to_string(),
        )));
    }
    let staged_path = staging_dir.join("files").join(relative_path);
    if let Some(parent) = staged_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&staged_path, content)?;
    Ok(StagedReplacementEntry {
        relative_path: relative_path.to_string(),
        staged_path,
        sha256: expected_sha256.to_string(),
        executable,
    })
}

fn collect_extracted_entries_excluding_portable(
    root: &Path,
    current: &Path,
    out_entries: &mut Vec<StagedReplacementEntry>,
    out_paths: &mut Vec<String>,
) -> UpdaterResult<()> {
    let mut read_dir: Vec<_> = fs::read_dir(current)?.collect::<Result<Vec<_>, _>>()?;
    read_dir.sort_by_key(|e| e.file_name());
    for entry in read_dir {
        let path = entry.path();
        if path.is_dir() {
            collect_extracted_entries_excluding_portable(root, &path, out_entries, out_paths)?;
        } else if path.is_file() {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name == PORTABLE_MARKER_FILE_NAME)
            {
                // 便携模式兜底解压时显式排除 `.portable` 标记文件
                let _ = fs::remove_file(&path);
                continue;
            }
            let rel = path.strip_prefix(root).map_err(|err| {
                UpdaterError::Handoff(format!("failed to compute relative path: {err}"))
            })?;
            let rel_posix = rel.to_string_lossy().replace('\\', "/");
            let bytes = fs::read(&path)?;
            let digest = sha256_hex(&bytes);
            out_paths.push(rel_posix.clone());
            out_entries.push(StagedReplacementEntry {
                relative_path: rel_posix,
                staged_path: path,
                sha256: digest,
                executable: false,
            });
        }
    }
    Ok(())
}

fn build_and_persist_handoff(
    req: &IncrementalUpdateRequest,
    target_version: &str,
    staging_dir: &Path,
    staged_manifest_path: &Path,
    capability: InstallCapability,
) -> UpdaterResult<PendingUpdateHandoff> {
    let now = current_unix_secs();
    let handoff = PendingUpdateHandoff {
        schema_version: HANDOFF_SCHEMA_VERSION,
        target_version: target_version.to_string(),
        staging_dir: staging_dir.to_path_buf(),
        staged_manifest_path: staged_manifest_path.to_path_buf(),
        target_dir: req.app_dir.clone(),
        relaunch_exe: req.relaunch_exe.clone(),
        updater_binary: req.updater_binary.clone(),
        log_file: req.updates_dir.join(DEFAULT_UPDATER_LOG_FILE_NAME),
        created_at_unix_secs: now,
        expires_at_unix_secs: now.saturating_add(DEFAULT_HANDOFF_TTL_SECS),
        requires_elevation: capability.requires_elevation(),
    };
    let _ = handoff.persist_atomic(&req.updates_dir)?;
    Ok(handoff)
}

fn ensure_not_cancelled(handle: &ActiveJobHandle) -> UpdaterResult<()> {
    if handle.is_cancelled() {
        Err(UpdaterError::Cancelled)
    } else {
        Ok(())
    }
}

fn compute_speed(bytes: u64, started_at: Instant) -> u64 {
    let secs = started_at.elapsed().as_secs_f64();
    if secs <= 0.001 {
        bytes
    } else {
        (bytes as f64 / secs) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pengj_updater::{
        ComponentSpec, DELTA_ALGORITHM_V1, DeltaPatch, FullPackage, MANIFEST_SCHEMA_VERSION,
        ManifestFile, MemoryArchiveExtractor, compress_bytes, generate_delta,
    };

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn unique_dir(label: &str) -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "unbound-updater-engine-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct MemoryFetcher {
        files: BTreeMap<String, Vec<u8>>,
    }

    impl MemoryFetcher {
        fn new() -> Self {
            Self {
                files: BTreeMap::new(),
            }
        }

        fn insert(mut self, url: impl Into<String>, bytes: Vec<u8>) -> Self {
            self.files.insert(url.into(), bytes);
            self
        }
    }

    impl ArtifactFetcher for MemoryFetcher {
        fn fetch_bytes(
            &self,
            url: &str,
            cancel_flag: Option<Arc<AtomicBool>>,
            mut on_chunk: Option<DownloadChunkCallback<'_>>,
        ) -> UpdaterResult<HttpDownloadResponse> {
            if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
                return Err(UpdaterError::Cancelled);
            }
            let Some(bytes) = self.files.get(url) else {
                return Err(UpdaterError::network(
                    format!("missing mock artifact `{url}`"),
                    Some(404),
                ));
            };
            if let Some(cb) = on_chunk.as_mut() {
                cb(bytes.len() as u64, Some(bytes.len() as u64), None);
            }
            Ok(HttpDownloadResponse {
                bytes: bytes.clone(),
                status_code: 200,
                final_url: url.to_string(),
                active_mirror_name: None,
            })
        }
    }

    struct CountingLauncher {
        count: Arc<AtomicU64>,
    }

    impl ProcessLauncher for CountingLauncher {
        fn launch(&self, _plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>> {
            self.count.fetch_add(1, Ordering::SeqCst);
            Ok(Some(9999))
        }
    }

    #[test]
    fn single_slot_mutex_rejects_reentrancy_and_cancel_finalizes_old_job() {
        let coordinator = UpdateCoordinator::default();
        let finalized = Arc::new(Mutex::new(Vec::<(u64, JobTerminalState)>::new()));
        let fin_clone = Arc::clone(&finalized);

        let handle = coordinator
            .try_acquire_slot(
                |job_id| CoordinatorPhase::Checking { job_id },
                Some(Box::new(move |id, state| {
                    fin_clone.lock().unwrap().push((id, state));
                })),
            )
            .unwrap();
        assert!(coordinator.is_busy());

        // 运行中重复占位必须返回 AlreadyInProgress
        let dup =
            coordinator.try_acquire_slot(|job_id| CoordinatorPhase::Checking { job_id }, None);
        assert!(matches!(
            dup,
            Err(UpdaterError::AlreadyInProgress { active_job_id }) if active_job_id == handle.job_id
        ));

        // 取消时必须先终结旧 TaskId 并释放槽位
        let cancelled = coordinator.cancel_active();
        assert_eq!(cancelled, Some(handle.job_id));
        assert!(handle.is_cancelled());
        assert!(!coordinator.is_busy());
        assert_eq!(coordinator.phase(), CoordinatorPhase::Cancelled);
        assert_eq!(
            *finalized.lock().unwrap(),
            vec![(handle.job_id, JobTerminalState::Cancelled)]
        );

        // 释放后可再次获取新槽位
        let next = coordinator
            .try_acquire_slot(|job_id| CoordinatorPhase::Checking { job_id }, None)
            .unwrap();
        assert_ne!(next.job_id, handle.job_id);
        let _ = coordinator.cancel_active();
    }

    #[test]
    fn incremental_pipeline_skips_immutable_applies_delta_and_stages_ready_to_restart_without_spawning()
     {
        let root = unique_dir("incremental");
        let app_dir = root.join("app");
        let updates_dir = root.join("updates");
        fs::create_dir_all(app_dir.join("runtime")).unwrap();
        fs::create_dir_all(&updates_dir).unwrap();

        // 1. 不可变组件（哈希一致，应 100% Skip）
        let immutable_bytes = vec![0xAA; 4096];
        fs::write(app_dir.join("runtime/core.dll"), &immutable_bytes).unwrap();

        // 2. 变更主程序（应命中 ApplyDelta）
        let old_exe: Vec<u8> = (0..8192).map(|i| (i % 251) as u8).collect();
        let mut new_exe = old_exe.clone();
        new_exe[4000..4016].fill(0x5A);
        fs::write(app_dir.join("app.exe"), &old_exe).unwrap();
        let patch_bytes = generate_delta(&old_exe, &new_exe).unwrap();
        let exe_lz = compress_bytes(&new_exe);

        // 3. 损坏差分补丁文件（应自动降级至单文件 .pjlz 归档）
        let old_cfg = b"version=1\nmode=old\n".to_vec();
        let new_cfg = b"version=2\nmode=new\n".to_vec();
        fs::write(app_dir.join("config.bin"), &old_cfg).unwrap();
        let cfg_lz = compress_bytes(&new_cfg);

        let updater_bin = root.join("pengj-updater.exe");
        fs::write(&updater_bin, b"updater-binary").unwrap();

        let base = "https://releases.example.org/v2.0.0";
        let manifest = UpdateManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            version: String::from("2.0.0"),
            channel: String::from("stable"),
            platform: String::from("linux-x64"),
            published_at: String::from("2026-12-08T00:00:00Z"),
            full_package: Some(FullPackage {
                url: format!("{base}/app-2.0.0.tar.gz"),
                sha256: sha256_hex(b"full-placeholder"),
                size: 50_000,
                compression: String::from("tar.gz"),
            }),
            components: vec![
                ComponentSpec {
                    id: String::from("runtime"),
                    immutable: true,
                },
                ComponentSpec {
                    id: String::from("app"),
                    immutable: false,
                },
            ],
            files: vec![
                ManifestFile {
                    path: String::from("runtime/core.dll"),
                    sha256: sha256_hex(&immutable_bytes),
                    size: immutable_bytes.len() as u64,
                    executable: false,
                    component: String::from("runtime"),
                    archive_url: format!("{base}/runtime-core.dll"),
                    archive_sha256: sha256_hex(&immutable_bytes),
                    archive_size: immutable_bytes.len() as u64,
                    compression: String::from("none"),
                },
                ManifestFile {
                    path: String::from("app.exe"),
                    sha256: sha256_hex(&new_exe),
                    size: new_exe.len() as u64,
                    executable: true,
                    component: String::from("app"),
                    archive_url: format!("{base}/app.exe.pjlz"),
                    archive_sha256: sha256_hex(&exe_lz),
                    archive_size: exe_lz.len() as u64,
                    compression: String::from("lz"),
                },
                ManifestFile {
                    path: String::from("config.bin"),
                    sha256: sha256_hex(&new_cfg),
                    size: new_cfg.len() as u64,
                    executable: false,
                    component: String::from("app"),
                    archive_url: format!("{base}/config.bin.pjlz"),
                    archive_sha256: sha256_hex(&cfg_lz),
                    archive_size: cfg_lz.len() as u64,
                    compression: String::from("lz"),
                },
            ],
            deltas: vec![
                DeltaPatch {
                    target_path: String::from("app.exe"),
                    from_version: String::from("1.0.0"),
                    from_sha256: sha256_hex(&old_exe),
                    target_sha256: sha256_hex(&new_exe),
                    algorithm: String::from(DELTA_ALGORITHM_V1),
                    patch_url: format!("{base}/app.exe.pjdelta"),
                    patch_sha256: sha256_hex(&patch_bytes),
                    patch_size: patch_bytes.len() as u64,
                },
                DeltaPatch {
                    target_path: String::from("config.bin"),
                    from_version: String::from("1.0.0"),
                    from_sha256: sha256_hex(&old_cfg),
                    target_sha256: sha256_hex(&new_cfg),
                    algorithm: String::from(DELTA_ALGORITHM_V1),
                    patch_url: format!("{base}/config.bin.pjdelta"),
                    patch_sha256: sha256_hex(b"expected-good-patch"),
                    patch_size: 16,
                },
            ],
            removed_files: Vec::new(),
            signature_ed25519_hex: None,
        };

        let fetcher = MemoryFetcher::new()
            .insert(
                format!("{base}/update-manifest-linux-x64.json"),
                manifest.to_json_pretty().into_bytes(),
            )
            .insert(format!("{base}/app.exe.pjdelta"), patch_bytes)
            .insert(
                format!("{base}/config.bin.pjdelta"),
                b"corrupted-patch".to_vec(),
            )
            .insert(format!("{base}/config.bin.pjlz"), cfg_lz);

        let req = IncrementalUpdateRequest {
            target_platform: String::from("linux-x64"),
            asset_base_url: String::from(base),
            manifest_url_override: None,
            current_version: String::from("1.0.0"),
            app_dir: app_dir.clone(),
            updates_dir: updates_dir.clone(),
            updater_binary: updater_bin,
            relaunch_exe: app_dir.join("app.exe"),
            signature_verifier: None,
            full_package_fallback: None,
        };

        let coordinator = UpdateCoordinator::default();
        let report = coordinator
            .stage_incremental_update(&fetcher, &req, None)
            .unwrap();

        assert_eq!(report.skipped_count, 1);
        assert_eq!(report.delta_applied_paths, vec!["app.exe"]);
        assert_eq!(report.fallback_single_file_paths, vec!["config.bin"]);
        assert!(report.delta.is_incremental);
        assert!(report.delta.saved_bytes > 0);
        // 绝不原地覆盖运行中的 app.exe
        assert_eq!(fs::read(app_dir.join("app.exe")).unwrap(), old_exe);
        // 隔离暂存中已还原最新字节
        assert_eq!(
            fs::read(report.staging_dir.join("files/app.exe")).unwrap(),
            new_exe
        );
        // 状态转入 ReadyToRestart 且尚未拉起任何外部更新器
        assert!(matches!(
            coordinator.phase(),
            CoordinatorPhase::ReadyToRestart { .. }
        ));
        assert!(PendingUpdateHandoff::file_path(&updates_dir).is_file());

        // 显式 commit_and_restart 才拉起外部更新器
        let launch_count = Arc::new(AtomicU64::new(0));
        let launcher = CountingLauncher {
            count: Arc::clone(&launch_count),
        };
        assert_eq!(launch_count.load(Ordering::SeqCst), 0);
        let _plan = coordinator
            .commit_and_restart(&updates_dir, &launcher)
            .unwrap();
        assert_eq!(launch_count.load(Ordering::SeqCst), 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn full_package_fallback_excludes_portable_marker() {
        let root = unique_dir("full-fallback");
        let app_dir = root.join("app");
        let updates_dir = root.join("updates");
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&updates_dir).unwrap();

        let updater_bin = root.join("pengj-updater");
        fs::write(&updater_bin, b"updater").unwrap();

        let pkg_bytes = b"mock-archive-content".to_vec();
        let pkg_url = "https://releases.example.org/v2.0.0/app-full.tar.gz";

        let fetcher = MemoryFetcher::new().insert(pkg_url, pkg_bytes.clone());
        let extractor = MemoryArchiveExtractor::new()
            .with_file("app.bin", b"new-binary".to_vec())
            .with_file(PORTABLE_MARKER_FILE_NAME, b"marker".to_vec());

        let req = IncrementalUpdateRequest {
            target_platform: String::from("linux-x64"),
            asset_base_url: String::from("https://releases.example.org/v2.0.0"),
            manifest_url_override: None,
            current_version: String::from("1.0.0"),
            app_dir: app_dir.clone(),
            updates_dir: updates_dir.clone(),
            updater_binary: updater_bin,
            relaunch_exe: app_dir.join("app.bin"),
            signature_verifier: None,
            full_package_fallback: Some(FullPackageFallback {
                target_version: String::from("2.0.0"),
                url: String::from(pkg_url),
                expected_sha256: sha256_hex(&pkg_bytes),
                size: pkg_bytes.len() as u64,
            }),
        };

        let coordinator = UpdateCoordinator::default();
        let report = coordinator
            .stage_incremental_update_with_extractor(&fetcher, &extractor, &req, None)
            .unwrap();

        assert!(!report.delta.is_incremental);
        assert_eq!(report.full_file_downloaded_paths, vec!["app.bin"]);
        assert!(
            !report
                .staging_dir
                .join("extracted")
                .join(PORTABLE_MARKER_FILE_NAME)
                .exists()
        );

        let _ = fs::remove_dir_all(&root);
    }
}
