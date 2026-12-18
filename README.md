# StarSync

StarSync is the planned Android-device integration for PinkStarOS. The
proposal covers optional pairing, file exchange and notifications, with
mirroring and cross-device input as later, separately permission-gated work.

**Status: planning only.** No desktop service, Android companion, protocol or
Orbit portal integration is implemented. No product license has been selected.

- [Project plan, threat boundaries and acceptance criteria](PLAN.md)
- [Repository-specific working instructions](AGENTS.md)
- [Orbit desktop and portal reference](https://github.com/MadeByMoritz/orbit) — read-only
- [Orbit Kit source](https://github.com/MadeByMoritz/orbit/tree/main/crates/orbit-kit) — read-only; optional UI integration is undecided
- [Styleguide-for-all](https://github.com/MadeByMoritz/Styleguide-for-all) — read-only; currently private

StarSync must not require an account, cloud service or Android root. MTP must
remain usable without the companion; each sensitive capability is separately
authorized and revocable.
