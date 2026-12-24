//! Images attached to messages (docs/adr/0014-images-in-chats.md): checked, scaled down and
//! kept as JPEG files in `images\`, named by their content, each with a thumbnail.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage};
use sha2::{Digest, Sha256};

use crate::atomic;

/// Images one message may carry.
pub const MAX_IMAGES: usize = 8;
/// The largest file the app opens as an image.
pub const MAX_IMAGE_BYTES: u64 = 30 * 1024 * 1024;
/// The longest side of what is kept and sent; vision encoders resize to less than this.
const MAX_SIDE: u32 = 1536;
const THUMB_SIDE: u32 = 320;
/// What decoding may allocate: a 80-megapixel photo, and no bomb that claims more.
const MAX_DECODED: u64 = 320 * 1024 * 1024;
const MAX_SIDE_IN: u32 = 16_384;
const QUALITY: u8 = 90;
const THUMB_QUALITY: u8 = 80;

/// An image kept for a message: `<sha256>.jpg` in `images\`, and its size in pixels.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageFile {
    pub file: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("it cannot be read: {0}")]
    Unreadable(io::Error),
    #[error("it is larger than {} MB", MAX_IMAGE_BYTES / 1024 / 1024)]
    TooLarge,
    #[error("it is not a PNG, JPEG, WebP, GIF or BMP image")]
    NotAnImage,
    #[error("it has too many pixels to open")]
    TooManyPixels,
    #[error("the image is damaged")]
    Damaged,
    #[error("it cannot be saved: {0}")]
    Disk(io::Error),
}

/// Whether the file at `path` starts like a picture [`prepare_image`] takes, whatever its name.
pub fn is_image_file(path: &Path) -> bool {
    let mut start = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(32).read_to_end(&mut start))
        .is_ok_and(|_| image::guess_format(&start).is_ok_and(|format| format.reading_enabled()))
}

/// Reads a file the user picked, up to [`MAX_IMAGE_BYTES`].
pub fn read_image_file(path: &Path) -> Result<Vec<u8>, ImageError> {
    let file = fs::File::open(path).map_err(ImageError::Unreadable)?;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(ImageError::Unreadable)?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(ImageError::TooLarge);
    }
    Ok(bytes)
}

/// Decodes `bytes`, scales the picture down to at most 1,536 px on its longest side, turns
/// it upright, flattens it on white and saves it with a thumbnail in `dir`. Metadata in the
/// original is not kept. Slow for a large photo; call it off the UI thread.
pub fn prepare_image(dir: &Path, bytes: &[u8]) -> Result<ImageFile, ImageError> {
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(ImageError::TooLarge);
    }
    let picture = decode(bytes)?;
    let picture = if picture.width().max(picture.height()) > MAX_SIDE {
        picture.resize(MAX_SIDE, MAX_SIDE, FilterType::CatmullRom)
    } else {
        picture
    };
    let rgb = on_white(&picture);
    let jpeg = encode(&rgb, QUALITY)?;
    let thumb =
        DynamicImage::ImageRgb8(rgb.clone()).resize(THUMB_SIDE, THUMB_SIDE, FilterType::Triangle);
    let thumb = encode(&thumb.to_rgb8(), THUMB_QUALITY)?;

    let hash = Sha256::digest(&jpeg);
    let name: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    let file = format!("{name}.jpg");
    fs::create_dir_all(dir).map_err(ImageError::Disk)?;
    // The same picture attached twice is one file.
    let path = dir.join(&file);
    if !path.is_file() {
        atomic::write(&path, &jpeg).map_err(ImageError::Disk)?;
    }
    let thumb_path = dir.join(format!("{name}.thumb.jpg"));
    if !thumb_path.is_file() {
        atomic::write(&thumb_path, &thumb).map_err(ImageError::Disk)?;
    }
    Ok(ImageFile {
        file,
        width: rgb.width(),
        height: rgb.height(),
    })
}

fn decode(bytes: &[u8]) -> Result<DynamicImage, ImageError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(ImageError::Unreadable)?;
    match reader.format() {
        Some(
            ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Gif
            | ImageFormat::Bmp,
        ) => {}
        _ => return Err(ImageError::NotAnImage),
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE_IN);
    limits.max_image_height = Some(MAX_SIDE_IN);
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(read_error)?;
    let orientation = decoder.orientation().map_err(read_error)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(read_error)?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

fn read_error(error: image::ImageError) -> ImageError {
    match error {
        image::ImageError::Limits(_) => ImageError::TooManyPixels,
        image::ImageError::Unsupported(_) => ImageError::NotAnImage,
        image::ImageError::IoError(e) => ImageError::Unreadable(e),
        _ => ImageError::Damaged,
    }
}

/// Transparent parts become white, as they look on most pages.
fn on_white(picture: &DynamicImage) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.to_rgb8();
    }
    let rgba = picture.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over = |c: u8| {
            let (c, a) = (u16::from(c), u16::from(a));
            ((c * a + 255 * (255 - a) + 127) / 255) as u8
        };
        image::Rgb([over(r), over(g), over(b)])
    })
}

fn encode(rgb: &RgbImage, quality: u8) -> Result<Vec<u8>, ImageError> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(rgb)
        .map_err(|e| ImageError::Disk(io::Error::other(e.to_string())))?;
    Ok(out)
}

/// Where a kept image is, if `file` is a name the app gives: anything else, such as a
/// path, is refused, so that a damaged database cannot point outside `images\`.
pub fn image_path(dir: &Path, file: &str) -> Option<PathBuf> {
    stem(file).map(|_| dir.join(file))
}

