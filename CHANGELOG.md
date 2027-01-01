# Changelog

All notable changes to subraum (formerly RDOC SquadLink Lite).
Tags: `subraum-v*` (older releases: `squadlink-lite-v*`).

## Unveröffentlicht

### Breaking
- **Singularity-Protokoll 14 (Aufnahme neuer Mitglieder): Server und Client
  gemeinsam aktualisieren.** Ein Server oder Client mit einem älteren
  Protokoll wird beim Verbinden abgewiesen. Die Datenbank geht beim ersten
  Start auf Schema 15 (drei Schritte), wieder nur in eine Richtung: vorher
  das Daten-Volume sichern. Besitzer und Admin bekommen das neue Recht
  „Einstieg verwalten“. Niemand muss durch das Update warten.
- **Singularity-Protokoll 13 (Reaktionen, Erwähnungen mit Zähler,
  Mitgliederspalte): Server und Client gemeinsam aktualisieren.** Ein Server
  oder Client mit einem älteren Protokoll wird beim Verbinden abgewiesen. Die
  Datenbank geht beim ersten Start auf Schema 12, wieder nur in eine
  Richtung: vorher das Daten-Volume sichern. Das neue Recht „Rollen und alle
  erwähnen“ bekommt jede eingebaute Rolle, auch „Mitglied“; wer das nicht
  will, nimmt es der Rolle nach dem Update.
- **Singularity-Protokoll 12 (Sichtbarkeit von Kategorien und Kanälen):
  Server und Client gemeinsam aktualisieren.** Ein Server oder Client mit
  einem älteren Protokoll wird beim Verbinden abgewiesen. Die Datenbank geht
  beim ersten Start auf Schema 11, wieder nur in eine Richtung: vorher das
  Daten-Volume sichern. Was es schon gibt, bleibt für alle sichtbar.
- **Singularity-Protokoll 11 (Text, Antworten, Dateien, Suche, Vorschau,
  GIFs, Moderation): Server und Client gemeinsam aktualisieren.** Mit den Textkanälen
  und der Moderation ändert sich das Protokoll
  erneut; ein Server oder Client mit einem älteren Protokoll wird beim
  Verbinden abgewiesen. Die Datenbank geht beim ersten Start auf Schema 10,
  wieder nur in eine Richtung: vorher das Daten-Volume sichern.
- **Singularity-Protokoll 3: Server und Client gemeinsam aktualisieren.**
  Ein Singularity-Server und ein Client mit unterschiedlicher Version
  verstehen sich nicht mehr; der ältere Teil wird beim Verbinden abgewiesen.
  Der Server stellt seine Datenbank beim ersten Start auf Schema 3 um, und
  zwar nur in eine Richtung: vorher das Daten-Volume sichern
  (`deploy/singularity/README.md`). Das Mesh-Protokoll (Generation 3, unten)
  ist davon unberührt.
- **Singularity: Der Besitzer-Code steht nicht mehr im Server-Log.** Wer
  Besitzer werden will, holt den einmaligen Code auf dem Host mit
  `subraum-singularity owner-code` ab. Ein abgeholter Code bleibt jetzt auch
  über einen Neustart gültig.
- **Neues Protokoll (Generation 3): alle Teilnehmer müssen aktualisieren,
  der Server wird gemeinsam mit dem Client-Release ausgerollt.** Jedes
  Audiopaket trägt jetzt einen kleinen Zieleintrag; ein Client oder Server
  mit Protokoll 2 passt nicht mehr dazu und wird beim Beitritt mit „Diese
  subraum-Version passt nicht zum Server“ abgewiesen. Wie seit 0.4.0 gibt es
  keine Übergangsphase.

### Neu
- **Server-Modus: Ton, wenn jemand deinen Funkkanal betritt.** Ein kurzer,
  leiser Ton meldet jeden, der in den Funkkanal kommt, in dem du bist.
  Abschalten: „Ton, wenn jemand meinen Funkkanal betritt“ in den
  App-Einstellungen. Im Streamer-Modus bleibt er still; dessen Schalter
  steht jetzt auch in den App-Einstellungen.
- **Beta mit eigenem Updater:** Auf `subraum.cc/beta` gibt es die Windows-App
  „subraum beta“ und ein fertiges Server-Paket für Linux. Die Beta läuft neben
  der normalen App, zeigt nur den Server-Modus und meldet neue Versionen; du
  installierst sie mit einem Klick, nie mitten im Funk.
- **Server-Modus: Aufnahme neuer Mitglieder.** Unter „Aufnahme“ im
  Server-Menü (Recht „Einstieg verwalten“):
  - **Frei wählbare Rollen und Fragen.** Eine harmlose Rolle (Rang 0, nur
    Sehen, Beitreten, Sprechen, Schreiben, Anhängen, Threads) lässt sich als
    „frei wählbar“ markieren; die Rolle muss diese Bedingungen schon
    erfüllen, das Markieren ändert weder Rang noch Rechte. Fragen mit
    Antworten geben solche Rollen, etwa „Was spielst du?“ mit „World of
    Warcraft“ → Rolle „Warcrafter“, die die Kategorie dafür öffnet. Jedes
    Mitglied ändert seine Wahl unter „Kanäle & Rollen“. Vor dem Markieren
    zeigt die App, was die Rolle öffnet. Wie viele Mitglieder eine geänderte
    Frage betrifft, zeigt sie vor dem Speichern nicht an.
  - **Regeln.** Ein neues Mitglied sieht zuerst nur die Regeln (und die
    Fragen) und wartet, bis es zugestimmt hat: keine Kanäle, keine
    Mitglieder, keine Rollen. Eine Pflichtfrage muss es zusätzlich
    beantworten. Wer nach einer einstellbaren Zahl von Tagen (Standard 7)
    noch nie aufgenommen wurde, wird entfernt.
  - **Neue Fassung für alle.** Eine neue Fassung der Regeln gilt für neue
    Mitglieder, oder alle werden gefragt: mit Frist (vorgeschlagen 14 Tage,
    höchstens 90) oder sofort. Über dem Kanalbaum steht dann „Die Regeln
    wurden geändert. Bitte stimme bis zum … zu.“ Wer bis zur Frist nicht
    zugestimmt hat, wartet wieder, auch aus dem Funk heraus, und ist mit
    seiner Zustimmung allein wieder da, mit seinen Rollen und Antworten
    (neue Pflichtfragen muss es dafür nicht beantworten). Besitzer warten
    nie.
  - **Nachweis.** Der Server merkt sich, dass und wann du zugestimmt hast,
    und bewahrt das noch ein Jahr auf, nachdem du ihn verlassen hast.
    Gespeichert werden Schlüssel, Fingerabdruck, Fassung und Zeit. Sehen
    kann das das Mitglied selbst und wer das Moderationsprotokoll lesen
    darf, dort auch über den Fingerabdruck, sowie der Betreiber des Servers
    (in seiner Datenbank).
  - **Willkommen und Startkanal.** Nach dem ersten Beitritt zeigt die App
    einmal den Willkommenstext, auch auf einem Server ohne Regeln, und
    öffnet den Startkanal: von Haus aus den ersten Textkanal, den das
    Mitglied sieht; einstellbar unter „Aufnahme“ und zurück auf „Standard“.
    Wer den eingestellten Kanal nicht sieht, bekommt den Standard.
  - Gebaut und automatisch getestet, auch Ende zu Ende mit echtem Server;
    die Oberfläche hat noch kein Mensch am Bildschirm gesehen.
- **Server-Modus: Reaktionen.** Unter einer Nachricht stehen die Emoji, mit
  denen reagiert wurde, mit Anzahl; ein Klick setzt oder nimmt die eigene
  Reaktion. Wer reagiert hat, sehen alle Leser des Kanals. Höchstens 20
  verschiedene Emoji und 500 Reaktionen je Nachricht. Wer Nachrichten
  verwalten darf, entfernt die Reaktionen von Mitgliedern mit niedrigerem
  Rang, je Emoji und mit Eintrag im Moderationsprotokoll. Mit der Nachricht
  werden auch ihre Reaktionen gelöscht.
- **Server-Modus: Erwähnungen, Stufe 2.** Eine Erwähnung zählt jetzt: am
  Kanal und am Server-Tab steht „@ n“, das Fenster meldet sich, dazu kommen
  eine Benachrichtigung des Betriebssystems (wer, wo und die ersten 140
  Zeichen) und ein kurzer Ton. Neu sind Erwähnungen einer Rolle und von
  allen; sie erreichen nur, wer den Kanal lesen darf.
  - Abschalten: „Benachrichtigung bei Erwähnung“ und „Ton bei Erwähnung“
    je Gerät; je Server „Erwähnungen dieses Servers stumm“ und „Erwähnungen
    von Rollen und allen stumm“. Stumm heißt: kein Hinweis, keine Marke und
    keine Hervorhebung der Nachricht.
  - Die Benachrichtigung zeigt Text außerhalb der App, auch auf einem
    Sperrbildschirm oder in einem Stream. Wer das nicht will, schaltet sie
    ab.
  - Schutz vor Massen-Erwähnungen: Je Mitglied gelten höchstens drei
    Erwähnungen von Rollen oder allen in zehn Sekunden und sechs in einer
    Minute; was darüber liegt, wird als Nachricht gespeichert, erreicht aber
    niemanden als Erwähnung. Eine nachträglich bearbeitete Nachricht erwähnt
    niemanden neu.
  - In einem Kanal, den ein Mitglied nicht sieht, zählt für es nichts, auch
    nicht nachträglich, wenn es später Zugang bekommt.
- **Server-Modus: Mitgliederspalte.** Rechts neben einem offenen Kanal
  steht, wer Zugang zu ihm hat, nach Rolle gruppiert, Abwesende in einer
  eigenen Gruppe am Ende. Bei einem eingeschränkten Kanal erfährt das nur,
  wer ihn selbst sieht. In schmalen Fenstern öffnet der Knopf „Mitglieder“
  die Spalte über dem Text.
- Alle drei sind gebaut und automatisch getestet, aber noch von keinem
  Menschen am Bildschirm gesehen; der Ton wurde noch nie gehört.
