// implements: direct-connection
// implements: direct-connection/restart
//! The iroh endpoint: a paired device keeps one QUIC connection to this Mac, through the iroh
//! relay or directly, and sends each encrypted envelope on its own stream. The connection serves
//! nothing until its first stream proves, with the device key paired here, that the connecting
//! iroh endpoint speaks for that device. Every envelope then goes through
//! `Service::handle_direct`, so it is checked, journaled and answered exactly as on the direct
//! listener. The wire protocol is in `docs/iroh-protocol.md`.
use crate::iroh_admission::{Admission, Limits, Slot};
use crate::locks::Poisonable as _;
use crate::service::{DirectRefusal, IrohStanding, Service};
use crate::start_times::StartTimes;
use alondra_e2e::Envelope;
use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::endpoint::{
    Connection, ConnectingError, ConnectionError, IncomingAddr, PortmapperConfig, QuicTransportConfig, RecvStream, SendStream, VarInt, presets,
};
use iroh::{Endpoint, RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey, Watcher};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const ALPN: &[u8] = b"alondra/1";
pub(crate) const KEY_FILE: &str = "iroh.key";
/// The UDP port tried first, so a port forwarded on the router keeps working after a restart.
pub(crate) const DEFAULT_PORT: u16 = 47811;
const MAX_HELLO: usize = 4 * 1024;
pub(crate) const MAX_REQUEST: usize = 256 * 1024;
pub(crate) const MAX_STREAMS: u32 = 32;
const RETRY: Duration = Duration::from_secs(10);
/// The relay takes an endpoint as proven only with its key's signature over this domain and the
/// ID of the Mac or device it is bound to.
pub(crate) const IROH_NODE_PROOF_DOMAIN: &[u8] = b"alondra-iroh-node-v1\0";

/// Application close codes a client reads when the Mac ends its connection.
pub(crate) mod close {
    pub(crate) const UNAUTHORIZED: u32 = 1;
    pub(crate) const HELLO_TIMEOUT: u32 = 2;
    pub(crate) const BUSY: u32 = 3;
}

/// The iroh endpoint in `service.toml`'s `[iroh]` table.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct IrohConfig {
    pub enabled: bool,
    /// `auto`: the iroh relay the Alondra relay announces; `off`: none; or that relay's URL.
    pub(crate) relay: String,
    /// The UDP port, or 0 for any free one. The default falls back to a free one when taken.
    pub(crate) port: u16,
    /// Binds only this address instead of every interface.
    pub(crate) listen: Option<IpAddr>,
    /// Asks the router for a port mapping (UPnP, NAT-PMP, PCP).
    pub(crate) portmapper: bool,
}

impl Default for IrohConfig {
    fn default() -> Self {
        Self { enabled: true, relay: "auto".into(), port: DEFAULT_PORT, listen: None, portmapper: true }
    }
}

impl IrohConfig {
    /// `auto` learns its relay after the endpoint starts, so not knowing it yet is not being off.
    pub(crate) fn relay_configured(&self) -> bool {
        self.relay != "off"
    }

    pub(crate) fn fixed_relay(&self) -> Result<Option<RelayUrl>> {
        match self.relay.as_str() {
            "auto" | "off" => Ok(None),
            url => Ok(Some(relay_url(url)?)),
        }
    }
}

pub(crate) fn relay_url(url: &str) -> Result<RelayUrl> {
    let parsed: RelayUrl = url.parse().with_context(|| format!("invalid iroh relay URL {url}"))?;
    let loopback = parsed.scheme() == "http" && matches!(parsed.host_str(), Some("127.0.0.1" | "localhost"));
    anyhow::ensure!(parsed.scheme() == "https" || loopback, "the iroh relay must use https");
    Ok(parsed)
}

