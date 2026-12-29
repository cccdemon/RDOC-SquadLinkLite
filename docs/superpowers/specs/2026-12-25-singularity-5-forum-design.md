# SubraumSingularity Teil 5: Forum

Stand: 2026-12-25 · Status: **Entwurf, entschieden und auf die
Entscheidungen umgearbeitet. Nichts davon ist gebaut.** Eintrag B4 der
Anforderungsliste (`docs/superpowers/plans/2026-12-25-anforderungen.md`),
Teil 5 des Dach-Entwurfs (`2026-12-21-singularity-overview-design.md`). Aus
diesem Dokument wird je Lieferung ein eigener Plan geschrieben. Vorher sind
die Punkte unter „Offene Punkte“ am Ende zu klären: Dort stößt das
Entschiedene an vorhandenen Code oder an eine Regel.

Was der Dach-Entwurf und der Text-Entwurf
(`2026-12-23-singularity-4-text-design.md`) entschieden haben, gilt hier und
wird nicht neu aufgemacht. Das Forum baut auf den Nachrichten von Teil 4 auf.

Gegen den Code geprüft (Stand `main`, 2026-12-25, Protokoll 12, Schema 11):
`crates/singularity-protocol/src/lib.rs` (Rechte, `ChannelKind`, `Message`,
`TextHead`, `AuditEntry`, die Textbefehle), in `server/singularity/src` die
Dateien `store.rs` (`text_channel`, `may_text`, `edit_message`,
`delete_message`, `history`, `above`, `actor`, `audit`, `seen_channel`,
`text_readers`), `hub.rs` (`for_everyone`), `ws.rs` (`MAX_FRAME_BYTES`) und
die Migration `0004_text.sql`; in der App `src/lib/sgtext.ts` und
`src/singularity/common.tsx`. Nur überflogen: `TextView.tsx`,
`ChannelTree.tsx`, `ServerView.tsx`, der Client-Kern
(`apps/singularity-client/src/manager.rs`) und die `sg_text_*`-Befehle in
`src-tauri/src/singularity.rs`.

## Entschieden

Alle Punkte hat Torsten am 2026-12-25 entschieden, die ersten zwei im
Wortlaut, die übrigen per Dialog. Sie gehen jeder anderen Stelle dieses
Dokuments vor.

1. **Echte Seiten.** „Foren werden eine Pagination haben – es werden
   Foreneinträge nicht ausgeblendet!“ Ein Thema und die Themenliste werden in
   nummerierten Seiten gezeigt (Seite 1, 2, 3 und so weiter, mit „erste“,
   „letzte“ und direktem Sprung). Es gibt kein Nachladen älterer Beiträge.
   Jeder Beitrag bleibt über seine Seite erreichbar; nichts wird
   eingeklappt, gekürzt oder weggelassen.
2. **Seitengröße fest:** 20 Beiträge je Seite im Thema, 25 Themen je Seite in
   der Themenliste. Nicht einstellbar.
3. **Der Ersteller und die Moderation bearbeiten und löschen.** Der
   Verfasser seinen eigenen Beitrag, die Moderation auch fremde. Das gilt für
   Beiträge und für das Thema selbst (Titel, erster Beitrag).
4. **Wer die Moderation ist:** wer das Recht „Nachrichten anderer löschen“
   (`MANAGE_MESSAGES`) hat **und** im Rang über dem Verfasser steht. Ab Werk
   sind das Besitzer, Admin und Moderator. Ein eigenes Recht für Themen gibt
   es nicht. Die Rangregel gilt beim Löschen fremder Nachrichten überall,
   auch in Textkanälen und Funk-Chats (B8, seit 2026-12-25 gebaut).
5. **Kennzeichnung:** Ändert die Moderation einen fremden Beitrag, steht dort
   sichtbar „bearbeitet von <Name> am <Zeit>“, und die Änderung steht im
   Moderationsprotokoll.
6. **Thema eröffnen:** Die eingebauten Rollen „Mitglied“ und „Moderator“
   bekommen das Recht `OPEN_THREAD` bei der Umstellung automatisch.
7. **Ein gelöschtes Thema bleibt sichtbar als gelöscht.** In der Themenliste
   steht „Dieses Thema wurde gelöscht“, der Inhalt ist weg.
8. **Das Moderationsprotokoll nennt den Titel.** Wird das Thema gelöscht,
   wird der Titel dort geschwärzt.
9. **Schließen:** Ersteller und Moderation können ein Thema schließen und
   wieder öffnen.
10. **Thema löschen durch den Ersteller** nur, solange niemand sonst darin
    geantwortet hat. Danach löscht nur die Moderation das ganze Thema.
11. **Schlagworte später**, als dritte Lieferung.
12. **Thema folgen später**, zusammen mit den Erwähnungen Stufe 2 (B3).
13. **Technik:** Das Thema ist ein eigener Eintrag, seine Beiträge sind
    Nachrichten. Beiträge zählen je Thema, dazu ein Aktivitätszähler je
    Forum. Drei Lieferungen.
14. **Symbol und Aussehen (B13):** Fürs Forum gibt es keine Sprechblasen. Das
    Zeichen des Forums ist die Themenliste (drei Zeilen mit je einem Punkt
    davor). Die Regel vom 2026-12-21 gilt für das Aussehen insgesamt weiter
    (eigene Farben, Schrift, Formen).

Von mir nach der Empfehlung gesetzt, nicht eigens gefragt: Ein Thema zu
eröffnen braucht `OPEN_THREAD` **und** `WRITE`. Wer einer Rolle das Schreiben
nimmt, erwartet nicht, dass sie weiter Themen eröffnet.

## Absicht

Ein Textkanal ist ein einziger langer Verlauf. Für Dinge, die über Tage
laufen und nebeneinander bestehen sollen (Einsatzplanung, Schiffsbau-Fragen,
Bewerbungen, Ankündigungen mit Rückfragen), geht darin alles durcheinander.
Ein **Forum** ist ein Kanal, der statt eines Verlaufs **Themen** enthält.
Ein Thema hat einen Titel und eine eigene Folge von Beiträgen, die in Seiten
gelesen wird. Das ist ein klassisches Webforum mit einer Ebene: Forum, Thema,
Beiträge.

## Was heute da ist und was nicht

Da ist:

- Die Kanalart. `ChannelKind::Forum` steht im Protokoll, die Datenbank
  speichert sie, und ein Forum-Kanal lässt sich anlegen, umbenennen,
  verschieben, löschen und wie jeder Kanal freigeben (Sichtbarkeit, B1).
  Im Dialog „Kanal anlegen“ ist die Art „Forum“ zurzeit ausgegraut
  (`soon` in `apps/companion/src/singularity/common.tsx`).
- Das Zeichen. Der Kanalbaum zeichnet für ein Forum die Themenliste, drei
  Zeilen mit je einem Punkt (`common.tsx`, B2 und B13).
- Das Recht. `perm::OPEN_THREAD` (Bit 5) steht im Protokoll und im
  Rollen-Dialog. Kein Code fragt es ab. Es haben heute nur Besitzer und
  Admin; `perm::MEMBER_DEFAULT` und `perm::MODERATOR_DEFAULT` enthalten es
  nicht.
- Die Rangregel beim Löschen. `delete_message` in `store.rs` verlangt für
  eine fremde Nachricht `MANAGE_MESSAGES` und einen höheren Rang als den des
  Verfassers; ein Verfasser, der gegangen ist, steht auf Rang 0.
- Alles, was ein Beitrag braucht: Nachrichten mit dem Namen
  `(Ursprungsserver, ID)`, Bearbeiten und Löschen als Ereignisse
  (`message_events`), Antworten, Dateien, Linkvorschau, GIF-Verweise, Suche,
  die Markdown-Darstellung.

Nicht da ist:

- Jeder Inhalt. `text_channel` in `store.rs` gibt für ein Forum `Invalid`
  zurück, und über diese Funktion laufen Schreiben, Lesen, Dateien und
  Löschen. Die Suche über alle Kanäle lässt Foren aus. Ein Test hält das
  fest (`ws.rs`, „A forum channel takes no messages yet“).
- Jede Ansicht. Wählt man einen Forum-Kanal, zeigt die App die Zeile „Forum
  folgt in einem späteren Ausbauschritt.“ (`ServerView.tsx`, Konstante
  `COMING`).
- Themen, Titel, Schließen, Anheften, Schlagworte, auch nicht im
  Datenmodell.
- Seiten. Der Verlauf eines Textkanals wird rückwärts nachgeladen
  (`MsgHistory { before, limit }`, `history` in `store.rs`); eine Abfrage
  nach Seitennummer gibt es nicht.
- Das Bearbeiten fremder Nachrichten. `edit_message` lässt nur den Verfasser
  zu, und eine Nachricht trägt nur `edited_at`, nicht, wer sie geändert hat.

## Ziele

1. In einem Forum Themen eröffnen, die Themenliste in Seiten sehen, ein
   Thema in Seiten lesen und darin schreiben. Alles überlebt Neustarts.
2. Ein Beitrag kann alles, was eine Nachricht in einem Textkanal kann:
   Markdown, Dateien, GIF, Linkvorschau, Antwort auf einen anderen Beitrag,
   Bearbeiten und Löschen.
3. Moderation: fremde Beiträge bearbeiten (gekennzeichnet) und löschen,
   Themen umbenennen, schließen, anheften, verschieben, löschen.
4. Ungelesen-Marken je Thema und am Forum-Kanal.
5. Die Suche findet Beiträge und Titel.
6. Das Modell ist so gebaut, dass Teil 7 (Föderation) es nicht umbauen muss,
   falls Foren dort teilbar werden (im Dach-Entwurf offen gelassen).

## Nicht-Ziele

- Keine Themen in Textkanälen („Thread an einer Nachricht“). Der
  Text-Entwurf hat das ausgeschlossen; Themen gibt es nur im Forum.
- Keine Unterforen und keine verschachtelten Antworten. Ein Thema ist eine
  flache Folge; die Ordnung darüber sind Kategorie und Forum-Kanal.
- Kein privates Thema innerhalb eines Forums. Ein Thema sieht, wer das Forum
  sieht.
- Kein Nachladen, kein endloses Scrollen, kein Einklappen langer Beiträge.
- Keine einstellbare Seitengröße.
- Keine Reaktionen, keine Umfragen, kein „als Lösung markieren“, keine
  Sortierung nach Beliebtheit.
- Kein automatisches Archivieren oder Schließen nach Zeit.
- Kein Lesestand auf dem Server und keine „gelesen von“-Anzeige.
- Keine Benachrichtigungen des Betriebssystems, kein „Folgen“ (Entscheidung
  12).
- Kein Ende-zu-Ende. Der Betreiber kann alles lesen, wie bei allem Text.

## Regeln, die unverändert gelten

Diese Regeln stammen aus Teil 4 und aus `CLAUDE.md`. Das Forum ändert keine
davon.

- Über der Themenliste **und** über jedem Thema steht dauerhaft der feste
  Satz: „Text und Dateien kann der Betreiber dieses Servers lesen.“
  (`TEXT_OPERATOR_NOTICE` in `src/lib/sgtext.ts`). Nichts im Forum wird
  „verschlüsselt“ genannt.
- Text ist nicht vertrauenswürdig. Beiträge werden aus dem Baum von
  `src/lib/markdown.ts` als React-Elemente dargestellt, nie als HTML; es
  gibt keinen HTML- und keinen Bild-Knoten.
- **Der Titel ist kein Markdown.** Er ist eine Zeile reiner Text und wird
  wie ein Name dargestellt (in `<bdi>`, ohne Auszeichnung, ohne Links, ohne
  Erwähnungen).
- Der Webview ruft keine Adresse ab, weil ein Beitrag oder ein Titel sie
  enthält. Links öffnen sich über den Befehl `open_link` (nur `http` und
  `https`) im Systembrowser.
- Dateien wählt der Rust-Teil aus und nennt sie dem Webview nur als Griff
  (`sg_file_pick`, `sg_file_take`); Hoch- und Herunterladen macht der
  Client-Kern mit einmaligen Tickets. Ob eine Datei ein Bild ist,
  entscheiden ihre ersten Bytes (`sniff_image`). Nur PNG, JPEG, GIF und WebP
  bis 10 MB werden angezeigt.
- Linkvorschauen holt der Server (`preview.rs`), nie ein Client. GIFs aus
  der Suche bleiben Verweise (`GifRef`), geprüft mit `gif_ok` auf dem
  Server, in der App-Schicht und in der Oberfläche.
- Ein Anzeigename identifiziert niemanden. Themen und Beiträge nennen
  Verfasser und Bearbeiter mit der Kennung; der angezeigte Name kommt aus
  der Mitgliederliste des Lesers, nie aus dem Beitrag.
- **Sichtbarkeit** (B1, gebaut als Protokoll 12): Ein Forum-Kanal wird
  freigegeben wie jeder andere Kanal. Wer das Forum nicht sieht, bekommt
  weder Themen noch Beiträge, weder als Antwort noch als Ereignis, und jeder
  Befehl darauf antwortet `not-found`, genau wie bei einem Forum, das es
  nicht gibt. Jeder Forum-Befehl holt den Kanal über `store::seen_channel`.
  Ereignisse gehen an `store::text_readers`; die neuen Ereignisse werden in
  `hub::for_everyone` als „nicht für alle“ eingetragen, sonst übersetzt der
  Server nicht. Das Forum entscheidet an keiner Stelle selbst, wer etwas
  sieht. Rechte gelten wie bisher je Rolle für den ganzen Server; je Kanal
  lässt sich nur einstellen, wer ihn sieht.
- **Rangregel:** Die Prüfungen stehen in den Speicherfunktionen, in der
  Transaktion, die die Änderung macht (`store.rs`, `above`, `actor`), nicht
  in `ws.rs` und nie nur in der Oberfläche. `src/lib/moderation.ts`
  entscheidet nur, was angeboten wird.
- Keine Verträglichkeit mit älteren Versionen: Jede Änderung am Draht erhöht
  die Protokollnummer, ohne `#[serde(default)]` und ohne Rückfallwege.
- Aussehen nach dem Dach-Entwurf und B13: umrandete Zeilen, Mono für
  Technisches, Schilder. Keine Karten mit Avataren und **keine
  Sprechblasen**, auch nicht als Zeichen für die Zahl der Beiträge oder für
  „antworten“. Das Zeichen des Forums ist die Themenliste.

## Das Modell

### Thema und Beitrag

Das Thema ist ein eigener Datensatz, seine Beiträge sind gewöhnliche
Nachrichten, die auf das Thema zeigen (Entscheidung 13). Eine neue Tabelle
`topics` hält, was dem Thema gehört (Titel, Forum, Eröffner, geschlossen,
angeheftet, gelöscht, Zähler). Die Beiträge stehen in der vorhandenen
Tabelle `messages`, mit einer neuen Spalte `topic_id`. Der erste Beitrag ist
ein Beitrag wie jeder andere.

Die verworfene Bauweise war „das Thema ist eine Nachricht mit Titel, alle
weiteren Beiträge sind Antworten auf sie“. Die Gründe gegen sie, damit
niemand sie wieder einführt:

1. Der erste Beitrag und das Thema sind verschiedene Dinge. Der Verfasser
   löscht seinen ersten Beitrag wie jeden anderen (dort steht dann
   „gelöschter Beitrag“), und das Thema mit Titel und den übrigen Beiträgen
   bleibt. „Thema löschen“ ist eine eigene Handlung mit eigenen Regeln.
2. `reply_id` heißt „dieser Beitrag antwortet auf jenen“ und wird als
   Zitatzeile angezeigt. Dieselbe Spalte kann nicht auch „gehört zum Thema“
   bedeuten.
