# subraum: Erledigt und offen

Stand: 2026-12-31. Diese Seite ist der Überblick. Einzelheiten
stehen in der Anforderungsliste
([`superpowers/plans/2026-12-25-anforderungen.md`](superpowers/plans/2026-12-25-anforderungen.md),
Nummern A1 bis B21) und in den einzelnen Plänen unter `superpowers/plans/`.

Zeichen: `[x]` erledigt, `[~]` in Arbeit oder nur zum Teil erledigt, `[ ]` offen.
„Am Bildschirm ungesehen“ heißt: gebaut und automatisch getestet, aber noch
von keinem Menschen in der App geprüft.

**Pflege:** Wer etwas abschließt, ausrollt oder neu aufnimmt, ändert hier die
Zeile und das Datum oben. Neue Anforderungen kommen zuerst in die
Anforderungsliste, dann hierher.

**Board:** Aus dieser Datei entsteht das Kachel-Board (`node tools/board/build.mjs`,
Ergebnis `docs/board.html`). Jede Zeile mit Kästchen ist eine Kachel. Der
unsichtbare Kommentar am Zeilenende trägt, was das Board zusätzlich braucht:
`id` (Name der Kachel), `titel` (nur wenn der Zeilenanfang nicht taugt), `nach` (braucht zuerst), `prüft` (nimmt diese Kacheln
ab), `stand` (`offen`, `geplant`, `arbeit`, `gemacht`, `fertig`; nur wenn das
Kästchen nicht reicht) und `wer`. Eine Aufgabe je Zeile. „Gemacht“ heißt
gebaut, aber noch von keinem Menschen geprüft: Das gilt von selbst, solange
eine offene Zeile sie mit `prüft` nennt.

## 1. Was läuft wo

| Ort | Stand |
| --- | --- |
| `main` (GitHub) | einziger Zweig; enthält alles unten als erledigt Markierte |
| Produktion subraum.cc (Signaling, Website) | Tag `prod-init-2026-12-31c`, Mesh-Protokoll 2, passend zur veröffentlichten App 0.4.0 |
| Testserver LXC 115 (Singularity) | **B9 ausgerollt am 2026-12-29** (Image `b9-fb65b61`, Protokoll 14, Schema 15), Daten des Neuaufsatzes vom 2026-12-28 behalten; Sicherung davor in `/root/backups/before-b9-20261229-184527/`. Passende App: `test-build/0.5.0-p14-fb65b61/` |
| Veröffentlichte App | 0.4.0 (Mesh). Der Server-Modus ist nicht veröffentlicht. |

## 2. Erledigt

### Mesh (serverlos)
- [x] App 0.4.0 veröffentlicht: Sprach-Mesh, PQC-Schlüsseltausch, Kanäle, Stream-Deck-Plugin <!-- id: MESH-040 -->
- [x] Audit vom 2026-10-18 samt Entscheidungen umgesetzt (`docs/AUDIT-2026-10-18.md`) <!-- id: AUDIT -->
- [x] Kanal-Sprechtasten (Plan `2026-12-21-channel-talk-hotkeys.md`; die Kästchen im Plan sind nicht abgehakt) <!-- id: SPRECHTASTEN -->
- [x] Mesh-Protokoll 3 auf `main` (noch nicht veröffentlicht, siehe 4.1) <!-- id: MESH-P3 | nach: MESH-040 -->

