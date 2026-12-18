# StarSync project plan

## Status and vision

**Planning only. Implemented product features: none.** No Android companion,
desktop session service, protocol, pairing or Orbit portal integration is
implemented. No product license has been selected.

StarSync is the optional Android-to-PinkStarOS device integration. It should
support user-controlled pairing and useful local features without a vendor
account, cloud dependency or Android root. Network parsing belongs in an
isolated user/session service, never in the Orbit compositor. MTP remains
available without the companion.

## Feature status

**Planned MVP**

- Per-device display name/icon, online/battery state, diagnostics, QR pairing,
  capability permissions and immediate revocation.
- Notifications with user filtering, reply/dismiss where supported, and
  privacy protection while desktop is locked.
- Clipboard text and images only after opt-in; enforce size limits and loop
  prevention; do not automatically transfer sensitive content.
- Two-way file/link sharing with explicit recipient confirmation, safe path
  handling, conflict checks, checksum, progress, cancellation and no automatic
  execution.
- Ring-device, media control, battery and connection quality. Optional photo
  backup through Android SAF/MediaStore only after explicit selection.
- Discovery could use mDNS/BLE for discovery and Wi-Fi/USB as data transport.
  Protocol choice is not final. QR pairing should authenticate both public
  keys; TLS 1.3/mTLS or QUIC, versioned CBOR and capability negotiation are
  candidates requiring threat review, not approved design decisions.
- Store device keys in Android Keystore and an appropriate desktop secret
  service after platform and recovery review. Apply replay protection,
  timeouts, rate/size limits and redacted logs.

**Optional, later and individually gated**

- Screen mirroring through Android MediaProjection, hardware encoding when
  available, visible Android foreground service, explicit session approval
  and a visible desktop stop control. Audio capture only where Android permits.
- Remote touch only through explicitly enabled Android Accessibility Service;
  never bypass protected, banking or DRM windows.
- ADB/scrcpy integration only for explicitly authorized USB or wireless
  debugging; no permanently open ADB TCP port.
- Windowed/scaled/rotatable mirroring, recording, bitrate/FPS and audio
  controls after resource/privacy review.
- Cross-device mouse/keyboard via Orbit InputCapture/libei with monitor edge,
  release, local escape and emergency stop.
- Phone as touchpad/keyboard via RemoteDesktop/libei only after separate
  consent; never inject input into a locked session.
- Camera as webcam via PipeWire/V4L2; microphone requires separate permission.
- Call display/mute or optional HFP after Android role/vendor limits are known.
- Device-key challenge unlock only after the user has first logged in with a
  password; one-time nonce, expiry/replay resistance, user confirmation, and
  unlock delegated solely to the lock process. Disabled by default unless
  separately approved.

**Already implemented**

- No StarSync feature exists. Orbit's current portals, MTP and notification
  components are separate existing projects, not StarSync functionality.

## Components and interfaces

| Component | Role | Interface/boundary |
|---|---|---|
| Android companion (optional) | Permission requests, pairing, notification/file/media features | Android APIs/roles; no root; signed distribution not yet designed |
| Desktop session service | Pairing, network protocol, device state and transfers | Isolated process; network parser outside compositor |
| Pairing/key store | Authenticate device, rotate/revoke identity | QR is bootstrap only; persistent keys protected; exact protocol undecided |
| Transfer manager | Validate paths, size, hash, conflicts, progress and cancellation | No automatic execution; destination confirmed |
| Orbit adapters (future) | Notifications, ScreenCast, RemoteDesktop, InputCapture and panel state | Versioned portal APIs, visible approval/status/stop |
| Android media adapter (optional) | Projection, codec, SAF/MediaStore, Camera/Audio | Platform permission and visible foreground status |

On disconnect, crash, lock, suspend, logout or monitor hotplug, stop sensitive
sharing, release captured input and synthesize release for every pressed key or
button. The format, transport, service IPC and compatibility negotiation remain
open.

## Prerequisites and dependencies

- PinkStarOS/Orbit portal contracts for notifications, ScreenCast,
  RemoteDesktop and InputCapture; version/capability negotiation required.
- Android API level, supported manufacturer/version matrix, companion
  distribution/signing process and permission UX.
- Threat model for pairing, key storage, network interfaces and all optional
  capabilities before protocol implementation.
- MTP/USB flows and existing Orbit ownership boundaries documented; MTP must
  work without companion installation.
- Rust desktop service and an Android implementation language/toolchain are
  not selected by this preparation. No network/protocol crate has been
  approved.
- Orbit Kit is a `publish = false` source-workspace crate and is not the
  network service. Its UI integration and license require separate review.
- Review licenses of KDE Connect, scrcpy, Android dependencies and any
  referenced code before reuse; no license is selected here.

## Security and privacy boundaries

