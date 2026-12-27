//! Who the client is willing to talk to.

mod common;

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use common::{start_limited_relay, start_relay};
use rustls::NamedGroup;
use rustls::crypto::aws_lc_rs::{default_provider, sign::any_eddsa_type};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::server::{AlwaysResolvesServerRawPublicKeys, ServerConfig, ServerConnection};
use rustls::sign::CertifiedKey;
use tacita_core::address::RelayAddress;
use tacita_core::mailbox::Mailbox;
use tacita_net::relay::{Connection, Error};
use tacita_relay::limits::Limits;
use tacita_relay::store::Store;
use tacita_relay::tls::RelayKey;

/// With a name instead of a number, to check that the name does not leak.
fn local(port: u16, key: [u8; 32]) -> RelayAddress {
    RelayAddress::new(key, &format!("localhost:{port}")).unwrap()
}

/// Answers one connection with `reply` and returns what the client sent.
fn impostor(reply: &'static [u8]) -> (RelayAddress, mpsc::Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let listener_port = listener.local_addr().unwrap().port();
    let (sender, received) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = vec![0; 16 * 1024];
        let length = stream.read(&mut buffer).unwrap();
        buffer.truncate(length);
        let _ = stream.write_all(reply);
        let _ = sender.send(buffer);
    });
    (local(listener_port, [1; 32]), received)
}

#[test]
fn only_the_relay_with_the_right_key_is_accepted() {
    let key = RelayKey::generate().unwrap();
    let (_runtime, address) = start_relay("127.0.0.1:0", &key);
    Connection::new(&address).check().unwrap();

    // Someone else at the same address: what a hostile network would do.
    let other = RelayKey::generate().unwrap().public();
    let address = RelayAddress::new(other, address.host()).unwrap();
    let error = Connection::new(&address).check().unwrap_err();
    assert!(matches!(error, Error::WrongKey));
}

#[test]
fn an_unencrypted_relay_is_refused_and_learns_nothing() {
    let (address, received) = impostor(b"HTTP/1.1 201 Created\r\ncontent-length: 0\r\n\r\n");
    let mailbox = Mailbox::new(&address).unwrap();
    let queue = mailbox.address().queue();
    let result = Connection::new(&address).create_queue(queue, mailbox.read_key());
    assert!(result.is_err());

    let sent = received.recv().unwrap();
    assert_eq!(sent[0], 22, "a TLS handshake");
    let text = String::from_utf8_lossy(&sent);
    for secret in ["/q/", "Bearer", "PUT", "tacita", "localhost"] {
        assert!(!text.contains(secret), "{secret}");
    }
}

/// Completes one TLS handshake as a relay that signs with one key and claims
/// another. Returns the key exchange used, if the client accepted.
fn relay_claiming(claimed: Ed25519KeyPair, signs: &Ed25519KeyPair) -> Option<NamedGroup> {
    let pkcs8 = signs.to_pkcs8().unwrap().as_ref().to_vec();
    let signer = any_eddsa_type(&PrivatePkcs8KeyDer::from(pkcs8)).unwrap();
    let public: [u8; 32] = claimed.public_key().as_ref().try_into().unwrap();
    let claimed = claimed.to_pkcs8().unwrap().as_ref().to_vec();
    let claimed = any_eddsa_type(&PrivatePkcs8KeyDer::from(claimed)).unwrap();
    let claimed = CertificateDer::from(claimed.public_key().unwrap().as_ref().to_vec());
    let identity = Arc::new(CertifiedKey::new(vec![claimed], signer));
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(identity)));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = local(listener.local_addr().unwrap().port(), public);
    let client = thread::spawn(move || Connection::new(&address).check());
    let (mut stream, _) = listener.accept().unwrap();
    let mut connection = ServerConnection::new(Arc::new(config)).unwrap();
    let accepted = connection.complete_io(&mut stream).is_ok();
    let group = connection.negotiated_key_exchange_group();
    drop(stream);
    assert!(client.join().unwrap().is_err()); // Nobody answers its request.
    accepted.then(|| group.unwrap().name())
}

#[test]
fn copying_the_public_key_is_not_enough() {
    let relay = || Ed25519KeyPair::generate().unwrap();
    assert_eq!(relay_claiming(relay(), &relay()), None);
}

#[test]
fn recorded_traffic_resists_quantum_computers() {
    let key = Ed25519KeyPair::generate().unwrap();
    let same = Ed25519KeyPair::from_pkcs8(key.to_pkcs8().unwrap().as_ref()).unwrap();
    assert_eq!(relay_claiming(key, &same), Some(NamedGroup::X25519MLKEM768));
}

#[test]
fn a_silent_relay_does_not_block_the_client_forever() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = local(listener.local_addr().unwrap().port(), [1; 32]);
    let start = Instant::now();
    assert!(Connection::new(&address).check().is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_silent_client_does_not_hold_up_the_others() {
    let key = RelayKey::generate().unwrap();
    let (_runtime, address) = start_relay("127.0.0.1:0", &key);
    let _silent: Vec<_> = (0..20)
        .map(|_| TcpStream::connect(address.host()).unwrap())
        .collect();
    let start = Instant::now();
    Connection::new(&address).check().unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn one_client_cannot_keep_too_many_connections() {
    let key = RelayKey::generate().unwrap();
    let limits = Limits {
        connections: 3,
        ..Limits::default()
    };
    let (_runtime, address) = start_limited_relay("127.0.0.1:0", &key, Store::in_memory(), limits);

    // Kept open after its request, as the app does.
    let used = Connection::new(&address);
    used.check().unwrap();
    // Silent ones count as well.
    let silent = [(); 2].map(|()| TcpStream::connect(address.host()).unwrap());
    thread::sleep(Duration::from_millis(200));
    let another = || Connection::new(&address).check();
    assert!(matches!(another(), Err(Error::Unreachable(_))));
    used.check().unwrap();

    drop(silent);
    thread::sleep(Duration::from_millis(200));
    another().unwrap();
    drop(used);
    thread::sleep(Duration::from_millis(200));
    let _open = [(); 3].map(|()| {
        let connection = Connection::new(&address);
        connection.check().unwrap();
        connection
    });
}
