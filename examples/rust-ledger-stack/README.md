# Rust Ledger Stack

Standalone development scaffold: an Axum HTTP service, PostgreSQL, and an optional Caddy HTTPS reverse proxy. The Axum service exposes only `/` and `/health`; it does not query PostgreSQL, define a ledger schema, or connect to JANUS. It does not sign or settle payments. The root Sovereign Nexus Compose configuration is unchanged.

## Run locally

From this directory, with Docker and Docker Compose:

1. Copy `.env.example` to `.env` and set a local `POSTGRES_PASSWORD`. Do not commit `.env`.
2. Run `docker compose up --build -d`.
3. Run `curl -fsS http://127.0.0.1:18080/health`. Expect `ok` once the app is running. This is an HTTP liveness check, not database readiness.
4. Run `docker compose down` when done. This leaves the example database volume intact.

The app publishes only to loopback by default; PostgreSQL does not publish a host port. To test public HTTPS on a dedicated host, configure `LEDGER_DOMAIN`, confirm DNS and port availability, and explicitly start the `https` profile with `docker compose --profile https up -d --build`. That profile exposes ports 80 and 443. Do not add private data or payment endpoints to this scaffold without authentication and a separate deployment review.

## Database backup

With the example database running, use `bash scripts/backup-ledger.sh` to create a PostgreSQL custom-format logical backup in the ignored `backups/` directory. Test restoration into a disposable database with `pg_restore`; do not drop the existing volume. Nothing here schedules backups automatically.
