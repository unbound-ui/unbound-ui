//! 虚拟文件 CVE-2019-0887 安全矩阵、原子落盘与 Windows 真实 STA COM `IDataObject` 集成测试。

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use unbound_platform::{
    BoundedVirtualFileItem, DEFAULT_STREAM_CHUNK_BYTES, FD_ATTRIBUTES, FD_FILESIZE, FD_UNICODE,
    FD_WRITESTIME, FILE_ATTRIBUTE_DIRECTORY_FLAG, FILE_ATTRIBUTE_READONLY_FLAG,
    VirtualFileDescriptor, VirtualFileError, VirtualFileTransferStatus, ensure_contained_directory,
    filetime_to_system_time, parse_file_group_descriptor_a, parse_file_group_descriptor_w,
    part_path_for, resolve_contained_target_path, sanitize_virtual_relative_path,
    system_time_to_filetime, truncate_hglobal_bytes, write_bounded_virtual_files,
    write_stream_atomic_part,
};

/// 构造测试专用唯一临时目录，并在离开作用域时清理（自动解除只读位）。
struct TestTempDir {
    path: PathBuf,
}

impl TestTempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("unbound-vf-test-{tag}-{pid}-{id}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

fn clear_readonly_recursive(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !meta.file_type().is_symlink() {
            let mut perms = meta.permissions();
            if perms.readonly() {
                #[expect(
                    clippy::permissions_set_readonly_false,
                    reason = "test tempdir cleanup"
                )]
                perms.set_readonly(false);
                let _ = fs::set_permissions(path, perms);
            }
            if meta.is_dir()
                && let Ok(entries) = fs::read_dir(path)
            {
                for entry in entries.flatten() {
                    clear_readonly_recursive(&entry.path());
                }
            }
        }
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        clear_readonly_recursive(&self.path);
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 构造标准 Win32 `FILEGROUPDESCRIPTORW` 二进制载荷。
type FgdWEntry<'a> = (&'a str, u32, u32, Option<u64>, Option<SystemTime>);

