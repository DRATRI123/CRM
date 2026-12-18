# Deployment

This guide takes the platform from the repository to a running production install on one Linux host. Everything here is in the repository: the images come from the release workflow, the stack is `infra/production`, and the day-2 procedures are in [RUNBOOKS.md](RUNBOOKS.md).

```
            https://crm.example.com
                     │
                 ┌───▼───┐  TLS (Let's Encrypt), HSTS, compression
                 │ Caddy │
                 └─┬───┬─┘
       /api/*, /health/*      everything else
           ┌───────▼─┐   ┌──▼──┐
           │ crm-api │   │ web │  Next.js (static pages + offline service worker)
           └─┬──┬──┬─┘   └─────┘
             │  │  └──────────── intelligence (forecasts, assistant)
       Postgres  Redis    S3-compatible storage (external)
```

The web app and the API share one origin. The browser calls `/api/…` on the same domain, so the refresh cookie is first-party (`SameSite=Strict`, `Secure`, `HttpOnly`), CORS has a single allowed origin, and one web image works for every domain. Only Caddy publishes ports; Postgres, Redis and the API's `/metrics` are never reachable from outside.

## 1. What you need

- A Linux host with Docker Engine and the Compose plugin. Two vCPUs and 4 GB RAM is enough for hundreds of users; Postgres benefits most from more memory.
- A domain name with an A (and AAAA, if you have IPv6) record pointing at the host, and ports 80 and 443 open. Caddy needs port 80 to obtain the certificate.
- An S3-compatible bucket reached over https (AWS S3, Cloudflare R2, Backblaze B2, MinIO with TLS). Turn on **versioning**: uploaded files are not in the database backup, and versioning is how deleted or overwritten files are recovered.
- An SMTP account for password resets, invitations and reminders.
- Optionally, an Anthropic API key to turn on the assistant and AI drafting. Without one these features say they are off, and everything else works.

## 2. Publish images

Images are built by GitHub Actions from a tag:

```bash
git tag v1.0.0
git push origin v1.0.0
```

`.github/workflows/release.yml` builds `crm-api`, `crm-web` and `crm-intelligence` and pushes them to `ghcr.io/<owner>/…` as `1.0.0` and `latest`, with an SBOM and provenance attestation. If the packages are private, log the host in once: `echo $TOKEN | docker login ghcr.io -u <user> --password-stdin`, using a token with `read:packages`.

To build them yourself instead:

```bash
docker build -t registry.example.com/crm-api:1.0.0 backend
docker build -t registry.example.com/crm-web:1.0.0 --build-arg NEXT_PUBLIC_API_URL= --build-arg BUILD_ID=1.0.0 frontend
docker build -t registry.example.com/crm-intelligence:1.0.0 services/intelligence
```

Keep `NEXT_PUBLIC_API_URL` empty for this layout. It is compiled into the web app and means "the API is on my own origin".

## 3. Configure

```bash
git clone <this repository> /opt/crm && cd /opt/crm
cp infra/production/env.example infra/production/.env
chmod 600 infra/production/.env
```

Fill in every value in `infra/production/.env`. Generate secrets on the host:

```bash
openssl rand -hex 32      # each password, JWT_SECRET, INTELLIGENCE_INTERNAL_SECRET, METRICS_TOKEN
openssl rand -base64 32   # DATA_ENCRYPTION_KEY (exactly 32 bytes)
```

Store `DATA_ENCRYPTION_KEY` somewhere safe outside the host as well (a password manager or secrets vault). Without it, MFA secrets, salaries and integration credentials in a backup cannot be read. `.env` is excluded by `.gitignore`; never commit it.

The API refuses to start in production if something unsafe is configured, and says what:

- CORS origins that are not https;
- no Redis (rate limits must be shared across instances) or no SMTP;
- http storage or messaging endpoints;
- a database URL that uses the owner role, which would bypass row-level security.

## 4. Start

