# subraum Server-Modus — Review der Bedienbarkeit

Stand: 2026-12-25 · Branch `feat/singularity-fluestern` · Auftrag: Wie gut
kommt ein Mensch mit der App zurecht, mit Vorschlägen. Nur Lesen, keine
Code-Änderung.

## Vorbemerkung: Was dieses Review ist und was nicht

**Ich habe die App nicht gesehen.** Niemand hat den größten Teil der
Server-Modus-Oberfläche bisher laufen sehen; sie ist über Code, Unit-Tests und
Skripte ohne Bildschirm entstanden. Dieses Review ist aus dem Quelltext
gelesen: Markup, Texte, Zustände und Abläufe in
`apps/companion/src/singularity/`, `apps/companion/src/App.tsx` und
`apps/companion/src/lib/`. Daraus habe ich rekonstruiert, was ein Mensch
sieht und tut. Die App wurde nicht gestartet, nichts wurde gebaut.

Jeder Befund trägt deshalb eine von zwei Marken:

- **Sicher (Code):** Das Verhalten oder der Text steht so im Code. Es
  passiert, wenn der Code so läuft, wie er dasteht.
- **Schluss:** Eine Annahme darüber, wie sich das anfühlt oder ob jemand
  darüber stolpert. Das kann am Bildschirm anders ausfallen.

Über Aussehen (Größen, Kontraste, Abstände, ob etwas ins Auge fällt) sage ich
nichts als Tatsache. Die Checkliste am Ende nennt, was am Bildschirm
nachzuprüfen ist.

Aufwand: **klein** (Stunden), **mittel** (ein bis drei Tage), **groß** (mehr).
Art: **nur Oberfläche** (React/TS), **Shell** (zusätzlich ein Tauri-Befehl oder
Client-Kern, kein Protokoll), **Server** (Serverprogramm, kein Draht),
**Protokoll** (neuer Protokollschritt, gehört in die Anforderungsliste).

## Kurzurteil

Die Oberfläche ist an den heiklen Stellen sorgfältig: Sie sagt über jedem
Verlauf, dass der Betreiber mitliest, fragt vor dem Abschalten der
Verschlüsselung, legt den Fokus bei gefährlichen Dialogen auf „Abbrechen“,
zeigt beim Flüstern das Ziel im Knopf („SENDET an …“) und verliert beim
Senden einer Nachricht nichts (fehlgeschlagene Nachrichten bleiben stehen,
mit „Erneut senden“). Die Fehlertexte sind fast durchgehend ganze deutsche
Sätze. Das ist mehr, als viele fertige Programme bieten.

Die drei größten Hindernisse für einen Menschen:

1. **Der Weg hinein ist zu lang und an mehreren Stellen eine Sackgasse.** Wer
   einen Einladungslink anklickt, bekommt bei ausgeschaltetem Server-Modus
   eine Zeile mit einem falschen Menüpfad, der Link ist danach weg, und vor
   dem ersten Blick auf den Server stehen eine Passphrase, ein „optionales“
   Passwort, von dem er nicht weiß, ob er es braucht, und ein Fingerabdruck
   ohne Erklärung. Welche Taste spricht, sagt die Funk-Leiste nicht.
2. **Vieles ist nur per Rechtsklick erreichbar oder liegt hinter einem
   zweiten Klick auf dasselbe Element.** Die ganze Moderation, das Bestätigen
   eines Fingerabdrucks und das Blockieren hängen am Rechtsklick auf eine
   Mitgliederzeile ohne sichtbaren Knopf; die Mitgliederliste verschwindet,
   sobald ein Textkanal offen ist.
3. **Beim Flüstern fehlt das eine Bild „wer hört mich gerade“.** Die Teile
   sind da (Zähler, Empfängerliste im Editor, Zeilen „◂ Anna · direkt“), aber
   verteilt, mit zwei Vokabularen (Sender: „Gruppe/Raum“, Empfänger:
   „direkt/Durchsage“), und der wichtigste Satz („dein eigener Kanal hört dich
   dabei nicht“) steht nur im Changelog.

Dazu kommt ein echter Verlust von Arbeit: Ein kurzer Verbindungsabriss oder
ein Kanalwechsel löscht den angefangenen Text und die angehängten Dateien
(Befund J2-3).

---

## Reise 1: Erster Kontakt

**Person:** Jonas, 19, spielt mit Freunden, kennt Discord, hat subraum eben
installiert. Ein Freund schickt ihm im Spielchat `subraum://s/…`.

### J1-1 Einladungslink bei ausgeschaltetem Server-Modus endet in einer Zeile mit falschem Pfad

- **Wo:** `useServerMode.ts` (`route`, `NEEDS_SERVER_MODE`), Schalter in
  `App.tsx` (Einstellungen, Reiter „Experte“).
- **Was er erlebt:** Klick auf den Link, subraum öffnet sich, in der
  Log-Zeile des Mesh-Bildschirms steht „Dieser Link braucht den Server-Modus
  (Einstellungen → Server-Modus).“ In den Einstellungen gibt es keinen Punkt
  „Server-Modus“ auf der ersten Seite; der Schalter „Server-Modus
  (experimentell)“ steht im Reiter „Experte“. Hat Jonas ihn gefunden und
  eingeschaltet, passiert nichts weiter: Der Link wurde nicht gemerkt
  (`route` gibt bei ausgeschaltetem Modus nur die Meldung aus). Er muss den
  Link ein zweites Mal anklicken.
- **Warum ein Problem:** Der allererste Schritt verlangt, eine als
  „experimentell“ und „Experte“ markierte Einstellung zu finden, mit einer
  Wegbeschreibung, die nicht stimmt. Viele geben hier auf.
- **Vorschlag:** Bei einem Server-Link und ausgeschaltetem Modus einen Dialog
  zeigen: „Dieser Link führt zu einem subraum-Server. Dafür wird der
  Server-Modus eingeschaltet.“ mit „Einschalten und fortfahren“ /
  „Abbrechen“; den Link merken und danach wie heute in „+“ einsetzen.
  Mindestens: den Text auf „Einstellungen → Experte → Server-Modus“
  berichtigen und den Link bis zum Einschalten aufbewahren.
- **Aufwand / Art:** klein bis mittel · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für Text, Ort des Schalters und den
  verlorenen Link. Schluss, dass Leute hier abbrechen.

### J1-2 Der Mesh-Startbildschirm kennt Server-Einladungen nicht

- **Wo:** `App.tsx`, Feld mit Platzhalter „https://…/j/abc oder abc“ und
  PIN-Feld.
- **Was er erlebt:** Wer den Link nicht anklickt, sondern kopiert, sieht auf
  dem Startbildschirm nur das Beitreten-Feld des Mesh. Ein dort eingefügter
  `subraum://s/…`-Link wird nicht erkannt; der Knopf bleibt ohne
  sechsstellige PIN gesperrt. Bei eingeschaltetem Server-Modus ist der
  richtige Ort der Reiter „+“, der nur ein Pluszeichen trägt.
- **Vorschlag:** Im Beitreten-Feld einen Server-Link erkennen und wie einen
  angeklickten behandeln (derselbe Weg wie J1-1). Den Reiter „+“ mit
  „+ Server“ beschriften.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code), dass das Feld Server-Links nicht
  weiterreicht. Schluss, dass jemand es dort versucht.

### J1-3 Vor dem ersten Server steht eine Passphrase, deren Zweck nicht klar wird

- **Wo:** `VaultDialog.tsx`, Modus „create“; `ServerShell.tsx` (Reiter „+“
  zeigt den Dialog, solange kein Schlüsselbund besteht).
- **Was er erlebt:** Titel „Passphrase festlegen“, darunter „Schützt deine
  Server-Identitäten. Ohne sie kommst du nicht mehr an deine Identitäten.“,
  zwei Felder, mindestens 8 Zeichen, ein Häkchen „Passphrase merken“, das
  **aus** ist. Jonas weiß noch nicht, was eine „Server-Identität“ ist; er
  wollte einem Server beitreten.
- **Warum ein Problem:** Drei Begriffe für dieselbe Sache auf engem Raum
  (Titel „Passphrase“, Entsperr-Titel „Schlüsselbund entsperren“, Text
  „Server-Identitäten“). Wer das Häkchen übersieht, tippt die Passphrase bei
  jedem Start; wer sie vergisst, hat keinen Ausweg (siehe J5-4).
- **Vorschlag:** Einen Satz davor, der sagt, was geschützt wird und warum:
  „subraum hat keine Konten. Auf jedem Server bist du ein Schlüssel, der nur
  auf diesem Gerät liegt. Diese Passphrase schützt ihn.“ Das Häkchen dort,
  wo der Schlüsselspeicher des Systems verfügbar ist, vorbelegen und
  beschriften: „Auf diesem Gerät merken (im Schlüsselspeicher des Systems)“.
  Ob „an“ die Vorgabe sein darf, ist eine Sicherheitsentscheidung des
  Besitzers; der Text hilft auch ohne sie.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für Texte und Vorgabe. Schluss für die
  Wirkung.

### J1-4 „Server-Passwort optional“ wird gefragt, bevor die App weiß, ob es nötig ist

- **Wo:** `AddServerDialog.tsx`, Schritt „1 · Server hinzufügen“; Typ
  `Prepared` in `lib/singularity.ts` trägt `password_required`.
- **Was er erlebt:** Unter dem Link steht ein Feld „Server-Passwort
  optional“. Jonas hat nur einen Link bekommen und lässt es leer. Braucht
  der Server eins, tippt er in Schritt 2 seinen Namen, drückt „Beitreten“
  und landet mit „Das Server-Passwort ist falsch.“ wieder in Schritt 1. Er
  hat keins eingegeben; „falsch“ trifft es nicht.
- **Warum ein Problem:** Die App erfährt nach Schritt 1 vom Server, ob ein
  Passwort nötig ist (`password_required`), benutzt das aber nicht.
- **Vorschlag:** Das Passwortfeld nach Schritt 2 verlegen und nur zeigen,
  wenn `password_required` wahr ist, dann als Pflichtfeld: „Dieser Server
  verlangt zusätzlich ein Passwort. Du bekommst es von dem, der dich
  eingeladen hat.“ Bei leerem Feld eigener Text statt „falsch“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für Feld, Reihenfolge und das ungenutzte
  Merkmal. Dass der Server bei fehlendem Passwort denselben Code
  `bad-password` schickt, habe ich nicht im Servercode nachgeprüft: Schluss.

### J1-5 Die Zertifikatsfrage verlangt etwas, das ein Eingeladener nicht kann

- **Wo:** `AddServerDialog.tsx`, Schritt „Zertifikat prüfen“.
- **Was er erlebt:** Nur wenn der Link keinen Fingerabdruck trägt (ein von
  der App erzeugter Link trägt ihn, dann entfällt der Schritt): „Dieser
  Server benutzt ein selbst ausgestelltes Zertifikat.“, der Fingerabdruck,
  „Vergleiche ihn mit dem Fingerabdruck aus dem Server-Log.“, großer Knopf
  „Vertrauen und fortfahren“, Fokus auf „Abbrechen“.
- **Warum ein Problem:** Ein Mitglied hat kein Server-Log. Der Text sagt
  nicht, was es stattdessen tun soll. Der Aufbau (Fokus auf „Abbrechen“,
  kein Enter-Weg) ist gut.
- **Vorschlag:** Zweiter Satz für Eingeladene: „Wenn du den Server nicht
  selbst betreibst: Frag den, der dich eingeladen hat, nach dem
  Fingerabdruck, oder bitte um einen Einladungslink aus der App; der enthält
  ihn schon.“
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J1-6 Schritt 2 zeigt einen Fingerabdruck ohne zu sagen, wozu

- **Wo:** `AddServerDialog.tsx`, Schritt „2 · Wer bist du hier?“.
- **Was er erlebt:** „Für *Servername* wird eine neue Identität erzeugt.“,
  Feld „Anzeigename“ (vorbelegt mit dem Mesh-Namen, gut), darunter ein nur
  lesbares Feld „Fingerabdruck“.
- **Vorschlag:** Eine Zeile darunter: „Daran erkennen dich andere sicher
  wieder, auch wenn jemand deinen Namen benutzt. Merken musst du ihn dir
  nicht; er steht später in der Mitgliederliste.“
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für den Inhalt. Schluss, dass das Feld
  verunsichert.

### J1-7 Nach dem Beitritt sagt nichts, was als Nächstes zu tun ist

