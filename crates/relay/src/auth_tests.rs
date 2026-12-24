use super::*;
use alondra_e2e::sign_http_challenge;
use p256::ecdsa::SigningKey;

const NOW_MS: u64 = 1_700_000_000_000;
const PATH: &str = "/v1/bootstrap";

fn public_key(key: &SigningKey) -> String {
    URL_SAFE_NO_PAD.encode(key.verifying_key().to_sec1_point(false).as_bytes())
}

fn relay(directory: &crate::test_support::Directory, key: &SigningKey) -> Auth {
    let config = Config {
        listen: "127.0.0.1:0".into(),
        issuer: "https://id.example/realms/alondra".into(),
        audience: "alondra-relay".into(),
        jwks_url: "http://127.0.0.1:1/jwks".into(),
        allow_internal_http_jwks: false,
        bootstrap_mac: Some(BootstrapMac {
            owner_sub: "owner".into(),
            mac_id: "mac-1".into(),
            mac_signing_key: public_key(key),
        }),
        device_registry_path: directory.join("registry.json"),
        apns: None,
    };
    let auth = Auth::test(config, include_bytes!("../tests/fixtures/jwks.json")).unwrap();
    auth.set_verification_time(NOW_MS);
    auth
}

fn signed(auth: &Auth, key: &SigningKey, id: &str, timestamp: u64, nonce: u8) -> HeaderMap {
    let epoch = auth.server_epoch();
    let nonce = [nonce; 16];
    let signature =
        sign_http_challenge(key, id, "GET", PATH, &epoch, &[], timestamp, &nonce).unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("x-device-id", id.parse().unwrap());
    headers.insert("x-relay-epoch", URL_SAFE_NO_PAD.encode(epoch).parse().unwrap());
    headers.insert("x-device-timestamp-ms", timestamp.to_string().parse().unwrap());
    headers.insert("x-device-nonce", URL_SAFE_NO_PAD.encode(nonce).parse().unwrap());
    headers.insert("x-device-signature", signature.parse().unwrap());
    headers
}

async fn refusal(auth: &Auth, headers: &HeaderMap) -> Option<Rejection> {
    auth.authenticate_mac(headers, &Method::GET, &PATH.parse().unwrap(), &[], NOW_MS)
        .await
        .err()
        .map(|error| error.downcast_ref::<DeviceRejection>().expect("a refusal names its reason").reason)
}

// spec: relay/request-capacity/each-account-its-own [unit]
#[tokio::test]
async fn the_devices_of_one_account_share_its_capacity_and_leave_others_theirs() {
    let directory = crate::test_support::Directory::new();
    let key = SigningKey::from_slice(&[41; 32]).unwrap();
    let mut auth = relay(&directory, &key);
    for (mac_id, owner_sub) in [("mac-2", "owner"), ("mac-3", "neighbour")] {
        auth.enroll_mac(MacDevice {
            mac_id: mac_id.into(),
            owner_sub: owner_sub.into(),
            signing_key: public_key(&key),
            agreement_key: public_key(&key),
        })
        .unwrap();
    }
    let verifier = HttpChallengeVerifier::new(CLOCK_SKEW_MS, 2).unwrap();
    auth.server_epoch = verifier.server_epoch();
    auth.verifier = Mutex::new(verifier);

    assert_eq!(refusal(&auth, &signed(&auth, &key, "mac-1", NOW_MS, 1)).await, None);
    assert_eq!(refusal(&auth, &signed(&auth, &key, "mac-2", NOW_MS, 2)).await, None);
    assert_eq!(refusal(&auth, &signed(&auth, &key, "mac-1", NOW_MS, 3)).await, Some(Rejection::Capacity));
    assert_eq!(refusal(&auth, &signed(&auth, &key, "mac-3", NOW_MS, 4)).await, None);
}

// spec: relay/request-capacity/signature-checked-apart [unit]
#[tokio::test]
async fn a_signature_is_checked_without_the_shared_verifier() {
    let directory = crate::test_support::Directory::new();
    let key = SigningKey::from_slice(&[42; 32]).unwrap();
    let auth = relay(&directory, &key);
    let other = SigningKey::from_slice(&[43; 32]).unwrap();
    let headers = signed(&auth, &other, "mac-1", NOW_MS, 1);
    // Any lock of a poisoned mutex panics, so this request cannot have taken it.
    std::thread::scope(|scope| {
        let holder = scope.spawn(|| {
            let _verifier = auth.verifier.lock().unwrap();
            panic!("poison the verifier");
        });
        assert!(holder.join().is_err());
    });

    assert_eq!(refusal(&auth, &headers).await, Some(Rejection::BadSignature));
}

// spec: relay/request-capacity/absurd-time-is-skew [unit]
#[tokio::test]
async fn a_timestamp_past_the_signed_range_is_refused_as_skew() {
    let directory = crate::test_support::Directory::new();
    let key = SigningKey::from_slice(&[44; 32]).unwrap();
    let auth = relay(&directory, &key);

    for (timestamp, nonce) in [(1 << 63, 1), (u64::MAX, 2)] {
        let headers = signed(&auth, &key, "mac-1", timestamp, nonce);
        assert_eq!(refusal(&auth, &headers).await, Some(Rejection::ClockSkew));
    }
}
