//! How much one client can use, so that nobody fills the relay or slows it down for
//! the others. See ADR 0017.
//!
//! A client is known only by its IP address. That stays in memory, is never logged,
//! and is forgotten as soon as it makes no difference: within a day.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What storing an envelope costs besides its payload: ids, indexes, free space.
const ENVELOPE_OVERHEAD: usize = 256;

/// How often clients that no longer matter are looked for.
const FORGET_EVERY: Duration = MINUTE;

/// An amount that can be used at once, and comes back evenly over `refill`.
#[derive(Clone, Copy)]
pub struct Budget {
    pub amount: u32,
    pub refill: Duration,
}

impl Budget {
    fn per_second(&self) -> f64 {
        f64::from(self.amount) / self.refill.as_secs_f64()
    }
}

/// The limits for one address.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Requests, and new connections, which cost the relay even more.
    pub requests: Budget,
    pub queues: Budget,
    /// Bytes of envelopes stored. Those collected in the meantime count too.
    pub bytes: Budget,
    /// Bytes of files stored, which have a room of their own.
    pub files: Budget,
    /// New names, which are few enough that nobody should take many.
    pub names: Budget,
    /// Names looked for. Without a limit one could try them all.
    pub searches: Budget,
    /// Open at the same time. The app uses one or two for each chat.
    pub connections: u32,
    /// How many of them can be in calls, which use far more of the network.
    pub calls: u32,
    /// Bytes that each side of a call can send in a second. A voice needs 5 KiB, and the
    /// app adds pictures as good as the rest allows.
    pub call_rate: u32,
}

impl Default for Limits {
    fn default() -> Self {
        let budget = |amount, refill| Budget { amount, refill };
        Self {
            requests: budget(600, MINUTE),
            // An empty queue is tiny, and mobile networks put many people behind one
            // address.
            queues: budget(500, DAY),
            // Envelopes last 30 days: one client can hold a quarter of the database.
            bytes: budget(32 * 1024 * 1024, DAY),
            files: budget(1024 * 1024 * 1024, DAY),
            names: budget(10, DAY),
            searches: budget(100, HOUR),
            connections: 512,
            // Eight for each person: the voice, their camera, and those they see.
            calls: 64,
            call_rate: 160 * 1024,
        }
    }
}

impl Limits {
    /// For the relay where everyone registers, on the day they install the app: a mobile
    /// network can put hundreds of them behind one address.
    pub fn global() -> Self {
        Self {
            names: Budget {
                amount: 500,
                refill: DAY,
            },
            ..Self::default()
        }
    }

    /// For addresses that `people` share.
    pub fn shared_by(self, people: u32) -> Self {
        let more = |budget: Budget| Budget {
            amount: budget.amount.saturating_mul(people),
            ..budget
        };
        Self {
            requests: more(self.requests),
            queues: more(self.queues),
            bytes: more(self.bytes),
            files: more(self.files),
            names: more(self.names),
            searches: more(self.searches),
            connections: self.connections.saturating_mul(people),
            calls: self.calls.saturating_mul(people),
            // It belongs to a call, not to an address.
            ..self
        }
    }
}

/// An IPv4 address, or the IPv6 network that a single customer gets: they can choose
/// any address in it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Address(IpAddr);

impl From<IpAddr> for Address {
    fn from(address: IpAddr) -> Self {
        // An IPv4 address may arrive written as IPv6.
        Self(match address.to_canonical() {
            IpAddr::V6(address) => {
                let network = address.to_bits() & (u128::MAX << 64);
                IpAddr::V6(Ipv6Addr::from_bits(network))
            }
            address @ IpAddr::V4(_) => address,
        })
    }
}

/// How much of a [`Budget`] is in use.
#[derive(Clone, Copy)]
struct Used {
    amount: f64,
    at: Instant,
}

impl Used {
    fn now(&self, budget: &Budget, now: Instant) -> f64 {
        let back = now.saturating_duration_since(self.at).as_secs_f64() * budget.per_second();
        (self.amount - back).max(0.0)
    }

    /// Uses `amount` more if it fits. Otherwise changes nothing.
    fn take(&mut self, budget: &Budget, amount: f64, now: Instant) -> bool {
        let total = self.now(budget, now) + amount;
        if total > f64::from(budget.amount) {
            return false;
        }
        *self = Self {
            amount: total,
            at: now,
        };
        true
    }
}

struct Client {
    requests: Used,
    queues: Used,
    bytes: Used,
    files: Used,
    names: Used,
    searches: Used,
    connections: u32,
    calls: u32,
}

impl Client {
    fn new(now: Instant) -> Self {
        let nothing = Used {
            amount: 0.0,
            at: now,
        };
        Self {
            requests: nothing,
            queues: nothing,
            bytes: nothing,
            files: nothing,
            names: nothing,
            searches: nothing,
            connections: 0,
            calls: 0,
        }
    }

