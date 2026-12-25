# SubraumSingularity: Bots

Stand: 2026-12-25 · Status: **Modell entschieden (2026-12-25), Entwurf auf
dieses Modell umgearbeitet, nichts gebaut.** Sieben Punkte, die die
Entscheidungen offen lassen, stehen am Ende unter „Offene Punkte“. Ein Plan
entsteht, wenn sie beantwortet sind (Eintrag B6 der Anforderungsliste).

Dach-Entwurf: `2026-12-21-singularity-overview-design.md`. Was dort, in
`2026-12-23-singularity-4-text-design.md` und in
`2026-12-25-singularity-sichtbarkeit-design.md` entschieden ist, gilt hier
und wird nicht neu aufgemacht.

Die erste Fassung dieses Entwurfs empfahl „Bot als Mitglied mit
Schlüsselpaar über das vorhandene WebSocket-Protokoll“. Das ist verworfen
(Entscheidung 1). Diese Fassung beschreibt nur noch das entschiedene
Modell; die frühere steht in der Git-Geschichte dieser Datei.

Gelesen für diese Fassung (Stand `main`, Protokoll 12, Schema 11):
`crates/singularity-protocol/src/lib.rs`, in `server/singularity/src/`
`ws.rs` (Router, `client_ip`, `Gate`, Handshake, die Grenzen je Verbindung,
der Textweg, `view` und `resync`), `hub.rs` (`attach`, `broadcast`,
`for_everyone`), `view.rs` ganz, `files.rs` (Tickets, die zwei HTTP-Wege),
`throttle.rs`, `codes.rs`, in `store.rs` die Abschnitte „members“,
„moderation“, „visibility“ und den Anfang von „messages“ (`may_text`,
`text_readers`, `members_with`), die Migrationen 0001, 0004, 0009, 0010.
Nicht gelesen: `voice.rs`, `voice_udp.rs`, `preview.rs` über die Regeln in
`CLAUDE.md` hinaus. Wo eine Aussage darauf beruht, steht es dabei.

## Entschieden (Torsten, 2026-12-25, per Dialog)

Diese Punkte gelten und gehen dem Rest dieses Entwurfs vor.

| # | Frage | Entschieden am 2026-12-25 |
| --- | --- | --- |
| 1 | Bot als Mitglied (A) oder eigene HTTP-Schnittstelle mit Token (B)? | **B: eigene HTTP-Schnittstelle mit Token.** Gegen die Empfehlung der ersten Fassung. |
| 2 | Wie kommen Ereignisse zum Bot? | **Der Bot hält selbst eine dauerhafte Verbindung** zum Server und bekommt Ereignisse darüber. Der Server ruft keine fremden Adressen auf, keine Webhooks. |
| 3 | Bots im Funk? | **Gar nicht.** Bots kommen in keinen Funkkanal; mithörende Bots sind ausgeschlossen. |
| 4 | Wer fügt Bots hinzu? | **Besitzer und Admin**, über ein neues Recht „Bots verwalten“. |
| 5 | Was sieht ein neuer Bot? | **Nichts, bis ihm Kanäle oder Kategorien freigegeben werden.** |
| 6 | Verlauf und Suche? | **Beides**, in den freigegebenen Kanälen. Abweichend von der Empfehlung „Suche nein“. |
| 7 | Befehle? | **Zuerst Präfix-Nachrichten, danach angemeldete `/`-Befehle** als eigene Lieferung. |
| 8 | Grenzen? | **Wie Mitglieder**, höchstens **25 Bots** je Server. |
| 9 | Eigenes Node-Paket oder Brücke `sg-bot`? | **Entfällt** mit Entscheidung 1: Eine HTTP-Schnittstelle ist aus jeder Sprache nutzbar. |

Die Frage nach der Reihenfolge der Lieferungen ist mit der Sichtbarkeit
(B1, fertig) erledigt: Die Freigabe je Kanal ist Teil der ersten Lieferung
und keine spätere Stufe mehr.

## Absicht

Ein Singularity-Server kennt heute nur Mitglieder, hinter denen ein Mensch
mit der App sitzt. Communities wollen Programme, die mitlesen und
antworten: Würfel, Einsatzplanung, Begrüßung, eine Brücke zu einem anderen
Dienst, eine Meldung aus der CI. Dieser Entwurf legt fest, was ein Bot in
Singularity ist, wie er auf einen Server kommt, was er darf und was jedes
Mitglied darüber zu sehen bekommt.

## Was heute schon geht, und warum das ein Problem bleibt

Ein Programm lässt sich heute schon als gewöhnliches Mitglied anmelden:
`sg-smoke` (`apps/singularity-client/src/bin/sg-smoke.rs`) tritt mit einer
normalen Einladung bei, schreibt, liest den Verlauf, sucht, lädt Dateien
und sitzt mit dem echten Sprachkern in einem Funkkanal. Es sieht aus wie
ein Mensch.

Daran ändert dieser Entwurf nichts, und er kann es nicht. Er schafft einen
zweiten, benannten Weg: Ein Programm, das über die Bot-Schnittstelle
kommt, ist als Bot markiert, sieht nur, was ihm freigegeben wurde, und
kommt nicht in den Funk. Die Marke `BOT` beweist, dass ein Absender ein
Bot ist; ihr Fehlen beweist nicht, dass ein Mensch dahinter sitzt.

## Ziele

1. Ein Bot ist für jedes Mitglied **überall als Bot erkennbar**. Die Marke
   setzt der Server.
2. Ein Bot kommt nur auf den Server, wenn ein Mitglied mit dem Recht dazu
   ihn anlegt, und er ist mit einem Handgriff wieder weg.
3. Ein Bot liest und schreibt Text in den Kanälen, die ihm freigegeben
   sind, und nirgends sonst. Dieselben zwei Funktionen, die für Mitglieder
   über die Sicht entscheiden, entscheiden für Bots.
4. Jedes Mitglied sieht, welche Bots auf dem Server sind, wer sie angelegt
   hat und welche Bots in dem Kanal mitlesen, den es gerade vor sich hat.
5. Der kleinste nützliche Bot ist ein `curl`-Aufruf. Ein Bot, der
   antwortet, sind unter 30 Zeilen in jeder Sprache mit einem
   HTTP-Client.

## Nicht-Ziele

- Kein Bot-Verzeichnis, kein „Bot zu meinem Server hinzufügen“-Link eines
  fremden Anbieters, keine Anmeldung von Bots bei subraum. Jeder Server
  kennt nur seine eigenen Bots.
- Keine Webhooks, in keiner Richtung: Der Server ruft keinen Bot an
  (Entscheidung 2), und es gibt keine Adresse mit eingebautem Geheimnis,
  an die jeder schreiben kann.
- Kein Funk für Bots (Entscheidung 3): kein Betreten, kein Senden, kein
  Hören, kein Flüstern, kein Commander.
- Keine Knöpfe, Auswahllisten, Formulare oder eingebetteten Karten. Ein
  Bot schreibt Markdown wie jeder andere.
- Keine Bot-Bibliothek und kein Brückenprogramm von uns in der ersten
  Lieferung. Die Schnittstelle ist die Bibliothek; Beispiele liegen der
  Doku bei.
- Keine GIF-Verweise von Bots in der ersten Lieferung (die Suche bei KLIPY
  ist Sache der App).
- Keine Bots im Mesh-Modus.

## Anti-Ziele

- Ein Bot, der in der App nicht von einem Menschen zu unterscheiden ist.
- Ein Bot, der einen Kanal sieht, den ihm niemand freigegeben hat, oder
  der aus einer Antwort erfährt, dass es einen solchen Kanal gibt.
