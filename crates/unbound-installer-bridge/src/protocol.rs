//! 版本化安装产物维护协议（Protocol v1）编解码与前向兼容类型定义。
//!
//! 严格对齐 ADR-0135 跨仓 JSON 契约：
//! - 仅依赖 `std`、`serde`、`serde_json` 与 `unbound-settings` 纯内存模型；
//! - 所有反序列化结构体均默认忽略未知字段，并对未来新增的产物分类、交互形态与状态枚举提供优雅降级，
//!   确保未来 `unbound-installer` 新增扩展产物或字段时无需改动 `unbound-ui`。

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use unbound_i18n::LocalizedText;
use unbound_settings::{
    InstallArtifactCategory, InstallArtifactDescriptor, InstallArtifactKind,
    InstallArtifactOperation, InstallArtifactStatus, InstallScope,
};

/// 当前支持的安装产物维护 JSON 协议主版本号。
pub const ARTIFACTS_PROTOCOL_VERSION: u32 = 1;

/// 协议 JSON 载荷最大允许字节数（4 MiB），防止失控或恶意子进程触发 OOM。
pub const MAX_PROTOCOL_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// 单次查询快照允许的最大安装产物条目数。
pub const MAX_PROTOCOL_ARTIFACTS: usize = 512;

/// 单次批量变更计划或回执允许的最大操作条目数。
pub const MAX_PROTOCOL_OPERATIONS: usize = 512;

/// 单个安装产物稳定标识的最大允许字节长度。
pub const MAX_ARTIFACT_ID_LEN: usize = 256;

/// 校验安装产物标识是否合法：非空、非全空白、未超长，且不含控制字符或路径分隔符。
#[inline]
#[must_use]
pub(crate) fn is_valid_artifact_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && id.len() <= MAX_ARTIFACT_ID_LEN
        && !id.chars().any(|c| c.is_control() || c == '/' || c == '\\')
}

/// 安装目录下用于快速判定是否由 `unbound-installer` 安装的收据文件名。
pub const INSTALLER_RECEIPT_FILE_NAME: &str = ".unbound-installer-receipt.json";

/// 安装目录下维护代理（纯 Stub 卸载程序）的默认可执行文件名。
#[cfg(windows)]
pub const MAINTENANCE_STUB_FILE_NAME: &str = "uninstall.exe";

/// 安装目录下维护代理（纯 Stub 卸载程序）的默认可执行文件名。
#[cfg(not(windows))]
pub const MAINTENANCE_STUB_FILE_NAME: &str = "uninstall";

/// 协议编解码错误类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    /// JSON 语法错误或必需字段缺失/类型不匹配。
    InvalidJson(String),
    /// 协议主版本号不受当前桥接层支持。
    UnsupportedVersion {
        /// 当前桥接层期望的协议版本号。
        expected: u32,
        /// 远端维护代理实际返回的协议版本号。
        actual: u32,
    },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(detail) => write!(f, "invalid artifacts protocol JSON: {detail}"),
            Self::UnsupportedVersion { expected, actual } => write!(
                f,
                "unsupported artifacts protocol version {actual} (expected {expected})"
            ),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// 协议层单个安装产物描述符（对应 `artifacts query --json` 响应中的数组元素）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolArtifactDescriptor {
    /// 产物稳定唯一标识（如 `"shortcut.desktop"`、`"ext.custom_integration"`）。
    pub id: String,
    /// 所属分节分类（未知分类值前向降级为 [`InstallArtifactCategory::Maintenance`]）。
    #[serde(default, deserialize_with = "deserialize_category_lossy")]
    pub category: InstallArtifactCategory,
    /// 交互形态（未知形态值前向降级为 [`InstallArtifactKind::Action`]）。
    #[serde(default, deserialize_with = "deserialize_kind_lossy")]
    pub kind: InstallArtifactKind,
    /// 实时探测状态（未知状态值前向降级为 [`InstallArtifactStatus::Unavailable`]）。
    #[serde(default, deserialize_with = "deserialize_status_lossy")]
    pub state: InstallArtifactStatus,
    /// 是否为强制必选产物（为 `true` 时不可关闭，仅缺失或漂移时允许修复）。
    #[serde(default)]
    pub mandatory: bool,
    /// 修改该产物是否需要管理员提权。
    #[serde(default)]
    pub requires_elevation: bool,
    /// 可选已知内置多语言键（命中时 UI 优先使用内置 7 语种原生文案）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_i18n_key: Option<String>,
    /// 协议下发的兜底多语种标题映射（BCP-47 标签 → 文本，如 `{"en": "...", "zh-CN": "..."}`）。
    #[serde(default)]
    pub label: BTreeMap<String, String>,
    /// 协议下发的兜底多语种说明映射（BCP-47 标签 → 文本）。
    #[serde(default)]
    pub description: BTreeMap<String, String>,
}

