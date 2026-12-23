# kudicall-server — Kubernetes manifests (P17-08)

Deploys `crates/server` (the composition-root binary; see the repo-root
`Dockerfile`). Nothing here has been applied to a real cluster — these are
reviewed-but-unexercised manifests, written against the P17-02 image and the
P17-09 migration-Job design.

## Files

| File | What |
|---|---|
| `configmap.yaml` | Non-secret `Config` settings (`crates/server/src/config/mod.rs`) |
| `secret.example.yaml` | **Template only** — every real secret key `Config` needs, placeholder values. Never applied as-is; see below |
| `migration-job.yaml` | Runs `kudicall-server migrate` once, before the Deployment rolls (P17-09) |
| `deployment.yaml` | The server: 2+ replicas, probes, resources, restrictive `securityContext` |
| `service.yaml` | ClusterIP, port 80 → container port 8080 |
| `hpa.yaml` | CPU-based autoscaling, floor matches the Deployment's replica count |
| `pdb.yaml` | Keeps at least one replica up during voluntary disruption |
| `servicemonitor.yaml` | Prometheus Operator CRD — scrapes `/metrics`. Inert without the Operator installed |
| `grafana-dashboard-configmap.yaml` | The dashboard below, wrapped for the Grafana Helm chart's sidecar auto-discovery. Inert without that sidecar |
| `grafana-dashboard-kudicall-server.json` | The dashboard itself — also importable standalone via Grafana's UI |
| `kustomization.yaml` | Bundles everything except the Secret (see below) |

## Before applying anything

Two placeholders appear throughout and must be replaced first:

- `REPLACE_WITH_IMAGE_REF:REPLACE_WITH_IMAGE_TAG` in `deployment.yaml` and
  `migration-job.yaml` — there is no registry push / image-tagging pipeline
  yet, so this is set by hand today. **Keep the tag identical in both
  files** — the Job must run the exact migrations embedded in the image the
  Deployment is about to roll out, never an older or newer one.
- Every `REPLACE_WITH_*` value in `configmap.yaml` (environment-specific,
  non-secret identifiers) and every `changeme` value in `secret.example.yaml`
  (real credentials — kept short and low-entropy on purpose, see that file's
  header comment). `SecretString::validated` rejects any secret still
 containing `changeme` at boot, so a forgotten one fails
  loudly instead of running with a fake key — but a *non-secret* placeholder
  left in `configmap.yaml` will not be caught the same way and can boot
  successfully with nonsense config, so check that file by hand too.

**Generate the real Secret out-of-band** — copy `secret.example.yaml`,
replace every value, and either apply it directly
(`kubectl apply -f secret.local.yaml`, keep that file out of git) or feed it
through your actual secret manager (sealed-secrets, external-secrets, Vault).
`secret.example.yaml` itself is never listed in `kustomization.yaml` for
exactly this reason — nothing should ever `kubectl apply -k` it by accident.

## Deploy order — the part that actually matters

The migration Job **must complete successfully before the Deployment's pod
template changes roll out**. This is the entire reason P17-09 exists: the
server no longer migrates itself on boot (see `crates/server/src/db.rs`'s
module docs), and a pod that boots against a schema behind its embedded
migrations fails fast (`DbError::SchemaBehind`) rather than serving. Applying
everything at once via `kubectl apply -k k8s/` does **not** guarantee this
ordering — a Deployment update can roll before the Job finishes.

```bash
kubectl apply -f configmap.yaml
kubectl apply -f your-real-secret.yaml   # never secret.example.yaml

# The Job name is fixed — delete a prior run before re-applying, or give
# this rollout's Job a unique name (kustomize nameSuffix, once a CI
# pipeline templates that per build — not built yet).
kubectl delete job/kudicall-server-migrate --ignore-not-found
kubectl apply -f migration-job.yaml
kubectl wait --for=condition=complete job/kudicall-server-migrate --timeout=300s

kubectl apply -f deployment.yaml -f service.yaml -f hpa.yaml -f pdb.yaml
```

