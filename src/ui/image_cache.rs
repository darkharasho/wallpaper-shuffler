//! Bounded image cache for the gallery: like `RetainAllImageCache`, plus an LRU order so only
//! the thumbnails near the viewport stay decoded (a 1000-image library would otherwise hold
//! every decoded thumbnail, ~0.6 MB each, for the life of the window).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use gpui::{
    App, AppContext, Entity, ImageCache, ImageCacheError, ImageCacheItem, RenderImage, Resource,
    Window, hash,
};

/// Thumbnails kept decoded (about 28 MB of RGBA at 512x288).
pub const THUMB_CACHE_CAPACITY: usize = 48;

/// Recency order of cache keys; the pure part of the LRU.
#[derive(Debug, Default)]
pub struct LruOrder {
    capacity: usize,
    /// Least recently used first.
    order: VecDeque<u64>,
}

impl LruOrder {
    pub fn new(capacity: usize) -> Self {
        Self { capacity: capacity.max(1), order: VecDeque::new() }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
    }

    /// Marks `key` most recently used. Returns the key pushed out when the order is over
    /// capacity (never `key` itself).
    pub fn touch(&mut self, key: u64) -> Option<u64> {
        if let Some(pos) = self.order.iter().position(|k| *k == key) {
            if pos + 1 != self.order.len() {
                self.order.remove(pos);
                self.order.push_back(key);
            }
            return None;
        }
        self.order.push_back(key);
        if self.order.len() > self.capacity { self.order.pop_front() } else { None }
    }
}

pub struct LruImageCache {
    items: HashMap<u64, ImageCacheItem>,
    order: LruOrder,
}

impl LruImageCache {
    pub fn new(capacity: usize, cx: &mut App) -> Entity<Self> {
        let e = cx.new(|_| Self { items: HashMap::new(), order: LruOrder::new(capacity) });
        cx.observe_release(&e, |cache, cx| {
            for (_, item) in std::mem::take(&mut cache.items) {
                if let Some(Ok(image)) = item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        e
    }

    /// Never evict what one frame draws: the capacity follows the number of visible cards.
    pub fn ensure_capacity(&mut self, visible: usize) {
        self.order.set_capacity(THUMB_CACHE_CAPACITY.max(visible));
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl ImageCache for LruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let key = hash(resource);
        if let Some(old) = self.order.touch(key)
            && let Some(item) = self.items.remove(&old)
            && let Some(Ok(image)) = item.get()
        {
            cx.drop_image(image, Some(window));
        }
        self.items.entry(key).or_insert_with(|| ImageCacheItem::new(resource, cx)).use_image(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_least_recent() {
        let mut lru = LruOrder::new(2);
        assert_eq!(lru.touch(1), None);
        assert_eq!(lru.touch(2), None);
        assert_eq!(lru.touch(1), None);
        // 2 is now the least recently used.
        assert_eq!(lru.touch(3), Some(2));
        assert_eq!(lru.len(), 2);
        assert_eq!(lru.touch(2), Some(1));
    }

    #[test]
    fn lru_touch_existing_does_not_evict() {
        let mut lru = LruOrder::new(2);
        lru.touch(1);
        lru.touch(2);
        for _ in 0..5 {
            assert_eq!(lru.touch(2), None);
            assert_eq!(lru.touch(1), None);
        }
        assert_eq!(lru.len(), 2);
    }

    #[test]
    fn lru_capacity_grows_without_evicting() {
        let mut lru = LruOrder::new(1);
        lru.touch(1);
        lru.set_capacity(3);
        assert_eq!(lru.touch(2), None);
        assert_eq!(lru.touch(3), None);
        assert_eq!(lru.touch(4), Some(1));
    }
}
