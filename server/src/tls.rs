//! Encrypted connections. See ADR 0011.
//!
//! The relay proves who it is with one Ed25519 key, which is part of its address.
//! There are no certificates: TLS 1.3 carries the bare public key (RFC 7250).

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use axum::serve::Listener;
use rustls::crypto::aws_lc_rs::{default_provider, sign::any_eddsa_type};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::server::{AlwaysResolvesServerRawPublicKeys, ServerConfig};
use rustls::sign::CertifiedKey;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::limits::{Clients, OpenConnection};

/// A client that connects and then stays silent is dropped after this.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// The relay's identity. Whoever has it can impersonate the relay, and losing it
/// makes every address on the relay useless. Deliberately without `Debug`.
pub struct RelayKey {
    pkcs8: Vec<u8>,
    public: [u8; 32],
}

impl RelayKey {
    pub fn generate() -> io::Result<Self> {
        let key = Ed25519KeyPair::generate().map_err(io::Error::other)?;
        let pkcs8 = key.to_pkcs8().map_err(io::Error::other)?;
        Self::from_pkcs8(pkcs8.as_ref().to_vec())
    }

    /// Reads the key from a file, or creates both. An existing file is never
    /// overwritten.
    pub fn load_or_create(path: &Path) -> io::Result<Self> {
        match File::open(path) {
            Ok(mut file) => {
                let mut pkcs8 = Vec::new();
                file.read_to_end(&mut pkcs8)?;
                Self::from_pkcs8(pkcs8)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let key = Self::generate()?;
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                let mut file = options.open(path)?;
                file.write_all(&key.pkcs8)?;
                // On the disk before anyone is told the address.
                file.sync_all()?;
                Ok(key)
            }
            Err(error) => Err(error),
        }
    }

    fn from_pkcs8(pkcs8: Vec<u8>) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "not a relay key");
        let key = Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|_| invalid())?;
        let public = key.public_key().as_ref().try_into();
        Ok(Self {
            public: public.map_err(|_| invalid())?,
            pkcs8,
        })
    }

    /// The public half, which goes in the relay's address.
    pub fn public(&self) -> [u8; 32] {
        self.public
    }

    fn server_config(&self) -> io::Result<ServerConfig> {
        let key = any_eddsa_type(&PrivatePkcs8KeyDer::from(self.pkcs8.as_slice()))
            .map_err(io::Error::other)?;
        let public = key.public_key().ok_or(io::ErrorKind::InvalidData)?;
        let public = CertificateDer::from(public.as_ref().to_vec());
        let identity = CertifiedKey::new(vec![public], key);
        let mut config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(Arc::new(
                identity,
            ))));
        // Resuming a session would let the relay recognise a returning client.
        config.send_tls13_tickets = 0;
        Ok(config)
    }
}

/// Accepts TLS connections, for [`serve`](crate::serve).
pub struct TlsListener {
    tcp: TcpListener,
    tls: TlsAcceptor,
    clients: Clients,
    /// Running side by side, so that a slow client does not hold up the others.
    handshakes: JoinSet<Option<(ClientStream, SocketAddr)>>,
}

impl TlsListener {
    pub fn new(tcp: TcpListener, key: &RelayKey, clients: Clients) -> io::Result<Self> {
        Ok(Self {
            tcp,
            tls: TlsAcceptor::from(Arc::new(key.server_config()?)),
            clients,
            handshakes: JoinSet::new(),
        })
    }
}

impl Listener for TlsListener {
    type Io = ClientStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            tokio::select! {
                (stream, client) = Listener::accept(&mut self.tcp) => {
                    // Before the handshake, which is the most expensive part. Closing
                    // without an answer is all that can be said without it.
                    let Some(open) = self.clients.connect(client.ip()) else {
                        continue;
                    };
                    // Calls send many small packets, and each must leave at once.
                    let _ = stream.set_nodelay(true);
                    let handshake = self.tls.accept(stream);
                    self.handshakes.spawn(async move {
                        let result = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake).await;
                        // Failures are not logged: they would only show who connects.
                        let stream = result.ok()?.ok()?;
                        Some((ClientStream { stream, _open: open }, client))
                    });
                }
                Some(finished) = self.handshakes.join_next() => {
                    if let Ok(Some(connection)) = finished {
                        return connection;
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.tcp.local_addr()
    }
}

/// An encrypted connection that counts among its client's until it is closed.
pub struct ClientStream {
    stream: TlsStream<TcpStream>,
    _open: OpenConnection,
}

impl AsyncRead for ClientStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for ClientStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, bytes)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        parts: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(context, parts)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_survives_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("relay.key");
        let first = RelayKey::load_or_create(&path).unwrap().public();
        assert_eq!(RelayKey::load_or_create(&path).unwrap().public(), first);
        assert_ne!(RelayKey::generate().unwrap().public(), first);

        #[cfg(unix)]
        {
            let metadata = std::fs::metadata(&path).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions());
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_damaged_key_is_reported_and_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("relay.key");
        for bad in [&b""[..], b"not a key"] {
            std::fs::write(&path, bad).unwrap();
            assert!(RelayKey::load_or_create(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bad);
        }
    }
}
