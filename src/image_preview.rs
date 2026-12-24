use std::io::Read;
use std::path::PathBuf;

use amane::{Image, Service};

struct ProfilePhoto(Option<Image>);

impl Service for ProfilePhoto {
    fn new() -> Self {
        Self(profile_photo_path().map(Image::cover))
    }

    fn listen() {}
}

pub fn profile_photo() -> Option<Image> {
    ProfilePhoto::read().0.clone()
}

// Amane caches thumbnails by path. Decode the replacement once off the render
// thread so the dashboard and the next lock share the new bitmap immediately.
pub fn reload_profile() {
    let Some(file) = profile_photo_path().and_then(|path| std::fs::File::open(path).ok()) else {
        return;
    };
    let mut bytes = Vec::new();
    if file.take(4 * 1024 * 1024).read_to_end(&mut bytes).is_err() {
        return;
    }
    if let Some(image) = decode_profile_png(&bytes) {
        ProfilePhoto::write().0 = Some(image);
    }
}

fn decode_profile_png(bytes: &[u8]) -> Option<Image> {
    // Bound the decoded allocation to the square produced by the photo helper.
    let header = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let width = u32::from_be_bytes(header.get(..4)?.try_into().ok()?);
    if !(1..=768).contains(&width) || header.get(4..8)? != &header[..4] {
        return None;
    }
    Image::cover_blurred_png(bytes, 0)
}

fn profile_photo_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [".face", ".face.icon"]
        .into_iter()
        .map(|name| home.join(name))
        .find(|path| path.is_file())
}

/// Prefilter small images before the panel animation hands them to Vello.
pub fn thumbnail(image: Image, width: f32, height: f32) -> Image {
    // Keep enough detail for outputs at 2× and reuse the same cache key while animating.
    const PREVIEW_SCALE: f32 = 2.0;
    image.thumbnail(
        (width * PREVIEW_SCALE).ceil() as u32,
        (height * PREVIEW_SCALE).ceil() as u32,
    )
}
