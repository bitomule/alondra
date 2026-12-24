# The relay

## What one account may ask of the relay
<!-- section: relay.account-limits-overview explains: relay.account-limits -->

Every account shares the relay, so each one has limits: how many Macs, paired devices and ids it
holds, how many phones it keeps without a pairing, and how often it may change stored state or
send a push to Apple. Past a limit only what is new is refused. An account keeps what it has and
can always remove a device or a Mac it holds. Writing state to disk does not stop the relay from
answering other requests.
