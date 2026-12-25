# SubraumSingularity — Bots

Stand: 2026-12-25 · Status: **Entwurf, nichts entschieden, nichts gebaut.**
Die offenen Fragen stehen am Ende unter „Entscheidungen für dich“. Gebaut
wird erst aus einem eigenen Plan je Lieferung.

Dach-Entwurf: `2026-12-21-singularity-overview-design.md`. Was dort und in
`2026-12-23-singularity-4-text-design.md` entschieden ist, gilt hier und
wird nicht neu aufgemacht.

Gelesen für diesen Entwurf (Stand Zweig `feat/singularity-fluestern`,
Protokoll 10, Schema 9): `crates/singularity-protocol/src/lib.rs`,
`server/singularity/src/ws.rs` (Handshake, Anmeldung, Grenzen, Textweg),
`server/singularity/src/store.rs` (Mitglieder, Moderation, Textrechte),
`apps/singularity-client/src/manager.rs` (Schnittstelle),
`apps/singularity-client/src/bin/sg-smoke.rs`. Den Funk-Kern
(`voice.rs`, `voice_udp.rs`, `voice/core.rs`) habe ich nur an den
Schnittstellen gelesen; was unten zum Funk steht, stützt sich auf die
Regeln in `CLAUDE.md` und ist vor dem Bauen im Code nachzuprüfen.

## Entschieden (Torsten, 2026-12-25, per Dialog)

Diese Punkte gelten und gehen dem Rest dieses Entwurfs vor. **Punkt 1
widerspricht der Empfehlung des Entwurfs; der Entwurf ist vor dem Plan auf
Modell B umzuarbeiten.**

1. **Modell B: eigene HTTP-Schnittstelle mit Token**, nicht „Bot als Mitglied
   mit Schlüsselpaar“.
2. **Ereignisse:** Der Bot hält selbst eine dauerhafte Verbindung zum Server
   und bekommt Ereignisse darüber. Der Server ruft keine fremden Adressen
   auf (keine Webhooks).
3. **Funk:** Bots kommen jetzt gar nicht in Funkkanäle; mithörende Bots sind
   ausgeschlossen.
4. **Hinzufügen** dürfen Besitzer und Admin, über ein neues Recht „Bots
   verwalten“.
5. **Sicht:** Ein neuer Bot sieht nichts, bis ihm Kanäle oder Kategorien
   freigegeben werden (Sichtbarkeit, B1).
6. **Lesen:** Verlauf **und** Suche (abweichend von der Empfehlung „Suche
   nein“), in den freigegebenen Kanälen.
7. **Befehle:** zuerst Präfix-Nachrichten, danach angemeldete `/`-Befehle als
   eigene Lieferung.
8. **Grenzen:** wie Mitglieder, höchstens 25 Bots je Server.

Frage 7 des Entwurfs (Node-Paket oder Brücke) entfällt mit Modell B: Eine
HTTP-Schnittstelle ist aus jeder Sprache nutzbar. Was Modell B neu aufwirft
und der umgearbeitete Entwurf beantworten muss: wie ein Token ausgestellt,
gespeichert (nur als Hash), gedreht und widerrufen wird; dass die Marke
„BOT“ und die Regeln zu Sichtbarkeit, Rang und Flüstern für einen
Token-Zugang genauso gelten; und wie die zweite Schnittstelle dieselben
Grenzen pro Adresse bekommt wie die erste.

## Absicht

Ein Singularity-Server kennt heute nur Mitglieder, hinter denen ein Mensch
mit der App sitzt. Communities wollen Programme, die mitlesen und
antworten: Würfel, Einsatzplanung, Begrüßung, Moderationshilfe, eine
Brücke zu einem anderen Dienst. Dieser Entwurf legt fest, was ein Bot in
Singularity ist, wie er auf einen Server kommt, was er darf und was jedes
Mitglied darüber zu sehen bekommt.

## Was heute schon geht, und warum das ein Problem ist

Ein Bot lässt sich heute schon betreiben, ohne dass der Server es merkt:
`sg-smoke` (`apps/singularity-client/src/bin/sg-smoke.rs`) ist ein
Mitglied ohne Bildschirm. Es tritt mit einer normalen Einladung bei
(`join`), schreibt (`say`), liest den Verlauf (`history`), sucht, lädt
Dateien und sitzt mit dem echten Sprachkern in einem Funkkanal (`voice`).
Wer eine Einladung hat, kann also ein Programm als gewöhnliches Mitglied
anmelden. Es sieht aus wie ein Mensch.

Daraus folgt der Kern dieses Entwurfs: **Bot-Unterstützung heißt hier
nicht zuerst „Programme dürfen mitmachen“, sondern „Programme sind als
solche sichtbar und haben eigene Grenzen“.** Was technisch ohnehin geht,
wird ein benannter, begrenzter und angezeigter Weg.

Was sich nicht verhindern lässt: dass jemand trotzdem ein Programm über
eine normale Einladung anmeldet. Die Marke `BOT` beweist, dass ein
Mitglied ein Bot ist; ihr Fehlen beweist nicht, dass ein Mensch dahinter
sitzt. Das steht unten bei den bekannten Grenzen.

## Ziele

1. Ein Bot ist für jedes Mitglied **überall als Bot erkennbar**. Die Marke
   setzt der Server; kein Mitglied kann sie sich geben oder ablegen.
2. Ein Bot kommt nur auf den Server, wenn ein Mitglied mit dem Recht dazu
   ihn hinzufügt, und er ist mit den vorhandenen Mitteln wieder entfernbar
   (Kick, Bann nach Schlüssel).
3. Ein Bot kann Text lesen und schreiben, Dateien anhängen und, mit einer
   Rolle, moderieren. Dafür gelten dieselben Rechte- und Rangregeln wie
   für Mitglieder.
4. Jedes Mitglied sieht, welche Bots auf dem Server sind, wer sie
   hinzugefügt hat und was sie lesen können.
5. Ein Entwickler schreibt den kleinsten nützlichen Bot in unter 30
   Zeilen.

## Nicht-Ziele

