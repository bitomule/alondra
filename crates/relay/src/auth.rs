// implements: relay
use crate::off_worker;
use alondra_e2e::{HttpChallengeVerifier, check_http_challenge};
use anyhow::{Context, Result, bail};
use axum::http::{HeaderMap, Method, Uri};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::ecdsa::VerifyingKey;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_ACCOUNT_MACS: usize = 16;
const MAX_ACCOUNT_DEVICES: usize = 64;
/// Live and retired together: a retired ID stays on record so it is never enrolled again.
const MAX_ACCOUNT_MAC_IDS: usize = 256;
const MAX_ACCOUNT_DEVICE_IDS: usize = 1024;
const CLOCK_SKEW_MS: u64 = 120_000;
const NONCES_PER_ACCOUNT: usize = 4096;
const REMOVED_MACS_SHARE: &str = "removed";
const REGISTRY_SCHEMA_VERSION: u32 = 3;
const REGISTRY_GUARD: &[u8] = b"alondra-relay-device-registry-v3\n";
/// Read and rewritten on start. A relay that only knows these refuses the current ones, so it
/// cannot rewrite the registry and drop the fields it does not know.
const UPGRADABLE_SCHEMA_VERSION: u32 = 2;
const UPGRADABLE_REGISTRY_GUARD: &[u8] = b"alondra-relay-device-registry-v2\n";
const IROH_NODE_PROOF_DOMAIN: &[u8] = b"alondra-iroh-node-v1\0";

#[cfg(test)]
pub(crate) static FAIL_AFTER_RENAME_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

#[derive(Clone, Deserialize)]
pub struct Config {
    pub listen: String,
    pub issuer: String,
    pub audience: String,
    pub jwks_url: String,
    /// Permit an `http://` JWKS URL, for a key service only a private network reaches.
    #[serde(default)]
    pub allow_internal_http_jwks: bool,
    /// A Mac the relay imports at start. Every other Mac enrolls through `POST /v1/macs`.
    #[serde(flatten)]
    pub bootstrap_mac: Option<BootstrapMac>,
    pub device_registry_path: PathBuf,
    /// Optional APNs signing credential. Push endpoints fail closed when omitted.
    #[serde(default)]
    pub apns: Option<crate::push::ApnsConfig>,
}

#[derive(Clone, Deserialize)]
pub struct BootstrapMac {
    pub owner_sub: String,
    pub mac_id: String,
    /// SEC1 uncompressed P-256 public key, base64url without padding.
    pub mac_signing_key: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PushRegistration {
    pub token: String,
    pub environment: String,
    pub push_binding: String,
}

/// The offline session whose token registered a push. When that session ends the
/// phone can no longer act on what it is sent, so the registration ends with it.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PushSession {
    pub sid: String,
    pub client_id: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PhoneDevice {
    pub device_id: String,
    pub owner_sub: String,
    pub signing_key: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MacDevice {
    pub mac_id: String,
    pub owner_sub: String,
    pub signing_key: String,
    pub agreement_key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacRegistration {
    pub mac_id: String,
    pub signing_key: String,
    pub agreement_key: String,
}

#[derive(Default, Clone)]
struct DeviceRegistry {
    devices: HashMap<String, PhoneDevice>,
    phone_macs: HashMap<String, String>,
    revoked_ids: HashSet<String>,
    push: HashMap<String, PushRegistration>,
    push_sessions: HashMap<String, PushSession>,
    push_ended: HashSet<String>,
    macs: HashMap<String, MacDevice>,
    revoked_mac_ids: HashSet<String>,
    /// Device or Mac ID → its iroh endpoint ID (hex Ed25519 public key).
    iroh_nodes: HashMap<String, String>,
    /// Devices whose binding was signed by the endpoint key itself. A Mac binds only that way.
    proven_iroh_nodes: HashSet<String>,
    /// Accounts the account source closed: their tokens and enrollments are refused.
    closed_owners: HashSet<String>,
    /// The last removal of the account source this registry holds.
    removals_seq: u64,
    /// Mac ID → what the account removed from it, which the Mac reads to unpair those clients.
    account_removals: BTreeMap<String, MacRemovals>,
    /// Owner → the device IDs it retired, which stay on record.
    retired_devices: BTreeMap<String, u32>,
    /// Owner → the Mac IDs it retired.
    retired_macs: BTreeMap<String, u32>,
    /// Rises with every write, so that the account source can tell this registry went back.
    generation: u64,
    /// The later generation the account source had seen when this registry was found to be older.
    /// Until an operator accepts the registry, no account is let in.
    held_behind: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct StoredDeviceRegistry {
    #[serde(default)]
    schema_version: Option<u32>,
    devices: Vec<PhoneDevice>,
    #[serde(default)]
    phone_macs: HashMap<String, String>,
    revoked_ids: Vec<String>,
    #[serde(default)]
    push: HashMap<String, PushRegistration>,
    #[serde(default)]
    push_sessions: HashMap<String, PushSession>,
    #[serde(default)]
    push_ended: Vec<String>,
    #[serde(default)]
    macs: Vec<MacDevice>,
    #[serde(default)]
    revoked_mac_ids: Vec<String>,
    #[serde(default)]
    iroh_nodes: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    proven_iroh_nodes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    closed_owners: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    removals_seq: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    account_removals: BTreeMap<String, MacRemovals>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    retired_devices: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    retired_macs: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    held_behind: Option<u64>,
}

/// What the account removed from one Mac: the clients paired with it, each with when, and the Mac
/// itself once `signing_key` is held, kept so that the removed Mac can still read this.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MacRemovals {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_key: Option<String>,
    #[serde(default)]
    pub clients: BTreeMap<String, u64>,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// One removal an account source orders: a Mac with its clients, one client, or a whole account.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Removal {
    Mac { owner: String, mac_id: String },
    Client { owner: String, client_id: String, mac_id: String },
    Owner { owner: String },
}

/// What applying a batch of numbered removals left.
#[derive(Debug, PartialEq, Eq)]
pub enum RemovalsApplied {
    /// Every removal up to this number is held.
    Through(u64),
    /// The batch does not follow the last held removal, which is this one: nothing was applied.
    Gap(u64),
    /// The batch ends below the last held removal, which is this one: nothing was applied.
    Behind(u64),
}

/// A device or Mac names the iroh endpoint that may use the iroh relay on its behalf. `proof` is
/// the endpoint key's Ed25519 signature over the proof domain and the device ID.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IrohNodeBinding {
    pub iroh_node_id: String,
    pub proof: String,
}

/// The iroh endpoint a Mac saw one of its devices say hello from, with that hello's signature.
/// `proof`, when the device gave one, is the same endpoint-key signature as in [`IrohNodeBinding`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceIrohNodeBinding {
    pub iroh_node_id: String,
    pub hello_signature: String,
    #[serde(default)]
    pub proof: Option<String>,
}

/// Who an iroh endpoint ID speaks for, so the account gate can be checked before relaying.
#[derive(Debug, PartialEq, Eq)]
pub struct IrohNodeHolder {
    pub owner_sub: String,
    pub mac_id: String,
    pub client_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RegistryOnDisk {
    Current(StoredDeviceRegistry),
    Legacy(Vec<PhoneDevice>),
}

#[derive(Deserialize)]
struct SessionClaims {
    sid: Option<String>,
    azp: Option<String>,
    scope: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Identity {
    pub device_id: String,
    pub owner_sub: String,
}

pub struct Auth {
    pub config: Config,
    pub jwt: crate::jwt::Verifier,
    devices: Mutex<DeviceRegistry>,
    registry_poisoned: AtomicBool,
    removals_pending: AtomicBool,
    held: AtomicBool,
    /// The generation read from disk, until the account source's list has been compared with it.
    unwitnessed: Mutex<Option<u64>>,
    _lock: Option<std::fs::File>,
    verifier: Mutex<HttpChallengeVerifier>,
    server_epoch: [u8; 16],
    #[cfg(test)]
    verification_time: Mutex<Option<u64>>,
    #[cfg(test)]
    registry_writes: std::sync::atomic::AtomicUsize,
}

impl Auth {
    pub async fn open(config: Config) -> Result<Self> {
        if config.issuer.is_empty() || config.audience.is_empty() {
            bail!("issuer and audience are required");
        }
        if let Some(mac) = &config.bootstrap_mac {
            if mac.owner_sub.is_empty() || mac.mac_id.is_empty() {
                bail!("a bootstrap Mac needs owner_sub and mac_id");
            }
            verifying_key(&mac.mac_signing_key).context("invalid bootstrap Mac signing key")?;
        }
        let lock = lock_registry(&config.device_registry_path)?;
        let jwt = crate::jwt::Verifier::open(
            config.issuer.clone(),
            config.audience.clone(),
            config.jwks_url.clone(),
            config.allow_internal_http_jwks,
        )
        .await?;
        let mut auth = Self::from_verifier(config, jwt)?;
        auth._lock = Some(lock);
        Ok(auth)
    }

