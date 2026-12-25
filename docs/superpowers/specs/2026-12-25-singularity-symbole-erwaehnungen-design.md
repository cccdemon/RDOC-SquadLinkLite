# SubraumSingularity — Kanalsymbole und Erwähnungen

Stand: 2026-12-25. Einträge B2 und B3 der Anforderungsliste
(`docs/superpowers/plans/2026-12-25-anforderungen.md`).

## Anforderung (Torsten, 2026-12-25)

- Textkanäle werden mit einer Raute (#) angezeigt, und man kann sie im Text
  erwähnen, ebenso wie Benutzer mit @.
- Sprachkanäle brauchen ein Lautsprecher- oder Mikrofonsymbol.
- Foren brauchen ein gutes Forensymbol.

## Teil 1: Kanalsymbole (B2)

### Was heute da ist

Im Kanalbaum steht vor jedem Kanal ein kleines Schild mit dem Wort FUNK,
TEXT oder FORUM (`kindLabel` in `apps/companion/src/lib/singularity.ts`,
gezeichnet in `apps/companion/src/singularity/ChannelTree.tsx`).

### Vorschlag

- **Text:** die Raute `#`.
- **Funk:** ein Lautsprecher mit Schallwellen. Kein Mikrofon: Das Mikrofon
  steht in der App schon für „mein Mikrofon stumm“, zwei Bedeutungen für ein
  Zeichen wären verwirrend.
- **Forum:** zwei überlappende Sprechblasen. Das ist das verbreitete Zeichen
  für „Diskussion mit mehreren Beiträgen“ und unterscheidet sich klar von
  der Raute.
- Die Zeichen sind eigene kleine Vektorgrafiken in der App, keine Emoji und
  keine fremde Schrift, damit sie auf Windows, Linux und macOS gleich
  aussehen. Die Wörter FUNK, TEXT, FORUM bleiben als Beschriftung für
  Bildschirmleser und als Tooltip erhalten.
- Dieselben Zeichen erscheinen überall, wo ein Kanal genannt wird: im
  Kanalbaum, in der Kopfzeile des Textverlaufs, in Suchtreffern, im Dialog
  „Kanal anlegen“, in der Auswahl beim Verschieben und in Erwähnungen.
- Das Schloss der Sichtbarkeit (Eintrag B1) steht zusätzlich daneben, es
  ersetzt das Kanalzeichen nicht.

Das ist reine Oberfläche: kein Protokoll, kein Server.

## Teil 2: Erwähnungen (B3)

### Grundsatz

Ein Anzeigename identifiziert niemanden (feste Regel des Projekts). Eine
Erwähnung nennt deshalb die Kennung des Mitglieds oder Kanals, nicht den
Namen. Ein von Hand getipptes „@Kira“ ist normaler Text. Zur Erwähnung wird
es nur, wenn man beim Tippen von `@` oder `#` einen Eintrag aus der
Vorschlagsliste wählt.

### Was der Nutzer sieht

- **Schreiben:** Nach `@` oder `#` am Wortanfang erscheint eine
  Vorschlagsliste (Mitglieder oder Kanäle, passend zum Getippten, höchstens
  acht). Pfeiltasten und Enter oder ein Klick wählen aus. Im Eingabefeld
  steht danach lesbar „@Kira“ oder „#raid-planung“. Bei zwei Mitgliedern mit
  gleichem Namen zeigt die Liste den Fingerprint dazu.
- **Lesen:** Eine Erwähnung ist hervorgehoben und zeigt immer den aktuellen
  Namen; ändert sich der Name, ändert sich die Anzeige. Eine Kanalerwähnung
  trägt das Kanalzeichen aus Teil 1 und öffnet den Kanal beim Klick. Ein
  Mitglied oder Kanal, das es nicht mehr gibt oder das der Leser nicht sieht,
  erscheint als „@unbekannt“ bzw. „#unbekannter-kanal“.
- **Ich werde erwähnt:** Die Nachricht ist bei mir farbig hinterlegt.

### Technik

- Im gespeicherten Text steht eine Erwähnung als Marke mit der Kennung:
  `<@Kennung>` und `<#Kennung>`. Der Server speichert nur Text; die Marke ist
  Teil davon.
- Die App zeigt Text schon heute aus einem eigenen Baum an
  (`apps/companion/src/lib/markdown.ts`), nie als HTML. Die Erwähnung wird
  ein weiterer Knoten dieses Baums.
- Zitate (Antworten), Suchtreffer und Vorschauen zeigen die Marke als Namen
  ausgeschrieben.
- **Sichtbarkeit (B1):** Die Vorschlagsliste enthält nur Kanäle, die ich
  sehe. Wer einen Kanal nicht sieht, erfährt auch über eine Erwähnung dessen
  Namen nicht, denn der Name kommt aus der eigenen Kanalliste, nicht aus der
  Nachricht.
- Ein angefangener, ungeprüfter Stand der reinen Logik liegt im Git-Stash
  „unplanned: mentions“ und kann als Ausgangspunkt dienen.

### Zwei Ausbaustufen

**Stufe 1, nur Oberfläche (kein Protokoll, kein Server):** Vorschlagsliste,
Marke im Text, Anzeige, Hervorhebung „ich werde erwähnt“ in geladenen
Nachrichten.

**Stufe 2, mit Server (neues Protokoll):** Der Server erkennt beim Speichern,
wen eine Nachricht erwähnt, und führt je Mitglied und Kanal einen Zähler
„ungelesene Erwähnungen“. Der Kanalbaum zeigt dann ein eigenes Zeichen
(„@“ mit Zahl) auch für Kanäle, deren Verlauf nicht geladen ist, und nach
einem Neustart der App. Erst damit sind Erwähnungen von Rollen und von allen
sinnvoll, weil der Server sie auflösen und begrenzen muss.

## Entschieden (Torsten, 2026-12-25)

1. **Forensymbol:** ~~zwei überlappende Sprechblasen~~ **aufgehoben am
   2026-12-25:** keine Sprechblasen (Regel vom 2026-12-21 „darf nicht wie
   Discord aussehen … keine Sprechblasen“). Gewählt per Dialog am 2026-12-25: die
   **Themenliste** (drei Zeilen mit je einem Punkt davor). Die Raute für Textkanäle bleibt.
2. **Funk:** Lautsprecher, kein Mikrofon.
3. **Erwähnungen benachrichtigen, ein- und ausschaltbar.** Beide Stufen
   werden gebaut. Zur Stufe 2 gehören der Zähler im Kanalbaum und eine
   Benachrichtigung; beides lässt sich abschalten. Vorschlag für die
   Schalter (mein Zusatz, nicht Teil deiner Antwort): je Gerät ein Schalter
   „Benachrichtigung bei Erwähnung“, je Server einer „Erwähnungen dieses
   Servers stumm“, und getrennt davon „Erwähnungen von Rollen und allen
   stumm“, damit ein @alle nicht dieselbe Wucht hat wie eine persönliche
   Erwähnung.
4. **Rollen und alle erwähnen: ja, nur mit eigenem Recht.** Neues Recht
   „Rollen und alle erwähnen“. Ohne das Recht bleibt ein gewähltes @Rolle
   normaler Text, und der Server benachrichtigt niemanden.
5. **Auch Funkkanäle und Foren lassen sich mit # erwähnen**, jeweils mit
   ihrem Zeichen; der Klick öffnet beim Funkkanal dessen Chat.

Nachtrag (Torsten, 2026-12-25, per Dialog): **drei Schalter**, wie
vorgeschlagen (je Gerät, je Server, getrennt für Rollen und alle).

## Lieferung

Nach der Sichtbarkeit (B1), weil beide den Kanalbaum ändern.

1. Kanalsymbole und Erwähnungen Stufe 1: ohne Protokolländerung, ein
   Schritt.
2. Erwähnungen Stufe 2: neues Protokoll und Schema (Zähler je Mitglied und
   Kanal, Recht „Rollen und alle erwähnen“, Auflösung von Rollen auf dem
   Server unter Beachtung der Sichtbarkeit, Schalter, Benachrichtigung).
   Der Plan dafür wird geschrieben, wenn B1 im Branch ist, weil er auf
   dessen Stand aufsetzt.
