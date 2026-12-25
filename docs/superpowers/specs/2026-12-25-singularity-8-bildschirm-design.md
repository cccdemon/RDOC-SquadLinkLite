# SubraumSingularity Teil 8 — Bildschirm- und App-Freigabe

Stand: 2026-12-25 · Status: **Entwurf zur Entscheidung, nichts davon ist
gebaut.** Eintrag B5 der Anforderungsliste
(`docs/superpowers/plans/2026-12-25-anforderungen.md`), Teil 8 des
Dach-Entwurfs (`2026-12-21-singularity-overview-design.md`). Die zehn Fragen
am Ende („Entscheidungen für dich“) müssen beantwortet sein, bevor ein Plan
geschrieben wird.

**Wie belastbar dieses Dokument ist.** Was über den heutigen Code steht, ist
gelesen und mit Datei genannt. Bitraten, Eigenschaften der Plattform-APIs,
Namen von Crates und alles zu Patenten und Lizenzen stammt aus dem
Gedächtnis: Beim Schreiben gab es kein Netz, nichts davon konnte nachgeschlagen
werden. Solche Stellen sind als „aus dem Gedächtnis“ oder „Schätzung“
markiert. Die Zahlen zur Sprachlast sind die gemessenen aus
`deploy/singularity/README.md`.

## Entschieden (Torsten, 2026-12-25)

Diese Punkte gelten und gehen dem Rest dieses Entwurfs vor.

1. **Die höchste Übertragungsqualität ist am Server einstellbar**, „so dass
   Serveradmins Bandbreite besser berechnen und sparen können“. Der Entwurf
   sieht das bereits vor (Abschnitt 7: höchste Stufe, Bildrate und ein
   Gesamtbudget für ausgehende Bandbreite); damit ist es eine feste
   Anforderung, kein Vorschlag mehr.
2. **Bildschirmfreigabe als Recht** („ggf. als Recht einbauen: Screensharing
   erlauben“). Ein eigenes Recht entscheidet, wer freigeben darf; es wird wie
   alle Rechte über Rollen vergeben.

Dazu vorgeschlagen und von Torsten am 2026-12-25 angenommen („ja das passt
erstmal so“), also Teil der Anforderung:

- **Zwei Ebenen der Grenze.** Der Betreiber setzt in der
  Server-Konfiguration eine harte Obergrenze (Stufe, Bildrate, Gesamtbudget),
  über die niemand in der App hinauskommt, weil er die Leitung bezahlt.
  Darunter stellen Admins mit dem Recht „Server verwalten“ in der App ein,
  was auf ihrem Server gilt. Der Entwurf kennt bisher nur die erste Ebene.
- **Höchste Stufe je Rolle.** Neben „darf freigeben“ eine höchste Stufe an
  der Rolle (zum Beispiel Mitglied bis 720p, Streamer bis 1080p). Es gilt die
  höchste Stufe aus den Rollen eines Mitglieds, nie mehr als die Grenze des
  Servers. Das macht die Bandbreite planbar, ohne die Freigabe ganz zu
  verbieten.
- **Eine Rechenhilfe im Dialog.** Neben der Einstellung steht, was sie
  kostet: „1080p mit 30 Bildern: etwa 5 Mbit/s je Zuschauer“ und die
  Summe für die eingestellte Zahl gleichzeitiger Freigaben und Zuschauer.
  Die Zahlen dafür sind zu messen, nicht zu schätzen (Abschnitt 8).

Weitere Entscheidungen (Torsten, 2026-12-25, per Dialog):

3. **Der Server leitet das Bild weiter** (Modell a), ungeöffnet wie beim
   Funk.
4. **Stufen:** 480 / 720 / 1080 / 1440 / 2160; 480p ist die kleinste.
5. **Nur lizenzfreie Codecs** (VP9 oder AV1), **kein H.264**. Abweichend von
   der Empfehlung des Entwurfs. Folge, die der umgearbeitete Entwurf
   ausführen muss: Hardware-Kodierer dafür gibt es nur auf neueren
   Grafikkarten; auf älteren Rechnern kodiert die CPU, was hohe Stufen
   ausschließen kann. Welche Stufe ein Rechner anbieten darf, muss die App
   deshalb selbst prüfen.
6. **Die Oberfläche darf das empfangene Bild dekodieren und anzeigen**;
   Aufnahme, Kodierung, Netzwerk und Schlüssel bleiben in Rust.
7. **Alle drei Desktop-Systeme in der ersten brauchbaren Lieferung**
   (Windows, macOS, Linux), teilen und zuschauen. Abweichend von der
   Empfehlung „zuerst nur Windows teilt“; macht die erste Lieferung deutlich
   größer.
8. **Ton:** zuerst keiner.
9. **Mehrere Teilende je Kanal von Anfang an**, vom Betreiber begrenzt.
   Abweichend von der Empfehlung „zuerst einer“.
10. **Vorgabe:** an, höchstens 1080p mit 30 Bildern und 50 Mbit/s für den
    ganzen Server.

Nicht gefragt und nach der Empfehlung gesetzt: erst messen (Versuche und
Transport mit Testbildern), 4K erst versprechen, wenn die Fehlerbehandlung
steht.

**Der Entwurf ist vor dem Plan umzuarbeiten:** Codec-Abschnitt (4) auf VP9
und AV1, Lieferungen (8) auf drei Systeme und mehrere Teilende.

Berührt die Entscheidungsfragen 8 und 10 am Ende.

## Absicht

Wer in einem Funkkanal steht (Funk = die Sprachkanäle des Server-Modus), soll
den anderen im Kanal einen Bildschirm oder ein einzelnes Programmfenster
zeigen können, „bei bis zu 4k (in stufen, angefangen von 420p)“ (Torsten,
2026-12-23).

## Was das für das Projekt bedeutet, vorweg

- **Es ist die größte neue Abhängigkeitsfläche, die das Projekt je aufnähme.**
  Im Baum gibt es heute keine Bildaufnahme, keinen Video-Encoder und keinen
  Video-Decoder. `apps/companion/src-tauri/Cargo.toml` enthält gar keine
  Medien-Crates; die Audio-Crates (`cpal`, `audiopus`, `nnnoiseless`,
  `webrtc`) stehen in `apps/companion-core/Cargo.toml`. In beiden
  `Cargo.lock`-Dateien findet sich kein Eintrag zu H.264, VP8/VP9, AV1,
  PipeWire, ScreenCaptureKit oder einer Kamera-/Bildschirm-Bibliothek
  (per Suche geprüft). Die Webview-Seite benutzt weder `getDisplayMedia`
  noch WebCodecs.
- **Der Server wird zum Weiterleiter für Bild.** Das Produktversprechen in
  `CLAUDE.md` und `README.md` („No SFU, no media server, no recording“) gilt
  für das Mesh. Der Server-Modus ist davon schon für Sprache abgewichen (der
  Server leitet den Funk weiter). Mit dem hier empfohlenen Modell ist er auch
  für Bild genau das, was man gemeinhin SFU nennt (ein Server, der Ströme
  ungeöffnet an ausgewählte Empfänger kopiert). Aufnahme gibt es weiter
  keine. Das muss in README und Betreiber-Doku so stehen, nicht versteckt.
- **Die Kosten trägt die Leitung des Betreibers.** Eine einzige Freigabe in
  1080p an einen einzigen Zuschauer ist so viel Verkehr wie rund hundert
  gleichzeitige Sprecher (Rechnung unten).

## Ziele

1. Ein Mitglied im Funkkanal gibt ein Fenster oder einen Bildschirm frei; wer
   im selben Kanal steht, kann zusehen.
2. Qualitätsstufen von der kleinsten bis 2160p (4K), mit Obergrenzen, die der
   Betreiber setzt.
3. In einem Kanal im verschlüsselten Modus (`Channel.e2e`) kann der Server
   das Bild so wenig öffnen wie den Ton.
4. Der Server schützt sich und seine Leitung: feste Grenzen je Strom, je
   Kanal und für den ganzen Server.
5. Sprache leidet nie unter Bild. Wenn die Leitung nicht reicht, ruckelt das
   Bild, nicht der Funk.

## Nicht-Ziele

- Kein Kamera-Video (Dach-Entwurf, bleibt ausgeschlossen).
- Keine Freigabe im Mesh-Modus. Das Mesh bleibt, wie es ist.
- Keine Aufnahme, kein Mitschnitt, keine „Wiederholung“ auf dem Server.
- Keine Fernsteuerung des freigegebenen Rechners.
- Keine Freigabe und kein Zusehen auf Android (Begründung im Abschnitt
  Plattformen). Der Server-Modus ist dort ohnehin nicht verfügbar: Die
  `sg_*`-Befehle antworten auf Mobilgeräten mit `"unavailable"`
  (`apps/companion/src-tauri/src/singularity.rs`).
- Kein Umkodieren auf dem Server. Der Server rechnet nie am Bild.
- Kein Einklinken in Spiele (kein „Game Capture“ per Hook wie bei OBS). Das
  ist der Weg, der mit Anti-Cheat kollidiert.

