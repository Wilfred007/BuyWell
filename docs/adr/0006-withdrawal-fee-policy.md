# 6. Withdrawal fee: a flat, configured amount charged on top

- Status: Accepted
- Date: 2026-08-09

## Context

`WithdrawFunds` is the only money movement in which the platform charges its own
customer. Transfers carry no fee, and `PayFromWallet` takes one as a caller
supplied amount, so both shipped without this question being settled. Withdrawal
cannot: the fee is part of the transaction it debits, and the ledger entries
cannot be written without knowing it.

Three things had to be decided, and none of them is an engineering choice.

**How much.** The historical implementation charges a flat ₦10, hardcoded twice
as an `f64` (`crates/legacy/src/handlers/wallet_handler.rs:577` and `:671`) with
the comment "Flat fee for now (e.g. N10 as seen in UI)". So there is already a
live, user-visible price, whatever its representation.

**On top, or deducted.** The historical implementation pays out the requested
amount and debits `amount + fee` (`:688`). A user asking to withdraw ₦1,000
receives ₦1,000 and their wallet loses ₦1,010.

**What happens to a fraction of a kobo.** A percentage fee on an arbitrary amount
does not land on a whole minor unit. Somebody keeps the remainder, and leaving
that to a rounding mode makes it an accident rather than a decision.

A fourth question surfaced while answering the first three. The historical
implementation lets loyalty points offset the withdrawal fee at 1 point = ₦1
(`crates/legacy/src/services/loyalty_service.rs:26`), with that rate recorded
only in a source comment. `WithdrawFunds` has no concept of points.

## Decision

**The fee is a flat ₦10, read from configuration with no default.** A missing fee
configuration fails the boot, in the same way a missing secret does; it is never
silently zero. Because it is configuration, changing the price is an environment
change and not a deployment.

**The fee is charged on top of the requested amount.** Withdrawing ₦1,000 sends
₦1,000 to the bank and debits ₦1,010 from the wallet. The sufficiency check is
against `amount + fee`, not `amount`.

**No rounding remainder can arise**, because a flat fee produces no fraction. The
rule is recorded here for the day the fee becomes a percentage: compute the fee,
round it half-up to a whole minor unit, and debit `amount + rounded_fee`. The
same rounded number then appears on the debit leg and on the platform-revenue
leg, so the transaction balances exactly and there is no remainder to allocate to
anyone. This is a second reason to prefer charging on top: deriving the payout as
`amount − fee%` is what creates a remainder in the first place.

**Loyalty points do not participate in withdrawal.** Points paying fees becomes
its own slice, with an explicit and documented conversion rate.

## Consequences

**The price does not change at cutover.** This slice replaces the machinery — a
double-entry ledger, an idempotency key, a payout that leaves the transaction —
while leaving the number users already see untouched. If withdrawal complaints
move after cutover, that signal is attributable to the rewrite instead of being
confounded with a repricing. Repricing remains available as a separate,
deliberate act.

**No `f64` survives.** The fee becomes `common::Money`, and the `10.0` literals
disappear with the legacy handler. The historical representation is the exact
defect class this rebuild exists to prevent.

**Users lose the ability to pay withdrawal fees with points**, from the moment
the new path serves `/v1/wallet/withdraw`. This is a real functional regression
and it is accepted knowingly. Carrying the behaviour forward would commit the
ledger to a 1:1 points-to-naira rate whose only record is a code comment —
points and naira are different units and the conversion
must be explicit and rate-documented. Whoever owns the mobile client should be
told before cutover rather than after.

**The fee may be below cost, and we cannot tell from here.** Nothing in the
repository records what Monnify charges per NIP disbursement: not the adapter,
not `Config`, not `.env.example`. If their per-transfer charge exceeds ₦10 the
platform loses money on every withdrawal. That figure lives in the merchant
agreement. This does not block the implementation — the fee is configuration, so
correcting it costs an environment change — but it should be checked before the
new path carries production traffic.

**Fee-on-top means a withdrawal can fail on the fee alone.** A user with exactly
₦1,000 who asks to withdraw ₦1,000 is refused for insufficient funds. That is
correct and matches today's behaviour, but the client should say so in terms of
the total rather than reporting a bare insufficient-balance error against the
amount the user typed.

## Alternatives considered

**A percentage fee with a floor and a cap** (e.g. 1%, min ₦10, max ₦100). Scales
with amount and is the more usual shape for a payments business. Rejected for
now only because it changes every existing user's price on the same day the
payout stack is replaced; the rounding rule above exists so that this can be
adopted later without reopening the question.

**Deducting the fee from the requested amount.** Rejected: it silently changes
the outcome of every withdrawal at cutover, and it reintroduces the remainder
problem as soon as the fee stops being flat.

**Carrying the points discount forward for parity.** Rejected: see above.
