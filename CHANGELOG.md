# Changelog

Alle relevanten Änderungen an Scopeboard. Versionen folgen Semantic Versioning.

## Unreleased

## 0.4.0

### Neu

- Administration mit drei Seiten: *Konten*, *Zugriffsprotokoll* und *System*, erreichbar
  über die Seitenleiste und über Reiter.
- Sitzungen: Admins sehen je Konto die aktiven Sitzungen (Browser, Adresse, Anmeldung,
  letzte Aktivität) und beenden einzelne oder alle. Unter *Konto* sieht jede Person ihre
  eigenen Sitzungen und beendet andere Geräte.
- Zugriffsprotokoll in PostgreSQL: Anmeldungen (erfolgreich, fehlgeschlagen mit Grund,
  gesperrt), Abmeldungen, Ersteinrichtung, Konten anlegen, sperren, entsperren und
  löschen, Rollen- und Passwortänderungen, beendete Sitzungen, API-Tokens anlegen und
  widerrufen. Mit Zeit, Konto, handelndem Admin, Client-Adresse und Ergebnis. Auch die
  Befehle `scopeboard user add` und `user set-password` werden protokolliert.
- Filter nach Zeitraum, Konto und Ereignis; Export als CSV, auch per REST unter
  `GET /api/v1/admin/access-log.csv` (nur Admins).
- Aufbewahrung des Protokolls in der Oberfläche einstellbar (Standard 90 Tage). Ein
  stündlicher Lauf löscht ältere Einträge und abgelaufene Sitzungen.
- Systemseite: Version, Git-Modus, Branch und Stand, Remote, letzter Abruf und Fehler,
  offene Entwürfe, Speicherbelegung des Planungs-Repos, Datenbankstatus, PostgreSQL-
  und Schema-Version, Datenbankgröße, Anzahl Konten, Sitzungen und Protokolleinträge.

### Betrieb

- Das Runtime-Image spielt Debian-Sicherheitsupdates bei jedem Build des Tages neu ein:
  Der Image-Build holt die Basis-Images frisch (`--pull`) und umgeht den Layer-Cache für
  `apt-get upgrade` mit einem täglichen Build-Argument. Vorher lieferte der dauerhafte
  Build-Cache veraltete Pakete aus (Trivy: CVE-2026-150246 in `passwd`/`login.defs`).
- Datenbank-Migration 3: Sitzungen erhalten ID, Client-Adresse und Browser; neue
  Tabellen `access_log` und `settings`. Bestehende Sitzungen bleiben gültig.

### Behoben

- Die Sitzungslisten im Konto und in der Administration aktualisieren sich nach einem
  Passwortwechsel.
- Parallele Kontoänderungen können das letzte aktive Admin-Konto nicht gleichzeitig
  sperren, herabstufen oder löschen.

## 0.3.0

Historischer Entwicklungsstand vom 15. Dezember 2026.

### Neu

- Oberfläche auf Deutsch und Englisch. Der Umschalter sitzt in der Seitenleiste und auf
  der Anmeldeseite. Die Wahl wird pro Konto gespeichert; ohne Wahl gilt die Sprache des
  Browsers (`Accept-Language`). Datumsangaben folgen der Sprache.
- Fehlermeldungen des Servers erscheinen in der gewählten Sprache, auch in der REST-API
  (`Accept-Language: en`). Das Planungs-Repo bleibt davon unberührt.
- Tests stellen sicher, dass jeder Oberflächentext und jede Server-Meldung übersetzt ist.
- Englisch ist die Standardsprache, wenn weder Konto, Cookie noch Browser eine Sprache
  vorgeben. Das gilt auch für Fehlermeldungen der REST-API.
- Die Standardspalten (Backlog, Bereit/Ready, In Arbeit/In progress, Prüfung/Review,
  Erledigt/Done) erscheinen in der gewählten Sprache. Umbenannte Spalten bleiben, wie
  sie sind. Die `board.yml` ändert sich dafür nicht.

### Geändert

- Das App-Icon nutzt die grüne Akzentfarbe statt Blau und passt sich dem dunklen
  Browser-Design an.

### Betrieb

- Pipeline beschleunigt: Test und Image-Build laufen parallel, der Server wird ohne LTO
  gebaut (das WASM-Bundle bleibt voll optimiert), die doppelte WASM-Prüfung entfällt.

### Behoben

- Das Kartenpräfix neuer Projekte ignoriert Zahlen im Namen (aus „Scopeboard 0.3" wird
  `SCOP` statt `S03`) und wird eindeutig vorgeschlagen. Ein schon vergebenes Präfix
  lehnt der Server ab, damit Karten-IDs projektübergreifend eindeutig bleiben. Das
  Formular zeigt, wie die Karten-IDs aussehen werden.
- In der Kontenverwaltung liegt die Trennlinie unter den Schaltflächen auf einer Höhe
  mit dem Rest der Zeile. „nie“ bei der letzten Anmeldung ist übersetzt.

## 0.2.0 - 2026-12-14

### Gestaltung

- Neue, ruhige Gestaltung in neutralem Hell und Dunkel mit geringer Sättigung. Ein
  gedämpftes Waldgrün ist der Hauptakzent, ein gedämpftes Schieferblau kennzeichnet die
  Administration; Bernstein und Rostrot bleiben Hinweisen und Fehlern vorbehalten.
  Alle Textfarben erfüllen WCAG AA.
- Ein- und ausklappbare Seitenleiste links statt Kopfzeile, mit Schnellzugriff auf alle
  Projekte. Auf kleinen Bildschirmen öffnet sie sich als Overlay-Menü.
- Umschalter Hell, Dunkel und System. Auswahl und Zustand der Seitenleiste bleiben im
  Browser gespeichert und werden ohne Aufblitzen geladen.
- Eigener Symbolsatz als SVG.
- Eigener Bestätigungsdialog statt Browser-Abfrage beim Löschen, Widerrufen und Verwerfen.
- Rückmeldungen erscheinen als Toast; Bestätigungen verschwinden von selbst, Warnungen und
  Fehler bleiben bis zum Schließen.
- Versionsnummer in der Seitenleiste und auf der Anmeldeseite.

### Betrieb

- Versionierte Image-Tags entstehen nur noch aus Git-Tags und werden nie überschrieben.
  Pushes auf `main` aktualisieren ausschließlich `latest`.
- Schnellere Pipeline: Das Image wird nur noch einmal gebaut, Smoke-Test und Scan laufen
  parallel, und ein dauerhafter BuildKit-Builder auf dem Runner behält den Cargo-Cache.

## 0.1.0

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