## Anti-Ziele

- Ein Server, der in einem E2E-Kanal das Bild öffnen kann.
- Eine Freigabe, die läuft, ohne dass der Freigebende es dauerhaft sieht,
  oder die ohne neuen Klick von selbst wieder anläuft.
- Ein Server, der Bild an eine UDP-Adresse schickt, die sich nicht
  ausgewiesen hat, oder der sich durch Nachforderungen als Verstärker
  benutzen lässt.
- Bild, das dem Funk Bandbreite oder Sendepuffer wegnimmt.
- UI oder Doku, die die Freigabe pauschal „Ende-zu-Ende verschlüsselt“ nennt.
  Richtig ist wie beim Funk: Es hängt vom Modus des Kanals ab.

## 1. Was verlangt ist, in Zahlen

### „420p“

420p ist keine übliche Stufe. Üblich sind 360p (640×360) und 480p (854×480).
Ich nehme an, dass 480p gemeint war, und rechne damit; das ist Frage 2 am
Ende.

### Die Leiter

Vorschlag: fünf Stufen, jeweils im Seitenverhältnis der Quelle (die Stufe
nennt die Höhe; ein 21:9-Fenster wird nicht verzerrt).

| Stufe | Bild bei 16:9 | Wofür |
| --- | --- | --- |
| 480p | 854×480 | Rückfall, schwache Leitungen, „ich will nur sehen, wo du bist“ |
| 720p | 1280×720 | Spiele bei knapper Leitung |
| 1080p | 1920×1080 | der Normalfall; Text ist lesbar |
| 1440p | 2560×1440 | große Monitore, feiner Text |
| 2160p | 3840×2160 | 4K |

Dazu zwei Profile, weil Desktop und Spiel sich völlig verschieden verhalten:

- **Text** (Desktop, Editor, Karten, Tabellen): scharf geht vor flüssig,
  15 Bilder/s, höchstens 30. Ein stehender Desktop braucht fast nichts, beim
  Scrollen und Fensterwechsel kommen Spitzen.
- **Bewegung** (Spiele, Video): 30 oder 60 Bilder/s, durchgehend hohe Rate.

### Bitraten je Stufe

**Schätzung aus dem Gedächtnis**, für H.264 aus einem Hardware-Encoder,
Echtzeit, ohne B-Bilder. Es sind Rechenwerte für die Planung, keine Messung;
eine Messung an echtem Material gehört in Schritt 0 (Abschnitt 8). AV1 käme
bei gleicher Qualität mit etwa zwei Dritteln aus, bei Text mit deutlich
weniger (Schätzung).

| Stufe | Text 15–30 fps | Bewegung 30 fps | Bewegung 60 fps |
| --- | --- | --- | --- |
| 480p | 0,5 Mbit/s | 1 Mbit/s | 1,5 Mbit/s |
| 720p | 1 Mbit/s | 2,5 Mbit/s | 4 Mbit/s |
| 1080p | 2 Mbit/s | 5 Mbit/s | 8 Mbit/s |
| 1440p | 3,5 Mbit/s | 9 Mbit/s | 14 Mbit/s |
| 2160p | 6 Mbit/s | 16 Mbit/s | 25 Mbit/s |

Obendrauf kommen 5 bis 8 % für die Verpackung (Köpfe, Prüfsummen der
Versiegelung, UDP/IP), wenn ein Datagramm wie heute höchstens 1200 Byte groß
ist (`MAX_DATAGRAM_BYTES` in `crates/singularity-protocol/src/voice.rs`).

### Was das am Server heißt

Annahme: Modell (a) aus Abschnitt 2, der Server kopiert den Strom an jeden
Zuschauer. Ausgehend am Server = Bitrate × Zuschauer. 1 Mbit/s sind
125 000 Byte pro Sekunde.

| Freigabe | Bitrate | Byte/s je Zuschauer | Server ausgehend bei 1 / 5 / 20 Zuschauern |
| --- | --- | --- | --- |
| 480p Text | 0,5 Mbit/s | 62 500 | 0,5 / 2,5 / 10 Mbit/s |
| 720p Bewegung 30 | 2,5 Mbit/s | 312 500 | 2,5 / 12,5 / 50 Mbit/s |
| 1080p Text | 2 Mbit/s | 250 000 | 2 / 10 / 40 Mbit/s |
| 1080p Bewegung 30 | 5 Mbit/s | 625 000 | 5 / 25 / 100 Mbit/s |
| 1080p Bewegung 60 | 8 Mbit/s | 1 000 000 | 8 / 40 / 160 Mbit/s |
| 1440p Bewegung 60 | 14 Mbit/s | 1 750 000 | 14 / 70 / 280 Mbit/s |
| 2160p Text | 6 Mbit/s | 750 000 | 6 / 30 / 120 Mbit/s |
| 2160p Bewegung 30 | 16 Mbit/s | 2 000 000 | 16 / 80 / 320 Mbit/s |
| 2160p Bewegung 60 | 25 Mbit/s | 3 125 000 | 25 / 125 / 500 Mbit/s |

### Vergleich mit dem gemessenen Funk

Aus `deploy/singularity/README.md` („Gemessene Last“, 2026-12-22, LXC mit
2 Kernen und 2 GB RAM):

- 100 Teilnehmer, alle senden gleichzeitig: 463 Mbit/s und 53 800 Pakete/s
  ausgehend, Median 59 % eines Kerns, 22 MiB RAM. Das sind 9 900 Paare
  Sprecher/Hörer, also rund **47 kbit/s je Paar** (463 Mbit/s ÷ 9 900,
  von mir gerechnet).
- Normalbetrieb laut derselben Datei: 1 bis 5 sprechen, 50 bis 200 kbit/s
  je Hörer, „wenige Mbit/s“ am Server.

Daran gemessen:

- **Eine** 1080p-Freigabe (Bewegung 30) an **einen** Zuschauer: 5 Mbit/s, so
  viel wie etwa 106 gleichzeitig hörbare Sprecher.
- Dieselbe Freigabe an 20 Zuschauer: 100 Mbit/s. Das ist das 25- bis
  50-Fache dessen, was ein gut besuchter Funkkanal im Normalbetrieb kostet.
- 2160p mit 60 Bildern an 20 Zuschauer: 500 Mbit/s, mehr als der
  schlimmste gemessene Fall des Funks (100 von 100 reden durcheinander).
- **Volumen:** 100 Mbit/s über einen Abend von drei Stunden sind 135 GB,
  500 Mbit/s sind 675 GB. Bei einer gemieteten Maschine mit Volumengrenze
  oder 100-Mbit-Anbindung ist das die eigentliche Rechnung.
- **Pakete und CPU (Schätzung):** 25 Mbit/s sind etwa 2 700 Datagramme pro
  Sekunde je Zuschauer, bei 20 Zuschauern rund 54 000 pro Sekunde. Das ist
  die Paketrate, die der Server im Sprachtest mit gut einem halben Kern
  getragen hat. Der Server versiegelt heute jedes ausgehende Datagramm je
  Hörer neu mit der äußeren Schicht
  (`server/singularity/src/voice_udp.rs`); das bliebe für Bild so. Die CPU
  ist also voraussichtlich nicht die Grenze, die Leitung ist es. Das ist zu
  messen, nicht zu glauben.

### Die Leitung des Freigebenden

Der Freigebende lädt hoch. Übliche Heimanschlüsse haben 10 bis 50 Mbit/s
Upload (aus dem Gedächtnis: VDSL bis 40, Kabel oft 20 bis 50, Glasfaser
mehr). 2160p mit 60 Bildern (25 Mbit/s) geht an vielen Anschlüssen gar
nicht, 1080p geht fast überall. Das begrenzt die Stufe stärker als jede
Einstellung am Server.

## 2. Die Architekturfrage

Drei Modelle. Rechenbeispiel überall: 1080p Bewegung 30 (5 Mbit/s),
5 und 20 Zuschauer.

### (a) Der Server leitet weiter, wie beim Funk

Der Freigebende schickt den versiegelten Strom einmal an den Server. Der
Server kopiert ihn ungeöffnet an die Zuschauer.

- **Upload des Freigebenden:** 5 Mbit/s, unabhängig von der Zuschauerzahl.
- **Server:** eingehend 5 Mbit/s, ausgehend 25 Mbit/s (5 Zuschauer) bzw.
  100 Mbit/s (20).
- **Wer zahlt:** der Betreiber, mit Leitung und Volumen. Er braucht
  Stellschrauben (Abschnitt 7).
- **Strenges NAT:** kein Problem. Der Server hat eine öffentliche Adresse,
  alle bauen nach außen auf; so läuft der Funk schon. Offen ist nur der Fall
  „UDP ganz gesperrt“ (siehe Rückfall in Abschnitt 7).