3. Sortierung, Zähler und Zustand sind Spalten des Themas, nicht jeder
   Nachricht.
4. Dateien, Vorschau und GIF hängen an `(origin, id)` der Nachricht und
   brauchen keine Änderung am Speicher.

### Namen und Ereignisse (Föderation)

- Ein Thema heißt wie eine Nachricht: `(Ursprungsserver, ID)`, ID zufällig
  (UUID v4). Der Name ändert sich nie, auch nicht beim Verschieben.
- Ein Beitrag ist eine Nachricht und behält seinen Namen `(origin, id)`.
  Dazu trägt er den Namen seines Themas.
- Was am Thema geändert wird (Titel, schließen, öffnen, anheften,
  verschieben, löschen), wird als Ereignis in einer neuen Tabelle
  `topic_events` gespeichert, nach dem Muster von `message_events`: wer,
  wann, was, bei einer Titeländerung der neue Titel. Das Thema selbst hält
  den aktuellen Stand.
- Damit hat Teil 7 für Themen dasselbe in der Hand wie für Nachrichten:
  dauerhafte Namen und eine Folge von Ereignissen. Ob Foren überhaupt
  geteilt werden, bleibt Sache von Teil 7.

### Zwei Zähler

Heute hat jede Nachricht eine laufende Nummer **je Kanal** (`seq`, ab 1,
ohne Lücken, vom Server vergeben; eindeutiger Index `messages_channel_seq`).
Im Forum gibt es zwei Zähler:

- **Beitragsnummer je Thema.** `seq` eines Beitrags zählt innerhalb seines
  Themas ab 1 ohne Lücken. Der erste Beitrag hat die 1. Ein gelöschter
  Beitrag behält seine Nummer und seinen Platz.
- **Aktivitätsnummer je Forum.** Jeder neue Beitrag und jedes neue Thema
  erhöht einen Zähler des Forum-Kanals. Das Thema merkt sich den Wert seiner
  letzten Aktivität (`activity`).

Die Aktivitätsnummer dient der Sortierung der Themenliste (ohne Uhren zu
vergleichen) und der Ungelesen-Marke am Forum-Kanal: Der Schnappschuss nennt
je Kanal die letzte Nummer (`TextHead { channel_id, last_seq }`); für einen
Forum-Kanal steht dort die Aktivitätsnummer. Am Format ändert sich nichts.

Folge für die Datenbank: Der eindeutige Index über `(channel_id, seq)` gilt
künftig nur für Nachrichten ohne Thema; für Beiträge kommt ein eindeutiger
Index über `(topic_id, seq)` dazu.

### Seiten

Die Seitengröße ist fest: `POSTS_PER_PAGE = 20`, `TOPICS_PER_PAGE = 25`,
beide als Konstanten im Protokoll-Crate, damit Server und App dieselbe Zahl
benutzen.

**Seiten eines Themas.**

- Seite `p` (ab 1) enthält die Beiträge mit den Nummern `(p − 1) × 20 + 1`
  bis `p × 20`. Der Beitrag mit der Nummer `n` steht auf Seite
  `⌈n ÷ 20⌉`, für immer.
- Die Zahl der Seiten ist `⌈posts ÷ 20⌉`; `posts` ist die höchste
  Beitragsnummer des Themas.
- **Ein gelöschter Beitrag zählt weiter als Platz.** Er steht auf seiner
  Seite als „gelöschter Beitrag“. So verschiebt Löschen keine Seitennummer,
  und ein Verweis auf „Seite 3“ zeigt morgen dieselben Beiträge.
- Der Server liefert eine Seite immer vollständig. Eine Seite wird nie nach
  Größe gekürzt (siehe Offener Punkt 1: Die heutige Grenze von 48 KiB je
  Verlaufsseite reicht dafür nicht).
- Wer eine Seite hinter dem Ende verlangt, bekommt die letzte Seite; die
  Antwort nennt die Nummer der gelieferten Seite. So kommt „letzte Seite“
  ohne eigene Abfrage aus.

**Seiten der Themenliste.**

- Die Reihenfolge ist: angeheftete Themen zuerst, dann alle anderen nach
  letzter Aktivität, das jüngste oben. Gelöschte Themen bleiben an ihrem
  Platz in dieser Reihenfolge (Entscheidung 7) und zählen mit.
- Seite `p` enthält die Themen 25 × (p − 1) + 1 bis 25 × p dieser
  Reihenfolge. Die Antwort nennt die Gesamtzahl der Themen; daraus ergibt
  sich die Zahl der Seiten.
- Anders als im Thema sind die Seitennummern der Liste **nicht dauerhaft**:
  Ein neuer Beitrag hebt sein Thema nach oben, und alle dazwischen rücken
  einen Platz. Das ist bei jedem Forum so, das nach Aktivität sortiert.
  Nichts wird dadurch unerreichbar; es steht nur auf einer anderen Seite.

### Was ein Thema trägt

Auf dem Draht (neuer Typ `Topic`):

| Feld | Bedeutung |
| --- | --- |
| `origin`, `id` | der dauerhafte Name |
| `channel_id` | das Forum, in dem es gerade liegt |
| `title` | eine Zeile, 1 bis 100 Zeichen; leer, wenn das Thema gelöscht ist |
| `author`, `at` | Eröffner (Kennung) und Serverzeit |
| `posts` | höchste Beitragsnummer, gelöschte Beiträge mitgezählt; 0, wenn das Thema gelöscht ist |
| `last_at`, `last_author` | Zeit und Verfasser des neuesten Beitrags |
| `activity` | Aktivitätsnummer des Forums bei der letzten Aktivität |
| `closed` | geschlossen, und ob der Eröffner selbst geschlossen hat (Offener Punkt 4) |
| `pinned` | angeheftet |
| `deleted` | `None`, oder wann gelöscht wurde und ob durch den Eröffner oder die Moderation |
| `excerpt` | Anfang des ersten Beitrags (wie die Zitatzeile einer Antwort, `excerpt_of`, 140 Zeichen); leer, wenn der erste Beitrag oder das Thema gelöscht ist |
| `tags` | Schlagworte, erst mit Lieferung 5c |

`posts` ist zugleich die Zahl, gegen die die App ihren Lesestand je Thema
vergleicht.

Eine Nachricht (`Message`) bekommt zwei Felder:

- `topic: Option<Id>`: bei Beiträgen die Themen-ID, in Textkanälen und
  Funk-Chats `None`. `channel_id` nennt weiter den Kanal, beim Beitrag also
  das Forum.
- `edited_by: Option<Id>`: wer den Text zuletzt geändert hat, wenn es nicht
  der Verfasser war. `None` heißt: nie geändert, oder zuletzt vom Verfasser.
  Die Tabelle `message_events` hält das schon fest (Spalte `by`); auf dem
  Draht fehlte es.

### Befehle und Ereignisse

Neu:

| Befehl | Wirkung | Antwort | Lieferung |
| --- | --- | --- | --- |
| `TopicOpen { channel_id, nonce, title, text, files, gif }` | legt Thema und ersten Beitrag in einem Schritt an | das Thema und sein erster Beitrag | 5a |
| `TopicList { channel_id, page }` | eine Seite der Themenliste | Seitennummer, Gesamtzahl der Themen, bis zu 25 Themen | 5a |
| `TopicRead { channel_id, id, page }` | eine Seite eines Themas | das Thema, Seitennummer, bis zu 20 Beiträge aufsteigend | 5a |
| `TopicEdit { channel_id, id, title }` | ändert den Titel | `Ok` | 5a |
| `TopicDelete { channel_id, id }` | löscht das Thema | `Ok` | 5a |
| `TopicClose { channel_id, id, on }` | schließt oder öffnet | `Ok` | 5b |
| `TopicPin { channel_id, id, on }` | heftet an oder löst | `Ok` | 5b |
| `TopicMove { channel_id, id, to }` | verschiebt in ein anderes Forum | `Ok` | 5b |