- Kein Bot-Verzeichnis, kein „Bot zu meinem Server hinzufügen“-Link eines
  fremden Anbieters, keine Anmeldung von Bots bei subraum. Es gibt keine
  zentrale Stelle; jeder Server kennt nur seine eigenen Bots.
- Keine zweite Schnittstelle neben dem WebSocket (kein HTTP-API, keine
  eingehenden Webhooks im Server). Siehe Modell B unten.
- Keine Knöpfe, Auswahllisten, Formulare oder eingebetteten Karten in
  Nachrichten. Ein Bot schreibt Markdown wie jeder andere.
- Keine Direktnachrichten an Bots (es gibt keine Direktnachrichten, Teil 4).
- Keine Reaktionen und keine Erwähnungen mit Benachrichtigung; die fehlen
  in Teil 4 für alle.
- Keine Bots im Mesh-Modus.

## Anti-Ziele

- Ein Bot, der im Client nicht von einem Menschen zu unterscheiden ist.
- Ein Bot, der in einem Funkkanal mithört, ohne dass der Besitzer das als
  Produktentscheidung getroffen hat (siehe „Funk“).
- Ein Bot als Ziel einer Flüsterliste, ohne dass der Flüsternde sieht,
  dass es ein Bot ist.
- Ein Zugangsgeheimnis, das der Server im Klartext kennt oder das in
  einer Adresse steht (Token in URLs, wie bei Discords Webhooks).
- Ein Bot, der Besitzer wird, andere Bots hinzufügt oder die
  Verschlüsselung eines Funkkanals abschaltet.

## Zwei Modelle

### Modell A: Ein Bot ist ein Mitglied mit Marke

Ein Bot hat wie jedes Mitglied ein eigenes Schlüsselpaar (Ed25519 zum
Anmelden, dazu der ML-KEM-Schlüssel, den `Register` verlangt), eine UUID
vom Server und Rollen. Er spricht dasselbe WebSocket-Protokoll
(`ClientMsg`/`ServerMsg`). Neu sind nur: ein Feld „ist Bot“ am Mitglied,
ein eigener Weg auf den Server, und eine Liste von Dingen, die ein Bot nie
darf.

Was dafür spricht:

- **Fast alles ist schon da.** Anmeldung (`ws.rs::login`: Signatur über
  die Zufallszahl des Servers), Rechte (`store.rs::perms_of`), Rang
  (`store.rs::above`), Text (`msg_send`), Dateien, Bann nach Schlüssel
  (`register_user` prüft `bans.sign_pub`), Grenzen je Verbindung
  (`CommandBucket`, `TextBucket`). Jede Regel, die für Mitglieder
  geprüft und getestet ist, gilt ohne neuen Code auch für Bots.
- **Eine Schnittstelle, eine Prüfung.** Jede zweite Schnittstelle müsste
  dieselben Rechte-, Rang- und Sichtbarkeitsregeln ein zweites Mal
  durchsetzen. Dort entstehen die Lücken.
- **Kein Geheimnis auf dem Server.** Der Server speichert nur den
  öffentlichen Schlüssel. Eine gestohlene Datenbank oder ein Log enthält
  nichts, womit man sich als Bot anmelden kann.
- **Passt zur Föderation (Teil 7).** Eine Nachricht hat einen Absender,
  und der ist ein Mitglied eines Servers. Ein Bot ist dann schlicht ein
  Mitglied mit einem Merkmal mehr, kein zweiter Absendertyp.
- **`sg-smoke` zeigt, dass es trägt.** Der Client-Kern
  (`apps/singularity-client`, `Manager`) läuft ohne Oberfläche.

Was dagegen spricht:

- Ein Bot muss eine dauerhafte Verbindung halten. Ein Skript, das einmal
  am Tag eine Zeile schreibt, muss sich jedes Mal verbinden, anmelden und
  den Schnappschuss entgegennehmen.
- Ohne Bibliothek ist der Einstieg schwerer als ein `curl`: Signatur,
  gepinntes Zertifikat, Schlüsselpaar. Das fängt die Bot-Bibliothek ab
  (siehe „Sicht des Entwicklers“).
- Das Protokoll kennt keine Abwärtskompatibilität (`Hello { proto }`
  muss genau passen). Jede neue Protokollversion des Servers sperrt alle
  Bots aus, bis sie neu gebaut sind. Das ist bei den Apps genauso und so
  entschieden; für Bots fremder Entwickler wiegt es schwerer.

### Modell B: Eigene HTTP-Schnittstelle mit Token (wie Discord)

Discord hat drei Dinge nebeneinander: ein „Gateway“ (WebSocket für
Ereignisse), ein HTTP-API für Aktionen und Webhooks (eine Adresse mit
eingebautem Geheimnis, an die jeder per HTTP eine Nachricht in einen Kanal
schicken kann). Ein Bot weist sich mit einem Token aus, das der Server
kennt.

Was dafür spricht:

- Der einfachste Bot ist ein einziger HTTP-Aufruf. Eine CI-Meldung oder
  ein Monitoring-Alarm braucht kein Programm, das dauerhaft läuft.
- Entwickler kennen das Muster.

Was es hier kosten würde:

- **Eine zweite Angriffsfläche am Server.** Neue HTTP-Wege mit eigener
  Anmeldung, eigener Drosselung und eigenen Prüfungen für Rechte, Rang
  und (bald) Sichtbarkeit je Kanal. Heute liegt am HTTP-Teil nur der
  Dateiweg mit Einmal-Tickets aus dem WebSocket
  (`server/singularity/src/files.rs`); der bekäme ein zweites
  Anmeldeverfahren daneben.
- **Ein Inhabergeheimnis.** Ein Token ist ein Passwort: Wer es hat, ist
  der Bot. Es steht in Konfigurationsdateien, Logs und versehentlich in
  Git-Repositories. Der Server muss es prüfen können, also mindestens
  einen Hash halten. Der Dach-Entwurf hat Passwörter je Nutzer bewusst
  nicht („Konten mit E-Mail/Passwort“ ist dort Anti-Ziel); ein Token je
  Bot ist dasselbe in klein.