    /// Whether it is the same as a client never seen before.
    fn is_like_new(&self, limits: &Limits, now: Instant) -> bool {
        self.connections == 0
            && self.calls == 0
            && self.requests.now(&limits.requests, now) == 0.0
            && self.queues.now(&limits.queues, now) == 0.0
            && self.bytes.now(&limits.bytes, now) == 0.0
            && self.files.now(&limits.files, now) == 0.0
            && self.names.now(&limits.names, now) == 0.0
            && self.searches.now(&limits.searches, now) == 0.0
    }
}

/// The clients seen recently. Copies share the same data.
#[derive(Clone)]
pub struct Clients(Arc<Shared>);

struct Shared {
    limits: Limits,
    seen: Mutex<Seen>,
}

struct Seen {
    clients: HashMap<Address, Client>,
    /// When clients were last forgotten.
    cleaned: Instant,
}

impl Clients {
    pub fn new(limits: Limits) -> Self {
        let seen = Mutex::new(Seen {
            clients: HashMap::new(),
            cleaned: Instant::now(),
        });
        Self(Arc::new(Shared { limits, seen }))
    }

    pub fn limits(&self) -> &Limits {
        &self.0.limits
    }

    /// Counts a connection until the result is dropped. `None` if there are too many.
    pub(crate) fn connect(&self, address: IpAddr) -> Option<OpenConnection> {
        let address = Address::from(address);
        let limits = self.0.limits;
        self.with(address, Instant::now(), |client, now| {
            let allowed = client.connections < limits.connections
                && client.requests.take(&limits.requests, 1.0, now);
            allowed.then(|| client.connections += 1)
        })?;
        Some(OpenConnection {
            clients: self.clone(),
            address,
        })
    }

    /// Counts a side of a call until the result is dropped. `None` if there are too many.
    pub(crate) fn join_call(&self, address: IpAddr) -> Option<OpenCall> {
        let address = Address::from(address);
        let limit = self.0.limits.calls;
        self.with(address, Instant::now(), |client, _| {
            let allowed = client.calls < limit;
            allowed.then(|| client.calls += 1)
        })?;
        Some(OpenCall {
            clients: self.clone(),
            address,
        })
    }

    pub(crate) fn may_request(&self, address: IpAddr) -> bool {
        self.may_request_at(address, Instant::now())
    }

    fn may_request_at(&self, address: IpAddr, now: Instant) -> bool {
        let budget = &self.0.limits.requests;
        self.with(address.into(), now, |client, now| {
            client.requests.take(budget, 1.0, now)
        })
    }

    pub(crate) fn may_create_queue(&self, address: IpAddr) -> bool {
        let budget = &self.0.limits.queues;
        self.with(address.into(), Instant::now(), |client, now| {
            client.queues.take(budget, 1.0, now)
        })
    }

    pub(crate) fn may_store(&self, address: IpAddr, payload: usize) -> bool {
        self.may_store_at(address, payload, Instant::now())
    }

    fn may_store_at(&self, address: IpAddr, payload: usize, now: Instant) -> bool {
        let budget = &self.0.limits.bytes;
        let size = (payload + ENVELOPE_OVERHEAD) as f64;
        self.with(address.into(), now, |client, now| {
            client.bytes.take(budget, size, now)
        })
    }

    pub(crate) fn may_store_file(&self, address: IpAddr, payload: usize) -> bool {
        self.may_store_file_at(address, payload, Instant::now())
    }

    fn may_store_file_at(&self, address: IpAddr, payload: usize, now: Instant) -> bool {
        let budget = &self.0.limits.files;
        let size = (payload + ENVELOPE_OVERHEAD) as f64;
        self.with(address.into(), now, |client, now| {
            client.files.take(budget, size, now)
        })
    }

    pub(crate) fn may_take_name(&self, address: IpAddr) -> bool {
        let budget = &self.0.limits.names;
        self.with(address.into(), Instant::now(), |client, now| {
            client.names.take(budget, 1.0, now)
        })
    }

    pub(crate) fn may_search(&self, address: IpAddr) -> bool {
        let budget = &self.0.limits.searches;
        self.with(address.into(), Instant::now(), |client, now| {
            client.searches.take(budget, 1.0, now)
        })
    }

    fn with<T>(
        &self,
        address: Address,
        now: Instant,
        work: impl FnOnce(&mut Client, Instant) -> T,
    ) -> T {
        let mut seen = self.lock();
        if now.saturating_duration_since(seen.cleaned) >= FORGET_EVERY {
            let limits = &self.0.limits;
            seen.clients
                .retain(|_, client| !client.is_like_new(limits, now));
            seen.cleaned = now;
        }
        let client = seen.clients.entry(address);
        work(client.or_insert_with(|| Client::new(now)), now)
    }

