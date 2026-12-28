//! Connects the core to the relay. Every app uses this, whatever its interface.

pub mod call;
pub mod dns;
#[cfg(test)]
#[path = "../tests/common/dns.rs"]
#[allow(dead_code, reason = "shared with other tests")]
mod fake_dns;
mod line;
pub mod messenger;
pub mod relay;
mod tls;
pub mod video;
