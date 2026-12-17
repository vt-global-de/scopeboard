# Scopeboard-Roadmap bis 1.0.0

Scopeboard ist ein Projektmanagement-Werkzeug: Projektpläne liegen als Markdown in Git,
Scopeboard macht sie als Kanban-Board sichtbar und bearbeitbar. Bis 1.0.0 soll dieses
Grundkonzept zuverlässig funktionieren und modern aussehen, ohne den Funktionsumfang
aufzublähen.

Die Roadmap beschreibt Richtung und Reihenfolge, keine Termine. Erkenntnisse aus dem
Betrieb können Punkte verschieben. Verfügbar ist eine Funktion erst, wenn sie im
CHANGELOG eines Releases steht.

## Releases

- 0.x-Versionen werden in GitLab getaggt (`v0.x.y`) und als Image veröffentlicht. Sie
  laufen intern in dev und bei Bedarf in test.
- Auf GitHub erscheint Scopeboard mit 1.0.0, dann aber mit der vollständigen Historie:
  alle Commits seit 0.1.0 mit ihren echten Daten, alle Tags ab `v0.1.0` und je Version
  ein Release mit den Notizen aus dem CHANGELOG und dem ursprünglichen Datum. Vorher
  geht nichts online.
- Damit das sauber aufgeht, bekommt jede Version einen eigenen Release-Commit (Version in
  `Cargo.toml`, CHANGELOG, Roadmap) mit Tag in GitLab. Neue Commits enthalten keine
  internen Hostnamen, Zugangsdaten oder personenbezogenen Daten.
- Bis 1.0.0 dürfen sich Dateiformat und REST-API noch ändern. Jede Änderung daran steht
  im CHANGELOG, mit Hinweisen zur Umstellung.

## 0.1 — Grundgerüst · Veröffentlicht

- Board, Karten, Scope, Verlauf, Markdown-Import und Entwürfe mit Konfliktauflösung.
- Git-Betriebsarten `local` und `remote`, Live-Aktualisierung, REST-API mit API-Tokens.
- PostgreSQL, Ersteinrichtung im Browser, Container-Image und GitLab-CI.

## 0.2 — Gestaltung und Navigation · Veröffentlicht

Ziel: eine ruhige, moderne Arbeitsumgebung.

- Farbwelt aus matten, gedeckten Waldtönen. Eine Hauptfarbe (Moosgrün) und höchstens
  zwei zurückhaltende Akzente (etwa warmes Bernstein für Hinweise und ein gedämpftes
  Rostrot für Fehler und Löschen). Keine bunten Flächen.
- Gestaltungssystem mit Design-Tokens für Farben, Abstände, Radien, Schatten und Schrift,
  einheitlich für helles und dunkles Theme.
- Ein- und ausklappbare Seitenleiste links statt Kopfzeile: Projekte, Entwürfe, Konto,
  Administration. Der Zustand bleibt gespeichert. Auf dem Smartphone wird daraus ein
  Overlay-Menü.
- Umschalter Hell, Dunkel und System, gespeichert pro Konto und als Cookie, damit beim
  Laden nichts aufblitzt.
- Einheitliche Bausteine: Schaltflächen, Felder, Auswahllisten, Tabs, Badges, leere
  Zustände, Ladeanzeigen. Eigene Dialoge und Benachrichtigungen (Toasts) statt
  Browser-`confirm`.
- Ein schlanker eigener Symbolsatz als SVG, ohne externe Abhängigkeiten.
- Lesbarkeit und Barrierefreiheit: Kontraste nach WCAG AA, sichtbarer Fokus,
  Tastaturbedienung, Unterstützung von `prefers-reduced-motion`.

## 0.3 — Sprachen

Ziel: Scopeboard vollständig auf Deutsch und Englisch.

