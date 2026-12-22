# SubraumSingularity Teil 3 — Flüstern und Channel Commander

Stand: 2026-12-22 · Größe: Projekt · Dach-Entwurf:
`2026-12-21-singularity-overview-design.md` · Vorgänger: Teil 2 (Funk),
auf `main` seit `95da41d`, Entwurf `2026-12-21-singularity-2-funk-design.md`.

## Absicht

Teil 2 kennt genau ein Ziel für die eigene Stimme: den Kanal, in dem man
steht. Für einen Raid oder eine Flottenoperation reicht das nicht. Die Leute
sitzen nach Staffeln in getrennten Kanälen und sollen dort unter sich bleiben,
aber:

- die Leitung muss zu allen oder zu ausgewählten Staffeln sprechen können,
  ohne den Kanal zu wechseln (Torsten: WoW-Raid, 40 Leute in mehreren
  Kanälen; Star Citizen, Staffeln, Kampfschiffe, Bodentruppen);
- die Staffelführer müssen sich untereinander absprechen können, ohne dass
  ihre Staffeln das hören.

Teil 3 baut dafür zwei Dinge auf den Funk von Teil 2: **Flüster-Listen** und
den **Führungskreis der Channel Commander**.

## Ziele

1. **Flüster-Listen** (Torsten): Ich lege benannte Listen an. Eine Liste
   enthält Kanäle und/oder einzelne Personen. Jede Liste hat eine eigene
   Taste. Solange ich die Taste halte, hören mich genau die Leute der Liste.
   Höchstens 8 Listen pro Server.
2. **Channel Commander** (Torsten): ein zeitweiliger Status, höchstens einer
   pro Funk-Kanal. Alle Commander bilden den Führungskreis; mit der
   Commander-Taste spricht ein Commander zu den anderen Commandern, und nur
   zu ihnen.
3. **Commander werden** (Torsten, Variante c): Wer das Recht hat, nimmt sich
   den Status im eigenen Kanal selbst, wenn der Platz frei ist. Wer das Recht
   „Commander vergeben“ hat, kann den Status jemandem geben, umhängen oder
   entziehen.
4. **Geflüstertes ist immer Ende-zu-Ende verschlüsselt** (Torsten, Weg 1),
   unabhängig vom Modus der beteiligten Kanäle. Der Server sieht, wer wem
   flüstert, nie was.
5. Wer angeflüstert wird, hört das zusätzlich zum eigenen Kanal und sieht,
   wer flüstert und auf welchem Weg (direkt, Durchsage in den Kanal,
   Führungskreis).
6. Jeder darf jeden direkt anflüstern; der Empfänger kann einzelne Leute
   blocken (Dach-Entwurf).

## Nicht-Ziele

- Flüstern über Servergrenzen (verworfen, Dach-Entwurf; nicht wieder
  aufmachen).
- Flüstern an Leute, die in keinem Funk-Kanal dieses Servers stehen, und
  Flüstern, während man selbst in keinem steht.
- Flüstern im Mesh. Mesh-Verhalten und Mesh-Protokoll ändern sich nicht.
- Listen, die der Server speichert oder die man mit anderen teilt.
- „Antworten“-Taste (an den zurückflüstern, der mich zuletzt angeflüstert
  hat). Sinnvoller Folgepunkt, nicht Teil 3.
- Stream-Deck- und Steuer-API-Befehle für Flüster-Tasten. Folgepunkt.
- Den eigenen Kanal automatisch leiser stellen, während Geflüstertes ankommt.
- Volle Rollenverwaltung und Rechte-Ausnahmen pro Kanal (Teil 6).
- Offenes Mikro, Sprachaktivierung, Sprecher-Deckel: bleiben ausgeschlossen.

## Anti-Ziele

- Geflüstertes, das der Server öffnen kann, oder ein Client, der einen
  Flüster-Frame annimmt, der nicht mit einem Sender-Schlüssel versiegelt ist.
- Jemand hört mein Flüstern, ohne dass mein Client ihn mir als Empfänger
  zeigen kann.
- Jemand wird angeflüstert, ohne zu sehen, von wem und auf welchem Weg.
- Zwei Commander in einem Kanal.
- Ein Flüster-Weg, über den ein Mitglied den Server viel Ton an Leute
  schicken lässt, die das nicht abstellen können und für die er kein Recht
  hat (Belästigung, Bandbreite).
- Texte, die behaupten, Funk insgesamt sei Ende-zu-Ende verschlüsselt. Für
  Flüstern stimmt es immer, für Kanäle weiter nur im verschlüsselten Modus.

## Rahmenbedingungen