fn encode_fgd_w(entries: &[FgdWEntry<'_>]) -> Vec<u8> {
    const ENTRY_LEN: usize = 592;
    let mut out = Vec::with_capacity(4 + entries.len() * ENTRY_LEN);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for &(name, flags, attrs, size, mtime) in entries {
        let mut rec = [0u8; ENTRY_LEN];
        rec[0..4].copy_from_slice(&flags.to_le_bytes());
        rec[36..40].copy_from_slice(&attrs.to_le_bytes());
        if let Some(t) = mtime
            && let Some((low, high)) = system_time_to_filetime(t)
        {
            rec[56..60].copy_from_slice(&low.to_le_bytes());
            rec[60..64].copy_from_slice(&high.to_le_bytes());
        }
        if let Some(sz) = size {
            let high = (sz >> 32) as u32;
            let low = (sz & 0xFFFF_FFFF) as u32;
            rec[64..68].copy_from_slice(&high.to_le_bytes());
            rec[68..72].copy_from_slice(&low.to_le_bytes());
        }
        let wide: Vec<u16> = name.encode_utf16().collect();
        for (i, unit) in wide.iter().take(259).enumerate() {
            let off = 72 + i * 2;
            rec[off..off + 2].copy_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&rec);
    }
    out
}

/// 构造标准 Win32 `FILEGROUPDESCRIPTORA` 二进制载荷。
fn encode_fgd_a(entries: &[(&str, u32, u32, Option<u64>)]) -> Vec<u8> {
    const ENTRY_LEN: usize = 332;
    let mut out = Vec::with_capacity(4 + entries.len() * ENTRY_LEN);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for &(name, flags, attrs, size) in entries {
        let mut rec = [0u8; ENTRY_LEN];
        rec[0..4].copy_from_slice(&flags.to_le_bytes());
        rec[36..40].copy_from_slice(&attrs.to_le_bytes());
        if let Some(sz) = size {
            let high = (sz >> 32) as u32;
            let low = (sz & 0xFFFF_FFFF) as u32;
            rec[64..68].copy_from_slice(&high.to_le_bytes());
            rec[68..72].copy_from_slice(&low.to_le_bytes());
        }
        let raw = name.as_bytes();
        let copy_len = raw.len().min(259);
        rec[72..72 + copy_len].copy_from_slice(&raw[..copy_len]);
        out.extend_from_slice(&rec);
    }
    out
}

#[test]
fn cve_2019_0887_sanitize_virtual_relative_path_exhaustive_attack_matrix() {
    // 1. 空路径。
    assert_eq!(
        sanitize_virtual_relative_path(""),
        Err(VirtualFileError::EmptyPath)
    );

    // 2. 绝对路径 / 根路径（含 NT 对象管理器前缀）。
    for raw in [
        "/etc/passwd",
        r"\Windows\System32\cmd.exe",
        r"\??\C:\evil.dll",
        "/",
    ] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::AbsoluteOrRootedPath(_))
            ),
            "expected AbsoluteOrRootedPath for {raw:?}"
        );
    }

    // 3. 盘符前缀（绝对或盘符相对路径）。
    for raw in ["C:", r"C:\evil.txt", "c:relative.txt", "Z:/subdir/a.bin"] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::DrivePrefixNotAllowed(_))
            ),
            "expected DrivePrefixNotAllowed for {raw:?}"
        );
    }

    // 4. UNC 与 Win32 设备命名空间前缀。
    for raw in [
        r"\\server\share\payload.exe",
        "//server/share/payload.exe",
        r"\\?\C:\Windows\win.ini",
        r"\\?\UNC\srv\vol\a.txt",
        r"\\.\PhysicalDrive0",
    ] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::UncOrDevicePath(_))
            ),
            "expected UncOrDevicePath for {raw:?}"
        );
    }

    // 5. `.` / `..` 穿越与混合分隔符。
    for raw in [
        ".",
        "..",
        "../escape.txt",
        r"..\escape.txt",
        r"safe\..\..\escape.txt",
        "safe/nested/../../../escape.txt",
        r"safe/.\inner.txt",
        "dir/..",
    ] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::PathTraversalSegment(_))
            ),
            "expected PathTraversalSegment for {raw:?}"
        );
    }

    // 6. 空路径段（连续分隔符或尾随分隔符）。
    for raw in ["a//b.txt", r"a\\b.txt", "a/", r"a\"] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::EmptyPathSegment(_))
            ),
            "expected EmptyPathSegment for {raw:?}"
        );
    }

    // 7. NTFS Alternate Data Stream 冒号注入。
    for raw in [
        "readme.txt:Zone.Identifier",
        "dir/file.txt:$DATA",
        "sub/a:b",
    ] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::AlternateDataStream(_))
            ),
            "expected AlternateDataStream for {raw:?}"
        );
    }

    // 8. 控制字符（< 0x20，含 NUL/TAB/LF/CR/0x1F）。
    for raw in [
        "a\0b.txt",
        "a\x01b.txt",
        "dir/file\tname.txt",
        "dir/file\nname.txt",
        "dir/file\rname.txt",
        "dir/\x1f.txt",
    ] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::ControlCharacter(_))
            ),
            "expected ControlCharacter for {raw:?}"
        );
    }

    // 9. Win32 非法文件名字符。
    for ch in ['<', '>', '"', '|', '?', '*'] {
        let raw = format!("folder/bad{ch}name.txt");
        assert_eq!(
            sanitize_virtual_relative_path(&raw),
            Err(VirtualFileError::InvalidCharacter {
                path: raw.clone(),
                ch,
            }),
            "expected InvalidCharacter for {raw:?}"
        );
    }

    // 10. Win32 保留设备名全覆盖（含大小写、扩展名、嵌套路径及上标数字变体）。
    let mut reserved = vec![
        "CON".to_string(),
        "PRN".to_string(),
        "AUX".to_string(),
        "NUL".to_string(),
        "con.txt".to_string(),
        "Prn.tar.gz".to_string(),
        "sub/AUX.dat".to_string(),
        "sub/nul.log".to_string(),
        "COM\u{00B9}".to_string(),
        "LPT\u{00B2}.txt".to_string(),
        "COM\u{00B3}.bin".to_string(),
    ];
    for n in 1..=9 {
        reserved.push(format!("COM{n}"));
        reserved.push(format!("com{n}.txt"));
        reserved.push(format!("sub/LPT{n}"));
        reserved.push(format!("sub/lpt{n}.log"));
    }
    for raw in &reserved {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::ReservedDeviceName(_))
            ),
            "expected ReservedDeviceName for {raw:?}"
        );
    }

    // 11. 尾随点或空格。
    for raw in ["file.", "file..", "file ", "dir /file.txt", "dir./file.txt"] {
        assert!(
            matches!(
                sanitize_virtual_relative_path(raw),
                Err(VirtualFileError::TrailingDotOrSpace(_))
            ),
            "expected TrailingDotOrSpace for {raw:?}"
        );
    }

    // 12. 合法相对路径与非保留形似名必须放行并标准化组件。
    assert_eq!(
        sanitize_virtual_relative_path(r"archive\nested/report_2026.pdf").unwrap(),
        PathBuf::from("archive")
            .join("nested")
            .join("report_2026.pdf")
    );
    for allowed in [
        "CONSOLE.txt",
        "COM0",
        "COM10",
        "LPT0",
        "NULLIFY.bin",
        ".hidden",
    ] {
        assert!(
            sanitize_virtual_relative_path(allowed).is_ok(),
            "legitimate name {allowed:?} must be accepted"
        );
    }
}

