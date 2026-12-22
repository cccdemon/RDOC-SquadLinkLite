# SubraumSingularity Teil 1: Fundament — Design

Stand: 2026-12-21 · Größe: Projekt (neuer Server, neues Protokoll-Crate,
neues Client-Crate, Tauri-Shell, UI)

Dach-Entwurf mit allen übergreifenden Entscheidungen:
`2026-12-21-singularity-overview-design.md`. Dieses Dokument wiederholt davon
nur, was Teil 1 baut.

## Absicht

Teil 1 legt das Gerüst, auf dem Funk, Flüstern, Text, Forum und Rechte
aufsetzen: ein dauerhafter Server, dem man beitreten kann, mit Identität und
Kanalstruktur, und ein Client, der mehrere solcher Server gleichzeitig hält.
Am Ende von Teil 1 kann noch niemand sprechen oder schreiben. Man kann einen
Server starten, Besitzer werden, Leute einladen, Kategorien und Kanäle
anlegen und sehen, wer online ist.

## Ziele

1. Server `subraum-singularity` als Docker-Image: startet mit einem Volume
   und zwei Ports, überlebt Neustarts ohne Datenverlust.
2. Identität per Schlüsselpaar: Der Client erzeugt sie, der Server vergibt
   eine UUID, die Anmeldung beweist den Schlüsselbesitz.
3. Besitz per Einmal-Code aus dem Server-Log.
4. Beitritt per Einladungslink, optional zusätzlich Server-Passwort.
5. Kategorien und Kanäle der drei Arten Funk, Text, Forum: anlegen,
   umbenennen, sortieren, löschen (nur Besitzer).
6. Client hält alle Server seiner Liste gleichzeitig verbunden und zeigt je
   Server Kanalbaum und Online-Liste.
7. Privater Schlüssel liegt passphrase-geschützt auf der Rust-Seite; die
   Passphrase ist im Tresor des Betriebssystems merkbar. Export und Import.

## Nicht-Ziele (kommen in späteren Teilen)

- Funk, UDP-Port in Benutzung, Schlüsselverteilung für Funk (Teil 2).
- Flüstern, Commander (Teil 3). Text, Anhänge (Teil 4). Forum (Teil 5).
- Rollen anlegen und vergeben, Kanal-Ausnahmen, Kick/Bann/Stumm, Blocken,
  Melden, Kubernetes-Manifest (Teil 6).
- Landing-Seite im Browser für Einladungslinks.
- Mehrere Geräte gleichzeitig mit derselben Identität online.

## Anti-Ziele

- **Darf nicht wie Discord aussehen** (Torsten, 2026-12-21). Keine
  Server-Blasen, keine Avatare, kein `#`, keine Sprechblasen.
- Privater Schlüssel oder Passphrase im Webview (`localStorage`, React-State,
  IPC-Antworten).
- Änderungen am Mesh-Modus. `crates/protocol`, `companion-core` und
  `server/init` bleiben in Teil 1 unberührt.

## Ansätze

Torsten hat die technische Wahl überlassen; alle vier sind Claudes
Festlegungen.

| Frage | Gewählt | Verworfen |
| --- | --- | --- |
| Wo lebt die Serververbindung im Client? | Rust, neues Crate `apps/singularity-client` | Im Webview (Schlüssel müsste in die Oberfläche, bricht „Netz nur in Rust“). In `companion-core` (vermischt Mesh und Server) |
| Wie kommt Zustand zum Client? | Eine WebSocket: nach Anmeldung Schnappschuss, danach Änderungen | REST + Ereignisse (zwei Wege, die auseinanderlaufen) |
| Datenbank | `rusqlite` mit eingebautem SQLite, ein Schreib-Thread, nummerierte SQL-Migrationen | `sqlx` (mehr Maschinerie ohne Nutzen für eine Datei) |
| Nachrichtenformat | JSON, getaggte Enums, eigene Versionsnummer | Binär (lohnt erst bei Funk, der über UDP läuft) |

