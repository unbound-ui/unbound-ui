//! `staging_hygiene` 独立集成测试分片：覆盖 OS 级非阻塞独占文件锁、伴生渠道元数据原子读写、
//! 同源 5 步快速完整性校验全部正常/失效分支与持锁定点孤儿版本目录清理。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;

use unbound_settings::UpdateChannel;
use unbound_updater_core::sha256_hex;
use unbound_updater_ui::{
    DEFAULT_HANDOFF_TTL_SECS, DEFAULT_UPDATER_LOG_FILE_NAME, HANDOFF_SCHEMA_VERSION,
    PendingUpdateHandoff, STAGED_MANIFEST_FILE_NAME, STAGED_META_SCHEMA_VERSION,
    StagedInvalidReason, StagedMeta, StagedReplacementEntry, StagedTransactionManifest,
    StagedValidationOutcome, UPDATER_LOCK_FILE_NAME, UpdaterLockError, UpdaterProcessLock,
    cleanup_invalid_staged_update, cleanup_orphan_version_dirs, validate_and_cleanup_staged_update,
    validate_staged_update, version_downloads_dir, version_staging_dir,
};

static HYGIENE_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

const FIXED_NOW_SECS: u64 = 1_750_000_000;

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(label: &str) -> Self {
        let seq = HYGIENE_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "unbound-updater-hygiene-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct StagedFixture {
    updates_dir: PathBuf,
    staging_dir: PathBuf,
    downloads_dir: PathBuf,
    updater_binary: PathBuf,
    app_bin_staged: PathBuf,
    asset_staged: PathBuf,
    handoff: PendingUpdateHandoff,
}

fn create_valid_staged_fixture(
    root: &Path,
    target_version: &str,
    channel: &UpdateChannel,
    created_at_unix_secs: u64,
    relative_staged_paths: bool,
) -> StagedFixture {
    let updates_dir = root.join("updates");
    let target_dir = root.join("app");
    let staging_dir = version_staging_dir(&updates_dir, target_version);
    let downloads_dir = version_downloads_dir(&updates_dir, target_version);

    fs::create_dir_all(staging_dir.join("files/assets")).expect("create staging files dir");
    fs::create_dir_all(&downloads_dir).expect("create downloads dir");
    fs::create_dir_all(&target_dir).expect("create target dir");

    let app_bin_bytes = b"unbound-app-binary-v1.2.0";
    let asset_bytes = b"icon-pack-payload-0123456789";

    let app_bin_staged = staging_dir.join("files/app.bin");
    let asset_staged = staging_dir.join("files/assets/icon.dat");
    fs::write(&app_bin_staged, app_bin_bytes).expect("write staged app.bin");
    fs::write(&asset_staged, asset_bytes).expect("write staged icon.dat");
    fs::write(downloads_dir.join("app.bin.part"), b"cached-download").expect("write download file");

    let updater_binary = target_dir.join("unbound-updater-bin");
    fs::write(&updater_binary, b"fake-external-updater").expect("write updater binary");

    let staged_manifest_path = staging_dir.join(STAGED_MANIFEST_FILE_NAME);
    let manifest = StagedTransactionManifest {
        schema_version: HANDOFF_SCHEMA_VERSION,
        target_version: target_version.to_owned(),
        entries: vec![
            StagedReplacementEntry {
                relative_path: String::from("app.bin"),
                staged_path: if relative_staged_paths {
                    PathBuf::from("files/app.bin")
                } else {
                    app_bin_staged.clone()
                },
                sha256: sha256_hex(app_bin_bytes),
                executable: true,
            },
            StagedReplacementEntry {
                relative_path: String::from("assets/icon.dat"),
                staged_path: if relative_staged_paths {
                    PathBuf::from("files/assets/icon.dat")
                } else {
                    asset_staged.clone()
                },
                sha256: sha256_hex(asset_bytes),
                executable: false,
            },
        ],
        removed_files: Vec::new(),
    };
    manifest
        .write_to_path(&staged_manifest_path)
        .expect("write staged manifest.json");

    let handoff = PendingUpdateHandoff {
        schema_version: HANDOFF_SCHEMA_VERSION,
        target_version: target_version.to_owned(),
        staging_dir: staging_dir.clone(),
        staged_manifest_path,
        target_dir: target_dir.clone(),
        relaunch_exe: target_dir.join("app.bin"),
        updater_binary: updater_binary.clone(),
        log_file: updates_dir.join(DEFAULT_UPDATER_LOG_FILE_NAME),
        created_at_unix_secs,
        expires_at_unix_secs: created_at_unix_secs + DEFAULT_HANDOFF_TTL_SECS,
        requires_elevation: false,
    };
    handoff
        .persist_atomic(&updates_dir)
        .expect("persist pending-update.json");

    StagedMeta::write_from_handoff(&updates_dir, channel, &handoff)
        .expect("persist staged-meta.json");

    StagedFixture {
        updates_dir,
        staging_dir,
        downloads_dir,
        updater_binary,
        app_bin_staged,
        asset_staged,
        handoff,
    }
}

