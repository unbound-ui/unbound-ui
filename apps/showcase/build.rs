//! `showcase` 构建脚本：在 Windows 目标上为可执行文件嵌入品牌图标与 `VERSIONINFO` 资源。
//!
//! 严格使用纯标准库，不引入额外构建依赖，确保跨平台与离线环境均可零阻断编译。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/unbound-ui.ico");
    println!("cargo:rerun-if-changed=../../assets/icons/unbound-ui.svg");
    println!("cargo:rerun-if-env-changed=RELEASE_VERSION");

    // 优先使用发版流水线注入的 RELEASE_VERSION，避免修改根 Cargo.toml 击穿工作区编译缓存。
    let version = env::var("RELEASE_VERSION")
        .ok()
        .map(|raw| raw.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|ver| !ver.is_empty())
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| String::from("0.1.0")));
    println!("cargo:rustc-env=SHOWCASE_APP_VERSION={version}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = match env::var("CARGO_MANIFEST_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => return,
    };
    let out_dir = match env::var("OUT_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => return,
    };

    let icon_path = manifest_dir
        .join("..")
        .join("..")
        .join("assets")
        .join("icons")
        .join("unbound-ui.ico");
    if !icon_path.is_file() {
        println!(
            "cargo:warning=showcase Windows icon asset not found at {}",
            icon_path.display()
        );
        return;
    }

    let (major, minor, patch) = parse_semver_triple(&version);
    let rc_content = render_rc_script(&icon_path, &version, major, minor, patch);
    let rc_path = out_dir.join("showcase.rc");
    if let Err(err) = fs::write(&rc_path, rc_content) {
        println!("cargo:warning=failed to write Windows resource script: {err}");
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        let res_path = out_dir.join("showcase.res");
        if compile_with_msvc_rc(&rc_path, &res_path) {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        } else {
            println!(
                "cargo:warning=Windows resource compiler (rc.exe/llvm-rc) not found; skipping icon/VERSIONINFO embed"
            );
        }
    } else {
        let obj_path = out_dir.join("showcase_rc.o");
        if compile_with_windres(&rc_path, &obj_path) {
            println!("cargo:rustc-link-arg-bins={}", obj_path.display());
        } else {
            println!(
                "cargo:warning=GNU windres not found; skipping Windows icon/VERSIONINFO embed"
            );
        }
    }
}

fn parse_semver_triple(version: &str) -> (u16, u16, u16) {
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let mut parts = core.split('.');
    let major = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let patch = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (major, minor, patch)
}

fn escape_rc_path(path: &Path) -> String {
    let normalized = path
        .canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    let stripped = normalized
        .strip_prefix(r"\\?\")
        .unwrap_or(normalized.as_str());
    stripped.replace('\\', "\\\\")
}

fn render_rc_script(icon_path: &Path, version: &str, major: u16, minor: u16, patch: u16) -> String {
    let escaped_icon = escape_rc_path(icon_path);
    format!(
        r#"1 ICON "{escaped_icon}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "Unbound UI\0"
            VALUE "FileDescription", "Unbound UI Showcase\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "InternalName", "showcase\0"
            VALUE "OriginalFilename", "showcase.exe\0"
            VALUE "ProductName", "Unbound UI Showcase\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    )
}

fn compile_with_msvc_rc(rc_path: &Path, res_path: &Path) -> bool {
    let mut candidates: Vec<PathBuf> = vec![PathBuf::from("rc.exe"), PathBuf::from("llvm-rc")];
    if let Some(sdk_rc) = find_windows_sdk_rc() {
        candidates.insert(0, sdk_rc);
    }

    for tool in candidates {
        let status = Command::new(&tool)
            .arg("/nologo")
            .arg("/fo")
            .arg(res_path)
            .arg(rc_path)
            .status();
        if let Ok(exit) = status {
            if exit.success() && res_path.is_file() {
                return true;
            }
        }
    }
    false
}

fn find_windows_sdk_rc() -> Option<PathBuf> {
    let program_files = env::var_os("ProgramFiles(x86)")
        .or_else(|| env::var_os("ProgramFiles"))
        .map(PathBuf::from)?;
    let bin_root = program_files.join("Windows Kits").join("10").join("bin");
    let entries = fs::read_dir(&bin_root).ok()?;
    let arch_dir = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };

    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();

    for ver_dir in versions {
        let candidate = ver_dir.join(arch_dir).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let fallback = bin_root.join(arch_dir).join("rc.exe");
    fallback.is_file().then_some(fallback)
}

fn compile_with_windres(rc_path: &Path, obj_path: &Path) -> bool {
    let candidates = ["x86_64-w64-mingw32-windres", "windres", "llvm-windres"];
    for tool in candidates {
        let status = Command::new(tool)
            .arg("-i")
            .arg(rc_path)
            .arg("-o")
            .arg(obj_path)
            .arg("-O")
            .arg("coff")
            .status();
        if let Ok(exit) = status {
            if exit.success() && obj_path.is_file() {
                return true;
            }
        }
    }
    false
}
