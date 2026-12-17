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

Scopeboard turns versioned Markdown plans into editable Kanban boards. Move cards through your workflow, track checklists and review previous versions in the browser. Confirmed edits are committed to Git. Conflicting edits and changes made while the remote is unavailable can be saved as drafts.

## Quick start

Requirements are Git, Docker with the Compose plugin and a `linux/amd64` host. The Compose file pulls the published Scopeboard image and PostgreSQL 17.

```sh
git clone https://github.com/vt-global-de/scopeboard.git
cd scopeboard
cp .env.example .env
```

Open `.env` and set `POSTGRES_PASSWORD` to a random hexadecimal password, for example one generated with `openssl rand -hex 24`.

```sh
docker compose up -d --wait
docker compose logs scopeboard
```

Open [http://localhost:8080](http://localhost:8080/) and use the `setup_code` in the logs to create the first administrator. Scopeboard starts with a local planning repository. The web port binds to localhost by default. See the [Compose guide](https://docs-scopeboard.vt-global.de/en/getting-started/docker-compose/) and the [HTTPS guide](https://docs-scopeboard.vt-global.de/en/configuration/reverse-proxy/) for deployment options.

## Scopeboard in use

These screenshots show Scopeboard 0.4.0 running with a sample planning repository. Select an image to open it at full size.

| Project board | Card detail |
| :---: | :---: |
| [![Scopeboard Kanban board with tasks, labels and a work-in-progress limit](docs/screenshots/project-board.png)](docs/screenshots/project-board.png) | [![Scopeboard card showing a Markdown description and checklist](docs/screenshots/card-detail.png)](docs/screenshots/card-detail.png) |
| Track work across configurable columns | See the next step and checklist for a task |

## What you can do

| Capability | What it provides |
| --- | --- |
| Boards and cards | Drag-and-drop cards, configurable columns, work-in-progress limits and Markdown checklists. |
| Versioned project plans | Edit the project scope, review a card’s Git history and restore earlier versions. |
| Concurrent editing | Live updates, field-level merging and drafts for conflicting changes. |
| Markdown import | Turn checklist items in an existing plan into cards. |
| REST API and project context | Use personal tokens to work with projects and cards, or export the project as Markdown. |
| Accounts and administration | Viewer, editor and administrator roles, session management, access log and CSV export. |
| Interface | English and German, light and dark themes, and a responsive layout. |

## Planning in Git

A project lives in a directory of plain-text files:

```text
projekte/website-refresh/
├── SCOPE.md
├── board.yml
└── tasks/
    └── WEB-1.md
```

`SCOPE.md` holds the project plan. `board.yml` defines the columns and the card prefix. Each task is one Markdown file. The browser can edit these files, and Git keeps the previous versions.

```yaml
# projekte/website-refresh/board.yml
name: Website refresh
key: WEB
columns:
  - id: ready
    name: Ready
  - id: in_progress
    name: In progress
    limit: 2
  - id: done
    name: Done
done: done
```

Use the local volume for a standalone board or [connect an existing HTTPS Git repository](https://docs-scopeboard.vt-global.de/en/configuration/git-modes/) to collaborate on plans outside the app.

## Architecture

```mermaid
flowchart LR
    browser["Browser and REST API"] --> app["Scopeboard<br/>Rust · Axum · Leptos"]
    app --> git["Git planning repository<br/>Project plans · Board settings · Cards"]
    app --> postgres["PostgreSQL<br/>Accounts · Sessions · Drafts · Index"]
```

Git holds project content and its history. PostgreSQL holds accounts, API tokens, sessions, the access log, drafts and the application index. The Compose setup gives each store a separate persistent volume.

## Documentation and releases

- [Configuration reference](https://docs-scopeboard.vt-global.de/en/configuration/environment-variables/)
- [Backup and restore](https://docs-scopeboard.vt-global.de/en/operations/backup/)
- [REST API](https://docs-scopeboard.vt-global.de/en/reference/rest-api/)
- [Roadmap](ROADMAP.md)
- [Releases](https://github.com/vt-global-de/scopeboard/releases) and [Changelog](CHANGELOG.md)

## License

Scopeboard is licensed under the [GNU Affero General Public License, version 3 or later](LICENSE).