- **Wo:** `ServerView.tsx`, `ChannelTree.tsx`.
- **Was er erlebt:** Links der Kanalbaum mit Schildern FUNK/TEXT, rechts die
  Mitgliederliste mit Fingerabdrücken. Ein Klick auf eine FUNK-Zeile betritt
  den Kanal sofort; das steht nirgends. Die Zeile hat keinen Tooltip.
- **Vorschlag:** Solange man auf diesem Server noch nie im Funk war, über
  dem Baum eine schließbare Zeile: „Klick auf einen FUNK-Kanal, um ihn zu
  betreten. Sprechen: Taste F8 halten.“ (mit der tatsächlich belegten
  Taste). FUNK-Zeilen bekommen den Tooltip „Betreten“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code), dass es keinen Hinweis und keinen Tooltip
  gibt. Schluss für den Bedarf.

### J1-8 Die Funk-Leiste nennt die Sprechtaste nicht

- **Wo:** `FunkBar.tsx`, Knopf „Sprechen“; Vorgabe `F8` in `App.tsx`.
- **Was er erlebt:** Unten erscheint „Im Funk: *Kanal* · *Server* · UDP“ und
  eine Reihe Knöpfe. Der Sprechknopf heißt „Sprechen“, sein Tooltip „Halten
  zum Sprechen · lang drücken = Dauersenden“. Welche Taste dasselbe tut,
  steht dort nicht. Im Mesh steht sie am Knopf („F8 halten · lang drücken =
  Dauersenden“). Belegen lässt sie sich unter ⚙ → „Einstellungen“ →
  „Push-to-Talk“ → „Neu belegen“.
- **Dazu:** Außerhalb von Windows wirkt die Taste nur, solange das
  subraum-Fenster vorn ist. Dieser Satz steht in den Einstellungen und im
  Flüster-Editor, nicht in der Funk-Leiste. Jonas drückt im Spiel F8 und
  niemand hört ihn.
- **Vorschlag:** Die Taste in den Knopf schreiben („Sprechen · F8“) und
  daneben einen kleinen Verweis „Taste ändern“, der die Einstellungen
  öffnet. Auf Systemen ohne globale Tasten eine dauerhafte Zeile in der
  Leiste: „Die Sprechtaste wirkt nur, solange dieses Fenster vorn ist.“
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J1-9 Gesperrter Sprechknopf ohne Grund

- **Wo:** `FunkBar.tsx`, `disabled={audio.micMuted || funk.state !== "in" ||
  props.channelBlocked}`.
- **Was er erlebt:** Ist „Mikro stumm“ an oder verbindet der Funk noch, ist
  „Sprechen“ ausgegraut; der Tooltip bleibt „Halten zum Sprechen …“.
- **Vorschlag:** Tooltip und Beschriftung je Grund: „Mikro ist stumm“,
  „Verbinde …“, „Gesperrt: Nur E2E senden“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J1-10 „Ton aus AUS“

- **Wo:** `FunkBar.tsx`: „Mikro stumm AN/AUS“, „Ton aus AN/AUS“.
- **Was er erlebt:** Der Normalzustand liest sich „Ton aus AUS“, also eine
  doppelte Verneinung. Im Kanalbaum heißt derselbe Zustand „Mikro aus“ und
  „Ton aus“.
- **Vorschlag:** Positiv benennen und den Zustand zeigen: „Mikro AN / STUMM“,
  „Ton AN / AUS“. Dieselben Wörter im Kanalbaum.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für die Texte. Schluss, dass es verwirrt.

---

## Reise 2: Alltag

**Person:** Mira, seit Wochen Mitglied auf zwei Servern, abends im selben
Funkkanal, schreibt nebenher.

### J2-1 Start mit gesperrtem Schlüsselbund landet auf „Mesh“

- **Wo:** `ServerShell.tsx`, Berechnung von `shown`.
- **Was sie erlebt:** Ohne „Passphrase merken“ öffnet die App auf dem Reiter
  „Mesh“, auch wenn zuletzt ein Server offen war. Daneben steht ein Reiter
  „Entsperren“, den sie anklicken muss.
- **Vorschlag:** War zuletzt ein Server-Reiter offen und ist der
  Schlüsselbund gesperrt, sofort den Entsperr-Dialog zeigen.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J2-2 Die App merkt sich weder den offenen Textkanal noch den Funkkanal

- **Wo:** `ServerView.tsx` (`selected` ist reiner Komponentenzustand, die
  Ansicht hängt am Schlüssel `key={sid}`); kein automatisches Betreten in
  `ServerShell.tsx`.
- **Was sie erlebt:** Nach jedem Start und nach jedem Wechsel des
  Server-Reiters zeigt die rechte Seite wieder die Mitgliederliste; den
  Textkanal muss sie neu anklicken. In ihren Funkkanal klickt sie jeden
  Abend selbst.
- **Vorschlag:** Den zuletzt offenen Kanal je Server im lokalen Speicher
  halten und wieder öffnen. Für den Funk kein stilles Betreten (das Mikrofon
  soll nie ungefragt aufgehen), aber ein Knopf an prominenter Stelle:
  „Zurück in *Kanalname*“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J2-3 Angefangener Text und angehängte Dateien gehen bei Verbindungsabriss und Kanalwechsel verloren

- **Wo:** `ServerView.tsx`: `if (!online) right = <ConnNotice …/>` ersetzt die
  rechte Seite; `TextView` hält `draft`, `picked`, `pending`, `replyTo` als
  eigenen Zustand und hängt an `key={channel.id}`.
- **Was sie erlebt:** Sie schreibt einen langen Absatz, hängt zwei Bilder
  an. Die Verbindung fällt für Sekunden aus (WLAN, Serverneustart). Die
  rechte Seite zeigt „Keine Verbindung, neuer Versuch läuft.“ Kommt der
  Server zurück, ist das Eingabefeld leer und die Anhänge sind weg; auch
  eine fehlgeschlagene Nachricht mit „Erneut senden“ ist verschwunden.
  Dasselbe geschieht, wenn sie kurz in einen anderen Kanal, auf die
  Mitgliederliste oder auf einen anderen Reiter schaut.
- **Warum ein Problem:** Das ist Verlust von Arbeit ohne Warnung. Der Code
  von `TextView` ist für den Offline-Fall sogar vorbereitet (Platzhalter
  „Der Server ist nicht erreichbar.“, gesperrtes Feld), wird aber nie
  erreicht, weil die ganze Ansicht ausgehängt wird.
- **Vorschlag:** (a) Bei „nicht online“ den Verlauf stehen lassen und die
  Verbindungsmeldung darüber zeigen; (b) den Entwurf je Kanal außerhalb der
  Komponente halten (in dem Zustand, in dem auch die geladenen Verläufe
  liegen), damit er Kanal- und Reiterwechsel übersteht. Angehängte Dateien
  dürfen beim Wechsel wegfallen, dann aber mit einer Zeile, die es sagt.
- **Aufwand / Art:** klein bis mittel · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J2-4 Die Mitgliederliste verschwindet, sobald ein Kanal offen ist

- **Wo:** `ServerView.tsx`: rechte Seite ist entweder `TextView` oder
  `MemberList`; `onSelect` schaltet um (`s === id ? null : id`).
- **Was sie erlebt:** Mit offenem Textkanal sieht sie nicht, wer online ist.
  Zurück zur Mitgliederliste kommt man nur, indem man den offenen Kanal im
  Baum noch einmal anklickt (bei Funkkanälen den Knopf „Chat“ noch einmal).
  Das steht nirgends.
- **Vorschlag:** Kurzfristig ein sichtbarer Umschalter in der Kopfzeile der
  rechten Seite („Mitglieder“ / „Verlauf“). Besser: die Mitgliederliste als
  eigene, einklappbare Spalte rechts neben dem Verlauf. Das ist eine Frage
  der Aufteilung, keine der Optik; die Vorgabe „darf nicht wie Discord
  aussehen“ (umrandete Zeilen, keine Avatare) bleibt davon unberührt.
- **Aufwand / Art:** klein (Umschalter) bzw. mittel (Spalte) · nur
  Oberfläche.
- **Gewissheit:** Sicher (Code).

### J2-5 Ungelesenes: kein Zeichen am Reiter, keine Marke im Verlauf

- **Wo:** `tabMark` in `lib/singularity.ts` (nur Verbindungszustände),
  `TextView.tsx` (`onRead(lastSeq)` beim Laden, Rollen ans Ende).
- **Was sie erlebt:** Im Kanalbaum trägt ein Kanal das Schild „NEU“. Am
  Server-Reiter steht nichts; ist sie auf Server A oder im Mesh, erfährt sie
  von Neuem auf Server B nichts. Öffnet sie einen Kanal mit vielen neuen
  Nachrichten, steht sie am Ende des Verlaufs, und der Kanal gilt sofort als
  gelesen; wo das Neue anfing, zeigt nichts. Ist sie hochgescrollt und es
  kommt etwas, erscheint kein Hinweis.
- **Vorschlag:** (a) Punkt am Server-Reiter, wenn dort ein Kanal ungelesen
  ist (die Daten liegen vor: `text_heads` und die lokalen Lesestände);
  (b) Trennzeile „Neu seit deinem letzten Besuch“ an der gemerkten Stelle;
  (c) Knopf „Neue Nachrichten ↓“, wenn man nicht am Ende steht. Zähler und
  Benachrichtigung für Erwähnungen sind schon geplant (Eintrag B3, Stufe 2);
  das hier ist die allgemeine Ungelesen-Anzeige und braucht kein Protokoll.
- **Aufwand / Art:** klein (a), mittel (b, c) · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J2-6 Suche: Ein Klick auf einen älteren Treffer tut scheinbar nichts

- **Wo:** `TextView.tsx`, Trefferliste; Tooltip „Älter als der geladene
  Verlauf“.
- **Was sie erlebt:** Sie sucht eine Nachricht von vor drei Wochen, der
  Treffer erscheint, sie klickt. Die Trefferliste schließt sich, der Verlauf
  steht, wo er war. Nur der Tooltip hat es vorher angekündigt. Ein Treffer
  aus einem anderen Kanal öffnet diesen Kanal, springt aber nicht zur
  Nachricht.
- **Vorschlag:** Kurzfristig den Treffer nicht schließen, sondern den
  ganzen Text der Nachricht in der Trefferliste aufklappen und dazusagen
  „Älter als der geladene Verlauf“. Richtig: den Verlauf bis zu dieser
  Nachricht nachladen und dorthin springen.
- **Aufwand / Art:** klein (aufklappen) · nur Oberfläche. Nachladen bis zur
  Stelle: mittel; ob der vorhandene Befehl `sg_text_history` mit `before`
  dafür reicht oder ein „um diese Nachricht herum“ fehlt, habe ich nicht
  geprüft.
- **Gewissheit:** Sicher (Code).

### J2-7 Antwort auf eine nicht geladene Nachricht führt nirgends hin

- **Wo:** `TextView.tsx`, Knopf `.sg-reply` mit `disabled`, wenn die
  beantwortete Nachricht nicht geladen ist.
- **Was sie erlebt:** Die Zitatzeile „↳ Name Auszug“ ist dann nicht
  anklickbar, ohne Erklärung.
- **Vorschlag:** Tooltip „Die beantwortete Nachricht ist älter als der
  geladene Verlauf“; mit dem Nachladen aus J2-6 fällt der Fall weg.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J2-8 Kein Fortschritt beim Hochladen

- **Wo:** `TextView.tsx`, wartende Nachricht: „wird hochgeladen …“,
  „hochgeladen“, „nicht hochgeladen“.
- **Was sie erlebt:** Bei einer großen Datei steht lange „wird hochgeladen …“
  ohne Anteil. Abbrechen lässt es sich nicht; „Verwerfen“ gibt es erst nach
  einem Fehlschlag.
- **Vorschlag:** Anteil in Prozent je Datei und ein „Abbrechen“ an der
  wartenden Nachricht.
- **Aufwand / Art:** mittel · Shell (der Client-Kern muss den Fortschritt
  melden), kein Protokoll.
- **Gewissheit:** Sicher (Code), dass nichts angezeigt wird. Schluss für die
  Dauer.

### J2-9 Ein Klick auf einen anderen Funkkanal wechselt sofort

- **Wo:** `ChannelTree.tsx`, `onClick` der Kanalzeile; `ServerShell.onVoice`.
- **Was sie erlebt:** Jeder einfache Klick auf eine FUNK-Zeile verlässt den
  eigenen Kanal und betritt den anderen, ohne Rückfrage. Der Chat eines
  Funkkanals liegt auf einem kleinen Knopf „Chat“ in derselben Zeile.