/// This Mac's iroh identity, beside its other service keys. The first daemon to start writes it;
/// a concurrent one reads the same key.
pub(crate) fn load_or_create_key(dir: &Path) -> Result<SecretKey> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let path = dir.join(KEY_FILE);
    if !path.exists() {
        let mut bytes = [0u8; 32];
        SystemRandom::new().fill(&mut bytes).map_err(|_| anyhow!("OS randomness failed"))?;
        let temporary = dir.join(format!(".{KEY_FILE}.{}", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .with_context(|| format!("create {}", temporary.display()))?;
        file.write_all(URL_SAFE_NO_PAD.encode(bytes).as_bytes())?;
        file.sync_all()?;
        let linked = std::fs::hard_link(&temporary, &path);
        std::fs::remove_file(&temporary)?;
        match linked {
            Ok(()) => return Ok(SecretKey::from_bytes(&bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).with_context(|| format!("write {}", path.display())),
        }
    }
    Ok(SecretKey::from_bytes(&crate::service::private_key(&path)?))
}

#[derive(Default)]
struct Status {
    endpoint: Option<String>,
    relay: Option<String>,
    relay_configured: bool,
    relay_connected: bool,
    relay_refusal: Option<String>,
}

/// The iroh relay in use, whether this Mac means to have one, and whether it is connected to it.
#[derive(Default)]
pub(crate) struct RelayState {
    pub(crate) url: Option<String>,
    pub(crate) configured: bool,
    pub(crate) connected: bool,
}

/// A holder that panics leaves it whole, so it is recovered: plain fields set one by one.
static STATUS: Mutex<Option<Status>> = Mutex::new(None);

fn update(change: impl FnOnce(&mut Status)) {
    change(STATUS.lock_or_recover("the iroh status").get_or_insert_with(Status::default));
}

/// What `/daemon` reports about the endpoint and macOS's Local Network permission.
pub(crate) fn status() -> serde_json::Value {
    let reachability = crate::reachability::current();
    let guard = STATUS.lock_or_recover("the iroh status");
    let local_network = crate::local_network::current();
    match &*guard {
        None => json!({"endpoint": null, "local_network": local_network, "reachability": reachability}),
        Some(status) => json!({
            "endpoint": status.endpoint, "relay": status.relay, "relay_connected": status.relay_connected,
            "relay_refusal": status.relay_refusal, "local_network": local_network,
            "reachability": reachability,
        }),
    }
}

pub(crate) fn relay_state() -> RelayState {
    match &*STATUS.lock_or_recover("the iroh status") {
        Some(status) => RelayState {
            url: status.relay.clone(),
            configured: status.relay_configured,
            connected: status.relay_connected,
        },
        None => RelayState::default(),
    }
}

pub(crate) async fn bind(key: SecretKey, config: &IrohConfig) -> Result<Endpoint> {
    let transport = QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(VarInt::from_u32(MAX_STREAMS))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .build();
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .alpns(vec![ALPN.to_vec()])
        .relay_mode(RelayMode::Custom(RelayMap::empty()))
        .transport_config(transport)
        .portmapper_config(if config.portmapper { PortmapperConfig::default() } else { PortmapperConfig::Disabled });
    builder = match config.listen {
        Some(ip) => builder.clear_ip_transports().bind_addr(SocketAddr::new(ip, config.port))?,
        None if config.port != 0 => builder
            .bind_addr(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), config.port))?
            .bind_addr(SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), config.port))?,
        None => builder,
    };
    Ok(builder.bind().await?)
}

/// What the endpoint starts with: this Mac's key, its settings and the iroh relay it already knows.
pub(crate) struct Identity {
    pub(crate) key: SecretKey,
    pub(crate) config: IrohConfig,
    pub(crate) relay: Option<RelayUrl>,
}

/// The endpoint bound and on its iroh relay, which serves nobody yet: a connection that arrives
/// waits for `run`.
pub struct Bound {
    endpoint: Endpoint,
    port_fixed: bool,
    relay: Option<RelayUrl>,
}

impl Bound {
    async fn new(identity: Identity, times: Arc<StartTimes>) -> Option<Self> {
        let Identity { key, config, relay } = identity;
        let (endpoint, port_fixed) = bind_preferring_port(&key, &config).await?;
        log!("iroh endpoint {} on {:?}", endpoint.id(), endpoint.bound_sockets());
        update(|status| {
            status.endpoint = Some(endpoint.id().to_string());
            status.relay_configured = config.relay_configured();
        });
        if let Some(url) = relay.clone() {
            join_relay(&endpoint, url).await;
        }
        tokio::spawn(report_relay(endpoint.clone(), times));
        Some(Self { endpoint, port_fixed, relay })
    }
}

