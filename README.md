<p align="center">
  <img src="public/favicon.svg" width="112" height="112" alt="Scopeboard logo">
</p>

<h1 align="center">Scopeboard</h1>

<p align="center">
  <strong>A Kanban board for project plans in Git</strong><br>
  Self-hosted project planning with Markdown, version history and live collaboration.
</p>

<p align="center">
  <a href="https://github.com/vt-global-de/scopeboard/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/vt-global-de/scopeboard?style=flat-square"></a>
  <a href="LICENSE"><img alt="AGPL-3.0-or-later" src="https://img.shields.io/badge/license-AGPL--3.0--or--later-58754b?style=flat-square"></a>
  <img alt="Rust and WebAssembly" src="https://img.shields.io/badge/Rust-WebAssembly-354f48?style=flat-square">
  <a href="https://github.com/vt-global-de/scopeboard/actions/workflows/ci.yml"><img alt="CI status" src="https://github.com/vt-global-de/scopeboard/actions/workflows/ci.yml/badge.svg?branch=main"></a>
</p>

<p align="center">
  <a href="https://scopeboard.vt-global.de/en/">Website</a> ·
  <a href="https://docs-scopeboard.vt-global.de/en/">Documentation</a> ·
  <a href="https://github.com/orgs/vt-global-de/packages/container/package/scopeboard">Container package</a> ·
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="https://github.com/vt-global-de/scopeboard/discussions">Discussions</a>
</p>

---

Scopeboard makes Markdown project plans editable as Kanban boards. Move cards through your workflow, update checklists and review previous versions in the browser. Confirmed edits are committed to Git. When simultaneous edits conflict or the remote is unavailable, Scopeboard can keep the changes as a draft for review.

## How it works

```mermaid
flowchart LR
    browser["Browser and REST API"] --> app["Scopeboard<br/>Rust · Axum · Leptos"]
    app --> git["Git planning repository<br/>Project plans · Board settings · Cards"]
    app --> postgres["PostgreSQL<br/>Accounts · Sessions · Drafts · Index"]
```

The planning repository can live in a Docker volume or synchronise with a remote over HTTPS. Its directory layout is readable directly in Git.

```text
projekte/<slug>/
├── SCOPE.md
├── board.yml
└── tasks/
    └── <ID>.md
```

## What you can do

| Capability | What it provides |
| --- | --- |
| Boards and cards | Drag-and-drop cards, configurable columns, work-in-progress limits and Markdown checklists. |
| Versioned project plans | Edit the project scope, review a card’s Git history and restore earlier versions. |
| Concurrent editing | Live updates, field-level merging and drafts for conflicting changes. |
| Markdown import | Turn checklist items in an existing plan into cards. |
| API and context export | Use personal tokens to work with projects and cards, or export the whole project as Markdown. |
| Accounts and administration | Viewer, editor and administrator roles, session management, access log and CSV export. |
| Interface | English and German, light and dark themes, and a responsive layout. |

## Quick start

Use Docker Engine with the Docker Compose plugin. The published image currently supports `linux/amd64`.

```sh
docker pull ghcr.io/vt-global-de/scopeboard:0.4.0
```

Save the example from the [Docker Compose guide](https://docs-scopeboard.vt-global.de/en/getting-started/docker-compose/) as `compose.yaml` in a deployment directory. Create the `.env` file described there, set `SCOPEBOARD_IMAGE=ghcr.io/vt-global-de/scopeboard:0.4.0` and start the services.

```sh
docker compose up -d
docker compose logs scopeboard
```

Open [http://localhost:8080](http://localhost:8080/) and use the `setup_code` in the logs to create the first administrator. This example starts with a local planning repository. See the [Git modes guide](https://docs-scopeboard.vt-global.de/en/configuration/git-modes/) to connect a remote and the [reverse proxy guide](https://docs-scopeboard.vt-global.de/en/configuration/reverse-proxy/) to set up HTTPS.

## Build from source

```sh
git clone --branch v0.4.0 https://github.com/vt-global-de/scopeboard.git
cd scopeboard
docker build -t scopeboard:0.4.0 .
```

## Development

The [Dockerfile](Dockerfile) pins the Rust and `cargo-leptos` versions. Install the `wasm32-unknown-unknown` target and run `cargo leptos watch` with `SCOPEBOARD_DATABASE_URL` set to a local PostgreSQL database.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Set `SCOPEBOARD_TEST_DATABASE_URL` to a disposable PostgreSQL database to include the integration tests. See the [environment variable reference](https://docs-scopeboard.vt-global.de/en/configuration/environment-variables/) and the [contribution guide](https://docs-scopeboard.vt-global.de/en/contributing/) for details.

## Release notes and license

See [GitHub Releases](https://github.com/vt-global-de/scopeboard/releases) for versioned release notes and [CHANGELOG.md](CHANGELOG.md) for the full change history. The file format and REST API may change before 1.0.

Scopeboard is licensed under the [GNU Affero General Public License, version 3 or later](LICENSE).
