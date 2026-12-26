use rustc_hash::{FxHashMap, FxHashSet};

pub const USER_SEPARATOR_PREFIX: &str = "user_sep:";

pub const USER_GROUP_PREFIX: &str = "user_grp:";

pub const ITEM_KEY_PREFIX: &str = "item:";

#[must_use]
pub fn is_user_separator_id(id: &str) -> bool {
    parse_user_separator_seq(id).is_some()
}

#[must_use]
pub fn is_user_group_id(id: &str) -> bool {
    parse_user_group_seq(id).is_some()
}

#[must_use]
pub fn is_user_node_id(id: &str) -> bool {
    id.starts_with(USER_SEPARATOR_PREFIX) || id.starts_with(USER_GROUP_PREFIX)
}

#[must_use]
pub fn parse_user_separator_seq(id: &str) -> Option<u64> {
    parse_prefixed_positive_seq(id, USER_SEPARATOR_PREFIX)
}

#[must_use]
pub fn parse_user_group_seq(id: &str) -> Option<u64> {
    parse_prefixed_positive_seq(id, USER_GROUP_PREFIX)
}

#[must_use]
pub fn format_user_separator_id(seq: u64) -> String {
    format!("{USER_SEPARATOR_PREFIX}{}", seq.max(1))
}

#[must_use]
pub fn format_user_group_id(seq: u64) -> String {
    format!("{USER_GROUP_PREFIX}{}", seq.max(1))
}

#[must_use]
pub fn derive_item_key(explicit_id: Option<&str>, fallback_id: &str) -> String {
    if let Some(raw) = explicit_id
        && !raw.is_empty()
    {
        return isolate_business_key(raw);
    }
    format!("{ITEM_KEY_PREFIX}{fallback_id}")
}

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

#[must_use]
pub fn isolate_business_key(raw: &str) -> String {
    if is_user_node_id(raw) {
        format!("{ITEM_KEY_PREFIX}{raw}")
    } else {
        raw.to_owned()
    }
}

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
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_separator_seq: 1,
            next_group_seq: 1,
        }
    }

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

    pub fn alloc_separator_id(&mut self) -> String {
        let seq = self.next_separator_seq.max(1);
        self.next_separator_seq = seq.saturating_add(1);
        format_user_separator_id(seq)
    }

    pub fn alloc_group_id(&mut self) -> String {
        let seq = self.next_group_seq.max(1);
        self.next_group_seq = seq.saturating_add(1);
        format_user_group_id(seq)
    }

    #[must_use]
    pub const fn next_separator_seq(&self) -> u64 {
        self.next_separator_seq
    }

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
