//! Library scan, sort, filter and thumbnail cache key (mirrors main.js).

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use icu_collator::options::CollatorOptions;
use icu_collator::{Collator, CollatorBorrowed};
use sha1::{Digest, Sha1};

use super::config::SortMode;

pub const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "bmp", "gif"];

#[derive(Debug, Clone, PartialEq)]
pub struct WallpaperItem {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// Milliseconds since the epoch, like Node's `mtimeMs`.
    pub modified_at: f64,
    /// Some when the cached thumbnail exists.
    pub thumb: Option<PathBuf>,
}

static COLLATOR: LazyLock<CollatorBorrowed<'static>> =
    LazyLock::new(|| Collator::try_new(Default::default(), CollatorOptions::default()).unwrap());

pub fn compare_names(a: &str, b: &str) -> Ordering {
    COLLATOR.compare(a, b)
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn thumbnail_path(thumb_dir: &Path, source: &Path, modified_at: f64) -> PathBuf {
    let key = format!(
        "{}|{}",
        source.to_string_lossy(),
        modified_at.floor() as i64
    );
    let digest = Sha1::digest(key.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    thumb_dir.join(format!("{hex}.jpg"))
}

pub fn scan(dir: &Path, thumb_dir: &Path) -> Vec<WallpaperItem> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let path = entry.path();
        if !is_image(&path) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let modified_at = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as f64 * 1000.0 + f64::from(d.subsec_nanos()) / 1e6)
            .unwrap_or(0.0);
        let thumb = thumbnail_path(thumb_dir, &path, modified_at);
        items.push(WallpaperItem {
            name: entry.file_name().to_string_lossy().into_owned(),
            path,
            size: meta.len(),
            modified_at,
            thumb: thumb.exists().then_some(thumb),
        });
    }
    items
}

pub fn sort(items: &mut [WallpaperItem], mode: SortMode) {
    let by_time = |a: &WallpaperItem, b: &WallpaperItem| {
        a.modified_at
            .partial_cmp(&b.modified_at)
            .unwrap_or(Ordering::Equal)
    };
    match mode {
        SortMode::NameAsc => items.sort_by(|a, b| compare_names(&a.name, &b.name)),
        SortMode::NameDesc => items.sort_by(|a, b| compare_names(&b.name, &a.name)),
        SortMode::Newest => {
            items.sort_by(|a, b| by_time(b, a).then_with(|| compare_names(&a.name, &b.name)))
        }
        SortMode::Oldest => {
            items.sort_by(|a, b| by_time(a, b).then_with(|| compare_names(&a.name, &b.name)))
        }
    }
}

pub fn filter<'a>(items: &'a [WallpaperItem], query: &str) -> Vec<&'a WallpaperItem> {
    let q = query.trim().to_lowercase();
    items
        .iter()
        .filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn item(name: &str, t: f64) -> WallpaperItem {
        WallpaperItem {
            name: name.into(),
            path: PathBuf::from(name),
            size: 0,
            modified_at: t,
            thumb: None,
        }
    }

    #[test]
    fn scan_filters_like_electron() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        for f in ["a.JPG", "b.jpeg", "c.txt", ".jpg"] {
            fs::write(p.join(f), b"x").unwrap();
        }
        fs::create_dir(p.join("sub")).unwrap();
        fs::write(p.join("sub/in.png"), b"x").unwrap();
        std::os::unix::fs::symlink(p.join("a.JPG"), p.join("link.png")).unwrap();
        let names: BTreeSet<String> = scan(p, Path::new("/nonexistent"))
            .into_iter()
            .map(|i| i.name)
            .collect();
        assert_eq!(
            names,
            BTreeSet::from(["a.JPG".to_string(), "b.jpeg".to_string()])
        );
    }

    #[test]
    fn scan_missing_dir_is_empty() {
        assert!(scan(Path::new("/definitely/not/here"), Path::new("/t")).is_empty());
    }

    #[test]
    fn name_sort_matches_locale_compare() {
        let names = [
            "b.jpg", "A.jpg", "a_b.jpg", "a-b.jpg", "a.jpg", "a10.jpg", "a2.jpg", "Ä.jpg",
            "a b.jpg", "Z.jpg",
        ];
        let expected = [
            "a b.jpg", "a_b.jpg", "a-b.jpg", "a.jpg", "A.jpg", "Ä.jpg", "a10.jpg", "a2.jpg",
            "b.jpg", "Z.jpg",
        ];
        let mut items: Vec<_> = names.iter().map(|n| item(n, 0.0)).collect();
        sort(&mut items, SortMode::NameAsc);
        let got: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(got, expected);
        sort(&mut items, SortMode::NameDesc);
        let got: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        let mut rev = expected.to_vec();
        rev.reverse();
        assert_eq!(got, rev);
    }

    #[test]
    fn newest_oldest_tie_break_by_name() {
        let mut items = vec![
            item("b.jpg", 5.0),
            item("a.jpg", 5.0),
            item("c.jpg", 9.0),
            item("d.jpg", 1.0),
        ];
        sort(&mut items, SortMode::Newest);
        let got: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(got, ["c.jpg", "a.jpg", "b.jpg", "d.jpg"]);
        sort(&mut items, SortMode::Oldest);
        let got: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(got, ["d.jpg", "a.jpg", "b.jpg", "c.jpg"]);
    }

    #[test]
    fn filter_trims_and_lowercases() {
        let items = vec![item("Big_Sunset.png", 0.0), item("other.png", 0.0)];
        let r = filter(&items, "  SUNSET ");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, "Big_Sunset.png");
        assert_eq!(filter(&items, "   ").len(), 2);
        assert_eq!(filter(&items, "").len(), 2);
    }

    #[test]
    fn thumbnail_hash_matches_node() {
        let p = thumbnail_path(
            Path::new("/t"),
            Path::new("/home/u/Pictures/Wallpapers/a b.jpg"),
            1700000000123.9,
        );
        assert_eq!(
            p,
            PathBuf::from("/t/53edc9afe676a10db94146101b61685d11e84e43.jpg")
        );
    }

    #[test]
    fn scan_sets_thumb_only_if_cached() {
        let d = tempfile::tempdir().unwrap();
        let t = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.png"), b"x").unwrap();
        fs::write(d.path().join("b.png"), b"x").unwrap();
        let first = scan(d.path(), t.path());
        let a = first.iter().find(|i| i.name == "a.png").unwrap();
        let tp = thumbnail_path(t.path(), &a.path, a.modified_at);
        fs::write(&tp, b"j").unwrap();
        let second = scan(d.path(), t.path());
        for i in second {
            if i.name == "a.png" {
                assert_eq!(i.thumb, Some(tp.clone()));
            } else {
                assert_eq!(i.thumb, None);
            }
        }
    }
}
