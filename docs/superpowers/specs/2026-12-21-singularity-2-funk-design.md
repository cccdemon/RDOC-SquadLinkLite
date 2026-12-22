# SubraumSingularity Teil 2 — Funk

Stand: 2026-12-21 · Größe: Projekt · Dach-Entwurf:
`2026-12-21-singularity-overview-design.md` · Vorgänger: Teil 1 (Fundament),
auf `main` seit `2ebe656`.

## Absicht

Teil 1 liefert Server, Identität und Kanalbaum, aber noch keinen Ton. Teil 2
macht die `FUNK`-Kanäle benutzbar: anklicken, drin sein, reden, hören. Der
Server routet den Ton selbst (kein LiveKit, kein WebRTC) und ist so gebaut,
dass ein Kanal mit 100 Leuten trägt, auch wenn alle gleichzeitig reden.

Hier liegt das technische Risiko des ganzen Vorhabens, deshalb kommt Funk vor
Text.

## Ziele

1. Ein Mitglied betritt einen Funk-Kanal und hört und spricht mit allen
   anderen darin. Ein Kanal pro Server und Nutzer.
2. **Kein Sprecher-Limit** (Torsten): Jeder Hörer bekommt jede Stimme.
3. **Zwei Modi pro Kanal** (Torsten):
   - **Standard:** Der Server gibt den Schlüssel aus und könnte mithören, wie
     bei TeamSpeak und Mumble. Betreten geht sofort.
   - **Verschlüsselter Modus:** Ein Nutzer mit dem passenden Recht schaltet
     ihn ein. Dann erzeugt jeder Sender seinen Schlüssel selbst, der Server
     kann nicht mehr mithören. Es gibt keinen „Chef“ (Torsten: „PERFEKT“).
4. Eigenes UDP-Protokoll, Rückfall über die Steuerverbindung, wenn UDP
   gesperrt ist.
5. Mikro-Einstellungen, PTT-Taste, Stummschalten, Funkeffekt, Lautstärke pro
   Person und Overlay gelten im Server-Funk genauso wie im Mesh. Ein Mikro,
   eine Einstellung.
6. **Im Server-Funk wird nur mit PTT gesendet** (Torsten, 2026-12-21: „PTT
   aktivieren, kann die App auch schon“). Kein offenes Mikro, keine
   Sprach-Erkennung.
7. **Messlatte** (Torsten bestätigt): 100 simulierte Teilnehmer in einem Kanal
   senden alle gleichzeitig, jeder empfängt alle 99 anderen ohne Aussetzer.
   Gemessen auf LXC 115. Reicht dessen Hardware oder Leitung nicht, nennt die
   Doku die nötige Hardware.

## Nicht-Ziele

- Flüstern, Ziel-Listen, Channel Commander (Teil 3). Das Paketformat trägt die
  Ziel-Nummer schon, sie ist in Teil 2 immer „mein Kanal“.
- Fremde stummschalten, kicken, bannen, volle Rollen (Teil 6). In Teil 2 gibt
  es weiter nur Besitzer und Mitglied.
- Funk auf Mobilgeräten. Der Server-Modus bleibt wie in Teil 1 Desktop.
- Einstellbare Bitrate pro Kanal, Aufnahme, Video, Echo-Unterdrückung.
- Offenes Mikro und Sprachaktivierung im Server-Funk.
- Stream-Deck-/Steuer-API-Befehle für Kanalwechsel auf Servern. Stummschalten
  über die Steuer-API wirkt aber auch im Server-Funk.
- Änderungen am Mesh-Verhalten oder am Mesh-Protokoll.

## Anti-Ziele

- Ein Kanal im verschlüsselten Modus, den der Server doch entschlüsseln kann.
- Ein Client, der den Modus nicht anzeigt oder einen Wechsel verschweigt.
- UI oder Doku, die Funk pauschal „Ende-zu-Ende verschlüsselt“ nennt. Richtig
  ist: „kann pro Kanal Ende-zu-Ende geschaltet werden“.
- Ein Sprecher-Deckel durch die Hintertür (z. B. „nur die lautesten“).
- Ein Server, der UDP-Pakete an Adressen schickt, die sich nicht ausgewiesen
  haben (Verstärker für Angriffe).
- Zwei Audiostrecken im Client, die sich um Mikro und Lautsprecher streiten.