- **Ende-zu-Ende:** dieselbe Bauart wie beim Funk im verschlüsselten Modus.
  Der Freigebende erzeugt einen eigenen Schlüssel für den Strom und gibt ihn
  über die schon bestehenden Paar-Schlüssel der Funksitzung an die anderen im
  Kanal; der Server reicht durch und sieht nur versiegelte Bytes. Im
  Standard-Modus kann der Betreiber mitsehen, so wie er mithören kann.
- **Verzögerung:** ein Umweg über den Server. Erwartung (Schätzung) 100 bis
  200 ms von Bildschirm zu Bildschirm, davon der Server wenige Millisekunden.
- **Was es an Neuem braucht:** keinen neuen Verbindungsweg. Die UDP-Sitzung,
  die Adressprüfung mit Prüfwert, die Sitzungsschlüssel je Richtung und der
  Wiederholungsschutz sind da (`crates/singularity-protocol/src/voice.rs`,
  `server/singularity/src/voice_udp.rs`,
  `apps/singularity-client/src/voice/driver.rs`).

### (b) Direkt zwischen Freigebendem und Zuschauern

Die ursprüngliche Idee des Produkts, wie im Mesh.

- **Upload des Freigebenden:** 5 Mbit/s **je Zuschauer**: 25 Mbit/s bei 5,
  100 Mbit/s bei 20. An einem Heimanschluss ist bei 1080p nach drei bis fünf
  Zuschauern Schluss, bei 4K nach einem.
- **Server:** nur Vermittlung, kein Bildverkehr. Kostet den Betreiber nichts.
- **Strenges NAT:** Hier bricht es. Zwei Teilnehmer hinter strengem NAT
  (Mobilfunk, manche Kabelanschlüsse, Firmennetze) finden ohne Relay nicht
  zueinander. **Ein TURN-Relay gibt es nicht** (`CLAUDE.md`: „TURN is not
  deployed“), und ein Relay wäre wieder ein Server, der den Verkehr trägt.
  Ein Teil der Zuschauer sähe also schlicht nichts.
- **Privatsphäre:** Jeder Zuschauer erfährt die IP-Adresse des Freigebenden
  und umgekehrt. Im Server-Modus sehen Mitglieder heute nur den Server. Das
  wäre ein Rückschritt, der in jeder Community mit Fremden zählt.
- **Ende-zu-Ende:** von selbst, je Paar. Einmal kodieren geht weiter,
  versiegelt wird je Zuschauer.
- **Verzögerung:** die kleinste.
- **Was es an Neuem braucht:** einen kompletten zweiten Verbindungsweg im
  Server-Modus (Adressen aushandeln, Löcher stanzen, Verbindungen
  überwachen). Den Baukasten gäbe es über `webrtc` in `companion-core`, aber
  der Dach-Entwurf hat für den Server-Modus ausdrücklich entschieden: „Kein
  STUN/TURN/ICE“.

### (c) Mischform

Direkt, wo es geht; über den Server, wo nicht. Oder: direkt bis k Zuschauer,
darüber der Server.

- **Bandbreite:** irgendwo zwischen (a) und (b), schwer vorherzusagen. Der
  Betreiber kann seine Kosten nicht planen, der Freigebende seinen Upload
  nicht.
- **Strenges NAT:** gelöst, weil der Server einspringt.
- **Privatsphäre:** wie (b), sobald ein direkter Weg benutzt wird.
- **Preis:** zwei Transportwege, zwei Schlüsselwege, doppelte Tests, und
  Fehlerbilder der Art „bei Kira geht es, bei Vex nicht“. Der Dach-Entwurf
  hat eine ähnliche Mischform (der Client als Brücke) schon einmal verworfen.

### Empfehlung: (a)

Der Server leitet weiter. Gründe, in dieser Reihenfolge:

1. Es funktioniert für alle, die Funk haben. Ohne TURN ist (b) für einen Teil
   der Leute kaputt, und (c) heißt, (a) trotzdem ganz zu bauen.
2. Der Upload eines Heimanschlusses trägt (b) nur für eine Handvoll
   Zuschauer.
3. Mitglieder erfahren voneinander keine IP-Adressen.
4. Ein Datenweg, eine Schlüsselbauart, die es schon gibt und die gemessen ist.
5. Die Kosten liegen beim Betreiber, und der bekommt harte Obergrenzen. Wer
   einen kleinen Server mietet, stellt 1080p und 50 Mbit/s ein und weiß, was
   ihn ein Abend kostet.

Der Preis ist klar zu benennen: Der Server-Modus hat dann einen Server, der
Bild weiterleitet. Er nimmt nichts auf und kann im E2E-Kanal nichts öffnen,
aber „kein Medienserver“ gilt dort nicht mehr.

## 3. Stufen bei vielen Zuschauern

Zuschauer haben verschiedene Leitungen und verschiedene Fenstergrößen. Der
Server kann nicht umkodieren (er soll nicht rechnen, und im E2E-Kanal kann er
nicht). Drei Wege:

- **Ein Strom in der Stufe, die der Freigebende wählt.** Am einfachsten.
  Wer eine zu schwache Leitung hat, sieht Ruckeln und bekommt den Hinweis
  „Leitung reicht nicht“ wie im Funk. Kostet den Freigebenden einmal Upload.
- **Simulcast:** Der Freigebende kodiert zwei (oder drei) Fassungen
  gleichzeitig, zum Beispiel 1080p und 480p, und lädt beide hoch. Der Server
  schickt jedem Zuschauer die Fassung, die dieser verlangt. Kostet den
  Freigebenden die Summe der Fassungen an Upload (hier 5 + 1 = 6 Mbit/s) und
  einen zweiten Encoder-Lauf; Hardware-Encoder können das in der Regel (aus
  dem Gedächtnis, je Grafikkarte begrenzt). Geht auch im E2E-Kanal, weil der
  Server nur die Nummer der Fassung lesen muss, nicht das Bild.
- **Skalierbare Kodierung (SVC):** eine Kodierung in Schichten, der Server
  lässt Schichten weg. Elegant, aber Hardware-Encoder können es kaum, und in
  H.264 praktisch gar nicht (aus dem Gedächtnis). Nicht weiter verfolgt.

**Vorschlag:**

- Erster Schritt: ein Strom. Der Freigebende wählt Stufe und Profil, bis zur
  Obergrenze von Server und Recht. Vorbelegt ist 1080p; die App schlägt
  nichts vor, was über der Quelle liegt.
- Späterer Schritt: zwei Fassungen (die gewählte und eine kleine). Dann wählt
  **der Zuschauer** zwischen „voll“ und „klein“, und seine App schaltet von
  selbst auf „klein“, wenn Pakete fehlen. Das Drahtformat trägt die Nummer
  der Fassung von Anfang an, so wie das Funk-Format die Ziel-Nummer schon in
  Teil 2 trug.
- **Der Server wählt nie die Qualität.** Er setzt nur Obergrenzen durch.
- **Zusehen ist eine Entscheidung, kein Zwang.** Anders als beim Funk, wo
  jeder im Kanal jede Stimme bekommt, schickt der Server Bild nur an den, der
  „Ansehen“ geklickt hat. Das ist kein Sprecher-Deckel durch die Hintertür:
  Niemand wird abgeschnitten, es wird nur nichts ungefragt geliefert. Ohne
  das wäre ein voller Kanal mit einer Freigabe sofort die Rechnung
  „× 100 Zuschauer“.

## 4. Aufnahme, Kodierung, Anzeige je Plattform

**Alles in diesem Abschnitt zu APIs, Crates und Lizenzen ist aus dem
Gedächtnis und ungeprüft.** Vor jedem Bau steht ein Wegwerf-Versuch
(`spikes/`, wie `spikes/track-fanout` und `spikes/apm-build`), der zeigt, ob
es so geht.

### Die Projektregel und wo sie sich biegt

`CLAUDE.md`: „all audio and networking live in Rust, never in the webview“.
Der Dach-Entwurf verlangt für Teil 8 ausdrücklich „Aufnahme und Kodierung je
Plattform im Rust-Teil, nicht im Webview“.

Es gibt drei Tätigkeiten, und sie sind getrennt zu entscheiden:

| Tätigkeit | Im Rust-Teil | Im Webview | Vorschlag |
| --- | --- | --- | --- |
| Netz, Schlüssel, Versiegeln | wie beim Funk | kommt nicht in Frage: Der Webview erreicht den Server gar nicht (CSP, gepinntes Zertifikat; siehe Text-Entwurf) | Rust |
| Aufnahme und Kodierung | Plattform-APIs, eigener Code je System | `getDisplayMedia` + WebCodecs-Encoder: Aufnahme, Auswahlfenster und Hardware-Encoder kämen fertig aus dem Webview | Rust |
| Dekodieren und Anzeigen | eigener Decoder und eine eigene Zeichenfläche, oder rohe Bilder zum Webview (1080p30 roh sind rund 250 MB/s, das trägt die Brücke nicht) | WebCodecs-Decoder im Webview, Rust reicht versiegelt empfangene und geöffnete, aber noch kodierte Bilder als Bytes hinüber | **Webview** |

