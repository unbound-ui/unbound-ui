pub mod backend;
pub mod protocol;
pub mod runtime;

pub use backend::{DefaultInstallArtifactsBackend, InstallArtifactsBackend, InstallArtifactsError};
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
