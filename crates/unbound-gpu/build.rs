//! 在构建时将 Slang 与 GLSL 源码双轨编译为 SPIR-V。
//!
//! 按源文件后缀自动分流：
//! - 存在 `shaders/<name>.slang` 时走 `slangc`（`-target spirv -profile spirv_1_6 -matrix-layout-column-major -O3 -I shaders`）；
//! - 尚未迁移的 `.vert`/`.frag`/`.comp` 继续走 `glslc`（`--target-env=vulkan1.3 -O -I shaders`）。
//!
//! 两种产物均输出至 `$OUT_DIR/spv/<逻辑名>.spv` 并统一通过 `spirv-val --target-env vulkan1.3` 校验。
//! 若对应编译器缺失（如未安装 SDK 的 CI 环境），则按轨道回退使用 `shaders/spv/` 中已签入的
//! SPIR-V 二进制文件，确保干净检出仍可正常构建。仅当两者均不可用时才显式报错失败——
//! 静默打包缺少着色器的渲染器比构建失败更危险。

use std::path::{Path, PathBuf};
use std::process::Command;

/// 常规 26 个着色器逻辑名列表，按指纹聚合顺序排列（严禁改动顺序）。
const SHADERS: &[&str] = &[
    "uber.vert",
    "uber.frag",
    "opaque_core.frag",
    "opaque_core.vert",
    "cull.comp",
    "scatter.comp",
    "sort_hist.comp",
    "sort_scan.comp",
    "sort_scatter.comp",
    "indirect.comp",
    "mtsdf.comp",
    "mtsdf_pack.comp",
    "blur_down.comp",
    "blur_up.comp",
    "backdrop_blur_down.comp",
    "backdrop_blur_up.comp",
    "backdrop.vert",
    "backdrop.frag",
    "video_convert.comp",
    "tile_atlas_blit.comp",
    "exploded_uber.vert",
    "exploded_uber.frag",
    "cull_exploded.comp",
    "indirect_single.comp",
    "srgb_premul_resolve.frag",
    "live_motion.frag",
];

/// 独立懒编译诊断视图使用的 4 个片元着色器（与常规着色器列表物理隔离）。
const DIAGNOSTIC_SHADERS: &[&str] = &[
    "diag_overdraw.frag",
    "diag_wireframe.frag",
    "diag_clip_bounds.frag",
    "diag_opaque_core.frag",
];

