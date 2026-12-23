<!-- Target `dev`, never `main` (a human opens release PRs to `main`). Keep under ~400 changed lines. -->

## What and why

<!-- What this change does and, more importantly, WHY. The diff shows what; explain the reason. -->

Closes #

## Money-touching?  yes / no

<!-- If NO, delete this section. If YES, every box must be checked and true. -->

- [ ] No `f64`/`f32` on any money path (structs, signatures, intermediates, test fixtures, DTOs)
- [ ] No `as` cast on a monetary value — `Money::to_minor_units()` only
- [ ] No `UPDATE`/`DELETE` on `ledger_entries`; no direct write to a balance column
- [ ] No external HTTP call inside an open DB transaction (uses the `outbox`)
- [ ] Money-mutating endpoints take the `Idempotent` extractor
- [ ] Every ledger transaction balances, with a test asserting it
- [ ] Multi-row locks use canonical (sorted-ID) ordering
- [ ] Rounding is half-up at every boundary; no truncation
- [ ] Money serialises as JSON strings, not numbers
- [ ] A **property** test covers the new behaviour, not just an example

## Migration?  yes / no

<!-- If NO, delete. If YES: -->

- [ ] No modification to an already-applied migration; this is a new forward migration
- [ ] Backwards-compatible with currently-deployed code (expand/contract)
- [ ] Money columns are `NUMERIC(20,4)` — never `DOUBLE PRECISION`/`FLOAT8`/`MONEY`
- [ ] Index on a populated table uses `CONCURRENTLY` (own migration, `lock_timeout` set)
- [ ] `cargo sqlx prepare --workspace` run and `.sqlx/` committed

## Security

- [ ] No hardcoded secret/key/token — not even a test one
- [ ] No security check disabled at runtime
- [ ] New route is inside an auth scope, or is genuinely public and said so above
- [ ] No sensitive data (JWT, `Authorization`, BVN/NIN, card, webhook body) logged above `debug`

## Definition of done

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` — no new `allow`
- [ ] `cargo test --workspace` — **run**, not assumed
- [ ] `cargo sqlx prepare --workspace --check` (if queries changed)
- [ ] Every new public item has a doc comment
- [ ] Every new handler has a complete `#[utoipa::path]` in exactly one document
- [ ] Every new DTO derives `ToSchema` with descriptions and examples
- [ ] New behaviour has tests; fixed bugs have regression tests
- [ ] On a feature branch (not `main`/`dev`); commit carries no tool attribution or co-author trailer