- **Ereignisse zum Bot brauchen trotzdem einen Rückweg.** Entweder doch
  einen WebSocket (dann hat man beide Modelle), oder der Server ruft den
  Bot per HTTP an. Ein Server, der fremde Adressen anruft, braucht wieder
  die Schutzregeln der Linkvorschau (`server/singularity/src/preview.rs`)
  und meldet jedem Bot-Betreiber seine Adresse.
- Für die Föderation ein zweiter Absendertyp („Webhook“ ohne Mitglied).
- Grob geschätzt das Doppelte an Server-Arbeit gegenüber Modell A, und
  dauerhaft zwei Wege, die bei jeder neuen Regel beide angefasst werden
  müssen.

### Empfehlung: Modell A

Ein Bot ist ein Mitglied mit Schlüsselpaar und der Marke `BOT`, über das
bestehende Protokoll. Der eine echte Vorteil von Modell B, die Meldung per
einzelnem HTTP-Aufruf, lässt sich außerhalb des Servers lösen: ein kleiner
Bot, der selbst einen HTTP-Eingang hat und weiterreicht, was dort
ankommt. Der läuft beim Bot-Betreiber, nicht im Server, und kann als
Beispiel der Bot-Bibliothek beiliegen.

Der Rest dieses Dokuments beschreibt Modell A.

## Entwurf

### Was der Nutzer sieht

- Neben dem Namen eines Bots steht überall das Schild `BOT`, in der Art
  der Schilder `FUNK`/`TEXT`: in der Mitgliederliste, über jeder seiner
  Nachrichten, im Zitat einer Antwort, in Suchtreffern, im
  Moderationslog, in der Rollenverwaltung.
- In den Servereinstellungen gibt es die Seite „Bots“, lesbar für jedes
  Mitglied: je Bot Name, Fingerabdruck, hinzugefügt von wem und wann,
  online oder nicht, seine Rollen, und in Klartext, was er kann („liest
  und schreibt in allen Kanälen, die er sieht“, „kann Mitglieder
  entfernen“).
- Über dem Verlauf eines Kanals, den mindestens ein Bot lesen kann, steht
  unter der Betreiber-Zeile eine zweite feste Zeile (Wortlaut unten).
- Mitglieder mit dem Recht „Bots verwalten“ sehen auf der Seite „Bot
  hinzufügen“ und je Bot „Umbenennen“ und „Entfernen“.
- Kommt ein Bot neu auf den Server, zeigt der Client das einmal an („Neu
  auf diesem Server: Bot ‚Würfel‘, hinzugefügt von Kira“), nicht nur
  still in der Liste.

### Wie ein Bot auf den Server kommt

1. Ein Mitglied mit dem neuen Recht `MANAGE_BOTS` wählt „Bot
   hinzufügen“, gibt dem Bot einen Namen und bekommt einen
   **Bot-Zugang**: einen Einmal-Code, gültig 15 Minuten, genau einmal
   benutzbar. Technisch eine Einladung einer zweiten Art in derselben
   Tabelle, mit dem Namen und dem Hinzufügenden daran.
2. Das Mitglied gibt Serveradresse, Zertifikats-Fingerabdruck und Code an
   den Bot-Betreiber (oder trägt sie in den eigenen Bot ein).
3. Das Bot-Programm erzeugt beim ersten Start sein Schlüsselpaar selbst
   und meldet sich mit dem Code an (`Register`, wie ein Mitglied). Der
   private Schlüssel verlässt den Rechner des Bots nie.
4. Der Server legt das Mitglied mit der Marke Bot an, mit dem Namen aus
   dem Bot-Zugang (nicht mit dem, den das Programm schickt), mit der
   eingebauten Rolle „Bot“ statt „Mitglied“, und merkt sich, wer ihn
   hinzugefügt hat. Ein Server-Passwort wird für einen Bot-Zugang nicht
   verlangt: Der Code ist kurzlebig, einmalig und von einem Berechtigten
   ausgestellt.
5. Danach meldet sich der Bot wie jedes Mitglied an: `Login` mit Signatur
   über die Zufallszahl des Servers.

Regeln dazu:

- **Wer darf:** nur, wer `MANAGE_BOTS` hält. Ab Werk hat das nur der
  Besitzer (und „Admin“, falls du das willst; Entscheidung 3). Das Recht
  folgt der vorhandenen Regel `may_shape_role`: Wer Rollen verwaltet,
  kann es nur weitergeben, wenn er es selbst hält.
- **Rang:** Ein Bot hat den Rang seiner Rollen wie jedes Mitglied; die
  Rolle „Bot“ hat Rang 0. Rollen bekommt er über das vorhandene
  `SetMemberRoles`, also nur von jemandem, der über dem Bot und über jeder
  vergebenen Rolle steht (`store.rs::set_member_roles`). Niemand kann
  einem Bot mehr geben, als er selbst vergeben dürfte.
- **Anmeldung:** das vorhandene Schlüsselpaar-Verfahren, kein Token.
  Begründung oben bei Modell A.
- **Die Marke** ist ein Feld am Mitglied (`Member.bot`), das nur der
  Server beim Anlegen setzt und das sich nie ändert. Es gibt keinen
  Befehl, der es setzt. Die Marke ist ein eigenes Element der Anzeige,
  kein Teil des Namens: Ein Mensch kann sich „BOT Würfel“ nennen, aber
  er bekommt kein Schild.
- **Name:** Den Namen eines Bots legt fest, wer ihn hinzufügt.
  `SetName` wird für Bots abgelehnt; umbenennen kann, wer `MANAGE_BOTS`
  hält und über dem Bot steht. So kann sich ein Bot nicht nachträglich
  wie ein Mitglied nennen.
- **Entfernen:** mit dem, was es gibt. `Kick` und `Ban`
  (`store.rs::remove_member`) wirken auf Bots wie auf Mitglieder, mit
  der Rangregel; der Bann sperrt den Schlüssel. Ein gebannter Bot braucht
  für einen neuen Schlüssel einen neuen Bot-Zugang, also wieder
  jemanden mit `MANAGE_BOTS`; das ist strenger als bei Menschen, die nur
  eine Einladung brauchen. Der Bot kann auch selbst gehen (`Leave`).