- **Aufnahme und Kodierung im Webview** wäre auf Windows die Abkürzung:
  WebView2 ist Chromium und bringt Bildschirmauswahl, Aufnahme und
  Hardware-H.264 mit (aus dem Gedächtnis). Sie bricht die Regel des
  Dach-Entwurfs wörtlich, und sie hat sachliche Schwächen: drei verschiedene
  Webviews (WebView2, WKWebView, WebKitGTK) mit drei Verhalten; kein Einfluss
  auf den Rahmen, den Mauszeiger, das Ausblenden eigener Fenster; Ton eines
  einzelnen Programms geht darüber nicht; ob 4K mit 60 Bildern trägt, ist
  offen. Ich empfehle sie nicht, nenne sie aber, weil sie den Windows-Anteil
  des ersten Schritts ungefähr halbieren würde. Wenn du sie willst, ist das
  eine bewusste Ausnahme von deiner eigenen Vorgabe.
- **Dekodieren im Webview** biegt die Regel aus `CLAUDE.md` dem Wortlaut nach
  für Bild (sie spricht von Audio und Netz). Der Grund der Regel war Audio:
  OBS-Aufnahme, Gerätewahl, Mikrofonpegel. Für Bild spricht alles für den
  Webview: Der Decoder ist da, hardwarebeschleunigt, und er läuft in der
  abgeschotteten Umgebung des Webviews. Ein C-Decoder im eigenen Prozess, der
  Bytes fremder Mitglieder frisst, wäre das größere Risiko. Der Weg „Rust
  reicht Bytes, der Webview zeigt sie“ ist seit Teil 4b der Weg für Bilder.
  Das alte Konzept `docs/NATIVE-VIDEO-CONCEPT.md` hatte ihn schon so
  vorgesehen.

### Windows

- **Aufnahme:** Windows.Graphics.Capture. Nimmt einen Monitor oder ein
  einzelnes Fenster auf, auch ein verdecktes, als Textur auf der Grafikkarte,
  ohne sich in das Programm einzuklinken. Windows zeichnet einen gelben
  Rahmen um das Aufgenommene; unter Windows 11 lässt er sich abschalten,
  unter Windows 10 nicht. Die ältere DXGI Desktop Duplication kann nur ganze
  Monitore, keine Fenster. Spiele im exklusiven Vollbild sind der bekannte
  Problemfall beider Wege; das klärt nur ein Versuch.
- **Kodierung:** Media Foundation, der H.264-Hardware-Encoder des Systems
  (darunter liegen NVENC, Quick Sync, AMF). Kein eigener Encoder im Paket.
- **Crates:** `windows` ist schon da (0.59, für WASAPI-Ducking); es
  bräuchte weitere Feature-Gruppen (Graphics.Capture, Direct3D 11, Media
  Foundation). Ein fertiges Crate für die Aufnahme gibt es meines Wissens
  (`windows-capture`); ob es taugt, weiß ich nicht.
- **Erschwernis im Projekt:** Lokal lässt sich unter Windows nicht bauen
  (`CLAUDE.md`), Windows-Builds kommen nur aus der CI. Aufnahme-Code ohne
  kurze Schleife „ändern, bauen, ansehen“ zu entwickeln ist zäh. Das ist für
  diesen Teil ein echtes Hindernis und sollte vorher gelöst werden (eine
  Windows-Maschine, auf der `cargo` läuft).

### macOS

- **Aufnahme:** ScreenCaptureKit (ab macOS 12.3; die systemeigene Auswahl ab
  14). Kann Fenster, Programme und Monitore, kann einzelne Fenster
  ausschließen und liefert auf Wunsch den Ton eines Programms mit.
- **Die Erlaubnis „Bildschirmaufnahme“ und die fehlende Signatur:** macOS
  bindet diese Erlaubnis an die Signatur der App. Die App ist unsigniert und
  nicht notarisiert (`CLAUDE.md`, Workflow `build-companion-macos.yml`).
  Folge (aus dem Gedächtnis, im Versuch zu prüfen): Die Erlaubnis lässt sich
  erteilen, gilt aber nur für genau diesen Build. Nach jedem Update fragt
  macOS neu oder verweigert stumm, bis der alte Eintrag in den
  Systemeinstellungen entfernt ist. Neuere macOS-Versionen fragen bei Apps,
  die nicht die systemeigene Auswahl benutzen, zusätzlich regelmäßig nach.
  Freigeben vom Mac ist ohne Apple-Entwicklerkonto also machbar, aber
  holprig. Zusehen am Mac braucht keine Erlaubnis.
- **Kodierung:** VideoToolbox (H.264 und HEVC in Hardware).
- **Crates:** Bindungen für ScreenCaptureKit gibt es meines Wissens
  (`screencapturekit`, die `objc2`-Familie). Ungeprüft.

### Linux (auch Flatpak und Steam Deck)

- **Aufnahme:** das ScreenCast-Portal (xdg-desktop-portal) mit PipeWire.
  Unter Wayland ist das der einzige Weg, in Flatpak ebenfalls. Die Auswahl
  zeigt der Desktop selbst; die App kann die Fenster nicht selbst aufzählen
  und bekommt nur, was der Nutzer dort anklickt. Unter X11 gibt es das
  Portal meist auch.
- **Crates:** `ashpd` für das Portal, `pipewire` für den Strom (ungeprüft).
  `libpipewire` wird damit eine Abhängigkeit zur Bauzeit: `e2e/Dockerfile`,
  `e2e/Dockerfile.test`, die Linux-Workflows, das Flatpak-Manifest und der
  AppImage müssen sie kennen.
- **Kodierung: Hier ist Linux das schwierigste System.** Es gibt keine
  einheitliche Encoder-Schnittstelle des Systems. Hardware heißt VA-API
  (Intel, AMD) oder die Bibliothek von NVIDIA, erreichbar entweder über
  eigene Bindungen oder über FFmpeg/GStreamer, und das wäre eine sehr große
  Abhängigkeit mit eigenen Lizenzfragen. Software heißt ein Encoder im Paket
  (siehe Codecs). Software-H.264 schafft auf einem üblichen Rechner 1080p
  mit 30 Bildern, 4K nicht (Schätzung).
- **Anzeige:** Ob WebKitGTK den WebCodecs-Decoder zuverlässig mitbringt, weiß
  ich nicht; er hängt dort an GStreamer und dessen Plugins auf dem System.
  Wenn nicht, braucht Linux einen eigenen Decoder und eine eigene
  Zeichenfläche. **Das ist vor jeder Zusage für Linux zu prüfen.**
- **Steam Deck:** Im Desktop-Modus verhält es sich wie ein KDE-Desktop. Im
  Spielmodus (gamescope) erwarte ich kein Auswahlfenster des Portals; dort
  wäre es höchstens Zusehen. Ungeprüft.

### Android

Aufnahme ginge über MediaProjection und MediaCodec, braucht einen
Vordergrunddienst und Kotlin-Code im Tauri-Plugin. Der Server-Modus läuft auf
Android nicht (siehe Nicht-Ziele), der Funk laut
`deploy/singularity/README.md` nur auf dem Desktop. Vorschlag: Android
bleibt ganz draußen, bis der Server-Modus dort überhaupt existiert.

### Codecs und Lizenzen

Das Projekt steht unter PolyForm Noncommercial. Das regelt, was andere mit
dem Code dürfen; es schützt nicht vor Patentforderungen an den, der einen
Codec ausliefert. **Ich bin keine Rechtsauskunft, und nichts hiervon konnte
ich nachschlagen.** Die Frage ist echt und gehört vor den Bau geklärt.

| Codec | Hardware-Encoder | Decoder | Patente (aus dem Gedächtnis) | Urteil |
| --- | --- | --- | --- | --- |
| H.264 | praktisch überall, über das System (Windows, macOS) | überall, auch in jedem Webview | Patentpool; wer nur den Encoder und Decoder des Betriebssystems oder der Hardware aufruft, liefert selbst keinen Codec aus | **erster und zunächst einziger Codec** |
| HEVC | verbreitet | uneinheitlich; unter Windows teils nur mit kostenpflichtiger Erweiterung | mehrere Pools, unübersichtlich | nicht verwenden |
| VP9 | selten (Intel) | verbreitet | gilt als frei | Software-Encoder ist `libvpx`, ein C-Build; an genau dieser Art Build ist das Projekt unter Windows schon gescheitert (`docs/NATIVE-VIDEO-CONCEPT.md` §4) |
| AV1 | nur neue Grafikkarten (etwa ab 2022/23) | Software schnell (`dav1d`), in Chromium enthalten | als frei angelegt, es gibt dennoch Pool-Forderungen | **später für 1440p und 2160p**, wo es am meisten spart; bei Text besonders stark |

Folgerung für den Vorschlag:

- **H.264, und nur über Encoder und Decoder, die das System, die Hardware
  oder der Webview mitbringen.** Das Projekt liefert dann keinen H.264-Code
  aus. Das ist der Weg mit der kleinsten Patentfläche, die ich sehe; ob er
  für dich reicht, musst du klären.