- **Warum ein Problem:** Wer den Chat lesen will und daneben trifft, steht
  mitten im Raid in einem fremden Kanal. TeamSpeak verlangt dafür einen
  Doppelklick.
- **Vorschlag:** Kein Doppelklick erzwingen (Discord-Gewohnte erwarten den
  einfachen Klick), aber: Solange man schon in einem Funkkanal ist, öffnet
  ein Klick auf einen anderen eine kurze Rückfrage direkt an der Zeile
  („Wechseln?“ mit Enter), abschaltbar in den Einstellungen. Oder: Klick auf
  den Namen öffnet den Chat, ein eigener Knopf „Betreten“ wechselt.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für das Verhalten. Schluss für die
  Fehlklicks; das hängt davon ab, wie groß der Knopf „Chat“ wirklich ist.

### J2-10 „Verlassen“ in der Funk-Leiste und „Server verlassen“ im Menü

- **Wo:** `FunkBar.tsx` („Verlassen“), `ServerMenu.tsx` („Server verlassen“,
  endgültig).
- **Was sie erlebt:** Dasselbe Wort für „Funkkanal verlassen“ (harmlos) und
  „Mitgliedschaft für immer aufgeben“. Der zweite Fall hat einen deutlichen
  Dialog, das ist gut; die Wortgleichheit bleibt eine Falle.
- **Vorschlag:** In der Leiste „Funk verlassen“. Im Menü „Mitgliedschaft
  beenden …“ oder „Server endgültig verlassen …“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für die Texte.

### J2-11 GIF, Bild, Antwort, Bearbeiten: funktioniert nach Code, mit drei Kleinigkeiten

- **Wo:** `TextView.tsx`.
- **Was sie erlebt:** „Datei anhängen“, Ziehen, Einfügen, „GIF“,
  „Antworten“, „Bearbeiten“, „Löschen“ mit „Wirklich löschen?“ sind da und
  schlüssig. Drei Stellen:
  1. Ein Klick auf ein GIF in der Suche **sendet sofort**, ohne Vorschau im
     Eingabefeld. Ein Fehlklick steht im Kanal.
  2. Die Knöpfe „Antworten / Bearbeiten / Löschen“ sind unsichtbar, bis die
     Maus über der Nachricht ist (`visibility: hidden`). Per Tastatur sind
     sie damit nicht erreichbar, solange nichts anderes in der Nachricht den
     Fokus hat (siehe Q3-2).
  3. Der Platzhalter der GIF-Suche ist englisch („Search KLIPY“). Das
     verlangt KLIPY, es wirkt aber wie ein Übersetzungsfehler.
- **Vorschlag:** Zu 1: Rückfrage sparen, aber die gesendete eigene Nachricht
  hat ja „Löschen“; ein Hinweis in der Suche „Ein Klick sendet das GIF“
  genügt. Zu 3: darunter klein „Suchfeld nach den Regeln von KLIPY
  beschriftet“ oder nichts tun.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

---

## Reise 3: Raid-Abend

**Person:** Henrik, Raidleiter, 15 Jahre TeamSpeak, will drei Staffeln
führen: allen etwas durchsagen, mit den Staffelführern leise reden, einem
einzelnen Spieler etwas sagen.

### J3-1 Es gibt kein einzelnes Bild „wer hört mich jetzt“

- **Wo:** `FunkBar.tsx` (Halte-Knöpfe mit Zahl, „SENDET an …“),
  `WhisperEditor.tsx` (ausklappbar „Wer gerade Empfänger ist“),
  `ChannelTree.tsx` (Personen im eigenen Kanal).
- **Was er erlebt:** Die Antwort ist auf drei Orte verteilt. Für den eigenen
  Kanal: die Liste unter dem Kanal im Baum. Für eine Flüsterliste: eine Zahl
  am Knopf; die Namen dahinter nur im Bearbeiten-Dialog hinter einem
  Aufklapper. Für den Führungskreis: nur die Zahl, die Namen nirgends (der
  Tasten-Dialog des Führungskreises hat keine Empfängerliste). Während er
  sendet, zeigt der Knopf das Ziel („SENDET an Alle Staffeln“), das ist gut.
- **Warum ein Problem:** Vor dem Drücken will ein Raidleiter wissen, wer
  zuhört. Eine Zahl sagt nicht, ob der richtige Staffelführer dabei ist.
- **Vorschlag:** Am Halte-Knopf ein Aufklapper oder Tooltip mit den Namen
  der freigegebenen Empfänger (die Daten liegen in `funk.targets` vor),
  beim Führungskreis ebenso. Größer gedacht: eine feste Zeile in der
  Funk-Leiste „Hört dich gerade: …“, die dem gehaltenen Ziel folgt (siehe
  „Größere Ideen“).
- **Regel beachtet:** Namen stehen nur zur Anzeige da; wer Schlüssel
  bekommt, entscheidet weiter der Funk-Kern nach Fingerabdruck.
- **Aufwand / Art:** klein (Tooltip) bis mittel (Zeile) · nur Oberfläche.
- **Gewissheit:** Sicher (Code), wo was steht. Schluss, dass die Zahl nicht
  reicht.

### J3-2 Der wichtigste Satz fehlt im Editor: Der eigene Kanal hört beim Flüstern nicht mit

- **Wo:** `WHISPER_MODE_HINT` in `lib/singularity.ts`: „Von dir an einzelne
  Personen, egal in welchem Kanal sie sind.“ / „Von dir in einen oder
  mehrere Kanäle: Alle dort hören dich.“
- **Was er erlebt:** Nirgends in der Oberfläche steht, dass die eigene
  Staffel ihn nicht hört, solange er eine Flüstertaste hält, und dass bei
  mehreren gehaltenen Tasten die zuletzt gedrückte gilt. Das steht im
  Changelog und im Entwurf.
- **Vorschlag:** Im Editor unter dem Modus: „Solange du flüsterst, hört dich
  dein eigener Kanal nicht.“ Im Tooltip des Halte-Knopfs: „Halten zum
  Flüstern · dein Kanal hört dich dabei nicht“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J3-3 Zwei Vokabulare für dieselbe Sache

- **Wo:** `WHISPER_MODE_LABEL` („Gruppe“, „Raum“); Empfängerseite
  `whisperLine` („direkt“, „Durchsage“, „Führungskreis“); Rechte in
  `PERM_LIST` („In Kanäle flüstern“).
- **Was er erlebt:** Er legt eine Liste im Modus „Raum“ an. Seine Leute
  sehen „◂ Henrik · Durchsage“. Im Rollen-Dialog heißt das Recht dazu „In
  Kanäle flüstern“. Drei Wörter, ein Ding.
- **Vorschlag:** Ein Paar festlegen und überall benutzen: **„An Personen“**
  und **„Durchsage (in Kanäle)“**. Empfängerzeile: „◂ Henrik · an dich“ bzw.
  „◂ Henrik · Durchsage“. Recht: „Durchsagen in Kanäle machen“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J3-4 Flüsterlisten lassen sich nur einrichten, während man im Funk steht

- **Wo:** `ServerShell.tsx`, Einstellungsabschnitt: „Flüsterlisten und ihre
  Tasten richtest du ein, während du in einem Funk-Kanal bist: Kanal
  betreten, dann hier oder unten in der Funk-Leiste unter „Flüstern“.“
- **Was er erlebt:** Am Nachmittag vor dem Raid kann er nichts vorbereiten,
  ohne in einen Kanal zu gehen. Die Listen liegen nur im lokalen Speicher
  dieses Geräts; sie sind nicht Teil des Identitäts-Exports. Auf dem zweiten
  Rechner legt er alles neu an.
- **Vorschlag:** Den Editor auch ohne Funksitzung öffnen (Mitglieder,
  Kanäle und Fingerabdrücke stehen im Snapshot; die Empfängerliste zeigt
  dann wie heute „Erst im Funk bekannt.“). Später: Listen in eine Datei
  sichern und laden.
- **Aufwand / Art:** mittel · nur Oberfläche (die Listen hängen heute an
  `funkServer`).
- **Gewissheit:** Sicher (Code).

### J3-5 Während die Listen übergeben werden, sind die Flüster-Knöpfe ohne Grund grau

- **Wo:** `ServerShell.tsx` (`trustState`), `FunkBar.tsx` (`whisperOff`);
  `TRUST_PENDING_TEXT` ist definiert, wird aber nirgends angezeigt.
- **Was er erlebt:** Nach dem Betreten und nach jeder Listenänderung sind
  die Halte-Knöpfe kurz gesperrt. Nur der Fehlerfall hat einen Text.
- **Vorschlag:** Den vorhandenen Text „Deine Flüsterlisten werden übergeben.
  Flüstern ist so lange gesperrt.“ anzeigen, wenn der Zustand länger als
  etwa eine halbe Sekunde dauert.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code). Wie lange der Zustand am Bildschirm
  wirklich dauert: nicht beurteilbar.

### J3-6 Personen wählen bei 200 Mitgliedern

- **Wo:** `WhisperEditor.tsx`, Auswahlliste (`.sg-wl-pick`, höchstens 150 px
  hoch), alphabetisch, ohne Suche; Kanäle ohne Kategorie-Überschriften (die
  Kategorie steht blass hinter dem Namen).
- **Was er erlebt:** Um vier Staffelführer anzukreuzen, rollt er durch alle
  Mitglieder in einem niedrigen Fenster. Wer gerade online oder im Funk ist,
  sieht er dort nicht.
- **Vorschlag:** Filterfeld über der Liste, Gewählte zuerst, dahinter eine
  Marke „online“ / „im Funk: *Kanal*“. Der Fingerabdruck bleibt in jeder
  Zeile stehen, wie heute.
- **Regel beachtet:** Der Filter nach Namen hilft nur beim Auswählen;
  gespeichert und geprüft wird weiter Kennung plus Fingerabdruck.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für Aufbau und Höhe. Schluss für die Mühe.

### J3-7 „Liste löschen“ im Editor löscht ohne Rückfrage

- **Wo:** `WhisperEditor.tsx` („Liste löschen“ ruft `onDelete` direkt);
  in den Einstellungen dagegen „Löschen“ → „Wirklich löschen?“.
- **Vorschlag:** Dieselbe Zwei-Schritt-Rückfrage wie in den Einstellungen.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J3-8 Commander werden: nur über Rechtsklick auf den eigenen Namen oder tief in den Einstellungen

- **Wo:** `ChannelTree.tsx` (Menü an der eigenen Zeile im Funkkanal:
  „Commander werden“ / „Commander abgeben“), `ServerShell.tsx`
  (Einstellungen, Abschnitt „Flüstern und Führungskreis (Server-Funk)“).
- **Was er erlebt:** Der Knopf „◆ Führungskreis“ erscheint in der Leiste
  erst, wenn er Commander ist. Wie er es wird, sagt die Leiste nicht. An
  seiner Zeile im Baum gibt es zwar einen kleinen Knopf „⋯“, aber er muss
  wissen, dass er dort suchen soll.
- **Vorschlag:** Wer das Recht hat und im Funk steht, sieht in der
  Flüster-Zeile der Leiste einen Knopf „Commander werden“; als Commander
  steht dort „◆ Commander · abgeben“.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J3-9 „Commander“, „Kommandant“, „Kanal-Commander“, „Führungskreis“

- **Wo:** Oberfläche: „Commander“ (Baum, Leiste, Menüs); Rollen-Dialog
  (`PERM_LIST`): „Kommandant sein“, „Kommandanten ernennen“; Einstellungen:
  „Recht „Kanal-Commander““.
- **Was er erlebt:** Der Besitzer sucht im Rollen-Dialog das Recht, das die
  App an anderer Stelle „Kanal-Commander“ nennt, und findet „Kommandant
  sein“.
- **Vorschlag:** Ein Wort. Da Baum, Leiste, Changelog und README „Commander“
  sagen: Rechte in „Commander sein“ und „Commander ernennen“ umbenennen, den
  Hinweis in den Einstellungen auf genau diesen Wortlaut.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J3-10 „Nur E2E senden“: gut gebaut, schwer zu deuten

- **Wo:** `FunkBar.tsx`, Schalter „Nur E2E senden AN/AUS“, Tooltip „In einen
  Kanal im Standard-Modus sendest du erst nach ausdrücklicher Bestätigung“;
  Meldung `STANDARD_BLOCKED_TEXT` mit „In diesem Kanal trotzdem senden“.
