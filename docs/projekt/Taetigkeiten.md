# Tätigkeiten: Singularity auf dem Branch `feat/singularity-fluestern`

Zeitraum: 2026-12-22 bis 2026-12-25 (vier Tage). Stand dieses Protokolls:
Commit `389c59c` vom 2026-12-25, 01:26 Uhr; 133 Commits seit `main`.

## Wie dieses Protokoll zu lesen ist

- **Singularity** ist der Server-Modus von subraum: ein dauerhafter, selbst
  gehosteter Server mit Mitgliedern, Rollen, Kanälen, Sprache und Text. Er
  steht neben dem Mesh (der bisherigen Sitzung ohne Server).
- **Funk** heißt die Sprache auf einem Singularity-Server. **Flüstern** ist
  Sprechen an eine gewählte Liste statt in den eigenen Kanal. Ein
  **Commander** ist höchstens einer je Funkkanal; die Commander einer
  Kategorie bilden den **Führungskreis**.
- **Protokollnummer** (`SINGULARITY_PROTOCOL_VERSION`): Server und App
  verbinden sich nur bei genau gleicher Nummer. **Schemanummer**: Stand der
  Datenbank des Servers; jede Umstellung ist eine Einbahnstraße (zurück nur
  mit Sicherung und altem Image).
- **Testserver** ist der Container LXC 115 (`singularity.raumdock.org`).
  Gebaut werden seine Images auf LXC 103, weil LXC 115 dafür zu klein ist
  (2 Kerne, 2 GB).
- **`sg-smoke`** ist ein Client ohne Oberfläche für Tests, **`sg-load`** das
  Lastwerkzeug (viele simulierte Mitglieder in einem Prozess).
- **Quellen:** `git log main..HEAD`, die Pläne und Entwürfe unter
  `docs/superpowers/`, `CHANGELOG.md`, `deploy/singularity/README.md`,
  `CLAUDE.md`. Kurze Hashes in Klammern nennen die Commits zum Nachprüfen.
  Wo zusätzlich die Arbeitsnotizen der Claude-Sitzung benutzt sind (sie
  liegen nicht im Repo), steht „(Arbeitsnotiz)“ dabei.
- **Uhrzeiten:** Commits tragen Ortszeit (+01:00). Die Rollout-Notizen in den
  Plänen und die Namen der Sicherungen tragen UTC. Ein Rollout um 23:33 UTC
  am 24.12. liegt nach Ortszeit am 25.12. um 00:33 Uhr. Die Tage unten folgen
  der Ortszeit der Commits; bei Rollouts steht die UTC-Zeit der Notiz dabei.
- „Nicht festgehalten“ heißt: Die Quellen sagen dazu nichts.

## Vorgeschichte (nicht Teil dieses Protokolls)

Teil 1 (Fundament: Server, Identität, Einladung, Kanalbaum) und Teil 2 (Funk)
sind vor diesem Branch entstanden und liegen auf `main`; ihre Pläne tragen das
Datum 2026-12-21. Am 2026-12-22 wurden auf `main` noch Teil 2 zusammengeführt,
die Lastmessung von Teil 2 eingetragen sowie Entwurf und Plan für Teil 3
geschrieben. Der Branch beginnt bei `2d54422`. Der Testserver lief zu diesem
Zeitpunkt mit dem Image `main-6a2afb9` (Teil 2).

---

## 2026-12-22 (24 Commits)

### Gebaut

- **Protokoll 3 für Flüstern und Commander.** Nachrichten für Flüsterziele
  und Commander, dazu im Sprachformat die Ziel-Nummer („Slot“: 0 eigener
  Kanal, 1 bis 8 Flüsterlisten, 9 Führungskreis) (`f2e610f`, `e55d367`).
- **Server, Teil 3.** Schema 3 mit der Liste „Flüstern blockieren“ und dem
  Recht, Commander zu ernennen (`17c7ce5`); Umbau des Verteilers auf
  serverweite Sprechernummern und einen Takt je Hörer (`41bd9cf`);
  Commander-Status (`a48dc6d`); Flüsterziele als gepflegte Empfängermengen
  (`bcac8c4`); die Befehle dazu und die Weitergabe der Schlüssel je Slot
  (`1ad2ce4`); Tests über echte Verbindungen, über UDP und über den
  Rückfall auf WebSocket (`0861a52`, `4e9e109`). Servertests laut Plan am
  Ende: 267 + 4.
- **Client-Kern, Anfang von Teil 3.** Der Client baut wieder gegen
  Protokoll 3 (`c055c15`); Sender-Schlüssel werden je Slot verpackt
  (`e70de8b`); die Empfangskette für Ende-zu-Ende als eigener Typ
  (`faf36a5`); eine Schlüsselkette je Flüsterziel (`bf0b9ed`). Clienttests
  laut Plan: 243 + 24.
- **Arbeitsumgebung.** Für das Notebook ein kleines lokales Rust-Image
  (`subraum-rust-local`), weil das volle Testimage dort nicht gebaut war
  (`41085f7`).

