use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

pub const TOKEN_ENTROPY_BYTES: usize = 32;

const MAX_TOKEN_FILE_BYTES: u64 = 4096;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn generate_bearer_token() -> io::Result<String> {
    let mut bytes = [0u8; TOKEN_ENTROPY_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(format!("getrandom failed: {e}")))?;
    let mut hex_bytes = Vec::with_capacity(TOKEN_ENTROPY_BYTES * 2);
    for b in bytes {
        hex_bytes.push(HEX_LOWER[(b >> 4) as usize]);
        hex_bytes.push(HEX_LOWER[(b & 0x0f) as usize]);
    }
    String::from_utf8(hex_bytes).map_err(|e| io::Error::other(format!("utf8 encode failed: {e}")))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkExposureMode {
    #[default]
    LoopbackOnly,
    CrossDevice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportPeerKind {
    Tcp(u16),
    LocalIpc,
}

#[derive(Clone)]
pub struct TokenStore {
    token: Arc<RwLock<Option<String>>>,
    persist_path: Option<PathBuf>,
}

impl fmt::Debug for TokenStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenStore")
            .field("has_token", &self.has_token())
            .field("persist_path", &self.persist_path)
            .finish()
    }
}

impl TokenStore {
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            token: Arc::new(RwLock::new(None)),
            persist_path: None,
        }
    }

    #[must_use]
    pub fn with_token(token: impl Into<String>) -> Self {
        Self {
            token: Arc::new(RwLock::new(Some(token.into()))),
            persist_path: None,
        }
    }

    pub fn generate_ephemeral() -> io::Result<Self> {
        let token = generate_bearer_token()?;
        Ok(Self::with_token(token))
    }

    pub fn load_or_create(path: impl AsRef<Path>) -> io::Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        match fs::symlink_metadata(&path_buf) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "token path must be a regular file and not a symlink",
                    ));
                }
                let raw = read_bounded_token_file(&path_buf)?;
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    return Ok(Self {
                        token: Arc::new(RwLock::new(Some(trimmed.to_owned()))),
                        persist_path: Some(path_buf),
                    });
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }

        let token = generate_bearer_token()?;
        write_token_file(&path_buf, &token)?;
        Ok(Self {
            token: Arc::new(RwLock::new(Some(token))),
            persist_path: Some(path_buf),
        })
    }

    #[must_use]
    pub fn has_token(&self) -> bool {
        self.token
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_deref()
            .is_some_and(|t| !t.is_empty())
    }

    #[must_use]
    pub fn current_token(&self) -> Option<String> {
        self.token
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[must_use]
    pub fn persist_path(&self) -> Option<&Path> {
        self.persist_path.as_deref()
    }

    pub fn rotate(&self) -> io::Result<String> {
        let new_token = generate_bearer_token()?;
        let mut guard = self
            .token
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ref path) = self.persist_path {
            write_token_file(path, &new_token)?;
        }
        *guard = Some(new_token.clone());
        Ok(new_token)
    }

    pub fn set_token(&self, token: Option<String>) -> io::Result<()> {
        let mut guard = self
            .token
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ref path) = self.persist_path {
            match &token {
                Some(val) => write_token_file(path, val)?,
                None => remove_token_file(path)?,
            }
        }
        *guard = token;
        Ok(())
    }

    #[must_use]
    pub fn verify_authorization_header(
        &self,
        auth_header: Option<&str>,
        require_token: bool,
    ) -> bool {
        let guard = self
            .token
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(expected_token) = guard.as_deref().filter(|t| !t.is_empty()) else {
            return !require_token;
        };
        let Some(auth) = auth_header else {
            return false;
        };
        let Some(provided) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
        else {
            return false;
        };
        constant_time_eq(provided.trim().as_bytes(), expected_token.as_bytes())
    }
}

fn read_bounded_token_file(path: &Path) -> io::Result<String> {
    use std::io::Read as _;
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "token path must be a regular file",
        ));
    }
    if meta.len() > MAX_TOKEN_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "token file exceeds maximum allowed size",
        ));
    }
    let mut buf = Vec::with_capacity((meta.len() as usize).min(MAX_TOKEN_FILE_BYTES as usize));
    file.take(MAX_TOKEN_FILE_BYTES + 1).read_to_end(&mut buf)?;
    if (buf.len() as u64) > MAX_TOKEN_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "token file exceeds maximum allowed size",
        ));
    }
    String::from_utf8(buf).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "token file contains invalid UTF-8",
        )
    })
}

