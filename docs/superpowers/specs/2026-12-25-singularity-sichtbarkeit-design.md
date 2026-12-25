# SubraumSingularity — Sichtbarkeit von Kategorien und Kanälen

Stand: 2026-12-25. Eintrag B1 der Anforderungsliste
(`docs/superpowers/plans/2026-12-25-anforderungen.md`). Dach-Entwurf:
`2026-12-21-singularity-overview-design.md`.

## Anforderung (Torsten, 2026-12-25)

- Private Kanäle, die nur bestimmten Mitgliedern freigegeben sind.
- Kategorien und Kanäle (Text, Funk, Forum) bestimmten Rollen zuordnen oder
  vor bestimmten Rollen verstecken. Beispiel: Wer die Rolle „Warcrafter“ hat,
  braucht Star Citizen nicht zu sehen; wer „Citizen“ hat, braucht World of
  Warcraft nicht zu sehen. Wer beide Rollen hat, sieht beides.

## Entschieden

1. **Nur Erlaubnisse, keine Verbote** (Torsten: „erlauben reicht … ohne
   erlaubnis ist es ein verbot“). Eine Kategorie oder ein Kanal ist entweder
   für alle sichtbar oder nur für die aufgezählten Rollen und Mitglieder.
   „Vor einer Rolle verstecken“ heißt: die anderen Rollen aufzählen.
2. **Mehrere Rollen addieren sich.** Wer mindestens eine der aufgezählten
   Rollen hat oder selbst aufgezählt ist, sieht den Kanal.
3. **Vor dem Besitzer ist nichts verborgen** (Torsten, 2026-12-25: „vor dem
   besitzer ist nichts verborgen, das geht rechtlich schon nicht“). Der
   Besitzer sieht jede Kategorie und jeden Kanal, auch private. Siehe
   Punkt 4 unten: Dasselbe gilt für alle, die Kanäle verwalten dürfen.

## Von mir so gesetzt, bis du widersprichst

Die Nummern laufen weiter; Punkt 4 deckt sich für den Besitzer mit der
Entscheidung 3 oben.

3a. **Nur „sehen“, nichts darunter.** Wer einen Kanal sieht, darf darin, was
   seine Rollen ihm überall erlauben (schreiben, betreten, sprechen). Ein
   Kanal „alle lesen, nur manche schreiben“ ist nicht Teil dieser Lieferung.
4. **Wer Kanäle verwalten darf, sieht alle.** Mitglieder mit dem Recht
   „Kanäle anlegen, ändern, löschen“ (heute Besitzer und Admin) sehen jede
   Kategorie und jeden Kanal, auch private. Sonst könnte niemand einen Kanal
   verwalten, den er nicht sieht, und ein Besitzer könnte sich aussperren.
   Folge: Ein privater Kanal ist privat gegenüber Mitgliedern, nicht
   gegenüber Admins. Die App sagt das im Dialog.
5. **Kanal schlägt Kategorie.** Ein Kanal ohne eigene Freigabe folgt seiner
   Kategorie. Hat er eine eigene, gilt nur seine. Wer einen Kanal sieht, aber
   dessen Kategorie nicht, bekommt die Kategorie trotzdem angezeigt, mit nur
   diesem Kanal darin (sonst hinge der Kanal in der Luft).
6. **Die Mitgliederliste bleibt für alle gleich.** Jeder sieht weiter alle
   Mitglieder und ihre Rollen. Wer „Citizen“ ist, ist also sichtbar, auch
   wenn der Betrachter die Star-Citizen-Kanäle nicht sieht.

## Nachtrag 2026-12-25: Admins

Torsten, per Dialog: **Auch Admins sehen jeden privaten Kanal** („wer Kanäle
verwalten darf, sieht alle“), wie gebaut. Die offene Frage am Ende dieses
Dokuments ist damit beantwortet.

## Nachtrag 2026-12-25: wer Zugang hat, ist für die Sehenden sichtbar

Torsten, 2026-12-25: Wer einen eingeschränkten Kanal sieht, darf auch sehen,
wer sonst Zugang dazu hat („ja selbstverständlich“). Anlass ist die
Mitgliederspalte je Kanal (B11 der Anforderungsliste). Diese Lieferung (B1)
gibt die Freigabelisten nur den Verwaltern; die Liste der Mitglieder mit
Zugang für alle Sehenden kommt als eigener Protokollschritt mit B11. Wer
einen Kanal nicht sieht, erfährt weiterhin nichts darüber, auch nicht, wer
ihn sieht.

