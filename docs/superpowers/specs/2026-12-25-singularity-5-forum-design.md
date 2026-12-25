# SubraumSingularity Teil 5 — Forum

Stand: 2026-12-25 · Status: **Entwurf, nichts entschieden.** Eintrag B4 der
Anforderungsliste (`docs/superpowers/plans/2026-12-25-anforderungen.md`),
Teil 5 des Dach-Entwurfs (`2026-12-21-singularity-overview-design.md`). Die
offenen Punkte stehen am Ende unter „Entscheidungen für dich“. Gebaut wird
erst nach deinen Entscheidungen und aus einem eigenen Plan je Lieferung.

Was der Dach-Entwurf und der Text-Entwurf
(`2026-12-23-singularity-4-text-design.md`) entschieden haben, gilt hier und
wird nicht neu aufgemacht. Das Forum baut auf den Nachrichten von Teil 4 auf.

Was ich für diesen Entwurf gelesen habe: das Protokoll
(`crates/singularity-protocol/src/lib.rs`) ganz; im Server den
Nachrichten-, Datei-, Vorschau- und Suchteil von `store.rs`, die
Textbefehle in `ws.rs` und die Migrationen 4 bis 8; in der App
`src/lib/sgtext.ts` (Verlauf und Ungelesen-Marken). Nur überflogen:
`TextView.tsx`, `ChannelTree.tsx`, `ServerView.tsx`, der Client-Kern
(`apps/singularity-client/src/manager.rs`) und die `sg_text_*`-Befehle in
`src-tauri/src/singularity.rs`. Wo ich etwas über diese Dateien sage, steht
die Stelle dabei.

## Entschieden (Torsten, 2026-12-25)

Diese Punkte gelten und gehen dem Rest dieses Entwurfs vor. Wo der Text
weiter unten etwas anderes sagt, ist er vor dem Plan anzupassen (siehe die
Liste am Ende dieses Abschnitts).

1. **Foren haben eine echte Seitenaufteilung.** „Foren werden eine
   Pagination haben – es werden Foreneinträge nicht ausgeblendet!“ Ein Thema
   und die Themenliste werden in nummerierten Seiten gezeigt (Seite 1, 2, 3 …
   mit „erste“, „letzte“ und direktem Sprung), nicht als Verlauf, in dem
   ältere Beiträge erst auf „Ältere nachladen“ erscheinen. Jeder Beitrag
   bleibt über seine Seite erreichbar; nichts wird eingeklappt, gekürzt oder
   automatisch weggelassen.
2. **Der Ersteller und der Admin können einen Beitrag bearbeiten und
   löschen.** Der Verfasser seinen eigenen, der Admin auch fremde. Das gilt
   für Beiträge und für das Thema selbst (Titel, erster Beitrag).

Weitere Entscheidungen (Torsten, 2026-12-25, per Dialog):

3. **Kennzeichnung:** Ändert die Moderation einen fremden Beitrag, steht dort
   sichtbar „bearbeitet von <Name> am <Zeit>“, mit Eintrag im
   Moderationsprotokoll.
4. **Wer fremde Beiträge ändern und löschen darf:** wer „Nachrichten anderer
   löschen“ hat **und** im Rang über dem Verfasser steht (Besitzer, Admin,
   Moderator). Die Rangregel gilt beim Löschen fremder Nachrichten überall,
   auch in Textkanälen und Funk-Chats (B8).
5. **Seitengröße fest:** 20 Beiträge je Seite im Thema, 25 Themen je Seite.
6. **Thema eröffnen:** „Mitglied“ und „Moderator“ bekommen das Recht bei der
   Umstellung automatisch.
7. **Gelöschtes Thema bleibt sichtbar als gelöscht** („Dieses Thema wurde
   gelöscht“ in der Liste, Inhalt weg). Abweichend von der Empfehlung
   „nur Platzhalter“.
8. **Moderationsprotokoll nennt den Titel**, beim Löschen des Themas wird er
   dort geschwärzt. Abweichend von der Empfehlung „nie“.
9. **Schlagworte** später, als dritte Lieferung.
10. **Thema folgen** später, zusammen mit den Erwähnungen Stufe 2.
11. **Schließen:** Ersteller und Moderation können ein Thema schließen und
    wieder öffnen.
12. **Thema löschen durch den Ersteller** nur, solange niemand sonst darin
    geantwortet hat; danach löscht nur die Moderation das ganze Thema.
13. **Technik wie empfohlen:** Thema als eigener Eintrag, Zählung je Thema
    plus Aktivitätszähler je Forum, drei Lieferungen nach der Sichtbarkeit.

Damit sind alle elf Fragen am Ende dieses Dokuments beantwortet.

Frühere Vorschläge von mir (inzwischen durch die Punkte oben entschieden):
Von mir dazu vorgeschlagen, noch nicht entschieden:

- **Wer „der Admin“ ist:** Vorschlag: wer das Recht „Nachrichten anderer
  löschen“ hat und im Rang über dem Verfasser steht (Rangregel wie bei Kick
  und Bann; siehe B8 in der Anforderungsliste). Heute hätten das Besitzer,
  Admin und Moderator.
- **Fremde Beiträge bearbeiten ist neu.** Im Textkanal kann heute nur der
  Verfasser seinen Text ändern. Vorschlag für das Forum: Ein vom Admin
  geänderter Beitrag trägt sichtbar „bearbeitet von <Name> am <Zeit>“, und
  die Änderung steht im Moderationsprotokoll. Sonst ließen sich jemandem
  Worte in den Mund legen, ohne dass es jemand merkt.
- **Seitengröße:** Vorschlag 20 Beiträge je Seite im Thema, 25 Themen je
  Seite in der Liste, fest, nicht einstellbar.
- **Ein Link auf einen Beitrag** führt auf dessen Seite und springt zum
  Beitrag.

Was im Entwurf dadurch anzupassen ist:

- „Zwei Zähler“ und „Befehle und Ereignisse“: Die Seitenabfrage braucht eine
  Seitennummer und die Gesamtzahl (Beiträge im Thema, Themen im Forum), nicht
  nur „die 50 vor n“. Gelöschte Beiträge zählen weiter als Platz, damit sich
  Seitennummern nicht verschieben.
- „Thema lesen und schreiben“: keine Wiederverwendung des nachladenden
  Verlaufs aus dem Textkanal für das Lesen; die Darstellung eines Beitrags
  (Markdown, Dateien, GIF, Vorschau, Antwort) bleibt dieselbe.
- „Wer was darf“: Zeile „Beitrag bearbeiten: Verfasser, sonst nie“ wird zu
  „Verfasser, und der Admin nach der Regel oben“.
- „Ungelesen“: Der Sprung zum ersten ungelesenen Beitrag führt auf dessen
  Seite.
- Entscheidungsfragen 4, 5 und 10 am Ende sind davon berührt.

