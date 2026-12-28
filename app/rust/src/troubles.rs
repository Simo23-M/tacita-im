//! Where the core has stopped by mistake, for whoever reports a problem.
//!
//! Only the place in the code. What a panic says may contain anything, also a message.

use std::panic;
use std::sync::Mutex;

use crate::updates::lock;

/// One is enough to understand, but it may cause others.
const MOST: usize = 5;

static PLACES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Notes every panic from now on, besides what happens already.
pub fn listen() {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if let Some(place) = info.location() {
            note(format!("panic at {}:{}", short(place.file()), place.line()));
        }
        before(info);
    }));
}

/// Without the folders of whoever has built the app.
fn short(file: &str) -> &str {
    let mut slashes = file.rmatch_indices('/');
    slashes.nth(3).map_or(file, |(at, _)| &file[at + 1..])
}

fn note(place: String) {
    let mut places = lock(&PLACES);
    // The first ones matter more.
    if places.len() < MOST {
        places.push(place);
    }
}

pub fn all() -> Vec<String> {
    lock(&PLACES).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_leaves_its_place_and_not_its_text() {
        listen();
        for _ in 0..2 * MOST {
            assert!(panic::catch_unwind(|| panic!("a secret")).is_err());
        }
        let places = all();
        assert_eq!(places.len(), MOST);
        assert!(places[0].starts_with("panic at ") && places[0].contains("src/troubles.rs:"));
        assert!(!places[0].contains("secret"));
        assert_eq!(short("/home/me/tacita/net/src/a/b.rs"), "net/src/a/b.rs");
        assert_eq!(short("b.rs"), "b.rs");
    }
}
