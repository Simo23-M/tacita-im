//! Exercises the relay over real HTTP.

use std::time::{Duration, Instant};

use tacita_relay::files::Files;
use tacita_relay::limits::{Budget, Clients, Limits};
use tacita_relay::store::Store;
use ureq::Agent;

const QUEUE: &str = "00112233445566778899aabbccddeeff";
const KEY: &str = "Bearer 0123456789abcdef0123456789abcdef";
const OTHER_KEY: &str = "Bearer ffffffffffffffffffffffffffffffff";

fn start() -> (Agent, String) {
    start_with(Limits::default())
}

fn start_with(limits: Limits) -> (Agent, String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let app =
                tacita_relay::app(Store::in_memory(), Files::in_memory(), Clients::new(limits));
            tacita_relay::serve(listener, app).await.unwrap();
        });
    });
    let agent = Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent();
    (agent, base)
}

fn create(agent: &Agent, base: &str, key: &str) -> u16 {
    let request = agent.put(format!("{base}/q/{QUEUE}"));
    let response = request.header("Authorization", key).send_empty().unwrap();
    response.status().as_u16()
}

fn deliver(agent: &Agent, base: &str, envelope: u32, payload: &[u8]) -> u16 {
    let url = format!("{base}/q/{QUEUE}/{envelope:032x}");
    status(agent.post(url).send(payload))
}