impl ProtocolArtifactDescriptor {
    /// 转换为 `unbound-settings` Layer 1 纯内存 [`InstallArtifactDescriptor`]。
    #[must_use]
    pub fn to_settings_descriptor(&self) -> InstallArtifactDescriptor {
        InstallArtifactDescriptor {
            id: self.id.clone(),
            category: self.category,
            kind: self.kind,
            state: self.state,
            mandatory: self.mandatory,
            requires_elevation: self.requires_elevation,
            builtin_i18n_key: self.builtin_i18n_key.clone(),
            label: LocalizedText::from_tag_map(self.label.iter().map(|(k, v)| (k.as_str(), v))),
            description: LocalizedText::from_tag_map(
                self.description.iter().map(|(k, v)| (k.as_str(), v)),
            ),
        }
    }

    /// 按值消费并转换为 [`InstallArtifactDescriptor`]，消除 `id` 与 `builtin_i18n_key` 的冗余克隆。
    #[must_use]
    pub(crate) fn into_settings_descriptor(self) -> InstallArtifactDescriptor {
        let label = LocalizedText::from_tag_map(self.label.iter().map(|(k, v)| (k.as_str(), v)));
        let description =
            LocalizedText::from_tag_map(self.description.iter().map(|(k, v)| (k.as_str(), v)));
        InstallArtifactDescriptor {
            id: self.id,
            category: self.category,
            kind: self.kind,
            state: self.state,
            mandatory: self.mandatory,
            requires_elevation: self.requires_elevation,
            builtin_i18n_key: self.builtin_i18n_key,
            label,
            description,
        }
    }
}

/// `uninstall artifacts query --json` 的版本化响应载荷（`protocol_version = 1`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactsQueryResponse {
    /// 协议主版本号（当前固定为 `1`）。
    pub protocol_version: u32,
    /// 安装收据记录的应用唯一标识。
    #[serde(default)]
    pub app_id: String,
    /// 安装作用域（`per_user` / `per_machine`）。
    #[serde(default)]
    pub scope: InstallScope,
    /// 变更操作是否需要管理员提权。
    #[serde(default)]
    pub elevation_required: bool,
    /// 当前平台是否支持图形化提权（Windows 为 `true`，Linux `per_machine` 为 `false`）。
    #[serde(default)]
    pub elevation_supported: bool,
    /// 探测到的全部安装产物声明列表。
    #[serde(default)]
    pub artifacts: Vec<ProtocolArtifactDescriptor>,
    /// 可选只读终端维护命令提示（主要供 Linux `per_machine` 展示；缺省时由 UI 回退默认命令）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readonly_command_hint: Option<String>,
}

impl ArtifactsQueryResponse {
    /// 将协议快照中的全部产物转换为 `unbound-settings` 描述符列表。
    #[must_use]
    pub fn to_settings_descriptors(&self) -> Vec<InstallArtifactDescriptor> {
        self.artifacts
            .iter()
            .map(ProtocolArtifactDescriptor::to_settings_descriptor)
            .collect()
    }
}

/// 写入 `--plan-file` 的批量变更计划载荷（`protocol_version = 1`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactsApplyPlan {
    /// 协议主版本号（当前固定为 `1`）。
    pub protocol_version: u32,
    /// 有序待执行安装产物变更操作列表。
    pub operations: Vec<InstallArtifactOperation>,
}

