//! `Connection` against a fake Mac: a real iroh endpoint on loopback that behaves as told, and a
//! minimal direct HTTP listener. Both open each envelope with the Mac's keys and record its bytes.
use super::*;
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::{Endpoint, RelayMode};
use std::io::{BufRead as _, BufReader, Read as _};
use std::net::{Ipv4Addr, TcpListener};

pub(crate) const MAC: &str = "mac-fake";
pub(crate) const DEVICE: &str = "client-fake";

pub(crate) fn mac_signing() -> SigningKey {
    SigningKey::from_slice(&[5u8; 32]).unwrap()
}
pub(crate) fn mac_agreement() -> SecretKey {
    SecretKey::from_slice(&[6u8; 32]).unwrap()
}
pub(crate) fn device_signing() -> SigningKey {
    SigningKey::from_slice(&[7u8; 32]).unwrap()
}
pub(crate) fn device_agreement() -> SecretKey {
    SecretKey::from_slice(&[8u8; 32]).unwrap()
}
pub(crate) fn wire(key: &VerifyingKey) -> String {
    B64.encode(key.to_sec1_point(false).as_bytes())
}

/// Opens a request envelope as the Mac and seals the answer it gets.
pub(crate) fn answer(request: &[u8], routes: &Value) -> Vec<u8> {
    let envelope: Envelope = serde_json::from_slice(request).unwrap();
    let plain = envelope
        .open(device_signing().verifying_key(), &mac_agreement(), DEVICE, MAC, MAC, now_ms())
        .unwrap();
    let request: Value = serde_json::from_slice(&plain).unwrap();
    let body = if request["path"] == "/routes" { routes.clone() } else { json!({"path": request["path"]}) };
    sealed_for(&envelope, &json!({"status": 200, "body": body}))
}

/// `payload` sealed by the Mac as the response to `request`.
fn sealed_for(envelope: &Envelope, payload: &Value) -> Vec<u8> {
    let sealed = Envelope::seal_random(
        EnvelopeContext {
            route: MAC,
            sender: MAC,
            recipient: DEVICE,
            request_id: &envelope.request_id,
            kind: "response",
            expires_at_ms: now_ms() + 60_000,
        },
        &serde_json::to_vec(payload).unwrap(),
        &mac_signing(),
        &device_agreement().public_key(),
    )
    .unwrap();
    serde_json::to_vec(&sealed).unwrap()
}