### Server-Modus „Singularity“
- [x] Teil 1 Fundament: Mitglieder, Rollen, Kanalbaum, Einladungen, Besitzer-Code <!-- id: T1 -->
- [x] Teil 2 Funk: Sprache über den Server, UDP und WebSocket-Rückfall, E2E-Kanäle <!-- id: T2 | nach: T1 -->
- [x] Teil 3 Flüstern: Flüsterlisten, Sperren, Führungskreis (bis auf die Handprüfung, siehe 4.2) <!-- id: T3 | nach: T2 -->
- [x] Teil 4a Text: Textkanäle, Chat im Funkkanal, Bearbeiten, Löschen, Suche <!-- id: T4A | nach: T3 -->
- [x] Teil 4b Dateien, Teil 4c Linkvorschau und GIF-Suche <!-- id: T4B | nach: T4A -->
- [x] Moderation: Rang, Kick, Bann, Verschieben, Serverpasswort (Protokoll 10) <!-- id: MOD | nach: T4A -->
- [x] A1: Stummschalten durch Moderatoren, Adress-Sperre, Besitz übertragen (Protokoll 11) <!-- id: A1 | nach: MOD -->
- [x] B1: Sichtbarkeit von Kategorien und Kanälen (Protokoll 12) <!-- id: B1 | nach: A1 -->
- [x] B2: Kanalsymbole (am Bildschirm ungesehen) <!-- id: B2 -->
- [x] B3 Stufe 1: Erwähnungen mit @ und # (nur Oberfläche; am Bildschirm ungesehen) <!-- id: B3-1 | titel: B3 Stufe 1: Erwähnungen mit @ und # | nach: T4A -->
- [x] B8: Rangregel beim Löschen fremder Nachrichten <!-- id: B8 | nach: B1 -->
- [x] B11 Schritt 1: Bedienbarkeit, Auswahl aus der Prüfung (Plan `2026-12-25-singularity-bedienbarkeit-1.md`, 18 von 18) <!-- id: B11-1 | titel: B11 Schritt 1: Bedienbarkeit | nach: B7 | stand: gemacht -->
- [x] B15 Schritt 1: Chat-Gestaltung, Emoji, Formatierung, Syntaxfarben (Plan `2026-12-25-singularity-chat-1.md`, 15 von 15) <!-- id: B15-1 | titel: B15 Schritt 1: Chat-Gestaltung | nach: T4A | stand: gemacht -->
- [x] Dateien per Ziehen-und-Ablegen und Einfügen, Chat-Knopf in der Funkleiste <!-- id: ABLEGEN | nach: T4B -->

### Korrekturen vom 2026-12-28
- [x] Windows-Build wieder grün: nach Tauri 2.13 passten die eigenen WebView2-Versionen nicht mehr, und ein Windows-Feature fehlte (`3ce4a17`). War seit 2026-12-25 rot, weil die Testsuite nur unter Linux baut. Windows-App 0.5.0 in `test-build/0.5.0-p13-3ce4a17/` <!-- id: WIN-BUILD | nach: TAURI -->

### Korrekturen vom 2026-12-25 abends
- [x] Mesh-Client prüft beim festgelegten Zertifikat jetzt auch die Signatur des Handshakes (`signaling.rs`)
- [x] Abdämpfen steht bei frischer Installation auf 75 % statt 0 %
- [x] Leerzeichen vor „·“ in der Fußzeile zur Verschlüsselung (am Bildschirm ungesehen)

### Pläne und Entwürfe vom 2026-12-25 abends (nur Dokumente, nichts gebaut)
- [x] Plan Protokoll 13 (`plans/2026-12-26-singularity-protokoll-13.md`), acht Entscheidungen offen <!-- id: PLAN-P13 -->
- [x] Entwurf Forum auf die Entscheidungen umgearbeitet, sechs Punkte offen <!-- id: ENTWURF-B4 -->
- [x] Entwurf Bildschirmübertragung umgearbeitet, sechs Punkte offen <!-- id: ENTWURF-B5 -->
- [x] Bot-Entwurf auf die HTTP-Schnittstelle mit Token umgearbeitet, sieben Punkte offen <!-- id: ENTWURF-BOTS -->
- [x] Entwurf und Plan Community-Einstieg (`plans/2026-12-26-singularity-onboarding.md`) <!-- id: PLAN-B9 -->