impl ArtifactsApplyPlan {
    /// 构造 v1 版本的批量变更计划。
    #[must_use]
    pub fn v1(operations: Vec<InstallArtifactOperation>) -> Self {
        Self {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            operations,
        }
    }
}

/// 批量变更执行的整体状态码。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactsApplyStatus {
    /// 全部操作均成功应用或原本已满足目标状态。
    Ok,
    /// 部分操作成功、部分操作失败。
    Partial,
    /// 用户取消了操作系统管理员提权（如 Windows UAC 弹窗取消）。
    ElevationCancelled,
    /// 执行整体失败（如参数/收据/IO 错误或全部操作失败）。
    Failed,
}

/// 单条产物变更操作的执行结果枚举。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactOperationOutcome {
    /// 已成功变更产物状态。
    Applied,
    /// 产物原本即处于目标状态，无需改动。
    Unchanged,
    /// 该条操作执行失败。
    Failed,
}

/// 单条产物变更操作的详细回执条目。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactOperationResult {
    /// 目标产物稳定唯一标识。
    pub id: String,
    /// 该条操作的执行结果。
    pub outcome: ArtifactOperationOutcome,
    /// 执行完成后该产物的最新状态。
    #[serde(default, deserialize_with = "deserialize_status_lossy")]
    pub new_state: InstallArtifactStatus,
    /// 失败时的面向用户错误摘要（成功时为 `None`）。
    #[serde(default)]
    pub error: Option<String>,
}

/// 维护代理写入 `--result-file` 的批量执行结果载荷（`protocol_version = 1`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactsApplyResult {
    /// 协议主版本号（当前固定为 `1`）。
    pub protocol_version: u32,
    /// 本次批量执行的总体状态。
    pub status: ArtifactsApplyStatus,
    /// 逐条产物变更的执行结果列表。
    #[serde(default)]
    pub results: Vec<ArtifactOperationResult>,
    /// 执行完成后的最新全量产物快照（提权取消或前置失败时可为空）。
    #[serde(default)]
    pub snapshot: Option<ArtifactsQueryResponse>,
    /// 可选顶层附加说明或脱敏错误摘要。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn validate_query_response(response: &ArtifactsQueryResponse) -> Result<(), ProtocolError> {
    if response.protocol_version != ARTIFACTS_PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            expected: ARTIFACTS_PROTOCOL_VERSION,
            actual: response.protocol_version,
        });
    }
    if response.artifacts.len() > MAX_PROTOCOL_ARTIFACTS {
        return Err(ProtocolError::InvalidJson(format!(
            "artifacts count {} exceeds limit {MAX_PROTOCOL_ARTIFACTS}",
            response.artifacts.len()
        )));
    }
    for artifact in &response.artifacts {
        if !is_valid_artifact_id(&artifact.id) {
            return Err(ProtocolError::InvalidJson(
                "artifact descriptor contains invalid id".to_owned(),
            ));
        }
    }
    Ok(())
}

/// 解析并校验 `artifacts query --json` 响应文本（未知字段自动前向忽略）。
///
/// # Errors
/// 当载荷超出 [`MAX_PROTOCOL_PAYLOAD_BYTES`]、JSON 语法无效、必需字段类型不合法、
/// 产物列表超限/含非法标识或 `protocol_version != 1` 时返回 [`ProtocolError`]。
pub fn decode_query_response(raw: &str) -> Result<ArtifactsQueryResponse, ProtocolError> {
    if raw.len() > MAX_PROTOCOL_PAYLOAD_BYTES {
        return Err(ProtocolError::InvalidJson(format!(
            "query response payload ({} bytes) exceeds limit {MAX_PROTOCOL_PAYLOAD_BYTES}",
            raw.len()
        )));
    }
    let response: ArtifactsQueryResponse =
        serde_json::from_str(raw).map_err(|err| ProtocolError::InvalidJson(err.to_string()))?;
    validate_query_response(&response)?;
    Ok(response)
}

