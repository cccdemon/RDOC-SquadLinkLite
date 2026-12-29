# Singularity (Server)

Dauerhafter Server für Mitgliederliste, Rollen und Kanalstruktur einer
subraum-Gruppe, mit Funk (Sprache) in den Funk-Kanälen. Funk läuft über den
Server und ist pro Kanal in zwei Modi schaltbar: Im Standard kann der Betreiber
mithören, im verschlüsselten Modus nicht (Abschnitt [Funk](#funk)). Text (ab
Teil 4) ist für den Betreiber lesbar.

**Update (Aufnahme neuer Mitglieder: frei wählbare Rollen, Fragen,
Regeln, Willkommen, Startkanal):** Protokoll 14, Schema 15. Die Umstellung
läuft in drei Schritten (13, 14, 15) beim ersten Start durch und nur in eine
Richtung: vorher das Daten-Volume sichern, ein Zurück gibt es nur mit der
Sicherung. Server und Clients müssen zusammen aktualisiert werden. Besitzer
und Admin bekommen das neue Recht „Einstieg verwalten“. Niemand muss durch
die Umstellung warten: Solange keine Regeln veröffentlicht und keine
Pflichtfragen gestellt sind, verhält sich der Server wie vorher. Was der
Server zu einer Zustimmung speichert und was du als Betreiber dazu tun
musst, steht unter [Aufnahme](#aufnahme).

**Update (Reaktionen, Erwähnungen mit Zähler, Mitgliederspalte):** Protokoll
13, Schema 12. Die Umstellung legt Tabellen für Reaktionen und ungelesene
Erwähnungen an und gibt jeder eingebauten Rolle, auch „Mitglied“, das neue
Recht „Rollen und alle erwähnen“. Vorher das Daten-Volume sichern, ein
Zurück gibt es nur mit der Sicherung. Server und Clients müssen zusammen
aktualisiert werden. Der Server merkt sich je Mitglied und Kanal, welche
Erwähnungen ungelesen sind; wie Text und Dateien kann das der Betreiber
lesen.

**Update (Sichtbarkeit von Kategorien und Kanälen):** Protokoll 12, Schema
11. Die Umstellung ergänzt die Freigabe an Kategorien und Kanälen und
entfernt eine nie benutzte Tabelle; alles, was es schon gibt, bleibt für
alle sichtbar. Vorher das Daten-Volume sichern, ein Zurück gibt es nur mit
der Sicherung. Server und Clients müssen zusammen aktualisiert werden. Was
die Sichtbarkeit leistet und was nicht, steht unter
[Sichtbarkeit](#sichtbarkeit).

**Update (Stummschalten, Bann mit Adresse, Besitz übertragen):** Protokoll
11, Schema 10. Die Umstellung ergänzt nur zwei Spalten; vorhandene Banne
und Mitglieder bleiben, wie sie sind. Vorher das Daten-Volume sichern, ein
Zurück gibt es nur mit der Sicherung. Was das für den Betrieb heißt, steht
unter [Moderation](#moderation).

**Update (Rollen und Moderation):** Protokoll 10, Schema 9. Die Umstellung
legt die Rollen „Admin“ und „Moderator“ an und gibt jeder Rolle einen Rang;
vorhandene Mitglieder behalten ihre Rollen. Vorher das Daten-Volume sichern,
ein Zurück gibt es nur mit der Sicherung.

**Update (Teil 4c, Suche, Linkvorschau, GIF-Suche):** Protokoll 8, Schema 8.
Mit `LINK_PREVIEW=1` (Vorgabe) baut der Server selbst Verbindungen ins
Internet auf: zu den Seiten, auf die Mitglieder verlinken. Er braucht dafür
ausgehend DNS und TCP 80/443; wer das nicht will, setzt `LINK_PREVIEW=0`.
Die GIF-Suche läuft nicht über den Server: Mit `GIF_API_KEY` sprechen die
Apps der Mitglieder direkt mit KLIPY (`api.klipy.com`, `static.klipy.com`),
und KLIPY sieht deren IP-Adressen und Suchwörter. Das gehört in die
Datenschutzhinweise eines Servers, der den Schlüssel setzt.

**Update (Teil 4b, Dateien):** Protokoll 6, Schema 6. Angehängte Dateien
liegen im Daten-Volume unter `files/`, jede mit einem aus `DATA_KEY`
abgeleiteten Schlüssel versiegelt; ohne `DATA_KEY` (nur Entwicklung) liegen
sie offen. **Der Betreiber kann sie lesen**, so wie den Text. Das Volume
wächst jetzt mit den Dateien (`FILES_MAX_GB`), und eine Sicherung braucht
Datenbank und `files/` vom selben Zeitpunkt. Dateien, die an keiner
Nachricht hängen, räumt der Server nach 15 Minuten weg; Dateien gelöschter
Nachrichten und gelöschter Kanäle sofort bzw. binnen einer Minute. Hinter
einem Reverse-Proxy müssen die Pfade `/files/…` wie `/ws` an den Server
gehen, und der Proxy darf Uploads bis `FILE_MAX_MB` nicht kürzen.

**Update (Teil 4a, Text):** Das Singularity-Protokoll ist jetzt Version 5,
die Datenbank Schema 5 (Schema 4 brachte die Nachrichten, Schema 5 die
Antworten auf eine Nachricht). Auch dieser Schritt geht nur in eine Richtung: vorher
das Volume sichern. Neu in Schema 4: Nachrichten der Textkanäle und der Chats
der Funkkanäle. Mitglieder dürfen ab Werk schreiben, Besitzer dürfen fremde
Nachrichten löschen. **Der Betreiber kann alle Nachrichten lesen**: Sie
liegen in der mit `DATA_KEY` verschlüsselten Datenbank, sind aber nicht
Ende-zu-Ende verschlüsselt. Gelöschte Nachrichten entfernt der Server aus
der Datenbank; in älteren Sicherungen des Volumes stehen sie weiter.

**Update (Teil 3, Flüstern und Commander):** Das Singularity-Protokoll ist
jetzt Version 3. Server und Clients müssen gemeinsam aktualisiert werden; eine
ältere Gegenstelle wird beim Verbinden abgewiesen.

**Das Update stellt die Datenbank auf Schema 3 um, und zwar nur in eine
Richtung.** Vorher das Volume sichern (siehe [Sicherung](#sicherung)). Ein
älterer Server startet mit der umgestellten Datenbank nicht mehr; zurück geht
es nur, indem man diese Sicherung zurückspielt (Änderungen seit dem Update
sind dann weg). Neu in Schema 3: die Blockliste fürs Flüstern, und Besitzer
bekommen das Recht, Commander zu ernennen.

## Starten

```sh
cd deploy/singularity
cp .env.example .env        # DATA_KEY eintragen (mindestens 16 Zeichen)
docker compose up -d --build
```

Der Build-Kontext ist das Repo-Root. Die Daten liegen im Volume
`singularity-data` (`/data`), der Container läuft als Benutzer `singularity`
(uid 10001), nicht als root.

`docker-compose.yml` veröffentlicht fest Port **8443** (TCP für die Verbindung,
UDP für Funk), unabhängig von `PORT` in der `.env`. Wer `PORT` oder
`VOICE_PORT` ändert, muss die `ports:`-Zeilen in `docker-compose.yml` mit
ändern, sonst ist der Server von außen nicht erreichbar.

Der Server bringt sein eigenes TLS-Zertifikat mit (selbstsigniert, beim ersten
Start erzeugt und im Volume gespeichert). Dessen Fingerabdruck steht im Log und
gehört in den Einladungslink, damit Clients dem Zertifikat vertrauen können:

```sh
docker compose logs singularity | grep "TLS fingerprint"
```

## Besitzer werden

Der Server schreibt den Besitzer-Code **nicht** ins Log. Solange es keinen
Besitzer gibt, steht beim Start nur ein Hinweis dort. Den einmaligen Code
holst du auf dem Host ab, auch bei laufendem Server:

```sh
docker compose exec singularity subraum-singularity owner-code
# 7KQ4-M2XD-9WTE
```

Wer registriert ist und diesen Code im Client eingibt, wird Besitzer (alle
Rechte). Der Code gilt einmal. Jeder Aufruf erzeugt einen neuen Code und
macht den vorigen ungültig; ein Neustart des Servers ändert ihn nicht. Auf
demselben Weg gibt es später einen Code für einen weiteren Besitzer.

## Erste Einladung

Beitreten geht nur mit einer Einladung:

```sh
docker compose exec singularity subraum-singularity invite
docker compose exec singularity subraum-singularity invite --max-uses 5 --expires-hours 24
```

`--max-uses` ist mindestens 1, `--expires-hours` liegt zwischen 1 und 8760.
Ausgegeben wird nur der Code (26 Zeichen). Als Link zum Weitergeben:

```
subraum://s/<host[:port]>/<code>?fp=<sha256>
```

`<host[:port]>` ist die Adresse des Servers, `<code>` die Einladung und
`<sha256>` der Fingerabdruck aus dem Log (`TLS fingerprint (SHA-256)`). Hinter
einem Proxy mit öffentlich vertrauenswürdigem Zertifikat ist der Fingerabdruck nicht nötig.

## Hinter einem Reverse-Proxy

`docker-compose.proxy.yml` startet den Server mit Caddy davor: Caddy holt das
Zertifikat und beendet TLS, der Server läuft mit `PLAIN_HTTP=1`.

```sh
export SINGULARITY_HOST=voice.example.org
docker compose -f docker-compose.proxy.yml up -d --build
```

**`TRUSTED_PROXIES` ist hier wichtig.** Alle Clients erreichen den Server dann
über die Adresse des Proxys. Ohne weiteres würden die Begrenzungen „pro IP“
alle Mitglieder gemeinsam treffen: höchstens 8 unfertige Verbindungen
gleichzeitig, und nach 10 Fehlversuchen in 10 Minuten (falsche Einladung,
falsches Server-Passwort, falscher Besitzer-Code) sind von dieser Adresse für
bis zu 10 Minuten keine Registrierungen und keine Besitzer-Codes mehr möglich.
Die Anmeldung bestehender Mitglieder sperrt diese Begrenzung nie (sie lässt
sich nicht erraten). Mit `TRUSTED_PROXIES` glaubt der Server dem
`X-Forwarded-For` des Proxys (dem letzten Eintrag) und zählt pro echtem Client.
Die Datei setzt das Docker-Netz von Caddy (`172.30.0.0/24`). Von Adressen, die nicht
Loopback sind und nicht in der Liste stehen, wird der Header ignoriert, ein
Client kann sich seine IP also nicht selbst aussuchen.

**Funk braucht einen eigenen Weg:** UDP geht nie durch einen Reverse-Proxy.
`docker-compose.proxy.yml` veröffentlicht deshalb den UDP-Port des Containers
direkt (`VOICE_PUBLIC_PORT`, Standard 8443). Er muss von außen erreichbar sein
(Firewall, Portweiterleitung). Ohne ihn läuft Funk nur über den Rückfall, siehe
[Funk](#netzwerk-der-udp-port).

## Einstellungen (Umgebung / `.env`)

| Variable | Standard | Bedeutung |
| --- | --- | --- |
| `DATA_KEY` | – (Pflicht) | Schlüssel der Datenbank, mindestens 16 Zeichen |
| `DATA_DIR` | `/data` | Ordner der Datenbank und des Zertifikats |
| `PORT` | `8443` | Port des Servers |
| `VOICE_PORT` | wie `PORT` | UDP-Port für Funk; `0` ist ein Startfehler |
| `VOICE_PUBLIC_PORT` | wie `VOICE_PORT` | UDP-Port, wie Clients ihn von außen sehen; nur setzen, wenn er außen anders heißt; `0` ist ein Startfehler |
| `VOICE_CHANNEL_MAX` | `100` | Höchstzahl Personen pro Funk-Kanal, 2 bis 1000; alles andere ist ein Startfehler |
| `FILE_MAX_MB` | `25` | Größte Datei, die ein Mitglied an eine Nachricht hängen darf, 1 bis 512 MB. Eine Datei steht beim Speichern und Ausliefern ganz im Arbeitsspeicher, höchstens vier Übertragungen laufen gleichzeitig. Beim Hochladen liegt sie kurz doppelt vor (empfangen und versiegelt): Der Server braucht dafür bis zu achtmal diesen Wert an RAM, beim Standard also bis zu 200 MB. Eine Übertragung behält ihren Platz, bis das letzte Byte übergeben ist. Sie wird abgebrochen, wenn der Leser 20 Sekunden lang nichts abnimmt oder wenn sie länger dauert als 30 Sekunden plus die Zeit, die die Datei bei 32 KiB/s braucht (bei 25 MB rund 14 Minuten) |
| `FILES_MAX_GB` | `10` | Speicher für alle angehängten Dateien zusammen, 1 bis 100000 GB. Ist er voll, lehnt der Server neue Dateien ab |
| `LINK_PREVIEW` | `1` | `1`: Der Server ruft die Seiten ab, auf die Nachrichten verlinken, und zeigt Titel, Beschreibung und ein Bild. `0`: keine Abrufe. Der Server ruft nur öffentliche Adressen über Port 80 und 443 ab, nie Adressen des eigenen Netzes; verlinkte Seiten sehen dabei die Adresse des Servers |
| `GIF_API_KEY` | leer | Ein App-Schlüssel von KLIPY (16 bis 128 Buchstaben und Ziffern). Ist er gesetzt, bekommen angemeldete Mitglieder ihn mitgeteilt, und ihre Apps suchen damit **direkt bei KLIPY** nach GIFs. Jedes Mitglied kann den Schlüssel also auslesen. Leer: keine GIF-Suche |
| `VOICE_SEND_BATCH` | `1` | Wie viele Funk-Pakete der Server dem Betriebssystem pro Aufruf übergibt, 1 bis 64. `1` sendet einzeln. Mehr bündelt (nur Linux, sonst wird einzeln gesendet und das beim Start gemeldet). An Paketen, Empfängern und Bandbreite ändert das nichts. Experimentell, der Nutzen ist noch nicht gemessen |
| `VOICE_STATS_SECS` | `0` | Schreibt alle so viele Sekunden (bis 3600) eine Zeile Funk-Zähler ins Log; `0` schreibt keine |
| `TLS_CERT`, `TLS_KEY` | leer | eigenes Zertifikat, nur zusammen; die Dateien müssen für uid 10001 lesbar sein |
| `TLS_SAN` | leer | zusätzliche Namen/IPs im selbstsignierten Zertifikat |
| `PLAIN_HTTP` | aus | `1` = Klartext, TLS macht ein Proxy |
| `SERVER_PASSWORD` | leer | Passwort zusätzlich zur Einladung. Nur der Startwert: Sobald jemand mit dem Recht „Server verwalten“ das Passwort in der App setzt oder entfernt, gilt dessen Einstellung und diese Variable nicht mehr |
| `TRUSTED_PROXIES` | leer | Proxys (IPs/CIDR, IPv4/IPv6), deren `X-Forwarded-For` gilt; leer = nur Loopback |
| `ALLOW_PLAINTEXT_DATA` | aus | `1` = unverschlüsselte Datenbank, nur Entwicklung |

Ohne `DATA_KEY` startet der Server nicht. Ein ungültiger Eintrag in
`TRUSTED_PROXIES`, ein `VOICE_CHANNEL_MAX` außerhalb von 2 bis 1000 und
`VOICE_PORT=0` oder `VOICE_PUBLIC_PORT=0` sind Startfehler.

Ein eigenes Zertifikat (`TLS_CERT`/`TLS_KEY`) wird als Datei in den Container
eingebunden. Der Server läuft als uid 10001: Beide Dateien müssen für diesen
Benutzer lesbar sein (zum Beispiel `chmod 644 fullchain.pem` und für den
Schlüssel `chown 10001 privkey.pem && chmod 600 privkey.pem`), sonst startet
er nicht.

## Verschlüsselung

Die Datenbank ist mit `DATA_KEY` verschlüsselt (SQLCipher).

- **`DATA_KEY` verloren heißt Daten verloren.** Es gibt keine Wiederherstellung.
  Den Schlüssel getrennt vom Server sichern, zum Beispiel im Passwortmanager.
- Der Schlüssel schützt die Datei, nicht den laufenden Server: Wer den Host
  oder den Container kontrolliert, hat auch den Schlüssel im Speicher.
  **Die Platte des Hosts verschlüsseln.**
- **Backups des Volumes dürfen die `.env` nicht enthalten**, sonst liegt der
  Schlüssel neben den Daten und die Verschlüsselung bringt nichts. Wie man
  richtig sichert: [Sicherung](#sicherung).
- Den Schlüssel nicht ändern: ein falscher `DATA_KEY` wird erkannt, der Server
  startet nicht und fasst die Datei nicht an.

Was der Betreiber lesen kann: Text (Teil 4) liegt auf dem Server und ist für
den Betreiber lesbar. Funk wird über den Server geleitet; ob der Betreiber
mithören kann, hängt vom Modus des Kanals ab, siehe nächster Abschnitt.

## Funk

Funk-Kanäle: Ein Klick betritt den Kanal, man hört und spricht mit allen
darin. Ein Kanal pro Server und Nutzer. Funk und ein Mesh-Raum schließen sich
aus: Wer im einen ist und das andere betritt, wird gefragt, ob er das erste
verlassen will. Es gibt **kein Sprecher-Limit**: Jeder
Hörer bekommt jede Stimme, auch wenn alle gleichzeitig sprechen. Ein Kanal
fasst höchstens `VOICE_CHANNEL_MAX` Personen (Standard 100); ist er voll, wird
das Betreten abgelehnt. Gesendet wird nur, solange PTT gehalten oder
eingerastet ist; ein offenes Mikro und eine Sprach-Erkennung gibt es im
Server-Funk nicht. Funk gibt es nur auf dem Desktop.

### Flüstern, Commander und Führungskreis

- **Flüsterlisten:** Jedes Mitglied im Funk kann bis zu 8 Listen haben, jede
  mit höchstens 32 Kanälen und 64 Personen. Solange die Liste gehalten wird,
  geht die Stimme nur an ihre Empfänger, nicht in den eigenen Kanal.
- **Rechte:** Personen direkt anflüstern darf jedes Mitglied. In Kanäle
  flüstern (Durchsage) braucht das Recht „In Kanäle flüstern“, Commander
  werden das Recht „Kanal-Commander“, andere ernennen das Recht „Commander
  ernennen“. Bis es eine Rollenverwaltung gibt, hat diese drei nur der
  Besitzer.
- **Grenzen:** höchstens 250 Empfänger je Liste und 500 über alle Listen
  eines Senders. Ein Kanal, der nicht mehr hineinpasst, wird ganz ausgelassen
  und dem Sender gemeldet. Listen ändern darf eine Verbindung achtmal am
  Stück, danach einmal alle 5 Sekunden.
- **Commander:** höchstens einer je Kanal. Der Status endet beim Verlassen
  oder Wechseln des Kanals. Die Commander der Kanäle einer Kategorie bilden
  den Führungskreis.
- **Blocken:** Ein Mitglied kann das direkte Flüstern einzelner Personen
  sperren. Die Sperre wird auf dem Server gespeichert und gilt nicht für
  Durchsagen und den Führungskreis.
- **Was der Betreiber sieht:** Flüstern kann der Server nicht mithören, auch
  nicht zwischen Kanälen im Standard-Modus. Er sieht, wer wem flüstert, wer
  welche Listen hat, wer Commander ist und wer wen blockiert.
- Die App verlässt sich für die Empfänger nicht blind auf den Server: Sie gibt
  ihre Flüster-Schlüssel nur an Personen, die die eigene Liste erklärt. Wer in
  einem gelisteten Kanal steht und wer Commander ist, bestimmt der Server.

### Netzwerk: der UDP-Port

Der Ton läuft über UDP auf `VOICE_PORT` (Standard wie `PORT`, also 8443).

- Der UDP-Port muss **direkt** erreichbar sein: in der Firewall des Hosts
  freigeben, bei NAT oder hinter einem Router weiterleiten. UDP geht nie durch
  einen Reverse-Proxy (nginx-SNI, Caddy und ähnliche reichen nur TCP durch).
  Hinter `docker-compose.proxy.yml` wird er deshalb direkt veröffentlicht.
- Heißt der Port von außen anders als im Container, setzt `VOICE_PUBLIC_PORT`
  den Wert, den Clients sehen.
- **Clients schicken UDP an denselben Hostnamen wie die WebSocket-Verbindung**
  (die Serveradresse im Einladungslink), an `VOICE_PUBLIC_PORT`, und nur über
  IPv4. Ein Hostname hinter einem CDN-Proxy (etwa Cloudflare mit orangener
  Wolke) kann deshalb nie UDP tragen, ebenso wenig ein Name mit nur einem
  AAAA-Eintrag oder eine UDP-Weiterleitung auf einer anderen IP als der des
  WebSockets: Funk bleibt dann dauerhaft im Rückfall.
- Der Server schickt Ton erst an eine Adresse, die ihre Herkunft bewiesen hat:
  Er antwortet einer neuen Adresse nur mit einem kleinen Prüfwert und sendet
  Ton erst, wenn der Client ihn von dieser Adresse zurückgeschickt hat. So
  kann niemand den Server als Verstärker gegen eine fremde Adresse benutzen.
- **Rückfall:** Kommt binnen 2 Sekunden keine Antwort auf die UDP-Proben, läuft
  der Ton über die bestehende WebSocket-Verbindung. Das geht durch jeden
  Proxy und jede Firewall, die die Verbindung zulässt, hat aber mehr
  Verzögerung. Der Client probiert UDP alle 15 Sekunden erneut und wechselt
  zurück, sobald es geht. Ein laufender UDP-Weg fällt nach etwa 3 Sekunden
  ohne Antwort ebenfalls in den Rückfall. Der Server vergisst eine bestätigte
  Adresse nach 12 Sekunden Stille; danach muss sie sich neu beweisen.

### Was die Leiste „Im Funk“ zeigt

- `UDP` oder `Rückfall`: der Transportweg.
- `Verbinde…`: Der Kanal wird gerade betreten, der Weg steht noch nicht fest.
- `Unterbrochen`: Die Verbindung zum Server ist weg. Während man im Funk ist,
  merkt der Client eine tote Verbindung nach etwa 15 Sekunden. Er verbindet
  sich selbst neu und betritt denselben Kanal wieder, auch nach einem
  Neustart des Servers; gesendet wird bis dahin nicht. Hat sich der Modus des
  Kanals in der Zwischenzeit geändert, erscheint danach dieselbe Zeile wie bei
  einem Wechsel, nur ohne Namen.
- „Anzeige und tatsächlicher Modus weichen ab“: Das Schild am Kanal (was der
  Server über den Kanal sagt) und der Modus, in dem der eigene Client wirklich
  sendet, passen nicht zusammen. Maßgeblich ist der Modus des Clients, den die
  Zeile nennt; das gibt sich meist von selbst nach einem Wechsel. Bleibt es,
  den Kanal verlassen und neu betreten.
- „Dein Client sendet Schlüssel an … Teilnehmer, die der Server nicht im Kanal
  anzeigt“ (im Standard: „Dein Client führt … Teilnehmer im Kanal, …“):
  Der Client zeigt unter dem eigenen Kanal jeden, den er selbst im Kanal führt
  und dem er im verschlüsselten Modus Schlüssel gibt, auch wenn die Kanalliste
  des Servers ihn nicht nennt. Wer länger als zwei Sekunden nur beim Client
  steht, trägt den Hinweis „nicht in der Kanalliste“, und die Leiste warnt
  dauerhaft. Bei einem ehrlich arbeitenden Server sollte das nicht vorkommen. Für Nutzer: im
  verschlüsselten Modus nichts Vertrauliches sagen, solange die Warnung steht.
  Für Betreiber: Der Server hat diese Person im Kanal angemeldet, aber nicht
  in der Kanalliste veröffentlicht; das deutet auf einen Fehler oder einen
  Eingriff am Server.

### Die zwei Modi

Jeder Kanal ist in einem von zwei Modi. Das Schild `E2E` am Kanal zeigt den
verschlüsselten Modus an.

- **Standard:** Der Server gibt den Schlüssel des Kanals aus. Betreten geht
  sofort. **Der Betreiber (und jeder, der den Server übernimmt) kann
  mithören**, wie bei TeamSpeak und Mumble. Der Server erneuert den Schlüssel,
  wenn jemand den Kanal verlässt, damit ein Ausgetretener mitgeschnittenen
  Verkehr nicht weiter öffnet.
- **Verschlüsselter Modus (pro Kanal schaltbar, standardmäßig aus):** Jeder
  Sprecher erzeugt seinen Sende-Schlüssel selbst und gibt ihn an die anderen im
  Kanal weiter; der Server reicht die Schlüsselnachrichten nur durch und kann
  den Ton **nicht** öffnen. Es gibt keinen „Chef“: Fällt jemand aus, fehlt
  nur seine eigene Stimme. Wer neu dazukommt, kann nichts von vorher öffnen;
  wer geht, kann nach dem Schlüsselwechsel (wenige Sekunden) spätere Frames
  nicht mehr öffnen. Jede Schlüsselnachricht ist mit der Identität des
  Senders signiert, der Server kann keinen eigenen Schlüssel „im Namen“ eines
  Mitglieds einschleusen. Die Schlüssel eines Mitglieds ändern sich während
  einer Verbindung nie; meldet der Server neue, behält der Client die alten.
  Fehlt jemandem ein Schlüssel und fragt er danach, wechselt der Sprecher
  seinen Schlüssel neu.

Umschalten darf, wer das Recht „Verschlüsselten Modus schalten“ hat. Bis die
Rollen kommen (Teil 6), ist das nur der Besitzer. Jeder Wechsel erscheint für
alle im Kanal als Zeile mit dem Namen dessen, der umgeschaltet hat. Beim
Einschalten ist es kurz still (erwartet unter einer Sekunde), bis die
Schlüssel verteilt sind.

Beide Modi schützen das Datagramm zusätzlich auf dem Weg (eigener Schlüssel je
Richtung, Wiederholungsschutz); der Server verändert den versiegelten Ton nicht.

### Bekannte Grenzen

Ehrlich gesagt, was der verschlüsselte Modus **nicht** leistet:

- **Der Betreiber kann den Modus ausschalten.** Das ist für alle im Kanal
  sichtbar (Zeile mit Namen, Schild verschwindet), aber nicht verhinderbar. Wer
  auf den verschlüsselten Modus angewiesen ist, muss darauf achten.
- **Ein Geistmitglied.** Ein böswilliger Betreiber kann weiterhin ein Konto
  in einen Kanal setzen, das dann Schlüssel bekommt. Verstecken kann er es
  nicht: Jeder Client zeigt unter dem eigenen Kanal jeden, dem er Schlüssel
  gibt, und warnt („nicht in der Kanalliste“), wenn die Kanalliste des
  Servers dieses Konto verschweigt. Die Fingerabdrücke der Mitglieder lassen
  sich vergleichen.
- **Metadaten sind sichtbar.** Der Server sieht in beiden Modi, wer wann in
  welchem Kanal ist, wer wann sendet und wie viel.
- **Gefälschter Sprecher.** Jeder Hörer kennt den Sende-Schlüssel jedes
  Sprechers. Ein Mitglied des Kanals kann deshalb **zusammen mit dem Server**
  Frames im Namen eines anderen Sprechers erzeugen. Jeden Frame einzeln zu
  signieren wäre für Sprache zu teuer und wird bewusst nicht gemacht.
  Mithören bleibt davon unberührt unmöglich.
- **Schlüssel zurückhalten.** Der Server kann Schlüsselnachrichten
  zurückhalten. Das macht Stimmen stumm (am Mitglied steht „Schlüssel
  fehlt“), öffnet aber nichts.

Die Verschlüsselung gilt nur für Funk. Text und Dateien kann der Betreiber
dieses Servers lesen: Der Server verarbeitet sie im Klartext (Verlauf, Suche,
Linkvorschau, Moderation). `DATA_KEY` schützt Datenbank und Dateien auf dem
Datenträger, nicht vor dem Betreiber. Das gilt auch für den Chat eines
verschlüsselten Funkkanals.

### Bandbreite

Der Client wählt die Opus-Bitrate danach, wie viele Sprecher er gleichzeitig
hört: bis 4 Sprecher 32 kbit/s, bis 16 Sprecher 24 kbit/s, darüber 16 kbit/s.
Wer schweigt, sendet nichts. Der Server bündelt die Frames je Hörer und schickt
alle 10 ms so wenige Datagramme wie möglich.

| Lage | Pro Hörer (Download) | Am Server (ausgehend) |
| --- | --- | --- |
| Normalbetrieb, 1 bis 5 sprechen | 50–200 kbit/s | wenige Mbit/s |
| Schlimmster Fall, 100 von 100 senden | 2,5–4,6 Mbit/s | 250–460 Mbit/s |

Die Werte sind Größenordnungen, keine Zusagen; die obere Grenze des
schlimmsten Falls ist gemessen (siehe unten). Wer einen
großen Kanal betreibt, braucht eine entsprechend dimensionierte Leitung am
Server.

### Gemessene Last

Gemessen am 2026-12-22 mit `sg-load` (Release-Build): 100 simulierte
Teilnehmer in einem Kanal, **alle 100 senden gleichzeitig** 300 Sekunden lang
(80-Byte-Frames alle 20 ms, echte Verschlüsselung, alle über UDP). Server:
LXC-Container mit 2 Kernen und 2 GB RAM, Docker; Lastgenerator in einem
zweiten Container auf demselben Rechner.

| | Standard | Ende-zu-Ende |
| --- | --- | --- |
| Zustellung (schlechtestes Paar Hörer/Sprecher) | 100 % | 100 % |
| Verzögerung p50 / p99 / Maximum | 9,7 / 21,5 / 41,5 ms | 10,1 / 20,7 / 43,7 ms |
| Rückfälle auf WebSocket, Duplikate, falsch zugeordnet | 0 / 0 / 0 | 0 / 0 / 0 |
| CPU des Servers (100 % = ein Kern), Median / Spitze | 59 % / 78 % | 58 % / 78 % |
| Arbeitsspeicher des Servers | 22 MiB | 27 MiB |
| Ausgehend am Server | 463 Mbit/s, 53 800 Pakete/s | 462 Mbit/s, 53 700 Pakete/s |
| Eingehend am Server | 7,3 Mbit/s, 5 050 Pakete/s | 7,7 Mbit/s, 5 070 Pakete/s |

Was das heißt und was nicht:

- Ein Kern und wenige MiB RAM reichen für einen vollen Kanal, in dem alle
  durcheinanderreden. Die Grenze ist die **Leitung**: rund 4,6 Mbit/s je Hörer,
  rund 460 Mbit/s ausgehend am Server, wenn wirklich alle 100 gleichzeitig
  senden. Wer das tragen will, braucht eine Anbindung mit mindestens
  500 Mbit/s Upload; mit 100 Mbit/s gehen etwa 20 gleichzeitige Sprecher bei
  100 Hörern.
- Der Lastgenerator sendet 80-Byte-Frames; echte Clients senden bei mehr als
  16 Sprechern mit 16 kbit/s etwa halb so große Frames. Die Tabelle ist also
  die obere Grenze.
- Die Messung lief im internen Netz eines Rechners: keine Paketverluste, keine
  Laufzeit einer echten Leitung. Eine kleine Gegenprobe über das Internet
  (4 Teilnehmer, 30 Sekunden): 100 % Zustellung, p99 56 ms über UDP und 53 ms
  über den WebSocket-Rückfall. 100 Teilnehmer über das Internet wurden nicht
  gemessen.

#### Mit Flüstern (Protokoll 3)

Gemessen am 2026-12-23 mit dem Stand, der Flüstern und Führungskreis enthält
(Image `fluestern-eb8711e`), auf demselben LXC-Container (2 Kerne, 2 GB RAM).
Der Lastgenerator lief in einem eigenen Container auf demselben Rechner, jeder
Lauf 300 Sekunden, alle Teilnehmer über UDP. Die ersten beiden Spalten
wiederholen die Messung von oben. Die dritte ist eine Durchsage: 250
Teilnehmer in fünf Kanälen zu je 50, **einer** sendet an die 249 anderen,
dazu 2 Unbeteiligte in einem Kanal, den die Durchsage nicht nennt.

| | 100 senden, Standard | 100 senden, Ende-zu-Ende | Durchsage an 249 |
| --- | --- | --- | --- |
| Zustellung (schlechtestes Paar Hörer/Sprecher) | 100 % | 100 % | 100 % |
| Verzögerung p50 / p99 / Maximum | 15,5 / 21,1 / 69,8 ms | 9,4 / 14,5 / 43,1 ms | 9,4 / 11,1 / 23,9 ms |
| Rückfälle auf WebSocket, Duplikate, falsch zugeordnet | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| Frames bei Unbeteiligten | – | – | 0 |
| CPU des Servers (100 % = ein Kern), Median / Spitze | 51 % / 60 % | 51 % / 68 % | 13 % / 91 % |
| Arbeitsspeicher des Servers, Spitze | 70 MiB | 68 MiB | 86 MiB |
| Ausgehend am Server | 463 Mbit/s, 49 700 Pakete/s | 463 Mbit/s, 49 700 Pakete/s | 23 Mbit/s, 12 600 Pakete/s |
| Eingehend am Server | 7,2 Mbit/s, 5 030 Pakete/s | 7,7 Mbit/s, 5 060 Pakete/s | 0,25 Mbit/s, 300 Pakete/s |

- Der Umbau für das Flüstern hat den vollen Kanal nicht teurer gemacht: CPU
  und Leitung liegen auf dem Stand der Messung oben.
- Eine Durchsage an 249 Hörer kostet etwa ein Achtel eines Kerns. Die Spitze
  von 91 % ist der Augenblick, in dem alle 252 Teilnehmer gleichzeitig
  beitreten; danach lag die Last durchgehend bei 12 bis 14 %.
- Der Sender hat seine Flüsterschlüssel an genau die 249 Empfänger
  freigegeben, die beiden Unbeteiligten haben nichts gehört.
- Der Arbeitsspeicher ist höher als oben, weil ein Server alle drei Läufe
  hintereinander getragen hat: Frisch gestartet belegte er 4 MiB, nach dem
  ersten vollen Kanal 68 MiB, und diesen Wert hielt er auch im Leerlauf. Über
  die drei Läufe ist er nicht weiter gewachsen. Ob der Server den Speicher
  nach einer Lastspitze wieder freigeben könnte, wurde nicht untersucht.
- Netzwerkwerte sind Mittel über den ganzen Lauf samt Beitritt, gelesen aus
  den Zählern der Netzwerkkarte des Servers.

## Moderation

- **Stummschalten.** Ein Moderator (Recht „Mitglieder stummschalten“, höherer
  Rang) schaltet ein Mitglied stumm. Der Server verwirft dann alle
  Sprachpakete dieses Mitglieds, im Kanal und beim Flüstern, über UDP und
  über den Rückfall; auf die App des Mitglieds kommt es dabei nicht an. Die
  Stummschaltung steht in der Datenbank und gilt, bis ein Moderator sie
  aufhebt, auch über einen Neustart. Sie endet, wenn das Mitglied den Server
  verlässt oder entfernt wird: Wer mit einer neuen Einladung wiederkommt,
  ist ein neues Mitglied.
- **Bann mit Adresse.** Ein Bann sperrt immer den Schlüssel. Auf Wunsch
  sperrt er zusätzlich die Adresse, von der das Mitglied in diesem Moment
  verbunden ist: eine IPv4-Adresse einzeln, bei IPv6 das ganze /64-Netz.
  Eine gesperrte Adresse wird bei der Anmeldung und beim Beitritt mit
  `banned` abgewiesen, **für alle**, die von dort kommen, also auch für
  andere Mitglieder hinter demselben Anschluss, im selben Wohnheim oder
  hinter demselben Mobilfunk-NAT. Wer schon verbunden ist, bleibt bis zum
  nächsten Verbindungsaufbau verbunden. Ist das Mitglied beim Bann nicht
  verbunden, gibt es keine Adresse; der Server merkt sich Adressen von
  Mitgliedern sonst nicht. „Aufheben“ in der Bannliste hebt Schlüssel und
  Adresse zusammen auf.
- **Was nie gesperrt wird:** Loopback und die Adressen aus
  `TRUSTED_PROXIES`. Hinter einem Reverse-Proxy muss `TRUSTED_PROXIES`
  deshalb stimmen: Fehlt der Proxy dort, sieht der Server bei jedem Mitglied
  die Adresse des Proxys, und ein Bann mit Adresse sperrt alle aus. Ein
  solcher Bann lässt sich nur noch von einer anderen Adresse aus oder nach
  Korrektur von `TRUSTED_PROXIES` und einem Neustart in der Bannliste
  aufheben.
- **Besitz übertragen.** Ein Besitzer gibt seine Rolle im Rechtsklick-Menü
  eines Mitglieds ab und wird Admin. Zurück geht das nur durch den neuen
  Besitzer. Als Betreiber kommst du unabhängig davon immer mit
  `subraum-singularity owner-code` an einen neuen Besitzer-Code (siehe
  [Besitzer werden](#besitzer-werden)).
- Stummschalten, Aufheben, Bann (mit oder ohne Adresse) und die Übertragung
  stehen im Moderationsprotokoll.

## Sichtbarkeit

Eine Kategorie oder ein Kanal ist für alle sichtbar oder nur für die
genannten Rollen und Mitglieder. Es gibt nur Erlaubnisse; wer nicht genannt
ist, sieht nichts davon. Eingestellt wird das in der App (Menü einer
Kategorie oder eines Kanals, „Sichtbarkeit“).

- **Die Regel.** Ein Mitglied sieht einen Kanal, wenn es Kanäle verwalten
  darf, oder wenn die geltende Freigabe „alle“ lautet, oder wenn sie eine
  seiner Rollen oder es selbst nennt. Geltend ist die Freigabe des Kanals;
  hat er keine eigene, die seiner Kategorie. Mehrere Rollen addieren sich.
- **Der Server setzt es durch.** Was ein Mitglied nicht sieht, bekommt
  seine App gar nicht erst geschickt: nicht bei der Anmeldung, nicht als
  Ereignis, nicht in der Suche. Jeder Befehl auf einen solchen Kanal wird
  beantwortet, als gäbe es ihn nicht (`not-found`). Wer in einem solchen
  Funkkanal steht, ist für dieses Mitglied nicht im Funk.
- **Freigabe entzogen.** Der Kanal verschwindet sofort. Wer gerade in
  diesem Funkkanal steht, wird vom Server aus dem Funk genommen.
- **Wer Kanäle verwalten darf, sieht alles.** Das sind von Haus aus
  Besitzer und Admin, dazu jede Rolle, der du das Recht „Kanäle anlegen,
  ändern, löschen“ gibst. Ein privater Kanal ist privat gegenüber
  Mitgliedern, nicht gegenüber diesen Rollen. Nur sie erfahren auch, wer
  auf der Liste eines Kanals steht; alle anderen sehen höchstens das
  Schloss.
- **Verlässt jemand den Server oder wird entfernt,** verschwindet er aus
  allen Listen. Wird eine Rolle gelöscht, verschwindet sie aus allen
  Listen; ein Kanal, der nur für diese Rolle sichtbar war, ist danach nur
  noch für die sichtbar, die Kanäle verwalten dürfen.

Was die Sichtbarkeit **nicht** leistet:

- Sie schützt vor Mitgliedern, nicht vor dir als Betreiber: Text und
  Dateien kann der Betreiber dieses Servers lesen, auch in privaten
  Kanälen. Für Funk gilt unverändert der Modus des Kanals
  ([Die zwei Modi](#die-zwei-modi)).
- Im Moderationsprotokoll stehen Kanalnamen, etwa bei „hat X nach Y
  verschoben“ oder wenn eine Sichtbarkeit geändert wurde. Wer das Protokoll
  lesen darf, liest dort auch Namen von Kanälen, die er nicht sieht. Wer auf
  einer Liste steht, steht dort nicht.
- Was ein Mitglied gesehen hat, bevor ihm die Freigabe entzogen wurde, hat
  es gesehen. Ein Ticket für eine Datei, das es kurz vorher geholt hat,
  bleibt die wenigen Minuten gültig, die ein Ticket gilt.
- Flüstern an einzelne Personen hängt nicht an Kanälen. Es erreicht ein
  Mitglied auch in einem Funkkanal, den der Flüsternde nicht sieht; der
  Flüsternde erfährt dabei, dass die Person im Funk ist (und eine interne
  Kennung des Kanals, nicht seinen Namen). Wer das nicht will, blockiert
  das Flüstern dieser Person.
- Rechte je Kanal („alle lesen, nur manche schreiben“) gibt es nicht: Wer
  einen Kanal sieht, darf darin, was seine Rollen ihm überall erlauben.

## Aufnahme

Eingestellt wird das in der App (Server-Menü, „Aufnahme“, Recht „Einstieg
verwalten“; von Haus aus Besitzer und Admin).

- **Frei wählbare Rollen und Fragen.** Eine Rolle ohne Rechte außer Sehen,
  Beitreten, Sprechen, Schreiben, Anhängen, Threads und mit Rang 0 kann als
  „frei wählbar“ markiert werden. Antworten auf die Fragen geben solche
  Rollen. Wer eine solche Rolle in der Freigabe eines Kanals nennt, öffnet
  den Kanal damit für jeden, der sie wählt; die App warnt davor, der Server
  verhindert es nicht.
- **Regeln.** Sind Regeln veröffentlicht, wartet ein neues Mitglied, bis es
  zugestimmt hat: Es sieht nichts als die Regeln und die Fragen, keine
  Kanäle, keine Mitglieder, keine Rollen. Eine neue Fassung gilt für neue
  Mitglieder, oder alle werden gefragt, mit Frist oder sofort; wer nach der
  Frist nicht zugestimmt hat, wartet wieder (und verlässt den Funk), bis er
  zustimmt. Besitzer warten nie.
- **Aufräumen.** Wer nach der eingestellten Zahl von Tagen (Standard 7, 0
  heißt nie) noch nie aufgenommen wurde, wird vom Server entfernt, mit
  Eintrag „Server“ im Moderationsprotokoll.
- **Startkanal.** Ein neues Mitglied landet nach der Aufnahme im
  Startkanal: von Haus aus im ersten Textkanal, den es sieht; in der App
  lässt sich ein anderer einstellen und wieder auf „Standard“ setzen. Wer
  den eingestellten Kanal nicht sieht, landet im Standard.

**Der Nachweis der Zustimmung (für Betreiber).** Stimmt ein Mitglied den
Regeln zu, speichert der Server dazu den öffentlichen Schlüssel des
Mitglieds, dessen Fingerabdruck, die Fassung und die Zeit, nichts weiter
(keinen Namen). Dieser Nachweis bleibt, solange der Schlüssel Mitglied ist,
und **noch ein Jahr, nachdem das Mitglied den Server verlassen hat oder
entfernt wurde**; danach löscht der Server ihn von selbst. Lesen dürfen ihn
das Mitglied selbst und wer das Moderationsprotokoll lesen darf, auch über
den Fingerabdruck eines früheren Mitglieds; du als Betreiber liest ihn
ohnehin in der Datenbank (Tabelle `rule_consents`). **Deine Datenschutzerklärung als
Betreiber muss diesen Nachweis und die Frist von einem Jahr nennen.**

Früher löschen geht nur von Hand, in der Datenbank:

1. Sichern wie unter [Sicherung](#sicherung) und den Server angehalten
   lassen.
2. Die Datei `singularity.db` im Volume `singularity-data` (im Container
   `/data/singularity.db`; auf dem Host etwa unter
   `docker volume inspect <projekt>_singularity-data`, Feld `Mountpoint`;
   Compose setzt den Projektnamen davor, `docker volume ls` zeigt ihn) mit dem
   Werkzeug `sqlcipher` öffnen. Nötig ist **SQLCipher 4** (nicht im Image);
   ältere Pakete mancher Distributionen bringen 3.x mit und antworten dann
   „file is not a database“. `sqlcipher singularity.db`, dann
   `PRAGMA key = '<DATA_KEY>';`
3. `DELETE FROM rule_consents WHERE fingerprint = 'XXXX XXXX XXXX XXXX XXXX';`
   (der Fingerabdruck in Großbuchstaben, wie die App ihn zeigt), dann
   `.quit`.
4. Server wieder starten.

## Wartung

- Beim Start schreibt der Server `voice on udp <Adresse>, clients are told port
  <Port>` ins Log: die Adresse, auf der er UDP empfängt, und den Port, den er
  Clients nennt. Mit `RUST_LOG=subraum_singularity=debug` kommen Zeilen für Funk-Beitritt,
  bestätigte UDP-Adresse und Wechsel in den Rückfall dazu (nur Nutzer- und
  Kanal-ID, keine Schlüssel).
- Mit `VOICE_STATS_SECS=10` schreibt der Server alle 10 Sekunden eine Zeile
  `voice stats 10s: …` mit den Summen dieses Abschnitts: zugestellte
  Sprachframes (`udp_frames`, `ws_frames`), UDP-Pakete und Bytes, Aufrufe
  zum Senden (`send_calls`), Teilversand (`partial`), wegen vollem
  Sendepuffer oder aus anderem Grund verworfene Pakete (`dropped_full`,
  `dropped_error`) und die direkten Antworten an Clients (`replies`). Es
  sind nur Zahlen: keine Inhalte, keine Schlüssel, keine Nutzer oder
  Adressen.
- Endet ein Funk-Teil des Servers unerwartet, beendet sich der ganze Server
  mit einem Fehler, statt ohne Funk weiterzulaufen; `restart: unless-stopped`
  startet ihn neu.
- Jede Verbindung darf höchstens 20 Befehle pro Sekunde schicken, kurzzeitig
  bis zu 2 × `VOICE_CHANNEL_MAX` + 50, mindestens 100 (also 250 bei 100 Plätzen
  pro Kanal), damit Schlüssel auch dann ankommen, wenn nach einem Neustart
  alle gleichzeitig zurückkommen; darüber antwortet der Server mit `limit`,
  ohne die Verbindung zu trennen.
- Gesundheitsprüfung: `GET /healthz` antwortet `ok`. Das Image enthält kein
  `curl`; eine Prüfung in Compose braucht ein eigenes Werkzeug.
- Stoppen: `docker compose stop` (SIGTERM, der Server schließt sauber).
- Die Datenbank liegt in `/data/singularity.db`; Zertifikat und Schlüssel des
  selbstsignierten Zertifikats daneben (`tls-cert.pem`, `tls-key.pem`).

## Sicherung

Die Datenbank läuft im WAL-Modus: Neue Daten stehen zuerst in
`singularity.db-wal` und erst später in `singularity.db`. Bei einem jungen
Server steht dort fast alles. **Wer nur `singularity.db` kopiert, während der
Server läuft, bekommt eine fast leere Sicherung.**

So wird gesichert:

1. Server anhalten: `docker compose stop singularity`
2. Das **ganze** Volume `singularity-data` sichern: die Datenbank, dazu
   `singularity.db-wal` und `singularity.db-shm`, falls vorhanden, und die
   Zertifikatsdateien `tls-cert.pem` und `tls-key.pem`.
3. Server wieder starten: `docker compose start singularity`

Die `.env` (mit `DATA_KEY`) gehört **nicht** in dieselbe Sicherung; sie wird
getrennt aufbewahrt. Eine Wiederherstellung braucht denselben `DATA_KEY`,
sonst startet der Server nicht.

Ohne `tls-cert.pem`/`tls-key.pem` erzeugt der Server beim nächsten Start ein
neues selbstsigniertes Zertifikat. Dann meldet jeder Client, der das alte
Zertifikat gespeichert hat, ein geändertes Zertifikat. Die Zertifikatsdateien
deshalb immer mitsichern und mit zurückspielen.
