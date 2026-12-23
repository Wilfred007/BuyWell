# 4. Hardening the legacy edge ahead of the rewrite

- Status: Accepted
- Date: 2026-07-26

## Context

The `legacy` crate will be dismantled context by context (ADR 0001), but it is
the code running in production today. A security audit of its request edge found
live holes that cannot wait for the rewrite: webhook signature checks that could
be switched off at runtime and compared non-constant-time; CORS configured with
a wildcard origin; JWTs validated without pinning the algorithm; secrets written
to logs; unauthenticated diagnostic endpoints that dumped and deleted push
tokens; and OTP delivery failures that fell back to accepting a fixed code.

We need these closed in `legacy` now, while accepting that the *correct*,
structural versions of some of them belong to the new crates. This ADR records
what was hardened in place and what was deliberately deferred, so the stopgaps
are not mistaken for the final design.

## Decision

Harden the edge in `legacy` with the smallest change that closes each hole, and
push the structural work to the rebuild:

- **Webhook signatures.** The runtime `SKIP_PAYSTACK_SIGNATURE_VERIFICATION` and
  `SKIP_MONNIFY_SIGNATURE_VERIFICATION` env bypasses were removed entirely, and
  comparison now uses constant-time `mac.verify_slice` over the raw request
  bytes (never a re-serialized parse). The plan's compile-time
  `#[cfg(feature = ...)]` bypass is the model for the *new* infra webhook
  adapters; for disposable legacy, removing the bypass outright is strictly
  safer.
- **CORS.** `allow_any_origin()` was replaced with an explicit
  `CORS_ALLOWED_ORIGINS` allowlist. With the variable unset the server boots but
  admits no browser origin, rather than admitting all of them.
- **JWT algorithm.** Validation pins the algorithm explicitly
  (`Validation::new(Algorithm::HS256)`), rejecting algorithm-confusion and
  `alg: none` attacks. Token *lifetime and rotation* are not addressed here.
- **Secret logging.** Log statements emitting password hashes and OTP codes were
  removed.
- **Diagnostic endpoints.** `GET /v1/diagnostic/check-tokens` and
  `DELETE /v1/diagnostic/delete-tokens` — registered outside any auth scope, one
  disclosing VoIP/FCM tokens and one deleting them by prefix — were deleted
  outright, not given authentication.
- **OTP delivery.** The `"123456"` fallbacks that accepted a fixed code when
  Termii delivery failed were removed, so a delivery failure now fails closed.

## Deferred to the identity rewrite (Phase 10)

These are recorded so they are not forgotten and not retrofitted into `legacy`:

- **Token lifetime and rotation.** Today there is one long-lived token (default
  ~8 days) with no refresh token, rotation, reuse detection, or revocation.
  Shortening the access token without a refresh mechanism would break clients, so
  the whole scheme is rebuilt in the new identity stack against a migration.
- **Real OTP verification (Q-13).** The legacy verify paths still accept a set of
  hardcoded default codes and contain no real code comparison — the genuine
  verification logic is absent/commented out. Removing the accept-path without
  first building real, database-backed verification would break all SMS/email
  login, so it is scheduled for the identity rewrite. This is the one item left
  knowingly open in `legacy`.
  **Resolved 2026-07-29 (slice E1).** The default-token accept paths were removed;
  user phone login and the email flows now use their real Termii / stored-code
  verification, `generate_otp` emits a real random code, admin OTP login is
  fail-closed, and the seeded default admin credential is neutralised. The full
  retirement of the legacy auth stack is the separate cutover in ADR 0005 (E2).
- **RBAC and an `Authorized<P>` extractor.** Authorization is a single
  `role == "admin"` string check today; role-based permissions and a
  compile-time-enforced authorization extractor are built fresh in `domain` and
  `api`.

## Options considered

- **Feature-gate the webhook bypass instead of removing it.** Chosen for the new
  adapters, rejected for legacy: there is no reason to keep any bypass path in
  code that is being deleted.
- **Authenticate the diagnostic endpoints instead of deleting them.** Rejected:
  they exist only for debugging and expose push tokens; deletion removes the
  surface entirely.
- **Fix the OTP accept-path now.** Rejected: there is no real verification to
  fall back to, so removing the accepted default codes without building
  verification first would lock every user out. Deferred with the accept-path
  documented (Q-13).

## Consequences

- Positive: the live, exploitable holes (bypassable webhooks, wildcard CORS,
  algorithm confusion, token-dumping endpoints, magic OTP codes) are closed in
  the running system now, not after the multi-phase rewrite.
- Positive: the boundary between stopgap and final design is written down, so
  the legacy hardening is not mistaken for the target architecture.
- Negative: one known weakness (the Q-13 OTP accept-path) remains in `legacy`
  until the identity rewrite, because closing it safely requires building its
  replacement first.
- Negative: some hardening is done twice — once as a legacy stopgap, once
  properly in the new crates — which is the accepted cost of not freezing the
  running system while it is rebuilt.
