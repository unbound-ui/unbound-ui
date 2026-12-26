#![forbid(unsafe_op_in_unsafe_fn)]

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ash::vk;

const CACHE_MAGIC: [u8; 8] = *b"UBUIPCA1";
const CACHE_FORMAT_VERSION: u32 = 1;
pub const CACHE_HEADER_BYTES: usize = 8 + 4 + 4 + 4 + 4 + 16 + 32 + 8 + 32;
const MAX_CACHE_PAYLOAD_BYTES: usize = 64 << 20;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PipelineCacheKey {
    pub vendor_id: u32,
    pub device_id: u32,
    pub driver_version: u32,
    pub pipeline_cache_uuid: [u8; vk::UUID_SIZE],
    pub spirv_sha256: [u8; 32],
}

impl PipelineCacheKey {
    #[must_use]
    pub const fn from_properties(
        properties: &vk::PhysicalDeviceProperties,
        spirv_sha256: [u8; 32],
    ) -> Self {
        Self {
            vendor_id: properties.vendor_id,
            device_id: properties.device_id,
            driver_version: properties.driver_version,
            pipeline_cache_uuid: properties.pipeline_cache_uuid,
            spirv_sha256,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheLoadOutcome {
    Hit(Vec<u8>),
    Miss,
    Invalidated,
}

impl CacheLoadOutcome {
    #[must_use]
    pub const fn is_hit(&self) -> bool {
        matches!(self, Self::Hit(_))
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Hit(bytes) => bytes.as_slice(),
            Self::Miss | Self::Invalidated => &[],
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/spirv_fingerprint.rs"));

#[must_use]
pub const fn spirv_fingerprint() -> [u8; 32] {
    SPIRV_SHA256
}

#[must_use]
pub fn default_pipeline_cache_path() -> Option<PathBuf> {
    let base = default_local_cache_dir()?;
    Some(base.join("unbound-ui").join("pipeline_cache.bin"))
}

fn default_local_cache_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(local));
        }
        Some(std::env::temp_dir())
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(home).join("Library").join("Caches"));
        }
        Some(std::env::temp_dir())
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(xdg));
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(home).join(".cache"));
        }
        Some(std::env::temp_dir())
    }
}

#[must_use]
pub fn encode_cache_file(key: &PipelineCacheKey, payload: &[u8]) -> Vec<u8> {
    let payload_sha256 = sha256(payload);
    let mut out = Vec::with_capacity(CACHE_HEADER_BYTES + payload.len());
    out.extend_from_slice(&CACHE_MAGIC);
    out.extend_from_slice(&CACHE_FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&key.vendor_id.to_le_bytes());
    out.extend_from_slice(&key.device_id.to_le_bytes());
    out.extend_from_slice(&key.driver_version.to_le_bytes());
    out.extend_from_slice(&key.pipeline_cache_uuid);
    out.extend_from_slice(&key.spirv_sha256);
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(&payload_sha256);
    out.extend_from_slice(payload);
    out
}

#[must_use]
pub fn decode_cache_file(raw: &[u8], expected: &PipelineCacheKey) -> CacheLoadOutcome {
    if raw.len() < CACHE_HEADER_BYTES {
        return CacheLoadOutcome::Invalidated;
    }
    if raw[0..8] != CACHE_MAGIC {
        return CacheLoadOutcome::Invalidated;
    }
    let version = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
    if version != CACHE_FORMAT_VERSION {
        return CacheLoadOutcome::Invalidated;
    }
    let vendor_id = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]);
    let device_id = u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]);
    let driver_version = u32::from_le_bytes([raw[20], raw[21], raw[22], raw[23]]);
    if vendor_id != expected.vendor_id
        || device_id != expected.device_id
        || driver_version != expected.driver_version
    {
        return CacheLoadOutcome::Invalidated;
    }
    if raw[24..40] != expected.pipeline_cache_uuid {
        return CacheLoadOutcome::Invalidated;
    }
    if raw[40..72] != expected.spirv_sha256 {
        return CacheLoadOutcome::Invalidated;
    }
    let payload_len = u64::from_le_bytes([
        raw[72], raw[73], raw[74], raw[75], raw[76], raw[77], raw[78], raw[79],
    ]);
    let Ok(payload_len_usize) = usize::try_from(payload_len) else {
        return CacheLoadOutcome::Invalidated;
    };
    if payload_len_usize == 0 || payload_len_usize > MAX_CACHE_PAYLOAD_BYTES {
        return CacheLoadOutcome::Invalidated;
    }
    let payload = &raw[CACHE_HEADER_BYTES..];
    if payload.len() != payload_len_usize {
        return CacheLoadOutcome::Invalidated;
    }
    let expected_sha = &raw[80..112];
    if sha256(payload) != expected_sha {
        return CacheLoadOutcome::Invalidated;
    }
    CacheLoadOutcome::Hit(payload.to_vec())
}

#[must_use]
pub fn load_pipeline_cache_blob(path: &Path, expected: &PipelineCacheKey) -> CacheLoadOutcome {
    let raw = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return CacheLoadOutcome::Miss,
        Err(_) => return CacheLoadOutcome::Invalidated,
    };
    decode_cache_file(&raw, expected)
}

