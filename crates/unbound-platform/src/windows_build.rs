#[cfg(windows)]
fn probe() -> Option<u32> {
    use ::windows::Wdk::System::SystemServices::RtlGetVersion;
    use ::windows::Win32::System::SystemInformation::OSVERSIONINFOW;

    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: core::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` 是有效且完整初始化的结构体，大小字段已按 API 要求填写；
    // `RtlGetVersion` 只写入该结构体，不会保存指针。
    let status = unsafe { RtlGetVersion(&raw mut info) };
    if status.0 >= 0 {
        Some(info.dwBuildNumber)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn probe() -> Option<u32> {
    None
}

#[must_use]
pub fn windows_build() -> Option<u32> {
    probe()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_probe_reports_a_real_build_number() {
        let build = windows_build().expect("RtlGetVersion must report the build number on Windows");
        assert!(
            build >= 10,
            "the reported Windows build {build} must be a plausible build number"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_probe_reports_unknown() {
        assert_eq!(
            windows_build(),
            None,
            "non-Windows hosts must report an unknown build number"
        );
    }
}
