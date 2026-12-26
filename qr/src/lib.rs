//! Draws QR codes and reads them from camera images, without any system library.

use std::fmt;

use qrcodegen::{QrCode, QrCodeEcc};
use rxing::helpers::detect_in_luma_with_hints;
use rxing::{BarcodeFormat, DecodeHints};

/// The light border that readers need around a code, in squares.
pub const BORDER: usize = 4;

/// A code to draw: `size` rows of `size` squares.
pub struct Code {
    size: usize,
    dark: Vec<bool>,
}

impl Code {
    /// Returns `None` if the text does not fit. Uppercase letters and digits take
    /// much less room than the rest.
    pub fn new(text: &str) -> Option<Self> {
        // Screens are clean, so large squares help more than error correction. The
        // library still raises the correction when that costs no room.
        let code = QrCode::encode_text(text, QrCodeEcc::Low).ok()?;
        let side = code.size();
        Some(Self {
            size: usize::try_from(side).ok()?,
            dark: (0..side)
                .flat_map(|y| (0..side).map(move |x| (x, y)))
                .map(|(x, y)| code.get_module(x, y))
                .collect(),
        })
    }

    /// Squares per side, without the [`BORDER`].
    pub fn size(&self) -> usize {
        self.size
    }

    /// Every square, row by row. `true` is dark.
    pub fn squares(&self) -> &[bool] {
        &self.dark
    }
}

/// For terminals: each character holds two squares, one above the other. Sets both
/// colours, because a code with swapped colours is hard to read.
impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = self.size + 2 * BORDER;
        let dark = |x: usize, y: usize| {
            let inside = |at: usize| at.checked_sub(BORDER).filter(|&at| at < self.size);
            match (inside(x), inside(y)) {
                (Some(x), Some(y)) => self.dark[y * self.size + x],
                _ => false,
            }
        };
        for y in (0..side).step_by(2) {
            // Black on white.
            f.write_str("\x1b[38;2;0;0;0;48;2;255;255;255m")?;
            for x in 0..side {
                f.write_str(match (dark(x, y), dark(x, y + 1)) {
                    (false, false) => " ",
                    (true, false) => "▀",
                    (false, true) => "▄",
                    (true, true) => "█",
                })?;
            }
            f.write_str("\x1b[0m\n")?;
        }
        Ok(())
    }
}

/// Finds a QR code in a camera image and returns its text.
///
/// `luma` holds one brightness byte per pixel. Rows start every `stride` bytes,
/// which cameras may make longer than `width`. The angle does not matter.
pub fn read(luma: &[u8], width: usize, height: usize, stride: usize) -> Option<String> {
    let last_row = stride.checked_mul(height.checked_sub(1)?)?;
    if width == 0 || stride < width || luma.len() < last_row.checked_add(width)? {
        return None;
    }
    let rows = luma.chunks(stride).take(height);
    let pixels = rows.flat_map(|row| &row[..width]).copied().collect();
    let mut hints = DecodeHints {
        TryHarder: Some(true),
        ..DecodeHints::default()
    };
    let result = detect_in_luma_with_hints(
        pixels,
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
        Some(BarcodeFormat::QR_CODE),
        &mut hints,
    );
    Some(result.ok()?.getText().to_owned())
}
