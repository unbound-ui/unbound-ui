//! 三档重置注册表（[`ResetRegistry`]）与死配置键守卫（[`DeadKeyGuard`]）。
//!
//! - 支持单项（[`ResetLevel::Item`]）、按域/模块（[`ResetLevel::Domain`]）与全量（[`ResetLevel::All`]）三档重置；
//! - 支持判定任意设置项或域是否偏离出厂默认值；
//! - 提供静态与单测级死配置键守卫，拦截悬空 Schema 定义（无绑定实现）与未注册孤儿键。

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schema::SettingSchemaRegistry;

/// 三档重置级别。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "level", rename_all = "snake_case")]
pub enum ResetLevel {
    /// 单项重置：仅将指定点分键名恢复为出厂默认值。
    Item {
        /// 设置项键名。
        key: String,
    },
    /// 按域重置：将该域（内置模块或宿主命名空间）内所有可重置项恢复为默认值。
    Domain {
        /// 域/模块标识。
        domain: String,
    },
    /// 全量重置：将所有已注册且允许重置的设置项恢复为出厂默认值。
    All,
}

/// 重置操作执行结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetOutcome {
    /// 实际发生值变更并被重置的键名列表。
    pub reset_keys: Vec<String>,
    /// 因 [`crate::schema::ResetScope`] 策略被跳过的键名列表。
    pub skipped_keys: Vec<String>,
}

impl ResetOutcome {
    /// 是否有任意键发生了实际复位。
    #[must_use]
    pub fn any_changed(&self) -> bool {
        !self.reset_keys.is_empty()
    }
}

/// 死配置键守卫审计报告。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeadKeyReport {
    /// 已在 Schema 注册但未在活键集合（`live_keys`）中出现的悬空定义。
    pub dangling_definitions: Vec<String>,
    /// 出现在活键集合或存储中但未在 Schema 注册的未声明孤儿键。
    pub unregistered_keys: Vec<String>,
}

impl DeadKeyReport {
    /// 是否完全洁净（零悬空定义且零未注册孤儿键）。
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.dangling_definitions.is_empty() && self.unregistered_keys.is_empty()
    }
}

/// 死配置键守卫（DeadKeyGuard）。
pub struct DeadKeyGuard;

impl DeadKeyGuard {
    /// 对比 Schema 注册表与实际活键集合（如已绑定的状态字段/扩展键），输出双向差异报告。
    #[must_use]
    pub fn audit<'a, I>(schema: &SettingSchemaRegistry, live_keys: I) -> DeadKeyReport
    where
        I: IntoIterator<Item = &'a str>,
    {
        let live_set: BTreeSet<&str> = live_keys.into_iter().collect();

        // `schema.all_keys()` 本身已按 BTreeMap 键字典序去重，无需再分配临时 BTreeSet。
        let dangling_definitions = schema
            .all_keys()
            .filter(|k| !live_set.contains(k))
            .map(str::to_owned)
            .collect();
        let unregistered_keys = live_set
            .iter()
            .copied()
            .filter(|k| !schema.contains(k))
            .map(str::to_owned)
            .collect();

        DeadKeyReport {
            dangling_definitions,
            unregistered_keys,
        }
    }
}

/// 三档重置注册表：维护受管活键集合、解析三档重置目标集合及非默认状态判定。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetRegistry {
    /// 显式登记为受管活键的集合（供 [`DeadKeyGuard`] 审计）。
    bound_keys: BTreeSet<String>,
}

impl ResetRegistry {
    /// 创建空重置注册表。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一个已绑定至状态源的活键。
    pub fn register_bound_key(&mut self, key: impl Into<String>) {
        self.bound_keys.insert(key.into());
    }

    /// 批量注册已绑定活键。
    pub fn register_bound_keys<I, S>(&mut self, keys: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for key in keys {
            self.bound_keys.insert(key.into());
        }
    }

    /// 移除绑定键。
    pub fn unregister_bound_key(&mut self, key: &str) -> bool {
        self.bound_keys.remove(key)
    }

    /// 返回所有已登记活键。
    pub fn bound_keys(&self) -> impl Iterator<Item = &str> {
        self.bound_keys.iter().map(String::as_str)
    }

    /// 执行死配置键审计（将已登记的 `bound_keys` 与 `schema` 交叉校验）。
    #[must_use]
    pub fn audit_dead_keys(&self, schema: &SettingSchemaRegistry) -> DeadKeyReport {
        DeadKeyGuard::audit(schema, self.bound_keys())
    }

    /// 根据三档重置级别与 Schema 策略，解析应重置与应跳过的键集合。
    #[must_use]
    pub fn plan_reset(
        &self,
        schema: &SettingSchemaRegistry,
        level: &ResetLevel,
    ) -> (Vec<String>, Vec<String>) {
        let mut to_reset = Vec::new();
        let mut skipped = Vec::new();

        match level {
            ResetLevel::Item { key } => {
                if let Some(def) = schema.get(key) {
                    if def.reset_scope.allows_item_reset() {
                        to_reset.push(def.id.clone());
                    } else {
                        skipped.push(def.id.clone());
                    }
                }
            }
            ResetLevel::Domain { domain } => {
                for def in schema.by_domain(domain) {
                    if def.reset_scope.allows_domain_or_all_reset() {
                        to_reset.push(def.id.clone());
                    } else {
                        skipped.push(def.id.clone());
                    }
                }
            }
            ResetLevel::All => {
                for def in schema.iter() {
                    if def.reset_scope.allows_domain_or_all_reset() {
                        to_reset.push(def.id.clone());
                    } else {
                        skipped.push(def.id.clone());
                    }
                }
            }
        }

        (to_reset, skipped)
    }

    /// 比较当前值与 Schema 默认值，判断是否偏离默认态。
    #[must_use]
    pub fn is_value_modified(
        schema: &SettingSchemaRegistry,
        key: &str,
        current_value: &Value,
    ) -> bool {
        schema
            .get(key)
            .is_some_and(|def| !json_values_equivalent(&def.default_value, current_value))
    }
}

/// 数值宽容等价判定（兼容 `1` 与 `1.0` 在 JSON 反序列化中的表示差异，同时保留 64 位整数精确语义）。
#[must_use]
pub fn json_values_equivalent(lhs: &Value, rhs: &Value) -> bool {
    if lhs == rhs {
        return true;
    }
    // 双整数优先精确比对，避免 > 2^53 的 64 位整数经 f64 转换后丢失精度而误判相等。
    if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (lhs.as_u64(), rhs.as_u64()) {
        return a == b;
    }
    if (lhs.is_i64() || lhs.is_u64()) && (rhs.is_i64() || rhs.is_u64()) {
        // 一正一负（如 i64 负值与 u64 正值）必然不等。
        return false;
    }
    if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
        return a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-6;
    }
    false
}
