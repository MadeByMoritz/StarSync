# StarSync repository instructions

## Scope and status

- `PLAN.md` is a proposal. No companion, desktop service, network protocol,
  portal integration or device pairing is implemented.
- Preserve user changes; do not create product code, keys, signing assets,
  companion release infrastructure or a license as part of preparation.

## Network and device safety

- Network parsing stays outside the compositor. Do not add an unauthenticated
  listener, mandatory cloud/account, telemetry or persistent ADB TCP service.
- Pairing, clipboard, notifications, files, screen/audio, camera, remote input
  and unlock are separate sensitive capabilities requiring explicit consent
  and revocation.
- Treat all network/Android data as untrusted. Limit size/time/rate, validate
  paths and never execute received files. Never log keys or private content.
- Lock, suspend, logout, crash or disconnect must stop sharing and release all
  captured input. Never inject input into a locked session.
- Do not test on real devices, networks or services without explicit
  authorization.

## Integration and references

- Protocol, Android toolchain, Orbit portals, Rust and Orbit Kit are undecided.
  Do not portray candidate algorithms or frameworks as implemented choices.
- [Orbit](https://github.com/MadeByMoritz/orbit),
  [Orbit Kit](https://github.com/MadeByMoritz/orbit/tree/main/crates/orbit-kit)
  and [Styleguide-for-all](https://github.com/MadeByMoritz/Styleguide-for-all)
  are read-only. Orbit Kit is an unpublished workspace crate requiring API
  and license review. Styleguide-for-all is private; never edit, push or open
  a PR there without explicit prior approval.
- KDE Connect and scrcpy are inspiration only; do not copy code/assets before
  license and attribution review.
- Keep accessibility, lock privacy and visible stop behavior in every
  capability's acceptance criteria. No license is to be inferred.
