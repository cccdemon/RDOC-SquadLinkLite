# SubraumSingularity Teil 8: Bildschirm- und App-Freigabe

Stand: 2026-12-25 · Status: **Entwurf, entschieden und auf die
Entscheidungen umgearbeitet. Nichts davon ist gebaut.** Eintrag B5 der
Anforderungsliste (`docs/superpowers/plans/2026-12-25-anforderungen.md`),
Teil 8 des Dach-Entwurfs (`2026-12-21-singularity-overview-design.md`). Die
Reihenfolge ist entschieden: erst Versuche und Messung (Schritt 0 und 1 in
Abschnitt 8), dann je Schritt ein Plan. Vor dem ersten Plan sind die Punkte
unter „Offene Punkte“ am Ende zu klären: Dort stößt das Entschiedene an
vorhandenen Code, an eine Regel oder an eine andere Entscheidung.

**Wie belastbar dieses Dokument ist.** Was über den heutigen Code steht, ist
gelesen und mit Datei genannt (Stand `main`, 2026-12-25, Protokoll 12). Was
über Bitraten, Plattform-APIs, Codecs, Encoder, Webviews, Crates, Patente
und Lizenzen steht, stammt aus dem Gedächtnis: Beim Schreiben wurde nichts
davon nachgeschlagen oder ausprobiert. Solche Stellen sind als „aus dem
Gedächtnis“ oder „Schätzung“ markiert, und Schritt 0 prüft sie. Die Zahlen
zur Sprachlast sind die gemessenen aus `deploy/singularity/README.md`.

## Entschieden

Alle Punkte hat Torsten am 2026-12-25 entschieden, die ersten zwei im
Wortlaut, die übrigen per Dialog oder durch Annahme eines Vorschlags („ja
das passt erstmal so“). Sie gehen jeder anderen Stelle dieses Dokuments vor.

1. **Die höchste Übertragungsqualität ist am Server einstellbar**, „so dass
   Serveradmins Bandbreite besser berechnen und sparen können“.
2. **Bildschirmfreigabe ist ein eigenes Recht** („Screensharing erlauben“).
   Es entscheidet, wer freigeben darf, und wird wie alle Rechte über Rollen
   vergeben.
3. **Grenzen in zwei Ebenen.** Der Betreiber setzt in der
   Server-Konfiguration eine harte Obergrenze (Stufe, Bildrate,
   Gesamtbudget), über die niemand in der App hinauskommt, weil er die
   Leitung bezahlt. Darunter stellen Admins mit dem Recht „Server verwalten“
   in der App ein, was auf ihrem Server gilt.
4. **Höchste Stufe je Rolle.** Neben „darf freigeben“ trägt die Rolle eine
   höchste Stufe (zum Beispiel Mitglied bis 720p, Streamer bis 1080p). Es
   gilt die höchste Stufe aus den Rollen eines Mitglieds, nie mehr als die
   Grenze des Servers.
5. **Eine Rechenhilfe im Dialog.** Neben der Einstellung steht, was sie
   kostet („1080p mit 30 Bildern: etwa 5 Mbit/s je Zuschauer“) und die Summe
   für die eingestellte Zahl gleichzeitiger Freigaben und Zuschauer. Die
   Zahlen dafür werden gemessen, nicht geschätzt.
6. **Der Server leitet das Bild weiter**, ungeöffnet wie beim Funk.
7. **Stufen:** 480 / 720 / 1080 / 1440 / 2160. 480p ist die kleinste.
8. **Nur lizenzfreie Codecs: VP9 oder AV1. Kein H.264**, auf keinem Weg,
   auch nicht über Encoder oder Decoder des Betriebssystems. Folge:
   Hardware-Encoder dafür gibt es nur auf neueren Grafikkarten; auf älteren
   Rechnern kodiert die CPU, was hohe Stufen ausschließen kann. Welche Stufe
   ein Rechner anbieten darf, prüft die App deshalb selbst.
9. **Die Oberfläche darf das empfangene Bild dekodieren und anzeigen.**
   Aufnahme, Kodierung, Netzwerk und Schlüssel bleiben in Rust.
10. **Alle drei Desktop-Systeme in der ersten brauchbaren Lieferung:**
    Windows, macOS und Linux, jeweils teilen und zuschauen.
11. **Ton:** zuerst keiner.
12. **Mehrere Teilende je Kanal von Anfang an**, vom Betreiber begrenzt.
13. **Vorgabe:** Die Freigabe ist ab Werk an, gedeckelt auf 1080p mit 30
    Bildern und 50 Mbit/s für den ganzen Server.

Nicht gefragt und nach der Empfehlung gesetzt (so im Register vermerkt):
erst messen (Versuche, dann Transport mit Testbildern), und 4K erst
zusagen, wenn die Fehlerbehandlung steht.

Von mir gesetzt, bis Torsten widerspricht: Zusehen nur auf Klick; Bild
zunächst nur über UDP; eine Freigabe läuft nach einem Abbruch nie von selbst
wieder an; subraum nimmt die eigenen Fenster von der Aufnahme aus; der
Server wählt nie die Qualität und kodiert nie um; ein Mitglied gibt zur
selben Zeit höchstens eine Quelle frei; HEVC wird wie H.264 nie verwendet;
Android bleibt draußen.

## Absicht

Wer in einem Funkkanal steht (Funk = die Sprachkanäle des Server-Modus), soll
den anderen im Kanal einen Bildschirm oder ein einzelnes Programmfenster
zeigen können, „bei bis zu 4k (in stufen, angefangen von 420p)“ (Torsten,
2026-12-23). Aus „420p“ ist mit Entscheidung 7 die Stufe 480p geworden; 420p
ist keine übliche Stufe.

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
  Server leitet den Funk weiter). Mit Entscheidung 6 ist er auch
  für Bild genau das, was man gemeinhin SFU nennt (ein Server, der Ströme
  ungeöffnet an ausgewählte Empfänger kopiert). Aufnahme gibt es weiter
  keine. Das muss in README und Betreiber-Doku so stehen, nicht versteckt.
- **Die Kosten trägt die Leitung des Betreibers.** Eine einzige Freigabe in
  1080p an einen einzigen Zuschauer ist so viel Verkehr wie rund hundert
  gleichzeitige Sprecher (Rechnung unten).
- **Das Projekt liefert einen Video-Codec im eigenen Paket aus.** Mit „nur
  VP9 oder AV1“ (Entscheidung 8) geht es nicht anders, weil die meisten
  Rechner dafür keinen Encoder mitbringen (Abschnitt 4).

## Ziele

1. Ein Mitglied im Funkkanal gibt ein Fenster oder einen Bildschirm frei; wer
   im selben Kanal steht, kann zusehen. Mehrere Mitglieder können das im
   selben Kanal gleichzeitig tun. Das geht unter Windows, macOS und Linux.
2. Qualitätsstufen von 480p bis 2160p (4K), mit Obergrenzen, die der
   Betreiber setzt, die Admins darunter einstellen und die je Rolle gelten.
3. In einem Kanal im verschlüsselten Modus (`Channel.e2e`) kann der Server
   das Bild so wenig öffnen wie den Ton.
4. Der Server schützt sich und seine Leitung: feste Grenzen je Strom, je
   Kanal und für den ganzen Server.
5. Sprache leidet nie unter Bild. Wenn die Leitung nicht reicht, ruckelt das
   Bild, nicht der Funk.

## Nicht-Ziele

- Kein Kamera-Video (Dach-Entwurf, bleibt ausgeschlossen).
- Kein H.264 und kein HEVC, auf keinem Weg (Entscheidung 8).
- Kein Ton zur Freigabe in den ersten Lieferungen (Entscheidung 11).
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

### Die Leiter

Fünf Stufen (Entscheidung 7), jeweils im Seitenverhältnis der Quelle: Die
Stufe nennt die Höhe; ein 21:9-Fenster wird nicht verzerrt.

| Stufe | Bild bei 16:9 | Wofür |
| --- | --- | --- |
| 480p | 854×480 | Rückfall, schwache Leitungen, schwache Rechner, „ich will nur sehen, wo du bist“ |
| 720p | 1280×720 | Spiele bei knapper Leitung oder ohne Hardware-Encoder |
| 1080p | 1920×1080 | der Normalfall und die Vorgabe ab Werk; Text ist lesbar |
| 1440p | 2560×1440 | große Monitore, feiner Text |
| 2160p | 3840×2160 | 4K |