## Absicht

Ein Textkanal ist ein einziger langer Verlauf. Für Dinge, die über Tage
laufen und nebeneinander bestehen sollen (Einsatzplanung, Schiffsbau-Fragen,
Bewerbungen, Ankündigungen mit Rückfragen), geht darin alles durcheinander.
Ein **Forum** ist ein Kanal, der statt eines Verlaufs **Themen** enthält.
Ein Thema hat einen Titel und einen eigenen Verlauf aus Beiträgen. Das
entspricht den Forum-Kanälen von Discord und im Kern einem klassischen
Webforum mit einer Ebene: Forum → Thema → Beiträge.

## Was heute da ist und was nicht

Da ist:

- Die Kanalart. `ChannelKind::Forum` steht im Protokoll, die Datenbank
  speichert sie (`store.rs`, `kind_str`), und ein Forum-Kanal lässt sich
  heute schon anlegen, umbenennen, verschieben und löschen (Auswahl „Forum“
  in `apps/companion/src/singularity/common.tsx`, Schild `FORUM` aus
  `kindLabel` in `src/lib/singularity.ts`).
- Das Recht. `perm::OPEN_THREAD` (Bit 5) steht im Protokoll und im
  Rollen-Dialog („Themen eröffnen (Forum)“, `src/lib/moderation.ts`). Kein
  Code fragt es ab. Es haben heute nur Besitzer und Admin (alle Rechte);
  „Mitglied“ und „Moderator“ haben es nicht (`perm::MEMBER_DEFAULT`,
  `perm::MODERATOR_DEFAULT`).
- Alles, was ein Beitrag braucht: Nachrichten mit Namen
  `(Ursprungsserver, ID)`, Bearbeiten und Löschen als Ereignisse
  (`message_events`), Antworten, Dateien, Linkvorschau, GIF-Verweise, Suche,
  Verlauf in Seiten, die Markdown-Darstellung.

Nicht da ist:

- Jeder Inhalt. Der Server lehnt Nachrichten in einem Forum-Kanal
  ausdrücklich ab: `text_channel` in `store.rs` gibt für ein Forum `Invalid`
  zurück, und über diese Funktion laufen Schreiben, Lesen, Dateien und
  Löschen. Die Suche über alle Kanäle lässt Foren aus (`search`, Filter
  `ch.kind != ChannelKind::Forum`). Ein Test hält das fest (`ws.rs`, „A
  forum channel takes no messages yet“).
- Jede Ansicht. Wählt man heute einen Forum-Kanal, zeigt die App rechts die
  Zeile „Forum folgt in einem späteren Ausbauschritt.“ und darunter die
  Mitgliederliste (`ServerView.tsx`, Konstante `COMING`).
- Themen, Titel, Schließen, Anheften, Schlagworte: nichts davon gibt es, auch
  nicht im Datenmodell.

## Ziele

1. In einem Forum Themen eröffnen, die Themenliste sehen, ein Thema lesen
   und darin schreiben. Alles überlebt Neustarts.
2. Ein Beitrag kann alles, was eine Nachricht in einem Textkanal kann:
   Markdown, Dateien, GIF, Linkvorschau, Antwort auf einen anderen Beitrag,
   Bearbeiten und Löschen.
3. Moderation: Themen schließen, anheften, verschieben, löschen; fremde
   Beiträge löschen.
4. Ungelesen-Marken je Thema und am Forum-Kanal.
5. Die Suche findet Beiträge und Titel.
6. Das Modell ist so gebaut, dass Teil 7 (Föderation) es nicht umbauen muss,
   falls Foren dort teilbar werden (im Dach-Entwurf offen gelassen).

## Nicht-Ziele

- Keine Themen in Textkanälen („Thread an einer Nachricht“ wie bei Discord
  oder Slack). Der Text-Entwurf hat das ausgeschlossen; Themen gibt es nur
  im Forum.
- Keine Unterforen und keine verschachtelten Antworten. Ein Thema ist ein
  flacher Verlauf; die Ordnung darüber sind Kategorie und Forum-Kanal.
- Kein privates Thema innerhalb eines Forums. Sichtbar ist ein Thema für
  alle, die das Forum sehen.
- Keine Reaktionen, keine Umfragen, kein „als Lösung markieren“, keine
  Sortierung nach Beliebtheit.
- Kein automatisches Archivieren oder Schließen nach Zeit.
- Kein Lesestand auf dem Server und keine „gelesen von“-Anzeige (wie im
  Text-Entwurf).
- Keine Benachrichtigungen des Betriebssystems. Erwähnungen (B3) werden hier
  nicht entworfen, siehe „Ungelesen und Benachrichtigungen“.
- Kein Ende-zu-Ende. Der Betreiber kann alles lesen, wie bei allem Text.

## Regeln, die unverändert gelten

Diese Regeln stammen aus Teil 4 und aus `CLAUDE.md`. Das Forum ändert keine
davon; sie stehen hier, damit beim Bauen niemand eine Ausnahme einführt.

- Über der Themenliste **und** über jedem Thema steht dauerhaft der feste
  Satz: „Text und Dateien kann der Betreiber dieses Servers lesen.“
  (`TEXT_OPERATOR_NOTICE` in `src/lib/sgtext.ts`). Nichts im Forum wird
  „verschlüsselt“ genannt.
- Text ist nicht vertrauenswürdig. Beiträge werden aus dem Baum von
  `src/lib/markdown.ts` als React-Elemente dargestellt, nie als HTML; es
  gibt keinen HTML- und keinen Bild-Knoten.
- **Der Titel ist kein Markdown.** Er ist eine Zeile reiner Text und wird
  wie ein Name dargestellt (in `<bdi>`, ohne Auszeichnung, ohne Links).
- Der Webview ruft keine Adresse ab, weil ein Beitrag oder ein Titel sie
  enthält. Links öffnen sich über den Befehl `open_link` (nur `http` und
  `https`) im Systembrowser.
- Dateien wählt der Rust-Teil aus und nennt sie dem Webview nur als Griff
  (`sg_file_pick`); Hoch- und Herunterladen macht der Client-Kern mit
  einmaligen Tickets. Ob eine Datei ein Bild ist, entscheiden ihre ersten
  Bytes (`sniff_image`), auf dem Server und noch einmal in der App. Nur PNG,
  JPEG, GIF und WebP bis 10 MB werden angezeigt.
- Linkvorschauen holt der Server (`preview.rs`), nie ein Client. GIFs aus
  der Suche bleiben Verweise (`GifRef`), geprüft mit `gif_ok` auf dem
  Server, in der App-Schicht und in der Oberfläche.
- Ein Anzeigename identifiziert niemanden. Themen und Beiträge nennen ihren
  Verfasser mit der Kennung; der Name ist nur Anzeige.