### Sicherheitsprüfung

- Die Befunde aus `Securityfindings.md` (Datei des Prüfers) wurden gegen den
  Code geprüft; alle 13 wurden bestätigt, Urteil und Arbeit je Befund stehen
  in `docs/superpowers/plans/2026-12-22-security-review.md` (`d6b3118`).
- Am selben Tag behoben, je ein Commit mit Test:
  - SG-02: Der Besitzer-Code steht nie mehr im Server-Log (`328d789`).
  - SUB-04: Die Warteschlange je Verbindung ist begrenzt; wer nicht liest,
    wird getrennt (`a920169`).
  - SUB-06: `TRUSTED_PROXIES` für den Signalisierungsserver des Mesh
    (`server/init`), damit Nutzer hinter dem Proxy eigene Limits bekommen
    (`64d4070`).
  - SUB-01: Betriebsgeheimnisse stehen nicht mehr in versionierten Dateien
    und nicht im Build-Kontext (`bc9f22e`).
  - SUB-02: Die Prüfsummen der Installer schlagen geschlossen fehl und sind
    an den Dateinamen gebunden (`be9f50e`).
  - SUB-03 und SUB-08: lokale Steuer-Schnittstelle mit privater Datei,
    Frist für die Anmeldung, Grenzen für Verbindungen und Größe (`ab84061`).
- Die Regeln der Prüfung für den Client (Schlüssel nur an Empfänger, die
  sich aus der eigenen Liste erklären lassen) wurden in den Plan von Teil 3
  übernommen (`28e28dd`).

### Entscheidungen des Besitzers

- **SUB-05, Raumzugang nach Ablauf der Einladung:** Das Raum-Token bleibt
  gültig; nur Link und PIN laufen ab. Folge: Text in der App neben der PIN,
  Vermerk im Code, Tests (`4d1ae05`, am Folgetag `b4b56d5`).
- Die Entwurfsentscheidungen des Plans von Teil 3 wurden freigegeben, Start
  mit Aufgabe 1 (Arbeitsnotiz).
- Arbeitsweise (Arbeitsnotiz, Torsten): „ich arbeite am notebook und habe
  wenig internet … ich werde die session oft wiederherstellen müssen“.
  Folge: kleine Commits, Häkchen im Plan im selben Commit, vor großen
  Downloads fragen.

### Rollout und Infrastruktur

- **Produktion, nicht der Testserver:** Der Fix zu SUB-06 ging am 2026-12-22
  auf den produktiven Signalisierungsserver des Mesh (`edacf8d`). Dabei
  wurde festgestellt, dass die Produktion mit Mesh-Protokoll 2 läuft (Stand
  der veröffentlichten App 0.4.0), `main` aber schon Protokoll 3 trägt. Der
  Fix wurde deshalb als eigener Zweig `hotfix/init-trusted-proxies` auf dem
  Produktionsstand gebaut (142 Tests) und nur dieser ausgerollt. Der
  Besitzer hat diesen Rollout ausdrücklich freigegeben (Arbeitsnotiz).
- Testserver LXC 115: an diesem Tag unverändert (Teil 2).

### Probleme

- Zwischen den Aufgaben kompilierten `apps/singularity-client` und
  `src-tauri` nicht (der Server war schon auf Protokoll 3, der Client noch
  nicht). Die Prüfungen der Steuer-Schnittstelle liefen deshalb zunächst in
  einem Hilfs-Crate; im echten Crate erst am Folgetag.
- Die e2e-Skripte und die GitHub-Workflows ließen sich an diesem Tag auf dem
  Notebook nicht ausführen (so im Sicherheitsplan vermerkt).

### Parallele Agenten

Nicht festgehalten.

---

## 2026-12-23 (59 Commits)

### Gebaut: Teil 3 fertig (Flüstern, Commander)

- **Client-Kern.** Flüsterziele und -quellen im Sprachkern (`d232073`);
  aufgenommene Frames tragen ihren Slot, Sitzungen werden aus dem Abbild des
  Servers eingewiesen (`733f439`); Listen, Commander und Blockaden im
  `Manager` (`ba66da9`). Clienttests laut Plan: 269 + 24.
- **App-Hülle (Tauri).** Befehle für Flüstern und Commander, Sende-Slot
  (`af0c81c`, `e3d52f4`); `src-tauri` 120 Tests.
- **Oberfläche.** Sendeabsicht mit Ziel (`7ea7037`), Logik der Flüsterlisten
  (`b8c19dc`), Flüsterzeile in der Funk-Leiste, Listeneditor, Commander-Marke
  und Menüs, Blockieren, Flüsterzeile im Overlay (`12e613e`, `962b753`),
  Dialog für die Taste des Führungskreises (`60494ee`).