// ============================================================================
// 1. OS 级非阻塞独占文件锁测试
// ============================================================================

#[test]
fn process_lock_blocks_second_handle_nonblocking_and_releases_on_drop() {
    let dir = TestDir::new("lock-contention");
    let updates_dir = dir.path().join("updates");

    let first_lock =
        UpdaterProcessLock::try_acquire(&updates_dir).expect("first lock acquisition must succeed");
    assert_eq!(first_lock.path(), updates_dir.join(UPDATER_LOCK_FILE_NAME));
    assert!(first_lock.path().is_file());

    // 同一目录下第二句柄尝试拿锁，应立即返回 LockedByOtherInstance 而不阻塞
    let contention = UpdaterProcessLock::try_acquire(&updates_dir)
        .expect_err("second lock handle must fail immediately with contention");
    assert!(contention.is_locked_by_other_instance());
    assert!(matches!(
        contention,
        UpdaterLockError::LockedByOtherInstance { .. }
    ));

    // 释放第一把锁后，应立即可以重新获取
    drop(first_lock);
    let reacquired = UpdaterProcessLock::try_acquire(&updates_dir)
        .expect("lock must be acquirable immediately after drop");
    drop(reacquired);
}

#[test]
fn process_lock_contention_across_threads_is_immediate_and_deterministic() {
    let dir = TestDir::new("lock-threads");
    let updates_dir = dir.path().join("updates");

    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let worker_dir = updates_dir.clone();

    let holder = thread::spawn(move || {
        let guard = UpdaterProcessLock::try_acquire(&worker_dir).expect("worker acquires lock");
        locked_tx.send(()).expect("signal locked");
        release_rx.recv().expect("wait for release signal");
        drop(guard);
    });

    locked_rx.recv().expect("wait for worker lock");
    let err = UpdaterProcessLock::try_acquire(&updates_dir)
        .expect_err("main thread must observe lock held by worker");
    assert!(err.is_locked_by_other_instance());

    release_tx.send(()).expect("signal worker release");
    holder.join().expect("join worker");

    let after = UpdaterProcessLock::try_acquire(&updates_dir)
        .expect("main thread acquires lock after worker releases");
    drop(after);
}

#[test]
fn process_lock_distinguishes_io_error_from_lock_contention() {
    let dir = TestDir::new("lock-io-error");
    // 将 updates_dir 设为普通文件，触发 create_dir_all / open I/O 错误
    let blocking_file = dir.path().join("updates-as-file");
    fs::write(&blocking_file, b"not-a-dir").expect("write blocking file");

    let err = UpdaterProcessLock::try_acquire(&blocking_file)
        .expect_err("acquiring lock under a regular file must fail with Io error");
    assert!(!err.is_locked_by_other_instance());
    assert!(matches!(err, UpdaterLockError::Io(_)));
}