/// 单个着色器源文件的编译轨道类型。
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum ShaderTrack {
    Slang,
    Glsl,
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn find_tool(name: &str) -> Option<PathBuf> {
    if name == "slangc" {
        if let Ok(explicit) = std::env::var("SLANGC") {
            let candidate = PathBuf::from(explicit);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Ok(sdk) = std::env::var("VULKAN_SDK") {
        let candidate = Path::new(&sdk).join("bin").join(exe(name));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(exe(name));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let candidate = Path::new(&home).join(".local").join("bin").join(exe(name));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 根据磁盘上是否存在 `<name>.slang` 判定该逻辑着色器所属轨道及源路径。
fn resolve_shader_source(logical_name: &str) -> (ShaderTrack, PathBuf) {
    let slang_src = Path::new("shaders").join(format!("{logical_name}.slang"));
    if slang_src.is_file() {
        (ShaderTrack::Slang, slang_src)
    } else {
        (ShaderTrack::Glsl, Path::new("shaders").join(logical_name))
    }
}

/// 将逻辑着色器后缀映射为 `slangc -stage` 参数。
fn slang_stage_for(logical_name: &str) -> &'static str {
    if logical_name.ends_with(".vert") {
        "vertex"
    } else if logical_name.ends_with(".frag") {
        "fragment"
    } else {
        "compute"
    }
}

/// 将逻辑着色器后缀映射为 `glslc -fshader-stage=` 参数。
fn glsl_stage_for(logical_name: &str) -> &'static str {
    if logical_name.ends_with(".vert") {
        "vert"
    } else if logical_name.ends_with(".frag") {
        "frag"
    } else {
        "comp"
    }
}

/// 复制签入的预编译 SPIR-V 作为缺失编译器时的回退产物。
fn copy_prebuilt_spv(logical_name: &str, dst: &Path, missing_tool: &str) {
    let src = Path::new("shaders/spv").join(format!("{logical_name}.spv"));
    if !src.is_file() {
        panic!(
            "{missing_tool} not found and no prebuilt SPIR-V at {}.\n\
             Install {missing_tool} (or put it on PATH), or commit the prebuilt blobs.",
            src.display()
        );
    }
    std::fs::copy(&src, dst).expect("copy prebuilt spv");
}

fn compile_slang(slangc: &Path, logical_name: &str, src: &Path, dst: &Path) {
    let stage = slang_stage_for(logical_name);
    let output = Command::new(slangc)
        .arg("-target")
        .arg("spirv")
        .arg("-profile")
        .arg("spirv_1_6")
        .arg("-matrix-layout-column-major")
        .arg("-O3")
        .arg("-I")
        .arg("shaders")
        .arg("-stage")
        .arg(stage)
        .arg("-entry")
        .arg("main")
        .arg(src)
        .arg("-o")
        .arg(dst)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", slangc.display()));
    if !output.status.success() {
        panic!(
            "slang shader compilation failed for {}:\n{}\n{}",
            src.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    if !dst.is_file() {
        panic!("slangc reported success but {} is missing", dst.display());
    }
}

fn compile_glsl(glslc: &Path, logical_name: &str, src: &Path, dst: &Path) {
    let stage = glsl_stage_for(logical_name);
    let output = Command::new(glslc)
        .arg("--target-env=vulkan1.3")
        .arg("-O")
        .arg("-I")
        .arg("shaders")
        .arg(format!("-fshader-stage={stage}"))
        .arg(src)
        .arg("-o")
        .arg(dst)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", glslc.display()));
    if !output.status.success() {
        panic!(
            "glsl shader compilation failed for {}:\n{}\n{}",
            src.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    if !dst.is_file() {
        panic!("glslc reported success but {} is missing", dst.display());
    }
}

fn main() {
    // 仅注册文件级 rerun-if-changed，避免目录级指令在 Cargo content 指纹模式下回退检查目录 mtime。
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shaders/common.glsl");
    println!("cargo:rerun-if-changed=shaders/common.slang");

    let all_shaders: Vec<&str> = SHADERS
        .iter()
        .chain(DIAGNOSTIC_SHADERS.iter())
        .copied()
        .collect();

    let resolved: Vec<(&str, ShaderTrack, PathBuf)> = all_shaders
        .iter()
        .map(|&s| {
            let (track, src) = resolve_shader_source(s);
            println!("cargo:rerun-if-changed={}", src.display());
            println!("cargo:rerun-if-changed=shaders/spv/{s}.spv");
            (s, track, src)
        })
        .collect();

    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
    println!("cargo:rerun-if-env-changed=SLANGC");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let spv_dir = out_dir.join("spv");
    std::fs::create_dir_all(&spv_dir).expect("create spv dir");

    let slangc = find_tool("slangc");
    let glslc = find_tool("glslc");
    let mut used_prebuilt_slang = false;
    let mut used_prebuilt_glsl = false;

    for &(logical_name, track, ref src) in &resolved {
        let dst = spv_dir.join(format!("{logical_name}.spv"));
        match track {
            ShaderTrack::Slang => {
                if let Some(ref tool) = slangc {
                    compile_slang(tool, logical_name, src, &dst);
                } else {
                    copy_prebuilt_spv(logical_name, &dst, "slangc");
                    used_prebuilt_slang = true;
                }
            }
            ShaderTrack::Glsl => {
                if let Some(ref tool) = glslc {
                    compile_glsl(tool, logical_name, src, &dst);
                } else {
                    copy_prebuilt_spv(logical_name, &dst, "glslc");
                    used_prebuilt_glsl = true;
                }
            }
        }
    }

    if used_prebuilt_slang {
        println!(
            "cargo:warning=slangc not found; using prebuilt SPIR-V from shaders/spv for .slang shaders"
        );
    }
    if used_prebuilt_glsl {
        println!(
            "cargo:warning=glslc not found; using prebuilt SPIR-V from shaders/spv for GLSL shaders"
        );
    }

    // 若校验器可用则统一验证所有产出模块：在构建期捕获格式异常但可链接的模块，
    // 比留到驱动层再排查代价低得多。
    if let Some(validator) = find_tool("spirv-val") {
        for &(logical_name, _, _) in &resolved {
            let dst = spv_dir.join(format!("{logical_name}.spv"));
            let output = Command::new(&validator)
                .arg("--target-env")
                .arg("vulkan1.3")
                .arg(&dst)
                .output();
            if let Ok(output) = output {
                if !output.status.success() {
                    panic!(
                        "spirv-val rejected {}:\n{}\n{}",
                        dst.display(),
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
            }
        }
    }

    write_spirv_fingerprint(&out_dir, &spv_dir);
}

/// 按 `SHADERS` 固定顺序聚合计算全部常规 SPIR-V 的 SHA-256，并写出 `$OUT_DIR/spirv_fingerprint.rs`。
///
/// 哈希拼接协议须与 `src/shader.rs` `shader::all()` 顺序及 `src/pipeline_cache.rs` 运行期校验严格一致：
/// `(name.len() as u64).to_le_bytes() || name || (spv.len() as u64).to_le_bytes() || spv`。
fn write_spirv_fingerprint(out_dir: &Path, spv_dir: &Path) {
    let mut hasher = Sha256::new();
    for name in SHADERS {
        let spv_path = spv_dir.join(format!("{name}.spv"));
        let spv = std::fs::read(&spv_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", spv_path.display()));
        let name_bytes = name.as_bytes();
        hasher.update(&(name_bytes.len() as u64).to_le_bytes());
        hasher.update(name_bytes);
        hasher.update(&(spv.len() as u64).to_le_bytes());
        hasher.update(&spv);
    }
    let digest = hasher.finalize();

    let mut content = String::from(
        "/// Compile-time aggregated SHA-256 fingerprint of all standard embedded SPIR-V shaders.\n\
         pub const SPIRV_SHA256: [u8; 32] = [\n",
    );
    for chunk in digest.chunks(8) {
        use std::fmt::Write as _;
        content.push_str("    ");
        for (j, byte) in chunk.iter().enumerate() {
            if j > 0 {
                content.push(' ');
            }
            let _ = write!(&mut content, "0x{byte:02x},");
        }
        content.push('\n');
    }
    content.push_str("];\n");

    let out_path = out_dir.join("spirv_fingerprint.rs");
    std::fs::write(&out_path, content)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
}

/// 纯 Rust 零依赖 FIPS 180-4 SHA-256 实现，专用于构建期生成着色器指纹。
struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_bits: u64,
}

impl Sha256 {
    const INIT: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    const fn new() -> Self {
        Self {
            state: Self::INIT,
            buffer: [0u8; 64],
            buffer_len: 0,
            total_bits: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buffer_len > 0 {
            let take = (64 - self.buffer_len).min(data.len());
            self.buffer[self.buffer_len..self.buffer_len + take].copy_from_slice(&data[..take]);
            self.buffer_len += take;
            data = &data[take..];
            if self.buffer_len == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffer_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffer_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_bits;
        self.buffer[self.buffer_len] = 0x80;
        self.buffer_len += 1;
        if self.buffer_len > 56 {
            for b in &mut self.buffer[self.buffer_len..64] {
                *b = 0;
            }
            let block = self.buffer;
            self.compress(&block);
            self.buffer_len = 0;
        }
        for b in &mut self.buffer[self.buffer_len..56] {
            *b = 0;
        }
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buffer;
        self.compress(&block);

        let mut digest = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        digest
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (i, &wi) in w.iter().enumerate() {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}