- Pairing proves both device identities; QR discovery alone is not trust.
  Users can revoke a device and each capability independently.
- No account, mandatory cloud, telemetry, Android root, persistent ADB listener
  or unauthenticated network listener.
- Least-privilege bind/listen behavior; show local network exposure and stop
  services when unused. Authenticate and authorize every message.
- Enforce message/frame/file size, rate, timeout and memory limits. Validate
  paths against traversal/symlink attacks, use safe temporary files and never
  execute received content.
- Clipboard, notifications, screen, camera, microphone, input, unlock and
  backup content are sensitive: explicit per-feature opt-in, lock-aware
  suppression and revocation.
- No desktop remote input while locked. Visible sharing status and immediate
  stop are mandatory. Disconnect/crash releases all input.
- Redact private text, filenames, pairing data and keys from logs. No content
  preview on lock screen.

## Failure handling

Handle QR replay, wrong key, unpaired device, revoked key, unsupported
capability/version, TLS/QUIC failure, mDNS spoofing, Wi-Fi change, USB
disconnect, Android Doze/background restriction, permission denied, process
crash, lock/suspend/logout, monitor hotplug, malformed CBOR, oversized frame,
path traversal, full disk, conflicting file, checksum mismatch, partial
transfer, clipboard loop, stuck input, screen/audio capture denial and battery
or thermal limit. Fail closed; stop capture, delete incomplete temporary
files safely, release all input, report whether any data was written and offer
retry/cancel. Never say a transfer or revocation succeeded without confirmation.

## Accessibility

Pairing, permission management, transfer status, revocation and stop actions
must work via keyboard and screen reader, use DE/EN, high contrast and scalable
text, and not rely on color alone. QR pairing needs a code/text alternative.
Mirroring controls require keyboard access and clear focus; emergency stop
must remain reachable even if the device view is hidden.

## Inspiration and references

- [KDE Connect](https://kdeconnect.kde.org/) — device integration concepts.
- [scrcpy](https://github.com/Genymobile/scrcpy) — explicit Android display/control concepts; no code/license reuse implied.
- [Android MediaProjection](https://developer.android.com/media/grow/media-projection) — screen-capture permission model.
- [Orbit](https://github.com/MadeByMoritz/orbit) / [Orbit Kit](https://github.com/MadeByMoritz/orbit/tree/main/crates/orbit-kit) — read-only portal/UI references.
- [Styleguide-for-all](https://github.com/MadeByMoritz/Styleguide-for-all) — read-only and private.

## Delivery phases

1. **Threat/interface design:** security review, permission matrix, pairing
   model, protocol/API versions and revoke/lock lifecycle.
2. **Pairing MVP:** local pairing, device list, status and revocation with
   simulated clients; no sensitive data transfer.
3. **Basic features:** notifications and user-confirmed files with test
   clients, size/path/checksum/cancellation tests.
4. **Portal integration:** clipboard, ScreenCast and RemoteDesktop/InputCapture
   as separately consented features with lock/disconnect stop tests.
5. **Optional Android/release:** companion signing/distribution, manufacturer
   matrix, fuzzing, security/privacy review and licenses.

No phase beyond documentation has started here.

## Open decisions

- Android minimum/API support, language, distribution channel and signer.
- Discovery/data transports and protocol (TLS/mTLS vs QUIC, CBOR schema).
- Desktop secret service, key backup/recovery and trust/re-pair policy.
- Service lifecycle, firewall behavior and network interface exposure.
- MVP notification/file subset and Android vendor-specific limitations.
- Orbit portal contract versions and UI ownership.
- Whether mirroring, input, camera, call controls, ADB or challenge unlock are
  in scope at all; each remains optional and disabled until approved.

## Acceptance criteria

- [ ] Pairing authenticates both peers; wrong key, replay, revoked peer and unsupported version are rejected.
- [ ] Permission can be granted/revoked independently for each capability and takes effect immediately.
- [ ] Tests cover Android Doze, screen off, background limits, Wi-Fi change, USB disconnect, reconnect, multiple devices and process restart.
- [ ] Fuzz/property tests cover handshake/CBOR, path validation, limits, malformed frames and cancellation.
- [ ] File transfer rejects traversal/symlink escape, unexpected overwrite, checksum mismatch and full-disk writes; reports partial state accurately.
- [ ] Lock, suspend, logout, crash and monitor hotplug stop capture/input and release all held keys/buttons.
- [ ] Screen/audio/input sharing is visibly active with a reachable stop control; no remote input while locked.
- [ ] Notifications and clipboard content are hidden on lock and never sent without explicit opt-in.
- [ ] MTP continues to function without the companion; no persistent ADB TCP listener exists.
- [ ] DE/EN, keyboard-only, screen-reader, QR alternative, high contrast and scaling pass review.
- [ ] Privacy notice, companion signing/distribution, license inventory and support policy are approved before release.