Geändert:

- `MsgSend` bekommt `topic: Option<Id>`. In einem Forum ist das Thema
  Pflicht, in jedem anderen Kanal verboten (`invalid`).
- `MsgHistory` bleibt, wie es ist, und gilt nur für Textkanäle und
  Funk-Chats. Auf einen Forum-Kanal antwortet es wie heute `invalid`. Ein
  Thema wird nur über `TopicRead` gelesen. Es gibt damit keinen Weg, ein
  Thema rückwärts nachzuladen.
- `MsgEdit` bleibt auf dem Draht gleich. Der Server lässt bei einem Beitrag
  neben dem Verfasser auch die Moderation zu (siehe „Wer was darf“).
- `MsgDelete`, `FileBegin`, `FileGet` bleiben unverändert: Eine Nachricht
  ist über Kanal und ID eindeutig, und eine Datei gehört wie heute zum Kanal
  (hier: zum Forum) und wird erst durch den Beitrag sichtbar, der sie nennt.

Ereignisse an alle, die das Forum sehen (`store::text_readers`):

- `TopicUpserted { topic }`: neues Thema, geänderter Titel oder Zustand,
  gelöschtes Thema (mit `deleted`), und bei jedem neuen Beitrag (Zähler,
  letzter Verfasser, Aktivität).
- `TopicGone { channel_id, id }`: Das Thema ist aus diesem Forum
  verschwunden, weil es verschoben wurde. Ein gelöschtes Thema verschwindet
  nicht; es kommt als `TopicUpserted`.
- `MsgPosted` und `MsgChanged` wie heute, mit dem Thema im Beitrag.

Ein neuer Beitrag erzeugt also zwei Ereignisse je Empfänger: den Beitrag und
den neuen Stand des Themas. Jeder, der das Forum sieht, bekommt jeden
Beitrag, so wie heute jeder Leser eines Textkanals jede Nachricht bekommt.
Die App wertet `MsgPosted` nur für die Seite aus, die sie gerade zeigt. Ein
Abonnement je Thema auf dem Server wäre sparsamer, aber ein neuer Zustand je
Verbindung; das lohnt erst, wenn die Last es verlangt.

`Snapshot::apply` hält die letzte Nummer je Kanal heute aus `MsgPosted`
aktuell. Für ein Forum muss sie aus `TopicUpserted` kommen
(Aktivitätsnummer), und ein `MsgPosted` mit Thema darf `last_seq` nicht
anfassen. Das ist die eine Stelle, an der ein bestehender Zweig anders
rechnen muss.

`TopicOpen` trägt wie `MsgSend` eine Zufallszahl des Clients (`nonce`).
Kommt dieselbe nach einem Verbindungsabbruch noch einmal, gibt der Server
das schon angelegte Thema zurück statt ein zweites anzulegen. Die Zahl ist
die des ersten Beitrags; der vorhandene Index `(author, nonce)` deckt das.

### Was mit den Teilen eines Beitrags geschieht

- **Dateien:** unverändert. Hochladen in das Forum (`FileBegin` mit der
  Kanal-ID des Forums), dann im Beitrag oder in `TopicOpen` nennen. Grenzen
  wie heute (10 Dateien je Beitrag, `FILE_MAX_MB`, `FILES_MAX_GB`). Braucht
  das Recht `ATTACH`.
- **Linkvorschau:** unverändert. Der Auftrag nennt Kanal und Nachricht, das
  Ergebnis kommt als `MsgChanged`.
- **GIF:** unverändert, als Verweis.
- **Antwort auf einen Beitrag:** wie im Textkanal, aber nur auf einen
  vorhandenen, nicht gelöschten Beitrag **desselben Themas**. Anzeige flach
  mit Zitatzeile; die Zitatzeile nennt die Nummer des Beitrags, und ein
  Klick führt auf dessen Seite.
- **Bearbeiten:** ersetzt den Text. Ändert die Moderation, setzt der Server
  `edited_by`; ändert danach der Verfasser selbst, ist `edited_by` wieder
  leer, denn der Text ist dann wieder seiner. Das Protokoll hält den
  Eingriff der Moderation in jedem Fall fest.
- **Löschen eines Beitrags:** wie im Textkanal. Text, Dateien, Vorschau und
  GIF sind weg, auch die gespeicherten Bearbeitungen; der leere Eintrag
  bleibt und behält Nummer und Platz auf seiner Seite.
- **Suche** (5b): `MsgSearch` schließt Foren ein. Ein Treffer ist ein
  Beitrag; die Antwort nennt zu den Treffern ihre Themen, damit die App den
  Titel zeigen und auf die Seite des Beitrags springen kann (sie rechnet die
  Seite aus der Beitragsnummer). Zusätzlich werden Titel durchsucht; ein
  Titel-Treffer erscheint als Thema. Gelöschte Themen und Beiträge sind
  nicht auffindbar. Die Suche bleibt ein Durchgang über die neuesten 20.000
  Nachrichten des Servers (`SEARCH_SCAN` in `store.rs`), kein
  Volltextindex.

### Verschieben (5b)

Ein verschobenes Thema behält Namen, Beitragsnummern, Seiten und Inhalt. Es
ändern sich das Forum am Thema, an seinen Beiträgen und an deren Dateien
(eine Datei wird über ihren Kanal abgerufen). Im Zielforum bekommt das Thema
eine neue Aktivitätsnummer und steht damit oben.

Für die Empfänger: Wer nur das alte Forum sieht, bekommt `TopicGone`; wer
nur das neue sieht, bekommt `TopicUpserted`; wer beide sieht, bekommt
beides. Der Verschiebende muss beide Foren sehen; ein Zielforum, das er
nicht sieht, antwortet `not-found`. Ein gelöschtes Thema lässt sich nicht
verschieben.

## Was ein Mitglied sieht und tut

### Themenliste

Ein Klick auf einen Forum-Kanal (im Kanalbaum mit dem Zeichen der
Themenliste) zeigt die Themenliste statt eines Verlaufs:

- Oben der feste Betreiber-Satz und, mit dem nötigen Recht, „Neues Thema“.
- Darunter die Themen der Seite, je Thema eine umrandete Zeile: Titel,
  darunter in Mono der Eröffner, die Zahl der Beiträge (als Zahl mit dem
  Wort „Beiträge“, ohne Sprechblase), Zeit und Verfasser des letzten
  Beitrags, und der Anfang des ersten Beitrags. Schilder `FEST`
  (angeheftet) und `ZU` (geschlossen). Eine Marke für Ungelesenes.
- Ein gelöschtes Thema steht an seinem Platz als Zeile „Dieses Thema wurde
  gelöscht“, ohne Titel und ohne Textanfang (Entscheidung 7; was die Zeile
  sonst nennt, ist Offener Punkt 5).
- Unter und über der Liste die Seitenleiste: „erste“, „zurück“, die
  Seitennummern um die aktuelle herum, „weiter“, „letzte“ und ein Feld für
  den direkten Sprung. Sie steht auch bei nur einer Seite da („Seite 1 von
  1“), damit die Ansicht immer gleich aussieht.
- Kommt ein Ereignis, während die Liste offen ist, ändert die App nur, was
  auf der gezeigten Seite steht (Zähler, Schilder, Marke), und sortiert
  nicht unter dem Mauszeiger um. Ein Hinweis „Es gibt Neues, Liste neu
  laden“ holt die Seite frisch.
- Erste Lieferung: nur diese eine Sortierung.

### Thema eröffnen

„Neues Thema“ öffnet ein Formular: Titel (Pflicht, eine Zeile), darunter
das gewohnte Eingabefeld mit Büroklammer und GIF. Der erste Beitrag braucht
Text, eine Datei oder ein GIF, wie jede Nachricht. Enter im Titel springt
ins Textfeld; gesendet wird mit dem Knopf, nicht mit Enter, damit ein
halbfertiges Thema nicht versehentlich eröffnet wird.

