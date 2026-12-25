# SubraumSingularity — Aufnahme neuer Mitglieder: Regeln, Interessen, Willkommen

Stand: 2026-12-25 · Status: **Alle Fragen entschieden (2026-12-25), nichts
gebaut.** Der Text ist am 2026-12-25 an die Entscheidungen angeglichen
worden. Plan: `docs/superpowers/plans/2026-12-26-singularity-onboarding.md`.

Dach-Entwurf: `2026-12-21-singularity-overview-design.md`. Dieser Entwurf
baut auf der Sichtbarkeit von Kategorien und Kanälen auf
(`2026-12-25-singularity-sichtbarkeit-design.md`, Eintrag B1 der
Anforderungsliste, fertig seit 2026-12-25 als Protokoll 12 und Schema 11)
und ändert an ihr nichts außer einer Stelle, die unten ausdrücklich benannt
ist.

In der Anforderungsliste (`docs/superpowers/plans/2026-12-25-anforderungen.md`)
ist das der Eintrag B9.

**Was ich gelesen habe und was nicht.** Gelesen: `CLAUDE.md`, der
Dach-Entwurf, Entwurf und Plan der Sichtbarkeit, die Anforderungsliste,
`crates/singularity-protocol/src/lib.rs` (Rechte, Rollen, `Member`,
`Snapshot`, `ClientMsg`, `ServerMsg`), in `server/singularity/src/store.rs`
die Abschnitte „members“, „server password“ und „moderation“ sowie
`may_text` und `members_with`, in `ws.rs` `handshake`, `register`,
`session`, den Anfang von `moderate`, `refresh_voice_perms` und
`voice_join`, die Migrationen 0001, 0009 und 0010, und `set_perms` in
`voice.rs`. Nur überflogen (Überschriften, Texte, Aufrufe): der
Text-Entwurf von Teil 4, der Bot-Entwurf, `AddServerDialog.tsx`,
`Moderation.tsx`, `ServerMenu.tsx`, `src/lib/moderation.ts`. Nicht gelesen:
`hub.rs`, `voice_targets.rs` über eine Suche hinaus, `src/lib/markdown.ts`,
`sg-smoke`. Wo eine Aussage darauf beruht, steht es dabei.

## Entschieden (Torsten, 2026-12-25, per Dialog)

Diese Punkte gelten und gehen dem Rest dieses Entwurfs vor.

1. **Reihenfolge:** erst Interessen und frei wählbare Rollen, dann Regeln.
   Gemeint ist die Reihenfolge der Lieferungen (A1 vor A2), nicht die der
   Bildschirme: Auf dem Bildschirm stehen die Regeln vor den Fragen.
2. **Vor der Zustimmung** sieht ein neues Mitglied nichts außer den Regeln.
   Kein Mitlesen.
3. **Geänderte Regeln:** Bestehende Mitglieder können erneut zustimmen
   müssen, mit Frist (Vorgabe 14 Tage, einstellbar).
4. **Wer nie zustimmt,** wird nach einer Frist automatisch entfernt (Vorgabe
   7 Tage, einstellbar, 0 = nie).
5. **Frei wählbar sind nur harmlose Rollen:** ohne Rang und nur mit den
   Grundrechten.
6. **Eigenes neues Recht** zum Einrichten von Regeln, Fragen und wählbaren
   Rollen („Einstieg verwalten“), getrennt vergebbar. Abweichend von der
   Empfehlung „vorhandene Rechte“. Zu klären im Plan: Das Markieren einer
   Rolle als frei wählbar bleibt an die Rangregel gebunden (nur Rollen unter
   dem eigenen Rang), auch für Inhaber des neuen Rechts.
7. **Gelöschte Antwort:** Mitglieder behalten die Rolle.
8. **Nachweis der Zustimmung wird aufbewahrt**, auch nach Austritt, Kick
   oder Bann. Abweichend von der Empfehlung „löschen“. Kein Eintrag im
   Moderationsprotokoll. Zu klären im Plan: wer den Nachweis einsehen darf,
   wie lange er bleibt, und dass er zu einem Schlüssel gehört, nicht zu
   einem Namen. Das sind gespeicherte Personendaten über frühere Mitglieder;
   die Datenschutzerklärung des Betreibers muss das nennen.

Nicht gefragt und nach der Empfehlung des Entwurfs gesetzt: „wartend“ ist
eine Marke am Mitglied, keine Rolle „Neu“.

### Im Plan gesetzt (nicht von Torsten entschieden)

**Stand 2026-12-25 abends (Torsten, per Dialog):** Wartende sehen wirklich nichts, auch keine Mitgliederliste. „Frei wählbar“ braucht das neue Recht und höheren Rang, nicht „Rollen verwalten“. Der Nachweis der Zustimmung wird **ein Jahr nach dem Austritt gelöscht** (nicht dauerhaft aufbewahrt); sichtbar für das Mitglied selbst und für wer das Moderationsprotokoll lesen darf. Der feste Satz lautet deshalb: „Der Server merkt sich, dass und wann du zugestimmt hast, und bewahrt das noch ein Jahr auf, nachdem du ihn verlassen hast.“ Wo dieser Entwurf noch „ohne Ablauf“ sagt, gilt das nicht mehr.

Die Entscheidungen 2, 6 und 8 lassen Dinge offen, ohne die sich kein Plan
schreiben lässt. Der Plan setzt sie so; jede Zeile lässt sich ändern, bevor
die betreffende Aufgabe gebaut wird.

- **Zu 2, Mitgliederliste:** „Nichts außer den Regeln“ ist wörtlich
  genommen. Ein Wartender bekommt auch die Mitgliederliste, die Rollen und
  die Anwesenheit nicht. Der frühere Text dieses Entwurfs ließ ihm die
  Mitgliederliste; das widersprach der Entscheidung. Die anderen sehen den
  Wartenden weiterhin, mit dem Schild `NEU`.
- **Zu 6, wer markiert:** Die Marke „frei wählbar“ setzt und nimmt, wer
  „Einstieg verwalten“ hält und im Rang über der Rolle steht. „Rollen
  verwalten“ braucht es dafür nicht (sonst wäre das neue Recht nicht
  getrennt vergebbar). Rollen anlegen und ändern bleibt bei „Rollen
  verwalten“.
- **Zu 8, wer den Nachweis sieht:** das Mitglied seinen eigenen; wer das
  Moderationsprotokoll lesen darf (`VIEW_AUDIT`), den jedes Mitglieds und,
  über den Fingerabdruck, den eines früheren Mitglieds.
- **Zu 8, wie lange:** ohne Ablauf, bis der Betreiber die Datenbank löscht.
  Eine einstellbare Aufbewahrungsfrist ist nicht geplant und ließe sich
  ohne Protokolländerung nachrüsten.
- **Zu 8, Schlüssel statt Name:** Ein Nachweis nennt den Signaturschlüssel
  und den Fingerabdruck, keinen Namen und keine Kennung des Mitglieds.

## Anforderung (Torsten, 2026-12-25)

„Regeln akzeptieren -> weitere Rechte etc. / Interessen wählen ->
automatische Rollenzuweisung etc. / Das alles konfigurierbar von den
Singularity Admins.“

Gemeint ist, was Discord für Community-Server „Onboarding“ nennt.

## Begriffe in diesem Dokument

- **Aufnahme:** das Ganze, also Regeln, Interessen und Willkommen. So heißt
  auch der Menüpunkt.
- **Wartend:** ein Mitglied, das registriert ist, aber die Aufnahme noch
  nicht abgeschlossen hat. Discord nennt das „pending“.
- **Frei wählbare Rolle:** eine Rolle, die sich ein Mitglied selbst geben
  und nehmen darf.
- **Rang:** die Zahl an jeder Rolle, die festlegt, wer über wem steht
  (`Role.rank`; Mitglied 0, Moderator 500, Admin 900, Besitzer 1000).
- **Sichtbarkeit:** die Freigabe einer Kategorie oder eines Kanals für
  bestimmte Rollen und Mitglieder (B1).

## Wie Discord es macht

Woher das stammt: Ich habe drei Dinge online nachgesehen (siehe „Online
geprüft“ unten). Alles andere ist **aus dem Gedächtnis** und kann sich
geändert haben; diese Stellen sind mit (G) markiert.

### Die Bausteine

1. **Community-Server.** Ein Schalter in den Servereinstellungen. Erst
   danach gibt es Regel-Abfrage, Onboarding und Willkommensbildschirm. Er
   verlangt einen Regelkanal und einen Kanal für Mitteilungen von Discord
   (G).