## Bausteine

```
crates/singularity-protocol   Nachrichtentypen Client <-> Server, Versionskonstante
server/singularity            der Server (Binary subraum-singularity)
apps/singularity-client       Verbindungen, Identität, Tresor (Lib)
apps/companion/src-tauri      neue IPC-Befehle, hält den Client-Manager
apps/companion/src            Reiter, Kanalbaum, Dialoge
```

Alle drei neuen Crates werden Mitglieder des Workspace; `e2e/test-all.sh`
erfasst sie damit ohne Änderung (clippy `-D warnings` + Tests).

### Protokoll (`crates/singularity-protocol`)

- `SINGULARITY_PROTOCOL_VERSION = 1`. Gleiche Regel wie im Mesh: Der Server
  lehnt jede andere Version mit einem terminalen Fehler ab, keine
  `#[serde(default)]`-Hintertüren.
- JSON-Textframes, Enums mit `"t"`-Tag wie `ClientMsg`/`ServerMsg` heute.
- Nachrichten, sinngemäß (Namen dem Builder überlassen):
  - Anmeldung: `Hello{proto}` → `Challenge{nonce, server_id}` →
    `Register{invite, password?, name, sign_pub, kem_pub, sig}` oder
    `Login{user_id, sig}` → `Welcome{user_id, snapshot}`.
  - Zustand: `Snapshot` (Servername, Kategorien, Kanäle, Mitglieder mit
    Online-Status, eigene Rechte), danach Änderungsereignisse je Objekt.
  - Besitzer: `ClaimOwner{code}`.
  - Verwaltung: Kategorie/Kanal anlegen, umbenennen, verschieben, löschen;
    Einladung anlegen, auflisten, widerrufen; Anzeigename ändern;
    Servername ändern.
  - Fehler: Code + Text; terminale Codes als Konstanten im Crate.
- Die Signatur deckt `nonce || server_id || user_id` (bzw. bei `Register` die
  öffentlichen Schlüssel statt `user_id`). `server_id` ist der Fingerabdruck des
  Server-Schlüsselpaars (siehe Festlegungen unten).

### Server (`server/singularity`)

- axum + WebSocket nach dem Muster von `server/init`; Konfiguration nach dem
  dortigen `from_env`/`from_values`-Muster.
- Umgebungsvariablen: `DATA_DIR` (Standard `/data`), `PORT` (TCP, Standard
  8443), `VOICE_PORT` (UDP, in Teil 1 nur reserviert und dokumentiert),
  `TLS_CERT`/`TLS_KEY` (optional), `TLS_SAN`, `SERVER_PASSWORD` (optional),
  `PLAIN_HTTP=1` (für Betrieb hinter einem TLS-terminierenden Proxy).
- TLS: Ohne `TLS_CERT`/`TLS_KEY` und ohne `PLAIN_HTTP` erzeugt der Server ein
  selbstsigniertes Zertifikat in `DATA_DIR` und loggt dessen
  SHA-256-Fingerabdruck (Code aus `server/init/src/tls.rs` als Vorlage).
- SQLite-Datei `DATA_DIR/singularity.db`, WAL-Modus. Tabellen:
  `meta` (Schema-Version, `server_id`, Servername, Besitzer-Code-Hash),
  `users` (UUID, Anzeigename, `sign_pub`, `kem_pub`, erstellt, zuletzt
  gesehen), `roles`, `user_roles`, `categories` (Name, Position),
  `channels` (Kategorie, Art, Name, Position), `channel_overrides`,
  `invites` (Code-Hash, Ersteller, Ablauf, Höchstzahl, benutzt, widerrufen).