- Englisch ist die Standardsprache, Deutsch eine zusätzliche Übersetzung.
- Umschalter DE/EN in der Seitenleiste, gespeichert pro Konto. Der Startwert kommt aus
  `Accept-Language`, ohne passende Angabe gilt Englisch.
- Standardspalten des Boards (Backlog, Ready, In progress, Review, Done) erscheinen in
  der gewählten Sprache, solange sie nicht umbenannt wurden.
- Alle Texte der Oberfläche, Fehlermeldungen des Servers und der API in beiden
  Sprachen. Datums- und Zahlenformate passend zur Sprache.
- Ein Test stellt sicher, dass in keiner Sprache ein Text fehlt.
- Die Sprache des Planungs-Repos bleibt unabhängig davon. Commit-Texte und
  Dateistrukturen ändern sich mit dem Umschalter nicht.
- Pipeline auf etwa 8 Minuten bringen (Ziel wie bei Scope): Server ohne LTO bauen, Test
  und Image-Build parallel, Jobzeiten mit warmem Cache auswerten.

## 0.4 — Administration · Umgesetzt, Release offen

Ziel: Konten und Zugriffe im Browser nachvollziehen und steuern.

- Bereich *Administration* mit Unterseiten für Konten, Zugriffsprotokoll und System.
- Konten: anlegen, bearbeiten, sperren, Passwort setzen, Rolle ändern, aktive Sitzungen
  einsehen und beenden. Der letzte aktive Admin bleibt geschützt.
- Zugriffsprotokoll in PostgreSQL: Anmeldungen (erfolgreich und fehlgeschlagen),
  Abmeldungen, Ersteinrichtung, Passwort- und Rollenänderungen, API-Tokens anlegen und
  löschen, gesperrte Anmeldeversuche. Mit Zeit, Konto, Client-Adresse und Ergebnis.
  Filter nach Zeitraum, Konto und Ereignis, Export als CSV.
- Aufbewahrungsdauer für das Protokoll einstellbar, alte Einträge werden automatisch
  gelöscht.
- Systemseite: Version, Git-Modus und Stand, letzter Abruf, offene Entwürfe,
  Datenbankstatus, Speicherbelegung des Planungs-Repos.
- Eigene Sitzungen unter *Konto* einsehen und beenden.

## 0.5 — Projektmanagement im Kern

Ziel: das Grundkonzept so gut beherrschen, dass es im Alltag Freude macht.

- Board: flüssigeres Drag-and-drop mit Platzhalter, Tastaturbedienung,
  WIP-Limits sichtbar, Spalten einklappbar.
- Karten: Detailansicht als Seitenpanel neben dem Board, Markdown-Editor mit Vorschau,
  Checklisten-Fortschritt auf der Karte, Fälligkeitsdatum, Priorität, Zuständige,
  Labels in gedeckten Farben aus der Palette.
- Filter und Suche im Board (Text, Label, Zuständige, Priorität) und eine globale Suche
  über alle Projekte.
- Projektübersicht mit Fortschritt, letzter Aktivität und Archiv für abgeschlossene
  Projekte. Erledigte Karten lassen sich archivieren, ohne die Historie zu verlieren.
- Verlauf: lesbarer Vergleich zwischen Kartenständen.

## 0.6 — Stabilität, Datenbank und Betrieb

Ziel: verlässlicher Betrieb ohne Überraschungen.

- Datenbank: Migrationen mit Test gegen ein leeres und ein befülltes Schema,
  regelmäßiges Aufräumen abgelaufener Sitzungen und alter Protokolleinträge, Indizes
  für Protokoll und Entwürfe, Verbindungsabbrüche ohne Neustart überstehen.
- Planungs-Repo: Konsistenzprüfung beim Start, `git gc` im Hintergrund,
  CLI-Befehl zum Neuaufbau des Index aus Git.
- Backup und Wiederherstellung dokumentiert und einmal durchgespielt (PostgreSQL-Dump und
  Volume mit dem Planungs-Repo).