2. **Regel-Abfrage** („Rules Screening“, früher „Membership Screening“).
   Der Admin schreibt eine Liste von Regeln. Wer beitritt, ist zunächst
   „pending“: Er ist Mitglied und sieht die Kanäle, die jeder sieht, kann
   mitlesen (G), aber nicht schreiben, nicht reagieren und anderen
   Mitgliedern keine Direktnachricht schicken (geprüft). Unten im Fenster
   steht eine Leiste mit einem Knopf; dahinter die Regeln mit einem Haken
   „Ich habe gelesen und stimme zu“ (G). Mit der Zustimmung fällt die
   Marke „pending“ (geprüft). Wer schon Mitglied war, als die Abfrage
   eingeschaltet wurde, wird nicht gefragt, und wer zugestimmt hat, wird
   bei geänderten Regeln nicht erneut gefragt (G; ein Beitrag im
   Hilfeforum mit genau dieser Beschwerde stützt den ersten Teil). Discord
   merkt sich nicht sichtbar, welcher Fassung jemand zugestimmt hat (G).
3. **Onboarding.** Drei Teile:
   - *Standardkanäle:* Kanäle, die jedes neue Mitglied sofort hat. Discord
     verlangt mindestens 7, davon mindestens 5 beschreibbar für alle
     (geprüft).
   - *Fragen:* Der Admin legt Fragen an, jede mit Antworten. Je Frage:
     Einfach- oder Mehrfachauswahl, Pflicht oder freiwillig, und ob sie
     beim Beitritt gestellt wird oder nur später auf der Seite „Kanäle &
     Rollen“ steht (geprüft; die Felder heißen `single_select`,
     `required`, `in_onboarding`). Jede Antwort hat Titel, Beschreibung,
     Emoji und trägt eine Liste von Rollen und eine Liste von Kanälen
     (geprüft). Wer die Antwort wählt, bekommt die Rollen und wird in die
     Kanäle aufgenommen.
   - *Kanäle & Rollen:* eine feste Seite oben in der Kanalliste. Dort
     stehen alle Fragen noch einmal, und jedes Mitglied kann seine Wahl
     jederzeit ändern (geprüft, dass es die Seite gibt; Aussehen G).
   Einrichten darf Onboarding nur, wer **sowohl** „Server verwalten“
   **als auch** „Rollen verwalten“ hält (geprüft).
4. **Willkommensbildschirm.** Ein kurzer Text und bis zu 5 empfohlene
   Kanäle mit je einer Zeile Beschreibung (geprüft). Seit Onboarding
   spielt er kaum noch eine Rolle (G).
5. **Verifizierungsstufen.** Fünf Stufen, die vor dem ersten Schreiben
   gelten: keine; bestätigte E-Mail; länger als 5 Minuten bei Discord
   angemeldet; länger als 10 Minuten Mitglied des Servers; bestätigte
   Telefonnummer (geprüft). Wer eine Rolle hat, ist davon ausgenommen (G).
6. **Rollen, die Kanäle freischalten.** Das alles wirkt nur, weil Kanäle
   an Rollen hängen: Eine Kategorie ist für „alle“ unsichtbar und für die
   Rolle „WoW“ sichtbar. Die Antwort „Ich spiele WoW“ gibt die Rolle, die
   Rolle öffnet die Kategorie.
7. **Reaktionsrollen.** Die ältere Selbstbau-Form: Ein Bot schreibt eine
   Nachricht, und wer mit einem bestimmten Emoji reagiert, bekommt vom Bot
   eine Rolle. Auch die Regel-Zustimmung wurde früher so gebaut („reagiere
   mit dem Haken, dann bekommst du die Rolle Verifiziert“) (G).

Eine bekannte Schwäche bei Discord: Gibt ein Bot neuen Mitgliedern sofort
eine Rolle, fällt die Regel-Abfrage für sie aus (so steht es in einer
Antwort im Hilfeforum; nicht in der offiziellen Doku). Diese Lücke soll es
hier nicht geben, siehe „Regeln“ unten.

### Was davon übernommen wird, und was nicht

| Discord | hier | Grund |
| --- | --- | --- |
| Regeln, Zustimmung, „pending“ | **ja** | Kern der Anforderung |
| Fragen mit Antworten, die Rollen geben | **ja** | Kern der Anforderung |
| Seite „Kanäle & Rollen“ zum späteren Ändern | **ja** | ohne sie ist die Wahl endgültig |
| Einfach/Mehrfach, Pflicht, „beim Beitritt fragen“ | **ja** | klein, und genau die drei Schalter, die Admins kennen |
| Zwei Rechte nötig, um es einzurichten | **nein, ein eigenes neues Recht** „Einstieg verwalten“ (Entscheidung 6) | siehe „Frei wählbare Rollen“ |
| Antworten, die direkt Kanäle geben | **nein** | Es gäbe dann zwei Wege zu einem Kanal. Hier führt genau ein Weg: Antwort gibt Rolle, Rolle steht in der Sichtbarkeit des Kanals |
| Standardkanäle, Mindestzahlen | **nein** | Bei uns sieht jeder alle Kanäle, die für alle sichtbar sind; es gibt keine Kanalliste zum Abonnieren |
| Verifizierungsstufen | **nein** | Es gibt keine Konten, keine E-Mail, keine Telefonnummer (Anti-Ziel im Dach-Entwurf). Unser Gegenstück sind Einladung, Serverpasswort und die Bremse je Adresse |
| Willkommensbildschirm mit Kanalkacheln | **klein**: ein Text und ein Startkanal | mehr braucht es nicht |
| Emoji je Antwort, Bilder, „Server Guide“ mit Aufgaben | **nein** | Schmuck; passt nicht zu „darf nicht wie Discord aussehen“ |
| Fassung der Regeln merken, erneut fragen | **ja, über Discord hinaus** | du betreibst den Server selbst und brauchst im Streitfall den Nachweis |
| Reaktionsrollen | **nein** | Es gibt keine Reaktionen (Nicht-Ziel in Teil 4), und die eingebaute Form ist sicherer |

### TeamSpeak und Matrix zum Vergleich (alles aus dem Gedächtnis)

- **TeamSpeak** kennt keinen Aufnahme-Ablauf. Neue landen in der
  Servergruppe „Guest“ im Standardkanal; ein Admin hebt sie von Hand in
  eine höhere Gruppe. Es gibt eine Willkommensnachricht des Servers und
  **Berechtigungsschlüssel**: ein Code, der beim Einlösen eine bestimmte
  Gruppe gibt. Regeln akzeptieren und Rollen wählen machen dort Bots oder
  Admins. Der Berechtigungsschlüssel ist eine Idee, die auch hier passen
  würde („Einladung, die eine Rolle mitbringt“); sie ist nicht Teil dieses
  Entwurfs, siehe „Nicht-Ziele“.
- **Matrix/Element** hat keine Rollen, sondern Zahlen je Raum
  („power levels“), und keinen Regel-Schritt im Raum. Räume haben
  Beitrittsregeln (offen, nur auf Einladung, anklopfen, „nur Mitglieder
  des Space“), und ein Space schlägt Räume vor. Am nächsten kommt unserer
  Regel-Zustimmung eine Funktion des Synapse-Servers: Der Betreiber
  hinterlegt Nutzungsbedingungen mit einer **Versionsnummer**, und wer der
  aktuellen Fassung nicht zugestimmt hat, kann nichts senden. Das ist das
  Vorbild für „Fassung merken, erneut fragen“.

### Online geprüft

- Suche auf `support.discord.com` zu „Community Onboarding FAQ“ und zu
  „Rules Screening FAQ“ (nur die Trefferauszüge; die beiden Hilfeseiten
  selbst ließen sich nicht abrufen, HTTP 403).
- Die Entwickler-Dokumentation `docs.discord.com/developers/resources/guild`
  (abgerufen): Aufbau von Onboarding, Fragen und Antworten, die
  Mindestzahlen, der Willkommensbildschirm, das Feld `pending`, die
  Verifizierungsstufen, die nötigen Rechte.

## Absicht

Wer „Einstieg verwalten“ hält, kann einstellen, dass neue Mitglieder erst die Regeln lesen und
ihnen zustimmen müssen, bevor sie etwas sehen, schreiben oder sprechen. Er
kann Fragen stellen („Was spielst du?“), deren Antworten Rollen geben, und
diese Rollen öffnen über die Sichtbarkeit die passenden Kategorien. Jedes
Mitglied kann seine Wahl später ändern. Alles wird in der App eingestellt.

## Ziele

1. Regeln als Text, vom Admin geschrieben, mit Fassungsnummer. Der Server
   setzt die Sperre durch, nicht die App.