- Rollen in Teil 1: Die Tabellen existieren vollständig. Es gibt genau zwei
  eingebaute Rollen, „Besitzer“ (alle Rechte) und „Mitglied“ (sehen,
  betreten). Rechte sind ein Bitfeld mit allen im Dach-Entwurf genannten
  Rechten; geprüft wird in Teil 1 nur „Kanäle verwalten“ und „Einladungen
  verwalten“. Keine Oberfläche zum Anlegen von Rollen.
- Besitzer-Code: Hat der Server keinen Besitzer, erzeugt er beim Start einen
  Zufallscode, speichert nur dessen Hash und schreibt den Code ins Log. Der
  Code erlischt mit der ersten erfolgreichen Benutzung. Unterbefehl
  `subraum-singularity owner-code` erzeugt einen neuen (für den Fall der
  verlorenen Besitzer-Identität); der neue Besitzer ersetzt den alten nicht,
  er kommt hinzu.
- Einladungen: Zufallscode, in der DB nur als Hash. Optional Ablaufzeit und
  Höchstzahl. Unterbefehl `subraum-singularity invite` für die allererste
  Einladung ohne Client.
- Fehlversuche bei Besitzer-Code, Einladung und Passwort werden pro
  Verbindung begrenzt (drei, dann Trennung) und pro IP gedrosselt.
- Eine Identität, eine Verbindung: Meldet sich dieselbe UUID erneut an,
  ersetzt die neue Verbindung die alte.
- Grenzen (fest, als Konstanten): 64 Kategorien, 500 Kanäle, Namen 1–64
  Zeichen nach Trim, keine Steuerzeichen.
- `Dockerfile` unter `server/singularity/`, Aufbau wie das von `server/init`
  (Build-Kontext Repo-Wurzel, `debian:12-slim`, `EXPOSE` TCP + UDP,
  `VOLUME /data`, läuft nicht als root). `deploy/singularity/` mit
  `docker-compose.yml` und kurzer README (Deutsch).

### Client-Crate (`apps/singularity-client`)

- `identity`: erzeugt je Server ein Ed25519-Signaturpaar und ein
  KEM-Paar (X25519 + ML-KEM-768, dieselben Crates wie `companion-core`).
  Das KEM-Paar wird in Teil 1 nur erzeugt und registriert.
- `vault`: eine Datei `identities.vault` im App-Konfigordner. Inhalt: alle
  Server-Einträge (Adresse, Zertifikats-Fingerabdruck, `server_id`, UUID,
  Anzeigename, private Schlüssel). Verschlüsselt mit ChaCha20-Poly1305,
  Schlüssel aus der Passphrase per Argon2id, Parameter und Salt im
  Dateikopf, Formatversion im Dateikopf. Schreiben atomar (temp + rename).
- `keystore`: „Passphrase merken“ über das Crate `keyring` (Windows
  Credential Manager, macOS Keychain, Linux Secret Service). Schlägt der
  Zugriff fehl oder gibt es keinen Tresor (Android, manche Linux-Systeme),
  meldet das Modul „nicht verfügbar“ und die Oberfläche bietet „merken“
  nicht an.
- Export: eine Kopie der Tresor-Datei, wahlweise nur ein einzelner
  Server-Eintrag, immer unter einer beim Export gewählten Passphrase.
  Import: fragt die Passphrase der Datei ab und fügt Einträge hinzu;
  existiert der Server schon, fragt die Oberfläche vor dem Ersetzen.
- `conn`: je Server eine WebSocket mit Reconnect und Backoff (Muster aus
  `companion-core/src/signaling.rs`, inklusive Zertifikats-Pinning und der
  Regel „`ws://` nur für Loopback“). Terminale Fehler beenden das
  Reconnecten.
- `manager`: hält alle Verbindungen, nimmt Befehle entgegen, schiebt
  Ereignisse (`ServerEvent{server, ...}`) in einen `Sink`, analog zu
  `UiEvent`. Es hält je Server den letzten Schnappschuss, damit die
  Oberfläche ihn nach einem Reload neu abfragen kann.

### Tauri-Shell