- **Server-Modus: Formatierungsleiste, Emoji und mehr Markdown im Chat.**
  - Über dem Eingabefeld steht eine Leiste: Fett, Kursiv, Durchgestrichen,
    Code, Zitat, Liste, Link, Spoiler und Emoji. Sie setzt die
    Markdown-Zeichen um die Auswahl und nimmt sie wieder weg; Strg/Cmd+B,
    +I und +E tun dasselbe von der Tastatur. Der Text bleibt Markdown.
  - Neu dargestellt werden durchgestrichener Text (`~~so~~`), Spoiler
    (`||so||`, verdeckt bis zum Klick, auch in Zitaten und Suchtreffern),
    Überschriften (`# Titel` und `## Titel`, mit Leerzeichen nach der
    Raute) und farbiger Code, wenn der Codeblock eine Sprache nennt
    (```` ```rust ````; 19 gängige Sprachen).
  - Die Emoji-Auswahl hat eine Suche mit deutschen Namen, die zuletzt
    benutzten Emoji (je Gerät) und alle Gruppen. Beim Tippen schlägt das
    Feld nach einem Doppelpunkt und zwei Buchstaben Emoji vor (`:he`).
    Die Liste liegt in der App, es wird nichts aus dem Netz geladen.
    Gezeichnet werden Emoji mit der Schrift des Betriebssystems; sie
    sehen deshalb je System verschieden aus, und ein Linux ohne
    Farb-Emoji-Schrift zeigt Umrisse oder Kästchen.
  - Ein älterer Client zeigt die neuen Zeichen als normalen Text.
- **Server-Modus: Erwähnungen mit @ und #.** Nach einem `@` oder `#` am
  Wortanfang schlägt das Eingabefeld Mitglieder oder Kanäle vor (Pfeiltasten
  und Enter, Tab oder ein Klick wählen aus). Eine gewählte Erwähnung ist im
  Verlauf hervorgehoben und zeigt immer den aktuellen Namen; eine
  Kanalerwähnung öffnet den Kanal, bei einem Funkkanal dessen Chat. Eine
  Nachricht, die dich erwähnt, ist farbig hinterlegt.
  - Eine Erwähnung nennt die Kennung, nicht den Namen: Ein von Hand
    getipptes „@Kira“ bleibt normaler Text. Tragen zwei Mitglieder denselben
    Namen, zeigt die Vorschlagsliste den Anfang ihres Fingerprints.
  - Vorgeschlagen werden nur Kanäle, die du siehst. Ein Kanal, den der Leser
    nicht sieht, erscheint bei ihm als „#unbekannter-kanal“: Der Name kommt
    aus der eigenen Kanalliste, nie aus der Nachricht.
- **Server-Modus: Kanalsymbole.** Textkanäle tragen eine Raute, Funkkanäle
  einen Lautsprecher, Foren eine Themenliste; die bisherigen Wortschilder
  FUNK, TEXT und FORUM sind nur noch Tooltip und Beschriftung für
  Bildschirmleser.
- **Server-Modus: Sichtbarkeit von Kategorien und Kanälen.** Eine Kategorie
  oder ein Kanal (Text, Funk, Forum) ist entweder für alle sichtbar oder
  nur für bestimmte Rollen und einzelne Mitglieder. So entstehen private
  Kanäle, und so sieht zum Beispiel nur die Rolle „Warcrafter“ die
  Kategorie World of Warcraft und nur die Rolle „Citizen“ die Kategorie
  Star Citizen; wer beide Rollen hat, sieht beides. Es gibt nur
  Erlaubnisse: Wer nicht genannt ist, sieht es nicht. Ein Kanal folgt
  seiner Kategorie, solange er keine eigene Einstellung hat; hat er eine,
  gilt nur seine. Einstellen lässt es sich im Menü einer Kategorie oder
  eines Kanals unter „Sichtbarkeit“ (Recht „Kanäle anlegen, ändern,
  löschen“), und beim Anlegen eines Kanals gleich mit, damit ein privater
  Kanal keinen Moment offen ist. Was nicht jeder sieht, trägt ein Schloss.
  - Was du nicht siehst, gibt es für dich nicht: Es fehlt im Kanalbaum, in
    der Suche und im Verlauf, und wer in einem solchen Funkkanal steht, ist
    für dich nicht im Funk. Das setzt der Server durch, nicht die App.
  - Verlierst du die Freigabe, verschwindet der Kanal sofort. Stehst du
    gerade in diesem Funkkanal, endet dein Funk mit „Du hast keinen Zugang
    mehr zu diesem Kanal.“
  - Wer Kanäle verwalten darf, sieht jeden Kanal. Ein privater Kanal ist
    also privat gegenüber Mitgliedern, nicht gegenüber Besitzer und Admins.
  - Die Mitgliederliste bleibt für alle gleich: Jeder sieht weiter alle
    Mitglieder und ihre Rollen.
  - Grenzen: Text und Dateien kann der Betreiber dieses Servers lesen, auch
    in privaten Kanälen. Wer das Moderationsprotokoll lesen darf, liest dort
    die Namen von Kanälen, die er nicht sieht. Flüstern an einzelne Personen
    hängt nicht an Kanälen und erreicht jemanden auch in einem Funkkanal,
    den du nicht siehst; dabei erfährst du, dass die Person im Funk ist,
    aber nicht, in welchem Kanal.
- **Server-Modus: Dateien ablegen und einfügen.** Dateien lassen sich jetzt
  auf einen Text- oder Funk-Chat ziehen oder mit Strg+V / Cmd+V in das
  Eingabefeld einfügen, zum Beispiel ein Bildschirmfoto aus der
  Zwischenablage. Sie landen in derselben Liste wie bei „Datei anhängen“
  (höchstens zehn pro Nachricht). Auf diesem Weg gehen Dateien bis 64 MB;
  für größere bleibt „Datei anhängen“. Wie groß eine Datei sein darf, legt
  weiterhin der Server fest.
- **Server-Modus: „Chat“ in der Funk-Leiste.** Solange du in einem
  Funkkanal bist, öffnet der Knopf „Chat“ in der Leiste unten den Chat
  dieses Kanals, egal welcher Server oder Kanal gerade offen ist. Ein Punkt
  am Knopf zeigt ungelesene Nachrichten.
- **Server-Modus: Rollen und Moderation.** Rollen haben jetzt einen Rang.
  Wer höher steht, kann Mitglieder darunter entfernen (Kick), bannen, in
  einen anderen Funkkanal verschieben und ihnen Rollen geben oder nehmen;
  gegen Gleichrangige und Höhere geht nichts davon, und niemand vergibt ein
  Recht, das er selbst nicht hat. Zwei Rollen sind fertig dabei: Admin und
  Moderator. Eigene Rollen legst du im Server-Menü unter „Rollen“ an. Die
  Aktionen stehen im Rechtsklick-Menü eines Mitglieds; ein Mitglied in einem
  Funkkanal lässt sich auch mit der Maus in einen anderen ziehen.
- **Server-Modus: Bann nach Schlüssel.** Ein Bann sperrt die Identität
  (den Schlüssel) eines Mitglieds, nicht den Namen: Ein neuer Anzeigename
  hilft nicht, eine neue Einladung auch nicht. Die Bannliste zeigt den
  Fingerprint und hebt einen Bann wieder auf.
- **Server-Modus: Stummschalten durch Moderatoren.** Wer das Recht
  „Mitglieder stummschalten“ hat und im Rang höher steht, schaltet ein
  Mitglied im Rechtsklick-Menü stumm. Der Server verwirft dann alles, was
  dieses Mitglied im Funk sendet, im Kanal und beim Flüstern; es hört
  weiter zu. Das gilt, bis ein Moderator es aufhebt, auch wenn das Mitglied
  den Funk verlässt und wiederkommt oder der Server neu startet. Alle sehen
  die Stummschaltung in der Mitgliederliste und im Kanalbaum, das Mitglied
  selbst liest sie in seiner Funk-Leiste. Beides steht im
  Moderationsprotokoll.
- **Server-Modus: Bann mit Adresse.** Beim Bannen lässt sich zusätzlich die
  Adresse sperren, von der das Mitglied gerade verbunden ist (bei IPv6 das
  ganze /64-Netz). Von dort kann sich dann niemand mehr anmelden oder
  beitreten, also auch andere Mitglieder im selben Haushalt oder Netz nicht.
  Ist das Mitglied gerade nicht verbunden, gibt es keine Adresse und es
  wird nur der Schlüssel gesperrt. Die Bannliste zeigt die gesperrte
  Adresse; „Aufheben“ hebt Schlüssel und Adresse zusammen auf. Der Server
  selbst und sein Proxy lassen sich nicht sperren.
- **Server-Modus: Besitz übertragen.** Ein Besitzer kann seine Rolle im
  Rechtsklick-Menü eines Mitglieds an dieses abgeben. Er wird danach Admin
  und kann das nicht selbst rückgängig machen; nur der neue Besitzer kann
  den Besitz zurückgeben.
- **Server-Modus: Moderationsprotokoll.** Wer wen entfernt, gebannt oder
  verschoben hat, welche Rollen sich geändert haben und wer eine fremde
  Nachricht gelöscht hat, steht im Server-Menü unter „Moderationsprotokoll“
  (eigenes Recht).
- **Server-Modus: Serverpasswort aus der App ändern.** Wer den Server
  verwalten darf, setzt, ändert oder entfernt im Server-Menü unter
  „Serverpasswort“ das Passwort, das Neue zusätzlich zur Einladung brauchen.
  Mitglieder bleiben Mitglieder. Ein so gesetztes Passwort gilt ab dann
  anstelle von `SERVER_PASSWORD` aus der Server-Konfiguration; der Server
  speichert davon nur einen Hash.
- **GIF-Suche sucht beim Tippen.** Kein Klick auf „Suchen“ mehr nötig.
- **Server-Modus: Textkanäle.** In einem Kanal mit dem Schild TEXT kannst
  du schreiben und den Verlauf lesen; er bleibt über Neustarts erhalten.
  Eigene Nachrichten lassen sich bearbeiten und löschen, Besitzer können
  auch fremde löschen. Text ist Markdown (fett, kursiv, Code, Zitate,
  Listen, Links); HTML wird nie ausgeführt, sondern als Text gezeigt. Ein
  Link öffnet sich im Browser, und wenn der sichtbare Text etwas anderes ist
  als die Adresse, zeigt subraum die Adresse vorher an. Kanäle mit
  Ungelesenem sind markiert. **Text kann der Betreiber des Servers lesen**;
  das steht über jedem Verlauf.
- **Server-Modus: Suche im Verlauf.** Über jedem Verlauf steht ein
  Suchfeld. Es findet Nachrichten in diesem Kanal oder, mit „alle Kanäle“,
  in allen, die du lesen darfst; Groß- und Kleinschreibung spielt keine
  Rolle. Ein Klick springt zur Nachricht oder öffnet ihren Kanal.
- **Server-Modus: Linkvorschau.** Steht in einer Nachricht ein Link, holt
  der **Server** Titel, Beschreibung und ein Bild der Seite und zeigt sie
  unter der Nachricht. Deine App ruft die fremde Seite dabei nicht auf; sie
  sieht nur die Adresse des Servers. Der Betreiber kann das abschalten.
- **Server-Modus: GIF-Suche über KLIPY.** Hat der Betreiber einen
  KLIPY-Schlüssel eingetragen, öffnet „GIF“ unter dem Eingabefeld eine
  Suche. **Suche und GIFs kommen direkt von KLIPY**, so verlangt es KLIPY:
  KLIPY sieht dabei deine IP-Adresse und deine Suchwörter. Mit „GIFs von
  KLIPY laden AUS“ lädt dieses Gerät ein solches GIF erst nach einem Klick.
- **Server-Modus: Dateien, Bilder und GIFs.** „Datei anhängen“ unter dem
  Eingabefeld hängt bis zu zehn Dateien an eine Nachricht, in Textkanälen
  und im Chat eines Funkkanals. Bilder (PNG, JPEG, WebP) und GIFs bis 10 MB
  erscheinen direkt im Verlauf, GIFs laufen; ein Klick vergrößert. Alles
  andere steht als Zeile mit „Herunterladen“ da und wird nie von subraum
  geöffnet. Ob etwas ein Bild ist, entscheidet der Inhalt der Datei, nicht
  ihr Name. Ab Werk sind 25 MB je Datei erlaubt. **Auch Dateien kann der
  Betreiber des Servers lesen.** Wird die Nachricht gelöscht, löscht der
  Server ihre Dateien.
- **Server-Modus: Auf eine Nachricht antworten.** „Antworten“ an einer
  Nachricht hängt deine nächste Nachricht an sie: Über der Antwort steht,
  wem und worauf du antwortest, und ein Klick springt dorthin. Wird die
  beantwortete Nachricht bearbeitet oder gelöscht, zeigen das auch die
  Antworten.
- **Server-Modus: Chat am Funkkanal.** Jeder Funkkanal hat einen eigenen
  Textverlauf („Chat“ an der Kanalzeile). Lesen und schreiben kann, wer den
  Kanal betreten darf, auch ohne gerade drin zu sein. In einem
  Ende-zu-Ende-verschlüsselten Funkkanal ist nur der Funk so geschützt, der
  Chat nicht; auch das steht dort.
- **Server-Modus: Flüstern.** Im Funk lassen sich bis zu acht Flüsterlisten
  anlegen, jede mit Kanälen und Personen. Solange der Halte-Knopf (oder unter
  Windows die Taste) der Liste gedrückt ist, hören dich genau ihre Empfänger,
  und dein eigener Kanal hört dich nicht. Personen direkt anflüstern darf
  jedes Mitglied, in ganze Kanäle flüstern (Durchsage) nur, wer das Recht dazu
  hat. Wer angeflüstert wird, sieht, von wem und auf welche Art („direkt“,
  „Durchsage“, „Führungskreis“). Flüstern kann der Server nicht mithören. Er
  sieht, wer wem flüstert.
- **Server-Modus: Commander und Führungskreis.** Jeder Funk-Kanal kann einen
  Commander haben (◆ im Kanalbaum). Die Commander der Kanäle einer Kategorie
  bilden den Führungskreis und sprechen über einen eigenen Halte-Knopf
  miteinander. Den Status nimmt man sich mit dem passenden Recht selbst oder
  bekommt ihn von jemandem, der Commander ernennen darf.
- **Server-Modus: Flüstern blockieren.** Rechtsklick auf eine Person →
  „Flüstern blockieren“. Die Sperre gilt für direktes Flüstern dieser Person
  und bleibt auf dem Server gespeichert; Durchsagen und der Führungskreis sind
  davon nicht betroffen.
- **Die App gibt Flüster-Schlüssel nur an Empfänger, die deine Liste erklärt.**
  Nennt der Server jemanden, der weder als Person in deiner Liste steht noch
  laut Kanalliste in einem deiner gelisteten Kanäle ist, wird er im Editor als
  „nicht freigegeben“ angezeigt und hört nichts.
- **Server-Modus: „Nur E2E senden“.** Ein Schalter je Server in der
  Funk-Leiste. Ist er an, sendest du in einen Kanal im Standard-Modus erst
  nach ausdrücklicher Bestätigung; wechselt ein Kanal in den Standard-Modus,
  stoppt eine gehaltene oder eingerastete Sprechtaste sofort. Flüstern ist
  davon nicht betroffen. Die Bestätigung gilt für die laufende Verbindung
  zum Kanal und den aktuellen Modus: Nach einem Verbindungsabbruch, einem
  Kanalwechsel oder einem erneuten Wechsel des Modus fragt subraum wieder.
- **Server-Modus: Fingerabdruck bestätigen.** Rechtsklick auf ein Mitglied →
  „Fingerabdruck bestätigen“ merkt sich den verglichenen Fingerabdruck auf
  diesem Gerät. Zeigt der Server später andere Schlüssel für dieses Mitglied,
  steht dort „GEÄNDERT“, und es bekommt keine Flüster-Schlüssel mehr, bis du
  den neuen Fingerabdruck bestätigst.
- **Sprechtasten für Kanäle.** Rechtsklick auf einen Kanal in der Kanalleiste
  → „Sprechtaste zuweisen…“ (globale Tasten nur unter Windows). Solange die
  Taste gehalten wird, hört dieser Kanal dich — du bleibst in deinem
  Heimat-Kanal und hörst ihn weiter. Dein Heimat-Kanal hört dich dabei nicht
  mit, es sei denn, du hältst zusätzlich PTT. Mehrere Tasten gleichzeitig
  senden an die Vereinigung der Ziele (bis zu 16 Sprechtasten).
- **An alle sprechen.** Der Chip „📢 Alle“ in der Kanalleiste (ebenfalls per
  Rechtsklick belegbar) lässt dich von jedem im Raum hören, egal in welchem
  Kanal.
- **Halte-Knöpfe auf allen Plattformen.** Der „📢 Alle“-Chip und ein 🎙-Knopf
  an jedem Kanal-Chip funktionieren per Maus oder Touch, auch ohne globale
  Tasten (Linux, macOS, Android).
- **Anzeige beim Empfänger.** Spricht jemand von außerhalb in deinen Kanal
  oder an alle, zeigt die Teilnehmerliste „➜ an euren Kanal“ bzw. „📢 an alle“
  an. Der Funk-Klick ertönt jetzt, sobald Ton tatsächlich hörbar wird, nicht
  schon beim Tastendruck.
- Sprechtasten sind reine Halte-Tasten (kein Einrasten), die Mikro-
  Stummschaltung sperrt sie alle. Dieselbe Grundtaste kann nur einmal belegt
  werden, unabhängig von Modifiern: PTT hat Vorrang, jede andere Belegung wird
  mit Hinweis übernommen. Eine einfache linke Maustaste ist als Sprechtaste
  nicht möglich.
- Kanäle sind ein Filter beim Empfänger, keine Vertraulichkeitsgrenze: Jeder
  im Raum bekommt weiterhin alle Pakete und den Raum-Schlüssel.
- Noch nicht dabei: Stream-Deck-/Steuer-API-Befehle für gezieltes Sprechen und
  das gleichzeitige Hören mehrerer Kanäle.
- **Server-Modus (experimentell)** für selbst gehostete Singularity-Server.
  Er ist standardmäßig aus und lässt sich unter Einstellungen → Experte →
  „Server-Modus (experimentell)“ einschalten. Dann bekommt subraum Reiter: der
  gewohnte Mesh-Betrieb bleibt unverändert, daneben gibt es pro Server einen
  Reiter mit Kanalstruktur, Mitgliederliste, Einladungen und Besitzer-Verwaltung.
  Die Identitäten für die Server liegen in einem mit Passphrase geschützten
  Schlüsselbund und lassen sich exportieren und importieren. Funk gibt es
  dort inzwischen (siehe unten); **Text gibt es noch nicht** und wird für den
  Serverbetreiber lesbar sein. Ohne eingeschalteten Server-Modus ändert sich
  nichts.
- **Funk auf Singularity-Servern (experimentell).** Ein Klick auf einen
  Funk-Kanal betritt ihn; unter dem Kanal steht, wer darin ist, und die
  Leiste „Im Funk“ zeigt Kanal, Transportweg, Mikro stumm, Ton aus und
  Verlassen. Es gibt kein Sprecher-Limit: Jeder hört jede Stimme, ein Kanal
  fasst bis zu 100 Personen (`VOICE_CHANNEL_MAX`). Im Server-Funk wird nur
  gesendet, solange PTT gehalten oder eingerastet ist; ein offenes Mikro oder
  eine Sprach-Erkennung gibt es dort nicht. Mikro-Einstellungen, Funkeffekt
  und Lautstärke pro Person gelten wie im Mesh.
  Zwei Modi pro Kanal: Im **Standard** gibt der Server den Schlüssel aus und
  könnte mithören, wie bei TeamSpeak oder Mumble; das Betreten geht sofort. Wer
  das Recht „Verschlüsselten Modus schalten“ hat (bis zu den Rollen: nur der
  Besitzer), kann pro Kanal den **verschlüsselten Modus** einschalten: Dann
  erzeugt jeder Sprecher seinen Schlüssel selbst, es gibt keinen „Chef“, und
  der Server kann nicht mithören. Das Schild `E2E` am Kanal zeigt den Modus,
  und jeder Wechsel erscheint für alle im Kanal als Zeile mit dem Namen dessen,
  der umgeschaltet hat.
  Der Server sieht in beiden Modi, wer wann und wie viel sendet. Ein
  böswilliger Betreiber kann den Modus ausschalten; das ist sichtbar, aber
  nicht verhinderbar. Die Verschlüsselung gilt nur für Funk, nicht für Text.
  Der Ton läuft über UDP (`VOICE_PORT`, `VOICE_PUBLIC_PORT`) und fällt auf
  die normale Verbindung zurück, wenn UDP gesperrt ist (mehr Verzögerung).
  Hinter einem Reverse-Proxy muss der UDP-Port direkt veröffentlicht werden;
  Clients erreichen ihn unter demselben Hostnamen wie den Server, ein Name
  hinter einem CDN-Proxy bleibt deshalb immer im Rückfall.
  Unter dem eigenen Kanal steht jeder, mit dem der eigene Client im Kanal
  spricht (im verschlüsselten Modus: jeder, der Schlüssel bekommt), auch wenn
  der Server ihn in der Kanalliste verschweigt; dann steht dort „nicht in der
  Kanalliste“, und die Leiste warnt dauerhaft. Bricht die Verbindung ab,
  betritt der Client den Kanal nach dem Wiederverbinden selbst wieder; hat
  sich der Modus inzwischen geändert, wird das angezeigt. Ausschalten des
  verschlüsselten Modus fragt vorher nach. Funk und ein Mesh-Raum schließen
  sich aus: Wer im einen ist, wird vor dem Betreten des anderen gefragt.
  Overlay und Stream Deck folgen dem Funk-Kanal; „Trennen“ verlässt dort den
  Funk, und die Sende-Anzeige stimmt auch im Funk.
  Details: `deploy/singularity/README.md`.
- **Tasten auf macOS und Linux.** Sprechtaste, Kanalwechsel, Kanal- und Flüstertasten lassen sich jetzt auch dort belegen. Sie wirken, solange das subraum-Fenster im Vordergrund ist; Maus- und Gamepad-Tasten und Tasten bei laufendem Spiel im Vordergrund gibt es weiterhin nur unter Windows. Bisher wartete „Neu belegen“ dort endlos auf einen Tastendruck.
- **Einstellungen im Server-Bereich.** Das Zahnrad-Menü eines Servers hat den Eintrag „Einstellungen“; dort steht ein Abschnitt „Flüstern und Führungskreis“ mit den Flüsterlisten, ihren Tasten und der Taste für den Führungskreis. Der Knopf für eine neue Liste in der Funk-Leiste heißt jetzt „+ Flüsterliste“.
- **Flüsterlisten haben einen Modus.** „Gruppe“ flüstert an einzelne Personen, „Raum“ in einen oder mehrere Kanäle. Eine Liste ist das eine oder das andere, nicht beides.
- **Flüsterlisten merken sich den Fingerabdruck.** Der Anzeigename hilft nur beim Auswählen; wen eine Liste meint, legt der Fingerabdruck der Person bei der Auswahl fest. Zeigt sie später einen anderen, bekommt sie kein Flüstern, bis du sie neu auswählst. Im Editor steht der Fingerabdruck neben jedem Namen, damit sich gleichnamige Mitglieder unterscheiden lassen.
- **Commander bleibt beim Kanalwechsel.** Wer als Commander auf demselben Server den Funk-Kanal wechselt, wird es im neuen Kanal wieder, sofern der noch keinen hat; sonst sagt es die Funk-Leiste. In den Einstellungen gibt es dafür „Commander werden“ und „Commander abgeben“.
- **Sprech-Anzeige im Kanalbaum.** Der eigene Name leuchtet, solange man sendet; ebenso der Name von jemandem, dessen Flüstern gerade ankommt, auch aus einem anderen Kanal.
- **Server-Verbindung trotz totem IPv6-Eintrag.** Hat ein Server eine IPv6-Adresse im DNS, die nicht erreichbar ist, probiert die App nach 2 Sekunden die nächste Adresse, statt nach 10 Sekunden mit „no answer“ aufzugeben.

### Geändert
- **Server-Modus: Fragen vergeben Rollen, eingerichtet von der Frage aus.**
  Unter Servereinstellungen → Aufnahme wählt man die Rolle jetzt direkt an
  der Antwort (etwa „Spielst du Star Citizen?“: Ja → Citizen, Nein → keine
  Rolle). Passt eine Rolle nicht, steht dort der genaue Grund (zum Beispiel
  „Rang 100 statt 0“), und „Passend machen“ setzt sie nach einer Rückfrage
  auf Rang 0 mit den erlaubten Rechten. Eine Rolle an einer Antwort wird beim
  Speichern von selbst freigegeben. Neu ist der Knopf „Ja/Nein-Frage“, und
  Fehler erscheinen erst beim Speichern. „Frei wählbare Rollen“ steht jetzt
  unter den Fragen und heißt „Freigegebene Rollen“.
- **Deutlichere Linien und Felder in der ganzen App.** Ränder von
  Eingabefeldern, Auswahllisten und Knöpfen sind heller und heben sich klar
  vom Hintergrund ab, Felder haben einen leicht abgesetzten Grund, Trennlinien
  sind besser sichtbar, und grauer Hilfstext ist heller und damit auch auf
  grauen Flächen gut lesbar.
- **Server-Modus: Servereinstellungen aufgeräumt.** Der Inhalt beginnt
  direkt neben der Abschnittsliste statt mittig und nutzt mehr Breite. Die
  Rechte einer Rolle stehen in vier Gruppen (Grundlagen, Moderation, Funk,
  Verwaltung), je mit der Zahl der gesetzten Rechte, und bei genug Platz
  nebeneinander.
- **Server-Modus: Servereinstellungen als eigene Seite über die volle
  Breite.** Servername, Serverpasswort, Aufnahme, Rollen, Einladungen,
  Bannliste und Moderationsprotokoll öffnen sich nicht mehr als kleine
  Fenster, sondern als eine Seite anstelle von Kanalbaum und Text; links die
  Abschnitte, die deine Rechte erlauben. ✕ oder Escape führt zurück in den
  Kanal, in dem du warst. Wer etwas Ungespeichertes stehen hat, wird vor dem
  Wechsel des Abschnitts, dem Schließen und dem Wechsel zu einem anderen
  Reiter gefragt; ein eben erzeugter Einladungslink ebenso. Das
  Moderationsprotokoll ist eine Tabelle mit Filter, in „Aufnahme“ führt eine
  Sprungleiste zu Regeln, Willkommen, Startkanal, Rollen und Fragen, und in
  breiten Fenstern stehen Rollenliste und Editor nebeneinander. Passwort
  entfernen, Bann aufheben und Einladung widerrufen fragen jetzt einmal nach.
- **Server-Modus: Zahnrad-Menü aufgeräumt.** Oben „App-Einstellungen“
  (Audio, Tasten) und „Servereinstellungen“, darunter durch Linien getrennt
  Anzeigename, Regeln und „Kanäle & Rollen“, die Erwähnungs-Schalter,
  Besitzer-Code, Identität und Passphrase, ganz unten das Verlassen.
- **Server-Modus: „§ Regeln“ im Kanalbaum.** Solange auf einem Server Regeln
  gelten, steht über den Kanälen eine Zeile „§ Regeln“, die sie jederzeit
  zeigt; wartet eine neue Fassung auf deine Zustimmung, steht dort „neu“.
- **Server-Modus: Bedienbarkeit, die erste Runde.**
  - Angefangener Text, Anhänge, das Antwortziel und fehlgeschlagene
    Nachrichten bleiben je Kanal erhalten, wenn du den Kanal wechselst oder
    die Verbindung abreißt. Ohne Verbindung bleibt der Kanal stehen, die
    Meldung dazu steht darüber, und du kannst weiterschreiben.
  - Das Serverpasswort wird beim Beitritt nur noch abgefragt, wenn der
    Server eines verlangt, und zwar im zweiten Schritt beim Namen.
  - Ein Punkt am Reiter zeigt Server mit ungelesenen Nachrichten; im
    Verlauf steht „Neu seit deinem letzten Besuch“ über der ersten neuen
    Nachricht.
  - Flüstern heißt überall gleich: Listen „An Personen“ und „Durchsage (in
    Kanäle)“, beim Empfänger „an dich“ und „Durchsage“, das Recht
    „Durchsagen in Kanäle machen“. Die Rechte der Führungsrolle heißen
    „Commander sein“ und „Commander ernennen“. Der Editor sagt jetzt, dass
    der eigene Kanal beim Flüstern nicht mithört, und der Tooltip einer
    Flüstertaste nennt, wer gerade zuhört.
  - Wer von einem Moderator stummgeschaltet ist, sieht einen gesperrten
    Sprechknopf „Stumm (Moderation)“ statt „SENDET“.
  - Kleinigkeiten: Die Statuszeile zeigt die höchste eigene Rolle statt
    immer „Mitglied“; „Forum“ ist beim Anlegen eines Kanals ausgegraut, bis
    es das Forum gibt; die Funkleiste markiert einen Kanal im Standard-Modus
    mit STANDARD, beide Marken erklären sich per Tooltip; „Liste löschen“
    fragt nach; der Hinweis zum Besitzer-Code nennt den richtigen Weg
    (`subraum-singularity owner-code`).
- **Server-Modus: Fremde Nachrichten löscht nur, wer im Rang höher steht.**
  Bisher reichte das Recht „Nachrichten anderer löschen“, sodass ein
  Moderator die Nachricht eines Besitzers löschen konnte. Jetzt gilt die
  Rangregel der übrigen Moderation: Das Recht und ein höherer Rang als der
  Verfasser. Eigene Nachrichten löscht weiterhin jeder selbst. Die Regel
  prüft der Server; ein Server-Update genügt, das Protokoll bleibt 12.
- **Webseite: Entwicklungsstand und Zielbild.** Die Startseite zeigt jetzt,
  was veröffentlicht ist, was im Test läuft und was geplant ist, und
  beschreibt das Zielbild: das Mesh für die spontane Session, daneben
  Singularity als dauerhafter Server zum Selbsthosten. Dort steht auch, was
  der Betreiber eines Servers sehen kann und was nicht.
- **Hinweis zum verschlüsselten Modus im Server-Funk genauer.** Statt „Der
  Server kann diesen Kanal nicht mehr mithören“ heißt es jetzt: „E2E für die
  angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht
  Verbindungsdaten.“
- **Einladungen:** Neben der PIN steht jetzt, was abläuft: Link und PIN gelten,
  solange jemand im Raum ist, höchstens 24 Stunden. Wer seine Zugangsdaten
  schon hat, kann dem Raum auch danach wieder beitreten.
- **Stummschalten bricht einen laufenden langen Tastendruck ab.** Wer die
  Sprechtaste gedrückt hält und dabei das Mikro stumm schaltet, rastet nicht
  mehr nachträglich ins Dauersenden ein.
- **Ein eingerastetes Dauersenden endet mit der Mesh-Sitzung**, statt in die
  nächste Sitzung mitgenommen zu werden.
- **Ein zweiter Verbindungsaufbau zum Mesh wartet**, bis der erste fertig
  ist, statt gleichzeitig ein zweites Mal Mikrofon und Lautsprecher zu öffnen.

### Behoben
- **„Um wie viel leiser“ steht bei einer frischen Installation auf 75 %.**
  Bisher zeigte der Regler 0 %, solange ihn noch niemand bewegt hatte: Andere
  Apps wurden dann gar nicht leiser, obwohl die Absenkung eingeschaltet war.
  Wer 0 % selbst eingestellt hat, behält 0 %.
- **Fußzeile zur Verschlüsselung:** Vor „· Schlüssel-Generation“ fehlte das
  Leerzeichen („by session· Schlüssel-Generation“).
- **Server-Modus: Mehr Platz für den Kanalnamen im Kanalbaum.** In einem
  Funkkanal mit E2E-Marke und Schloss blieb für den Namen so wenig Breite,
  dass er ab etwa 12 Zeichen abgeschnitten wurde. Die Abstände in der Zeile
  sind enger, der Name bekommt rund ein Drittel mehr Platz. Wird er trotzdem
  gekürzt, zeigt der Tooltip den vollen Namen.

### Sicherheit
- **Angeheftetes Zertifikat (`CERT_SHA256`): Die Gegenstelle muss jetzt auch
  den Schlüssel dazu besitzen.** Betrifft nur, wer für den
  Signalisierungsserver ein Zertifikat angeheftet hat (selbst betriebener
  Server mit selbstsigniertem Zertifikat); Verbindungen ohne Anheftung, etwa
  zu `subraum.cc`, wurden schon immer vollständig geprüft. Bisher verglich
  die App nur den Fingerabdruck des vorgezeigten Zertifikats und prüfte nicht,
  ob die Gegenstelle den privaten Schlüssel dazu hat. Das Zertifikat ist
  öffentlich; wer sich in die Verbindung setzen konnte, konnte es vorzeigen
  und sich so als der Signalisierungsserver ausgeben (Teilnehmerliste und
  Verbindungsaufbau mitlesen und verändern). Jetzt wird die Signatur des
  TLS-Handshakes gegen den Schlüssel des angehefteten Zertifikats geprüft,
  mit TLS 1.2 und 1.3. Der Fingerabdruck bleibt derselbe, es ist nichts
  umzustellen.
- **Abhängigkeiten mit bekannten Lücken aktualisiert.** Singularity-Server:
  SQLite/SQLCipher über `rusqlite` 0.44 (behebt eine Lücke im mitgelieferten
  SQLite). Überall: `serde_json` 1.0.157 (unter anderem ein Stapelüberlauf
  beim Lesen fremder Eingaben), `tokio` 1.54, `url` 2.5.9. App: `cookie`
  0.18.3, `rustix` 1.1.6, `quick-xml` 0.42. Stream-Deck-Plugin: `ws` 8.23
  (Speichererschöpfung durch Pong-Antworten) und `semver` 7.8.6. Tauri 2.13
  bringt `tao` 0.38 und `glib` 0.22 mit, damit sind auch diese beiden
  Meldungen erledigt. Unsere eigenen Schlüssel (Identität, Schlüsseltausch)
  rechnen jetzt mit `curve25519-dalek` 5.1 (`x25519-dalek` und
  `ed25519-dalek` 3); gespeicherte Identitäten bleiben gültig. Die
  Mesh-Verbindung läuft jetzt auf der neuen `webrtc`-Linie (0.21); damit
  sind auch die alte `curve25519-dalek` 4 und `crypto-bigint` aus dem
  DTLS-Teil verschwunden, und der Abgleich mit der OSV-Datenbank meldet für
  beide Lockfiles keine Lücke mit verfügbarer Korrektur mehr. Die
  Umstellung ist mit Tests und einem Mesh aus drei Teilnehmern in
  Containern geprüft, noch nicht mit echten Geräten, unter Windows oder
  hinter einem echten NAT. Bekannte Einschränkung: über IPv6-Adressen aus
  dem privaten Bereich (fc00::/7) wird keine Verbindung mehr aufgebaut;
  IPv4 und öffentliches IPv6 gehen wie bisher.
- **Singularity-Server: Dateiübertragungen belegen nur noch begrenzt
  Arbeitsspeicher.** Ein Download gab seinen Platz unter den vier
  gleichzeitigen Übertragungen frei, sobald die Antwort begonnen hatte; wer
  langsam las und immer neue Downloads anforderte, konnte so beliebig viele
  Dateien im Speicher des Servers halten. Jetzt behält eine Übertragung ihren
  Platz, bis das letzte Byte übergeben ist, und wird abgebrochen, wenn der
  Leser 20 Sekunden nichts abnimmt oder sie insgesamt zu lange dauert (30
  Sekunden plus die Zeit der Datei bei 32 KiB/s). Dasselbe Zeitlimit gilt für
  Uploads (Antwort 408). Beim Versiegeln und Öffnen entsteht keine dritte
  Kopie der Datei mehr. Das Format auf dem Datenträger ist unverändert.
- **Server-Modus: „Nur E2E senden“ sperrt im Funk selbst.** Die Sperre sitzt
  jetzt dort, wo gesendet wird, nicht mehr nur in der Oberfläche. Auch wenn
  die Oberfläche hängt oder eine Taste gehalten wird, verlässt in einem
  Standard-Kanal ohne deine Bestätigung kein Sprachpaket das Gerät.
- **Server-Modus: Flüsterlisten und Fingerabdrücke werden gemeinsam
  übergeben und im Funk geprüft.** Listen und die erwarteten Fingerabdrücke
  gehen in einem Schritt an den Funk; der vergleicht sie selbst mit der
  Mitgliederliste, auch nach jedem Wiederverbinden. Solange nichts Gültiges
  übergeben ist, gibt der Funk an niemanden Flüster-Schlüssel heraus, und
  die Flüstertasten bleiben aus. Schlägt die Übergabe fehl, steht das in der
  Funk-Leiste.
- **Signalisierungsserver hinter einem Proxy:** Mit `TRUSTED_PROXIES` bekommt
  jeder Nutzer wieder sein eigenes Limit für Erstellen und Beitreten. Vorher
  teilten sich hinter einem Docker-Port alle ein gemeinsames.
- **Singularity-Server:** Die Warteschlange je Verbindung ist begrenzt; ein
  Client, der nicht mehr liest, wird getrennt statt den Server Speicher zu
  kosten.
- **Lokale Steuer-Schnittstelle (Stream Deck):** `control.json` ist nur noch
  für den eigenen Benutzer lesbar; Verbindungen ohne Anmeldung werden nach
  fünf Sekunden geschlossen, zu große Nachrichten und zu viele Verbindungen
  abgelehnt.
- **Download-Spiegel:** Ein Installer wird nur noch veröffentlicht, wenn für
  genau diese Datei eine passende Prüfsumme vorliegt; fehlt die Prüfsummen-
  liste oder ist sie nicht abrufbar, bricht der Abgleich ab.
- **Deployment:** Das TURN-Secret steht nicht mehr in einer versionierten
  Datei; Zertifikate und Schlüssel gelangen nicht mehr in den Build-Kontext.
  Platzhalter-Secrets (`change-me…`) verhindern den Start.

### Intern
- **Abhängigkeiten mit Sicherheitshinweisen aktualisiert** (Dependabot-Fund
  nach dem 0.4.0-Push): `rustls` 0.23.46 (u. a. ein Downgrade des
  Post-Quantum-Schlüsselaustauschs durch eine unauthentifizierte
  ServerHello), `rustls-webpki`, `webpki-roots` (ausgemusterte emSign-
  Zwischenzertifikate), `h2`, `anyhow`, `event-listener`, `aws-lc`; im
  Icon-Werkzeug des Stream-Deck-Plugins `sharp` 0.35.5. Offen bleiben
  `quick-xml` 0.39 und `glib` 0.18 — beides Abhängigkeiten von Tauri, ein
  Fix braucht ein Tauri-Update.

## v0.4.0 — 2026-10-22

Ergebnis eines vollständigen Code-Audits (`docs/AUDIT-2026-10-18.md`), plus
der Bruch mit älteren Versionen.

### Breaking
- **Alle Teilnehmer müssen auf diese Version aktualisieren.** Ab jetzt gibt es
  keine Kompatibilität mehr zu älteren subraum-Versionen — weder zum Server
  noch zwischen Mitspielern. Der Server weist eine ältere Version beim
  Beitritt mit der Meldung „Diese subraum-Version passt nicht zum Server“ ab;
  ein Mitspieler mit älterer Version würde in der Sitzung nicht gehört und
  könnte nicht chatten. Technisch: Das Protokoll trägt jetzt eine
  Versionsnummer (Generation 2), das Join-Geheimnis ist Pflicht, und der
  Lesepfad für Chat-Nachrichten alter Versionen ist entfernt. Künftige
  Protokolländerungen erhöhen die Nummer, ohne Übergangsphase.

### Neu
- **Fingerabdruck pro Teilnehmer.** Für jeden Mitspieler zeigt subraum einen
  Fingerabdruck der verschlüsselten Verbindung. Vergleicht ihn über einen
  anderen Kanal (z. B. am Telefon), um sicherzugehen, dass niemand dazwischen
  sitzt. Der Server bleibt trotzdem die Vertrauensgrenze.
- **Rückfrage bei Direktlinks zu fremden Servern.** Ein `subraum://`-Link, der
  auf einen anderen Server als `subraum.cc` oder `squadlink.raumdock.org`
  zeigt, verbindet erst nach Bestätigung.
- **Join-Geheimnis pro Verbindung.** Niemand kann mehr mit dem Namen eines
  anderen Mitglieds beitreten und dessen Verbindung übernehmen; der Server
  meldet dann „Name bereits vergeben".

### Behoben
- **Nach einem fehlgeschlagenen Verbindungsversuch blieb das Mikrofon offen.**
  Bei falscher Adresse, nicht erreichbarem Server oder falscher PIN lief die
  Aufnahme im Hintergrund weiter, bei jedem weiteren Versuch eine mehr. Jetzt
  wird sie beim Abbruch sauber beendet.
- **Eine verlorene Verbindungsanfrage wurde nie wiederholt.** Ging das erste
  Angebot an einen Mitspieler verloren, blieb die Verbindung dauerhaft im
  Aufbau stecken, obwohl die Meldung „Neuaufbau läuft automatisch" versprach.
  Der automatische Neuaufbau greift jetzt auch in diesem Fall.
- **Wer die Sitzung verließ, wurde beim Verlassen manchmal selbst
  hinausgeworfen.** Bei einem Reconnect konnte die alte, noch halb offene
  Verbindung die neue aus dem Raum entfernen. Beide Fälle sind getrennt.
- **Ein Server, der nicht antwortet, fror Sprechtaste, Chat und
  Verbindungsaufbau ein.** Der Verbindungsversuch hat jetzt ein Zeitlimit von
  zehn Sekunden, und eine stumm gewordene Verbindung wird nach einer Minute
  als tot erkannt und neu aufgebaut.
- **Nach dem Verlassen blieben andere Programme leise.** Die Liste der
  Teilnehmer wurde beim Verlassen nicht geleert, deshalb hielt das Absenken
  anderer Programme an. Der Startbildschirm behauptete außerdem weiter
  „DTLS-SRTP + PQC".
- **Mitspieler, die während einer Signaling-Störung gingen, blieben als
  Geister in der Sitzung** und hörten weiter mit dem alten Schlüssel. Beim
  Wiederverbinden wird die Teilnehmerliste jetzt abgeglichen und der Schlüssel
  rotiert.
- **Ein Direktlink während einer laufenden Sitzung warf die Oberfläche auf
  den Startbildschirm,** während die Sitzung im Hintergrund weiterlief. Der
  Link wird jetzt ignoriert, solange eine Sitzung läuft.
- **Auf dem Mac tat „Herunterladen" im Update-Hinweis nichts.**
- **Stream Deck:** Nach einem Neustart von subraum blieb das Plugin mit
  veraltetem Token offline hängen, statt sich neu zu verbinden.
- **Server:** Ein Mitglied konnte die Schlüsselrotation über eine zweite
  Verbindung beliebig oft auslösen und damit alle Verbindungen immer wieder
  unterbrechen. Sechs falsche PIN-Eingaben sperrten eine Sitzung bis zu 24
  Stunden; die Sperre läuft jetzt nach zehn Minuten ab. `TLS_DISABLE=0`
  schaltete TLS **ab**; nur `1`/`true` zählt noch. Der private Schlüssel wird
  nur noch für den Eigentümer lesbar abgelegt.
- **Server:** Die Begrenzung pro IP wertet jetzt den letzten Eintrag von
  `X-Forwarded-For` aus, den der vorgeschaltete Proxy selbst anhängt, statt
  den ersten, den ein Angreifer frei wählen konnte.
- **Klartext-Audio wird nur noch vor dem ersten Schlüssel akzeptiert.**
  Danach werden unverschlüsselte Frames verworfen und auch nicht mehr
  gesendet.
- **Schlüsselwechsel in schneller Folge ließen Audio aussetzen.** Mehrere
  Rotationen kurz hintereinander verwarfen Frames der Zwischengenerationen;
  jetzt werden zwei vorherige Schlüssel-Generationen weiter akzeptiert.
- **Zwei gleichzeitige Verbindungsangebote ließen den Aufbau scheitern.**
  Schickten sich zwei Mitspieler beim Neuaufbau gleichzeitig ein Angebot,
  wurde das zweite abgelehnt; der Konflikt wird jetzt aufgelöst.
- **Wer die Sitzung verlässt, meldet das sofort** statt erst nach dem
  Zeitlimit des Servers; die anderen sehen den Abgang ohne Verzögerung.
- **Großgeschriebene Schemata (`WSS://`) umgingen das Zertifikats-Pinning.**
  Solche Adressen wurden ohne Pin verbunden; sie werden jetzt mit „ungültige
  Server-Adresse" abgelehnt.
- **Serverless-Modus:** Eingaben werden geprüft, und umgebrochene Codes
  (mit Zeilenumbrüchen oder Leerzeichen) werden jetzt akzeptiert.
- **Windows:** Die Absenkung anderer Programme (Ducking) bleibt nicht mehr
  hängen, wenn Sprechen und Loslassen schnell wechseln. Ungetestet auf
  Windows, Rückmeldung erwünscht.
- **Windows:** Stream-Deck-Sprechtaste und Tastatur-Sprechtaste arbeiten
  jetzt zusammen: Loslassen der einen beendet das Senden nicht, solange die
  andere gehalten wird. Ungetestet auf Windows, Rückmeldung erwünscht.

### Intern
- **Eine Testsuite für alles.** `bash e2e/test-all.sh` fährt Clippy (Warnungen
  sind Fehler) und Unit-Tests für Protokoll, Server, Engine und Tauri-Shell,
  dazu `tsc` + `vitest` für die Oberfläche und `node --test` + den
  Fake-Deck-Harness für das Stream-Deck-Plugin — lokal in Docker oder auf
  einem CI-Runner (`.github/workflows/test.yml`, `.gitlab-ci.yml`). Die
  Oberfläche hat damit zum ersten Mal Unit-Tests; ihre reinen Hilfsfunktionen
  liegen jetzt in `src/lib/`.
- Toter Code und alle Clippy-Funde entfernt; der Windows-Tastenkombinations-
  Code ist sauber auf Windows begrenzt.
- Die blockierende `pnpm audit`-Prüfung im Windows-Build war rot (Advisories
  in `vite` und drei transitiven Paketen) und hätte den Release-Build
  verhindert; die Pakete sind auf bereinigte Versionen gepinnt.

## v0.3.4 — 2026-08-11

### Behoben
- **F3 öffnete ein Suchfeld, F7 fragte nach „Tastaturnavigation" — beides
  Browser-Funktionen, die in subraum nichts zu suchen haben.** Das Fenster von
  subraum wird unter Windows von einer eingebauten Browser-Komponente
  gezeichnet, und die brachte ihre eigenen Tastenkürzel mit: F3 legte eine
  Suchleiste über die laufende Sitzung, F7 einen Dialog zur Tastaturnavigation,
  F5 hätte die Oberfläche mitten im Gespräch neu geladen. Gemeldet von einem
  Nutzer. Diese Kürzel sind jetzt abgeschaltet — im Hauptfenster wie im
  Overlay. Textbearbeitung (Kopieren, Einfügen, Alles markieren) und die
  Tasten von subraum selbst bleiben unverändert.

## v0.3.3 — 2026-08-09

### Geändert
- **Die Meldung über eine tote Verbindung sagt jetzt auch, woran es lag.** Bisher
  stand da nur, dass zu jemandem keine Verbindung besteht. Von außen sehen zwei
  völlig verschiedene Fälle gleich aus: Die Gegenstelle hat nie geantwortet (ein
  verlorener Verbindungsaufbau — behebt sich meist beim automatischen
  Neuaufbau), oder beide Seiten haben Adressen ausgetauscht und trotzdem kam
  keine Route zustande (der Weg dorthin ist blockiert, typischerweise ein
  strenger Router). Die App unterscheidet das jetzt und schreibt den Grund in
  die Meldung, samt der Adresstypen beider Seiten. Wer meldet „ich höre X
  nicht", kann damit sagen, welcher der beiden Fälle es war.

## v0.3.2 — 2026-08-09

### Behoben
- **Teilnehmer, zu denen keine direkte Verbindung zustande kam, standen stumm in
  der Liste — ohne jeden Hinweis.** Kam die Peer-Verbindung nie zustande oder
  brach sie später weg, hat die App das weder gemerkt noch gemeldet: kein Ton in
  beide Richtungen, und nichts, was den Zustand von einer stillen Runde
  unterschieden hätte. Jetzt erkennt die App den toten Draht, baut die
  Verbindung selbstständig neu auf (gestaffelt, damit nicht beide Seiten
  gleichzeitig neu aufbauen) und schreibt bis dahin **KEINE VERBINDUNG** hinter
  den Namen, dazu eine Zeile im Protokoll. Kommt die Verbindung zurück, sagt die
  App auch das.
- **Selbst angelegte Kanäle erschienen nicht bei allen.** Kein eigener Fehler,
  sondern dieselbe Ursache: Kanal-Meldungen laufen über genau diese
  Direktverbindung. Wer nicht verbunden war, bekam den Kanal nie zu sehen. Mit
  dem automatischen Neuaufbau löst sich das mit.

### Intern
- Der End-to-End-Testaufbau (drei echte Clients plus Server in Docker) war seit
  dem Desktop-Testlauf defekt und baute das falsche Abbild. Wieder in Betrieb.

## v0.3.1 — 2026-08-08

### Geändert
- **Das Hauptfenster zeigt jetzt nur noch, was du im Gefecht brauchst.** Die
  Netz-Leiste (P2P-Anzahl, Bandbreite, Neu-verschlüsseln-Button) und die
  Verschlüsselungs-Fußzeile sind standardmäßig ausgeblendet. Beide Zeilen waren
  für die meisten reine Zahlenkolonnen, und die Fußzeile stand fest im Bild,
  ohne dass man je etwas damit machen konnte. Wer die Werte sehen will, schaltet
  sie unter **Einstellungen › Experte › Oberfläche** wieder ein — nichts ist
  verschwunden, es steht nur nicht mehr ungefragt da. Neu verschlüsseln geht
  weiterhin über das Expertenmenü.
- **Link und PIN stehen nicht mehr offen auf dem Schirm.** Statt der Box mit
  Adresse und sechsstelligem Code sitzt oben in der Titelleiste ein
  📋-Knopf, der beides in die Zwischenablage legt und kurz auf ✅ wechselt.
  Wer streamt, muss nichts mehr verbergen, weil nichts mehr zu verbergen ist —
  der Streamer-Modus im Verbindungsfenster bleibt für die Ansicht davor.
- **Mikrofon und Ton sind als Symbole nach oben gewandert.** Die drei breiten
  Knöpfe unter Push-to-Talk sind weg; Mikro und Ton stehen jetzt neben dem
  Zahnrad, stumm wird rot. Das schafft Platz für die Teilnehmerliste.
- **Der Push-to-Talk-Knopf ist kleiner** und steht mittig auf seiner eigenen
  Breite statt über die ganze Spalte. Wer die alte Größe lieber mag, stellt sie
  unter Experte › Oberfläche zurück.
- **Die Kopfzeile ist die Kommandozeile der App geworden.** Wortmarke links,
  rechts eine Reihe gleich großer Symbolknöpfe — teilen, neu verschlüsseln,
  Mikrofon, Ton, Einstellungen — dann „Verlassen" und, hinter einem Trenner
  ganz außen, der Verbindungspunkt. Der Punkt steht damit allein für den
  Zustand: grün verbunden, kupfern beim Senden. Das Wort „VERBUNDEN" daneben
  ist entfallen, den Zustand liest man am Punkt oder im Tooltip.
- **Neu verschlüsseln sitzt jetzt als Schlüsselsymbol in der Kopfzeile** statt
  in der ausgeblendeten Netz-Leiste. Der zugehörige Schalter im Expertenmenü
  ist damit hinfällig und entfernt.
- **Symbole statt Emoji.** Die Kopfzeile nutzt Tabler-Linien-Symbole, die auf
  jedem System gleich aussehen; Emoji werden von Windows, Linux und macOS
  unterschiedlich gezeichnet.

### Hinzugefügt
- **Darstellungsgröße einstellbar** (Einstellungen › Experte): 90 %, 100 %,
  110 %, 125 % oder 150 %. Skaliert die gesamte Oberfläche, nicht nur die
  Schrift — Knöpfe, Abstände und Symbole wachsen mit. 100 % bleibt Standard,
  bestehende Fenster ändern sich beim Update also nicht.
- **Dauersenden per Langdruck oder Doppeltipp.** Den Push-to-Talk-Knopf halten
  überträgt, solange du hältst — hältst du länger als 0,7 Sekunden, rastet er
  ein und sendet weiter, bis du erneut drückst. Dasselbe macht ein doppeltes
  schnelles Antippen deiner PTT-Taste. Beide Richtungen quittiert ein kurzer
  Zweiklang, der nur auf deinen eigenen Kopfhörern läuft und bewusst anders
  klingt als der Funk-Klick: aufsteigend beim Einrasten, absteigend beim Lösen.
  Der Knopf zeigt derweil **🔒 DAUERSENDEN**. Ersetzt den bisherigen Knopf
  „Toggle senden".

## v0.3.0 — 2026-08-08

### Added
- **Die App trägt jetzt dasselbe Markenbild wie die Website.** Farben,
  Schriften und Zustände folgen dem RDOC-Markenhandbuch v2.2: Space als Grund,
  Kupfer ausschließlich für die eine primäre Aktion je Ansicht (Session
  erstellen, Push-to-Talk), Patina für Struktur — Kanäle, Sektionen, PIN,
  Chat-Namen, Netzwerte. Zustände nutzen die Funktionsfarben und stehen immer
  neben ihrem Wort. Michroma setzt die Wortmarke, IBM Plex Sans und Mono den
  Rest; alle vier Schnitte liegen in der App, es wird nichts nachgeladen. Die
  neun Leucht-Schatten und der Farbverlauf sind raus — das Handbuch schließt
  Glühen, Schatten und Verläufe aus. Im Verbindungsfenster steht jetzt das
  RDOC-Signet.
- **Zweite Markenfarbe auf der Website.** Das Markenhandbuch v2.2 hat Patina
  (`#4FB5B5`, im Hellen Patina Deep `#175F63`) als Zweitakzent ergänzt. Vorher
  trug die Seite genau eine Buntfarbe, und alles, was nicht die primäre Aktion
  war, fiel auf Grau zurück — Struktur, Daten und Sektionen sahen gleich aus.
  Patina trägt jetzt Sektionsmarken, Tabellenköpfe, die Schrittnummern, Links
  und die Datenebene im Schema. Kupfer bleibt ausschließlich die eine primäre
  Aktion, Patina wird nie zum Zustand und nie zum Ring.
- **Website im RDOC-Markendesign**: subraum.cc folgt jetzt dem
  RDOC-Markenhandbuch v2.2 — Palette (Space/Graphite/Steel/Off-White, Kupfer
  ausschließlich für die primäre Aktion), Überschriften in Michroma, Fließtext
  in IBM Plex Sans, technische Labels in IBM Plex Mono (alle im Server
  eingebettet, kein externer Font-Host), RDOC-Wortmarke im Footer.
- **Heller Modus für die Website.** Die Seite folgt der Systemeinstellung und
  nutzt im Hellen die eigens gemessene Palette des Handbuchs — nicht die
  invertierte dunkle. Kupfer wechselt dabei auf Copper Deep, weil das normale
  Kupfer auf hellem Grund nur 2,65 : 1 erreicht.
- **Stream-Deck-Integration**: eigenes Elgato-Plugin (`subraum.streamDeckPlugin`,
  Stream Deck ≥ 6.4) mit Live-Status auf den Tasten — Push-to-Talk halten
  (leuchtet beim Senden), Mikro stumm, Deafen, Funkkanal-Direktwahl und
  vor/zurück, Lautstärke ±5 %, Session neu verschlüsseln, Session verlassen.
  Null Konfiguration: Plugin findet die laufende App selbst. Unterbau ist eine
  **lokale Steuer-Schnittstelle** (WebSocket, nur 127.0.0.1, Token rotiert bei
  jedem Start), die auch Bitfocus Companion oder eigene Skripte nutzen können —
  Protokoll in `docs/STREAMDECK.md`. Mikro-stumm gilt auch für Deck-PTT.
- **Funk-Effekt** (Experte, standardmäßig aus): färbt alle **eingehenden**
  Stimmen wie ein Funkgerät — Bandpass plus leichte Sättigung. Vier Regler:
  **FX Tiefen abschneiden** (50–1000 Hz), **FX Höhen abschneiden**
  (1,2–12 kHz), **Saturation** und **FX Destruction** (Dezimierung +
  Quantisierung, das „kaputtes Handfunkgerät"-Kratzen). Wirkt nur lokal beim
  Hörer: Gesendetes bleibt unverändert. Der Mikrofon-Selbsttest läuft durch den
  Effekt mit — so lässt er sich ohne Gegenstelle probehören. Einstellungen
  bleiben gespeichert.

### Fixed
- **Schließen schließt jetzt wirklich.** Das X des Hauptfensters beendet die
  App vollständig — vorher blieb das (unsichtbare oder sichtbare)
  In-Game-Overlay-Fenster übrig und hielt den Prozess samt Audio am Leben.
- **Irreführender Hinweis entfernt.** Die Warnung „Sprach-Schlüssel nicht
  erhalten" empfahl, das TURN-Relay zu aktivieren — das es serverseitig gar
  nicht gibt. Jetzt empfiehlt sie, was wirklich hilft: „Session neu
  verschlüsseln" (baut jede Verbindung neu auf und verteilt den Schlüssel
  erneut), sonst Session-Neubeitritt des Schlüssel-Verwalters (der Teilnehmer
  mit dem ★ in der Verschlüsselungs-Zeile).

## v0.2.1 — 2026-07-30

### Fixed
- **Teilnehmer hörten sich teilweise gar nicht.** Betrifft alle Versionen ab
  v0.1.35 (Einführung der PQC-Sprachverschlüsselung) — wer von v0.1.34 oder
  älter direkt auf v0.2.0 gewechselt ist, hat es beim Umstieg bemerkt.
  Der Raum-Schlüssel wird vom Teilnehmer mit der kleinsten ID verwaltet, und
  diese IDs sind zufällig — wer später beitritt, kann also der neue Verwalter
  werden. Er begann dann bei **Generation 1**, die alle anderen als veraltet
  verwarfen, weil sie längst höher standen. Folge: dieser eine Teilnehmer
  versiegelte mit einem Schlüssel, den niemand hatte, und konnte umgekehrt
  niemanden öffnen — **in beide Richtungen stumm**, bis er den Raum verließ,
  während der restliche Raum normal weiterlief.
  Jetzt melden die Mitglieder dem Verwalter die laufende Generation (versiegelt
  über die paarweise PQC-Session) und er prägt darüber. Ältere Clients ignorieren
  diese Meldung folgenlos, gemischte Räume funktionieren also weiter.

### Added
- **Hinweis, wenn der Sprach-Schlüssel ausbleibt.** Der Schlüssel läuft
  ausschließlich über die direkte Verbindung zum Verwalter. Ist ausgerechnet
  dieser eine Teilnehmer nicht erreichbar (ohne Relay hinter striktem NAT),
  bekommt man keinen Schlüssel, obwohl alle anderen Verbindungen stehen — man
  wird gehört, hört aber selbst nichts. Statt still taub zu bleiben, sagt die App
  das nach 8 Sekunden und empfiehlt, das Relay (TURN) einzuschalten.

## v0.2.0 — 2026-07-28 — Umbenennung: RDOC SquadLink Lite → subraum

- **Warum umbenannt**: es existiert bereits eine andere Anwendung namens
  „SquadLink". Um Verwechslungen auszuschließen, heißt die App jetzt **subraum**.
  Gleiche App, gleiches Team, gleiche Daten — nur der Name ist neu.
- **Neuer Name + neue Domain**: die App heißt **subraum** ("encrypted
  communication"), die Website läuft auf **https://subraum.cc**. Alle
  In-App-URLs, die CSP und die Session-Share-Links zeigen auf die neue Domain.
- **Neue Paket-Identität**: Tauri-Identifier `org.raumdock.subraum`, Flatpak-App-ID
  `org.raumdock.Subraum`, Binary/Crate `subraum`. Wer über den **direkten
  Installer** (NSIS/MSI) installiert hat, bekommt dadurch kein In-Place-Update —
  die neue Version landet neben der alten, die alte kann danach deinstalliert
  werden.
- **Microsoft Store: normales Update.** Die Store-Identität bleibt unverändert
  (`raumdock.org.RDOC-SquadLinkLite`, Store-ID 9N9NR49QFBF4) — das Listing wurde
  nur in **„Subraum Communicator"** umbenannt. Store-Installationen aktualisieren
  also ganz normal auf subraum.
- **Deep-Link-Schema** ist jetzt `subraum://`. **`squadlink://` funktioniert
  weiter** — beide Schemas werden registriert und geparst, identisches Format.
  Bereits verteilte Fleetplanner-Direktlinks bleiben also gültig.
- **Alte Share-Links** (`squadlink.raumdock.org/j/<code>`) funktionieren weiter:
  der alte Host bleibt in der CSP erlaubt, und serverseitig leitet er die Seiten
  auf subraum.cc um, während `/ws` weiterhin echt proxied wird (bestehende
  Installationen haben diese WS-URL fest eingebaut).
- **Release-Tags** heißen jetzt `subraum-v*`.
- **Neues Logo für die Website.** Das Zeichen ist die Topologie selbst: eine
  Oberflächenlinie, darunter vier Peers mit allen sechs Verbindungen, ein Knoten
  durchstößt die Linie. Keine Mitte — es gibt keinen Server im Gespräch. Logo und
  Social-Preview sind in die Server-Binary einkompiliert (`/assets/logo.svg`,
  `/assets/og-image.png`) und müssen nicht mehr von Hand auf den Host kopiert
  werden; `pull-installer.sh` muss sie entsprechend nicht mehr über den
  Verzeichnistausch retten.
- Unverändert: das Wire-Protokoll und das KDF-Label der PQC-Session
  (`rdoc-squadlink-pqc-v1`) — eine Änderung dort wäre ein Protokollbruch und
  würde alte gegen neue Clients inkompatibel machen.

## Angekündigt — 2026-07-26 — Multi-Plattform-Rollout

- **🐧 Linux**, **🍎 macOS** und **🤖 Android** kommen zu **🪟 Windows** dazu —
  Linux inkl. **Flatpak für SteamOS / Steam Deck** und die gängigen
  Gaming-Distributionen (Bazzite, ChimeraOS, Nobara, Garuda …).
- **📱 iOS / iPadOS** ist technisch fertig und läuft bereits auf dem Gerät. Die
  Veröffentlichung im App Store scheitert aktuell an der Apple-Entwickler-Lizenz
  (99 $/Jahr). **Support the stream to make this possible —
  [twitch.tv/JustCallMeDeimos](https://twitch.tv/JustCallMeDeimos).**

## v0.1.36 — 2026-07-26

### Fixed
- **Gelöschte Funkkanäle verschwinden jetzt bei allen** — löscht ein Teilnehmer
  einen (leeren) Kanal, wird er über die Mesh entfernt und *tombstoned*, sodass
  ein späterer Verzeichnis-Abgleich ihn nicht wieder auferstehen lässt. Vorher
  blieb ein gelöschter Kanal bei den anderen Clients bestehen. Ein Kanal, auf
  dem noch jemand ist, wird nicht gelöscht; wer den Kanal neu betritt, hebt das
  Tombstone auf (Neuanlage).

## v0.1.35 — 2026-07-25

### Added
- **Post-Quantum-Sprachverschlüsselung** — die Stimme wird jetzt zusätzlich
  quantensicher verschlüsselt (nicht mehr nur DTLS-SRTP). Ein hybrider
  ML-KEM-768 + X25519 Handshake läuft pro Peer über den (bereits
  DTLS-authentifizierten) DataChannel; Chat und der **Raum-Schlüssel** reisen
  darin versiegelt. Die Sprache selbst wird unter *einem* raumweiten Schlüssel
  versiegelt — einmal versiegelt, an alle gefächert (das Encode-once-Prinzip
  bleibt). So schützt die App gegen „jetzt mitschneiden, später mit einem
  Quantencomputer entschlüsseln".
- **Sichtbarer Voice-Krypto-Status** — die Encryption-Zeile zeigt
  „🛡️ Voice quantensicher #<Generation>" (★ = dieser Client verwaltet den
  Schlüssel) bzw. „aushandeln…", bis der Raum-Schlüssel verteilt ist.

### Security
- Der Raum-Schlüssel wird vom Teilnehmer mit der kleinsten ID erzeugt und
  **bei jedem Beitritt und Verlassen rotiert** (frische Epoche für neue
  Mitglieder, Forward Secrecy gegenüber verlassenden). „Session neu
  verschlüsseln" rotiert jetzt auch den Sprach-Schlüssel. Eine kurze
  Übergangszeit beim Rotieren verhindert Audio-Aussetzer.

## v0.1.34 — 2026-07-24

### Added
- **Funkkanäle werden an alle durchgereicht** — geteiltes Kanal-Verzeichnis
  über die Mesh: ein von irgendeinem Teilnehmer erstellter Kanal wird für alle
  wählbar, auch für später beitretende und für leere Kanäle (Ankündigung beim
  DataChannel-Open + bei jeder Erweiterung, union-merge, transitiv). Vorher sah
  man nur den Kanal, auf den ein Peer gerade getunt war.

### Fixed
- Headless-Engine (`companion-core` bin) kompiliert wieder — fehlender
  `UiEvent::Channel`-Match-Arm (nur die Tauri-App wird von CI gebaut, daher lange
  unbemerkt).
- CI-Build-Gate: postcss auf `^8.5.18` gepinnt (behebt high-Advisory im
  `pnpm audit`).

## v0.1.33 — 2026-07-10

### Added
- **Kanäle bleiben die ganze Session bestehen** — ein erstellter Kanal
  verschwindet nicht mehr, wenn niemand mehr drauf ist; er bleibt wählbar.
- **Kanäle löschbar** — × auf leeren Kanälen (nicht dem aktuellen).
- **Cycle-Hotkeys** — globale Vor/Zurück-Tasten (RAW, auch im Vollbild-Game)
  zum Durchschalten der Session-Kanäle.
- **Kanal-Overlay** — kleines, klick-durchlässiges, immer-oben Fenster über dem
  Spiel; zeigt den aktuellen Kanal, blinkt beim Wechsel. Position (6 Presets),
  Größe (S/M/L) und Ein/Aus konfigurierbar. Kein Game-Prozess-Eingriff.

### Performance
- Overlay wird **lazy** erzeugt (nur wenn aktiv) und bei Aus vollständig
  geschlossen → kein RAM/CPU wenn ungenutzt.
- Channel-Hotkey-Matching wird pro Tastenevent übersprungen, solange keine
  Cycle-Taste belegt ist.

## v0.1.32 — 2026-07-10

### Added
- **Funk-Klick-Lautstärke.** Der lokale Funk-Klick (Earcon) ist jetzt regelbar
  (0–200 %, Schieberegler in den Einstellungen neben dem An/Aus-Schalter). Wird
  gespeichert und bei jedem Verbinden angewendet.

## v0.1.31 — 2026-07-09

### Added
- **Streamermodus.** Toggle in beiden Session-Boxen blendet Link + PIN unkenntlich
  (geblurt), damit sie beim Streamen nicht mitgelesen werden. Kopier-Buttons kopieren
  weiterhin die echten Werte. Einstellung wird gespeichert.
- **Testmode.** Netzwerk-Selbsttest auf dem Startbildschirm mit Gesamturteil (Senden /
  Empfangen / STUN / Signaling) — prüft vor der Session, ob die Grundfunktion läuft.
- **Kanäle (Frequenzen).** Benannte Kanäle im Mesh mit clientseitigem Umschalten; man
  hört nur Peers auf demselben Kanal. Kein Server-Code (reines P2P-Overlay).

## v0.1.27 — 2026-06-11

### Added
- **Push-to-talk now works while a game is focused.** The global PTT listener moved from a
  `WH_KEYBOARD_LL` hook (rdev) to the Windows **Raw Input** API (`RIDEV_INPUTSINK`), which is
  delivered straight off the device stack and keeps firing under a fullscreen / elevated game
  (e.g. Star Citizen) where the low-level hook was blocked by UIPI. Saved key/mouse bindings
  (default `F8`) are unchanged.
- **`squadlink://` deep link + Fleetplanner-Modus.** The app can be configured by a direct link
  carrying the full connection creds (`squadlink://connect?ws=…&room=…&token=…&name=…&uid=…`) — no
  code or PIN entry needed. `uid` sets the stable identity (e.g. the player's Discord name); `name`
  is the display name. Links auto-connect on cold start (drained from Rust on mount) and while
  running (single-instance forward). A hidden toggle bottom-right reveals a manual direct-link
  field for testing. Link format documented in `docs/FLEETPLANNER-DEEPLINK.md`.

### Fixed
- **Switching audio device mid-session no longer risks going silent.** The new capture/playback
  stream is now built and started **before** the old one is dropped; if the new device fails
  (unsupported format, unplugged), the current device keeps running instead of leaving you muted.

### Packaging (Microsoft Store)
- **MSIX/Store build support.** The app detects at runtime whether it runs inside an MSIX package:
  it then skips the registry-based deep-link registration (the package manifest declares the
  `squadlink` protocol) and hides the self-update prompt (the Store handles updates). Added
  `apps/companion/msix/AppxManifest.xml`, a one-command `pack.ps1` (build → assets → makeappx →
  optional self-sign), and packaging/submission docs under `docs/`.
- **MSI now writes a proper "Add/Remove Programs" entry** (Publisher "Raumdock" + app name +
  version) so Microsoft Store package validation can identify the install.
- **Open the download page via `ShellExecuteW` instead of shelling out to `cmd.exe`** — removes
  the cmd.exe reference that tripped the Store's optional "blocked executable" check (WACK).

## v0.1.26 — 2026-06-09

### Changed
- **Audio device selection now takes effect immediately** — picking a different microphone or
  output switches the live capture/playback stream without a reconnect (previously the choice was
  read only when (re)connecting, so changing it mid-session appeared to do nothing). The
  encode/mixer resamplers retune to the new device's sample rate.

### Fixed
- **Mic self-check ("Eigenwiedergabe") is now a local loopback only.** While testing, the
  processed mic is routed to your own playback and is no longer encoded/sent to peers, even
  if PTT is held — the room no longer hears your test.
- **Leaving and re-joining the same session restored two-way audio.** On a rejoin the existing
  peer (the glare offerer) renegotiated on its old, dead PeerConnection — SDP swapped but ICE
  never restarted, so no media flowed in either direction. The offerer now tears down and
  rebuilds a fresh PC (restarting ICE), mirroring the rekey handshake.

## v0.1.25 — 2026-06-08

### Fixed
- Update banner now renders the changelog as clean plain text (no raw Markdown markers).

## v0.1.24 — 2026-06-08

### Added
- Version shown in the footer (both screens) and on the start screen.

## v0.1.23 — 2026-06-08

### Fixed
- A joiner can now re-share the **exact same session** (same code + same PIN) — the in-session
  "Session teilen" box is populated from the joined code/PIN, not just for the host.

## v0.1.21 — 2026-06-08

### Added
- The netbar "Session neu verschlüsseln" button can be shown/hidden via the Experte menu.

## v0.1.20 — 2026-06-08

### Added
- **Bandwidth (kbps) display can be hidden** (Experte → Bandbreiten-Anzeige). When hidden,
  the netbar shows a small radio activity light instead: red = sending, green = receiving,
  split red/green = both at once.

## v0.1.19 — 2026-06-08

### Changed
- **Settings split into Einfach / Experte tabs.** Simple = Mikrofon, Ausgabe, Push-to-Talk,
  Mikrofon-Test. Expert = Session neu verschlüsseln, TURN-Relay-Fallback, Low-Bandwidth,
  Netzwerk-Selbsttest, Audio-Aufbereitung.

## v0.1.18 — 2026-06-08

### Fixed
- **More crackle, root cause #2**: the playback mixer used a fixed `sleep(20ms)` clock,
  which is ~31ms on Windows (timer granularity) → the playback ring drained → underrun
  crackle. The mixer is now demand-driven (keeps ~60ms buffered, independent of sleep
  precision). The mix sum is also soft-limited (tanh) so several simultaneous speakers
  can't hard-clip.

## v0.1.17 — 2026-06-08

### Added
- **Network self-check** (gear): tests the WebRTC data path via a local two-PeerConnection
  DataChannel echo and reports — Signaling server reachable, Kann senden, Kann empfangen,
  Internet/STUN (server-reflexive candidate) — each yes/no.

### Fixed
- Chat is now cleared when starting/joining a new session.

## v0.1.16 — 2026-06-08

### Changed
- Renamed the rekey button to "Session neu verschlüsseln".

## v0.1.15 — 2026-06-08

### Fixed
- **Update checker never fired**: it trusted the REST `/releases` order (`[0]`), which is
  wrong for force-pushed tags (returned v0.1.9). Now picks the highest semver itself.
- **Settings menu couldn't be closed** when the long panel overflowed the window. The
  settings are now a modal overlay with its own scroll — close via × or by clicking the
  backdrop, independent of page scroll.

### Changed
- **TURN relay fallback is now OFF by default** (opt-in), matching the serverless ethos —
  media never traverses a relay unless explicitly enabled. (Currently moot anyway: prod is
  STUN-only, no coturn deployed.)

## v0.1.14 — 2026-06-08

### Added
- **Automatic signaling reconnect** with backoff (2→4→…→30 s). On loss the UI shows
  "Signaling verloren — automatischer Reconnect läuft…" (P2P audio keeps running); the
  button is now "Jetzt wiederverbinden" for an immediate retry. Re-join keeps the mesh.

## v0.1.13 — 2026-06-08

### Fixed
- **Signaling dropping while idle**: the WebSocket had no heartbeat, so after the
  initial join/offer/ICE burst an idle connection was reaped by proxy/NAT idle
  timeouts. The client now sends a Ping every 25&nbsp;s (server auto-replies Pong),
  keeping the link open and detecting dead connections promptly. (Resume button stays
  as a fallback.)

## v0.1.12 — 2026-06-08

### Fixed
- **Settings panel could not be closed** when opened before a session: the long panel
  pushed the gear button off-screen. The panel now scrolls (max 60vh) and has a sticky
  header with an explicit × close button.

## Website i18n — 2026-06-08

- The public website (`/`, `/privacy`, `/legal`, `/license`, `/j/:code`) is now available in
  **EN / DE / IT / ES / FR** with a language switcher; language is picked from `?lang=` then
  the `Accept-Language` header (default English). Server-side only — no app release.

## v0.1.11 — 2026-06-08

### Security
- **Reflected XSS on /j/:code fixed**: the share code is now length-capped + HTML-escaped;
  added a strict CSP `<meta>` to all server-rendered pages.
- **CORS restricted** to known origins (own domain + Tauri webview + dev), extendable via
  `EXTRA_CORS_ORIGINS` — no more `CorsLayer::permissive()`.
- **Rate-limit IP**: trust `X-Forwarded-For` only when the direct peer is the loopback
  proxy; otherwise use the real socket IP (via `ConnectInfo`) — no XFF spoofing.
- **Plain-ws bind hardened**: with `TLS_DISABLE=1` the server binds `127.0.0.1` only
  unless `ALLOW_PLAIN_PUBLIC_BIND=1`.
- **DSP IPC validation**: `set_dsp` rejects NaN/inf and clamps all fields at the boundary.

### Added
- **Low-bandwidth mode** (gear): drops Opus to ~14 kbps + app-level DTX (silence sends no
  packets). Big win in a full mesh (upload ≈ bitrate × peers). Netbar shows 🐢 when active.
- **TURN relay-fallback toggle** (gear): off = direct/STUN only, never via a relay
  (`EngineConfig.relay_enabled`, default on).

## v0.1.10 — 2026-06-08

### Added
- **Update checker**: on launch the app compares the running version against the
  newest GitHub release (prereleases included) and, if newer, shows a banner with
  the **changelog** + a "Herunterladen" button (opens the download page). Dismissable.

## v0.1.9 — 2026-06-08

### Fixed
- **Occasional audio crackle**: the capture-path compressor's makeup gain could
  clip on the final clamp. Added a smooth peak **limiter** (instant attack, 50 ms
  release) after the compressor and lowered default makeup 1.8→1.4 — no more clip.

### Added
- **Configurable audio chain in the gear menu**: Noise Gate, Compressor (threshold/
  ratio/makeup) and Limiter (ceiling) — each toggleable + adjustable, persisted,
  pushed live (`DspConfig`, `set_dsp`). All on by default.
- **Mic self-check** (gear menu): local monitor playback of your own (processed) mic.
- **Disconnect / "Verlassen"** button → returns to the create/join screen. Cleanly
  stops the engine **and** the audio threads (shutdown flag) so a later reconnect
  doesn't stack duplicate capture/playback rigs.

## v0.1.8 — 2026-06-08

### Fixed
- **Signaling drop no longer ends the session.** The WS signaling link is now
  decoupled from the P2P mesh: if it drops (e.g. server restart), audio/chat keep
  running and the UI shows a "Signaling getrennt" banner instead of going
  disconnected. Engine keeps the mesh alive via an internal uplink channel.

### Added
- **"Session wiederaufnehmen"** button — reconnects signaling + re-joins the room
  without tearing down the live mesh (`reconnect_session` / `Cmd::Reconnect`,
  `UiEvent::Signaling`).
- **Self-mute mic** (🎙️) — stop sending while still hearing everyone (gates PTT).
- **Deafen / Ton aus** (🔊) — mute all output without losing the volume value.
- **Explicit toggle-transmit button** next to push-to-talk.

## v0.1.7 — 2026-06-08

### Fixed
- **Glare-aware key rotation:** `mesh.rekey()` no longer has both peers tear down
  and re-offer independently (which could race and leave an answerer stuck). Per
  pair only the smaller user_id rebuilds + re-offers; the larger side lets
  `on_offer` swap in the new PC. Added a two-mesh integration test (real ICE/DTLS
  over a mock relay) proving both links reconnect into fresh PeerConnections.

## v0.1.6 — 2026-06-08

### Added
- **On-demand session key rotation.** Button "🔑 Key rotieren" triggers a room-wide
  DTLS-SRTP re-handshake (new keys on every link). Protocol `ClientMsg::Rekey` →
  server broadcast `ServerMsg::Rekey` → `mesh.rekey()`. UI shows the current key
  generation + last-rotation time in the encryption footer (`UiEvent::Rekeyed`).

## v0.1.5 — 2026-06-08

### Security
- **Loopback detection** now parses the URL host instead of substring-matching
  (`ws://` only to `localhost`/`127.0.0.1`/`::1`); added `signaling::server_url_ok`
  + unit tests (incl. `ws://evil.example/127.0.0.1`).
- **Tauri CSP** set to a strict policy (was `null`): self + `squadlink.raumdock.org`
  (https/wss) + IPC, no wildcards.
- **Tauri command input validation** (server URL, room/user_id/name/token/cert_sha256,
  chat length, volume clamp, PTT code) with clean `Result` errors.
- **InitConnection hardening:** 64 KB WS frame cap, length caps on room/user_id/name/SDP/ICE,
  REST body limit, bounded per-peer channels (backpressure), per-IP rate limits on
  `/session` and the PIN join (on top of per-code `MAX_ATTEMPTS`).
- **Auth fail-closed:** missing `ROOM_AUTH_SECRET` aborts startup unless `ALLOW_OPEN_AUTH=1`
  (dev only). Production now runs in HMAC mode.
- **Dependencies/CI:** Vite 6 + esbuild 0.25 (override); CI uses `--frozen-lockfile` and runs
  `pnpm audit` + `cargo audit`.

## v0.1.4 — 2026-06-08

### Added
- Public web surface served by InitConnection: `/` (what-is + links to raumdock.org,
  Fleetmanager, GitHub), `/privacy`, `/legal`, `/license`.
- **PolyForm Noncommercial License 1.0.0** (`LICENSE`); authors head87x & justcallmedeimos;
  commercial-use clause + contact `commercialusage@raumdock.org`.
- App icon + in-app logo generated from `Squad_Link_Lite.png` (CI `tauri icon`).

### Changed
- Repository renamed to `cccdemon/RDOC-SquadLinkLite` (GITHUB_URL + installer pull updated).

## v0.1.3 — 2026-06-08

### Added
- **Configurable RAW push-to-talk** (any key or mouse button via `rdev`), rebind via the
  gear menu; binding persisted.
- **Live bandwidth**: real WebRTC transport-stats polling → measured up/down kbps + peer count.
- **Audio compressor** in the capture path (RNNoise noise-suppression already on by default).

### Changed
- Volume sliders are 0–100 % (100 = unity), no longer 0–200.

## v0.1.2 — 2026-06-07

### Added
- Master + per-participant output volume; audio device selection behind a gear icon.
- In-session share panel (code + link + PIN stay visible to the host).
- Encryption footer.

### Changed
- Session-only UI (removed Server/Serverless tabs); chat shows display names, not raw ids.

### Fixed
- Session persistence: a session now lives while its room has members (5-min grace after
  empty, 24 h hard cap), instead of a fixed 12 h TTL from creation.