- **Kein Encoder im Paket im ersten Schritt.** Der bekannte Ausweg für
  Software-H.264 ist OpenH264 von Cisco: Cisco trägt die Lizenz, aber meines
  Wissens nur, wenn das fertige Binärpaket von Cisco beim Nutzer
  heruntergeladen wird, nicht, wenn man es selbst mitliefert. Das wäre der
  Weg für Linux und passt schlecht zu einem Projekt, dessen Nutzer wenig
  Netz und strikte Regeln zu Abrufen haben.
- **Crates:** `openh264` (Bindung an Ciscos Bibliothek), `rav1e` (AV1 in
  Rust, für Echtzeit ab 1080p zu langsam), `dav1d`-Bindungen (AV1-Decoder).
  Alle ungeprüft: Stand, Pflege, Lizenz, ob sie unter MSVC bauen.

## 5. Fenster, Bildschirm und der Ton dazu

### Fenster oder Bildschirm

- **Ein Fenster (ein Programm) freigeben ist die Vorgabe.** Es zeigt nur
  dieses Fenster, keine Benachrichtigungen anderer Programme, keinen zweiten
  Monitor, keinen Passwortmanager.
- **Ganzer Bildschirm** ist die zweite Wahl, mit eigener Rückfrage
  („Alles auf diesem Bildschirm wird gezeigt, auch Benachrichtigungen“). Für
  Spiele im Vollbild ist es oft der Weg, der sicher funktioniert.
- **Auswahl:** Unter Windows und macOS zeigt die App eine eigene Liste mit
  Vorschaubildern (im Rust-Teil erzeugt, als Bilder an den Webview, wie
  Dateibilder in Teil 4b). Unter Linux zeigt der Desktop seine eigene
  Auswahl; die App hat dort keine Liste.
- **Vor dem Senden steht eine Vorschau** des gewählten Fensters und erst dann
  der Knopf „Freigeben“. Das ist der wirksamste Schutz vor dem falschen
  Fenster.
- **subraum selbst wird nicht mitgezeigt.** Windows und macOS können Fenster
  von jeder Aufnahme ausnehmen (unter Windows über eine Fenstereigenschaft,
  ab Windows 10 Version 2004; aus dem Gedächtnis). Vorschlag: Die eigenen
  Fenster sind ausgenommen, damit bei „ganzer Bildschirm“ nicht Textkanäle,
  Flüsterlisten und Mitgliederliste mit übertragen werden.
- Wird das freigegebene Fenster geschlossen, endet die Freigabe. Wird es
  minimiert, steht das Bild (je nach System); die Leiste sagt das.

### Ton zur Freigabe: eine Entscheidung

Was technisch geht (aus dem Gedächtnis): Windows kann den Ton eines einzelnen
Programms abgreifen (ab Windows 10 Version 2004) oder den Ton des ganzen
Systems; macOS liefert Programmton über ScreenCaptureKit (ab macOS 13); unter
Linux geht es nur direkt über PipeWire, nicht über das Portal, und in
Flatpak braucht es dafür eine zusätzliche Freigabe.

Die Regel für den Funk heißt: nur Push-to-talk, kein offenes Mikro, „wer
schweigt, sendet nichts“. Ist der Ton einer Freigabe ein offenes Mikro unter
anderem Namen?

- **Dafür spricht:** Er sendet ununterbrochen, ohne Taste. Systemton enthält
  alles, was der Rechner abspielt: ein Gespräch in einem anderen Programm,
  Benachrichtigungen, ein Video im Browser. Und wenn subraum sich nicht
  selbst ausnimmt, hören die Zuschauer den Funk als Echo zurück.
- **Dagegen spricht:** Es ist kein Mikrofon; im Raum Gesprochenes kommt nicht
  hinein. Der Ton geht nur an Leute, die „Ansehen“ gewählt haben, und die
  Freigabe selbst ist ein bewusster, dauerhaft angezeigter Zustand. Die
  Lastbegründung der PTT-Regel („wer schweigt, sendet nichts“) trifft kaum:
  rund 100 kbit/s Ton neben mehreren Mbit/s Bild.

Drei Möglichkeiten:

1. **Kein Ton.** Die Freigabe ist stumm; wer erklären will, spricht mit PTT.
   Die PTT-Regel bleibt unberührt.
2. **Nur der Ton des freigegebenen Programms**, als eigener Schalter, der bei
   jeder Freigabe neu aus ist. Eigener Strom neben dem Bild, nur an
   Zuschauer, mit eigenem Lautstärkeregler, in der Anzeige eigens markiert.
   Er zählt nicht als Sprache: PTT, Flüstern und Sprecher-Anzeige bleiben,
   wie sie sind.
3. **Systemton.** Alles, was der Rechner abspielt.

**Vorschlag:** im ersten Schritt 1, später 2, nie 3. Programmton ist das, was
Leute bei einer Spielfreigabe erwarten, und er lässt sich eng fassen.
Systemton ist genau das offene Mikro, das die Regel verhindern soll.

Offen dabei: Ob die vorhandene Audiostrecke (`companion_core::AudioRig`,
angebunden in `apps/companion/src-tauri/src/funk.rs`) Stereo und einen
zweiten, nicht als Sprecher geführten Eingang tragen kann, habe ich nicht
geprüft. Das gehört in den Entwurf des Ton-Schritts.

## 6. Privatsphäre und Vertrauen

- **Sichtbar für alle, die den Kanal sehen:** Am Freigebenden steht im
  Kanalbaum ein Schild (Arbeitsname `BILD`), so wie dort heute „spricht“ und
  „Mikro aus“ stehen. Es folgt der Sichtbarkeit aus
  `2026-12-25-singularity-sichtbarkeit-design.md`: Wer den Kanal nicht sieht,
  erfährt auch nichts von der Freigabe, und Befehle darauf antworten
  `not-found`.
- **Sichtbar für den Freigebenden, dauerhaft:** eine eigene Zeile in der
  Leiste „Im Funk“: was freigegeben ist, in welcher Stufe, wie viele zusehen,
  und „Beenden“. Dazu ein Zustand in der lokalen Steuer-API
  (`apps/companion/src-tauri/src/control.rs`), damit ein Stream Deck die
  Freigabe anzeigen und beenden kann, und ein Zeichen im Overlay.
- **Nie von selbst:** Eine Freigabe beginnt nur durch einen Klick in dieser
  Sitzung. Nach Verbindungsabbruch betritt die App den Funkkanal heute von
  selbst wieder; die Freigabe läuft danach **nicht** wieder an. Kanalwechsel,
  Verschoben-Werden und Verlust der Sichtbarkeit beenden sie.
- **Wer freigeben darf:** ein neues Recht, `SHARE_SCREEN = 1 << 20` (die
  Rechte in `crates/singularity-protocol/src/lib.rs` enden heute bei Bit 19,
  `ALL` wächst auf 21 Bit; die Sichtbarkeit aus B1 belegt kein neues Bit).
  Vorschlag: Die Rolle „Member“ hat es ab Werk **nicht**; der Besitzer gibt
  es den Rollen, die freigeben sollen. Grund: Jede Freigabe kostet die
  Leitung des Betreibers.
- **Wer zusehen darf:** jeder, der im selben Funkkanal steht. Wer draußen
  ist, sieht das Schild, aber kein Bild. Ein eigenes Recht zum Zusehen schlage
  ich nicht vor.
- **Wer zusieht:** Der Freigebende sieht die Liste der Zuschauer. Sie kommt
  vom Server. Im E2E-Kanal bekommt den Schlüssel jeder im Kanal (die App
  prüft das gegen ihre eigene Sicht auf den Kanal, wie beim Funk); welche
  davon wirklich zusehen, kann der Freigebende nicht beweisen, nur glauben.
  Mehr als die Leute im Kanal können es nicht sein, außer im bekannten Fall
  des Geistmitglieds, vor dem die App wie beim Funk warnt.
- **Keine Aufnahme durch den Server.** Der Server hält für Nachforderungen
  höchstens eine halbe Sekunde versiegelter Pakete im Arbeitsspeicher
  (Abschnitt 7), nichts auf der Platte, nichts in der Datenbank. Im
  Standard-Modus **könnte** ein Betreiber mit verändertem Server mitsehen und
  mitschneiden, genau wie er mithören könnte; das steht dann in der
  Betreiber-Doku und am Kanal. Im E2E-Kanal nicht.
- **Was ein Zuschauer trotzdem kann:** Bildschirmfotos und Aufnahmen mit
  jedem beliebigen Programm. **Das lässt sich nicht verhindern**, auch nicht
  mit Verschlüsselung; wer zusehen darf, kann festhalten, was er sieht. Die
  App behauptet nirgends etwas anderes.
- **Das falsche Fenster:** Vorschau vor dem Start, Fenster statt Bildschirm
  als Vorgabe, subraum selbst ausgenommen (Abschnitt 5).
