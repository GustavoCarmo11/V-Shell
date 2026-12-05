use std::path::PathBuf;

use amane::Image;

pub fn profile_photo_path() -> Option<PathBuf> {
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
