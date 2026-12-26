use std::sync::atomic::{AtomicU64, Ordering};

use crate::device::GpuError;

pub struct RenderDoc {
    _library: libloading::Library,
    get_api: unsafe extern "C" fn(u32, *mut *mut core::ffi::c_void) -> i32,
    start_capture: unsafe extern "C" fn(*mut core::ffi::c_void, *mut core::ffi::c_void) -> u32,
    end_capture: unsafe extern "C" fn(*mut core::ffi::c_void) -> u32,
    set_path: unsafe extern "C" fn(*mut core::ffi::c_void, *const core::ffi::c_char) -> u32,
    api: *mut core::ffi::c_void,
    pub version: (u32, u32),
    captures: u32,
}

// SAFETY: RenderDoc 文档明确其 API 对象的抓帧控制接口线程安全；我们仅在拥有设备的线程上调用。
unsafe impl Send for RenderDoc {}

impl core::fmt::Debug for RenderDoc {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RenderDoc")
            .field("version", &self.version)
            .field("captures", &self.captures)
            .finish()
    }
}

const RENDERDOC_API_VERSION: u32 = 1_06_00;

impl RenderDoc {
    #[must_use]
    pub fn load() -> Option<Self> {
        let name = if cfg!(windows) {
            "renderdoc.dll"
        } else if cfg!(target_os = "macos") {
            "librenderdoc.dylib"
        } else {
            "librenderdoc.so"
        };
        // SAFETY: 调用前逐一检查符号是否存在，并保证动态库在函数指针可达期间保持存活。
        unsafe {
            let library = libloading::Library::new(name).ok()?;
            let get_api = *library
                .get::<unsafe extern "C" fn(u32, *mut *mut core::ffi::c_void) -> i32>(
                    b"RENDERDOC_GetAPI\0",
                )
                .ok()?;
            let mut api: *mut core::ffi::c_void = core::ptr::null_mut();
            if get_api(RENDERDOC_API_VERSION, &mut api) != 1 || api.is_null() {
                return None;
            }
            let start_capture = *library
                .get::<unsafe extern "C" fn(*mut core::ffi::c_void, *mut core::ffi::c_void) -> u32>(
                    b"RENDERDOC_StartFrameCapture\0",
                )
                .ok()?;
            let end_capture = *library
                .get::<unsafe extern "C" fn(*mut core::ffi::c_void) -> u32>(
                    b"RENDERDOC_EndFrameCapture\0",
                )
                .ok()?;
            let set_path = *library
                .get::<unsafe extern "C" fn(*mut core::ffi::c_void, *const core::ffi::c_char) -> u32>(
                    b"RENDERDOC_SetCaptureFilePathTemplate\0",
                )
                .ok()?;
            Some(Self {
                _library: library,
                get_api,
                start_capture,
                end_capture,
                set_path,
                api,
                version: (1, 6),
                captures: 0,
            })
        }
    }

    pub fn set_capture_path(&self, template: &str) {
        if let Ok(c) = std::ffi::CString::new(template) {
            // SAFETY: `api` 来自 `RENDERDOC_GetAPI`，且 `c` 以 NUL 结尾。
            unsafe { (self.set_path)(self.api, c.as_ptr()) };
        }
    }

    pub unsafe fn begin_capture(&mut self, window: *mut core::ffi::c_void) {
        // SAFETY: 调用方保证窗口句柄有效。
        unsafe { (self.start_capture)(self.api, window) };
    }

    pub unsafe fn end_capture(&mut self, _window: *mut core::ffi::c_void) {
        // SAFETY: 调用方保证当前正处于抓帧过程中。
        unsafe { (self.end_capture)(self.api) };
        self.captures += 1;
    }

    #[must_use]
    pub fn is_usable(&self) -> bool {
        // SAFETY: 纯读取自身拥有的值。
        let mut probe: *mut core::ffi::c_void = core::ptr::null_mut();
        // SAFETY: `get_api` 来自已加载的动态库，且仅写入 `probe`。
        unsafe { (self.get_api)(RENDERDOC_API_VERSION, &mut probe) == 1 && !probe.is_null() }
    }
}

#[derive(Debug, Default)]
pub struct ValidationCounter {
    errors: AtomicU64,
    warnings: AtomicU64,
    last_message: std::sync::Mutex<Option<String>>,
}

