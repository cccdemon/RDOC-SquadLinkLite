# SubraumSingularity Teil 4 — Text, Dateien, Funkkanal-Chat

Stand: 2026-12-23 · Status: **Entscheidungen 1, 4, 6 und 8 von Torsten
getroffen (2026-12-23)**, siehe Abschnitt „Entscheidungen“ am Ende. Die
übrigen vier gelten bis auf Widerspruch als Vorschlag. Gebaut wird aus
einem eigenen Plan je Lieferung.

Dach-Entwurf: `2026-12-21-singularity-overview-design.md`. Was dort
entschieden ist, gilt hier und wird nicht neu aufgemacht.

## Absicht

Ein Singularity-Server kann heute Struktur, Mitglieder und Funk. Schreiben
kann man dort nichts. Teil 4 bringt das Schreiben: Textkanäle mit Verlauf,
einen Chat an jedem Funkkanal, Dateien, GIFs und Linkvorschau.

## Ziele

1. **Textkanäle:** schreiben, lesen, Verlauf nachladen, eigene Nachrichten
   bearbeiten und löschen. Der Verlauf überlebt Neustarts.
2. **Chat je Funkkanal** (Torsten, 2026-12-23): Jeder Funkkanal hat einen
   Textverlauf.
3. **Dateien teilen** (Torsten, 2026-12-23): an eine Nachricht anhängen, in
   Textkanälen und im Funkkanal-Chat.
4. **GIFs im Chat** (Torsten, 2026-12-23): ein GIF wird im Verlauf
   angezeigt und läuft; dazu eine GIF-Suche bei einem Anbieter.
5. **Linkvorschau im Chat** (Torsten, 2026-12-23): Titel, Beschreibung und
   Vorschaubild einer verlinkten Seite unter der Nachricht.
6. **Suche** im Verlauf der Kanäle, die ich sehen darf.
7. Der Textspeicher ist so gebaut, dass Teil 7 (Föderation) ihn nicht
   umbauen muss.

## Nicht-Ziele

- Kein Ende-zu-Ende für Text und Dateien (Dach-Entwurf). Der Betreiber
  kann lesen.
- Kein Forum (Teil 5), keine Moderationswerkzeuge über „Nachricht löschen“
  hinaus (Teil 6).
- Keine Direktnachrichten zwischen zwei Mitgliedern.
- Keine Reaktionen, keine Erwähnungen mit Benachrichtigung, keine
  Sprachnachrichten. Keine eigenen Unterhaltungen neben dem Kanal
  („Thread-Ansicht“): Antworten bleiben im Verlauf des Kanals, siehe
  „Antworten“ unten.
- Kein Text im Mesh-Modus über das hinaus, was er heute hat.

## Anti-Ziele

- UI oder Doku, die Text „verschlüsselt“ nennt, ohne zu sagen, dass der
  Betreiber ihn lesen kann. Das gilt besonders für den Chat eines
  Funkkanals im E2E-Modus: Dort sind Stimme und Text verschieden geschützt,
  und das muss an Ort und Stelle stehen.
- Ein Client, der von sich aus fremde Adressen abruft, weil eine Nachricht
  sie enthält (Bilder, Vorschauen, GIFs von außen). Das verriete die
  IP-Adresse jedes Lesers.
- Ein Server, der sich als Abrufer für interne Adressen missbrauchen lässt.
- Dateien, die der Client ausführt oder ohne Nachfrage öffnet.

## Rahmenbedingungen

- Steuerung und Text laufen über den bestehenden TLS-WebSocket, Dateien
  über HTTPS am selben Server (Dach-Entwurf).
- Ein WebSocket-Frame fasst höchstens 64 KiB (`MAX_FRAME_BYTES`). Verlauf
  kommt deshalb in Seiten.
