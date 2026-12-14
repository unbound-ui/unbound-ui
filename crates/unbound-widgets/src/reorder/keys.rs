//! 确定性排序键派生与用户自定义节点命名空间隔离。
//!
//! 业务控件条目与用户自定义节点（分隔线、分组）严格分属独立命名空间：
//! - 用户自定义分隔线固定采用单调递增前缀 `user_sep:{n}`；
//! - 用户自定义分组固定采用单调递增前缀 `user_grp:{n}`；
//! - 业务项若未显式提供 `persist_id`，则按确定性规则派生，并在重名时按出现顺序追加 `#2`、`#3` 消歧，
//!   同时强制避免落入用户节点命名空间。

use rustc_hash::{FxHashMap, FxHashSet};

/// 用户自定义分隔线稳定键前缀。
pub const USER_SEPARATOR_PREFIX: &str = "user_sep:";

/// 用户自定义分组稳定键前缀。
pub const USER_GROUP_PREFIX: &str = "user_grp:";

/// 业务条目默认键前缀（用于 `NavigationViewItem`、`ToolbarItem` 等默认派生与命名空间避让）。
pub const ITEM_KEY_PREFIX: &str = "item:";

/// 判断给定键是否属于用户自定义分隔线命名空间（`user_sep:{n}`，其中 `n` 为正整数）。
#[must_use]
pub fn is_user_separator_id(id: &str) -> bool {
    parse_user_separator_seq(id).is_some()
}

/// 判断给定键是否属于用户自定义分组命名空间（`user_grp:{n}`，其中 `n` 为正整数）。
#[must_use]
pub fn is_user_group_id(id: &str) -> bool {
    parse_user_group_seq(id).is_some()
}

/// 判断给定键是否落入任意用户自定义节点保留前缀（`user_sep:` 或 `user_grp:`）。
#[must_use]
pub fn is_user_node_id(id: &str) -> bool {
    id.starts_with(USER_SEPARATOR_PREFIX) || id.starts_with(USER_GROUP_PREFIX)
}

/// 解析用户自定义分隔线键中的单调序号（仅接受规范十进制正整数，拒绝前导零或负号）。
#[must_use]
pub fn parse_user_separator_seq(id: &str) -> Option<u64> {
    parse_prefixed_positive_seq(id, USER_SEPARATOR_PREFIX)
}

/// 解析用户自定义分组键中的单调序号（仅接受规范十进制正整数，拒绝前导零或负号）。
#[must_use]
pub fn parse_user_group_seq(id: &str) -> Option<u64> {
    parse_prefixed_positive_seq(id, USER_GROUP_PREFIX)
}

/// 格式化用户自定义分隔线稳定键（序号自动保底为 `>= 1`）。
#[must_use]
pub fn format_user_separator_id(seq: u64) -> String {
    format!("{USER_SEPARATOR_PREFIX}{}", seq.max(1))
}

/// 格式化用户自定义分组稳定键（序号自动保底为 `>= 1`）。
#[must_use]
pub fn format_user_group_id(seq: u64) -> String {
    format!("{USER_GROUP_PREFIX}{}", seq.max(1))
}

/// 为具备固有稳定 ID 的业务条目（如 `NavigationViewItem`、`ToolbarItem`）派生确定性键。
///
/// - 若显式提供了非空 `explicit_id`，优先采用该键（若其误触用户节点保留前缀，自动加 `item:` 避让）；
/// - 否则使用 `item:{fallback_id}`。
#[must_use]
pub fn derive_item_key(explicit_id: Option<&str>, fallback_id: &str) -> String {
    if let Some(raw) = explicit_id
        && !raw.is_empty()
    {
        return isolate_business_key(raw);
    }
    format!("{ITEM_KEY_PREFIX}{fallback_id}")
}