- Alle Regeln aus Teil 1 und 2 gelten weiter, ausdrücklich: kein
  `#[serde(default)]` auf Wire-Typen, exakte Versionsprüfung, alte Clients
  werden nicht unterstützt; nur Sprechtaste; keine Sprecher-Obergrenze; der
  Server schickt Ton nur an bestätigte UDP-Adressen; ein Sende-Schlüssel wird
  nie zweimal mit demselben Zähler benutzt; ein Client im verschlüsselten
  Kanal nimmt nie ein Server-Geheimnis an; die Schlüssel eines Mitglieds
  ändern sich innerhalb einer Verbindung nie; der Client zeigt jeden, den
  sein Funk-Kern als Empfänger behandelt.
- `SINGULARITY_PROTOCOL_VERSION` steigt auf **3**. Das Mesh-Protokoll bleibt 3
  (zufällig dieselbe Zahl, unabhängig).
- Code und Kommentare Englisch, Nutzertexte Deutsch, nichts darf wie Discord
  aussehen.
- Lokales Windows-`cargo` geht nicht; alles über Docker, Windows-Build in CI.
- Globale Tasten gibt es nur unter Windows (Raw Input); überall sonst müssen
  Knöpfe in der App dasselbe leisten.

## Ansätze

### Schutz des Geflüsterten

- **1, gewählt (Torsten):** Immer Ende-zu-Ende. Jede Liste und der
  Führungskreis bekommen vom Sender einen eigenen Schlüssel, vorab versiegelt
  an genau die Empfänger. Ein Verfahren, eine Aussage. Preis: der Sender
  verteilt Schlüssel an alle Empfänger; wer neu dazukommt, hört nach
  Bruchteilen einer Sekunde statt sofort.
- 2: Flüstern erbt den Modus des Zielkanals. Verworfen: gemischte Listen
  bräuchten zwei Versiegelungen pro Frame, zwei Verfahren, und die Oberfläche
  müsste pro Liste erklären, welcher Teil mithörbar ist.
- 3: Immer mit Server-Schlüssel. Verworfen: mischt Leuten in einem
  verschlüsselten Kanal mithörbaren Ton dazu.

### Wer löst eine Liste in Empfänger auf?

- **A, gewählt (Claude):** Der Client meldet seine Listen beim Server an
  (Kanäle und Personen). Der Server hält die aktuelle Empfängermenge, prüft
  Rechte und Blocklisten, meldet dem Sender jede Änderung und verteilt Frames
  anhand einer kleinen Ziel-Nummer im Frame. Der Sender verteilt seinen
  Schlüssel an genau die gemeldeten Empfänger.
- B: Der Sender schickt in jedem Frame die Empfänger mit. Verworfen: bei
  100 Empfängern größer als der Ton selbst.
- C: Der Sender schickt jedem Empfänger ein eigenes Paket. Verworfen: bricht
  „einmal versiegeln, einmal senden“.

### Führungskreis

- **A, gewählt (Claude, aus Torstens Beschreibung):** Der Server führt den
  Commander-Status im Speicher und den Führungskreis als festes Ziel. Kreis =
  alle Commander in Kanälen **derselben Kategorie**. So stören sich zwei
  Einsätze auf einem Server nicht.
- B: Führungskreis serverweit. Verworfen: zwei gleichzeitige Events hören
  sich gegenseitig.
- C: Führungskreis als gewöhnliche Liste, die jeder Commander selbst pflegt.
  Verworfen: jeder müsste bei jedem Wechsel nachpflegen.

## Entwurf

### Was der Nutzer sieht

```
EINSATZ  ·  Flottenoperation
┌──────────────────────────────────────────────────┐
│ FUNK  Leitung                                  1 │
│   ▸ Torsten ◆                                    │
│ FUNK  Staffel 1                                3 │
│   ▸ Anna ◆      ◉ spricht                        │
│   ▸ Ben                                          │
│   ▸ Cem                                          │
│ FUNK  E2E  Bodentruppen                        2 │
│   ▸ Finn ◆                                       │
│   ▸ Gül                                          │
└──────────────────────────────────────────────────┘

┌ Im Funk: Leitung · UDP ──────────────────────────┐
│ [ Sprechen ]  [ ◆ Führungskreis ]                │
│ Flüstern:  [ Alle Staffeln · 5 ]  [ Tank-Leads · 2 ]  [ + ]
│ ◂ Anna · Führungskreis                           │
│ [ Mikro stumm ]  [ Ton aus ]        [ Verlassen ]│
└──────────────────────────────────────────────────┘
```

- `◆` neben dem Namen markiert einen Commander. Das sehen alle Mitglieder.
- Kontextmenü am eigenen Namen im Kanal: „Commander werden“ / „Commander
  abgeben“. Mit dem Vergabe-Recht am Namen anderer: „Zum Commander machen“ /
  „Commander entziehen“.
- Die Leiste „Im Funk“ bekommt:
  - den Knopf „Führungskreis“, nur solange ich Commander bin;
  - je Liste einen Halte-Knopf mit Namen und der Zahl der Leute, die mich
    darüber gerade hören können;
  - „+“ öffnet den Listen-Editor.