- **Tests von Ende zu Ende.** `e2e/whisper.sh`: ein Server und bis zu fünf
  Mitglieder ohne Oberfläche in eigenen Containern (`eb8711e`), erweitert um
  einen Ende-zu-Ende-Kanal (`d56458c`, `e29067e`); `sg-load` mit drei Arten
  von Flüsterläufen und ein Flüsterabschnitt in `e2e/singularity.sh`
  (`9f9c60e`, `5deff0e`).
- **Doku.** Changelog, Betreiberhinweise, Projektnotizen (`33a1d2a`,
  `a7f7b14`, `b5ae712`, `10f85a3`, `f5dbe8c`).
- **Stand der Prüfungen am Abend:** `bash e2e/test-all.sh`,
  `e2e/singularity.sh` und `e2e/whisper.sh` (80 Prüfungen) liefen auf dem
  Notebook durch. Seit 2026-12-23 baut das Notebook `src-tauri` und die
  Oberfläche ohne Docker (`123a019`).

### Gebaut: nach dem ersten Durchklicken durch den Besitzer

Der Besitzer hat an diesem Nachmittag in der Mac-App gegen den Testserver
Kanalfunk, beide Flüsterarten und den Führungskreis ausprobiert, mit
Gegenstellen ohne Oberfläche, die das Gehörte zurücksenden
(`sg-smoke voice --echo`, `2b531d0`). Daraus entstanden:

- Die Verbindung versucht die nächste Adresse, wenn eine nicht antwortet
  (der Hostname hatte einen toten IPv6-Eintrag) (`e564964`).
- Tasten lassen sich auch außerhalb von Windows belegen; sie wirken, solange
  das Fenster den Fokus hat (`820ea1b`).
- „Einstellungen“ im Servermenü mit einem Abschnitt für Flüstern und
  Führungskreis (`d844852`); Commander werden oder abgeben von dort
  (`72ab9ae`).
- Eine Flüsterliste ist entweder eine Gruppenliste (Personen) oder eine
  Raumliste (Kanäle) (`4ba473c`); „Bearbeiten“ in der Funk-Leiste, Löschen
  in den Einstellungen (`92041a1`).
- Eine Flüsterliste merkt sich je Person den Fingerabdruck; der Name hilft
  nur beim Auswählen (`9bf4e8c`).
- Der Commander-Status folgt einem Kanalwechsel; der eigene Name und
  Flüsternde leuchten im Kanalbaum (`c2f14ca`).
- `sg-smoke` kann bis zu zwei Stunden im Funk bleiben (`6c080eb`).

### Gebaut: Sicherheit, zweiter Durchgang

- „Nur E2E senden“ sperrt einen Kanal im Standard-Modus, bis der Nutzer
  zustimmt (SG-05) (`895dd3c`); bestätigte Kontakte: wer einen anderen
  Fingerabdruck zeigt als den bestätigten, bekommt keinen Flüsterschlüssel
  (SG-04) (`7127c53`).
- Der Prüfer hat am selben Tag nachgeprüft und zwei Punkte offen gelassen.
  Beide wurden bestätigt und behoben: Die Sendesperre und das Vertrauen beim
  Flüstern werden jetzt im Client-Kern entschieden, nicht in der Oberfläche;
  Listen und erwartete Fingerabdrücke gehen in einem Schritt an den Kern
  (SG-05, SG-06) (`deb7c1e`, `7c98324`, `661084e`). Prüfungen danach: Client
  278 + 30, `src-tauri` 122, vitest 263.
- Offen geblieben und so vermerkt: ein Test über Webview, Tauri und
  Sprachkern zusammen (es gibt kein Gerüst dafür) und eine Prüfung der
  Sendesperre nach echter Unterbrechung durch den Besitzer (`0fae9d0`).

### Gebaut: gebündeltes Senden (ohne Messung)

Zähler für den Sprachversand und ein abschaltbarer gebündelter Sendeweg
(`sendmmsg`, Einstellung `VOICE_SEND_BATCH`, Vorgabe 1 = aus) nach dem
Arbeitsauftrag `Enhancements.md` (`fe01fa4`). Die Messung dazu wurde nicht
gemacht (siehe Entscheidungen).

### Gebaut: Teil 4a (Text) und Antworten

- Wünsche des Besitzers in die Teileliste aufgenommen: Bildschirmfreigabe,
  GIFs, Linkvorschau, Chat je Funkkanal, Dateien teilen (`49e307d`,
  `ef845cd`). Entwurf für Teil 4 (`7c462ae`), Entscheidungen eingetragen
  (`7bf5447`), Plan für 4a (`cb76a44`).
- **Protokoll 4, Schema 4:** Nachrichten auf dem Server mit Verlauf,
  Bearbeiten, Löschen, Sendegrenze (`f51f163`, `16f74ba`); Aufrufe im
  Client-Kern und in der Hülle (`55ddb57`); Verlaufs-, Ungelesen- und
  Eingabelogik sowie ein Markdown-Leser ohne HTML (`06319b1`); Textkanäle
  und der Chat eines Funkkanals in der Oberfläche (`ffce815`);
  `e2e/text.sh` mit drei Mitgliedern und einem Neustart (`a212824`).