Dazu zwei Profile, weil Desktop und Spiel sich völlig verschieden verhalten:

- **Text** (Desktop, Editor, Karten, Tabellen): scharf geht vor flüssig,
  15 Bilder/s, höchstens 30. Ein stehender Desktop braucht fast nichts, beim
  Scrollen und Fensterwechsel kommen Spitzen.
- **Bewegung** (Spiele, Video): 30 oder 60 Bilder/s, durchgehend hohe Rate.

Welche Stufen ein Mitglied tatsächlich wählen kann, ist das Kleinste aus
vier Grenzen: was die Quelle hergibt, was sein Rechner in Echtzeit kodiert
(Abschnitt 4), was seine Rollen erlauben und was der Server erlaubt
(Abschnitt 7).

### Bitraten je Stufe

**Rechenwerte aus dem Gedächtnis, keine Messung.** Sie sind als Obergrenze
je Stufe angesetzt, unabhängig vom Codec: Der Server rechnet und begrenzt
mit ihnen (Abschnitt 7), der Encoder bleibt darunter. VP9 und AV1 brauchen
bei gleicher Qualität weniger als diese Werte, wenn sie Zeit zum Rechnen
haben; ein Software-Encoder in Echtzeit gibt einen Teil dieses Vorteils
wieder her (Schätzung). Die Messung an echtem Material gehört in Schritt 0
(Abschnitt 8); aus ihr kommen die Zahlen der Rechenhilfe (Entscheidung 5).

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

Der Server kopiert den Strom an jeden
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

## 2. Die Architektur

### Entschieden: Der Server leitet weiter, wie beim Funk

Der Freigebende schickt den versiegelten Strom einmal an den Server. Der
Server kopiert ihn ungeöffnet an die Zuschauer (Entscheidung 6).
Rechenbeispiel: 1080p Bewegung 30 (5 Mbit/s), 5 und 20 Zuschauer.

- **Upload des Freigebenden:** 5 Mbit/s, unabhängig von der Zuschauerzahl.
- **Server:** eingehend 5 Mbit/s, ausgehend 25 Mbit/s (5 Zuschauer) oder
  100 Mbit/s (20).
- **Wer zahlt:** der Betreiber, mit Leitung und Volumen. Dafür bekommt er
  die Grenzen aus Abschnitt 7.
- **Strenges NAT:** kein Problem. Der Server hat eine öffentliche Adresse,
  alle bauen nach außen auf; so läuft der Funk schon. Offen ist nur der Fall
  „UDP ganz gesperrt“ (siehe Rückfall in Abschnitt 7).
- **Ende-zu-Ende:** dieselbe Bauart wie beim Funk im verschlüsselten Modus.
  Der Freigebende hat einen eigenen Schlüssel für den Strom, den die anderen
  im Kanal über die bestehenden Paar-Schlüssel der Funksitzung bekommen; der
  Server reicht durch und sieht nur versiegelte Bytes. Im Standard-Modus
  kann der Betreiber mitsehen, so wie er mithören kann.
- **Verzögerung:** ein Umweg über den Server. Erwartung (Schätzung) 100 bis
  200 ms von Bildschirm zu Bildschirm, davon der Server wenige Millisekunden.
- **Was es an Neuem braucht:** keinen neuen Verbindungsweg. Die UDP-Sitzung,
  die Adressprüfung mit Prüfwert, die Sitzungsschlüssel je Richtung und der
  Wiederholungsschutz sind da (`crates/singularity-protocol/src/voice.rs`,
  `server/singularity/src/voice_udp.rs`,
  `apps/singularity-client/src/voice/driver.rs`).

Der Preis: Der Server-Modus hat damit einen Server, der Bild weiterleitet.
Er nimmt nichts auf und kann im E2E-Kanal nichts öffnen, aber „kein
Medienserver“ gilt dort nicht mehr.

### Verworfen

- **Direkt zwischen Freigebendem und Zuschauern.** Der Upload des
  Freigebenden wüchse mit jedem Zuschauer (bei 1080p ist an einem
  Heimanschluss nach drei bis fünf Schluss). Zwei Teilnehmer hinter strengem
  NAT fänden ohne Relay nicht zueinander, und ein TURN-Relay gibt es nicht
  (`CLAUDE.md`: „TURN is not deployed“). Jeder Zuschauer erführe die
  IP-Adresse des Freigebenden; im Server-Modus sehen Mitglieder heute nur
  den Server. Der Dach-Entwurf hat für den Server-Modus „Kein STUN/TURN/ICE“
  festgelegt.
- **Mischform** (direkt, wo es geht, sonst über den Server). Sie heißt, den
  Weg über den Server trotzdem ganz zu bauen, dazu einen zweiten
  Transportweg und einen zweiten Schlüsselweg, und der Betreiber könnte
  seine Kosten nicht planen.

## 3. Mehrere Freigaben, viele Zuschauer

### Mehrere Teilende je Kanal

Von der ersten Lieferung an können in einem Kanal mehrere Mitglieder
gleichzeitig freigeben (Entscheidung 12).

- **Ein Strom je Freigebendem.** Ein Mitglied gibt zur selben Zeit eine
  Quelle frei (ein Fenster oder einen Bildschirm). Ein Strom ist damit durch
  seinen Absender benannt: durch die Platznummer, die jeder im Funkkanal
  schon hat (`VoicePeerInfo.index`, dieselbe Nummer, die in den
  Sprach-Bündeln den Sprecher nennt). Eine eigene Strom-Nummer braucht es
  nicht.
- **Wie viele gleichzeitig,** begrenzt der Betreiber je Kanal und für den
  ganzen Server (Abschnitt 7). Sind die Plätze belegt, bekommt der Nächste
  eine Absage mit Grund („In diesem Kanal geben schon 2 Mitglieder frei“).
  Wer zuerst kommt, hat den Platz; niemand wird verdrängt.
- **Ein Zuschauer kann mehrere Freigaben zugleich ansehen.** Jede wählt er
  einzeln mit „Ansehen“, und jede zählt einzeln gegen das Budget des
  Servers. Die Oberfläche zeigt sie nebeneinander und eine davon groß.
- Das ist kein Sprecher-Deckel: Die Regel „keine Obergrenze für Sprecher“
  gilt für den Funk und bleibt. Eine Freigabe kostet das Hundertfache einer
  Stimme, und ihre Zahl zu begrenzen ist ausdrücklich entschieden.

### Zusehen ist eine Entscheidung

Anders als beim Funk, wo jeder im Kanal jede Stimme bekommt, schickt der
Server Bild nur an den, der „Ansehen“ geklickt hat. Niemand wird
abgeschnitten, es wird nur nichts ungefragt geliefert. Ohne das wäre ein
voller Kanal mit einer Freigabe sofort die Rechnung „× 100 Zuschauer“.

### Verschiedene Leitungen bei den Zuschauern

Zuschauer haben verschiedene Leitungen und verschiedene Fenstergrößen. Der
Server kodiert nie um (er soll nicht rechnen, und im E2E-Kanal kann er
nicht).

- **Erste Lieferung: ein Strom in der Stufe, die der Freigebende wählt.**
  Wer eine zu schwache Leitung hat, sieht Ruckeln und bekommt den Hinweis
  „Leitung reicht nicht“ wie im Funk.
- **Später: Schichten oder zwei Fassungen.** VP9 und AV1 können ein Bild in
  Schichten kodieren (eine kleine Grundschicht, darüber die volle; aus dem
  Gedächtnis: die Software-Encoder können das, Hardware-Encoder oft nicht).
  Der Server lässt dann für einen Zuschauer die obere Schicht weg. Die
  andere Bauart sind zwei getrennt kodierte Fassungen, was den Freigebenden
  einen zweiten Encoder-Lauf und mehr Upload kostet. Beides geht im
  E2E-Kanal, weil der Server nur die Nummer der Schicht oder Fassung lesen
  muss, nicht das Bild. Welche Bauart es wird, entscheidet die Messung in
  Schritt 3. Dann wählt **der Zuschauer** zwischen „voll“ und „klein“, und
  seine App schaltet von selbst auf „klein“, wenn Pakete fehlen.
- Das Drahtformat trägt die Nummer der Schicht oder Fassung von Anfang an,
  so wie das Funk-Format die Ziel-Nummer schon in Teil 2 trug.
- **Der Server wählt nie die Qualität.** Er setzt nur Obergrenzen durch.