### Thema lesen und schreiben

Ein Klick auf ein Thema ersetzt die Liste durch das Thema: oben „Zurück zur
Themenliste“, der Titel, die Schilder, der Betreiber-Satz; darunter die
Seitenleiste, die 20 Beiträge der Seite, noch einmal die Seitenleiste und
das Eingabefeld.

- **Eine Seite zeigt genau ihre Beiträge**, jeden ganz. Es gibt keinen
  Knopf „Ältere nachladen“ und keinen gekürzten Beitrag mit „mehr anzeigen“.
- Jeder Beitrag trägt in Mono seine Nummer (`#17`), den Verfasser und die
  Zeit. Hat die Moderation ihn geändert, steht darunter „bearbeitet von
  <Name> am <Zeit>“ (Entscheidung 5); hat der Verfasser selbst geändert,
  steht wie im Textkanal „bearbeitet“.
- Die Darstellung eines Beitrags (Markdown, Dateien, Bilder, GIF, Vorschau,
  Zitatzeile) ist dieselbe wie im Textkanal und benutzt denselben Code. Die
  Verlaufsansicht selbst (`TextView.tsx` mit ihrem Nachladen und
  `textReducer` mit seiner Lückenprüfung) wird für das Lesen eines Themas
  **nicht** benutzt; das Thema bekommt eine eigene Seitenansicht.
- Ein Thema öffnet auf der Seite mit dem ersten ungelesenen Beitrag, ein
  nie geöffnetes auf Seite 1.
- Wer einen Beitrag schreibt, landet danach auf der Seite dieses Beitrags
  (der letzten).
- Kommt ein neuer Beitrag, während die letzte Seite offen und noch nicht
  voll ist, erscheint er dort. Sonst ändert sich nur die Seitenleiste („Seite
  4 von 5“), und ein Hinweis nennt die neuen Beiträge.
- Ein Verweis auf einen Beitrag (Zitatzeile, Suchtreffer) führt auf dessen
  Seite und springt zum Beitrag.
- In einem geschlossenen Thema fehlt das Eingabefeld; dort steht „Dieses
  Thema ist geschlossen.“
- Ein gelöschtes Thema zeigt nur den Satz „Dieses Thema wurde gelöscht.“

### Wer was darf

Lesen darf, wer das Forum sieht (`SEE_CHANNEL` und die Freigabe des Kanals).

„Moderation“ heißt in dieser Tabelle: `MANAGE_MESSAGES` **und** ein höherer
Rang als der des Verfassers (beim Thema: des Eröffners).

| Handlung | eigener Inhalt | fremder Inhalt |
| --- | --- | --- |
| Thema eröffnen | `OPEN_THREAD` und `WRITE` | entfällt |
| Beitrag schreiben | `WRITE`, Thema nicht geschlossen | entfällt |
| Datei anhängen | zusätzlich `ATTACH` | entfällt |
| Beitrag bearbeiten | Verfasser, Thema nicht geschlossen | Moderation, auch im geschlossenen Thema; gekennzeichnet und im Protokoll |
| Beitrag löschen | Verfasser, auch im geschlossenen Thema | Moderation |
| Titel ändern | Eröffner, Thema nicht geschlossen | Moderation |
| Thema schließen | Eröffner | Moderation |
| Thema wieder öffnen | Eröffner (Offener Punkt 4) | Moderation |
| Thema löschen | Eröffner, solange kein anderer darin einen Beitrag stehen hat | Moderation |
| Thema verschieben | nie ohne das Recht | Moderation; beide Foren sichtbar |
| Thema anheften | nie ohne das Recht | `MANAGE_MESSAGES`, ohne Rangvergleich |
| Forum anlegen, umbenennen, löschen, freigeben, Schlagworte pflegen | `MANAGE_CHANNELS` | |

Einzelheiten:

- **Die Rangregel** ist die der Moderation seit Protokoll 9: Ein Mitglied
  handelt nur an Mitgliedern, deren höchster Rang unter dem eigenen liegt.
  Ein Moderator kann also den Beitrag eines Mitglieds ändern, nicht den
  eines Admins oder des Besitzers. Ein Verfasser, der den Server verlassen
  hat, steht auf Rang 0. Für das Löschen einzelner Nachrichten steht die
  Prüfung schon in `delete_message`; die Forum-Funktionen prüfen genauso, in
  derselben Transaktion wie die Änderung.
- **Die eingebauten Rollen:** Die Migration gibt `OPEN_THREAD` den Rollen
  „Mitglied“ und „Moderator“ (Entscheidung 6), so wie Migration 4 damals
  `WRITE` und `ATTACH` vergeben hat. `perm::MEMBER_DEFAULT` nimmt das Bit
  auf (`MODERATOR_DEFAULT` enthält `MEMBER_DEFAULT`). Selbst angelegte
  Rollen bleiben, wie sie sind.
- **„Solange kein anderer darin geantwortet hat“** (Entscheidung 10) heißt:
  Im Thema steht kein nicht gelöschter Beitrag eines anderen Mitglieds. Hat
  jemand geantwortet und seinen Beitrag selbst wieder gelöscht, darf der
  Eröffner das Thema löschen.
- **Thema löschen vergleicht nur mit dem Eröffner**, nicht mit jedem, der
  darin geschrieben hat. Sonst machte eine einzige Antwort des Besitzers ein
  Spam-Thema für jeden Moderator unlöschbar. Die Kehrseite: Mit dem Thema
  verschwinden auch Beiträge Ranghöherer. Das Moderationsprotokoll hält
  fest, wer es war.
- **Anheften ist ohne Rangvergleich**, weil es am Inhalt nichts ändert. Ein
  Moderator soll die Ankündigung des Besitzers anheften können.
- **Kein neues Recht.** `MANAGE_MESSAGES` heißt künftig „Nachrichten anderer
  löschen, Beiträge anderer bearbeiten und Themen moderieren“; die
  Beschriftung im Rollen-Dialog wird angepasst.
- **Jeder Befehl an einem gelöschten Thema** außer dem Lesen antwortet
  `not-found`, so wie heute das Bearbeiten einer gelöschten Nachricht.
- **Grenze, die aus der Sichtbarkeit folgt:** Rechte gelten je Rolle für den
  ganzen Server. Ein Forum „alle lesen und antworten, nur die Leitung
  eröffnet Themen“ lässt sich nur serverweit einstellen, nicht für ein
  einzelnes Forum. Rechte je Kanal sind nicht gebaut und gehören nicht
  hierher.

### Schlagworte (Lieferung 5c)

Entschieden ist nur der Zeitpunkt (Entscheidung 11). Der Umriss, auf den der
Plan für 5c aufbaut:

- Das Forum hat eine Liste von höchstens 20 Schlagworten (Name bis 32
  Zeichen), gepflegt mit `MANAGE_CHANNELS`.
- Ein Thema trägt höchstens 3. Setzen darf sie der Eröffner und die
  Moderation.
- Die Themenliste filtert nach einem Schlagwort, auf dem Server, weil die
  Liste in Seiten kommt. Der Filter ist ein Feld in `TopicList`; die
  Gesamtzahl in der Antwort zählt dann die gefilterten Themen.

## Grenzen und Missbrauch

| Grenze | Wert | Bemerkung |
| --- | --- | --- |
| Titel | 1 bis 100 Zeichen, eine Zeile | bereinigt wie ein Name (`clean_name_max`): keine Steuerzeichen, keine Zeichen, die die Schreibrichtung umkehren |
| Beitrag | 4.000 Zeichen, 10 Dateien | wie jede Nachricht (`MAX_TEXT_CHARS`, `MAX_MESSAGE_FILES`) |
| Seite eines Themas | 20 Beiträge, immer vollständig | Offener Punkt 1 |
| Seite der Themenliste | 25 Themen | passt in jedem Fall in eine Antwort (25 × höchstens rund 1 KiB) |
| Themen je Forum | 10.000 nicht gelöschte | danach `limit` |
| Angeheftete Themen je Forum | 5 | |
| Neue Themen je Mitglied | 5 in 10 Minuten | in der Datenbank gezählt, siehe unten |
| Beiträge, Bearbeitungen, Suchen, `TopicList`, `TopicRead` | 5 auf einmal, dann einer je Sekunde | der vorhandene Zähler je Verbindung (`TextBucket` in `ws.rs`) |