/// 为一组按标题/标签回退的业务条目（如 `ColumnHeaderSpec`、`ListBoxItem`）派生确定性消歧键序列。
///
/// - 优先采用每项显式提供的非空 `persist_id`，否则回退到 `fallback_label`；
/// - 若结果误触用户节点保留前缀（`user_sep:` / `user_grp:`），自动添加 `item:` 前缀隔离；
/// - 当多条目的基键重复时，首次保留原基键，后续按出现顺序追加 `#2`、`#3`……（若带后缀仍冲突则继续递增）。
#[must_use]
pub fn derive_disambiguated_keys<'a, I>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = (Option<&'a str>, &'a str)>,
{
    let mut base_counts: FxHashMap<String, usize> = FxHashMap::default();
    let mut used_keys: FxHashSet<String> = FxHashSet::default();
    let mut result = Vec::new();

    for (explicit_id, fallback_label) in items {
        let raw = explicit_id
            .filter(|id| !id.is_empty())
            .unwrap_or(fallback_label);
        let base = isolate_business_key(raw);

        let count = base_counts.entry(base.clone()).or_insert(0);
        *count = count.saturating_add(1);

        let candidate = if *count == 1 && !used_keys.contains(&base) {
            base
        } else {
            let mut suffix = (*count).max(2);
            loop {
                let next = format!("{base}#{suffix}");
                if !used_keys.contains(&next) {
                    break next;
                }
                suffix = suffix.saturating_add(1);
            }
        };

        used_keys.insert(candidate.clone());
        result.push(candidate);
    }

    result
}

/// 确保业务键绝不落入 `user_sep:` / `user_grp:` 保留命名空间。
#[must_use]
pub fn isolate_business_key(raw: &str) -> String {
    if is_user_node_id(raw) {
        format!("{ITEM_KEY_PREFIX}{raw}")
    } else {
        raw.to_owned()
    }
}

/// 单调递增的用户节点 ID 分配器，确保新分配的 `user_sep:{n}` 与 `user_grp:{n}` 绝不与既有节点碰撞。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserNodeIdAllocator {
    next_separator_seq: u64,
    next_group_seq: u64,
}

impl Default for UserNodeIdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl UserNodeIdAllocator {
    /// 创建一个从 `1` 开始递增的新分配器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_separator_seq: 1,
            next_group_seq: 1,
        }
    }

    /// 吸收一个已有节点 ID，推进对应命名空间的下一次分配序号。
    pub fn observe_id(&mut self, id: &str) {
        if let Some(seq) = parse_user_separator_seq(id) {
            let next = seq.saturating_add(1);
            if next > self.next_separator_seq {
                self.next_separator_seq = next;
            }
        } else if let Some(seq) = parse_user_group_seq(id) {
            let next = seq.saturating_add(1);
            if next > self.next_group_seq {
                self.next_group_seq = next;
            }
        }
    }

    /// 分配下一个单调递增的用户分隔线 ID（`user_sep:{n}`）。
    pub fn alloc_separator_id(&mut self) -> String {
        let seq = self.next_separator_seq.max(1);
        self.next_separator_seq = seq.saturating_add(1);
        format_user_separator_id(seq)
    }

    /// 分配下一个单调递增的用户分组 ID（`user_grp:{n}`）。
    pub fn alloc_group_id(&mut self) -> String {
        let seq = self.next_group_seq.max(1);
        self.next_group_seq = seq.saturating_add(1);
        format_user_group_id(seq)
    }

    /// 查看下一次将分配的用户分隔线序号。
    #[must_use]
    pub const fn next_separator_seq(&self) -> u64 {
        self.next_separator_seq
    }

    /// 查看下一次将分配的用户分组序号。
    #[must_use]
    pub const fn next_group_seq(&self) -> u64 {
        self.next_group_seq
    }
}

fn parse_prefixed_positive_seq(id: &str, prefix: &str) -> Option<u64> {
    let rest = id.strip_prefix(prefix)?;
    if rest.is_empty() || rest.starts_with('0') || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seq = rest.parse::<u64>().ok()?;
    (seq >= 1).then_some(seq)
}