## 4. Aufnahme, Kodierung, Anzeige

**Alles in diesem Abschnitt zu APIs, Encodern, Webviews, Crates und
Lizenzen ist aus dem Gedächtnis und ungeprüft.** Vor jedem Bau steht ein
Wegwerf-Versuch (`spikes/`, wie `spikes/track-fanout` und
`spikes/apm-build`), der zeigt, ob es so geht.

### Wo was läuft

`CLAUDE.md`: „all audio and networking live in Rust, never in the webview“.
Der Dach-Entwurf verlangt für Teil 8 „Aufnahme und Kodierung je Plattform im
Rust-Teil, nicht im Webview“. Entscheidung 9 legt fest:

| Tätigkeit | Wo | Begründung |
| --- | --- | --- |
| Netz, Schlüssel, Versiegeln | Rust | wie beim Funk. Der Webview erreicht den Server gar nicht (CSP, gepinntes Zertifikat) |
| Aufnahme und Kodierung | Rust | eigener Code je System. Der Webview nimmt nicht auf: kein `getDisplayMedia`, kein Encoder im Webview |
| Dekodieren und Anzeigen | Webview | Rust reicht die empfangenen, geöffneten, aber noch kodierten Bilder als Bytes hinüber; der Webview dekodiert sie mit WebCodecs und zeichnet sie |

Dekodieren im Webview biegt die Regel aus `CLAUDE.md` dem Wortlaut nach
nicht (sie spricht von Audio und Netz). Der Grund der Regel war Audio:
OBS-Aufnahme, Gerätewahl, Mikrofonpegel. Für Bild spricht für den Webview:
Der Decoder läuft in dessen abgeschotteter Umgebung, und ein C-Decoder im
eigenen Prozess, der Bytes fremder Mitglieder frisst, wäre das größere
Risiko. Rohe Bilder von Rust zum Webview scheiden aus (1080p mit 30 Bildern
sind roh rund 250 MB/s, das trägt die Brücke nicht). Der Weg „Rust reicht
Bytes, der Webview zeigt sie“ ist seit Teil 4b der Weg für Bilder. Die
Entscheidung sagt „darf“: Ob jeder der drei Webviews VP9 oder AV1 wirklich
dekodiert, ist Offener Punkt 2.

### Codecs: VP9 und AV1, sonst nichts

Entscheidung 8 lässt nur VP9 und AV1 zu. H.264 und HEVC werden nie
verwendet, nie angeboten und nie ausgehandelt, auch nicht über Encoder des
Betriebssystems, der Grafikkarte oder des Webviews, die es dort fertig gäbe.

Stand der beiden Codecs (aus dem Gedächtnis):

| | VP9 | AV1 |
| --- | --- | --- |
| Hardware-Encoder | nur Intel-Grafik; NVIDIA, AMD und Apple haben keinen | NVIDIA ab RTX 40, Intel Arc und neuere Intel-Grafik, AMD ab RX 7000; Apple hat keinen |
| Software-Encoder | `libvpx` (C), der Echtzeit-Modus, den Browser für Videoanrufe benutzen | `SVT-AV1` und `libaom` (beide C) haben Echtzeit-Einstellungen; `rav1e` (Rust) ist für Echtzeit ab 720p zu langsam |
| Decoder im Webview | WebView2 ja; WKWebView und WebKitGTK ungewiss | WebView2 ja; WKWebView nur auf Macs mit AV1-Decoder in Hardware (etwa ab M3); WebKitGTK ungewiss |
| Lizenz | Google gibt die Patente frei; ein Patentpool erhebt dennoch Forderungen | die Alliance for Open Media gibt die Patente frei; ein Patentpool erhebt dennoch Forderungen |

Was daraus folgt:

1. **Das Projekt liefert zum ersten Mal einen Codec im eigenen Paket aus.**
   Die frühere Fassung dieses Entwurfs wollte genau das vermeiden und nur
   Encoder des Systems aufrufen; das ging mit H.264 und geht mit VP9 und AV1
   nicht. Ein Mac hat für keinen der beiden einen Hardware-Encoder, die
   meisten Windows- und Linux-Rechner auch nicht. Ohne einen
   Software-Encoder im Paket könnte die Mehrheit nicht freigeben, und
   Entscheidung 10 wäre nicht zu halten. Das ist eine C-Bibliothek, die für
   Windows (MSVC), macOS (arm64) und Linux (amd64 und arm64, dazu Flatpak
   und AppImage) gebaut werden muss. Siehe Offener Punkt 3.
2. **Ein Encoder verarbeitet nur das eigene Bild.** Was er zu fressen
   bekommt, sind die Pixel des eigenen Bildschirms, keine Bytes fremder
   Mitglieder. Die Angriffsfläche einer C-Bibliothek im eigenen Prozess ist
   beim Encoder deshalb klein; beim Decoder wäre sie es nicht, und der
   bleibt im Webview.
3. **Software-Kodierung kostet CPU, und sie begrenzt die Stufe.**
   Schätzung: 720p mit 30 Bildern braucht etwa einen Kern, 1080p mit 30
   Bildern zwei bis vier, und das neben einem laufenden Spiel. 1440p und
   2160p sind in Software auf üblichen Rechnern nicht in Echtzeit zu
   erwarten. **Die hohen Stufen gibt es praktisch nur mit einem
   AV1-Hardware-Encoder**, also auf Grafikkarten etwa ab 2022, und auf einem
   Mac nach heutigem Stand gar nicht. „Bis 4K“ gilt damit für einen Teil der
   Rechner; die App sagt jedem, was seiner kann.
4. **Dazu kommt das Zurücklesen.** Die Aufnahme liefert das Bild als Textur
   auf der Grafikkarte. Ein Software-Encoder braucht es im Arbeitsspeicher
   und in einem anderen Farbformat. Das Zurücklesen und Umrechnen kostet
   zusätzlich und wird in Schritt 0 mitgemessen.
5. **Lizenz.** Die Entscheidung behandelt VP9 und AV1 als lizenzfrei. Ihre
   Urheber geben sie ohne Gebühr frei; dass ein Patentpool trotzdem
   Forderungen erhebt, bleibt eine bekannte Grenze. Das ist keine
   Rechtsauskunft. Die Bibliotheken selbst stehen unter BSD-artigen
   Lizenzen; ihre Lizenztexte gehören dann in die App und in die
   Paketbeschreibungen.
6. **Welcher der beiden der Pflicht-Codec ist,** den jede App kodieren und
   jede dekodieren kann, ist Offener Punkt 1. Ohne einen gemeinsamen Codec
   sähe ein Zuschauer bei einem Teil der Freigaben nichts.

### Welche Stufe ein Rechner anbieten darf

Die App prüft selbst, was der Rechner in Echtzeit kodiert (Entscheidung 8).
Die Prüfung läuft in Rust, in der Shell, mit dem echten Encoder.

- **Wann:** beim ersten Öffnen des Freigabe-Dialogs. Das Ergebnis wird
  gemerkt, bis sich App-Version, Encoder oder Grafikkarte ändern. Nie beim
  Start der App und nie, während eine Freigabe läuft.
- **Wie:** Die App kodiert je Stufe und Bildrate einige Sekunden bewegte
  Testbilder mit genau den Einstellungen, die eine Freigabe benutzen würde,
  und misst die Zeit je Bild. Gefundene Hardware-Encoder werden genauso
  geprüft wie der Software-Encoder. Die Prüfung beginnt bei der kleinsten
  Stufe und hört bei der ersten auf, die nicht besteht.
- **Bestanden** hat eine Stufe, wenn fast alle Bilder (Vorschlag: 95 von
  100) in höchstens der halben Zeit zwischen zwei Bildern fertig sind, bei
  30 Bildern also in rund 16 ms. Die andere Hälfte bleibt für Aufnahme,
  Zurücklesen und das, was der Rechner sonst tut. Die Schwelle ist ein
  Vorschlag und wird aus der Messung in Schritt 0 festgelegt.
- **Was der Dialog anbietet,** ist das Kleinste aus: bestandene Stufe,
  Größe der Quelle, höchste Stufe der eigenen Rollen, Grenze des Servers.
  Bei jeder nicht angebotenen Stufe steht der Grund („Dieser Rechner kodiert
  1440p nicht schnell genug“, „Deine Rollen erlauben bis 720p“, „Der Server
  erlaubt bis 1080p“).
