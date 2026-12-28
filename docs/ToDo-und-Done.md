# subraum: Erledigt und offen

Stand: 2026-12-28, 21:25 UTC. Diese Seite ist der Überblick. Einzelheiten
stehen in der Anforderungsliste
([`superpowers/plans/2026-12-25-anforderungen.md`](superpowers/plans/2026-12-25-anforderungen.md),
Nummern A1 bis B21) und in den einzelnen Plänen unter `superpowers/plans/`.

Zeichen: `[x]` erledigt, `[~]` in Arbeit oder nur zum Teil erledigt, `[ ]` offen.
„Am Bildschirm ungesehen“ heißt: gebaut und automatisch getestet, aber noch
von keinem Menschen in der App geprüft.

**Pflege:** Wer etwas abschließt, ausrollt oder neu aufnimmt, ändert hier die
Zeile und das Datum oben. Neue Anforderungen kommen zuerst in die
Anforderungsliste, dann hierher.

## 1. Was läuft wo

| Ort | Stand |
| --- | --- |
| `main` (GitHub) | einziger Zweig; enthält alles unten als erledigt Markierte |
| Produktion subraum.cc (Signaling, Website) | Tag `prod-init-2026-12-25b`, Mesh-Protokoll 2, passend zur veröffentlichten App 0.4.0 |
| Testserver LXC 115 (Singularity) | **Leer neu aufgesetzt am 2026-12-28** (Image `fresh-3ce4a17`, Protokoll 13, Schema 12): neue Server-ID, keine Mitglieder; alte Daten samt `.env` in `/root/backups/before-fresh-20261228-211906/` |
| Veröffentlichte App | 0.4.0 (Mesh). Der Server-Modus ist nicht veröffentlicht. |

## 2. Erledigt

### Mesh (serverlos)
- [x] App 0.4.0 veröffentlicht: Sprach-Mesh, PQC-Schlüsseltausch, Kanäle, Stream-Deck-Plugin
- [x] Audit vom 2026-10-18 samt Entscheidungen umgesetzt (`docs/AUDIT-2026-10-18.md`)
- [x] Kanal-Sprechtasten (Plan `2026-12-21-channel-talk-hotkeys.md`; die Kästchen im Plan sind nicht abgehakt)
- [x] Mesh-Protokoll 3 auf `main` (noch nicht veröffentlicht, siehe 4.1)

### Server-Modus „Singularity“
- [x] Teil 1 Fundament: Mitglieder, Rollen, Kanalbaum, Einladungen, Besitzer-Code
- [x] Teil 2 Funk: Sprache über den Server, UDP und WebSocket-Rückfall, E2E-Kanäle
- [x] Teil 3 Flüstern: Flüsterlisten, Sperren, Führungskreis (bis auf die Handprüfung, siehe 4.2)
- [x] Teil 4a Text: Textkanäle, Chat im Funkkanal, Bearbeiten, Löschen, Suche
- [x] Teil 4b Dateien, Teil 4c Linkvorschau und GIF-Suche
- [x] Moderation: Rang, Kick, Bann, Verschieben, Serverpasswort (Protokoll 10)
- [x] A1: Stummschalten durch Moderatoren, Adress-Sperre, Besitz übertragen (Protokoll 11)
- [x] B1: Sichtbarkeit von Kategorien und Kanälen (Protokoll 12)
- [x] B2: Kanalsymbole (am Bildschirm ungesehen)
- [x] B3 Stufe 1: Erwähnungen mit @ und # (nur Oberfläche; am Bildschirm ungesehen)
- [x] B8: Rangregel beim Löschen fremder Nachrichten
- [x] B11 Schritt 1: Bedienbarkeit, Auswahl aus der Prüfung (Plan `2026-12-25-singularity-bedienbarkeit-1.md`, 18 von 18)
- [x] B15 Schritt 1: Chat-Gestaltung, Emoji, Formatierung, Syntaxfarben (Plan `2026-12-25-singularity-chat-1.md`, 15 von 15)
- [x] Dateien per Ziehen-und-Ablegen und Einfügen, Chat-Knopf in der Funkleiste

### Korrekturen vom 2026-12-28
- [x] Windows-Build wieder grün: nach Tauri 2.13 passten die eigenen WebView2-Versionen nicht mehr, und ein Windows-Feature fehlte (`3ce4a17`). War seit 2026-12-25 rot, weil die Testsuite nur unter Linux baut. Windows-App 0.5.0 in `test-build/0.5.0-p13-3ce4a17/`

### Korrekturen vom 2026-12-25 abends
- [x] Mesh-Client prüft beim festgelegten Zertifikat jetzt auch die Signatur des Handshakes (`signaling.rs`)
- [x] Abdämpfen steht bei frischer Installation auf 75 % statt 0 %
- [x] Leerzeichen vor „·“ in der Fußzeile zur Verschlüsselung (am Bildschirm ungesehen)