/// What the direct HTTP listener answers to a request, as the Mac or as whoever sits in its path.
#[derive(Clone, Copy)]
enum Reply {
    Sealed,
    Bare(u16, &'static str),
    /// A 200 whose declared body is over the 2 MiB a direct answer may take.
    Oversized,
    /// A 200 whose body ends before the length it declared.
    Truncated,
    /// A response envelope for the request whose ciphertext does not open.
    Tampered,
    /// The Mac's refusal `code`, sealed to the device, with the status it travels with.
    Refused(u16, &'static str),
    /// A Mac whose clock runs this many ms ahead: it refuses, sealed and with its clock, what
    /// expired by it, and answers the rest.
    Ahead(u64),
}

/// The fake Mac's direct HTTP listener; it records every request envelope.
struct Http {
    address: String,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
    routes: Arc<Mutex<Value>>,
    reply: Arc<Mutex<Reply>>,
}

impl Http {
    fn start() -> Self {
        Self::replying(Reply::Sealed)
    }

    fn replying(first: Reply) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let received = Arc::new(Mutex::new(Vec::new()));
        let routes = Arc::new(Mutex::new(json!({"lan": []})));
        let reply = Arc::new(Mutex::new(first));
        let (seen, routes_given, reply_with) = (received.clone(), routes.clone(), reply.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let (status, reply) = if line.starts_with("GET /direct/hello") {
                    (200, serde_json::to_vec(&json!({"mac_id": MAC, "name": "Fake", "signing_key": wire(mac_signing().verifying_key()),
                        "agreement_key": B64.encode(mac_agreement().public_key().to_sec1_point(false).as_bytes())})).unwrap())
                } else {
                    seen.lock().unwrap().push(body.clone());
                    let current = *reply_with.lock().unwrap();
                    match current {
                        Reply::Sealed => (200, answer(&body, &routes_given.lock().unwrap())),
                        Reply::Bare(status, text) => (status, text.as_bytes().to_vec()),
                        Reply::Oversized => (200, vec![b' '; 2 * 1024 * 1024 + 1]),
                        Reply::Truncated => (200, b"{\"partial\"".to_vec()),
                        Reply::Refused(status, code) => {
                            let envelope: Envelope = serde_json::from_slice(&body).unwrap();
                            let detail = "the Mac's reason";
                            (status, sealed_for(&envelope, &json!({"status": status, "refusal": code, "detail": detail,
                                "body": {"error": code, "detail": detail}})))
                        }
                        Reply::Ahead(ahead) => {
                            let envelope: Envelope = serde_json::from_slice(&body).unwrap();
                            let mac_now = now_ms() + ahead;
                            if envelope.expires_at_ms <= mac_now {
                                let late = json!({"error": "expired", "detail": null, "mac_now_ms": mac_now, "late_ms": mac_now - envelope.expires_at_ms});
                                (401, sealed_for(&envelope, &json!({"status": 401, "refusal": "expired", "detail": null, "body": late})))
                            } else {
                                (200, answer(&body, &routes_given.lock().unwrap()))
                            }
                        }
                        Reply::Tampered => {
                            let mut sealed: Value = serde_json::from_slice(&answer(&body, &Value::Null)).unwrap();
                            sealed["ciphertext"] = json!(B64.encode([0u8; 48]));
                            (200, serde_json::to_vec(&sealed).unwrap())
                        }
                    }
                };
                let cut = !line.starts_with("GET /direct/hello") && matches!(*reply_with.lock().unwrap(), Reply::Truncated);
                let declared = if cut { 4096 } else { reply.len() };
                let head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {declared}\r\nconnection: close\r\n\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&reply);
            }
        });
        Self { address, received, routes, reply }
    }

    fn received(&self) -> Vec<Vec<u8>> {
        self.received.lock().unwrap().clone()
    }
}

