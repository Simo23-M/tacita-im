use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};

use clap::Parser;
use tacita_relay::store::Store;
use tacita_relay::tls::{RelayKey, TlsListener};

/// Development relay. Not audited.
#[derive(Parser)]
#[command(name = "tacita-relay", version)]
struct Args {
    /// Use 0.0.0.0:8080 to accept connections from other computers.
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// Folder for the relay's private key and waiting envelopes
    /// [default: ~/.local/share/tacita-relay]. Keep relay.key: without it, every
    /// address on this relay stops working.
    #[arg(long)]
    data: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let folder = match args.data {
        Some(folder) => folder,
        None => default_folder()?,
    };
    create_private_folder(&folder)?;
    let (key_path, database) = (folder.join("relay.key"), folder.join("relay.db"));
    // The lock on the database also stops a second relay from using this folder.
    let store = Store::open(&database)
        .map_err(|error| format!("cannot use {}: {error}", database.display()))?;
    let key = RelayKey::load_or_create(&key_path)
        .map_err(|error| format!("cannot use {}: {error}", key_path.display()))?;
    let tcp = tokio::net::TcpListener::bind(args.listen).await?;
    let mut address = tcp.local_addr()?;
    if address.ip().is_unspecified() {
        address.set_ip(own_address().unwrap_or(address.ip()));
    }
    let listener = TlsListener::new(tcp, &key)?;

    let public: String = key.public().iter().map(|b| format!("{b:02x}")).collect();
    println!("Relay ready. Clients reach it with --relay and this address:\n");
    println!("{public}@{address}\n");
    tokio::select! {
        result = axum::serve(listener, tacita_relay::app(store)) => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}

fn default_folder() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(base) => PathBuf::from(base),
        None => std::env::home_dir()
            .ok_or("no home folder: use --data")?
            .join(".local/share"),
    };
    Ok(base.join("tacita-relay"))
}

fn create_private_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// This computer's address on the local network. Nothing is sent: connecting a
/// UDP socket only makes the system choose a route. 192.0.2.1 is reserved for
/// documentation.
fn own_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip())
}
