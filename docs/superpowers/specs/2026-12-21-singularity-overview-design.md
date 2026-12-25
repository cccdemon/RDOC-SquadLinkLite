# SubraumSingularity — Dach-Entwurf

Stand: 2026-12-21, Teileliste ergänzt am 2026-12-23 · Größe: sechs aufeinander aufbauende Projekte, dazu Föderation (Teil 7) und Bildschirmfreigabe (Teil 8)

Dieses Dokument hält die Entscheidungen fest, die für alle sechs Teile gelten.
Aus ihm wird nichts direkt gebaut: Jeder Teil bekommt einen eigenen
Detail-Entwurf und einen eigenen Plan.

## Absicht

subraum ist heute ein Mesh ohne Server: bis 16 Leute, nichts bleibt bestehen,
keine Identität. SubraumSingularity ist der dauerhafte Gegenentwurf daneben:
ein selbst gehosteter Community-Server, aufgebaut wie Discord, betrieben wie
TeamSpeak/Mumble. Der Server lebt weiter, wenn alle offline sind; Kanäle,
Verlauf, Rollen und Identitäten bleiben. subraum bleibt der Client.

## Ziele

1. **Struktur wie Discord:** Kategorien, darin Voice-, Text- und Forum-Kanäle.
2. **Persistenz:** Kanäle, Rollen, Identitäten, Textverlauf, Forum und Anhänge
   überleben Neustarts.
3. **Server routet Voice selbst**, Eigenbau in Rust. Kein LiveKit, kein
   fremder Medienserver.
4. **Voice kann pro Kanal Ende-zu-Ende geschaltet werden** (Torsten,
   2026-12-21). Standard: Server gibt den Schlüssel aus und könnte mithören
   (wie TeamSpeak/Mumble). Verschlüsselter Modus: Der Server reicht
   versiegelte Pakete durch und kann nicht mithören.
5. **Flüstern auf dem Server:**
   - Knopf A: von mir festgelegte Kanäle hören mich.
   - Knopf B: von mir festgelegte Nutzer hören mich.
   - Channel Commander.
6. **Jeder kann einen eigenen Server hosten.** Ein Client kann in mehreren
   Servern sein.
7. **Zielgröße:** bis 100 Leute pro Voice-Kanal, alle dürfen sprechen.

## Nicht-Ziele

- Kein Ersatz für den Mesh-Modus. Er bleibt unverändert bei WebRTC bestehen.
- Kein Ende-zu-Ende für Text, Forum und Anhänge (Entscheidung unten).
- Kein horizontales Skalieren.
- Kein Server-Installer für Windows/Linux-Pakete: Auslieferung nur als
  Container.
- Kein Kamera-Video. Bildschirm- und App-Freigabe war hier ebenfalls
  ausgeschlossen und ist seit 2026-12-23 auf Torstens Wunsch als Teil 8
  vorgesehen (siehe unten).
- Keine Kompatibilität mit TeamSpeak-, Mumble- oder Discord-Clients.

## Anti-Ziele

- Ein Server, der Voice in einem Kanal im verschlüsselten Modus
  entschlüsseln kann. Und ein Server, der Voice selbst mischt oder pro Hörer
  neu versiegelt.
- UI oder Doku, die Voice pauschal „Ende-zu-Ende“ nennt, oder ein Client,
  der den Modus eines Kanals nicht anzeigt.
- UI oder Doku, die „voll verschlüsselt“ für Text behauptet. Text ist vor
  Dritten geschützt, nicht vor dem Betreiber. Das muss dort so stehen.
- Konten mit E-Mail/Passwort.

## Entscheidungen

Jede Zeile: was gilt, und wer entschieden hat.

### Identität (Torsten, auf Vorschlag)

- Der Client erzeugt ein Schlüsselpaar. Der Server vergibt eine UUID und
  speichert dazu den öffentlichen Schlüssel.
- Anmeldung: Der Client beweist den Besitz des privaten Schlüssels. Die UUID
  allein ist kein Ausweis, sie ist für alle sichtbar.
- Identität gilt pro Server.
- Export/Import auf Client-Seite: eine Datei mit UUID und privatem Schlüssel.

### Verschlüsselung

- **Voice: zwei Modi pro Kanal** (Torsten, 2026-12-21; ersetzt „Voice: E2E“).
  Standard: Der Server erzeugt den Schlüssel. Ein Nutzer mit dem Recht dazu
  schaltet den Kanal in den verschlüsselten Modus; dann erzeugt jeder Sender
  seinen Schlüssel selbst und der Server kann nicht mithören. Kein „Chef“.
  In beiden Modi versiegelt der Client einmal, der Server kopiert ungeöffnet.
  Einzelheiten: `2026-12-21-singularity-2-funk-design.md`.