/// What the fake Mac's iroh endpoint does with a request stream.
#[derive(Clone, Copy)]
pub(crate) enum Behaviour {
    Answer,
    /// Reads the whole envelope, then drops the connection without answering.
    DropAfterRequest,
    Refuse(&'static str),
    /// Refuses every envelope as late, with a Mac clock this many ms ahead.
    Late(u64),
}

pub(crate) struct FakeIroh {
    runtime: tokio::runtime::Runtime,
    endpoint: Endpoint,
    received: Arc<Mutex<Vec<Vec<u8>>>>,
    hellos: Arc<Mutex<Vec<Value>>>,
    routes: Arc<Mutex<Value>>,
}

impl FakeIroh {
    pub(crate) fn start(behaviour: Behaviour) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let endpoint = runtime.block_on(async {
            Endpoint::builder(presets::Minimal)
                .secret_key(iroh::SecretKey::from_bytes(&crate::service_client::random::<32>().unwrap()))
                .alpns(vec![b"alondra/1".to_vec()])
                .relay_mode(RelayMode::Disabled)
                .portmapper_config(PortmapperConfig::Disabled)
                .clear_ip_transports()
                .bind_addr((Ipv4Addr::LOCALHOST, 0))
                .unwrap()
                .bind()
                .await
                .unwrap()
        });
        let received = Arc::new(Mutex::new(Vec::new()));
        let hellos = Arc::new(Mutex::new(Vec::new()));
        let routes = Arc::new(Mutex::new(Value::Null));
        let (server, seen, hellos_seen, routes_given) = (endpoint.clone(), received.clone(), hellos.clone(), routes.clone());
        runtime.spawn(async move {
            while let Some(incoming) = server.accept().await {
                let (seen, hellos_seen, routes_given) = (seen.clone(), hellos_seen.clone(), routes_given.clone());
                let mac_endpoint = server.id();
                tokio::spawn(async move {
                    let Ok(connection) = incoming.await else { return };
                    let (mut send, mut recv) = connection.accept_bi().await.unwrap();
                    let hello: Value = serde_json::from_slice(&recv.read_to_end(4096).await.unwrap()).unwrap();
                    alondra_e2e::verify_iroh_hello(
                        device_signing().verifying_key(),
                        hello["signature"].as_str().unwrap(),
                        MAC,
                        DEVICE,
                        connection.remote_id().as_bytes(),
                        mac_endpoint.as_bytes(),
                    )
                    .expect("the terminal signs its hello with its pairing key, over both endpoints");
                    if let Some(proof) = hello["node_proof"].as_str() {
                        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, connection.remote_id().as_bytes())
                            .verify(&[b"alondra-iroh-node-v1\0", DEVICE.as_bytes()].concat(), &B64.decode(proof).unwrap())
                            .expect("the proof is this connection's endpoint key over the device ID");
                    }
                    hellos_seen.lock().unwrap().push(hello);
                    send.write_all(br#"{"ok":true}"#).await.unwrap();
                    send.finish().unwrap();
                    while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                        let request = recv.read_to_end(256 * 1024).await.unwrap();
                        seen.lock().unwrap().push(request.clone());
                        let reply = match behaviour {
                            Behaviour::Answer => {
                                let routes = routes_given.lock().unwrap().clone();
                                [&b"{\"response\":"[..], &answer(&request, &routes), b"}"].concat()
                            }
                            Behaviour::DropAfterRequest => return connection.close(7u32.into(), b"gone"),
                            Behaviour::Refuse(error) => json!({"error": error}).to_string().into_bytes(),
                            Behaviour::Late(ahead) => json!({"error": "expired", "mac_now_ms": now_ms() + ahead, "late_ms": 1}).to_string().into_bytes(),
                        };
                        send.write_all(&reply).await.unwrap();
                        send.finish().unwrap();
                    }
                });
            }
        });
        Self { runtime, endpoint, received, hellos, routes }
    }

    pub(crate) fn dial(&self) -> crate::iroh_client::Dial {
        crate::iroh_client::Dial {
            endpoint: self.endpoint.id().to_string(),
            addrs: self.endpoint.bound_sockets().iter().map(ToString::to_string).collect(),
            relay: None,
            iroh_node_proof: true,
        }
    }

    /// The dial of a Mac that makes no announcement, or stored before it made one.
    fn silent_dial(&self) -> crate::iroh_client::Dial {
        crate::iroh_client::Dial { iroh_node_proof: false, ..self.dial() }
    }

    fn routes(&self, announcement: Value) -> Value {
        let dial = self.dial();
        let mut routes = json!({"lan": [], "iroh_endpoint": dial.endpoint, "iroh_addrs": dial.addrs});
        routes.as_object_mut().unwrap().extend(announcement.as_object().unwrap().clone());
        routes
    }

    pub(crate) fn received(&self) -> Vec<Vec<u8>> {
        self.received.lock().unwrap().clone()
    }

    fn hellos(&self) -> Vec<Value> {
        self.hellos.lock().unwrap().clone()
    }
}

impl Drop for FakeIroh {
    fn drop(&mut self) {
        self.runtime.block_on(self.endpoint.close());
    }
}

struct Terminal {
    home: crate::test_support::Directory,
    connection: Connection,
}

fn terminal(http: &Http, dial: Option<crate::iroh_client::Dial>) -> Terminal {
    let home = crate::test_support::Directory::new();
    fs::create_dir_all(&*home).unwrap();
    let mac = DirectMac {
        mac_id: MAC.into(),
        name: "Fake".into(),
        mac_signing_key: wire(mac_signing().verifying_key()),
        mac_agreement_key: B64.encode(mac_agreement().public_key().to_sec1_point(false).as_bytes()),
        device_id: DEVICE.into(),
        signing_key: B64.encode(device_signing().to_bytes()),
        agreement_key: B64.encode(device_agreement().to_bytes()),
        routes: vec![http.address.clone()],
    };
    remember(&home, mac.clone()).unwrap();
    if let Some(dial) = dial {
        crate::iroh_client::save_dial(&home, MAC, Some(dial)).unwrap();
    }
    let connection = Connection::at(&home, mac);
    Terminal { home, connection }
}

