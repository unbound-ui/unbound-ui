//! 框架级敏感字段脱敏导入/导出（[`redact_document_value`] / [`ExportOptions`] / [`ImportStrategy`]）。
//!
//! 导出设置快照用于分享、诊断或跨设备同步时，强制依据 [`SettingSchemaRegistry`] 中的
//! `sensitive: true` 标记剥离或掩码替换密码、Bearer Token 等敏感凭据；
//! 导入时默认保留本机现有敏感凭据，绝不用脱敏占位符覆盖真实密钥。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::schema::SettingSchemaRegistry;

/// 敏感字段脱敏占位符（当导出模式为 [`ExportRedactionMode::MaskPlaceholder`] 时写入）。
pub const REDACTION_SENTINEL: &str = "***REDACTED***";

/// 导出脱敏模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportRedactionMode {
    /// 从导出文档中彻底删除敏感字段（默认最安全）。
    #[default]
    Strip,
    /// 将敏感字段替换为 [`REDACTION_SENTINEL`] 占位符（保留字段结构以便阅读）。
    MaskPlaceholder,
}

/// 导出配置选项。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportOptions {
    /// 脱敏处理模式。
    pub redaction_mode: ExportRedactionMode,
    /// 是否在导出时附带保留的未知字段（默认 `false`，导出洁净快照）。
    pub include_unknown_fields: bool,
    /// 可选：仅导出指定域列表（为空表示全量导出）。
    pub filter_domains: Vec<String>,
}

/// 导出结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ExportResult {
    /// 脱敏后的 JSON 文档。
    pub document: Value,
    /// 被脱敏剥离或掩码替换的敏感键路径列表。
    pub redacted_keys: Vec<String>,
}

/// 导入敏感字段处理策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSecretPolicy {
    /// 保留本机已有敏感值，忽略导入文档中的敏感字段与脱敏占位符（默认最安全）。
    #[default]
    PreserveLocalSecrets,
    /// 仅当导入文档提供了非空且非占位符的显式新值时才覆盖本机敏感字段。
    OverwriteIfExplicitNonEmpty,
}

/// 导入配置策略。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportStrategy {
    /// 敏感字段处理策略。
    pub secret_policy: ImportSecretPolicy,
    /// 可选：仅导入指定域（为空表示全部域）。
    pub filter_domains: Vec<String>,
}

/// 导入执行报告。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// 成功写入/更新的键名列表。
    pub applied_keys: Vec<String>,
    /// 被 Schema 自动钳制为合法边界值的键名列表。
    pub clamped_keys: Vec<String>,
    /// 因敏感策略被跳过的键名列表。
    pub skipped_sensitive_keys: Vec<String>,
    /// 校验失败而被拒绝的键名与原因。
    pub rejected_keys: Vec<(String, String)>,
}

/// 对 JSON 配置文档执行敏感字段脱敏处理。
#[must_use]
pub fn redact_document_value(
    mut doc: Value,
    schema: &SettingSchemaRegistry,
    mode: ExportRedactionMode,
) -> ExportResult {
    let mut redacted_keys = Vec::new();

    if let Some(root) = doc.as_object_mut() {
        // `schema.sensitive_keys()` 本身按 BTreeMap 字典序唯一输出，直接迭代无需临时 BTreeSet。
        for path in schema.sensitive_keys() {
            let mut touched = apply_redaction_at_path(root, path, mode);
            // 若该敏感键位于扩展命名空间（`extensions.<ns>.<field>`），同时尝试在 `extensions` 下脱敏。
            if !touched && let Some(ext) = root.get_mut("extensions").and_then(Value::as_object_mut)
            {
                touched = apply_redaction_at_path(ext, path, mode);
            }
            if touched {
                redacted_keys.push(path.to_owned());
            }
        }
    }

    ExportResult {
        document: doc,
        redacted_keys,
    }
}

/// 判断一个值是否为脱敏占位符或空敏感值。
#[must_use]
pub fn is_redacted_or_empty_secret(val: &Value) -> bool {
    match val {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty() || s == REDACTION_SENTINEL,
        _ => false,
    }
}

fn apply_redaction_at_path(
    root: &mut Map<String, Value>,
    dotted_path: &str,
    mode: ExportRedactionMode,
) -> bool {
    let mut segments = dotted_path.split('.').peekable();
    let mut current = root;

    while let Some(seg) = segments.next() {
        if seg.is_empty() {
            return false;
        }
        if segments.peek().is_none() {
            match mode {
                ExportRedactionMode::Strip => return current.remove(seg).is_some(),
                ExportRedactionMode::MaskPlaceholder => {
                    if let Some(slot) = current.get_mut(seg) {
                        *slot = Value::String(REDACTION_SENTINEL.to_owned());
                        return true;
                    }
                    return false;
                }
            }
        }
        match current.get_mut(seg).and_then(Value::as_object_mut) {
            Some(next_obj) => current = next_obj,
            None => return false,
        }
    }
    false
}