    fn from_verifier(config: Config, jwt: crate::jwt::Verifier) -> Result<Self> {
        let guard_path = schema_guard_path(&config.device_registry_path);
        let guarded = guard_path.exists();
        let guard = guarded.then(|| std::fs::read(&guard_path)).transpose()?;
        let outdated_guard = guard.as_deref() == Some(UPGRADABLE_REGISTRY_GUARD);
        if guard.is_some_and(|guard| guard != REGISTRY_GUARD) && !outdated_guard {
            bail!("invalid device registry schema guard");
        }
        if guarded && !config.device_registry_path.exists() {
            bail!("guarded device registry is missing");
        }
        let mut migrated_registry = !guarded || outdated_guard;
        let mut devices = if config.device_registry_path.exists() {
            let raw = std::fs::read(&config.device_registry_path)?;
            let (
                schema_version,
                list,
                mut phone_macs,
                revoked_ids,
                push,
                mut push_sessions,
                push_ended,
                macs,
                revoked_mac_ids,
                iroh_nodes,
                proven_iroh_nodes,
                closed_owners,
                removals_seq,
                account_removals,
                retired_devices,
                retired_macs,
                generation,
                held_behind,
            ) = match serde_json::from_slice(&raw)? {
                RegistryOnDisk::Current(StoredDeviceRegistry {
                    schema_version,
                    devices,
                    phone_macs,
                    revoked_ids,
                    push,
                    push_sessions,
                    push_ended,
                    macs,
                    revoked_mac_ids,
                    iroh_nodes,
                    proven_iroh_nodes,
                    closed_owners,
                    removals_seq,
                    account_removals,
                    retired_devices,
                    retired_macs,
                    generation,
                    held_behind,
                }) => (
                    schema_version,
                    devices,
                    phone_macs,
                    revoked_ids,
                    push,
                    push_sessions,
                    push_ended,
                    macs,
                    revoked_mac_ids,
                    iroh_nodes,
                    proven_iroh_nodes,
                    closed_owners,
                    removals_seq,
                    account_removals,
                    retired_devices,
                    retired_macs,
                    generation,
                    held_behind,
                ),
                RegistryOnDisk::Legacy(devices) => (
                    None,
                    devices,
                    HashMap::new(),
                    Vec::new(),
                    HashMap::new(),
                    HashMap::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    HashMap::new(),
                    Vec::new(),
                    Vec::new(),
                    0,
                    BTreeMap::new(),
                    BTreeMap::new(),
                    BTreeMap::new(),
                    0,
                    None,
                ),
            };
            if guarded
                && !matches!(
                    schema_version,
                    Some(REGISTRY_SCHEMA_VERSION | UPGRADABLE_SCHEMA_VERSION)
                )
            {
                bail!(
                    "device registry was rewritten by an older version; refusing unsafe migration"
                );
            }
            if !guarded && schema_version.is_some() {
                bail!("device registry guard is missing");
            }
            migrated_registry |= schema_version == Some(UPGRADABLE_SCHEMA_VERSION);
            let devices: HashMap<_, _> =
                list.into_iter().map(|d| (d.device_id.clone(), d)).collect();
            if phone_macs.keys().any(|id| !devices.contains_key(id)) {
                bail!("phone binding references inactive device");
            }
            let missing_bindings = devices.keys().any(|id| !phone_macs.contains_key(id));
            if guarded && missing_bindings {
                bail!("guarded registry is missing phone bindings");
            }
            if missing_bindings {
                let Some(bootstrap) = config.bootstrap_mac.as_ref().filter(|bootstrap| {
                    macs.iter().all(|mac| mac.mac_id == bootstrap.mac_id) && revoked_mac_ids.is_empty()
                }) else {
                    bail!("ambiguous phone binding in multi-Mac registry");
                };
                for id in devices.keys() {
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        phone_macs.entry(id.clone())
                    {
                        entry.insert(bootstrap.mac_id.clone());
                        migrated_registry = true;
                    }
                }
            }
            let revoked_ids: HashSet<_> = revoked_ids.into_iter().collect();
            if devices.keys().any(|id| revoked_ids.contains(id)) {
                bail!("device registry contains active and revoked duplicate ID");
            }
            if push.keys().any(|id| !devices.contains_key(id)) {
                bail!("push registration references an inactive device");
            }
            push_sessions.retain(|id, _| push.contains_key(id));
            let mac_count = macs.len();
            let macs: HashMap<_, _> = macs.into_iter().map(|m| (m.mac_id.clone(), m)).collect();
            if macs.len() != mac_count {
                bail!("duplicate stored Mac ID");
            }
            let revoked_mac_ids: HashSet<_> = revoked_mac_ids.into_iter().collect();
            if macs
                .keys()
                .any(|id| revoked_mac_ids.contains(id) || devices.contains_key(id))
                || revoked_mac_ids.iter().any(|id| devices.contains_key(id))
                || revoked_ids.iter().any(|id| macs.contains_key(id))
            {
                bail!("registry contains duplicate or revoked device ID");
            }
            for mac in macs.values() {
                if !valid_device_id(&mac.mac_id) || mac.owner_sub.is_empty() {
                    bail!("invalid stored Mac identity");
                }
                verifying_key(&mac.signing_key)?;
                if !mac.agreement_key.is_empty() {
                    verifying_key(&mac.agreement_key)?;
                }
            }
            if iroh_nodes
                .keys()
                .any(|id| !devices.contains_key(id) && !macs.contains_key(id))
            {
                bail!("iroh node binding references inactive device");
            }
            let distinct: HashSet<_> = iroh_nodes.values().collect();
            if distinct.len() != iroh_nodes.len()
                || iroh_nodes.values().any(|node| iroh_node_key(node).is_none())
            {
                bail!("invalid or duplicate iroh node binding");
            }
            DeviceRegistry {
                devices,
                retired_devices,
                retired_macs,
                phone_macs,
                revoked_ids,
                push,
                push_sessions,
                push_ended: push_ended.into_iter().collect(),
                macs,
                revoked_mac_ids,
                proven_iroh_nodes: proven_iroh_nodes
                    .into_iter()
                    .filter(|id| iroh_nodes.contains_key(id))
                    .collect(),
                iroh_nodes,
                closed_owners: closed_owners.into_iter().collect(),
                removals_seq,
                account_removals,
                generation,
                held_behind,
            }
        } else {
            DeviceRegistry::default()
        };
        // The bootstrap Mac is imported without replacing any durable entry.
        // A revoked bootstrap ID stays revoked across restarts.
        if let Some(bootstrap) = &config.bootstrap_mac
            && !devices.revoked_mac_ids.contains(&bootstrap.mac_id)
        {
            match devices.macs.get(&bootstrap.mac_id) {
                Some(existing)
                    if existing.owner_sub != bootstrap.owner_sub
                        || existing.signing_key != bootstrap.mac_signing_key =>
                {
                    bail!("bootstrap Mac conflicts with durable registry");
                }
                Some(_) => {}
                None => {
                    if devices.devices.contains_key(&bootstrap.mac_id)
                        || devices.revoked_ids.contains(&bootstrap.mac_id)
                    {
                        bail!("bootstrap Mac ID conflicts with phone registry");
                    }
                    devices.macs.insert(
                        bootstrap.mac_id.clone(),
                        MacDevice {
                            mac_id: bootstrap.mac_id.clone(),
                            owner_sub: bootstrap.owner_sub.clone(),
                            signing_key: bootstrap.mac_signing_key.clone(),
                            agreement_key: String::new(),
                        },
                    );
                    migrated_registry = true;
                }
            }
        }
        for (phone_id, mac_id) in &devices.phone_macs {
            let phone = devices
                .devices
                .get(phone_id)
                .context("missing bound phone")?;
            if let Some(mac) = devices.macs.get(mac_id) {
                if phone.owner_sub != mac.owner_sub {
                    bail!("phone binding crosses owners");
                }
            } else if !devices.revoked_mac_ids.contains(mac_id) {
                bail!("phone binding references unknown Mac");
            }
        }
        migrated_registry |= forget_orphan_iroh_nodes(&mut devices);
        if migrated_registry {
            if !guarded || outdated_guard {
                write_atomic(&guard_path, REGISTRY_GUARD)?;
            }
            persist_registry_at(&config.device_registry_path, &devices)?;
        }
        let verifier = HttpChallengeVerifier::new(CLOCK_SKEW_MS, NONCES_PER_ACCOUNT)
            .map_err(|_| anyhow::anyhow!("could not initialize device challenge verifier"))?;
        let held = AtomicBool::new(devices.held_behind.is_some());
        let unwitnessed = Mutex::new(Some(devices.generation));
        Ok(Self {
            held,
            unwitnessed,
            _lock: None,
            config,
            jwt,
            devices: Mutex::new(devices),
            registry_poisoned: AtomicBool::new(false),
            removals_pending: AtomicBool::new(false),
            server_epoch: verifier.server_epoch(),
            verifier: Mutex::new(verifier),
            #[cfg(test)]
            verification_time: Mutex::new(None),
            #[cfg(test)]
            registry_writes: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    #[cfg(test)]
    pub(crate) fn test(config: Config, jwks_json: &[u8]) -> Result<Self> {
        let jwt = crate::jwt::Verifier::from_jwks_json(
            config.issuer.clone(),
            config.audience.clone(),
            config.jwks_url.clone(),
            jwks_json,
        )?;
        Self::from_verifier(config, jwt)
    }

    pub fn enroll(&self, mac: &Identity, device: PhoneDevice) -> Result<()> {
        self.ensure_registry_ready()?;
        if device.owner_sub != mac.owner_sub || !valid_device_id(&device.device_id) {
            bail!(EnrollmentError::InvalidRegistration);
        }
        verifying_key(&device.signing_key).map_err(|_| EnrollmentError::InvalidRegistration)?;
        let mut registry = off_worker::lock(&self.devices);
        if registry.revoked_ids.contains(&device.device_id)
            || registry.macs.contains_key(&device.device_id)
            || registry.revoked_mac_ids.contains(&device.device_id)
        {
            bail!(EnrollmentError::Conflict);
        }
        if let Some(existing) = registry.devices.get(&device.device_id) {
            if existing.owner_sub != device.owner_sub
                || existing.signing_key != device.signing_key
                || registry.phone_macs.get(&device.device_id) != Some(&mac.device_id)
            {
                bail!(EnrollmentError::Conflict);
            }
            return Ok(());
        }
        let live = live_devices(&registry, &mac.owner_sub);
        if live >= MAX_ACCOUNT_DEVICES || live + retired(&registry.retired_devices, &mac.owner_sub) >= MAX_ACCOUNT_DEVICE_IDS {
            bail!(EnrollmentError::Limit);
        }
        let new_id = device.device_id.clone();
        registry.devices.insert(new_id.clone(), device);
        registry
            .phone_macs
            .insert(new_id.clone(), mac.device_id.clone());
        if let Err(e) = self.persist_registry(&mut registry) {
            // Enrollment must not become usable unless registry durability succeeds.
            registry.devices.remove(&new_id);
            registry.phone_macs.remove(&new_id);
            return Err(e);
        }
        Ok(())
    }

    /// A Mac-signed revocation removes the public key durably.
    pub fn revoke(&self, mac: &Identity, device_id: &str) -> Result<()> {
        self.ensure_registry_ready()?;
        if !valid_device_id(device_id) {
            bail!("invalid device ID");
        }
        let mut registry = off_worker::lock(&self.devices);
        if registry.macs.contains_key(device_id) || registry.revoked_mac_ids.contains(device_id) {
            bail!("not a phone device");
        }
        if let Some(device) = registry.devices.get(device_id) {
            if device.owner_sub != mac.owner_sub {
                bail!("device belongs to another owner");
            }
            if registry.phone_macs.get(device_id) != Some(&mac.device_id) {
                bail!("device is paired to another Mac");
            }
        } else if !registry.revoked_ids.contains(device_id) && !valid_client_id(device_id) {
            bail!("unknown phone device");
        }
        if registry.revoked_ids.contains(device_id) {
            return Ok(());
        }
        let held = retired(&registry.retired_devices, &mac.owner_sub);
        if !registry.devices.contains_key(device_id)
            && live_devices(&registry, &mac.owner_sub) + held >= MAX_ACCOUNT_DEVICE_IDS
        {
            bail!(EnrollmentError::Limit);
        }
        registry.retired_devices.insert(mac.owner_sub.clone(), held as u32 + 1);
        let previous = registry.devices.remove(device_id);
        let previous_mac = registry.phone_macs.remove(device_id);
        let previous_push = registry.push.remove(device_id);
        let previous_iroh = registry.iroh_nodes.remove(device_id);
        registry.revoked_ids.insert(device_id.to_owned());
        let newly_ended = registry.push_ended.insert(device_id.to_owned());
        if let Err(e) = self.persist_registry(&mut registry) {
            registry.revoked_ids.remove(device_id);
            registry.retired_devices.insert(mac.owner_sub.clone(), held as u32);
            if newly_ended {
                registry.push_ended.remove(device_id);
            }
            if let Some(previous) = previous {
                registry.devices.insert(device_id.to_owned(), previous);
            }
            if let Some(previous) = previous_mac {
                registry.phone_macs.insert(device_id.to_owned(), previous);
            }
            if let Some(previous) = previous_push {
                registry.push.insert(device_id.to_owned(), previous);
            }
            if let Some(previous) = previous_iroh {
                registry.iroh_nodes.insert(device_id.to_owned(), previous);
            }
            return Err(e);
        }
        Ok(())
    }

    /// Store token and binding atomically with device state; an old binding cannot remain after revoke.
    /// A token belongs to one app install, which holds one pairing per Mac: re-pairing with the
    /// same Mac supersedes the older pairing's registration, whose keys the phone no longer has.
    pub fn register_push(
        &self,
        device_id: &str,
        registration: PushRegistration,
        session: Option<PushSession>,
    ) -> Result<()> {
        self.ensure_registry_ready()?;
        crate::push::validate_registration(&registration)?;
        let mut registry = off_worker::lock(&self.devices);
        let Some(owner) = registry.devices.get(device_id).map(|d| d.owner_sub.clone()) else {
            bail!("unknown or revoked device");
        };
        if registry.revoked_ids.contains(device_id) {
            bail!("unknown or revoked device");
        }
        let mac = registry.phone_macs.get(device_id).cloned();
        let superseded: Vec<String> = registry
            .push
            .iter()
            .filter(|(id, old)| {
                id.as_str() != device_id
                    && old.token == registration.token
                    && registry.phone_macs.get(id.as_str()) == mac.as_ref()
                    && registry.devices.get(id.as_str()).map(|d| &d.owner_sub) == Some(&owner)
            })
            .map(|(id, _)| id.clone())
            .collect();
        if superseded.is_empty()
            && !registry.push_ended.contains(device_id)
            && registry.push.get(device_id) == Some(&registration)
            && registry.push_sessions.get(device_id) == session.as_ref()
        {
            return Ok(());
        }
        let removed: Vec<(String, PushRegistration)> = superseded
            .into_iter()
            .filter_map(|id| registry.push.remove(&id).map(|old| (id, old)))
            .collect();
        let old = registry.push.insert(device_id.to_owned(), registration);
        let was_ended = registry.push_ended.remove(device_id);
        let old_session = match session {
            Some(session) => registry.push_sessions.insert(device_id.to_owned(), session),
            None => registry.push_sessions.remove(device_id),
        };
        if let Err(e) = self.persist_registry(&mut registry) {
            if let Some(old) = old {
                registry.push.insert(device_id.to_owned(), old);
            } else {
                registry.push.remove(device_id);
            }
            match old_session {
                Some(old) => registry.push_sessions.insert(device_id.to_owned(), old),
                None => registry.push_sessions.remove(device_id),
            };
            if was_ended {
                registry.push_ended.insert(device_id.to_owned());
            }
            registry.push.extend(removed);
            return Err(e);
        }
        Ok(())
    }

    /// The binding travels in every push, so the phone can stop them even after it lost its
    /// session, its keys and its pairing. Knowing it only ever stops pushes to that phone.
    pub fn unregister_push(&self, push_binding: &str) -> Result<()> {
        use subtle::ConstantTimeEq;
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        let Some(device_id) = registry
            .push
            .iter()
            .find(|(_, registration)| {
                bool::from(registration.push_binding.as_bytes().ct_eq(push_binding.as_bytes()))
            })
            .map(|(id, _)| id.clone())
        else {
            return Ok(());
        };
        let before = registry.clone();
        registry.push.remove(&device_id);
        registry.push_ended.insert(device_id);
        if let Err(e) = self.persist_registry(&mut registry) {
            *registry = before;
            return Err(e);
        }
        Ok(())
    }

    /// The relay ended this phone's registration on purpose, as opposed to never having had
    /// one: the Mac may forget its binding.
    pub fn push_ended(&self, device_id: &str) -> bool {
        self.ensure_registry_ready().is_ok()
            && off_worker::lock(&self.devices).push_ended.contains(device_id)
    }

    /// Every push registration made with an offline session, grouped by account and client so
    /// one identity-provider lookup answers for all of that account's phones.
    pub fn push_sessions(&self) -> HashMap<(String, String), Vec<(String, String)>> {
        let mut grouped: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
        if self.ensure_registry_ready().is_err() {
            return grouped;
        }
        let registry = off_worker::lock(&self.devices);
        for (device_id, session) in &registry.push_sessions {
            let Some(device) = registry.devices.get(device_id) else {
                continue;
            };
            if !registry.push.contains_key(device_id) {
                continue;
            }
            grouped
                .entry((device.owner_sub.clone(), session.client_id.clone()))
                .or_default()
                .push((device_id.clone(), session.sid.clone()));
        }
        grouped
    }

    /// The offline session that registered this push has ended. A registration made since by
    /// another session stays.
    pub fn forget_ended_session_push(&self, device_id: &str, sid: &str) -> Result<()> {
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        if registry
            .push_sessions
            .get(device_id)
            .is_none_or(|session| session.sid != sid)
        {
            return Ok(());
        }
        let before = registry.clone();
        registry.push.remove(device_id);
        registry.push_sessions.remove(device_id);
        registry.push_ended.insert(device_id.to_owned());
        if let Err(e) = self.persist_registry(&mut registry) {
            *registry = before;
            return Err(e);
        }
        Ok(())
    }

    /// The offline session of a bearer `authenticate_phone` already verified. Online sessions
    /// are not recorded: the phone only signs in with `offline_access`.
    pub fn bearer_push_session(headers: &HeaderMap) -> Option<PushSession> {
        let token = headers
            .get(axum::http::header::AUTHORIZATION)?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")?;
        let payload = token.split('.').nth(1)?;
        let claims: SessionClaims =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        let offline = claims
            .scope
            .as_deref()
            .is_some_and(|scope| scope.split(' ').any(|s| s == "offline_access"));
        match (claims.sid, claims.azp) {
            (Some(sid), Some(client_id))
                if offline && valid_session_part(&sid) && valid_session_part(&client_id) =>
            {
                Some(PushSession { sid, client_id })
            }
            _ => None,
        }
    }

    /// APNs said this token will never be delivered to again; keep the slot empty until the
    /// phone registers a token. A registration that replaced it meanwhile stays.
    pub fn forget_dead_push(&self, device_id: &str, token: &str) -> Result<()> {
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        if registry.push.get(device_id).is_none_or(|current| current.token != token) {
            return Ok(());
        }
        let before = registry.clone();
        registry.push.remove(device_id);
        registry.push_ended.insert(device_id.to_owned());
        if let Err(e) = self.persist_registry(&mut registry) {
            *registry = before;
            return Err(e);
        }
        Ok(())
    }

    pub fn push_registration(&self, device_id: &str) -> Option<PushRegistration> {
        if self.ensure_registry_ready().is_err() {
            return None;
        }
        off_worker::lock(&self.devices).push.get(device_id).cloned()
    }

    /// Validate the access token and the proof signed by the key being registered.
    pub async fn authorize_mac_enrollment(
        &self,
        headers: &HeaderMap,
        method: &Method,
        uri: &Uri,
        body: &[u8],
        now_ms: u64,
        request: MacRegistration,
    ) -> Result<MacDevice> {
        self.ensure_registry_ready()?;
        if !valid_device_id(&request.mac_id) || request.agreement_key.is_empty() {
            bail!("invalid Mac registration");
        }
        canonical_public_key(&request.signing_key)?;
        canonical_public_key(&request.agreement_key)?;
        let token = header(headers, "authorization")?
            .strip_prefix("Bearer ")
            .context("expected Bearer token")?;
        let owner_sub = self.verify_jwt(token, now_ms).await?;
        self.verify_device(
            headers,
            method,
            uri,
            body,
            now_ms,
            &request.mac_id,
            &account_share(&owner_sub),
            &request.signing_key,
        )?;
        self.require_active_owner(&owner_sub)?;
        Ok(MacDevice {
            mac_id: request.mac_id,
            owner_sub,
            signing_key: request.signing_key,
            agreement_key: request.agreement_key,
        })
    }

    /// Register only a new ID or complete the pilot record under its existing signing key.
    pub fn enroll_mac(&self, mac: MacDevice) -> Result<bool> {
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        if registry.closed_owners.contains(&mac.owner_sub) {
            bail!(AccountGateError::Denied);
        }
        if registry.revoked_mac_ids.contains(&mac.mac_id)
            || registry.revoked_ids.contains(&mac.mac_id)
            || registry.devices.contains_key(&mac.mac_id)
        {
            bail!(EnrollmentError::Conflict);
        }
        if let Some(existing) = registry.macs.get(&mac.mac_id).cloned() {
            if existing == mac {
                return Ok(false);
            }
            // The pinned pilot record predates agreement-key storage. Its actual
            // signing key must prove possession before this one-time completion.
            if existing.owner_sub == mac.owner_sub
                && existing.signing_key == mac.signing_key
                && existing.agreement_key.is_empty()
            {
                registry.macs.insert(mac.mac_id.clone(), mac.clone());
                if let Err(err) = self.persist_registry(&mut registry) {
                    registry.macs.insert(mac.mac_id.clone(), existing);
                    return Err(err);
                }
                return Ok(true);
            }
            bail!(EnrollmentError::Conflict);
        }
        let live = registry.macs.values().filter(|held| held.owner_sub == mac.owner_sub).count();
        if live >= MAX_ACCOUNT_MACS || live + retired(&registry.retired_macs, &mac.owner_sub) >= MAX_ACCOUNT_MAC_IDS {
            bail!(EnrollmentError::Limit);
        }
        registry.macs.insert(mac.mac_id.clone(), mac.clone());
        if let Err(err) = self.persist_registry(&mut registry) {
            registry.macs.remove(&mac.mac_id);
            return Err(err);
        }
        Ok(true)
    }

    /// Product-account cleanup; caller holds device_gate exclusively.
    /// This removes cloud authorization, never local Mac trust or private keys.
    /// Deliberately metadata-only: no public keys or push tokens leave this API.
    pub fn account_device_metadata(&self, owner: &str) -> Result<Vec<(String, Vec<String>)>> {
        self.ensure_registry_ready()?;
        let registry = off_worker::lock(&self.devices);
        Ok(clients_by_mac(
            registry.macs.values().filter(|mac| mac.owner_sub == owner).map(|mac| mac.mac_id.as_str()),
            registry.devices.values().filter(|device| device.owner_sub == owner).map(|device| device.device_id.as_str()),
            &registry.phone_macs,
        ))
    }
    /// The account source's removals numbered after the last one held, in order. Numbers already
    /// held are skipped, so a batch sent again changes nothing; a batch that skips a number is
    /// refused whole, and one that ends below the held number means the source's numbering went
    /// back. A removal that would touch another account's device is skipped and logged; the rest
    /// apply. The registry is written once, with the new number, before this returns. Caller holds
    /// `device_gate` exclusively.
    pub fn apply_removals(&self, batch: &[(u64, Removal)]) -> Result<RemovalsApplied> {
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        let held = registry.removals_seq;
        let Some(last) = batch.iter().map(|(seq, _)| *seq).max() else {
            return Ok(RemovalsApplied::Through(held));
        };
        if last < held {
            return Ok(RemovalsApplied::Behind(held));
        }
        let pending: Vec<_> = batch.iter().filter(|(seq, _)| *seq > held).collect();
        if pending.iter().enumerate().any(|(i, (seq, _))| *seq != held + 1 + i as u64) {
            return Ok(RemovalsApplied::Gap(held));
        }
        if pending.is_empty() {
            return Ok(RemovalsApplied::Through(held));
        }
        let before = registry.clone();
        for (seq, removal) in &pending {
            if apply_removal(&mut registry, removal) == Applied::Refused {
                eprintln!("alondra-relay: removal {seq} names a device another account holds; skipped");
            }
        }
        registry.removals_seq = last;
        if let Err(error) = self.persist_registry(&mut registry) {
            *registry = before;
            return Err(error);
        }
        Ok(RemovalsApplied::Through(last))
    }

    /// The account source's complete list of removals, current through `seq`, which becomes the
    /// held number even below the one held. Applying one already held changes nothing; nothing
    /// the source no longer lists is ever restored; a removal that would touch another account's
    /// device is skipped and logged. Hands back the removals that changed the registry, which is
    /// written only when something changed. Caller holds `device_gate` exclusively.
    pub fn reconcile_removals(&self, seq: u64, removals: &[Removal]) -> Result<Vec<Removal>> {
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        let before = registry.clone();
        let mut changed = Vec::new();
        for removal in removals {
            match apply_removal(&mut registry, removal) {
                Applied::Changed => changed.push(removal.clone()),
                Applied::Unchanged => {}
                Applied::Refused => eprintln!(
                    "alondra-relay: the account source lists a removal of a device another account holds; skipped"
                ),
            }
        }
        if seq < registry.removals_seq {
            eprintln!(
                "alondra-relay: the account source's removals went back from {} to {seq}; following it",
                registry.removals_seq
            );
        }
        if !changed.is_empty() || registry.removals_seq != seq {
            registry.removals_seq = seq;
            if let Err(error) = self.persist_registry(&mut registry) {
                *registry = before;
                return Err(error);
            }
        }
        drop(registry);
        self.removals_pending.store(false, Ordering::Release);
        Ok(changed)
    }

    #[cfg(test)]
    pub fn removals_seq(&self) -> u64 {
        off_worker::lock(&self.devices).removals_seq
    }

    /// Until the account source's list is first reconciled, routes that check the account
    /// answer that it cannot be checked.
    pub fn await_removal_source(&self) {
        self.removals_pending.store(true, Ordering::Release);
    }

    /// Whether no account can be checked: the source's list is not read yet, or this registry
    /// went back and is not accepted.
    pub fn accounts_unverifiable(&self) -> bool {
        self.removals_pending.load(Ordering::Acquire) || self.held.load(Ordering::Acquire)
    }

    /// The generation to tell the account source, once its own has been compared with the one
    /// on disk.
    pub fn reported_generation(&self) -> Option<u64> {
        let registry = self.devices.lock().unwrap();
        self.unwitnessed.lock().unwrap().is_none().then_some(registry.generation)
    }

    /// The highest generation the account source has seen. A higher one than this registry's
    /// means it was restored or rolled back, and may let in what had been removed. Caller holds
    /// `device_gate` exclusively.
    pub fn witness_generation(&self, seen: Option<u64>) -> Result<()> {
        self.ensure_registry_ready()?;
        let mut registry = self.devices.lock().unwrap();
        let mut unwitnessed = self.unwitnessed.lock().unwrap();
        let held = unwitnessed.unwrap_or(registry.generation);
        if let Some(seen) = seen.filter(|seen| *seen > held)
            && registry.held_behind.is_none_or(|behind| behind < seen)
        {
            eprintln!(
                "alondra-relay: the device registry is at generation {held}, the account source saw {seen}; no account is let in until the registry is accepted"
            );
            self.held.store(true, Ordering::Release);
            registry.held_behind = Some(seen);
            self.persist_registry(&mut registry)?;
        }
        *unwitnessed = None;
        Ok(())
    }

    /// The registry's generation, and the later one it is held behind, if any.
    pub fn registry_generation(&self) -> (u64, Option<u64>) {
        let registry = self.devices.lock().unwrap();
        (registry.generation, registry.held_behind)
    }

    /// The operator takes the registry as it is, and lets accounts in again. Caller holds
    /// `device_gate` exclusively.
    pub fn accept_registry(&self) -> Result<()> {
        self.ensure_registry_ready()?;
        let mut registry = self.devices.lock().unwrap();
        let Some(seen) = registry.held_behind else {
            return Ok(());
        };
        let before = registry.clone();
        registry.generation = registry.generation.max(seen);
        registry.held_behind = None;
        if let Err(error) = self.persist_registry(&mut registry) {
            *registry = before;
            return Err(error);
        }
        self.held.store(false, Ordering::Release);
        Ok(())
    }

    pub fn revoke_mac(&self, who: &Identity) -> Result<()> {
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        let existing = registry
            .macs
            .remove(&who.device_id)
            .context("unknown Mac")?;
        if existing.owner_sub != who.owner_sub {
            registry.macs.insert(who.device_id.clone(), existing);
            bail!("Mac owner mismatch");
        }
        let before = registry.clone();
        registry.revoked_mac_ids.insert(who.device_id.clone());
        *registry.retired_macs.entry(who.owner_sub.clone()).or_default() += 1;
        let phones: Vec<String> = registry
            .phone_macs
            .iter()
            .filter(|(_, mac)| **mac == who.device_id)
            .map(|(phone, _)| phone.clone())
            .collect();
        for phone in phones {
            if registry.push.remove(&phone).is_some() {
                registry.push_ended.insert(phone);
            }
        }
        forget_orphan_iroh_nodes(&mut registry);
        if let Err(err) = self.persist_registry(&mut registry) {
            *registry = before;
            registry.macs.insert(who.device_id.clone(), existing);
            return Err(err);
        }
        Ok(())
    }

    /// Calling again with another endpoint replaces the old one, which loses relay access.
    pub fn bind_iroh_node(&self, who: &Identity, binding: IrohNodeBinding) -> Result<()> {
        self.ensure_registry_ready()?;
        verify_iroh_node_proof(&binding.iroh_node_id, &binding.proof, &who.device_id)?;
        let mut registry = off_worker::lock(&self.devices);
        if !registry.devices.contains_key(&who.device_id)
            && !registry.macs.contains_key(&who.device_id)
        {
            bail!("unknown device");
        }
        self.store_iroh_node(&mut registry, &who.device_id, binding.iroh_node_id, true)
    }

    /// A proven binding takes the endpoint from a device that holds it only on a Mac's word;
    /// nothing takes a proven binding, and a binding on a Mac's word takes nothing.
    fn store_iroh_node(&self, registry: &mut DeviceRegistry, device_id: &str, node: String, proven: bool) -> Result<()> {
        let holder = registry
            .iroh_nodes
            .iter()
            .find(|(id, bound)| **bound == node && id.as_str() != device_id)
            .map(|(id, _)| id.clone());
        if let Some(holder) = &holder
            && (!proven || iroh_node_proven(registry, holder))
        {
            bail!(EnrollmentError::Conflict);
        }
        let before = registry.clone();
        if let Some(holder) = holder {
            registry.iroh_nodes.remove(&holder);
            registry.proven_iroh_nodes.remove(&holder);
        }
        registry.iroh_nodes.insert(device_id.to_owned(), node);
        if proven {
            registry.proven_iroh_nodes.insert(device_id.to_owned());
        } else {
            registry.proven_iroh_nodes.remove(device_id);
        }
        if let Err(err) = self.persist_registry(registry) {
            *registry = before;
            return Err(err);
        }
        Ok(())
    }

    /// A Mac binds the iroh endpoint of one of its own devices, one that has no account to bind
    /// it with (a terminal paired directly). `hello_signature` is the device's own iroh hello to
    /// this Mac from that endpoint, so the device itself vouches for it. With the endpoint key's
    /// `proof` the binding is proven, as one the device made itself. Revoking the device, or the
    /// Mac, ends the binding as for any other device.
    pub fn bind_device_iroh_node(&self, mac: &Identity, device_id: &str, binding: DeviceIrohNodeBinding) -> Result<()> {
        self.ensure_registry_ready()?;
        let node = iroh_node_key(&binding.iroh_node_id).ok_or(EnrollmentError::InvalidRegistration)?;
        if let Some(proof) = &binding.proof {
            verify_iroh_node_proof(&binding.iroh_node_id, proof, device_id)?;
        }
        let mut registry = off_worker::lock(&self.devices);
        let device = registry
            .devices
            .get(device_id)
            .filter(|device| device.owner_sub == mac.owner_sub)
            .filter(|_| registry.phone_macs.get(device_id) == Some(&mac.device_id))
            .context("unknown device")?;
        let mac_node = registry
            .iroh_nodes
            .get(&mac.device_id)
            .and_then(|node| iroh_node_key(node))
            .ok_or(EnrollmentError::InvalidRegistration)?;
        alondra_e2e::verify_iroh_hello(
            &verifying_key(&device.signing_key)?,
            &binding.hello_signature,
            &mac.device_id,
            device_id,
            &node,
            &mac_node,
        )
        .map_err(|_| EnrollmentError::InvalidRegistration)?;
        let proven = binding.proof.is_some();
        self.store_iroh_node(&mut registry, device_id, binding.iroh_node_id, proven)
    }

    pub fn unbind_iroh_node(&self, who: &Identity) -> Result<()> {
        self.ensure_registry_ready()?;
        let mut registry = off_worker::lock(&self.devices);
        let Some(previous) = registry.iroh_nodes.remove(&who.device_id) else {
            return Ok(());
        };
        if let Err(err) = self.persist_registry(&mut registry) {
            registry.iroh_nodes.insert(who.device_id.clone(), previous);
            return Err(err);
        }
        Ok(())
    }

    /// Only an endpoint bound to an enrolled Mac, or to a phone whose Mac is still enrolled,
    /// has a holder. The caller still checks the account gate for that route.
    pub fn iroh_node_holder(&self, iroh_node_id: &str) -> Result<Option<IrohNodeHolder>> {
        self.ensure_registry_ready()?;
        let registry = off_worker::lock(&self.devices);
        let Some(id) = registry
            .iroh_nodes
            .iter()
            .find(|(_, node)| node.as_str() == iroh_node_id)
            .map(|(id, _)| id)
        else {
            return Ok(None);
        };
        if let Some(mac) = registry.macs.get(id) {
            return Ok(Some(IrohNodeHolder {
                owner_sub: mac.owner_sub.clone(),
                mac_id: mac.mac_id.clone(),
                client_id: None,
            }));
        }
        let (Some(phone), Some(mac_id)) = (registry.devices.get(id), registry.phone_macs.get(id))
        else {
            return Ok(None);
        };
        match registry.macs.get(mac_id) {
            Some(mac) if mac.owner_sub == phone.owner_sub => Ok(Some(IrohNodeHolder {
                owner_sub: phone.owner_sub.clone(),
                mac_id: mac_id.clone(),
                client_id: Some(id.clone()),
            })),
            _ => Ok(None),
        }
    }

    pub fn is_mac(&self, device_id: &str) -> bool {
        off_worker::lock(&self.devices).macs.contains_key(device_id)
    }

    /// Account metadata only: knowing a Mac ID grants no device or content access.
    pub async fn account_owner(&self, headers: &HeaderMap, now_ms: u64) -> Result<String> {
        let token = header(headers, "authorization")?
            .strip_prefix("Bearer ").context("expected Bearer token")?;
        self.verify_jwt(token, now_ms).await
    }

    /// Each enrolled Mac of the owner with the iroh endpoint it bound, if it bound one.
    pub fn macs_for_owner(&self, owner_sub: &str) -> Result<Vec<(String, Option<String>)>> {
        self.ensure_registry_ready()?;
        let registry = off_worker::lock(&self.devices);
        let mut macs: Vec<_> = registry.macs.values()
            .filter(|mac| mac.owner_sub == owner_sub && !registry.revoked_mac_ids.contains(&mac.mac_id))
            .map(|mac| (mac.mac_id.clone(), registry.iroh_nodes.get(&mac.mac_id).cloned())).collect();
        macs.sort();
        Ok(macs)
    }

    pub fn mac_for_owner(&self, mac_id: &str, owner_sub: &str) -> Result<VerifyingKey> {
        self.ensure_registry_ready()?;
        let registry = off_worker::lock(&self.devices);
        let mac = registry.macs.get(mac_id).context("unknown Mac")?;
        if mac.owner_sub != owner_sub {
            bail!("Mac belongs to another owner");
        }
        verifying_key(&mac.signing_key)
    }

    pub fn phone_for_mac(&self, phone_id: &str, mac: &Identity) -> Result<()> {
        self.ensure_registry_ready()?;
        let registry = off_worker::lock(&self.devices);
        let phone = registry.devices.get(phone_id).context("unknown phone")?;
        if phone.owner_sub != mac.owner_sub
            || registry.phone_macs.get(phone_id) != Some(&mac.device_id)
        {
            bail!("phone belongs to another owner");
        }
        Ok(())
    }

    /// Whether the phone pairing still reaches this Mac: neither revoked, nor re-paired elsewhere.
    pub fn pairing_is_live(&self, device_id: &str, mac_id: &str) -> bool {
        let registry = off_worker::lock(&self.devices);
        registry.phone_macs.get(device_id).is_some_and(|mac| mac == mac_id)
            && registry.devices.contains_key(device_id)
            && registry.macs.contains_key(mac_id)
    }

    pub fn paired_mac_for_phone(&self, phone_id: &str, owner_sub: &str) -> Result<String> {
        self.ensure_registry_ready()?;
        let registry = off_worker::lock(&self.devices);
        let phone = registry.devices.get(phone_id).context("unknown phone")?;
        if phone.owner_sub != owner_sub {
            bail!("phone owner mismatch");
        }
        registry
            .phone_macs
            .get(phone_id)
            .cloned()
            .context("phone has no paired Mac")
    }

    fn persist_registry(&self, registry: &mut DeviceRegistry) -> Result<()> {
        #[cfg(test)]
        self.registry_writes.fetch_add(1, Ordering::Relaxed);
        registry.generation += 1;
        let result = off_worker::run(|| persist_registry_at(&self.config.device_registry_path, registry));
        if let Err(failure) = &result {
            registry.generation -= 1;
            // The file on disk may already hold what the caller is about to undo in memory:
            // only a fresh process knows which one stands.
            if matches!(failure, WriteError::Unsynced(_)) {
                self.registry_poisoned.store(true, Ordering::Release);
            }
        }
        Ok(result?)
    }

    fn ensure_registry_ready(&self) -> Result<()> {
        if self.registry_poisoned.load(Ordering::Acquire) {
            bail!(RegistryUnavailable);
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn is_mac_registered(&self, mac_id: &str) -> bool {
        off_worker::lock(&self.devices).macs.contains_key(mac_id)
    }

    /// What the account removed from the Mac that signs this request. A Mac the account removed
    /// still signs with the key it had, so that it learns it and unpairs its clients.
    pub fn mac_removals(
        &self,
        headers: &HeaderMap,
        method: &Method,
        uri: &Uri,
        now_ms: u64,
    ) -> Result<MacRemovals> {
        self.ensure_registry_ready()?;
        if self.accounts_unverifiable() {
            bail!(AccountGateError::Unavailable);
        }
        let rejected = |reason| anyhow::Error::new(DeviceRejection::new(reason, headers, method, uri, None, None, None));
        let id = header(headers, "x-device-id").map_err(|_| rejected(Rejection::MalformedHeaders))?;
        let (key, share, removals) = {
            let registry = off_worker::lock(&self.devices);
            let removals = registry.account_removals.get(id).cloned().unwrap_or_default();
            let live = registry.macs.get(id);
            let key = live.map(|mac| mac.signing_key.clone()).or_else(|| removals.signing_key.clone());
            let share = live.map_or_else(|| REMOVED_MACS_SHARE.to_owned(), |mac| account_share(&mac.owner_sub));
            (key.ok_or_else(|| rejected(Rejection::UnknownDevice))?, share, removals)
        };
        self.verify_device(headers, method, uri, &[], now_ms, id, &share, &key)?;
        Ok(removals)
    }

    pub async fn authenticate_mac(
        &self,
        headers: &HeaderMap,
        method: &Method,
        uri: &Uri,
        body: &[u8],
        now_ms: u64,
    ) -> Result<Identity> {
        self.ensure_registry_ready()?;
        let rejected = |reason| anyhow::Error::new(DeviceRejection::new(reason, headers, method, uri, None, None, None));
        let id = header(headers, "x-device-id").map_err(|_| rejected(Rejection::MalformedHeaders))?;
        let mac = self
            .devices
            .lock()
            .unwrap()
            .macs
            .get(id)
            .cloned()
            .ok_or_else(|| rejected(Rejection::UnknownDevice))?;
        self.verify_device(
            headers,
            method,
            uri,
            body,
            now_ms,
            &mac.mac_id,
            &account_share(&mac.owner_sub),
            &mac.signing_key,
        )?;
        self.require_active_owner(&mac.owner_sub)?;
        Ok(Identity {
            device_id: mac.mac_id,
            owner_sub: mac.owner_sub,
        })
    }

    /// Whether an identity authenticated earlier is still enrolled to the same open account.
    pub fn require_current(&self, who: &Identity) -> Result<()> {
        self.ensure_registry_ready()?;
        let owner = {
            let registry = self.devices.lock().unwrap();
            registry.macs.get(&who.device_id).map(|mac| mac.owner_sub.clone()).or_else(|| {
                registry.devices.get(&who.device_id).map(|device| device.owner_sub.clone())
            })
        };
        if owner.as_deref() != Some(who.owner_sub.as_str()) {
            bail!("device is no longer enrolled");
        }
        self.require_active_owner(&who.owner_sub)
    }

    pub fn mac_key(&self, mac_id: &str) -> Result<VerifyingKey> {
        self.ensure_registry_ready()?;
        let mac = self
            .devices
            .lock()
            .unwrap()
            .macs
            .get(mac_id)
            .cloned()
            .context("unknown Mac")?;
        verifying_key(&mac.signing_key)
    }


    pub fn mac_public_identity(&self, mac_id: &str) -> Result<MacDevice> {
        self.ensure_registry_ready()?;
        off_worker::lock(&self.devices).macs.get(mac_id).cloned().context("unknown Mac")
    }

    pub fn server_epoch(&self) -> [u8; 16] {
        self.server_epoch
    }

    pub fn jwks_ready(&self) -> bool {
        !self.registry_poisoned.load(Ordering::Acquire) && self.jwt.ready()
    }

    pub async fn refresh_jwks(&self) -> Result<()> {
        self.jwt.refresh().await
    }

    #[cfg(test)]
    pub fn is_phone_registered(&self, device_id: &str) -> bool {
        off_worker::lock(&self.devices).devices.contains_key(device_id)
    }

    pub async fn authenticate_phone(
        &self,
        headers: &HeaderMap,
        method: &Method,
        uri: &Uri,
        body: &[u8],
        now_ms: u64,
    ) -> Result<Identity> {
        self.ensure_registry_ready()?;
        let token = headers
            .get(axum::http::header::AUTHORIZATION)
            .context("missing Authorization")?
            .to_str()?;
        let token = token
            .strip_prefix("Bearer ")
            .context("expected Bearer token")?;
        let sub = self.verify_jwt(token, now_ms).await?;
        let id = header(headers, "x-device-id")?;
        let device = self
            .devices
            .lock()
            .unwrap()
            .devices
            .get(id)
            .cloned()
            .context("unknown device")?;
        if device.owner_sub != sub {
            bail!("device does not belong to token subject");
        }
        self.verify_device(headers, method, uri, body, now_ms, id, &account_share(&sub), &device.signing_key)?;
        self.paired_mac_for_phone(id,&sub)?;
        self.require_active_owner(&sub)?;
        Ok(Identity {
            device_id: id.into(),
            owner_sub: sub,
        })
    }

    /// A candidate is not enrolled yet. Its account token and proof of possession of the
    /// advertised signing key are both required before its pairing request is held.
    pub async fn authenticate_pairing_candidate(
        &self,
        headers: &HeaderMap,
        method: &Method,
        uri: &Uri,
        body: &[u8],
        now_ms: u64,
        device_id: &str,
        signing_key: &str,
        mac_id: &str,
    ) -> Result<Identity> {
        if !valid_client_id(device_id) {
            bail!("invalid candidate ID");
        }
        canonical_public_key(signing_key)?;
        let token = header(headers, "authorization")?
            .strip_prefix("Bearer ")
            .context("expected Bearer token")?;
        let sub = self.verify_jwt(token, now_ms).await?;
        self.mac_for_owner(mac_id, &sub)?;
        self.require_active_owner(&sub)?;
        self.verify_device(headers, method, uri, body, now_ms, device_id, &account_share(&sub), signing_key)?;
        Ok(Identity { device_id: device_id.to_owned(), owner_sub: sub })
    }

    #[cfg(test)]
    pub fn phone_key(&self, device_id: &str) -> Result<VerifyingKey> {
        self.ensure_registry_ready()?;
        let device = self
            .devices
            .lock()
            .unwrap()
            .devices
            .get(device_id)
            .cloned()
            .context("unknown device")?;
        verifying_key(&device.signing_key)
    }

    pub(crate) async fn verify_jwt(&self, jwt: &str, now_ms: u64) -> Result<String> {
        let subject = self.jwt.subject(jwt, now_ms).await?;
        self.require_active_owner(&subject)?;
        Ok(subject)
    }

    /// Removed devices are already gone from the registry; what is left to refuse is a closed
    /// account, and anything before the account source's list is read.
    pub fn require_active_owner(&self, subject: &str) -> Result<()> {
        if self.accounts_unverifiable() {
            bail!(AccountGateError::Unavailable);
        }
        if off_worker::lock(&self.devices).closed_owners.contains(subject) {
            bail!(AccountGateError::Denied);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn registry_write_count(&self) -> usize {
        self.registry_writes.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn set_verification_time(&self, now_ms: u64) {
        *self.verification_time.lock().unwrap() = Some(now_ms);
    }

    fn verification_clock_ms(&self) -> u64 {
        #[cfg(test)]
        if let Some(now_ms) = *self.verification_time.lock().unwrap() {
            return now_ms;
        }
        crate::now_ms()
    }

    #[allow(clippy::too_many_arguments)] // The signed HTTP request and bound identity are intentionally explicit.
    fn verify_device(
        &self,
        headers: &HeaderMap,
        method: &Method,
        uri: &Uri,
        body: &[u8],
        _request_started_ms: u64,
        id: &str,
        share: &str,
        public_key: &str,
    ) -> Result<()> {
        self.ensure_registry_ready()?;
        let reject = |reason, skew_ms, detail_ms, nonce: Option<&[u8; 16]>| {
            anyhow::Error::new(DeviceRejection::new(reason, headers, method, uri, skew_ms, detail_ms, nonce))
        };
        let cf_ray = headers.get("cf-ray").and_then(|v| v.to_str().ok()).map(printable);
        let parsed = || -> Option<(u64, [u8; 16], &str)> {
            let timestamp_str = header(headers, "x-device-timestamp-ms").ok()?;
            let timestamp: u64 = timestamp_str.parse().ok()?;
            if timestamp.to_string() != timestamp_str {
                return None;
            }
            let nonce = URL_SAFE_NO_PAD.decode(header(headers, "x-device-nonce").ok()?).ok()?.try_into().ok()?;
            Some((timestamp, nonce, header(headers, "x-device-signature").ok()?))
        };
        if header(headers, "x-device-id").ok() != Some(id) {
            return Err(reject(Rejection::DeviceMismatch, None, None, None));
        }
        let Some((timestamp, nonce, signature)) = parsed() else {
            return Err(reject(Rejection::MalformedHeaders, None, None, None));
        };
        let current_epoch = URL_SAFE_NO_PAD.encode(self.server_epoch());
        if header(headers, "x-relay-epoch").ok() != Some(current_epoch.as_str()) {
            let mut rejection = DeviceRejection::new(Rejection::EpochMismatch, headers, method, uri, None, None, Some(&nonce));
            let signed = headers.get("x-relay-epoch").map_or(&[][..], |value| value.as_bytes());
            rejection.epoch_tags = Some((short_tag(signed), short_tag(current_epoch.as_bytes())));
            rejection.current_epoch = Some(current_epoch);
            return Err(anyhow::Error::new(rejection));
        }
        let path = uri.path_and_query().map_or(uri.path(), |p| p.as_str());
        let key = verifying_key(public_key)?;
        let skew = |now_ms: u64| {
            0i64.saturating_add_unsigned(timestamp).saturating_sub_unsigned(now_ms)
        };
        let refused = |reason, skew_ms| {
            reject(reason, Some(skew_ms), None, Some(&nonce))
        };
        let arrived_ms = self.verification_clock_ms();
        if timestamp.abs_diff(arrived_ms) > CLOCK_SKEW_MS {
            return Err(refused(Rejection::ClockSkew, skew(arrived_ms)));
        }
        let signed = check_http_challenge(
            &key,
            signature,
            id,
            method.as_str(),
            path,
            &self.server_epoch,
            body,
            timestamp,
            &nonce,
        )
        .map_err(|_| refused(Rejection::BadSignature, skew(arrived_ms)))?;
        let mut verifier = self.verifier.lock().unwrap();
        // Request arrival order can differ from verification order after JWT I/O
        // or mutex contention. Sample under this lock so that only an actual
        // wall-clock rollback trips the verifier's rollback protection.
        let now_ms = self.verification_clock_ms();
        let skew_ms = Some(skew(now_ms));
        let high_water_ms = verifier.high_water_ms();
        verifier
            .accept(signed, share, now_ms)
            .map_err(|error| {
                let (reason, detail_ms) = match error {
                    alondra_e2e::Error::ClockSkew => (Rejection::ClockSkew, None),
                    alondra_e2e::Error::ClockRollback => {
                        (Rejection::ClockRollback, high_water_ms.map(|high| high.saturating_sub(now_ms)))
                    }
                    alondra_e2e::Error::Replay => (
                        Rejection::Replay,
                        verifier.accepted_at_ms(id, &nonce).map(|first| now_ms.saturating_sub(first)),
                    ),
                    alondra_e2e::Error::Capacity => (Rejection::Capacity, None),
                    _ => (Rejection::BadSignature, None),
                };
                let mut rejection = DeviceRejection::new(reason, headers, method, uri, skew_ms, detail_ms, Some(&nonce));
                if reason == Rejection::Replay {
                    rejection.first_cf_ray = verifier.accepted_label(id, &nonce).map(str::to_owned);
                }
                anyhow::Error::new(rejection)
            })?;
        if let Some(ray) = cf_ray {
            verifier.label(id, &nonce, ray);
        }
        Ok(())
    }
}

/// Why a signed device request was refused. The response stays a plain 401; only the relay log
/// carries the reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    UnknownDevice,
    DeviceMismatch,
    MalformedHeaders,
    EpochMismatch,
    ClockSkew,
    ClockRollback,
    Replay,
    Capacity,
    BadSignature,
}

impl Rejection {
    fn code(self) -> &'static str {
        match self {
            Self::UnknownDevice => "unknown_device",
            Self::DeviceMismatch => "device_mismatch",
            Self::MalformedHeaders => "malformed_headers",
            Self::EpochMismatch => "epoch_mismatch",
            Self::ClockSkew => "clock_skew",
            Self::ClockRollback => "clock_rollback",
            Self::Replay => "replay",
            Self::Capacity => "nonce_capacity",
            Self::BadSignature => "bad_signature",
        }
    }
}

/// A refused device request with only the facts needed to tell its cause: never the signature,
/// token or nonce, only a short hash of the nonce so two copies of one request can be matched.
#[derive(Debug)]
pub struct DeviceRejection {
    pub reason: Rejection,
    device: String,
    method: String,
    path: String,
    skew_ms: Option<i64>,
    detail_ms: Option<u64>,
    nonce_tag: Option<String>,
    cf_ray: Option<String>,
    first_cf_ray: Option<String>,
    /// Set when the request signed an epoch from before the relay restarted.
    pub current_epoch: Option<String>,
    /// Short tags of the epoch the request signed and the current one, so a request signed for
    /// an older relay can be told from a copy of one request, without logging either epoch.
    epoch_tags: Option<(String, String)>,
}

impl DeviceRejection {
    fn new(
        reason: Rejection,
        headers: &HeaderMap,
        method: &Method,
        uri: &Uri,
        skew_ms: Option<i64>,
        detail_ms: Option<u64>,
        nonce: Option<&[u8; 16]>,
    ) -> Self {
        Self {
            reason,
            device: header(headers, "x-device-id").map(printable).unwrap_or_default(),
            method: method.as_str().to_owned(),
            path: printable(uri.path()),
            skew_ms,
            detail_ms,
            nonce_tag: nonce.map(|nonce| short_tag(nonce)),
            cf_ray: headers.get("cf-ray").and_then(|v| v.to_str().ok()).map(printable),
            first_cf_ray: None,
            current_epoch: None,
            epoch_tags: None,
        }
    }
}

impl std::fmt::Display for DeviceRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "device request refused: reason={} device={} {} {}", self.reason.code(), self.device, self.method, self.path)?;
        if let Some(skew) = self.skew_ms {
            write!(f, " skew_ms={skew}")?;
        }
        match (self.reason, self.detail_ms) {
            (Rejection::Replay, Some(age)) => write!(f, " first_accepted_ms_ago={age}")?,
            (Rejection::ClockRollback, Some(back)) => write!(f, " clock_back_ms={back}")?,
            _ => {}
        }
        if let Some(tag) = &self.nonce_tag {
            write!(f, " nonce_tag={tag}")?;
        }
        if let Some((signed, current)) = &self.epoch_tags {
            write!(f, " signed_epoch_tag={signed} current_epoch_tag={current}")?;
        }
        if let Some(ray) = &self.cf_ray {
            write!(f, " cf_ray={ray}")?;
        }
        if let Some(ray) = &self.first_cf_ray {
            write!(f, " first_cf_ray={ray}")?;
        }
        Ok(())
    }
}

impl std::error::Error for DeviceRejection {}

fn account_share(owner_sub: &str) -> String {
    format!("account:{owner_sub}")
}

fn short_tag(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)[..4].iter().map(|b| format!("{b:02x}")).collect()
}

fn printable(value: &str) -> String {
    value.chars().filter(|c| c.is_ascii_graphic()).take(24).collect()
}

fn verifying_key(encoded: &str) -> Result<VerifyingKey> {
    let bytes = URL_SAFE_NO_PAD.decode(encoded)?;
    Ok(VerifyingKey::from_sec1_bytes(&bytes)?)
}

fn canonical_public_key(encoded: &str) -> Result<()> {
    let bytes = URL_SAFE_NO_PAD.decode(encoded)?;
    if bytes.len() != 65 || bytes[0] != 4 || URL_SAFE_NO_PAD.encode(&bytes) != encoded {
        bail!("expected canonical uncompressed P-256 public key");
    }
    VerifyingKey::from_sec1_bytes(&bytes)?;
    Ok(())
}

fn valid_client_id(id: &str) -> bool {
    // Client keys have the same authority on iOS and macOS. Keep persisted pilot
    // phone IDs valid while new clients use the platform-neutral namespace.
    valid_device_id(id) && (id.starts_with("client-") || id.starts_with("phone-"))
}

fn valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn schema_guard_path(path: &Path) -> PathBuf {
    path.with_extension("schema-v2")
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Result<&'a str> {
    Ok(headers
        .get(name)
        .context("missing device auth header")?
        .to_str()?)
}

fn valid_session_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// An iroh endpoint ID is its Ed25519 public key in lowercase hex, as the iroh relay sends it.
fn iroh_node_key(node: &str) -> Option<[u8; 32]> {
    if node.len() != 64 || !node.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut key = [0u8; 32];
    for (byte, pair) in key.iter_mut().zip(node.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(key)
}

#[derive(Debug, PartialEq, Eq)]
enum Applied { Changed, Unchanged, Refused }

/// A device of another account, or an ID the registry holds for the other kind of device, is
/// never touched.
fn live_devices(registry: &DeviceRegistry, owner: &str) -> usize {
    registry.devices.values().filter(|device| device.owner_sub == owner).count()
}

fn retired(counts: &BTreeMap<String, u32>, owner: &str) -> usize {
    counts.get(owner).map_or(0, |count| *count as usize)
}

fn remove_device(registry:&mut DeviceRegistry,owner:&str,kind:&str,id:&str)->Applied {
    let other_kind=if kind=="mac" {registry.devices.contains_key(id) || registry.revoked_ids.contains(id)} else {registry.macs.contains_key(id) || registry.revoked_mac_ids.contains(id)};
    if other_kind {return Applied::Refused}
    let clients=if kind=="mac" {
        if registry.macs.get(id).is_some_and(|mac|mac.owner_sub!=owner) {return Applied::Refused}
        registry.phone_macs.iter().filter(|(_,mac)|mac.as_str()==id).map(|(client,_)|client.clone()).collect::<Vec<_>>()
    } else {vec![id.to_owned()]};
    for client in &clients {
        if registry.devices.get(client).is_some_and(|record|record.owner_sub!=owner) {return Applied::Refused}
    }
    let mut changed=false;
    let now=crate::now_ms();
    if kind=="mac" {
        if let Some(mac)=registry.macs.remove(id) {note_mac_removed(registry,mac);*registry.retired_macs.entry(owner.to_owned()).or_default()+=1;changed=true;}
        changed|=registry.revoked_mac_ids.insert(id.to_owned());
    }
    for client in clients {
        note_client_removed(registry,&client,now);
        if registry.devices.remove(&client).is_some() {*registry.retired_devices.entry(owner.to_owned()).or_default()+=1;changed=true;}
        registry.phone_macs.remove(&client);registry.push.remove(&client);
        changed|=registry.push_ended.insert(client.clone());
        changed|=registry.revoked_ids.insert(client);
    }
    forget_orphan_iroh_nodes(registry);
    if changed {Applied::Changed} else {Applied::Unchanged}
}

/// Whether the owner had any device to remove.
fn remove_owner_devices(registry:&mut DeviceRegistry,owner:&str)->bool {
    let phones:Vec<String>=registry.devices.values().filter(|d|d.owner_sub==owner).map(|d|d.device_id.clone()).collect();
    let macs:Vec<String>=registry.macs.values().filter(|d|d.owner_sub==owner).map(|d|d.mac_id.clone()).collect();
    if phones.is_empty() && macs.is_empty() {return false}
    let now=crate::now_ms();
    for id in phones {
        note_client_removed(registry,&id,now);
        registry.devices.remove(&id);registry.phone_macs.remove(&id);registry.push.remove(&id);registry.push_ended.insert(id.clone());registry.revoked_ids.insert(id);
    }
    for id in macs {
        if let Some(mac)=registry.macs.remove(&id) {note_mac_removed(registry,mac);}
        registry.revoked_mac_ids.insert(id);
    }
    forget_orphan_iroh_nodes(registry);
    true
}

fn note_client_removed(registry: &mut DeviceRegistry, client: &str, now_ms: u64) {
    if let Some(mac) = registry.phone_macs.get(client) {
        registry.account_removals.entry(mac.clone()).or_default().clients.entry(client.to_owned()).or_insert(now_ms);
    }
}

fn note_mac_removed(registry: &mut DeviceRegistry, mac: MacDevice) {
    registry.account_removals.entry(mac.mac_id).or_default().signing_key = Some(mac.signing_key);
}

fn apply_removal(registry: &mut DeviceRegistry, removal: &Removal) -> Applied {
    match removal {
        Removal::Mac { owner, mac_id } => remove_device(registry, owner, "mac", mac_id),
        Removal::Client { owner, client_id, .. } => remove_device(registry, owner, "client", client_id),
        Removal::Owner { owner } => {
            let devices = remove_owner_devices(registry, owner);
            let closed = registry.closed_owners.insert(owner.clone());
            if devices || closed { Applied::Changed } else { Applied::Unchanged }
        }
    }
}

/// Keeps only bindings that still have a holder: an enrolled Mac, or a device whose Mac is still
/// enrolled. Whether it dropped any.
fn forget_orphan_iroh_nodes(registry: &mut DeviceRegistry) -> bool {
    let DeviceRegistry { iroh_nodes, proven_iroh_nodes, devices, phone_macs, macs, .. } = registry;
    let before = iroh_nodes.len();
    iroh_nodes.retain(|id, _| {
        macs.contains_key(id)
            || (devices.contains_key(id) && phone_macs.get(id).is_some_and(|mac| macs.contains_key(mac)))
    });
    proven_iroh_nodes.retain(|id| iroh_nodes.contains_key(id));
    iroh_nodes.len() != before
}

fn iroh_node_proven(registry: &DeviceRegistry, device_id: &str) -> bool {
    registry.macs.contains_key(device_id) || registry.proven_iroh_nodes.contains(device_id)
}

/// `proof` is the endpoint key's Ed25519 signature over the proof domain and the device ID.
fn verify_iroh_node_proof(iroh_node_id: &str, proof: &str, device_id: &str) -> Result<()> {
    let key = iroh_node_key(iroh_node_id).ok_or(EnrollmentError::InvalidRegistration)?;
    let proof = URL_SAFE_NO_PAD
        .decode(proof)
        .map_err(|_| EnrollmentError::InvalidRegistration)?;
    let message = [IROH_NODE_PROOF_DOMAIN, device_id.as_bytes()].concat();
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(&message, &proof)
        .map_err(|_| EnrollmentError::InvalidRegistration)?;
    Ok(())
}

fn persist_registry_at(path: &Path, registry: &DeviceRegistry) -> Result<(), WriteError> {
    let mut devices: Vec<_> = registry.devices.values().cloned().collect();
    devices.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    let mut revoked_ids: Vec<_> = registry.revoked_ids.iter().cloned().collect();
    revoked_ids.sort();
    let mut macs: Vec<_> = registry.macs.values().cloned().collect();
    macs.sort_by(|a, b| a.mac_id.cmp(&b.mac_id));
    let mut revoked_mac_ids: Vec<_> = registry.revoked_mac_ids.iter().cloned().collect();
    revoked_mac_ids.sort();
    let mut push_ended: Vec<_> = registry.push_ended.iter().cloned().collect();
    push_ended.sort();
    let mut closed_owners: Vec<_> = registry.closed_owners.iter().cloned().collect();
    closed_owners.sort();
    let mut proven_iroh_nodes: Vec<_> = registry
        .proven_iroh_nodes
        .iter()
        .filter(|id| registry.iroh_nodes.contains_key(*id))
        .cloned()
        .collect();
    proven_iroh_nodes.sort();
    let push_sessions = registry
        .push_sessions
        .iter()
        .filter(|(id, _)| registry.push.contains_key(*id))
        .map(|(id, session)| (id.clone(), session.clone()))
        .collect();
    let bytes = serde_json::to_vec(&StoredDeviceRegistry {
            schema_version: Some(REGISTRY_SCHEMA_VERSION),
            devices,
            phone_macs: registry.phone_macs.clone(),
            revoked_ids,
            push: registry.push.clone(),
            push_sessions,
            push_ended,
            macs,
            revoked_mac_ids,
            iroh_nodes: registry.iroh_nodes.clone(),
            proven_iroh_nodes,
            closed_owners,
            removals_seq: registry.removals_seq,
            account_removals: registry.account_removals.clone(),
            retired_devices: registry.retired_devices.clone(),
            retired_macs: registry.retired_macs.clone(),
            generation: registry.generation,
            held_behind: registry.held_behind,
    })
    .map_err(|failure| WriteError::NotReplaced(failure.into()))?;
    write_atomic(path, &bytes)
}

/// Whether a failed write could have replaced the file.
#[derive(Debug)]
pub(crate) enum WriteError {
    NotReplaced(anyhow::Error),
    Unsynced(anyhow::Error),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotReplaced(failure) | Self::Unsynced(failure) => failure.fmt(f),
        }
    }
}

impl std::error::Error for WriteError {}

const SLOW_WRITE: std::time::Duration = std::time::Duration::from_millis(250);

#[cfg(test)]
type PausedWrite = (std::path::PathBuf, std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
#[cfg(test)]
static PAUSED_WRITES: Mutex<Vec<PausedWrite>> = Mutex::new(Vec::new());

/// The next write of `path` says it started, then waits until it is released.
#[cfg(test)]
pub(crate) fn hold_next_write(path: &Path) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (started, on_start) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    PAUSED_WRITES.lock().unwrap().push((path.to_owned(), started, released));
    (on_start, release)
}

#[cfg(test)]
fn pause_write(path: &Path) {
    let held = {
        let mut paused = PAUSED_WRITES.lock().unwrap();
        paused.iter().position(|(held, ..)| held == path).map(|at| paused.remove(at))
    };
    if let Some((_, started, released)) = held {
        let _ = started.send(());
        let _ = released.recv();
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), WriteError> {
    let started = std::time::Instant::now();
    let parent = replace_file(path, bytes).map_err(WriteError::NotReplaced)?;
    #[cfg(test)]
    {
        let mut fail = FAIL_AFTER_RENAME_PATH.lock().unwrap();
        if fail.as_deref() == Some(path) {
            *fail = None;
            return Err(WriteError::Unsynced(anyhow::anyhow!(
                "injected post-rename directory sync failure"
            )));
        }
    }
    parent
        .sync_all()
        .map_err(|failure| WriteError::Unsynced(failure.into()))?;
    let took = started.elapsed();
    if took >= SLOW_WRITE {
        eprintln!("alondra-relay: writing {} bytes of state took {} ms", bytes.len(), took.as_millis());
    }
    Ok(())
}

/// Replaces `path` and hands back its directory, opened beforehand, still to be synced.
fn replace_file(path: &Path, bytes: &[u8]) -> Result<std::fs::File> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let parent = path
        .parent()
        .context("device registry needs a parent directory")?;
    std::fs::create_dir_all(parent)?;
    let parent = std::fs::File::open(parent)?;
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    #[cfg(test)]
    pause_write(path);
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, path)?;
    Ok(parent)
}

/// Held for as long as the process serves this registry: a second writer would overwrite what
/// the first one wrote.
fn lock_registry(path: &Path) -> Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let parent = path
        .parent()
        .context("device registry needs a parent directory")?;
    std::fs::create_dir_all(parent)?;
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path.with_extension("lock"))?;
    lock.try_lock()
        .context("another relay is using this device registry")?;
    Ok(lock)
}

#[derive(Debug)]
pub enum AccountGateError { Denied, Unavailable }
impl std::fmt::Display for AccountGateError {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {f.write_str(match self {Self::Denied=>"account_access_denied",Self::Unavailable=>"account_access_unavailable"})}
}
impl std::error::Error for AccountGateError {}

/// Only explicit identity collisions are safe to report as HTTP conflict.
#[derive(Debug)]
pub enum EnrollmentError { Conflict, InvalidRegistration, Limit }
impl std::fmt::Display for EnrollmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {Self::Conflict=>"enrollment_conflict",Self::InvalidRegistration=>"invalid_registration",Self::Limit=>"account_limit_reached"})
    }
}
impl std::error::Error for EnrollmentError {}
#[derive(Debug)]
pub struct RegistryUnavailable;
impl std::fmt::Display for RegistryUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("registry_unavailable")}
}
impl std::error::Error for RegistryUnavailable {}