pub fn save_pipeline_cache_blob(
    path: &Path,
    key: &PipelineCacheKey,
    payload: &[u8],
) -> io::Result<bool> {
    if payload.is_empty() || payload.len() > MAX_CACHE_PAYLOAD_BYTES {
        return Ok(false);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)?;
    }

    let encoded = encode_cache_file(key, payload);
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("pipeline_cache.bin");
    let tmp_path = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));

    let write_res = (|| -> io::Result<()> {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(&encoded)?;
        file.sync_data()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(rename_err) = fs::rename(&tmp_path, path) {
        #[cfg(windows)]
        {
            let _ = fs::remove_file(path);
            if fs::rename(&tmp_path, path).is_ok() {
                return Ok(true);
            }
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(rename_err);
    }

    Ok(true)
}

pub fn remove_pipeline_cache_file(path: &Path) -> io::Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

#[must_use]
pub fn pipeline_cache_file_size(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .and_then(|meta| meta.is_file().then_some(meta.len()))
}

pub fn invalidate_pipeline_cache_with_guard(
    save_lock: &Mutex<()>,
    skip_flush: &AtomicBool,
    path: Option<&Path>,
) -> io::Result<bool> {
    let _save_guard = save_lock.lock().unwrap_or_else(|e| e.into_inner());
    skip_flush.store(true, Ordering::Release);
    match path {
        Some(cache_path) => remove_pipeline_cache_file(cache_path),
        None => Ok(false),
    }
}

pub fn flush_pipeline_cache_blob_with_guard(
    save_lock: &Mutex<()>,
    skip_flush: &AtomicBool,
    path: &Path,
    key: &PipelineCacheKey,
    payload: &[u8],
) -> io::Result<bool> {
    let _save_guard = save_lock.lock().unwrap_or_else(|e| e.into_inner());
    if skip_flush.load(Ordering::Acquire) {
        return Ok(false);
    }
    save_pipeline_cache_blob(path, key, payload)
}

#[derive(Clone, Debug)]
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

#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }

    fn sample_key() -> PipelineCacheKey {
        PipelineCacheKey {
            vendor_id: 0x10DE,
            device_id: 0x2684,
            driver_version: 5_608_100,
            pipeline_cache_uuid: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
            spirv_sha256: spirv_fingerprint(),
        }
    }

    #[test]
    fn sha256_matches_fips_180_4_vectors() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn spirv_fingerprint_is_non_zero_and_deterministic() {
        let fp1 = spirv_fingerprint();
        let fp2 = spirv_fingerprint();
        assert_eq!(fp1, fp2);
        assert_ne!(fp1, [0u8; 32]);
    }

    #[test]
    fn compile_time_spirv_fingerprint_matches_runtime_hash() {
        let mut hasher = Sha256::new();
        for module in crate::shader::all() {
            let name_bytes = module.name.as_bytes();
            hasher.update(&(name_bytes.len() as u64).to_le_bytes());
            hasher.update(name_bytes);
            hasher.update(&(module.spirv.len() as u64).to_le_bytes());
            hasher.update(module.spirv);
        }
        assert_eq!(spirv_fingerprint(), hasher.finalize());
    }

    #[test]
    fn default_pipeline_cache_path_uses_framework_neutral_namespace() {
        let path = default_pipeline_cache_path().expect("default cache path");
        let text = path.to_string_lossy();
        assert!(
            text.contains("unbound-ui"),
            "default cache path must live under unbound-ui namespace: {text}"
        );
        assert!(
            path.file_name().and_then(|n| n.to_str()) == Some("pipeline_cache.bin"),
            "unexpected file name: {text}"
        );
    }

    #[test]
    fn five_tuple_invalidation_rejects_any_dimension_change() {
        let key = sample_key();
        let payload = b"driver-compiled-pipeline-blob-v1";
        let encoded = encode_cache_file(&key, payload);
        assert_eq!(
            decode_cache_file(&encoded, &key),
            CacheLoadOutcome::Hit(payload.to_vec())
        );

        let mut k_vendor = key;
        k_vendor.vendor_id ^= 1;
        assert_eq!(
            decode_cache_file(&encoded, &k_vendor),
            CacheLoadOutcome::Invalidated
        );

        let mut k_device = key;
        k_device.device_id ^= 1;
        assert_eq!(
            decode_cache_file(&encoded, &k_device),
            CacheLoadOutcome::Invalidated
        );

        let mut k_driver = key;
        k_driver.driver_version += 1;
        assert_eq!(
            decode_cache_file(&encoded, &k_driver),
            CacheLoadOutcome::Invalidated
        );

        let mut k_uuid = key;
        k_uuid.pipeline_cache_uuid[7] ^= 0xFF;
        assert_eq!(
            decode_cache_file(&encoded, &k_uuid),
            CacheLoadOutcome::Invalidated
        );

        let mut k_spirv = key;
        k_spirv.spirv_sha256[31] ^= 0x01;
        assert_eq!(
            decode_cache_file(&encoded, &k_spirv),
            CacheLoadOutcome::Invalidated
        );
    }

    #[test]
    fn corrupted_or_truncated_blob_is_silently_invalidated() {
        let key = sample_key();
        let payload = b"0123456789abcdef-vulkan-cache-payload";
        let encoded = encode_cache_file(&key, payload);

        assert_eq!(
            decode_cache_file(&encoded[..CACHE_HEADER_BYTES - 1], &key),
            CacheLoadOutcome::Invalidated
        );
        assert_eq!(
            decode_cache_file(&encoded[..encoded.len() - 1], &key),
            CacheLoadOutcome::Invalidated
        );

        let mut bad_magic = encoded.clone();
        bad_magic[0] ^= 0xFF;
        assert_eq!(
            decode_cache_file(&bad_magic, &key),
            CacheLoadOutcome::Invalidated
        );

        let mut bad_payload = encoded;
        let last = bad_payload.len() - 1;
        bad_payload[last] ^= 0x80;
        assert_eq!(
            decode_cache_file(&bad_payload, &key),
            CacheLoadOutcome::Invalidated
        );
    }

    #[test]
    fn atomic_save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "unbound-gpu-pipeline-cache-test-{}",
            std::process::id()
        ));
        let path = dir.join("nested").join("cache.bin");
        let _ = fs::remove_dir_all(&dir);

        let key = sample_key();
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Miss
        );

        assert!(!save_pipeline_cache_blob(&path, &key, &[]).expect("empty save"));
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Miss
        );

        let blob1 = b"first-generation-pipeline-cache-data";
        assert!(save_pipeline_cache_blob(&path, &key, blob1).expect("save blob1"));
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Hit(blob1.to_vec())
        );

        let blob2 = b"second-generation-larger-pipeline-cache-data-xyz";
        assert!(save_pipeline_cache_blob(&path, &key, blob2).expect("save blob2"));
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Hit(blob2.to_vec())
        );

        fs::write(&path, b"corrupted-garbage").expect("corrupt file");
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Invalidated
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_and_size_helpers_handle_missing_and_existing_files() {
        let dir = std::env::temp_dir().join(format!(
            "unbound-gpu-pipeline-cache-fs-helpers-{}",
            std::process::id()
        ));
        let path = dir.join("pipeline_cache.bin");
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(pipeline_cache_file_size(&path), None);
        assert!(!remove_pipeline_cache_file(&path).expect("remove missing"));

        let key = sample_key();
        let payload = b"sample-pipeline-cache-payload-for-size";
        assert!(save_pipeline_cache_blob(&path, &key, payload).expect("save"));
        assert_eq!(
            pipeline_cache_file_size(&path),
            Some((CACHE_HEADER_BYTES + payload.len()) as u64)
        );

        assert!(remove_pipeline_cache_file(&path).expect("remove existing"));
        assert_eq!(pipeline_cache_file_size(&path), None);
        assert!(!remove_pipeline_cache_file(&path).expect("remove twice"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalidate_guard_blocks_subsequent_flush_without_resurrecting_file() {
        let dir = std::env::temp_dir().join(format!(
            "unbound-gpu-pipeline-cache-invalidate-guard-{}",
            std::process::id()
        ));
        let path = dir.join("pipeline_cache.bin");
        let _ = fs::remove_dir_all(&dir);

        let key = sample_key();
        let save_lock = Mutex::new(());
        let skip_flush = AtomicBool::new(false);

        let initial_blob = b"initial-pipeline-cache-generation";
        assert!(
            flush_pipeline_cache_blob_with_guard(
                &save_lock,
                &skip_flush,
                &path,
                &key,
                initial_blob
            )
            .expect("flush before invalidate")
        );
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Hit(initial_blob.to_vec())
        );

        assert!(
            invalidate_pipeline_cache_with_guard(&save_lock, &skip_flush, Some(&path))
                .expect("invalidate existing")
        );
        assert!(skip_flush.load(Ordering::Acquire));
        assert_eq!(pipeline_cache_file_size(&path), None);
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Miss
        );

        let stale_blob = b"stale-in-memory-pipeline-cache-data";
        assert!(
            !flush_pipeline_cache_blob_with_guard(&save_lock, &skip_flush, &path, &key, stale_blob)
                .expect("flush after invalidate")
        );
        assert_eq!(pipeline_cache_file_size(&path), None);
        assert_eq!(
            load_pipeline_cache_blob(&path, &key),
            CacheLoadOutcome::Miss
        );

        assert!(
            !invalidate_pipeline_cache_with_guard(&save_lock, &skip_flush, Some(&path))
                .expect("invalidate again")
        );
        assert!(skip_flush.load(Ordering::Acquire));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalidate_guard_with_no_path_still_sets_skip_flag() {
        let save_lock = Mutex::new(());
        let skip_flush = AtomicBool::new(false);
        assert!(
            !invalidate_pipeline_cache_with_guard(&save_lock, &skip_flush, None)
                .expect("invalidate without path")
        );
        assert!(skip_flush.load(Ordering::Acquire));
    }
}