- `AppState` bekommt neben `engine` einen `singularity`-Manager. Die Regel
  „eine Engine gleichzeitig“ bleibt; der Manager ist davon unabhängig, weil
  er in Teil 1 keinen Ton führt.
- Neue Befehle mit Eingabeprüfung an der IPC-Grenze nach dem bestehenden
  Muster: Tresor-Status, entsperren, Passphrase setzen/ändern, merken
  an/aus, Server hinzufügen, entfernen, Besitz übernehmen,
  Kategorie/Kanal-Verwaltung, Einladungen, Export, Import.
- Ereignisse an die Oberfläche auf einem eigenen Kanal (`singularity`),
  getrennt von `ui`.
- Deep-Link: `subraum://s/<host[:port]>/<einladung>[?fp=<sha256>]` wird
  zusätzlich zu den bestehenden Formen erkannt (nur Schema `subraum://`,
  nicht `squadlink://`). CSP: `connect-src` braucht für beliebige
  selbst gehostete Server keinen Eintrag, weil die Verbindung aus Rust
  kommt, nicht aus dem Webview.

### Oberfläche

Mockup (abgenommen 2026-12-21):
`.superpowers/brainstorm/1498-1797857266/content/layout-v2.html`.

- Schalter „Server-Modus (experimentell)“ in den Einstellungen, Standard
  aus. Aus = die App sieht aus und verhält sich wie heute.
- An: Kopfzeile bekommt Reiter. Erster Reiter „Mesh“ zeigt die heutige
  Ansicht unverändert (Verbinden-Karte bzw. Raum). Dann ein Reiter je
  Server, zuletzt „+“. Reiter zeigen Verbindungszustand; der Zähler für
  Neues kommt mit Teil 4.
- Server-Reiter: Statuszeile (Adresse, Online-Zahl, eigener Name und Rolle),
  links Kanalbaum, rechts Info zum gewählten Kanal und die Mitgliederliste
  mit Online-Status und Fingerabdruck. Fußzeile wie im Mockup.
- Kanalbaum: Kategorien als Mono-Überschriften, Kanäle als umrandete Zeilen
  mit Schild `FUNK`/`TEXT`/`FORUM`. In Teil 1 ist kein Kanal betretbar;
  rechts steht je Art, dass die Funktion folgt.
- Besitzer sieht zusätzlich: Kategorie/Kanal anlegen, Rechtsklick für
  umbenennen/löschen, Ziehen zum Sortieren, Einladungen verwalten,
  Servername ändern.
- Dialoge „Server hinzufügen“ in drei Schritten wie im Mockup. Vor Schritt 1
  steht einmalig „Passphrase festlegen“, wenn noch kein Tresor existiert.
- Beim App-Start mit vorhandenem Tresor: Ist die Passphrase gemerkt, wird
  still entsperrt; sonst erscheint die Abfrage, sobald der Server-Modus an
  ist. Der Mesh-Reiter funktioniert ohne Entsperren.
- Ein selbstsigniertes Zertifikat ohne `fp` im Link wird nicht still
  akzeptiert: Der Dialog zeigt den Fingerabdruck und verlangt Bestätigung.
- Gestaltung nach den Regeln in `style.css`: Kupfer nur für die eine
  Hauptaktion je Ansicht, Patina für Auswahl, Mono für Technisches.
- Sprache: UI-Texte Deutsch zuerst, nach dem bestehenden Muster der App.
- Reine Logik (Deep-Link-Parser, Baum-Sortierung, Zustands-Reducer für
  Schnappschuss + Änderungen) kommt nach `src/lib/*.ts` mit vitest-Tests.

## Tests

- Protokoll: Serde-Rundlauf je Nachricht, Versionsablehnung.
- Server: Tests im Stil von `server/init` (`spawn_server`-Helfer):
  Registrierung, Anmeldung, falsche Signatur, ersetzte Verbindung,
  Besitzer-Code (einmalig, falsch, begrenzt), Einladung (abgelaufen,
  verbraucht, widerrufen), Verwaltung ohne Recht, Persistenz über Neustart
  (Server stoppen, gleiche `DATA_DIR`, Zustand da), Migration von leerer DB.