2. Der Server merkt sich, wer welcher Fassung wann zugestimmt hat.
3. Fragen mit Antworten, die Rollen geben, ohne dass ein Admin jedes
   Mitglied von Hand einsortieren muss.
4. Ein Mitglied kann sich nie selbst ein Recht geben, das mit Moderation
   oder Verwaltung zu tun hat, und nie einen Rang über „Mitglied“.
5. Ein Server, der das nicht benutzt, verhält sich wie heute.

## Nicht-Ziele

- Keine Verifizierung über E-Mail, Telefon oder ein Rätsel („Captcha“).
  Wer das will, baut es später als Bot.
- Keine Bewerbung mit Freitext, die ein Moderator annimmt oder ablehnt.
- Keine Einladung, die Rollen mitbringt (TeamSpeaks Berechtigungsschlüssel).
  Naheliegend und klein, aber ein eigener, sicherheitsrelevanter Weg zu
  Rollen; gehört als eigener Eintrag in die Anforderungsliste.
- Keine Rechte je Kanal. Die Sichtbarkeit kennt nur „sehen“ (Punkt 3a
  dort); daran ändert sich nichts.
- Keine automatische Begrüßungsnachricht im Kanal („X ist da“). Das kann
  ein Bot.

## Anti-Ziele

- Eine Sperre, die nur die App zeigt. Ein eigener Client, der die
  Bildschirme überspringt, darf nichts gewinnen.
- Ein Weg, auf dem sich ein Mitglied selbst zu einem Moderationsrecht,
  einem Verwaltungsrecht oder einem höheren Rang verhilft.
- Ein zweiter Weg zu einem Kanal neben der Sichtbarkeit.
- Ein Nachweis der Zustimmung, der mehr speichert als nötig (keine
  Adresse, kein Gerät).

## Teil 1: Die Regeln

### Was ein neues Mitglied vor der Zustimmung ist

Zwei Modelle standen zur Wahl.

**(a) Eine eingebaute Rolle „Neu“ statt „Mitglied“.** Wer sich
registriert, bekommt „Neu“ mit wenigen Rechten; mit der Zustimmung wird
sie gegen „Mitglied“ getauscht. Vorteil: Rechte kommen weiter nur aus
Rollen, und was „Neu“ darf, stünde im vorhandenen Rollen-Editor. Nachteile:

- Die Sperre hat ein Loch. Rechte sind heute die Summe aller Rollen
  (`store.rs::perms_of` verodert sie). Gibt jemand dem Neuen eine weitere
  Rolle (ein Moderator von Hand, später ein Bot, oder die Interessen aus
  Teil 2), dann darf der Neue, was diese Rolle darf, ohne zugestimmt zu
  haben. Das ist genau die Discord-Lücke von oben.
- „Alle müssen den neuen Regeln zustimmen“ ginge nur, indem man
  bestehenden Mitgliedern ihre Rollen wegnimmt, irgendwo aufhebt und
  später zurückgibt.
- Jede Stelle, die Rollen schreibt (`register_user`, `set_member_roles`,
  `claim_owner`, `transfer_owner`, später Bots), müsste die Regel „wer neu
  ist, hat nur die Rolle Neu“ einhalten. Eine vergessene Stelle ist ein
  Loch.

**(b) Eine Marke am Mitglied, die seine Rechte ausblendet.** Das Mitglied
hat von Anfang an seine Rollen (mindestens „Mitglied“), dazu die Marke
„wartend“. Solange sie gesetzt ist, zählt keine seiner Rollen: Rechte 0,
Rang 0.

**Empfehlung: (b).** Die Rollen bleiben, wie sie sind; die Marke wird beim
Lesen der Rechte angewandt. Damit ist die Sperre dicht, egal wer dem
Mitglied welche Rolle gibt, und „erneut zustimmen“ ist dasselbe wie „neu“:
Marke setzen, Rollen nicht anfassen. Der Preis: Rechte kommen nicht mehr
allein aus Rollen. Das betrifft wenige, bekannte Stellen:

- im Server `perms_of`, `members_with` (rechnet Rechte ein zweites Mal
  selbst aus) und `rank_of_user` in `store.rs`, dazu `store.rs::load_view`,
  das für die Sichtbarkeit aus B1 die Rollen und „Kanäle verwalten“ je
  Mitglied ein drittes Mal selbst liest;
- im Protokoll `Snapshot::perms_of` und `Snapshot::rank_of`, damit die App
  dasselbe rechnet wie der Server;
- in der App `src/lib/moderation.ts` (was angeboten wird).

Der Bot-Entwurf sieht für „was ein Bot nie darf“ dieselbe Technik vor
(eine Maske über den Rechten, dort, wo Rechte gelesen werden). Beides
sollte dieselbe Stelle benutzen.

### Was ein Wartender darf und sieht

In der ersten Lieferung: **nichts außer der Aufnahme selbst.**

| Bereich | für Wartende |
| --- | --- |
| Kanäle, Kategorien | keine. Der Wartende steht nicht in der Sicht (`view.rs::Visibility`), die B1 gebaut hat; damit sieht er keinen Kanal und bekommt kein Ereignis dazu. `SEE_CHANNEL` allein würde das nicht leisten: Es sperrt im Code nur Text und Textstände, nicht den Baum |
| Text, Verlauf, Suche, Dateien | nichts; alle prüfen Rechte über `perms_of` |
| Funk betreten | nein (`voice_join` verlangt `JOIN`) |
| Flüstern senden oder empfangen | nein. Beides setzt eine Funksitzung voraus (Empfänger sind Leute, die im Funk stehen; so lese ich die Tests in `voice_targets.rs`, die Datei habe ich nicht ganz gelesen) |
| Mitgliederliste, Rollen, Anwesenheit | **nein** (Entscheidung 2). Sein Schnappschuss enthält nur ihn selbst. Mitglieder-, Rollen- und Anwesenheits-Ereignisse gehen heute an alle (`Hub::broadcast`, `hub::for_everyone`); eine wartende Verbindung wird davon ausgenommen. Mit der Aufnahme bekommt er den vollen Stand in einem Stück |
| Eigener Name ändern, Server verlassen, Besitzer-Code eingeben | ja |
| Regeln und Fragen lesen, zustimmen, Antworten wählen | ja, das ist der Zweck |

Zusätzlich zur Rechte-Marke lässt der Server für eine wartende Verbindung
nur eine kurze feste Liste von Befehlen zu (anmelden, Ping, Name,
Verlassen, Besitzer-Code, die Befehle der Aufnahme). Grund: Nicht jeder
Befehl prüft ein Recht (`SetWhisperBlock` zum Beispiel), und ein künftiger
Befehl ohne Rechteprüfung wäre sonst für Wartende offen.

Für die anderen ist ein Wartender in der Mitgliederliste sichtbar, mit dem
Schild `NEU`, in einer eigenen Gruppe am Ende. Moderatoren können ihn
entfernen oder bannen wie jedes Mitglied: Er hat Rang 0, die Rangregel
(`store.rs::above`) braucht keine Ausnahme.

**Mitlesen vor der Zustimmung** (wie bei Discord) wird nicht gebaut
(Entscheidung 2).

### Zusammenspiel mit dem, was es gibt

- **Einladung und Serverpasswort** bleiben davor und unverändert
  (`ws.rs::register`: erst die Einladung, dann das Passwort, dann die
  Signatur). Die Regeln kommen danach. Folge: Die Einladung ist
  verbraucht, bevor jemand zugestimmt hat, und wer nie zustimmt, bleibt
  als Wartender stehen. Dafür gibt es das Aufräumen (unten).
- **Rangregel.** Ein Wartender hat Rang 0 und keine Rechte, auch wenn er
  die Rolle „Admin“ gespeichert hat. Ihm Rollen zu geben ist erlaubt
  (`SetMemberRoles`, mit der heutigen Prüfung); sie wirken ab der
  Zustimmung.
- **Besitzer.** Wer die Besitzer-Rolle hält, wartet nie. Sonst könnte sich
  ein Besitzer mit einer neuen Fassung selbst aussperren. `ClaimOwner` und
  `TransferOwner` nehmen dem neuen Besitzer die Marke.
- **Wer die Regeln veröffentlicht,** gilt als jemand, der dieser Fassung
  zugestimmt hat.
- **Stummschaltung durch Moderatoren, Bann, Sperre der Adresse:**
  unverändert. Ein gebannter Schlüssel und eine gesperrte Adresse werden
  wie heute bei `Register` und `Login` abgewiesen, lange vor den Regeln.