- **Text, Forum, Anhänge: Server darf lesen** (Torsten, auf Vorschlag).
  Grund: Neue Mitglieder sehen alten Verlauf, Suche und Moderation gehen wie
  bei Discord. Schutz: TLS unterwegs, verschlüsselt auf der Platte.
- **Schlüssel pro Sender und pro Ziel-Liste** im verschlüsselten Modus
  (Vorschlag Claude, folgt zwingend aus Flüstern + E2E): je ein Schlüssel für normales Reden im Kanal,
  für Knopf A, für Knopf B und für Commander. Jeder Schlüssel geht vorab,
  versiegelt an die Identitätsschlüssel, an genau die Leute, die mich darüber
  hören sollen. Ein Paket wird weiter nur einmal versiegelt.
- Schlüsselverteilung läuft über den Server, nicht mehr über
  Direktverbindungen. Wechsel werden gebündelt, nicht pro Join/Leave.
- **Bekannte Grenze:** Der Client erfährt die Mitgliederliste vom Server. Ein
  böswilliger Betreiber kann ein Geistmitglied einschleusen und so Schlüssel
  bekommen. Schutz: Das Mitglied steht sichtbar in der Liste, Fingerabdrücke
  sind prüfbar. Der Server sieht außerdem, wer wem flüstert, nicht was.

### Voice-Transport (Torsten, Weg B)

- Eigenes schlankes UDP-Protokoll für Voice. Paket = kleiner Kopf (Sender,
  Ziel-Nummer, Zähler, Pegel) + versiegeltes Opus. Der Server kopiert Bytes an
  die Empfänger und leistet keine Krypto-Arbeit am Inhalt. Der Kopf ist
  separat mit einem Sitzungsschlüssel geschützt.
- Steuerung, Text und Forum über TLS-WebSocket; Anhänge über HTTPS.
- Rückfall auf TCP, wenn ein Netz UDP sperrt.
- Kein STUN/TURN/ICE: Der Server hat eine öffentliche Adresse.
- Verworfen: WebRTC mit dem Server als Gegenstelle (verschlüsselt jedes Paket
  nochmal pro Empfänger, obwohl der Inhalt schon versiegelt ist; Flüster-Ziel
  passt schlecht in RTP) und QUIC für alles (gleiche CPU-Last, kein Rückfall
  bei gesperrtem UDP, passt nicht hinter übliche Reverse-Proxys).

### Last und Schutz (Vorschlag Claude)

- Der Server mischt nicht. Last = gleichzeitige Sender × Hörer × ca.
  60 kbit/s.
- **Kein Sprecher-Deckel (Torsten, 2026-12-21).** Jeder Hörer bekommt jede
  Stimme im Kanal; wenn es sein muss, reden alle 100 durcheinander. Der
  frühere Vorschlag „höchstens ca. 8 Streams, die lautesten gehen durch“ ist
  verworfen. Nicht wieder aufmachen.
- Stattdessen (Claude): Wer schweigt, sendet nichts; der Server bündelt
  mehrere Stimmen in wenige Datagramme pro Hörer; die Bitrate sinkt, wenn
  viele gleichzeitig senden. Reicht die Leitung eines Hörers nicht, zeigt
  der Client das an.
- Der eigentliche Engpass ist Pakete pro Sekunde, nicht Bandbreite.
- **Messlatte für Teil 2 (Torsten bestätigt):** 100 simulierte Teilnehmer
  in einem Kanal senden alle gleichzeitig, jeder empfängt alle 99 anderen
  ohne Aussetzer. Gemessen auf LXC 115; reicht dessen Hardware oder Leitung
  nicht, nennt die Doku die nötige Hardware.

### Rechte (Torsten, auf Vorschlag)

- Rollen wie Discord: Der Besitzer legt Rollen an und vergibt sie.
  Ausnahmen pro Kategorie und pro Kanal.
- Besitzer wird, wer als Erster den Einmal-Code aus dem Server-Log eingibt.
- Rechte je Rolle: Kanal sehen, betreten, sprechen, schreiben, Anhänge
  hochladen, Forum-Thema eröffnen, Kanäle verwalten, Nutzer
  stummschalten/kicken/bannen, Rollen verwalten, in Kanal flüstern dürfen,
  Channel Commander sein dürfen.
- Nutzer flüstern: Jeder darf jeden, der Empfänger kann einzelne Leute
  blocken.
- Beitritt: Einladungslink, optional Server-Passwort.

### Textformat (Torsten, 2026-12-21)

- Text in Textkanälen und im Forum ist **Markdown**. Gilt für Teil 4 und 5.
- Darstellung (Claude): kein rohes HTML, Links nur mit `http`/`https` und
  Öffnen im Systembrowser, entfernte Bilder werden nicht automatisch
  geladen (verrät sonst die IP an fremde Hosts). Bilder kommen als Anhang.
  Der Inhalt stammt von fremden Servern und gilt als nicht vertrauenswürdig.

