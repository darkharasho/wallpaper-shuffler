//! Native image work replacing the v2.2.0 ImageMagick calls.

pub mod split;
pub mod thumbs;

pub use split::{SplitOutput, cleanup_generated, crop_rects, split_wallpaper};
pub use thumbs::{THUMB_MAX, THUMB_QUALITY, generate_thumbnail};

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::Path;

    /// Writes a JPEG of `w`x`h` and splices in an APP1 Exif segment with the given orientation.
    pub fn write_jpeg_with_orientation(path: &Path, w: u32, h: u32, orientation: u16) {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30]));
        let mut plain = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut plain, 90)
            .encode_image(&img)
            .unwrap();
        let mut tiff: Vec<u8> = b"MM\0*\0\0\0\x08".to_vec();
        tiff.extend_from_slice(&[0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1]);
        tiff.extend_from_slice(&orientation.to_be_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let len = (app1.len() + 2) as u16;
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&app1);
        out.extend_from_slice(&plain[2..]);
        std::fs::write(path, out).unwrap();
    }
}
