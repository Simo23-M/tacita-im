//! Phones and cameras can see more colours than the usual screens, and write which ones
//! the numbers stand for. That note does not leave, so the numbers have to change.

use image::{DynamicImage, RgbaImage};
use moxcms::{ColorProfile, Layout, TransformOptions};

/// Changes the numbers of a picture so that they mean the same without `profile`, a file of
/// the ICC. If it makes no sense the picture stays as it is, as in every program.
pub(crate) fn to_usual(image: DynamicImage, profile: &[u8]) -> DynamicImage {
    match ColorProfile::new_from_slice(profile) {
        Ok(profile) => change(image, &profile),
        Err(_) => image,
    }
}

/// The same for the colours of most phones, that some files name without a profile.
pub(crate) fn from_p3(image: DynamicImage) -> DynamicImage {
    change(image, &ColorProfile::new_display_p3())
}

fn change(image: DynamicImage, profile: &ColorProfile) -> DynamicImage {
    let usual = ColorProfile::new_srgb();
    let options = TransformOptions::default();
    // Profiles for greys and inks do not fit, and leave the picture as it is.
    let Ok(change) = profile.create_transform_8bit(Layout::Rgba, &usual, Layout::Rgba, options)
    else {
        return image;
    };
    let before = image.into_rgba8();
    let mut after = RgbaImage::new(before.width(), before.height());
    match change.transform(&before, &mut after) {
        Ok(()) => after.into(),
        Err(_) => before.into(),
    }
}