- **Was er erlebt:** Der Ablauf im gesperrten Fall ist klar (Meldung, Grund,
  ein Knopf). Der Schalter selbst steht für jeden dauerhaft in der ersten
  Knopfreihe zwischen „Sprechen“ und „Chat“. Was „E2E“ und „Standard-Modus“
  bedeuten, steht nur in der Fußzeile der Serveransicht. Der Schalter gilt
  je Server; das sagt er nicht. Und: Er betrifft das Flüstern nicht
  (Changelog), was in der Leiste nicht steht.
- **Vorschlag:** Beschriftung „Nur verschlüsselt senden“; Tooltip: „Gilt für
  diesen Server. In Kanälen, die der Server mithören kann, sendest du erst
  nach Bestätigung. Flüstern ist immer verschlüsselt.“ Den Schalter aus der
  ersten Reihe in die Einstellungen des Servers oder hinter ein Schloss-Feld
  neben dem Kanalnamen verlegen; in der Leiste bleibt der Zustand sichtbar.
- **Regel beachtet:** Was gesendet werden darf, entscheidet weiter der
  Funk-Kern; der Vorschlag ändert nur Ort und Wortlaut des Schalters.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für Texte und Ort. Schluss für die
  Verständlichkeit.

### J3-11 Der unverschlüsselte Zustand hat kein eigenes Zeichen

- **Wo:** `ChannelTree.tsx` und `FunkBar.tsx`: Schild „E2E“ nur, wenn der
  Kanal verschlüsselt ist; sonst nichts. Kein Tooltip am Schild.
- **Was er erlebt:** „Server kann mithören“ ist der Zustand ohne Marke. Wer
  die Fußzeile nicht gelesen hat, deutet das Fehlen eines Schilds nicht als
  Aussage.
- **Vorschlag:** In der Funk-Leiste immer ein Schild: „E2E“ oder
  „STANDARD“, beide mit Tooltip („Der Server kann diesen Kanal nicht
  mithören.“ / „Der Server kann diesen Kanal mithören.“). Im Baum reicht das
  Schild „E2E“ mit Tooltip.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J3-12 Halte-Knöpfe lassen los, wenn die Maus vom Knopf rutscht

- **Wo:** `FunkBar.tsx`, `onPointerLeave={up}` an „Sprechen“ und an den
  Halte-Knöpfen.
- **Was er erlebt:** Wer mit der Maus hält und dabei leicht verrutscht,
  bricht die Durchsage ab.
- **Vorschlag:** Beim Drücken den Zeiger festhalten (`setPointerCapture`)
  und erst beim Loslassen enden. Für Raidleiter ist die Taste ohnehin der
  Hauptweg; das betrifft vor allem Systeme, auf denen die Taste nur im
  Vordergrund wirkt.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für das Verhalten. Schluss, wie oft es
  stört.

---

## Reise 4: Eine Community betreiben

**Personen:** Sabine setzt den Server auf und wird Besitzerin. Olli ist
Moderator.

### J4-1 Der Hinweis zum Besitzer-Code ist veraltet

- **Wo:** `AddServerDialog.tsx`, Schritt 3: „Wenn du ihn hostest: Code aus
  dem Server-Log eingeben.“; `ServerMenu.tsx`, Dialog „Besitzer-Code
  eingeben“: „Wenn du diesen Server hostest: Code aus dem Server-Log
  eingeben.“
- **Was sie erlebt:** Sie sucht den Code im Log. Dort steht er nicht mehr
  (Changelog „Der Besitzer-Code steht nicht mehr im Server-Log“;
  `deploy/singularity/README.md`: `subraum-singularity owner-code`).
- **Vorschlag:** Text an beiden Stellen: „Wenn du diesen Server betreibst:
  Hol dir den Code auf dem Host mit `subraum-singularity owner-code`.“
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code und Doku).

### J4-2 Die erste Einladung muss sie von Hand zu einem Link zusammensetzen

- **Wo:** `deploy/singularity/README.md` („Ausgegeben wird nur der Code“),
  `AddServerDialog.tsx` (Feld „Einladungslink“ nimmt nur `subraum://s/…`).
- **Was sie erlebt:** Der Server gibt 26 Zeichen aus. Die App will einen
  Link der Form `subraum://s/<host[:port]>/<code>?fp=<sha256>`, den Sabine
  aus Adresse, Code und dem Fingerabdruck aus dem Log selbst baut. Tippt sie
  nur den Code ein: „Kein gültiger Einladungslink.“
- **Vorschlag:** (a) Im Dialog ein zweiter Weg „Ich habe nur einen Code“ mit
  den Feldern Adresse und Code; die Zertifikatsfrage kommt dann wie heute.
  (b) Der Befehl `invite` gibt den fertigen Link aus, wenn der Server seine
  öffentliche Adresse kennt.
- **Aufwand / Art:** klein (a) · nur Oberfläche; (b) klein · Server, kein
  Protokoll. Ob der Server seine öffentliche Adresse kennt, habe ich nicht
  geprüft.
- **Gewissheit:** Sicher (Code und Doku).

### J4-3 „Besitzer-Code eingeben“ steht für jedes Mitglied im Menü, immer

- **Wo:** `ServerMenu.tsx`: der Eintrag wird ohne Bedingung angefügt.
- **Was Mitglieder erleben:** Jeder sieht im Server-Menü einen Eintrag, der
  ihn nichts angeht und zum Raten einlädt.
- **Vorschlag:** Den Eintrag ans Ende des Menüs unter einen Trenner setzen
  und „Ich betreibe diesen Server …“ nennen. Ganz ausblenden geht nicht
  ohne Weiteres, weil ein Betreiber laut Doku auch später einen weiteren
  Besitzer per Code ernennen kann.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J4-4 Die Statuszeile nennt einen Admin „Mitglied“

- **Wo:** `ServerView.tsx`: `me.roles.includes("owner") ? "Besitzer" :
  "Mitglied"`.
- **Was Olli erlebt:** Oben steht „Ich Olli · Mitglied“, obwohl er Moderator
  ist. Die Mitgliederliste zeigt seine höchste Rolle richtig.
- **Vorschlag:** Dort dieselbe Funktion wie in der Mitgliederliste benutzen
  (`topRole`).
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J4-5 Moderation gibt es nur per Rechtsklick in der Mitgliederliste

- **Wo:** `MemberList.tsx` (`onContextMenu` an der Zeile, kein Knopf);
  `ChannelTree.tsx` (das Menü einer Person im Funkkanal bietet nur
  „Lautstärke…“, Commander-Einträge und „Flüstern blockieren“).
- **Was Olli erlebt:** Jemand stört im Funkkanal. Olli sieht ihn im
  Kanalbaum, dort gibt es „⋯“, aber ohne „Stummschalten“, „Entfernen
  (Kick)“, „Bannen“. Er muss den offenen Textkanal im Baum ein zweites Mal
  anklicken, damit rechts die Mitgliederliste erscheint (J2-4), den Störer
  in der flachen Liste suchen und rechtsklicken. Die Mitgliederzeile hat
  keinen sichtbaren Hinweis auf ein Menü. Einzige Abkürzung: Ziehen in einen
  anderen Kanal, mit dem Tooltip „Ziehen, um in einen anderen Funkkanal zu
  verschieben“.
- **Warum ein Problem:** Moderation muss in Sekunden gehen, und zwar dort,
  wo man die Person sieht.
- **Vorschlag:** (a) An jeder Mitgliederzeile ein Knopf „⋯“, der dasselbe
  Menü öffnet (wie im Kanalbaum schon gebaut). (b) Dieselben
  Moderationseinträge auch im Personen-Menü des Kanalbaums. (c) Ein Klick
  auf einen Autorennamen im Textverlauf öffnet dasselbe Menü.
- **Aufwand / Art:** klein bis mittel · nur Oberfläche (`memberActions`
  liegt als reine Funktion vor).
- **Gewissheit:** Sicher (Code).

### J4-6 „Stummschalten (für alle, bis es aufgehoben wird)“

- **Wo:** `MemberList.tsx`, Menüeintrag.
- **Was Olli erlebt:** Der Eintrag lässt sich als „alle stummschalten“
  lesen. Eine Rückfrage gibt es nicht; ein Klick wirkt sofort. Das ist für
  eine umkehrbare Aktion in Ordnung, der Wortlaut nicht.
- **Vorschlag:** „Stummschalten (niemand hört ihn mehr)“ bzw. bei bekanntem
  Namen „*Name* für alle stummschalten“; Gegenstück „Stummschaltung
  aufheben“ bleibt.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für den Text. Schluss für die Fehldeutung.

### J4-7 Kanal anlegen bietet „Forum“ an, obwohl es das Forum nicht gibt

- **Wo:** `common.tsx` (`NameDialog`, Auswahl „Funk / Text / Forum“);
  `ServerView.tsx`: „Forum folgt in einem späteren Ausbauschritt.“
- **Was Sabine erlebt:** Sie legt ein Forum an und bekommt einen Kanal, der
  nur diese Zeile und die Mitgliederliste zeigt.
- **Vorschlag:** Die Auswahl „Forum“ sperren und mit „folgt“ beschriften,
  bis Eintrag B4 gebaut ist. Außerdem: die Vorgabe der Art ist „Funk“; nach
  dem Anlegen eines Textkanals sollte der Dialog die letzte Wahl behalten.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J4-8 Leerer Server: „Noch keine Kanäle.“ und ein Knopf „+ Kategorie“

- **Wo:** `ChannelTree.tsx`.
- **Was Sabine erlebt:** Sie muss wissen, dass erst eine Kategorie und
  darin ein Kanal anzulegen ist. Der Knopf „+ Kategorie“ steht am Ende des
  Baums.
- **Vorschlag:** Für Verwalter im leeren Zustand zwei Zeilen: „Lege zuerst
  eine Kategorie an, dann darin Kanäle.“ mit dem Knopf direkt darunter; und
  danach ein Verweis „Leute einladen“ (öffnet „Einladungen“).
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für den Leerzustand. Ob ein frischer Server
  mit Kanälen startet, habe ich nicht geprüft.

### J4-9 Einladungen: Der Link ist nur einmal zu sehen, die Liste sagt nicht, wofür eine Einladung war

- **Wo:** `InvitesDialog.tsx`: „Dieser Link wird nur jetzt angezeigt.“;
  Listeneinträge „Erstellt …“, „läuft nicht ab“, „0 / ∞ genutzt“, Zustand,
  „Widerrufen“.
- **Was Sabine erlebt:** Der Dialog lässt sich, solange der neue Link
  dasteht, nicht versehentlich schließen; das ist gut gelöst. Später sieht
  sie fünf aktive Einladungen und weiß nicht, welche sie wem gegeben hat.
  Ohne Eingabe gilt eine neue Einladung unbegrenzt lange und beliebig oft;
  das steht nur indirekt da („optional“).
- **Vorschlag:** (a) Unter den Feldern im Klartext: „Leer: gilt
  unbegrenzt.“ und eine vorbelegte Vorgabe (etwa 7 Tage, 10 Nutzungen), die
  man leeren kann. (b) Ein Notizfeld je Einladung („für wen“).
- **Aufwand / Art:** (a) klein · nur Oberfläche; (b) Protokoll (neues Feld),
  gehört in die Anforderungsliste.
- **Gewissheit:** Sicher (Code).

### J4-10 Rollen: Rang als Zahl, 19 Rechte ohne Gruppen

- **Wo:** `Moderation.tsx` (`RolesDialog`), `PERM_LIST`.
- **Was Sabine erlebt:** „Rang (0 bis N)“, Vorgabe 100 für eine neue Rolle;
  die Erklärung „Wer einen höheren Rang hat, steht über den anderen …“
  steht auf der Listenseite, nicht im Bearbeiten-Formular. Die Rechte sind
  eine flache Liste; was „Server verwalten“ umfasst, steht nirgends. Gut:
  Rechte, die man selbst nicht hat, sind gesperrt mit Tooltip „Dieses Recht
  hast du selbst nicht.“
- **Vorschlag:** Die Rang-Erklärung auch im Formular; daneben die Ränge der
  vorhandenen Rollen zum Einordnen („Admin 900 · Moderator 500 · …“). Rechte
  in drei Gruppen mit Zwischenüberschrift (Alltag / Funk / Verwaltung) und
  je einer halben Zeile Erklärung an den gefährlichen. Größer: Rollen per
  „Nach oben / Nach unten“ ordnen statt Zahlen tippen.