- Client-Crate: Tresor (Rundlauf, falsche Passphrase, beschädigte Datei,
  atomares Schreiben), Export/Import, Reconnect gegen einen echten
  Test-Server im selben Prozess.
- `keystore` hinter einem Trait, damit Tests ohne OS-Tresor laufen.
- e2e: `e2e/singularity.sh` startet das Server-Image, liest Besitzer-Code
  und Einladung aus Log/CLI und fährt mit einem kleinen Headless-Binary des
  Client-Crates: beitreten, Besitz übernehmen, Kanal anlegen, Server neu
  starten, Kanal ist noch da.

## Festlegungen nach der Builder-Prüfung (alle Claude)

- **Auslieferung:** Teil 1 veröffentlicht kein Server-Image; es wird nur
  lokal und im e2e-Lauf gebaut. Die Pipeline (Registry, Tags) kommt mit
  Teil 2, wenn der Server etwas kann. Der Client-Code geht in normale
  Releases, hinter dem Schalter. Server-Modus gibt es nur auf Desktop
  (`cfg(desktop)`); auf Android existiert der Schalter nicht.
- **Verschlüsselung auf der Platte:** Der Server verschlüsselt selbst.
  `rusqlite` mit `bundled-sqlcipher`; der Schlüssel kommt aus `DATA_KEY`
  (Umgebungsvariable bzw. Kubernetes-Secret). Fail-closed wie
  `ROOM_AUTH_SECRET` in `server/init`: Ohne `DATA_KEY` startet der Server
  nicht, außer mit ausdrücklichem `ALLOW_PLAINTEXT_DATA=1` (nur Entwicklung).
  Anhänge (Teil 4) werden mit einem daraus abgeleiteten Schlüssel
  verschlüsselt. Entscheidung Torsten (2026-12-21): Der Server verschlüsselt
  selbst, die Passphrase liegt in der `.env`, und die Platte des Hosts ist
  zusätzlich verschlüsselt, sodass bei Plattendiebstahl auch die `.env`
  geschützt ist. Die Plattenverschlüsselung kann der Server nicht
  erzwingen; die Betreiber-README (Claude) empfiehlt sie und sagt deutlich:
  Schlüssel weg heißt Daten weg, und Backups der Daten dürfen die `.env`
  nicht mit enthalten, sonst schützt die Verschlüsselung das Backup nicht.
- **Server-Schlüsselpaar (für Teil 7, Föderation):** Der Server erzeugt beim
  ersten Start ein Ed25519-Paar und speichert es in der DB. `server_id` ist
  der Fingerabdruck des öffentlichen Schlüssels, keine Zufalls-ID. Der
  öffentliche Schlüssel steht in `Challenge`; der Client speichert ihn im
  Tresor-Eintrag. Teil 1 signiert damit noch nichts.
- **Rechteliste:** Zum Bitfeld kommen „Einladungen verwalten“ und „Server
  verwalten“ (Servername) hinzu. „Besitzer“ und „Mitglied“ sind normale
  Zeilen in `roles`, als eingebaut markiert und nicht löschbar; Besitz ist
  eine Zeile in `user_roles`.
- **Fingerabdruck eines Mitglieds:** SHA-256 über `sign_pub || kem_pub`,
  angezeigt wie heute in `crypto.rs::fingerprint`: die ersten 10 Bytes als
  Hex in Großbuchstaben, in Vierergruppen. Der Client rechnet ihn selbst aus
  den verteilten Schlüsseln, er kommt nie fertig vom Server.