## Rahmenbedingungen

- Regeln aus Teil 1 gelten weiter: kein `#[serde(default)]` auf Wire-Typen,
  exakte Versionsprüfung, alte Clients werden nicht unterstützt, Code und
  Kommentare Englisch, Nutzertexte Deutsch, nichts darf wie Discord aussehen.
- `SINGULARITY_PROTOCOL_VERSION` steigt auf **2**. Das Mesh-Protokoll bleibt 3.
- Lokales Windows-`cargo` geht nicht; alles über Docker (`subraum-test`),
  Windows-Build nur in CI.
- LXC 115 hängt hinter nginx-SNI auf LXC 101, das nur TCP durchreicht. UDP
  braucht eine DNAT-Regel auf dem Proxmox-Host. Das ist eine Änderung an
  Produktion außerhalb von LXC 115 und wird vorher angekündigt.
- Hinter einem Reverse-Proxy kommt UDP nie beim Proxy vorbei: Betreiber müssen
  den UDP-Port direkt veröffentlichen.

## Ansätze

### Schlüssel

- **A, gewählt (Torsten):** Zwei Modi. Standard: Server gibt Schlüssel aus.
  Verschlüsselt: jeder Sender verteilt seinen eigenen Schlüssel. In beiden
  Modi versiegelt der Client einmal und der Server kopiert ungeöffnet. Ein
  Datenweg, der Server rechnet nie pro Paket und Hörer.
- B: Immer Ende-zu-Ende mit Sender-Schlüsseln. War der ursprüngliche Plan.
  Verworfen von Torsten zugunsten des einfacheren Standards.
- C: Server versiegelt pro Hörer neu (TeamSpeak/Mumble). Verworfen: rund
  500.000 Versiegelungen pro Sekunde im schlimmsten Fall, und kein Weg zum
  verschlüsselten Modus ohne zweiten Datenweg.
- D: Ein Kanal-Schlüssel, den ein „Chef“ verteilt (wie im Mesh). Verworfen:
  Fällt der Chef aus, bekommt niemand Neues einen Schlüssel; im Mesh schon
  zweimal Fehlerursache. Flüstern bräuchte ohnehin Sender-Schlüssel.

### Rückfall bei gesperrtem UDP

- **A, gewählt (Claude):** Ton als Binär-Frames über den bestehenden
  WebSocket. Kein weiterer Port, geht durch jeden Proxy.
- B: Eigener TCP-Port. Verworfen: ein Port mehr für Betreiber, wird in
  gesperrten Netzen meist mit gesperrt.

### Audiostrecke im Client

- **A, gewählt (Claude):** Die Strecke in `companion-core` (Geräte, Opus,
  Mixer) wird als eigenständiges Stück freigelegt; Mesh und Server-Funk hängen
  beide daran. `audio.rs` ist dafür schon fast fertig: `encode_loop` gibt
  Opus-Frames in einen Kanal, `decode_loop` nimmt `(Sprecher, Frame)` aus
  einem Kanal.
- B: Kopie für den Server-Funk. Verworfen: doppelte Pflege, zwei
  Geräte-Zugriffe.

## Entwurf

### Was der Nutzer sieht

```
┌ Reiter: [ Mesh ] [ Raumdock ● ] [ + ]
│
│  ALLGEMEIN
│  ┌───────────────────────────────────────────────┐
│  │ FUNK  Lagezentrum                          3  │
│  │   ▸ Deimos        ◉ spricht                   │
│  │   ▸ Kira          ⊘ Mikro aus                 │
│  │   ▸ Vex                                       │
│  ├───────────────────────────────────────────────┤
│  │ FUNK  E2E  Stab                            0  │
│  └───────────────────────────────────────────────┘
│
│  ┌ Im Funk: Lagezentrum · UDP ────────────────────┐
│  │ [ Mikro stumm ]  [ Ton aus ]      [ Verlassen ]│
│  └────────────────────────────────────────────────┘
```

- Klick auf eine Funk-Zeile betritt den Kanal. Wer schon in einem anderen
  Kanal desselben Servers steht, wechselt.
- Unter jedem Funk-Kanal stehen die Leute darin. Das sehen **alle Mitglieder**
  des Servers, auch die außerhalb des Kanals (wie TeamSpeak).
- Wer gerade spricht, erkennt nur, wer im selben Kanal steht: Der Client
  leitet das aus ankommenden Frames ab, der Server meldet es nicht herum.