- **Benachrichtigungen:** Bei Fensterfreigabe erscheinen sie nicht im Bild.
  Bei „ganzer Bildschirm“ erscheinen die Benachrichtigungen fremder Programme
  im Bild, das kann die App nicht filtern; die Rückfrage sagt es.
- **Metadaten:** Der Server sieht in beiden Modi, wer wann freigibt, in
  welcher Stufe, wer zusieht und wie groß jedes Bild ist. Aus der Größe der
  Bilder lässt sich ablesen, ob sich auf dem Schirm viel bewegt.
- **Moderation:** Wer Mitglieder stummschalten darf (`MUTE_MEMBERS`), kann
  eine fremde Freigabe beenden; das steht im Moderationsprotokoll. Ein vom
  Moderator stummgeschaltetes Mitglied sendet auch keinen Freigabe-Ton.
- **Store-Richtlinie:** Der offene Prüfpunkt des Dach-Entwurfs (Inhalte
  fremder Server, Melden und Blockieren) wird mit Live-Bild dringlicher,
  nicht kleiner.

## 7. Transport, Grenzen, Missbrauch

### Wie es neben dem Funk liegt

- **Dieselbe UDP-Sitzung.** Bild fährt in der Funksitzung mit: dieselbe
  Sitzungs-ID, dieselben Sitzungsschlüssel je Richtung, dieselbe bestätigte
  Adresse. Es gibt keine Freigabe ohne Funksitzung, und sie endet mit ihr.
  Kein neuer Port: Ein Container, ein TCP-Port, ein UDP-Port bleibt wahr.
- **Neue Paketarten** neben `KIND_FRAME` (0x10) und `KIND_BUNDLE` (0x11) in
  `crates/singularity-protocol/src/voice.rs`: ein Bildstück vom Client, ein
  Bildstück zum Client, eine Nachforderung, eine Bitte um ein Schlüsselbild.
- **Ein Bild ist viele Pakete.** Ein kodiertes Bild hat zwischen wenigen
  hundert Byte (stehender Desktop) und mehreren hundert Kilobyte
  (Schlüsselbild in 4K). Es wird in Stücke von höchstens rund 1 100 Byte
  geteilt. Jedes Stück trägt: Strom-Nummer, Fassung, Bildnummer, Stücknummer
  und Stückzahl, Schlüsselbild-Marke, Zeitstempel, Epoche, Zähler. Diese
  Angaben liest der Server (er braucht sie zum Weiterleiten und Verwerfen);
  sie sind in die Versiegelung des Stücks eingebunden, sodass er sie nicht
  umetikettieren kann.
- **Jedes Stück wird einzeln versiegelt**, mit ChaCha20-Poly1305 wie der Ton.
  16 Byte je Stück, rund 1,5 % Aufschlag. So ist jedes Paket für sich
  prüfbar, und Nachgefordertes passt ohne Sonderweg.
- **Ein eigener Schlüssel je Strom.** Der Bildschlüssel ist nie der
  Sprachschlüssel: eigene Ableitung mit eigenem Etikett, eigene Zusatzdaten.
  Damit bleibt die Regel „ein Sende-Schlüssel nie zweimal mit demselben
  Zähler“ auch dann wahr, wenn Ton und Bild gleichzeitig laufen. Der
  Zähler ist wie heute 32 Bit; bei 2 700 Paketen pro Sekunde reicht er
  18 Tage, und `seal` verweigert den Überlauf schon heute
  (`apps/singularity-client/src/voice/keys.rs`). Standard-Modus: abgeleitet
  aus dem Geheimnis des Kanals, der Betreiber kann mitsehen. E2E: vom
  Freigebenden erzeugt und über die Paar-Schlüssel der Funksitzung verteilt;
  Kommen und Gehen im Kanal wechseln ihn nach denselben Regeln wie den
  Sprachschlüssel.
- **Kein Bündeln, aber Takt.** Der 10-ms-Takt bündelt kleine Sprachframes
  (`TICK` in `voice_udp.rs`); Bildstücke sind schon so groß wie ein
  Datagramm. Sie werden weitergeleitet, aber **verteilt über die Zeit und
  nach dem Ton**: Ein Schlüsselbild in 4K sind 300 Pakete, an 20 Zuschauer
  6 000 auf einen Schlag. Der Sendepuffer des Sockets fasst 4 MiB
  (`SOCKET_BUFFER_BYTES`), und was das System nicht annimmt, wird verworfen
  (`server/singularity/src/voice_send.rs`), heute ohne Unterschied zwischen
  Ton und Bild. Ohne Vorrang für den Ton würde ein Schlüsselbild
  Sprachpakete kosten. Das ist die wichtigste technische Bedingung dieses
  Teils.
- **Client-Kern:** ein neues Modul neben `apps/singularity-client/src/voice/`,
  nach demselben Muster wie dort (`core` ohne IO, `driver` für das Netz):
  Zerlegen, Zusammensetzen, Schlüssel, Nachfordern. Seine Schnittstelle sind
  **kodierte Bilder**, so wie die des Funks Opus-Frames sind. Es kennt keine
  Aufnahme und keinen Encoder. Damit lässt es sich wie der Funk kopflos
  testen, und `sg-load` kann Freigaben mit erfundenen Bildern simulieren.

### Warum Paketverlust beim Bild härter ist als beim Ton

Ein Sprachframe ist ein Paket, steht für sich, und fehlt er, überbrückt Opus
20 ms. Ein Bild ist 5 bis 300 Pakete: Fehlt eines, ist das Bild unbrauchbar.
Und weil jedes Bild nur die Änderung zum vorigen beschreibt, sind alle
folgenden Bilder ebenfalls unbrauchbar, bis wieder ein Schlüsselbild kommt
(ein vollständiges Bild, fünf- bis zehnmal so groß wie ein normales). 1 %
Verlust ist im Funk unhörbar; beim Bild trifft er bei 100 Paketen je Bild
zwei von drei Bildern.

Die Mittel:

| Mittel | Wirkung | Preis |
| --- | --- | --- |
| Regelmäßiges Schlüsselbild (alle 2 bis 3 s) | nach einem Fehler steht das Bild höchstens so lange | 10 bis 30 % mehr Bitrate (Schätzung) |
| Schlüsselbild auf Bitte | schnelle Erholung, neue Zuschauer sehen sofort etwas | **Missbrauchsweg:** 20 Zuschauer, die ständig bitten, vervielfachen die Last. Der Server lässt je Strom höchstens eine Bitte pro Sekunde durch, egal wie viele fragen |
| Nachfordern (der Zuschauer meldet fehlende Stücke, der Server schickt sie aus einem kurzen Puffer nach) | behebt einzelne Verluste ohne Schlüsselbild; geht auch im E2E-Kanal, weil der Server nur versiegelte Stücke aufbewahrt | Puffer im Server: 0,5 s je Strom, bei 25 Mbit/s rund 1,6 MB. Begrenzung nötig: je Zuschauer höchstens ein Fünftel der Stromrate an Nachsendungen, und nur an die bestätigte Adresse |
| Vorwärtsfehlerkorrektur (FEC) | repariert ohne Rückfrage | 10 bis 20 % Dauerlast, eigener Mechanismus; erst bauen, wenn eine Messung es verlangt |

**Vorschlag:** erster Schritt regelmäßiges Schlüsselbild plus Bitte
(begrenzt); zweiter Schritt Nachfordern; FEC nur nach Messung.

**Keine Staukontrolle im ersten Schritt, und das ist ein Risiko.** Der Funk
hat keine und braucht keine (wenige kbit/s). Mehrere Mbit/s über UDP mit
fester Rate können einen Heimanschluss verstopfen, und dann leidet auch der
Funk dieses Teilnehmers. Mindestmaß im ersten Schritt: Die Bitrate ist je
Stufe hart gedeckelt; der Server meldet dem Freigebenden, wie viel bei ihm
ankommt, und dessen App senkt die Rate bei Verlust; ein Zuschauer mit
dauerndem Verlust bekommt den Hinweis und kann abschalten (später: wechselt
auf die kleine Fassung).

### Rückfall, wenn UDP gesperrt ist

Der Funk fällt auf Binär-Frames über den WebSocket zurück. Für Bild ist das
heikel: Der WebSocket ist ein einziger TCP-Strom, über den auch Steuerung und
Schlüsselnachrichten laufen, und die Warteschlange je Hörer fasst 256 Stücke
und wirft die ältesten weg (`WS_QUEUE_BODIES`). Bei Bild wäre das ständig
kaputtes Bild und verzögerte Steuerung.

**Vorschlag:** im ersten Schritt **Bild nur über UDP**. Wer im Rückfall ist,
sieht das Schild und den Satz „Bildschirmfreigabe braucht UDP“. Ob später die
kleinen Stufen über den Rückfall gehen, entscheidet eine Messung. Folge, die
in die Betreiber-Doku gehört: Ein Server, dessen Hostname hinter einem
CDN-Proxy liegt, hat nie UDP (`deploy/singularity/README.md`) und damit keine
Freigabe.