- **Server entfernen:** heißt „Server verlassen“. Der Client meldet sich ab,
  der Server markiert das Mitglied als ausgetreten (Zeile bleibt, damit
  spätere Texte einen Autor behalten) und meldet es allen, dann löscht der
  Client den Tresor-Eintrag. Der Dialog warnt, dass die Identität damit weg
  ist, und bietet vorher Export an. Der einzige Besitzer kann nicht
  verlassen. Ist der Server unerreichbar, wird **nichts** gelöscht; der
  Dialog sagt das und bietet „Nur lokal entfernen“ als eigene, ausdrücklich
  benannte Aktion an (nach Codex-Gegenprüfung geändert: ein Zeitüberschreiter
  darf nicht dasselbe sein wie bewusstes lokales Löschen).
- **Verlassen ist endgültig** (Claude, nach Gesamtprüfung 2026-12-21): Der
  Server beantwortet jede spätere Anmeldung einer ausgetretenen Identität mit
  `left`. Ein Export vor dem Verlassen bringt niemanden zurück; der Dialog
  bietet ihn deshalb nicht mehr an und sagt, dass für einen neuen Beitritt
  eine neue Einladung nötig ist. Export wird nur bei „Nur lokal entfernen“
  angeboten, weil dort die Mitgliedschaft bestehen bleibt. Rückkehr
  ausgetretener Identitäten wäre ein eigenes Thema für Teil 6.
- **Server-Modus aus heißt getrennt:** Ausschalten sperrt den Tresor und
  trennt alle Server (Claude, nach Gesamtprüfung).
- **Fehlversuchs-Sperre gilt nur für Beitritt und Besitzer-Code**, nicht für
  Anmeldungen bestehender Mitglieder (Claude, nach Gesamtprüfung).
- **Dateidialoge öffnet Rust**, nicht die Oberfläche. Kein Befehl nimmt
  einen Dateipfad aus dem Webview entgegen (Codex-Gegenprüfung).
- **Tresor-Datei** endet mit einer ungeschlüsselten SHA-256-Prüfsumme, damit
  „Datei beschädigt“ und „Passphrase falsch“ unterscheidbar sind
  (Codex-Gegenprüfung).
- **Beitritt hält keine Verbindung offen:** Der Client holt die
  Server-Angaben, trennt, und verbindet zum eigentlichen Beitreten neu. Der
  Server trennt stumme, unangemeldete Verbindungen nach 15 Sekunden.
- **Anzeigenamen sind nicht eindeutig** (so mit Torsten besprochen). Die
  Mitgliederliste zeigt den Fingerabdruck immer neben dem Namen.
- Ersetzte Verbindung: Die alte bekommt einen terminalen Fehler und
  verbindet nicht neu.
- Geändertes gepinntes Zertifikat: harter Fehler, erneute Bestätigung des
  neuen Fingerabdrucks nötig.
- `invite`-Unterbefehl gibt nur den Code aus; den Link baut der Betreiber
  bzw. der Client des Besitzers, der die Adresse kennt.
- Drosselung pro IP hinter einem Proxy: wie die Behandlung vertrauter
  Proxys in `server/init`.

## Dem Builder überlassen

- Namen von Nachrichten, Feldern, Modulen und Befehlen.
- SQL-Schema im Detail, Indexe.
- Argon2id-Parameter (an aktuellen OWASP-Empfehlungen ausrichten).
- Aufteilung von `App.tsx`: Die Server-Ansicht soll in eigene Dateien, nicht
  in `App.tsx` hinein.
- Drosselwerte pro IP.

## Abgrenzung zu späteren Teilen, die Teil 1 schon vorbereitet

- `kem_pub` wird registriert und im Schnappschuss an Mitglieder verteilt
  (Teil 2 versiegelt daran Funk-Schlüssel).
- Rollen- und Override-Tabellen samt Bitfeld existieren (Teil 6 baut nur
  noch Oberfläche und Prüfungen).
- `VOICE_PORT` ist im Image und in der Compose-Datei schon freigegeben.
