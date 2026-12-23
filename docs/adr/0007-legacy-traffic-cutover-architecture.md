# 7. Legacy traffic-cutover architecture (Wave 0, unit C0)

- Status: Proposed — architecture ratified by the owner; execution gated on G0 traffic evidence, OQ-4 (flip authority), and G1 owner sign-off (see Open items below)
- Date: 2026-09-03

## Context

`artifacts/plans/2026-09-02-legacy-retirement-plan.md` estimates ~420 remaining sub-tasks to retire
`crates/legacy/`. Every domain finished so far (wallet, commerce, messaging, WebSocket, calls) hit
the same wall: built, but not deletable, because nothing owns how production traffic actually moves
from the legacy monolith to the new `kudicall-server`. This ADR is Wave-0 unit **C0**: ratify that
mechanism so C2 (deployment readiness) and C3 (identity/data compatibility) can build against a
fixed shape instead of guessing.

The plan's "Open questions for owner" (OQ-1 through OQ-4) frame the decision. The owner has now
answered OQ-1, OQ-2, OQ-3, OQ-6, OQ-9, and OQ-11 (2026-09-03; recorded in the published decision-log
artifact and in `artifacts/plans/2026-09-02-legacy-retirement-plan.md`'s own OQ list). This ADR
ratifies the architecture those answers imply. OQ-4 (who is authorized to flip a live money route
and approve rollback) remains open and is called out explicitly below — it gates Wave 4 execution,
not this ADR's architecture choice.

Two static evidence documents exist as of this ADR and are cited below rather than duplicated:

- `artifacts/cutover/route-ownership.md` (G0) — static route/consumer inventory. Traffic-volume
  columns are `TBD-pending-production-logs`; no gateway/load-balancer log access exists yet.
- `artifacts/cutover/feature-fate-decisions.md` (G1) — draft port/deprecate/delete recommendations
  for the plan's disputed features, awaiting the owner's actual decisions.

## Decision

**Dual-upstream, edge-owned routing with a versioned route manifest.** Legacy and the new server run
side by side as independent deployments; a single edge component decides, per route, which upstream
serves a request. No client-visible flag day; no in-process bridge inside either binary.

1. **Edge owner: Kubernetes Ingress.** The owner confirmed (OQ-1) that legacy and the new service run
   beside each other and that cutover is "managed properly through k8s" — this repo already has a
   `k8s/` manifest tree (Phase 17 work, S5) rather than a Cloudflare/edge-worker setup, so Ingress is
   the natural single owner of the route decision rather than introducing a second routing layer.
   Concretely: two `Service`/`Deployment` pairs (`kudicall-legacy`, `kudicall-server`) behind one
   Ingress, with per-path/per-rule backend selection. A named human owner for that Ingress
   configuration is still outstanding — this ADR ratifies the mechanism, not who operates it.

2. **Route manifest, not hardcoded Ingress rules.** The set of "which path goes to which upstream"
   lives in one versioned file (`k8s/route-manifest.yaml` or equivalent), generated/checked against
   the actual registered routes on both sides so a route can never silently have zero or two owners.
   C4 (Wave 4) builds the automation that renders Ingress rules from this manifest and fails closed
   if a route is unlisted. G0's route-ownership.md is the seed input; it is not yet complete (traffic
   evidence pending) and must not be treated as the final manifest.

3. **Path compatibility: edge may rewrite, not required to preserve.** The owner confirmed (OQ-2)
   the new server is not pinned to legacy's exact paths — the generated OpenAPI/Swagger spec is the
   contract mobile codes against, and a coordinated client release off the new spec is acceptable.
   Practically: prefer exposing the new server's real paths and updating clients, rather than
   building permanent alias/rewrite rules in the Ingress layer. Where a genuine compatibility alias
   is cheaper than a client release (e.g. an old app version still in the wild during the deprecation
   window), the alias is declared in the route manifest as a temporary, explicitly-dated entry — not
   silent Ingress rewrite logic that outlives its reason for existing.

4. **Mutation flips are 0/100, never partial.** A route that mutates state (writes, payments,
   webhooks) is owned by exactly one upstream at a time per the route manifest. There is no
   percentage-based traffic split on a mutating route — that would let the same logical operation be
   served by two independent, non-transactionally-coordinated writers. Read-only (`GET`) routes may
   run as a canary/shadow (new stack serves live traffic while legacy's response is compared, or
   vice versa) before their flip, since a read has no mutation-ordering hazard.

5. **One owner per webhook consumer and per background worker/scheduler, always.** Provider webhooks
   (Monnify — see below on Paystack) and scheduled/outbox workers are configured to point at exactly
   one upstream at any moment; the route manifest's mutation-ownership rule extends to these
   non-HTTP-route consumers. Never active-active. Flipping a webhook consumer or a worker is a
   deliberate manifest change, not a side effect of an HTTP route flip.