- **Der Webview kann die Server nicht selbst abrufen.** Die CSP des Clients
  ist streng und kennt die Adressen selbst gehosteter Server nicht, und ein
  Server mit selbstsigniertem, gepinntem Zertifikat ist für den Webview gar
  nicht erreichbar. Jeder Abruf (Datei, Bild, Vorschau) läuft deshalb über
  den Rust-Teil mit dessen Zertifikatsprüfung; der Webview bekommt Bytes.
- Text ist Markdown, ohne rohes HTML, Links nur `http`/`https` und im
  Systembrowser (Dach-Entwurf). Inhalte fremder Server gelten als nicht
  vertrauenswürdig.
- Die Rechte `WRITE` und `ATTACH` gibt es im Protokoll schon; kein Mitglied
  hat sie heute.
- Protokoll und Datenbank bekommen neue Versionen (4). Ein Teil-3-Client
  verbindet sich danach nicht mehr; so ist es im Projekt entschieden.

## Aufteilung

Teil 4 ist größer als Teil 3. Vorschlag: drei Lieferungen, jede für sich
benutzbar und getestet.

| Lieferung | Inhalt |
| --- | --- |
| 4a | Nachrichten: Textkanäle, Funkkanal-Chat, Verlauf, Bearbeiten, Löschen, Markdown, Ungelesen-Marke, Rechte |
| 4b | Dateien: Hochladen, Herunterladen, Bilder und GIFs im Verlauf, Grenzen und Aufräumen |
| 4c | Linkvorschau mit Bild, GIF-Suche, Suche im Verlauf |

## Entwurf

### Was der Nutzer sieht

- Ein Klick auf einen Kanal mit dem Schild `TEXT` öffnet rechts den
  Verlauf: umrandete Zeilen, Name und Uhrzeit in Mono, darunter der Text.
  Keine Sprechblasen, keine Avatare (Dach-Entwurf).
- Unten das Eingabefeld. Enter sendet, Umschalt+Enter macht eine neue
  Zeile. Eine Büroklammer hängt Dateien an; Ziehen und Ablegen geht auch.
- Über dem Verlauf steht dauerhaft: „Text und Dateien kann der Betreiber
  dieses Servers lesen.“
- Ein Funkkanal hat denselben Verlauf, erreichbar über „Chat“ am Kanal und
  in der Funk-Leiste. In einem E2E-Funkkanal steht dort zusätzlich: „Der
  Funk in diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.“
- Kanäle mit Ungelesenem sind in der Kanalliste markiert.
- Eigene Nachrichten: „Bearbeiten“ und „Löschen“ im Kontextmenü. Eine
  bearbeitete Nachricht trägt „bearbeitet“; eine gelöschte verschwindet.
- Ein Bild oder GIF erscheint im Verlauf, höchstens in fester Größe; ein
  Klick zeigt es groß. Jede andere Datei erscheint als Zeile mit Name,
  Größe und „Herunterladen“.
- Unter einer Nachricht mit Link steht, sofern der Server sie liefert, eine
  Vorschau: Name der Seite, Titel, Beschreibung und ein kleines Bild. Das
  Bild kommt vom eigenen Server, nie direkt von der fremden Seite.
- Neben der Büroklammer öffnet „GIF“ eine Suche, sofern der Betreiber sie
  eingerichtet hat. Ein Klick auf einen Treffer sendet das GIF.

### Nachrichten

- Eine Nachricht hat: eine weltweit eindeutige ID (Ursprungsserver +
  zufällige ID), den Kanal, den Absender, eine vom Server vergebene
  laufende Nummer je Kanal, die Zeit des Servers, den Text und die Liste
  ihrer Dateien. Die laufende Nummer legt die Reihenfolge fest; Uhren der
  Clients spielen keine Rolle.
- Bearbeiten und Löschen werden als eigene Ereignisse gespeichert, nicht
  als Überschreiben (Vorbereitung für Teil 7). Der Client bekommt den
  aktuellen Stand; die Ereignisse bleiben in der Datenbank.
- Gelöscht heißt: Der Text ist aus der Datenbank entfernt, die Dateien der
  Nachricht sind von der Platte gelöscht. Übrig bleibt ein leerer Eintrag
  mit ID und Nummer, damit die Reihenfolge und ein späterer Abgleich
  stimmen.