### Prüfungen und Dokumente
- [x] Sicherheitsprüfung (`plans/2026-12-22-security-review.md`, 36 von 39; die drei offenen stehen in 4.2 und 4.5)
- [x] B7: Bedienbarkeits-Prüfung, 68 Befunde (`specs/2026-12-25-bedienbarkeit-review.md`) <!-- id: B7 -->
- [x] Codex-Dokumente gegengeprüft; daraus der Fehler bei Dateiübertragungen behoben (`4d8f87e`)
- [x] B12: Projektdoku, erste Fassung in `docs/projekt/` (Pflegeregeln von Torsten nicht bestätigt) <!-- id: B12 -->
- [x] **UDP 8443 zum Testserver ist offen** (Torsten hat ihn am 2026-12-31 in der Firewall des Hosters freigegeben): Testpakete von außen kommen auf dem Proxmox-Host an und werden an LXC 115 weitergeleitet. Vorher lief Funk dort nur über WebSocket <!-- id: UDP-8443 | nach: T2 -->
- [x] Aufgabenboard: Kacheln mit Abhängigkeiten, erzeugt aus dieser Datei (`tools/board/`), Pflegeregel in `CLAUDE.md` (2026-12-29) <!-- id: BOARD -->
- [x] B13, B14: Gestaltungs- und Flüsterfragen entschieden <!-- id: B13 | titel: B13, B14 Gestaltungs- und Flüsterfragen -->
- [x] B21: Kosten der Mobil-Stores recherchiert (99 USD im Jahr bei Apple, 25 USD einmalig bei Google; `specs/2026-12-25-steam-signatur-stores-design.md`) <!-- id: B21 -->

### Website und Aufräumen (2026-12-25)
- [x] subraum.cc: Statustabelle, laufende Arbeiten, Docker-Anleitung für den Server, sechs neue Bildschirmfotos in zwei Gruppen <!-- id: WEBSITE | titel: Website subraum.cc überarbeitet -->
- [x] Alle Zweige in `main` zusammengeführt und gelöscht

### Abhängigkeiten mit Sicherheitsmeldungen (2026-12-25)
- [x] `rusqlite` 0.44, `serde_json`, `tokio`, `url`, `cookie`, `rustix`, `quick-xml`; im Plugin `ws`, `semver` (`777b679`) <!-- id: LIBS | titel: Bibliotheken mit Sicherheitsmeldungen -->
- [x] Dieselben drei (`serde_json`, `tokio`, `url`) in der Produktion ausgerollt <!-- id: LIBS-PROD | titel: Bibliotheken in der Produktion ausgerollt | nach: LIBS -->
- [x] Tauri 2.13: behebt `tao` und `glib` (`d34842a`); die echte Linux-App startet damit unter Xvfb, das Fenster lädt (`e2e/desktop.sh`) <!-- id: TAURI -->
- [x] Mesh auf `webrtc` 0.21 umgestellt: `curve25519-dalek` 4 und `crypto-bigint` sind weg; der OSV-Abgleich meldet keine Lücke mit Korrektur mehr. Geprüft mit Tests (macOS, Linux) und einem 3-Teilnehmer-Mesh in Containern; echte Geräte stehen aus (siehe 4.2) <!-- id: WEBRTC -->
- [x] `x25519-dalek` und `ed25519-dalek` 3, also `curve25519-dalek` 5.1 für unsere eigenen Schlüssel (`676945c`), auf LXC 115 ausgerollt <!-- id: DALEK | titel: Eigene Schlüssel auf neue dalek-Versionen -->

## 3. In Arbeit

- [~] **Protokoll 13** (Plan `plans/2026-12-26-singularity-protokoll-13.md`): gebaut, geprüft, auf `main`, auf LXC 115 ausgerollt (21:38 UTC), macOS-App in `test-build/0.5.0-p13-f71e4ac/`. Reaktionen, Erwähnungen mit Zähler, Systemmeldung und Ton, Mitgliederspalte; Test Server gegen Client mit 47 Prüfungen. **Am Bildschirm hat es niemand gesehen, der Ton wurde nie gehört.** Offen ist nur noch deine Prüfung nach der Liste „Am Bildschirm zu prüfen“ am Ende des Plans. <!-- id: P13 | nach: PLAN-P13, B1, B3-1, B11-1, B15-1 -->