- **Aufwand / Art:** klein (Texte, Gruppen) bis mittel (Ordnen) · nur
  Oberfläche.
- **Gewissheit:** Sicher (Code) für den Aufbau. Schluss für die Mühe. Die
  genannten Rangzahlen sind Beispiele, nicht nachgeschlagen.

### J4-11 Kick, Bann, Besitzübertragung: sorgfältig, mit einer Wortfrage

- **Wo:** `Moderation.tsx` (`RemoveDialog`, `TransferOwnerDialog`).
- **Was sie erleben:** Beide Dialoge sagen klar, was folgt, zeigen den
  Fingerabdruck („Der Name allein sagt nicht, wer das ist.“), der Bann
  erklärt die Adresssperre ausführlich, die Besitzübertragung verlangt ein
  Häkchen. Das ist gut. Zwei Kleinigkeiten: Die Dialoge schreiben
  „Fingerprint“, der Rest der App „Fingerabdruck“. Und der Grund-Text
  „Grund (optional, steht im Protokoll)“ sagt nicht, ob der Betroffene ihn
  sieht (nach dem Code der Oberfläche sieht er ihn nicht; er liest nur „Du
  wurdest von diesem Server entfernt. …“).
- **Vorschlag:** „Fingerabdruck“ überall. Beim Grund: „Steht im
  Moderationsprotokoll. Das Mitglied sieht ihn nicht.“
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für die Oberfläche.

### J4-12 Bannliste und Moderationsprotokoll: lesbar, ohne Filter

- **Wo:** `Moderation.tsx` (`BansDialog`, `AuditDialog`): „Die letzten 200
  Einträge, neueste zuerst.“
- **Was Olli erlebt:** Beides sind einfache Listen in einem 420 px breiten
  Dialog. „Aufheben“ in der Bannliste wirkt ohne Rückfrage. Im Protokoll
  lässt sich nicht nach Person oder Art filtern.
- **Vorschlag:** Ein Filterfeld über beiden Listen (filtert im Geladenen).
  Bei „Aufheben“ die Zwei-Schritt-Rückfrage wie beim Löschen einer Rolle.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code). Die Breite steht in `singularity.css`; wie
  eng es wirkt, ist ein Schluss.

### J4-13 Serverpasswort: gut erklärt

- **Wo:** `Moderation.tsx` (`PasswordDialog`).
- **Befund:** Der Dialog sagt den Ist-Zustand, wen es betrifft und dass sich
  das alte Passwort nicht anzeigen lässt. Nichts zu ändern außer der
  Schreibweise (im Beitritts-Dialog „Server-Passwort“, hier
  „Serverpasswort“).
- **Gewissheit:** Sicher (Code).

---

## Reise 5: Wenn etwas schiefgeht

### J5-1 Verbindungsabriss: Zustand klar, Arbeit weg

- **Wo:** `ConnNotice.tsx`, Reiter-Marke `tabMark` („…“, „OFFLINE“,
  „GESTOPPT“, „ZERT“).
- **Was man erlebt:** „Keine Verbindung, neuer Versuch läuft.“ mit „Neu
  verbinden“; der Baum bleibt stehen. Das ist verständlich. Der Verlauf ist
  in dieser Zeit nicht lesbar und der Entwurf geht verloren (J2-3). Die
  Marke „ZERT“ am Reiter ist ein Kürzel, das niemand deutet; „GESTOPPT“ sagt
  nicht, warum.
- **Vorschlag:** J2-3 umsetzen. Reiter-Marken: „ZERTIFIKAT“ oder ein „!“ mit
  Tooltip; bei „GESTOPPT“ den Grund als Tooltip (der Text liegt vor).
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J5-2 Gekickt, gebannt, „Server kennt dich nicht mehr“

- **Wo:** `ConnNotice.tsx`, `ERROR_TEXTS`.
- **Was man erlebt:** Gekickt: „Du wurdest von diesem Server entfernt. Mit
  einer neuen Einladung kannst du wieder beitreten.“ mit „Aus der Liste
  entfernen“. Das ist gut: Ursache und nächster Schritt. Gebannt: „Du
  wurdest von diesem Server gebannt.“ mit demselben Knopf; ohne Grund, das
  ist vertretbar. Bei `unknown-user` („Der Server kennt dich nicht mehr. Du
  wurdest entfernt oder der Server wurde neu aufgesetzt.“) bietet die
  Meldung aber nur „Neu verbinden“ an, das wieder scheitert; „Aus der Liste
  entfernen“ fehlt dort.
- **Vorschlag:** `unknown-user` wie `kicked` behandeln (Knopf „Aus der Liste
  entfernen“, Satz „Für einen neuen Beitritt brauchst du eine Einladung.“).
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J5-3 Zertifikat geändert: vorbildlich, ein Satz fehlt

- **Wo:** `ConnNotice.tsx` (`CertChanged`).
- **Was man erlebt:** „Das Zertifikat dieses Servers hat sich geändert.
  Bestätige nur, wenn der Betreiber das angekündigt hat.“, „Bisher“ und
  „Jetzt“ nebeneinander, „Erneut versuchen“ als neutraler Knopf, die beiden
  folgenreichen Knöpfe als Gefahr markiert, nichts vorfokussiert. Für den
  Fall ohne gemerkten Fingerabdruck erklärt der Text sogar die Anmeldeseite
  eines WLANs. Das ist die beste Fehlermeldung der App.
- **Vorschlag:** Einen Satz, was ein Mitglied tun soll: „Im Zweifel: Frag
  den Betreiber auf einem anderen Weg nach dem neuen Fingerabdruck.“
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J5-4 Passphrase vergessen: kein Ausweg

- **Wo:** `VaultDialog.tsx`, Modus „unlock“.
- **Was man erlebt:** „Die Passphrase ist falsch.“, beliebig oft. Es gibt
  keinen Verweis „Passphrase vergessen?“. Solange der Schlüsselbund gesperrt
  ist, zeigt auch „+“ nur den Entsperr-Dialog; der Server-Modus ist damit
  für immer zu. Der einzige Weg ist, die Datei `identities.vault` von Hand
  zu entfernen, was nirgends steht.
- **Vorschlag:** Verweis „Passphrase vergessen?“ mit einem ehrlichen Text:
  „Ohne Passphrase sind deine Identitäten nicht zu retten. Du kannst neu
  anfangen: Der alte Schlüsselbund wird beiseitegelegt (nicht gelöscht), du
  legst eine neue Passphrase fest und brauchst für jeden Server eine neue
  Einladung. Dort bist du dann ein neues Mitglied ohne deine Rollen.“
- **Aufwand / Art:** mittel · Shell (ein Befehl, der die Datei umbenennt),
  kein Protokoll.
- **Gewissheit:** Sicher (Code), dass die Oberfläche keinen Ausweg bietet.
  Ob das Umbenennen der Datei reicht, habe ich im Client-Kern nicht geprüft.

### J5-5 Zweites Gerät: möglich, aber nur wer es weiß, findet es

- **Wo:** `ServerMenu.tsx` („Identität exportieren“, je Server),
  `AddServerDialog.tsx` (Verweis „Identität importieren“ in Schritt 1),
  `ConnNotice.tsx` (`superseded`).
- **Was man erlebt:** Der Weg ist: auf Gerät A je Server exportieren (bei
  fünf Servern fünfmal, jeweils mit zweimal getippter Passphrase), auf Gerät
  B unter „+“ den kleinen Verweis „Identität importieren“ finden. Wer
  stattdessen auf Gerät B einfach den Einladungslink noch einmal benutzt,
  wird ein zweites, fremdes Mitglied ohne Rollen; davor warnt nichts. Sind
  beide Geräte an, wirft das eine das andere hinaus: „Du bist von einem
  anderen Gerät mit derselben Identität angemeldet worden.“ und direkt
  darunter fast derselbe Satz noch einmal („Diese Identität ist auf einem
  anderen Gerät angemeldet.“). Dass immer nur ein Gerät verbunden sein kann,
  steht nicht da.
- **Vorschlag:** (a) Den doppelten Satz durch einen ersetzen: „Diese
  Identität ist jetzt auf einem anderen Gerät verbunden. Es kann immer nur
  eines verbunden sein. „Neu verbinden“ holt die Verbindung hierher
  zurück.“ (b) In Schritt 1 von „Server hinzufügen“ eine Zeile: „Du bist auf
  diesem Server schon Mitglied, auf einem anderen Gerät? Dann nicht neu
  beitreten, sondern Identität importieren.“ (c) Im Server-Menü „Alle
  Identitäten exportieren“.
- **Aufwand / Art:** (a), (b) klein · nur Oberfläche; (c) mittel · Shell.
  Ob der Exportbefehl schon mehrere Server in eine Datei schreiben kann,
  habe ich nicht geprüft (die Importseite rechnet mit mehreren).
- **Gewissheit:** Sicher (Code) für Texte und Wege.

### J5-6 Fehlertexte im Einzelnen

Maßstab: Sagt der Text, was passiert ist, ob es an mir liegt, und was ich
tun kann? Die meisten bestehen. Diese nicht ganz (alle aus `ERROR_TEXTS` in
`lib/singularity.ts` bzw. `textErrorText` in `lib/sgtext.ts`; Gewissheit
für die Wortlaute: Sicher (Code)):

| Code | Heutiger Text | Was fehlt | Vorschlag |
| --- | --- | --- | --- |
| `protocol-mismatch` | „Server und App sprechen verschiedene Versionen. Aktualisiere die App oder den Server.“ | Ein Mitglied kann den Server nicht aktualisieren und weiß nicht, wer hinten liegt. | „Diese App-Version passt nicht zu diesem Server. Aktualisiere subraum; hilft das nicht, läuft der Server noch auf einem älteren Stand, dann sag dem Betreiber Bescheid.“ Wenn beide Nummern bekannt sind, sie nennen (ob der Server seine Nummer mitschickt, habe ich nicht geprüft). |
| `unavailable` | „Singularity ist nicht verfügbar: Es konnte beim Start nicht eingerichtet werden.“ | „Singularity“ ist der Projektname; die Oberfläche sagt „Server-Modus“. Kein nächster Schritt. | „Der Server-Modus konnte auf diesem Gerät nicht gestartet werden. Starte subraum neu; der Mesh-Reiter funktioniert weiter.“ |
| `audio` | „Mikrofon oder Lautsprecher konnten nicht geöffnet werden.“ | Kein nächster Schritt. | „… Prüfe das Gerät in den Einstellungen.“ mit Knopf „Einstellungen“; unter macOS zusätzlich der Hinweis auf die Mikrofon-Freigabe des Systems. |
| `bad-signature` | „Die Anmeldung wurde vom Server abgelehnt (ungültige Signatur).“ | Fachwort, kein Schritt. | „Der Server hat deine Anmeldung abgelehnt. Versuch es erneut; bleibt es dabei, melde dich beim Betreiber.“ |
| `bad-identity` | „Die Identität für diesen Server konnte nicht geladen werden.“ | Kein Schritt. | Zusatz: „Entsperre den Schlüsselbund neu oder starte subraum neu.“ |
| `bad-kem-signature` | „Der Server hat den Funk-Schlüssel dieses Geräts abgelehnt.“ | Kein Schritt. | Zusatz: „Betritt den Kanal noch einmal.“ |
| `limit` | „Das Limit des Servers ist erreicht.“ | Welches? | Je Stelle eigener Text (Kanäle, Rollen, Einladungen); mindestens „… Der Betreiber kann es anheben.“ |
| `limit` (Text) | „Zu viel in kurzer Zeit, die Datei ist zu groß oder der Speicher des Servers ist voll.“ | Drei Ursachen in einem Satz; man weiß nicht, ob Warten hilft. | Getrennte Codes wären ein Protokollthema. Ohne das: die größte erlaubte Dateigröße nennen, wenn die Nachricht eine Datei trug, sonst „Warte kurz und sende erneut.“ |
| `not-found` | „Das Element gibt es nicht mehr.“ | „Element“ ist abstrakt. | „Das gibt es nicht mehr. Jemand hat es inzwischen gelöscht.“ |
| `invalid` | „Die Eingabe ist ungültig.“ | Was daran? | Wo möglich vorher in der Oberfläche prüfen (geschieht an vielen Stellen schon). |
| `not-empty` | „Das lässt sich nicht löschen, solange noch etwas darin ist.“ | Was ist „etwas“? | Für Kategorien: „Lösche oder verschiebe zuerst die Kanäle dieser Kategorie.“ |
| `already-member` | „Du bist auf diesem Server schon Mitglied.“ | Wo? | „… Er steht schon oben bei deinen Reitern.“ und dorthin springen. |
| `channel-full` | „Der Kanal ist voll.“ | In Ordnung; der Baum zeigt die Grenze nicht. | Zähler im Baum als „37/100“, wenn die Grenze bekannt ist (ob der Client sie kennt: nicht geprüft). |
| `mode-changed`, `reset` | „… Bitte erneut betreten.“ | In Ordnung; der Knopf dafür fehlt. | Knopf „Wieder betreten“ in der Meldung. |
| `superseded` | zwei fast gleiche Sätze | siehe J5-5 | siehe J5-5 |
| Auffangtext | „Das hat nicht geklappt.“ / „Unbekannter Fehler (code)“ | In Ordnung als letzter Ausweg. | So lassen. |

