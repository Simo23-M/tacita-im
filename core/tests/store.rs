//! What is on the disk, and who can read it.

mod common;

use std::fs;
use std::sync::Barrier;

use common::relay;
use tacita_core::Error;
use tacita_core::client::Client;
use tacita_core::store::{Secret, Store};

fn passphrase(text: &str) -> Secret {
    Secret::Passphrase(text.into())
}

#[test]
fn nothing_readable_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tacita.db");
    let marker = "unmistakable-marker";
    let identity;
    {
        let store = Store::open(&path, &Secret::Key([7; 32])).unwrap();
        let mut client = Client::open(store).unwrap();
        identity = client.identity().unwrap();
        let invite = Client::open(Store::in_memory().unwrap())
            .unwrap()
            .invite(&relay("relay.example"))
            .unwrap();
        let conversation = client.accept(&invite, &relay("relay.example")).unwrap();
        client.send(&conversation, marker).unwrap();
    }
    // Every file, because SQLite also writes a journal.
    for entry in fs::read_dir(folder.path()).unwrap() {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        for secret in [
            marker.as_bytes(),
            b"relay.example",
            b"SQLite format",
            b"CREATE TABLE",
            identity.as_bytes(),
        ] {
            assert!(!bytes.windows(secret.len()).any(|part| part == secret));
        }
    }
    assert!(fs::metadata(&path).unwrap().len() > 0);
}

#[test]
fn only_the_right_secret_opens_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tacita.db");
    let open = |secret: &Secret| Store::open(&path, secret).and_then(Client::open);

    let identity = open(&passphrase("it's right")).unwrap().identity();
    assert_eq!(open(&passphrase("wrong")).err(), Some(Error::WrongKey));
    assert_eq!(open(&Secret::Key([0; 32])).err(), Some(Error::WrongKey));
    assert_eq!(open(&passphrase("")).err(), Some(Error::EmptyPassphrase));
    // Failed attempts did no damage.
    assert_eq!(
        open(&passphrase("it's right")).unwrap().identity(),
        identity
    );
}

#[test]
fn an_unrelated_file_is_left_alone() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("letter.txt");
    let text = "dear diary ".repeat(1000);
    fs::write(&path, &text).unwrap();
    let result = Store::open(&path, &passphrase("any"));
    assert_eq!(result.err(), Some(Error::WrongKey));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn altered_data_is_detected() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tacita.db");
    let key = Secret::Key([7; 32]);
    drop(Client::open(Store::open(&path, &key).unwrap()).unwrap());
    let mut bytes = fs::read(&path).unwrap();
    // One bit in every page.
    for page in bytes.chunks_mut(4096) {
        page[2000] ^= 1;
    }
    fs::write(&path, bytes).unwrap();
    assert!(Store::open(&path, &key).is_err());
}

#[test]
fn two_programs_cannot_open_it_together() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tacita.db");
    let key = Secret::Key([7; 32]);
    let first = Store::open(&path, &key).unwrap();
    assert_eq!(Store::open(&path, &key).err(), Some(Error::InUse));
    drop(first);
    // Also when there is nothing to create or upgrade.
    let _second = Store::open(&path, &key).unwrap();
    assert_eq!(Store::open(&path, &key).err(), Some(Error::InUse));
}

#[test]
fn many_databases_can_be_opened_at_once() {
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                Store::in_memory().unwrap();
            });
        }
    });
}