### Pläne und Entwürfe vom 2026-12-25 abends (nur Dokumente, nichts gebaut)
- [x] Plan Protokoll 13 (`plans/2026-12-26-singularity-protokoll-13.md`), acht Entscheidungen offen
- [x] Entwurf Forum auf die Entscheidungen umgearbeitet, sechs Punkte offen
- [x] Entwurf Bildschirmübertragung umgearbeitet, sechs Punkte offen
- [x] Bot-Entwurf auf die HTTP-Schnittstelle mit Token umgearbeitet, sieben Punkte offen
- [x] Entwurf und Plan Community-Einstieg (`plans/2026-12-26-singularity-onboarding.md`)

### Prüfungen und Dokumente
- [x] Sicherheitsprüfung (`plans/2026-12-22-security-review.md`, 36 von 39; die drei offenen stehen in 4.2 und 4.5)
- [x] B7: Bedienbarkeits-Prüfung, 68 Befunde (`specs/2026-12-25-bedienbarkeit-review.md`)
- [x] Codex-Dokumente gegengeprüft; daraus der Fehler bei Dateiübertragungen behoben (`4d8f87e`)
- [x] B12: Projektdoku, erste Fassung in `docs/projekt/` (Pflegeregeln von Torsten nicht bestätigt)
- [x] B13, B14: Gestaltungs- und Flüsterfragen entschieden
- [x] B21: Kosten der Mobil-Stores recherchiert (99 USD im Jahr bei Apple, 25 USD einmalig bei Google; `specs/2026-12-25-steam-signatur-stores-design.md`)

### Website und Aufräumen (2026-12-25)
- [x] subraum.cc: Statustabelle, laufende Arbeiten, Docker-Anleitung für den Server, sechs neue Bildschirmfotos in zwei Gruppen
- [x] Alle Zweige in `main` zusammengeführt und gelöscht

### Abhängigkeiten mit Sicherheitsmeldungen (2026-12-25)
- [x] `rusqlite` 0.44, `serde_json`, `tokio`, `url`, `cookie`, `rustix`, `quick-xml`; im Plugin `ws`, `semver` (`777b679`)
- [x] Dieselben drei (`serde_json`, `tokio`, `url`) in der Produktion ausgerollt
- [x] Tauri 2.13: behebt `tao` und `glib` (`d34842a`); die echte Linux-App startet damit unter Xvfb, das Fenster lädt (`e2e/desktop.sh`)
- [x] Mesh auf `webrtc` 0.21 umgestellt: `curve25519-dalek` 4 und `crypto-bigint` sind weg; der OSV-Abgleich meldet keine Lücke mit Korrektur mehr. Geprüft mit Tests (macOS, Linux) und einem 3-Teilnehmer-Mesh in Containern; echte Geräte stehen aus (siehe 4.2)
- [x] `x25519-dalek` und `ed25519-dalek` 3, also `curve25519-dalek` 5.1 für unsere eigenen Schlüssel (`676945c`), auf LXC 115 ausgerollt

## 3. In Arbeit

- [~] **Protokoll 13:** gebaut, geprüft, auf `main`, auf LXC 115 ausgerollt (21:38 UTC), macOS-App in `test-build/0.5.0-p13-f71e4ac/`. Reaktionen, Erwähnungen mit Zähler, Systemmeldung und Ton, Mitgliederspalte; Test Server gegen Client mit 47 Prüfungen. **Am Bildschirm hat es niemand gesehen, der Ton wurde nie gehört.** Offen ist nur noch deine Prüfung nach der Liste „Am Bildschirm zu prüfen“ am Ende des Plans.

## 4. Offen

### 4.1 Veröffentlichung
- [ ] App-Version mit Mesh-Protokoll 3 veröffentlichen; erst danach darf die Produktion von `main` gebaut werden
- [ ] Der Server-Modus ist als experimentell hinter einem Schalter; über eine Veröffentlichung ist nicht entschieden

### 4.2 Prüfungen durch Torsten (niemand hat es bisher laufen sehen)
- [ ] Am Bildschirm: Text, Dateien, Suche, Linkvorschau, GIF-Suche, Moderation, Serverpasswort, Ziehen-und-Ablegen, Chat-Knopf, Kanalsymbole, Erwähnungen, Sichtbarkeit
- [ ] Handprüfung Teil 3 mit drei Personen, mindestens eine unter Windows (elf Punkte im Plan `2026-12-22-singularity-3-fluestern.md`, Schritt 4)
- [ ] **Mesh nach der `webrtc`-Umstellung mit echten Geräten:** zwei bis drei Personen, mindestens eine unter Windows, mindestens eine hinter einem anderen Router; hören und gehört werden, Neuverbindung nach WLAN aus und an, serverloser 1:1-Modus. Vor jeder Veröffentlichung nötig.
- [ ] Sendesperre nach echter Netzunterbrechung (WLAN länger als 15 s aus)
- [ ] Dependabot-Seite auf GitHub ansehen: stimmt die Zahl der Meldungen mit unserem Stand überein
- [ ] Nach den Bibliothekswechseln auf LXC 115: Login, Text, Datei, Funk einmal von Hand