- **Listen-Editor:** Name, Kanäle (aus dem Kanalbaum ankreuzen), Personen
  (aus der Mitgliederliste), Taste. Unter der Liste steht ausklappbar, wer
  gerade Empfänger ist. Wer Empfänger ist, aber in keinem der gewählten
  Kanäle der Kanalliste steht und nicht als Person gewählt wurde, bekommt das
  Schild „nicht in der Kanalliste“ wie in Teil 2.
- Eine Liste ohne erreichbare Empfänger zeigt „niemand erreichbar“; die Taste
  sendet dann nichts.
- **Beim Senden** zeigt die Leiste das Ziel: „SENDET an Alle Staffeln“ bzw.
  „SENDET an Führungskreis“.
- **Beim Empfangen** zeigt die Leiste (und das Overlay) je Flüsterndem eine
  Zeile, solange Frames ankommen:
  - `◂ Anna · direkt`
  - `◂ Torsten · Durchsage`
  - `◂ Dana · Führungskreis`
- Kann der Client Geflüstertes nicht öffnen: `◂ Anna · Schlüssel fehlt`.
- **Blocken:** Kontextmenü an einer Person: „Flüstern von dieser Person
  blocken“ / „… wieder zulassen“. Gilt nur für direktes Anflüstern.
- Lautstärke pro Person gilt auch für ihr Flüstern.
- Die Fußzeile bzw. Hilfe nennt es genau: „Flüstern kann der Server nicht
  mithören. Er sieht, wer wem flüstert.“

### Verhalten

- **Ein Ziel zur Zeit** (Claude): Solange eine Flüster- oder die
  Commander-Taste gehalten wird, geht meine Stimme **nur** an dieses Ziel,
  nicht in meinen Kanal. Werden mehrere Tasten gehalten, gilt die zuletzt
  gedrückte; lässt man sie los und eine andere ist noch gehalten, gilt
  wieder die. Grund: ein Frame, eine Versiegelung, ein Ziel; und die Staffel
  soll die Absprache der Führer nicht mithören.
- Flüster- und Commander-Tasten sind immer Halte-Tasten. Einrasten
  (Dauersenden) gibt es nur für den eigenen Kanal.
- Stummschalten sperrt auch Flüstern. „Ton aus“ schaltet auch Geflüstertes
  stumm.
- Ohne `SPEAK` kann man auch nicht flüstern.
- **Listen leben im Client**, pro Server, in den lokalen Einstellungen
  (Namen, Kanal-IDs, Nutzer-IDs, Taste). Der Server speichert sie nicht.
  Beim Betreten eines Funk-Kanals und nach jedem Wiederverbinden meldet der
  Client seine Listen neu an. Verweist eine Liste auf einen gelöschten Kanal
  oder ein ausgetretenes Mitglied, bleibt der Eintrag sichtbar als
  „gibt es nicht mehr“ und wird ignoriert.
- **Commander-Status ist flüchtig:** Er endet, wenn ich den Kanal verlasse
  oder wechsle, die Verbindung endet oder der Server neu startet. Nach einem
  Verbindungsabbruch versucht der Client beim Wiederbetreten einmal, den
  Status zurückzuholen; ist der Platz inzwischen belegt, bleibt es dabei und
  die Leiste sagt es.
- Ernennen kann man jeden, der gerade in einem Funk-Kanal steht. Macht man
  jemanden in einem Kanal zum Commander, in dem schon einer
  ist, wechselt der Status (umhängen).

### Rechte

- `WHISPER_CHANNEL` (Bit 11, vorhanden): nötig, um in Kanäle zu flüstern.
- `CHANNEL_COMMANDER` (Bit 12, vorhanden): nötig, um Commander zu sein.
- Neu `MANAGE_COMMANDERS = 1 << 16`: Commander vergeben, umhängen,
  entziehen. `ALL` wächst auf 17 Bit; eine Migration setzt das Bit in der
  gespeicherten Besitzer-Rolle (wie Bit 15 in Teil 2).
- Direktes Anflüstern einzelner Personen braucht kein eigenes Recht, nur
  `SPEAK`.
- **Bis Teil 6 bleiben die Rechte beim Besitzer** (Torsten, 2026-12-22,
  Variante a): `MEMBER_DEFAULT` ändert sich nicht. In Kanäle flüstern darf
  nur der Besitzer. Commander wird man bis dahin nur durch Ernennung: Der
  Ernannte braucht **kein** eigenes `CHANNEL_COMMANDER`, wenn jemand mit
  `MANAGE_COMMANDERS` ihn ernennt; „selbst nehmen“ verlangt
  `CHANNEL_COMMANDER` und greift damit praktisch erst, wenn Teil 6 das Recht
  an Rollen vergibt. Ein ernannter Commander darf den Status selbst abgeben.
  Direkt anflüstern darf jedes Mitglied mit `SPEAK`; den Führungskreis nutzt
  jeder, der gerade Commander ist.