impl ValidationCounter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, severity: &str, message: &str) {
        match severity {
            "ERROR" => {
                self.errors.fetch_add(1, Ordering::Relaxed);
            }
            "WARNING" => {
                self.warnings.fetch_add(1, Ordering::Relaxed);
            }
            _ => return,
        }
        if let Ok(mut slot) = self.last_message.lock() {
            *slot = Some(message.to_string());
        }
    }

    #[must_use]
    pub fn errors(&self) -> u64 {
        self.errors.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn warnings(&self) -> u64 {
        self.warnings.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn last_message(&self) -> Option<String> {
        self.last_message.lock().ok().and_then(|m| m.clone())
    }

    pub fn assert_clean(&self) -> Result<(), (u64, u64, Option<String>)> {
        if self.errors() > 0 || self.warnings() > 0 {
            Err((self.errors(), self.warnings(), self.last_message()))
        } else {
            Ok(())
        }
    }
}

pub static VALIDATION: std::sync::LazyLock<ValidationCounter> =
    std::sync::LazyLock::new(ValidationCounter::new);

#[derive(Debug)]
pub enum RecoveryError {
    Unavailable(GpuError),
    Rebuild(GpuError),
}

impl core::fmt::Display for RecoveryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unavailable(e) => write!(f, "GPU unavailable after device loss: {e}"),
            Self::Rebuild(e) => write!(f, "rebuild after device loss failed: {e}"),
        }
    }
}

impl std::error::Error for RecoveryError {}

#[must_use]
pub fn is_device_lost(err: &GpuError) -> bool {
    matches!(err, GpuError::DeviceLost)
}

#[derive(Copy, Clone, Debug)]
pub struct RecoveryPolicy {
    pub max_attempts: u32,
    pub backoff_ms: u64,
}

impl Default for RecoveryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            backoff_ms: 120,
        }
    }
}

pub fn recover_with<T, F>(policy: RecoveryPolicy, mut rebuild: F) -> Result<(T, u32), RecoveryError>
where
    F: FnMut() -> Result<T, GpuError>,
{
    let mut last = None;
    for attempt in 1..=policy.max_attempts.max(1) {
        match rebuild() {
            Ok(value) => return Ok((value, attempt)),
            Err(e) => {
                if !is_device_lost(&e) && !matches!(e, GpuError::Vulkan(_)) {
                    return Err(RecoveryError::Unavailable(e));
                }
                last = Some(e);
                if attempt < policy.max_attempts {
                    std::thread::sleep(std::time::Duration::from_millis(policy.backoff_ms));
                }
            }
        }
    }
    Err(match last {
        Some(e) => RecoveryError::Rebuild(e),
        None => RecoveryError::Unavailable(GpuError::DeviceLost),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn validation_counter_separates_severities() {
        let c = ValidationCounter::new();
        c.record("ERROR", "boom");
        c.record("WARNING", "meh");
        c.record("INFO", "ignored");
        assert_eq!(c.errors(), 1);
        assert_eq!(c.warnings(), 1);
        assert_eq!(c.last_message().as_deref(), Some("meh"));
        assert!(c.assert_clean().is_err());
    }

    #[test]
    fn clean_counter_passes_the_gate() {
        let c = ValidationCounter::new();
        assert!(c.assert_clean().is_ok());
        assert_eq!(c.errors(), 0);
    }

    #[test]
    fn device_lost_is_classified_as_recoverable() {
        assert!(is_device_lost(&GpuError::DeviceLost));
        assert!(!is_device_lost(&GpuError::Allocation("none".into())));
    }

    #[test]
    fn recovery_stops_after_success() {
        let attempts = AtomicU32::new(0);
        let result = recover_with(
            RecoveryPolicy {
                max_attempts: 3,
                backoff_ms: 0,
            },
            || {
                let n = attempts.fetch_add(1, Ordering::SeqCst);
                if n < 1 {
                    Err(GpuError::DeviceLost)
                } else {
                    Ok("recovered")
                }
            },
        );
        let (value, used) = result.expect("recovered");
        assert_eq!(value, "recovered");
        assert_eq!(used, 2);
    }

    #[test]
    fn recovery_gives_up_after_the_policy() {
        let attempts = AtomicU32::new(0);
        let result: Result<(&str, u32), _> = recover_with(
            RecoveryPolicy {
                max_attempts: 2,
                backoff_ms: 0,
            },
            || {
                attempts.fetch_add(1, Ordering::SeqCst);
                Err(GpuError::DeviceLost)
            },
        );
        assert!(matches!(result, Err(RecoveryError::Rebuild(_))));
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn non_recoverable_errors_abort_immediately() {
        let attempts = AtomicU32::new(0);
        let result: Result<(&str, u32), _> = recover_with(RecoveryPolicy::default(), || {
            attempts.fetch_add(1, Ordering::SeqCst);
            Err(GpuError::UnsupportedFeatures(vec!["bufferDeviceAddress"]))
        });
        assert!(matches!(result, Err(RecoveryError::Unavailable(_))));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn renderdoc_absence_is_not_an_error() {
        if let Some(rd) = RenderDoc::load() {
            assert!(rd.is_usable());
        }
    }
}
