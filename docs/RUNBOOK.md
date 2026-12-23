# RUNBOOK

What to do when something pages. One entry per alert condition that actually
exists today — this is a skeleton (P9-10) and grows as alerting lands
(P9-07 correlation IDs, P9-08 Prometheus metrics/alerts, P9-09 Sentry, O4
reconciliation alerting). An entry with no real alert wired to it yet is
still here so the format is established before the volume arrives.

Each entry: what the signal means, how to tell if it's real, what to do.

---

## Readiness probe failing (`GET /health/ready` returning 503)

**What it means:** the process is up but `SELECT 1` against the database
pool failed. An orchestrator polling this endpoint stops routing traffic to
the instance — this is expected, safe behavior, not itself the incident.

**Not the same as liveness failing.** `/health/live` performs no I/O; if
that is also failing, the process itself is wedged or dead — see below
instead.

**How to tell if it's real:**
1. Check whether this is one instance or all instances. One instance with
   the rest healthy is more likely a local connection issue (pool
   exhaustion, a bad network path from that node); all instances failing
   together points at the database itself.
2. Check the database is reachable independently
   (`psql "$DATABASE_URL" -c 'select 1'` from a host with equivalent
   network access).
3. Check recent deploys/migrations — a migration that took a long lock, or
   a bad `DATABASE_URL` in a new rollout, both present this way.

**What to do:**
- Database unreachable or down: this is a database incident, not an
  application bug — engage database on-call / provider status page.
- Single instance only: restart that instance; if it recurs, cordon it and
  investigate the connection pool (`crates/server/src/db.rs`) for exhaustion.
- Recent deploy: roll back.

---

## Liveness probe failing (`GET /health/live` not responding, or the process is being killed/restarted repeatedly)

**What it means:** `/health/live` does no I/O by design
— if it is failing, the process itself cannot serve any request, not just a
downstream dependency. An orchestrator will kill and restart the pod on
this signal.

**How to tell if it's real:** check for a crash loop (`kubectl get pods` /
equivalent — restart count climbing) versus a one-off restart. A single
restart with a stable count after is usually a transient scheduling event,
not an incident.

**What to do:**
- Crash loop: pull logs from the previous container instance
  (`kubectl logs --previous` or equivalent) — this is almost always a boot
  failure. Config fails fast on a missing/placeholder secret
  or a bad migration on startup; the log line at the point of the
  `panic`/`unwrap`/config error names which.
- Stable after one restart: no action; note it if it recurs on the same
  node (points at node-level resource pressure, not the application).

---

## Boot failure (process exits immediately, never reaches "starting server on")

**What it means:** `Config` fails fast (no secret may have
a default), or `build_pool` (`crates/server/src/db.rs`) found the schema is
not fully caught up with the migrations this binary was compiled against.
This fires before either health endpoint exists to be probed, so it surfaces
as the rollout never becoming ready, not as a 503.

**Since P17-09, the server never migrates itself.** A pod boot only
*checks*: it fails loudly (`DbError::SchemaBehind`) if a migration it knows
about was never applied, or (`DbError::Dirty`) if a previous migration
failed partway through and was left unrolled-back. Applying migrations is a
separate step — the pre-rollout Job runs `kudicall-server migrate` (the same
binary, a subcommand, reusing the same embedded migration set — see
`db.rs`'s module docs) exactly once, before the new pods start. This is what
makes expand/contract real rather than a convention: every migration must be
safe to run underneath the *previous* generation of pods, because that Job
runs while they are still serving.

**How to tell if it's real:** always real — this is not a flaky signal. The
process prints the specific error to stderr before exiting:
- `DATABASE_URL must be set` / a `SecretError` — a config problem.
- `database schema is behind: migration <version> has not been applied...`
  — the pre-rollout migration Job did not run, or ran against the wrong
  database, before this rollout started.
- `database schema is dirty: migration <version> failed partway through...`
  — a previous `kudicall-server migrate` run failed mid-migration.

**What to do:**
- Missing/placeholder secret: fix the environment for that deployment
  target; this is not a code bug.
- `SchemaBehind`: do **not** restart the pod hoping it self-heals — it
  never will, by design. Confirm the migration Job ran and succeeded for
  this rollout (check the Job's logs/status), then re-run it if it did not.
- `Dirty`: stop. This needs a human to inspect `_sqlx_migrations` and the
  partially-applied migration's SQL before anything retries — the same care
 as any other schema incident. Do not run `migrate` again
  until the dirty row's migration has been resolved by hand.

---

## Ledger consistency check found a violation (Sentry: "ledger consistency check: N violation(s)"; metric `kudicall_ledger_imbalance_count` > 0)

**What it means:** the hourly internal consistency job
(`kudicall_infra::postgres::wallet::run_consistency_check`, P9-06) found a
row in one of three checks that the schema's own constraints are supposed to
make unreachable through any normal write path:

- **Unbalanced posted transaction** — a `posted` transaction whose legs don't
  sum to zero. The `ledger_entries_balance` deferred constraint trigger
  should refuse this at commit.
- **Snapshot drift** — a `ledger_balance_snapshots` row that disagrees with
  a fresh fold over `ledger_entries` (the `ledger_balance()` SQL function).
  A bug in `apply_snapshots` (`crates/app/src/wallet/shared.rs`), or any
  write that touched the snapshot outside that path.
- **Negative protected balance** — a `user_wallet` or `escrow` account
  holding a negative balance. The `ledger_balance_snapshots_non_negative`
  trigger should refuse this.

Because all three are meant to be **impossible**, this is never routine —
unlike a probe flapping under load, there is no "expected" rate above zero.

**How to tell if it's real:** always real. The Sentry event and the
structured `tracing::error!` log line both carry the per-check counts
(`unbalanced_transactions`, `drifted_snapshots`, `negative_balances`), so the
which-check answer doesn't require re-running anything by hand. A failure to
even run the check (a `sqlx::Error` — connection lost, query timeout) pages
identically and is logged as "internal ledger consistency check failed to
run", not silently retried and forgotten.

**What to do:**
- Do not attempt to "fix" the numbers directly — `ledger_entries` is
  immutable by rule (`DO INSTEAD NOTHING` on `UPDATE`/`DELETE`) and must stay
  that way even during an incident. A correction is a new compensating entry,
  never an edit to history.
- Unbalanced/negative: treat as a live financial discrepancy. Identify the
  transaction/account via the logged id, trace which write path produced it
  (recent deploy? a migration that touched `ledger_entries` or its
  triggers? direct `psql` access?), and get a human with ledger context
  before writing anything.
- Drift only, transaction itself balances: usually a snapshot-application bug
  rather than lost money — `ledger_entries` (the source of truth) may still
  be correct even though the cache disagrees. Still page-worthy: the
  *spendable balance* callers see comes from the snapshot, not a live fold.
- Once understood, the query result set (not just the count) is the starting
  point for the fix — re-run the specific check function directly against
  production (read-only) to get the full row list before making any change.

---

## Template for new entries

```
## <Alert name> (`<what fires it>`)

**What it means:**

**How to tell if it's real:**

**What to do:**
```