### Aussehen (Torsten, 2026-12-21)

- Reiter oben: ein Reiter je Server plus „Mesh“.
- **Darf nicht wie Discord aussehen.** Keine Server-Blasen, keine Avatare,
  kein `#`, keine Sprechblasen. subraums eigene Sprache: umrandete Zeilen,
  Mono für Technisches, Schilder `FUNK`/`TEXT`/`FORUM`.
- Der Client hält alle Server seiner Liste gleichzeitig verbunden
  (Steuerverbindung: Struktur, Online-Liste, später Text). **Funk gibt es
  immer nur auf einem Server, dem aktiven:** Dort steht man in einem Kanal,
  und nur dort wird geflüstert, gesendet wie empfangen. Mesh-Raum und
  Server-Funk schließen sich aus.
- **Verworfen (Torsten, 2026-12-21):** Flüstern über Servergrenzen mit dem
  Client als Brücke. Nicht wieder aufmachen.

### Föderation (Torsten, 2026-12-21, nach dem Verwerfen oben)

- Mehrere Server (2, 3, 5, x) können sich **Textkanäle teilen**. Eigener
  Teil 7, Entwurf steht noch aus.
- **Kein Funk über Föderation** (Torsten). Funk bleibt immer auf einem
  Server.
- **Geteilte Textkanäle gehören allen beteiligten Servern gemeinsam**
  (Torsten): Jeder hält eine Kopie des Verlaufs; fällt einer aus, läuft der
  Kanal auf den anderen weiter. Abgleich und Auflösen von Widersprüchen
  (Reihenfolge, Löschen, Bann) sind der schwere Teil und Thema des
  Entwurfs für Teil 7. Ob Forum-Kanäle teilbar sind, ist dort zu klären.
- Vorbereitung in Teil 4 (Claude): Nachrichten bekommen von Anfang an eine
  weltweit eindeutige ID samt Ursprungsserver, und Bearbeiten/Löschen
  werden als eigene Ereignisse gespeichert statt als Überschreiben. Sonst
  müsste der Textspeicher für Teil 7 umgebaut werden.
- Kopplung nur zwischen Servern, die sich gegenseitig erlaubt haben
  (Liste erlaubter Server, ein- und ausschaltbar).
- Vorbereitung in Teil 1 (Claude): Jeder Server bekommt ein dauerhaftes
  Signatur-Schlüsselpaar; `server_id` ist dessen Fingerabdruck. Damit kann
  ein Server später Mitglieder gegenüber einem anderen Server ausweisen.

### Speicher und Betrieb

- **SQLite** (Claude; Torsten hat die Wahl überlassen): eine Datei, kein
  zweiter Dienst. Anhänge als Dateien auf der Platte, Metadaten in der DB,
  Größenlimit einstellbar.
- **Auslieferung nur als Docker-Image** (Torsten), lauffähig unter Docker und
  Kubernetes. Ein Container, ein Volume, ein TCP-Port, ein UDP-Port.
- Kubernetes: genau eine Replica, StatefulSet mit Volume (Claude).
- TLS: eigenes Zertifikat bzw. Reverse-Proxy des Betreibers, oder
  selbstsigniert mit gepinntem Fingerabdruck nach dem Muster von
  `server/init/src/tls.rs` (Claude).
- **Der Client bleibt eine App** und bleibt im Microsoft Store (Torsten). Er
  bekommt eine Serverliste.

## Teile und Reihenfolge (Torsten bestätigt)

| # | Teil | Am Ende läuft |
| --- | --- | --- |
| 1 | Fundament | Server `server/singularity` als Docker-Image, SQLite, Identität, Besitzer-Token, Einladungslink. Client: Serverliste, verbinden, Kategorien und Kanäle sehen, Kanal anlegen. Rollen nur Besitzer/Mitglied, Datenmodell für volle Rollen schon angelegt |
| 2 | Voice | UDP-Protokoll, Router, Sender-Schlüssel, Reden im Kanal E2E, TCP-Rückfall, Lastmessung. Paketformat trägt Ziel-Nummer schon |
| 3 | Flüstern + Commander | Ziel-Listen auf Knopf A/B, Channel Commander |
| 4 | Text | Textkanäle mit Verlauf, Anhänge, Suche. Dazu (Torsten, 2026-12-23): Dateien teilen, GIFs im Chat, Linkvorschau im Chat, und ein Chat je Funkkanal |
| 5 | Forum | Themen, Antworten, Anhänge |
| 6 | Rechte + Moderation + Betrieb | Volle Rollen mit Kanal-Ausnahmen, Stummschalten/Kick/Bann, Blocken, Melden, Kubernetes-Manifest, Betreiber-Doku |
| 7 | Föderation | Erlaubte Server koppeln sich und teilen einzelne Textkanäle, jeder hält eine Kopie. Kein Funk. Entwurf offen |
| 8 | Bildschirm- und App-Freigabe | Einen Bildschirm oder ein einzelnes Programmfenster in einen Funkkanal freigeben, in Stufen von 420p bis 4K. Entwurf offen |