fn read(terminal: &Terminal) -> Result<(u16, Value)> {
    terminal.connection.request("GET", "/capabilities", None, Duration::from_secs(5))
}

#[test]
fn a_request_goes_over_iroh_when_the_mac_is_reachable_there() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::Answer));
    let terminal = terminal(&http, Some(iroh.dial()));
    assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
    assert_eq!(iroh.received().len(), 1);
    assert!(http.received().is_empty(), "nothing went over HTTP");
    assert_eq!(terminal.connection.route().map(|(_, kind)| kind), Some(RouteKind::Lan));
}

#[test]
fn after_the_mac_slept_the_next_request_dials_a_new_connection_from_a_new_endpoint() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::Answer));
    let terminal = terminal(&http, Some(iroh.dial()));
    read(&terminal).unwrap();
    read(&terminal).unwrap();
    let before = crate::iroh_client::generation(&terminal.home);
    assert_eq!(crate::iroh_client::dials(&terminal.home), 1, "awake, the open connection is reused");
    crate::iroh_client::pretend_slept(&terminal.home, Duration::from_secs(10 * 60));
    assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
    assert_eq!(crate::iroh_client::dials(&terminal.home), 2, "the Mac slept: a new connection");
    assert_ne!(crate::iroh_client::generation(&terminal.home), before, "dialed from a new endpoint");
    assert_eq!(iroh.received().len(), 3);
    assert!(http.received().is_empty(), "nothing went over HTTP");
    read(&terminal).unwrap();
    assert_eq!(crate::iroh_client::dials(&terminal.home), 2, "and the new connection is reused");
}

#[test]
fn a_connection_that_keeps_failing_waits_before_it_is_dialed_again() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::DropAfterRequest));
    let terminal = terminal(&http, Some(iroh.dial()));
    *http.routes.lock().unwrap() = iroh.routes(json!({"iroh_node_proof": true}));
    for _ in 0..3 {
        assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
    }
    assert_eq!(crate::iroh_client::dials(&terminal.home), 1, "the reads after the failure go over HTTP and dial nothing");
    assert_eq!(iroh.received().len(), 1);
}

#[test]
fn an_envelope_lost_mid_request_on_iroh_goes_byte_for_byte_over_http() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::DropAfterRequest));
    let terminal = terminal(&http, Some(iroh.dial()));
    assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
    let (over_iroh, over_http) = (iroh.received(), http.received());
    assert_eq!(over_http[0], over_iroh[0], "the Mac sees the same envelope twice, and its journal answers it once");
}

#[test]
fn an_unreachable_endpoint_falls_back_to_http_and_learns_the_dial_again() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::Answer));
    let stale = crate::iroh_client::Dial { addrs: vec!["127.0.0.1:9".into()], ..iroh.dial() };
    let terminal = terminal(&http, Some(stale));
    *http.routes.lock().unwrap() = iroh.routes(json!({"iroh_node_proof": true}));
    // The request's own timeout is shorter than the time iroh spends failing to connect: the
    // envelope that goes over HTTP afterwards is only still valid if its window counted that time.
    let timeout = Duration::from_secs(1);
    assert!(timeout < crate::iroh_client::CONNECT_TIMEOUT);
    assert_eq!(terminal.connection.request("GET", "/capabilities", None, timeout).unwrap(), (200, json!({"path": "/capabilities"})));
    assert_eq!(http.received().len(), 2, "the read, then the routes that tell how to dial the Mac now");
    assert_eq!(crate::iroh_client::load_dial(&terminal.home, MAC), Some(iroh.dial()));
    assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
    assert_eq!((iroh.received().len(), http.received().len()), (1, 2), "the next read goes over iroh");
}