```bash
docker compose -f infra/production/compose.yml --env-file infra/production/.env up -d
docker compose -f infra/production/compose.yml --env-file infra/production/.env ps
```

On first start:

1. Postgres creates the two roles: `crm_owner` owns the schema and `crm_app` is used at runtime under row-level security.
2. `migrate` applies the migrations with the owner role and exits.
3. The API starts with the runtime role.
4. Caddy obtains the certificate once the API and web report healthy.

Then check the installation:

```bash
docker compose -f infra/production/compose.yml --env-file infra/production/.env \
  run --rm migrate crm-api verify
curl -fsS https://crm.example.com/health/ready
```

`verify` must print `"ok": true`. It checks:

- the migrations are applied;
- row-level security is on for every company table;
- the API runs as the runtime role;
- every encrypted value opens with the configured keys.

Open `https://crm.example.com`, create the first account and company, and invite your colleagues. Once the companies you need exist, set `ALLOW_SIGNUP=false` and `up -d` again so strangers cannot create accounts.

## 5. Backups

Add a nightly job to the host's crontab:

```cron
15 2 * * * cd /opt/crm && docker compose -f infra/production/compose.yml --env-file infra/production/.env run --rm backup >> /var/log/crm-backup.log 2>&1
```

Each run writes a consistent dump and its SHA-256 checksum to `BACKUP_HOST_DIR`, checks that `pg_restore` can read it, and deletes local dumps older than `BACKUP_KEEP_DAYS`. Copy that directory off the host, for example with `rclone` or `aws s3 sync` to a different account or region from the live bucket. Run the [restore drill](RUNBOOKS.md#restore-drill) at least monthly.

## 6. Monitoring

- **Uptime:** point an external monitor at `https://<domain>/health/ready` (200 with `{"status":"ok","database":"ok"}`).
- **Metrics:** the API serves Prometheus metrics at `/metrics` inside the network, behind `METRICS_TOKEN`. Run Prometheus and Grafana from `infra/observability` next to the stack, adding them to the same Compose network, or scrape through a private network. The dashboard and the six alert rules, each with a runbook link, are ready to load.
- **Logs:** every service logs JSON to stdout: `docker compose … logs -f api`. Each API log line and error response carries a `request_id`, which people can quote from error messages in the app.

## 7. Upgrades and rollback

```bash
# in infra/production/.env: CRM_VERSION=1.1.0
docker compose -f infra/production/compose.yml --env-file infra/production/.env run --rm backup
docker compose -f infra/production/compose.yml --env-file infra/production/.env pull
docker compose -f infra/production/compose.yml --env-file infra/production/.env up -d
```

`up -d` runs `migrate` before starting the new API. Migrations only add, so the previous version keeps working against the migrated database. To roll back, set `CRM_VERSION` back and run `up -d` again; see [Roll back](RUNBOOKS.md#roll-back). Each web build gets its own service-worker cache, so browsers that used the app offline pick up the new pages on their next visit.

## 8. Scaling out

The API is stateless: sessions live in Postgres and rate limits in Redis. To run more instances:

- Put several `api` replicas behind Caddy: `docker compose … up -d --scale api=3`. Caddy balances across them by service name.
- Move the workflow worker out with `WORKFLOW_WORKER=off` on the API and one or more `crm-api worker` containers. Jobs are claimed with `SKIP LOCKED`, so any number can run.
- Move Postgres to a managed service by pointing `DATABASE_URL` and the migrate service's `MIGRATION_DATABASE_URL` at it. Create the two roles as `infra/postgres/init.sh` does.

If you put a CDN or load balancer in front of Caddy, do two things. First, list its address ranges in Caddy's [`trusted_proxies`](https://caddyserver.com/docs/caddyfile/options#trusted-proxies), so Caddy keeps the client address that proxy forwards. Second, raise `TRUSTED_PROXY_HOPS` to the number of proxies: 2 for a CDN plus Caddy. Then rate limits and audit entries see the real client address, and a forged `X-Forwarded-For` from a client is never used.