/// The relay does not wait for the end of what is too large, so sending the rest can fail
/// before the answer is read.
fn status(sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> u16 {
    use std::io::ErrorKind::{BrokenPipe, ConnectionReset};
    match sent {
        Ok(response) => response.status().as_u16(),
        Err(ureq::Error::Io(error)) if matches!(error.kind(), BrokenPipe | ConnectionReset) => 413,
        Err(error) => panic!("{error}"),
    }
}

/// Status, envelope id and payload.
fn fetch(agent: &Agent, base: &str, key: &str, wait: u8) -> (u16, String, Vec<u8>) {
    let request = agent.get(format!("{base}/q/{QUEUE}?wait={wait}"));
    let mut response = request.header("Authorization", key).call().unwrap();
    let id = response.headers().get("envelope-id");
    let id = id.map_or(String::new(), |v| v.to_str().unwrap().to_owned());
    let body = response.body_mut().read_to_vec().unwrap();
    (response.status().as_u16(), id, body)
}

fn confirm(agent: &Agent, base: &str, key: &str, envelope: u8) -> u16 {
    let request = agent.delete(format!("{base}/q/{QUEUE}/{envelope:032x}"));
    let response = request.header("Authorization", key).call().unwrap();
    response.status().as_u16()
}

#[test]
fn keeps_envelopes_until_confirmed_in_order() {
    let (agent, base) = start();
    assert_eq!(create(&agent, &base, KEY), 201);
    assert_eq!(deliver(&agent, &base, 1, b"one"), 202);
    assert_eq!(deliver(&agent, &base, 2, b"two"), 202);

    let one = (200, format!("{:032x}", 1), b"one".to_vec());
    assert_eq!(fetch(&agent, &base, KEY, 0), one);
    assert_eq!(fetch(&agent, &base, KEY, 0), one);
    assert_eq!(confirm(&agent, &base, KEY, 1), 204);
    assert_eq!(confirm(&agent, &base, KEY, 1), 204);
    assert_eq!(fetch(&agent, &base, KEY, 0).2, b"two");
    assert_eq!(confirm(&agent, &base, KEY, 2), 204);
    assert_eq!(fetch(&agent, &base, KEY, 0).0, 204);
}

#[test]
fn a_repeated_envelope_is_stored_once() {
    let (agent, base) = start();
    create(&agent, &base, KEY);
    assert_eq!(deliver(&agent, &base, 1, b"one"), 202);
    assert_eq!(deliver(&agent, &base, 1, b"one"), 202);
    confirm(&agent, &base, KEY, 1);
    assert_eq!(fetch(&agent, &base, KEY, 0).0, 204);
}

#[test]
fn knowing_the_address_is_not_enough_to_read_or_delete() {
    let (agent, base) = start();
    create(&agent, &base, KEY);
    deliver(&agent, &base, 1, b"one");

    assert_eq!(fetch(&agent, &base, OTHER_KEY, 0).0, 404);
    assert_eq!(fetch(&agent, &base, "Bearer nonsense", 0).0, 401);
    assert_eq!(confirm(&agent, &base, OTHER_KEY, 1), 404);
    assert_eq!(create(&agent, &base, OTHER_KEY), 409);
    assert_eq!(create(&agent, &base, KEY), 200);
    assert_eq!(fetch(&agent, &base, KEY, 0).2, b"one");
}

#[test]
fn waiting_ends_when_an_envelope_arrives_or_time_runs_out() {
    let (agent, base) = start();
    create(&agent, &base, KEY);
    let started = Instant::now();
    assert_eq!(fetch(&agent, &base, KEY, 1).0, 204);
    assert!(started.elapsed() >= Duration::from_millis(900));

    let waiting = std::thread::spawn({
        let (agent, base) = (agent.clone(), base.clone());
        move || (fetch(&agent, &base, KEY, 8).2, Instant::now())
    });
    std::thread::sleep(Duration::from_millis(300));
    let sent = Instant::now();
    deliver(&agent, &base, 1, b"one");
    let (payload, received) = waiting.join().unwrap();
    assert_eq!(payload, b"one");
    assert!(received - sent < Duration::from_secs(2));
}

/// A phone that changes network leaves behind a request that nobody reads any more.
#[test]
fn every_request_waiting_on_a_queue_is_answered() {
    let (agent, base) = start();
    create(&agent, &base, KEY);
    let waiting = [(); 3].map(|()| {
        let (agent, base) = (agent.clone(), base.clone());
        std::thread::spawn(move || (fetch(&agent, &base, KEY, 8).2, Instant::now()))
    });
    std::thread::sleep(Duration::from_millis(300));
    let sent = Instant::now();
    deliver(&agent, &base, 1, b"one");
    for request in waiting {
        let (payload, received) = request.join().unwrap();
        assert_eq!(payload, b"one");
        assert!(received - sent < Duration::from_secs(2));
    }
}

#[test]
fn only_the_owner_can_delete_a_queue_and_nothing_remains() {
    let (agent, base) = start();
    let remove = |key: &str| {
        let request = agent.delete(format!("{base}/q/{QUEUE}"));
        let response = request.header("Authorization", key).call().unwrap();
        response.status().as_u16()
    };
    assert_eq!(remove(KEY), 404);
    create(&agent, &base, KEY);
    deliver(&agent, &base, 1, b"one");
    assert_eq!(remove(OTHER_KEY), 404);
    assert_eq!(remove("Bearer nonsense"), 401);
    assert_eq!(fetch(&agent, &base, KEY, 0).2, b"one");
    assert_eq!(confirm(&agent, &base, KEY, 1), 204);

    // Whoever is waiting is told at once.
    deliver(&agent, &base, 2, b"two");
    confirm(&agent, &base, KEY, 2);
    let (other, address) = (agent.clone(), base.clone());
    let waiting = std::thread::spawn(move || fetch(&other, &address, KEY, 8).0);
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    assert_eq!(remove(KEY), 204);
    assert_eq!(waiting.join().unwrap(), 404);
    assert!(start.elapsed() < Duration::from_secs(2));

    assert_eq!(deliver(&agent, &base, 3, b"three"), 404);
    // It is as if it had never existed, envelopes included.
    assert_eq!(create(&agent, &base, OTHER_KEY), 201);
    deliver(&agent, &base, 4, b"four");
    assert_eq!(remove(OTHER_KEY), 204);
    assert_eq!(create(&agent, &base, KEY), 201);
    assert_eq!(fetch(&agent, &base, KEY, 0).0, 204);
}

#[test]
fn enforces_limits_and_rejects_bad_requests() {
    let (agent, base) = start();
    assert_eq!(deliver(&agent, &base, 1, b"no such queue"), 404);
    create(&agent, &base, KEY);

    let too_big = vec![0; tacita_relay::MAX_PAYLOAD + 1];
    assert_eq!(deliver(&agent, &base, 1, &too_big), 413);
    let response = agent.post(format!("{base}/q/{QUEUE}/xyz")).send_empty();
    assert_eq!(response.unwrap().status(), 400);

    let generous = Limits {
        requests: budget(10_000),
        ..Limits::default()
    };
    let (agent, base) = start_with(generous);
    create(&agent, &base, KEY);
    let full = tacita_relay::store::MAX_QUEUE_LEN as u32;
    for envelope in 0..full {
        assert_eq!(deliver(&agent, &base, envelope, b"x"), 202);
    }
    assert_eq!(deliver(&agent, &base, full, b"x"), 507);
}

fn claim(agent: &Agent, base: &str, slot: &str, payload: &[u8]) -> (u16, Vec<u8>) {
    let mut response = agent.put(format!("{base}/s/{slot}")).send(payload).unwrap();
    let body = response.body_mut().read_to_vec().unwrap();
    (response.status().as_u16(), body)
}

#[test]
fn only_the_first_to_write_a_slot_succeeds() {
    let (agent, base) = start_with(Limits {
        // Room for one of these, not for two.
        bytes: budget(1500),
        ..Limits::default()
    });
    let read = |slot: &str| {
        let mut response = agent.get(format!("{base}/s/{slot}")).call().unwrap();
        let body = response.body_mut().read_to_vec().unwrap();
        (response.status().as_u16(), body)
    };
    let (mine, theirs) = (vec![1; 1000], vec![2; 1000]);
    assert_eq!(read(QUEUE).0, 404);
    assert_eq!(claim(&agent, &base, QUEUE, &mine), (201, vec![]));
    // The answer may have been lost.
    assert_eq!(claim(&agent, &base, QUEUE, &mine), (200, vec![]));
    assert_eq!(claim(&agent, &base, QUEUE, &theirs), (409, mine.clone()));
    assert_eq!(read(QUEUE), (200, mine));

    assert_eq!(claim(&agent, &base, &format!("{:032x}", 1), &theirs).0, 429);
    assert_eq!(claim(&agent, &base, "xyz", b"").0, 400);
    let too_big = vec![0; tacita_relay::MAX_PAYLOAD + 1];
    assert_eq!(claim(&agent, &base, QUEUE, &too_big).0, 413);
}

fn budget(amount: u32) -> Budget {
    let refill = Duration::from_secs(24 * 60 * 60);
    Budget { amount, refill }
}

#[test]
fn a_client_that_asks_too_often_is_turned_away() {
    let (agent, base) = start_with(Limits {
        requests: budget(3),
        ..Limits::default()
    });
    assert_eq!(create(&agent, &base, KEY), 201);
    assert_eq!(deliver(&agent, &base, 1, b"one"), 202);
    // Whatever it asks for, even something that does not exist.
    let response = agent.get(format!("{base}/nothing")).call().unwrap();
    assert_eq!(response.status(), 404);
    assert_eq!(fetch(&agent, &base, KEY, 0).0, 429);
    let response = agent.get(format!("{base}/nothing")).call().unwrap();
    assert_eq!(response.status(), 429);
}

#[test]
fn only_what_is_really_stored_counts() {
    let (agent, base) = start_with(Limits {
        queues: budget(1),
        // Room for one of these, not for two.
        bytes: budget(1500),
        ..Limits::default()
    });
    // Refused for other reasons.
    assert_eq!(deliver(&agent, &base, 1, &[0; 1000]), 404);
    assert_eq!(create(&agent, &base, KEY), 201);
    assert_eq!(deliver(&agent, &base, 1, &[0; 1000]), 202);

    // Repeating is always possible: the first answer may have been lost.
    assert_eq!(create(&agent, &base, KEY), 200);
    assert_eq!(deliver(&agent, &base, 1, &[0; 1000]), 202);

    let other = agent.put(format!("{base}/q/{:032x}", 7));
    let response = other.header("Authorization", KEY).send_empty().unwrap();
    assert_eq!(response.status(), 429);
    assert_eq!(deliver(&agent, &base, 2, &[0; 1000]), 429);

    // Reading and confirming stay possible, and do not give anything back.
    assert_eq!(fetch(&agent, &base, KEY, 0).2, [0; 1000]);
    assert_eq!(confirm(&agent, &base, KEY, 1), 204);
    assert_eq!(deliver(&agent, &base, 2, &[0; 1000]), 429);
    assert_eq!(fetch(&agent, &base, KEY, 0).0, 204);
}

#[test]
fn parts_of_files_are_kept_apart_until_erased() {
    let (agent, base) = start_with(Limits {
        files: Budget {
            amount: 700_000,
            refill: Duration::from_secs(24 * 60 * 60),
        },
        ..Limits::default()
    });
    let url = |part: &str| format!("{base}/f/{part}");
    let add = |part, payload: &[u8]| {
        let request = agent.put(url(part)).header("Authorization", KEY);
        status(request.send(payload))
    };
    let read = |part| {
        let mut response = agent.get(url(part)).call().unwrap();
        let body = response.body_mut().read_to_vec().unwrap();
        (response.status().as_u16(), body)
    };
    let erase = |key| {
        let request = agent.delete(url(QUEUE)).header("Authorization", key);
        request.call().unwrap().status().as_u16()
    };
    // Far more than an envelope can be.
    let part = vec![7; tacita_relay::MAX_PART];
    assert_eq!(read(QUEUE).0, 404);
    assert_eq!(add(QUEUE, &part), 201);
    assert_eq!(add(QUEUE, &part), 200);
    assert_eq!(read(QUEUE), (200, part.clone()));
    let other = "ffffffffffffffffffffffffffffffff";
    assert_eq!(add(other, &part), 429);
    assert_eq!(add(other, &vec![7; part.len() + 1]), 413);
    assert_eq!(add("none", &part), 400);
    assert_eq!(agent.put(url(other)).send(b"x").unwrap().status(), 401);
    assert_eq!(erase(OTHER_KEY), 404);
    assert_eq!(erase(KEY), 204);
    assert_eq!(read(QUEUE).0, 404);

    // Envelopes have the same limits as before.
    create(&agent, &base, KEY);
    assert_eq!(deliver(&agent, &base, 1, &part), 413);
    assert_eq!(deliver(&agent, &base, 1, b"one"), 202);
}

fn take_name(agent: &Agent, base: &str, (key, next): (&str, Option<&str>), what: &[u8]) -> u16 {
    let mut request = agent.put(format!("{base}/n/{QUEUE}"));
    request = request.header("Authorization", key);
    if let Some(next) = next {
        request = request.header("Next-Key", next);
    }
    request.send(what).unwrap().status().as_u16()
}

fn find_name(agent: &Agent, base: &str) -> (u16, Vec<u8>) {
    let mut response = agent.get(format!("{base}/n/{QUEUE}")).call().unwrap();
    let body = response.body_mut().read_to_vec().unwrap();
    (response.status().as_u16(), body)
}

fn leave_name(agent: &Agent, base: &str, key: &str) -> u16 {
    let request = agent.delete(format!("{base}/n/{QUEUE}"));
    let response = request.header("Authorization", key).call().unwrap();
    response.status().as_u16()
}

#[test]
fn a_name_belongs_to_whoever_takes_it_first() {
    let (agent, base) = start();
    assert_eq!(find_name(&agent, &base).0, 404);
    assert_eq!(take_name(&agent, &base, (KEY, None), b"ann"), 201);
    assert_eq!(take_name(&agent, &base, (OTHER_KEY, None), b"bob"), 409);
    assert_eq!(find_name(&agent, &base), (200, b"ann".to_vec()));
    assert_eq!(leave_name(&agent, &base, OTHER_KEY), 404);
    assert_eq!(take_name(&agent, &base, (KEY, None), b"ann again"), 200);
    assert_eq!(find_name(&agent, &base), (200, b"ann again".to_vec()));

    assert_eq!(leave_name(&agent, &base, KEY), 204);
    assert_eq!(find_name(&agent, &base).0, 404);
    assert_eq!(take_name(&agent, &base, (OTHER_KEY, None), b"bob"), 201);
}

#[test]
fn a_name_can_change_key() {
    let (agent, base) = start();
    assert_eq!(take_name(&agent, &base, (KEY, None), b"ann"), 201);
    let next = OTHER_KEY.strip_prefix("Bearer ").unwrap();
    // Twice, as when the first answer is lost.
    for _ in 0..2 {
        let status = take_name(&agent, &base, (KEY, Some(next)), b"ann");
        assert_eq!(status, 200);
    }
    assert_eq!(take_name(&agent, &base, (KEY, None), b"old"), 409);
    assert_eq!(leave_name(&agent, &base, KEY), 404);
    assert_eq!(leave_name(&agent, &base, OTHER_KEY), 204);
}

#[test]
fn names_have_limits() {
    let (agent, base) = start_with(Limits {
        names: Budget {
            amount: 1,
            refill: Duration::from_secs(3600),
        },
        searches: Budget {
            amount: 2,
            refill: Duration::from_secs(3600),
        },
        ..Limits::default()
    });
    assert_eq!(take_name(&agent, &base, (KEY, None), &[0; 1025]), 413);
    assert_eq!(take_name(&agent, &base, (KEY, Some("no")), b"ann"), 400);
    assert_eq!(take_name(&agent, &base, (KEY, None), &[0; 1024]), 201);
    // Renewing costs nothing.
    assert_eq!(take_name(&agent, &base, (KEY, None), b"ann"), 200);
    assert_eq!(leave_name(&agent, &base, KEY), 204);
    assert_eq!(take_name(&agent, &base, (KEY, None), b"ann"), 429);
    assert_eq!(find_name(&agent, &base).0, 404);
    assert_eq!(find_name(&agent, &base).0, 404);
    assert_eq!(find_name(&agent, &base).0, 429);
}