- Schild `E2E` neben `FUNK`, wenn der Kanal im verschlüsselten Modus ist.
  Schaltet jemand um, sehen alle im Kanal eine Zeile mit dem Namen:
  „Kira hat den verschlüsselten Modus ausgeschaltet. Der Server kann diesen
  Kanal jetzt mithören.“ Beim Einschalten sinngemäß umgekehrt.
- Leiste „Im Funk“ unten zeigt Kanal, Transportweg (`UDP` oder `Rückfall`),
  Mikro stumm, Ton aus, Verlassen.
- Kann der Client die Stimme einer Person nicht öffnen (Schlüssel fehlt),
  steht das an der Person („Schlüssel fehlt“), statt dass sie still stumm ist.
- Kommen Frames merklich nicht an (Leitung zu schwach), steht in der Leiste
  „Leitung reicht nicht, Stimmen setzen aus“.
- Lautstärke pro Person über das Kontextmenü der Person.
- **Funk gibt es nur auf einem Server und nicht neben einem Mesh-Raum**
  (Dach-Entwurf). Wer im Mesh-Raum ist und einen Funk-Kanal anklickt, wird
  gefragt, ob er den Mesh-Raum verlassen will, und umgekehrt. Betritt man auf
  Server B einen Kanal, verlässt man den auf Server A ohne Rückfrage.
- Nach Verbindungsabbruch und Wiederverbinden betritt der Client denselben
  Kanal wieder. Nach App-Neustart nicht (Claude).

### Rechte

- `JOIN` zum Betreten, `SPEAK` zum Senden. Wer `SPEAK` nicht hat, dessen
  Frames verwirft der Server.
- `MEMBER_DEFAULT` enthält heute nur `SEE_CHANNEL | JOIN`. Es bekommt `SPEAK`
  dazu; eine Migration ergänzt das Bit in der gespeicherten Mitglieder-Rolle
  (Claude: sonst könnte in Teil 2 nur der Besitzer reden).
- Neues Recht `MANAGE_VOICE_ENCRYPTION = 1 << 15`, `ALL` wächst auf 16 Bit.
  Bis Teil 6 hat es damit nur der Besitzer. Die Besitzer-Rolle ist mit
  `perms = 32767` gespeichert: Die Migration setzt dort Bit 15, sonst kann
  niemand den Modus schalten.
- Obergrenze pro Kanal: `VOICE_CHANNEL_MAX`, Standard 100. Ist der Kanal voll,
  wird der Beitritt mit `channel-full` abgelehnt (Claude).

### Steuerung über den WebSocket

Neue Nachrichten (Namen sind Vorschlag, Bedeutung ist bindend):

| Richtung | Nachricht | Zweck |
| --- | --- | --- |
| C→S | `VoiceJoin { channel_id }` | Kanal betreten oder wechseln |
| C→S | `VoiceLeave` | Kanal verlassen |
| C→S | `VoiceSetState { muted, deafened }` | eigener Zustand für die Anzeige |
| C→S | `SetVoiceEncryption { channel_id, on }` | Modus schalten |
| C→S | `VoiceKeys { epoch, keys: [{ to, … }] }` | Sender-Schlüssel an Hörer (nur E2E) |
| C→S | `VoiceKeyRequest { from }` | fehlenden Schlüssel nachfordern |
| S→C | `VoiceJoined { req, session, peers, secret? }` | Sitzungsdaten, wer drin ist |
| S→C | `VoiceState { user_id, channel_id?, muted, deafened }` | an alle Mitglieder |
| S→C | `VoicePeer { user_id, index, joined }` | an den Kanal: jemand kam oder ging |
| S→C | `VoiceSecret { epoch, secret }` | neuer Server-Schlüssel (nur Standard) |
| S→C | `VoiceKey { from, epoch, … }` | weitergereichter Sender-Schlüssel |
| S→C | `VoiceKeyRequested { by }` | jemand braucht meinen Schlüssel |

- `Channel` bekommt das Feld `e2e: bool` (gespeichert, Migration, Standard
  `false`). `Snapshot` bekommt `voice: Vec<…>` mit dem Funk-Zustand aller.