#[test]
fn target_containment_blocks_parent_traversal_and_symlink_escape() {
    let dest = TestTempDir::new("contain-dest");
    let outside = TestTempDir::new("contain-outside");

    // 含 `..` 的未净化相对路径必须被直接拦截。
    assert!(matches!(
        resolve_contained_target_path(dest.path(), Path::new("../escape.txt")),
        Err(VirtualFileError::PathTraversalSegment(_))
    ));
    assert!(matches!(
        ensure_contained_directory(dest.path(), Path::new("sub/../../escape")),
        Err(VirtualFileError::PathTraversalSegment(_))
    ));

    // 正常嵌套路径必须解析到 dest_dir 内部。
    let safe = resolve_contained_target_path(dest.path(), Path::new("nested/dir/ok.txt")).unwrap();
    let canon_dest = fs::canonicalize(dest.path()).unwrap();
    assert!(safe.starts_with(&canon_dest));

    // 若当前平台允许创建目录符号链接，则验证中间 symlink 逃逸被强制拒绝。
    let link_path = dest.path().join("escape_link");
    #[cfg(unix)]
    let link_created = std::os::unix::fs::symlink(outside.path(), &link_path).is_ok();
    #[cfg(windows)]
    let link_created = std::os::windows::fs::symlink_dir(outside.path(), &link_path).is_ok();
    #[cfg(not(any(unix, windows)))]
    let link_created = false;

    if link_created {
        assert!(matches!(
            resolve_contained_target_path(dest.path(), Path::new("escape_link/pwn.txt")),
            Err(VirtualFileError::SymlinkOrJunctionEscape(_))
        ));
        assert!(matches!(
            ensure_contained_directory(dest.path(), Path::new("escape_link/sub")),
            Err(VirtualFileError::SymlinkOrJunctionEscape(_))
        ));
    }
}