- Verworfen: beide Rechte für alle Mitglieder (jeder könnte in jede Staffel
  reden und sich über einen leeren Kanal in den Führungskreis setzen) und
  eine vorgezogene Rechte-Liste pro Mitglied (würde in Teil 6 ersetzt).

### Blockliste

- Der Server speichert je Mitglied, wessen direktes Flüstern es blockt
  (neue Tabelle, Migration). Das eigene Mitglied bekommt seine Liste im
  `Snapshot`; andere sehen sie nicht.
- Der Server lässt Geblockte aus der Empfängermenge direkter Ziele weg. Der
  Sender sieht den Empfänger dann als nicht erreichbar, ohne Grund (er kann
  es erraten; das ist hingenommen).
- Der Client des Blockenden verwirft zusätzlich selbst Schlüssel und Frames
  direkter Ziele von Geblockten. Ein Server kann das Blocken so nicht
  aushebeln.
- Blocken wirkt nicht auf Durchsagen in den Kanal und nicht auf den
  Führungskreis; die hängen an Rechten.

### Ziele und ihre Empfänger

- Ein **Ziel** ist: `0` = mein Kanal (Teil 2, unverändert), `1…8` = meine
  Listen, `9` = Führungskreis.
- **Empfängermenge einer Liste** (führt der Server, laufend):
  alle Funk-Sitzungen in den gelisteten Kanälen, sofern ich
  `WHISPER_CHANNEL` habe, plus die Funk-Sitzungen der gelisteten Personen,
  sofern sie mich nicht blocken; immer ohne mich selbst; jede Person
  höchstens einmal.
- **Empfängermenge des Führungskreises:** alle Commander in Kanälen
  derselben Kategorie wie mein Kanal, ohne mich. Nur wenn ich selbst
  Commander bin.
- **Grenzen** (Claude): höchstens 8 Listen; je Liste höchstens 32 Kanäle und
  64 Personen; höchstens 250 Empfänger je Ziel und 500 über alle Ziele eines
  Senders zusammen. Zu viele Einträge lehnt der Server beim Anmelden ab.
  **Kanäle zählen ganz oder gar nicht:** Würde ein Kanal eine Grenze
  sprengen, fällt der ganze Kanal aus dem Ziel (in Listen-Reihenfolge, die
  hinteren zuerst), nie ein Teil seiner Leute; der Server meldet dem Sender,
  welche Kanäle fehlen, und die Oberfläche zeigt „Kanal X zu groß, nicht
  erreicht“. Wächst ein Kanal später über die Grenze, fällt er auf dieselbe
  Weise heraus. Personen-Einträge über der Grenze fallen einzeln weg. Die
  Grenze 250 gilt auch für den Führungskreis.
- Jeder Empfänger erfährt vom Server zu jedem Ziel, das ihn enthält: wer der
  Sender ist, dessen Sitzung und **Art** des Ziels für ihn (`direkt`, wenn
  sein Kanal **nicht** in der Liste steht; `Durchsage`, wenn sein Kanal in
  der Liste steht; `Führungskreis`). **Der Kanal gewinnt:** Wer als Person
  und über seinen Kanal in der Liste steht, ist Durchsage-Empfänger. So
  ergibt sich die Art allein aus Liste und Kanalbelegung, die Sender und
  Server beide kennen, und ein Block (den der Sender nicht kennt) ändert
  nie die Art, sondern nur, ob ein reiner Direkt-Empfänger dabei ist.
- Verlässt ein Empfänger den Funk, wechselt er den Kanal oder ändert sich
  ein Commander-Status, ändert der Server die Mengen sofort und meldet es
  dem Sender und dem Betroffenen.
- **Weitere Ereignisse, die Mengen ändern** und sofort wirken müssen:
  - Der Sender verliert `WHISPER_CHANNEL`: Kanal-Anteile seiner Listen
    fallen weg. Er verliert `SPEAK`: seine Frames werden verworfen (wie
    Teil 2), die Ziele bleiben angemeldet.
  - Ein Commander, der sich den Status selbst genommen hat, verliert
    `CHANNEL_COMMANDER`: sein Status endet. Ein Ernannter behält ihn.
  - Ein Kanal wechselt die Kategorie: Führungskreise beider Kategorien
    werden neu gebildet. Ein Kanal oder eine Kategorie wird gelöscht: die
    Funk-Sitzungen darin enden (Teil 2), die Mengen folgen.
  - Ein Mitglied tritt aus oder wird entfernt: wie Verlassen.
  - Blocken und Zulassen.
  - Der Modus eines Kanals wechselt: **keine** Wirkung auf Flüstern.

### Steuerung über den WebSocket

Neue Nachrichten (Namen sind Vorschlag, Bedeutung ist bindend):