If the Job fails, **do not proceed to the Deployment step** — read
`docs/RUNBOOK.md`'s "Boot failure" entry (`SchemaBehind` / `Dirty`) for what
to do next. A `Dirty` result needs a human before anything retries.

## Environments (P17-12)

`artifacts/KUDICALL_BACKEND_ARCHITECTURE_REFERENCE.md` §8.6 defines three:
`development` (local, Docker Compose — not this directory's concern),
`staging` (Kubernetes, provider *sandbox* keys, otherwise production-shaped),
`production`. `configmap.yaml`'s `ENVIRONMENT` key selects which one a
deployment considers itself: `Config::build`
(`crates/server/src/config/mod.rs`) refuses to boot if `PAYSTACK_SECRET_KEY`
starts with `sk_live_` and `ENVIRONMENT` is not exactly `"production"` — the
boot-time assertion this file's original description asked for, closing the
"tested with real money" failure mode that already happened once. Unset
defaults to `development` (the most restrictive reading, not the most
permissive), but `configmap.yaml` deliberately ships an invalid placeholder
rather than leaving the key unset or defaulted, so a forgotten value fails
loudly at boot instead of silently running as `development`.

**This directory is one deployment's manifests, written production-shaped —
not a base + overlays (staging/production) kustomize structure.** Standing
up staging today means a second copy of `configmap.yaml` /
`secret.example.yaml` with `ENVIRONMENT: "staging"` and Paystack/Monnify
*sandbox* keys instead of live ones — the real sandbox credential values are
owner-supplied (P0-08 in `artifacts/PLAN_AND_PROGRESS.md`; no test in this
codebase calls a real provider). A proper `k8s/base/` +
`k8s/overlays/{staging,production}/` kustomize split is a reasonable next
step once there's a second real environment to point it at, but wasn't built
speculatively here.

## Grafana dashboard (P17-14)

Two rows, deliberately asymmetric:

1. **HTTP / service health** — request rate, 5xx error rate, p50/p95/p99
   latency, requests by status code. Built from the only two metrics that
   exist today: `kudicall_http_requests_total` and
   `kudicall_http_requests_duration_seconds` (`crates/server/src/http.rs`'s
   `build_metrics`, via `actix-web-prom`).
2. **Ledger health** — a text panel, not queries. The architecture
   reference's own framing (§8.7): *"An infra dashboard showing green while
   reconciliation drifts is the failure mode to design against."* The metrics
   this row needs (outbox depth/age, reconciliation drift, payout success
   rate, ledger imbalance count, negative-balance count) don't exist —
   they're O4/reconciliation work (P9-01..06, not started). Building panels
   against metric names that were never emitted would show "No data", which
   reads as "all clear" to anyone glancing at it — worse than the row openly
   saying "not instrumented yet." Fill this row in when O4 ships, confirming
   the real metric names it registers first (the text panel proposes names,
   explicitly not yet real).

Assumes the Prometheus Operator (`servicemonitor.yaml`) and the Grafana Helm
chart's dashboard sidecar (`grafana-dashboard-configmap.yaml`'s
`grafana_dashboard: "1"` label) — neither is installed by anything in this
repo. If your cluster uses a different Prometheus/Grafana setup, the
standalone `grafana-dashboard-kudicall-server.json` still imports through
Grafana's UI on its own; the ConfigMap wrapper and ServiceMonitor are just
one specific (common) automation path.

## What this does not cover yet

- **No Ingress / TLS termination** — P17-10 (Cloudflare Full-Strict, Origin
  CA, Authenticated Origin Pulls) is separate and unstarted; this Service is
  cluster-internal only.
- **`terminationGracePeriodSeconds: 30`** in `deployment.yaml` is k8s's
  default stated explicitly, not a value informed by real drain behaviour —
  P17-07 (graceful shutdown, outbox drain, WS session close) hasn't shipped.
- **Resource requests/limits are a starting point**, not measured — P17-14's
  Grafana dashboards are what should inform a real number.
- **No registry / image-tagging pipeline** — image refs are filled in by
  hand until one exists.
- **No staging overlay** — see "Environments" above.