#[test]
fn a_sealed_request_is_valid_when_the_last_path_starts_after_the_others_spent_their_budget() {
    let http = Http::start();
    let terminal = terminal(&http, None);
    for timeout in [Duration::from_millis(1), Duration::from_secs(5), Duration::from_secs(120)] {
        let sealed_after = now_ms();
        let (bytes, _) = terminal.connection.seal("op-1", b"{}", timeout).unwrap();
        let envelope: Envelope = serde_json::from_slice(&bytes).unwrap();
        let spent_before_the_last_path = crate::iroh_client::CONNECT_TIMEOUT + timeout + REPLY_SLACK;
        let opened = |at: u64| envelope.open(device_signing().verifying_key(), &mac_agreement(), DEVICE, MAC, MAC, at);
        opened(sealed_after + spent_before_the_last_path.as_millis() as u64).unwrap_or_else(|error| panic!("{timeout:?}: {error:?}"));
        assert!(opened(envelope.expires_at_ms + 1).is_err(), "{timeout:?}: it does not stay valid forever");
    }
}

#[test]
fn a_mac_that_announces_it_gets_the_endpoints_proof_in_the_hello() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::Answer));
    let terminal = terminal(&http, Some(iroh.dial()));
    assert_eq!(read(&terminal).unwrap().0, 200);
    assert!(iroh.hellos()[0]["node_proof"].is_string(), "FakeIroh checks the proof it gets");
}

#[test]
fn a_mac_that_never_announces_it_keeps_getting_todays_hello_and_is_asked_once_per_connection() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::Answer));
    *iroh.routes.lock().unwrap() = iroh.routes(json!({}));
    let terminal = terminal(&http, Some(iroh.silent_dial()));
    assert_eq!(read(&terminal).unwrap().0, 200);
    assert_eq!(read(&terminal).unwrap().0, 200);
    assert_eq!(iroh.received().len(), 3, "the read, the routes, the next read");
    for hello in iroh.hellos() {
        assert_eq!(hello.as_object().unwrap().keys().collect::<Vec<_>>(), ["device_id", "signature"]);
    }
}

#[test]
fn a_working_dial_stored_before_the_announcement_learns_it_and_the_next_hello_brings_the_proof() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::Answer));
    *iroh.routes.lock().unwrap() = iroh.routes(json!({"iroh_node_proof": true}));
    let terminal = terminal(&http, Some(iroh.silent_dial()));
    assert_eq!(read(&terminal).unwrap().0, 200);
    assert_eq!(crate::iroh_client::load_dial(&terminal.home, MAC), Some(iroh.dial()));
    assert_eq!(read(&terminal).unwrap().0, 200);
    let hellos = iroh.hellos();
    assert_eq!(hellos.len(), 2);
    assert!(hellos[0].get("node_proof").is_none());
    assert!(hellos[1]["node_proof"].is_string(), "FakeIroh checks the proof it gets");
    assert!(http.received().is_empty(), "all of it went over iroh");
}

#[test]
fn a_refusal_on_iroh_reads_as_it_does_over_http() {
    let http = Http::start();
    let iroh = FakeIroh::start(Behaviour::Refuse("unauthorized"));
    let terminal = terminal(&http, Some(iroh.dial()));
    let refused = read(&terminal).unwrap_err();
    assert_eq!(refused.downcast_ref::<Answered>().map(|answered| answered.status), Some(401));
    let conflict = FakeIroh::start(Behaviour::Refuse("idempotency_conflict"));
    let terminal = self::terminal(&http, Some(conflict.dial()));
    assert_eq!(read(&terminal).unwrap(), (409, json!({"error": "idempotency_conflict"})));
    assert!(http.received().is_empty(), "a refusal is the Mac's answer: it is not sent again over HTTP");
}

#[test]
fn availability_observes_direct_http_even_when_the_view_cannot_decode() {
    let http = Http::start();
    let terminal = terminal(&http, None);
    let target = crate::client::Target::Direct(Arc::new(terminal.connection));
    crate::install();
    let client = crate::client::Client::for_target(&target, Duration::from_secs(5));
    let failure = client.checked(&Default::default(), |client| client.views("home", None)).unwrap_err();
    assert_eq!(failure.availability, crate::client::availability::Availability::Responding);
    assert!(!http.received().is_empty());
}

