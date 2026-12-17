#!/usr/bin/env bash
# First-boot bootstrap for the PostgreSQL container (docker-entrypoint-initdb.d).
# Creates the two roles the platform uses:
#   crm_owner – owns the schema, runs migrations (bypasses RLS as table owner)
#   crm_app   – runtime role used by the API, subject to Row-Level Security
set -euo pipefail
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" <<SQL
CREATE ROLE crm_owner LOGIN CREATEROLE PASSWORD '${CRM_OWNER_PASSWORD}';
CREATE ROLE crm_app LOGIN NOBYPASSRLS PASSWORD '${CRM_APP_PASSWORD}';
GRANT crm_app TO crm_owner WITH ADMIN OPTION;
CREATE DATABASE crm OWNER crm_owner;
SQL