## 4. Offen

### 4.1 Veröffentlichung
- [ ] App-Version mit Mesh-Protokoll 3 veröffentlichen; erst danach darf die Produktion von `main` gebaut werden <!-- id: REL-MESH | titel: App mit Mesh-Protokoll 3 veröffentlichen | nach: MESH-P3, P-MESH -->
- [ ] Der Server-Modus ist als experimentell hinter einem Schalter; über eine Veröffentlichung ist nicht entschieden <!-- id: REL-SM | titel: Server-Modus veröffentlichen | nach: P-UI, P-T3, P-P13, REL-MESH | wer: Torsten -->

### 4.2 Prüfungen durch Torsten (niemand hat es bisher laufen sehen)
- [ ] Am Bildschirm: Text, Dateien, Suche, Linkvorschau, GIF-Suche, Moderation, Serverpasswort, Ziehen-und-Ablegen, Chat-Knopf, Kanalsymbole, Erwähnungen, Sichtbarkeit <!-- id: P-UI | titel: Server-Modus am Bildschirm prüfen | prüft: T4A, T4B, MOD, A1, B1, B2, B3-1, ABLEGEN -->
- [ ] Handprüfung Teil 3 mit drei Personen, mindestens eine unter Windows (elf Punkte im Plan `2026-12-22-singularity-3-fluestern.md`, Schritt 4) <!-- id: P-T3 | prüft: T3 -->
- [ ] Protokoll 13 am Bildschirm und mit Ton prüfen: Liste „Am Bildschirm zu prüfen“ am Ende des Plans `2026-12-26-singularity-protokoll-13.md` <!-- id: P-P13 | prüft: P13 -->
- [ ] **Mesh nach der `webrtc`-Umstellung mit echten Geräten:** zwei bis drei Personen, mindestens eine unter Windows, mindestens eine hinter einem anderen Router; hören und gehört werden, Neuverbindung nach WLAN aus und an, serverloser 1:1-Modus. Vor jeder Veröffentlichung nötig. <!-- id: P-MESH | prüft: WEBRTC -->
- [ ] **Funk über UDP auf dem Testserver:** in der App einem Funkkanal beitreten und prüfen, dass kein Rückfall auf WebSocket angezeigt wird; hören und gehört werden <!-- id: P-UDP | prüft: UDP-8443 -->
- [ ] Sendesperre nach echter Netzunterbrechung (WLAN länger als 15 s aus)
- [ ] Dependabot-Seite auf GitHub ansehen: stimmt die Zahl der Meldungen mit unserem Stand überein
- [ ] Nach den Bibliothekswechseln auf LXC 115: Login, Text, Datei, Funk einmal von Hand <!-- id: P-LIBS | titel: Testserver nach Bibliothekswechsel prüfen | prüft: LIBS, DALEK -->

