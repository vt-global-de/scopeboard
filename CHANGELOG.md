# Changelog

Alle relevanten Änderungen an Scopeboard. Versionen folgen Semantic Versioning.

## Unreleased

### Neu

- Kanban-Übersicht über Projektpläne in Git (`projekte/<slug>/SCOPE.md`, `board.yml`,
  `tasks/<ID>.md`) mit Drag-and-drop, Karten-Editor, Checklisten, Verlauf und
  Wiederherstellung älterer Kartenstände.
- Scope- und Board-Einstellungen im Browser bearbeiten, Markdown-Import für Karten.
- Optimistische Nebenläufigkeit: feldweises Zusammenführen, Konflikte landen als Entwurf
  und lassen sich im Browser auflösen.
- Git-Betriebsarten `local` und `remote` (HTTPS-Push mit Token), periodischer Abruf und
  GitLab-Webhook.
- Wechsel von `local` auf `remote` übernimmt die lokale Historie in ein leeres Remote.
- Live-Aktualisierung über Server-Sent Events.
- REST-API unter `/api/v1` mit API-Tokens, inklusive Kontext-Export als Markdown.
- Lokale Konten mit Rollen (admin, editor, viewer), Kontoverwaltung für Admins.
- Ersteinrichtung im Browser: Ohne Konto führt jeder Aufruf auf `/einrichten`, das erste
  Admin-Konto wird dort angelegt. Ein einmaliger Code aus dem Log schützt die Seite.
- PostgreSQL für Konten, Sitzungen, Tokens, Entwürfe und Index.

### Sicherheit

- Runtime-Image spielt beim Build die Debian-Sicherheitsupdates ein (u. a. glibc
  CVE-2026-136270, zstd CVE-2026-124851).
- Admins setzen Passwörter über ein verdecktes Formular mit Wiederholung.
- Sitzungs-Cookie mit `HttpOnly` und `SameSite=Lax`, optional `Secure`.
- Herkunftsprüfung für schreibende Browser-Anfragen, CSP mit Nonce,
  `X-Frame-Options: DENY`, `nosniff`.
- Container läuft als unprivilegierter Benutzer `10001` und unterstützt ein schreibgeschütztes
  Root-Dateisystem.