- Ein Token in einer Adresse, in einem Log des Servers oder im Klartext in
  der Datenbank.
- Ein Bot, der Besitzer wird, andere Bots anlegt, sich selbst einen Kanal
  freigibt oder die Verschlüsselung eines Funkkanals schaltet.
- Ein zweiter Satz von Prüfungen für die zweite Schnittstelle. Die
  HTTP-Wege rufen dieselben Speicherfunktionen wie `ws.rs`; geprüft wird
  dort.

## Das Modell in Kürze

- **Ein Bot ist kein Mitglied.** Er hat kein Schlüsselpaar, keine
  Einladung, keinen Fingerabdruck, keine Funksitzung. Er steht in einer
  eigenen Tabelle und in einer eigenen Liste des Schnappschusses
  (`Snapshot.bots`), nicht in `Snapshot.members`. Folge: Alles, was heute
  über die Mitgliederliste läuft (Empfänger von E2E-Schlüsseln,
  Flüsterlisten, die Aufnahme neuer Mitglieder nach B9), trifft nie auf
  einen Bot, ohne dass dort eine Ausnahme stehen muss.
- **Ein Bot ist ein Absender.** Eine Nachricht trägt als Absender eine
  Kennung (`Message.author`); die Tabelle `messages` verweist schon heute
  nicht auf die Mitgliedertabelle (Migration 0004, „a member that left
  keeps its messages“). Die Kennung eines Bots stammt aus demselben
  Vorrat wie die der Mitglieder (`store.rs::new_id`), damit sie nie
  zusammenfallen.
- **Mitglieder verwalten Bots über die vorhandene Verbindung** (WebSocket,
  neue Befehle, also eine Protokolländerung). **Bots sprechen HTTP**, und
  nur HTTP: Aktionen sind einzelne Anfragen, Ereignisse kommen über eine
  Verbindung, die der Bot offen hält.
- **Der Bot weist sich mit einem Token aus**, das der Server einmal zeigt
  und nur als Hash aufbewahrt.

## Die HTTP-Schnittstelle

### Adresse und Fassung

Alle Wege liegen unter `/bot/v1/` auf demselben Port wie `/ws` und die
Dateiwege, im selben Router (`ws.rs::router`). Die Fassung steht im Pfad
und ist **unabhängig von `SINGULARITY_PROTOCOL_VERSION`**: Eine neue
Protokollversion der Apps sperrt keinen Bot aus. Dafür gilt innerhalb von
`v1`: Felder kommen hinzu, keines ändert seine Bedeutung; ein Bot muss
unbekannte Felder und unbekannte Ereignisarten übergehen. Was daraus für
spätere Brüche folgt, ist offener Punkt 7.

Inhalte sind JSON (`Content-Type: application/json`), Zeiten sind
Unix-Millisekunden wie in `Message.at`, Kennungen sind die des Protokolls.

### Anmeldung

Jede Anfrage trägt `Authorization: Bearer <token>`. Das Token steht nie in
der Adresse, auch nicht für den Ereignisstrom. Ohne gültiges Token ist die
Antwort `401`, gleich ob das Token fehlt, falsch ist oder der Bot entfernt
wurde.

Der Bot prüft das Zertifikat des Servers wie die App: Bei einem selbst
signierten Server bekommt der Betreiber des Bots den Fingerabdruck (oder
das Zertifikat) zusammen mit dem Token und trägt ihn in seinen HTTP-Client
ein. Ein Bot, der die Prüfung abschaltet, gibt sein Token jedem, der sich
dazwischensetzt.

### Endpunkte der ersten Lieferung

| Methode und Weg | Zweck | Stützt sich auf |
| --- | --- | --- |
| `GET /bot/v1/me` | Wer bin ich: Kennung, Name, Server-Kennung und -Name, die Grenzen in Zahlen | |
| `GET /bot/v1/events` | Der Ereignisstrom (siehe unten). Bleibt offen | `Hub`, `resync`, `text_readers` |
| `GET /bot/v1/channels` | Die Kategorien und Kanäle, die der Bot sieht, mit dem letzten Stand je Textkanal (`last_seq`) | `Visibility::visible`, `store::text_heads` |
| `GET /bot/v1/channels/{id}/messages?before=<seq>&limit=<n>` | Verlauf, aufsteigend, höchstens 50 je Seite, mit `more` | `store::history` |
| `POST /bot/v1/channels/{id}/messages` | Schreiben: `{"nonce","text","reply_to"}`. Dieselbe `nonce` noch einmal liefert die gespeicherte Nachricht statt einer zweiten | `store::post_message_with` |
| `PATCH /bot/v1/channels/{id}/messages/{mid}` | Eigene Nachricht ändern: `{"text"}` | `store::edit_message` |
| `DELETE /bot/v1/channels/{id}/messages/{mid}` | Eigene Nachricht löschen | `store::delete_message` |
| `GET /bot/v1/search?q=<text>&channel=<id>` | Suche in einem freigegebenen Kanal oder, ohne `channel`, in allen freigegebenen. Höchstens 50 Treffer, mit `more` | `store::search` |

Eine Nachricht hat in jeder Antwort und in jedem Ereignis dieselbe Form
wie `Message` im Protokoll, dazu zwei Felder, die ein Bot sonst nicht
hätte: `author_name` (der Name im Augenblick) und `author_bot`. Was ein
Bot darüber hinaus über Mitglieder erfährt, ist offener Punkt 1.

Dateien und die Wege dafür sind offener Punkt 4, die Befehlsanmeldung
kommt mit der zweiten Lieferung (Abschnitt „Befehle“).

### Der Ereignisstrom: Server-Sent Events

„Der Bot hält die Verbindung“ heißt hier: Der Bot stellt eine
HTTP-Anfrage `GET /bot/v1/events`, der Server antwortet mit
`Content-Type: text/event-stream` und schließt die Antwort nicht. Jedes
Ereignis ist ein Textblock aus `event:` (die Art) und `data:` (eine Zeile
JSON). Das ist das Verfahren, das Browser „Server-Sent Events“ nennen.

Warum dieses Verfahren und kein zweiter WebSocket:

- **Es ist HTTP und nichts sonst.** Entschieden ist eine
  HTTP-Schnittstelle. Der Strom braucht dasselbe Token im selben Kopf wie
  jede andere Anfrage, läuft durch denselben Router und dieselbe Bremse
  und ist mit `curl -N` lesbar.
- **Er geht nur in eine Richtung.** Ereignisse kommen über den Strom,
  Aktionen gehen über Anfragen. Ein WebSocket hätte einen Rückkanal, und
  mit ihm entstünde ein zweiter Befehlsweg neben den Anfragen, mit eigenem
  Rahmenformat und eigenen Grenzen.
- **Kein Abfragen im Takt.** Wiederholtes Abholen (auch als lang
  gehaltene Anfrage) kostet je Bot laufend Anfragen und macht die Grenzen
  schwerer zu rechnen.
- Es gibt dafür in jeder Sprache fertige Leser, und das Format ist so
  einfach, dass zehn Zeilen genügen.

Der Preis: Ein Reverse-Proxy darf die Antwort nicht puffern. Der Server
setzt `Cache-Control: no-store` und `X-Accel-Buffering: no` und schickt
alle 25 Sekunden eine Kommentarzeile, damit eine stille Verbindung nicht
als tot gilt; die Anleitung für Betreiber (`deploy/singularity/README.md`)
bekommt den Hinweis für Caddy und nginx.

**Ereignisse der ersten Lieferung:**