**Neue Themen werden in der Datenbank begrenzt, nicht je Verbindung.** Der
vorhandene Zähler für Text hängt an der Verbindung; wer neu verbindet, hat
ihn wieder voll. Ein Thema ist auffälliger als eine Nachricht, und ein
gelöschtes bleibt als Zeile stehen. Deshalb zählt der Server die in den
letzten 10 Minuten eröffneten Themen des Mitglieds beim Anlegen nach,
gelöschte eingeschlossen. Wer `MANAGE_MESSAGES` hat, ist ausgenommen.

Eine Grenze für Beiträge je Thema gibt es nicht. Die App hält von einem
Thema nur die gezeigte Seite im Speicher.

### Was ein gelöschtes Thema hinterlässt

- **Titel, alle Beitragstexte, alle Dateien, Vorschauen und GIF-Verweise
  werden gelöscht**, ebenso die gespeicherten Bearbeitungen und frühere
  Titel in `topic_events`. Es bleibt keine Kopie eines Textes (die Regel aus
  Teil 4). Der Titel im Moderationsprotokoll wird geschwärzt (siehe unten).
- **Die Beiträge werden als Zeilen entfernt**, nicht als leere Einträge
  behalten. Ihre Nummern und Seiten braucht niemand mehr.
- **Vom Thema bleibt der Eintrag:** Name `(origin, id)`, Forum, Eröffner,
  Zeit der Eröffnung, Aktivitätsnummer, wann gelöscht wurde und ob durch den
  Eröffner oder die Moderation. Dazu das Löschereignis. Das genügt der
  Themenliste und einem späteren Abgleich zwischen Servern.
- **Für Mitglieder bleibt die Zeile** „Dieses Thema wurde gelöscht“ an
  ihrem Platz in der Liste. Angeheftet ist ein gelöschtes Thema nicht mehr.
  Das Löschen hebt das Thema in der Liste nicht nach oben.
- Ein gelöschtes Thema lässt sich nicht wiederherstellen.

Wird ein **Forum-Kanal** gelöscht, gehen wie heute bei einem Textkanal alle
Inhalte mit ihm (die Tabellen hängen am Kanal). Der Lösch-Dialog in
`ChannelTree.tsx` sagt bei einem Forum, dass alle Themen darin gelöscht
werden.

### Moderationsprotokoll

Heute schreibt `delete_message` einen Eintrag `message-delete`, wenn jemand
eine fremde Nachricht löscht (Ziel: Name des Verfassers, Einzelheit: Name
des Kanals). Fürs Forum kommen dazu, jeweils nur bei Handlungen an fremdem
Inhalt und beim Anheften:

`message-edit`, `topic-delete`, `topic-rename`, `topic-close`,
`topic-reopen`, `topic-move`, `topic-pin`, `topic-unpin`.

- Ziel ist der Name des Verfassers oder Eröffners, Einzelheit der Name des
  Forums (beim Verschieben beide, beim Löschen zusätzlich die Zahl der
  Beiträge).
- **Jeder dieser Einträge nennt den Titel des Themas** (Entscheidung 8),
  auch `message-edit` und `message-delete` bei einem Beitrag. Bei
  `topic-rename` ist es der alte und der neue Titel.
- **Wird das Thema gelöscht, schwärzt dieselbe Transaktion den Titel in
  allen Einträgen, die dieses Thema betreffen**, auch in dem Eintrag
  `topic-delete` selbst und auch dann, wenn der Eröffner sein Thema selbst
  löscht. Der Eintrag bleibt („hat ein Thema von X im Forum Y gelöscht“),
  an der Stelle des Titels steht „[gelöscht]“. So bleibt die Regel wahr,
  dass Löschen jede gespeicherte Kopie des Textes entfernt.
- Der Text eines Beitrags steht nie im Protokoll, weder der alte noch der
  neue.
- Dafür braucht ein Protokolleintrag einen Bezug auf sein Thema, den es
  heute nicht gibt (Offener Punkt 3).

Wie bei der Sichtbarkeit gilt: Wer das Protokoll lesen darf (`VIEW_AUDIT`),
liest dort Namen von Foren und Titel von Themen, die er nicht sieht. Das ist
die bekannte Grenze aus `CLAUDE.md` („the moderation log names channels to
who may read it“), jetzt auch für Titel.

## Ungelesen

### Was als ungelesen zählt

Wie im Textkanal liegt der Lesestand **auf dem Gerät** (`localStorage`),
nicht auf dem Server.

- **Je Thema:** Die App merkt sich die höchste Beitragsnummer, die auf einer
  gezeigten Seite stand. Ein Thema ist ungelesen, wenn `posts` darüber
  liegt. Der Sprung „zum ersten ungelesenen Beitrag“ führt auf Seite
  `⌈(gelesen + 1) ÷ 20⌉` und dort zum Beitrag.
- **Am Forum-Kanal im Kanalbaum:** Die Marke zeigt „hier ist etwas neu, seit
  ich die Themenliste zuletzt gesehen habe“, also Aktivitätsnummer des
  Forums über dem gemerkten Wert. Die Themenliste öffnen löscht die Marke am
  Kanal; die Marken an den einzelnen Themen bleiben, bis man sie liest.
- **„Alle als gelesen markieren“** in der Themenliste setzt eine Grundlinie
  je Forum: Themen, deren letzte Aktivität darunter liegt, gelten als
  gelesen, auch ohne eigenen Eintrag. Ohne das zeigte ein neues Gerät in
  einem alten Forum jedes Thema als ungelesen.
- Ein gelöschtes Thema ist nie ungelesen.

Zwei Einzelheiten für den Bau: Die Lesestände je Thema brauchen einen
eigenen Speicherschlüssel, weil `markRead` in `sgtext.ts` Einträge
aufräumt, deren Schlüssel kein vorhandener Kanal ist. Und der Speicher je
Thema braucht eine Obergrenze (etwa die 2.000 zuletzt gelesenen Themen je
Server); was herausfällt, deckt die Grundlinie ab.

Bekannte Schwäche, wie beim Text: Der Lesestand wandert nicht zwischen
Geräten.

### Einem Thema folgen

Nicht in Teil 5 (Entscheidung 12). „Folgen“ braucht einen Stand je Mitglied
auf dem Server; den führt Stufe 2 der Erwähnungen ein, und „Folgen“ wird mit
ihr entworfen.

### Wo das Forum die Erwähnungen (B3) berührt

Stufe 1 der Erwähnungen ist gebaut (`src/lib/mentions.ts`, nur Oberfläche),
Stufe 2 ist entschieden und nicht gebaut.

- **Beiträge sind Nachrichten.** Eine Erwähnung in einem Beitrag wird
  dargestellt wie in jeder Nachricht, weil dieselbe Darstellung benutzt
  wird. Die Form der Marke (`<@user-id>`, `<#channel-id>`) ändert das Forum
  nicht.
- **Titel enthalten keine Erwähnungen.** Ein Titel ist reiner Text.
- **`#Kanal` auf ein Forum** führt zur Themenliste, Seite 1. Eine Erwähnung
  eines einzelnen Themas gibt es nicht; `TopicRead` liefert ein Thema nach
  seiner ID, falls B3 sie später will.
- **Stufe 2** (Zähler je Mitglied auf dem Server) muss für ein Forum
  entscheiden, ob je Forum oder je Thema gezählt wird. Das Feld `topic` am
  Beitrag gibt ihr beides in die Hand.

## Aufbau im Code