- **Eine Funk-Sitzung gilt für genau ein Betreten.** Jedes `VoiceJoin`
  (auch Kanalwechsel und Wiederbetreten nach Abbruch) erzeugt eine neue:
  neue zufällige Sitzungs-ID, neue Sitzungsschlüssel, Zähler ab 0, neue
  Sprecher-Nummer. Nichts davon wird je wiederverwendet.
- `session` enthält: Sitzungs-ID, Sitzungsschlüssel (zufällig, **getrennt je
  Richtung**), UDP-Port, die eigene **Sprecher-Nummer** im Kanal (kurze Zahl
  statt UUID in jedem Paket) und zu jedem anderen im Kanal: Nummer, Nutzer,
  dessen Sitzungs-ID und dessen signierten Sitzungs-KEM-Schlüssel (siehe
  Schlüssel). Listen, die größer als ein WebSocket-Frame würden, werden
  gestückelt.
- Endet der WebSocket, endet die Funk-Sitzung.
- Schlüssel- und Steuernachrichten gehen nie über den begrenzten
  Ton-Ausgangspuffer und werden nie verworfen.

### Schlüssel

Gemeinsam für beide Modi:

- Versiegelt wird jeder Opus-Frame einmal mit ChaCha20-Poly1305. Schlüssel:
  der Sende-Schlüssel dieses Senders für die aktuelle **Epoche**. Nonce: der
  Frame-Zähler des Senders (steigt streng, beginnt je Epoche bei 0).
- **Ein Sende-Schlüssel wird nie zweimal mit demselben Zähler benutzt:**
  Jeder Schlüssel gehört zu genau einer Funk-Sitzung des Senders und einer
  Epoche darin. Betritt jemand neu, hat er neue Schlüssel.
- Die **Epoche zählt pro Sender** und steigt innerhalb seiner Funk-Sitzung
  streng. Ein Empfänger nimmt von einem Sender nie einen Schlüssel an, dessen
  Epoche nicht höher ist als die höchste, die er aus dieser Sitzung des
  Senders kennt.
- In den geschützten Zusatzdaten stehen Kanal-ID, Nutzer-ID und Sitzungs-ID
  des Senders und die Epoche. Damit kann kein Außenstehender und nicht der
  Server allein einen Frame einem anderen Sprecher, Kanal oder einer früheren
  Sitzung unterschieben.
- **Wiederholungsschutz am Frame selbst:** Der Empfänger führt je Sender und
  Epoche ein Fenster über die Frame-Zähler und verwirft Doppelte und zu Alte.
  Der Sortierpuffer allein genügt dafür nicht.
- Empfänger behalten den Schlüssel der vorigen Epoche noch 5 Sekunden.

**Standard-Modus:**

- Der Server erzeugt je Kanal und Epoche ein Geheimnis und schickt es über
  den WebSocket an alle im Kanal. Sende-Schlüssel eines Senders =
  HKDF(Geheimnis, Nutzer-ID, Sitzungs-ID des Senders). Die Sitzungs-ID ist
  Pflicht: Ohne sie hätte, wer nach einem Abbruch wieder betritt, denselben
  Schlüssel und finge wieder bei Zähler 0 an. Kein Austausch zwischen
  Clients, Betreten sofort.
- Der Server erneuert das Geheimnis, wenn jemand den Kanal verlässt,
  gebündelt (höchstens alle paar Sekunden). So kann ein Ausgetretener
  mitgeschnittenen Verkehr nicht weiter öffnen.

**Verschlüsselter Modus:**

- **Sitzungs-KEM-Schlüssel:** Beim Betreten erzeugt jeder Client ein frisches
  KEM-Schlüsselpaar (X25519 + ML-KEM-768) nur für diese Funk-Sitzung,
  signiert den öffentlichen Teil zusammen mit Kanal-ID und Sitzungs-ID mit
  seinem Ed25519-Identitätsschlüssel und gibt ihn über den Server bekannt.
  Empfänger prüfen die Signatur gegen den Identitätsschlüssel aus der
  Mitgliederliste. Der private Teil wird beim Verlassen gelöscht. Folge: Wer
  später eine Identitätsdatei erbeutet, kann mitgeschnittene Schlüssel von
  früher nicht öffnen, und eine alte Schlüsselnachricht passt zu keiner
  späteren Sitzung.
- Jeder Sender erzeugt einen zufälligen 32-Byte-Sende-Schlüssel und schickt
  ihn an jeden anderen im Kanal, versiegelt an dessen Sitzungs-KEM-Schlüssel.
  Der Server reicht nur weiter.