- **Tritt der Hinzufügende aus**, bleibt der Bot. Die Seite „Bots“ zeigt
  dann „hinzugefügt von Kira (nicht mehr auf dem Server)“.
- **Obergrenze:** 25 Bots je Server (Vorschlag), damit die Seite „Bots“
  lesbar bleibt und ein gekapertes Konto mit `MANAGE_BOTS` den Server
  nicht fluten kann.

### Was ein Bot darf

Alles Folgende steht unter „mit dem passenden Recht aus seinen Rollen“.

- **Text lesen und schreiben** in den Kanälen, die er sieht: neue
  Nachrichten empfangen (`MsgPosted`, `MsgChanged`), schreiben
  (`MsgSend`), antworten (`reply_to`), eigene Nachrichten bearbeiten und
  löschen. Die Rolle „Bot“ hält ab Werk `SEE_CHANNEL`, `WRITE`, `ATTACH`.
- **Verlauf lesen** (`MsgHistory`): ja. Ein Bot, der kurz weg war, muss
  nachholen können, was er verpasst hat. Folge: Ein heute hinzugefügter
  Bot kann lesen, was vor einem Jahr geschrieben wurde. Das steht in der
  Hinweiszeile (Entscheidung 5).
- **Suche** (`MsgSearch`): nein. Sie ist eine Bequemlichkeit für Menschen
  und auf dem Server teuer (`store.rs::SEARCH_SCAN`).
- **Dateien:** hochladen und abrufen über die vorhandenen Einmal-Tickets
  (`FileBegin`, `FileGet`), mit denselben Grenzen.
- **Linkvorschau:** Die Nachricht eines Bots bekommt eine Vorschau wie
  jede andere; es ruft weiterhin nur der Server ab. Zu prüfen beim Bauen:
  ob die Zahl der Abrufe je Mitglied begrenzt ist, wie der Text-Entwurf es
  vorsieht. Ich habe diese Grenze im Code nicht gefunden; ein Bot, der
  schnell Links schreibt, macht sie nötig.
- **GIFs:** Ein Bot darf einen GIF-Verweis senden, wenn er `gif_ok`
  besteht. Die Suche bei KLIPY ist Sache des Bot-Betreibers.
- **Moderation:** über Rollen und die vorhandene Rangregel. Ein Bot mit
  einer Rolle, die `KICK_MEMBERS`, `BAN_MEMBERS`, `MANAGE_MESSAGES` oder
  `MOVE_MEMBERS` hält, kann das gegenüber allen, die im Rang unter ihm
  stehen (`store.rs::above`), und gegenüber niemandem sonst. Jede Aktion
  steht im Moderationslog, mit der Marke `BOT` am Handelnden.
- **Rollen vergeben** (`MANAGE_ROLES`): erlaubt, weil die Rangregel es
  begrenzt und „Rolle auf Befehl“ ein häufiger Bot-Zweck ist.
- **Struktur, Einladungen** (`MANAGE_CHANNELS`, `MANAGE_INVITES`):
  erlaubt, wenn eine Rolle es gibt.

### Was ein Bot nie darf

Unabhängig von seinen Rollen, auf dem Server durchgesetzt (eine Maske
über den Rechten eines Bot-Mitglieds, an der einen Stelle, an der Rechte
gelesen werden):

- Besitzer werden: `ClaimOwner` wird abgelehnt, die Besitzer-Rolle ist
  für Bots nicht vergebbar.
- Bots hinzufügen, umbenennen oder entfernen (`MANAGE_BOTS`).
- Servername und Server-Passwort ändern (`MANAGE_SERVER`).
- Die Verschlüsselung eines Funkkanals umschalten
  (`MANAGE_VOICE_ENCRYPTION`).
- Sich selbst umbenennen.
- Einen Funkkanal betreten, flüstern, Commander sein: siehe nächster
  Abschnitt. In der ersten Lieferung ausnahmslos nein.

### Funk: eine Entscheidung, kein Detail

Was aus den Funk-Regeln folgt (`CLAUDE.md`, „Singularity voice (Funk)
rules“, und der Dach-Entwurf):

- Wer in einem Funkkanal sitzt, hört alles, was dort gesprochen wird. Im
  Standardmodus gibt der Server den Schlüssel an jeden im Kanal. Im
  E2E-Modus schickt jeder Sender seinen Schlüssel an jeden, den sein
  Client als im Kanal führt. Ein Bot im Kanal ist ein solcher Empfänger.
  **Ein Bot in einem Funkkanal kann alles hören und damit aufnehmen, auch
  im E2E-Modus.** Die Ende-zu-Ende-Verschlüsselung schützt vor dem
  Server, nicht vor einem Teilnehmer.
- Das gilt heute schon für ein Programm, das über eine normale Einladung
  beitritt (`sg-smoke voice --echo` spielt Gehörtes zurück). Neu wäre,
  dass subraum es als Funktion anbietet.
- „No recording“ steht im ersten Absatz von `CLAUDE.md` als
  Produktversprechen. Es meint: subraum selbst nimmt nichts auf. Ein
  Aufnahme-, Transkriptions- oder KI-Bot im Funk wäre eine angebotene
  Aufnahmefunktion durch Dritte. Technisch ist das nicht aufwendiger als
  ein Musik-Bot; es ist eine Frage, wofür das Produkt steht.
- Funk ist nur Sprechtaste, „wer schweigt, sendet nichts“. Ein Musik-Bot
  ist ein Dauersender. Die Regel verbietet das nicht (der Server prüft
  `SPEAK`, die Sprechtaste ist eine Regel des Clients), und die Last ist
  die eines einzelnen Sprechers. Aber es ist das Gegenteil dessen, wofür
  der Funk gebaut ist.

Drei Stufen, zwischen denen du wählst (Entscheidung 2):