## Was der Nutzer sieht

- **Kanalbaum:** Versteckte Kategorien und Kanäle fehlen. Ein
  eingeschränkter Kanal trägt ein Schloss, damit auch Berechtigte sehen, dass
  nicht jeder mitliest.
- **Einstellen:** Im Menü einer Kategorie und eines Kanals der Eintrag
  „Sichtbarkeit“. Dialog: „Für alle sichtbar“ oder „Nur für“, darunter eine
  Liste der Rollen zum Ankreuzen und eine Liste der Mitglieder zum
  Hinzufügen. Beim Kanal zusätzlich „Wie die Kategorie“. Fester Hinweis im
  Dialog: „Wer Kanäle verwalten darf, sieht jeden Kanal.“
- **Privater Kanal:** Beim Anlegen eines Kanals lässt sich die Sichtbarkeit
  gleich mitgeben, damit er nicht erst für einen Moment offen ist.
- **Verliert jemand die Freigabe**, verschwindet der Kanal bei ihm sofort.
  Steht er gerade in diesem Funkkanal, endet seine Funksitzung mit der
  Meldung „Du hast keinen Zugang mehr zu diesem Kanal.“

## Regel in einem Satz

Ein Mitglied sieht einen Kanal, wenn es Kanäle verwalten darf, oder wenn die
geltende Freigabe (die des Kanals, sonst die der Kategorie) „alle“ lautet,
oder wenn sie eine seiner Rollen oder es selbst nennt. Das Recht
`SEE_CHANNEL` aus den Rollen bleibt daneben bestehen: ohne es sieht man gar
nichts, wie heute.

## Durchsetzung: der Server, an jeder Stelle

Verstecken nur in der App wäre keine Sichtbarkeit. Der Server liefert einem
Mitglied nichts über einen Kanal, den es nicht sieht, und behandelt jeden
Befehl darauf so, als gäbe es den Kanal nicht (`not-found`, nicht
`forbidden`, damit die Antwort nichts verrät).

Betroffen ist jede Stelle, an der heute ein Kanal vorkommt:

| Stelle | heute | künftig |
| --- | --- | --- |
| Anmeldung (`Snapshot`) | alle Kategorien, Kanäle, Funkbelegung, Lesestände | nur sichtbare; Funkbelegung und Lesestände versteckter Kanäle fehlen |
| Strukturereignisse (Kanal oder Kategorie angelegt, geändert, verschoben, gelöscht) | an alle | je Empfänger nur, was er sieht |
| Funkbelegung (`VoiceState`) | an alle | wer in einem versteckten Kanal steht, erscheint dem Betrachter als „nicht im Funk“ |
| Text (`MsgPosted`, `MsgChanged`, Verlauf, Suche, Dateien, Linkvorschau) | nach Rollenrechten | zusätzlich nur für Sehende |
| Funk betreten, Modus umschalten, Kommandant | nach Rollenrechten | zusätzlich nur für Sehende |
| Mitglied verschieben | Ziel beliebig | das Ziel muss für das verschobene Mitglied sichtbar sein, und der Verschiebende muss es sehen |
| Flüsterlisten auf Kanäle, Führungskreis der Kategorie | jeder Kanal nennbar | nur sichtbare Kanäle; ein nicht sichtbarer zählt wie ein unbekannter |
| Moderationsprotokoll | nennt Kanalnamen | unverändert: Wer das Protokoll lesen darf, kann dort Namen versteckter Kanäle lesen (siehe Grenzen) |

Ein Mitglied, dessen Sicht sich ändert (Rolle bekommen oder verloren,
Freigabe geändert, Kanal in eine andere Kategorie verschoben), bekommt für
jeden neu sichtbaren Kanal ein „angelegt“ und für jeden nicht mehr sichtbaren
ein „gelöscht“. Für die App sieht ein verstecktes Ding damit genau so aus wie
eines, das es nie gab.

## Draht und Daten