- **Sichtbarkeit** (B1, wird gerade als Protokoll 12 gebaut): Ein Forum-Kanal
  wird freigegeben wie jeder andere Kanal. Wer das Forum nicht sieht,
  bekommt weder Themen noch Beiträge, weder als Antwort noch als Ereignis,
  und jeder Befehl darauf antwortet `not-found`. Das Forum benutzt dafür die
  eine Entscheidungsfunktion und die eine Empfängerfunktion, die B1 einführt,
  und entscheidet an keiner Stelle selbst. Wie in B1 gibt es nur „sehen“:
  Wer ein Forum sieht, darf darin, was seine Rollen ihm überall erlauben.
- Keine Verträglichkeit mit älteren Versionen: Jede Änderung am Draht erhöht
  die Protokollnummer, ohne `#[serde(default)]` und ohne Rückfallwege.
- Aussehen nach dem Dach-Entwurf: umrandete Zeilen, Mono für Technisches,
  Schilder. Keine Karten mit Avataren, keine Sprechblasen.

## Das Modell

### Die Frage

Zwei Bauweisen stehen zur Wahl:

- **A: Das Thema ist eine Nachricht.** Die eröffnende Nachricht bekommt
  einen Titel, alle weiteren Beiträge sind Antworten auf sie.
- **B: Das Thema ist ein eigener Datensatz**, und seine Beiträge sind
  gewöhnliche Nachrichten, die auf das Thema zeigen. Der erste Beitrag ist
  ein Beitrag wie jeder andere.

### Vorschlag: B

Eine eigene Tabelle `topics` für das, was dem Thema gehört (Titel, Forum,
Eröffner, geschlossen, angeheftet, Zähler), und die vorhandene Tabelle
`messages` für die Beiträge, mit einer neuen Spalte `topic_id`.

Gründe:

1. **Der erste Beitrag und das Thema sind verschiedene Dinge.** Der
   Text-Entwurf legt fest: Eine gelöschte Nachricht verliert ihren Text, ihr
   Eintrag bleibt. In Bauweise A wäre unklar, was ein Thema ist, dessen
   erste Nachricht gelöscht wurde. In B löscht der Verfasser seinen ersten
   Beitrag wie jeden anderen (dort steht dann „gelöschter Beitrag“), und das
   Thema mit Titel und den übrigen Beiträgen bleibt. „Thema löschen“ ist
   eine eigene Handlung mit eigenen Rechten.
2. **Antworten sind schon vergeben.** `reply_id` heißt heute „dieser Beitrag
   antwortet auf jenen“ und wird als Zitatzeile angezeigt. In A müsste
   dieselbe Spalte auch „gehört zum Thema“ bedeuten, und eine Antwort auf
   einen Beitrag mitten im Thema ließe sich nicht mehr ausdrücken.
3. **Die Themenliste ist eine eigene Abfrage.** Sortieren nach letzter
   Aktivität, Angeheftetes zuerst, Zähler: Das sind Spalten des Themas. In A
   stünden sie als meist leere Spalten an jeder Nachricht.
4. **Alles andere bleibt, wie es ist.** Bearbeiten, Löschen, Dateien,
   Vorschau und GIF hängen an `(origin, id)` der Nachricht und brauchen
   keine Änderung am Speicher.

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
  geteilt werden und wie zwei Server die Reihenfolge abgleichen, bleibt
  Sache von Teil 7; dieser Entwurf legt nur nichts in den Weg.

### Zwei Zähler

Heute hat jede Nachricht eine laufende Nummer **je Kanal** (`seq`, ab 1,
ohne Lücken, vom Server vergeben; eindeutiger Index
`messages_channel_seq`). Fürs Forum schlage ich zwei Zähler vor:

- **Beitragsnummer je Thema.** `seq` eines Beitrags zählt innerhalb seines
  Themas ab 1 ohne Lücken. Der erste Beitrag hat die 1.
- **Aktivitätsnummer je Forum.** Jeder neue Beitrag und jedes neue Thema
  erhöht einen Zähler des Forum-Kanals. Das Thema merkt sich den Wert
  seiner letzten Aktivität (`activity`).

Warum die Beitragsnummer je Thema und nicht je Forum zählt:

- Die App erkennt Lücken im geladenen Verlauf an der Nummer: `textReducer`
  in `sgtext.ts` nimmt eine neue Nachricht nur an, wenn ihre Nummer direkt
  an die letzte geladene anschließt, und verwirft bei einem Loch lieber den
  geladenen Stand. Zählt die Nummer je Thema lückenlos, funktioniert
  derselbe Code für ein Thema unverändert, mit der Themen-ID an der Stelle
  der Kanal-ID.
- Verschieben in ein anderes Forum ändert keine Beitragsnummer.
- „Ältere nachladen“ bleibt dieselbe Frage wie heute: „die 50 Beiträge vor
  Nummer n in diesem Thema“.

Wozu die Aktivitätsnummer dient, gleich dreifach:

- **Sortierung** der Themenliste nach letzter Aktivität, ohne Uhren zu
  vergleichen (wie bei Nachrichten: Die Nummer des Servers legt die
  Reihenfolge fest).
- **Blättern** in der Themenliste: „die 50 Themen mit Aktivität vor n“.
- **Ungelesen-Marke am Forum-Kanal:** Der Schnappschuss nennt heute je Kanal
  die letzte Nummer (`TextHead { channel_id, last_seq }`). Für einen
  Forum-Kanal steht dort die Aktivitätsnummer. Am Format ändert sich nichts.

Folge für die Datenbank: Der eindeutige Index über `(channel_id, seq)` gilt
künftig nur für Nachrichten ohne Thema; für Beiträge kommt ein eindeutiger
Index über `(topic_id, seq)` dazu.

### Was ein Thema trägt

Auf dem Draht (neuer Typ `Topic`):

| Feld | Bedeutung |
| --- | --- |
| `origin`, `id` | der dauerhafte Name |
| `channel_id` | das Forum, in dem es gerade liegt |
| `title` | eine Zeile, 1 bis 100 Zeichen |
| `author`, `at` | Eröffner (Kennung) und Serverzeit |
| `posts` | Zahl der Beiträge, den ersten eingeschlossen, gelöschte mitgezählt (es ist die höchste Beitragsnummer) |
| `last_at`, `last_author` | Zeit und Verfasser des neuesten Beitrags |
| `activity` | Aktivitätsnummer des Forums bei der letzten Aktivität |
| `closed`, `pinned` | Zustand |
| `excerpt` | Anfang des ersten Beitrags (wie die Zitatzeile einer Antwort, `excerpt_of`, 140 Zeichen); leer, wenn der erste Beitrag gelöscht ist |
| `tags` | Schlagworte, erst ab Lieferung 5c |