- **Protokoll 5, Schema 5:** auf eine bestimmte Nachricht antworten, als
  flache Antwort im Kanal (`ad7b1c7`).
- Der Plan vermerkt zu 4a ausdrücklich: Diese Oberfläche hat niemand laufen
  sehen; geprüft sind Typen, Build und Logiktests. Nach 4a wurden
  `e2e/test-all.sh`, `e2e/singularity.sh` und `e2e/whisper.sh` nicht erneut
  ausgeführt.

### Entscheidungen des Besitzers

- Rollout von Teil 3 auf den Testserver erlaubt.
- Regel (im Changelog und in `CLAUDE.md` festgehalten): Ein Anzeigename
  bestimmt nie ein Flüsterziel; eine Liste ist Gruppe oder Raum, nie beides.
- Das Daten-Volume des Testservers leeren (die Besitzer-Identität war
  unbrauchbar).
- Eigener DNS-Eintrag für den Testserver; ja zur vorübergehenden Maschine
  für die Lastmessung.
- Richtung: Die Entwicklung geht weiter; die Messungen zum gebündelten
  Senden und Optimierungen danach kommen später. `VOICE_SEND_BATCH` bleibt
  bis dahin 1.
- Teil 4: Der Chat eines Funkkanals ist dauerhaft; GIFs mit Suche bei einem
  Anbieter, und zwar KLIPY (`f6e6d69`); Linkvorschau durch den Server mit
  Bild; Reihenfolge 4a, 4b, 4c. Vier weitere Punkte des Entwurfs
  (Schreibrecht ab Werk, Dateigrenzen, Abruf nur für Mitglieder,
  Aufbewahrung) sind dort als „noch nicht ausdrücklich entschieden“ geführt
  und nach Vorschlag gebaut.
- Rollout von 4a: „ausrollen und die app neu bauen“.
- Anforderung nach dem Rollout: „Reply muss gehen, so dass man auf eine
  spezielle Nachricht antwortet (Threading).“ Rollout dazu: „ja auf 115
  ausrollen“.

### Rollouts auf den Testserver

| Zeit (UTC) | Image | Protokoll / Schema | Sicherung davor | Geprüft | Nicht geprüft |
| --- | --- | --- | --- | --- | --- |
| 09:57 | `fluestern-eb8711e` | 3 / 3 | `singularity-data-20261223-095720.tgz`; altes Image als `before-fluestern-20261223-095720` | gleiche Server-ID, `healthz` 200; zwei Mitglieder ohne Oberfläche über das Internet, direktes Flüstern über zwei Kanäle (436 von 450 Frames gehört), Schlüssel nur an das gelistete Mitglied | UDP: beide Proben liefen über den Rückfall |
| 22:12 | `text-a212824` | 4 / 4 | `singularity-data-20261223-221236.tgz`; `before-text-20261223-221236` | gleiche Server-ID, `healthz` 200; ein Mitglied ohne Oberfläche mit Protokoll 4 angemeldet, leeren Verlauf gelesen | Schreiben auf diesem Server, Funk nach der Umstellung, die Oberfläche |
| 22:35 | `text-ad7b1c7` | 5 / 5 | `singularity-data-20261223-223556.tgz`; `before-reply-20261223-223556` | gleiche Server-ID, `healthz` 200; Anmeldung mit Protokoll 5, leeren Verlauf gelesen | Schreiben und Antworten dort, Funk nach der Umstellung |

Dazwischen, am Nachmittag: Das Daten-Volume wurde auf Wunsch des Besitzers
geleert; der alte Stand liegt als `singularity-data-20261223-133724.tgz` auf
LXC 115. Der Server hat seitdem eine neue Server-ID.

Passende App-Builds laut Plan: `test-build/0.4.0-text-ad7b1c7` für
Protokoll 5; ältere Builds verbinden sich danach nicht mehr.

### Infrastruktur

- **DNS:** `singularity.raumdock.org` bekam einen eigenen A-Eintrag. Vorher
  fiel der Name unter den Platzhalter `*.raumdock.org`, dessen IPv6-Eintrag
  auf eine Adresse zeigt, die diese Infrastruktur nicht bedienen kann. Der
  Platzhalter selbst blieb unverändert (`18fed7f`).
- **Lastmessung** (`0d38840`): Lastgenerator in einem vorübergehenden
  Container LXC 116 (6 Kerne), danach gelöscht; Ziel war ein Wegwerf-Server
  auf LXC 115 (gleiches Image, eigenes Volume, eigener Port), danach
  entfernt, damit der Server des Besitzers keine Testmitglieder bekommt.
  Drei Läufe zu je 300 Sekunden, alle bestanden: 100 Sender Standard
  (Zustellung 100 %, p99 21,1 ms, CPU-Median 51 % eines Kerns), 100 Sender
  Ende-zu-Ende (100 %, 14,5 ms, 51 %), Durchsage an 249 Hörer in 5 × 50 mit
  2 Unbeteiligten (100 %, 11,1 ms, 0 Frames bei Unbeteiligten, CPU 13 %).
  Tabelle in `deploy/singularity/README.md`.
