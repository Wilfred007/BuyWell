//! The ledger property suite: the five statements that must hold after *any*
//! sequence of operations the domain accepts.
//!
//! Example tests check the cases someone thought of. These check the cases
//! nobody thought of — which is where money bugs live, because the arithmetic
//! is obviously right until an ordering nobody tried makes it wrong.
//!
//! | Property | Statement |
//! |---|---|
//! | balance | every recorded transaction has debits equal to credits |
//! | conservation | the system-wide raw signed sum is exactly zero |
//! | snapshot | every account's cached balance equals recomputation from entries |
//! | non-negative | no user wallet or escrow account ever holds a negative balance |
//! | compensation | applying a transaction and then its reversal restores every balance |
//!
//! # Rejections are part of the test
//!
//! Generated operations are deliberately allowed to be invalid — overdrafts,
//! zero amounts, fees above gross. A rejected operation must leave the ledger
//! *exactly* as it was, so these properties quantify over whatever the domain
//! accepted, with rejections silently skipped. A property that only ever saw
//! valid input would not test the interesting half.
//!
//! No database, no clock, no randomness beyond the generator: the whole suite
//! runs in milliseconds.

use chrono::{DateTime, Utc};
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, UserId,
};
use proptest::prelude::*;
use rust_decimal::Decimal;

use crate::error::DomainError;
use crate::wallet::service::withdrawal::{PayoutDestination, PayoutFailureReason, Withdrawal};
use crate::wallet::service::{escrow, transfer};
use crate::wallet::test_support::InMemoryLedger;
use crate::wallet::value_object::{InitiatedVia, LedgerAccountKind};

/// How many user wallets the generated ledger has.
const WALLETS: usize = 3;

/// The upper bound on a generated amount, in units of 10⁻⁴ naira: ₦5,000.
const MAX_UNITS: i64 = 50_000_000;

fn fixed_now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
        .expect("fixed test instant parses")
        .with_timezone(&Utc)
}

/// One generated ledger operation.
///
/// Wallet references are indices into the fixed account population, so a
/// generated sequence always names accounts that exist — the interesting
/// failures are arithmetic, not typos.
#[derive(Debug, Clone)]
enum LedgerOp {
    /// Money enters from the payment gateway.
    Fund { to: usize, units: i64 },
    /// Money moves between two user wallets.
    Transfer { from: usize, to: usize, units: i64 },
    /// A purchase: buyer debited, escrow and revenue credited.
    Purchase {
        buyer: usize,
        gross_units: i64,
        fee_units: i64,
    },
    /// Escrow released to a seller.
    Release { seller: usize, units: i64 },
    /// A withdrawal that settles: wallet debited, settlement credited.
    WithdrawSettled {
        from: usize,
        units: i64,
        fee_units: i64,
    },
    /// A withdrawal the provider rejects: the pending debit is archived.
    WithdrawFailed { from: usize, units: i64 },
    /// Compensate the `n`th posted transaction applied so far.
    Reverse { nth: usize },
}

fn units_strategy() -> impl Strategy<Value = i64> {
    prop_oneof![
        // Boundaries that have historically been where money is lost.
        3 => Just(0),
        3 => Just(1),
        1 => Just(MAX_UNITS),
        13 => 0i64..=MAX_UNITS,
    ]
}

fn op_strategy() -> impl Strategy<Value = LedgerOp> {
    prop_oneof![
        4 => (0..WALLETS, units_strategy()).prop_map(|(to, units)| LedgerOp::Fund { to, units }),
        4 => (0..WALLETS, 0..WALLETS, units_strategy())
            .prop_map(|(from, to, units)| LedgerOp::Transfer { from, to, units }),
        3 => (0..WALLETS, units_strategy(), units_strategy())
            .prop_map(|(buyer, gross_units, fee_units)| LedgerOp::Purchase {
                buyer,
                gross_units,
                fee_units,
            }),
        3 => (0..WALLETS, units_strategy())
            .prop_map(|(seller, units)| LedgerOp::Release { seller, units }),
        3 => (0..WALLETS, units_strategy(), units_strategy())
            .prop_map(|(from, units, fee_units)| LedgerOp::WithdrawSettled {
                from,
                units,
                fee_units,
            }),
        2 => (0..WALLETS, units_strategy())
            .prop_map(|(from, units)| LedgerOp::WithdrawFailed { from, units }),
        2 => (0usize..32).prop_map(|nth| LedgerOp::Reverse { nth }),
    ]
}