### 4.3 Geplant oder entschieden, noch nicht gebaut
- [ ] **Protokoll 13:** B3 Stufe 2 (Erwähnungen mit Hinweis in der App, Systemmeldung und Ton; Rollen und @alle), Reaktionen, Mitgliederspalte. Plan liegt vor (`superpowers/plans/2026-12-26-singularity-protokoll-13.md`, 13 Aufgaben), **alle acht Fragen am 2026-12-25 entschieden**, nichts gebaut. Das ist der nächste Bauschritt.
- [ ] **B4 Forum** (Teil 5): Entwurf ist umgearbeitet, alle Punkte entschieden (Moderation bearbeitet überall). Nächster Schritt: Plan. Beginnt bei Protokoll 14.
- [ ] **B5 Bildschirmübertragung** (Teil 8): Entwurf ist umgearbeitet; drei Punkte entschieden, drei (Pflicht-Codec, Webview ohne Decoder, C-Bibliothek im Paket) warten auf vier Vorversuche. Nächster Schritt: die Vorversuche, dann Plan
- [ ] **B9 Community-Einstieg** (Regeln, Interessen, automatische Rollen): Plan liegt vor (12 Aufgaben), Festlegungen entschieden (Nachweis ein Jahr nach Austritt gelöscht), nichts gebaut
- [ ] **A2 und B6 Bots:** Entwurf ist umgearbeitet, alle Punkte entschieden (volle Moderation als zweite Lieferung, Übergangszeit bei neuer Schnittstellen-Version). Nächster Schritt: Entwurf an die Entscheidungen angleichen, dann Plan
- [ ] **B11, B15:** die weiteren Schritte nach Schritt 1
- [ ] **B19 Steam** und **B20 Signieren der Pakete:** entschieden und geplant (`plans/2026-12-25-steam-signatur.md`), nichts gebaut. Teil A (Herkunftsnachweis mit Build-Bescheinigungen und cosign) kann sofort beginnen; Windows wartet auf das Zertifikat, Steam auf Konto, Impressum und den veröffentlichten Server-Modus
- [ ] **B16 Personalisierbare Einladungslinks:** Entwurf fehlt
- [ ] **Fehler im Discord melden** (Entwurf vom 2026-11-23): kein Plan, kein Code, steht nicht in der Anforderungsliste
- [ ] **Singularity-Cloud** (Plan von Codex, 16 Punkte): nicht begonnen, nicht beauftragt
- [~] **Teil 6 Rechte, Moderation, Betrieb:** Stummschalten, Kick und Bann sind gebaut; offen sind Rechte je Kanal, Melden, das Kubernetes-Manifest und die Prüfung gegen die Store-Richtlinie. Kein eigener Entwurf.
- [ ] **Teil 7 Föderation:** kein Entwurf (vorbereitet sind Nachrichten-Kennungen und Ereignisse)

### 4.4 Abhängigkeiten ohne Sicherheitsgrund
- [ ] B17 Rest: `cpal`, `axum`, `tokio-tungstenite`, `rand`, `rcgen`, `ml-kem` und die übrigen Krypto-Pakete auf neue Hauptversionen
- [ ] B18: React 19, TypeScript 7, Vite 8

### 4.5 Entscheidungen, die bei Torsten liegen
- [ ] Bildschirmübertragung: Pflicht-Codec, Webview ohne Decoder, C-Bibliothek im Paket (erst nach den Vorversuchen)
- [ ] SUB-07 und SUB-02 aus der Sicherheitsprüfung
- [x] Build-Bescheinigungen (attestations) in den Workflows: ja, zusammen mit cosign (2026-12-25, B20)
- [ ] Für B19 und B20 zu erledigen: OV-Zertifikat für Windows kaufen; Steamworks-Konto anlegen, 100 USD zahlen, App-ID nennen; Android-Signierschlüssel erzeugen und sichern (Plan `2026-12-25-steam-signatur.md`, Schritte B1, C1 bis C4, D1)
- [ ] e2e-Skripte in der CI laufen lassen
- [ ] KLIPY-Produktivzugang für die GIF-Suche
- [ ] Pflegeregeln für `docs/projekt/` bestätigen

### 4.6 Bekannte Mängel und Kleinigkeiten
- [ ] B10 Doku aufräumen: 28 gesammelte Widersprüche; `docs/projekt/Stand.md` ist veraltet
- [~] Kanalnamen im Baum: mehr Platz geschaffen und Tooltip ergänzt; lange Namen in einer vollen Funkzeile werden weiter gekürzt (mehr braucht eine Gestaltungsentscheidung, etwa ein Symbol statt des Worts „Chat“)
- [ ] TURN ist nicht in Betrieb; der Schalter in der App bewirkt nichts
- [ ] Impressum (einziger offener Punkt des Audits)
- [ ] Messung zum Bündeln von Sprachpaketen (`Enhancements.md`), zurückgestellt
- [ ] macOS-, Android- und Flatpak-Pakete sind unsigniert (Plan in B20; macOS bei Apple erst mit dem iOS-Build)