| Richtung | Nachricht | Zweck |
| --- | --- | --- |
| C→S | `VoiceTargetSet { slot, channels, users }` | Liste anmelden oder ersetzen; leere Liste löscht |
| S→C | `VoiceTarget { slot, recipients, dropped }` | Antwort: aktuelle Empfänger mit Sitzungsdaten |
| S→C | `VoiceTargetPeer { slot, peer, on }` | Empfänger kam dazu oder fiel weg (an den Sender) |
| S→C | `VoiceSource { from, slot, kind, on }` | an den Empfänger: jemand hat mich als Ziel / nicht mehr |
| C→S | `VoiceCommander { user_id, on }` | Status nehmen/abgeben (eigene ID) oder vergeben/entziehen |
| C→S | `SetWhisperBlock { user_id, on }` | blocken / zulassen |
| S→C | `WhisperBlock { user_id, on }` | Bestätigung an mich |

- `VoiceState` (geht an alle Mitglieder) bekommt das Feld `commander: bool`.
- `VoiceKeys`, `VoiceKey`, `VoiceKeyRequest`, `VoiceKeyRequested` bekommen
  das Feld Ziel-Nummer des Senders.
- `recipients` und `VoiceTargetPeer.peer` tragen dieselben Angaben wie die
  Kanal-Nachbarn in Teil 2: Nutzer-ID, Sprecher-Nummer, Sitzungs-ID,
  signierter Sitzungs-KEM-Schlüssel, und dazu die Kanal-ID der Sitzung (sie
  steht in der Signatur des KEM-Schlüssels).
- `VoiceSource` trägt dieselben Angaben über den Sender. `kind` ist `direkt`,
  `Durchsage` oder `Führungskreis`. Auch `recipients` und `VoiceTargetPeer`
  nennen dem Sender die Art je Empfänger (er signiert sie, siehe Schlüssel).
- Die Sitzungsdaten einer Person (KEM-Schlüssel mit Signatur, gut 1 KB)
  schickt der Server einem Gegenüber **höchstens einmal je Paar von
  Funk-Sitzungen**; spätere Nachrichten verweisen nur noch auf die Sitzung.
- **`VoiceTargetSet` hat eine eigene, enge Begrenzung** je Verbindung:
  Spitze 8 (alle Listen beim Betreten anmelden), danach eine Anmeldung je
  5 Sekunden. Sonst könnte ein Mitglied durch An- und Abmelden einer großen
  Liste Hunderte Leute mit Nachrichten überziehen. Die Oberfläche meldet
  Änderungen im Editor erst beim Speichern an.
- **Weiterreichen von Schlüsseln und Nachforderungen:** Der Server reicht
  `VoiceKeys` für ein Ziel nur an Leute weiter, die in diesem Moment in der
  Empfängermenge dieses Ziels des Senders stehen, und `VoiceKeyRequest` nur
  von solchen an den Sender. Für Ziel 9 muss der Sender in diesem Moment
  Commander sein.
- Neue Fehlercodes nach Bedarf, keiner davon endgültig (z. B. Platz belegt,
  kein Commander, zu viele Einträge).
- Eine `VoiceKeys`-Nachricht darf Einträge für **mehrere Ziele** mischen
  (jeder Eintrag trägt sein Ziel). Schlüsselwechsel eines Senders werden
  über alle seine Ziele gemeinsam gebündelt. Schlimmster Fall: alle 500
  Empfänger bekommen einen neuen Schlüssel, das sind 21 Nachrichten zu je 24
  Einträgen. Die Befehlsbegrenzung aus Teil 2 (20/s, Spitze mindestens 100)
  trägt das; nicht verkleinern. Wechsel für Flüster-Ziele werden mindestens
  5 Sekunden gebündelt.

### Sprecher-Nummern

Heute ist die Sprecher-Nummer pro Kanal vergeben. Geflüstertes kommt von
außerhalb des eigenen Kanals, also müssen Nummern für einen Hörer eindeutig
sein. **Die Sprecher-Nummer wird serverweit eindeutig je Funk-Sitzung**
(Claude). Wie der Server sie vergibt und wiederverwendet, ist dem Erbauer
überlassen; eine Nummer darf nicht neu vergeben werden, solange ein Hörer sie
noch der alten Sitzung zuordnen könnte.

### Schlüssel

Alles aus dem verschlüsselten Modus von Teil 2 gilt für jedes Flüster-Ziel
sinngemäß, mit dem Ziel statt des Kanals als Geltungsbereich:

- **Je Sender und Ziel eine eigene Schlüsselkette** mit eigener Epoche und
  eigenem Frame-Zähler. Der Kanal-Schlüssel (Ziel 0) wird nie für Flüstern
  benutzt und umgekehrt.
- Der Sender erzeugt den Schlüssel eines Ziels zufällig und schickt ihn an
  jeden Empfänger, versiegelt an dessen Sitzungs-KEM-Schlüssel, signiert mit
  seinem Identitätsschlüssel. Die Signatur deckt zusätzlich **Ziel-Nummer
  und Art** ab. Der teure KEM-Schritt je Sender/Empfänger-Paar wird wie in
  Teil 2 einmal je Paar von Funk-Sitzungen gemacht.