| `event:` | `data:` | Wann |
| --- | --- | --- |
| `ready` | Kennung des Bots, die sichtbaren Kategorien und Kanäle, `last_seq` je Kanal | einmal, als erstes Ereignis jeder Verbindung |
| `message` | die Nachricht | eine neue Nachricht in einem freigegebenen Kanal, auch die eigene |
| `message_changed` | die Nachricht (`text: null` = gelöscht) | geändert oder gelöscht |
| `channel`, `category` | Kanal oder Kategorie | freigegeben, umbenannt oder verschoben |
| `channel_gone`, `category_gone` | die Kennung | Freigabe entzogen oder gelöscht. Beides sieht für den Bot gleich aus |
| `closing` | `{"reason": "superseded" \| "revoked" \| "shutdown" \| "overflow"}` | letzte Zeile, bevor der Server die Verbindung schließt |

**Nachholen nach einer Unterbrechung:** Der Server hebt keine Ereignisse
für einen Bot auf, der nicht verbunden ist. Wer neu verbindet, bekommt
`ready` mit dem letzten Stand je Kanal und holt, was er verpasst hat, über
den Verlauf. Das ist dasselbe, was die App nach einer Unterbrechung tut
(Schnappschuss, dann `MsgHistory`). `Last-Event-ID` wird in der ersten
Lieferung nicht ausgewertet.

**Eine Verbindung je Bot.** Eine zweite `GET /bot/v1/events` desselben
Bots verdrängt die erste, wie eine zweite Anmeldung eines Mitglieds
(`hub.rs::attach`); die erste bekommt `closing` mit `superseded`. Ein Bot
ist „online“, solange sein Strom steht; das zeigt die App an.

**Reihenfolge:** Ereignisse eines Kanals kommen in der Reihenfolge ihrer
`seq`, weil sie wie für Mitglieder unter `st.mutate` entstehen.

### Fehlerantworten

Jede Fehlerantwort ist JSON: `{"code": "<code>", "text": "<englischer
Satz>"}`. Die Codes sind die des Protokolls (`ERR_*` in
`crates/singularity-protocol`), damit eine Regel auf beiden Wegen
denselben Namen hat.

| HTTP | `code` | Bedeutung |
| --- | --- | --- |
| 400 | `invalid` | Form stimmt nicht: kein JSON, Text leer oder über 4000 Zeichen, `nonce` nicht 32 Hex-Zeichen, Kanal ist ein Forum |
| 401 | `unauthorized` (neu) | kein oder kein gültiges Token |
| 403 | `forbidden` | der Bot sieht den Kanal, darf dort aber nicht, was er will (zum Beispiel die Nachricht eines anderen ändern) |
| 404 | `not-found` | Kanal, Nachricht oder Weg gibt es nicht, **oder der Bot sieht den Kanal nicht**. Beides ist für den Bot nicht zu unterscheiden, auf jedem Weg, auch bei der Suche mit `channel` |
| 409 | `invalid` | nur bei der Befehlsanmeldung (zweite Lieferung): ein Befehlsname ist schon vergeben |
| 413 | `invalid` | Anfragekörper über 64 KiB |
| 429 | `limit` oder `too-many-attempts` | Grenze überschritten, mit `Retry-After` in Sekunden |
| 503 | `invalid` | Server fährt herunter oder die Datenbank antwortet nicht |

Ein unbekannter Weg unter `/bot/v1/` ist `404` mit demselben Körper wie
ein unsichtbarer Kanal. Eine Antwort verrät nie, ob eine Kennung einem
Kanal gehört, den der Bot nicht sieht.

### Grenzen

„Wie Mitglieder“ (Entscheidung 8) heißt: dieselben Zahlen und dieselben
Eimer wie in `ws.rs`, nur je Bot gezählt statt je Verbindung, weil ein Bot
viele kurze HTTP-Verbindungen hat.

| Was | Grenze | Vorbild |
| --- | --- | --- |
| Anfragen je Bot | 20 je Sekunde, Vorrat 100 | `COMMANDS_PER_SEC`, `CommandBucket` (der größere Vorrat der Mitglieder ist für den Funk bemessen, den ein Bot nicht hat) |
| Schreiben, Ändern, Suchen | Vorrat 5, dann eine je Sekunde | `TEXT_BURST`, `TEXT_EVERY`, `TextBucket` |
| Text einer Nachricht | 4000 Zeichen | `MAX_TEXT_CHARS` |
| Verlauf je Seite | 50 Nachrichten, 48 KiB | `MAX_PAGE_MESSAGES`, `MAX_PAGE_BYTES` |
| Suchanfrage | 100 Zeichen, 50 Treffer | `MAX_QUERY_CHARS`, `MAX_SEARCH_RESULTS` |
| Anfragekörper | 64 KiB, in 10 Sekunden vollständig | `MAX_FRAME_BYTES`, `SEND_TIMEOUT` |
| Ereignisstrom | einer je Bot; wer nicht liest, wird getrennt, wenn 8192 Ereignisse warten | `Hub::attach`, `CONN_QUEUE_MAX` |
| Bots je Server | 25 | Entscheidung 8 |
| Fehlversuche je Adresse | 10 in 10 Minuten, dann `429` für diese Adresse | `throttle.rs` (`IP_MAX_FAILURES`, `IP_WINDOW`) |
| Anfragen ohne gültiges Token | höchstens 8 zugleich je Adresse | `Gate`, `MAX_UNAUTH_CONNS_PER_IP` |

Zu den zwei letzten Zeilen:

- Die Adresse ist die, die `ws.rs::client_ip` liefert: Hinter einem
  Reverse-Proxy zählt `X-Forwarded-For` nur, wenn der Proxy Loopback ist
  oder in `TRUSTED_PROXIES` steht. Ohne diese Einstellung teilen sich alle
  Bots die Adresse des Proxys, wie heute alle Mitglieder.
- Die Bremse für die Bot-Schnittstelle ist **ein eigenes `Throttle`** mit
  denselben Zahlen, nicht das der Einladungen und des Serverpassworts.
  Sonst sperrt ein falsch eingestellter Bot für zehn Minuten jede
  Registrierung von seiner Adresse.
- Ein Fehlversuch ist eine Anfrage mit einem Token, das nicht gilt. Eine
  gesperrte Adresse bekommt `429`, bevor ihr Token angesehen wird. Raten
  lohnt bei einem Token mit 256 Bit ohnehin nicht; die Bremse hält die
  Last klein.
- Bann nach Adresse (`bans.addr`) gilt für die Bot-Schnittstelle nicht: Er
  hängt an `Register` und `Login`. Einen Bot hält man auf, indem man ihn
  entfernt.

## Das Token

### Ausstellen

1. Ein Mitglied mit dem Recht „Bots verwalten“ wählt in der App „Bot
   anlegen“ und gibt dem Bot einen Namen.
2. Der Server legt den Bot an und erzeugt das Token: 32 Bytes aus dem
   Zufallsgenerator des Betriebssystems (wie `codes.rs` für Einladungen),
   in der Form `sgb1.<Bot-Kennung>.<43 Zeichen base64url>`. Die Kennung im
   Token lässt den Server die Zeile direkt finden und den Hash in
   konstanter Zeit vergleichen (`codes::password_matches`); die feste
   Vorsilbe lässt Geheimnis-Scanner ein Token in einem Repository
   erkennen.
3. Die Antwort auf den Befehl trägt das Token **einmal**. Die App zeigt es
   mit Serveradresse und Zertifikats-Fingerabdruck in einem Dialog zum
   Kopieren und hält es danach nirgends fest. Wer den Dialog schließt,
   ohne zu kopieren, erneuert das Token.

Das Token geht nur an das eine Mitglied, das den Bot angelegt oder das
Token erneuert hat (eine Antwort mit `req`, kein Ereignis), und es steht
in keiner Logzeile, weder im Server noch in der App.

### Speichern

