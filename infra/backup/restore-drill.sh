#!/usr/bin/env bash
# Restore drill: restores a dump into a scratch database, then runs
# `crm-api verify` against it (migrations, row-level security, runtime role,
# every encrypted value opens with the configured keys). Prints the time it
# took — your recovery time for a database of this size.
#
#   restore-drill.sh [dump]      default: the newest dump in BACKUP_DIR
#
#   RESTORE_ADMIN_URL   a role that may CREATE DATABASE (e.g. postgres://postgres:…@host/postgres)   required
#   RESTORE_OWNER       role that owns the restored database                                          default crm_owner
#   RESTORE_OWNER_URL   owner URL without a database name (postgres://crm_owner:…@host)              required
#   CRM_API             path to the crm-api binary                                                     default crm-api
#   KEEP=1              keep the scratch database afterwards (to inspect it)
#
# The API's usual environment (DATA_ENCRYPTION_KEY, …) must be set, as for `serve`.
set -euo pipefail

: "${RESTORE_ADMIN_URL:?set RESTORE_ADMIN_URL}"
: "${RESTORE_OWNER_URL:?set RESTORE_OWNER_URL}"
owner="${RESTORE_OWNER:-crm_owner}"
api="${CRM_API:-crm-api}"
dump="${1:-$(ls -1t "${BACKUP_DIR:-./backups}"/crm-*.dump 2>/dev/null | head -1 || true)}"
[[ -n "$dump" && -f "$dump" ]] || { echo "restore-drill: no dump found" >&2; exit 1; }

if [[ -f "$dump.sha256" ]]; then
  (cd "$(dirname "$dump")" && sha256sum --check --quiet "$(basename "$dump").sha256")
  echo "restore-drill: checksum ok"
else
  echo "restore-drill: WARNING no checksum file next to $dump" >&2
fi

db="crm_restore_$(date -u +%Y%m%d%H%M%S)"
cleanup() {
  if [[ "${KEEP:-0}" != "1" ]]; then
    psql "$RESTORE_ADMIN_URL" -qAtc "DROP DATABASE IF EXISTS \"$db\" WITH (FORCE)" > /dev/null
  else
    echo "restore-drill: kept database $db"
  fi
}
trap cleanup EXIT

started=$(date +%s)
psql "$RESTORE_ADMIN_URL" -v ON_ERROR_STOP=1 -qAtc "CREATE DATABASE \"$db\" OWNER \"$owner\""
pg_restore --exit-on-error --no-password --dbname="${RESTORE_OWNER_URL%/}/$db" "$dump"
restored=$(date +%s)

MIGRATION_DATABASE_URL="${RESTORE_OWNER_URL%/}/$db" "$api" verify
echo "restore-drill: restored in $(( restored - started ))s, verified in $(( $(date +%s) - restored ))s — $dump"