- Grenzen: 4.000 Zeichen je Nachricht, 10 Dateien je Nachricht, 5
  Nachrichten in 5 Sekunden je Mitglied (danach `limit`, wie bei den
  anderen Befehlen).
- Der Client schickt mit jeder Nachricht eine eigene Zufallszahl. Kommt
  dieselbe nach einem Verbindungsabbruch noch einmal, legt der Server keine
  zweite Nachricht an.
- Verlauf: Der Client fragt „die 50 Nachrichten vor Nummer n“ oder „nach
  Nummer n“ an. Beim Öffnen eines Kanals die letzten 50; Hochscrollen lädt
  nach. Neue Nachrichten kommen von selbst, aber nur für Kanäle, die das
  Mitglied sehen darf.
- Ungelesen: Der Schnappschuss nennt je Kanal die letzte Nummer. Der
  Client merkt sich je Kanal, bis wohin gelesen wurde (auf dem Gerät, wie
  Flüsterlisten). Kein Lesestand auf dem Server, keine „gelesen von“-Anzeige.

### Antworten (Torsten, 2026-12-23)

- Auf eine bestimmte Nachricht kann geantwortet werden. Die Antwort steht
  im normalen Verlauf des Kanals und trägt über ihrem Text eine Zeile mit
  dem Namen und dem Anfang der beantworteten Nachricht. Ein Klick darauf
  springt dorthin, sofern sie geladen ist.
- Gespeichert wird nur der Verweis. Was die Antwort zitiert, liest der
  Server aus der beantworteten Nachricht: Wird die bearbeitet, zitieren die
  Antworten den neuen Text; wird sie gelöscht, bleibt die Antwort stehen
  und zitiert nichts mehr („gelöschte Nachricht“).
- Beantworten lässt sich nur eine vorhandene, nicht gelöschte Nachricht
  desselben Kanals. Eine Antwort auf eine Antwort ist erlaubt und bleibt
  flach: Es gibt keine Verschachtelung in der Anzeige.
- Protokoll 5, Schema 5 (eine Spalte mehr).

### Funkkanal-Chat

- Technisch derselbe Speicher wie ein Textkanal, am Funkkanal hängend. Kein
  eigener Kanal-Typ.
- **Entschieden (Torsten, 2026-12-23):** Lesen und schreiben darf, wer den
  Funkkanal betreten darf und `WRITE` hat, auch ohne gerade drin zu sein.
  Der Verlauf bleibt, wie in einem Textkanal.

### Rechte

- `WRITE`: Nachrichten schreiben. `ATTACH`: Dateien anhängen. Beide gibt
  es schon, beide wirken wie die anderen Rechte je Rolle.
- Neu `MANAGE_MESSAGES`: fremde Nachrichten löschen. Bearbeiten kann immer
  nur der Absender.
- Vorschlag (Entscheidung 2): Die Standardrolle „Mitglied“ bekommt `WRITE`
  und `ATTACH`. Ohne das könnte auf einem frischen Server niemand außer dem
  Besitzer schreiben, und Rollen verwalten kommt erst in Teil 6.
- Lesen darf, wer den Kanal sehen darf (`SEE_CHANNEL`).

### Dateien

- Hochladen: Der Client meldet über den WebSocket Name, Größe und Typ an
  und bekommt eine einmalige, kurzlebige Hochlade-Adresse. Die Datei geht
  per HTTPS dorthin, aus dem Rust-Teil. Erst die Nachricht, die sie nennt,
  macht sie sichtbar; was 15 Minuten lang keiner Nachricht gehört, wird
  gelöscht.
- Herunterladen: nur für Mitglieder, die den Kanal sehen dürfen. Der Client
  holt sich über den WebSocket eine kurzlebige Abruf-Adresse je Datei. Ein
  weitergegebener Link ist nach Minuten wertlos (Entscheidung 5).