### 4.3 Geplant oder entschieden, noch nicht gebaut
- [ ] **B4 Forum** (Teil 5): Entwurf ist umgearbeitet, alle Punkte entschieden (Moderation bearbeitet überall). Nächster Schritt: Plan. Beginnt bei Protokoll 14. <!-- id: B4 | nach: ENTWURF-B4, P13 -->
- [ ] **B5 Vorversuche zur Bildschirmübertragung:** vier Versuche zu Codec, Webview ohne Decoder und C-Bibliothek im Paket. Nächster Schritt. <!-- id: B5-V -->
- [ ] **B5 Bildschirmübertragung** (Teil 8): Entwurf ist umgearbeitet; drei Punkte entschieden, drei (Pflicht-Codec, Webview ohne Decoder, C-Bibliothek im Paket) warten auf die Vorversuche. Danach Plan <!-- id: B5 | nach: E-B5 -->
- [x] **B9 Community-Einstieg** (Regeln, Interessen, automatische Rollen): gebaut und geprüft am 2026-12-29 (12 Aufgaben, Schlussprüfung ohne wichtige Befunde), in `main` (`fb65b61`). Protokoll 14, Schema 15. Am Bildschirm ungesehen <!-- id: B9 | nach: PLAN-B9, B1, P13, B9-1, B9-2, B9-START, B9-3, B9-DOC | stand: gemacht -->
- [x] **B9 in `main` übernommen** (`fb65b61`, 2026-12-29); CI: Testsuite, Windows, Linux grün <!-- id: B9-MERGE | nach: B9 -->
- [x] **B9 auf LXC 115 ausgerollt** (2026-12-29, 18:45 UTC, Image `b9-fb65b61`, Daten behalten); Windows-App 0.5.0 mit Protokoll 14 in `test-build/0.5.0-p14-fb65b61/` <!-- id: B9-ROLL | nach: B9-MERGE -->
- [ ] **B9 am Bildschirm prüfen:** Aufnahme-Seite, Regeln, Fragen, „Kanäle & Rollen“, Startkanal, Willkommen, Frist mit Funk-Abbruch <!-- id: P-B9 | prüft: B9 | nach: B9-ROLL | wer: Torsten -->
- [x] **B23 Servereinstellungen als Seite** über die volle App-Breite, Abschnitte links (Allgemein, Aufnahme, Rollen, Einladungen, Bannliste, Protokoll); Zahnrad-Menü nur noch Persönliches („App-Einstellungen“, „Servereinstellungen“). Gebaut und geprüft, in `main` (`badc746`, 2026-12-30); Bedienbarkeitsprüfung aus dem Code: 2 Muss und 13 Sollte behoben. Am Bildschirm ungesehen <!-- id: B23 | nach: B9 | stand: gemacht -->
- [x] **B24 Regeln immer abrufbar:** feste Zeile „§ Regeln“ oben im Kanalbaum, solange Regeln gelten (in `main`, am Bildschirm ungesehen) <!-- id: B24 | nach: B9 | stand: gemacht -->
- [ ] **B23 am Bildschirm prüfen:** Servereinstellungen (720 px, breites Fenster), Rollen nebeneinander, Aufnahme, Escape, Rückfrage „Änderungen verwerfen?“ beim Reiterwechsel, „§ Regeln“ <!-- id: P-B23 | prüft: B23, B24 | nach: B23 | wer: Torsten -->
- [ ] **B23 offene Kann-Punkte** der Bedienbarkeitsprüfung: Fokus nach Widerrufen (K9); Fenster „App-Einstellungen“ ohne eigenes Escape. K1, K2, K3 und K7 übernimmt B25 <!-- id: B23-KANN | nach: B23 -->
- [x] **B25 Neue Optik nach Entwurf A:** Linien und Feldränder heller in der ganzen App (Feldrand 3:1), grauer Hilfstext heller, Servereinstellungen links ausgerichtet, Rechte in vier Gruppen (Grundlagen, Moderation, Funk, Verwaltung) mit Zähler, einheitliche Abstände. Gebaut und geprüft (Review: 2 Fehler, 7 Risiken behoben), in `main`, am Bildschirm ungesehen <!-- id: B25 | nach: B23 | stand: gemacht -->
- [ ] **B25 am Bildschirm prüfen:** Linien und Felder überall (Mesh, Kanalbaum, Chat, Einstellungen), Regler, Rechte-Gruppen schmal (720 px) und breit <!-- id: P-B25 | prüft: B25 | nach: B25 | wer: Torsten -->
- [x] **B26 Fragen vergeben Rollen, von der Frage aus:** Rolle direkt an der Antwort wählen, „Passend machen“ mit konkretem Grund (Rang, Rechte), Rolle beim Speichern automatisch freigegeben (erst nachdem zu sehen war, was sie öffnet), Knopf „Ja/Nein-Frage“, Fehler erst beim Speichern. Nur App. Gebaut und geprüft (Review: 2 Fehler, 3 Risiken behoben), in `main`, am Bildschirm ungesehen <!-- id: B26 | nach: B9, B23 | stand: gemacht -->
- [ ] **B26 am Bildschirm prüfen:** Fragen „Spielst du Star Citizen?“ und „Spielst du World of Warcraft?“ mit Ja → Rolle anlegen, „Passend machen“, speichern; als neues Mitglied beitreten und Rolle bekommen <!-- id: P-B26 | prüft: B26 | nach: B26 | wer: Torsten -->
- [x] **B9 Teil 1:** frei wählbare Rollen, Fragen und Antworten, Seiten „Kanäle & Rollen“ und „Aufnahme“ (Aufgaben 1 bis 5, je geprüft; am Bildschirm ungesehen) <!-- id: B9-1 | nach: PLAN-B9 | stand: gemacht -->
- [x] **B9 Teil 2:** Regeln, Wartemarke, Willkommen, Nachweis der Zustimmung (ein Jahr nach Austritt gelöscht), Aufräumen (Aufgaben 6 bis 9, je geprüft; am Bildschirm ungesehen). Der Willkommenstext erscheint auch ohne Regeln einmal nach dem ersten Beitritt <!-- id: B9-2 | nach: B9-1 | stand: gemacht -->
- [x] **B9 Standard-Startkanal** (Torsten, 2026-12-29: „Es muss einen Default-Startkanal geben – den Startkanal muss man ändern können“): ohne Einstellung der erste Textkanal, den das Mitglied sieht; in „Aufnahme“ änderbar und auf „Standard“ zurücksetzbar (Aufgaben 7 und 9; am Bildschirm ungesehen) <!-- id: B9-START | nach: B9-1 | stand: gemacht -->
- [x] **B9 Teil 3:** bestehende Mitglieder erneut zustimmen lassen, mit Frist; wer bei Fristablauf im Funk ist, fliegt mit Grund „Regeln“ heraus; Rückkehr mit der Zustimmung allein (Aufgaben 10, 11; am Bildschirm ungesehen) <!-- id: B9-3 | nach: B9-2 | stand: gemacht -->
- [x] **B9 e2e, Doku, Prüfungen** (Aufgabe 12): `e2e/onboarding.sh` neu (24 Prüfungen), `singularity.sh`, `text.sh`, `whisper.sh` grün; CHANGELOG, Betreiber-README, Datenschutzerklärung <!-- id: B9-DOC | nach: B9-3 -->
- [x] **Datenschutzerklärung:** Abschnitt „Beta und öffentlicher Testserver“ in fünf Sprachen, auf subraum.cc seit 2026-12-31. Sagt Sicherungen von höchstens 7 Tagen zu <!-- id: PRIV-SG -->
- [x] **Sicherungen auf LXC 115 begrenzen:** tägliche Sicherung um 04:30 UTC, die nach 7 Tagen von selbst löscht (`deploy/singularity/backup.sh` und Timer), seit 2026-12-31 aktiv; ältere Stände gelöscht <!-- id: BACKUP-115 | nach: PRIV-SG -->
- [x] **Clippy-Fehler in `companion-core/src/pc.rs`** (`double_must_use`, neueres Rust im Testimage), behoben mit `9a38679` <!-- id: CLIPPY-PC -->
- [ ] **A2 und B6 Bots:** Entwurf ist umgearbeitet, alle Punkte entschieden (volle Moderation als zweite Lieferung, Übergangszeit bei neuer Schnittstellen-Version). Nächster Schritt: Entwurf an die Entscheidungen angleichen, dann Plan <!-- id: A2 | nach: ENTWURF-BOTS -->
- [ ] **B11, B15:** die weiteren Schritte nach Schritt 1 <!-- id: B11 | titel: B11, B15 weitere Schritte (Bedienbarkeit, Chat) | nach: B11-1, B15-1 -->
- [ ] **B20 Herkunftsnachweis der Pakete** (Teil A): Build-Bescheinigungen und cosign für alle Pakete; entschieden und geplant (`plans/2026-12-25-steam-signatur.md`), nichts gebaut. Kann sofort beginnen <!-- id: B20-A | stand: geplant -->
- [ ] **B20 Windows-Installer signieren** (Teil B): derselbe Plan, nichts gebaut. Wartet auf das Zertifikat <!-- id: B20-B | nach: OV | stand: geplant -->
- [ ] **B19 Steam** (Teil C): derselbe Plan, nichts gebaut. Wartet auf Konto, Impressum und den veröffentlichten Server-Modus <!-- id: B19 | nach: STEAM-KONTO, IMPRESSUM, REL-SM | stand: geplant -->
- [ ] **B16 Personalisierbare Einladungslinks:** Entwurf fehlt <!-- id: B16 -->
- [x] **B27 Wegwerf-Versuch Funk im Browser** (2026-12-31): Rust-Kern läuft in Chrome und Firefox, auch im E2E-Kanal und mit dem nativen Client; Werte in `spikes/web-voice/README.md` <!-- id: B27-V -->
- [ ] **B27 Hörprobe:** Versuch mit echtem Mikrofon in Chrome und Firefox, dazu Safari auf dem Mac <!-- id: P-B27-V | prüft: B27-V | wer: Torsten -->
- [ ] **B27 Web-App für den Singularity-Server:** Gäste ohne App sprechen und hören im Browser und werden mit der App zum Mitglied. Grundsätze entschieden, Entwurf fehlt <!-- id: B27 | nach: B27-V -->
- [x] **B28 Beta-Seite und Autoupdate:** `subraum.cc/beta` mit Windows-App und Server zum Herunterladen, die Beta-App aktualisiert sich selbst. Nur Server-Modus, LXC 115 ist der öffentliche Testserver. Entwurf freigegeben 2026-12-31, Plan `plans/2026-12-31-beta-autoupdate.md`; App, Workflow und Seite auf `main`; `subraum.cc/beta` online, aktuell 0.5.0-beta.3 (2026-12-31). Geprüft: unter Windows neben 0.4.0, Update per Klick von beta.2 auf beta.3 mit Neustart (Tresor und Server bleiben, im Funk gesperrt), falsch signierte Installer abgelehnt, Server-Paket, Beitritt zum Testserver <!-- id: B28 -->
- [x] **B29 Ton beim Beitritt zum Funkkanal** (2027-01-01): kurzer Ton, wenn jemand meinen Funkkanal betritt (Server-Modus), abschaltbar, im Streamer-Modus still. Der Streamer-Modus hat dafür einen Schalter in den App-Einstellungen. Auf `main`, ungehört, in keiner Beta <!-- id: B29 | nach: T2 -->
- [ ] **B29 anhören:** Ton im Funk, Streamer-Modus an und aus, Lautstärke neben Sprache <!-- id: P-B29 | prüft: B29 | wer: Torsten -->
- [x] **B28 Linkvorschau von `/beta`:** eigene Beschreibung statt „Serverlos … Ende-zu-Ende verschlüsselt“, was für die Beta nicht stimmt; auf subraum.cc seit 2026-12-31 <!-- id: B28-OG | titel: B28 Linkvorschau der Beta-Seite | nach: B28 -->
- [ ] **Testeraufruf veröffentlichen:** Grafiken „Wie sehr hasst du Discord?“ und „WIR SUCHEN DICH!“ liegen fertig in `store-art/tester/` (1080×1080 und 1920×1080, nicht im Git). Erst posten, wenn `subraum.cc/beta` erreichbar ist (seit 2026-12-31 der Fall) <!-- id: TESTERAUFRUF | titel: Testeraufruf veröffentlichen | nach: B28, B28-OG, IMPRESSUM, PRIV-SG | wer: Torsten -->
- [ ] **Fehler im Discord melden** (Entwurf vom 2026-11-23): kein Plan, kein Code, steht nicht in der Anforderungsliste <!-- id: DISCORD -->
- [ ] **Singularity-Cloud** (Plan von Codex, 16 Punkte): nicht begonnen, nicht beauftragt <!-- id: CLOUD -->
- [~] **Teil 6 Rechte, Moderation, Betrieb:** Stummschalten, Kick und Bann sind gebaut; offen sind Rechte je Kanal, Melden, das Kubernetes-Manifest und die Prüfung gegen die Store-Richtlinie. Kein eigener Entwurf. <!-- id: T6 | nach: MOD, A1 -->
- [ ] **Teil 7 Föderation:** kein Entwurf (vorbereitet sind Nachrichten-Kennungen und Ereignisse) <!-- id: T7 | nach: T4A -->