/// The endpoint the devices of the service at `home` dial.
pub fn mac_endpoint(home: &Path) -> Result<iroh::EndpointId> {
    Ok(crate::service::iroh_identity(home)?.context("the service has no iroh endpoint")?.key.public())
}

/// Binds the endpoint of the service at `home` while the daemon still opens its data, so the
/// devices reach the Mac as soon as there is something to answer. None without one, or when it
/// cannot be bound: `run` then binds its own.
pub async fn bind_early(home: std::path::PathBuf, times: Arc<StartTimes>) -> Option<Bound> {
    match crate::service::iroh_identity(&home) {
        Ok(identity) => Bound::new(identity?, times).await,
        Err(error) => {
            log!("the iroh endpoint waits for the service: {error:#}");
            None
        }
    }
}

/// Serves the endpoint for as long as the daemon runs, binding again after a failure.
pub async fn run(service: Arc<Service>, early: Option<Bound>, times: Arc<StartTimes>) {
    let config = service.iroh_config().clone();
    let mut bound = early.filter(|bound| bound.endpoint.id() == service.iroh_key().public());
    let Bound { endpoint, port_fixed, relay } = loop {
        if let Some(bound) = bound.take() {
            break bound;
        }
        let identity = Identity { key: service.iroh_key().clone(), config: config.clone(), relay: None };
        bound = Bound::new(identity, times.clone()).await;
        if bound.is_none() {
            alondra_core::clock::sleep(RETRY).await;
        }
    };
    let portmapper = if config.portmapper { PortmapperConfig::default() } else { PortmapperConfig::Disabled };
    tokio::spawn(follow_relay(endpoint.clone(), service.clone(), config, relay));
    tokio::spawn(publish_addresses(endpoint.clone(), service.clone()));
    let watched = endpoint.clone();
    tokio::spawn(async move { crate::reachability::watch(watched, port_fixed, &portmapper).await });
    times.prepared();
    serve_within(endpoint, service, Limits::default(), times).await;
}

/// Binds the configured port; when the default one is taken, any free one. The flag says whether
/// the port is the same on every start.
pub(crate) async fn bind_preferring_port(key: &SecretKey, config: &IrohConfig) -> Option<(Endpoint, bool)> {
    prefer_port(config, |config| async move { bind(key.clone(), &config).await }).await
}

/// The port policy of `bind_preferring_port` over any binder, so a test decides which ports are taken.
pub(crate) async fn prefer_port<T, Bind, Binding>(config: &IrohConfig, bind: Bind) -> Option<(T, bool)>
where
    Bind: Fn(IrohConfig) -> Binding,
    Binding: Future<Output = Result<T>>,
{
    match bind(config.clone()).await {
        Ok(bound) => return Some((bound, config.port != 0)),
        Err(error) if config.port == DEFAULT_PORT => log!("iroh port {DEFAULT_PORT} not free, using any: {error:#}"),
        Err(error) => {
            log!("iroh endpoint cannot bind: {error:#}");
            return None;
        }
    }
    match bind(IrohConfig { port: 0, ..config.clone() }).await {
        Ok(bound) => Some((bound, false)),
        Err(error) => {
            log!("iroh endpoint cannot bind: {error:#}");
            None
        }
    }
}

/// Accepts connections until the endpoint closes. A test that needs the Mac to wait for a hello
/// that comes late on a busy machine, to give up on one that never comes, or a smaller pool,
/// chooses other `limits`.
pub(crate) async fn serve_within(endpoint: Endpoint, service: Arc<Service>, limits: Limits, times: Arc<StartTimes>) {
    let admission = Admission::new(limits);
    while let Some(incoming) = endpoint.accept().await {
        let (service, admission, times) = (service.clone(), admission.clone(), times.clone());
        tokio::spawn(async move {
            let arriving = alondra_core::clock::instant();
            let arrived = incoming.remote_addr();
            let connection = match incoming.await {
                Ok(connection) => connection,
                Err(error) => return log_refused_handshake(&arrived, &error),
            };
            let handshake = alondra_core::clock::since(arriving);
            serve_connection(&service, &admission, connection, handshake, times).await;
        });
    }
}