fn ops_strategy(max: usize) -> impl Strategy<Value = Vec<LedgerOp>> {
    prop::collection::vec(op_strategy(), 1..max)
}

/// The fixed account population every generated sequence runs against: three
/// user wallets plus one of each platform account.
struct Harness {
    ledger: InMemoryLedger,
    wallets: Vec<LedgerAccountId>,
    owners: Vec<UserId>,
    escrow: LedgerAccountId,
    revenue: LedgerAccountId,
    gateway: LedgerAccountId,
    settlement: LedgerAccountId,
    now: DateTime<Utc>,
}

impl Harness {
    fn new() -> Self {
        let now = fixed_now();
        let mut ledger = InMemoryLedger::new(now);
        let owners: Vec<UserId> = (0..WALLETS).map(|_| UserId::generate()).collect();
        let wallets = owners
            .iter()
            .map(|owner| ledger.open_user_wallet(*owner, Currency::Ngn))
            .collect();
        let escrow = ledger
            .open_platform_account(LedgerAccountKind::Escrow, Currency::Ngn)
            .expect("escrow is a platform kind");
        let revenue = ledger
            .open_platform_account(LedgerAccountKind::PlatformRevenue, Currency::Ngn)
            .expect("revenue is a platform kind");
        let gateway = ledger
            .open_platform_account(LedgerAccountKind::PaymentGateway, Currency::Ngn)
            .expect("gateway is a platform kind");
        let settlement = ledger
            .open_platform_account(LedgerAccountKind::SettlementBank, Currency::Ngn)
            .expect("settlement is a platform kind");

        Self {
            ledger,
            wallets,
            owners,
            escrow,
            revenue,
            gateway,
            settlement,
            now,
        }
    }

    fn money(units: i64) -> Money {
        Money::new(
            Decimal::from_i128_with_scale(units as i128, 4),
            Currency::Ngn,
        )
        .expect("scale 4 is within the money bound")
    }

    fn account(&self, id: LedgerAccountId) -> &crate::wallet::entity::LedgerAccount {
        self.ledger
            .account(id)
            .expect("account was opened by new()")
    }