- **Während der Freigabe:** Die Prüfung mit Testbildern sagt nicht, was
  übrig bleibt, wenn ein Spiel alle Kerne braucht. Kommt der Encoder einige
  Sekunden lang nicht nach, senkt die App erst die Bildrate, dann die Stufe,
  und sagt das in der Leiste. Sie erhöht nie von selbst über das hinaus, was
  der Freigebende gewählt hat.
- Besteht ein Rechner nicht einmal 480p mit 15 Bildern, kann er nicht
  freigeben; zusehen kann er trotzdem.
- **Der Server prüft die Stufe über die Datenrate,** nicht über das Bild
  (im E2E-Kanal sieht er das Bild nicht): Jede Stufe hat eine Höchstrate,
  und was darüber liegt, verwirft er (Abschnitt 7). Die Prüfung in der App
  dient dem Freigebenden, die am Server der Leitung des Betreibers.

### Aufnahme je System

Die Kodierung ist auf allen drei Systemen dieselbe (der Software-Encoder aus
dem Paket, später zusätzlich AV1 in Hardware). Verschieden ist die Aufnahme.

**Windows**

- Windows.Graphics.Capture. Nimmt einen Monitor oder ein einzelnes Fenster
  auf, auch ein verdecktes, als Textur auf der Grafikkarte, ohne sich in das
  Programm einzuklinken. Windows zeichnet einen gelben Rahmen um das
  Aufgenommene; unter Windows 11 lässt er sich abschalten, unter Windows 10
  nicht. Die ältere DXGI Desktop Duplication kann nur ganze Monitore.
  Spiele im exklusiven Vollbild sind der bekannte Problemfall beider Wege;
  das klärt nur ein Versuch.
- Crates: `windows` ist schon da (0.59, in
  `apps/companion/src-tauri/Cargo.toml`); es bräuchte weitere
  Feature-Gruppen (Graphics.Capture, Direct3D 11). Ein fertiges Crate für
  die Aufnahme gibt es meines Wissens (`windows-capture`); ob es taugt, weiß
  ich nicht.
- Hardware-Encoder später: AV1 über Media Foundation, wo der Treiber der
  Grafikkarte einen mitbringt.
- **Erschwernis:** Lokal lässt sich unter Windows nicht bauen (`CLAUDE.md`:
  schon der C-Compile von `aws-lc-sys` scheitert), Windows-Builds kommen nur
  aus der CI. Aufnahme-Code und eine weitere C-Bibliothek ohne kurze
  Schleife „ändern, bauen, ansehen“ zu entwickeln ist zäh (Offener
  Punkt 3).

**macOS**

- ScreenCaptureKit (ab macOS 12.3; die systemeigene Auswahl ab 14). Kann
  Fenster, Programme und Monitore und kann einzelne Fenster ausschließen.
- **Die Erlaubnis „Bildschirmaufnahme“ und die fehlende Signatur:** macOS
  bindet diese Erlaubnis an die Signatur der App. Die App ist unsigniert und
  nicht notarisiert (`CLAUDE.md`, Workflow `build-companion-macos.yml`).
  Folge (im Versuch zu prüfen): Die Erlaubnis lässt sich erteilen, gilt aber
  nur für genau diesen Build. Nach jedem Update fragt macOS neu oder
  verweigert stumm, bis der alte Eintrag in den Systemeinstellungen entfernt
  ist. Freigeben vom Mac ist ohne Apple-Entwicklerkonto machbar, aber
  holprig. Zusehen am Mac braucht keine Erlaubnis.
- Kodierung: nur Software. VideoToolbox hat weder für VP9 noch für AV1 einen
  Encoder.
- Crates: Bindungen für ScreenCaptureKit gibt es meines Wissens
  (`screencapturekit`, die `objc2`-Familie). Ungeprüft.
- Der Entwicklungsrechner ist ein Mac und baut die App seit 2026-12 nativ
  (`CLAUDE.md`). macOS ist damit das eine System, auf dem sich Aufnahme und
  Kodierung in kurzer Schleife entwickeln lassen.

**Linux (auch Flatpak und Steam Deck)**

- Das ScreenCast-Portal (xdg-desktop-portal) mit PipeWire. Unter Wayland ist
  das der einzige Weg, in Flatpak ebenfalls. Die Auswahl zeigt der Desktop
  selbst; die App kann die Fenster nicht selbst aufzählen und bekommt nur,
  was der Nutzer dort anklickt.
- Crates: `ashpd` für das Portal, `pipewire` für den Strom (ungeprüft).
  `libpipewire` wird damit eine Abhängigkeit zur Bauzeit: `e2e/Dockerfile`,
  `e2e/Dockerfile.test`, die Linux-Workflows (amd64 und arm64), das
  Flatpak-Manifest und der AppImage müssen sie kennen,
  `bundle.linux.deb.depends` die Laufzeit-Bibliothek.
- Kodierung: Mit der früheren Fassung (H.264) war Linux das schwierigste
  System, weil es keinen einheitlichen Encoder des Systems gibt. Mit einem
  Software-Encoder im Paket fällt dieser Unterschied weg. Hardware später
  über VA-API (Intel, AMD).
- Prüfen lässt sich die Aufnahme nicht im Docker-Test: `e2e/desktop.sh`
  startet die App unter Xvfb, dort gibt es weder Portal noch PipeWire.
- Steam Deck: Im Desktop-Modus verhält es sich wie ein KDE-Desktop. Im
  Spielmodus (gamescope) erwarte ich kein Auswahlfenster des Portals; dort
  wäre es höchstens Zusehen. Ungeprüft.

### Anzeige je System

Der Webview dekodiert mit WebCodecs (Entscheidung 9). Erwartung, im Versuch
zu prüfen:

- **WebView2 (Windows):** ist Chromium und dekodiert VP9 und AV1.
- **WKWebView (macOS):** AV1 nur auf Macs mit Hardware-Decoder. Ob VP9 über
  WebCodecs geht, weiß ich nicht.
- **WebKitGTK (Linux):** WebCodecs hängt dort an GStreamer und dessen
  Plugins auf dem System des Nutzers. Ob es zuverlässig da ist, weiß ich
  nicht; im Flatpak bestimmt die Laufzeit (GNOME 47), was es gibt.

Kann ein Webview den Pflicht-Codec nicht dekodieren, kann dieses System
nicht zusehen, und Entscheidung 10 verlangt Zusehen auf allen dreien. Das
ist Offener Punkt 2.

### Android

Aufnahme ginge über MediaProjection und MediaCodec, braucht einen
Vordergrunddienst und Kotlin-Code im Tauri-Plugin. Der Server-Modus läuft auf
Android nicht (die `sg_*`-Befehle antworten dort `"unavailable"`), der Funk
laut `deploy/singularity/README.md` nur auf dem Desktop. Android bleibt ganz
draußen, bis der Server-Modus dort überhaupt existiert.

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
  ab Windows 10 Version 2004; aus dem Gedächtnis). Von mir gesetzt: Die eigenen
  Fenster sind ausgenommen, damit bei „ganzer Bildschirm“ nicht Textkanäle,
  Flüsterlisten und Mitgliederliste mit übertragen werden.
- Wird das freigegebene Fenster geschlossen, endet die Freigabe. Wird es
  minimiert, steht das Bild (je nach System); die Leiste sagt das.

### Ton zur Freigabe

**Entschieden: zuerst keiner** (Entscheidung 11). Die Freigabe ist stumm;
wer erklären will, spricht mit Push-to-talk. Die Regel „Server-Funk ist nur
Push-to-talk“ bleibt unberührt: Ein Bildstrom ist keine Sprache, und Ton
sendet die Freigabe nicht.

Ob und wie später Ton dazukommt, ist nicht entschieden und bekommt einen
eigenen Entwurf. Was dieser Entwurf dafür festhält:

- Technisch (aus dem Gedächtnis): Windows kann den Ton eines einzelnen
  Programms abgreifen (ab Windows 10 Version 2004), macOS liefert
  Programmton über ScreenCaptureKit (ab macOS 13), unter Linux geht es nur
  direkt über PipeWire und in Flatpak mit einer zusätzlichen Freigabe.
- **Systemton** (alles, was der Rechner abspielt) wäre das offene Mikro
  unter anderem Namen, das die Push-to-talk-Regel verhindern soll: Er
  enthielte Gespräche aus anderen Programmen und Benachrichtigungen, und
  ohne Ausnahme für subraum hörten die Zuschauer den Funk als Echo.
  Empfehlung für den späteren Entwurf: nie.