/// The parts of a new connection, until the answer to its first request tells them in one line.
struct Opening {
    handshake: Duration,
    hello: Duration,
    greeted: alondra_core::clock::Instant,
    start: Arc<StartTimes>,
}

impl Opening {
    fn answered(self, device_id: &str, route: crate::app_requests::Route, asked: alondra_core::clock::Instant) {
        let answer = alondra_core::clock::since(asked);
        self.start.log(format!(
            "iroh connection answered its first request: device={device_id} route={} handshake_ms={} hello_ms={} until_request_ms={} answer_ms={}",
            route.label(),
            self.handshake.as_millis(),
            self.hello.as_millis(),
            asked.saturating_duration_since(self.greeted).as_millis(),
            answer.as_millis(),
        ));
        self.start.answered(answer);
    }
}

/// Why a connection never finished its handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HandshakeFailure {
    TimedOut,
    ClosedByPeer,
    Transport,
    Other,
}

pub(crate) fn handshake_failure(error: &ConnectingError) -> HandshakeFailure {
    match error {
        ConnectingError::ConnectionError { source: ConnectionError::TimedOut, .. } => HandshakeFailure::TimedOut,
        ConnectingError::ConnectionError {
            source: ConnectionError::ConnectionClosed(_) | ConnectionError::ApplicationClosed(_) | ConnectionError::Reset,
            ..
        } => HandshakeFailure::ClosedByPeer,
        ConnectingError::ConnectionError { source: ConnectionError::TransportError(_), .. } => HandshakeFailure::Transport,
        _ => HandshakeFailure::Other,
    }
}

fn log_refused_handshake(arrived: &IncomingAddr, error: &ConnectingError) {
    let path = crate::reachability::path_kind(&arrived.clone().into());
    let peer = match arrived {
        IncomingAddr::Relay { endpoint_id, .. } => endpoint_id.fmt_short().to_string(),
        _ => "unknown".to_owned(),
    };
    log!("iroh connection failed: {:?} over {path:?} from {peer}: {error}", handshake_failure(error));
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    device_id: String,
    signature: String,
    #[serde(default)]
    node_proof: Option<String>,
}

struct Admitted {
    device_id: String,
    standing: IrohStanding,
    _slot: Slot,
}

async fn serve_connection(service: &Arc<Service>, admission: &Arc<Admission>, connection: Connection, handshake: Duration, start: Arc<StartTimes>) {
    let opened_at = alondra_core::clock::instant();
    log!("iroh connection opened from {} over {}", connection.remote_id().fmt_short(), crate::app_requests::Route::of(&connection).label());
    let greeting = admission.greet(&connection);
    let deadline = alondra_core::clock::instant() + admission.limits.hello;
    let admitted = match alondra_core::clock::timeout_at(deadline, hello(service, admission, greeting, &connection)).await {
        Ok(Ok(admitted)) => admitted,
        Ok(Err(code)) => {
            let reason: &[u8] = if code == close::BUSY { b"busy" } else { b"unauthorized" };
            return connection.close(VarInt::from_u32(code), reason);
        }
        Err(_) => return connection.close(VarInt::from_u32(close::HELLO_TIMEOUT), b"no hello"),
    };
    let device_id = admitted.device_id.clone();
    log!(
        "iroh hello finished: device={device_id} route={} hello_ms={}",
        crate::app_requests::Route::of(&connection).label(),
        alondra_core::clock::since(opened_at).as_millis()
    );
    if admitted.standing == IrohStanding::Revoked {
        if let Ok(Ok((send, recv))) = alondra_core::clock::timeout_at(deadline, connection.accept_bi()).await {
            let served = serve_stream(service, &device_id, &connection, send, recv);
            let _ = alondra_core::clock::timeout_at(deadline, served).await;
        }
        return connection.close(VarInt::from_u32(close::UNAUTHORIZED), b"revoked");
    }
    let opened = alondra_core::clock::instant();
    let mut opening = Some(Opening { handshake, hello: opened.saturating_duration_since(opened_at), greeted: opened, start });
    let followed = tokio::spawn(crate::reachability::follow(connection.clone()));
    let ended = loop {
        let (send, recv) = match connection.accept_bi().await {
            Ok(stream) => stream,
            Err(error) => break how_it_ended(&error),
        };
        let (service, device_id, connection) = (service.clone(), device_id.clone(), connection.clone());
        let (opening, asked) = (opening.take(), alondra_core::clock::instant());
        tokio::spawn(async move {
            serve_stream(&service, &device_id, &connection, send, recv).await;
            if let Some(opening) = opening {
                opening.answered(&device_id, crate::app_requests::Route::of(&connection), asked);
            }
        });
    };
    drop(admitted);
    if let Ok(crate::reachability::Followed { best: Some(kind), bytes }) = followed.await {
        crate::reachability::record_session(kind, bytes);
        log!(
            "iroh connection from {device_id} closed after {:?}, path {kind:?}, bytes lan={} internet={} relay={}, {ended}",
            alondra_core::clock::since(opened),
            bytes.lan,
            bytes.internet,
            bytes.relay
        );
    }
}