- **Sichtbarkeit.** Die eine Stelle, an der sich dieser Entwurf in B1
  einhängt: Die Funktion „sieht dieses Mitglied diesen Kanal“ bekommt die
  Marke als Vorbedingung, genau wie heute `SEE_CHANNEL`. An der Regel
  selbst (nur Erlaubnisse, Kanal schlägt Kategorie, Verwalter sehen alles)
  ändert sich nichts. Auch wer „Kanäle verwalten“ hält, sieht als
  Wartender nichts.
- **Wechsel der Sicht.** Wird ein Mitglied wartend oder ist es nicht mehr
  wartend, ändert sich, was es sieht. B1 baut dafür den Abgleich („für
  jeden neu sichtbaren Kanal ein ‚angelegt‘, für jeden verlorenen ein
  ‚gelöscht‘“). Die Aufnahme ist ein weiterer Auslöser dieses Abgleichs,
  kein zweiter Mechanismus.
- **Funk.** Verliert heute jemand das Recht `JOIN`, während er im Kanal
  steht, bleibt er drin: `voice.rs::set_perms` frischt nur Sprechen,
  Kanal-Flüstern und Kommandant auf. Wird ein Mitglied wartend (nur beim
  erneuten Zustimmen möglich), muss der Server seine Funksitzung
  ausdrücklich beenden, so wie B1 es für „keinen Zugang mehr“ baut.

### Was genau akzeptiert wird

- **Ein Text,** den die Admins schreiben. Markdown, dargestellt mit dem
  vorhandenen sicheren Darsteller für Nachrichten (`src/lib/markdown.ts`:
  kein HTML, keine Bilder, Links nur über `open_link` in den
  Systembrowser; Regeln aus `CLAUDE.md`, die Datei selbst habe ich nicht
  gelesen). Höchstens 8000 Zeichen.
- **Mit Fassungsnummer.** Jede Veröffentlichung ist eine neue Fassung
  (1, 2, 3 …). Der Server hebt jede Fassung auf, damit der Nachweis „hat
  Fassung 2 zugestimmt“ auf einen Text zeigt, den es noch gibt.
- **Zustimmen nennt die Fassung.** Der Befehl trägt die Nummer, die das
  Mitglied gelesen hat. Ist inzwischen eine neuere veröffentlicht, lehnt
  der Server ab, und die App zeigt den neuen Text.

### Geänderte Regeln und bestehende Mitglieder

Beim Veröffentlichen einer Fassung wählt der Admin eine von drei
Möglichkeiten:

1. **„Gilt für neue Mitglieder“** (Vorgabe). Wer schon zugestimmt hat oder
   schon Mitglied war, wird nicht gefragt. Für Tippfehler und Ergänzungen.
2. **„Alle fragen, mit Frist“.** Alle bekommen einen Hinweis mit den neuen
   Regeln und behalten ihre Rechte bis zum Ablauf der Frist (Vorgabe 14
   Tage). Wer bis dahin nicht zugestimmt hat, wird wartend.
3. **„Alle fragen, sofort“.** Frist 0. Wer nicht zugestimmt hat, ist
   sofort wartend; wer gerade im Funk steht, fliegt heraus. Die App warnt
   davor.

Entschieden (3): Bestehende Mitglieder können erneut zustimmen müssen, mit
Frist, Vorgabe 14 Tage, einstellbar. Alle drei werden angeboten, 1 als
Vorgabe; 3 ist die Frist 0. Möglichkeit 2 und 3 kommen in Lieferung A3,
weil die Frist eine Uhr im Server braucht.

**Einschalten auf einem Server mit Mitgliedern** ist dasselbe wie
„Fassung 1 veröffentlichen“, mit derselben Auswahl. Mit der Vorgabe gilt:
Wer schon Mitglied ist, bleibt es, ohne Zustimmung. Im Nachweis steht bei
ihm „Mitglied seit vor den Regeln“.

**Ausschalten** nimmt allen Wartenden die Marke (wer noch eine Pflichtfrage
offen hat, bleibt wartend). Die gespeicherten Zustimmungen bleiben
(Entscheidung 8).

### Der Nachweis

Der Server speichert je Zustimmung: den Signaturschlüssel des Mitglieds
und dessen Fingerabdruck, die Fassung, den Zeitpunkt. Sonst nichts: keinen
Namen, keine Kennung, keine Adresse, kein Gerät. Der Nachweis gehört damit
zu einem Schlüssel, nicht zu einem Namen (Entscheidung 8).

- **Wer sieht was:** Jedes aufgenommene Mitglied sieht bei jedem, ob er
  wartend ist (das Schild `NEU`). Welcher Fassung jemand wann zugestimmt
  hat, sieht das Mitglied selbst und wer das Moderationsprotokoll lesen
  darf (`VIEW_AUDIT`, heute Besitzer, Admin, Moderator), im Dialog des
  Mitglieds. Den Nachweis eines früheren Mitglieds findet, wer
  `VIEW_AUDIT` hält, über dessen Fingerabdruck (im Plan gesetzt).
- **Nicht im Moderationsprotokoll.** Das Protokoll zeigt die letzten 200
  Einträge (`MAX_AUDIT_ENTRIES`); Zustimmungen würden Kicks und Banns
  hinausschieben. Ins Protokoll kommen nur die Handlungen der Admins:
  Fassung veröffentlicht, Aufnahme ein- oder ausgeschaltet.
- **Datenschutz.** Der Eintrag ist eine personenbezogene Angabe über einen
  Schlüssel und einen Zeitpunkt. Verantwortlich ist der Betreiber. Der
  Eintrag **bleibt, wenn die Mitgliedschaft endet** (Verlassen, Entfernen,
  Bann; Entscheidung 8), anders als die Flüster-Sperren, die
  `store.rs::leave` löscht. Das sind gespeicherte Angaben über frühere
  Mitglieder: Die Datenschutzerklärung des Betreibers muss sie nennen, und
  die Anleitung für Betreiber (`deploy/singularity/README.md`) sagt das.
  Einen Ablauf gibt es nicht (im Plan gesetzt). Der Zustimmungs-Bildschirm
  sagt es in einem Satz: „Der Server merkt sich, dass und wann du
  zugestimmt hast, auch wenn du ihn später verlässt.“ Die
  Datenschutzerklärung (`docs/PRIVACY-POLICY.md`) bekommt einen Absatz.
- **Nach einem Kick:** Wer entfernt wurde und mit einer neuen Einladung
  wiederkommt, ist für den Server ein neues Mitglied (`register_user` legt
  immer eine neue Kennung an) und stimmt neu zu, auch wenn zu seinem
  Schlüssel schon ein Nachweis liegt. Der alte Nachweis bleibt daneben
  stehen.

### Aufräumen

Wartende, die nie zustimmen, füllen die Mitgliederliste. Entschieden (4): Wer
seit der Registrierung 7 Tage wartend ist und nie zugestimmt hat, wird vom
Server entfernt wie bei einem Kick (er kann mit einer Einladung
wiederkommen), mit einem Eintrag im Protokoll. Die Zahl ist einstellbar,
0 heißt nie. Das gilt nicht für bestehende Mitglieder, die nach einer
Regeländerung wartend geworden sind.

## Teil 2: Interessen und automatische Rollen

### Das Neue daran, und warum es heikel ist

Eine Rolle bekommt heute nur, wem jemand mit `MANAGE_ROLES` und höherem
Rang sie gibt (`store.rs::set_member_roles`: der Handelnde steht über dem
Mitglied und über jeder Rolle, die er gibt oder nimmt). Interessen sind
der erste Weg, auf dem sich ein Mitglied selbst eine Rolle gibt. Ohne
Schutz wäre das der kürzeste Weg zum Admin.

### Frei wählbare Rollen: die Regel

Eine Rolle bekommt eine Marke **„frei wählbar“** (`Role.self_assign`).
Nur markierte Rollen können über Antworten vergeben werden. Der Server
prüft, in der Transaktion, die die Änderung macht (wie alle
Moderationsregeln):

1. **Wer markieren darf:** wer das neue Recht „Einstieg verwalten“
   (`MANAGE_ONBOARDING`) hält und im Rang über der Rolle steht
   (Entscheidung 6: Die Rangregel gilt auch für Inhaber des neuen Rechts).
   `MANAGE_ROLES` braucht es dafür nicht (im Plan gesetzt).