- **Ton nur des freigegebenen Programms**, als eigener Schalter, der bei
  jeder Freigabe neu aus ist, ist das, was Leute bei einer Spielfreigabe
  erwarten. Ob er sich mit „nur Push-to-talk“ verträgt, entscheidet Torsten
  dann.
- Ob die vorhandene Audiostrecke (`companion_core::AudioRig`, angebunden in
  `apps/companion/src-tauri/src/funk.rs`) Stereo und einen zweiten, nicht
  als Sprecher geführten Eingang tragen kann, ist nicht geprüft.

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
- **Wer freigeben darf:** ein neues Recht (Entscheidung 2),
  `SHARE_SCREEN = 1 << 20`. Die Rechte in
  `crates/singularity-protocol/src/lib.rs` enden heute bei Bit 19
  (`VIEW_AUDIT`); `perm::ALL` wächst auf 21 Bit. Dazu trägt jede Rolle eine
  höchste Stufe (Entscheidung 4, Abschnitt 7). Die Migration gibt das Recht
  und die höchste Stufe dem Besitzer und dem Admin. Ob die Rolle „Mitglied“
  es ab Werk bekommt, ist Offener Punkt 6. Außer dem Recht braucht es nur,
  im Kanal zu stehen: Freigeben kann auch, wer das Mikro aus hat oder nicht
  sprechen darf.
- **Wer zusehen darf:** jeder, der im selben Funkkanal steht. Wer draußen
  ist, sieht das Schild, aber kein Bild. Ein eigenes Recht zum Zusehen gibt es
  nicht.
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
- **Moderation:** Wer Mitglieder stummschalten darf (`MUTE_MEMBERS`) und im
  Rang über dem Freigebenden steht (`above` in `store.rs`, dieselbe Regel
  wie bei Kick und Stummschalten), kann eine fremde Freigabe beenden; das
  steht im Moderationsprotokoll. Wer den Kanal des Freigebenden nicht sieht,
  bekommt dabei `not-in-voice`, wie bei `VoiceMove`. Ein beendeter
  Freigebender könnte sofort neu freigeben; was dagegen dauerhaft wirkt, ist
  Offener Punkt 5.
- **Sichtbarkeit im Code:** Das Schild fährt als neues Feld in
  `VoiceStateInfo` mit und verlässt den Server damit durch die eine Tür, die
  es für Funkzustände gibt (`ws::tell_voice_state`): an die, die den Kanal
  sehen. Die übrigen neuen Nachrichten (Zuschauerliste, Zusage, Absage,
  Ende) gehen nur an Mitglieder im Kanal und werden in `hub::for_everyone`
  als „nicht für alle“ eingetragen; ohne den Eintrag übersetzt der Server
  nicht. Verliert ein Mitglied die Sicht auf den Kanal, endet seine
  Funksitzung (`VoiceEnded { reason: "no-access" }`) und mit ihr Freigabe
  und Zusehen.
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
  geteilt. Jedes Stück trägt: Absender (seine Platznummer im Kanal), Schicht oder
  Fassung, Bildnummer, Stücknummer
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

**Gesetzt:** in Schritt 2 regelmäßiges Schlüsselbild plus Bitte
(begrenzt); in Schritt 3 Nachfordern; FEC nur nach Messung.

**Keine Staukontrolle in Schritt 2, und das ist ein Risiko.** Der Funk
hat keine und braucht keine (wenige kbit/s). Mehrere Mbit/s über UDP mit
fester Rate können einen Heimanschluss verstopfen, und dann leidet auch der
Funk dieses Teilnehmers. Mindestmaß in Schritt 2: Die Bitrate ist je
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

**Gesetzt:** zunächst **Bild nur über UDP**. Wer im Rückfall ist,
sieht das Schild und den Satz „Bildschirmfreigabe braucht UDP“. Ob später die
kleinen Stufen über den Rückfall gehen, entscheidet eine Messung. Folge, die
in die Betreiber-Doku gehört: Ein Server, dessen Hostname hinter einem
CDN-Proxy liegt, hat nie UDP (`deploy/singularity/README.md`) und damit keine
Freigabe.

### Grenzen am Server

Im Geist der Funk-Regeln: Jede Prüfung verwirft still, nichts wächst mit der
Eingabe, nichts geht an unbestätigte Adressen.

- **Eigener Weg und eigene Ratenbegrenzung je Strom.** Der Funk hat heute
  einen Eimer je Sender für alle Ziele (60 Frames pro Sekunde,
  `RATE_PER_SEC`; höchstens 400 Byte Opus, `MAX_OPUS_BYTES`) und eine
  Warteschlange je Kanal (`ROOM_FRAMES_MAX`), beides in `Inner::route` und
  `voice_udp.rs`. Bild läuft durch keines von beiden. Es bekommt eine eigene
  Begrenzung: Byte pro Sekunde nach der angemeldeten Stufe (der Rechenwert
  aus Abschnitt 1 plus Spielraum für Schlüsselbilder), eine Höchstzahl
  Stücke je Bild, eine Höchstzahl Bilder pro Sekunde. Was darüber liegt,
  wird verworfen. Das ist zugleich die Art, wie der Server eine Stufe
  durchsetzt: über die Datenrate, denn im E2E-Kanal sieht er das Bild nicht.
- **Anmelden vor dem Senden.** Eine Freigabe wird über den WebSocket
  angemeldet (Stufe, Bildrate, Profil, Codec). Der Server prüft Recht,
  Stufe der Rollen, Kanal, Grenzen und freie Plätze und antwortet mit Ja
  oder einer Absage mit Grund. Stücke eines nicht angemeldeten Stroms werden
  verworfen. Die Prüfung des Rechts steht in der Speicherfunktion, nicht nur
  in `ws.rs`.
- **Budget für die Leitung.** Der Server rechnet Höchstrate der angemeldeten
  Stufe × Zuschauer, über alle Freigaben. Wäre das Budget mit einem
  weiteren Zuschauer überschritten, wird „Ansehen“ abgelehnt („Die Leitung
  des Servers ist ausgelastet“), statt allen das Bild zu verschlechtern.
- **Plätze.** Höchstens so viele Freigaben je Kanal und auf dem ganzen
  Server, wie eingestellt sind (Entscheidung 12). Ein Zuschauer sieht
  höchstens so viele Freigaben zugleich, wie ein Kanal haben darf.

### Zwei Ebenen der Grenze

Entscheidung 3. Fünf Werte, jeder auf beiden Ebenen:

| Wert | Ebene 1: Konfiguration des Betreibers | Vorgabe | Bedeutung |
| --- | --- | --- | --- |
| höchste Stufe | `SCREEN_MAX_STEP` | `1080` | `off`, `480`, `720`, `1080`, `1440`, `2160`. `off` schaltet die Freigabe ab |
| höchste Bildrate | `SCREEN_MAX_FPS` | `30` | `15`, `30` oder `60` |
| Budget | `SCREEN_OUT_MBIT` | `50` | ausgehendes Bild über den ganzen Server, in Mbit/s |
| Freigaben je Kanal | `SCREEN_PER_CHANNEL` | Offener Punkt 6 | 1 bis 4 |
| Freigaben auf dem Server | `SCREEN_TOTAL` | Offener Punkt 6 | 1 bis 16 |

Die Vorgaben der ersten drei sind Entscheidung 13. Die Namen sind ein
Vorschlag. Ein ungültiger Wert ist wie bei `VOICE_CHANNEL_MAX` ein
Startfehler.

- **Ebene 1** setzt der Betreiber in der Konfiguration (`config.rs`). Über
  sie kommt niemand in der App hinaus.
- **Ebene 2** stellt in der App ein, wer „Server verwalten“ hat
  (`MANAGE_SERVER`): dieselben fünf Werte, jeder höchstens so hoch wie der
  des Betreibers. Der Server lehnt einen höheren Wert ab (`invalid`), er
  kürzt ihn nicht still. Gespeichert wird in der Tabelle `meta`.
- **Es gilt immer der kleinere der beiden Werte.** Das ist anders als beim
  Serverpasswort, wo der Wert aus der Datenbank den aus der Konfiguration
  ablöst (`meta.server_password`): Hier bleibt die Konfiguration die Decke.
  Senkt der Betreiber sie später unter den gespeicherten Wert, gilt die
  Decke; der gespeicherte Wert bleibt stehen und zählt wieder, wenn die
  Decke steigt. Ohne gespeicherten Wert gilt die Decke.