`posts` ist zugleich „bis wohin gibt es Beiträge“ und damit die Zahl, gegen
die die App ihren Lesestand je Thema vergleicht. Ein eigenes Feld dafür ist
nicht nötig.

Eine Nachricht (`Message`) bekommt ein Feld `topic: Option<Id>`: bei
Beiträgen die Themen-ID, in Textkanälen und Funkkanal-Chats `None`.
`channel_id` nennt weiter den Kanal, beim Beitrag also das Forum.

### Befehle und Ereignisse

Neu:

| Befehl | Wirkung | Antwort |
| --- | --- | --- |
| `TopicOpen { channel_id, nonce, title, text, files, gif }` | legt Thema und ersten Beitrag in einem Schritt an | das Thema und sein erster Beitrag |
| `TopicList { channel_id, before, limit }` | eine Seite der Themenliste, absteigend nach Aktivität; die erste Seite nennt zusätzlich die angehefteten Themen | Seite mit `more` |
| `TopicEdit { channel_id, id, title }` | ändert den Titel | `Ok` |
| `TopicDelete { channel_id, id }` | löscht das Thema | `Ok` |
| `TopicClose { channel_id, id, on }` | schließt oder öffnet (5b) | `Ok` |
| `TopicPin { channel_id, id, on }` | heftet an oder löst (5b) | `Ok` |
| `TopicMove { channel_id, id, to }` | verschiebt in ein anderes Forum (5b) | `Ok` |

Geändert:

- `MsgSend` und `MsgHistory` bekommen `topic: Option<Id>`. In einem Forum
  ist das Thema Pflicht, in jedem anderen Kanal verboten (`invalid`).
- `MsgEdit`, `MsgDelete`, `FileBegin`, `FileGet` bleiben unverändert: Eine
  Nachricht ist über Kanal und ID eindeutig, und eine Datei gehört wie heute
  zum Kanal (hier: zum Forum) und wird erst durch den Beitrag sichtbar, der
  sie nennt.

Ereignisse an alle, die das Forum sehen:

- `TopicUpserted { topic }`: neues Thema, geänderter Titel oder Zustand, und
  bei jedem neuen Beitrag (Zähler, letzter Verfasser, Aktivität).
- `TopicDeleted { channel_id, id }`.
- `MsgPosted` und `MsgChanged` wie heute, mit dem Thema im Beitrag.

Ein neuer Beitrag erzeugt also zwei Ereignisse je Empfänger: den Beitrag
und den neuen Stand des Themas. Das ist bewusst einfach gehalten: Jeder, der
das Forum sieht, bekommt jeden Beitrag, so wie heute jeder Leser eines
Textkanals jede Nachricht bekommt. Die App hält nur Beiträge von Themen
fest, die geöffnet wurden (so arbeitet `textReducer` schon). Ein
Abonnement je Thema auf dem Server wäre sparsamer, aber ein neuer Zustand
je Verbindung; das lohnt erst, wenn die Last es verlangt.

`Snapshot::apply` hält die letzte Nummer je Kanal aus `MsgPosted` aktuell.
Für Beiträge muss das aus `TopicUpserted` kommen (Aktivitätsnummer), nicht
aus der Beitragsnummer. Das ist die eine Stelle, an der ein bestehender
Zweig für Beiträge anders rechnen muss.

`TopicOpen` trägt wie `MsgSend` eine Zufallszahl des Clients (`nonce`).
Kommt dieselbe nach einem Verbindungsabbruch noch einmal, gibt der Server
das schon angelegte Thema zurück statt ein zweites anzulegen. Die Zahl ist
die des ersten Beitrags; der vorhandene Index `(author, nonce)` deckt das.

### Was mit den Teilen eines Beitrags geschieht

- **Dateien:** unverändert. Hochladen in das Forum (`FileBegin` mit der
  Kanal-ID des Forums), dann im Beitrag oder in `TopicOpen` nennen. Grenzen
  wie heute (10 Dateien je Beitrag, `FILE_MAX_MB`, `FILES_MAX_GB`). Braucht
  das Recht `ATTACH`.
- **Linkvorschau:** unverändert. Der Auftrag nennt Kanal und Nachricht
  (`PreviewJob` in `ws.rs`), das Ergebnis kommt als `MsgChanged`.
- **GIF:** unverändert, als Verweis.
- **Antwort auf einen Beitrag:** wie im Textkanal, aber nur auf einen
  vorhandenen, nicht gelöschten Beitrag **desselben Themas**. Anzeige flach
  mit Zitatzeile.
- **Bearbeiten und Löschen eines Beitrags:** wie im Textkanal. Löschen
  entfernt Text, Dateien, Vorschau und GIF; der leere Eintrag bleibt, damit
  die Nummern im Thema keine Lücke haben.
- **Suche:** `MsgSearch` schließt Foren ein (Lieferung 5b). Ein Treffer ist
  ein Beitrag; die Antwort nennt zu den Treffern ihre Themen, damit die App
  den Titel zeigen und hinspringen kann. Zusätzlich werden Titel durchsucht;
  ein Titel-Treffer erscheint als Thema. Gelöschte Themen und Beiträge sind
  nicht auffindbar. Die Suche bleibt, was sie heute ist: ein Durchgang über
  die neuesten 20.000 Nachrichten des Servers (`SEARCH_SCAN` in
  `store.rs`), kein Volltextindex. Mit Foren fällt Älteres schneller aus
  diesem Fenster; die Antwort sagt das wie heute mit `more`.

### Verschieben

Ein verschobenes Thema behält Namen, Beitragsnummern und Inhalt. Es ändern
sich das Forum am Thema, an seinen Beiträgen und an deren Dateien (eine
Datei wird über ihren Kanal abgerufen, `file_for_download`). Im Zielforum
bekommt das Thema eine neue Aktivitätsnummer und steht damit oben.

Für die Empfänger sieht es aus wie in B1: Wer nur das alte Forum sieht,
bekommt „gelöscht“; wer nur das neue sieht, bekommt „neu“; wer beide sieht,
bekommt den neuen Stand. Der Verschiebende muss beide Foren sehen.

## Was ein Mitglied sieht und tut

### Themenliste

Ein Klick auf einen Kanal mit dem Schild `FORUM` zeigt rechts die
Themenliste statt eines Verlaufs:

- Oben der feste Betreiber-Satz und, mit dem nötigen Recht, „Neues Thema“.
- Darunter die angehefteten Themen, dann alle anderen nach letzter
  Aktivität, das jüngste oben. Je Thema eine umrandete Zeile: Titel, darunter
  in Mono der Eröffner, die Zahl der Beiträge, Zeit und Verfasser des
  letzten Beitrags, und der Anfang des ersten Beitrags. Schilder `FEST`
  (angeheftet) und `ZU` (geschlossen). Eine Marke für Ungelesenes.
