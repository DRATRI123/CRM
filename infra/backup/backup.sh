#!/usr/bin/env bash
# Logical backup of the CRM database: a compressed custom-format dump plus a
# SHA-256 file, kept for BACKUP_KEEP_DAYS days and optionally copied to S3.
#
#   BACKUP_DATABASE_URL  owner role URL (postgres://crm_owner:…@host/crm)   required
#   BACKUP_DIR           where dumps are written                           default ./backups
#   BACKUP_KEEP_DAYS     local dumps older than this are deleted           default 14
#   BACKUP_S3_URI        s3://bucket/prefix — copy each dump there with the aws CLI (optional)
#
# Uploaded files are not in the dump: keep versioning on the S3 bucket
# (`S3_BUCKET`) so deleted or overwritten objects can be recovered.
set -euo pipefail

: "${BACKUP_DATABASE_URL:?set BACKUP_DATABASE_URL to the owner role connection URL}"
dir="${BACKUP_DIR:-./backups}"
keep="${BACKUP_KEEP_DAYS:-14}"
mkdir -p "$dir"
umask 077

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
file="$dir/crm-$stamp.dump"
tmp="$file.partial"

started=$(date +%s)
# --serializable-deferrable: a consistent snapshot without blocking writers.
pg_dump --format=custom --compress=6 --serializable-deferrable --no-password \
  --file="$tmp" "$BACKUP_DATABASE_URL"
mv "$tmp" "$file"
(cd "$dir" && sha256sum "$(basename "$file")" > "$(basename "$file").sha256")

# A dump that pg_restore cannot list is not a backup.
pg_restore --list "$file" > /dev/null

size=$(stat -c %s "$file")
echo "backup: $file ($size bytes, $(( $(date +%s) - started ))s)"

if [[ -n "${BACKUP_S3_URI:-}" ]]; then
  aws s3 cp --only-show-errors "$file" "${BACKUP_S3_URI%/}/$(basename "$file")"
  aws s3 cp --only-show-errors "$file.sha256" "${BACKUP_S3_URI%/}/$(basename "$file").sha256"
  echo "backup: copied to ${BACKUP_S3_URI%/}/"
fi

find "$dir" -maxdepth 1 -name 'crm-*.dump*' -type f -mtime +"$keep" -print -delete | sed 's/^/backup: removed /'