pub fn thumbnail_path(dir: &Path, file: &str) -> Option<PathBuf> {
    stem(file).map(|stem| dir.join(format!("{stem}.thumb.jpg")))
}

fn stem(file: &str) -> Option<&str> {
    let stem = file.strip_suffix(".jpg")?;
    (stem.len() == 64 && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then_some(stem)
}

/// Deletes the images in `dir` that no message refers to and that are not in `keep`.
/// With `temporary`, also what an interrupted write left; only when nothing else writes
/// there. Returns how many files were deleted.
pub fn sweep_images(
    dir: &Path,
    referenced: &HashSet<String>,
    keep: &HashSet<String>,
    temporary: bool,
) -> io::Result<usize> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut deleted = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let owner = match name.strip_suffix(".thumb.jpg") {
            Some(stem) => format!("{stem}.jpg"),
            None => name.to_owned(),
        };
        let unused = if stem(&owner).is_some() {
            !referenced.contains(&owner) && !keep.contains(&owner)
        } else {
            temporary && name.ends_with(".tmp")
        };
        if unused && entry.file_type()?.is_file() {
            fs::remove_file(entry.path())?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    fn png(width: u32, height: u32, alpha: bool) -> Vec<u8> {
        let picture = if alpha {
            DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                width,
                height,
                image::Rgba([255, 0, 0, 0]),
            ))
        } else {
            DynamicImage::ImageRgb8(RgbImage::from_pixel(
                width,
                height,
                image::Rgb([200, 30, 30]),
            ))
        };
        let mut out = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn a_large_image_is_scaled_down_and_kept_once() {
        let dir = TestDir::new();
        let kept = prepare_image(dir.path(), &png(3000, 1500, false)).unwrap();
        assert_eq!((kept.width, kept.height), (1536, 768));
        let path = image_path(dir.path(), &kept.file).unwrap();
        let thumb = thumbnail_path(dir.path(), &kept.file).unwrap();
        let read = image::open(&path).unwrap();
        assert_eq!((read.width(), read.height()), (1536, 768));
        let small = image::open(&thumb).unwrap();
        assert_eq!((small.width(), small.height()), (320, 160));
        // The same picture again is the same file.
        let again = prepare_image(dir.path(), &png(3000, 1500, false)).unwrap();
        assert_eq!(again, kept);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_small_image_keeps_its_size_and_transparency_becomes_white() {
        let dir = TestDir::new();
        let kept = prepare_image(dir.path(), &png(40, 30, true)).unwrap();
        assert_eq!((kept.width, kept.height), (40, 30));
        let read = image::open(image_path(dir.path(), &kept.file).unwrap())
            .unwrap()
            .to_rgb8();
        let [r, g, b] = read.get_pixel(20, 15).0;
        assert!(r > 245 && g > 245 && b > 245, "{r} {g} {b}");
    }

    #[test]
    fn what_is_not_an_image_is_refused_with_a_reason() {
        let dir = TestDir::new();
        assert!(matches!(
            prepare_image(dir.path(), b"plain text, not a picture"),
            Err(ImageError::NotAnImage)
        ));
        let mut cut = png(64, 64, false);
        cut.truncate(cut.len() / 2);
        assert!(matches!(
            prepare_image(dir.path(), &cut),
            Err(ImageError::Damaged | ImageError::Unreadable(_))
        ));
        // A header that claims more pixels than may be decoded.
        let mut bomb = png(1, 1, false);
        bomb[16..20].copy_from_slice(&20_000u32.to_be_bytes());
        bomb[20..24].copy_from_slice(&20_000u32.to_be_bytes());
        assert!(matches!(
            prepare_image(dir.path(), &bomb),
            Err(ImageError::TooManyPixels | ImageError::Damaged)
        ));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn only_names_the_app_gives_become_paths() {
        let dir = Path::new(r"C:\data\images");
        let good = format!("{}.jpg", "ab".repeat(32));
        assert!(image_path(dir, &good).is_some());
        for bad in [
            r"..\app.sqlite3".to_owned(),
            format!("{}.jpg", "AB".repeat(32)),
            format!(r"..\{}.jpg", "a".repeat(61)),
            "x.jpg".to_owned(),
        ] {
            assert!(image_path(dir, &bad).is_none(), "{bad}");
            assert!(thumbnail_path(dir, &bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn unused_images_are_swept_and_others_kept() {
        let dir = TestDir::new();
        let used = prepare_image(dir.path(), &png(10, 10, false)).unwrap();
        let pending = prepare_image(dir.path(), &png(12, 10, false)).unwrap();
        let gone = prepare_image(dir.path(), &png(14, 10, false)).unwrap();
        fs::write(dir.path().join("x.jpg.1-0.tmp"), b"partial").unwrap();
        fs::write(dir.path().join("notes.txt"), b"mine").unwrap();
        let referenced = HashSet::from([used.file.clone()]);
        let keep = HashSet::from([pending.file.clone()]);
        assert_eq!(
            sweep_images(dir.path(), &referenced, &keep, false).unwrap(),
            2
        );
        assert!(!image_path(dir.path(), &gone.file).unwrap().exists());
        assert!(image_path(dir.path(), &pending.file).unwrap().exists());
        assert_eq!(
            sweep_images(dir.path(), &referenced, &keep, true).unwrap(),
            1
        );
        assert!(dir.path().join("notes.txt").exists());
        assert!(thumbnail_path(dir.path(), &used.file).unwrap().exists());
    }
}
