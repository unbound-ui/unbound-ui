#![cfg_attr(
    all(not(test), not(all(windows, feature = "backend-directwrite"))),
    expect(
        dead_code,
        reason = "DirectWrite guard helpers are invoked on Windows builds and cross-platform unit tests"
    )
)]

//! DirectWrite 光栅化尺寸上限、乘法溢出保护与有界格式缓存。
//!
//! 本模块保持平台无关（不依赖 Windows COM 绑定），使 Linux 与 Windows
//! 均可直接执行全部边界单测，同时由 `directwrite.rs` 在 Windows 侧直接复用。

use core::hash::Hash;

use rustc_hash::FxHashMap;

/// 单字形光栅化边长硬上限（像素），低于单页图集尺寸 `2048px`，防止异常字号触发 OOM。
pub const MAX_GLYPH_RASTER_DIM: u32 = 1024;

/// 全局 `IDWriteTextFormat` 缓存最大条目数，防止连续无级缩放场景下缓存无限增长。
pub const MAX_TEXT_FORMAT_CACHE_ENTRIES: usize = 256;

/// 校验单字形光栅化尺寸与字节缓冲长度，防范超大分配与乘法溢出。
///
/// - 空矩形（`width == 0 || height == 0`）返回 `Some(0)`；
/// - 任一边超过 [`MAX_GLYPH_RASTER_DIM`] 或 `width * height * bytes_per_pixel` 溢出时返回 `None`。
#[inline]
#[must_use]
pub(crate) fn checked_glyph_buffer_len(
    width: u32,
    height: u32,
    bytes_per_pixel: usize,
) -> Option<usize> {
    if width == 0 || height == 0 {
        return Some(0);
    }
    if width > MAX_GLYPH_RASTER_DIM || height > MAX_GLYPH_RASTER_DIM {
        return None;
    }
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(bytes_per_pixel)
}

/// 具备确定性最近最少使用（LRU）淘汰策略的有界键值缓存。
pub(crate) struct BoundedLruCache<K, V> {
    max_entries: usize,
    clock: u64,
    entries: FxHashMap<K, (u64, V)>,
}

impl<K, V> BoundedLruCache<K, V>
where
    K: Eq + Hash + Clone,
{
    /// 创建容量上限为 `max_entries` 的有界缓存。
    #[must_use]
    pub(crate) fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            clock: 0,
            entries: FxHashMap::default(),
        }
    }

    /// 返回当前已缓存的条目数量。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// 检查键是否已在缓存中。
    #[must_use]
    pub(crate) fn contains_key(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// 按键读取条目并刷新其访问时钟，使热点条目免于被优先淘汰。
    pub(crate) fn get_touch(&mut self, key: &K) -> Option<&V> {
        let next_tick = self.next_tick();
        if let Some((last_used, value)) = self.entries.get_mut(key) {
            *last_used = next_tick;
            Some(value)
        } else {
            None
        }
    }

    /// 插入或覆盖条目；当缓存已满且插入新键时，淘汰最久未访问的条目。
    pub(crate) fn insert(&mut self, key: K, value: V) {
        if self.max_entries == 0 {
            return;
        }
        let next_tick = self.next_tick();
        if let Some(slot) = self.entries.get_mut(&key) {
            *slot = (next_tick, value);
            return;
        }
        while self.entries.len() >= self.max_entries {
            let Some(coldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (last_used, _))| *last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.entries.remove(&coldest_key);
        }
        self.entries.insert(key, (next_tick, value));
    }

    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_glyph_buffer_len_accepts_valid_and_empty_bounds() {
        assert_eq!(checked_glyph_buffer_len(0, 0, 1), Some(0));
        assert_eq!(checked_glyph_buffer_len(0, 64, 4), Some(0));
        assert_eq!(checked_glyph_buffer_len(64, 0, 1), Some(0));
        assert_eq!(checked_glyph_buffer_len(32, 48, 1), Some(32 * 48));
        assert_eq!(checked_glyph_buffer_len(32, 48, 4), Some(32 * 48 * 4));
        assert_eq!(
            checked_glyph_buffer_len(MAX_GLYPH_RASTER_DIM, MAX_GLYPH_RASTER_DIM, 1),
            Some((MAX_GLYPH_RASTER_DIM as usize) * (MAX_GLYPH_RASTER_DIM as usize))
        );
    }

    #[test]
    fn checked_glyph_buffer_len_rejects_oversized_and_overflow() {
        assert_eq!(
            checked_glyph_buffer_len(MAX_GLYPH_RASTER_DIM + 1, 16, 1),
            None
        );
        assert_eq!(
            checked_glyph_buffer_len(16, MAX_GLYPH_RASTER_DIM + 1, 1),
            None
        );
        assert_eq!(checked_glyph_buffer_len(u32::MAX, u32::MAX, 4), None);
        assert_eq!(checked_glyph_buffer_len(64, 64, usize::MAX), None);
    }

    #[test]
    fn bounded_lru_cache_evicts_least_recently_used_entry() {
        let mut cache = BoundedLruCache::new(3);
        cache.insert("a", 1);
        cache.insert("b", 2);
        cache.insert("c", 3);
        assert_eq!(cache.len(), 3);

        // 命中 "a" 后，"b" 成为最久未访问条目。
        assert_eq!(cache.get_touch(&"a"), Some(&1));

        cache.insert("d", 4);
        assert_eq!(cache.len(), 3);
        assert!(cache.contains_key(&"a"));
        assert!(!cache.contains_key(&"b"));
        assert!(cache.contains_key(&"c"));
        assert!(cache.contains_key(&"d"));
    }

    #[test]
    fn bounded_lru_cache_caps_growth_under_continuous_zoom_sizes() {
        let mut cache = BoundedLruCache::new(MAX_TEXT_FORMAT_CACHE_ENTRIES);
        for step in 0..(MAX_TEXT_FORMAT_CACHE_ENTRIES * 3) {
            let font_size = 10.0_f32 + (step as f32) * 0.05;
            cache.insert(
                ("Segoe UI".to_owned(), 400_u16, false, font_size.to_bits()),
                step,
            );
            assert!(cache.len() <= MAX_TEXT_FORMAT_CACHE_ENTRIES);
        }
        assert_eq!(cache.len(), MAX_TEXT_FORMAT_CACHE_ENTRIES);
    }
}