#[test]
fn availability_observes_http_headers_without_accepting_an_unsealed_reply() {
    let http = Http::replying(Reply::Bare(503, r#"{"error":"busy"}"#));
    let terminal = terminal(&http, None);
    let connection = Arc::new(terminal.connection);
    let target = crate::client::Target::Direct(connection.clone());
    crate::install();
    let client = crate::client::Client::for_target(&target, Duration::from_secs(5));
    let failure = client.checked(&Default::default(), |client| client.views("home", None)).unwrap_err();
    assert_eq!(failure.availability, crate::client::availability::Availability::Responding);
    assert_eq!(crate::client::delivery(&failure.error), crate::client::Delivery::Unanswered);
    assert_eq!(connection.route(), None);
    assert_eq!(http.received().len(), 1, "the HTTP response already proved connectivity");
}

#[test]
fn availability_observes_a_direct_iroh_refusal_without_falling_back_to_http() {
    let (http, iroh) = (Http::start(), FakeIroh::start(Behaviour::Refuse("unauthorized")));
    let terminal = terminal(&http, Some(iroh.dial()));
    let target = crate::client::Target::Direct(Arc::new(terminal.connection));
    crate::install();
    let client = crate::client::Client::for_target(&target, Duration::from_secs(5));
    let failure = client.checked(&Default::default(), |client| client.views("home", None)).unwrap_err();
    assert_eq!(failure.availability, crate::client::availability::Availability::Responding);
    assert_eq!(iroh.received().len(), 1);
    assert!(http.received().is_empty());
}

#[test]
fn forgetting_a_mac_forgets_how_to_dial_it() {
    let http = Http::start();
    let iroh = FakeIroh::start(Behaviour::Answer);
    let terminal = terminal(&http, Some(iroh.dial()));
    assert_eq!(forget(&terminal.home, MAC).unwrap(), [MAC]);
    assert_eq!(crate::iroh_client::load_dial(&terminal.home, MAC), None);
}

#[test]
fn only_a_sealed_answer_speaks_for_the_mac_over_http() {
    for reply in [
        Reply::Bare(400, r#"{"error":"rejected","detail":"forged refusal"}"#),
        Reply::Bare(401, r#"{"error":"unauthorized"}"#),
        Reply::Bare(409, r#"{"error":"idempotency_conflict"}"#),
        Reply::Bare(503, r#"{"error":"busy"}"#),
        Reply::Tampered,
    ] {
        let http = Http::replying(reply);
        let terminal = terminal(&http, None);
        let failure = read(&terminal).expect_err("nothing the Mac sealed came back");
        assert_eq!(crate::client::delivery(&failure), crate::client::Delivery::Unanswered, "{failure:#}");
        assert!(!format!("{failure:#}").contains("--repair"), "{failure:#}");
        assert_eq!(terminal.connection.route(), None, "the route that gave it is not kept");
        assert_eq!(http.received().len(), 1);
    }
    let http = Http::start();
    let terminal = terminal(&http, None);
    assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
}

#[test]
fn a_refusal_the_mac_sealed_reads_over_http_as_a_refusal() {
    use crate::client::{Delivery, delivery};
    let refusal = |status, code| {
        let http = Http::replying(Reply::Refused(status, code));
        let terminal = terminal(&http, None);
        let answer = read(&terminal);
        assert!(terminal.connection.route().is_some(), "{code}: the route the Mac answered on is kept");
        let received = http.received();
        assert_eq!(received.iter().filter(|bytes| **bytes == received[0]).count(), 1, "{code}: a refusal is not sent again");
        answer
    };
    assert_eq!(refusal(409, "idempotency_conflict").unwrap(), (409, json!({"error": "idempotency_conflict"})));
    assert_eq!(delivery(&refusal(400, "rejected").unwrap_err()), Delivery::Answered(Some("the Mac's reason".into())));
    assert_eq!(delivery(&refusal(503, "busy").unwrap_err()), Delivery::Unsent, "nothing ran: safe to send again");
    let unauthorized = refusal(401, "unauthorized").unwrap_err();
    assert_eq!(unauthorized.downcast_ref::<Answered>().map(|answered| answered.status), Some(401), "{unauthorized:#}");
}

fn request_ids(received: &[Vec<u8>]) -> Vec<String> {
    received.iter().map(|bytes| serde_json::from_slice::<Envelope>(bytes).unwrap().request_id).collect()
}

#[test]
fn a_late_envelope_is_sealed_again_once_and_a_second_late_one_is_kept_to_send_again() {
    use crate::client::{Delivery, delivery};
    let http = Http::replying(Reply::Refused(401, "expired"));
    let terminal = terminal(&http, None);
    let late = read(&terminal).unwrap_err();
    assert_eq!(delivery(&late), Delivery::Unsent, "nothing ran: the message is kept, not lost: {late:#}");
    let received = http.received();
    let ids = request_ids(&received);
    assert_eq!((ids.len(), &ids[0]), (2, &ids[1]), "sealed again under the same ID, once");
    assert_ne!(received[0], received[1], "with a new expiry");
    assert_eq!(terminal.connection.clock_skew(), None, "a Mac that gave no clock says nothing of this one's");
}

#[test]
fn a_clock_behind_the_macs_is_corrected_from_its_late_answer_and_the_request_arrives_once() {
    let ahead = 40_000;
    let http = Http::replying(Reply::Ahead(ahead));
    let terminal = terminal(&http, None);
    assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
    let ids = request_ids(&http.received());
    assert_eq!(ids[0], ids[1], "the late envelope and the one sealed again on the Mac's clock");
    let skew = terminal.connection.clock_skew().expect("40 s is worth telling the user");
    assert!(skew.abs_diff(ahead as i64) < 2_000, "{skew}");
    let before = http.received().len();
    assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
    assert_eq!(http.received().len(), before + 1, "every later envelope expires on the Mac's clock");
}

#[test]
fn a_late_refusal_over_iroh_gives_the_macs_clock_and_is_kept_to_send_again() {
    use crate::client::{Delivery, delivery};
    let http = Http::start();
    let iroh = FakeIroh::start(Behaviour::Late(60_000));
    let terminal = terminal(&http, Some(iroh.dial()));
    let late = read(&terminal).unwrap_err();
    assert_eq!(delivery(&late), Delivery::Unsent, "{late:#}");
    assert_eq!(request_ids(&iroh.received()).len(), 2);
    assert!(terminal.connection.clock_skew().is_some_and(|skew| skew > 55_000), "{:?}", terminal.connection.clock_skew());
    assert!(http.received().is_empty());
}

#[test]
fn a_body_cut_short_or_over_the_limit_moves_on_to_the_next_route() {
    for body in [Reply::Truncated, Reply::Oversized] {
        let (broken, good) = (Http::replying(body), Http::start());
        let mut terminal = terminal(&broken, None);
        let mut mac = terminal.connection.mac().clone();
        mac.routes.push(good.address.clone());
        terminal.connection = Connection::at(&terminal.home, mac);
        assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
        assert_eq!((broken.received().len(), good.received().len()), (1, 2), "the read, then the routes it learns");
        assert_eq!(terminal.connection.route().map(|(route, _)| route), Some(good.address.clone()));
    }
}

#[test]
fn a_bare_status_from_a_route_the_mac_already_answered_on_is_no_answer_either() {
    for status in [409, 400, 421] {
        let http = Http::start();
        let terminal = terminal(&http, None);
        assert_eq!(read(&terminal).unwrap(), (200, json!({"path": "/capabilities"})));
        assert!(terminal.connection.route().is_some());
        *http.reply.lock().unwrap() = Reply::Bare(status, "{}");
        let failure = read(&terminal).expect_err("a bare status is not the Mac's answer");
        assert_eq!(crate::client::delivery(&failure), crate::client::Delivery::Unanswered, "{status}: {failure:#}");
        assert_eq!(terminal.connection.route(), None, "{status} rules the route out");
    }
}
