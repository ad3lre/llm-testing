# Asterisk (Phase 2)

Configuration for Asterisk 22+ used once the voice loop is proven. The container
is commented out in `docker-compose.yml` (profile `telephony`) until then.

Flow:

```
Inbound Call → Stasis App (luma) → External Media → AudioStream Adapter → Voice Pipeline
```

Files:

- `ari.conf` — ARI user/password used by `luma-telephony`.
- `pjsip.conf` — Peoplefone SIP trunk + endpoint config.
- `extensions.conf` — dialplan routing inbound DID into the `luma` Stasis app.

Peoplefone validation sequence: echo test → outbound call → inbound DID → full AI call.