- Auf der Platte liegen Dateien verschlüsselt, mit einem Schlüssel aus
  `DATA_KEY`, stückweise, damit große Dateien nicht im Speicher stehen.
  Metadaten stehen in der Datenbank.
- Grenzen, einstellbar vom Betreiber (Vorschlag, Entscheidung 3): 25 MB je
  Datei (`FILE_MAX_MB`), 10 GB je Server (`FILES_MAX_GB`); ist der Server
  voll, wird das Hochladen mit klarer Meldung abgelehnt. Keine Grenze je
  Mitglied in Teil 4.
- Der Dateiname wird bereinigt (keine Pfade, keine Steuerzeichen, Länge
  begrenzt). Der Typ, den der Client meldet, wird nicht geglaubt: Der
  Server erkennt Bilder an den ersten Bytes.
- Im Verlauf angezeigt werden nur PNG, JPEG, GIF und WebP bis 10 MB. Alles
  andere, auch SVG, HTML und PDF, wird nur zum Herunterladen angeboten und
  nie vom Client geöffnet. Herunterladen fragt nach dem Speicherort.
- Der Webview bekommt Bilder als Bytes vom Rust-Teil. Die CSP wird dafür um
  genau das Nötige erweitert (`img-src blob:`), nicht um fremde Adressen.

### GIFs

- Ein GIF ist eine Datei wie jede andere und läuft im Verlauf.
- **GIF-Suche bei einem Anbieter (Torsten, 2026-12-23).** Damit der
  Grundsatz hält, dass der Client keine fremden Adressen abruft, läuft die
  Suche **über den eigenen Server**:
  - Der Client schickt den Suchbegriff über den WebSocket. Der Server fragt
    den Anbieter mit dem Schlüssel des Betreibers und gibt die Treffer
    zurück (kleine Vorschauen als Bytes, wie Bilder sonst auch).
  - Wählt jemand einen Treffer, holt der Server das GIF beim Anbieter und
    legt es als Datei der Nachricht ab. Leser laden es vom eigenen Server.
  - Der Anbieter sieht so die Suchbegriffe und die Adresse des Servers,
    aber kein Mitglied und keine Adresse eines Mitglieds.
- Betreiber-Einstellung `GIF_API_KEY` (und der Anbieter). Ohne Schlüssel
  gibt es keine Suche, und der Knopf „GIF“ fehlt im Client.
- Es gelten die Grenzen für Dateien und eine eigene Grenze für Suchen je
  Mitglied und Minute. Für die Abrufe beim Anbieter gelten dieselben
  Schutzregeln wie bei der Linkvorschau (nur dessen feste Adressen, Größe,
  Zeit).
- Im Verlauf steht am GIF der Hinweis auf den Anbieter, soweit dessen
  Bedingungen ihn verlangen.
- Eine Einstellung „GIFs automatisch abspielen“ im Client, Standard an.
- **Anbieter: KLIPY (Torsten, 2026-12-23).**
- **Geändert am 2026-12-24 (Torsten: „Suche läuft auf Client, das ist
  vollkommen okay“):** KLIPYs Bedingungen verlangen, dass Suche und Abruf
  der GIFs direkt vom Gerät des Nutzers kommen, und verbieten das
  Durchreichen oder Zwischenspeichern über einen eigenen Server ohne
  schriftliche Genehmigung. Die Suche läuft deshalb **im Client direkt bei
  KLIPY**, und ein GIF aus der Suche wird als Verweis auf KLIPYs Adresse
  gesendet, den jeder Leser direkt bei KLIPY lädt. Das ist eine bewusste
  Ausnahme vom Grundsatz „der Client ruft keine fremden Adressen ab“:
  KLIPY sieht Suchbegriffe und die IP-Adresse jedes Mitglieds, das sucht
  oder ein solches GIF angezeigt bekommt. Ein Schalter je Gerät stellt das
  Laden ab. Die folgenden Punkte zum Weg über den eigenen Server sind damit
  überholt.