/// Who ended a connection, for the log. A phone that slept without closing its own only goes quiet.
pub(crate) fn how_it_ended(error: &ConnectionError) -> &'static str {
    match error {
        ConnectionError::ApplicationClosed(_) | ConnectionError::ConnectionClosed(_) => "closed by the device",
        ConnectionError::TimedOut => "the device went quiet",
        ConnectionError::LocallyClosed => "closed by this Mac",
        ConnectionError::Reset => "the device forgot it",
        _ => "the transport failed",
    }
}

/// A hello may carry the endpoint key's proof for the relay; one that does not hold refuses it.
fn node_proof_holds(hello: &Hello, endpoint: &[u8; 32]) -> bool {
    hello.node_proof.as_ref().is_none_or(|proof| {
        let message = [IROH_NODE_PROOF_DOMAIN, hello.device_id.as_bytes()].concat();
        URL_SAFE_NO_PAD.decode(proof).is_ok_and(|proof| {
            ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, endpoint).verify(&message, &proof).is_ok()
        })
    })
}

/// The first stream: the device ID and its signature over both endpoints. A device approved
/// here moves to the main pool; a revoked one keeps its greeting slot. `Err` is the close code.
async fn hello(
    service: &Service,
    admission: &Arc<Admission>,
    greeting: Slot,
    connection: &Connection,
) -> Result<Admitted, u32> {
    let (mut send, mut recv) = connection.accept_bi().await.map_err(|_| close::UNAUTHORIZED)?;
    let hello: Option<Hello> =
        recv.read_to_end(MAX_HELLO).await.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let endpoint = connection.remote_id();
    let proven = hello.filter(|hello| node_proof_holds(hello, endpoint.as_bytes())).and_then(|hello| {
        service.iroh_hello_proven(&hello.device_id, &hello.signature, endpoint.as_bytes()).map(|standing| (hello, standing))
    });
    let Some((hello, standing)) = proven else {
        if reply(&mut send, &json!({"error": "unauthorized"})).await {
            admission.limits.delivered(&mut send).await;
        }
        return Err(close::UNAUTHORIZED);
    };
    service.remember_iroh_hello(
        &hello.device_id,
        &endpoint.to_string(),
        &hello.signature,
        hello.node_proof.as_deref(),
    );
    let slot = match standing {
        IrohStanding::Approved => admission.establish(greeting, &hello.device_id, connection).ok_or(close::BUSY)?,
        IrohStanding::Revoked => greeting,
    };
    reply(&mut send, &json!({"ok": true})).await;
    Ok(Admitted { device_id: hello.device_id, standing, _slot: slot })
}

/// Hands the answer to the network, which sends it again until it arrives. Closing the connection
/// drops what has not: only an answer that is followed by a close waits for its delivery.
async fn reply(send: &mut SendStream, body: &serde_json::Value) -> bool {
    send.write_all(body.to_string().as_bytes()).await.is_ok() && send.finish().is_ok()
}