- **Protokoll 12.** `Category` und `Channel` bekommen `restricted: bool` (für
  das Schloss). Neue Befehle, beide mit dem Recht „Kanäle verwalten“:
  `SetAccess { target, access }` und `GetAccess { target }` (Antwort
  `Access`). `target` nennt eine Kategorie oder einen Kanal; `access` ist
  „alle“, „wie die Kategorie“ (nur beim Kanal) oder „nur“ mit den Listen der
  Rollen und Mitglieder. `CreateChannel` bekommt dieselbe Angabe mit.
  Die Listen selbst bekommt nur, wer verwalten darf; alle anderen erfahren
  nur „eingeschränkt“.
- **Schema 11.** Zustand der Freigabe an `categories` und `channels`, zwei
  Tabellen für die genannten Rollen und Mitglieder. Die seit Teil 1
  vorhandene, nie benutzte Tabelle `channel_overrides` entfällt.
- **Eine Funktion entscheidet.** Im Server gibt es genau eine Stelle, die
  für (Mitglied, Kanal) „sichtbar ja/nein“ beantwortet, und eine, die für
  ein Ereignis die Empfänger bestimmt. Jede Stelle der Tabelle oben benutzt
  diese beiden; keine entscheidet selbst.
- **Grenzen:** höchstens 50 Rollen (gibt es schon) und 200 einzeln genannte
  Mitglieder je Kategorie oder Kanal.

## Grenzen, die bleiben

- **Admins sehen alles** (Entscheidung 4).
- **Der Betreiber liest Text ohnehin** („Text und Dateien kann der Betreiber
  dieses Servers lesen.“). Sichtbarkeit schützt vor Mitgliedern, nicht vor
  dem Betreiber.
- **Kanalnamen im Moderationsprotokoll.** Wer das Protokoll lesen darf
  (eigenes Recht, heute Besitzer, Admin, Moderator), liest dort Namen von
  Kanälen, die er nicht sieht, etwa bei „hat X nach Y verschoben“.
- **Erinnerung.** Was ein Mitglied gesehen hat, bevor ihm die Freigabe
  entzogen wurde, hat es gesehen; seine App vergisst den Verlauf, mehr kann
  der Server nicht erzwingen.
- **Flüstern zwischen Personen** ist unabhängig von Kanälen und bleibt, wie
  es ist.

## Prüfungen

- Regel als reine Funktion mit Tests: alle, nur Rollen, nur Mitglieder,
  beides, Kanal schlägt Kategorie, Verwalter sieht alles, zwei Rollen
  addieren sich (das Warcraft-/Star-Citizen-Beispiel als Test).
- Server-Tests über echte Verbindungen: Ein Mitglied ohne Freigabe bekommt
  weder im Snapshot noch als Ereignis etwas vom Kanal, auch nicht, wenn
  darin geschrieben, gesprochen, verschoben, umbenannt oder gelöscht wird;
  jeder Befehl auf den Kanal antwortet `not-found`. Freigabe geben und
  nehmen erzeugt „angelegt“ und „gelöscht“; wer im Funkkanal steht und die
  Freigabe verliert, fliegt heraus.
- `e2e/text.sh` bekommt einen Abschnitt mit einem privaten Kanal und einem
  Mitglied, das ihn nicht sieht (Verlauf, Suche, Datei).

## Lieferung

Eine Lieferung, ein Protokollschritt (12), ein Schemaschritt (11): Regel und
Draht, Server mit allen Stellen der Tabelle, Client-Kern, App-Schicht,
Oberfläche (Schloss, Dialog „Sichtbarkeit“, Anlegen mit Freigabe), Doku.
Parallel dazu läuft nichts anderes am Protokoll.

## Entscheidungen für dich

Entschieden sind die Punkte unter „Entschieden“. Die übrigen (nur „sehen“,
Kanal schlägt Kategorie, Mitgliederliste bleibt gleich, Admins sehen wie der
Besitzer alles) baue ich nach dem Vorschlag oben, solange du nichts anderes
sagst.

Offen bleibt eine kleinere Frage: Sollen **Admins** private Kanäle ebenfalls
sehen, oder nur der Besitzer? Gebaut wird „alle, die Kanäle verwalten
dürfen“, also Besitzer und Admins. Wer das für Admins nicht will, nimmt der
Admin-Rolle das Recht „Kanäle verwalten“ oder vergibt die Rolle nicht.