Der Server speichert `SHA-256(Token)` und sonst nichts vom Token. Ein
schneller Hash genügt hier, anders als beim Serverpasswort: Das Token hat
256 Bit Zufall und lässt sich nicht erraten, auch nicht aus dem Hash. Wer
die Datenbank liest, kann sich damit nicht als Bot ausgeben. (Wer die
Datenbank schreiben kann, also der Betreiber, kann es ohnehin.)

Gespeichert wird außerdem, wann das Token zuletzt benutzt wurde, auf die
Minute, damit die Seite „Bots“ einen vergessenen Bot zeigt. **Die Adresse,
von der es benutzt wurde, wird nicht gespeichert**: Der Server hält heute
für niemanden eine Adresse fest, der nicht gerade gebannt wird, und das
bleibt so.

### Erneuern und Widerrufen

- **„Token erneuern“:** Der Server ersetzt den Hash. Das alte Token gilt
  ab diesem Augenblick nicht mehr, ein offener Ereignisstrom endet mit
  `closing` und `revoked`, und das neue Token wird einmal gezeigt. Das ist
  der Handgriff nach einem Leck.
- **„Bot entfernen“:** Hash gelöscht, Strom geschlossen, alle Freigaben
  gelöscht, der Bot aus der Liste. Seine Nachrichten bleiben wie die eines
  ausgetretenen Mitglieds; die App zeigt als Absender „früherer Bot“.
- Ein Token läuft in dieser Fassung nicht von selbst ab. Ob es das soll,
  ist offener Punkt 5.
- Ein Bot kann sein eigenes Token nicht erneuern und sich nicht selbst
  entfernen. Beides braucht ein Mitglied.

## Sichtbarkeit: Freigabe je Kategorie und Kanal

Die Sichtbarkeit (B1) kennt nur Erlaubnisse: „für alle“ oder „nur für
diese Rollen und Mitglieder“, am Kanal oder geerbt von der Kategorie.
„Für alle“ heißt dort: für jedes Mitglied. Für einen Bot heißt es nichts
(Entscheidung 5). Ein Bot braucht deshalb eine eigene Erlaubnis, und die
kann nicht die Liste `Only { roles, users }` sein: Wer einen öffentlichen
Kanal für einen Bot öffnen will, dürfte ihn dafür nicht für die Mitglieder
schließen müssen.

**Die Regel:** Jede Kategorie und jeder Kanal hat neben seinem Zugang eine
**Bot-Liste**. Ein Bot sieht einen Kanal genau dann, wenn er in der
Bot-Liste steht, die für diesen Kanal gilt. Welche gilt, bestimmt dieselbe
Regel wie beim Zugang (`access_in_force`): die des Kanals, wenn der Kanal
einen eigenen Zugang hat, sonst die der Kategorie. Eine Kategorie sieht
ein Bot, wenn er in ihrer Liste steht oder einen Kanal darin sieht.

Folgen, alle gewollt:

- Ein neuer Bot steht in keiner Liste und sieht nichts.
- Eine Freigabe an der Kategorie öffnet die Kanäle, die ihren Zugang von
  der Kategorie erben. Ein privater Kanal in einer freigegebenen Kategorie
  bleibt dem Bot verschlossen, bis er dort eigens freigegeben wird.
- Es gibt für Bots keinen Generalschlüssel. Die Ausnahme „wer Kanäle
  verwaltet, sieht alles“ gilt für Bots nicht; ein Bot kann das Recht dazu
  nie halten.
- Die Rollen- und Mitgliederlisten eines Kanals lassen keinen Bot ein. Es
  gibt genau einen Weg zu einem Kanal: die Bot-Liste.

**Dieselben zwei Funktionen entscheiden.** Die Bots stehen mit in
`view.rs::Visibility` (ein Eintrag je Bot neben den Mitgliedern, mit dem
Merkmal „Bot“); die reine Regel `singularity_protocol::sees` bekommt den
Zweig für Bots. Damit gilt ohne weiteren Code:

- `Visibility::sees_channel` beantwortet jede Anfrage eines Bots, und
  `store::seen_channel` macht aus einem nicht gesehenen Kanal `not-found`.
- `Visibility::viewers_of_channel` enthält die Bots, die den Kanal sehen.
  Textereignisse gehen an `store::text_readers`, also an genau diese Bots.
- Wird eine Freigabe erteilt oder entzogen, ist das eine Änderung der
  Sicht: `ws::view` und `resync` schicken dem verbundenen Bot den
  Unterschied (`view::shift`), wie jedem Mitglied. Kein Befehl schickt
  einem Bot selbst einen Kanal.
- Der Test `the_tree_and_voice_states_leave_through_one_door` bleibt
  gültig; die HTTP-Wege bauen kein Baum-Ereignis.

**Was ein Mitglied davon sieht:** `Channel` und `Category` bekommen die
Liste der Bots, die dort mitlesen (aus der `Visibility` berechnet, wie
heute `restricted`). Sie geht an alle, die den Kanal sehen. Daraus baut
die App die Hinweiszeile; sie rechnet nichts selbst.

Wer eine Freigabe erteilen darf, ist offener Punkt 3.

## Rechte und Rang

- **Neues Recht `MANAGE_BOTS`** („Bots verwalten“): Bots anlegen,
  umbenennen, Token erneuern, entfernen. Die Migration gibt es den
  eingebauten Rollen Besitzer und Admin (Entscheidung 4), Moderator und
  Mitglied nicht. Weitergeben kann es nur, wer es selbst hält und im Rang
  über der Rolle steht (`may_shape_role`, unverändert).
- **Ein Bot steht auf Rang 0.** Wer einen Bot verwaltet, braucht
  `MANAGE_BOTS` und einen Rang über 0. Das ist die Rangregel, wie
  `store.rs::above` sie für Mitglieder prüft, angewandt auf ein Ziel ohne
  Rollen. Geprüft wird in der Speicherfunktion, in der Transaktion, die
  die Änderung macht, wie bei jeder Moderationsregel.
- **Die Nachricht eines Bots** löscht, wer `MANAGE_MESSAGES` hält und im
  Rang über dem Absender steht (`delete_message`); der Bot steht dabei auf
  Rang 0, wie ein ausgetretenes Mitglied.
- **Was ein Bot selbst darf**, ist in der ersten Lieferung fest: in
  freigegebenen Kanälen lesen (Verlauf, Suche, Ereignisse), schreiben,
  eigene Nachrichten ändern und löschen. Der Chat eines freigegebenen
  Funkkanals gehört dazu; den Funk selbst betritt er nie, die
  Schnittstelle hat dafür keinen Weg. Die Rechte kommen nicht aus Rollen,
  sondern aus einer festen Maske an der einen Stelle, an der der Server
  Rechte liest (`store.rs::perms_of`), damit `may_text` und die übrigen
  Speicherfunktionen für einen Bot dieselbe Prüfung laufen wie für ein
  Mitglied. Ob Bots später Rollen bekommen und moderieren dürfen, ist
  offener Punkt 2.
- **Was ein Bot nie darf**, gleich was später dazukommt: Besitzer werden,
  `MANAGE_BOTS`, `MANAGE_SERVER`, `MANAGE_ROLES`, `MANAGE_CHANNELS`,
  `MANAGE_VOICE_ENCRYPTION` halten, einen Funkkanal betreten, flüstern.
  Ein Test je Verbot.

## Was Mitglieder sehen

- **Das Schild `BOT`** steht neben dem Namen eines Bots über jeder seiner
  Nachrichten, im Zitat einer Antwort, in Suchtreffern und im
  Moderationsprotokoll. Es ist ein eigenes Element der Anzeige, kein Teil
  des Namens: Ein Mensch kann sich „BOT Würfel“ nennen, aber er bekommt
  kein Schild. Den Namen eines Bots legt fest, wer ihn anlegt oder
  umbenennt; der Bot selbst kann ihn nicht ändern.