- **Je Ziel ein eigener Verpackungsschlüssel** (Pflicht, sonst
  Vertraulichkeitsbruch): Heute verpackt der Client Sende-Schlüssel unter
  dem Paar-Schlüssel mit der Epoche als Nonce; das ist nur sicher, weil
  unter einem Paar-Schlüssel jede Epoche genau einen Schlüssel verpackt. Mit
  einer Epochen-Kette je Ziel träfen sich Nonces. Deshalb wird aus dem
  Ergebnis des KEM-Schritts je Ziel-Nummer ein eigener Verpackungsschlüssel
  abgeleitet (HKDF mit der Ziel-Nummer in der Kennung). Ziel 0 behält seine
  heutige Ableitung nicht zwingend; alte Clients gibt es nicht.
- **Geltungsbereich in Signaturen und Zusatzdaten:** Wo Teil 2 die Kanal-ID
  einsetzt, steht für Flüster-Ziele eine Kennung aus festem Präfix und
  Ziel-Nummer; die Kanal-ID kommt dort nicht vor, weil Sender und Empfänger
  in verschiedenen Kanälen stehen. Die Signatur des Sitzungs-KEM-Schlüssels
  bleibt wie in Teil 2 an Kanal-ID und Sitzungs-ID **des Inhabers** gebunden;
  der Prüfende nimmt die Kanal-ID aus den Sitzungsdaten, die er vom Server
  bekam.
- **Eine Liste neu anmelden** (`VoiceTargetSet` auf einen belegten Platz)
  beginnt für dieses Ziel einen frischen Zufallsschlüssel an alle Empfänger
  der neuen Menge. Alte Schlüssel des Platzes gelten nicht weiter.
- Der Empfänger prüft die Signatur des Sitzungs-KEM-Schlüssels und der
  Schlüsselnachricht gegen den für die Verbindung festgehaltenen
  Identitätsschlüssel des Senders, wie in Teil 2.
- **In den geschützten Zusatzdaten eines Flüster-Frames** stehen Nutzer-ID
  und Sitzungs-ID des Senders, Ziel-Nummer und Epoche (statt der Kanal-ID).
  Ein Frame kann so keinem anderen Ziel, Sender oder einer anderen Sitzung
  untergeschoben werden.
- **Kommt ein Empfänger dazu:** Hash-Schritt und neuer Schlüssel nur an den
  Neuen, aber nur, wenn der aktuelle Schlüssel schon benutzt wurde (Regel
  aus Teil 2). Der Neue hört nichts von vorher.
- **Fällt ein Empfänger weg:** frischer Zufallsschlüssel an alle
  Verbleibenden, gebündelt wie in Teil 2. Bei großen Durchsage-Zielen
  wechselt die Besetzung oft; die Bündelung (einige Sekunden) hält den
  Aufwand klein.
- **Verteilt wird vorab**, sobald ein Ziel Empfänger hat, nicht erst beim
  ersten Tastendruck. Sonst wären die ersten Worte weg.
- Fehlt einem Empfänger der Schlüssel, fordert er ihn nach (mit
  Ziel-Nummer) und zeigt solange „Schlüssel fehlt“.
- Wiederholungsschutz, Aufbewahren der vorigen Epoche, Obergrenzen der
  Hash-Schritte: wie in Teil 2, je Sender und Ziel.
- **Ein Client nimmt für Flüster-Ziele nie ein Server-Geheimnis an** und
  verwirft jeden Flüster-Frame, der nicht als Ende-zu-Ende markiert ist.
- Der Empfänger nimmt Schlüssel und Frames eines Ziels nur von einem Sender
  an, den der Server ihm per `VoiceSource` angekündigt hat, und zeigt die
  Art an, die der **Sender signiert** hat. Weicht sie von der Ankündigung
  des Servers ab, verwirft der Client den Schlüssel. Weil die Art sich
  eindeutig aus Liste und Kanalbelegung ergibt, kommt das im ehrlichen
  Betrieb nur als kurzer Wettlauf vor (jemand wechselt gerade den Kanal);
  der Sender schickt nach der Meldung des Servers einen passenden Schlüssel
  nach. „Schlüssel fehlt“ erscheint wie in Teil 2 erst nach 3 Sekunden.
- Der Client eines Blockenden verwirft Schlüssel mit signierter Art
  `direkt` von Geblockten.
- `Führungskreis` zeigt der Client nur, wenn der Sender laut Kanalliste
  gerade Commander ist.

### Transport und Verteilung

- Der Frame vom Client trägt die Ziel-Nummer (Teil 2 hat das Feld
  vorgesehen; dort war es immer 0).