### Grenzen am Server

Im Geist der Funk-Regeln: Jede Prüfung verwirft still, nichts wächst mit der
Eingabe, nichts geht an unbestätigte Adressen.

- **Eigene Ratenbegrenzung je Strom.** Die heutige (60 Frames pro Sekunde je
  Sender, `RATE_PER_SEC`; höchstens 400 Byte Opus, `MAX_OPUS_BYTES`) passt
  nicht. Bild bekommt eine eigene: Byte pro Sekunde nach der angemeldeten
  Stufe (Rechenwert plus Spielraum für Schlüsselbilder), eine Höchstzahl
  Stücke je Bild, eine Höchstzahl Bilder pro Sekunde. Was darüber liegt, wird
  verworfen.
- **Anmelden vor dem Senden.** Eine Freigabe wird über den WebSocket
  angemeldet (Stufe, Profil, Fassungen). Der Server prüft Recht, Kanal,
  Obergrenzen und Budget und antwortet mit Ja oder einer Ablehnung mit Grund.
  Stücke eines nicht angemeldeten Stroms werden verworfen.
- **Budget für die Leitung.** Der Server rechnet angemeldete Bitrate ×
  Zuschauer über alle Freigaben. Wäre das Budget mit einem weiteren
  Zuschauer überschritten, wird „Ansehen“ abgelehnt („Die Leitung des Servers
  ist ausgelastet“), statt allen das Bild zu verschlechtern.
- **Wie viele gleichzeitig:** Das Drahtformat trägt eine Strom-Nummer, also
  geht mehr als eine Freigabe je Kanal. Vorschlag: erster Schritt **eine je
  Kanal** (wer zuerst kommt; ein Zweiter bekommt „In diesem Kanal gibt schon
  jemand frei“), später einstellbar bis vier. Ein Zuschauer sieht im ersten
  Schritt eine Freigabe zur Zeit.
- **Höchste Stufe je Rolle:** Rollen sind heute ein Bitfeld, eine Stufe je
  Rolle passt da nicht hinein. Vorschlag: zunächst nur die Obergrenze des
  Servers. Wenn es gebraucht wird, ein zweites Recht „hohe Stufen“ (über
  1080p), kein Zahlenwert je Rolle.

Einstellungen für den Betreiber (Namen sind Vorschlag; ein ungültiger Wert
ist wie bei `VOICE_CHANNEL_MAX` ein Startfehler):

| Variable | Vorgabe | Bedeutung |
| --- | --- | --- |
| `SCREEN_MAX_STEP` | `1080` | höchste Stufe: `off`, `480`, `720`, `1080`, `1440`, `2160`. `off` schaltet die Freigabe ab |
| `SCREEN_MAX_FPS` | `30` | `15`, `30` oder `60` |
| `SCREEN_OUT_MBIT` | `50` | Budget für ausgehendes Bild über den ganzen Server |
| `SCREEN_PER_CHANNEL` | `1` | gleichzeitige Freigaben je Kanal, 1 bis 4 |
| `SCREEN_TOTAL` | `4` | gleichzeitige Freigaben auf dem Server |

Dazu Zähler in der Zeile von `VOICE_STATS_SECS` (Bildpakete, Byte,
verworfen, nachgesendet), ohne Inhalte und ohne Namen.

## 8. Was es kostet, das zu bauen

**Im Ganzen (Schätzung):** größer als Teil 2 (Funk) und Teil 3 (Flüstern)
zusammen, und mit mehr Unsicherheit als jeder bisherige Teil. Der Grund ist
nicht der Server; der ist der überschaubare Anteil und folgt dem Muster des
Funks. Der Grund ist Plattform-Code für drei Betriebssysteme, den es im
Projekt in dieser Art noch nicht gibt, der sich nicht im Docker-Test und
nicht kopflos prüfen lässt (Aufnahme braucht einen echten Bildschirm und eine
Grafikkarte) und der unter Windows heute nicht einmal lokal baut. Bisher
konnte fast alles über Unit-Tests, `sg-load` und die `e2e/`-Skripte
abgesichert werden. Hier bleibt viel Prüfung von Hand.

Vorschlag in Schritten, der kleinste brauchbare zuerst. Jeder Schritt bekommt
einen eigenen Plan; die späteren werden erst entworfen, wenn die Messung des
vorigen da ist.

### Schritt 0: Versuche (Wegwerf-Code in `spikes/`, nichts in der App)

1. Windows: ein Fenster aufnehmen und mit dem Hardware-Encoder des Systems
   als H.264 kodieren. Dabei die Bitraten der Tabelle aus Abschnitt 1 an
   echtem Material messen (Desktop, ein Spiel), je Stufe.
2. Anzeige: kodierte Bilder aus Rust an den Webview, dort dekodieren und
   zeichnen, in WebView2, WKWebView und WebKitGTK. Verzögerung und CPU
   messen, 1080p und 2160p.
3. macOS: ScreenCaptureKit aus der unsignierten App; was passiert mit der
   Erlaubnis nach einem Update.

Größe: klein, je Versuch wenige Tage. **Ergebnis ist ein Ja oder Nein**: Ohne
1 und 2 gibt es keinen Schritt 2. Vorher zu lösen: eine Windows-Maschine, auf
der gebaut werden kann.

### Schritt 1: Transport ohne Bild

Alles, was Server und Kern betrifft, mit erfundenen Bildern.

- Protokoll: neue Version (die nächste freie nach der Sichtbarkeit, die 12
  belegt); Anmelden, Beenden, Ansehen, Zuschauerliste, Schild im Zustand des
  Kanals; die Paketarten und reinen Regeln in `voice.rs` oder einem
  Schwestermodul; Recht `SHARE_SCREEN`.
- Schema: nur die Migration für das neue Recht (Besitzer bekommt das Bit).
  Freigaben leben wie die Kanalbelegung nur im Speicher.
- Server: Weiterleitung mit Takt und Vorrang für den Ton, Grenzen, Budget,
  Einstellungen, Zähler, Moderation „Freigabe beenden“.
- Client-Kern: das neue Modul, kopflos; `sg-smoke` und `sg-load` können
  freigeben und zusehen.
- App, Oberfläche, Plattformen: nichts.
- Größe: mittel bis groß, etwa der Server- und Kernanteil von Teil 2.
- **Zu messen, bevor Schritt 2 entworfen wird:** auf dem Testserver eine
  Freigabe mit 25 Mbit/s an 20 Zuschauer, gleichzeitig ein voller Funkkanal.
  Bleibt der Funk bei 100 % Zustellung? CPU, Pakete, verworfene Pakete. Dazu
  ein Lauf über das echte Internet mit Verlust.

### Schritt 2: die erste benutzbare Freigabe

Ein Freigebender je Kanal, ein Strom, H.264, Stufen 720p und 1080p mit
30 Bildern, kein Ton, nur UDP. Freigeben unter Windows, zusehen unter Windows
und macOS (Linux, wenn Versuch 2 es hergibt).

- Protokoll, Schema, Server: nichts oder Kleinigkeiten aus der Messung.
- Shell (`apps/companion/src-tauri`): Aufnahme und Kodierung hinter
  `#[cfg(windows)]`, Fensterliste mit Vorschaubildern, eigene Fenster von der
  Aufnahme ausnehmen, neue `sg_*`-Befehle mit Prüfung an der IPC-Grenze, die
  Brücke für kodierte Bilder zum Webview. Auf den anderen Systemen antwortet
  „Freigeben“ mit „nicht verfügbar“, Zusehen geht.
- Oberfläche (`apps/companion/src/singularity/`, Logik in
  `src/lib/singularity.ts`): Schild, Auswahl mit Vorschau, Zeile in der
  Leiste, Bildfläche mit „Ansehen“ und Vollbild, Hinweise. Steuer-API und
  Overlay.
- Doku: README, `deploy/singularity/README.md` (Kosten, Einstellungen, was
  der Betreiber sehen kann), CHANGELOG, Datenschutzhinweise.
- Größe: groß. Hier liegt das Risiko des ganzen Teils.
- **Zu messen:** Verzögerung von Bildschirm zu Bildschirm, CPU und GPU beim
  Freigebenden während ein Spiel läuft (kostet die Freigabe Bilder im
  Spiel?), Verhalten bei 1 bis 3 % Verlust, Spiele im Vollbild.

### Schritt 3: Qualität und Verlust

Nachfordern aus dem Puffer des Servers, Anpassen der Bitrate, 60 Bilder,
Stufen 480p, 1440p und 2160p, zwei Fassungen mit Wahl durch den Zuschauer.
Berührt Protokoll, Server, Kern, Shell, Oberfläche. Größe: mittel bis groß.
Erst danach lässt sich ehrlich sagen, ob 4K über fremde Leitungen brauchbar
ist.

### Schritt 4: weitere Plattformen zum Freigeben