// ============================================================================
// 2. 伴生渠道元数据（staged-meta.json）原子读写与 fail-closed 测试
// ============================================================================

#[test]
fn staged_meta_atomic_roundtrip_and_strict_parsing() {
    let dir = TestDir::new("meta-roundtrip");
    let updates_dir = dir.path().join("updates");
    fs::create_dir_all(&updates_dir).expect("create updates dir");

    let mut sizes = BTreeMap::new();
    sizes.insert(String::from("app.bin"), 4096);
    sizes.insert(String::from("assets/sub \"quoted\"/file\\1.dat"), 128);

    let meta = StagedMeta::new(
        &UpdateChannel::Custom(String::from("canary")),
        "2.1.0-rc.1",
        sizes,
    );
    let saved_path = meta
        .persist_atomic(&updates_dir)
        .expect("persist staged-meta.json atomically");
    assert!(saved_path.is_file());

    let loaded = StagedMeta::load_strict(&updates_dir).expect("load staged-meta.json");
    assert_eq!(loaded, meta);
    assert_eq!(loaded.schema_version, STAGED_META_SCHEMA_VERSION);

    // 损坏 JSON、不支持 schema_version、未知字段与尾部垃圾均 fail-closed
    assert!(StagedMeta::from_json_str("{}").is_err());
    assert!(
        StagedMeta::from_json_str(
            r#"{"schema_version": 99, "channel": "stable", "target_version": "1.2.0", "file_sizes": {}}"#
        )
        .is_err()
    );
    assert!(
        StagedMeta::from_json_str(
            r#"{"schema_version": 1, "channel": "", "target_version": "1.2.0", "file_sizes": {}}"#
        )
        .is_err()
    );
    assert!(
        StagedMeta::from_json_str(
            r#"{"schema_version": 1, "channel": "stable", "target_version": "1.2.0", "file_sizes": {}, "extra": 1}"#
        )
        .is_err()
    );
    assert!(
        StagedMeta::from_json_str(
            r#"{"schema_version": 1, "channel": "stable", "target_version": "1.2.0", "file_sizes": {}} trailing"#
        )
        .is_err()
    );
}

// ============================================================================
// 3. 同源 5 步快速完整性校验器与自动清理测试
// ============================================================================

#[test]
fn validator_returns_none_pending_when_handoff_absent() {
    let dir = TestDir::new("none-pending");
    let updates_dir = dir.path().join("updates");
    fs::create_dir_all(&updates_dir).expect("create updates dir");

    let (outcome, cleanup) = validate_and_cleanup_staged_update(
        &updates_dir,
        "1.0.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
    );
    assert_eq!(outcome, StagedValidationOutcome::NonePending);
    assert!(cleanup.is_none());
}

#[test]
fn validator_accepts_valid_staged_update_with_absolute_and_relative_paths() {
    for relative in [false, true] {
        let dir = TestDir::new(if relative { "valid-rel" } else { "valid-abs" });
        let fixture = create_valid_staged_fixture(
            dir.path(),
            "1.2.0",
            &UpdateChannel::Stable,
            FIXED_NOW_SECS - 60,
            relative,
        );

        let (outcome, cleanup) = validate_and_cleanup_staged_update(
            &fixture.updates_dir,
            "1.1.0",
            &UpdateChannel::Stable,
            FIXED_NOW_SECS,
        );
        assert!(cleanup.is_none());
        match outcome {
            StagedValidationOutcome::Valid(validated) => {
                assert_eq!(validated.handoff.target_version, "1.2.0");
                assert_eq!(validated.meta.channel, "stable");
                assert_eq!(validated.verified_file_count, 2);
            }
            other => panic!("expected Valid outcome, got {other:?}"),
        }
    }
}