- Der Server schlägt bei einem Frame mit Ziel ≠ 0 die aktuelle
  Empfängermenge dieses Senders nach und legt den Frame in die Bündel dieser
  Hörer. Kein Nachrechnen, kein Öffnen. Frames für ein unbekanntes oder
  leeres Ziel, ohne `SPEAK`, für Ziel 9 ohne Commander-Status: verwerfen,
  ohne Antwort.
- Im Bündel an den Hörer trägt jeder Eintrag zusätzlich die Ziel-Nummer des
  Senders, damit der Hörer den richtigen Schlüssel wählt.
- Die Grenze von 60 Frames pro Sekunde je Sender gilt über alle Ziele
  zusammen.
- Rückfall über den WebSocket, Adressprüfung, Puffergrenzen: unverändert.
- **Bandbreite:** Eine Durchsage an 250 Empfänger kostet den Server so viel
  wie ein Sprecher in einem Kanal mit 250 Hörern. Mehr als das kann ein
  einzelner Sender nicht auslösen (ein Ziel zur Zeit, 60 Frames/s).
- **Umbau des Verteilers gehört zu Teil 3:** Heute baut der Server Bündel je
  Kanal (Sprecher-Nummer = Platz im Kanal). Geflüstertes kommt von außerhalb
  des Kanals, also wird je Hörer gebündelt. **Messlatte:** Der Lauf aus
  Teil 2 (100 in einem Kanal, alle senden, 300 s, beide Modi) besteht
  weiter mit den dortigen Schwellen und nicht merklich mehr CPU als die
  gemessenen rund 60 % eines Kerns; dazu ein Flüster-Lauf: 5 Kanäle mit je
  50 Leuten, ein Sender flüstert 300 s an alle 249 anderen, mindestens
  99,5 % Zustellung, p99 unter 40 ms, und kein Nicht-Empfänger bekommt
  einen Frame.

### Empfang im Client

- Geflüstertes läuft durch dieselbe Strecke wie Kanal-Ton: Sortierpuffer je
  Sender **und Ziel**, Dekodieren, Mixer, Funkeffekt, Lautstärke pro Person.
- Der Funk-Kern meldet der Oberfläche, wer gerade worüber flüstert (Sender,
  Art), und wem der Schlüssel fehlt.
- Der Funk-Kern meldet je eigenem Ziel die Empfänger, an die er Schlüssel
  gibt; die Oberfläche zeigt sie und markiert Unerwartete (siehe Editor).

### Tasten

- Unter Windows global über die vorhandene Raw-Input-Erfassung, die heute
  eine Sprechtaste kennt: sie wird auf mehrere Tasten erweitert (Sprechtaste,
  Commander-Taste, bis zu 8 Listen-Tasten). Doppelt belegte Tasten lehnt die
  Oberfläche ab.
- Überall: die Halte-Knöpfe in der Leiste.
- Die Sende-Absicht aus Teil 2 (`lib/transmit.ts`) bekommt das Ziel dazu;
  sie bleibt die eine Stelle, die entscheidet, ob und wohin gesendet wird.

### Aufbau im Code

- **`crates/singularity-protocol`:** neue Nachrichten und Felder, neues
  Recht, Version 3; in `voice.rs` Ziel-Nummer im Frame und im Bündel-Eintrag,
  Zusatzdaten und Signatur-Inhalte für Flüster-Ziele.
- **`server/singularity`:** `voice.rs` bekommt Ziele je Sitzung
  (Empfängermengen, laufende Pflege bei Betreten/Verlassen/Wechsel/
  Commander-Änderung/Block), Commander-Status je Kanal, serverweite
  Sprecher-Nummern; `voice_udp.rs` verteilt nach Ziel; `ws.rs` die neuen
  Befehle; Migration für Blockliste und Rechte-Bits.
- **`apps/singularity-client`:** `voice/keys.rs` von „ein Ring für meinen
  Kanal“ auf „ein Ring je Ziel“ (eigene Ziele zum Senden, fremde Quellen zum
  Empfangen); `voice/core.rs` Ziele, Quellen, Ereignisse; `manager.rs`
  Befehle für Listen, Commander, Blocken, Senden an ein Ziel; Neu-Anmelden
  nach Wiederverbinden.
- **`apps/companion/src-tauri`:** `sg_voice_*`-Befehle für Listen,
  Commander, Blocken, Ziel der Sprechtaste; mehrere globale Tasten
  (Windows) mit Rückfall; Prüfung an der IPC-Grenze.
- **Oberfläche:** Listen-Editor, Knöpfe in der Leiste, `◆`, Empfangszeilen,
  Kontextmenüs, Texte. Reine Logik in `src/lib/singularity.ts` und
  `src/lib/transmit.ts` mit Tests.
- **`sg-load`:** ein Flüster-Lauf (siehe Messlatte unter Transport): mehrere
  Kanäle, ein Sender flüstert per Liste in alle; gemessen wird Zustellung an
  alle Empfänger und dass Nicht-Empfänger nichts bekommen.