fn ensure_not_symlink_or_special(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "token path must be a regular file and not a symlink",
            ))
        }
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn write_token_file(path: &Path, token: &str) -> io::Result<()> {
    ensure_not_symlink_or_special(path)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "token path must be a regular file",
            ));
        }
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(token.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
    }
    #[cfg(not(unix))]
    {
        use std::io::Write as _;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        file.write_all(token.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
    }
    Ok(())
}

fn remove_token_file(path: &Path) -> io::Result<()> {
    ensure_not_symlink_or_special(path)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpAuthError {
    InvalidHost,
    DisallowedOrigin,
    Unauthorized,
}

impl HttpAuthError {
    #[must_use]
    pub const fn status_code(&self) -> u16 {
        match self {
            Self::InvalidHost | Self::DisallowedOrigin => 403,
            Self::Unauthorized => 401,
        }
    }

    #[must_use]
    pub const fn reason_phrase(&self) -> &'static str {
        match self {
            Self::InvalidHost | Self::DisallowedOrigin => "Forbidden",
            Self::Unauthorized => "Unauthorized",
        }
    }

    #[must_use]
    pub const fn message(&self) -> &'static str {
        match self {
            Self::InvalidHost => "invalid or missing Host header (DNS rebinding protection)",
            Self::DisallowedOrigin => "disallowed Origin header (cross-origin protection)",
            Self::Unauthorized => "missing or invalid Bearer token",
        }
    }
}

impl fmt::Display for HttpAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for HttpAuthError {}

#[derive(Clone, Debug)]
pub struct HttpAuthPolicy {
    pub exposure: NetworkExposureMode,
    pub require_token_on_loopback: bool,
    pub allowed_hosts: Vec<String>,
    pub allowed_origins: Vec<String>,
    pub token_store: TokenStore,
}

impl HttpAuthPolicy {
    #[must_use]
    pub fn loopback(token_store: TokenStore) -> Self {
        Self {
            exposure: NetworkExposureMode::LoopbackOnly,
            require_token_on_loopback: false,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            token_store,
        }
    }

    #[must_use]
    pub fn cross_device(
        token_store: TokenStore,
        allowed_hosts: Vec<String>,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            exposure: NetworkExposureMode::CrossDevice,
            require_token_on_loopback: false,
            allowed_hosts,
            allowed_origins,
            token_store,
        }
    }

    #[must_use]
    pub const fn with_require_token_on_loopback(mut self, required: bool) -> Self {
        self.require_token_on_loopback = required;
        self
    }

    pub fn validate_request(
        &self,
        peer: TransportPeerKind,
        host_header: Option<&str>,
        origin_header: Option<&str>,
        auth_header: Option<&str>,
    ) -> Result<(), HttpAuthError> {
        let host_ok = match (peer, self.exposure) {
            (TransportPeerKind::LocalIpc, _) => is_valid_ipc_host(host_header),
            (TransportPeerKind::Tcp(port), NetworkExposureMode::LoopbackOnly) => {
                is_valid_loopback_host(host_header, port)
            }
            (TransportPeerKind::Tcp(port), NetworkExposureMode::CrossDevice) => {
                is_host_allowed(host_header, &self.allowed_hosts, port)
            }
        };
        if !host_ok {
            return Err(HttpAuthError::InvalidHost);
        }

        if let Some(origin) = origin_header
            && !is_origin_allowed(origin, &self.allowed_origins)
        {
            return Err(HttpAuthError::DisallowedOrigin);
        }

        let require_token =
            self.exposure == NetworkExposureMode::CrossDevice || self.require_token_on_loopback;
        if !self
            .token_store
            .verify_authorization_header(auth_header, require_token)
        {
            return Err(HttpAuthError::Unauthorized);
        }

        Ok(())
    }
}

#[inline]
fn matches_canonical_u16_port(port_str: &str, expected_port: u16) -> bool {
    let bytes = port_str.as_bytes();
    if bytes.is_empty() || (bytes.len() > 1 && bytes[0] == b'0') {
        return false;
    }
    bytes.iter().all(u8::is_ascii_digit) && port_str.parse::<u16>().ok() == Some(expected_port)
}