### Ergänzungen vom 2026-12-23 (Torsten)

Gewünscht, noch ohne Entwurf. Was jeweils vor dem Bauen zu klären ist:

- **Bildschirm- und App-Freigabe bis 4K, in Stufen ab 420p** (Teil 8).
  Offen: die Stufen dazwischen und die Bildrate je Stufe; ob der Server die
  Freigabe wie den Funk nur durchreicht und ob sie Ende-zu-Ende verschlüsselt
  ist; die Bandbreite je Zuschauer und was das für die Leitung des Servers
  heißt (eine 4K-Freigabe braucht ein Vielfaches eines vollen Funkkanals);
  Aufnahme und Kodierung je Plattform im Rust-Teil, nicht im Webview.
  `docs/NATIVE-VIDEO-CONCEPT.md` und `docs/VIDEO-FILESHARING-CONCEPT.md`
  sind Vorüberlegungen für den Mesh-Modus ohne Code dahinter.
- **Dateien teilen** (Teil 4). Im Entwurf bisher als „Anhänge“ geführt
  (Übertragung über HTTPS, der Server darf sie lesen); jetzt ausdrücklich
  gewünscht, auch im Chat eines Funkkanals. Offen: Größengrenze je Datei und
  Speichergrenze je Server und je Mitglied, wie lange Dateien liegen bleiben
  und wer sie löschen darf, welche Dateitypen der Client direkt anzeigt und
  welche er nur zum Herunterladen anbietet, und ob eine Datei nur für die
  Mitglieder des Kanals abrufbar ist oder für jeden mit dem Link.
- **GIFs im Chat** (Teil 4). Offen: nur hochgeladene GIFs als Anhang, oder
  auch eine Suche bei einem GIF-Anbieter. Ein Anbieter von außen sähe
  Suchbegriffe und IP-Adressen der Nutzer; das berührt die
  Datenschutzerklärung und die strikte CSP des Clients.
- **Linkvorschau im Chat** (Teil 4). Offen: wer die Vorschau abruft. Ruft
  der Client sie ab, erfährt die verlinkte Seite die IP-Adresse jedes
  Lesers. Ruft der Server sie ab, braucht er Schutz davor, als Abrufer für
  interne Adressen missbraucht zu werden, und Grenzen für Größe und Zeit.
- **Chat je Funkkanal** (Teil 4). Jeder Funkkanal bekommt einen eigenen
  Textverlauf. Offen: ob ihn nur liest und schreibt, wer gerade im Kanal
  ist, und ob der Verlauf bleibt oder mit dem Leeren des Kanals endet. Wie
  aller Text ist er nicht Ende-zu-Ende verschlüsselt; das muss im Kanal
  sichtbar sein, gerade neben einem E2E-Funkkanal.

Voice kommt vor Text, weil dort das technische Risiko liegt.

## Was heute da ist und wiederverwendet wird

- `apps/companion-core/src/audio.rs`: Aufnahme, Wiedergabe, Opus, Mixer und
  der eigene Puffer pro Sprecher. Hängt nicht am WebRTC-Puffer, ein neuer
  Transport kann die dekodierten Frames direkt einspeisen.
- `apps/companion-core/src/crypto.rs`: hybrider PQC-Handshake und das
  Einmal-Versiegeln von Audioframes.
- `server/init`: Muster für axum + WebSocket, persistiertes TLS-Zertifikat,
  fail-closed-Konfiguration.
- `docs/superpowers/specs/2026-11-23-channel-talk-hotkeys-design.md`:
  gezieltes Sprechen im Mesh-Modus. Tastenbelegung und Anzeige im Roster
  sollen sich im Server-Modus gleich anfühlen.

`crates/protocol` bleibt das Mesh-Protokoll. Singularity bekommt eigene
Nachrichtentypen, die beiden Protokolle teilen keine Versionsnummer.

## Offene Prüfpunkte

- **Store-Richtlinie:** Der Client zeigt dann Inhalte fremder Server. Vor
  Teil 6 gegen die aktuelle Microsoft-Store-Richtlinie prüfen, ob Melden und
  Blockieren Pflicht sind und was genau verlangt wird.
- **Durchsatz:** Messung in Teil 2 (siehe Last und Schutz).
