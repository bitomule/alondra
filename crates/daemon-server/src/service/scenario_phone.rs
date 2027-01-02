// implements: direct-connection/restart
//! The phone of a scenario on the Mac's side: the service a paired phone talks to, with its push
//! destination registered through the same encrypted request the app sends, so a push has
//! somewhere to go and a scenario sees the ones that leave.

use super::{
    Device, Envelope, EnvelopeContext, PUSH_BINDING_ROUTE, Service, URL_SAFE_NO_PAD, now_ms,
};
use anyhow::{Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use p256::{SecretKey, ecdsa::SigningKey};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;

const MAC_ID: &str = "scenario-mac";
const MAC_SIGNING: [u8; 32] = [1; 32];
const MAC_AGREEMENT: [u8; 32] = [2; 32];

/// A phone whose keys derive from one secret: the signing key it was paired with, and the
/// agreement key the Mac seals what it sends to it for.
pub struct Phone {
    id: String,
    signing: SigningKey,
    agreement: SecretKey,
}

impl Phone {
    pub fn new(id: &str, secret: [u8; 32]) -> Result<Self> {
        let mut seed = Sha256::new();
        seed.update(b"scenario phone agreement");
        seed.update(secret);
        Ok(Self {
            id: id.to_owned(),
            signing: SigningKey::from_slice(&secret)?,
            agreement: SecretKey::from_slice(&seed.finalize())?,
        })
    }

    /// Leaves the phone approved in a home `prepare` wrote, for the daemon that starts on it.
    pub fn approve(&self, home: &Path) -> Result<()> {
        let approved = json!([{"id": self.id, "name": "iPhone", "created_at": 0, "last_seen": null,
            "public_key": STANDARD.encode(self.signing.verifying_key().to_sec1_bytes())}]);
        std::fs::write(home.join("devices.json"), serde_json::to_vec(&approved)?)?;
        std::fs::write(home.join("service.toml"), listing(Some(self)))?;
        Ok(())
    }

    /// `request` as the app sends it, sealed for the Mac.
    pub fn seal(&self, id: &str, request: &serde_json::Value) -> Result<Vec<u8>> {
        let mac = SecretKey::from_slice(&MAC_AGREEMENT)?;
        let envelope = Envelope::seal_random(
            EnvelopeContext {
                route: MAC_ID,
                sender: &self.id,
                recipient: MAC_ID,
                request_id: id,
                kind: "request",
                expires_at_ms: now_ms() + 600_000,
            },
            &serde_json::to_vec(request)?,
            &self.signing,
            &mac.public_key(),
        )?;
        Ok(serde_json::to_vec(&envelope)?)
    }

    /// What the phone says first on a connection from its iroh endpoint to the Mac's.
    pub fn hello(&self, own: &[u8; 32], mac: &[u8; 32]) -> Result<Vec<u8>> {
        let signature = alondra_e2e::sign_iroh_hello(&self.signing, MAC_ID, &self.id, own, mac)?;
        Ok(serde_json::to_vec(&json!({"device_id": self.id, "signature": signature}))?)
    }

    /// What the Mac answered, read as the app reads it.
    pub fn open(&self, answer: &[u8]) -> Result<serde_json::Value> {
        let answer: Envelope = serde_json::from_slice(answer)?;
        let mac = SigningKey::from_slice(&MAC_SIGNING)?;
        let opened = answer.open(mac.verifying_key(), &self.agreement, MAC_ID, &self.id, MAC_ID, now_ms())?;
        Ok(serde_json::from_slice(&opened)?)
    }
}

/// Writes the Mac's side of the service into `home`, with no phone approved yet: the keys it signs
/// and seals with, and a `service.toml` with no relay.
pub fn prepare(home: &Path) -> Result<()> {
    if home.join("service.toml").exists() {
        return Ok(());
    }
    for (name, secret) in [("signing.key", MAC_SIGNING), ("agreement.key", MAC_AGREEMENT)] {
        let path = home.join(name);
        std::fs::write(&path, URL_SAFE_NO_PAD.encode(secret))?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::write(home.join("service.toml"), listing(None))?;
    Ok(())
}

fn listing(phone: Option<&Phone>) -> String {
    let mut text = format!("mac_id = \"{MAC_ID}\"\nsigning_key_path = \"signing.key\"\nagreement_key_path = \"agreement.key\"\n");
    match phone {
        None => text.push_str("devices = []\n"),
        Some(phone) => text.push_str(&format!(
            "[[devices]]\ndevice_id = \"{}\"\nsigning_key = \"{}\"\nagreement_key = \"{}\"\n",
            phone.id,
            URL_SAFE_NO_PAD.encode(phone.signing.verifying_key().to_sec1_bytes()),
            URL_SAFE_NO_PAD.encode(phone.agreement.public_key().to_sec1_bytes()),
        )),
    }
    text
}

impl Service {
    /// The phone, already approved by the daemon's own authentication, is added to the service and
    /// enrolled (the relay's part, which a scenario has none of), and registers `binding` as the
    /// destination of its pushes the way the app does.
    pub async fn register_phone_push(&self, phone: &Phone, binding: &str) -> Result<()> {
        ensure!(self.mac_id == MAC_ID, "the service was not prepared for a scenario phone");
        std::fs::write(self.home.join("service.toml"), listing(Some(phone)))?;
        self.reload_devices()?;
        let device: std::sync::Arc<Device> = self.devices.get(&phone.id).ok_or_else(|| anyhow::anyhow!("the phone is not a service device"))?;
        self.journal.reserve_enrollment(&phone.id, &device.signing.to_sec1_bytes())?;
        self.journal.activate_enrollment(&phone.id)?;
        let request = json!({"method": "POST", "path": PUSH_BINDING_ROUTE, "body": {"push_binding": binding}});
        let envelope: Envelope = serde_json::from_slice(&phone.seal("scenario-phone-push-binding", &request)?)?;
        let (sealed, _lease) = self.handle_direct(envelope).await.map_err(|refusal| anyhow::anyhow!("the daemon refused the push binding: {refusal:?}"))?;
        let response = phone.open(&sealed)?;
        if response["status"] != 204 {
            bail!("the daemon did not accept the push binding: {response}");
        }
        Ok(())
    }
}