| Stufe | Was geht | Was es bedeutet |
| --- | --- | --- |
| F0 | Bots betreten keinen Funkkanal. Der Server lehnt `VoiceJoin` eines Bots ab. | Kein Musik-Bot, kein Aufnahme-Bot. Die Flüster-Frage stellt sich nicht (wer nicht im Funk ist, ist nie Empfänger). Nichts am Funk-Kern wird angefasst. |
| F1 | Bots dürfen **senden, aber nicht hören** (Musik, Soundboard, Ansagen). | Der Server leitet einem Bot keine Stimme weiter; im E2E-Modus gibt zusätzlich kein Client einem Bot seinen Sendeschlüssel. Eigenes Recht je Kanal, der Bot steht mit `BOT` in der Kanalbesetzung. Eingriff in `voice.rs`, `voice_udp.rs` und den Sprachkern des Clients; braucht einen eigenen Entwurf. |
| F2 | Bots dürfen hören. | Aufnahme und Transkription durch Dritte werden eine Funktion. Widerspricht „no recording“, solange das nicht ausdrücklich umformuliert wird. |

Empfehlung: **F0 für alles, was jetzt gebaut wird.** F1 als eigener,
späterer Entwurf, wenn Musik-Bots gewünscht sind. F2 nicht; als Anti-Ziel
festhalten, damit es nicht über eine Hintertür wiederkommt.

Der Chat eines Funkkanals ist davon getrennt: Er ist Text. Ein Bot, der
den Funkkanal „betreten dürfte“ (`JOIN`), dürfte nach
`store.rs::text_rights` dessen Chat lesen. Die Rolle „Bot“ hält `JOIN`
ab Werk nicht; wer einem Bot den Chat eines Funkkanals öffnen will, gibt
ihm `JOIN` über eine Rolle. `VoiceJoin` bleibt für Bots unabhängig davon
gesperrt.

### Flüstern

- Bei F0 hat ein Bot nie eine Funk-Sitzung und ist damit nie Empfänger
  eines Flüsterns, einer Durchsage oder des Führungskreises.
- Zusätzlich, damit es bei einer späteren Stufe F1 nicht vergessen wird,
  als feste Regel: **Ein Bot bekommt nie einen Flüsterschlüssel.** Das
  entscheidet der Sprachkern des Clients (`voice/core.rs`), nicht die
  Oberfläche, wie bei den übrigen Sendefreigaben; ein Bot als Empfänger
  wird zurückgehalten, mit eigenem Grund, und die Oberfläche zeigt ihn
  als zurückgehalten an. Im Editor einer Flüsterliste trägt ein Bot das
  Schild `BOT` und ist nicht auswählbar.
- Ein Bot flüstert nicht und ist nie Commander: `VoiceTargetSet` und
  `VoiceCommander` werden für Bots abgelehnt.

### Datenschutz und Vertrauen

Ein Bot wird von jemandem betrieben, der nicht der Betreiber des Servers
sein muss. Was der Bot liest, liest dessen Betreiber, und es verlässt den
Server.

**Was ein Bot sieht**, sobald er angemeldet ist, unabhängig von
Kanalrechten: den Schnappschuss. Der enthält heute für jedes Mitglied die
ganze Struktur, alle Mitglieder mit Namen und öffentlichen Schlüsseln,
wer online ist und wer in welchem Funkkanal sitzt
(`store.rs::snapshot`, die Kanalliste ist dort nicht nach Rechten
gefiltert). Dazu den Text aller Kanäle, die seine Rechte öffnen.

**Feste Wortlaute** (im Stil der Betreiber-Zeile aus Teil 4):

- Über dem Verlauf, unter „Text und Dateien kann der Betreiber dieses
  Servers lesen.“, sobald mindestens ein Bot den Kanal lesen kann:
  **„In diesem Kanal lesen Bots mit. Wer einen Bot betreibt, kann alles
  lesen, was hier steht.“** Ein Klick öffnet die Liste der Bots, die
  diesen Kanal lesen.
- Auf der Seite „Bots“, als Kopfzeile:
  **„Ein Bot ist ein Programm, das jemand anderes betreibt. Er sieht die
  Mitgliederliste, wer online ist und wer in welchem Funkkanal sitzt, und
  liest den Text der Kanäle, die er sehen darf, auch den älteren.“**
- Im Dialog „Bot hinzufügen“, vor dem Ausstellen des Codes:
  **„Der Betreiber dieses Bots kann danach mitlesen. Füge nur Bots hinzu,
  deren Betreiber du kennst.“**
- In einem E2E-Funkkanal bleibt die Zeile aus Teil 4 („Der Funk in
  diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.“)
  unverändert; die Bot-Zeile steht darunter, wenn sie zutrifft.

Keine dieser Zeilen ist abschaltbar, auch nicht durch den Betreiber.

**Grenzen für Bots:**

- Dieselben wie für Mitglieder, nicht höhere: 20 Befehle je Sekunde je
  Verbindung (`COMMANDS_PER_SEC`), 5 Nachrichten Vorrat und dann eine je
  Sekunde (`TEXT_BURST`, `TEXT_EVERY`), 4.000 Zeichen, 10 Dateien je
  Nachricht. Ein Bot, der mehr braucht, ist für einen Chat zu laut.
- Eine Verbindung je Bot. Das ist heute schon so: Eine zweite Anmeldung
  desselben Mitglieds verdrängt die erste (`hub.rs::attach`).
- Bots reagieren ab Werk nicht auf Nachrichten anderer Bots (in der
  Bibliothek, nicht im Server). Zwei Bots, die sich gegenseitig
  antworten, bremst sonst nur die Textgrenze.
- 25 Bots je Server (oben).

### Befehle

Discord hat zwei Arten: frei vereinbarte Präfixe (`!würfel`) und
angemeldete „Slash-Befehle“, die der Client beim Tippen von `/` anbietet
und die als eigenes Ereignis nur an den Bot gehen.

Vorschlag in zwei Stufen:

1. **Zuerst gar kein Befehlssystem.** Ein Bot liest Nachrichten und
   entscheidet selbst, worauf er reagiert. Üblich ist ein Präfix; die
   Bibliothek bietet `!` als Vorgabe an. Kostet am Server nichts.
2. **Danach angemeldete Befehle mit `/`:** Der Bot meldet nach dem
   Anmelden seine Befehle an (Name, kurze Beschreibung, höchstens 25).
   Der Server verteilt sie im Schnappschuss; der Client bietet sie beim
   Tippen von `/` an, mit Namen des Bots und Schild `BOT`. **Gesendet
   wird eine gewöhnliche, für alle sichtbare Nachricht** (`/würfel 2w6`),
   die der Bot wie jede andere liest. Es gibt kein verstecktes Ereignis
   nur an den Bot.

