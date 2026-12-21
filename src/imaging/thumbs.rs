use image::ImageDecoder;
use std::path::Path;

pub const THUMB_MAX: (u32, u32) = (512, 288);
pub const THUMB_QUALITY: u8 = 82;

/// Equivalent of `magick src -auto-orient -thumbnail 512x288 -strip -quality 82 dest`.
pub fn generate_thumbnail(source: &Path, dest: &Path) -> Result<(), String> {
    let mut decoder = image::ImageReader::open(source)
        .map_err(|e| format!("Unable to read image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Unable to read image: {e}"))?
        .into_decoder()
        .map_err(|e| format!("Unable to read image: {e}"))?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("Unable to read image: {e}"))?;
    img.apply_orientation(orientation);
    let rgb = img.thumbnail(THUMB_MAX.0, THUMB_MAX.1).to_rgb8();

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Unable to create thumbnail dir: {e}"))?;
    }
    let mut tmp_name = dest.as_os_str().to_owned();
    tmp_name.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp_name);
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut writer = std::io::BufWriter::new(file);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, THUMB_QUALITY)
            .encode_image(&rgb)
            .map_err(|e| e.to_string())?;
        std::io::Write::flush(&mut writer).map_err(|e| e.to_string())?;
        drop(writer);
        std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Unable to write thumbnail: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::testutil::write_jpeg_with_orientation;

    fn dims(p: &Path) -> (u32, u32) {
        image::open(p).unwrap().to_rgb8().dimensions()
    }

    #[test]
    fn thumbnail_fits_512x288_and_auto_orients() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.png");
        image::RgbImage::new(1024, 1024).save(&a).unwrap();
        let ta = dir.path().join("ta.jpg");
        generate_thumbnail(&a, &ta).unwrap();
        assert_eq!(dims(&ta), (288, 288));

        let b = dir.path().join("b.png");
        image::RgbImage::new(2048, 576).save(&b).unwrap();
        let tb = dir.path().join("tb.jpg");
        generate_thumbnail(&b, &tb).unwrap();
        assert_eq!(dims(&tb), (512, 144));

        let c = dir.path().join("c.jpg");
        write_jpeg_with_orientation(&c, 200, 100, 6);
        let tc = dir.path().join("tc.jpg");
        generate_thumbnail(&c, &tc).unwrap();
        let (w, h) = dims(&tc);
        assert!(h > w, "expected portrait, got {w}x{h}");
    }

    #[test]
    fn thumbnail_failure_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.png");
        std::fs::write(&bad, "not an image").unwrap();
        let dest = dir.path().join("out.jpg");
        assert!(generate_thumbnail(&bad, &dest).is_err());
        assert!(!dest.exists());
        assert!(!dir.path().join("out.jpg.tmp").exists());
    }
}
