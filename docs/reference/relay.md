# The relay

## Room for signed requests
<!-- section: relay.request-capacity-overview explains: relay.request-capacity -->

The relay is the server between the phone and the Mac. It remembers each signed request it accepted
for as long as that request could be sent again, and refuses a second copy. Each account has room for
4096 of them, shared by its devices, so an account that fills its room leaves the others theirs. The
time and the signature of a request are checked before the record that all accounts share is touched,
so a forged request never holds it. A time far outside any real clock is refused as a clock out of
step, like any other time too far from the relay's.