/// Answers one envelope. An answer that tells the device it is no longer approved here is
/// delivered, then the connection closes.
async fn serve_stream(
    service: &Service,
    device_id: &str,
    connection: &Connection,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let route = crate::app_requests::Route::of(connection);
    let answer = match recv.read_to_end(MAX_REQUEST).await {
        Ok(bytes) => answered(service, device_id, &bytes, route).await,
        Err(iroh::endpoint::ReadToEndError::TooLong) => {
            log!("device request rejected: operation=encrypted_request transport={} status=413 reason=too_large limit_bytes={MAX_REQUEST}", route.label());
            Answer::kept(refusal("too_large", None))
        }
        Err(_) => return,
    };
    if send.write_all(&answer.body).await.is_ok() {
        let _ = send.finish();
        if answer.ends_connection {
            let _ = send.stopped().await;
        }
    }
    if answer.ends_connection {
        connection.close(VarInt::from_u32(close::UNAUTHORIZED), b"not approved");
    }
}

struct Answer {
    body: Vec<u8>,
    ends_connection: bool,
}

impl Answer {
    fn kept(body: Vec<u8>) -> Self {
        Self { body, ends_connection: false }
    }
}

pub(crate) async fn answer(service: &Service, device_id: &str, body: &[u8]) -> Vec<u8> {
    answered(service, device_id, body, crate::app_requests::Route::InProcess).await.body
}

async fn answered(service: &Service, device_id: &str, body: &[u8], route: crate::app_requests::Route) -> Answer {
    let Ok(envelope) = serde_json::from_slice::<Envelope>(body) else {
        log!("device request rejected: operation=encrypted_request transport={} status=400 reason=invalid_envelope request_bytes={}", route.label(), body.len());
        return Answer::kept(refusal("invalid_envelope", None));
    };
    if envelope.sender != device_id {
        log!("device request rejected: operation=encrypted_request transport={} status=400 reason=wrong_sender", route.label());
        return Answer::kept(refusal("wrong_sender", None));
    }
    let body = match service.handle_arrived(envelope, crate::app_requests::Arrival::new(route, body.len())).await {
        Ok((sealed, lease)) => {
            drop(lease);
            wrapped("response", &sealed)
        }
        Err(DirectRefusal::Revoked(sealed)) => {
            return Answer { body: wrapped("revoked", &sealed), ends_connection: true };
        }
        Err(DirectRefusal::Unauthorized(_)) => {
            let ends_connection = !service.iroh_device_approved(device_id);
            return Answer { body: refusal("unauthorized", None), ends_connection };
        }
        Err(DirectRefusal::Misdirected) => refusal("wrong_mac", None),
        Err(DirectRefusal::Conflict) => refusal("idempotency_conflict", None),
        Err(DirectRefusal::Rejected(detail)) => refusal("rejected", Some(detail)),
        Err(DirectRefusal::Sealed { code, detail, extra, .. }) => refusal_with(code, detail, extra),
    };
    Answer::kept(body)
}

fn wrapped(key: &str, sealed: &[u8]) -> Vec<u8> {
    [format!("{{\"{key}\":").as_bytes(), sealed, b"}"].concat()
}

fn refusal(code: &str, detail: Option<String>) -> Vec<u8> {
    refusal_with(code, detail, json!({}))
}

/// The connection already proves the Mac, so a refusal over iroh carries its fields in the clear.
fn refusal_with(code: &str, detail: Option<String>, extra: serde_json::Value) -> Vec<u8> {
    let mut body = json!({"error": code});
    if let serde_json::Value::Object(fields) = extra {
        body.as_object_mut().expect("an object").extend(fields);
    }
    if let Some(detail) = detail {
        body["detail"] = detail.into();
    }
    body.to_string().into_bytes()
}