- **Vor dem Bauen zu prüfen:** KLIPYs Schnittstelle und Bedingungen
  anhand der aktuellen Dokumentation, nicht aus dem Gedächtnis (Verfügbarkeit seiner
  Schnittstelle, Bedingungen für das Zwischenspeichern und für
  nicht-kommerzielle Nutzung, Pflicht zur Namensnennung) und der Text der
  Datenschutzerklärung: Suchbegriffe gehen an den Betreiber des Servers und
  von dort an den Anbieter.

### Linkvorschau

- **Der Server ruft ab, nicht der Client** (folgt aus dem Dach-Entwurf:
  Der Client lädt nichts von fremden Adressen). Die verlinkte Seite sieht
  die Adresse des Servers, nicht die der Leser.
- Abgerufen wird beim Senden, höchstens die ersten 3 Links einer
  Nachricht. Gelesen werden Titel, Beschreibung und Name der Seite
  (OpenGraph, sonst `<title>`).
- **Mit Vorschaubild (Torsten, 2026-12-23).** Nennt die Seite ein Bild,
  holt der Server es unter denselben Schutzregeln (höchstens 2 MB, nur
  PNG, JPEG, WebP, GIF nach den ersten Bytes), verkleinert es auf höchstens
  320 Pixel Kantenlänge und legt nur diese Verkleinerung ab. Das Original
  wird nie an Clients gegeben. Bilder mit unplausiblen Maßen werden
  verworfen, bevor sie entpackt werden; das Entpacken läuft mit festen
  Grenzen für Speicher und Zeit.
- Schutz des Servers: nur `http`/`https`, nur Standardports; der Name wird
  aufgelöst und die Adresse geprüft (keine internen, lokalen oder
  reservierten Bereiche), verbunden wird mit genau dieser geprüften
  Adresse; Weiterleitungen höchstens 3, jede wird genauso geprüft;
  höchstens 512 KiB und 5 Sekunden für die Seite; nur `text/html`.
  Ergebnis 24 Stunden zwischengespeichert, begrenzte Zahl von Abrufen je
  Mitglied und Minute.
- Was die Seite liefert, wird als reiner Text angezeigt, gekürzt, ohne
  Markdown und ohne HTML.
- Betreiber-Schalter `LINK_PREVIEW`, **ab Werk an** (Torsten, 2026-12-23).
  Aus heißt: keine Abrufe, keine Vorschau.

### Suche

- Volltextsuche über die Nachrichten der Kanäle, die das Mitglied sehen
  darf, auf dem Server. Ergebnis: Treffer mit Kanal, Absender, Zeit und
  Ausschnitt; ein Klick springt in den Verlauf.
- Gelöschte Nachrichten sind nicht auffindbar, bearbeitete nur mit ihrem
  aktuellen Text.

### Aufbau im Code

- `crates/singularity-protocol`: neue Nachrichten (senden, bearbeiten,
  löschen, Verlauf, Suche, Datei anmelden und abrufen), neues Recht,
  Version 4. Reine Regeln (Textgrenzen, Dateinamen bereinigen) dort, damit
  Server und Client dieselben haben.
- `server/singularity`: `text.rs` (Regeln und Verteilung), `store.rs` und
  `db.rs` (Schema 4: Nachrichten, Ereignisse, Dateien, Vorschau-Cache),
  `files.rs` (HTTPS-Wege, Verschlüsselung auf der Platte, Aufräumen),
  `preview.rs` (Abruf mit den Schutzregeln, als reine Prüfungen testbar).
- `apps/singularity-client`: Verlauf je Kanal im `Manager` mit begrenztem
  Speicher, Hoch- und Herunterladen mit der vorhandenen Zertifikatsprüfung.
- `apps/companion/src-tauri`: `sg_text_*`- und `sg_file_*`-Befehle mit
  Prüfung an der IPC-Grenze.