- Pro Paar wird der teure KEM-Schritt einmal je Funk-Sitzung gemacht; spätere
  Schlüssel desselben Paars gehen symmetrisch verpackt. Der Paar-Schlüssel
  wird aus dem KEM-Ergebnis **und beiden Sitzungs-IDs** abgeleitet.
- **Jede Schlüsselnachricht ist mit dem Ed25519-Identitätsschlüssel des
  Senders signiert**, über Kanal, beide Sitzungs-IDs, Epoche und Inhalt.
  Sonst könnte der Server einen eigenen Schlüssel als „von Kira“ ausgeben.
- **Kommt jemand dazu, sieht er nichts von vorher:** Jeder Anwesende dreht
  seinen Sende-Schlüssel einen Schritt weiter (neuer Schlüssel = Hash des
  alten, Epoche + 1) und schickt nur dem Neuen den neuen Schlüssel. Die
  anderen Hörer rechnen den Schritt selbst nach, ohne Nachricht; der Frame
  trägt die Epoche. Ohne das könnte ein Betreiber einen Abend mitschneiden,
  kurz ein Geistmitglied einschleusen und alles seit dem letzten Wechsel
  öffnen.
- **Geht jemand:** Jeder verbleibende Sender erzeugt einen frischen
  Zufallsschlüssel (nicht nur einen Hash-Schritt, den der Gegangene
  nachrechnen könnte), gebündelt (ca. 2 Sekunden warten, dann einmal),
  verteilt ihn an alle und sendet kurz danach damit.
- Große Verteilungen werden gestückelt (heute höchstens 64 KiB je
  WebSocket-Frame; ein Neuer im 100er-Kanal verschickt mehr). Betreten nach
  einem Server-Neustart darf im vollen Kanal einige Sekunden dauern.
- Fehlt einem Hörer nach 3 Sekunden der Schlüssel eines Sprechers, fordert er
  ihn nach und zeigt solange „Schlüssel fehlt“.
- Im verschlüsselten Modus **nimmt der Client nie ein Server-Geheimnis an**.
  Der Modus kommt aus `Channel.e2e`; ein Wechsel ist immer sichtbar.

**Umschalten:** Epochenwechsel in beide Richtungen. Beim Einschalten löscht
der Client das Server-Geheimnis und verteilt eigene Schlüssel; bis sie da
sind, ist es kurz still (unter einer Sekunde erwartet). Beim Ausschalten gibt
der Server ein Geheimnis aus.

**Bekannte Grenzen** (gehören in die Betreiber- und Nutzer-Doku):

- Ein böswilliger Betreiber kann den Modus ausschalten. Das ist für alle im
  Kanal sichtbar, aber nicht verhinderbar.
- Ein böswilliger Betreiber kann ein Geistmitglied einschleusen, das dann
  Schlüssel bekommt. Es steht sichtbar im Kanal; Fingerabdrücke sind prüfbar
  (Dach-Entwurf).
- Der Server sieht immer, wer wann in welchem Kanal sendet und wie viel.
- Jeder Hörer kennt den Sende-Schlüssel jedes Sprechers. Ein Mitglied des
  Kanals kann deshalb, **zusammen mit dem Server**, Frames im Namen eines
  anderen Sprechers erzeugen. Das zu verhindern hieße, jeden Frame einzeln zu
  signieren; das ist für Sprache zu teuer und wird bewusst nicht gemacht
  (Claude). Mithören bleibt davon unberührt unmöglich.
- Der Server kann Schlüsselnachrichten zurückhalten. Das macht Stimmen
  stumm („Schlüssel fehlt“), öffnet aber nichts.

### Transport

**UDP-Sitzung:**

- Der Client öffnet einen UDP-Socket zum Host der Server-URL und dem Port aus
  `VoiceJoined` und schickt Probe-Pakete.
- **Adressprüfung vor jedem Ton:** Ein gültiges Paket beweist nur den Besitz
  des Schlüssels, nicht den der Absender-Adresse (ein Mitglied könnte die
  Adresse eines Opfers fälschen und ihm den ganzen Kanal schicken lassen).
  Der Server antwortet einer neuen Adresse deshalb nur mit einem kleinen
  Prüfwert, nicht größer als die Probe, und sendet Ton erst dorthin, wenn der
  Client den Prüfwert von dieser Adresse zurückgeschickt hat. Dasselbe gilt
  bei jedem Adresswechsel (NAT, WLAN → LAN): Bis die neue Adresse bestätigt
  ist, geht der Ton weiter an die alte.