#[test]
fn validator_rejects_expired_handoff_beyond_seven_day_ttl_and_cleans_up() {
    let dir = TestDir::new("expired-ttl");
    let created_at = FIXED_NOW_SECS;
    let fixture = create_valid_staged_fixture(
        dir.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        created_at,
        false,
    );

    let after_ttl = created_at + DEFAULT_HANDOFF_TTL_SECS + 1;
    let (outcome, cleanup) = validate_and_cleanup_staged_update(
        &fixture.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        after_ttl,
    );
    assert!(matches!(
        outcome,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::ExpiredHandoff { .. },
            ..
        }
    ));
    let report = cleanup.expect("expired handoff must trigger cleanup");
    assert!(report.removed_pending_handoff);
    assert!(report.removed_staged_meta);
    assert!(report.removed_staging_dir);
    assert!(!PendingUpdateHandoff::file_path(&fixture.updates_dir).exists());
    assert!(!StagedMeta::file_path(&fixture.updates_dir).exists());
    assert!(!fixture.staging_dir.exists());
}

#[test]
fn validator_marks_equal_or_older_version_already_applied_and_cleans_staging_and_downloads() {
    for (current, staged) in [("1.2.0", "1.2.0"), ("1.3.0", "1.2.0")] {
        let dir = TestDir::new("already-applied");
        let fixture = create_valid_staged_fixture(
            dir.path(),
            staged,
            &UpdateChannel::Stable,
            FIXED_NOW_SECS,
            false,
        );

        let (outcome, cleanup) = validate_and_cleanup_staged_update(
            &fixture.updates_dir,
            current,
            &UpdateChannel::Stable,
            FIXED_NOW_SECS + 10,
        );
        assert!(matches!(
            outcome,
            StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::AlreadyApplied { .. },
                ..
            }
        ));
        let report = cleanup.expect("already applied update must trigger cleanup");
        assert!(report.removed_pending_handoff);
        assert!(report.removed_staged_meta);
        assert!(report.removed_staging_dir);
        assert!(report.removed_downloads_dir);
        assert!(!fixture.staging_dir.exists());
        assert!(!fixture.downloads_dir.exists());
    }
}

#[test]
fn validator_fails_closed_on_missing_or_mismatched_channel_metadata() {
    // 场景 A：缺失 staged-meta.json
    let dir_missing = TestDir::new("missing-meta");
    let fixture_missing = create_valid_staged_fixture(
        dir_missing.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    fs::remove_file(StagedMeta::file_path(&fixture_missing.updates_dir))
        .expect("remove staged-meta.json");

    let (outcome_missing, cleanup_missing) = validate_and_cleanup_staged_update(
        &fixture_missing.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_missing,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingOrInvalidMeta(_),
            ..
        }
    ));
    assert!(cleanup_missing.expect("cleanup report").removed_staging_dir);
    assert!(!PendingUpdateHandoff::file_path(&fixture_missing.updates_dir).exists());

    // 场景 B：渠道不匹配（暂存为 Stable，当前期望 Preview）
    let dir_channel = TestDir::new("channel-mismatch");
    let fixture_channel = create_valid_staged_fixture(
        dir_channel.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    let (outcome_channel, cleanup_channel) = validate_and_cleanup_staged_update(
        &fixture_channel.updates_dir,
        "1.1.0",
        &UpdateChannel::Preview,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_channel,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::ChannelMismatch {
                ref expected_channel,
                ref actual_channel,
            },
            ..
        } if expected_channel == "preview" && actual_channel == "stable"
    ));
    assert!(cleanup_channel.expect("cleanup report").removed_staged_meta);
    assert!(!fixture_channel.staging_dir.exists());

    // 场景 C：staged-meta.json 版本与 pending-update.json 不一致
    let dir_ver = TestDir::new("meta-version-mismatch");
    let fixture_ver = create_valid_staged_fixture(
        dir_ver.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    let wrong_meta = StagedMeta::new(&UpdateChannel::Stable, "1.9.0", BTreeMap::new());
    wrong_meta
        .persist_atomic(&fixture_ver.updates_dir)
        .expect("overwrite wrong meta version");
    let outcome_ver = validate_staged_update(
        &fixture_ver.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_ver,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MetaVersionMismatch { .. },
            ..
        }
    ));
}