Gut und so zu lassen: `kicked`, `bad-invite`, `too-many-attempts`,
`server-id-changed`, `wrong-passphrase`, `vault-corrupt` (mit dem Zusatz im
Dialog, die Datei zu sichern), `busy`, `take-limit`, `take-many`,
`file-empty`, die Zertifikatstexte.

- **Aufwand / Art:** klein · nur Oberfläche (bis auf getrennte
  `limit`-Codes).

### J5-7 Fehler im Kanalbaum erscheinen am unteren Ende des Baums

- **Wo:** `ChannelTree.tsx`: `<ErrorLine code={err} />` nach dem letzten
  Kanal; `ServerShell.tsx`: Fehler beim Betreten als Leiste unten mit
  „Schließen“.
- **Was man erlebt:** Scheitert ein Verschieben, Umbenennen oder eine
  Commander-Aktion, steht die Meldung unter dem Baum. Bei 50 Kanälen liegt
  das außerhalb des sichtbaren Bereichs. Sie verschwindet erst bei der
  nächsten Aktion.
- **Vorschlag:** Solche Meldungen über dem Baum oder als kurze Leiste am
  unteren Fensterrand zeigen, wie es der Fehler beim Betreten schon tut.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für den Ort. Schluss, dass er unsichtbar
  ist.

### J5-8 Von einem Moderator stummgeschaltet: Meldung gut, Knopf lügt

- **Wo:** `FunkBar.tsx`: `SERVER_MUTED_TEXT` als Warnzeile; der Sprechknopf
  bleibt bedienbar und zeigt „SENDET“.
- **Was man erlebt:** „Du wurdest von einem Moderator stummgeschaltet.
  Niemand hört dich, bis ein Moderator das aufhebt.“ steht in der Leiste.
  Hält man die Taste, zeigt der Knopf trotzdem „SENDET“.
- **Vorschlag:** In diesem Zustand den Knopf sperren und „Stumm
  (Moderator)“ beschriften.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

---

## Reise 6: Vertrauen und Privatsphäre

### J6-1 „Text und Dateien kann der Betreiber dieses Servers lesen.“

- **Wo:** `TextView.tsx`, feste Zeile über jedem Verlauf (`role="note"`),
  nicht schließbar; im Chat eines verschlüsselten Funkkanals zusätzlich „Der
  Funk in diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.“
- **Befund:** Der Satz ist kurz, sachlich und steht dort, wo geschrieben
  wird. Er lässt sich nicht wegklicken. Genau so soll es nach der Regel
  sein. Kein Änderungsvorschlag.
- **Gewissheit:** Sicher (Code). Ob die Zeile neben Suchfeld und Verlauf
  auffällt oder untergeht, kann ich nicht sagen.

### J6-2 Die Fußzeile trägt die ganze Erklärung zum Funk

- **Wo:** `encFooterText`: „Funk Standard: Server kann mithören ·
  E2E-Kanäle: Server kann nicht mithören · Text für Serverbetreiber lesbar“;
  im verschlüsselten Kanal: „Funk in diesem Kanal: E2E für die angezeigten
  Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht
  Verbindungsdaten. · Text für Serverbetreiber lesbar“.
- **Was man erlebt:** Der Inhalt ist richtig und ehrlich. Er steht in einer
  Fußzeile, in Kurzform mit Mittelpunkten, und benutzt „E2E“ ohne es je
  auszuschreiben.
- **Vorschlag:** Beim ersten Betreten eines Funkkanals auf einem Server
  einmal eine schließbare Zeile in der Funk-Leiste: „In diesem Kanal kann
  der Betreiber des Servers mithören, wie bei TeamSpeak. Kanäle mit dem
  Schild E2E sind Ende-zu-Ende verschlüsselt; dort kann er es nicht.“ Das
  Schild „E2E“ bekommt überall einen Tooltip (J3-11).
- **Regel beachtet:** Der Text nennt Funk nicht pauschal verschlüsselt und
  zeigt den Modus des Kanals.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für die Texte. Schluss, dass die Fußzeile
  überlesen wird.

### J6-3 „Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert.“

- **Wo:** `WHISPER_FOOTER`, in der Flüster-Zeile der Funk-Leiste und im
  Editor.
- **Befund:** Zwei kurze Sätze, beide Hälften der Wahrheit. Steht dauerhaft
  an der Stelle, an der geflüstert wird. Kein Änderungsvorschlag.
- **Gewissheit:** Sicher (Code).

### J6-4 Fingerabdruck und „BESTÄTIGT“: Die Funktion ist da, die Anleitung fehlt

- **Wo:** `MemberList.tsx` (Rechtsklick → „Fingerabdruck bestätigen“,
  Marken „BESTÄTIGT“ / „GEÄNDERT“), `TRUST_CHANGED_TEXT` (definiert, aber
  nirgends angezeigt).
- **Was man erlebt:** In jeder Mitgliederzeile steht eine Zeichenfolge.
  Dass man sie mit dem Gegenüber vergleichen kann, wie, und was „bestätigen“
  bewirkt (bei geändertem Fingerabdruck bekommt die Person keine
  Flüster-Schlüssel mehr), sagt die Oberfläche nicht. Der Eintrag liegt nur
  im Rechtsklick-Menü. Die Marke „GEÄNDERT“ erscheint ohne Erklärung; der
  passende Text ist geschrieben, wird aber nicht benutzt. Den eigenen
  Fingerabdruck kann man nicht mit einem Klick kopieren.
- **Vorschlag:** (a) „Fingerabdruck bestätigen“ öffnet einen kleinen Dialog
  statt sofort zu wirken: Name, Fingerabdruck in Vierergruppen, „Lass dir
  diese Zeichen von der Person auf einem anderen Weg vorlesen (Telefon,
  persönlich). Stimmen sie, bestätige. Ändern sie sich später, warnt subraum
  dich und gibt dieser Person keine Flüster-Schlüssel mehr.“ (b) Die Marke
  „GEÄNDERT“ bekommt `TRUST_CHANGED_TEXT` als Tooltip und als Zeile über der
  Liste. (c) An der eigenen Zeile „Kopieren“.
- **Regel beachtet:** Der Dialog stützt die Regel, dass ein Name niemanden
  identifiziert.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J6-5 KLIPY: Wer nur liest, erfährt es nie ausdrücklich

- **Wo:** `TextView.tsx` (`KlipyGif`, Schalter „GIFs von KLIPY laden
  AN/AUS“), `gifLoadOn` (Vorgabe: an), `GIF_PRIVACY_NOTE`: „GIFs kommen
  direkt von KLIPY. KLIPY sieht dabei deine IP-Adresse und, wenn du suchst,
  deine Suchwörter.“
- **Was man erlebt:** Der Hinweis steht sichtbar in der GIF-Suche und als
  Tooltip am Schalter. Wer nie selbst ein GIF sucht, sondern nur mitliest,
  lädt GIFs anderer von Anfang an direkt von KLIPY und sieht dazu nur „via
  KLIPY“ unter dem Bild und einen Schalter, dessen Bedeutung im Tooltip
  steht.
- **Vorschlag:** Beim ersten GIF, das auf diesem Gerät angezeigt würde,
  einmal fragen, an der Stelle des GIFs: der Hinweistext, „GIFs laden“ /
  „Nur auf Klick“. Danach gilt die Wahl wie heute der Schalter. Wer die
  Vorgabe „an“ behalten will (so steht es im Changelog), zeigt stattdessen
  beim ersten GIF einmal eine schließbare Zeile mit dem Hinweis und dem
  Schalter.
- **Regel beachtet:** Beides bleibt innerhalb der entschiedenen Ausnahme
  (Abruf nur bei KLIPY, nur geprüfte Adressen); die erste Variante ist
  strenger als heute, nicht lockerer.
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code).

### J6-6 Links: richtig gelöst

- **Wo:** `TextView.tsx` (`onLink`, „Dieser Link führt zu …“, „Im Browser
  öffnen“).
- **Befund:** Weicht der sichtbare Text von der Adresse ab, zeigt die App
  die Adresse und fragt. Kurz, klar, nicht alarmierend. Kein
  Änderungsvorschlag.
- **Gewissheit:** Sicher (Code).

### J6-7 „nicht in der Kanalliste“ und die Warnzeilen dazu

- **Wo:** `UNLISTED_TAG`, `unlistedNotice`: „Dein Client sendet Schlüssel an
  einen Teilnehmer, den der Server nicht im Kanal anzeigt.“
- **Was man erlebt:** Die Marke und die Warnung sind fachlich richtig, sagen
  aber nicht, was das bedeutet oder was man tun soll. Für Laien klingt es
  nach einem Programmfehler.
- **Vorschlag:** Zusatz: „Das kann ein kurzer Anzeigefehler sein. Bleibt es
  so, hört womöglich jemand mit, den du nicht siehst: Verlasse den Kanal
  und sag dem Betreiber Bescheid.“
- **Aufwand / Art:** klein · nur Oberfläche.
- **Gewissheit:** Sicher (Code) für die Texte. Schluss für die Wirkung.

---

## Über alle Reisen hinweg

### Q1 Auffindbarkeit: Was nur im Rechtsklick oder hinter kleinen Knöpfen liegt

Gewissheit für alle Zeilen: Sicher (Code).

| Aktion | Heute erreichbar über | Sichtbarer Knopf? |
| --- | --- | --- |
| Fingerabdruck bestätigen / Bestätigung aufheben | Rechtsklick auf Mitgliederzeile | nein |
| Flüstern blockieren | Rechtsklick Mitgliederzeile; „⋯“ an der Person im Funkkanal | nur im Baum |
| Stummschalten, Rollen ändern, Kick, Bann, Verschieben, Besitz übertragen | Rechtsklick auf Mitgliederzeile | nein |
| Lautstärke einer Person | „⋯“ an der Person, nur im eigenen Funkkanal | ja, klein |
| Commander werden / abgeben / ernennen | „⋯“ an der Person im Funkkanal; Einstellungen | ja, klein |
| Verschlüsselten Modus schalten | „⋯“ an der Kanalzeile | ja, klein |
| Kanal umbenennen, verschieben, löschen | „⋯“ oder Rechtsklick; Ziehen | ja |
| Zur Mitgliederliste zurück | offenen Kanal im Baum erneut anklicken | nein |
| Einstellungen (Audio, Sprechtaste) von einem Server-Reiter aus | ⚙ „Server-Menü“ → „Einstellungen“ | indirekt |
| Identität importieren | Verweis in Schritt 1 von „+“ | ja, klein |
| Bild vergrößern | Klick auf das Bild | Tooltip |

**Vorschlag:** Die Regel aus dem Kanalbaum überall anwenden: Wo es ein
Rechtsklick-Menü gibt, gibt es an derselben Zeile einen Knopf „⋯“ mit
demselben Menü. Die Einstellungen bekommen ein eigenes Zahnrad im Kopf der
Reiterleiste; das Server-Menü heißt dann sichtbar „Server“ statt ⚙, damit
die zwei Zahnräder nicht verwechselt werden.

### Q2 Wortwahl

Uneinheitlichkeiten, alle im Code nachgelesen (Sicher):

- **Funk-Kanal / Funkkanal:** „Funk-Kanal betreten“, „Du bist in keinem
  Funk-Kanal.“ gegen „Chat des Funkkanals“, „In anderen Funkkanal
  verschieben“, „Funkkanäle betreten“.
- **Server-Passwort / Serverpasswort.**
- **Fingerabdruck / Fingerprint** (Moderationsdialoge und Changelog sagen
  „Fingerprint“).