2. **Welche Rolle markiert werden darf:**
   - keine eingebaute Rolle (Besitzer, Admin, Moderator, Mitglied);
   - **Rang genau 0**, der Rang von „Mitglied“;
   - **nur Rechte aus dieser Liste:** Kanal sehen, betreten, sprechen,
     schreiben, Dateien anhängen, Forum-Thema eröffnen (`SEE_CHANNEL`,
     `JOIN`, `SPEAK`, `WRITE`, `ATTACH`, `OPEN_THREAD`).
3. **Die Marke bindet die Rolle.** Solange sie gesetzt ist, lehnt der
   Server jede Änderung ab, die Rang oder Rechte aus dem Erlaubten
   hinausführt. Wer der Rolle mehr geben will, nimmt erst die Marke weg.
4. **Geprüft wird zweimal:** beim Markieren und noch einmal in dem
   Moment, in dem sich ein Mitglied die Rolle gibt.

Warum Rang 0: Der Rang schützt. Ein Mitglied kann nur von jemandem mit
höherem Rang entfernt, gebannt oder stummgeschaltet werden. Eine frei
wählbare Rolle mit Rang 100 würde jeden, der sie wählt, vor einer
selbst angelegten Moderatorrolle mit Rang 50 schützen. Der Rollen-Editor
schlägt für neue Rollen heute Rang 100 vor (`Moderation.tsx`); beim
Ankreuzen von „frei wählbar“ setzt er ihn auf 0 und sagt das.

Warum eine Erlaubt-Liste statt einer Verbots-Liste: Es kommen neue Rechte
(dieser Entwurf bringt `MANAGE_ONBOARDING`, der Bot-Entwurf will
`MANAGE_BOTS`, die Bildschirmfreigabe `SHARE_SCREEN`, die Erwähnungen ein
Recht „Rollen und alle erwähnen“). Mit
einer Erlaubt-Liste ist jedes neue Recht für frei wählbare Rollen verboten,
bis jemand es ausdrücklich aufnimmt.

**Ausdrücklich verboten** sind damit alle übrigen heutigen Rechte:

| Recht | warum nicht |
| --- | --- |
| `MANAGE_CHANNELS` | Struktur ändern, und: wer es hält, sieht jeden privaten Kanal (B1, Punkt 4) |
| `MUTE_MEMBERS`, `KICK_MEMBERS`, `BAN_MEMBERS`, `MOVE_MEMBERS`, `MANAGE_MESSAGES` | Moderation |
| `MANAGE_ROLES`, `MANAGE_INVITES`, `MANAGE_SERVER`, `MANAGE_VOICE_ENCRYPTION`, `MANAGE_COMMANDERS`, `MANAGE_ONBOARDING` | Verwaltung |
| `VIEW_AUDIT` | das Protokoll nennt Namen versteckter Kanäle und Gründe von Banns |
| `WHISPER_CHANNEL`, `CHANNEL_COMMANDER` | Reichweite im Funk über den eigenen Kanal hinaus; das soll jemand vergeben, nicht jeder sich nehmen |

**Eine Gefahr, die der Server nicht erkennen kann:** Eine frei wählbare
Rolle, die in der Sichtbarkeit eines Kanals steht, öffnet diesen Kanal
jedem, der sie wählt. Für „Warcrafter“ ist das der Zweck. Für „Offiziere“
wäre es ein Unfall. Deshalb zwei Hinweise in der App: Beim Markieren zeigt
der Rollen-Editor, welche Kategorien und Kanäle die Rolle öffnet („Diese
Rolle öffnet: World of Warcraft (Kategorie), raid-planung“), und im
Sichtbarkeits-Dialog trägt jede frei wählbare Rolle das Schild
`FREI WÄHLBAR`. Die Freigabelisten kennt die App nur bei jemandem, der
Kanäle verwaltet (`GetAccess`); der Hinweis braucht deshalb eine eigene
Auskunft des Servers. Sie nennt, was der Fragende selbst sieht, und sagt
mit einem Ja oder Nein, ob die Rolle noch mehr öffnet.

**Was das neue Recht damit bedeutet:** Wer „Einstieg verwalten“ hält, kann
jede Rolle mit Rang 0 und nur Grundrechten frei wählbar machen und sie
sich danach selbst geben. Er kommt so in jeden Kanal, den eine solche
Rolle öffnet, ohne „Rollen verwalten“ oder „Kanäle verwalten“ zu halten.
Das Recht ist deshalb ein Verwaltungsrecht: Ab Werk halten es nur Besitzer
und Admin, es ist selbst nie frei wählbar, und weitergeben kann es nur,
wer es hält (`may_shape_role`).

### Fragen und Antworten

- Eine **Frage** hat: Titel, optionalen Hinweistext, Einfach- oder
  Mehrfachauswahl, Pflicht oder freiwillig, „beim Beitritt fragen“ oder
  nur auf der Seite „Kanäle & Rollen“.
- Eine **Antwort** hat: Titel, optionalen Hinweistext, und eine oder
  mehrere frei wählbare Rollen.
- Die Fragen anlegen und ändern darf, wer `MANAGE_ONBOARDING` hält
  (Entscheidung 6). Er kann einer Antwort **nur Rollen geben, die schon
  „frei wählbar“ markiert sind**. Markieren und Fragen bauen liegen damit
  in einer Hand; der Schutz ist nicht mehr die Trennung zweier Rechte,
  sondern allein die Schutzregel oben (Rang 0, nur Grundrechte, Rangregel
  beim Markieren).
- **Pflichtfragen** gelten nur beim Beitritt und sind Teil der Sperre:
  Ein neues Mitglied bleibt wartend, bis es den Regeln zugestimmt **und**
  jede Pflichtfrage beantwortet hat. Eine später hinzugefügte Pflichtfrage
  sperrt niemanden aus, der schon aufgenommen ist; er sieht nur einen
  Hinweis.
- **Der Server speichert die gewählten Antworten,** nicht nur die Rollen.
  Sonst wäre unklar, welche Antwort gewählt ist, wenn zwei Antworten
  dieselbe Rolle geben, und die Einfachauswahl ließe sich nicht auf dem
  Server prüfen. Das ist nötig, weil sich Admins auf „nur eine von
  beiden“ verlassen werden (Horde oder Allianz, nicht beides).
- **Aus den Antworten folgen die Rollen:** Das Mitglied hält genau die
  frei wählbaren Rollen, die mindestens eine seiner gewählten Antworten
  gibt. Andere Rollen (von Hand vergebene, eingebaute) fasst dieser Weg
  nie an, weder beim Geben noch beim Nehmen.
- **Vor der Zustimmung gewählt:** Die Antworten und Rollen werden sofort
  gespeichert, wirken aber erst, wenn das Mitglied nicht mehr wartend ist.
  Das folgt ohne Zutun aus Modell (b).

### Später ändern

Im Servermenü steht für jedes Mitglied der Punkt **„Kanäle & Rollen“**
(nur, wenn es Fragen gibt). Er zeigt alle Fragen mit der eigenen Wahl,
auch die, die beim Beitritt nicht gestellt wurden. Eine Änderung wirkt
sofort: Kategorien erscheinen und verschwinden über den Abgleich aus B1.
Wer dabei in einem Funkkanal steht, den er danach nicht mehr sieht,
fliegt heraus mit „Du hast keinen Zugang mehr zu diesem Kanal.“ (der
feste Text aus B1); die Seite warnt vor dem Abwählen, wenn das so wäre.

Hält ein Mitglied eine frei wählbare Rolle, die keine Antwort mehr gibt
(siehe unten), steht sie auf der Seite unter „Weitere“ und lässt sich dort
ablegen.

Jeder Wechsel schickt ein Mitglieder-Ereignis an alle. Damit niemand den
Server mit Hin- und Herschalten beschäftigt, bekommt der Befehl eine
eigene Grenze (Vorschlag: 10 Änderungen je Minute und Mitglied), nach dem
Muster der vorhandenen Grenzen je Verbindung (`CommandBucket`,
`TextBucket`).

### Wenn ein Admin etwas löscht

| Ereignis | Folge |
| --- | --- |
| Eine **Rolle** wird gelöscht | Sie verschwindet aus allen Antworten. Eine Antwort ohne Rolle bleibt stehen und ist im Editor als „ohne Wirkung“ markiert; die Mitglieder verlieren die Rolle wie heute bei `DeleteRole` |
| Einer Rolle wird die Marke **„frei wählbar“** genommen | Wer sie hat, behält sie; ab jetzt geben und nehmen sie nur noch Berechtigte von Hand. Antworten, die sie nennen, geben sie nicht mehr; der Editor zeigt „nicht mehr frei wählbar“ |
| Eine **Antwort** oder **Frage** wird gelöscht | Die gespeicherte Wahl dazu entfällt. Die Rollen **bleiben** bei denen, die sie haben (Entscheidung 7). Sie stehen dann unter „Weitere“ |
| Die Rollen einer Antwort werden geändert | Für alle, die die Antwort gewählt haben, werden die Rollen sofort neu berechnet. Bei vielen Mitgliedern ist das eine große Änderung auf einmal; der Editor nennt vor dem Speichern die Zahl der Betroffenen |