- `apps/companion/src/singularity`: Verlaufsansicht, Eingabe,
  Markdown-Darstellung (eigene, kleine, ohne HTML-Durchreichung),
  Ungelesen-Marken. Reine Logik nach `src/lib/`.

### Tests

- Regeln und Speicher als Unit-Tests wie bisher; Server gegen echten
  Client im Prozess.
- Für die Vorschau: jede Schutzregel mit einem lokalen Testserver
  (interne Adresse, Weiterleitung auf interne Adresse, zu groß, zu langsam,
  falscher Typ).
- Für Dateien: Rechte beim Abruf, abgelaufene Adressen, volle Platte,
  verwaiste Dateien, Bereinigung der Namen.
- `e2e/`: ein Lauf mit zwei kopflosen Mitgliedern, die schreiben, eine
  Datei tauschen und den Verlauf nach einem Server-Neustart wiederfinden.
- Markdown: feste Eingaben mit HTML, Skript-Links und überlangen Zeilen
  dürfen nichts Ausführbares ergeben.

### Betrieb und Doku

- Neue Einstellungen in `deploy/singularity/README.md`: `FILE_MAX_MB`,
  `FILES_MAX_GB`, `LINK_PREVIEW`, `GIF_API_KEY`, und was das Volume jetzt
  enthält.
- Die Sicherung des Volumes umfasst jetzt Dateien; die Größe wächst.
- Datenschutzerklärung und Store-Text prüfen: Der Client zeigt jetzt
  Inhalte und Dateien fremder Server (offener Prüfpunkt im Dach-Entwurf).

## Bekannte Grenzen

- Der Betreiber kann allen Text und alle Dateien lesen, auch im Chat eines
  E2E-Funkkanals.
- Eine gelöschte Datei ist vom Server weg, aber nicht von den Geräten, die
  sie schon geladen haben.
- Die Linkvorschau verrät der verlinkten Seite, dass jemand auf diesem
  Server den Link geteilt hat, und die Adresse des Servers.
- Die GIF-Suche gibt Suchbegriffe an den Betreiber und an den Anbieter.
- Der Server entpackt für Vorschaubilder fremde Bilddaten. Das ist die
  größte neue Angriffsfläche dieses Teils; deshalb die festen Grenzen und
  der Schalter.
- Der Server prüft Dateien nicht auf Schadsoftware.

## Entscheidungen

Getroffen von Torsten am 2026-12-23:

1. **Funkkanal-Chat:** dauerhaft. Lesen und schreiben darf jeder, der den
   Kanal betreten darf; der Verlauf bleibt.
4. **GIFs:** mit GIF-Suche bei einem Anbieter, und zwar KLIPY. Umgesetzt
   über den eigenen Server, damit kein Mitglied den Anbieter direkt
   anspricht (Claude).
6. **Linkvorschau:** Der Server ruft ab, mit Vorschaubild, ab Werk an.
8. **Reihenfolge:** 4a, 4b, 4c. Die Bildschirmfreigabe (Teil 8) kommt
   danach und braucht einen eigenen Entwurf.

Noch nicht ausdrücklich entschieden; gebaut wird nach dem Vorschlag, bis
Torsten etwas anderes sagt:

2. **Schreibrecht ab Werk:** `WRITE` und `ATTACH` für die Rolle „Mitglied“.
3. **Dateigrenzen ab Werk:** 25 MB je Datei, 10 GB je Server, beides vom
   Betreiber einstellbar.
5. **Dateien abrufen:** nur Mitglieder mit Sicht auf den Kanal, kein
   dauerhaft gültiger Link.
7. **Aufbewahrung:** Verlauf und Dateien bleiben, bis jemand sie löscht.

## Dem Erbauer überlassen

- Ob die Volltextsuche von SQLite in der verschlüsselten Variante
  verfügbar ist, die der Server benutzt; sonst eine einfache Suche über
  den Text mit Grenze für die Trefferzahl.
- Die genaue Form der kurzlebigen Hoch- und Abruf-Adressen.
- Wie viele Nachrichten der Client je Kanal im Speicher hält.