- **Die Seite „Bots“** im Servermenü, lesbar für jedes Mitglied: je Bot
  Name, angelegt von wem und wann, verbunden oder nicht, zuletzt benutzt.
  Wer `MANAGE_BOTS` hält, sieht dort „Bot anlegen“ und je Bot
  „Umbenennen“, „Token erneuern“, „Entfernen“. Welche Kanäle ein Bot
  liest, zeigt die Seite jedem für die Kanäle, die er selbst sieht.
- **Die Mitgliederliste** führt Bots in einer eigenen Gruppe am Ende, mit
  Schild. Sie sind dort nicht für Flüsterlisten, Rollen, Kick oder Bann
  auswählbar.
- **Ein neuer Bot** wird einmal angezeigt („Neu auf diesem Server: Bot
  ‚Würfel‘, angelegt von Kira“), nicht nur still in der Liste.

**Feste Wortlaute** (im Stil der Betreiber-Zeile aus Teil 4; keine ist
abschaltbar):

- Über dem Verlauf, unter „Text und Dateien kann der Betreiber dieses
  Servers lesen.“, sobald mindestens ein Bot den Kanal liest:
  **„In diesem Kanal lesen Bots mit. Wer einen Bot betreibt, kann alles
  lesen, was hier steht, auch das Ältere.“** Ein Klick zeigt die Bots.
- Auf der Seite „Bots“, als Kopfzeile:
  **„Ein Bot ist ein Programm, das jemand anderes betreibt. Er liest und
  schreibt nur in den Kanälen, die ihm freigegeben sind.“**
- Im Dialog „Bot anlegen“ und im Dialog der Freigabe:
  **„Der Betreiber dieses Bots kann in freigegebenen Kanälen alles lesen,
  auch das Ältere. Gib nur Bots frei, deren Betreiber du kennst.“**
- Im Dialog mit dem Token:
  **„Dieses Token ist wie ein Passwort. Wer es hat, ist der Bot. Es wird
  nur jetzt angezeigt.“**
- In einem E2E-Funkkanal bleibt die Zeile aus Teil 4 („Der Funk in diesem
  Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.“) unverändert;
  die Bot-Zeile steht darunter, wenn sie zutrifft.

## Befehle

**Erste Lieferung: Präfix-Nachrichten (Entscheidung 7).** Es gibt kein
Befehlssystem. Ein Bot liest die Nachrichten der freigegebenen Kanäle und
entscheidet selbst, worauf er antwortet; üblich ist ein Präfix (`!würfel
2w6`). Das kostet am Server nichts. Die Doku empfiehlt, auf Nachrichten
mit `author_bot: true` nicht zu antworten; zwei Bots, die sich gegenseitig
antworten, bremst sonst nur die Textgrenze.

**Eigene Lieferung danach: angemeldete Befehle mit `/`.**

- Der Bot meldet seine Befehle an: `PUT /bot/v1/commands` mit einer Liste
  aus Name und kurzer Beschreibung, höchstens 25. Die Liste ersetzt die
  vorige und wird gespeichert, damit die App sie auch zeigt, wenn der Bot
  gerade nicht verbunden ist (dann als „nicht verbunden“).
- Der Server verteilt die Befehle im Schnappschuss und als Ereignis an die
  Mitglieder. Die App bietet beim Tippen von `/` nur die Befehle der Bots
  an, die den offenen Kanal lesen, mit Namen des Bots und Schild.
- **Gesendet wird eine gewöhnliche, für alle sichtbare Nachricht**
  (`/würfel 2w6`), die der Bot wie jede andere liest. Es gibt kein
  verstecktes Ereignis nur an den Bot. So stand es in der Empfehlung der
  ersten Fassung, und Entscheidung 7 hat daran nichts geändert. Gründe:
  ein Zustellweg und ein Nachrichtentyp (auch für Teil 7), jeder im Kanal
  sieht, wer den Bot was gefragt hat, der Server leitet nichts weiter und
  wartet auf keine Antwort. Preis: keine Antworten, die nur der Fragende
  sieht.
- Befehlsnamen sind je Server eindeutig; meldet ein zweiter Bot einen
  vergebenen Namen an, wird die ganze Anmeldung mit `409` abgelehnt.

## Einpassung in das, was es gibt

- **Router.** `ws.rs::router` hat heute `/ws`, `/healthz` und die zwei
  Dateiwege. Die Bot-Wege kommen als eigener Unter-Router dazu, mit einer
  Schicht davor, die Adresse, Bremse und Token prüft und dem Weg die
  Kennung des Bots mitgibt. Kein Weg unter `/bot/v1/` läuft ohne diese
  Schicht; ein Test geht alle Wege ohne Token durch.
- **Eine Prüfung, zwei Schnittstellen.** Jeder Bot-Weg ruft die
  Speicherfunktion, die `ws.rs` für denselben Zweck ruft, mit der Kennung
  des Bots an der Stelle des Mitglieds. Die Prüfungen (Sicht, Rechte,
  Grenzen der Form) stehen in `store.rs`; die HTTP-Schicht übersetzt nur
  Ergebnis und Fehler. Was sich dafür in `store.rs` ändert: `perms_of` und
  `require_live` kennen Bots, `load_view` lädt sie in die `Visibility`.
- **Schreiben unter `st.mutate`.** Die schreibenden Wege halten dieselbe
  Sperre wie `msg_send`, damit Nachrichten in der Reihenfolge ihrer `seq`
  bei allen ankommen, und schicken danach wie dort `MsgPosted` an
  `store::text_readers`. Die Linkvorschau läuft für die Nachricht eines
  Bots wie für jede andere; es ruft weiterhin nur der Server ab
  (`preview.rs`, nicht gelesen: ob es dort eine Grenze je Absender gibt,
  ist beim Bauen zu prüfen, denn ein Bot schreibt schneller Links als ein
  Mensch).
- **Der Ereignisstrom hängt am `Hub`.** Die Verbindung eines Bots wird
  unter seiner Kennung angemeldet (`Hub::attach`), mit einem Merkmal
  „Bot“. Was über `send_to` und `send_to_many` an ihn adressiert ist,
  erreicht ihn. **`Hub::broadcast` lässt Bot-Verbindungen aus:** Was
  `hub::for_everyone` „für alle“ nennt (Mitglieder, Rollen, Anwesenheit,
  Servername), ist für alle Mitglieder, nicht für Bots. Der Plan für die
  Aufnahme (B9) braucht dieselbe Ausnahme für wartende Mitglieder; beides
  sollte ein Merkmal an derselben Stelle sein.
- **Ein Übersetzer als Zaun.** Zwischen `Hub` und Strom steht eine
  Funktion, die aus einem `ServerMsg` ein Bot-Ereignis macht oder nichts,
  als `match` ohne Auffangzweig wie `for_everyone`: Ein neues `ServerMsg`
  lässt sich nicht bauen, bis jemand entschieden hat, ob ein Bot es
  bekommt. Durchgelassen werden `MsgPosted`, `MsgChanged` und die vier
  Baum-Ereignisse. Alles zum Funk fällt hier weg, auch `VoiceState` für
  einen freigegebenen Funkkanal: Ein Bot erfährt nicht, wer im Funk sitzt.
- **Dateitickets.** Die Tickets aus `files.rs` (`Files::mint`,
  `PUT /files/up/<token>`, `GET /files/dl/<token>`) sind schon
  Einmal-Geheimnisse in einer Adresse, für wenige Minuten und eine Datei.
  Das Bot-Token ist etwas anderes und geht nie diesen Weg. Sollen Bots
  Dateien bekommen (offener Punkt 4), stellt ein Bot-Weg ein solches
  Ticket aus und der Bot benutzt die vorhandenen zwei Wege.