### Moderationsprotokoll

Hinein kommen die Handlungen der Admins: Rolle als frei wählbar markiert
oder die Marke genommen, Fragen geändert (eine Zeile je Speichern, mit
dem, was sich an Rollen geändert hat). Die Wahl der Mitglieder kommt
**nicht** hinein, aus demselben Grund wie die Zustimmungen: Sie würde das
Protokoll fluten. Wer wissen will, warum jemand eine Rolle hat, sieht im
Dialog des Mitglieds bei frei wählbaren Rollen den Zusatz „frei wählbar“.
Ob das Mitglied sie selbst gewählt oder von Hand bekommen hat, hält der
Server nicht fest.

## Teil 3: Willkommen

Klein, und Teil der Lieferung mit den Regeln:

- **Willkommenstext:** Markdown, höchstens 1000 Zeichen. Steht über den
  Regeln und, wenn es keine Regeln gibt, allein auf dem ersten Bildschirm
  nach dem Beitritt.
- **Startkanal:** der Textkanal, den die App nach der Aufnahme öffnet.
  Sieht das Mitglied ihn nicht, oder ist keiner gesetzt, bleibt es wie
  heute (kein Kanal gewählt).

Einen eigenen Willkommenskanal, den nur Wartende sehen, gibt es nicht
(Entscheidung 2).

## Der Weg eines neuen Mitglieds

Die ersten drei Schritte sind die von heute (`AddServerDialog.tsx`, Typ
`Step`; ich habe dort die Schritte und Überschriften gelesen, nicht jede
Zeile).

| # | Schritt | Auf dem Bildschirm |
| --- | --- | --- |
| 1 | Einladung | „1 · Server hinzufügen“: Einladungslink, darunter das Serverpasswort, wenn der Server eines verlangt. Bei einem selbstsignierten Server danach „Zertifikat prüfen“ mit dem Fingerabdruck. Unverändert |
| 2 | Identität | „2 · Wer bist du hier?“: Anzeigename und Fingerabdruck der neuen Identität. Unverändert. Mit „Beitreten“ ist das Mitglied registriert und die Einladung verbraucht |
| – | (nur beim allerersten Mitglied) | „3 · Dieser Server hat noch keinen Besitzer“. Unverändert; auf einem frischen Server ist die Aufnahme ohnehin aus |
| 3 | Regeln | Der Dialog schließt, der Reiter des Servers öffnet sich. Statt Kanalbaum und Verlauf steht dort eine Seite: Servername, Willkommenstext, darunter „Regeln dieses Servers · Fassung 3 vom 2026-12-25“ und der Text. Darunter: „Der Server merkt sich, dass und wann du zugestimmt hast, auch wenn du ihn später verlässt.“, ein Haken „Ich habe die Regeln gelesen und stimme zu“ und die Knöpfe „Zustimmen“ und „Server verlassen“. Keine Mitgliederliste (Entscheidung 2) |
| 4 | Interessen | Dieselbe Seite, nächster Abschnitt: „Was interessiert dich?“ mit den Fragen, die beim Beitritt gestellt werden. Pflichtfragen tragen „Pflicht“. Darunter: „Du kannst das später unter ‚Kanäle & Rollen‘ ändern.“ und der Knopf „Fertig“ |
| 5 | Willkommen | Kanalbaum und Mitgliederliste erscheinen, der Baum mit dem, was die gewählten Rollen öffnen. Der Startkanal ist geöffnet. In einem Textkanal steht wie immer über dem Verlauf: „Text und Dateien kann der Betreiber dieses Servers lesen.“ |

Warum die Regeln eine Seite im Reiter sind und kein vierter Schritt im
Dialog: Der Zustand gehört dem Server, nicht dem Dialog. Wer die App
mittendrin schließt, ist beim nächsten Start immer noch wartend und muss
wieder dort landen; dasselbe gilt für bestehende Mitglieder nach einer
Regeländerung.

Gibt es keine Regeln, entfällt Schritt 3; gibt es keine Fragen für den
Beitritt, entfällt Schritt 4. Ist beides aus, ist alles wie heute.

**Ein bestehendes Mitglied, wenn sich die Regeln ändern:**

- *„Gilt für neue Mitglieder“:* nichts. Die neue Fassung steht im
  Servermenü unter „Regeln“ (dort kann jeder die aktuellen Regeln
  nachlesen, mit seinem eigenen Stand: „Du hast Fassung 2 am 2026-11-03
  zugestimmt.“).
- *„Alle fragen, mit Frist“:* Über dem Kanalbaum steht eine Zeile „Die
  Regeln wurden geändert. Bitte stimme bis zum 2027-01-08 zu.“ mit dem
  Knopf „Regeln lesen“. Dahinter dieselbe Seite wie in Schritt 3. Bis zur
  Frist bleibt alles benutzbar.
- *Nach Ablauf der Frist, oder bei „sofort“:* Kanalbaum und
  Mitgliederliste verschwinden, eine laufende Funksitzung endet mit „Bitte stimme zuerst den Regeln zu.“,
  und der Reiter zeigt die Seite aus Schritt 3. Rollen und Antworten sind
  unverändert und wirken nach der Zustimmung wieder.

## Die Seite der Admins

Ein neuer Punkt **„Aufnahme“** im Servermenü (`ServerMenu.tsx`), neben
„Serverpasswort“ und „Einladungen“, für alle mit `MANAGE_ONBOARDING`.

- **Regeln:** Schalter „Neue Mitglieder müssen den Regeln zustimmen“,
  Textfeld mit Vorschau daneben, „Veröffentlichen“ mit der Auswahl aus
  „Geänderte Regeln“. Darunter die Liste der Fassungen mit Datum und wer
  sie veröffentlicht hat, und eine Zahl: „41 von 48 Mitgliedern haben der
  aktuellen Fassung zugestimmt, 3 warten.“
- **Willkommen:** Willkommenstext, Startkanal.
- **Fragen:** Liste zum Anlegen, Ändern, Umsortieren und Löschen; je
  Frage die drei Schalter und die Antworten; je Antwort die Auswahl aus
  den frei wählbaren Rollen. Gibt es noch keine frei wählbare Rolle, steht
  dort: „Markiere zuerst im Dialog ‚Rollen‘ eine Rolle als frei wählbar.“
- **Aufräumen:** „Wartende nach … Tagen entfernen“.
- **„So sieht es ein neues Mitglied“:** zeigt die Seite aus Schritt 3
  und 4 mit dem Entwurf, ohne dass etwas gespeichert oder gewählt wird.
  Die Seite ist ohnehin ein eigenes Bauteil; die Vorschau füttert es mit
  dem Entwurf statt mit dem Stand des Servers.

Die Marke „frei wählbar“ ist eine Eigenschaft der Rolle. Gesetzt wird sie
auf dieser Seite im Abschnitt „Frei wählbare Rollen“, weil sie das Recht
`MANAGE_ONBOARDING` braucht und nicht `MANAGE_ROLES`; der vorhandene Dialog
„Rollen“ (`Moderation.tsx::RolesDialog`) zeigt sie an und sperrt bei einer
markierten Rolle Rang und die übrigen Rechte.

**Ein eigenes neues Recht (Entscheidung 6):** „Einstieg verwalten“
(`MANAGE_ONBOARDING`), getrennt vergebbar. Es deckt Regeln, Willkommen,
Fragen, das Aufräumen und die Marke „frei wählbar“. Die Migration gibt es
den eingebauten Rollen Besitzer und Admin (so wie die Migration 0009 es
für zwei neue Rechte getan hat); Moderator und Mitglied bekommen es
nicht.

**Vorgaben:** Alles aus. Kein Text, keine Fragen, keine Rolle frei
wählbar. Ein Server, auf dem niemand „Aufnahme“ öffnet, verhält sich in
jedem Punkt wie vorher; neue Mitglieder sind nie wartend.

**Grenzen:**