- Optional JSON-Logs für Loki und ein Prometheus-Endpunkt mit den wichtigsten
  Kennzahlen.
- CI: `cargo audit` beziehungsweise `cargo deny` für Abhängigkeiten und Lizenzen,
  Browser-Tests der wichtigsten Abläufe (Einrichtung, Anmeldung, Karte anlegen und
  verschieben, Konflikt).
- CI: Versionierte Image-Tags nur noch aus Git-Tags. Pushes auf `main` aktualisieren
  ausschließlich `latest`, damit ein veröffentlichtes `0.x.y` nicht nachträglich
  überschrieben wird.
- CI: Image als Multi-Arch-Image für `linux/amd64` und `linux/arm64` bauen und
  veröffentlichen, wie bei Scope. Heute gibt es nur `amd64`.
- GitLab-Release mit den Notizen aus dem CHANGELOG automatisch beim Tag anlegen.
- Leistung mit großen Boards (mehrere hundert Karten) prüfen.

## 0.9 — Freigabe-Vorbereitung

Ziel: alles, was 1.0.0 verspricht, ist festgelegt und erprobt.

- Dateiformat v1 (`SCOPE.md`, `board.yml`, `tasks/<ID>.md`) als Spezifikation
  dokumentiert und eingefroren, mit Prüfung beim Einlesen und verständlichen
  Fehlermeldungen bei ungültigen Dateien.
- Englisch als Grundlage im Code: Seitenpfade (heute etwa `/anmelden`), Bezeichner und
  Quelltexte der Oberfläche auf Englisch, Deutsch nur als Übersetzung. Alte deutsche
  Pfade leiten weiter.
- REST-API v1 dokumentiert (OpenAPI) und eingefroren.
- Remote-Modus mit einem bestehenden GitLab-Planungs-Repo erprobt, inklusive
  vorhandener Markdown-Dateien, Webhook und Wechsel von `local` auf `remote`.
- Sicherheitsdurchsicht: Header, Sitzungen, Rechte, Abhängigkeiten.
- Englische Dokumentation, Screenshots, LICENSE, CONTRIBUTING und SECURITY für GitHub.
- Veröffentlichung der Historie vorbereiten, ohne etwas zu pushen:
  - Historie erneut auf Secrets, interne Hosts und personenbezogene Daten prüfen.
  - In einem separaten Klon mit `git filter-repo` aufbereiten: interne Hosts
    (Registry, GitLab) durch Platzhalter ersetzen, Autor auf die GitHub-Adresse
    umschreiben, Verweise auf interne Projekte entfernen. Commit-Daten bleiben erhalten,
    GitLab bleibt unverändert.
  - Entscheiden, ob `Co-Authored-By`-Zeilen bleiben.
  - Tags `v0.1.0` bis zur aktuellen Version im aufbereiteten Klon setzen. Für 0.3.0 fehlt
    in der Historie der Versionssprung (der Code nennt dort noch 0.2.0): entweder beim
    Aufbereiten korrigieren oder den Tag trotzdem setzen und es im Release vermerken.
  - Release-Notizen je Version aus dem CHANGELOG mit Originaldatum vorbereiten.

## 1.0.0 — Erste öffentliche Version

- Veröffentlichung auf GitHub mit stabilem Dateiformat v1 und REST-API v1, in einem
  Schritt mit vollständiger Historie, allen Tags und Releases ab 0.1.0.
- Ab hier gilt Semantic Versioning für Dateiformat, API und Konfiguration.

## Nach 1.0.0 (Ideen)

- Anmeldung über OIDC (Authentik) wie bei Scope.
- Benachrichtigungen, zum Beispiel bei Fälligkeit oder Erwähnung.
- MCP-Server und VS-Code-Erweiterung, damit KI-Assistenten direkt mit Boards arbeiten.
- Mehrere Planungs-Repos pro Instanz.