- **Wer was erfährt:** Die geltenden Werte stehen im Schnappschuss, für
  jeden, weil der Freigabe-Dialog sie braucht. Die Decke des Betreibers
  erfährt nur, wer `MANAGE_SERVER` hat, als Antwort auf eine eigene Abfrage.
  Eine Änderung geht als Ereignis an alle.
- **Laufende Freigaben** über einer gesenkten Stufe oder Bildrate beendet
  der Server mit Grund. Ein gesenktes Budget und gesenkte Platzzahlen
  beenden nichts; sie gelten für das nächste „Ansehen“ und die nächste
  Freigabe.
- Jede Änderung in der App steht im Moderationsprotokoll.

### Höchste Stufe je Rolle

Entscheidung 4.

- Eine Rolle ist heute ein Bitfeld und ein Rang (`Role { perms, rank }`).
  Eine Stufe passt in kein Bit. `Role` bekommt ein Feld für die höchste
  Stufe (Arbeitsname `screen_step`), die Tabelle `roles` eine Spalte. Wie
  das Feld zum Recht `SHARE_SCREEN` steht, ist Offener Punkt 4.
- **Die Stufe eines Mitglieds** ist die höchste unter seinen Rollen, die
  freigeben dürfen, und nie mehr als die geltende Grenze des Servers.
- **Niemand vergibt mehr, als er hat.** Die Regel der Rollenverwaltung
  (`may_shape_role`: Ein Mitglied gibt kein Recht weiter, das es selbst
  nicht hält, und bearbeitet nur Rollen unter seinem Rang) gilt auch für die
  Stufe: Wer selbst bis 720p darf, stellt an keiner Rolle 1080p ein.
- Die Besitzer-Rolle wird nie bearbeitet; sie hat die höchste Stufe.
- Der Server prüft die Stufe bei der Anmeldung einer Freigabe und setzt sie
  über die Datenrate durch. Verliert ein Mitglied während der Freigabe die
  Rolle, die sie erlaubt, endet die Freigabe mit Grund.
- Die Bildrate hängt nicht an der Rolle, nur am Server.

### Die Rechenhilfe

Entscheidung 5. Im Dialog der Server-Einstellungen und im Rollen-Dialog
steht neben der Stufe, was sie kostet.

- Je Stufe und Bildrate: „1080p mit 30 Bildern: etwa 5 Mbit/s je
  Zuschauer“.
- Die Summe für eine Annahme, die der Admin im Dialog einstellt
  (gleichzeitige Freigaben × Zuschauer je Freigabe), daneben das Budget:
  „2 Freigaben mit je 5 Zuschauern: etwa 50 Mbit/s. Budget: 50 Mbit/s.“
  Dazu das Volumen für einen Abend von drei Stunden.
- Liegt die Summe über dem Budget, sagt die Zeile, bei wie vielen
  Zuschauern der Server „Ansehen“ ablehnt.
- **Die Zahlen sind gemessen, nicht geschätzt.** Sie kommen aus Schritt 0
  und stehen als eine Tabelle im Protokoll-Crate, die der Server für
  Höchstraten und Budget und die Oberfläche für die Rechenhilfe benutzt. So
  rechnen beide mit denselben Werten. Bis zur Messung gelten die Rechenwerte
  aus Abschnitt 1, und der Dialog nennt sie „Schätzung“.
- Die Rechenhilfe rechnet mit der Höchstrate. Eine Freigabe mit stehendem
  Bild braucht weniger; der Dialog verspricht also eher zu viel Last als zu
  wenig.

Dazu Zähler in der Zeile von `VOICE_STATS_SECS` (`VoiceStats`: Bildpakete,
Byte, verworfen, nachgesendet), ohne Inhalte und ohne Namen.

## 8. Was es kostet, das zu bauen

**Im Ganzen (Schätzung):** größer als Teil 2 (Funk) und Teil 3 (Flüstern)
zusammen, und mit mehr Unsicherheit als jeder bisherige Teil. Der Grund ist
nicht der Server; der ist der überschaubare Anteil und folgt dem Muster des
Funks. Der Grund ist Plattform-Code für drei Betriebssysteme und ein Codec
im eigenen Paket. Beides gibt es im Projekt in dieser Art noch nicht, es
lässt sich nicht im Docker-Test und nicht kopflos prüfen (Aufnahme braucht
einen echten Bildschirm), und unter Windows baut es heute nicht einmal
lokal. Bisher konnte fast alles über Unit-Tests, `sg-load` und die
`e2e/`-Skripte abgesichert werden. Hier bleibt viel Prüfung von Hand.

Zwei Entscheidungen haben die erste benutzbare Lieferung gegenüber der
früheren Fassung vergrößert: alle drei Systeme auf einmal (Entscheidung 10)
und mehrere Teilende von Anfang an (Entscheidung 12). Eine hat sie an einer
Stelle vereinfacht: Mit einem Software-Encoder im Paket ist die Kodierung
auf allen drei Systemen derselbe Code (Entscheidung 8).

Die Reihenfolge ist entschieden: erst Versuche, dann Transport mit Messung,
dann die Freigabe. Jeder Schritt bekommt einen eigenen Plan; die späteren
werden erst geplant, wenn die Messung des vorigen da ist. Die
Protokollnummern stehen nicht fest: 12 ist der Stand, 13 ist den
Erwähnungen Stufe 2, den Reaktionen und der Mitgliederspalte zugesagt, und
das Forum (B4) braucht ebenfalls Schritte.

### Schritt 0: Versuche (Wegwerf-Code in `spikes/`, nichts in der App)

Jeder Versuch ist ein eigenes Crate in `spikes/` und muss in `exclude` der
Wurzel-`Cargo.toml` stehen oder eine eigene leere `[workspace]`-Tabelle
tragen.

1. **Encoder.** `libvpx` (VP9) und `SVT-AV1` für Windows (MSVC, in der CI),
   macOS (arm64) und Linux (amd64, arm64) bauen. Je Stufe und Bildrate
   messen: Zeit je Bild, CPU, Bitrate an echtem Material (Desktop, ein
   Spiel), auch während ein Spiel läuft, und die Kosten des Zurücklesens von
   der Grafikkarte. Daraus kommen: der Pflicht-Codec (Offener Punkt 1), die
   Schwelle der Rechnerprüfung und die Zahlen der Rechenhilfe.
2. **Anzeige.** Kodierte VP9- und AV1-Bilder aus Rust an den Webview, dort
   mit WebCodecs dekodieren und zeichnen: WebView2, WKWebView (ein Mac mit
   und einer ohne AV1-Decoder), WebKitGTK (als deb, AppImage und Flatpak).
   Verzögerung und CPU messen, 1080p und 2160p. Beantwortet Offenen Punkt 2.
3. **Aufnahme.** Windows.Graphics.Capture (Fenster, Monitor, Spiel im
   Vollbild); ScreenCaptureKit aus der unsignierten App und was mit der
   Erlaubnis nach einem Update passiert; Portal und PipeWire unter GNOME,
   KDE, im Flatpak und auf dem Steam Deck.
4. **AV1 in Hardware**, wo eine passende Grafikkarte zur Hand ist. Nicht
   nötig für Schritt 2, aber es sagt, was Schritt 3 erreichen kann.

Größe: je Versuch wenige Tage, zusammen mittel. **Das Ergebnis ist ein Ja
oder Nein:** Ohne 1, 2 und 3 auf allen drei Systemen gibt es keinen
Schritt 2 in der entschiedenen Form, und Torsten entscheidet dann neu.
Vorher zu lösen: eine Windows-Maschine, auf der gebaut werden kann (Offener
Punkt 3).

### Schritt 1: Transport ohne Bild

Alles, was Server und Kern betrifft, mit erfundenen Bildern.

- Protokoll: eine neue Version. Anmelden, Beenden, Ansehen, Zuschauerliste,
  das Schild in `VoiceStateInfo`; die Paketarten und reinen Regeln in
  `voice.rs` oder einem Schwestermodul; das Recht `SHARE_SCREEN`; die Stufe
  an `Role`; die geltenden Grenzen im Schnappschuss und der Befehl, sie zu
  setzen; die Tabelle der Raten je Stufe.
