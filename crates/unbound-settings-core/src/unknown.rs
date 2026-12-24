//! 未知字段扫描器与无损保留报告（[`UnknownFieldsReport`]）。
//!
//! 当配置文件包含当前版本不认识的字段（例如降级运行、手工注释扩展或插件卸载遗留）时：
//! - 扫描并记录每个未知字段的点分路径与原始 JSON 值；
//! - 触发一次性告警信号（`should_warn_first_time` / `acknowledge_warning`）；
//! - 在重新序列化写回时将未知字段无损合并回原路径，避免静默丢弃用户数据。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 单条未知字段记录。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnknownFieldEntry {
    /// 点分字段路径（如 `"appearance.future_glow"` 或 `"legacy_root_key"`）。
    pub path: String,
    /// 原始 JSON 值（无损保留）。
    pub value: Value,
}

/// 未知字段扫描报告与首次告警状态。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UnknownFieldsReport {
    /// 按点分路径排序的未知字段映射表。
    entries: BTreeMap<String, Value>,
    /// 用户/界面是否已确认过首次未知字段告警。
    warning_acknowledged: bool,
}

impl UnknownFieldsReport {
    /// 创建空的未知字段报告。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录一条未知字段。
    pub fn record(&mut self, path: impl Into<String>, value: Value) {
        self.entries.insert(path.into(), value);
    }

    /// 是否存在任意未知字段。
    #[must_use]
    pub fn has_unknown_fields(&self) -> bool {
        !self.entries.is_empty()
    }

    /// 未知字段数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 是否应触发首次未知字段告警（存在未知字段且尚未确认）。
    #[must_use]
    pub fn should_warn_first_time(&self) -> bool {
        self.has_unknown_fields() && !self.warning_acknowledged
    }

    /// 标记首次未知字段告警已被展示/确认。
    pub fn acknowledge_warning(&mut self) {
        self.warning_acknowledged = true;
    }

    /// 重置告警确认状态。
    pub fn reset_warning_state(&mut self) {
        self.warning_acknowledged = false;
    }

    /// 按路径查询保留的未知字段值。
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Value> {
        self.entries.get(path)
    }

    /// 返回全部未知字段条目列表（按路径确定性排序）。
    #[must_use]
    pub fn entries(&self) -> Vec<UnknownFieldEntry> {
        self.entries
            .iter()
            .map(|(path, value)| UnknownFieldEntry {
                path: path.clone(),
                value: value.clone(),
            })
            .collect()
    }

    /// 返回未知字段路径集合。
    #[must_use]
    pub fn paths(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// 清空已记录的未知字段。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.warning_acknowledged = false;
    }

    /// 将保留的未知字段无损合并回目标 JSON 对象（不覆盖已存在的已知字段）。
    pub fn merge_into(&self, root: &mut Map<String, Value>) {
        for (path, value) in &self.entries {
            insert_dotted_path_if_absent(root, path, value.clone());
        }
    }
}

/// 递归对比输入 JSON 与期望结构模板，扫描全部未知字段。
///
/// - `input`：来自外部反序列化的原始 JSON 对象；
/// - `reference`：由当前已知强类型结构序列化得到的参考 JSON 对象；
/// - `opaque_map_prefixes`：内容键名本身是动态用户数据的前缀路径（例如 `"extensions"`、
///   `"prompts_and_behavior.remembered_decisions"`、`"shortcuts.custom_bindings"`、
///   `"mcp.custom_tiers"`、`"system_and_permissions.granted_permissions"`），
///   这些路径下的任意子键均视为合法动态数据而非未知字段。
#[must_use]
pub fn scan_unknown_fields(
    input: &Value,
    reference: &Value,
    opaque_map_prefixes: &BTreeSet<&str>,
) -> UnknownFieldsReport {
    let mut report = UnknownFieldsReport::new();
    if let (Some(in_obj), Some(ref_obj)) = (input.as_object(), reference.as_object()) {
        // 复用单一路径缓冲区，仅在实际命中未知字段时才分配路径字符串。
        let mut path_buf = String::with_capacity(64);
        scan_object_recursive(
            &mut path_buf,
            in_obj,
            ref_obj,
            opaque_map_prefixes,
            &mut report,
        );
    }
    report
}

fn scan_object_recursive(
    path_buf: &mut String,
    input: &Map<String, Value>,
    reference: &Map<String, Value>,
    opaque_map_prefixes: &BTreeSet<&str>,
    report: &mut UnknownFieldsReport,
) {
    let prev_len = path_buf.len();
    for (key, in_val) in input {
        if prev_len > 0 {
            path_buf.push('.');
        }
        path_buf.push_str(key);

        if !opaque_map_prefixes.contains(path_buf.as_str()) {
            match reference.get(key) {
                None => {
                    report.record(path_buf.clone(), in_val.clone());
                }
                Some(ref_val) => {
                    if let (Some(in_child), Some(ref_child)) =
                        (in_val.as_object(), ref_val.as_object())
                    {
                        scan_object_recursive(
                            path_buf,
                            in_child,
                            ref_child,
                            opaque_map_prefixes,
                            report,
                        );
                    }
                }
            }
        }

        path_buf.truncate(prev_len);
    }
}

fn insert_dotted_path_if_absent(root: &mut Map<String, Value>, dotted_path: &str, value: Value) {
    let mut segments = dotted_path.split('.').peekable();
    let mut current = root;

    while let Some(segment) = segments.next() {
        if segment.is_empty() {
            return;
        }
        if segments.peek().is_none() {
            current.entry(segment.to_owned()).or_insert(value);
            return;
        }
        let next_entry = current
            .entry(segment.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(obj) = next_entry.as_object_mut() {
            current = obj;
        } else {
            // 中间路径已为非对象值，为避免破坏已知字段跳过合并。
            return;
        }
    }
}
