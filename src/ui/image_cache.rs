//! Bounded image cache for the gallery: like `RetainAllImageCache`, plus an LRU order so only
//! the thumbnails near the viewport stay decoded (a 1000-image library would otherwise hold
//! every decoded thumbnail, ~0.6 MB each, for the life of the window).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, ImageCache, ImageCacheError, RenderImage, Resource, WeakEntity, Window, hash,
};

/// Initial capacity; `configure` sets it to the built cards plus one row.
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

    /// Every key, least recent first.
    pub fn keys(&self) -> Vec<u64> {
        self.order.iter().copied().collect()
    }

    /// Returns the keys pushed out by a smaller capacity (least recent first).
    pub fn set_capacity(&mut self, capacity: usize) -> Vec<u64> {
        self.capacity = capacity.max(1);
        let mut out = Vec::new();
        while self.order.len() > self.capacity {
            out.extend(self.order.pop_front());
        }
        out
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

/// Decoded size for a thumbnail box `logical_w` wide (16:9): physical pixels, the width rounded
/// up to a multiple of 16 so small layout changes keep their entries.
pub fn target_size(logical_w: f32, scale: f32) -> (u32, u32) {
    let w = ((logical_w * scale).ceil().max(1.0) as u32).div_ceil(16) * 16;
    (w, (w * 9).div_ceil(16))
}

enum Entry {
    Loading,
    Ready(Arc<RenderImage>),
    /// The file could not be decoded; the card keeps its placeholder.
    Failed,
}

/// Thumbnails decoded off-thread at the size they are shown (`target`), kept in LRU order.
/// `load` answers `None` while a decode is running and notifies the asking view when it ends.
pub struct LruImageCache {
    me: WeakEntity<Self>,
    entries: HashMap<u64, Entry>,
    order: LruOrder,
    target: (u32, u32),
}

impl LruImageCache {
    pub fn new(capacity: usize, cx: &mut App) -> Entity<Self> {
        let e = cx.new(|cx: &mut Context<Self>| Self {
            me: cx.weak_entity(),
            entries: HashMap::new(),
            order: LruOrder::new(capacity),
            target: (512, 288),
        });
        cx.observe_release(&e, |cache, cx| {
            for (_, entry) in std::mem::take(&mut cache.entries) {
                if let Entry::Ready(image) = entry {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        e
    }

    fn drop_entry(&mut self, key: u64, window: &mut Window, cx: &mut App) {
        if let Some(Entry::Ready(image)) = self.entries.remove(&key) {
            cx.drop_image(image, Some(window));
        }
    }

    /// The decoded size and the number of images to keep: the cards built this frame plus one
    /// row. A new size drops every entry (they were decoded for the old one).
    pub fn configure(&mut self, target: (u32, u32), capacity: usize, window: &mut Window, cx: &mut App) {
        if target != self.target {
            self.target = target;
            self.order = LruOrder::new(self.order.capacity());
            for (_, entry) in std::mem::take(&mut self.entries) {
                if let Entry::Ready(image) = entry {
                    cx.drop_image(image, Some(window));
                }
            }
        }
        for key in self.order.set_capacity(capacity) {
            self.drop_entry(key, window, cx);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Decodes `path` and scales it to cover `w` x `h` (never above the source), as BGRA.
fn decode_cover(path: &Path, (w, h): (u32, u32)) -> Result<RenderImage, String> {
    let img = image::open(path).map_err(|e| e.to_string())?;
    let img = if w >= img.width() && h >= img.height() {
        img
    } else {
        img.resize_to_fill(w, h, image::imageops::FilterType::Triangle)
    };
    let mut rgba = img.into_rgba8();
    for p in rgba.pixels_mut() {
        p.0.swap(0, 2);
    }
    Ok(RenderImage::new(vec![image::Frame::new(rgba)]))
}

impl ImageCache for LruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let Resource::Path(path) = resource else { return None };
        let target = self.target;
        let key = hash(&(path, target));
        if let Some(old) = self.order.touch(key) {
            self.drop_entry(old, window, cx);
        }
        match self.entries.get(&key) {
            Some(Entry::Ready(image)) => return Some(Ok(image.clone())),
            Some(_) => return None,
            None => {}
        }
        self.entries.insert(key, Entry::Loading);
        let path: PathBuf = path.to_path_buf();
        let view = window.current_view();
        let me = self.me.clone();
        let decode = cx.background_spawn(async move { decode_cover(&path, target) });
        cx.spawn(async move |cx| {
            let result = decode.await;
            let _ = me.update(cx, |c, _| {
                // Evicted or reconfigured while decoding: drop the result.
                if matches!(c.entries.get(&key), Some(Entry::Loading)) {
                    c.entries.insert(
                        key,
                        match result {
                            Ok(img) => Entry::Ready(Arc::new(img)),
                            Err(e) => {
                                eprintln!("wallpaper-shuffler: thumbnail decode failed: {e}");
                                Entry::Failed
                            }
                        },
                    );
                }
            });
            cx.update(|cx| cx.notify(view));
        })
        .detach();
        None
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
    fn lru_shrinking_capacity_evicts_least_recent() {
        let mut lru = LruOrder::new(4);
        for k in 1..=4 {
            lru.touch(k);
        }
        lru.touch(1);
        // Order is now 2, 3, 4, 1: shrinking to 2 pushes out 2 then 3.
        assert_eq!(lru.set_capacity(2), vec![2, 3]);
        assert_eq!(lru.len(), 2);
        assert_eq!(lru.set_capacity(5), Vec::<u64>::new());
    }

    #[test]
    fn target_is_quantised_up_and_keeps_16_9() {
        assert_eq!(target_size(226.0, 1.0), (240, 135));
        assert_eq!(target_size(224.0, 1.0), (224, 126));
        assert_eq!(target_size(226.0, 2.0), (464, 261));
        // The same card width in a slightly wider card gives the same entry size.
        assert_eq!(target_size(226.0, 1.0), target_size(231.0, 1.0));
    }

    #[test]
    fn lru_capacity_grows_without_evicting() {
        let mut lru = LruOrder::new(1);
        lru.touch(1);
        assert!(lru.set_capacity(3).is_empty());
        assert_eq!(lru.touch(2), None);
        assert_eq!(lru.touch(3), None);
        assert_eq!(lru.touch(4), Some(1));
    }
}