- Der Bau des Images für 4a hinterließ etwa 23 GB Build-Cache auf LXC 103
  (Platte zu 70 % belegt); nicht aufgeräumt, weil der Cache dort mit anderen
  Projekten geteilt wird.

### Probleme und ihre Lösung

- **UDP-Port von außen nicht erreichbar.** Pakete an den Sprach-Port (UDP
  8443) kamen am Host nicht an, andere UDP-Ports schon; etwas vor dem Host
  verwarf sie. Bis dahin lief jeder Client über den Rückfall (`73f5bcc`).
  Laut Arbeitsnotiz wurde der Port noch am selben Tag beim Hoster geöffnet;
  im Plan von Teil 3 ist das **nicht** nachgetragen (siehe `Stand.md`,
  Abschnitt 8).
- **Besitzer-Identität unbrauchbar:** gelöst durch das Leeren des Volumes
  (oben).
- **Toter IPv6-Eintrag:** im Client umgangen (`e564964`), im DNS durch den
  eigenen A-Eintrag behoben.
- **`sg-load` sendete zu wenig.** Auf der Docker-VM des Notebooks kamen nur
  97,5 % der Frames hinaus, die Läufe von Teil 2 fielen durch. Ursache war
  das Nachholen verpasster Takte; behoben (`cd45ca4`).
- **Das Notebook taugt nicht als Lastgenerator.** Die Probe mit 100 Sendern
  scheiterte dort am Rechner, nicht am Server (Senderate 97,9 %, p99
  61,8 ms). Deshalb die vorübergehende Maschine.
- **Zwei Images auf einem Build-Volume:** Die Rust-Stufe von `test-all.sh`
  scheiterte, solange sie das Volume des anderen Images teilte; mit eigenem
  Volume lief sie (in `CLAUDE.md` festgehalten).
- **Berichtigte Aussage:** Der Hinweis im verschlüsselten Funkmodus hieß
  „Der Server kann diesen Kanal nicht mehr mithören“. Die Sicherheitsprüfung
  hat das als zu absolut bewertet (SG-04); er heißt jetzt „E2E für die
  angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht
  Verbindungsdaten.“
- **Fremde Dateien mit eingecheckt:** Ein `git add -A docs` nahm einmal
  ungespeicherte Dateien des Besitzers oder Prüfers mit; seitdem werden
  Dateien einzeln benannt (Arbeitsnotiz; welcher Commit, ist nicht
  festgehalten).
- Beobachtet und nicht untersucht: Der Arbeitsspeicher des Servers geht mit
  dem ersten vollen Kanal von 4 auf 68 MiB und bleibt dort im Leerlauf.

### Parallele Agenten

Nicht festgehalten.

---

## 2026-12-24 (12 Commits)

### Gebaut

- **Teil 4b, Dateien (Protokoll 6, Schema 6):** Dateien, Bilder und GIFs an
  Nachrichten; auf dem Server versiegelt gespeichert, Übertragung über
  einmalige Tickets (`2315bcc`). Ohne eigene Plandatei gebaut; der Nachtrag
  im Plan von 4a nennt die Abweichungen vom Entwurf (unter anderem: eine
  Datei steht beim Übertragen ganz im Arbeitsspeicher).
- **Teil 4c, Suche und Linkvorschau (Protokoll 7, Schema 7):** Suche im
  Verlauf als Durchlauf über die neuesten 20 000 Nachrichten statt eines
  Volltextindex; Linkvorschau, die der Server abruft (`ccd5b4b`).
- **GIF-Suche (Protokoll 8, Schema 8):** bei KLIPY, aus der App heraus
  (`ff3778b`); der Auswahldialog sucht beim Tippen (`c513837`).
- **App-Version 0.5.0** (`f05d59d`).
- **Rollen und Moderation (Protokoll 9, Schema 9):** Rollen mit Rang, die
  festen Rollen Admin und Moderator, Entfernen, Bann nach Schlüssel,
  Mitglieder zwischen Funkkanälen verschieben (auch durch Ziehen),
  Bannliste, Moderationsprotokoll (`1148ad5`, `35680ea`, `5300650`,
  `ebf1cc9`). Ohne eigenen Entwurf gebaut. Dabei wurde am Hauptfenster die
  Dateiablage von Tauri abgeschaltet, weil sie HTML-Ziehereignisse vom
  Webview fernhielt.
- **Serverpasswort aus der App (Protokoll 10, kein neues Schema)**
  (`d4ac8b5`).
- Prüfungen laut Plan nach dem letzten Schritt: Protokoll-Crate 61, Server
  333 + 4, Client 282 + 30, `src-tauri` 125, vitest 333.

### Entscheidungen des Besitzers

