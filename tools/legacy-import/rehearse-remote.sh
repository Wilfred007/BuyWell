#!/usr/bin/env bash
# Runs ON the prod box; invoked by rehearse.sh. Needs REMOTE and DUMP in the environment.
set -euo pipefail
C=etl-rehearsal-pg
docker rm -f "$C" >/dev/null 2>&1 || true
docker run -d --name "$C" -e POSTGRES_PASSWORD=rehearsal postgres:16 >/dev/null
trap 'docker rm -f "$C" >/dev/null 2>&1 || true' EXIT
# The image starts a temporary server for init, stops it, then starts the real
# one; a single pg_isready can land in the first window. Require two successes
# separated by a pause.
ready=0
for _ in $(seq 1 60); do
    if docker exec "$C" psql -U postgres -Atc 'select 1' >/dev/null 2>&1; then
        ready=$((ready + 1)); [ "$ready" -ge 3 ] && break
    else
        ready=0
    fi
    sleep 1
done
psql_() { docker exec -i "$C" psql -U postgres -v ON_ERROR_STOP=1 -q "$@"; }

psql_ -c 'create database snap' -c 'create database kudicall'

echo "== migrations"
for f in $(ls "$REMOTE"/migrations/*.sql | sort); do
    psql_ -d kudicall < "$f" >/dev/null || { echo "MIGRATION FAILED: $f"; exit 1; }
done

echo "== restore legacy dump"
docker exec -i "$C" pg_restore -U postgres -d snap --no-owner --no-acl < "$DUMP" 2>&1 | grep -v 'already exists' | head -5 || true
psql_ -d snap -c 'alter schema public rename to legacy_src'

echo "== load snapshot into target"
psql_ -d kudicall -c 'create schema legacy_src' -c 'create extension "uuid-ossp" schema legacy_src'
docker exec "$C" pg_dump -U postgres -d snap -n legacy_src --section=pre-data --section=data --no-owner --no-acl \
    | grep -v '^CREATE SCHEMA' | psql_ -d kudicall

echo "== ETL"
for f in $(ls "$REMOTE"/tools/legacy-import/[1-8]*.sql 2>/dev/null | sort); do
    echo "-- $(basename "$f")"
    psql_ -d kudicall -v delivery_url="${DELIVERY_URL:-https://imagedelivery.net/REHEARSAL}" --single-transaction < "$f" || { echo "ETL FAILED: $f"; exit 1; }
done

echo "== verify"
psql_ -d kudicall < "$REMOTE"/tools/legacy-import/99_verify.sql