Warum sichtbar statt versteckt wie bei Discord: Es bleibt bei einem
Zustellweg und einem Nachrichtentyp (auch für Teil 7), jeder im Kanal
sieht, wer den Bot was gefragt hat, und der Server muss nichts
weiterleiten oder auf Antworten warten. Der Preis: keine Antworten, die
nur der Fragende sieht.

Befehlsnamen sind je Server eindeutig; meldet ein zweiter Bot einen
vergebenen Namen an, wird der abgelehnt. Ist ein Bot offline, bietet der
Client seine Befehle nicht an.

### Zusammenspiel mit dem, was es gibt oder gerade entsteht

- **Rollen mit Rang** (Protokoll 9, `store.rs` Abschnitt „moderation“):
  gelten unverändert. Ein Bot ist ein Mitglied mit Rang. Neu ist nur die
  eingebaute Rolle „Bot“ (Rang 0, `SEE_CHANNEL | WRITE | ATTACH`), die an
  die Stelle von „Mitglied“ tritt, und die Maske „was ein Bot nie darf“.
  Ein Moderator (Rang 500) kann jeden Bot ohne Zusatzrolle entfernen.
- **Sichtbarkeit je Kategorie und Kanal** (laut Auftrag gerade in Arbeit;
  ich habe dazu im Code noch nichts gefunden und beschreibe deshalb nur
  die Absicht): Ein Bot bekommt Zugang auf demselben Weg wie ein
  Mitglied, über eine Rolle oder als einzelnes Mitglied. Vorschlag
  (Entscheidung 4): Sobald es die Sichtbarkeit gibt, sieht ein neuer Bot
  **ab Werk keinen Kanal** und wird je Kategorie oder Kanal
  freigeschaltet. Dann stimmt auch die Hinweiszeile je Kanal genau. Bis
  dahin sieht ein Bot, was die Rolle „Bot“ serverweit öffnet. Die
  Hinweiszeile muss dieselbe Funktion benutzen, die über die Zustellung
  entscheidet (heute `store.rs::members_with` mit `text_rights`), nicht
  eine eigene Rechnung im Client.
- **Moderationslog** (`AuditEntry`): zwei neue Aktionen, „bot-add“ und
  „bot-remove“ (Ziel: Name des Bots, Detail: Fingerabdruck), dazu
  „bot-rename“. Aktionen eines Bots tragen die Marke am Handelnden; dafür
  bekommt der Eintrag ein Feld mehr, weil er heute nur den Namen des
  Augenblicks speichert.
- **Bann nach Schlüssel:** unverändert. `Ban.fingerprint` benennt auch
  einen Bot eindeutig. Die Bannliste zeigt das Schild `BOT`.
- **Einladungen:** Ein Bot-Zugang ist eine Einladung zweiter Art. Eine
  normale Einladung legt nie einen Bot an, ein Bot-Zugang nie ein
  Mitglied. `ListInvites` zeigt offene Bot-Zugänge mit Kennzeichnung.
- **Föderation (Teil 7):** Nachrichten heißen `(Ursprungsserver, ID)` und
  haben ein Mitglied des Ursprungsservers als Absender. Zwei Dinge sind
  dort zu klären und hier nur vorzumerken: Erstens muss die Marke `BOT`
  mit dem Absender über Servergrenzen reisen (als Teil dessen, was ein
  Server über sein Mitglied bezeugt), sonst erscheint der Bot von Server
  A auf Server B als Mensch. Zweitens liest ein Bot von Server A in einem
  geteilten Kanal auch, was Mitglieder von Server B schreiben; die
  Hinweiszeile auf B muss die Bots aller beteiligten Server zählen. Dass
  ein Bot ein Mitglied ist und kein eigener Absendertyp, hält beides
  einfach.

### Sicht des Entwicklers

Der Client-Kern kann schon alles, was ein Text-Bot braucht
(`Manager::prepare_join`, `join`, `text_send`, `text_history`,
`file_upload`, Ereignisse als `ClientEvent::Delta` mit dem `ServerMsg`
darin). Er ist aber für die App gebaut: Tresor mit Passphrase, mehrere
Server, Ereignisse über einen Rückruf. `sg-smoke` zeigt, wie viel
Drumherum das für ein kleines Programm ist.

Vorschlag: eine **kleine Bot-Bibliothek als Rust-Crate** über dem
Client-Kern (`apps/singularity-bot`, Mitglied des Workspace), die genau
einen Server, eine Identitätsdatei und einen Strom von Ereignissen
anbietet. Der kleinste nützliche Bot sähe so aus (vorgeschlagene
Schnittstelle, nichts davon existiert):

```rust
use singularity_bot::{Bot, Event};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // First start: SG_BOT_CODE registers the bot and writes bot.key.
    // Later starts: bot.key is enough.
    let mut bot = Bot::connect("wss://funk.example.org:8443/ws")
        .cert_sha256(std::env::var("SG_CERT")?)
        .identity_file("bot.key")
        .access_code(std::env::var("SG_BOT_CODE").ok())
        .await?;

    while let Some(ev) = bot.next().await {
        // Messages of other bots are not delivered unless asked for.
        if let Event::Message(m) = ev {
            if m.text.as_deref() == Some("!ping") {
                bot.reply(&m, "pong").await?;
            }
        }
    }
    Ok(())
}
```

Was die Bibliothek abnimmt: Schlüsselpaar erzeugen und speichern,
gepinntes Zertifikat, Anmelden, Wiederverbinden mit Wartezeit, Nachholen
verpasster Nachrichten nach einer Unterbrechung (über `MsgHistory` ab der
letzten gesehenen Nummer), die Zufallszahl je Nachricht gegen doppeltes
Senden, die Textgrenze (wartet, statt `limit` zu kassieren).

Die Identitätsdatei eines Bots liegt ohne Passphrase auf der Platte, mit
engen Dateirechten; ein Dienst kann beim Start niemanden nach einer
Passphrase fragen. Das ist eine bewusste Abweichung vom Tresor der App
und gehört in die Doku der Bibliothek.