| Was | Grenze |
| --- | --- |
| Regeltext | 8000 Zeichen (ein Nachrichtentext hat 4000, `MAX_TEXT_CHARS`) |
| Willkommenstext | 1000 Zeichen |
| Fragen | 10 |
| Antworten je Frage | 12 |
| Rollen je Antwort | 5 |
| Titel von Frage und Antwort | 64 Zeichen (`NAME_MAX`), Hinweistext 140 |
| Fragen samt Antworten zusammen | müssen in einen WebSocket-Rahmen passen (64 KiB). Der Server lehnt beim Speichern ab, was verpackt über 48 KiB liegt, statt sich auf die Einzelgrenzen zu verlassen |
| Rollen insgesamt | 50 je Server (`MAX_ROLES`), wie heute. Wer für jedes Spiel eine Rolle will, stößt hier zuerst an. Die Zahl zu erhöhen ist eine eigene Entscheidung, weil die Sichtbarkeit sich darauf stützt |

Regeln und Fragen reisen in getrennten Antworten, damit der Regeltext den
Rahmen nicht mit den Fragen teilen muss.

## Missbrauch und Sonderfälle

- **Ein Client, der die Bildschirme überspringt.** Gewinnt nichts: Der
  Server blendet die Rechte aus und liefert keine Kanäle. Die App zeigt
  die Sperre nur an.
- **Zustimmen ohne zu lesen.** Lässt sich nicht verhindern. Eine
  Mindest-Lesezeit oder „erst nach unten scrollen“ wäre nur in der App
  und damit Kulisse; nicht gebaut.
- **Viele Registrierungen mit einer Einladung.** Wie heute begrenzt durch
  die Einladung (Ablauf, Zahl der Verwendungen), das Serverpasswort und
  die Bremse je Adresse. Neu ist nur, dass solche Mitglieder wartend
  bleiben und nichts sehen; das Aufräumen entfernt sie.
- **Gebannter Schlüssel, gesperrte Adresse.** Unverändert: Ablehnung bei
  `Register` und `Login` mit `banned`, bevor Regeln eine Rolle spielen.
- **Wiederkommen nach einem Kick.** Neue Kennung, neue Zustimmung, neue
  Antworten (siehe „Der Nachweis“).
- **Kopflose Mitglieder (`sg-smoke`, `sg-load`).** Sie sind Mitglieder wie
  alle und wären auf einem Server mit Regeln wartend. `sg-smoke` bekommt
  zwei Befehle (Regeln zustimmen, Antworten setzen), damit die e2e-Läufe
  die Aufnahme prüfen können. Die bestehenden Läufe (`e2e/singularity.sh`,
  `e2e/text.sh`, `e2e/whisper.sh`) benutzen Server mit der Vorgabe „aus“
  und ändern sich nicht.
- **Bots.** Nach dem Bot-Entwurf kommt ein Bot nicht über eine Einladung;
  ihn legt jemand mit dem Recht dazu an. Ein Bot ist deshalb nie wartend
  und bekommt keine Fragen. Ein Bot mit
  `MANAGE_ROLES` darf Rollen vergeben („Rolle auf Befehl“ nennt der
  Bot-Entwurf als häufigen Zweck); einem Wartenden gegebene Rollen wirken
  aber erst nach der Zustimmung. Die Discord-Lücke entsteht hier nicht.
- **Eingebaut oder Bot?** Eingebaut gehören die Sperre und die frei
  wählbaren Rollen, weil beide Sicherheitsregeln sind: Ein Bot, der Rollen
  verteilt, braucht `MANAGE_ROLES` und einen Rang über den Rollen, ist
  also ein größeres Risiko als eine Marke an einer Rolle, und er fehlt,
  wenn er gerade nicht läuft. Bots überlassen bleiben: Rätsel und andere
  Prüfungen, Bewerbungen mit Freitext, Begrüßung im Kanal, Rollen nach
  Regeln, die über „hat angekreuzt“ hinausgehen (Spielzeit, Gildenliste).
  Dafür sieht ein Bot dieselben Ereignisse wie jede App, darunter „dieses
  Mitglied ist nicht mehr wartend“.
- **Zwei Admins bearbeiten gleichzeitig.** Das Speichern der Fragen
  ersetzt den ganzen Stand. Der Befehl nennt die Nummer des Stands, auf
  dem der Entwurf beruht; ist der Stand inzwischen ein anderer, lehnt der
  Server ab und die App lädt neu.
- **Föderation (Teil 7, noch ohne Entwurf).** Zustimmung, Antworten und
  Rollen gelten je Server und reisen nicht. Zu klären ist dort: Wer über
  Server B in einen geteilten Kanal schreibt, hat den Regeln von Server A
  nie zugestimmt. Mitnehmen muss Teil 7 nur eines: Ein Server weist ein
  wartendes Mitglied gegenüber anderen Servern nicht als Mitglied aus.

## Draht und Daten, als Skizze

Keine Abwärtskompatibilität, kein `#[serde(default)]`, wie überall.

**Protokoll** (`crates/singularity-protocol`):

- `Member` bekommt `pending: bool`. `Snapshot::perms_of` und
  `Snapshot::rank_of` geben für ein wartendes Mitglied 0 zurück.
- `Role` bekommt `self_assign: bool`; `CreateRole` und `UpdateRole` tragen
  es mit. Reine Funktion `may_self_assign(role)` neben `may_shape_role`,
  mit der Erlaubt-Liste als Konstante; Server und App benutzen dieselbe
  Regel.
- `Snapshot` bekommt eine kleine Angabe zur Aufnahme: aktuelle
  Regel-Fassung (oder keine), ob es Fragen gibt, und für mich selbst: bis
  wann ich zustimmen soll. Daraus weiß die App, welche Menüpunkte und
  welchen Hinweis sie zeigt.
- Für jedes Mitglied: Regeln und eigenen Stand holen; Fragen und eigene
  Antworten holen; zustimmen (mit Fassung); Antworten setzen (die ganze
  Liste). Die Marke „wartend“ nimmt der Server selbst, sobald Zustimmung
  und Pflichtfragen stimmen; einen eigenen Befehl „fertig“ gibt es nicht.
- Für `MANAGE_ONBOARDING` (neues Recht, Bit 20 nach heutigem Stand;
  `perm::ALL` wächst): Einstellungen der Aufnahme holen und setzen
  (Willkommen, Startkanal, Fragen, Aufräumen), Regeln veröffentlichen
  (Text, wen es betrifft, Frist) oder abschalten, eine Rolle als frei
  wählbar markieren. Für `VIEW_AUDIT`: den Nachweis eines Mitglieds oder
  eines Fingerabdrucks holen.
- Ereignisse: „Aufnahme geändert“ an alle Aufgenommenen (neue Fassung,
  Fragen geändert); der Wechsel von wartend zu aufgenommen ist für die
  anderen ein gewöhnliches `MemberUpserted`. Das Mitglied selbst bekommt
  bei jedem Wechsel seinen ganzen Stand neu (einen Schnappschuss als
  Ereignis), weil sich mit dem Wechsel Baum, Mitgliederliste und Rollen
  auf einmal ändern.
- Ein Ende-Grund für die Funksitzung („rules“) neben den vorhandenen.

**Daten** (`server/singularity`, neue Migration):

- `users`: Spalte für „wartend“.
- Tabelle der Regel-Fassungen (Nummer, Text, wann, von wem, wen es
  betrifft, Frist).
- Tabelle der Zustimmungen (Signaturschlüssel, Fingerabdruck, Fassung,
  wann), ohne Verweis auf die Mitgliedertabelle, damit sie das Mitglied
  überdauert.
- `roles`: Spalte für „frei wählbar“.
- Tabellen für Fragen, Antworten, Rollen je Antwort (fällt mit der Rolle),
  gewählte Antworten je Mitglied (fällt mit der Antwort).
- Willkommenstext, Startkanal und Aufräum-Frist in der vorhandenen Tabelle
  `meta`, wie das Serverpasswort.
- Beim Verlassen, Entfernen und Bann: die gewählten Antworten des
  Mitglieds löschen (die Mitgliedschaft wird nicht gelöscht, sondern mit
  `left_at` markiert; nichts räumt von selbst auf). Die Zustimmungen
  bleiben (Entscheidung 8).

**Nummern.** `main` steht bei Protokoll 12 und Schema 11
(`SINGULARITY_PROTOCOL_VERSION` in `lib.rs`, Migration 0011, die
Sichtbarkeit). Protokoll 13 wird getrennt geplant (Erwähnungen Stufe 2,
Reaktionen, die Mitgliederspalte). Es wird immer nur eine
Protokolländerung zugleich gebaut. Die Aufnahme nimmt je Lieferung die
nächste freie Protokoll- und Schemanummer in dem Moment, in dem sie gebaut
wird; dieser Entwurf legt keine fest. Dasselbe gilt für das Bit des neuen
Rechts: Der Bot-Entwurf rechnet für `MANAGE_BOTS` mit demselben Bit 20;
wer zuerst gebaut wird, bekommt es.