- `crates/singularity-protocol`: `Topic`, die neuen Befehle und Ereignisse,
  `topic` und `edited_by` an `Message`, `topic` an `MsgSend`; die
  Konstanten `POSTS_PER_PAGE` und `TOPICS_PER_PAGE` und die reine Rechnung
  „Beitragsnummer zu Seite“; `clean_title`; `Snapshot::apply` für die
  Aktivitätsnummer; `perm::MEMBER_DEFAULT` mit `OPEN_THREAD` (der Test, der
  den Wert festhält, ändert sich mit).
- `server/singularity`: Migration (Tabellen `topics`, `topic_events`, Spalte
  `messages.topic_id`, die zwei Indizes, die Rechte der eingebauten Rollen,
  der Bezug im Moderationsprotokoll). `store.rs`: `text_channel` und
  `may_text` lassen ein Forum nur zusammen mit einem Thema zu; die
  Seitenabfragen; die Themenfunktionen mit Rechten, Rangregel,
  Protokolleintrag und Schwärzung in derselben Transaktion; `edit_message`
  mit der Moderation. `ws.rs`: die Befehle, Ereignisse an
  `store::text_readers`. `hub.rs`: `TopicUpserted` und `TopicGone` in
  `for_everyone` als „nicht für alle“.
- `apps/singularity-client`: Themenliste und Thema im `Manager`, nach dem
  Muster von `text_send` und `text_history`; `sg-smoke` bekommt Befehle für
  Themen und Seiten, damit `e2e/text.sh` sie prüfen kann.
- `apps/companion/src-tauri`: `sg_topic_*`-Befehle mit Prüfung an der
  IPC-Grenze. Die neuen Befehle kommen in die Sperrliste von `sg_request`
  (dort sind die Textbefehle schon ausgeschlossen).
- `apps/companion/src`: reine Logik in `src/lib/sgforum.ts` (Seitenrechnung,
  Seitenleiste, Themenliste, Ungelesen, Grundlinie) mit Tests;
  `ForumView.tsx` (Liste, Formular „Neues Thema“), `TopicView.tsx`
  (Seitenansicht); die Darstellung eines einzelnen Beitrags wird aus
  `TextView.tsx` herausgelöst, damit beide Ansichten sie benutzen;
  `ServerView.tsx` ersetzt die Zeile „Forum folgt …“; `common.tsx` nimmt
  dem Forum das `soon`.

### Prüfungen

- Regeln und Speicher als Unit-Tests: Nummern je Thema ohne Lücken; Seite
  `p` enthält genau die Nummern ihres Bereichs, auch mit gelöschten
  Beiträgen dazwischen; eine Seite mit 20 Beiträgen größter Länge kommt
  vollständig an; Seite hinter dem Ende liefert die letzte; Reihenfolge und
  Gesamtzahl der Themenliste mit angehefteten und gelöschten Themen;
  wiederholte Zufallszahl bei `TopicOpen`; Antwort nur im selben Thema;
  geschlossen heißt kein Schreiben; jede Zeile der Rechtetabelle samt
  Rangregel; `edited_by` gesetzt und wieder leer; was ein gelöschtes Thema
  hinterlässt (kein Text in keiner Tabelle, Titel im Protokoll geschwärzt);
  Grenzen.
- Server über echte Verbindungen: Wer das Forum nicht sieht, bekommt kein
  Ereignis und auf jeden Befehl `not-found`; Verschieben zwischen einem
  sichtbaren und einem unsichtbaren Forum.
- `e2e/text.sh`: ein Abschnitt mit Forum (Thema eröffnen, mehr als 20
  Beiträge, Seite 2 lesen, Datei, Server-Neustart, Seite wiederfinden,
  Thema löschen und in der Liste als gelöscht sehen).
- Oberfläche: Die reine Logik hat Tests; die Ansicht selbst hat wie alles in
  der App keine. Sie muss am Bildschirm geprüft werden.

## Lieferungen

Drei Lieferungen (Entscheidung 13), jede ein Protokollschritt und für sich
benutzbar. Die Nummern stehen noch nicht fest: Protokoll 12 und Schema 11
sind der Stand; Protokoll 13 ist in der Anforderungsliste den Erwähnungen
Stufe 2, den Reaktionen und der Mitgliederspalte zugesagt (B3, B11, B15).
Siehe Offener Punkt 6.

| Lieferung | Inhalt | Ändert | Größe |
| --- | --- | --- | --- |
| **5a Themen** | Thema eröffnen; Themenliste und Thema in Seiten; Beiträge mit Dateien, GIF, Vorschau und Antwort; eigene Beiträge bearbeiten und löschen; fremde Beiträge bearbeiten (gekennzeichnet) und löschen; Titel ändern; Thema löschen mit Zeile „gelöscht“; Protokolleinträge mit Titel und Schwärzung; `OPEN_THREAD` für die eingebauten Rollen; Ungelesen-Marken mit „Alle als gelesen“; Sichtbarkeit; Grenzen | Protokoll, Schema, Server, Client-Kern, App-Schicht, Oberfläche, `sg-smoke`, `e2e/text.sh` | groß. Speicher und Darstellung der Beiträge sind da; neu sind die Seiten, die Themen und die ganze Ansicht |
| **5b Moderation und Suche** | Schließen, Öffnen, Anheften, Verschieben, deren Protokolleinträge; Suche über Beiträge und Titel mit Sprung auf die Seite | Protokoll, Server, Client-Kern, App-Schicht, Oberfläche | mittel |
| **5c Schlagworte** | Schlagworte je Forum, am Thema, Filter; zweite Sortierung („neueste Themen zuerst“) | Protokoll, Schema, alle Schichten | mittel bis klein |

Zu 5a: Die Spalten für „geschlossen“ und „angeheftet“ werden schon in 5a
angelegt (ohne Befehl dazu), damit 5b keine Tabelle umbauen muss. Löschen
und das Bearbeiten durch die Moderation gehören in 5a, weil ein Forum, in
dem sich Spam nicht entfernen lässt, nicht auf einen Server mit Fremden
gehört.

## Bekannte Grenzen

- Der Betreiber liest alles, auch in einem Forum, das nur wenige sehen.
- Wer Kanäle verwalten darf, sieht jedes Forum.
- Rechte gelten serverweit, nicht je Forum.
- Jeder, der ein Forum sieht, bekommt jeden Beitrag darin zugestellt, auch
  wenn er das Thema nie öffnet.
- Die Seitennummern der Themenliste ändern sich mit der Aktivität; die
  Seitennummern in einem Thema nicht.
- Gelöschte Themen bleiben als Zeilen stehen und füllen mit der Zeit Plätze
  in der Liste (Offener Punkt 5).
- Die Suche reicht nur über die neuesten 20.000 Nachrichten des Servers.
- Der Lesestand liegt auf dem Gerät.
- Ein gelöschtes Thema ist vom Server weg, aber nicht von den Geräten, die
  eine Seite davon gerade zeigen, bis deren App den Stand verwirft.
- Mit einem Thema verschwinden auch Beiträge Ranghöherer.
- Wer das Moderationsprotokoll liest, liest Titel aus Foren, die er nicht
  sieht.

## Offene Punkte

**Stand 2026-12-25 abends: alle sechs Punkte sind entschieden (Torsten, per Dialog).** Die Punkte unten bleiben zur Nachvollziehbarkeit stehen; es gilt:

1. Seitengröße: die Antwort auf `TopicRead` wird **nicht gekürzt** (a).
2. Bearbeiten durch die Moderation: **überall**, also auch in Textkanälen und im Chat eines Funkkanals (b, gegen die Empfehlung). Es gilt dieselbe Regel wie beim Löschen: `MANAGE_MESSAGES` und höherer Rang, Kennzeichnung „bearbeitet von <Name> am <Zeit>“, Eintrag im Moderationsprotokoll. Das betrifft `edit_message` für alle Kanalarten und muss im Plan als eigene Aufgabe stehen.
3. Titel im Moderationsprotokoll: **zwei neue Spalten** (Verweis auf das Thema, Titel) (a).
4. Wiederöffnen: der Ersteller öffnet **nur, was er selbst geschlossen hat** (a).
5. Gelöschtes Thema: Zeile **mit Ersteller, Zeit und „vom Ersteller“ oder „von der Moderation“, dauerhaft** (a).
6. Reihenfolge: **erst Protokoll 13**, das Forum beginnt bei Protokoll 14 (a).
   Nachtrag 2026-12-29: Protokoll 14 hat die Aufnahme neuer Mitglieder (B9) genommen; das Forum nimmt die nächste freie Nummer.