#[test]
fn descriptor_parsing_hglobal_truncation_and_atomic_part_cancellation() {
    let ts = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let (low, high) = system_time_to_filetime(ts).unwrap();
    assert_eq!(filetime_to_system_time(low, high), Some(ts));

    let fgd_w = encode_fgd_w(&[
        (
            "empty_dir",
            FD_ATTRIBUTES | FD_UNICODE,
            FILE_ATTRIBUTE_DIRECTORY_FLAG,
            None,
            None,
        ),
        (
            r"nested\hello.txt",
            FD_ATTRIBUTES | FD_FILESIZE | FD_WRITESTIME | FD_UNICODE,
            FILE_ATTRIBUTE_READONLY_FLAG,
            Some(11),
            Some(ts),
        ),
    ]);
    let parsed_w = parse_file_group_descriptor_w(&fgd_w).unwrap();
    assert_eq!(parsed_w.len(), 2);
    assert!(parsed_w[0].is_directory);
    assert_eq!(parsed_w[0].lindex, 0);
    assert!(!parsed_w[1].is_directory);
    assert!(parsed_w[1].is_readonly);
    assert_eq!(parsed_w[1].file_size, Some(11));
    assert_eq!(parsed_w[1].last_write_time, Some(ts));
    assert_eq!(parsed_w[1].lindex, 1);

    // ANSI 描述符回退解析与恶意路径拦截。
    let fgd_a = encode_fgd_a(&[("plain.bin", FD_FILESIZE, 0, Some(4))]);
    let parsed_a = parse_file_group_descriptor_a(&fgd_a).unwrap();
    assert_eq!(parsed_a.len(), 1);
    assert_eq!(parsed_a[0].relative_path, PathBuf::from("plain.bin"));

    let bad_fgd_w = encode_fgd_w(&[(r"..\evil.exe", FD_UNICODE, 0, Some(4), None)]);
    assert!(matches!(
        parse_file_group_descriptor_w(&bad_fgd_w),
        Err(VirtualFileError::PathTraversalSegment(_))
    ));
    let ads_fgd_w = encode_fgd_w(&[("doc.txt:hidden", FD_UNICODE, 0, Some(4), None)]);
    assert!(matches!(
        parse_file_group_descriptor_w(&ads_fgd_w),
        Err(VirtualFileError::AlternateDataStream(_))
    ));

    // HGLOBAL 堆粒度填充截断。
    assert_eq!(truncate_hglobal_bytes(b"hello\0\0\0", Some(5)), b"hello");
    assert_eq!(truncate_hglobal_bytes(b"abc", Some(99)), b"abc");
    assert_eq!(truncate_hglobal_bytes(b"abc", None), b"abc");

    // 原子 .part 写入、中途取消清理 .part 残片与有界批次落盘（含空目录、嵌套目录、只读属性）。
    let dest = TestTempDir::new("atomic-part");
    let cancel = Arc::new(AtomicBool::new(false));

    struct CancellingReader {
        remaining: usize,
        cancel_after_reads: usize,
        reads: usize,
        cancel: Arc<AtomicBool>,
    }

    impl Read for CancellingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.remaining == 0 {
                return Ok(0);
            }
            self.reads += 1;
            let n = buf.len().min(self.remaining).min(4096);
            buf[..n].fill(0xAB);
            self.remaining -= n;
            if self.reads >= self.cancel_after_reads {
                self.cancel.store(true, Ordering::Release);
            }
            Ok(n)
        }
    }

    let cancel_desc = VirtualFileDescriptor {
        relative_path: PathBuf::from("sub/cancelled.bin"),
        is_directory: false,
        file_size: Some(32 * 1024),
        last_write_time: None,
        is_readonly: false,
        lindex: 0,
    };
    let mut reader = CancellingReader {
        remaining: 32 * 1024,
        cancel_after_reads: 1,
        reads: 0,
        cancel: Arc::clone(&cancel),
    };
    let err = write_stream_atomic_part(
        dest.path(),
        &cancel_desc,
        &mut reader,
        &cancel,
        4096,
        |_| {},
    )
    .unwrap_err();
    assert_eq!(err, VirtualFileError::Cancelled);
    let target = dest.path().join("sub/cancelled.bin");
    assert!(!target.exists(), "cancelled target file must not exist");
    assert!(
        !part_path_for(&target).exists(),
        "cancelled .part residue must be removed"
    );

    // 完整有界批次落盘：空目录 + 嵌套文件 + 进度事件校验。
    let ok_cancel = AtomicBool::new(false);
    let (tx, rx) = mpsc::sync_channel(32);
    let items = vec![
        BoundedVirtualFileItem {
            descriptor: parsed_w[0].clone(),
            bytes: None,
        },
        BoundedVirtualFileItem {
            descriptor: parsed_w[1].clone(),
            bytes: Some(b"hello world".to_vec()),
        },
    ];
    let written = write_bounded_virtual_files(dest.path(), &items, &ok_cancel, Some(&tx)).unwrap();
    assert_eq!(written.len(), 2);
    assert!(dest.path().join("empty_dir").is_dir());
    let nested_file = dest.path().join("nested").join("hello.txt");
    assert_eq!(fs::read(&nested_file).unwrap(), b"hello world");
    assert!(!part_path_for(&nested_file).exists());
    assert!(fs::metadata(&nested_file).unwrap().permissions().readonly());

    let updates: Vec<_> = rx.try_iter().collect();
    assert!(
        updates
            .last()
            .is_some_and(|p| p.status == VirtualFileTransferStatus::Completed),
        "expected Completed progress event, got {updates:?}"
    );
    let _ = DEFAULT_STREAM_CHUNK_BYTES;
}