- Jedes Datagramm in beide Richtungen: Sitzungs-ID im Klartext, Zähler, dann
  alles Weitere mit ChaCha20-Poly1305 geschützt. **Je Richtung ein eigener
  Schlüssel** (beide Zähler beginnen bei 0; mit einem gemeinsamen Schlüssel
  träfen sich die Nonces). Der Zähler ist die Nonce; der Empfänger führt ein
  Wiederholungs-Fenster. Das schützt Kopf und Verkehrsdaten vor Dritten und
  verhindert gefälschte Pakete. Am versiegelten Ton ändert der Server nichts.
- Lebenszeichen alle paar Sekunden hält NAT-Einträge offen.

**Client → Server, ein Frame pro Datagramm:** Ziel-Nummer (Teil 2: immer 0 =
mein Kanal), Epoche, Frame-Zähler, versiegelter Opus-Frame.

**Server → Client, gebündelt:** Der Server sammelt pro Hörer die Frames aller
Sprecher und schickt alle 10 ms so wenige Datagramme wie möglich (bis ca.
1200 Byte je Datagramm). Eintrag je Frame: Sprecher-Nummer, Epoche,
Frame-Zähler, Länge, versiegelter Frame. Im schlimmsten Fall (99 Sprecher)
werden so aus 99 Paketen pro 20 ms einige wenige.

**Rückfall:** Kommt binnen 2 Sekunden keine Antwort auf die Proben, läuft der
Ton als Binär-Frames über den WebSocket, gleiche Inhalte ohne die äußere
Schutzschicht (TLS schützt schon). Der Client probiert UDP im Hintergrund
weiter und wechselt zurück, sobald es geht. Die Leiste zeigt den Weg an.
Der Server verwirft Binär-Frames heute (`ws.rs`); der Leser wird dafür
erweitert.

**Schutz des Servers:**

- Pro Sender höchstens 60 Frames pro Sekunde und eine Höchstlänge je Frame;
  alles darüber wird verworfen.
- Frames von jemandem ohne `SPEAK`, außerhalb eines Kanals oder mit
  unbekannter Sitzung werden verworfen, ohne Antwort.
- Ausgangspuffer pro Hörer sind begrenzt; läuft einer voll, fallen die
  ältesten Frames weg. Das gilt auch für den Rückfall über den WebSocket (der
  in Teil 1 zurückgestellte Punkt „Ausgangspuffer begrenzen“ wird hier
  erledigt).

### Last senken, ohne jemanden abzuschneiden

- **Wer schweigt, sendet nichts.** Im Server-Funk wird nur gesendet, solange
  PTT gehalten oder eingerastet ist (globale Taste unter Windows, Knopf in
  der App überall; beides gibt es schon). Offenes Mikro gibt es im
  Server-Funk nicht: Steht die App auf offenem Mikro, sendet sie im
  Server-Funk trotzdem nur bei PTT und sagt das beim Betreten einmal an. Die
  Einstellung für das Mesh bleibt unberührt. Eine Sprach-Erkennung wird
  **nicht** gebaut (Torsten). Zusätzlich bleibt die vorhandene
  Stille-Schwelle (`dtx`) bei gehaltener Taste an, damit eine eingerastete
  Taste in Sprechpausen nichts sendet.
- **Bitrate nach Lage:** Der sendende Client wählt die Opus-Bitrate danach,
  wie viele Sprecher er gerade im Kanal hört: bis 4 gleichzeitig 32 kbit/s,
  bis 16 dann 24 kbit/s, darüber 16 kbit/s (Claude; Werte sind Startwerte,
  die Lastmessung darf sie korrigieren).
- **Bündeln** (siehe Transport).
- Erwartete Größenordnung im schlimmsten Fall (100 von 100 senden): rund
  2,5–4 Mbit/s Download pro Hörer, rund 250–400 Mbit/s ausgehend am Server.
  Realistisch reden 1–5 Leute: 50–200 kbit/s pro Hörer.

### Empfang im Client