Hier stößt das Entschiedene an vorhandenen Code oder an eine Regel, oder die
Entscheidung lässt eine Einzelheit offen, die den Bau ändert. Jeder Punkt
braucht ein Wort von Torsten, bevor der Plan für die genannte Lieferung
geschrieben wird.

1. **Eine volle Seite passt nicht unter die heutige Seitengrenze** (5a).
   Entscheidung 1 und 2 verlangen 20 vollständige Beiträge je Seite. Der
   Server kürzt eine Verlaufsseite heute auf 48 KiB (`MAX_PAGE_BYTES`,
   `cut_page` in `store.rs`) und liefert dann weniger Nachrichten. Ein
   Beitrag darf 4.000 Zeichen haben, das sind bis zu 16 KiB, dazu bis zu 10
   Dateien und 3 Vorschauen. 20 solche Beiträge sind mehr als 320 KiB. Die
   Grenze von 64 KiB je Rahmen (`MAX_FRAME_BYTES` in `ws.rs`) gilt nur für
   das, was der Server annimmt; ausgehend gibt es schon eine größere
   Antwort (`VoiceJoined` mit rund 170 KB bei 100 Leuten im Kanal, in
   `CLAUDE.md` als hingenommen vermerkt).
   - a) Die Antwort auf `TopicRead` wird nicht gekürzt. Ihre Größe ist
     durch 20 × die größte Nachricht begrenzt (im schlimmsten Fall rund ein
     halbes MiB), und `TopicRead` zählt gegen den Zähler für Text (eine
     Abfrage je Sekunde).
   - b) Die Antwort kommt in mehreren Rahmen (Teil 1 von n), jeder unter
     48 KiB; die App zeigt die Seite, wenn alle da sind.
   - c) Eine Seite endet früher, wenn sie zu groß wird. Das widerspricht
     der festen Seitengröße und scheidet aus.
   Empfehlung: a). Es ist die kleinste Änderung, die Größe hat eine feste
   Obergrenze, und der gewöhnliche Fall liegt weit darunter. b) lohnt erst,
   wenn eine Messung zeigt, dass solche Antworten die Verbindung für andere
   Nachrichten spürbar aufhalten.

2. **Bearbeitet die Moderation fremde Nachrichten nur im Forum oder
   überall?** (5a)
   Entscheidung 3 nennt Beiträge und Themen. Beiträge sind Nachrichten, und
   `edit_message` in `store.rs` ist für Textkanäle, Funk-Chats und künftig
   das Forum dieselbe Funktion. Beim Löschen wurde ausdrücklich „überall“
   entschieden (B8), beim Bearbeiten nicht.
   - a) Nur im Forum. `edit_message` lässt die Moderation nur zu, wenn die
     Nachricht ein Thema hat.
   - b) Überall, mit derselben Kennzeichnung und demselben Protokolleintrag.
   Empfehlung: a). Es ist, was entschieden wurde; in einem Chat ist ein
   fremder Eingriff in einen Satz heikler als in einem Forum, und Löschen
   genügt dort. b) wäre später eine kleine Änderung.

3. **Der Titel im Moderationsprotokoll braucht einen Bezug und eine
   nachträgliche Änderung** (5a).
   Die Tabelle `audit` hat heute nur Text (`actor_name`, `action`, `target`,
   `detail`), keinen Bezug auf das, wovon der Eintrag handelt, und kein
   Eintrag wird nach dem Schreiben geändert. Entscheidung 8 verlangt beides.
   - a) `audit` bekommt zwei Spalten: den Namen des Themas (nicht auf dem
     Draht) und den Titel. `AuditEntry` bekommt ein Feld für den Titel, das
     nach dem Schwärzen leer ist und einen Vermerk „geschwärzt“ trägt.
   - b) Der Titel steht im vorhandenen Feld `detail`, und die Schwärzung
     schreibt dieses Feld neu. Auch das braucht die Spalte mit dem Bezug.
   Empfehlung: a). Der Titel ist dann ein eigenes Feld, das sich sicher
   leeren lässt, ohne einen zusammengesetzten Text zu zerlegen. Es ist eine
   Änderung am Draht und gehört in den Protokollschritt von 5a.

4. **Öffnet der Eröffner ein Thema wieder, das die Moderation geschlossen
   hat?** (5b)
   Entscheidung 9 sagt, dass Ersteller und Moderation schließen und wieder
   öffnen können, nicht, wer wessen Schließung aufheben darf.
   - a) Der Eröffner öffnet nur, was er selbst geschlossen hat. Dafür merkt
     sich das Thema, wer geschlossen hat.
   - b) Der Eröffner öffnet jedes seiner Themen wieder.
   Empfehlung: a). Sonst hebt der Betroffene eine Entscheidung der
   Moderation mit einem Klick auf.

5. **Was die Zeile eines gelöschten Themas nennt, und ob sie je
   verschwindet** (5a).
   Entscheidung 7 legt den Satz fest und dass der Inhalt weg ist. Offen ist,
   ob die Zeile Eröffner und Zeit nennt, ob sie sagt, wer gelöscht hat, und
   was mit einem Forum geschieht, das sich über Jahre mit solchen Zeilen
   füllt.
   - a) Die Zeile nennt Eröffner, Zeit der Eröffnung und „vom Ersteller“
     oder „von der Moderation“ gelöscht, nicht den Namen des Moderators (der
     steht im Protokoll). Sie bleibt für immer.
   - b) Wie a), dazu kann die Moderation eine solche Zeile endgültig
     entfernen.
   - c) Die Zeile nennt nichts außer dem Satz.
   Empfehlung: a) für 5a. b) lässt sich nachreichen, wenn Listen sich
   wirklich füllen; ohne einen Namen (c) sieht niemand, wessen Thema fehlt,
   und fragt im Forum danach.

6. **Reihenfolge am Protokoll.**
   Die frühere Fassung dieses Entwurfs nannte Protokoll 13 für 5a. Die
   Anforderungsliste hat die 13 inzwischen den Erwähnungen Stufe 2, den
   Reaktionen und der Mitgliederspalte zugesagt. Zwei Protokolländerungen
   laufen nicht nebeneinander.
   - a) Erst das Paket für Protokoll 13, dann 5a als nächster Schritt.
   - b) Erst 5a, das Paket danach.
   Empfehlung: a). Das Paket ist kleiner und entschieden, und Reaktionen und
   der Zähler für Erwähnungen ändern `Message` und die Textereignisse, auf
   denen das Forum aufbaut. 5a setzt dann auf dem fertigen Stand auf.

## Dem Erbauer überlassen

- Ob die Aktivitätsnummer als Spalte am Kanal oder als Höchstwert über die
  Themen geführt wird.
- Die genaue Form der zwei eindeutigen Indizes über `messages` (zwei
  Teil-Indizes oder einer über einen Ausdruck).
- Ob die Seitenabfragen mit `OFFSET` oder über den Nummernbereich laufen (im
  Thema liegt der Bereich fest; in der Liste braucht es bei höchstens
  10.000 Themen keinen besonderen Aufwand).
- Die Namen der Antworten und die Form von `closed` und `deleted` auf dem
  Draht.
- Wie viele Seitennummern die Seitenleiste um die aktuelle herum zeigt.
- Ob Liste und Thema einander ersetzen (wie oben beschrieben) oder bei
  breitem Fenster nebeneinander stehen.
