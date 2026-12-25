# The local API

Which requests the daemon answers on this Mac.

## Which requests need a signature
<!-- section: local-api.requests-overview explains: local-api.requests -->

Alondra's own programs on this Mac reach the daemon without signing, as long as they address this Mac
itself: `localhost` or a loopback address. A request under any other name, or one a proxy forwarded,
is not one of them and needs the signature of a paired device. One that names no paired device is
refused from its headers, before the daemon reads its body. One that names a paired device is
answered only when that device signed exactly this request, at most two minutes ago, and it was not
answered before.