- „4b und 4c bauen“.
- **GIF-Suche geändert:** Nach dem Lesen der Bedingungen von KLIPY (Abfragen
  nur vom Client, kein Durchreichen, kein erneutes Hosten) sucht die App
  direkt bei KLIPY. Das ist die eine bewusste Ausnahme von der Regel „der
  Client ruft keine fremde Adresse ab“. Damit wurde die Festlegung vom
  Vortag („über den eigenen Server“) ersetzt.
- Testserver: „bitte 115 deployen - wir sind in der entwicklung, 115 so oft
  deployen wie nötig!“ Seitdem gilt eine Dauererlaubnis für LXC 115 (nicht
  für die Produktion); gesichert wird weiterhin vor jeder Umstellung.
- Version 0.5.0 auf Wort des Besitzers (Arbeitsnotiz).
- Anforderungen: „Rechtesystem: Kick/Bann, Create Channels, Delete Messages,
  Delete Channels, Serverpassword, Invite Generieren“, „user durch die
  Kanäle verschieben“, „Moderatorrollen“, „Verschieben der Kanäle via Drag
  and Drop“.
- Zum Serverpasswort: „es muss aus der app heraus änderbar sein“.

### Rollouts auf den Testserver

| Zeit (UTC) | Image | Protokoll / Schema | Sicherung davor | Geprüft | Nicht geprüft |
| --- | --- | --- | --- | --- | --- |
| 10:02 | `text-ff3778b` | 8 / 8 | `singularity-data-20261224-100216.tgz` (eine frühere desselben Tages: `…-100042.tgz`); `before-4bc-20261224-100042` | gleiche Server-ID, `healthz` 200; Anmeldung mit Protokoll 8, eine Suche lieferte Nachrichten | Schreiben, Dateien, Linkvorschau und der GIF-Schlüssel dort, Funk nach der Umstellung, die Oberfläche |
| 10:29 | `mod-ebf1cc9` | 9 / 9 | `singularity-data-20261224-102929.tgz`; `before-mod-20261224-102929` | gleiche Server-ID, `healthz` 200; Anmeldung mit Protokoll 9 | jeder Moderationsbefehl dort, Funk nach der Umstellung |

Beim Rollout von Protokoll 8 wurde der GIF-Schlüssel in die Umgebung des
Servers eingetragen; die Linkvorschau steht auf ihrer Vorgabe (an), der
Server ruft seitdem verlinkte Seiten ab. Passende App-Builds laut Plan:
`test-build/0.5.0-text-f05d59d`, dann `test-build/0.5.0-mod-ebf1cc9`.

### Probleme

- Die Dokumentation von KLIPY nennt Adresse und Antwortform der Suche nicht;
  beides wurde aus einer einzigen echten Abfrage mit dem Schlüssel des
  Besitzers gelernt. Der Schlüssel ist im Testbetrieb (100 Abfragen je
  Stunde).
- Zwischen dem letzten Commit um 11:49 Uhr und dem nächsten nach
  Mitternacht: nicht festgehalten.

### Parallele Agenten

Für die Commits dieses Tages nicht festgehalten. Laut Arbeitsnotiz liefen
bis zum Folgetag zwei Agenten in eigenen Arbeitskopien (siehe 2026-12-25).

---

## 2026-12-25 (38 Commits bis `389c59c`)

### Gebaut

- **Dateien per Ziehen-und-Ablegen und Einfügen, „Chat“ in der Funk-Leiste**
  (ohne Protokolländerung): reine Regeln, ein Befehl der Hülle, der eine
  abgelegte oder eingefügte Datei übernimmt, die Oberfläche dazu
  (`1d5256f`, `443b750`, `1133e8f`, `302138c`, `3341d65`).
- **Moderation 2 (Protokoll 11, Schema 10):** Stummschalten durch
  Moderatoren (der Server verwirft die Sprachpakete), Bann zusätzlich nach
  Adresse, Besitz übertragen (`436f38b`, `7999b78`, `bc8344a`, `26dce6a`,
  `de4e640`, `e4dd7cb`, `d1c30a0`).
- **Sichtbarkeit von Kategorien und Kanälen (Protokoll 12, Schema 11):**
  Eine Kategorie oder ein Kanal ist für alle sichtbar oder nur für genannte
  Rollen und Mitglieder; der Server schickt einem Mitglied nur, was es
  sieht (`8c8698d`, `490f539`, `9783f3a`, `936e50a`, `85dea81`, `389c59c`).
  Prüfungen laut Plan auf dem Endstand: Protokoll-Crate 68, Server 373 + 4,
  Client 283 + 30, `src-tauri` 130, vitest 358, `e2e/text.sh` 24 Prüfungen.
  Nicht ausgeführt: `e2e/test-all.sh`, `e2e/singularity.sh`,
  `e2e/whisper.sh`. Den Dialog hat niemand geöffnet.

### Planung und Entwürfe

- **Anforderungsliste** als Eingang für alles Neue angelegt
  (`docs/superpowers/plans/2026-12-25-anforderungen.md`, `7b5975e`) und
  seitdem mit jedem Schritt nachgeführt.