#[cfg(target_os = "windows")]
mod win32_sta_com_virtual_files {
    use core::ffi::c_void;
    use core::mem::ManuallyDrop;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use unbound_platform::{
        CFSTR_FILECONTENTS_NAME, CFSTR_FILEDESCRIPTORW_NAME, DEFAULT_STREAM_CHUNK_BYTES,
        FD_ATTRIBUTES, FD_FILESIZE, FD_UNICODE, FILE_ATTRIBUTE_DIRECTORY_FLAG, VirtualFileError,
        VirtualFileTransferStatus, extract_descriptors_from_data_object, part_path_for,
        stream_data_object_on_current_sta, stream_data_object_virtual_files,
    };
    use windows::Win32::Foundation::{
        DATA_S_SAMEFORMATETC, DV_E_FORMATETC, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, GlobalFree,
        HGLOBAL, OLE_E_ADVISENOTSUPPORTED, S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::{
        DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC,
        IEnumSTATDATA, ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG,
        STGC, STGMEDIUM, STGMEDIUM_0, STREAM_SEEK, TYMED_HGLOBAL, TYMED_ISTREAM,
    };
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::core::{BOOL, Error, HRESULT, PCWSTR, Ref, implement};

    use super::{TestTempDir, encode_fgd_w};

    fn register_cf(name: &str) -> u16 {
        let wide: Vec<u16> = name.encode_utf16().chain(core::iter::once(0)).collect();
        // SAFETY: `wide` 为有效 NUL 终止 UTF-16 字符串。
        unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) as u16 }
    }

    fn alloc_hglobal(bytes: &[u8]) -> Result<HGLOBAL, Error> {
        // SAFETY: 分配 GMEM_MOVEABLE 并拷贝指定字节。
        unsafe {
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))
                .map_err(|_| Error::from(E_OUTOFMEMORY))?;
            let ptr = GlobalLock(hglobal).cast::<u8>();
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return Err(Error::from(E_OUTOFMEMORY));
            }
            if !bytes.is_empty() {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            }
            let _ = GlobalUnlock(hglobal);
            Ok(hglobal)
        }
    }

    /// 模拟分块慢速 COM `IStream`（每次 `Read` 仅返回小块并可选休眠，便于稳定触发中途取消）。
    #[implement(IStream)]
    struct ChunkedSlowStream {
        data: Vec<u8>,
        offset: AtomicUsize,
        max_chunk: usize,
        delay: Duration,
    }

    impl ISequentialStream_Impl for ChunkedSlowStream_Impl {
        fn Read(&self, pv: *mut c_void, cb: u32, pcbread: *mut u32) -> HRESULT {
            if pv.is_null() {
                return E_INVALIDARG;
            }
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
            let cur = self.offset.load(Ordering::Acquire);
            if cur >= self.data.len() {
                if !pcbread.is_null() {
                    // SAFETY: `pcbread` 由调用方提供有效可写指针。
                    unsafe {
                        *pcbread = 0;
                    }
                }
                return S_FALSE;
            }
            let avail = self.data.len() - cur;
            let to_copy = avail.min(cb as usize).min(self.max_chunk);
            // SAFETY: `pv` 至少可写 `cb >= to_copy` 字节。
            unsafe {
                core::ptr::copy_nonoverlapping(
                    self.data.as_ptr().add(cur),
                    pv.cast::<u8>(),
                    to_copy,
                );
            }
            self.offset.store(cur + to_copy, Ordering::Release);
            if !pcbread.is_null() {
                // SAFETY: `pcbread` 由调用方提供有效可写指针。
                unsafe {
                    *pcbread = to_copy as u32;
                }
            }
            S_OK
        }

        fn Write(&self, _pv: *const c_void, _cb: u32, _pcbwritten: *mut u32) -> HRESULT {
            E_NOTIMPL
        }
    }

    impl IStream_Impl for ChunkedSlowStream_Impl {
        fn Seek(
            &self,
            _dlibmove: i64,
            _dworigin: STREAM_SEEK,
            _plibnewposition: *mut u64,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn SetSize(&self, _libnewsize: u64) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn CopyTo(
            &self,
            _pstm: Ref<'_, IStream>,
            _cb: u64,
            _pcbread: *mut u64,
            _pcbwritten: *mut u64,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn Commit(&self, _grfcommitflags: &STGC) -> windows::core::Result<()> {
            Ok(())
        }
        fn Revert(&self) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn LockRegion(
            &self,
            _liboffset: u64,
            _cb: u64,
            _dwlocktype: &LOCKTYPE,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn UnlockRegion(
            &self,
            _liboffset: u64,
            _cb: u64,
            _dwlocktype: u32,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn Stat(
            &self,
            _pstatstg: *mut STATSTG,
            _grfstatflag: &STATFLAG,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn Clone(&self) -> windows::core::Result<IStream> {
            Err(Error::from(E_NOTIMPL))
        }
    }

    #[derive(Clone)]
    enum MockContentItem {
        Directory,
        Stream {
            bytes: Vec<u8>,
            max_chunk: usize,
            delay: Duration,
        },
        HGlobalPadded {
            padded_bytes: Vec<u8>,
        },
    }

    #[implement(IDataObject)]
    struct MockVirtualFileDataObject {
        cf_fgd_w: u16,
        cf_contents: u16,
        fgd_w_bytes: Vec<u8>,
        contents: Vec<MockContentItem>,
        contents_requests: Arc<AtomicUsize>,
    }

    impl IDataObject_Impl for MockVirtualFileDataObject_Impl {
        fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
            if pformatetcin.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            // SAFETY: 已校验非空。
            let fmt = unsafe { &*pformatetcin };
            if fmt.dwAspect != DVASPECT_CONTENT.0 {
                return Err(Error::from(DV_E_FORMATETC));
            }
            if fmt.cfFormat == self.cf_fgd_w && (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) != 0 {
                let hglobal = alloc_hglobal(&self.fgd_w_bytes)?;
                return Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                });
            }
            if fmt.cfFormat == self.cf_contents {
                self.contents_requests.fetch_add(1, Ordering::AcqRel);
                let idx = usize::try_from(fmt.lindex).map_err(|_| Error::from(DV_E_FORMATETC))?;
                let item = self
                    .contents
                    .get(idx)
                    .ok_or_else(|| Error::from(DV_E_FORMATETC))?;
                match item {
                    MockContentItem::Directory => return Err(Error::from(DV_E_FORMATETC)),
                    MockContentItem::Stream {
                        bytes,
                        max_chunk,
                        delay,
                    } => {
                        if (fmt.tymed & (TYMED_ISTREAM.0 as u32)) == 0 {
                            return Err(Error::from(DV_E_FORMATETC));
                        }
                        let stream: IStream = ChunkedSlowStream {
                            data: bytes.clone(),
                            offset: AtomicUsize::new(0),
                            max_chunk: *max_chunk,
                            delay: *delay,
                        }
                        .into();
                        return Ok(STGMEDIUM {
                            tymed: TYMED_ISTREAM.0 as u32,
                            u: STGMEDIUM_0 {
                                pstm: ManuallyDrop::new(Some(stream)),
                            },
                            pUnkForRelease: ManuallyDrop::new(None),
                        });
                    }
                    MockContentItem::HGlobalPadded { padded_bytes } => {
                        if (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) == 0 {
                            return Err(Error::from(DV_E_FORMATETC));
                        }
                        let hglobal = alloc_hglobal(padded_bytes)?;
                        return Ok(STGMEDIUM {
                            tymed: TYMED_HGLOBAL.0 as u32,
                            u: STGMEDIUM_0 { hGlobal: hglobal },
                            pUnkForRelease: ManuallyDrop::new(None),
                        });
                    }
                }
            }
            Err(Error::from(DV_E_FORMATETC))
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
            if pformatetc.is_null() {
                return E_INVALIDARG;
            }
            let fmt = unsafe { &*pformatetc };
            if fmt.cfFormat == self.cf_fgd_w || fmt.cfFormat == self.cf_contents {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> HRESULT {
            if !pformatetcout.is_null() {
                unsafe {
                    (*pformatetcout).ptd = core::ptr::null_mut();
                }
            }
            DATA_S_SAMEFORMATETC
        }

        fn SetData(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *const STGMEDIUM,
            _frelease: BOOL,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn EnumFormatEtc(&self, _dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
            Err(Error::from(E_NOTIMPL))
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: Ref<'_, IAdviseSink>,
        ) -> windows::core::Result<u32> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }
    }

    #[test]
    fn win32_sta_com_virtual_file_stream_hglobal_truncation_dirs_and_malicious_rejection() {
        let handle = std::thread::spawn(|| {
            // SAFETY: 独立测试线程配对初始化 STA COM 套间。
            unsafe {
                OleInitialize(None).expect("OleInitialize");
            }

            let cf_fgd_w = register_cf(CFSTR_FILEDESCRIPTORW_NAME);
            let cf_contents = register_cf(CFSTR_FILECONTENTS_NAME);
            assert_ne!(cf_fgd_w, 0);
            assert_ne!(cf_contents, 0);

            // 1. 端到端流式提取：分块慢速 TYMED_ISTREAM + 超长填充 TYMED_HGLOBAL 截断 + 空目录 + 嵌套子目录。
            let stream_payload: Vec<u8> = (0..18_000).map(|i| (i % 251) as u8).collect();
            let exact_hglobal = b"exact-13-byte".to_vec();
            let mut padded_hglobal = exact_hglobal.clone();
            padded_hglobal.extend_from_slice(&[0xEE; 51]); // 模拟 Win32 堆粒度对齐填充

            let fgd_bytes = encode_fgd_w(&[
                (
                    "empty_folder",
                    FD_ATTRIBUTES | FD_UNICODE,
                    FILE_ATTRIBUTE_DIRECTORY_FLAG,
                    None,
                    None,
                ),
                (
                    r"nested\sub\streamed.bin",
                    FD_FILESIZE | FD_UNICODE,
                    0,
                    Some(stream_payload.len() as u64),
                    None,
                ),
                (
                    r"nested\truncated.txt",
                    FD_FILESIZE | FD_UNICODE,
                    0,
                    Some(exact_hglobal.len() as u64),
                    None,
                ),
            ]);
            let req_count = Arc::new(AtomicUsize::new(0));
            let data_obj: IDataObject = MockVirtualFileDataObject {
                cf_fgd_w,
                cf_contents,
                fgd_w_bytes: fgd_bytes,
                contents: vec![
                    MockContentItem::Directory,
                    MockContentItem::Stream {
                        bytes: stream_payload.clone(),
                        max_chunk: 4096,
                        delay: Duration::from_millis(1),
                    },
                    MockContentItem::HGlobalPadded {
                        padded_bytes: padded_hglobal,
                    },
                ],
                contents_requests: Arc::clone(&req_count),
            }
            .into();

            let dest = TestTempDir::new("win32-vf-e2e");
            let cancel = AtomicBool::new(false);
            let (tx, rx) = mpsc::sync_channel(64);
            let written =
                stream_data_object_on_current_sta(&data_obj, dest.path(), &cancel, Some(&tx), 4096)
                    .expect("stream_data_object_on_current_sta must succeed");

            assert_eq!(written.len(), 3);
            // 目录条目必须跳过 CFSTR_FILECONTENTS，仅 2 个文件项触发 GetData(FileContents)。
            assert_eq!(req_count.load(Ordering::Acquire), 2);
            assert!(dest.path().join("empty_folder").is_dir());

            let streamed_path = dest.path().join("nested").join("sub").join("streamed.bin");
            assert_eq!(fs::read(&streamed_path).unwrap(), stream_payload);
            assert!(!part_path_for(&streamed_path).exists());

            let truncated_path = dest.path().join("nested").join("truncated.txt");
            assert_eq!(fs::read(&truncated_path).unwrap(), exact_hglobal);
            assert!(!part_path_for(&truncated_path).exists());

            let events: Vec<_> = rx.try_iter().collect();
            assert!(
                events
                    .last()
                    .is_some_and(|e| e.status == VirtualFileTransferStatus::Completed)
            );

            // 2. 恶意 ../ 与 NTFS ADS 描述符必须在提取阶段即刻拒绝且零 FileContents 调用。
            for malicious_name in [r"..\escape.txt", "safe.txt:Zone.Identifier"] {
                let mal_reqs = Arc::new(AtomicUsize::new(0));
                let mal_obj: IDataObject = MockVirtualFileDataObject {
                    cf_fgd_w,
                    cf_contents,
                    fgd_w_bytes: encode_fgd_w(&[(malicious_name, FD_UNICODE, 0, Some(4), None)]),
                    contents: vec![MockContentItem::HGlobalPadded {
                        padded_bytes: b"evil".to_vec(),
                    }],
                    contents_requests: Arc::clone(&mal_reqs),
                }
                .into();
                assert!(extract_descriptors_from_data_object(&mal_obj).is_err());
                let mal_dest = TestTempDir::new("win32-vf-mal");
                assert!(
                    stream_data_object_on_current_sta(
                        &mal_obj,
                        mal_dest.path(),
                        &AtomicBool::new(false),
                        None,
                        DEFAULT_STREAM_CHUNK_BYTES,
                    )
                    .is_err()
                );
                assert_eq!(
                    mal_reqs.load(Ordering::Acquire),
                    0,
                    "malicious descriptor must never trigger FileContents GetData"
                );
            }

            // SAFETY: 与本线程 OleInitialize 配对。
            unsafe {
                OleUninitialize();
            }
        });
        handle.join().expect("win32 virtual file STA test panicked");
    }

    #[test]
    fn win32_sta_com_virtual_file_midstream_cancel_deletes_part_residue() {
        let handle = std::thread::spawn(|| {
            // SAFETY: 独立测试线程配对初始化 STA COM 套间。
            unsafe {
                OleInitialize(None).expect("OleInitialize");
            }

            let cf_fgd_w = register_cf(CFSTR_FILEDESCRIPTORW_NAME);
            let cf_contents = register_cf(CFSTR_FILECONTENTS_NAME);

            // 构造 256 KiB 分块慢流（每次 4 KiB 休眠 5ms），由进度回调在首个分块到达后立刻取消。
            let big_payload = vec![0x5A; 256 * 1024];
            let data_obj: IDataObject = MockVirtualFileDataObject {
                cf_fgd_w,
                cf_contents,
                fgd_w_bytes: encode_fgd_w(&[(
                    "slow_movie.bin",
                    FD_FILESIZE | FD_UNICODE,
                    0,
                    Some(big_payload.len() as u64),
                    None,
                )]),
                contents: vec![MockContentItem::Stream {
                    bytes: big_payload,
                    max_chunk: 4096,
                    delay: Duration::from_millis(5),
                }],
                contents_requests: Arc::new(AtomicUsize::new(0)),
            }
            .into();

            let dest = TestTempDir::new("win32-vf-cancel");
            let cancel = Arc::new(AtomicBool::new(false));
            let (tx, rx) = mpsc::sync_channel(64);
            let session = stream_data_object_virtual_files(
                &data_obj,
                dest.path().to_path_buf(),
                Arc::clone(&cancel),
                Some(tx),
            )
            .expect("spawn marshaled STA virtual file worker");

            // 等待至少一个进度事件或短延时后触发取消，并泵送 STA 消息循环（CoMarshalInterface 跨套间调用需要）。
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut cancelled = false;
            while !session.is_finished() && std::time::Instant::now() < deadline {
                if !cancelled && rx.try_recv().is_ok() {
                    session.cancel();
                    cancelled = true;
                }
                // 泵送当前 STA 线程的 COM 代理消息，防止跨套间封送调用阻塞。
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
                    };
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if !cancelled {
                session.cancel();
            }

            let res = session.join();
            assert_eq!(res, Err(VirtualFileError::Cancelled));

            let target = dest.path().join("slow_movie.bin");
            assert!(
                !target.exists(),
                "cancelled target must not be renamed into place"
            );
            assert!(
                !part_path_for(&target).exists(),
                "cancelled .part temp file must be deleted"
            );
            let _ = PathBuf::new();

            // SAFETY: 与本线程 OleInitialize 配对。
            unsafe {
                OleUninitialize();
            }
        });
        handle
            .join()
            .expect("win32 virtual file cancel STA test panicked");
    }
}