**Andere Sprachen:** kein eigenes Node-Paket. Ein zweiter
Protokoll-Client in TypeScript müsste Signatur, Schlüsselerzeugung
(`Register` verlangt auch den ML-KEM-Schlüssel in voller Länge) und
Zertifikatsprüfung nachbauen und bei jeder Protokollversion mitziehen.
Stattdessen ein Programm **`sg-bot`** aus derselben Crate, das die
Verbindung hält und mit dem eigentlichen Bot über Standard-Ein- und
-Ausgabe spricht, eine JSON-Zeile je Ereignis und je Befehl:

```
← {"t":"message","channel":"…","id":"…","author":"…","bot":false,"text":"!ping"}
→ {"t":"send","channel":"…","reply_to":"…","text":"pong"}
```

Damit ist ein Bot in jeder Sprache ein Skript, das Zeilen liest und
schreibt. Ein Node-Paket wäre dann eine dünne Hülle um `sg-bot` und kann
später kommen oder von jemand anderem.

Weil das Protokoll genau passen muss, wird `sg-bot` mit jeder
Server-Version gebaut und liegt dem Server-Image bei (oder als Download
daneben). Ein Bot-Betreiber tauscht dann eine Datei, nicht seinen Code.

Als Beispiele in der Crate: der Ping-Bot, ein Würfel-Bot mit
angemeldetem Befehl, und der HTTP-Eingang aus der Empfehlung oben
(nimmt `POST` auf einem lokalen Port an und schreibt in einen Kanal).

### Aufbau im Code

- `crates/singularity-protocol`: `Member.bot`, `Member.added_by`
  (nur bei Bots gesetzt), `perm::MANAGE_BOTS` (Bit 20; `perm::ALL`
  wächst), `perm::BOT_NEVER` (die Maske), `ROLE_BOT`, `MAX_BOTS`,
  neue Befehle zum Ausstellen eines Bot-Zugangs und zum Umbenennen,
  neues Feld an `AuditEntry`. Später die Befehlsanmeldung. Keine
  `#[serde(default)]`, wie überall.
- `server/singularity`: `db.rs` (Schema 10: Spalten an `users` und
  `invites`, Rolle „Bot“, Feld am Log), `store.rs` (Anlegen als Bot,
  Maske in `perms_of`, Namensregel, Obergrenze, Logzeilen),
  `ws.rs` (`register` unterscheidet die Einladungsart; Ablehnen von
  `ClaimOwner`, `SetName`, `VoiceJoin`, `VoiceTargetSet`,
  `VoiceCommander`, `MsgSearch` für Bots).
- `apps/singularity-client`: nichts außer dem neuen Feld; in
  `voice/core.rs` die Regel „kein Flüsterschlüssel an einen Bot“.
- `apps/singularity-bot` (neu): Bibliothek, `sg-bot`, Beispiele.
- `apps/companion/src-tauri`: `sg_bot_*`-Befehle (Zugang ausstellen,
  umbenennen) mit Prüfung an der IPC-Grenze.
- `apps/companion/src/singularity`: Schild `BOT`, Seite „Bots“, Dialog
  „Bot hinzufügen“, Hinweiszeile, später die Befehlsvorschläge. Reine
  Logik (wer liest diesen Kanal mit, Klartext der Rechte) nach
  `src/lib/`.

### Tests

- Server gegen echten Client im Prozess, wie bisher: Bot-Zugang legt
  einen Bot an und nur einmal; normale Einladung legt nie einen Bot an;
  jede Zeile aus „Was ein Bot nie darf“ als eigener Test, auch mit einer
  Rolle, die das Recht hält; Rangregel für Bot als Handelnden und als
  Ziel; Bann eines Bots sperrt seinen Schlüssel auch für einen neuen
  Bot-Zugang.
- Sprachkern: Ein Bot in einer Flüsterliste wird zurückgehalten.
- `e2e/bots.sh`: Server, ein kopfloses Mitglied und der Ping-Bot in
  eigenen Containern; Mitglied schreibt `!ping`, liest `pong`; Server
  startet neu, der Bot ist wieder da und holt nach; der Bot wird
  gebannt und kommt nicht mehr hinein.

## Lieferungen

Kleinste zuerst. „Größe“ im Vergleich zu dem, was schon gebaut ist.

| # | Lieferung | Protokoll | Schema | Server | Client-Kern | UI | Größe |
| --- | --- | --- | --- | --- | --- | --- | --- |
| B1 | **Bot als markiertes Mitglied:** Bot-Zugang, Marke, Rolle „Bot“, Recht `MANAGE_BOTS`, die Nie-Liste (Funk gesperrt, Stufe F0), Logzeilen, Seite „Bots“, Schild überall, Hinweiszeilen | 11 | 10 | Anmeldeweg, Maske, Ablehnungen | neues Feld, Flüster-Regel im Sprachkern | Schild, Seite, Dialog, Hinweiszeilen | mittel, etwa wie „Rollen und Moderation“ ohne Verschieben im Funk |
| B2 | **Bot-Bibliothek:** Crate `apps/singularity-bot`, `sg-bot`, drei Beispiele, `e2e/bots.sh`, Entwickler-Doku | – | – | – | neue Crate über `Manager` | – | klein bis mittel; `sg-smoke` ist die Vorlage |
| B3 | **Befehle mit `/`:** Anmeldung, Verteilung im Schnappschuss, Vorschläge beim Tippen | 12 | – (Befehle leben mit der Verbindung) | Annahme, Eindeutigkeit, Verteilung | Bibliothek meldet an | Vorschlagsliste | klein |
| B4 | **Bots je Kanal freischalten:** neuer Bot sieht ab Werk nichts; Hinweiszeile je Kanal genau | folgt der Sichtbarkeit | folgt der Sichtbarkeit | Vorgabe für Bots | – | Auswahl im Dialog „Bot hinzufügen“ | klein, **setzt die Sichtbarkeit je Kanal voraus** |
| B5 | **Funk, nur senden (F1):** nur nach eigener Entscheidung und eigenem Entwurf | eigene | – | `voice.rs`, `voice_udp.rs` | Sprachkern, Bibliothek mit Opus-Eingang | Besetzung mit `BOT` | groß |