- **Commander / Kommandant / Kanal-Commander** (J3-9).
- **Gruppe, Raum / direkt, Durchsage / In Kanäle flüstern** (J3-3).
- **entfernen** steht für fünf Dinge: Mitglied kicken („Entfernen (Kick)“),
  Server aus der Liste nehmen („Server entfernen“, „Nur lokal entfernen“,
  „Aus der Liste entfernen“), Anhang abwählen („Entfernen“), Taste lösen
  („Entfernen“), Passwort löschen („Passwort entfernen“).
- **verlassen** für Funkkanal und für die Mitgliedschaft (J2-10).
- **Mikro stumm / Mikro aus / Stummschalten / vom Moderator stumm / STUMM
  (MODERATOR).**
- **Passphrase / Schlüsselbund / Identität / Server-Identitäten** (J1-3).
- **Singularity** taucht in zwei Texten auf, die der Nutzer liest
  („Singularity ist nicht verfügbar …“, „Verbindet subraum mit selbst
  gehosteten Singularity-Servern.“); sonst heißt es „Server-Modus“.
- **Fachwörter ohne Erklärung:** „UDP“ und „Rückfall“ als Zustand in der
  Funk-Leiste, „E2E“, „Standard-Modus“, „ZERT“.
- **Doku für Nutzer:** `README.md` sagt im Abschnitt zum Server-Modus noch
  „Text gibt es noch nicht“; der Changelog beschreibt Textkanäle als
  gebaut.

Ton und Länge: Die Texte sind sachlich, duzen durchgehend und kommen ohne
Ausrufezeichen aus. Lang sind nur die Erklärung zur Adresssperre und der
Hinweis in den Einstellungen zum Commander-Recht; beide sind an ihrer Stelle
vertretbar.

**Vorschlag für ein Glossar** (ein Wort je Sache, überall gleich):

| Sache | Wort in der Oberfläche | Nicht mehr verwenden |
| --- | --- | --- |
| Sprachkanal auf einem Server | **Funkkanal** (ein Wort); Schild FUNK bzw. künftig das Lautsprecherzeichen (B2) | Funk-Kanal, Sprachkanal |
| Textverlauf eines Funkkanals | **Chat** des Funkkanals | |
| Textkanal | **Textkanal** | |
| Person auf einem Server | **Mitglied** | Benutzer, Teilnehmer (außer im Mesh) |
| Jemanden hinauswerfen, er darf wiederkommen | **Kicken** | Entfernen |
| Dauerhaft sperren | **Bannen**, **Bann aufheben** | |
| Etwas aus einer Liste nehmen (Anhang, Server, Taste) | **Entfernen** | |
| Funkkanal verlassen | **Funk verlassen** | Verlassen (allein) |
| Mitgliedschaft aufgeben | **Server endgültig verlassen** | |
| Eigenes Mikrofon aus | **Mikro stumm** | Mikro aus |
| Eigenes Hören aus | **Ton aus** | |
| Durch Moderation stumm | **Stumm (Moderation)** | vom Moderator stumm, STUMM (MODERATOR) |
| Taste zum Sprechen | **Sprechtaste** | Push-to-Talk, PTT (außer in Klammern beim ersten Mal) |
| Dauerhaft senden nach langem Druck | **Dauersenden** | |
| Flüstern an Personen | **Flüstern an Personen**; beim Empfänger „an dich“ | Gruppe, direkt |
| Flüstern in Kanäle | **Durchsage** | Raum, In Kanäle flüstern |
| Runde der Commander einer Kategorie | **Führungskreis** | |
| Rolle im Funkkanal | **Commander** | Kommandant, Kanal-Commander |
| Kanal, den der Server nicht mithören kann | **verschlüsselt (E2E)**, Schild E2E | verschlüsselter Modus (als Hauptwort) |
| Kanal, den der Server mithören kann | **Standard**, Schild STANDARD | Standard-Modus |
| Zeichenfolge zum Wiedererkennen | **Fingerabdruck** | Fingerprint |
| Geheimwort für die eigenen Schlüssel | **Passphrase** | |
| Was sie schützt | **Schlüsselbund** (enthält deine **Identitäten**, eine je Server) | Server-Identitäten |
| Geheimwort eines Servers für neue Beitritte | **Serverpasswort** | Server-Passwort |
| Wer den Server betreibt | **Betreiber** | Serverbetreiber, Host |
| Der Modus als Ganzes | **Server-Modus** | Singularity |
| Verbindungsweg des Funks | **direkt (UDP)** / **Umweg (langsamer)** | Rückfall |

Die festen Wortlaute der Regeln („Text und Dateien kann der Betreiber dieses
Servers lesen.“, „Flüstern kann der Server nicht mithören. Er sieht, wer wem
flüstert.“) bleiben unberührt.

### Q3 Tastatur und Barrierefreiheit

1. **Mitgliederzeilen sind per Tastatur nicht bedienbar.** Die Zeile ist ein
   `div` mit `onContextMenu`, nicht fokussierbar, ohne Knopf. Alles aus J4-5
   und J6-4 ist ohne Maus unerreichbar. *Sicher (Code).* Abhilfe: der
   „⋯“-Knopf aus Q1. Klein.
2. **Nachrichten-Aktionen sind unsichtbar und damit nicht fokussierbar.**
   `.sg-msgacts { visibility: hidden }`, sichtbar bei Maus darüber oder
   Fokus innerhalb der Nachricht. Eine Nachricht ohne Link, Bild oder Zitat
   hat nichts Fokussierbares; „Antworten / Bearbeiten / Löschen“ sind dort
   mit der Tastatur nicht zu erreichen. *Sicher (Code/CSS).* Abhilfe: mit
   `opacity` statt `visibility` ausblenden, oder die Nachricht selbst
   fokussierbar machen. Klein.
3. **Sprechknopf und Halte-Knöpfe reagieren nur auf Zeiger.** Sie hängen an
   `onPointerDown`/`onPointerUp`; Leertaste oder Enter auf dem fokussierten
   Knopf tun nichts. Die Sprechtaste ist der Tastaturweg, das ist
   vertretbar, sollte aber so gewollt sein. *Sicher (Code).*
4. **Dialoge halten den Fokus nicht fest.** `Modal` setzt `aria-modal`,
   schließt auf Escape und Klick daneben, fängt aber Tab nicht ein und gibt
   den Fokus beim Schließen nur im Server-Menü an den Auslöser zurück.
   *Sicher (Code), dass keine Fokusfalle da ist; Schluss, dass Tab in die
   Seite dahinter läuft.* Mittel.
5. **Reiterleiste:** `role="tab"` ohne Pfeiltasten-Bedienung und ohne
   zugehöriges `tabpanel`. *Sicher (Code).* Klein.
6. **Ziehen und Ablegen hat überall einen zweiten Weg:** Kanäle über „Nach
   oben / Nach unten“, Mitglieder über „In anderen Funkkanal verschieben“
   (dieser aber nur per Rechtsklick, siehe 1), Dateien über „Datei
   anhängen“. Gut. *Sicher (Code).*
7. **Farbe allein:** Sprechen wird mit Farbe **und** Zeichen „◉“ samt
   Beschriftung gezeigt, Schalter mit „AN/AUS“, Zustände mit Wörtern
   („OFFLINE“, „NEU“). Das ist gut gelöst. Offen bleibt die Online-Lampe in
   der Mitgliederliste (ein farbiger Punkt mit `aria-label`; für Sehende mit
   Farbschwäche ohne Text). *Sicher (Code) für das Markup; wie die Lampe
   aussieht, weiß ich nicht.*
8. **Vorlesen:** Der Verlauf ist `aria-live="polite"`; beim Nachladen
   älterer Seiten würde ein Bildschirmleser womöglich alles ansagen.
   *Schluss.* Die Aktionen einer Nachricht tragen keinen Bezug zur
   Nachricht („Löschen“ ohne „von wem“). *Sicher (Code).*
9. **Escape und Enter** sind durchgehend bedacht: Escape schließt Dialoge
   und Menüs und bricht das Bearbeiten ab; Enter sendet, Umschalt+Enter
   macht eine Zeile; bei gefährlichen Fragen liegt der Fokus auf
   „Abbrechen“, und das Vertrauen in ein Zertifikat ist nie die
   Enter-Vorgabe. *Sicher (Code).* Das ist eine Stärke.

### Q4 Zustände

- **Kein Server:** Reiter „Mesh“ und „+“. Kein Satz, der sagt, was der
  Server-Modus ist und wie man zu einer Einladung kommt. *Sicher (Code).*
  Vorschlag: Der Reiter „+“ zeigt über dem Linkfeld zwei Sätze dazu.
- **Keine Kanäle:** „Noch keine Kanäle.“ (J4-8).
- **Keine Nachrichten:** „Noch keine Nachrichten.“; Anfang eines Verlaufs:
  „Anfang des Verlaufs“. Gut.
- **Laden:** „Lade …“, „Verbinde …“, „Suche …“, „Lade Bild …“,
  „Bitte warten …“ an Knöpfen. Einheitlich und ausreichend.
- **200 Mitglieder:** eine flache Liste, online zuerst, dann nach Name; in
  jeder Zeile der Fingerabdruck; kein Filter, keine Gruppen nach Rolle.
  *Sicher (Code).* Vorschlag: Filterfeld; Gruppen „Im Funk / Online /
  Offline“ zum Einklappen; den Fingerabdruck gekürzt zeigen und bei Klick
  ganz (er bleibt das Erkennungsmerkmal bei gleichen Namen).
- **50 Kanäle, volle Funkkanäle:** Kategorien lassen sich nicht einklappen;
  unter jedem Funkkanal stehen alle Personen untereinander. Bei 100 Leuten
  in einem Kanal ist der Baum eine sehr lange Liste. *Sicher (Code).*
  Vorschlag: Kategorien einklappbar; Personenliste fremder Kanäle ab etwa
  zehn Personen eingeklappt („37 im Kanal, anzeigen“). Der eigene Kanal
  bleibt immer ausgeklappt, damit „wer hört mich“ sichtbar bleibt.
- **Lange Namen:** Kanal- und Personennamen werden im Baum mit
  Auslassungspunkten gekürzt, ohne Tooltip mit dem vollen Namen. *Sicher
  (Code/CSS).* Vorschlag: `title` mit dem vollen Namen.
- **Viele Server:** Die Reiterleiste rollt waagerecht (`overflow-x: auto`),
  sortiert nach Name. *Sicher (CSS); wie sich das bedient, nicht
  beurteilbar.*

### Q5 Was TeamSpeak- und Discord-Gewohnte erwarten

Gewissheit: Dass etwas fehlt, ist jeweils im Code nachgesehen (Sicher). Dass
es vermisst wird, ist Schluss.

| Erwartung | Woher | In subraum |
| --- | --- | --- |
| Sprachaktivierung (offenes Mikro) | beide | Gibt es im Server-Funk bewusst nicht (feste Regel: nur Sprechtaste). „Dauersenden“ nach langem Druck ist der Ersatz. Das sollte beim ersten Betreten in einem Satz stehen, sonst wird es als Fehler gemeldet. |
| Doppelklick zum Betreten | TeamSpeak | Einfacher Klick (J2-9). |
| Eine Person nur für mich stummschalten | beide | Nur über „Lautstärke…“ auf 0, und nur im eigenen Kanal. Vorschlag: Eintrag „Für mich stumm“ im Personen-Menü, der genau das tut. Nur Oberfläche. |
| Mitgliederliste neben dem Chat | Discord | Entweder oder (J2-4). |
| Ungelesen-Punkt am Server, Zähler | Discord | Nur „NEU“ am Kanal (J2-5); Zähler für Erwähnungen geplant (B3). |
| Benachrichtigung, Ton bei neuer Nachricht | beide | Nichts; für Erwähnungen geplant (B3). |
| @Erwähnungen, #Kanäle im Text | Discord | Geplant (B3). |
| Kanalzeichen # und Lautsprecher | Discord | Geplant (B2). |
| Private Kanäle, Sichtbarkeit nach Rolle | beide | In Arbeit (B1). |
| Direktnachrichten | beide | Bewusst kein Ziel von Teil 4. Wer es sucht, findet nichts dazu; ein Satz in einer Hilfe wäre ehrlich. |
| Reaktionen, Emoji-Auswahl | Discord | Bewusst kein Ziel von Teil 4. |
| Avatare, Status („abwesend“) | beide | Avatare ausdrücklich nicht gewollt. Einen Abwesend-Status gibt es nicht. |
| Tippt-gerade-Anzeige | Discord | Fehlt; nicht geplant. Geringer Verlust. |
| Pfeil-hoch bearbeitet die letzte eigene Nachricht | Discord | Fehlt. Klein, nur Oberfläche. |
| Kanalbeschreibung/Thema, Kanalpasswort, Platzlimit je Kanal | TeamSpeak | Fehlt in der Oberfläche; das Limit ist eine Servereinstellung für alle Kanäle. |
| Flüsterlisten, Channel Commander | TeamSpeak | Vorhanden; anders benannt und nur im Funk einrichtbar (J3). |
| Lesezeichen/Serverliste mit Auto-Verbinden | TeamSpeak | Alle Server bleiben verbunden; der Funkkanal wird nicht wieder betreten (J2-2). |
| Zeitlich begrenzter Bann | beide | Nur dauerhaft. Wäre Protokoll. |
| Aufnahme | TeamSpeak | Bewusst nicht. |

