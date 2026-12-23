# 3. Supply-chain security: audit tooling and advisory policy

- Status: Accepted
- Date: 2026-07-26

## Context

The dependency tree had never been audited. A first `cargo audit` run reported
22 advisories and 17 unmaintained/unsound warnings, and a `cargo deny` license
check failed. Some findings were live (a SCRAM CPU-exhaustion DoS in
`postgres-protocol`, endpoint DoS in `quinn-proto`, name-constraint bypasses in
`rustls-webpki`); many were transitive and fixable by a lockfile bump; a few
need breaking parent upgrades; one (`rsa`, Marvin timing) has no fixed release.
A GPL-3.0 crate (`actix-governor`) sat in the tree of a proprietary backend.

We need a repeatable supply-chain gate and a defensible policy for advisories we
cannot immediately fix, so the gate stays a live signal rather than a wall of
known-red noise that trains everyone to bypass it.

## Decision

**Adopt `cargo audit` and `cargo deny` as the supply-chain gate**, driven by the
existing `deny.toml` (advisories, licenses, sources; per-crate dependency bans
remain the job of `cargo xtask check-layers`, see ADR 0001).

**Fix everything reachable without a source change first.** Sixteen advisories
were cleared by in-semver lockfile bumps alone (`postgres-protocol`,
`quinn-proto`, `rustls-webpki` 0.103 line, `time`, `bytes`, `memmap2`, `spin`,
`rand`, `anyhow`, and others), verified by a green `cargo build --workspace` and
the existing test suites.

**Remove dead risk rather than carry it.** `actix-governor` (GPL-3.0) was an
unused dependency — the rate-limiting middleware is built directly on the
`governor` crate (MIT/Apache) — so it was deleted outright, eliminating the only
copyleft dependency. Likewise the unused RSA-OAEP key-exchange methods in the
chat encryption service (including the `rsa` private-key *decrypt* path that the
Marvin advisory concerns) were removed; the `rsa` crate remains only for
`firebase_service` signing GCS canonical requests over our own data.

**Defer the rest with written justifications, not silence.** The advisories that
require a breaking parent upgrade (`ring` via `jsonwebtoken` 8→9; `idna` via
`validator` 0.16→0.18; the `rustls-webpki` 0.101 line via the AWS SDK's rustls
0.21 stack) are recorded in `[advisories] ignore`, each with a reason and the
crate that will clear it — all scheduled for the workspace rebuild, whose
`api`/`infra` crates already use current dependencies, rather than retrofitted
into the disposable `legacy` crate. `rsa` (no fix) and the nine unmaintained
crates are ignored the same way. Each advisory is listed individually so a *new*
advisory still fails the gate.

## Options considered

- **Force the breaking upgrades into `legacy` now.** Rejected: `jsonwebtoken`
  8→9 touches token verification (an auth-critical, money-adjacent path) and
  `validator` 0.16→0.18 rewrites every DTO's validation — large, throwaway churn
  on code being deleted, with real regression risk and no test safety net.
- **Leave the advisory gate permanently red as a visible reminder.** Rejected: a
  gate that is always red for known reasons trains people to ignore it, so the
  next genuinely new and fixable advisory is missed. Documented ignores restore
  the signal while changing nothing about the underlying exposure.
- **Silence unmaintained findings with a blanket `unmaintained` policy.**
  Rejected: a per-ID ignore with a reason is auditable and still trips on the
  next new unmaintained crate; a blanket policy hides that.
- **Add an `OpenSSL`/GPL license exception to keep `cargo deny` green.**
  Rejected for GPL: a copyleft dependency is a licensing decision, not something
  to paper over — so `actix-governor` was removed instead. `ring`'s bundled
  OpenSSL clause was clarified and scoped to `ring` alone.

## Consequences

- Positive: `cargo deny check` is green (advisories, bans, licenses, sources),
  so it is once again a meaningful CI signal — the next new advisory turns it
  red.
- Positive: every accepted risk is written down with its fix path, giving an
  auditable trail for a security review.
- Negative: the deferred advisories are real exposure that persists until the
  rebuild retires the offending parents; the ignore list must be revisited as
  each context is migrated, or the acceptances silently ossify.
- Negative: the tooling (`cargo-audit`, `cargo-deny`) must be present in CI and
  on developer machines for the gate to run.
