# 1. Hexagonal layering with a Cargo workspace

- Status: Accepted
- Date: 2026-07-23

## Context

The backend began as a single ~108k-line crate laid out in a Rails/Express
style: `handlers` → `services` → `models`, with no enforced boundaries. Business
rules, SQL, HTTP concerns, and provider calls were interleaved in the same
files. This made the money-handling code — the part that must be correct —
impossible to test in isolation and easy to break: a service could open a
database transaction, call an external HTTP API inside it, and return an
`HttpResponse`, all in one function.

We are rebuilding the system as a set of bounded contexts with a strict
dependency direction, so that the domain rules are pure, testable without any
infrastructure, and cannot be contaminated by framework or I/O concerns.

## Decision

Adopt a hexagonal (ports-and-adapters) architecture expressed as a Cargo
workspace of six crates, with dependencies pointing **inward** only:

| Crate | Responsibility | May depend on |
|---|---|---|
| `common` | Money, currency, IDs, time, base errors | (nothing internal) |
| `domain` | Entities, value objects, invariants, ports (traits) | `common` |
| `app` | Use cases, orchestration, transaction boundaries | `common`, `domain` |
| `infra` | Adapters: Postgres, provider clients, Redis, crypto | `common`, `domain` |
| `api` | Actix routes, DTOs, extractors, error→HTTP, OpenAPI | `common`, `domain`, `app` |
| `server` | The binary. Composition root that wires it together | all of the above |

Ports are traits declared in `domain`; adapters implement them in `infra` and
are injected as `Arc<dyn Trait>`. `domain` performs zero I/O — it depends on no
async runtime, no `sqlx`, no `actix`, no `reqwest`, and no `redis`. The
consequence we care about most: `cargo test -p kudicall-domain` runs with no
database, no network, and no Docker.

The existing code is moved wholesale into a `legacy` crate — a holding pen that
may only ever *lose* code as each context is extracted into the new crates.

## Enforcement

The dependency table is enforced mechanically by `cargo xtask check-layers`,
which reads `cargo metadata` and fails if any crate's transitive dependency
closure contains a forbidden crate. `cargo-deny` was considered for this but
cannot express per-crate bans — it bans a crate from the whole graph — so it is
used only for advisories, licenses, and sources.

## Options considered

- **Keep the single crate, enforce layering by convention.** Rejected: the
  historical codebase shows convention alone does not hold under delivery
  pressure; nothing stopped a handler from running SQL.
- **Split into crates but let `domain` depend on `sqlx` for its row types.**
  Rejected: it re-couples the rules to the database and reintroduces the
  untestable core we are trying to remove.
- **Migrate to a different web framework (e.g. Axum) at the same time.**
  Rejected: staying on Actix-Web is a separate, already-made decision; bundling
  a framework migration into the restructure multiplies risk.

## Consequences

- Positive: the domain is pure and fast to test; I/O is swappable behind ports;
  a violation of the layering fails locally and in CI rather than at review.
- Positive: each bounded context has one obvious home, so files are found
  without searching.
- Negative: more crates and more boilerplate (Cargo manifests, `mod.rs` trees,
  `From`/`TryFrom` conversions at boundaries).
- Negative: the `legacy` crate coexists with the new crates until every context
  is migrated; during that window two styles live side by side.