- **Entwürfe mit ihren offenen Fragen:** Bots (`c44809f`), Sichtbarkeit mit
  Plan (`d6a0974`), Kanalsymbole und Erwähnungen (`0ba0987`), Forum
  (`514256b`), Bildschirmübertragung (`6d59949`), Community-Einstieg
  (`1e72c74`).
- **Prüfung der Bedienbarkeit** nach Nutzerwegen: 68 Befunde, aus dem Code
  gelesen, nicht am Bildschirm gesehen, mit einer Prüfliste von 18 Punkten
  für den Besitzer (`936a8d0`).

### Entscheidungen des Besitzers

- **Regel für neue Anforderungen:** „Alle neuen Anforderungen werden erst
  geplant und in den Prozess mit aufgenommen. Wir dürfen hier nix
  durcheinanderwerfen.“ Folge: erst Eintrag in die Liste, dann Entwurf und
  Plan, dann Bau in der Reihenfolge der Liste, ein Protokollschritt nach
  dem anderen.
- **Sichtbarkeit:** nur Erlaubnisse, „ohne Erlaubnis ist es ein Verbot“;
  „vor dem besitzer ist nichts verborgen, das geht rechtlich schon nicht“
  (`2d813d2`); auch Admins sehen jeden privaten Kanal („wer Kanäle
  verwalten darf, sieht alle“).
- **Symbole und Erwähnungen** (`4986637`, `d9a1ab2`): Forum mit zwei
  überlappenden Sprechblasen, Funk mit Lautsprecher; beide Stufen der
  Erwähnungen, Benachrichtigung abschaltbar mit drei Schaltern; Rollen und
  alle nur mit eigenem Recht.
- **Forum** (`ac82b3d`, `d9a1ab2`): „Foren werden eine Pagination haben – es
  werden Foreneinträge nicht ausgeblendet!“; Ersteller und Moderation
  bearbeiten und löschen, mit Kennzeichnung und Rangregel; ein gelöschtes
  Thema bleibt als gelöscht sichtbar. Der Entwurf muss darauf umgearbeitet
  werden.
- **Bildschirmübertragung** (`b55b871`, `2b81be3`, `1170168`): die höchste
  Qualität am Server einstellbar, „so dass Serveradmins Bandbreite besser
  berechnen und sparen können“; Freigeben als eigenes Recht; zwei Ebenen der
  Grenze und eine Stufe je Rolle („ja das passt erstmal so“); nur
  lizenzfreie Codecs (VP9 oder AV1), kein H.264; alle drei Desktop-Systeme
  und mehrere Teilende in der ersten Lieferung. Drei dieser Antworten
  weichen von der Empfehlung des Entwurfs ab; er muss umgearbeitet werden.
- **Bots** (`d9a1ab2`): HTTP-Schnittstelle mit Token, gegen die Empfehlung
  des Entwurfs; kein Funk; höchstens 25 Bots. Der Entwurf muss umgearbeitet
  werden.
- **Community-Einstieg** (`1170168`): erst Interessen, dann Regeln; vor der
  Zustimmung nichts sichtbar; ein eigenes neues Recht; der Nachweis der
  Zustimmung wird aufbewahrt.
- **Rangregel beim Löschen fremder Nachrichten** gilt überall (`d9a1ab2`).
- **Bedienbarkeit, Auswahl** (`c483439`): sieben Punkte gewählt, dazu als
  eigene Anforderung eine Mitgliederspalte rechts, sortiert nach Rollen.
  Nicht gewählt wurde unter anderem ein „⋯“-Knopf an jedem Mitglied:
  „Rechtsklick Kontextmenü ist da vollkommen ausreichend!“ (`b73aca0`).
- **Zugang sichtbar:** Wer einen eingeschränkten Kanal sieht, sieht auch,
  wer sonst Zugang hat („ja selbstverständlich“) (`39d1fc6`). Das braucht
  einen eigenen Protokollschritt und ist nicht gebaut.
- Der Besitzer wollte die offenen Fragen als anklickbare Dialoge gestellt
  bekommen statt als Textliste; so wurden an diesem Tag etwa vierzig
  Entscheidungen getroffen (Arbeitsnotiz).

### Rollouts auf den Testserver

| Zeit (UTC) | Image | Protokoll / Schema | Sicherung davor | Geprüft | Nicht geprüft |
| --- | --- | --- | --- | --- | --- |
| 24.12., 23:11 | `pw-d4ac8b5` | 10 / 9 | `singularity-data-20261224-231148.tgz`; `before-pw-20261224-231148` | gleiche Server-ID, `healthz` 200; Anmeldung mit Protokoll 10 | ein Passwort dort setzen |
| 24.12., 23:33 | `mod2-d1c30a0` | 11 / 10 | `singularity-data-20261224-233328.tgz`; `before-mod2-20261224-233328` | gleiche Server-ID, `healthz` 200; Anmeldung mit Protokoll 11 | Stummschalten, Bann mit Adresse, Besitzübertragung dort |

