# 5. Cutting over from legacy authentication to the new identity stack (slice E2)

- Status: Proposed — blocked on Phase 0
- Date: 2026-07-29

## Context

Two authentication systems now run side by side:

- The **new identity stack** (`common`/`domain`/`app`/`infra`/`api`/`server`, slices A/B/D) is production-grade — phone→OTP login, short-lived access tokens with rotating refresh, session revocation, and `Authorized<P>` RBAC — but it serves only `/v1/auth/*` and `/me`. It runs against its own isolated schema (locally, `kudicall-pg`).
- The **legacy monolith** (`kudicall-backend`, the `legacy` crate) is a standalone binary that serves the entire product — wallet, chat, orders, calls. Its `middleware/auth.rs` calls `JwtService::validate_token` on every protected request, gating **43 handlers across 54 files**. It authenticates all real traffic today.

Slice **E1** (branch `fix/legacy-q13-otp-backdoor`, commits `c1811f5`/`887d07a`/`a5aeaa1`/`5a6eee2`, merged onto the identity stack) removed the live Q-13 OTP backdoor but **deliberately kept the legacy auth stack functional**, because deleting it would return 401 for the whole monolith. Slice **E2** is the cutover that eventually retires legacy auth.

Two facts shape the strategy:

1. **The JWTs are wire-compatible.** Legacy `JwtService` and the new `Hs256TokenIssuer` both sign **HS256** with claims `{ sub, role, iat, exp }` (`sub` = user id as a string). Given the same `JWT_SECRET`, legacy `JwtService::validate_token` will verify a new-stack access token's signature and deserialise its claims. The only value mismatch is the role vocabulary: legacy gates on `role == "user"` / `"admin"`; the new stack issues `"buyer"` / `"seller"`.
2. **The blocker is identity, not cryptography.** A legacy token's `sub` is the **legacy** `users.id`; a new-stack token's `sub` is the **new** `users.id`. These are different tables (the legacy production database vs. the new stack's isolated schema), with different ids for the same person. A cryptographically-valid new-stack token therefore resolves to **no row** in the legacy monolith's `users`/wallet/order tables. Reconciling the two `users` tables is a **Phase 0** data concern (it needs P0-01 client sign-off and the P0-03 archive first); the new stack's `add_users` migration says as much in its own comment.

## Decision

Cut over with **expand/contract** and a **shared-secret JWT bridge**. Commit the mechanism now; defer the one genuinely open question — how the two `users` tables are reconciled — to Phase 0, with a recommendation. **E2 as a phase delivers steps 1–5 below; the final deletion of the verify path rides Phase 16 ("`legacy` reaches zero"), not E2.**

Mechanism (committed):

1. **One signing key.** Both stacks read the same `JWT_SECRET` and pin HS256. This is already true in code; E2 makes it an explicit deployment invariant.
2. **Claim/role alignment.** The claim shape is already identical. Reconcile the role vocabulary: either the bridge translates legacy `"user"` ⇄ new `"buyer"/"seller"`, or legacy's role gate is widened to accept the new roles. Documented, not silent.
3. **Expand (additive, non-breaking).** `legacy/middleware/auth.rs` is taught to **also** accept new-stack access tokens (dual-verify), while legacy keeps minting its own tokens during the overlap. Nothing is deleted; nothing breaks.
4. **Flip clients.** The mobile app migrates from legacy `/auth/*` to the new `/v1/auth/*`. Both work during the overlap window.
5. **Contract-1.** Once no client mints legacy tokens, delete the legacy **minting** surface: `routes/auth.rs` user routes and the OTP/login half of `auth_service.rs`.
6. **Contract-2 (Phase 16).** Delete the legacy **verify** surface (`jwt_service.rs`, the `middleware/auth.rs` auth transform) only after every one of the 43 handlers has moved to the new stack. Until then legacy verify must stay — now dual-verifying new-stack tokens.

**Steps 1–3 are implemented** (plan unit C3): `middleware/auth.rs::resolve_principal` accepts
`"user"` (legacy), `"buyer"`/`"seller"` (new-stack), and `"admin"` (both stacks already agree on
this role string), covered by unit tests in the same file and by
`crates/legacy/tests/jwt_bridge_contract.rs`, which proves a hand-encoded new-stack-shaped token
verifies end-to-end under legacy's `JwtService`. Steps 4–6 remain future work exactly as described
below; this does not change the Status line or the Blocked-on consequence — the users-table
reconciliation crux is still gated on Phase 0.

Deferred to Phase 0 — the crux, **users-table reconciliation** — with a recommendation. Options for making a new-stack token resolve against legacy data:

- **(A) Adopt legacy user ids.** The new `users` table uses the legacy `users.id` as its primary key; the new schema's users are seeded from the P0-03 archive preserving ids. A new-stack token's `sub` then resolves directly against legacy (and rebuilt) data, with no translation layer. **Recommended** — it introduces no permanent per-request mapping and ties naturally to the Phase-0 archive→rebuild that the money phases (5–9) already require.
- **(B) Id-mapping table.** Maintain a `new_id ⇄ legacy_id` map and translate on every bridged request. Rejected as the target: it adds per-request lookup latency and a translation layer that never cleanly retires.
- **(C) Unify the databases.** Point the new stack at a single migrated schema. This is effectively the **end state** the money phases build toward; (A) is how user identity is carried into it, not a competing option.

Recommendation: **(A)**, executed as part of the Phase-0 archive→rebuild, so that `new users.id == legacy users.id` for the same person. The final call is the owner's, gated on P0-01/P0-03.

## Consequences

- Positive: **no authentication outage.** Every step is additive or reversible until the deletes; a bad step is caught before any client or data is affected.
- Positive: the money-phase rebuild and the auth cutover **share one reconciliation**, rather than each doing its own user-identity migration.
- Positive: the cryptographic bridge is nearly free (identical claims, one shared secret). The real cost is data reconciliation, which is surfaced as an explicit owner/Phase-0 decision instead of being smuggled into a code change.
- Negative: E2 **cannot** "delete the legacy auth stack" in one slice. The verify path — and the 43 handlers riding it — retire only at Phase 16. E2 = steps 1–5.
- Negative: there is a **dual-verify overlap window** in which legacy accepts both token kinds. It is bounded and removed at Contract-1/2.
- Blocked-on: **P0-01** (client sign-off), **P0-03** (archive), and the owner's reconciliation decision. Admin auth is a separate concern — E1 left legacy admin login fail-closed, and new-stack admin auth (email + password + OTP) is its own slice, independent of E2.

## Options considered (cutover shape)

- **Big-bang delete and swap.** Rejected: it 401s the entire monolith the moment the legacy verify path is removed, with no rollback and no gradual client migration.
- **Keep two parallel auth systems indefinitely.** Rejected: two token issuers, two `users` tables, and permanent reconciliation drift — precisely the fragmentation the restructure exists to remove.
- **Bridge via an id-mapping table rather than adopting ids.** Rejected as the target end-state (see option B): it makes the translation layer permanent.