- Schema: das neue Recht und die Stufe für Besitzer und Admin, die Spalte an
  `roles`, die Werte der Ebene 2 in `meta`. Freigaben selbst leben wie die
  Kanalbelegung nur im Speicher.
- Server: Weiterleitung mehrerer Ströme je Kanal mit Takt und Vorrang für
  den Ton, Plätze, Budget, beide Ebenen der Grenze, Stufe je Rolle, Zähler,
  Moderation „Freigabe beenden“.
- Client-Kern: das neue Modul, kopflos; `sg-smoke` und `sg-load` können
  freigeben und zusehen.
- App, Oberfläche, Plattformen: nichts.
- Größe: groß, etwas mehr als der Server- und Kernanteil von Teil 2.
- **Zu messen, bevor Schritt 2 geplant wird:** auf dem Testserver zwei
  Freigaben in einem Kanal, zusammen 25 Mbit/s, an 20 Zuschauer, gleichzeitig
  ein voller Funkkanal. Bleibt der Funk bei 100 % Zustellung? CPU, Pakete,
  verworfene Pakete. Dazu ein Lauf über das echte Internet mit Verlust.

### Schritt 2: die erste benutzbare Freigabe

Entscheidung 10, 11, 12 und 13 zusammen: Freigeben und Zusehen unter
Windows, macOS und Linux; mehrere Teilende je Kanal; der Pflicht-Codec aus
dem Software-Encoder; die Stufen, die der Rechner besteht, ab Werk bis
1080p mit 30 Bildern; kein Ton; nur UDP.

- Protokoll, Schema, Server: nichts oder Kleinigkeiten aus der Messung.
- Shell (`apps/companion/src-tauri`): der Encoder (auf allen Systemen
  derselbe Code), die Rechnerprüfung, die Aufnahme je System hinter
  `cfg(windows)`, `cfg(target_os = "macos")` und `cfg(target_os = "linux")`,
  die Fensterliste mit Vorschaubildern (Windows, macOS), eigene Fenster von
  der Aufnahme ausnehmen, neue `sg_*`-Befehle mit Prüfung an der IPC-Grenze,
  die Brücke für kodierte Bilder zum Webview. Alles hinter `cfg(desktop)`,
  damit der Android-Build nicht bricht.
- Oberfläche (`apps/companion/src/singularity/`, Logik in
  `src/lib/singularity.ts`): Schild, Auswahl mit Vorschau und den
  angebotenen Stufen samt Grund, Zeile in der Leiste, Bildflächen für
  mehrere Freigaben mit „Ansehen“ und Vollbild, Hinweise; die Einstellungen
  der Ebene 2 und die Stufe im Rollen-Dialog, beide mit Rechenhilfe.
  Steuer-API und Overlay.
- Bau und Pakete: die Codec-Bibliothek und `libpipewire` in
  `e2e/Dockerfile`, `e2e/Dockerfile.test`, allen Workflows, dem
  Flatpak-Manifest und dem AppImage; Lizenztexte der Bibliotheken.
- Doku: README, `deploy/singularity/README.md` (Kosten, Einstellungen, was
  der Betreiber sehen kann), CHANGELOG, Datenschutzhinweise, und die Sätze
  in `CLAUDE.md` und `README.md` zu „kein Medienserver“.
- Größe: sehr groß. Hier liegt das Risiko des ganzen Teils. Die drei
  Aufnahmen sind getrennte Arbeitspakete, die nebeneinander laufen können;
  ausgeliefert wird erst, wenn alle drei gehen.
- **Zu messen:** Verzögerung von Bildschirm zu Bildschirm, CPU beim
  Freigebenden während ein Spiel läuft (kostet die Freigabe Bilder im
  Spiel?), Verhalten bei 1 bis 3 % Verlust, Spiele im Vollbild, drei
  Freigaben nebeneinander beim Zuschauer.

### Schritt 3: Qualität, Verlust und die hohen Stufen

Nachfordern aus dem Puffer des Servers, Anpassen der Bitrate, 60 Bilder,
AV1 aus Hardware-Encodern (Media Foundation, VA-API), damit 1440p und 2160p,
Schichten oder zwei Fassungen mit Wahl durch den Zuschauer. Berührt
Protokoll, Server, Kern, Shell, Oberfläche. Größe: groß. **Erst danach wird
4K zugesagt**, und dann nur für Rechner mit einem passenden Encoder.

### Schritt 4: Ton des freigegebenen Programms

Nur nach einem eigenen Entwurf und einer eigenen Entscheidung
(Abschnitt 5).

### Schritt 5: Rest nach Bedarf

Kleine Stufen über den Rückfall ohne UDP, weitere Hardware-Encoder. Jeweils
eigene Entscheidung.

**Wo ein vernünftiger Halt ist:** nach Schritt 2. Dann gibt es Freigabe bis
1080p auf allen drei Systemen, und alle weiteren Schritte lassen sich an
echter Benutzung entscheiden.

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
- OpenH264 als gesetzter Encoder und H.264 überhaupt: Entscheidung 8 lässt
  nur VP9 und AV1 zu.
- Das Dateiteilen über den DataChannel: Im Server-Modus ist es durch
  Teil 4b erledigt, auf anderem Weg.
- „Init bleibt Signaling-only, keine Medien über einen Server“: stimmt für
  das Mesh weiter, für diesen Teil gerade nicht.

## Bekannte Grenzen

- Im Standard-Modus kann der Betreiber mitsehen; im E2E-Kanal kann er den
  Modus sichtbar ausschalten und ein Geistmitglied setzen, wie beim Funk.
- Zuschauer können festhalten, was sie sehen.
- Wer hinter gesperrtem UDP sitzt, hat zunächst keine Freigabe und kein
  Zusehen.
- Die Zuschauerliste ist eine Angabe des Servers.
- Ohne Staukontrolle kann eine Freigabe die eigene Leitung des Freigebenden
  überfordern.
- Die hohen Stufen gibt es nur auf Rechnern mit einem AV1-Encoder in
  Hardware. Ein Rechner ohne ihn gibt so hoch frei, wie seine CPU trägt, und
  die Freigabe nimmt einem laufenden Spiel Rechenzeit.
- Der Server setzt eine Stufe über die Datenrate durch, nicht über die
  Bildgröße. Eine veränderte App könnte ein größeres Bild in der Rate einer
  kleinen Stufe schicken; die Leitung des Betreibers kostet das nicht mehr.
- Farbiger Text wird leicht unscharf, weil beide Codecs in der üblichen
  Einstellung die Farbe gröber speichern als die Helligkeit (aus dem
  Gedächtnis; die schärfere Einstellung können viele Decoder nicht).
- VP9 und AV1 sind von ihren Urhebern freigegeben; Forderungen eines
  Patentpools gibt es dennoch.
- macOS ohne Signatur: Erlaubnis nach jedem Update neu.
- Geschützte Inhalte (manche Videoplayer) erscheinen schwarz; das bestimmt
  das System, nicht die App.

## Offene Punkte

**Stand 2026-12-25 abends: zwei der sechs Punkte sind entschieden (Torsten, per Dialog).**

- Punkt 5, Stummschalten durch einen Moderator: **beendet und sperrt auch die Bildübertragung** (a).
- Punkt 6, Vorgaben: **4 Übertragungen je Kanal, 8 je Server; die Rolle „Mitglied“ darf bis 720p teilen** (großzügig, gegen die Empfehlung). Die Obergrenzen der Konfiguration und der Rechenhelfer müssen mit diesen Werten rechnen.

Die Punkte 1 bis 3 (Pflicht-Codec, Webview ohne Decoder, C-Bibliothek im Paket) warten auf die Vorversuche aus Schritt 0. Punkt 4 ist entschieden: **ein Recht „Bildschirm teilen“ und dazu eine höchste Stufe je Rolle** (a); das Bit ist das nächste freie, wenn gebaut wird (Bit 20 nimmt Protokoll 13).

Hier stößt das Entschiedene an vorhandenen Code, an eine Regel oder an eine
andere Entscheidung, oder es lässt eine Einzelheit offen, die den Bau
ändert. Punkt 1 bis 3 beantwortet Schritt 0 mit; Punkt 4 bis 6 brauchen ein
Wort von Torsten, bevor der Plan für Schritt 1 geschrieben wird.