6. **WebSocket cutover is connection-level, not per-message.** An open WS connection stays pinned to
   the upstream that accepted it. A route-manifest flip affects new connections only; existing
   connections drain/reconnect against the new upstream rather than being silently re-homed
   mid-session. `/v1/ws`'s existing duplicate registration (flagged in G0) must be resolved before
   this matters in practice — see Open items.

7. **Shared, reconciled schema — not separate stores.** The owner confirmed (OQ-3) legacy and the new
   runtime share one reconciled production schema during overlap, confirming ADR 0005's
   legacy-user-UUID identity bridge. C3 builds the compatibility layer on that basis; this ADR does
   not re-litigate ADR 0005, it depends on it.

8. **Rollback never replays a committed mutation.** Because mutating routes are single-owner
   (point 4), rolling back a flip means pointing the manifest back at the previous owner — it does
   not mean replaying requests that already committed against the new owner. C4/C5 (Wave 4) build the
   observability and abort thresholds that let a rollback decision be made before enough requests
   have committed to make rollback itself risky.

9. **Soak is per-context, not global.** Each domain's cutover (per the plan's "Per-context cutover
   task template") gets its own minimum soak window before legacy code for that context is deleted.
   The actual soak durations (low-risk vs. security vs. money context) are OQ-14, not decided by this
   ADR — C0 only establishes that soak is a required gate, not optional.

10. **Payments: Monnify only.** The owner confirmed Paystack is being dropped in favor of Monnify.
    This simplifies point 5 for money routes/webhooks to a single provider dashboard rather than two,
    and means no new Paystack cutover work should be planned going forward — existing Paystack code
    in legacy is retirement-only, never extension.

## Consequences

- Positive: no client-visible flag day. Every step (points 1–6) is additive or independently
  reversible via a manifest change until a per-context legacy deletion actually happens.
- Positive: identity bridge (point 7) and auth bridge (ADR 0005) share one reconciliation instead of
  each domain inventing its own.
- Positive: money-route safety follows directly from single-ownership (point 4) — two writers for the
  same mutation is structurally impossible under this design, not just discouraged by convention.
- Negative: the route manifest becomes a new piece of infrastructure with its own correctness
  requirements (C4's job) — a manifest bug is now a way to misroute traffic, so C4's acceptance
  criteria (route-contract tests against the edge) are load-bearing, not optional polish.
- Negative: this ADR cannot itself authorize a cutover. It fixes the mechanism; C2 still has to build
  the actual deployment readiness (drain timeouts, restore drill, real metrics), C3 still has to build
  the identity compatibility code, and Wave 4 still needs G0's real traffic evidence and OQ-4's
  flip-authority answer before a single production route actually moves.

## Open items (block Wave 4 execution, not this ADR)

- **OQ-4 — flip authority and rollback approval.** Who is authorized to flip a live money route,
  webhook consumer, scheduler, or WS writer, and who approves rollback after a mutation has already
  committed. Narrowed by the Paystack→Monnify decision to a single provider dashboard, but the
  authority question itself is unanswered. **No money-route flip may happen under this ADR until
  OQ-4 is answered.**
- **G0 traffic evidence.** `artifacts/cutover/route-ownership.md` has every traffic-evidence cell
  marked `TBD-pending-production-logs`. Its analysis was run against a stale branch for the calls
  domain specifically (corrected in place — see that document's branch caveat) and has not been
  re-verified against `dev` section-by-section beyond calls. Real gateway/load-balancer logs, mobile
  release data, and provider webhook configuration remain owner/ops-gated.
- **G1 feature-fate sign-off.** `artifacts/cutover/feature-fate-decisions.md` contains
  evidence-grounded recommendations, not owner decisions. Several features recommended for port
  (loyalty) or flagged as needing a retain/retire call (food detection, which separately blocks plan
  unit D19) still need the owner's actual answer.
- **Named human owner for the Ingress/route-manifest configuration.** OQ-1 answered the mechanism
  (k8s) but not who operates it day to day.
- **Duplicate `ws_route` registration.** Flagged in G0; should be fixed (it is a static, evidence-free
  fix — see the plan's dead/orphan retirement bucket) before WS connection-level cutover (point 6) is
  built, so there is exactly one WS route to reason about.

## Options considered

- **Big-bang cutover (delete legacy, deploy new server, flip DNS).** Rejected: no rollback path, no
  per-context soak, and every domain would need to be simultaneously complete — directly contradicts
  the plan's own finding that per-domain build effort was never the actual blocker.
- **In-process bridge (new server proxies to legacy, or vice versa, for unbuilt routes).** Rejected:
  makes one binary a runtime dependency of the other, defeats the "one deployable `kudicall-server`"
  end state, and adds a proxy hop's worth of new failure modes to every unmigrated route.
  Edge-owned routing keeps the two binaries fully independent.
- **Percentage-based traffic splitting on mutating routes.** Rejected (see Decision point 4): two
  independent writers for the same logical mutation is precisely the hazard this plan exists to
  avoid on a system that moves real money.
- **Separate, unreconciled databases during overlap.** Rejected by OQ-3's answer; would require every
  domain to build its own reconciliation instead of sharing one identity bridge.