B1 ist für sich sinnvoll: Danach sind Bots sichtbar und begrenzt, und
wer will, schreibt einen gegen den Client-Kern wie `sg-smoke`. B2 macht
es bequem. B1 vor B2, damit es nie eine veröffentlichte Bibliothek gibt,
die unmarkierte Bots baut.

Wie bei jeder Protokollversion verbindet sich nach B1 kein älterer Client
mehr; der Testserver und die App-Builds in `test-build/` gehen zusammen
hoch.

## Bekannte Grenzen

- **Ein Programm ohne Marke ist nicht zu verhindern.** Wer eine normale
  Einladung hat, kann ein Programm als Mitglied anmelden. Dagegen gibt es
  nur die Regeln des Servers und einen Kick. Die Hinweiszeile sagt
  deshalb „lesen Bots mit“ und nie „hier liest kein Bot mit“.
- Ein Bot kann alles weitergeben, was er liest. Löschen auf dem Server
  holt nichts zurück, was ein Bot schon abgeholt hat.
- Ein Bot sieht Mitgliederliste, Online-Status und Funkbesetzung des
  ganzen Servers, auch wenn er nur einen Kanal lesen darf. Das zu
  ändern hieße, den Schnappschuss je Empfänger zu filtern; das gehört zur
  Sichtbarkeits-Arbeit, nicht hierher.
- Die Marke `BOT` kommt vom Server. Ein böswilliger Betreiber kann sie
  weglassen oder falsch setzen, so wie er schon ein Geistmitglied
  einschleusen kann (Dach-Entwurf, „Bekannte Grenze“).
- Jede neue Protokollversion sperrt Bots aus, bis ihr `sg-bot` oder ihre
  Crate neu gebaut ist.
- Die Identitätsdatei eines Bots liegt unverschlüsselt auf dessen
  Rechner. Wer sie kopiert, ist der Bot, bis er gebannt wird.
- Keine Antworten, die nur der Fragende sieht; keine Knöpfe.

## Entscheidungen für dich

Nur die Fragen, die den Bau ändern. Jede mit Empfehlung.

1. **Modell: Bot als Mitglied (A) oder eigene HTTP-Schnittstelle mit
   Token (B)?** Empfehlung: **A.** Alle Rechte-, Rang- und Bannregeln
   gelten ohne zweite Umsetzung, und der Server hält kein Geheimnis.
2. **Bots im Funk: F0 (gar nicht), F1 (nur senden) oder F2 (auch
   hören)?** Empfehlung: **F0 jetzt, F1 später als eigener Entwurf, F2
   nie.** Ein hörender Bot ist eine Aufnahmefunktion durch Dritte, und
   das Produkt verspricht „no recording“.
3. **Wer darf Bots hinzufügen: nur der Besitzer, oder ab Werk auch
   „Admin“?** Empfehlung: **Besitzer und Admin**, als eigenes Recht
   `MANAGE_BOTS`, das Moderatoren nicht haben. Einen Bot hinzufügen heißt
   einem Dritten Lesezugriff geben; das wiegt schwerer als ein Kick.
4. **Was sieht ein neuer Bot ab Werk: alles, was Mitglieder sehen, oder
   nichts, bis er je Kanal freigeschaltet wird?** Empfehlung: **nichts,
   sobald es die Sichtbarkeit je Kanal gibt** (B4); bis dahin, was die
   Rolle „Bot“ öffnet. So ist „welcher Bot liest hier mit“ eine bewusste
   Auswahl statt einer Nebenwirkung.
5. **Darf ein Bot älteren Verlauf lesen, oder nur, was nach seinem
   Beitritt geschrieben wird?** Empfehlung: **Verlauf ja, Suche nein.**
   Ohne Verlauf kann ein Bot nach einer Unterbrechung nichts nachholen;
   eine Grenze „ab Beitritt“ wäre zusätzlicher Zustand je Bot und Kanal.
   Der Hinweis sagt es ausdrücklich („auch den älteren“).
6. **Befehle: nur Präfix nach Absprache, oder angemeldete `/`-Befehle mit
   Vorschlägen im Client?** Empfehlung: **beides nacheinander (B3 nach
   B2), und `/`-Befehle als sichtbare, gewöhnliche Nachrichten.** Ein
   Zustellweg, nichts Verstecktes im Kanal.
7. **Andere Sprachen: eigenes Node-Paket oder `sg-bot` mit JSON-Zeilen?**
   Empfehlung: **`sg-bot`.** Ein zweiter Protokoll-Client müsste bei
   jeder Protokollversion nachgebaut werden; `sg-bot` wird mit dem Server
   gebaut.
8. **Grenzen für Bots: wie Mitglieder, oder höher?** Empfehlung: **wie
   Mitglieder**, dazu höchstens 25 Bots je Server. Höhere Grenzen lassen
   sich später je Bot vergeben, niedrigere nach einem Missbrauch nicht
   mehr ohne Ärger.
9. **Reihenfolge:** Empfehlung: **B1, B2, B3; B4 sobald die Sichtbarkeit
   je Kanal fertig ist; B5 nur nach Entscheidung 2.** Falls die
   Sichtbarkeit ohnehin in den nächsten Tagen kommt, B1 erst danach
   bauen und B4 hineinziehen; das spart eine Protokollversion.

## Dem Erbauer überlassen

- Die genaue Form des Bot-Zugangs (eigene Spalte an `invites` oder
  eigene Tabelle) und ob der Hinzufügende vorab einen erwarteten
  Fingerabdruck angeben kann.
- Ob die Maske `BOT_NEVER` in `store.rs::perms_of` sitzt oder beim
  Vergeben von Rollen greift (oder beides); entscheidend ist, dass ein
  Test je Verbot besteht.
- Wo `sg-bot` ausgeliefert wird (im Server-Image, als Release-Anhang).
- Das Format der Identitätsdatei eines Bots.
- Wie der Client „neuer Bot auf diesem Server“ einmalig anzeigt.
