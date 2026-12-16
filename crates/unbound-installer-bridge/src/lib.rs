//! `unbound-installer-bridge` —— 零重依赖的安装产物维护协议客户端与设置中心运行时桥接层。
//!
//! 严格遵循 ADR-0062 / ADR-0089 / ADR-0135：
//! - 仅依赖标准库、`serde`、`serde_json` 与 `unbound-settings`（零 Win32 FFI、零网络库、与
//!   `updater` feature 完全解耦，严禁依赖任何 `unbound-installer` crate）；
//! - 启动探测在独立后台线程对 `exe_dir/.unbound-installer-receipt.json` 执行单次 `metadata()`
//!   检查，不存在时零子进程立即隐身；
//! - 通过 [`InstallArtifactsBackend`] 接缝支持 100% 离线确定性测试与展示沙箱隔离。

pub mod backend;
pub mod protocol;
pub mod runtime;

pub use backend::{
    DefaultInstallArtifactsBackend, InstallArtifactsBackend, InstallArtifactsError,
};
pub use protocol::{
    ARTIFACTS_PROTOCOL_VERSION, ArtifactOperationOutcome, ArtifactOperationResult,
    ArtifactsApplyPlan, ArtifactsApplyResult, ArtifactsApplyStatus, ArtifactsQueryResponse,
    INSTALLER_RECEIPT_FILE_NAME, MAINTENANCE_STUB_FILE_NAME, ProtocolArtifactDescriptor,
    ProtocolError, decode_apply_result, decode_query_response, encode_apply_plan,
};
pub use runtime::{
    InstallArtifactsBridgeOutcome, InstallArtifactsConfig, InstallArtifactsRuntime,
    InstallArtifactsSettingsBridge, WakeCallback,
};
