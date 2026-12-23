# 2. Secret handling: fail-fast validation, redaction, and zeroization

- Status: Accepted
- Date: 2026-07-26

## Context

The historical codebase leaked secrets in three ways. Missing environment
variables fell back to hardcoded defaults — `jwt_secret` defaulted to
`"super_secret_key_change_in_production"`, `paystack_secret_key` to
`"sk_test_your_paystack_secret_key"` — so a misconfigured deploy booted with a
publicly known signing key instead of failing. Secret-bearing config structs
derived `Debug`, so any `{:?}` log line disclosed every key, database password,
and private key they held. And secret strings were plain `String`s whose bytes
lingered in freed heap pages after drop.

We need one deliberate way to carry a secret through the system such that it
cannot be defaulted, cannot be logged, and does not outlive its owner in memory.

## Decision

**Fail closed at boot.** Secrets are read through a validating constructor that
rejects a missing value, a value shorter than 16 characters, or one containing a
placeholder marker (`change_in_production`, `your_`, `replace_with`, `devkey`,
`devsecret`, `sk_test_your`, `changeme`, `example`). A misconfigured process
refuses to start rather than running insecure. This lives as
`common::SecretString::validated(name, raw)`; the setting's name appears in the
error, the value never does. The seven required secrets in the legacy
`Config::from_env()` (JWT, Termii, Paystack, LiveKit key/secret, Monnify
key/secret) were routed through an equivalent dependency-free `required_secret`
helper so the running app inherits the same guarantee before the rewrite lands.

**Redact on `Debug`.** `common::SecretString` renders as
`SecretString([REDACTED])` and deliberately implements no `Display`, no
`Serialize`, and no `Deref`; the inner value is reachable only through
`expose_secret()`, a call that stands out in review. The legacy `Config`
sub-structs, which cannot depend on `common`, instead carry hand-written `Debug`
impls that print every non-secret field and substitute `[REDACTED]` for each
secret (including the database and Redis URLs, which embed credentials).

**Zeroize on drop.** `SecretString` derives `Zeroize` and `ZeroizeOnDrop` from
the `zeroize` crate, so the inner bytes are scrubbed when the value is dropped
and do not survive in a freed page, a core dump, or swap.

## Options considered

- **A defaulted secret with a loud startup warning.** Rejected: warnings are
  missed, and the failure mode (running with a known key) is catastrophic for a
  system that signs money-bearing tokens. Failing closed is the only safe
  default.
- **Hand-rolled `Drop` that zeroes the `String` instead of the `zeroize` crate.**
  Rejected: a plain zeroing loop is elided by the optimizer, giving a false sense
  of safety. `zeroize` uses volatile writes and fences that the compiler may not
 remove. This is a new third-party dependency; it is from the
  RustCrypto org, tiny, and pulls in no async runtime.
- **Use `SecretString` inside the `legacy` crate too.** Rejected: `legacy` is a
  shrinking holding pen that is intentionally kept free of new internal
  dependencies. Manual redacting `Debug` impls give the same guarantee there
  with no dependency edge.

## Consequences

- Positive: a secret cannot be defaulted, printed, or serialized by accident;
  the type system and the boot check enforce it rather than reviewer vigilance.
- Positive: memory-scrubbing adds defense in depth for the highest-value secrets
  (signing keys, provider keys) at negligible cost.
- Negative: two mechanisms exist during the migration — `SecretString` in the
  new crates, manual `Debug` impls in `legacy` — which must be kept in step
  until `legacy` is gone.
- Negative: `expose_secret()` is a widening point; its call sites must stay few
  and close to where the secret is actually used, which is a review discipline,
  not a compiler guarantee.