#[test]
fn validator_rejects_missing_core_paths() {
    // 缺失 staging_dir
    let dir_staging = TestDir::new("missing-staging-dir");
    let fixture_staging = create_valid_staged_fixture(
        dir_staging.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    fs::remove_dir_all(&fixture_staging.staging_dir).expect("remove staging dir");
    let outcome_staging = validate_staged_update(
        &fixture_staging.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_staging,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingCorePath {
                role: "staging_dir",
                ..
            },
            ..
        }
    ));

    // 缺失 manifest.json
    let dir_manifest = TestDir::new("missing-manifest");
    let fixture_manifest = create_valid_staged_fixture(
        dir_manifest.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    fs::remove_file(&fixture_manifest.handoff.staged_manifest_path).expect("remove manifest.json");
    let outcome_manifest = validate_staged_update(
        &fixture_manifest.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_manifest,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingCorePath {
                role: "staged_manifest_path",
                ..
            },
            ..
        }
    ));

    // 缺失 updater_binary
    let dir_bin = TestDir::new("missing-updater-bin");
    let fixture_bin = create_valid_staged_fixture(
        dir_bin.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    fs::remove_file(&fixture_bin.updater_binary).expect("remove updater binary");
    let outcome_bin = validate_staged_update(
        &fixture_bin.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_bin,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingCorePath {
                role: "updater_binary",
                ..
            },
            ..
        }
    ));
}

#[test]
fn validator_detects_deleted_or_truncated_staged_files_and_cleans_up() {
    // 场景 A：manifest 声明的目标文件被删除
    let dir_del = TestDir::new("deleted-staged-file");
    let fixture_del = create_valid_staged_fixture(
        dir_del.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    fs::remove_file(&fixture_del.asset_staged).expect("delete staged asset file");

    let (outcome_del, cleanup_del) = validate_and_cleanup_staged_update(
        &fixture_del.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_del,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingStagedFile { ref relative_path, .. },
            ..
        } if relative_path == "assets/icon.dat"
    ));
    let report_del = cleanup_del.expect("cleanup after deleted staged file");
    assert!(report_del.removed_pending_handoff);
    assert!(report_del.removed_staged_meta);
    assert!(report_del.removed_staging_dir);
    assert!(!fixture_del.staging_dir.exists());

    // 场景 B：manifest 声明的目标文件被字节截断
    let dir_trunc = TestDir::new("truncated-staged-file");
    let fixture_trunc = create_valid_staged_fixture(
        dir_trunc.path(),
        "1.2.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS,
        false,
    );
    fs::write(&fixture_trunc.app_bin_staged, b"cut").expect("truncate app.bin");

    let (outcome_trunc, cleanup_trunc) = validate_and_cleanup_staged_update(
        &fixture_trunc.updates_dir,
        "1.1.0",
        &UpdateChannel::Stable,
        FIXED_NOW_SECS + 10,
    );
    assert!(matches!(
        outcome_trunc,
        StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::StagedFileSizeMismatch {
                ref relative_path,
                expected_bytes: 25,
                actual_bytes: 3,
            },
            ..
        } if relative_path == "app.bin"
    ));
    let report_trunc = cleanup_trunc.expect("cleanup after truncated staged file");
    assert!(report_trunc.removed_pending_handoff);
    assert!(report_trunc.removed_staged_meta);
    assert!(report_trunc.removed_staging_dir);
    assert!(!fixture_trunc.staging_dir.exists());
}

