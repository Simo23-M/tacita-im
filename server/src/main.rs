use std::net::SocketAddr;

use clap::Parser;

/// Development relay: in memory, without encryption in transit.
#[derive(Parser)]
#[command(name = "tacita-relay", version)]
struct Args {
    /// Use 0.0.0.0:8080 to accept connections from other computers.
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args = Args::parse();
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    println!("Relay listening on {}", listener.local_addr()?);
    println!("Development only: queues are lost on exit and traffic is plain HTTP.");
    tokio::select! {
        result = axum::serve(listener, tacita_relay::app()) => result,
        result = tokio::signal::ctrl_c() => result,
    }
}
