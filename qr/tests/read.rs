//! Reads codes as a hand-held camera would see them.

use tacita_qr::{BORDER, Code, read};

/// About as long as an invite, and made of the same characters.
fn invite() -> String {
    let characters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".chars().cycle();
    let scattered: String = characters.step_by(7).take(700).collect();
    format!("TACITA:{scattered}")
}

struct Shot {
    /// Pixels per square, near the centre.
    scale: f32,
    degrees: f32,
    /// How much further away one side is than the other.
    tilt: f32,
    /// Radius in pixels.
    blur: i32,
    noise: f32,
}

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;
const STRIDE: usize = 1344;

impl Shot {
    fn take(&self, code: &Code) -> Vec<u8> {
        let side = (code.size() + 2 * BORDER) as f32;
        let (sin, cos) = self.degrees.to_radians().sin_cos();
        let light = |px: f32, py: f32| {
            let (x, y) = (px - WIDTH as f32 / 2.0, py - HEIGHT as f32 / 2.0);
            let depth = self.scale * (1.0 + self.tilt * x / WIDTH as f32);
            let u = (x * cos + y * sin) / depth + side / 2.0;
            let v = (y * cos - x * sin) / depth + side / 2.0;
            if !(0.0..side).contains(&u) || !(0.0..side).contains(&v) {
                return 70.0; // The table around the phone.
            }
            let border = BORDER as f32;
            let (u, v) = (u - border, v - border);
            let inside = 0.0..code.size() as f32;
            let dark = inside.contains(&u)
                && inside.contains(&v)
                && code.squares()[v as usize * code.size() + u as usize];
            // A screen is brighter on one side of the picture.
            let glow = 0.75 + 0.25 * px / WIDTH as f32;
            glow * if dark { 35.0 } else { 220.0 }
        };
        let mut random = 1_u32;
        let mut image = vec![0; STRIDE * HEIGHT];
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let mut sum = 0.0;
                for dy in -self.blur..=self.blur {
                    for dx in -self.blur..=self.blur {
                        sum += light(x as f32 + dx as f32, y as f32 + dy as f32);
                    }
                }
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = ((random >> 16) as f32 / 65536.0 - 0.5) * self.noise;
                let count = (2 * self.blur + 1).pow(2) as f32;
                image[y * STRIDE + x] = (sum / count + noise) as u8;
            }
        }
        image
    }
}

#[test]
fn an_invite_is_read_from_realistic_pictures() {
    let text = invite();
    let code = Code::new(&text).unwrap();
    let still = Shot {
        scale: 6.0,
        degrees: 0.0,
        tilt: 0.0,
        blur: 0,
        noise: 0.0,
    };
    let shots = [
        ("still", Shot { ..still }),
        (
            "far",
            Shot {
                scale: 4.0,
                noise: 20.0,
                ..still
            },
        ),
        (
            "sideways",
            Shot {
                degrees: 90.0,
                ..still
            },
        ),
        (
            "upside down",
            Shot {
                degrees: 183.0,
                blur: 1,
                ..still
            },
        ),
        (
            "crooked",
            Shot {
                degrees: 20.0,
                noise: 30.0,
                ..still
            },
        ),
        (
            "tilted",
            Shot {
                tilt: 0.3,
                blur: 1,
                ..still
            },
        ),
        (
            "blurred",
            Shot {
                blur: 2,
                noise: 20.0,
                ..still
            },
        ),
        (
            "all at once",
            Shot {
                degrees: -12.0,
                tilt: 0.2,
                blur: 1,
                noise: 30.0,
                ..still
            },
        ),
    ];
    for (name, shot) in shots {
        let found = read(&shot.take(&code), WIDTH, HEIGHT, STRIDE);
        assert_eq!(found.as_deref(), Some(text.as_str()), "{name}");
    }
}

/// Whatever the camera sees, the reader must neither crash nor invent a text.
#[test]
fn damaged_codes_are_read_correctly_or_not_at_all() {
    let text = "TACITA:".repeat(20);
    let code = Code::new(&text).unwrap();
    let side = code.size() + 2 * BORDER;
    let pixels = side * 3;
    let mut random = 3_u32;
    let mut next = |limit: usize| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) as usize % limit
    };
    let mut read_anyway = 0;
    for round in 0..400 {
        let mut dark = vec![false; side * side];
        for (at, square) in code.squares().iter().enumerate() {
            let (x, y) = (at % code.size() + BORDER, at / code.size() + BORDER);
            dark[y * side + x] = *square;
        }
        // More and more squares change colour.
        for _ in 0..round {
            let at = next(side * side);
            dark[at] = !dark[at];
        }
        let image: Vec<u8> = (0..pixels * pixels)
            .map(|at| {
                if dark[at / pixels / 3 * side + at % pixels / 3] {
                    0
                } else {
                    255
                }
            })
            .collect();
        if let Some(found) = read(&image, pixels, pixels, pixels) {
            assert_eq!(found, text);
            read_anyway += 1;
        }
    }
    assert!((5..395).contains(&read_anyway), "{read_anyway}");
}

#[test]
fn images_without_a_code_give_nothing() {
    for level in [0, 128, 255] {
        assert_eq!(read(&vec![level; 640 * 480], 640, 480, 640), None);
    }
    // Noise, some of it in blocks that resemble a code.
    let mut random = 7_u32;
    for block in [1, 3, 8] {
        let mut image = vec![0; 640 * 480];
        for y in (0..480).step_by(block) {
            for x in (0..640).step_by(block) {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let level = if random >> 31 == 0 { 20 } else { 230 };
                for row in y..(y + block).min(480) {
                    image[row * 640 + x..row * 640 + (x + block).min(640)].fill(level);
                }
            }
        }
        assert_eq!(read(&image, 640, 480, 640), None, "{block}");
    }
}

#[test]
fn impossible_sizes_give_nothing() {
    let image = [255; 100];
    for (width, height, stride) in [
        (0, 10, 10),
        (10, 0, 10),
        (10, 11, 10),
        (10, 10, 9),
        (10, 10, 11),
        (10, usize::MAX, usize::MAX),
    ] {
        assert_eq!(read(&image, width, height, stride), None);
    }
}

#[test]
fn text_that_does_not_fit_is_refused() {
    assert!(Code::new(&"a".repeat(3000)).is_none());
}

#[test]
fn a_terminal_shows_the_same_squares() {
    let code = Code::new("TACITA").unwrap();
    let side = code.size() + 2 * BORDER;
    let mut rows = Vec::new();
    for line in code.to_string().lines() {
        let (_, squares) = line.split_once('m').unwrap();
        let squares: Vec<char> = squares.strip_suffix("\x1b[0m").unwrap().chars().collect();
        assert_eq!(squares.len(), side);
        rows.push(
            squares
                .iter()
                .map(|c| matches!(c, '▀' | '█'))
                .collect::<Vec<_>>(),
        );
        rows.push(squares.iter().map(|c| matches!(c, '▄' | '█')).collect());
    }
    // Drawn large, as on a screen.
    let pixels = side * 8;
    let image: Vec<u8> = (0..pixels * pixels)
        .map(|at| {
            if rows[at / pixels / 8][at % pixels / 8] {
                0
            } else {
                255
            }
        })
        .collect();
    assert_eq!(
        read(&image, pixels, pixels, pixels).as_deref(),
        Some("TACITA")
    );
}