macOS (ScreenCaptureKit, VideoToolbox) und Linux (Portal, PipeWire, Encoder,
Flatpak-Manifest, Bau-Images, CI). Zwei getrennte Lieferungen, jede mittel
bis groß; Linux ist wegen des Encoders die unsicherere.

### Schritt 5: Ton des freigegebenen Programms

Nur wenn Frage 7 so entschieden ist. Eigener Strom, Abgreifen je Plattform,
Anbindung an die Audiostrecke. Größe: mittel.

### Schritt 6: Rest nach Bedarf

Mehrere Freigaben je Kanal, AV1 für die hohen Stufen, kleine Stufen über den
Rückfall. Jeweils eigene Entscheidung.

**Wo ein vernünftiger Halt ist:** nach Schritt 2. Dann gibt es Freigabe bis
1080p von Windows aus für einen Kanal, und alle weiteren Schritte lassen sich
an echter Benutzung entscheiden. 4K ist erst nach Schritt 3 erreicht.

## Was von den alten Konzepten bleibt

`docs/NATIVE-VIDEO-CONCEPT.md` und `docs/VIDEO-FILESHARING-CONCEPT.md`
stammen vom 2026-06-08, aus der Mesh-Zeit, ohne Code dahinter.

**Gilt weiter:**

- Die Feststellung, dass es im Rust-Teil keine Aufnahme, keinen Encoder,
  keinen Decoder und keinen Weg für Bild zum Webview gibt. Das ist heute
  noch so.
- Kodierte Bilder aus Rust über einen Tauri-Kanal an den Webview, dort mit
  WebCodecs dekodieren und zeichnen, auf ein Schlüsselbild warten
  (NATIVE-VIDEO §6). Genau so in Abschnitt 4.
- Die Aufnahme gehört dem Rust-Prozess; die eigene Vorschau kommt aus Rust
  (§7).
- Einmal kodieren, an alle verteilen (§1, §4).
- Erst Versuche mit Ja/Nein, dann Einbau (§13), und die Erfahrung, dass
  C-Builds von Codecs unter Windows eine Wand sind (§4).
- Regelmäßige Schlüsselbilder für Spätkommer (§4).
- Kein vorgetäuschtes Bild, Zustand aus beim Start, nichts wird als „an“
  gespeichert.

**Gilt nicht mehr:**

- WebRTC als Transport: eine PeerConnection je Teilnehmer, Video-Spur,
  Aushandlung, RTP-Verpackung durch `webrtc`. Der Server-Modus hat ein
  eigenes UDP-Protokoll und kein WebRTC.
- Die Kamera (`nokhwa`) samt Hintergrundeffekten: Kamera-Video ist im
  Dach-Entwurf ausgeschlossen. Bildschirmaufnahme ist eine andere Technik.
- Der Browser-Teilnehmer als Ort für Video (`apps/web-participant` ist nur
  ein Konzept).
- Die Bandbreitenrechnung des Mesh (jeder empfängt N−1 Ströme) und die
  Folgerung „480p als Vorgabe“; ebenso die Sorge um TURN-Kosten.
- `Video { active }` im Mesh-Protokoll und `video.rs` in `companion-core`.
- OpenH264 als gesetzter Encoder: Hier wird zuerst der Encoder des Systems
  vorgeschlagen (Abschnitt 4).
- Das Dateiteilen über den DataChannel: Im Server-Modus ist es durch
  Teil 4b erledigt, auf anderem Weg.
- „Init bleibt Signaling-only, keine Medien über einen Server“: stimmt für
  das Mesh weiter, für diesen Teil gerade nicht.

## Bekannte Grenzen

- Im Standard-Modus kann der Betreiber mitsehen; im E2E-Kanal kann er den
  Modus sichtbar ausschalten und ein Geistmitglied setzen, wie beim Funk.
- Zuschauer können festhalten, was sie sehen.
- Wer hinter gesperrtem UDP sitzt, hat zunächst keine Freigabe.
- Die Zuschauerliste ist eine Angabe des Servers.
- Ohne Staukontrolle kann eine Freigabe die eigene Leitung des Freigebenden
  überfordern.
- macOS ohne Signatur: Erlaubnis nach jedem Update neu.
- Geschützte Inhalte (manche Videoplayer) erscheinen schwarz; das bestimmt
  das System, nicht die App.

## Entscheidungen für dich

Nur Fragen, die den Bau wirklich ändern. Jede mit Empfehlung und einem Satz
Begründung.

1. **Architektur: Leitet der Server das Bild weiter (a), geht es direkt (b)
   oder gemischt (c)?** Empfehlung: (a). Ohne TURN ist (b) für einen Teil der
   Leute kaputt, und der Upload eines Heimanschlusses trägt nur eine Handvoll
   Zuschauer; der Preis ist, dass der Server-Modus damit einen
   Bild-Weiterleiter hat und die Leitung des Betreibers zahlt.
2. **Kleinste Stufe: „420p“, 480p oder 360p? Und die Leiter 480 / 720 / 1080
   / 1440 / 2160?** Empfehlung: 480p und diese fünf Stufen. 420p gibt es als
   übliche Stufe nicht, und 480p ist die kleinste, auf der ein Spielbild noch
   etwas zeigt.
3. **Codec und Lizenz: nur H.264 über die Encoder und Decoder von System,
   Hardware und Webview, kein Codec im eigenen Paket; AV1 später für die
   hohen Stufen; HEVC nie?** Empfehlung: ja. So liefert das Projekt selbst
   keinen patentbelasteten Code aus; ob das rechtlich reicht, musst du
   klären, ich konnte es nicht nachschlagen.
4. **Darf der Webview dekodieren und anzeigen, während Aufnahme, Kodierung,
   Netz und Schlüssel in Rust bleiben?** Empfehlung: ja. Der Decoder des
   Webviews ist vorhanden, schnell und abgeschottet; ein eigener Decoder im
   Rust-Prozess wäre mehr Code und mehr Angriffsfläche. (Die weitergehende
   Abkürzung, auch die Aufnahme über `getDisplayMedia` im Webview zu machen,
   empfehle ich nicht; sie widerspricht deiner Vorgabe im Dach-Entwurf.)
5. **Plattformen im ersten benutzbaren Schritt: Freigeben nur unter Windows,
   Zusehen unter Windows und macOS, Linux nach dem Versuch, Android gar
   nicht?** Empfehlung: ja. Windows ist die Hauptplattform und hat den
   einfachsten Encoder-Weg; Linux hat den schwierigsten, macOS das
   Signaturproblem.
6. **Reihenfolge: erst Versuche (Schritt 0) und Transport mit Messung
   (Schritt 1), und 4K erst nach Schritt 3 zusagen?** Empfehlung: ja. Ob ein
   kleiner Server 4K an mehrere Zuschauer trägt, ohne dass der Funk leidet,
   weiß vor der Messung niemand.
7. **Ton zur Freigabe: keiner, nur der des freigegebenen Programms, oder
   Systemton? Und verträgt sich Programmton mit „nur Push-to-talk“?**
   Empfehlung: im ersten Schritt keiner, später nur Programmton als eigener
   Schalter, Systemton nie. Programmton ist kein Mikrofon und geht nur an
   Zuschauer; Systemton wäre das offene Mikro, das die Regel verhindern soll.
8. **Wer darf freigeben: neues Recht `SHARE_SCREEN`, das die Rolle „Member“
   ab Werk nicht hat?** Empfehlung: ja. Jede Freigabe kostet die Leitung des
   Betreibers, also soll er sie bewusst vergeben; zusehen darf jeder im
   Kanal.
9. **Eine Freigabe je Kanal im ersten Schritt, später einstellbar bis
   vier?** Empfehlung: ja. Das Drahtformat trägt mehrere von Anfang an, aber
   jede weitere vervielfacht Leitung und Bildflächen, und das soll erst die
   Benutzung zeigen.
10. **Vorgaben für Betreiber: Freigabe ab Werk an, gedeckelt auf 1080p,
    30 Bilder und 50 Mbit/s für den ganzen Server?** Empfehlung: ja. Ein
    Update soll die Funktion bringen, aber keinem Betreiber über Nacht eine
    Leitung füllen; wer mehr will, stellt es ein, wer nichts will, setzt
    `SCREEN_MAX_STEP=off`.

Von mir gesetzt, bis du widersprichst: Zusehen nur auf Klick; Bild im ersten
Schritt nur über UDP; die Freigabe läuft nach einem Abbruch nie von selbst
wieder an; subraum nimmt die eigenen Fenster von der Aufnahme aus; der Server
wählt nie die Qualität und kodiert nie um.

## Dem Erbauer überlassen

- Genaue Byte-Aufteilung der Bildstücke und Feldbreiten.
- Ob Bildstücke im 10-ms-Takt oder in einem eigenen Takt weitergeleitet
  werden, solange der Ton Vorrang hat und die Messung aus Schritt 1 besteht.
- Größe und Bauart des Puffers für Nachsendungen.
- Namen der Nachrichten, Befehle und Einstellungen.