- **Verwaltung über das Protokoll.** Neue Befehle für Mitglieder (Bot
  anlegen, umbenennen, Token erneuern, entfernen, Bot-Liste eines Kanals
  oder einer Kategorie setzen), neue Ereignisse (Bot geändert, Bot
  entfernt), `Snapshot.bots`, die Bot-Liste an `Channel` und `Category`,
  das neue Recht. Das ist **eine Protokolländerung**: Sie nimmt die
  nächste freie Protokoll- und Schemanummer, wenn sie gebaut wird.
  Protokoll 13 wird getrennt geplant (Erwähnungen Stufe 2, Reaktionen),
  die Aufnahme (B9) braucht ebenfalls Schritte, und es wird immer nur eine
  Protokolländerung zugleich gebaut. Dasselbe gilt für das Bit des neuen
  Rechts: Bit 20 ist heute frei, der Plan der Aufnahme rechnet für
  „Einstieg verwalten“ mit demselben Bit; wer zuerst gebaut wird, bekommt
  es. `hub::for_everyone` bekommt die neuen Ereignisse als „für alle“
  (die Liste der Bots ist für jedes Mitglied gleich), die Antwort mit dem
  Token als „an einen“.
- **Moderationsprotokoll.** Neue Zeilen: Bot angelegt, umbenannt,
  entfernt, Token erneuert, Freigabe geändert (mit Namen des Bots und des
  Kanals; das Protokoll nennt Kanäle auch heute dem, der es lesen darf).
  Das Token steht nie darin.
- **Aufnahme (B9).** Ein Bot ist kein Mitglied und deshalb nie wartend. Er
  bekommt keine Fragen und stimmt keinen Regeln zu. `MANAGE_BOTS` steht
  nicht in der Erlaubt-Liste frei wählbarer Rollen.
- **Erwähnungen.** `<@Kennung>` kann die Kennung eines Bots tragen; die
  App löst sie aus `Snapshot.bots` auf und zeigt das Schild. Eine
  Benachrichtigung an den Bot gibt es nicht, er liest die Nachricht
  ohnehin.
- **Föderation (Teil 7).** Nachrichten heißen `(Ursprungsserver, ID)`. Mit
  Bots gibt es zwei Arten von Absendern. Vorzumerken für den Entwurf von
  Teil 7: Der Ursprungsserver muss mit dem Absender bezeugen, dass er ein
  Bot ist, sonst erscheint der Bot von Server A auf Server B als Mensch;
  und die Hinweiszeile auf B muss die Bots aller beteiligten Server
  nennen.

### Aufbau im Code

- `crates/singularity-protocol`: `Bot`, `Snapshot.bots`, die Bot-Liste an
  `Channel` und `Category`, `perm::MANAGE_BOTS`, `MAX_BOTS = 25`, die
  neuen Befehle und Ereignisse, der Zweig für Bots in `sees`, der Code
  `unauthorized`. Keine `#[serde(default)]`.
- `server/singularity`: neue Migration (Tabelle der Bots mit Hash und
  „zuletzt benutzt“, Bot-Listen je Ziel mit Löschung über Trigger wie bei
  `access_roles`, das neue Recht für Besitzer und Admin); `store.rs`
  (Abschnitt „bots“: anlegen mit Obergrenze, umbenennen, Hash ersetzen,
  entfernen, Token prüfen, Bot-Liste setzen; `perms_of`, `load_view`);
  `view.rs` (Bots in der `Visibility`); neue Datei `bots.rs` (die
  HTTP-Wege, die Schicht für Token und Bremse, der Ereignisstrom, der
  Übersetzer); `hub.rs` (Merkmal „Bot“); `ws.rs` (die Verwaltungsbefehle,
  der Router); `config.rs` nur, wenn offener Punkt 6 einen Schalter
  ergibt.
- `apps/singularity-client`: `reply_req` kennt die neuen Antworten.
  `sg-smoke` bekommt die Verwaltungsbefehle, damit ein e2e-Lauf einen Bot
  anlegen kann.
- `apps/companion/src-tauri`: `valid_request` für die neuen Befehle. Das
  Token läuft als Antwort durch `sg_request` in die Oberfläche und wird
  dort nur angezeigt; es wird nirgends gespeichert und nicht geloggt.
- `apps/companion/src`: Schild `BOT`, Seite „Bots“, Dialoge „Bot anlegen“
  und „Token“, die Bot-Liste im Sichtbarkeits-Dialog (`AccessDialog.tsx`),
  die Hinweiszeile in `TextView.tsx`; reine Logik nach `src/lib/bots.ts`.
  Die App ruft die Bot-Schnittstelle nie auf; die CSP bleibt, wie sie ist.
- `docs/BOTS.md` (neu, für Entwickler): die Wege, die Ereignisse, die
  Fehler, die Grenzen, und drei Beispiele: eine Meldung mit `curl`, ein
  Ping-Bot in etwa 25 Zeilen, das Nachholen nach einer Unterbrechung.

So sieht der kleinste Bot aus (nichts davon existiert):

```sh
# One message into a released channel.
curl --cacert server.pem -H "Authorization: Bearer $SG_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"nonce":"'"$(openssl rand -hex 16)"'","text":"Build 412 ist durch."}' \
  https://funk.example.org:8443/bot/v1/channels/$CHANNEL/messages

# Everything the bot may read, as it happens.
curl -N --cacert server.pem -H "Authorization: Bearer $SG_BOT_TOKEN" \
  https://funk.example.org:8443/bot/v1/events
```

## Sicherheit, ohne Beschönigung

- **Das Token ist ein Inhabergeheimnis.** Wer es hat, ist der Bot. Es gibt
  keinen zweiten Faktor und keine Bindung an ein Gerät. Der Dach-Entwurf
  nennt „Konten mit Passwort“ ein Anti-Ziel; ein Token je Bot ist dasselbe
  in klein, und das ist mit Entscheidung 1 hingenommen. Mitglieder melden
  sich weiter nur mit ihrem Schlüssel an.
- **Was ein durchgesickertes Token erlaubt:** alles lesen, was in den
  freigegebenen Kanälen steht und je stand (Verlauf und Suche,
  Entscheidung 6), dort als der Bot schreiben, dessen Nachrichten ändern
  und löschen, und mitlesen, bis jemand das Token erneuert. Je nach den
  offenen Punkten 1, 2 und 4 kommt hinzu: Namen von Mitgliedern, Dateien,
  Moderation.
- **Was es nicht erlaubt:** einen Kanal sehen, der nicht freigegeben ist;
  Mitglieder, Rollen, Einladungen oder Bots verwalten; in den Funk kommen;
  sich als Mitglied ausgeben; das Token eines anderen Bots erfahren.
- **Ein Leck bemerkt der Server nicht von selbst.** Zwei Stellen, die
  dasselbe Token benutzen, sehen aus wie ein Bot. Einziges Zeichen: Der
  Ereignisstrom des echten Bots wird verdrängt (`superseded`). Die Seite
  „Bots“ zeigt „zuletzt benutzt“, mehr nicht.
- **Wo Token durchsickern:** in Konfigurationsdateien, Umgebungsvariablen,
  Shell-Verläufen, CI-Logs und Git-Repositories des Bot-Betreibers; in
  den Logs eines Reverse-Proxys, falls der Betreiber dort Anfrageköpfe
  mitschreibt; über einen Bot, der das Zertifikat nicht prüft. Dagegen
  hilft die Schnittstelle nur mit dem, was sie selbst tut: Token nie in
  der Adresse, nie im Log des Servers, erkennbare Vorsilbe, Erneuern mit
  einem Handgriff.
