use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnknownFieldEntry {
    pub path: String,
    pub value: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UnknownFieldsReport {
    entries: BTreeMap<String, Value>,
    warning_acknowledged: bool,
}

impl UnknownFieldsReport {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, path: impl Into<String>, value: Value) {
        self.entries.insert(path.into(), value);
    }

    #[must_use]
    pub fn has_unknown_fields(&self) -> bool {
        !self.entries.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn should_warn_first_time(&self) -> bool {
        self.has_unknown_fields() && !self.warning_acknowledged
    }

    pub fn acknowledge_warning(&mut self) {
        self.warning_acknowledged = true;
    }

    pub fn reset_warning_state(&mut self) {
        self.warning_acknowledged = false;
    }

    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Value> {
        self.entries.get(path)
    }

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

    #[must_use]
    pub fn paths(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.warning_acknowledged = false;
    }

    pub fn merge_into(&self, root: &mut Map<String, Value>) {
        for (path, value) in &self.entries {
            insert_dotted_path_if_absent(root, path, value.clone());
        }
    }
}

#[must_use]
pub fn scan_unknown_fields(
    input: &Value,
    reference: &Value,
    opaque_map_prefixes: &BTreeSet<&str>,
) -> UnknownFieldsReport {
    let mut report = UnknownFieldsReport::new();
    if let (Some(in_obj), Some(ref_obj)) = (input.as_object(), reference.as_object()) {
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
            return;
        }
    }
}