    fn lock(&self) -> MutexGuard<'_, Seen> {
        self.0.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Counts as one connection of its client until dropped.
pub(crate) struct OpenConnection {
    clients: Clients,
    address: Address,
}

impl Drop for OpenConnection {
    fn drop(&mut self) {
        // Never forgotten while this exists, so it is there.
        if let Some(client) = self.clients.lock().clients.get_mut(&self.address) {
            client.connections -= 1;
        }
    }
}

/// Counts as one side of a call until dropped.
pub(crate) struct OpenCall {
    clients: Clients,
    address: Address,
}

impl Drop for OpenCall {
    fn drop(&mut self) {
        // As above.
        if let Some(client) = self.clients.lock().clients.get_mut(&self.address) {
            client.calls -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        requests: Budget {
            amount: 10,
            refill: Duration::from_secs(10),
        },
        queues: Budget {
            amount: 1,
            refill: DAY,
        },
        bytes: Budget {
            amount: 10_000,
            refill: DAY,
        },
        files: Budget {
            amount: 20_000,
            refill: DAY,
        },
        names: Budget {
            amount: 1,
            refill: DAY,
        },
        searches: Budget {
            amount: 2,
            refill: HOUR,
        },
        connections: 2,
        calls: 1,
        call_rate: 1000,
    };

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn a_budget_comes_back_little_by_little_but_never_beyond_its_size() {
        let clients = Clients::new(LIMITS);
        let start = Instant::now();
        let used = |after: f32| {
            let now = start + Duration::from_secs_f32(after);
            (0..100)
                .take_while(|_| clients.may_request_at(ip("192.0.2.1"), now))
                .count()
        };
        assert_eq!(used(0.0), 10);
        assert_eq!(used(0.5), 0);
        assert_eq!(used(3.5), 3);
        assert_eq!(used(1000.0), 10);
    }

    #[test]
    fn each_client_has_its_own_budget() {
        let clients = Clients::new(LIMITS);
        let first = |address| clients.may_create_queue(ip(address));
        assert!(first("192.0.2.1"));
        assert!(!first("192.0.2.1"));
        assert!(!first("::ffff:192.0.2.1"), "the same, written as IPv6");
        assert!(first("192.0.2.2"));

        assert!(first("2001:db8:1:1::1"));
        assert!(!first("2001:db8:1:1:ffff::2"), "the same network");
        assert!(first("2001:db8:1:2::1"));
    }

    #[test]
    fn small_envelopes_are_not_free() {
        let clients = Clients::new(LIMITS);
        let now = Instant::now();
        let stored = (0..)
            .take_while(|_| clients.may_store_at(ip("192.0.2.1"), 0, now))
            .count();
        assert_eq!(stored, 10_000 / ENVELOPE_OVERHEAD);
    }

    #[test]
    fn files_do_not_use_up_what_is_for_messages() {
        let clients = Clients::new(LIMITS);
        let (me, now) = (ip("192.0.2.1"), Instant::now());
        assert!(clients.may_store_file_at(me, 19_000, now));
        assert!(!clients.may_store_file_at(me, 1_000, now));
        assert!(clients.may_store_at(me, 9_000, now));
        // And they are remembered as long as they count.
        clients.may_store_file_at(ip("192.0.2.9"), 0, now + DAY / 2);
        assert!(!clients.may_store_file_at(me, 19_000, now + DAY / 2));
    }

    #[test]
    fn connections_count_only_while_open() {
        let clients = Clients::new(LIMITS);
        let connect = || clients.connect(ip("192.0.2.1"));
        let (first, second) = (connect(), connect());
        assert!(first.is_some() && second.is_some());
        assert!(connect().is_none());
        assert!(clients.connect(ip("192.0.2.2")).is_some());
        drop(first);
        assert!(connect().is_some());
    }

    #[test]
    fn calls_count_only_while_they_last() {
        let clients = Clients::new(LIMITS);
        let join = || clients.join_call(ip("192.0.2.1"));
        let first = join();
        assert!(first.is_some() && join().is_none());
        assert!(clients.join_call(ip("192.0.2.2")).is_some());
        // Forgetting the client would let it join again.
        clients.may_request_at(ip("192.0.2.9"), Instant::now() + DAY);
        assert!(join().is_none());
        drop(first);
        assert!(join().is_some());
    }

    #[test]
    fn addresses_are_forgotten_within_a_day() {
        let clients = Clients::new(LIMITS);
        let start = Instant::now();
        let known = |after: Duration| {
            // Any client's request makes the relay forget the others.
            clients.may_request_at(ip("192.0.2.9"), start + after);
            let address = Address::from(ip("192.0.2.1"));
            clients.lock().clients.contains_key(&address)
        };
        clients.may_store_at(ip("192.0.2.1"), 9_000, start);
        assert!(known(DAY / 2), "it would get its budget back too early");
        assert!(!known(DAY));

        let open = clients.connect(ip("192.0.2.1"));
        assert!(known(DAY * 10), "still connected");
        drop(open);
        assert!(!known(DAY * 20));
    }

    #[test]
    fn people_who_share_an_address_get_more() {
        let limits = LIMITS.shared_by(3);
        assert_eq!(limits.requests.amount, 30);
        assert_eq!(limits.bytes.amount, 30_000);
        assert_eq!(limits.files.amount, 60_000);
        assert_eq!((limits.queues.amount, limits.connections), (3, 6));
        assert_eq!((limits.calls, limits.call_rate), (3, 1000));
        assert_eq!(
            Limits::default().shared_by(u32::MAX).queues.amount,
            u32::MAX
        );
    }
}