## Lieferungen

Kleinste nützliche zuerst. Jede ist für sich benutzbar.

| # | Lieferung | Was sich ändert | Größe |
| --- | --- | --- | --- |
| **A1** | **Frei wählbare Rollen und Interessen** | Marke an der Rolle mit der Schutzregel; Fragen und Antworten; Antworten setzen; Seite „Kanäle & Rollen“; Abschnitt „Fragen“ auf der Admin-Seite; nach dem ersten Beitritt öffnet sich die Seite einmal von selbst. Noch **keine** Pflichtfragen, weil es noch keine Sperre gibt. Ein Protokoll- und ein Schemaschritt; Server, Client-Kern (`sg-smoke` setzt Antworten), App-Schicht, Oberfläche | mittel. Kein Eingriff in das Lesen der Rechte; der schwierige Teil ist die Schutzregel mit ihren Tests |
| **A2** | **Regeln und Willkommen** | Marke „wartend“ mit dem Ausblenden der Rechte an allen genannten Stellen; Regel-Fassungen; zustimmen; Nachweis; die Seite im Reiter; Admin-Seite „Regeln“ und „Willkommen“ mit Vorschau; Aufräumen; Pflichtfragen. Regeländerung nur „gilt für neue Mitglieder“. Ein Protokoll- und ein Schemaschritt, alle Schichten | mittel bis groß. Berührt das Lesen der Rechte und damit Text, Funk und Sichtbarkeit; braucht Tests über echte Verbindungen für jede Zeile der Tabelle „Was ein Wartender darf“ |
| **A3** | **Erneut zustimmen** (entschieden, wird gebaut) | „Alle fragen“ mit Frist (Vorgabe 14 Tage, einstellbar) oder sofort; Uhr im Server, die nach Ablauf die Marke setzt, die Sicht abgleicht und Funksitzungen beendet; Hinweiszeile über dem Kanalbaum. Ein Protokollschritt (Frist im Schnappschuss), kleines Schema | klein bis mittel |

A4 „Mitlesen vor der Zustimmung“ aus der früheren Fassung entfällt
(Entscheidung 2).

**Was von der Sichtbarkeit (B1) abhängt:**

- A1 funktioniert technisch ohne B1, ist aber ohne sie nutzlos: Eine
  Rolle „Warcrafter“ öffnet erst mit B1 etwas. A1 benutzt außerdem den
  Abgleich der Sicht, den B1 für `SetMemberRoles` baut.
- A2 **setzt B1 voraus** (fertig). B1 liefert Schnappschuss und Ereignisse
  je Empfänger; A2 nimmt den Wartenden aus der Sicht heraus
  (`store.rs::load_view`), damit ihm die zwei Sichtbarkeits-Funktionen
  nichts zeigen.
- A3 setzt A2 voraus.

A1 vor A2 ist entschieden (1): A1
macht die Sichtbarkeit sofort benutzbar, ohne dass ein Admin jedes
Mitglied von Hand einsortiert, und fasst das Lesen der Rechte nicht an.
Nach der Regel der Anforderungsliste läuft jede dieser Lieferungen allein
am Protokoll, nach B1.

## Prüfungen

- **Schutzregel als reine Funktion mit Tests:** jede Rolle mit einem
  Recht außerhalb der Liste, mit Rang über 0, eingebaut: nicht markierbar.
  Eine markierte Rolle lässt sich nicht aus dem Erlaubten hinaus ändern.
  Ein Test zählt die Rechte in `perm::ALL` gegen Erlaubt- und
  Verbots-Liste, damit ein neues Recht den Test bricht, bis jemand es
  einsortiert hat.
- **Server über echte Verbindungen** (Helfer in `ws.rs`): Ein Wartender
  bekommt keinen Kanal, keine Nachricht, keine Funkbelegung, kein Mitglied
  außer sich selbst, keine Rolle und keine Anwesenheit, kann nicht
  schreiben, nicht suchen, keine Datei holen, keinen Funk betreten; jeder
  Befehl außerhalb der kurzen Liste wird abgelehnt. Eine von Hand gegebene
  Rolle ändert daran nichts. Nach der Zustimmung ist alles da, samt der
  vorher gewählten Rollen. Zustimmen mit alter Fassung wird abgelehnt.
  Antworten mit einer nicht markierten Rolle, zwei Antworten bei
  Einfachauswahl, eine fremde Rolle über diesen Weg nehmen: abgelehnt.
- **Das Warcrafter-/Citizen-Beispiel von Ende zu Ende:** Ein neues
  Mitglied wählt „World of Warcraft“, sieht die Kategorie, wählt um, sieht
  die andere.
- **Vorgabe „aus“:** Ein Server ohne Einstellungen besteht alle
  vorhandenen Tests unverändert.
- **Migration:** Schemanummer, Vorgaben, kein bestehendes Mitglied wird
  wartend.
- **App:** Die Seite und die Regeln, was angeboten wird, als reine
  Funktionen in `src/lib/` mit vitest.

## Bekannte Grenzen

- Wer zustimmt, hat nicht unbedingt gelesen.
- Der Nachweis der Zustimmung bleibt ohne Ablauf gespeichert, auch über
  frühere Mitglieder. Löschen kann ihn nur der Betreiber, in der
  Datenbank.
- Wer „Einstieg verwalten“ hält, kann sich in jeden Kanal bringen, den
  eine Rolle mit Rang 0 und nur Grundrechten öffnet (siehe „Frei wählbare
  Rollen“).
- Der Betreiber sieht, wer was gewählt hat; Interessen sind über die
  Rollen ohnehin für alle Mitglieder sichtbar (Sichtbarkeit, Punkt 6: „Die
  Mitgliederliste bleibt für alle gleich“).
- Eine frei wählbare Rolle in der Sichtbarkeit eines Kanals macht diesen
  Kanal für jeden wählbar. Die App warnt, der Server verhindert es nicht.
- Was ein Mitglied gesehen hat, bevor es wieder wartend wurde, hat es
  gesehen (wie bei der Sichtbarkeit).

## Die zehn Fragen und ihre Antworten

Alle beantwortet (Torsten, 2026-12-25, per Dialog). Maßgeblich ist der
Abschnitt „Entschieden“ oben; diese Tabelle ordnet nur die früheren Fragen
zu.

| Frage | Empfehlung des Entwurfs | Entschieden |
| --- | --- | --- |
| 1 Reihenfolge: erst Interessen (A1), dann Regeln (A2)? | ja | **ja** (Entscheidung 1) |
| 2 Marke am Mitglied statt Rolle „Neu“? | Marke | nicht gefragt, **Marke** gesetzt |
| 3 Sehen Wartende etwas vom Server? | nichts | **nichts außer den Regeln** (2); A4 entfällt |
| 4 Bestehende Mitglieder erneut fragen (A3)? | ja, nach A2, Frist 14 Tage | **ja, mit Frist, Vorgabe 14 Tage, einstellbar** (3) |
| 5 Nie Zustimmende nach 7 Tagen entfernen? | ja, einstellbar, 0 = nie | **ja** (4) |
| 6 Frei wählbar nur Rang 0 und die sechs Grundrechte? | ja | **ja** (5) |
| 7 Vorhandene Rechte statt eines neuen? | vorhandene | **nein: eigenes neues Recht** (6) |
| 8 Rolle bleibt bei gelöschter Antwort? | ja | **ja** (7) |
| 9 Zustimmungen und Wahl nicht ins Moderationsprotokoll? | nicht hinein | **nicht hinein** (8) |
| 10 Nachweis löschen, wenn die Mitgliedschaft endet? | löschen | **nein: wird aufbewahrt** (8) |

## Dem Erbauer überlassen

- Ob „wartend“ eine Spalte ist oder aus Zustimmung und Fassung berechnet
  wird. Eine Spalte ist einfacher zu prüfen und macht jeden Wechsel zu
  einem Ereignis; berechnen spart die Uhr nicht, weil die Frist ohnehin
  einen Zeitpunkt braucht, an dem der Server Funksitzungen beendet.
- Die genaue Form der Befehle. Der Plan nennt sie; Regeln und Fragen
  haben dort zwei Abruf-Befehle.
- Wo die kurze Liste der Befehle für Wartende sitzt (vermutlich am
  Verteiler in `ws.rs::run`).
- Ob die Seite „Kanäle & Rollen“ und die Seite der Aufnahme dasselbe
  Bauteil sind (naheliegend, wegen der Vorschau).