1. **Welcher der beiden Codecs ist Pflicht?**
   Entscheidung 8 sagt „VP9 oder AV1“. Jede App muss kodieren können, was
   jede andere dekodieren kann; sonst sieht ein Zuschauer bei einem Teil der
   Freigaben nichts.
   - a) VP9 ist Pflicht (Software-Encoder `libvpx`). AV1 kommt in Schritt 3
     dazu, wo ein Hardware-Encoder da ist und alle Zuschauer es dekodieren.
   - b) AV1 ist der einzige Codec (Software-Encoder `SVT-AV1`).
   - c) Beide von Anfang an; der Freigebende nimmt, was alle im Kanal
     dekodieren.
   Empfehlung: a), unter dem Vorbehalt von Versuch 1 und 2. VP9 hat den
   älteren Echtzeit-Encoder und wird breiter dekodiert; AV1 scheitert nach
   meinem Wissen auf jedem Mac ohne Hardware-Decoder im Webview. b) wird
   richtig, wenn die Versuche zeigen, dass WKWebView VP9 nicht dekodiert,
   AV1 aber schon. c) verdoppelt die Prüffälle der ersten Lieferung.

2. **Ein Webview, der den Pflicht-Codec nicht dekodiert.**
   Entscheidung 9 erlaubt das Dekodieren in der Oberfläche, Entscheidung 10
   verlangt Zusehen auf allen drei Systemen. Ob WKWebView und WebKitGTK VP9
   oder AV1 über WebCodecs dekodieren, ist ungeprüft; unter Linux hängt es
   an den GStreamer-Plugins auf dem Rechner des Nutzers.
   - a) Auf dem betroffenen System dekodiert Rust selbst (eine weitere
     C-Bibliothek, `dav1d` oder `libvpx`) und zeichnet in eine eigene
     Fläche. Das ist ein Decoder im eigenen Prozess, der Bytes fremder
     Mitglieder verarbeitet, und ein zweiter Anzeigeweg.
   - b) Unter Linux die nötigen GStreamer-Plugins als Abhängigkeit des
     Pakets erklären (`bundle.linux.deb.depends`, rpm) und im AppImage und
     Flatpak mitliefern.
   - c) Das betroffene System kann in der ersten Lieferung nicht zusehen.
     Das widerspricht Entscheidung 10 und bräuchte eine neue Entscheidung.
   - d) Für dieses System doch H.264. Das widerspricht Entscheidung 8 und
     scheidet aus.
   Empfehlung: Versuch 2 abwarten. Wenn nötig, b) für Linux und a) für
   macOS; a) nur mit einer eigenen Sicherheitsbetrachtung des Decoders.

3. **Eine C-Bibliothek im Paket, und Windows baut lokal nicht.**
   Die frühere Fassung dieses Entwurfs kam ohne Codec im Paket aus;
   Entscheidung 8 und 10 zusammen verlangen einen (Abschnitt 4). Dagegen
   steht: Unter Windows scheitert lokal schon der C-Compile von `aws-lc-sys`
   (`CLAUDE.md`), `docs/NATIVE-VIDEO-CONCEPT.md` §4 nennt C-Builds von Codecs
   unter Windows eine Wand, und Windows-Builds gibt es nur aus der CI.
   - a) Die Bibliothek wird mitgebaut und fest eingebunden, auf allen
     Zielen aus der CI; für Windows gibt es vorher eine Maschine, auf der
     `cargo` läuft.
   - b) Ein Encoder in reinem Rust (`rav1e`). Baut überall, ist aber nach
     meiner Schätzung über 720p zu langsam.
   - c) Nur Hardware-Encoder, kein Codec im Paket. Dann kann kein Mac und
     kaum ein älterer Rechner freigeben; das widerspricht Entscheidung 10.
   Empfehlung: a), mit Versuch 1 als Tor. Scheitert der Bau unter MSVC in
   der CI, ist b) mit 720p als höchster Software-Stufe der Rückfall, und
   Torsten entscheidet, ob das als erste Lieferung reicht.

4. **Das Recht und die Stufe je Rolle sagen zweimal dasselbe.**
   Entscheidung 2 verlangt ein Recht, Entscheidung 4 eine höchste Stufe je
   Rolle. Eine Rolle ist heute `perms` (Bits) und `rank`; „darf nicht
   freigeben“ ließe sich als fehlendes Bit oder als Stufe „keine“ sagen, und
   beides zugleich kann sich widersprechen.
   - a) Beides: das Bit `SHARE_SCREEN` und ein Feld für die Stufe. Der
     Server nimmt nur zusammenpassende Werte an: mit dem Bit eine Stufe ab
     480, ohne das Bit keine.
   - b) Nur das Feld. Stufe „keine“ heißt „darf nicht“; es gibt kein Bit.
   - c) Nur Bits: `SHARE_SCREEN` und ein zweites Recht „hohe Stufen“ (über
     1080p), keine Zahl je Rolle. Das war der Vorschlag der früheren Fassung
     und erfüllt „Mitglied bis 720p, Streamer bis 1080p“ nicht.
   Empfehlung: a). Das Recht steht dann im Rollen-Dialog bei den anderen
   Rechten, und alle Prüfungen, die auf Bits arbeiten (`may_shape_role`,
   `perms_of`), gelten ohne Sonderfall; die Stufe ist die eine neue Regel
   daneben. Das Feld ist eine Änderung an `Role` auf dem Draht, ohne
   `#[serde(default)]`.

5. **Stummschalten durch die Moderation und das Bild.**
   `CLAUDE.md` legt fest: Ein von der Moderation stummgeschaltetes Mitglied
   (`VoiceServerMute`, gespeichert in `users.server_muted`) erreicht
   niemanden; `Inner::route` in `voice.rs` verwirft jeden seiner Frames.
   Bild läuft nicht durch `route`. „Freigabe beenden“ allein wirkt nicht
   dauerhaft: Der Betroffene klickt neu.
   - a) Stummgeschaltet heißt auch: keine Freigabe. Das Stummschalten
     beendet eine laufende Freigabe, und der Server lehnt neue ab, bis die
     Stummschaltung aufgehoben ist. Die Oberfläche nennt es „stummgeschaltet:
     kein Ton, keine Freigabe“.
   - b) Stummschalten betrifft nur den Ton. Wer stört, verliert die Rolle,
     die freigeben darf, oder wird entfernt.
   - c) Eine eigene, gespeicherte Sperre „Freigabe gesperrt“ neben der
     Stummschaltung.
   Empfehlung: a). Es gibt dann eine dauerhafte Maßnahme mit einem Recht,
   einer Rangregel und einer gespeicherten Spalte, die es alle schon gibt,
   und die Regel „ein Stummgeschalteter erreicht niemanden“ bleibt wörtlich
   wahr.

6. **Vorgaben, die die Entscheidungen nicht nennen.**
   Entscheidung 12 sagt „mehrere, vom Betreiber begrenzt“, Entscheidung 13
   nennt Stufe, Bildrate und Budget. Offen sind die Zahl der Plätze ab Werk
   und ob die Rolle „Mitglied“ das Recht ab Werk hat.
   - Plätze: a) 2 je Kanal und 4 auf dem Server; b) 4 je Kanal und 8 auf dem
     Server.
   - Rolle „Mitglied“: a) ohne das Recht, Besitzer und Admin vergeben es;
     b) mit dem Recht bis 720p.
   Empfehlung: jeweils a). Das Budget von 50 Mbit/s trägt bei 1080p zehn
   Zuschauer; mehr als zwei Freigaben je Kanal teilen sich die nur noch. Und
   jede Freigabe kostet die Leitung des Betreibers, also soll ein Update sie
   nicht jedem Mitglied in die Hand geben. Die Folge von a) bei der Rolle:
   „ab Werk an“ heißt dann, dass Besitzer und Admin freigeben können und
   alle anderen erst, wenn eine Rolle es ihnen erlaubt.

## Dem Erbauer überlassen

- Genaue Byte-Aufteilung der Bildstücke und Feldbreiten.
- Ob Bildstücke im 10-ms-Takt oder in einem eigenen Takt weitergeleitet
  werden, solange der Ton Vorrang hat und die Messung aus Schritt 1 besteht.
- Größe und Bauart des Puffers für Nachsendungen.
- Ob der Bildschlüssel im E2E-Kanal eigens verteilt oder aus dem
  Sende-Schlüssel der Funksitzung abgeleitet wird, solange Etikett und
  Zusatzdaten eigene sind und kein Schlüssel zweimal mit demselben Zähler
  benutzt wird.
- Namen der Nachrichten, Befehle und Einstellungen.