---

## Priorisierte Liste

### Die zehn Vorschläge mit dem besten Verhältnis von Nutzen zu Aufwand

Alle zehn sind „nur Oberfläche“, ohne Server- oder Protokolländerung.

1. **Entwurf, Anhänge und fehlgeschlagene Nachrichten überleben
   Verbindungsabriss und Kanalwechsel** (J2-3). Klein bis mittel. Verhindert
   den einzigen echten Verlust von Arbeit.
2. **Einladungslink bei ausgeschaltetem Server-Modus: fragen, einschalten,
   Link behalten; falschen Menüpfad berichtigen; Server-Links auch im
   Beitreten-Feld erkennen** (J1-1, J1-2). Klein bis mittel. Sonst scheitert
   der erste Kontakt.
3. **Sprechtaste in der Funk-Leiste anzeigen, mit „Taste ändern“; Hinweis
   „wirkt nur im Vordergrund“ dort, wo er gilt; gesperrter Sprechknopf nennt
   den Grund** (J1-8, J1-9). Klein.
4. **Knopf „⋯“ an jeder Mitgliederzeile und die Moderationseinträge auch im
   Kanalbaum** (J4-5, Q1, Q3-1). Klein bis mittel. Macht Moderation und
   Fingerabdruck-Bestätigung auffindbar und tastaturbedienbar.
5. **Serverpasswort erst in Schritt 2 und nur, wenn der Server eines
   verlangt** (J1-4). Klein.
6. **Flüstern verständlich machen: Satz „dein eigener Kanal hört dich dabei
   nicht“, ein Vokabular statt drei, Namen der Empfänger am Halte-Knopf,
   Wartetext beim Übergeben der Listen** (J3-1 kleine Variante, J3-2, J3-3,
   J3-5). Klein.
7. **Sichtbarer Weg zur Mitgliederliste, zuletzt offenen Kanal merken, bei
   gesperrtem Schlüsselbund gleich entsperren** (J2-4 kleine Variante, J2-2,
   J2-1). Klein.
8. **Veraltete und irreführende Texte in einem Durchgang: Besitzer-Code
   („Server-Log“), Fehlertabelle J5-6, doppelter Satz bei `superseded`,
   „Singularity“, „Ton aus AUS“, „Funk verlassen“, „Fingerabdruck“
   einheitlich, „Commander“ einheitlich, README** (J4-1, J5-5a, J5-6, J1-10,
   J2-10, Q2). Klein.
9. **Ungelesen-Punkt am Server-Reiter und Trennzeile „Neu seit deinem
   letzten Besuch“** (J2-5 a, b). Klein bis mittel.
10. **Kleinkram mit Wirkung: „Forum“ beim Anlegen sperren, Rolle in der
    Statuszeile richtig, Tooltips für gekürzte Namen und für „E2E“,
    Schild „STANDARD“ in der Funk-Leiste, „Liste löschen“ mit Rückfrage,
    Sprechknopf bei Moderator-Stummschaltung sperren, `unknown-user` mit
    „Aus der Liste entfernen“** (J4-7, J4-4, Q4, J3-11, J3-7, J5-8, J5-2).
    Klein.

### Größere Ideen

- **Erststart-Führung für den Server-Modus:** vom Link über Passphrase, Name
  und ersten Funkkanal bis zum Test der Sprechtaste in einem geführten
  Ablauf mit Mikrofonprobe. Mittel bis groß, nur Oberfläche. Fasst J1-1 bis
  J1-8 zusammen.
- **Zeile „Hört dich gerade“ in der Funk-Leiste:** folgt dem gehaltenen Ziel
  (eigener Kanal, Liste, Führungskreis) und nennt Namen, mit Marke für
  nicht freigegebene Empfänger. Mittel, nur Oberfläche. Der eigentliche
  Hebel für Reise 3.
- **Flüsterlisten ohne Funksitzung bearbeiten, sichern und auf ein anderes
  Gerät bringen** (J3-4). Mittel, nur Oberfläche bzw. Shell für die Datei.
- **„Passphrase vergessen?“ mit sauberem Neuanfang** (J5-4). Mittel, Shell.
- **Mitgliederliste als eigene Spalte mit Filter und Gruppen, Kategorien
  und volle Funkkanäle einklappbar** (J2-4, Q4). Mittel, nur Oberfläche.
- **Suche springt zur Fundstelle, auch wenn sie nicht geladen ist** (J2-6).
  Mittel; ob es ohne neuen Befehl geht, ist zu prüfen.
- **Fortschritt und Abbruch beim Hochladen** (J2-8). Mittel, Shell.
- **Rollen ordnen statt Rangzahlen tippen; Rechte in Gruppen mit
  Erklärung** (J4-10). Mittel, nur Oberfläche.
- **Fokusführung in Dialogen und Tastaturbedienung der Reiter** (Q3-4,
  Q3-5). Mittel, nur Oberfläche.
- **Einladungen mit Notiz „für wen“; getrennte Fehlercodes statt eines
  `limit`; Bann auf Zeit.** Jeweils Protokoll: als neue Einträge in
  `docs/superpowers/plans/2026-12-25-anforderungen.md` aufzunehmen, nicht
  nebenher zu bauen.
- **Befehl `invite` gibt den fertigen Link aus** (J4-2 b). Klein, Server.

Nicht vorgeschlagen, weil schon entschieden oder geplant: Kanalzeichen
(B2), Erwähnungen mit Zähler und Benachrichtigung (B3), Sichtbarkeit und
private Kanäle (B1), Forum (B4), Bildschirmübertragung (B5), Bots (A2/B6).
Nicht vorgeschlagen, weil eine feste Regel dagegen steht: Sprachaktivierung
im Server-Funk, ein wegklickbarer Betreiber-Hinweis, Auswahl von
Flüster-Empfängern nach Namen allein, Avatare.

---

## Checkliste für den Besitzer: am laufenden Programm prüfen

Diese Punkte bestätigen oder widerlegen meine Befunde. Ich konnte keinen
davon selbst ansehen.

1. **Erster Kontakt kalt:** Frisches Profil, Server-Modus aus, einen
   `subraum://s/…`-Link anklicken. Wo erscheint „Dieser Link braucht den
   Server-Modus …“, fällt die Zeile auf, und was passiert nach dem
   Einschalten? (J1-1)
2. **Server-Link ins Mesh-Feld einfügen** („https://…/j/abc oder abc“). Was
   geschieht? (J1-2)
3. **Beitritt zu einem Server mit Passwort, Feld leer lassen.** Welcher Text
   kommt, und wo landet man? (J1-4)
4. **Erstes Betreten eines Funkkanals:** Ist ohne Vorwissen erkennbar, dass
   F8 spricht? Unter macOS oder Linux: Taste drücken, während ein anderes
   Fenster vorn ist. (J1-8)
5. **Text schreiben, Bild anhängen, dann den Server kurz stoppen und wieder
   starten.** Sind Text und Anhang noch da? Dasselbe mit einem Wechsel in
   einen anderen Kanal und zurück. (J2-3)
6. **Textkanal öffnen und dann die Mitgliederliste suchen**, ohne den Trick
   zu kennen. (J2-4)
7. **App schließen und neu starten, ohne „Passphrase merken“.** Auf welchem
   Reiter steht man, und wie viele Klicks sind es bis in den gewohnten
   Funkkanal? (J2-1, J2-2)
8. **Auf Server A sein, während auf Server B geschrieben wird.** Merkt man
   es? Danach den Kanal mit vielen neuen Nachrichten öffnen: Ist erkennbar,
   wo das Neue beginnt? (J2-5)
9. **Nach einer drei Wochen alten Nachricht suchen und den Treffer
   anklicken.** (J2-6)
10. **Im Funk schnell zwischen „Chat“ und Kanalzeile klicken.** Wie leicht
    wechselt man versehentlich den Kanal? Wie groß ist „Chat“ wirklich?
    (J2-9)
11. **Raid-Probe zu dritt:** eine Liste „an Personen“, eine „Durchsage“, ein
    Führungskreis. Vor dem Drücken ansagen, wer es hören wird, dann
    prüfen. Merkt der eigene Kanal, dass er nichts hört? Was sehen die
    Empfänger? (J3-1 bis J3-3)
12. **Halte-Knopf mit der Maus halten und leicht verrutschen.** Bricht die
    Durchsage ab? (J3-12)
13. **Als Moderator jemanden aus dem Funkkanal heraus stummschalten und
    kicken**, mit Stoppuhr, ohne die Mitgliederliste vorher offen zu haben.
    Danach dasselbe nur mit der Tastatur versuchen. (J4-5, Q3-1)
14. **Frischen Server aufsetzen und nur nach den Texten der App Besitzer
    werden** (ohne die README). Führt „Code aus dem Server-Log“ in die
    Irre? (J4-1, J4-2)
15. **Fehler herbeiführen und lesen:** Mikrofon abziehen und Kanal betreten
    (`audio`); dieselbe Identität auf zwei Geräten verbinden
    (`superseded`); eine alte App gegen den Server (`protocol-mismatch`);
    gekickt werden; Passphrase dreimal falsch. Sagt jeder Text, was zu tun
    ist? (J5-2, J5-4, J5-5, J5-6)
16. **Als reiner Leser in einen Kanal mit einem KLIPY-GIF gehen.** Bemerkt
    man, dass das Bild von KLIPY kommt, bevor es geladen ist? (J6-5)
17. **Fenster schmal ziehen**, während man im Funk ist und drei
    Flüsterlisten hat. Bleiben die Funk-Leiste und der Kanalbaum bedienbar?
    Ist der Betreiber-Hinweis über dem Verlauf noch zu sehen? (nicht aus
    dem Code beurteilbar)
18. **Einen Server mit 200 Mitgliedern und einem Kanal mit 50 Leuten
    simulieren** (etwa mit `sg-load`) und den Kanalbaum, die
    Mitgliederliste und die Personenauswahl im Flüster-Editor benutzen.
    (Q4, J3-6)

## Was sich aus dem Code nicht beurteilen ließ

- Alles Sichtbare: Schriftgrößen, Kontraste, Abstände, ob Schilder,
  Fußzeile und Hinweiszeilen ins Auge fallen oder untergehen; wie voll die
  Funk-Leiste mit sechs Knöpfen und mehreren Flüsterlisten wirkt; wie sich
  das Fenster bei geringer Breite verhält.
- Wie sich die Sprechtaste anfühlt (Verzögerung, Klickton, Dauersenden nach
  langem Druck) und ob die Tastenerfassung auf jedem System zuverlässig
  ist.
- Wie lange Zwischenzustände am Bildschirm stehen („Verbinde…“, gesperrte
  Flüster-Knöpfe beim Übergeben der Listen, „nicht in der Kanalliste“ für
  Sekundenbruchteile).
- Ob Ziehen und Ablegen in den Webviews von Windows, Linux und macOS gleich
  arbeitet, und was ein Bildschirmleser tatsächlich ansagt.
- Serverseitiges, das ich nicht nachgelesen habe: welchen Code der Server
  bei fehlendem Passwort schickt; ob er bei `protocol-mismatch` seine
  Versionsnummer nennt; ob der Client die Platzgrenze eines Kanals kennt;
  ob ein frischer Server mit Kanälen startet; ob der Exportbefehl mehrere
  Identitäten in eine Datei schreiben kann; ob das Beiseitelegen von
  `identities.vault` für einen Neuanfang genügt.
- Der Mesh-Teil und das Overlay waren nicht Gegenstand; ich habe `App.tsx`
  nur für Rahmen, Einstellungen und den Schalter gelesen.