- Pro Sprecher ein kleiner Sortierpuffer: Frames kommen über UDP verdreht
  oder gar nicht an. Verdrehte werden bis ca. 60 ms einsortiert, fehlende
  durch die Verlustverdeckung von Opus überbrückt.
- Danach geht es in die vorhandene Strecke: Dekodieren pro Sprecher, Mixer,
  Funkeffekt, Lautstärke pro Person.
- Der Client zählt fehlende Frames; über einer Schwelle erscheint der Hinweis
  „Leitung reicht nicht“.

### Aufbau im Code

- **`crates/singularity-protocol`:** neue Nachrichten, `Channel.e2e`,
  Funk-Zustand im `Snapshot`, neues Recht, Version 2, und die reinen Regeln
  des Funk-Wire-Formats (Datagramm packen/entpacken, Bündel, Nonce- und
  Zusatzdaten-Aufbau), damit Server, Client und Lastwerkzeug dieselben
  Funktionen benutzen.
- **`server/singularity`:** neues Modul für den Funk-Router: UDP-Socket,
  Sitzungstabelle, Kanal-Belegung, Bündeln pro Hörer, Begrenzungen. Migration
  für `e2e` und das `SPEAK`-Bit. Kanal-Belegung lebt nur im Speicher; nach
  einem Neustart ist niemand im Funk.
- **`apps/companion-core`:** Die Audiostrecke wird aus `Engine` gelöst und
  bekommt eine Schnittstelle „Opus-Frames raus, `(Sprecher, Frame)` rein“,
  die ohne Mesh läuft. Heute gehören Geräte, Sende-Zustand (PTT, stumm), DSP,
  Funkeffekt, Lautstärken und Signaltöne der `Engine`, und die gibt es erst
  nach dem Verbinden mit einem Mesh-Raum. Diese Dinge wandern in ein eigenes
  Stück, das die App-Schicht besitzt und das Mesh oder Server-Funk leihweise
  bekommt; die Einstellungen daran gelten für beide. `Engine` benutzt es
  weiter. Verhalten des Mesh ändert sich nicht; seine 211 Tests und
  `e2e/run.sh` (echtes 3-Client-Mesh) sind die Absicherung.
- **Overlay und Steuer-API** bekommen im Server-Funk dieselben Ereignisse
  wie im Mesh (wer ist da, wer spricht, bin ich stumm); die App-Schicht
  übersetzt die Funk-Ereignisse in diese Form.
- **`apps/singularity-client`:** neues Funk-Modul: UDP-Sitzung, Rückfall,
  Schlüssel beider Modi, Sortierpuffer, Zustände. Es kennt keine Audiogeräte;
  seine Schnittstelle sind Opus-Frames. `Manager` bekommt Betreten, Verlassen,
  Zustand setzen, Modus schalten und meldet Funk-Ereignisse.
- **`apps/companion/src-tauri`:** verbindet Funk-Modul und Audiostrecke,
  sorgt dafür, dass nur Mesh **oder** Server-Funk die Strecke hat, neue
  `sg_*`-Befehle mit Prüfung an der IPC-Grenze.
- **Oberfläche:** Funk-Zeilen mit Belegung, Leiste „Im Funk“, Schild `E2E`,
  Modus-Schalter im Kanal-Menü, Meldungen. Reine Logik in
  `src/lib/singularity.ts` mit Tests.
- **`sg-load`:** neues kopfloses Programm im Client-Crate. Simuliert N
  Teilnehmer in einem Prozess mit echter Verschlüsselung und echten
  Paketgrößen, ohne Audiogeräte; misst pro Hörer Verlust, Verzögerung und
  Schwankung.

### Messung

- Bestanden heißt: 100 Teilnehmer, alle senden 50 Frames/s über 5 Minuten,
  jeder Hörer bekommt mindestens 99,5 % aller Frames, die vom Server
  hinzugefügte Verzögerung liegt im 99. Perzentil unter 40 ms. In beiden
  Modi.
- Gemessen wird gegen den Server auf LXC 115 von einem **zweiten Container
  auf demselben Proxmox-Host** (Claude): Von einem Heim-Anschluss aus wären
  rund 400 Mbit/s Download nötig, das misst die Leitung des Testers statt den
  Server. Der zweite Container wird vorher angekündigt und danach entfernt.