- Die Liste lädt 50 Themen; Herunterscrollen lädt die nächsten.
- Erste Lieferung: nur diese eine Sortierung. Eine zweite („neueste Themen
  zuerst“) ist reine Oberfläche plus ein Feld im Befehl und kann mit 5c
  kommen.

### Thema eröffnen

„Neues Thema“ öffnet ein Formular: Titel (Pflicht, eine Zeile), darunter
das gewohnte Eingabefeld mit Büroklammer und GIF. Der erste Beitrag braucht
Text, eine Datei oder ein GIF, wie jede Nachricht. Enter im Titel springt
ins Textfeld; gesendet wird mit dem Knopf, nicht mit Enter, damit ein
halbfertiges Thema nicht versehentlich eröffnet wird.

### Thema lesen und schreiben

Ein Klick auf ein Thema ersetzt die Liste durch das Thema: oben „Zurück zur
Themenliste“, der Titel, die Schilder, der Betreiber-Satz; darunter der
Verlauf und das Eingabefeld. Das ist die vorhandene Verlaufsansicht
(`TextView.tsx`) mit dem Thema als Quelle: Nachladen, ausstehende und
fehlgeschlagene Nachrichten, Bearbeiten, Löschen, Antworten, Bilder,
Vorschau verhalten sich wie im Textkanal.

In einem geschlossenen Thema fehlt das Eingabefeld; dort steht „Dieses
Thema ist geschlossen.“

### Wer was darf

Lesen darf, wer das Forum sieht (`SEE_CHANNEL` und die Freigabe aus B1).

| Handlung | eigener Inhalt | fremder Inhalt |
| --- | --- | --- |
| Thema eröffnen | `OPEN_THREAD` und `WRITE` (Entscheidung 3) | — |
| Beitrag schreiben | `WRITE`, Thema nicht geschlossen | — |
| Datei anhängen | zusätzlich `ATTACH` | — |
| Beitrag bearbeiten | Verfasser, Thema nicht geschlossen | nie |
| Beitrag löschen | Verfasser, auch im geschlossenen Thema | `MANAGE_MESSAGES` und höherer Rang |
| Titel ändern | Eröffner, Thema nicht geschlossen | `MANAGE_MESSAGES` und höherer Rang |
| Thema schließen | Eröffner | `MANAGE_MESSAGES` und höherer Rang |
| Thema wieder öffnen | Eröffner, wenn er selbst geschlossen hat | `MANAGE_MESSAGES` und höherer Rang |
| Thema löschen | Eröffner, solange kein anderer darin geschrieben hat | `MANAGE_MESSAGES` und höherer Rang |
| Thema verschieben | nie ohne das Recht | `MANAGE_MESSAGES` und höherer Rang; beide Foren sichtbar |
| Thema anheften | nie ohne das Recht | `MANAGE_MESSAGES`, ohne Rangvergleich |
| Forum anlegen, umbenennen, löschen, Schlagworte pflegen | `MANAGE_CHANNELS` | |

**Die Rangregel.** Die Moderation kennt seit Protokoll 9 eine Regel: Ein
Mitglied handelt nur an Mitgliedern, deren höchster Rang unter dem eigenen
liegt (`above` in `store.rs`, benutzt für Kick, Bann, Stummschalten,
Verschieben im Funk). Fürs Forum heißt das: Wer mit `MANAGE_MESSAGES` an
fremdem Inhalt handelt, muss im Rang **über dem Verfasser** stehen, beim
Beitrag über dessen Verfasser, beim Thema über dem Eröffner. Ein Moderator
kann also das Thema eines Mitglieds schließen, nicht das eines Admins oder
des Besitzers. Ein Verfasser, der den Server verlassen hat, hat Rang 0.

Zwei Einzelheiten:

- **Thema löschen vergleicht nur mit dem Eröffner**, nicht mit jedem, der
  darin geschrieben hat. Sonst machte eine einzige Antwort des Besitzers ein
  Spam-Thema für jeden Moderator unlöschbar. Die Kehrseite: Mit dem Thema
  verschwinden auch Beiträge Ranghöherer. Das Moderationsprotokoll hält
  fest, wer es war.
- **Anheften ist ohne Rangvergleich**, weil es am Inhalt nichts ändert. Ein
  Moderator soll die Ankündigung des Besitzers anheften können.

**Heute gilt die Rangregel für Nachrichten nicht.** `delete_message` in
`store.rs` prüft nur das Recht `MANAGE_MESSAGES`; ein Moderator kann eine
Nachricht des Besitzers löschen. Für Beiträge im Forum läuft dasselbe
`delete_message`. Entweder gilt die Regel dann überall (auch in Textkanälen
und Funkkanal-Chats) oder nirgends bei einzelnen Nachrichten; zwei
verschiedene Regeln für dieselbe Handlung wären schwer zu erklären. Siehe
Entscheidung 5.

**Braucht es ein neues Recht?** Vorschlag: nein. `MANAGE_MESSAGES` heißt
dann „fremde Nachrichten löschen und Themen moderieren“; die Beschriftung im
Rollen-Dialog wird angepasst. Discord trennt das („Threads verwalten“). Ein
eigenes Recht `MANAGE_THREADS` (Bit 20) wäre billig, aber eine Stellschraube
mehr, die fast jeder gleich wie `MANAGE_MESSAGES` setzt. Siehe
Entscheidung 4.

**Rechte ab Werk.** `OPEN_THREAD` haben heute nur Besitzer und Admin. Ohne
Änderung könnte auf einem frischen Server kein Mitglied ein Thema eröffnen.
Vorschlag: Die Migration gibt `OPEN_THREAD` den eingebauten Rollen
„Mitglied“ und „Moderator“ (so wie Migration 4 damals `WRITE` und `ATTACH`
vergeben hat). Selbst angelegte Rollen bleiben, wie sie sind.

**Grenze, die aus B1 folgt:** Rechte gelten je Rolle für den ganzen Server,
nicht je Kanal. Ein Forum „alle lesen und antworten, nur die Leitung
eröffnet Themen“ lässt sich nur serverweit einstellen (`OPEN_THREAD` der
Rolle „Mitglied“ nehmen), nicht für ein einzelnes Forum. Das wäre eine
Erweiterung der Sichtbarkeit um Rechte je Kanal und gehört nicht hierher.

### Schlagworte

Discord kennt Schlagworte je Forum (bis 20, je Thema bis 5), klassische
Foren kennen Präfixe wie „[Frage]“. Vorschlag: **nicht in der ersten
Lieferung**, sondern als 5c:

- Das Forum hat eine Liste von höchstens 20 Schlagworten (Name bis 32
  Zeichen), gepflegt mit `MANAGE_CHANNELS`.
- Ein Thema trägt höchstens 3. Setzen darf sie der Eröffner und, wer
  moderieren darf.