- **Der Betreiber des Servers liest ohnehin mit.** Text und Dateien sind
  nicht Ende-zu-Ende verschlüsselt; das sagt die feste Zeile über jedem
  Verlauf. Ein Bot fügt dem einen zweiten Mitleser hinzu, der nicht der
  Betreiber sein muss und dessen Rechner außerhalb des Servers steht. Was
  ein Bot abgeholt hat, holt kein Löschen zurück.
- **Eine zweite Angriffsfläche.** Bisher nimmt der HTTP-Teil nur Anfragen
  an, die ein Einmal-Ticket aus dem WebSocket tragen. Die Bot-Wege nehmen
  Anfragen von jedem an und prüfen dann. Die Fläche ist damit: das Lesen
  von Kopf und Körper vor der Prüfung (begrenzt auf 64 KiB und 10
  Sekunden), die Prüfung selbst (Vergleich in konstanter Zeit, Bremse je
  Adresse), und jeder einzelne Weg, der die Sicht prüfen muss. Dass jeder
  Weg es tut, sichert der Aufbau (jeder Weg beginnt mit
  `store::seen_channel` oder einer Funktion, die damit beginnt) und ein
  Test, der jeden Weg mit einem nicht freigegebenen Kanal aufruft und
  `404` verlangt.
- **Kein Verstärker, kein Abruf fremder Adressen.** Der Server schickt nur
  über Verbindungen, die der Bot selbst geöffnet hat (Entscheidung 2).
  Die Schutzregeln der Linkvorschau werden für Bots nicht gebraucht und
  nicht angefasst.
- **Browser.** Die Wege setzen keine Cookies und keine CORS-Erlaubnis.
  Eine Webseite kann sie aus einem Browser nicht mit dem Token eines
  Besuchers aufrufen, weil es kein gespeichertes Token gibt, das der
  Browser von selbst mitschickt.
- **Die Marke kommt vom Server.** Ein böswilliger Betreiber kann einen Bot
  ohne Marke schreiben lassen, so wie er schon ein Geistmitglied
  einschleusen kann (Dach-Entwurf, „Bekannte Grenze“).

## Tests

- **Reine Regel:** `sees` für Bots: neuer Bot sieht nichts; Freigabe am
  Kanal; Freigabe an der Kategorie öffnet nur erbende Kanäle; ein Bot in
  `Only.users` sieht nichts; kein Generalschlüssel.
- **Speicher:** Obergrenze 25; Hash statt Token in der Datenbank (ein Test
  sucht das Token in der Datei); Erneuern macht das alte ungültig;
  Entfernen löscht die Freigaben und lässt die Nachrichten; die
  Verwaltung verlangt `MANAGE_BOTS` und einen Rang über 0.
- **HTTP über echte Verbindungen** (im Prozess, mit den Helfern aus
  `ws.rs` für die Mitgliederseite): jeder Weg ohne Token, mit falschem
  Token, mit dem Token eines entfernten Bots ist `401`; **jeder Weg mit
  einem nicht freigegebenen Kanal ist `404` und sieht aus wie bei einem
  Kanal, den es nicht gibt**; schreiben, ändern, löschen, Verlauf, Suche
  im freigegebenen Kanal; die Suche ohne `channel` findet nichts aus
  einem nicht freigegebenen; die Grenzen (`429` mit `Retry-After`); die
  Bremse je Adresse hinter einem Proxy aus `TRUSTED_PROXIES` und ohne.
- **Ereignisstrom:** `ready` zuerst; ein Mitglied schreibt, der Bot
  bekommt `message`; Freigabe entzogen, der Bot bekommt `channel_gone`
  und danach nichts mehr aus dem Kanal; ein Mitglied tritt bei, ändert
  seinen Namen, geht in den Funk: **der Strom bleibt still**; zweiter
  Strom verdrängt den ersten; Erneuern schließt mit `revoked`.
- **Kein Token im Log:** ein Test fängt die Logzeilen einer Anfrage mit
  falschem und mit richtigem Token und sucht das Token darin.
- **Die eine Tür:** `the_tree_and_voice_states_leave_through_one_door`
  liest zusätzlich `bots.rs`.
- **`e2e/bots.sh`:** Server und ein kopfloses Mitglied in Containern, der
  Bot ist `curl`: anlegen, freigeben, schreiben, lesen, Neustart des
  Servers, das Token gilt weiter, Token erneuern, das alte ist `401`.

## Lieferungen

| # | Lieferung | Protokoll | Schema | Größe |
| --- | --- | --- | --- | --- |
| L1 | **Bots mit Token:** anlegen, Token, Freigabe je Kategorie und Kanal, die Wege der Tabelle oben, der Ereignisstrom, Schild, Seite „Bots“, Hinweiszeilen, `docs/BOTS.md`, `e2e/bots.sh` | die nächste freie Version | die nächste freie Nummer | groß: etwa wie die Sichtbarkeit, dazu die erste HTTP-Fläche mit eigener Anmeldung |
| L2 | **Befehle mit `/`** (Entscheidung 7): Anmeldung, Verteilung, Vorschläge beim Tippen | ein weiterer Schritt | klein | klein |
| L3 | **Was die offenen Punkte ergeben:** Dateien (Punkt 4), Rollen und Moderation für Bots (Punkt 2), mehr über Mitglieder (Punkt 1) | je nach Antwort | je nach Antwort | je Punkt klein bis mittel |

L1 lässt sich nicht sinnvoll kleiner schneiden: Ohne Freigabe sieht ein
Bot nichts (Entscheidung 5), und ohne Schild und Hinweiszeile läse ein Bot
mit, ohne dass es jemand sieht.

Wie bei jeder Protokollversion verbindet sich nach L1 keine ältere App
mehr; der Testserver und die App-Builds in `test-build/` gehen zusammen
hoch. Bots trifft das nicht, sie hängen an `/bot/v1/`.

## Bekannte Grenzen

- **Ein Programm ohne Marke ist nicht zu verhindern.** Wer eine normale
  Einladung hat, kann ein Programm als Mitglied anmelden, mit allem, was
  ein Mitglied sieht, auch im Funk. Die Hinweiszeile sagt deshalb „lesen
  Bots mit“ und nie „hier liest kein Bot mit“.
- Ein Bot kann alles weitergeben, was er liest.
- Ein durchgesickertes Token gilt, bis ein Mitglied es erneuert.
- Kein Nachholen von Ereignissen über den Strom; wer getrennt war, liest
  den Verlauf.
- Keine Antworten, die nur der Fragende sieht; keine Knöpfe.
- Ein Reverse-Proxy, der Antworten puffert, hält den Ereignisstrom auf.

## Offene Punkte

**Stand 2026-12-25 abends: alle sieben Punkte sind entschieden (Torsten, per Dialog).** Die Punkte unten bleiben zur Nachvollziehbarkeit stehen; es gilt:

1. Was ein Bot über Mitglieder erfährt: Verfasser an Nachrichten **und die Liste derer, die einen freigegebenen Kanal sehen** (b, gegen die Empfehlung). Keine ganze Mitgliederliste, keine Anwesenheit. Die Liste kommt aus `Visibility::viewers_of_channel`; Protokoll 13 baut dafür `GetViewers`, die Schnittstelle bekommt einen entsprechenden Endpunkt.
2. Moderation: **volle Moderation** (c): Bots bekommen Rollen mit Rang wie Mitglieder, dazu Kick, Bann und Rollenvergabe über die Schnittstelle. **Als zweite Lieferung**; die erste liefert Lesen, Schreiben und Eigenes bearbeiten. Der Entwurf der ersten Lieferung darf dem nicht im Weg stehen: „ein Bot steht auf Rang 0“ und die feste Rechtemaske in `perms_of` gelten nur für Lieferung 1. Die Rangregel gilt für Bots wie für Mitglieder, geprüft in der Transaktion.
3. Freigabe eines Kanals: nur wer **Bots verwaltet und Kanäle verwaltet** (a).
4. Dateien: **zuerst nicht** (a); über die Einmal-Tickets als spätere Lieferung.
5. Token: **läuft nicht ab** (a); „zuletzt benutzt“ wird angezeigt.
6. Abschalten durch den Betreiber: **ja, Vorgabe an** (b).
7. Unverträgliche Änderung der Schnittstelle: **Übergangszeit** (b, gegen die Empfehlung): `/bot/v1/` bleibt eine angekündigte Zeit neben `/bot/v2/` bestehen. Das ist eine bewusste Ausnahme von der Regel „keine alten Versionen“ und gilt nur für die Bot-Schnittstelle, nicht für das Protokoll zwischen App und Server. Der Entwurf muss festlegen, wie lange und wie angekündigt wird.

Die Reihenfolge der Lieferungen ist damit: L1 Bots mit Token (lesen, schreiben), L2 Moderation für Bots, danach `/`-Befehle und Dateien.

Die Entscheidungen vom 2026-12-25 lassen diese Punkte offen. Jeder ändert
den Bau. Entschieden ist keiner; die Empfehlung ist ein Vorschlag.

1. **Was erfährt ein Bot über Mitglieder?**
   - (a) Nur, was an einer Nachricht hängt: Kennung und Name des
     Absenders in jeder Nachricht, die er lesen darf. Keine Liste, keine
     Anwesenheit.
   - (b) Zusätzlich die Liste derer, die einen ihm freigegebenen Kanal
     sehen (Kennung, Name, Rollen), auf Anfrage.
   - (c) Die ganze Mitgliederliste mit Anwesenheit, wie ein Mitglied.
   - Empfehlung: **(a)** für L1. Es lässt sich später erweitern, aber
     nicht zurücknehmen, und Entscheidung 5 („sieht nichts, bis
     freigegeben“) spricht gegen (c). Für Erwähnungen (`<@Kennung>`)
     reicht (a), solange der Bot nur Leuten antwortet, die geschrieben
     haben.

2. **Dürfen Bots moderieren?**
   - (a) Nein. Ein Bot hat feste Rechte (lesen, schreiben, Eigenes ändern)
     und keine Rollen.
   - (b) Nur Nachrichten anderer löschen, in freigegebenen Kanälen, als
     Schalter je Bot.
   - (c) Bots bekommen Rollen wie Mitglieder, mit Rang und der Rangregel,
     und die Schnittstelle bekommt Wege für Kick, Bann, Rollen vergeben.
     Dann braucht sie auch (b) oder (c) aus Punkt 1.
   - Empfehlung: **(a)** für L1, **(c)** als eigene spätere Lieferung,
     wenn ein Moderations-Bot gewünscht ist. (c) verdoppelt die Fläche der
     Schnittstelle und macht ein durchgesickertes Token zu einem
     Moderatorkonto.

3. **Wer gibt einem Bot einen Kanal oder eine Kategorie frei?**
   - (a) Wer **beide** Rechte hält: „Bots verwalten“ und „Kanäle
     verwalten“.
   - (b) Wer „Bots verwalten“ hält, für Kanäle, die er selbst sieht.
   - (c) Wer „Kanäle verwalten“ hält, für jeden vorhandenen Bot.
   - Empfehlung: **(a)**. Eine Freigabe ändert, wer einen Kanal liest (das
     ist „Kanäle verwalten“), und sie gibt einem Dritten Lesezugriff (das
     ist „Bots verwalten“). Ab Werk halten Besitzer und Admin beides.

4. **Dateien für Bots?**
   - (a) Nein. Ein Bot sieht an einer Nachricht nur Namen und Größe der
     Anhänge.
   - (b) Abrufen und hochladen, über die vorhandenen Einmal-Tickets, mit
     den Grenzen der Mitglieder (10 Dateien je Nachricht, `FILE_MAX_MB`).
   - (c) Nur abrufen.
   - Empfehlung: **(a)** in L1, **(b)** als L3. Die Tickets und die zwei
     Dateiwege gibt es schon; neu wäre nur das Ausstellen über einen
     Bot-Weg. Mit (b) oder (c) gibt ein durchgesickertes Token auch jede
     Datei der freigegebenen Kanäle heraus.

5. **Läuft ein Token ab?**
   - (a) Nein. Es gilt, bis ein Mitglied es erneuert oder den Bot
     entfernt.
   - (b) Ja, nach fester Zeit (zum Beispiel 90 Tage); die Seite „Bots“
     warnt vorher, ein Mitglied erneuert von Hand.
   - (c) Wie (a), dazu je Bot eine optionale Liste erlaubter Adressen.
   - Empfehlung: **(a)**, mit der Anzeige „zuletzt benutzt“. Ein Ablauf
     schützt nur, wenn jemand ihn pflegt, und legt sonst nützliche Bots
     still. (c) hilft gegen ein Leck wirklich, kostet aber eine Einstellung
     mehr und versagt hinter wechselnden Adressen.

6. **Kann der Betreiber die Bot-Schnittstelle abschalten?**
   - (a) Nein, sie ist immer da. Ohne Bots antwortet sie auf alles mit
     `401`.
   - (b) Ja, eine Umgebungsvariable, ab Werk **an**.
   - (c) Ja, ab Werk **aus**; wer Bots will, schaltet sie ein.
   - Empfehlung: **(b)**. Ein Betreiber, der keine Bots will, soll die
     zweite Fläche schließen können; ab Werk an, weil sonst „Bot anlegen“
     in der App einen Bot erzeugt, der nicht hineinkommt. Ist sie aus,
     bietet die App „Bot anlegen“ nicht an (der Schnappschuss sagt es).

7. **Was geschieht mit `/bot/v1/`, wenn sich die Schnittstelle einmal
   unverträglich ändern muss?**
   - (a) Dann gibt es `/bot/v2/`, und `v1` entfällt mit derselben
     Server-Version. Wie bei den Apps: kein Parallelbetrieb.
   - (b) `v1` bleibt für eine angekündigte Zeit neben `v2` bestehen.
   - (c) Die Schnittstelle folgt der Protokollnummer und bricht mit jeder.
   - Empfehlung: **(a)**. Die Regel „keine Abwärtskompatibilität“ gilt im
     Projekt überall; anders als die App-Protokollnummer ändert sich
     `v1` aber nur, wenn es nicht anders geht, und Felder dürfen
     hinzukommen. (c) träfe jeden fremden Bot bei jeder App-Version.

## Dem Erbauer überlassen

- Ob die Bots in der `Visibility` in derselben Abbildung stehen wie die
  Mitglieder (`members`) oder in einer zweiten daneben; entscheidend ist,
  dass `sees_channel` und `viewers_of_channel` für beide antworten.
- Die genaue Form der Verwaltungsbefehle und ob die Bot-Liste eines Ziels
  mit `SetAccess` reist oder einen eigenen Befehl bekommt (das hängt an
  offenem Punkt 3).
- Die Zählung der Fehlversuche (je Anfrage oder je Verbindung) und der
  Wert von `Retry-After`.
- Ob der Verlauf zusätzlich `after=<seq>` bekommt, damit das Nachholen
  vorwärts lesen kann.
- Wie die App „neuer Bot auf diesem Server“ einmalig anzeigt.