    /// Apply one generated operation. `Err` means the domain refused it, which
    /// is an expected outcome and leaves the ledger untouched.
    fn apply(&mut self, op: &LedgerOp) -> Result<(), DomainError> {
        match *op {
            LedgerOp::Fund { to, units } => {
                let draft = transfer::build(
                    self.account(self.gateway),
                    self.account(self.wallets[to]),
                    Self::money(units),
                    InitiatedVia::Webhook,
                )?;
                let tx = draft.post(LedgerTransactionId::generate(), self.now)?;
                self.ledger.apply(&tx)
            }
            LedgerOp::Transfer { from, to, units } => {
                let draft = transfer::build(
                    self.account(self.wallets[from]),
                    self.account(self.wallets[to]),
                    Self::money(units),
                    InitiatedVia::Api,
                )?;
                let tx = draft.post(LedgerTransactionId::generate(), self.now)?;
                self.ledger.apply(&tx)
            }
            LedgerOp::Purchase {
                buyer,
                gross_units,
                fee_units,
            } => {
                let draft = escrow::build_purchase(
                    self.account(self.wallets[buyer]),
                    self.account(self.escrow),
                    self.account(self.revenue),
                    Self::money(gross_units),
                    Self::money(fee_units),
                    InitiatedVia::Api,
                )?;
                let tx = draft.post(LedgerTransactionId::generate(), self.now)?;
                self.ledger.apply(&tx)
            }
            LedgerOp::Release { seller, units } => {
                let draft = escrow::build_release(
                    self.account(self.escrow),
                    self.account(self.wallets[seller]),
                    Self::money(units),
                    InitiatedVia::Api,
                )?;
                let tx = draft.post(LedgerTransactionId::generate(), self.now)?;
                self.ledger.apply(&tx)
            }
            LedgerOp::WithdrawSettled {
                from,
                units,
                fee_units,
            } => {
                let requested = Withdrawal::request(
                    self.owners[from],
                    Self::money(units),
                    Self::money(fee_units),
                    IdempotencyKey::generate(),
                )?;
                let (debited, mut tx) = requested.debit(
                    self.account(self.wallets[from]),
                    self.account(self.settlement),
                    self.account(self.revenue),
                    LedgerTransactionId::generate(),
                    self.now,
                )?;
                let (dispatched, _instruction) = debited.enqueue(destination());
                // Settle before applying: the in-memory ledger folds a
                // transaction once, at apply time, where the real system inserts
                // the entries and posts them separately. The arithmetic under
                // test is identical, and this still runs the whole typestate.
                dispatched.settle(&mut tx, "PROPTEST", self.now)?;
                self.ledger.apply(&tx)
            }
            LedgerOp::WithdrawFailed { from, units } => {
                let requested = Withdrawal::request(
                    self.owners[from],
                    Self::money(units),
                    Money::zero(Currency::Ngn),
                    IdempotencyKey::generate(),
                )?;
                let (debited, mut tx) = requested.debit(
                    self.account(self.wallets[from]),
                    self.account(self.settlement),
                    self.account(self.revenue),
                    LedgerTransactionId::generate(),
                    self.now,
                )?;
                let (dispatched, _instruction) = debited.enqueue(destination());
                let failed = dispatched.fail(PayoutFailureReason::Rejected);
                failed.compensate(&mut tx, self.now)?;
                // Archived: recorded, moves nothing.
                self.ledger.apply(&tx)
            }
            LedgerOp::Reverse { nth } => {
                let posted: Vec<_> = self
                    .ledger
                    .transactions()
                    .iter()
                    .filter(|t| t.is_posted())
                    .cloned()
                    .collect();
                if posted.is_empty() {
                    return Ok(());
                }
                let original = &posted[nth % posted.len()];
                let reversal = original
                    .reverse()?
                    .post(LedgerTransactionId::generate(), self.now)?;
                self.ledger.apply(&reversal)
            }
        }
    }

    /// Apply a whole sequence, ignoring refusals.
    fn apply_all(&mut self, ops: &[LedgerOp]) {
        for op in ops {
            // A refusal is a valid outcome and leaves the ledger untouched, so
            // the properties below hold over whatever was accepted. Not a
            // discarded Result in the "never silently drop an error" sense: rejection is the
            // point, and it is asserted directly in test_support's unit tests.
            let _outcome: Result<(), DomainError> = self.apply(op);
        }
    }

    fn balances(&self) -> Vec<(LedgerAccountId, Money)> {
        self.ledger
            .accounts()
            .map(|a| {
                (
                    a.id(),
                    self.ledger.balance(a.id()).expect("account was opened"),
                )
            })
            .collect()
    }
}

fn destination() -> PayoutDestination {
    PayoutDestination::new("058", "0123456789").expect("fixed valid destination")
}