- Zusätzlich ein kleiner Lauf über das echte Internet (ca. 10 Teilnehmer vom
  Entwicklungsrechner), um Weiterleitung, NAT und Rückfall zu prüfen.
- Ergebnis kommt in `deploy/singularity/README.md`: gemessene Hardware,
  CPU-Last, Pakete und Bandbreite, und was bei weniger Hardware zu erwarten
  ist. Wird die Messlatte auf LXC 115 nicht erreicht, wird zuerst der Server
  verbessert (z. B. gebündelte Systemaufrufe); bleibt es dabei, nennt die
  Doku ehrlich die nötige Hardware.

### Betrieb

- Der Container veröffentlicht zusätzlich den UDP-Port (`VOICE_PORT`, in
  Teil 1 schon als Einstellung vorhanden). Compose-Dateien, `.env.example`
  und README werden ergänzt. Ist der Port nach außen ein anderer als im
  Container, gibt eine neue Einstellung den öffentlichen Port an.
- LXC 115: UDP-DNAT auf dem Proxmox-Host auf `10.10.10.115`. Dabei auch die
  in Teil 1 offene Frage, dass der Server alle Nutzer unter einer Adresse
  sieht: für UDP entfällt sie durch die direkte Weiterleitung; für TCP bleibt
  sie, solange nginx davor steht (Folgepunkt, nicht Teil 2).

### Tests

- Reine Regeln (Wire-Format, Bündeln, Schlüsselableitung, Sortierpuffer,
  Begrenzungen) als Unit-Tests in ihren Modulen.
- Server-Tests über echte Sockets auf Loopback: Betreten, Wechseln,
  Verlassen, Frames kommen nur im eigenen Kanal an, ohne `SPEAK` kommt nichts
  durch, unbekannte Sitzung bekommt keine Antwort, Adresswechsel, voller
  Kanal.
- Pflichtfälle für den verschlüsselten Modus: Der Server-Prozess kann einen
  mitgeschnittenen Frame nachweislich nicht öffnen; eine vom Server
  gefälschte Schlüsselnachricht wird abgelehnt; ein Ausgetretener kann Frames
  der nächsten Epoche nicht öffnen; ein Client im verschlüsselten Modus lehnt
  ein Server-Geheimnis ab; wer neu betritt, kann Frames von vor seinem
  Betreten nicht öffnen; eine Schlüsselnachricht aus einer früheren Sitzung
  oder mit niedrigerer Epoche wird abgelehnt; ein wiederholter Frame wird
  verworfen; Wiederbetreten im Standard-Modus ergibt einen anderen
  Sende-Schlüssel; an eine unbestätigte Adresse geht kein Ton.
- `e2e/singularity.sh` wird erweitert: zwei kopflose Clients tauschen in
  beiden Modi Frames, einmal über UDP, einmal mit gesperrtem UDP über den
  Rückfall.
- `e2e/run.sh` und `e2e/desktop.sh` müssen nach dem Umbau der Audiostrecke
  unverändert bestehen.
- Echter Ton zwischen zwei Menschen lässt sich nur von Hand prüfen
  (Windows-Build aus CI gegen `singularity.raumdock.org`). Prüfliste dafür
  gehört zum Plan.

## Texte, die sich ändern müssen

- `CHANGELOG.md` unter „Unveröffentlicht“ sagt „Funk wird Ende-zu-Ende
  verschlüsselt“. Neu: Standard ist für den Betreiber mithörbar; pro Kanal
  lässt sich ein verschlüsselter Modus einschalten, in dem der Server nicht
  mithören kann.
- `README.md`, `deploy/singularity/README.md`: ebenso, plus UDP-Port.
- Dach-Entwurf: Abschnitt Verschlüsselung und Anti-Ziel sind angepasst
  (2026-12-21).

## Dem Erbauer überlassen

- Genaue Byte-Aufteilung der Datagramme und Feldbreiten, solange die oben
  genannten Felder und Schutzregeln erfüllt sind.
- Aufteilung des Funk-Routers in Tasks und Sperren; ob gebündelte
  Systemaufrufe (`sendmmsg`) nötig sind, entscheidet die Messung.
- Wie die verlorene-Frame-Markierung in die Dekodier-Schleife gelangt.
- Schwellen für „Leitung reicht nicht“ und die Wartezeiten beim
  Schlüsselwechsel, innerhalb der genannten Größenordnungen.
- Namen der Nachrichten und Befehle.