- Die Themenliste filtert nach einem Schlagwort (auf dem Server, weil die
  Liste in Seiten kommt).

Begründung für später: Ein Forum ist ohne Schlagworte voll benutzbar, mehrere
Foren in einer Kategorie leisten bei kleinen Gemeinschaften dasselbe, und
Schlagworte bringen eine eigene Verwaltung, einen Filter in der
Seitenabfrage und zwei Dialoge mit. Siehe Entscheidung 8.

## Grenzen und Missbrauch

| Grenze | Wert | Bemerkung |
| --- | --- | --- |
| Titel | 1 bis 100 Zeichen, eine Zeile | bereinigt wie ein Name (`clean_name_max`): keine Steuerzeichen, keine Zeichen, die die Schreibrichtung umkehren |
| Beitrag | 4.000 Zeichen, 10 Dateien | wie jede Nachricht |
| Themen je Forum | 10.000 | danach `limit`; gelöschte zählen nicht |
| Angeheftete Themen je Forum | 5 | sie kommen mit der ersten Seite |
| Seite der Themenliste | 50 Themen, höchstens 48 KiB | wie eine Verlaufsseite (`MAX_PAGE_BYTES`) |
| Neue Themen je Mitglied | 5 in 10 Minuten | in der Datenbank gezählt, siehe unten |
| Beiträge, Bearbeitungen, Suchen | 5 auf einmal, dann einer je Sekunde | der vorhandene Zähler je Verbindung (`TextBucket` in `ws.rs`) |
| `TopicList` | zählt gegen denselben Zähler | wie die Suche: Es liest viel |

**Neue Themen werden in der Datenbank begrenzt, nicht je Verbindung.** Der
vorhandene Zähler für Text hängt an der Verbindung; wer neu verbindet, hat
ihn wieder voll. Für Nachrichten ist das hinnehmbar. Ein Thema ist
auffälliger als eine Nachricht (ein Eintrag oben in der Liste, den jeder
sieht), deshalb zählt der Server die in den letzten 10 Minuten eröffneten
Themen des Mitglieds beim Anlegen nach. Wer moderieren darf
(`MANAGE_MESSAGES`), ist ausgenommen.

Eine Grenze für Beiträge je Thema gibt es nicht; die App hält ohnehin nur
einen Ausschnitt im Speicher (`TEXT_KEEP`, 400 Nachrichten).

### Was ein gelöschtes Thema hinterlässt

Der Text-Entwurf sagt für Nachrichten: Text weg, leerer Eintrag bleibt, damit
die Nummern stimmen und ein späterer Abgleich weiß, dass es die Nachricht
gab. Für ein Thema schlage ich vor:

- **Titel, alle Beitragstexte, alle Dateien, Vorschauen und GIF-Verweise
  werden gelöscht**, ebenso die gespeicherten Bearbeitungen und frühere
  Titel in `topic_events`. Es bleibt keine Kopie eines Textes (die Regel aus
  Teil 4).
- **Die Beiträge werden als Zeilen entfernt**, nicht als leere Einträge
  behalten. Ihre Nummern braucht niemand mehr, wenn das Thema weg ist.
- **Vom Thema bleibt ein leerer Eintrag**: Name `(origin, id)`, Forum,
  Zeitpunkt und wer gelöscht hat. Dazu das Löschereignis. Das genügt einem
  späteren Abgleich („dieses Thema ist gelöscht, mit allem darin“).
- Für Mitglieder ist das Thema weg: Es steht in keiner Liste, und jeder
  Befehl darauf antwortet `not-found`.

Wird ein **Forum-Kanal** gelöscht, gehen wie heute bei einem Textkanal alle
Inhalte mit ihm (die Tabellen hängen am Kanal). Der Lösch-Dialog in
`ChannelTree.tsx` sollte bei einem Forum sagen, dass alle Themen darin
gelöscht werden.

### Moderationsprotokoll

Heute schreibt `delete_message` einen Eintrag `message-delete`, wenn jemand
eine fremde Nachricht löscht (Ziel: Name des Verfassers, Einzelheit: Name
des Kanals). Fürs Forum kommen dazu, jeweils nur bei Handlungen an fremdem
Inhalt und beim Anheften:

`topic-delete`, `topic-rename`, `topic-close`, `topic-reopen`, `topic-move`,
`topic-pin`, `topic-unpin`.

Ziel ist der Name des Eröffners, Einzelheit der Name des Forums (beim
Verschieben beide, beim Löschen zusätzlich die Zahl der Beiträge). **Der
Titel steht nicht im Protokoll.** Sonst bliebe nach dem Löschen eines Themas
eine Kopie seines Titels liegen, entgegen der Regel, dass Löschen jede
Kopie des Textes entfernt. Der Preis: Das Protokoll sagt „hat ein Thema von
X im Forum Y geschlossen“, nicht welches. Siehe Entscheidung 7.

Wie in B1 gilt: Wer das Protokoll lesen darf, liest dort Namen von Foren,
die er nicht sieht.

## Ungelesen und Benachrichtigungen

### Was als ungelesen zählt

Wie im Textkanal liegt der Lesestand **auf dem Gerät** (`localStorage`),
nicht auf dem Server.

- **Je Thema:** Die App merkt sich, bis zu welcher Beitragsnummer gelesen
  wurde. Ein Thema ist ungelesen, wenn `posts` darüber liegt. Geöffnet und
  bis unten gelesen heißt gelesen, wie heute beim Kanal.
- **Am Forum-Kanal im Kanalbaum:** Die Marke zeigt „hier ist etwas neu, seit
  ich die Themenliste zuletzt gesehen habe“, also Aktivitätsnummer des
  Forums über dem gemerkten Wert. Die Themenliste öffnen löscht die Marke am
  Kanal; die Marken an den einzelnen Themen bleiben, bis man sie liest.
- **„Alle als gelesen markieren“** in der Themenliste setzt eine Grundlinie
  je Forum: Themen, deren letzte Aktivität darunter liegt, gelten als
  gelesen, auch ohne eigenen Eintrag. Ohne das zeigte ein neues Gerät in
  einem alten Forum jedes Thema als ungelesen, und es gäbe keinen Weg, das
  loszuwerden, außer jedes zu öffnen.

Zwei Einzelheiten für den Bau: Die Lesestände je Thema brauchen einen
eigenen Speicherschlüssel, weil `markRead` in `sgtext.ts` Einträge
aufräumt, deren Schlüssel kein vorhandener Kanal ist (Themen-IDs würden
dort gelöscht). Und der Speicher je Thema braucht eine Obergrenze (etwa die
2.000 zuletzt gelesenen Themen je Server); was herausfällt, deckt die
Grundlinie ab.

Bekannte Schwäche, wie beim Text: Der Lesestand wandert nicht zwischen
Geräten.

### Einem Thema folgen