#[must_use]
pub fn is_valid_loopback_host(host_header: Option<&str>, expected_port: u16) -> bool {
    let Some(raw) = host_header.map(str::trim) else {
        return false;
    };
    let (host_part, Some(port_part)) = split_host_and_port(raw) else {
        return false;
    };
    if !matches_canonical_u16_port(port_part, expected_port) {
        return false;
    }
    host_part == "127.0.0.1" || host_part.eq_ignore_ascii_case("localhost") || host_part == "[::1]"
}

#[must_use]
pub fn is_valid_ipc_host(host_header: Option<&str>) -> bool {
    let Some(raw) = host_header.map(str::trim).filter(|h| !h.is_empty()) else {
        return false;
    };
    if raw.bytes().any(|b| {
        b.is_ascii_control()
            || b.is_ascii_whitespace()
            || matches!(b, b'/' | b'\\' | b'@' | b'?' | b'#')
    }) {
        return false;
    }
    let (host_only, port_part) = split_host_and_port(raw);
    if let Some(port_str) = port_part {
        let bytes = port_str.as_bytes();
        if bytes.is_empty()
            || (bytes.len() > 1 && bytes[0] == b'0')
            || !bytes.iter().all(u8::is_ascii_digit)
            || port_str.parse::<u16>().is_err()
        {
            return false;
        }
    }
    host_only.eq_ignore_ascii_case("localhost")
        || host_only == "127.0.0.1"
        || host_only.eq_ignore_ascii_case("unbound-ipc")
}

#[must_use]
pub fn is_host_allowed(
    host_header: Option<&str>,
    allowed_hosts: &[String],
    expected_port: u16,
) -> bool {
    let Some(raw) = host_header.map(str::trim).filter(|h| !h.is_empty()) else {
        return false;
    };
    if raw
        .bytes()
        .any(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'\\' | b'@' | b'?' | b'#'))
    {
        return false;
    }

    let (host_part, port_part) = split_host_and_port(raw);
    if host_part.is_empty() {
        return false;
    }
    if let Some(port_str) = port_part {
        if !matches_canonical_u16_port(port_str, expected_port) {
            return false;
        }
    } else if expected_port != 80 && expected_port != 443 {
        return false;
    }

    if allowed_hosts.is_empty() {
        return true;
    }

    allowed_hosts.iter().any(|allowed| {
        let entry = allowed.trim();
        if entry.is_empty() {
            return false;
        }
        if entry.eq_ignore_ascii_case(raw) {
            return true;
        }
        let (allowed_host, allowed_port) = split_host_and_port(entry);
        allowed_port.is_none() && allowed_host.eq_ignore_ascii_case(host_part)
    })
}

fn split_host_and_port(raw: &str) -> (&str, Option<&str>) {
    if let Some(after_bracket) = raw.strip_prefix('[') {
        if let Some((v6_inner, rest)) = after_bracket.split_once(']') {
            let host = raw.get(..v6_inner.len() + 2).unwrap_or(raw);
            if rest.is_empty() {
                return (host, None);
            }
            if let Some(port) = rest.strip_prefix(':') {
                return (host, Some(port));
            }
            return ("", None);
        }
        return ("", None);
    }
    if let Some((host, port)) = raw.rsplit_once(':') {
        (host, Some(port))
    } else {
        (raw, None)
    }
}

#[must_use]
pub fn is_loopback_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    let bytes = trimmed.as_bytes();
    const SCHEME: &[u8] = b"http://";
    if bytes.len() <= SCHEME.len() || !bytes[..SCHEME.len()].eq_ignore_ascii_case(SCHEME) {
        return false;
    }
    let rest = &bytes[SCHEME.len()..];
    let port_part = if let Some(after) = rest.strip_prefix(b"127.0.0.1") {
        after
    } else if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case(b"localhost") {
        &rest[9..]
    } else if let Some(after) = rest.strip_prefix(b"[::1]") {
        after
    } else {
        return false;
    };
    if port_part.is_empty() {
        return true;
    }
    let Some(port_bytes) = port_part.strip_prefix(b":") else {
        return false;
    };
    !port_bytes.is_empty()
        && port_bytes.iter().all(u8::is_ascii_digit)
        && std::str::from_utf8(port_bytes)
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .is_some()
}

#[must_use]
pub fn is_origin_allowed(origin: &str, extra_allowed_origins: &[String]) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_loopback_origin(trimmed) {
        return true;
    }
    extra_allowed_origins
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(trimmed))
}