fn clients_by_mac<'a>(
    macs: impl Iterator<Item = &'a str>,
    clients: impl Iterator<Item = &'a str>,
    mac_of: &HashMap<String, String>,
) -> Vec<(String, Vec<String>)> {
    let mut grouped: BTreeMap<&str, Vec<String>> = macs.map(|mac| (mac, Vec::new())).collect();
    for client in clients {
        if let Some(list) = mac_of.get(client).and_then(|mac| grouped.get_mut(mac.as_str())) {
            list.push(client.to_owned());
        }
    }
    grouped
        .into_iter()
        .map(|(mac, mut clients)| {
            clients.sort();
            (mac.to_owned(), clients)
        })
        .collect()
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;

#[cfg(test)]
mod clients_by_mac_tests {
    use super::clients_by_mac;
    use std::{cell::Cell, collections::HashMap};

    #[test]
    fn each_client_is_read_once_however_many_macs_the_owner_has() {
        let macs: Vec<String> = (0..20).map(|n| format!("mac-{n:02}")).collect();
        let clients: Vec<String> = (0..80).rev().map(|n| format!("phone-{n:02}")).collect();
        let mac_of: HashMap<String, String> = clients
            .iter()
            .enumerate()
            .map(|(n, client)| (client.clone(), macs[n % macs.len()].clone()))
            .collect();
        let read = Cell::new(0);

        let grouped = clients_by_mac(
            macs.iter().map(String::as_str),
            clients.iter().map(String::as_str).inspect(|_| read.set(read.get() + 1)),
            &mac_of,
        );

        assert_eq!(read.get(), clients.len());
        assert_eq!(grouped.len(), macs.len());
        assert_eq!(grouped[0], ("mac-00".to_owned(), ["phone-19", "phone-39", "phone-59", "phone-79"].map(String::from).to_vec()));
    }
}
