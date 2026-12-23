# syntax=docker/dockerfile:1
#
# Production image for `kudicall-server` (crates/server), the composition-root
# binary of the KudiCall backend.
#
# WHY THIS BUILD DOES NOT COVER THE WHOLE REPO TREE
# --------------------------------------------------
# The repo root is a Cargo workspace whose members are crates/{common, domain,
# app, infra, api, server} and xtask. `crates/legacy` is a separate concern:
# it is its OWN workspace root with its own Cargo.toml/Cargo.lock, explicitly
# excluded from the root workspace (`exclude = ["crates/legacy"]`). Cargo
# unifies feature flags across one workspace, and legacy's sqlx `bigdecimal`
# feature collides with the new crates' `rust_decimal` if both ever end up in
# the same dependency graph (see the root Cargo.toml comment —
# one decimal crate, never two). Building legacy here would not
# just be wasted time, it would risk resurrecting that collision. `.dockerignore`
# excludes `crates/legacy/` entirely, and this Dockerfile only ever builds the
# `kudicall-server` package via `cargo build -p kudicall-server`, which pulls
# in only the six new-stack crates through path dependencies. Legacy is retired
# on its own timeline (Phase 16) and ships, if at all, as a separate image.
#
# SQLX OFFLINE BUILD
# -------------------
# No database is reachable (or needed) at image build time. Every query! /
# query_as! / query_scalar! call site has a committed cache entry under
# crates/{infra,server}/.sqlx/, checked into git for exactly this reason. The
# builder stage copies those directories and sets SQLX_OFFLINE=true so sqlx's
# macros type-check against the cache instead of a live connection.
#
# SECRETS
# -------
# This image bakes in no secret, credential, or default for one. Every value
# crates/server/src/config/mod.rs::Config::from_env() requires (DATABASE_URL,
# JWT_SECRET, TERMII_API_KEY, PAYSTACK_SECRET_KEY, ADMIN_PASSWORD, and the
# rest) is read from the process environment at container start and the
# process fails fast — before binding a socket — if any required one is
# absent. Supply them via your orchestrator's
# secret mechanism (Kubernetes Secret, ECS task definition secrets, etc.),
# never via `ENV` or `ARG` in this file.

# ---------------------------------------------------------------------------
# Stage: chef — pinned Rust 1.97.1 (bookworm) with cargo-chef preinstalled.
# Used as the common base for both the dependency-recipe planner and the
# actual builder so the two stages share an identical toolchain.
# ---------------------------------------------------------------------------
FROM lukemathwalker/cargo-chef:0.1.77-rust-1.97.1-bookworm@sha256:1689f62cfaa6603480356923cb5966544b2dd6ea523e30486bee4f149965d5bc AS chef
WORKDIR /app

# aws-lc-rs (pulled in transitively by aws-sdk-s3, for R2 storage) builds a
# vendored C crypto library from source and needs cmake + a C compiler; gcc is
# already in the base rust image, cmake is not.
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake \
    && rm -rf /var/lib/apt/lists/*

# ---------------------------------------------------------------------------
# Stage: planner — compute the cargo-chef dependency recipe from the full
# source tree. Only the recipe (a manifest of dependency graphs) survives
# into the next stage, so touching application code does not invalidate the
# dependency-build cache layer below.
# ---------------------------------------------------------------------------
FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# ---------------------------------------------------------------------------
# Stage: builder — cook (build) dependencies from the recipe first, so that
# layer is cached across builds that only change application source, then
# build the real binary against the full source tree.
# ---------------------------------------------------------------------------
FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json

COPY . .

# No DB, no network calls to a provider — everything sqlx needs at compile
# time comes from the committed .sqlx caches copied in above.
ENV SQLX_OFFLINE=true

RUN cargo build --release --locked -p kudicall-server

# ---------------------------------------------------------------------------
# Stage: runtime — distroless cc (glibc + libgcc, no shell, no package
# manager), running as the image's built-in nonroot user.
#
# TLS: two different trust sources are in play, and the base image must satisfy
# the stricter one.
#   - `reqwest` and `sqlx` are configured `rustls-tls`/`tls-rustls` (root
#     Cargo.toml), which compile the webpki root store into the binary. These
#     need nothing from the filesystem.
#   - The AWS SDK (`aws-config`/`aws-sdk-s3`, used for R2 media storage) pulls
#     `rustls-native-certs`, which reads the **system** trust store at
#     /etc/ssl/certs/ca-certificates.crt.
# `gcr.io/distroless/cc-debian12` ships that bundle — verified by exporting the
# image filesystem, not assumed. If this base is ever swapped for a leaner one
# (`static`, or a variant without ca-certificates), R2 calls will fail at
# runtime with a certificate error while every other outbound call keeps
# working, which is a confusing way to find out. Check the bundle is present
# before changing this line.
# ---------------------------------------------------------------------------
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:fccdbb0a547c14e23fcf4ce8ad62ca5d43b4faae8d22cd292f490fef9946c96e AS runtime

COPY --from=builder /app/target/release/kudicall-server /usr/local/bin/kudicall-server

# The nonroot image sets USER nonroot:nonroot already; restated for clarity
# and to survive a future base-image swap that might default to root.
USER nonroot:nonroot

# Matches Config's SERVER_PORT default (crates/server/src/config/mod.rs).
# Documentation only — actual bind port is controlled by the SERVER_PORT env
# var at runtime and can differ from this value.
EXPOSE 8080

ENTRYPOINT ["/usr/local/bin/kudicall-server"]
