use amane::Image;

/// Prefilter small images before the panel animation hands them to Vello.
pub fn thumbnail(image: Image, width: f32, height: f32) -> Image {
    // Keep enough detail for outputs at 2× and reuse the same cache key while animating.
    const PREVIEW_SCALE: f32 = 2.0;
    image.thumbnail(
        (width * PREVIEW_SCALE).ceil() as u32,
        (height * PREVIEW_SCALE).ceil() as u32,
    )
}