#[test]
fn cleanup_invalid_staged_update_never_deletes_directories_outside_staging_root() {
    let dir = TestDir::new("cleanup-path-guard");
    let updates_dir = dir.path().join("updates");
    let external_dir = dir.path().join("important-user-data");
    fs::create_dir_all(&updates_dir).expect("create updates dir");
    fs::create_dir_all(&external_dir).expect("create external dir");
    let sentinel = external_dir.join("keep.txt");
    fs::write(&sentinel, b"do-not-delete").expect("write sentinel");

    let tampered_handoff = PendingUpdateHandoff {
        schema_version: HANDOFF_SCHEMA_VERSION,
        target_version: String::from("1.2.0"),
        staging_dir: external_dir.clone(),
        staged_manifest_path: external_dir.join(STAGED_MANIFEST_FILE_NAME),
        target_dir: dir.path().join("app"),
        relaunch_exe: dir.path().join("app/app.bin"),
        updater_binary: dir.path().join("app/updater"),
        log_file: updates_dir.join(DEFAULT_UPDATER_LOG_FILE_NAME),
        created_at_unix_secs: FIXED_NOW_SECS,
        expires_at_unix_secs: FIXED_NOW_SECS + DEFAULT_HANDOFF_TTL_SECS,
        requires_elevation: false,
    };
    tampered_handoff
        .persist_atomic(&updates_dir)
        .expect("persist tampered handoff");

    let report = cleanup_invalid_staged_update(&updates_dir, Some(&tampered_handoff), false);
    assert!(report.removed_pending_handoff);
    assert!(!report.removed_staging_dir);
    assert!(sentinel.is_file());
}

// ============================================================================
// 4. 持锁定点孤儿版本目录清理测试
// ============================================================================

#[test]
fn orphan_cleanup_under_lock_preserves_keep_version_and_removes_stale_versions() {
    let dir = TestDir::new("orphan-cleanup");
    let updates_dir = dir.path().join("updates");

    for ver in ["1.0.0", "1.1.0", "1.2.0"] {
        let s = version_staging_dir(&updates_dir, ver);
        let d = version_downloads_dir(&updates_dir, ver);
        fs::create_dir_all(&s).expect("create staging version dir");
        fs::create_dir_all(&d).expect("create downloads version dir");
        fs::write(s.join("payload.bin"), ver.as_bytes()).expect("write staging file");
        fs::write(d.join("archive.part"), ver.as_bytes()).expect("write download file");
    }

    let lock = UpdaterProcessLock::try_acquire(&updates_dir).expect("acquire updater lock");
    let report = cleanup_orphan_version_dirs(&lock, &updates_dir, Some("1.2.0"));
    assert_eq!(report.removed_staging_entries, 2);
    assert_eq!(report.removed_download_entries, 2);
    assert_eq!(report.total_removed(), 4);
    assert_eq!(report.kept_entries, 2);
    assert_eq!(report.failed_entries, 0);

    // 当前有效版本 1.2.0 必须完好无损，旧版本 1.0.0 与 1.1.0 已被清理
    assert!(version_staging_dir(&updates_dir, "1.2.0").is_dir());
    assert!(version_downloads_dir(&updates_dir, "1.2.0").is_dir());
    assert!(!version_staging_dir(&updates_dir, "1.0.0").exists());
    assert!(!version_staging_dir(&updates_dir, "1.1.0").exists());
    assert!(!version_downloads_dir(&updates_dir, "1.0.0").exists());
    assert!(!version_downloads_dir(&updates_dir, "1.1.0").exists());

    // keep_version = None 时应清理剩余全部版本目录
    let report_all = cleanup_orphan_version_dirs(&lock, &updates_dir, None);
    assert_eq!(report_all.removed_staging_entries, 1);
    assert_eq!(report_all.removed_download_entries, 1);
    assert_eq!(report_all.kept_entries, 0);
    assert!(!version_staging_dir(&updates_dir, "1.2.0").exists());
    assert!(!version_downloads_dir(&updates_dir, "1.2.0").exists());

    drop(lock);
}