### 4.4 Abhängigkeiten ohne Sicherheitsgrund
- [ ] B17 Rest: `cpal`, `axum`, `tokio-tungstenite`, `rand`, `rcgen`, `ml-kem` und die übrigen Krypto-Pakete auf neue Hauptversionen <!-- id: B17 | nach: LIBS, WEBRTC, DALEK -->
- [ ] B18: React 19, TypeScript 7, Vite 8 <!-- id: B18 -->

### 4.5 Entscheidungen, die bei Torsten liegen
- [ ] Bildschirmübertragung: Pflicht-Codec, Webview ohne Decoder, C-Bibliothek im Paket (erst nach den Vorversuchen) <!-- id: E-B5 | titel: B5 Entscheidungen nach den Vorversuchen | nach: B5-V, ENTWURF-B5 -->
- [ ] SUB-07 und SUB-02 aus der Sicherheitsprüfung
- [x] Build-Bescheinigungen (attestations) in den Workflows: ja, zusammen mit cosign (2026-12-25, B20)
- [ ] OV-Zertifikat für Windows kaufen (Plan `2026-12-25-steam-signatur.md`, Schritt B1) <!-- id: OV -->
- [ ] Steamworks-Konto anlegen, 100 USD zahlen, App-ID nennen (derselbe Plan, Schritte C1 bis C4) <!-- id: STEAM-KONTO -->
- [ ] Android-Signierschlüssel erzeugen und sichern (derselbe Plan, Schritt D1) <!-- id: ANDROID-KEY -->
- [ ] e2e-Skripte in der CI laufen lassen
- [ ] KLIPY-Produktivzugang für die GIF-Suche <!-- id: KLIPY | nach: T4B -->
- [ ] Pflegeregeln für `docs/projekt/` bestätigen <!-- id: PFLEGE | nach: B12 -->

### 4.6 Bekannte Mängel und Kleinigkeiten
- [ ] B10 Doku aufräumen: 28 gesammelte Widersprüche; `docs/projekt/Stand.md` ist veraltet <!-- id: B10 -->
- [~] Kanalnamen im Baum: mehr Platz geschaffen und Tooltip ergänzt; lange Namen in einer vollen Funkzeile werden weiter gekürzt (mehr braucht eine Gestaltungsentscheidung, etwa ein Symbol statt des Worts „Chat“)
- [ ] TURN ist nicht in Betrieb; der Schalter in der App bewirkt nichts
- [x] **Impressum:** Angaben von raumdock.org in fünf Sprachen, auf subraum.cc seit 2026-12-31 <!-- id: IMPRESSUM -->
- [ ] Messung zum Bündeln von Sprachpaketen (`Enhancements.md`), zurückgestellt
- [ ] macOS-, Android- und Flatpak-Pakete sind unsigniert (Plan in B20; macOS bei Apple erst mit dem iOS-Build) <!-- id: UNSIGNIERT | nach: B20-A, ANDROID-KEY -->