/// 将 [`ArtifactsApplyPlan`] 编码为标准协议 v1 JSON 文本。
///
/// # Errors
/// 当 `plan.protocol_version != 1`、操作列表超限/含非法标识或序列化失败时返回 [`ProtocolError`]。
pub fn encode_apply_plan(plan: &ArtifactsApplyPlan) -> Result<String, ProtocolError> {
    if plan.protocol_version != ARTIFACTS_PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            expected: ARTIFACTS_PROTOCOL_VERSION,
            actual: plan.protocol_version,
        });
    }
    if plan.operations.len() > MAX_PROTOCOL_OPERATIONS {
        return Err(ProtocolError::InvalidJson(format!(
            "apply plan operations count {} exceeds limit {MAX_PROTOCOL_OPERATIONS}",
            plan.operations.len()
        )));
    }
    for op in &plan.operations {
        if !is_valid_artifact_id(&op.id) {
            return Err(ProtocolError::InvalidJson(
                "apply plan contains invalid artifact id".to_owned(),
            ));
        }
    }
    serde_json::to_string_pretty(plan).map_err(|err| ProtocolError::InvalidJson(err.to_string()))
}

/// 解析并校验 `artifacts apply` 结果 JSON 文本（未知字段自动前向忽略）。
///
/// # Errors
/// 当载荷超限、JSON 语法无效、协议版本号不受支持、结果条目非法或内嵌 `snapshot` 校验失败时返回 [`ProtocolError`]。
pub fn decode_apply_result(raw: &str) -> Result<ArtifactsApplyResult, ProtocolError> {
    if raw.len() > MAX_PROTOCOL_PAYLOAD_BYTES {
        return Err(ProtocolError::InvalidJson(format!(
            "apply result payload ({} bytes) exceeds limit {MAX_PROTOCOL_PAYLOAD_BYTES}",
            raw.len()
        )));
    }
    let result: ArtifactsApplyResult =
        serde_json::from_str(raw).map_err(|err| ProtocolError::InvalidJson(err.to_string()))?;
    if result.protocol_version != ARTIFACTS_PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            expected: ARTIFACTS_PROTOCOL_VERSION,
            actual: result.protocol_version,
        });
    }
    if result.results.len() > MAX_PROTOCOL_OPERATIONS {
        return Err(ProtocolError::InvalidJson(format!(
            "apply results count {} exceeds limit {MAX_PROTOCOL_OPERATIONS}",
            result.results.len()
        )));
    }
    for item in &result.results {
        if !is_valid_artifact_id(&item.id) {
            return Err(ProtocolError::InvalidJson(
                "apply result item contains invalid artifact id".to_owned(),
            ));
        }
    }
    if let Some(ref snapshot) = result.snapshot {
        validate_query_response(snapshot)?;
    }
    Ok(result)
}

fn deserialize_category_lossy<'de, D>(deserializer: D) -> Result<InstallArtifactCategory, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Cow::<'de, str>::deserialize(deserializer)?;
    Ok(match raw.as_ref() {
        "shortcuts" => InstallArtifactCategory::Shortcuts,
        "system_integration" => InstallArtifactCategory::SystemIntegration,
        "maintenance" => InstallArtifactCategory::Maintenance,
        _ => InstallArtifactCategory::Maintenance,
    })
}

fn deserialize_kind_lossy<'de, D>(deserializer: D) -> Result<InstallArtifactKind, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Cow::<'de, str>::deserialize(deserializer)?;
    Ok(match raw.as_ref() {
        "toggle" => InstallArtifactKind::Toggle,
        "action" => InstallArtifactKind::Action,
        _ => InstallArtifactKind::Action,
    })
}

fn deserialize_status_lossy<'de, D>(deserializer: D) -> Result<InstallArtifactStatus, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Cow::<'de, str>::deserialize(deserializer)?;
    Ok(match raw.as_ref() {
        "present" => InstallArtifactStatus::Present,
        "missing" => InstallArtifactStatus::Missing,
        "drifted" => InstallArtifactStatus::Drifted,
        "unavailable" => InstallArtifactStatus::Unavailable,
        _ => InstallArtifactStatus::Unavailable,
    })
}
