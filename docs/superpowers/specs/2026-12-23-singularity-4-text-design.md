# SubraumSingularity Teil 4 — Text, Dateien, Funkkanal-Chat

Stand: 2026-12-23 · Status: **Entwurf, wartet auf Torstens Entscheidungen**
(Abschnitt „Entscheidungen für Torsten“ am Ende). Gebaut wird erst danach,
aus einem eigenen Plan.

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
   angezeigt und läuft.
5. **Linkvorschau im Chat** (Torsten, 2026-12-23): Titel und Beschreibung
   einer verlinkten Seite unter der Nachricht.
6. **Suche** im Verlauf der Kanäle, die ich sehen darf.
7. Der Textspeicher ist so gebaut, dass Teil 7 (Föderation) ihn nicht
   umbauen muss.

## Nicht-Ziele

- Kein Ende-zu-Ende für Text und Dateien (Dach-Entwurf). Der Betreiber
  kann lesen.
- Kein Forum (Teil 5), keine Moderationswerkzeuge über „Nachricht löschen“
  hinaus (Teil 6).
- Keine Direktnachrichten zwischen zwei Mitgliedern.
- Keine Reaktionen, keine Erwähnungen mit Benachrichtigung, keine Threads,
  keine Sprachnachrichten.
- Keine GIF-Suche bei einem fremden Anbieter (Vorschlag, siehe Entscheidung 4).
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
| 4c | Linkvorschau und Suche |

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
  Vorschau: Name der Seite, Titel, Beschreibung. Kein Bild von außen.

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

### Funkkanal-Chat

- Technisch derselbe Speicher wie ein Textkanal, am Funkkanal hängend. Kein
  eigener Kanal-Typ.
- Vorschlag (Entscheidung 1): Lesen und schreiben darf, wer den Funkkanal
  betreten darf und `WRITE` hat, auch ohne gerade drin zu sein. Der Verlauf
  bleibt, wie in einem Textkanal. Begründung: Das ist das Verhalten, das
  Leute von Discord kennen, und es braucht keine Sonderregeln beim Betreten
  und Verlassen.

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

- Ein GIF ist eine hochgeladene Datei wie jede andere und läuft im Verlauf.
- Vorschlag (Entscheidung 4): keine Suche bei Tenor, Giphy oder ähnlichen.
  Die sähen Suchbegriffe und IP-Adressen, bräuchten einen Schlüssel beim
  Anbieter und einen Eintrag in der Datenschutzerklärung und in der CSP.
  Wer ein GIF teilen will, zieht die Datei hinein oder fügt sie aus der
  Zwischenablage ein.
- Eine Einstellung „GIFs automatisch abspielen“ im Client, Standard an.

### Linkvorschau

- **Der Server ruft ab, nicht der Client** (folgt aus dem Dach-Entwurf:
  Der Client lädt nichts von fremden Adressen). Die verlinkte Seite sieht
  die Adresse des Servers, nicht die der Leser.
- Abgerufen wird beim Senden, höchstens die ersten 3 Links einer
  Nachricht. Gelesen werden Titel, Beschreibung und Name der Seite
  (OpenGraph, sonst `<title>`). Kein Vorschaubild in Teil 4.
- Schutz des Servers: nur `http`/`https`, nur Standardports; der Name wird
  aufgelöst und die Adresse geprüft (keine internen, lokalen oder
  reservierten Bereiche), verbunden wird mit genau dieser geprüften
  Adresse; Weiterleitungen höchstens 3, jede wird genauso geprüft;
  höchstens 512 KiB und 5 Sekunden; nur `text/html`. Ergebnis 24 Stunden
  zwischengespeichert, begrenzte Zahl von Abrufen je Mitglied und Minute.
- Was die Seite liefert, wird als reiner Text angezeigt, gekürzt, ohne
  Markdown und ohne HTML.
- Betreiber-Schalter `LINK_PREVIEW` (Vorschlag, Entscheidung 6: Standard
  an). Aus heißt: keine Abrufe, keine Vorschau.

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
  `FILES_MAX_GB`, `LINK_PREVIEW`, und was das Volume jetzt enthält.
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
- Der Server prüft Dateien nicht auf Schadsoftware.

## Entscheidungen für Torsten

Jeweils mit meinem Vorschlag. Alles andere oben würde ich so bauen.

1. **Funkkanal-Chat:** Wer liest und schreibt, und bleibt der Verlauf?
   Vorschlag: jeder, der den Kanal betreten darf; der Verlauf bleibt.
   Alternative: nur wer gerade im Kanal ist, und der Verlauf wird geleert,
   wenn der Kanal leer ist.
2. **Schreibrecht für alle Mitglieder ab Werk?** Vorschlag: ja, `WRITE`
   und `ATTACH` für die Rolle „Mitglied“.
3. **Dateigrenzen ab Werk:** Vorschlag 25 MB je Datei, 10 GB je Server,
   beides vom Betreiber einstellbar.
4. **GIFs:** Vorschlag nur hochgeladene GIFs, keine Suche bei einem
   fremden Anbieter.
5. **Dateien abrufen:** Vorschlag nur Mitglieder mit Sicht auf den Kanal,
   kein dauerhaft gültiger Link.
6. **Linkvorschau:** Vorschlag der Server ruft ab, ohne Bild, ab Werk an,
   vom Betreiber abschaltbar.
7. **Aufbewahrung:** Vorschlag Verlauf und Dateien bleiben, bis jemand sie
   löscht. Alternative: eine Einstellung „älter als n Tage löschen“.
8. **Reihenfolge:** Vorschlag 4a, 4b, 4c wie oben. Die Bildschirmfreigabe
   (Teil 8) käme danach und braucht einen eigenen Entwurf.

## Dem Erbauer überlassen

- Ob die Volltextsuche von SQLite in der verschlüsselten Variante
  verfügbar ist, die der Server benutzt; sonst eine einfache Suche über
  den Text mit Grenze für die Trefferzahl.
- Die genaue Form der kurzlebigen Hoch- und Abruf-Adressen.
- Wie viele Nachrichten der Client je Kanal im Speicher hält.
