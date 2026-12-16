# Scopeboard

Zentrale Kanban-Übersicht über Projektpläne, die als Markdown in Git liegen. Komplett in
Rust: Server mit axum, Oberfläche mit Leptos (SSR und Hydration per WebAssembly).

## Aufbau

| Crate | Aufgabe |
| --- | --- |
| `crates/core` | Datenmodell, Markdown, Board-Logik, Import, Merge |
| `crates/store` | Git-Arbeitskopie, PostgreSQL, Synchronisation, Konten |
| `crates/app` | Leptos-Oberfläche und Server-Funktionen |
| `crates/frontend` | WASM-Einstieg für die Hydration |
| `crates/server` | Binary `scopeboard`: HTTP, Auth, REST-API, CLI |

Ablage im Planungs-Repo:

```text
projekte/<slug>/SCOPE.md
projekte/<slug>/board.yml
projekte/<slug>/tasks/<ID>.md
```

## Entwicklung

Voraussetzungen: Rust (siehe `Dockerfile`), Target `wasm32-unknown-unknown`,
`cargo-leptos` 0.3.13, Docker für PostgreSQL.

```bash
docker run -d --name scopeboard-dev-pg -p 127.0.0.1:55432:5432 \
  -e POSTGRES_DB=scopeboard -e POSTGRES_USER=scopeboard -e POSTGRES_PASSWORD=<lokales-passwort> \
  postgres:17-alpine

export SCOPEBOARD_DATABASE_URL=postgres://scopeboard:<lokales-passwort>@127.0.0.1:55432/scopeboard
export SCOPEBOARD_GIT_MODE=local SCOPEBOARD_DATA_DIR=$PWD/.data
cargo leptos watch
```

Beim ersten Aufruf führt die App auf `/einrichten`; der Einrichtungscode steht im Log
(`setup_code=…`).

Prüfungen wie in der CI:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p scopeboard-frontend --target wasm32-unknown-unknown --locked -- -D warnings
SCOPEBOARD_TEST_DATABASE_URL=postgres://... cargo test --workspace --locked
```

Ohne `SCOPEBOARD_TEST_DATABASE_URL` werden die Datenbank-Tests übersprungen.

## Konfiguration

| Variable | Bedeutung |
| --- | --- |
| `SCOPEBOARD_DATABASE_URL` | PostgreSQL-Verbindung (Pflicht) |
| `SCOPEBOARD_DATABASE_SCHEMA` | Optionales Schema |
| `SCOPEBOARD_LISTEN` | Adresse, Standard im Image `0.0.0.0:8080` |
| `SCOPEBOARD_DATA_DIR` | Arbeitsverzeichnis, im Image `/data` |
| `SCOPEBOARD_PUBLIC_URL` | Öffentliche URL, für Herkunftsprüfung hinter Proxy |
| `SCOPEBOARD_TRUST_PROXY_HEADERS` | `X-Forwarded-For` auswerten |
| `SCOPEBOARD_COOKIE_SECURE` | Cookie nur über HTTPS |
| `SCOPEBOARD_SESSION_TTL_HOURS` | Gültigkeit einer Sitzung |
| `SCOPEBOARD_GIT_MODE` | `local` oder `remote` |
| `SCOPEBOARD_GIT_REMOTE_URL`, `_BRANCH`, `_USERNAME`, `_TOKEN` | Remote-Repo (HTTPS) |
| `SCOPEBOARD_GIT_COMMITTER_NAME`, `_EMAIL` | Committer der Änderungen |
| `SCOPEBOARD_GIT_FETCH_INTERVAL_SECS` | Abrufintervall |
| `SCOPEBOARD_WEBHOOK_SECRET` | Secret für `/api/webhooks/git` |

Secrets nie committen.

## Betrieb

```bash
scopeboard serve                      # Standard
scopeboard healthcheck [--ready]      # /healthz bzw. /readyz
scopeboard user add <name> --role admin   # Passwort über stdin
scopeboard user set-password <name>
```

`/healthz` meldet, dass der Prozess läuft; `/readyz` erst, wenn Datenbank und
Git-Arbeitskopie bereit sind.

## REST-API

Authentifizierung per `Authorization: Bearer sbt_…` (Token unter *Konto* anlegen).
Schreibende Aufrufe brauchen `base_version`; Antworten: `200` gespeichert, `202` als
Entwurf vorgemerkt, `409` Konflikt.

Wichtige Endpunkte: `/api/v1/me`, `/projects`, `/projects/{slug}/cards`,
`/projects/{slug}/cards/{id}`, `/projects/{slug}/scope`, `/projects/{slug}/context`,
`/projects/{slug}/history`, `/drafts`. Für Admins: `/admin/access-log.csv` (Filter
`from`, `to` als `JJJJ-MM-TT`, `username`, `event`).

## Container

```sh
docker build -t scopeboard:local .
```