/// Guards against the whole suite passing vacuously.
///
/// Every property above tolerates refusals, which means a generator that only
/// ever produced invalid operations would satisfy all five while testing
/// nothing. This asserts the generator actually moves money: over a sample of
/// sequences, most runs post transactions and wallets end up funded.
#[test]
fn the_generator_produces_ledgers_that_actually_move_money() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let strategy = ops_strategy(40);

    let mut runs_with_movement = 0;
    let mut total_posted = 0usize;
    for _ in 0..64 {
        let ops = strategy
            .new_tree(&mut runner)
            .expect("the strategy generates a value")
            .current();
        let mut harness = Harness::new();
        harness.apply_all(&ops);

        let posted = harness
            .ledger
            .transactions()
            .iter()
            .filter(|t| t.is_posted())
            .count();
        total_posted += posted;
        if posted > 0 {
            runs_with_movement += 1;
        }
    }

    assert!(
        runs_with_movement >= 48,
        "only {runs_with_movement}/64 generated sequences moved money — the properties would be near-vacuous"
    );
    assert!(
        total_posted >= 200,
        "only {total_posted} transactions posted across 64 sequences — too little exercise"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Every transaction that reached the ledger balances.
    ///
    /// The constructor is supposed to make an unbalanced one impossible; this
    /// says so over arbitrary sequences, including reversals of reversals and
    /// the multi-leg purchase and withdrawal shapes.
    #[test]
    fn every_recorded_transaction_balances(ops in ops_strategy(40)) {
        let mut harness = Harness::new();
        harness.apply_all(&ops);

        for tx in harness.ledger.transactions() {
            let debits = tx.total_debits().expect("legs were validated at construction");
            let credits = tx.total_credits().expect("legs were validated at construction");
            prop_assert_eq!(debits, credits, "transaction {} does not balance", tx.id());
        }
    }

    /// Money is conserved: the system-wide raw signed sum is exactly zero.
    ///
    /// The single most important statement in the codebase. If it ever fails,
    /// money was created or destroyed by an operation sequence — and the
    /// shrunk counterexample names the sequence.
    #[test]
    fn money_is_conserved(ops in ops_strategy(40)) {
        let mut harness = Harness::new();
        harness.apply_all(&ops);

        prop_assert_eq!(
            harness.ledger.signed_sum(Currency::Ngn).expect("amounts share a currency"),
            Money::zero(Currency::Ngn)
        );
    }

    /// Every snapshot equals recomputation from entries.
    ///
    /// This is the property that catches snapshot drift — the failure mode that
    /// rots homegrown ledgers, and the one a nightly reconciliation job asserts
    /// against production for the same reason.
    #[test]
    fn snapshots_equal_recomputation(ops in ops_strategy(40)) {
        let mut harness = Harness::new();
        harness.apply_all(&ops);

        for account in harness.ledger.accounts() {
            let cached = harness.ledger.balance(account.id()).expect("account exists");
            let recomputed = harness.ledger.recompute(account.id()).expect("account exists");
            prop_assert_eq!(
                cached,
                recomputed,
                "snapshot drifted from entries on account {}",
                account.id()
            );
        }
    }

    /// No user wallet or escrow account is ever negative.
    ///
    /// Whatever the ordering, and however many operations were refused along the
    /// way, nobody spends money they do not have and no escrow releases more
    /// than it was given.
    #[test]
    fn wallets_and_escrow_never_go_negative(ops in ops_strategy(40)) {
        let mut harness = Harness::new();
        harness.apply_all(&ops);

        for account in harness.ledger.accounts() {
            if account.may_go_negative() {
                continue;
            }
            let balance = harness.ledger.balance(account.id()).expect("account exists");
            prop_assert!(
                !balance.is_negative(),
                "{} account {} went negative: {}",
                account.kind(),
                account.id(),
                balance
            );
        }
    }

    /// Compensating a transaction returns every account to its prior balance.
    ///
    /// This is what makes refunds safe: the correction is exact, and the
    /// original stays in the journal rather than being edited away.
    #[test]
    fn compensation_restores_every_balance(
        ops in ops_strategy(24),
        from in 0..WALLETS,
        to in 0..WALLETS,
        units in 1i64..=MAX_UNITS,
    ) {
        let mut harness = Harness::new();
        harness.apply_all(&ops);

        // Guarantee the movement can actually happen, so the property is not
        // trivially satisfied by a rejected transfer.
        prop_assume!(from != to);
        let funding = LedgerOp::Fund { to: from, units };
        prop_assume!(harness.apply(&funding).is_ok());

        let before = harness.balances();

        let tx = match transfer::build(
            harness.account(harness.wallets[from]),
            harness.account(harness.wallets[to]),
            Harness::money(units),
            InitiatedVia::Api,
        ) {
            Ok(draft) => draft.post(LedgerTransactionId::generate(), harness.now).expect("legs balance"),
            Err(_) => return Ok(()),
        };
        prop_assume!(harness.ledger.apply(&tx).is_ok());

        let reversal = tx
            .reverse()
            .expect("a posted transaction can be reversed")
            .post(LedgerTransactionId::generate(), harness.now)
            .expect("a flipped set still balances");
        harness.ledger.apply(&reversal).expect("a reversal restores prior balances, so nothing goes negative");

        prop_assert_eq!(harness.balances(), before);
    }
}