Beide liegen nach Ortszeit am 25.12. (00:11 und 00:33 Uhr; `7836471`,
`32e795b`). Passender App-Build: `test-build/0.5.0-mod2-d1c30a0`. Die
Sichtbarkeit (Protokoll 12, Schema 11) ist bis `389c59c` **nicht**
ausgerollt.

### Probleme und ihre Lösung

- **Langsame Leitung:** Beim Hochladen des Quellstands auf die Baumaschine
  brach ein einzelner Datenstrom ab. Der Stand ging danach in geprüften
  Teilstücken hinüber (Rollout-Notiz zu Protokoll 10).
- **Notebook im Ruhezustand:** Hintergrund-Agenten brechen ab, wenn das
  Notebook schläft; auf Akku schläft es nach einer Minute, und bei
  geschlossenem Deckel hilft auch `caffeinate` nicht (Arbeitsnotiz; wie oft
  das vorkam und was dabei verloren ging, ist nicht festgehalten).
- **Arbeitskopien der Agenten** beginnen bei `origin/main` statt am Kopf des
  Branches; Agenten müssen zuerst auf den richtigen Commit zurücksetzen.
  `src-tauri` braucht in einer Arbeitskopie vorübergehend eine leere
  `[workspace]`-Tabelle (Arbeitsnotiz).
- **Ungeplant begonnen:** Erwähnungen und Kanalsymbole wurden direkt nach
  ihrer Nennung angefangen, während zwei Agenten liefen und eine weitere
  Anforderung wartete. Das wurde gestoppt; der angefangene, ungeprüfte
  Stand liegt im Git-Stash „unplanned: mentions“. Daraus entstand die Regel
  oben.
- **Beim Bau der Sichtbarkeit:** Der Plan sah vor, jede Rundsendung über
  einen Kanal durch eine Sendung an die Sehenden zu ersetzen. Der Agent
  hielt das für nicht sicher genug und baute es anders: Kein Befehl schickt
  mehr selbst einen Kanal; nach jeder Änderung bekommt jedes verbundene
  Mitglied die Differenz seiner eigenen Sicht. Dabei gefunden und behoben:
  `VoiceMove` verriet vorher jedem Mitglied, wer im Funk ist, bevor ein
  Recht geprüft wurde (Done-Notiz zu Aufgabe 3).
- Eine Clippy-Warnung nach dem Zusammenführen von Moderation 2 (`de4e640`).

### Parallele Agenten

- **Zwei Agenten in eigenen Arbeitskopien:** Moderation 2 sowie die
  Oberfläche für abgelegte und eingefügte Dateien und den Chat-Knopf.
  Geprüft vor der Übernahme durch Lesen ihrer Diffs (Speicher, Verteilung
  der Sprache, Adressprüfungen, Befehle der Hülle) und durch erneutes
  Ausführen aller Prüfungen auf dem zusammengeführten Stand: Protokoll-Crate
  62, Server 343 + 4, Client 282 + 30, `src-tauri` 129, vitest 345, Clippy
  sauber. Die e2e-Skripte liefen dabei nicht.
- **Agenten für Entwürfe:** Der Bot-Entwurf und die Prüfung der
  Bedienbarkeit stammen von Agenten; die Anforderungsliste nennt als Befund
  der Entwurfs-Agenten außerdem veraltete Stellen in `CLAUDE.md` und
  `deploy/singularity/README.md` (B10).
- **Ein Agent für die Sichtbarkeit**, in eigener Arbeitskopie, nach dem
  Plan. Seine sechs Commits liegen auf dem Branch. Die Anforderungsliste
  sagt „gebaut … von einem Agenten; Stand von Prüfung und Rollout steht im
  Plan“; der Plan nennt die Prüfungen, die der Agent selbst ausgeführt hat,
  und sieht den Rollout „nach Review“ vor. Ob und wie die Arbeit vor der
  Übernahme von jemand anderem geprüft wurde: nicht festgehalten.

---

## Übersicht: Was der Testserver am Ende jedes Tages ausführte

Tage nach Ortszeit. „Branch“ ist der Kopf des Branches am Ende des Tages.

| Datum | Protokoll Testserver | Schema Testserver | Image auf LXC 115 | Branch (Protokoll / Schema) |
| --- | --- | --- | --- | --- |
| 2026-12-22 | 2 (laut `CLAUDE.md` der Stand von `main`) | nicht festgehalten | `main-6a2afb9` (Teil 2) | 3 / 3 |
| 2026-12-23 | 5 | 5 | `text-ad7b1c7` | 5 / 5 |
| 2026-12-24 | 9 | 9 | `mod-ebf1cc9` | 10 / 9 |
| 2026-12-25 (bis `389c59c`) | 11 | 10 | `mod2-d1c30a0` | 12 / 11 |

Rechnet man nach den UTC-Daten der Rollout-Notizen, endet der 24.12. auf dem
Testserver mit Protokoll 11 und Schema 10, und am 25.12. gab es bis zu diesem
Stand keinen Rollout.