Bei Discord folgt man einem Thema und wird benachrichtigt. Hier gibt es
bisher gar keine Benachrichtigungen für Text, nur Marken im Kanalbaum.
Vorschlag: **„Folgen“ nicht in Teil 5.**

Was man damit in dieser App erreichen könnte, wäre eine feinere Marke am
Forum-Kanal: nur bei neuen Themen und bei Beiträgen in Themen, denen ich
folge oder in denen ich geschrieben habe, statt bei jedem Beitrag. Das geht
nicht sauber vom Gerät aus: Nach einer Pause kennt die App nur die
Aktivitätsnummer des Forums, nicht, in welchem Thema etwas geschah. Richtig
gebaut braucht es einen Stand je Mitglied auf dem Server. Genau den führt
Stufe 2 der Erwähnungen ein (siehe unten); „Folgen“ gehört daneben und
bekommt dann einen eigenen kleinen Entwurf. Siehe Entscheidung 9.

### Wo das Forum die Erwähnungen (B3) berührt

Erwähnungen (@Mitglied, #Kanal) haben einen eigenen Entwurf
(`2026-12-25-singularity-symbole-erwaehnungen-design.md`), der auf deine
Entscheidungen wartet. Dieser Entwurf legt dort nichts fest. Die
Berührungspunkte, die B3 kennen muss:

- **Beiträge sind Nachrichten.** Was B3 für den Text einer Nachricht
  festlegt (Marke im Text, Hervorhebung), gilt für Beiträge ohne weiteres,
  weil dieselbe Darstellung benutzt wird.
- **Titel enthalten keine Erwähnungen.** Ein Titel ist reiner Text.
- **`#Kanal` auf ein Forum** führt zur Themenliste. Ob es eine Erwähnung
  eines einzelnen Themas geben soll, ist eine Frage für B3; nötig wäre dann
  ein Befehl, der ein einzelnes Thema nach seiner ID liefert.
- **Stufe 2 von B3** (Zähler „ungelesene Erwähnungen“ je Mitglied und Kanal
  auf dem Server) muss für ein Forum entscheiden, ob je Forum oder je Thema
  gezählt wird. Das Feld `topic` am Beitrag gibt ihr beides in die Hand.

### Bewusst weggelassen

Benachrichtigungen des Betriebssystems, Töne, E-Mail, eine Übersicht „alle
neuen Beiträge über alle Foren“, ein Lesestand, der zwischen Geräten
mitwandert, „Folgen“.

## Aufbau im Code

- `crates/singularity-protocol`: `Topic`, die neuen Befehle und Ereignisse,
  `topic` an `Message`, `MsgSend`, `MsgHistory`; reine Regeln
  (`clean_title`, Grenzen als Konstanten); `Snapshot::apply` für die
  Aktivitätsnummer.
- `server/singularity`: Migration (Tabellen `topics`, `topic_events`, Spalte
  `messages.topic_id`, die zwei Indizes, Rechte der eingebauten Rollen).
  `store.rs`: `text_channel` und `may_text` lassen ein Forum nur zusammen
  mit einem Thema zu; die Themenfunktionen mit Rechten, Rangregel und
  Protokolleintrag in derselben Transaktion (so sind die
  Moderationsfunktionen gebaut). `ws.rs`: die Befehle, verteilt über die
  Empfängerfunktion aus B1. Die beiden Listen in `ws.rs`, die jeden
  `ClientMsg` aufzählen, erzwingen beim Übersetzen, dass kein neuer Befehl
  vergessen wird.
- `apps/singularity-client`: Themenliste und Themen im `Manager`, nach dem
  Muster von `text_send` und `text_history`; `sg-smoke` bekommt Befehle
  für Themen, damit `e2e/text.sh` sie prüfen kann.
- `apps/companion/src-tauri`: `sg_topic_*`-Befehle mit Prüfung an der
  IPC-Grenze. Die neuen Befehle kommen in die Sperrliste von `sg_request`
  (dort sind die Textbefehle schon ausgeschlossen, damit sie nur über die
  eigenen Befehle laufen).
- `apps/companion/src`: reine Logik in `src/lib/sgforum.ts` (Themenliste als
  Reducer, Ungelesen, Grundlinie) mit Tests; `ForumView.tsx` (Liste,
  Formular „Neues Thema“); `TextView.tsx` nimmt ein Thema als Quelle;
  `ServerView.tsx` ersetzt die Zeile „Forum folgt …“.

### Prüfungen

- Regeln und Speicher als Unit-Tests: Nummern je Thema ohne Lücken,
  Aktivitätsnummer, wiederholte Zufallszahl bei `TopicOpen`, Antwort nur im
  selben Thema, geschlossen heißt kein Schreiben, jede Zeile der
  Rechtetabelle samt Rangregel, was ein gelöschtes Thema hinterlässt (kein
  Text in keiner Tabelle), Grenzen.
- Server über echte Verbindungen: Wer das Forum nicht sieht, bekommt kein
  Ereignis und auf jeden Befehl `not-found`; Verschieben zwischen einem
  sichtbaren und einem unsichtbaren Forum erzeugt „gelöscht“ und „neu“.
- `e2e/text.sh`: ein Abschnitt mit Forum (Thema eröffnen, antworten, Datei,
  Server-Neustart, Verlauf wiederfinden).
- Oberfläche: Die reine Logik hat Tests; die Ansicht selbst hat wie alles in
  der App keine. Sie muss am Bildschirm geprüft werden.

## Lieferungen

Die Protokollnummer steht auf dem Branch bei 11, die 12 gehört der
Sichtbarkeit (Schema 11). Die Nummern unten gelten, wenn das Forum direkt
danach gebaut wird; kommt etwas dazwischen (Erwähnungen Stufe 2, Bots),
rücken sie auf. Jede Lieferung ist ein Protokollschritt und für sich
benutzbar.

| Lieferung | Inhalt | Ändert | Größe |
| --- | --- | --- | --- |
| **5a Themen** | Thema eröffnen, Themenliste, lesen, schreiben, Beiträge mit Dateien, GIF, Vorschau und Antwort, eigene Beiträge bearbeiten und löschen, eigenen Titel ändern, Thema löschen (eigenes, solange allein; fremdes mit Recht und Rang), fremde Beiträge löschen, Ungelesen-Marken mit „Alle als gelesen“, Sichtbarkeit, Grenzen | Protokoll 13, Schema 12, Server, Client-Kern, App-Schicht, Oberfläche, `sg-smoke`, `e2e/text.sh` | groß; etwa zwei Drittel von 4a, weil Speicher und Darstellung der Beiträge schon da sind. Der größte neue Teil ist die Oberfläche |
| **5b Moderation und Suche** | Schließen, Öffnen, Anheften, Verschieben, die übrigen Protokolleinträge; Suche über Beiträge und Titel mit Sprung ins Thema | Protokoll 14, Schema 13 (Spalten für geschlossen und angeheftet, falls nicht schon in 5a angelegt), Server, Client-Kern, App-Schicht, Oberfläche | mittel |
| **5c Schlagworte** | Schlagworte je Forum, am Thema, Filter; zweite Sortierung | Protokoll 15, Schema 14, alle Schichten | mittel bis klein |

Zu 5a: Die Spalten für „geschlossen“ und „angeheftet“ lege ich schon in 5a
an (ohne Befehl dazu), damit 5b keine Tabelle umbauen muss. Das Löschen
gehört in 5a, weil ein Forum, in dem sich Spam nicht entfernen lässt, nicht
auf einen Server mit Fremden gehört.

Vor 5a muss die Sichtbarkeit (Protokoll 12) übernommen sein: Das Forum
benutzt deren zwei Funktionen, und zwei Protokolländerungen laufen nicht
nebeneinander.

## Bekannte Grenzen

- Der Betreiber liest alles, auch in einem Forum, das nur wenige sehen.
- Wer Kanäle verwalten darf, sieht jedes Forum (B1).
- Rechte gelten serverweit, nicht je Forum (siehe „Wer was darf“).
- Jeder, der ein Forum sieht, bekommt jeden Beitrag darin zugestellt, auch
  wenn er das Thema nie öffnet.
- Die Suche reicht nur über die neuesten 20.000 Nachrichten des Servers.
- Der Lesestand liegt auf dem Gerät.
- Ein gelöschtes Thema ist vom Server weg, aber nicht von den Geräten, die
  es geladen hatten, bis deren App den Stand verwirft.
- Mit einem Thema verschwinden auch Beiträge Ranghöherer (siehe Rangregel).

## Entscheidungen für dich

Jede dieser Fragen ändert, was gebaut wird. Alles andere in diesem Dokument
baue ich nach dem Vorschlag, solange du nichts anderes sagst.

1. **Bauweise: Thema als eigener Datensatz, Beiträge als Nachrichten mit
   Themen-ID (B), oder Thema als Nachricht mit Titel (A)?**
   Empfehlung: B. Nur so bleiben „ersten Beitrag löschen“ und „Thema
   löschen“ zwei verschiedene Dinge, und die Antwort-Zitate behalten ihre
   Bedeutung.

2. **Zählen die Beitragsnummern je Thema (ab 1) mit einer zweiten Nummer
   für die Aktivität des Forums, oder gibt es nur eine Nummer je Forum?**
   Empfehlung: je Thema plus Aktivitätsnummer. Die Verlaufsansicht arbeitet
   dann unverändert weiter, und Verschieben nummeriert nichts um.

3. **Braucht Eröffnen `OPEN_THREAD` und `WRITE`, oder genügt
   `OPEN_THREAD`? Und bekommen „Mitglied“ und „Moderator“ `OPEN_THREAD` ab
   Werk?**
   Empfehlung: beide Rechte nötig, und ab Werk vergeben. Wer einer Rolle das
   Schreiben nimmt, erwartet nicht, dass sie weiter Themen eröffnet; und
   ohne die Vergabe könnte auf einem frischen Server nur die Leitung Themen
   eröffnen.

4. **Themen moderieren mit `MANAGE_MESSAGES`, oder ein neues Recht
   `MANAGE_THREADS`?**
   Empfehlung: kein neues Recht. Wer fremde Nachrichten löschen darf, soll
   auch Themen schließen und verschieben dürfen; ein zweites Recht stellte
   fast jeder gleich ein.

5. **Gilt die Rangregel künftig auch beim Löschen einzelner fremder
   Nachrichten, in Foren, Textkanälen und Funkkanal-Chats?** Heute kann ein
   Moderator eine Nachricht des Besitzers löschen.
   Empfehlung: ja, überall, zusammen mit 5a. Sonst gälte für Themen eine
   Regel und für die Beiträge darin keine; für Textkanäle ist es eine
   Verhaltensänderung, die im Changelog stehen muss.

6. **Was hinterlässt ein gelöschtes Thema: nur einen leeren Eintrag des
   Themas (Beiträge ganz entfernt), oder zusätzlich einen leeren Eintrag je
   Beitrag wie bei einzelnen Nachrichten?**
   Empfehlung: nur der Eintrag des Themas. Die Nummern der Beiträge braucht
   niemand mehr, und ein späterer Abgleich zwischen Servern kommt mit „Thema
   gelöscht“ aus.

7. **Soll das Moderationsprotokoll den Titel eines Themas nennen?**
   Empfehlung: nein, nur Eröffner und Forum. Sonst überlebt der Titel das
   Löschen des Themas im Protokoll, entgegen der Regel, dass Löschen jede
   Kopie des Textes entfernt. Wenn dir die Nachvollziehbarkeit wichtiger
   ist, ist „Titel im Protokoll, wird beim Löschen des Themas dort
   geschwärzt“ der Mittelweg (etwas mehr Aufwand).

8. **Schlagworte in der ersten Lieferung oder als 5c?**
   Empfehlung: 5c. Das Forum ist ohne sie benutzbar, und sie bringen eine
   eigene Verwaltung und einen Filter mit, die 5a spürbar größer machten.

9. **„Einem Thema folgen“ in Teil 5?**
   Empfehlung: nein. Ohne Benachrichtigungen bringt es nur eine feinere
   Marke am Kanal, und die braucht einen Stand je Mitglied auf dem Server;
   das gehört zu Stufe 2 der Erwähnungen (B3) und wird mit ihr entworfen.

10. **Darf der Eröffner sein eigenes Thema schließen und, solange kein
    anderer darin geschrieben hat, löschen?**
    Empfehlung: ja zu beidem. Das spart Moderatoren Arbeit bei erledigten
    Fragen und Fehlstarts; sobald andere geantwortet haben, entscheidet die
    Moderation über das Löschen, damit niemand fremde Beiträge mit entfernt.

11. **Reihenfolge: 5a, 5b, 5c nach der Sichtbarkeit, je ein
    Protokollschritt?**
    Empfehlung: ja. 5a ist das kleinste benutzbare Forum; Schließen,
    Anheften, Verschieben und Suche fehlen dann zunächst, Löschen ist dabei.

## Dem Erbauer überlassen

- Ob die Aktivitätsnummer als Spalte am Kanal oder als Höchstwert über die
  Themen geführt wird.
- Die genaue Form der zwei eindeutigen Indizes über `messages` (zwei
  Teil-Indizes oder einer über einen Ausdruck).
- Ob die Liste der angehefteten Themen in der ersten Seite steckt oder ein
  eigenes Feld der Antwort ist.
- Wie viele Themen und Lesestände die App im Speicher hält.
- Ob Liste und Thema einander ersetzen (Vorschlag oben) oder bei breitem
  Fenster nebeneinander stehen.
