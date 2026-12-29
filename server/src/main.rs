use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};

use clap::Parser;
use tacita_relay::files::Files;
use tacita_relay::limits::{Clients, Limits};
use tacita_relay::page::Page;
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
    /// How many people may share one IP address. Multiplies the limits for each
    /// address. Raise it if everyone seems to arrive from the same one, as behind
    /// Docker, a proxy or an office network.
    #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    people_per_address: u32,
    /// Most space for photos, recordings and other files, in GiB. Messages have 4 more.
    #[arg(long, value_name = "GIB", default_value_t = 16, value_parser = clap::value_parser!(u32).range(1..))]
    file_space: u32,
    /// What each side of a call can send in a second, in KiB. A voice needs 5. Pictures use
    /// the rest, and are poor below 60.
    #[arg(long, value_name = "KIB", default_value_t = 160, value_parser = clap::value_parser!(u32).range(8..=1024))]
    call_rate: u32,
    /// This is where users are registered: their nicknames do not expire, and more people
    /// can register from one IP address in a day.
    #[arg(long)]
    global: bool,
    /// Also serve the page that shows the chats of a phone in a browser. Put a web server
    /// with a certificate in front of it, such as Caddy: without HTTPS browsers refuse it,
    /// except on this same computer.
    #[arg(long, value_name = "ADDRESS", requires = "web_files")]
    web: Option<SocketAddr>,
    /// The folder with the files of that page.
    #[arg(long, value_name = "FOLDER", requires = "web")]
    web_files: Option<PathBuf>,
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
    let (store, limits) = match args.global {
        true => (store.keep_names(), Limits::global()),
        false => (store, Limits::default()),
    };
    let path = folder.join("files.db");
    let files = Files::open(&path, u64::from(args.file_space) << 30)
        .map_err(|error| format!("cannot use {}: {error}", path.display()))?;
    let key = RelayKey::load_or_create(&key_path)
        .map_err(|error| format!("cannot use {}: {error}", key_path.display()))?;
    let tcp = tokio::net::TcpListener::bind(args.listen).await?;
    let mut address = tcp.local_addr()?;
    if address.ip().is_unspecified() {
        address.set_ip(own_address().unwrap_or(address.ip()));
    }
    // Every connection is an open file, and the usual limit is low. If it cannot be
    // raised the relay still works, for fewer people.
    let _ = rlimit::increase_nofile_limit(u64::MAX);
    let clients = Clients::new(Limits {
        call_rate: args.call_rate * 1024,
        ..limits.shared_by(args.people_per_address)
    });
    let listener = TlsListener::new(tcp, &key, clients.clone())?;

    let public: String = key.public().iter().map(|b| format!("{b:02x}")).collect();
    println!("Relay ready. Clients reach it with --relay and this address:\n");
    println!("{public}@{address}\n");
    let (app, page) = match args.web.zip(args.web_files) {
        None => (tacita_relay::app(store, files, clients), None),
        Some((address, folder)) => {
            if !folder.join("index.html").is_file() {
                return Err(format!("no page in {}", folder.display()).into());
            }
            let page = Page {
                files: folder,
                relay: key.public(),
            };
            let (app, routes) = tacita_relay::app_with_page(store, files, clients, &page);
            let tcp = tokio::net::TcpListener::bind(address).await?;
            println!("The page for browsers is on http://{}\n", tcp.local_addr()?);
            (app, Some((tcp, routes)))
        }
    };
    let serve_page = async {
        match page {
            Some((tcp, routes)) => tacita_relay::serve(tcp, routes).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        result = tacita_relay::serve(listener, app) => result?,
        result = serve_page => result?,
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
