# subraum: Erledigt und offen

Stand: 2026-12-25, 16:40 UTC. Diese Seite ist der Überblick. Einzelheiten
stehen in der Anforderungsliste
([`superpowers/plans/2026-12-25-anforderungen.md`](superpowers/plans/2026-12-25-anforderungen.md),
Nummern A1 bis B18) und in den einzelnen Plänen unter `superpowers/plans/`.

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
| Testserver LXC 115 (Singularity) | Image `deps2-676945c`, Protokoll 12, Schema 11 |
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

### Prüfungen und Dokumente
- [x] Sicherheitsprüfung (`plans/2026-12-22-security-review.md`, 36 von 39; die drei offenen stehen in 4.2 und 4.5)
- [x] B7: Bedienbarkeits-Prüfung, 68 Befunde (`specs/2026-12-25-bedienbarkeit-review.md`)
- [x] Codex-Dokumente gegengeprüft; daraus der Fehler bei Dateiübertragungen behoben (`4d8f87e`)
- [x] B12: Projektdoku, erste Fassung in `docs/projekt/` (Pflegeregeln von Torsten nicht bestätigt)
- [x] B13, B14: Gestaltungs- und Flüsterfragen entschieden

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

- [~] **Verteilt auf Agenten am 2026-12-25 abends**, jeder in einer eigenen Arbeitskopie; auf `main` kommt nichts ungeprüft:
  1. Sicherheit: Signaturprüfung beim festgelegten Zertifikat im Mesh-Client (`signaling.rs`)
  2. Plan für Protokoll 13 (Erwähnungen Stufe 2, Reaktionen, Mitgliederspalte)
  3. Entwürfe Forum (B4) und Bildschirmübertragung (B5) auf die Entscheidungen umarbeiten
  4. Bot-Entwurf (A2) auf die HTTP-Schnittstelle umarbeiten; Plan für den Community-Einstieg (B9)
  5. Drei kleine Mängel der Oberfläche (Abdämpfen 0 %, Leerzeichen, abgeschnittene Kanalnamen)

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
- [ ] **Protokoll 13:** B3 Stufe 2 (Benachrichtigung bei Erwähnung, Rollen, alle), Reaktionen (B15), Mitgliederspalte. Plan liegt vor (`superpowers/plans/2026-12-26-singularity-protokoll-13.md`, 13 Aufgaben, nichts gebaut); acht Entscheidungen von Torsten stehen am Anfang des Plans und sind vor dem Bau zu treffen.
- [ ] **B4 Forum** (Teil 5): Entwurf auf Seitenaufteilung umarbeiten, dann Plan
- [ ] **B5 Bildschirmübertragung** (Teil 8): Entwurf umarbeiten, dann Plan
- [ ] **B9 Community-Einstieg** (Regeln, Interessen, automatische Rollen): Plan fehlt
- [ ] **A2 und B6 Bots:** Entwurf auf die HTTP-Schnittstelle mit Token umarbeiten, dann Plan, dann Bau
- [ ] **B11, B15:** die weiteren Schritte nach Schritt 1
- [ ] **B16 Personalisierbare Einladungslinks:** Entwurf fehlt
- [ ] **Fehler im Discord melden** (Entwurf vom 2026-11-23): kein Plan, kein Code, steht nicht in der Anforderungsliste
- [ ] **Singularity-Cloud** (Plan von Codex, 16 Punkte): nicht begonnen, nicht beauftragt
- [~] **Teil 6 Rechte, Moderation, Betrieb:** Stummschalten, Kick und Bann sind gebaut; offen sind Rechte je Kanal, Melden, das Kubernetes-Manifest und die Prüfung gegen die Store-Richtlinie. Kein eigener Entwurf.
- [ ] **Teil 7 Föderation:** kein Entwurf (vorbereitet sind Nachrichten-Kennungen und Ereignisse)

### 4.4 Abhängigkeiten ohne Sicherheitsgrund
- [ ] B17 Rest: `cpal`, `axum`, `tokio-tungstenite`, `rand`, `rcgen`, `ml-kem` und die übrigen Krypto-Pakete auf neue Hauptversionen
- [ ] B18: React 19, TypeScript 7, Vite 8

### 4.5 Entscheidungen, die bei Torsten liegen
- [ ] SUB-07 und SUB-02 aus der Sicherheitsprüfung
- [ ] Build-Bescheinigungen (attestations) in den Workflows
- [ ] e2e-Skripte in der CI laufen lassen
- [ ] KLIPY-Produktivzugang für die GIF-Suche
- [ ] Pflegeregeln für `docs/projekt/` bestätigen

### 4.6 Bekannte Mängel und Kleinigkeiten
- [ ] B10 Doku aufräumen: 28 gesammelte Widersprüche; `docs/projekt/Stand.md` ist veraltet
- [ ] Abdämpfen steht bei frischer Installation auf 0 % statt 75 % (`App.tsx`, etwa Zeile 599)
- [ ] Fehlendes Leerzeichen vor „·“ in der Fußzeile zur Verschlüsselung (Mesh)
- [ ] Kanalnamen ab etwa 13 Zeichen werden im Baum abgeschnitten
- [ ] Der Mesh-Client prüft bei festgelegtem Zertifikat die Signatur des Handshakes nicht (`companion-core/src/signaling.rs`)
- [ ] TURN ist nicht in Betrieb; der Schalter in der App bewirkt nichts
- [ ] Impressum (einziger offener Punkt des Audits)
- [ ] Messung zum Bündeln von Sprachpaketen (`Enhancements.md`), zurückgestellt
- [ ] macOS-, Android- und Flatpak-Pakete sind unsigniert