### Tests

- Reine Regeln (Wire-Format mit Ziel, Zusatzdaten, Signaturen,
  Empfängermengen, Ein-Ziel-zur-Zeit) als Unit-Tests in ihren Modulen.
- Server über echte Sockets: Liste mit Kanälen und Personen erreicht genau
  die Erwarteten; ohne `WHISPER_CHANNEL` erreicht eine Liste nur die
  Personen; Geblockte bekommen nichts; Führungskreis erreicht nur Commander
  derselben Kategorie; Frame an Ziel 9 ohne Status wird verworfen; zweiter
  Commander im Kanal wird abgelehnt; umhängen; Status endet beim Verlassen;
  Empfängermenge folgt Betreten/Verlassen/Kanalwechsel; Grenzen.
- Pflichtfälle Verschlüsselung: Der Server-Prozess kann einen
  mitgeschnittenen Flüster-Frame nicht öffnen, auch wenn Sender und alle
  Empfänger in Standard-Kanälen stehen; ein Flüster-Frame ohne
  Ende-zu-Ende-Markierung wird verworfen; eine vom Server gefälschte
  Schlüsselnachricht wird abgelehnt; ein Schlüssel für Ziel A öffnet keinen
  Frame für Ziel B desselben Senders; wer aus der Empfängermenge fällt, kann
  die nächste Epoche nicht öffnen; wer dazukommt, kann nichts von vorher
  öffnen; ein Empfänger, den der Server dem Sender untergeschoben hat,
  erscheint beim Sender in der Empfängerliste mit Markierung; der Client
  eines Blockenden verwirft direktes Flüstern eines Geblockten auch dann,
  wenn der Server es zustellt.
- `e2e/singularity.sh`: zwei Kanäle, Durchsage und direktes Flüstern über
  UDP und über den Rückfall; Führungskreis mit zwei Commandern.
- `e2e/run.sh` und `e2e/desktop.sh` unverändert grün (Mesh unberührt).
- Von Hand (Prüfliste gehört zum Plan): drei Leute in zwei Kanälen,
  Durchsage, direktes Flüstern, Blocken, Commander nehmen/umhängen,
  Führungskreis, globale Tasten unter Windows.

### Betrieb und Doku

- Keine neuen Ports, keine neuen Einstellungen.
- `deploy/singularity/README.md`: Abschnitt Flüstern und Commander, was der
  Server dabei sieht, Grenzen. `README.md`, `CHANGELOG.md`, `CLAUDE.md`
  entsprechend.
- Ausrollen auf LXC 115 nach grünem Stand; danach passt der Client aus
  Teil 2 nicht mehr (Protokoll 3).

## Bekannte Grenzen

- Der Server sieht, wer wem flüstert, wann und wie viel, und wer Commander
  ist.
- Ein böswilliger Betreiber kann ein Geistmitglied in einen Zielkanal oder
  als Commander einschleusen; es bekommt dann Schlüssel. Es steht sichtbar
  in der Kanalliste bzw. in der Empfängerliste des Senders.
- Ein böswilliger Betreiber kann Flüstern unterdrücken oder Empfänger
  weglassen. Das macht stumm, öffnet aber nichts.
- Empfänger einer Durchsage sehen nicht, wer sie sonst noch hört.
- Ob ein Empfänger zu Recht als Durchsage-Empfänger gilt (sein Kanal steht
  wirklich in der Liste des Senders), kann sein Client nicht nachprüfen. Ein
  Geblockter, der mit dem Betreiber zusammenarbeitet, kann so einen Block
  umgehen. Ein Geblockter mit `WHISPER_CHANNEL` kann es ohnehin, indem er
  den Kanal des Blockenden anflüstert: Blocken schützt vor direktem
  Anflüstern, nicht vor Leuten mit Durchsage-Recht.
- Wie in Teil 2: Wer den Schlüssel eines Ziels hat, kann zusammen mit dem
  Server Frames im Namen des Senders für dieses Ziel erzeugen.
- Der Commander-Status ist eine Aussage des Servers, keine
  kryptografische.

## Dem Erbauer überlassen

- Byte-Aufteilung (Ziel-Nummer im Frame und im Bündel), Vergabe der
  serverweiten Sprecher-Nummern.
- Datenstrukturen und Sperren für die Empfängermengen; sie müssen den
  Verteilweg pro Frame billig halten (Nachschlagen, nicht Berechnen).
- Bündelzeiten für Schlüsselwechsel bei großen Zielen, innerhalb der
  Größenordnungen aus Teil 2.
- Wie mehrere globale Tasten in der Raw-Input-Erfassung abgebildet werden.
- Namen der Nachrichten, Befehle und Fehlercodes.
- Wo genau in der Leiste die Knöpfe sitzen, solange nichts wie Discord
  aussieht und die oben genannten Angaben sichtbar sind.