/// Keeps the endpoint on the configured iroh relay, or on the one the Alondra relay announces: at a
/// start, the one it announced to the last run until it answers. `joined` is the one it is already on.
pub(crate) async fn follow_relay(endpoint: Endpoint, service: Arc<Service>, config: IrohConfig, joined: Option<RelayUrl>) {
    let fixed = match config.fixed_relay() {
        Ok(fixed) => fixed,
        Err(error) => return log!("iroh relay not used: {error:#}"),
    };
    if config.relay == "off" {
        return;
    }
    if let Some(url) = fixed {
        return use_relay(&endpoint, &service, joined, Some(url)).await;
    }
    let mut announced = service.iroh_relay_announced();
    if let Some(url) = &joined {
        tell_relay(&service, Some(url));
    }
    let mut current = joined;
    loop {
        let next = announced.borrow_and_update().clone();
        match next.as_deref().map(relay_url).transpose() {
            Ok(named) if named != current => {
                use_relay(&endpoint, &service, current.take(), named.clone()).await;
                current = named;
            }
            Ok(_) => {}
            Err(error) => log!("announced iroh relay not used: {error:#}"),
        }
        if announced.changed().await.is_err() {
            return;
        }
    }
}

async fn use_relay(endpoint: &Endpoint, service: &Service, previous: Option<RelayUrl>, named: Option<RelayUrl>) {
    tell_relay(service, named.as_ref());
    if previous == named {
        return;
    }
    if let Some(previous) = previous {
        endpoint.remove_relay(&previous).await;
    }
    match named {
        Some(url) => join_relay(endpoint, url).await,
        None => log!("iroh endpoint uses no relay"),
    }
}

async fn join_relay(endpoint: &Endpoint, url: RelayUrl) {
    log!("iroh endpoint uses relay {url}");
    endpoint.insert_relay(url.clone(), Arc::new(RelayConfig::from(url))).await;
}

/// The devices are told to reach this Mac through `named` from now on.
fn tell_relay(service: &Service, named: Option<&RelayUrl>) {
    let shown = named.map(ToString::to_string);
    update(|status| status.relay = shown.clone());
    service.set_iroh_dial(|dial| dial.relay = shown);
}

/// Keeps the direct addresses devices are told to dial this endpoint at up to date.
async fn publish_addresses(endpoint: Endpoint, service: Arc<Service>) {
    let mut watcher = endpoint.watch_addr();
    loop {
        let addresses = watcher.get().ip_addrs().map(ToString::to_string).collect();
        service.set_iroh_dial(|dial| dial.addresses = addresses);
        if watcher.updated().await.is_err() {
            return;
        }
    }
}

/// Logs when the relay connection comes up, drops, or refuses this Mac (not yet bound).
type RelayReading = (bool, Option<String>);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RelayChange<'a> {
    Refused(&'a str),
    Connected,
    Lost,
}

pub(crate) fn relay_change<'a>(last: Option<&RelayReading>, connected: bool, refusal: Option<&'a str>) -> Option<RelayChange<'a>> {
    match refusal {
        Some(reason) => Some(RelayChange::Refused(reason)),
        None if connected => Some(RelayChange::Connected),
        None if last.is_some_and(|(was_connected, _)| *was_connected) => Some(RelayChange::Lost),
        None => None,
    }
}

async fn report_relay(endpoint: Endpoint, times: Arc<StartTimes>) {
    let mut watcher = endpoint.home_relay_status();
    let mut last: Option<RelayReading> = None;
    loop {
        let statuses = watcher.get();
        let now = statuses.first().map(|status| (status.is_connected(), status.auth_denied_reason().map(str::to_owned)));
        if now != last {
            let (connected, refusal) = now.clone().unwrap_or((false, None));
            match relay_change(last.as_ref(), connected, refusal.as_deref()) {
                Some(RelayChange::Refused(reason)) => log!("iroh relay refused this Mac: {reason}"),
                Some(RelayChange::Connected) => {
                    times.relay_connected();
                    log!("iroh relay connected");
                }
                Some(RelayChange::Lost) => log!("iroh relay lost"),
                None => {}
            }
            update(|status| {
                status.relay_connected = connected;
                status.relay_refusal = refusal;
            });
            last = now;
        }
        if watcher.updated().await.is_err() {
            return;
        }
    }
}
