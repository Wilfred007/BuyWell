#!/usr/bin/env bash
# Rehearse the legacy -> new-stack import on the prod box, against a throwaway
# Postgres container. Real legacy data never leaves the box. Touches neither
# the legacy database nor the live new-stack database.
#
#   tools/legacy-import/rehearse.sh <ssh-host> <remote-dump-path>
#
# Steps: fresh DB + every repo migration, restore the dump into a scratch DB,
# rename its schema to legacy_src, copy that schema into the target DB, run the
# numbered ETL files in one transaction each, print the verify report.
set -euo pipefail

host=${1:?ssh host}
dump=${2:?remote dump path}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
remote=/root/import-rehearsal

ssh "root@$host" "rm -rf $remote && mkdir -p $remote"
tar -C "$repo" -cf - migrations tools/legacy-import | ssh "root@$host" "tar -C $remote -xf -"

ssh "root@$host" "REMOTE=$remote DUMP=$dump bash $remote/tools/legacy-import/rehearse-remote.sh"
