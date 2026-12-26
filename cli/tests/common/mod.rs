use tacita_core::address::RelayAddress;
use tacita_relay::tls::{RelayKey, TlsListener};
use tokio::runtime::Runtime;

/// Runs a relay until the returned runtime is dropped.
pub fn start_relay(host: &str, key: &RelayKey) -> (Runtime, RelayAddress) {
    let runtime = Runtime::new().unwrap();
    let tcp = runtime
        .block_on(tokio::net::TcpListener::bind(host))
        .unwrap();
    let host = tcp.local_addr().unwrap().to_string();
    let listener = TlsListener::new(tcp, key).unwrap();
    runtime.spawn(async { axum::serve(listener, tacita_relay::app()).await });
    (runtime, RelayAddress::new(key.public(), &host).unwrap())
}
