# iroh protocol between devices and a Mac

What a client (the CLI and the apps) speaks to `alondrad`'s iroh endpoint. The daemon side is `crates/daemon-server/src/iroh_endpoint.rs`.

## Finding the Mac
<!-- implements: direct-connection/restart -->

- **Endpoint ID**: the Mac's iroh public key, 64 lowercase hex characters. A client learns it
  from the pairing QR (`mac_iroh_endpoint`, phones only), from `GET /direct/hello`
  (`iroh_endpoint`) and from the encrypted `GET /routes` (`body.iroh_endpoint`). `/routes` is
  authenticated end to end, so a client paired before iroh existed learns it through the relay.
- **Where to dial it**: the encrypted `/routes` also gives `iroh_addrs` (the endpoint's direct
  addresses, `ip:port`), `iroh_relay` (the iroh relay it uses, or `null`) and `iroh_node_proof: true`
  (the Mac reads `node_proof` in the hello). The CLI keeps them in `direct-iroh.json` beside its
  pairings and learns them again when they stop working. A stored dial without the announcement,
  even a working one, is learned again once per connection, so a terminal paired before the Mac
  updated hears of it; the hello of its next connection carries the proof.
- **Relay**: the Alondra relay's `GET /v1/bootstrap` names it in `iroh_relay` when it has one.
  The Mac binds its endpoint there (`PUT /v1/iroh-node`); the iroh relay admits only bound
  endpoints. A phone with an account binds its own endpoint the same way. The body is
  `{"iroh_node_id", "proof"}`, where `proof` is the endpoint key's Ed25519 signature over
  `alondra-iroh-node-v1\0` followed by the device ID: only the holder of the key can make it.
  The Mac keeps the relay's address in `iroh-relay.json` and uses it at its next start, before the
  bootstrap answers; a bootstrap that names another one replaces it.
- **A device without an account** (a terminal paired directly) cannot bind its endpoint itself.
  The Mac does it for the device: once the device's hello succeeds, the Mac sends
  `PUT /v1/devices/{device_id}/iroh-node` with `{"iroh_node_id", "hello_signature"}`, signed as the
  Mac, after binding its own endpoint, once per relay epoch and whenever the endpoint changes. The
  relay checks that the device is enrolled for that Mac and account and that the signature is the
  device's own hello from that endpoint to this Mac's bound endpoint. The body also carries
  `proof`, the device's `node_proof` from the hello, when the device sent one and the relay
  announces that it reads it with `"iroh_node_proof": true` in `GET /v1/bootstrap`; the Mac sends a
  relay without that announcement the body above, and binds again when a device's first proof
  arrives or the relay starts announcing. The device therefore reaches the iroh relay only after
  one hello over the LAN or Tailscale, which pairing already does.
- **Which binding wins**: one endpoint is bound to one device or Mac. A binding made with the
  endpoint key's `proof` is proven; one made by a Mac with the hello alone is not, and neither is a
  device binding stored before the relay recorded proofs. A proven binding takes the endpoint from
  an unproven one; nothing takes a proven binding, and an unproven one takes nothing (both answer
  `409 iroh_node_conflict`). Revoking the device, the Mac or the account ends the binding: revoking
  a Mac also ends the bindings of the devices paired to it.
- **ALPN**: `alondra/1`.

## Hello

The first bidirectional stream of every connection. The client writes, then finishes the stream:

```json
{"device_id": "<paired device ID>", "signature": "<base64url P-256 ECDSA, 64 bytes r‖s>",
 "node_proof": "<optional, base64url Ed25519, 64 bytes>"}
```

The signature is made with the device's paired signing key (the one that signs envelopes) over
`alondra_e2e::iroh_hello_bytes`: the ASCII domain `alondra-iroh-hello-v1`, then four fields,
each a 4-byte big-endian length followed by its bytes:

1. the Mac ID (`mac-…`);
2. the device ID;
3. the client's own iroh endpoint ID, 32 raw bytes;
4. the Mac's iroh endpoint ID, 32 raw bytes.

Both endpoint IDs tie the signature to this connection: it cannot be replayed from another
endpoint or to another Mac. `iroh_hello_fixed_vector` in `crates/e2e/src/lib.rs` holds a vector
to check another implementation against.

`node_proof` is the `proof` the relay reads: the client's endpoint key over
`alondra-iroh-node-v1\0` followed by the device ID. A client without an account sends it so the
Mac can bind its endpoint as proven. The Mac checks it against the connection's endpoint and the
hello's device ID, refuses a hello whose proof does not hold, and keeps a valid one with the hello
in `iroh-terminals.json`. Only a Mac that announces `iroh_node_proof` in `/routes` reads the field:
an older one refuses a hello with fields it does not know, so a client never sends it there.

The Mac answers `{"ok": true}`, or `{"error": "unauthorized"}` and closes the connection with
application code 1. A connection without a valid hello within 5 seconds is closed with code 2.
A device revoked on this Mac but still remembered is let in, so its first request is told,
sealed, that it was revoked.

## Requests

Every later bidirectional stream carries one request. The client writes one sealed request
envelope (the same JSON as `POST /direct/request`, at most 256 KiB) and finishes the stream. The
Mac answers with one JSON object and finishes:

| Answer | Meaning |
|---|---|
| `{"response": <sealed response envelope>}` | Answered; open it like a direct response |
| `{"revoked": <sealed response envelope>}` | This device was revoked here; it opens to `device_revoked` |
| `{"error": "wrong_sender"}` | The envelope's sender is not the device of the hello |
| `{"error": "unauthorized"}` | Unknown or unapproved device, bad signature, or expired without a valid signature |
| `{"error": "expired", "mac_now_ms": …, "late_ms": …}` | Signed by this device but it reached the Mac after its expiry; nothing ran |
| `{"error": "busy"}` | The Mac cannot take it now (or could not read its approvals); nothing ran, send again |
| `{"error": "wrong_mac"}` | The envelope is for another Mac |
| `{"error": "idempotency_conflict"}` | That request ID was already used with other bytes |
| `{"error": "rejected", "detail": "…"}` | The Mac refused the request |
| `{"error": "invalid_envelope"}` / `{"error": "too_large"}` | Not an envelope, or over 256 KiB |

The envelope goes through the same handler as the direct listener, with one receipt journal:
the same envelope gets the same answer whichever path it took, and a repeated mutation never
runs twice. Approval is checked again on every stream.

Over HTTP the same refusals come sealed to the device: `expired` is a `401` whose body carries
`mac_now_ms` and `late_ms`, `busy` a `503`. An approval file the Mac cannot read decides nothing
about the device: it is answered `busy`. The Mac's log names the check behind every plain
`unauthorized`: `check=` `unknown_device`, `not_approved`, `wrong_identity`, `expired` (with
`late_ms`), `bad_encoding` or `bad_signature`; never a device ID, key or content.

## The client's connection

The CLI keeps one connection per Mac and reuses it while it stays open. Every connection starts
on the relay and moves to a direct path once iroh finds one. Three things make it dial again:

- **After the Mac sleeps.** The client sees the wall clock run ahead of the monotonic one, which
  stands still while the Mac sleeps. It then dials a new connection from a new endpoint, which
  looks for paths on the network the Mac woke up on.
- **After two minutes only on the relay.** It tries a new endpoint, at most once every ten
  minutes, and keeps the old connection until the new one is accepted.
- **After failures.** It waits 5, 15, 30 and then 60 seconds after each failure in a row before
  dialing again; meanwhile requests to a Mac paired directly take the HTTP route. An answer starts
  the waits over. For a Mac paired through the account, only a connection that was open and failed
  waits; availability checks still dial a Mac that could not be reached.

## Limits

32 streams at a time per connection (unidirectional streams are not accepted).

- 16 connections waiting for their hello; a new one closes the oldest waiting one with code 3.
- 4 connections per approved device; its fifth closes its oldest with code 3.
- 64 connections of approved devices per Mac; once full, a new connection is closed with code 3
  instead of answering its hello.
- A device revoked here that proves its hello gets one request answered, the sealed
  `device_revoked`, and the connection then closes with code 1. An open connection whose device
  stops being approved closes the same way after that answer.

## The Mac's `service.toml`

```toml
[iroh]
enabled = true     # default
relay = "auto"     # the iroh relay /v1/bootstrap names; "off", or an https URL
port = 47811       # UDP port, falling back to a free one when taken; 0 picks a free one
# listen = "127.0.0.1"  # bind one address instead of every interface
portmapper = true  # ask the router for a port mapping (UPnP, NAT-PMP, PCP)
```

The key is `iroh.key` beside the service signing key (`~/.alondra/service-keys/`), created by
the daemon on its first start. `/daemon` reports the endpoint, its relay, and whether macOS lets
the daemon send to the local network (`local_network`), checked again on each read older than two
seconds.

## Reachability

A phone on a mobile network usually sits behind a symmetric NAT, so a direct path opens only
when the Mac has a way in: a port the router maps, a forwarded port, a public IPv6 address, or no
NAT. The daemon diagnoses that from iroh's net report, a probe of the router's port mapping
protocols and its own addresses, and counts each closed device connection by the path it used.
It serves the result as `iroh.reachability` on `/daemon` and `direct_connection` on
`GET /settings`:

```json
{"verdict": "relay_only", "confirmed": false, "reasons": ["no_port_mapping", "no_ipv6"],
 "port_mapping": {"upnp": true, "nat_pmp": true, "pcp": true, "mapped": null},
 "public_ipv4": "203.0.113.7", "public_ipv6": null, "nat": "unknown",
 "port": 47811, "port_fixed": true, "lan_ip": "192.0.2.35",
 "sessions": {"lan": 0, "internet": 0, "relay": 0}}
```

`verdict` is `reachable`, `relay_only`, `checking` or `unknown`; `confirmed` says a device away
from home already connected directly while the Mac had its current public address. The daemon
keeps that in memory, so a restart clears it until the next direct session. Reasons: `local_network_denied`, `relay_off`,
`relay_disconnected`, `captive_portal`, `relay_on_same_network`, `no_udp`, `symmetric_nat`,
`router_offers_no_mapping`, `no_port_mapping`, `no_ipv6`, `port_not_fixed`. Clients word them and
read an unknown code as nothing.

`relay_off` means `relay = "off"` in `service.toml`; with `auto`, a relay not announced or connected
yet is `relay_disconnected`. `no_port_mapping` also covers a router that answers the probe of a
port mapping protocol and then refuses every mapping: a port forwarded by hand is the way in there,
and it only shows as `reachable` once a device has come in through it.
