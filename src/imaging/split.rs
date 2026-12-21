use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitOutput {
    pub left: PathBuf,
    pub right: PathBuf,
}

type Rect = (u32, u32, u32, u32);

pub fn crop_rects(width: u32, height: u32) -> Result<(Rect, Rect), String> {
    if width < 2 || height < 1 {
        return Err("Unable to determine image dimensions".to_string());
    }
    let left_width = width / 2;
    let right_width = width - left_width;
    Ok((
        (0, 0, left_width, height),
        (left_width, 0, right_width, height),
    ))
}

/// Splits `source` into left/right halves written as PNGs in `cache_dir`.
/// EXIF orientation is deliberately ignored (`magick -crop` does not auto-orient).
pub fn split_wallpaper(
    source: &Path,
    cache_dir: &Path,
    stamp_ms: i64,
) -> Result<SplitOutput, String> {
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("Unable to create cache dir: {e}"))?;
    let img = image::ImageReader::open(source)
        .map_err(|e| format!("Unable to read image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Unable to read image: {e}"))?
        .decode()
        .map_err(|e| format!("Unable to read image: {e}"))?;
    let ((lx, ly, lw, lh), (rx, ry, rw, rh)) = crop_rects(img.width(), img.height())?;
    let left = cache_dir.join(format!("left-{stamp_ms}.png"));
    let right = cache_dir.join(format!("right-{stamp_ms}.png"));
    img.crop_imm(lx, ly, lw, lh)
        .save(&left)
        .map_err(|e| format!("Unable to write {}: {e}", left.display()))?;
    img.crop_imm(rx, ry, rw, rh)
        .save(&right)
        .map_err(|e| format!("Unable to write {}: {e}", right.display()))?;
    Ok(SplitOutput { left, right })
}

/// Deletes every `*.png` directly in `cache_dir` that is not in `keep`. Errors are ignored.
pub fn cleanup_generated(cache_dir: &Path, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_png = entry.file_name().to_string_lossy().ends_with(".png");
        if is_png && !keep.contains(&path) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::testutil::write_jpeg_with_orientation;

    #[test]
    fn crop_math_odd_width() {
        assert_eq!(
            crop_rects(5121, 1440).unwrap(),
            ((0, 0, 2560, 1440), (2560, 0, 2561, 1440))
        );
    }

    #[test]
    fn split_rejects_one_pixel_wide() {
        assert_eq!(
            crop_rects(1, 10).unwrap_err(),
            "Unable to determine image dimensions"
        );
        assert_eq!(
            crop_rects(10, 0).unwrap_err(),
            "Unable to determine image dimensions"
        );
    }

    #[test]
    fn split_writes_two_pngs() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.png");
        let mut img = image::RgbImage::new(6, 2);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = if x < 3 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            };
        }
        img.save(&src).unwrap();
        let out = split_wallpaper(&src, dir.path(), 123).unwrap();
        assert_eq!(out.left, dir.path().join("left-123.png"));
        assert_eq!(out.right, dir.path().join("right-123.png"));
        let l = image::open(&out.left).unwrap().to_rgb8();
        let r = image::open(&out.right).unwrap().to_rgb8();
        assert_eq!(l.dimensions(), (3, 2));
        assert_eq!(r.dimensions(), (3, 2));
        assert!(l.pixels().all(|p| p.0 == [255, 0, 0]));
        assert!(r.pixels().all(|p| p.0 == [0, 0, 255]));
    }

    #[test]
    fn split_ignores_exif_orientation() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("o.jpg");
        write_jpeg_with_orientation(&src, 40, 20, 6);
        let out = split_wallpaper(&src, dir.path(), 1).unwrap();
        assert_eq!(
            image::open(&out.left).unwrap().to_rgb8().dimensions(),
            (20, 20)
        );
        assert_eq!(
            image::open(&out.right).unwrap().to_rgb8().dimensions(),
            (20, 20)
        );
    }

    #[test]
    fn split_rejects_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("bad.png");
        std::fs::write(&src, "not an image").unwrap();
        let err = split_wallpaper(&src, dir.path(), 1).unwrap_err();
        assert!(err.starts_with("Unable to read image: "), "{err}");
    }

    #[test]
    fn cleanup_keeps_only_current_pngs() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for f in [
            "left-1.png",
            "right-1.png",
            "left-2.png",
            "active-state.json",
        ] {
            std::fs::write(p.join(f), "x").unwrap();
        }
        std::fs::create_dir(p.join("thumbnails")).unwrap();
        cleanup_generated(p, &[p.join("left-2.png")]);
        let mut names: Vec<String> = std::fs::read_dir(p)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["active-state.json", "left-2.png", "thumbnails"]);
    }
}
