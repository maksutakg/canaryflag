# CanaryFlag — Feature Flag & Canary Rollout Service

**ESOF401 Software Deployment & Maintenance — Final Assignment**  
**Student:** Maksut Akgün (`20222022807`) — Software Engineering  
**Repository:** [https://github.com/maksutakg/canaryflag](https://github.com/maksutakg/canaryflag)

CanaryFlag is a lightweight Rust (Axum) Feature Flag & Canary Rollout microservice built to demonstrate an end-to-end software delivery and observability lifecycle: **Packaging**, **CI/CD Deployment**, **Monitoring**, and **Centralized Logging (Bonus)**.

## Chosen Tools (4 Phases)

| Phase | Tool | Purpose |
| :--- | :--- | :--- |
| **Packaging** | Docker + Docker Compose | Multi-stage Rust build and full 5-service stack orchestration |
| **Deployment (CI/CD)** | GitHub Actions | `build -> test -> package` pipeline + GHCR push on `main` |
| **Monitoring** | Prometheus + Grafana | `/metrics` scraping, 2 alert rules, provisioned dashboards |
| **Logging (Bonus)** | Grafana Loki + Promtail | Structured JSON log collection, level indexing (`INFO`/`WARN`/`ERROR`) |

## Application Endpoints

| Method | Path | Description |
| :--- | :--- | :--- |
| `GET` | `/` | Single-page CanaryFlag Web UI |
| `GET` | `/health` | Service health status, student metadata, uptime, flag count |
| `GET` | `/metrics` | Prometheus exposition endpoint |
| `GET` | `/flags` | List all configured feature flags |
| `POST` | `/flags` | Create or update a feature flag (rollout `0-100`, allowlist) |
| `DELETE` | `/flags/{key}` | Delete a feature flag by key |
| `POST` | `/evaluate` | Deterministically evaluate flag rollout via SHA-256 bucketing |

## Prerequisites

- Docker Desktop (with Docker Compose v2+)
- Optional for local Cargo runs: Rust toolchain (`1.80+`)

## Quick Start (Full Stack)

1. Optionally copy environment variables:
   ```bash
   cp .env.example .env
   ```
2. Build and start all services (`app`, `prometheus`, `loki`, `promtail`, `grafana`):
   ```bash
   docker compose up -d --build
   ```
3. Verify container health:
   ```bash
   docker compose ps
   ```

## Service URLs

- **CanaryFlag Web UI & API:** http://localhost:8080
- **Health Endpoint:** http://localhost:8080/health
- **Prometheus Metrics:** http://localhost:8080/metrics
- **Prometheus UI & Alerts:** http://localhost:9090
- **Grafana Dashboards:** http://localhost:3000 (`admin` / `admin`)
- **Loki API:** http://localhost:3100

## Running Automated Tests

Using local Rust:
```bash
cargo test --verbose
```

Using Docker (no local Rust toolchain required):
```bash
docker run --rm -v "${PWD}:/app" -w /app rust:1.86-slim cargo test --verbose
```

## Generating Demo Traffic

On Windows (PowerShell):
```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\generate_traffic.ps1
```

On Linux/macOS (Bash):
```bash
bash ./scripts/generate_traffic.sh
```

The script sends normal evaluations (`INFO`), validation/not-found requests (`WARN`, HTTP 400/404), and simulated downstream faults (`ERROR`, HTTP 500 via `user_id: "trigger-error"`).

## Observability Verification

- **Grafana Dashboard:** Open `http://localhost:3000`, navigate to **Dashboards → CanaryFlag → CanaryFlag Observability - Maksut Akgun (20222022807)**.
- **Loki Log Queries (Grafana → Explore → Loki):**
  - All logs: `{job="canaryflag"}`
  - Error logs only: `{job="canaryflag", level="ERROR"}`
  - Warning logs only: `{job="canaryflag", level="WARN"}`
- **Prometheus Alerts:** Open `http://localhost:9090/alerts` to inspect `CanaryFlagInstanceDown` and `CanaryFlagHighErrorRate`.

## CI/CD Pipeline

The workflow in `.github/workflows/ci.yml` runs automatically on pushes and pull requests to `main`:
1. `build`: Compiles the release binary (`cargo build --release`).
2. `test`: Runs all unit and integration tests (`cargo test --verbose`).
3. `package`: Builds the Docker image via Buildx and pushes to `ghcr.io/maksutakg/canaryflag` on pushes to `main`.
