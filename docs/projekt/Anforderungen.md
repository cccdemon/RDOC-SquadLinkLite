# subraum Server-Modus (Singularity): Anforderungen

Stand: 2026-12-25 · Branch `feat/singularity-fluestern` (Protokoll 12, Schema 11) · Testserver LXC 115: Protokoll 11, Schema 10

## 1. Zweck und Lesehilfe

Dieses Dokument sammelt an einer Stelle, was der Server-Modus von subraum leisten muss. Jede Anforderung nennt, woher sie kommt und wie weit sie ist. Es ersetzt keinen Entwurf: Die Einzelheiten (Drahtformat, Grenzwerte, Begründungen) stehen in den Entwürfen unter `docs/superpowers/specs/`, der Baufortschritt in den Plänen unter `docs/superpowers/plans/`.

**Neue Anforderungen entstehen nicht hier.** Es gilt die Regel aus der Anforderungsliste (Torsten, 2026-12-25): „Alle neuen Anforderungen werden erst geplant und in den Prozess mit aufgenommen. Wir dürfen hier nix durcheinanderwerfen.“ Eine neue Anforderung wird zuerst in `docs/superpowers/plans/2026-12-25-anforderungen.md` eingetragen, bekommt dann Entwurf und Plan, und erst dann wird gebaut. Dieses Dokument wird danach nachgezogen.

**Begriffe**

- **Server-Modus / Singularity:** der dauerhafte, selbst gehostete Community-Server (`subraum-singularity`) und die Reiter dafür in der App. Das Gegenstück ist das **Mesh**: die spontane Sitzung ohne Server, die unverändert bleibt.
- **Funk:** die Sprachkanäle des Server-Modus.
- **Betreiber:** wer den Server hostet. **Besitzer:** die Rolle mit allen Rechten auf einem Server.
- **Fingerabdruck:** Kurzform der öffentlichen Schlüssel eines Mitglieds, zum Vergleichen außerhalb der App.
- **Testserver:** LXC 115, der einzige Ort, an dem der Server-Modus ausgerollt läuft.

**Zustände** (genau einer je Anforderung)

| Zustand | Bedeutung |
| --- | --- |
| `gebaut und auf dem Testserver` | im Branch und auf LXC 115 ausgerollt (bis Protokoll 11) |
| `gebaut, nicht ausgerollt` | im Branch, der Testserver hat es noch nicht |
| `im Bau` | wird gerade gebaut |
| `geplant (Entwurf und Plan liegen vor)` | beides vorhanden, Bau nicht begonnen |
| `entschieden, Entwurf ist umzuarbeiten` | Torsten hat entschieden, der Entwurf beschreibt noch etwas anderes |
| `entschieden, Plan fehlt` | Entwurf und Entscheidungen stehen, es gibt keinen Plan |
| `Entwurf offen` | aufgenommen oder vorgesehen, Entwurf fehlt oder wartet |

Den Zustand `im Bau` und den Zustand `geplant (Entwurf und Plan liegen vor)` trägt heute keine Anforderung: Die Sichtbarkeit (B1) war bis heute im Bau und ist inzwischen im Branch.

**Wie geprüft, in der letzten Spalte**

- **Tests:** automatische Tests im Code (Rust-Tests in den Modulen, vitest für die reine Logik der Oberfläche).
- **`e2e/…`:** das genannte Skript, das Server und kopflose Mitglieder in Containern gegeneinander fährt.
- **Messung:** Lastlauf mit `sg-load`, Zahlen in `deploy/singularity/README.md`.
- **Oberfläche ungesehen:** steht für „nur im Code geprüft, von niemandem am Bildschirm gesehen“. Das gilt nach den Plänen für fast die ganze Oberfläche ab Teil 4. Ausnahme: Kanalfunk, beide Flüsterarten und den Führungskreis ist Torsten am 2026-12-23 in der Mac-App gegen kopflose Echo-Mitglieder durchgegangen.

Zwei Einschränkungen gelten für alles, was als `gebaut und auf dem Testserver` geführt ist:

1. Nach jedem Rollout ab Teil 4 wurde auf dem Testserver nur geprüft, dass sich ein kopfloses Mitglied anmelden kann (einmal zusätzlich eine Suche). Schreiben, Dateien, Vorschau, GIF-Schlüssel, jede Moderationsaktion und Funk nach dem Wechsel wurden dort nicht ausprobiert.
2. `e2e/test-all.sh`, `e2e/singularity.sh` und `e2e/whisper.sh` sind seit Teil 4a nicht mehr gelaufen; die Unit-Tests aller Crates und `e2e/text.sh` schon.

**Kürzel der Quellen**

| Kürzel | Datei |
| --- | --- |
| REG | `docs/superpowers/plans/2026-12-25-anforderungen.md` (Anforderungsliste, Einträge A1, A2, B1 bis B11) |
| DACH | `specs/2026-12-21-singularity-overview-design.md` |
| E1, E2, E3, E4 | `specs/…-singularity-1-fundament-design.md`, `…-2-funk-design.md`, `…-3-fluestern-design.md`, `…-4-text-design.md` |
| E-SICHT | `specs/2026-12-25-singularity-sichtbarkeit-design.md` |
| E-SYM | `specs/2026-12-25-singularity-symbole-erwaehnungen-design.md` |
| E-FORUM | `specs/2026-12-25-singularity-5-forum-design.md` |
| E-BILD | `specs/2026-12-25-singularity-8-bildschirm-design.md` |
| E-BOTS | `specs/2026-12-25-singularity-bots-design.md` |
| E-EINSTIEG | `specs/2026-12-25-singularity-onboarding-design.md` |
| REVIEW | `specs/2026-12-25-bedienbarkeit-review.md` |
| P1, P2, P3 | `plans/2026-12-21-singularity-1-fundament.md`, `…-2-funk.md`, `plans/2026-12-22-singularity-3-fluestern.md` |
| P4 | `plans/2026-12-23-singularity-4a-text.md` mit seinen Nachträgen (Antworten, 4b, 4c, Moderation, Serverpasswort, Moderation 2) und Rollout-Notizen |
| P-SICHT | `plans/2026-12-25-singularity-sichtbarkeit.md` |
| P-SEC | `plans/2026-12-22-security-review.md` |
| CLAUDE | `CLAUDE.md`, Regelabsätze |
| CHANGELOG | `CHANGELOG.md`, Abschnitt „Unveröffentlicht“ |
| BETR | `deploy/singularity/README.md` (Betreiber-Doku) |

In den Entwürfen vom 2026-12-25 geht der Abschnitt „Entschieden“ dem Rest des Entwurfs vor. Dieses Dokument nennt die Anforderung so, wie sie entschieden ist; wo der Entwurf darunter noch etwas anderes sagt, steht das in Abschnitt 7.

## 2. Das Produkt auf einer Seite

**Was es ist.** subraum ist bisher ein Mesh ohne Server: bis 16 Leute, nichts bleibt bestehen, keine Identität. Der Server-Modus ist der dauerhafte Gegenentwurf daneben: „ein selbst gehosteter Community-Server, aufgebaut wie Discord, betrieben wie TeamSpeak/Mumble“ (DACH). Der Server lebt weiter, wenn alle offline sind; Kanäle, Verlauf, Rollen und Identitäten bleiben. subraum bleibt die eine App dafür und bekommt eine Serverliste.

**Für wen.** Gaming-Communities, die sich selbst hosten wollen. Die Beispiele der Quellen: ein WoW-Raid mit 40 Leuten in mehreren Kanälen; Star Citizen mit Staffeln, Kampfschiffen und Bodentruppen; ein Server, auf dem die Rolle „Warcrafter“ die Star-Citizen-Kanäle nicht zu sehen braucht und umgekehrt. Zielgröße: bis 100 Leute je Funkkanal, alle dürfen sprechen. Jeder kann einen eigenen Server hosten, eine App kann in mehreren Servern sein.

**Der Stand in einem Satz.** Experimentell, in der App hinter dem Schalter „Server-Modus (experimentell)“, ab Werk aus; nur auf dem Desktop; nicht veröffentlicht (App-Version 0.5.0 nur als Testbuild).

**Feste Zusagen: wer was lesen und hören kann**

| Was | Wer kann es lesen oder hören | Fester Wortlaut |
| --- | --- | --- |
| Text, Dateien, Forum | die Mitglieder, die den Kanal sehen, **und der Betreiber**. Schutz nur gegen Dritte: TLS unterwegs, verschlüsselt auf der Platte | „Text und Dateien kann der Betreiber dieses Servers lesen.“ (über jedem Verlauf) |
| Chat an einem E2E-Funkkanal | wie Text | „Der Funk in diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.“ |
| Funk im **Standard**-Modus | die Leute im Kanal; der Betreiber könnte mithören, wie bei TeamSpeak und Mumble | Funk „kann pro Kanal Ende-zu-Ende geschaltet werden“, nie pauschal „Ende-zu-Ende verschlüsselt“ |
| Funk im **verschlüsselten Modus** (E2E, je Kanal schaltbar) | nur die Leute im Kanal; der Server reicht versiegelte Pakete durch | „E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten.“ |
| Flüstern und Führungskreis | nur die Empfänger, immer Ende-zu-Ende, gleich in welchem Modus die Kanäle sind | „Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert.“ |
| Private Kanäle (Sichtbarkeit) | die freigegebenen Rollen und Mitglieder, dazu jeder, der Kanäle verwalten darf, und der Betreiber | „Wer Kanäle verwalten darf, sieht jeden Kanal.“ |

**Was der Server immer sieht:** wer wann in welchem Kanal ist, wer wann wie viel sendet, wer wem flüstert, wer welche Flüsterlisten hat, wer Commander ist, wer wen blockiert.

**Bekannte Grenzen, die zur Zusage gehören** (E2, E3, BETR): Ein böswilliger Betreiber kann den verschlüsselten Modus ausschalten (sichtbar, nicht verhinderbar), ein Geistmitglied in einen Kanal setzen (es steht sichtbar in der Liste, Fingerabdrücke sind prüfbar) und Schlüsselnachrichten zurückhalten (macht stumm, öffnet nichts). Jeder Hörer kennt den Sende-Schlüssel jedes Sprechers; ein Mitglied kann deshalb zusammen mit dem Server Frames im Namen eines anderen erzeugen.

**Feste Grenzen des Produkts:** Der Mesh-Modus wird nicht ersetzt und nicht verändert. Funk gibt es immer nur auf einem Server und nie neben einem Mesh-Raum. Im Server-Funk wird nur mit Sprechtaste gesendet. Es gibt keinen Sprecher-Deckel. Server und App müssen dieselbe Protokollnummer haben; ältere Stände werden abgewiesen.

## 3. Anforderungen nach Bereich

### 3.1 Identität und Beitritt (ANF-ID)

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-ID-01 | Eine Identität ist ein Schlüsselpaar, das die App je Server erzeugt. Der Server vergibt eine Kennung (UUID) und speichert nur öffentliche Schlüssel. Anmelden heißt: Besitz des privaten Schlüssels beweisen; die Kennung allein ist kein Ausweis. | DACH „Identität“ (Torsten, auf Vorschlag); E1 Ziel 2 | `gebaut und auf dem Testserver` | Tests (Registrierung, Anmeldung, falsche Signatur); `e2e/singularity.sh` |
| ANF-ID-02 | Beitreten geht nur mit einer Einladung. Einladungen liegen auf dem Server nur als Hash, mit optionalem Ablauf und optionaler Höchstzahl; wer das Recht „Einladungen verwalten“ hat, legt sie in der App an, listet und widerruft sie. Die allererste erzeugt der Betreiber mit `subraum-singularity invite`. | DACH „Rechte“ (Beitritt: Einladungslink); E1 Ziel 4 | `gebaut und auf dem Testserver` | Tests (abgelaufen, verbraucht, widerrufen); `e2e/singularity.sh` |
| ANF-ID-03 | Ein Server kann zusätzlich zur Einladung ein Serverpasswort verlangen. | DACH „Rechte“ („optional Server-Passwort“); E1 Ziel 4 | `gebaut und auf dem Testserver` | Tests |
| ANF-ID-04 | Einladungslink `subraum://s/<host[:port]>/<einladung>[?fp=<sha256>]`; nur das Schema `subraum://`. | E1 „Tauri-Shell“ | `gebaut und auf dem Testserver` | Tests (Link-Parser); Oberfläche ungesehen |
| ANF-ID-05 | Ein selbstsigniertes Zertifikat ohne Fingerabdruck im Link wird nie still akzeptiert: Die App zeigt den Fingerabdruck und verlangt Bestätigung. Ändert sich ein gemerktes Zertifikat, ist das ein harter Fehler bis zur erneuten Bestätigung. Die App prüft Fingerabdruck **und** Handshake-Signatur. | E1 „Oberfläche“, „Festlegungen“; CLAUDE „Pinned TLS“ | `gebaut und auf dem Testserver` | Tests (Client-Kern gegen Testserver im Prozess); `e2e/singularity.sh` (gepinntes Zertifikat) |
| ANF-ID-06 | Private Schlüssel liegen in einem Schlüsselbund (Tresor) auf der Rust-Seite, mit Passphrase geschützt. Schlüssel und Passphrase gelangen nie in die Oberfläche. „Passphrase merken“ nutzt den Tresor des Betriebssystems, wo es einen gibt. | E1 Ziel 7, Anti-Ziel, „Client-Crate“ | `gebaut und auf dem Testserver` | Tests (Rundlauf, falsche Passphrase, beschädigte Datei, atomares Schreiben) |
| ANF-ID-07 | Identitäten lassen sich exportieren und importieren (eine Datei unter eigener Passphrase). Dateidialoge öffnet Rust; kein Befehl nimmt einen Pfad aus der Oberfläche an. | DACH „Identität“; E1 „Festlegungen“ | `gebaut und auf dem Testserver` | Tests; Oberfläche ungesehen |
| ANF-ID-08 | Den Fingerabdruck eines Mitglieds rechnet die App selbst aus dessen Schlüsseln; er kommt nie fertig vom Server. Anzeigenamen sind nicht eindeutig, deshalb steht der Fingerabdruck in der Mitgliederliste neben dem Namen. | E1 „Festlegungen“ („so mit Torsten besprochen“) | `gebaut und auf dem Testserver` | Tests |
| ANF-ID-09 | „Fingerabdruck bestätigen“ merkt sich je Server und Mitglied den verglichenen Fingerabdruck auf dem Gerät. Zeigt der Server später andere Schlüssel, steht dort „GEÄNDERT“, und das Mitglied bekommt keine Flüster-Schlüssel, bis neu bestätigt ist. | P-SEC R8 (Befund SG-04); CHANGELOG | `gebaut und auf dem Testserver` | Tests (Client-Kern, vitest); Oberfläche ungesehen |
| ANF-ID-10 | Besitzer wird, wer den Einmal-Code eingibt. Der Code steht nie im Log; der Betreiber holt ihn mit `subraum-singularity owner-code`. Jeder Aufruf macht den vorigen Code ungültig. | DACH „Rechte“; P-SEC R1 (Befund SG-02) | `gebaut und auf dem Testserver` | Tests (einmalig, falsch, begrenzt; kein Code in den Startzeilen); `e2e/singularity.sh` |
| ANF-ID-11 | Eine Identität, eine Verbindung: Meldet sich dieselbe Kennung erneut an, ersetzt die neue Verbindung die alte; die alte bekommt einen endgültigen Fehler und verbindet nicht neu. | E1 „Server“, „Festlegungen“ | `gebaut und auf dem Testserver` | Tests |
| ANF-ID-12 | „Server verlassen“ ist endgültig: Der Server weist jede spätere Anmeldung dieser Identität ab. Der einzige Besitzer kann nicht verlassen. Ist der Server unerreichbar, wird nichts gelöscht; „Nur lokal entfernen“ ist eine eigene, benannte Aktion. | E1 „Festlegungen“ | `gebaut und auf dem Testserver` | Tests; Oberfläche ungesehen |
| ANF-ID-13 | Fehlversuche bei Einladung, Serverpasswort und Besitzer-Code sind je Verbindung (drei, dann Trennung) und je Adresse begrenzt. Die Sperre trifft nie die Anmeldung bestehender Mitglieder. | E1 „Server“, „Festlegungen“; BETR | `gebaut und auf dem Testserver` | Tests |
| ANF-ID-14 | Die App hält alle Server ihrer Liste gleichzeitig verbunden und zeigt je Server einen Reiter, daneben „Mesh“. Der Schalter „Server-Modus (experimentell)“ ist ab Werk aus; aus heißt: die App verhält sich exakt wie ohne Server-Modus, der Tresor ist gesperrt, alle Server sind getrennt. | DACH „Aussehen“ (Torsten, 2026-12-21); E1 „Oberfläche“, „Festlegungen“; CLAUDE | `gebaut und auf dem Testserver` | Tests (Reducer); Oberfläche ungesehen (Reiter und Funk von Torsten benutzt) |
| ANF-ID-15 | Den Server-Modus gibt es nur auf dem Desktop; auf Android existiert der Schalter nicht. | E1 „Festlegungen“ | `gebaut und auf dem Testserver` | nur im Code geprüft |

### 3.2 Struktur (ANF-STR)

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-STR-01 | Ein Server hat Kategorien und darin Kanäle der drei Arten Funk, Text und Forum. Wer „Kanäle verwalten“ darf, legt sie an, benennt sie um, sortiert und löscht sie. Grenzen: 64 Kategorien, 500 Kanäle, Namen 1 bis 64 Zeichen ohne Steuerzeichen. | DACH Ziel 1; E1 Ziel 5, „Server“ | `gebaut und auf dem Testserver` | Tests; `e2e/singularity.sh` |
| ANF-STR-02 | Struktur, Mitglieder und Rollen überleben einen Neustart des Servers. | DACH Ziel 2; E1 Ziel 1 | `gebaut und auf dem Testserver` | Tests (Neustart mit gleichem Datenordner); `e2e/singularity.sh` |
| ANF-STR-03 | Kategorien und Kanäle lassen sich mit der Maus ziehen, um sie zu sortieren. | E1 „Oberfläche“; P4 Nachtrag Moderation (Torsten: „Verschieben der Kanäle via Drag and Drop“) | `gebaut und auf dem Testserver` | Tests (`dropTarget`); Oberfläche ungesehen. P4: „whether drag and drop now works in the app window“ hat niemand gesehen |
| ANF-STR-04 | Die Oberfläche benutzt subraums eigene Formsprache: umrandete Zeilen, Mono für Technisches, Schilder `FUNK`/`TEXT`/`FORUM`; keine Server-Blasen, keine Avatare, keine Sprechblasen. (Zum `#` siehe ANF-SYM-01 und Abschnitt 7.) | DACH „Aussehen“ (Torsten, 2026-12-21: „Darf nicht wie Discord aussehen“); E1 Anti-Ziel | `gebaut und auf dem Testserver` | Oberfläche ungesehen |
| ANF-STR-05 | Jedes Mitglied sieht die Mitgliederliste mit Online-Status, Rolle und Fingerabdruck. | E1 „Oberfläche“; P4 Nachtrag Moderation | `gebaut und auf dem Testserver` | Tests (Reducer); Oberfläche ungesehen |
| ANF-STR-06 | Wer „Server verwalten“ darf, ändert den Servernamen; jedes Mitglied seinen Anzeigenamen. | E1 „Protokoll“, „Festlegungen“ | `gebaut und auf dem Testserver` | Tests |

### 3.3 Funk (ANF-FUNK)

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-FUNK-01 | Ein Klick auf einen Funkkanal betritt ihn; man hört und spricht mit allen darin. Ein Kanal je Server und Mitglied; ein Klick auf einen anderen wechselt. | E2 Ziel 1 | `gebaut und auf dem Testserver` | Tests (echte Sockets); `e2e/singularity.sh`; von Torsten in der Mac-App benutzt |
| ANF-FUNK-02 | Funk gibt es nur auf einem Server zur Zeit und nie neben einem Mesh-Raum. Wer vom einen ins andere will, wird gefragt. Mikrofon und Lautsprecher gehören immer genau einer Strecke. | DACH „Aussehen“; E2 Anti-Ziel; CLAUDE (`audio_owner`) | `gebaut und auf dem Testserver` | Tests (src-tauri); Oberfläche ungesehen |
| ANF-FUNK-03 | Es gibt kein Sprecher-Limit: Jeder Hörer bekommt jede Stimme, auch wenn alle gleichzeitig reden. | DACH „Last und Schutz“ (Torsten, 2026-12-21: „Kein Sprecher-Deckel“, „Nicht wieder aufmachen“); E2 Ziel 2 | `gebaut und auf dem Testserver` | Messung (100 von 100 senden) |
| ANF-FUNK-04 | Im Server-Funk wird nur gesendet, solange die Sprechtaste gehalten oder eingerastet ist. Kein offenes Mikro, keine Sprachaktivierung; steht die App auf offenem Mikro, sendet sie im Funk trotzdem nur bei Taste. | E2 Ziel 6 (Torsten, 2026-12-21: „PTT aktivieren, kann die App auch schon“); CLAUDE | `gebaut und auf dem Testserver` | Tests (`lib/transmit.ts`, src-tauri) |
| ANF-FUNK-05 | Jeder Funkkanal ist in einem von zwei Modi. **Standard:** Der Server gibt den Schlüssel aus und könnte mithören; Betreten geht sofort. **Verschlüsselt (E2E):** Jeder Sender erzeugt seinen Schlüssel selbst, der Server kann nicht mithören; es gibt keinen „Chef“. | DACH Ziel 4 (Torsten, 2026-12-21); E2 Ziel 3 (Torsten: „PERFEKT“) | `gebaut und auf dem Testserver` | Tests (Pflichtfälle: Server kann einen mitgeschnittenen Frame nicht öffnen; gefälschte Schlüsselnachricht abgelehnt); `e2e/singularity.sh` (beide Modi) |
| ANF-FUNK-06 | Den Modus schaltet, wer das Recht „Verschlüsselten Modus schalten“ hat. Ausschalten fragt vorher nach. | E2 „Rechte“; CHANGELOG | `gebaut und auf dem Testserver` | Tests; Oberfläche ungesehen |
| ANF-FUNK-07 | Die App zeigt den Modus immer an (Schild `E2E`) und verschweigt keinen Wechsel: Jeder Wechsel erscheint für alle im Kanal als Zeile mit dem Namen dessen, der umgeschaltet hat. | E2 Anti-Ziel, „Was der Nutzer sieht“; P-SEC R8 (Wortlaut) | `gebaut und auf dem Testserver` | Tests (Texte in `singularity.test.ts`) |
| ANF-FUNK-08 | Im verschlüsselten Modus nimmt die App nie ein Geheimnis des Servers an. Ein Sende-Schlüssel wird nie zweimal mit demselben Zähler benutzt: Jedes Betreten ist eine neue Funk-Sitzung mit neuen Schlüsseln. | E2 „Schlüssel“; CLAUDE „do not relax“ | `gebaut und auf dem Testserver` | Tests (Client lehnt Server-Geheimnis ab; Wiederbetreten ergibt anderen Schlüssel; wiederholter Frame verworfen) |
| ANF-FUNK-09 | Wer neu in einen E2E-Kanal kommt, kann nichts von vorher öffnen; wer geht, kann nach dem Schlüsselwechsel (wenige Sekunden) nichts Späteres öffnen. Im Standard-Modus erneuert der Server das Geheimnis, wenn jemand geht. | E2 „Schlüssel“ | `gebaut und auf dem Testserver` | Tests (Pflichtfälle) |
| ANF-FUNK-10 | Ton läuft über ein eigenes UDP-Protokoll. Kommt binnen 2 Sekunden keine Antwort, läuft er über die bestehende WebSocket-Verbindung; die App probiert UDP weiter und wechselt zurück. Die Funk-Leiste zeigt den Weg (`UDP` oder `Rückfall`). | DACH „Voice-Transport“ (Torsten, Weg B); E2 Ziel 4, „Transport“ | `gebaut und auf dem Testserver` | Tests; `e2e/singularity.sh` (UDP und Rückfall); Messung. Auf dem Testserver selbst hat laut P3 noch niemand UDP gesehen (siehe Abschnitt 9) |
| ANF-FUNK-11 | Der Server schickt Ton nie an eine UDP-Adresse, die ihren Prüfwert nicht zurückgeschickt hat. Die Antwort an eine neue Adresse ist nie größer als die Probe. Das gilt bei jedem Adresswechsel. | E2 Anti-Ziel, „Transport“; CLAUDE „do not relax“ | `gebaut und auf dem Testserver` | Tests („an eine unbestätigte Adresse geht kein Ton“, Adresswechsel) |
| ANF-FUNK-12 | Ein Funkkanal fasst `VOICE_CHANNEL_MAX` Personen (Vorgabe 100, erlaubt 2 bis 1000); ein voller Kanal lehnt das Betreten ab. | DACH Ziel 7; E2 „Rechte“; BETR | `gebaut und auf dem Testserver` | Tests (voller Kanal; Startfehler bei ungültigem Wert) |
| ANF-FUNK-13 | Messlatte: 100 simulierte Teilnehmer in einem Kanal senden gleichzeitig über 5 Minuten; jeder Hörer bekommt mindestens 99,5 % der Frames, die vom Server hinzugefügte Verzögerung liegt im 99. Perzentil unter 40 ms. In beiden Modi. | DACH „Last und Schutz“ (Torsten bestätigt); E2 Ziel 7, „Messung“ | `gebaut und auf dem Testserver` | Messung 2026-12-22 und 2026-12-23: 100 % Zustellung, p99 rund 21 ms, etwa ein halber Kern; im internen Netz, nicht über das Internet |
| ANF-FUNK-14 | Der Server schützt sich: je Sender höchstens 60 Frames pro Sekunde und eine Höchstlänge je Frame; Ausgangspuffer je Hörer sind begrenzt; je Verbindung 20 Befehle pro Sekunde mit Spitze `max(100, 2 × VOICE_CHANNEL_MAX + 50)`. Die Befehlsgrenze darf nicht verkleinert werden. | E2 „Schutz des Servers“; CLAUDE „do not relax“ | `gebaut und auf dem Testserver` | Tests |
| ANF-FUNK-15 | Die App zeigt unter dem eigenen Kanal jeden, den ihr Funk-Kern im Kanal führt (im E2E-Modus: jeden, der Schlüssel bekommt). Wen die Kanalliste des Servers nicht nennt, trägt „nicht in der Kanalliste“, und die Leiste warnt dauerhaft. Kann die App eine Stimme nicht öffnen, steht „Schlüssel fehlt“ an der Person. | E2 „Was der Nutzer sieht“; CLAUDE „do not relax“ | `gebaut und auf dem Testserver` | Tests (Client-Kern, vitest); Oberfläche ungesehen |
| ANF-FUNK-16 | „Nur E2E senden“ (Schalter je Server): In einen Standard-Kanal sendet die App erst nach ausdrücklicher Bestätigung. Die Sperre sitzt im Funk-Kern, nicht in der Oberfläche; die Bestätigung gilt für eine Sitzung und einen Modus. | P-SEC R9 und Nachprüfung 2026-12-23 (Befund SG-05); CLAUDE | `gebaut und auf dem Testserver` | Tests (Kern und Manager gegen echten Server). Torstens Prüfung nach echter Unterbrechung steht aus (P-SEC) |
| ANF-FUNK-17 | Mikro-Einstellungen, Stummschalten, Funkeffekt, Lautstärke je Person, Overlay und die Steuer-Schnittstelle (Stream Deck) gelten im Funk wie im Mesh. | E2 Ziel 5 | `gebaut und auf dem Testserver` | Tests; `e2e/run.sh` und `e2e/desktop.sh` für das unveränderte Mesh (zuletzt mit Teil 3 gelaufen) |
| ANF-FUNK-18 | Nach einem Verbindungsabbruch betritt die App denselben Kanal wieder; nach einem App-Neustart nicht. Hat sich der Modus inzwischen geändert, zeigt sie das an. | E2 „Was der Nutzer sieht“ | `gebaut und auf dem Testserver` | Tests (Client-Kern) |
| ANF-FUNK-19 | Wer in welchem Funkkanal steht, sehen alle Mitglieder, die den Kanal sehen. Wer gerade spricht, erkennt nur, wer im selben Kanal steht. | E2 „Was der Nutzer sieht“; E-SICHT (Tabelle) | `gebaut, nicht ausgerollt` | Tests. Ohne den Zusatz „die den Kanal sehen“ ist es auf dem Testserver |
| ANF-FUNK-20 | Die App senkt die Bitrate, wenn viele gleichzeitig senden (bis 4 Sprecher 32, bis 16 dann 24, darüber 16 kbit/s), und zeigt „Leitung reicht nicht, Stimmen setzen aus“, wenn Frames merklich fehlen. | E2 „Last senken“, „Empfang im Client“ | `gebaut und auf dem Testserver` | Tests |
| ANF-FUNK-21 | Globale Tasten (auch bei Spiel im Vordergrund) gibt es nur unter Windows. Überall leisten Knöpfe in der App dasselbe; unter macOS und Linux wirken belegte Tasten, solange das subraum-Fenster vorn ist. | E3 „Rahmenbedingungen“; CLAUDE „Conventions“; CHANGELOG | `gebaut und auf dem Testserver` | Tests (`key_edge`); Oberfläche ungesehen |

### 3.4 Flüstern und Führungskreis (ANF-FLU)

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-FLU-01 | Ein Mitglied legt bis zu 8 benannte Flüsterlisten je Server an, jede mit eigener Taste und eigenem Halte-Knopf. Solange gehalten wird, hören genau die Empfänger der Liste, **nicht** der eigene Kanal. Es gilt ein Ziel zur Zeit; bei mehreren gehaltenen Tasten die zuletzt gedrückte. | E3 Ziel 1 (Torsten), „Verhalten“ | `gebaut und auf dem Testserver` | Tests; `e2e/whisper.sh`, `e2e/singularity.sh`; von Torsten in der Mac-App benutzt |
| ANF-FLU-02 | Eine Liste ist entweder eine Gruppenliste (Personen) oder eine Raumliste (Kanäle), nie beides. | CLAUDE (Nutzerregel 2026-12-23); CHANGELOG „Flüsterlisten haben einen Modus“ | `gebaut und auf dem Testserver` | Tests (vitest); Oberfläche ungesehen |
| ANF-FLU-03 | Ein Anzeigename bestimmt nie, wer angeflüstert wird. Eine Liste speichert Kennungen und heftet den Fingerabdruck jeder Person fest; zeigt die Person später einen anderen, bekommt sie keinen Flüster-Schlüssel, bis sie neu ausgewählt ist. | CLAUDE (Nutzerregel, 2026-12-23: „A display name never identifies a whisper target“) | `gebaut und auf dem Testserver` | Tests (Kern: geänderte Identität wird zurückgehalten) |
| ANF-FLU-04 | Geflüstertes ist immer Ende-zu-Ende verschlüsselt, unabhängig vom Modus der beteiligten Kanäle. Die App nimmt für Flüstern nie ein Server-Geheimnis an und verwirft jeden Flüster-Frame, der nicht als Ende-zu-Ende markiert ist. | E3 Ziel 4 (Torsten, Weg 1), Anti-Ziel | `gebaut und auf dem Testserver` | Tests (Pflichtfälle: Server kann Flüster-Frame nicht öffnen, auch zwischen Standard-Kanälen); `e2e/whisper.sh` |
| ANF-FLU-05 | Wer angeflüstert wird, hört es zusätzlich zum eigenen Kanal und sieht, von wem und auf welchem Weg: „direkt“, „Durchsage“ oder „Führungskreis“. Niemand wird angeflüstert, ohne das zu sehen. | E3 Ziel 5, Anti-Ziel | `gebaut und auf dem Testserver` | Tests; von Torsten in der Mac-App benutzt |
| ANF-FLU-06 | Personen direkt anflüstern darf jedes Mitglied, das sprechen darf. In ganze Kanäle flüstern (Durchsage) braucht das Recht „In Kanäle flüstern“. | DACH „Rechte“; E3 Ziel 6, „Rechte“ | `gebaut und auf dem Testserver` | Tests (ohne Recht erreicht eine Liste nur Personen) |
| ANF-FLU-07 | Ein Mitglied kann das direkte Flüstern einzelner Personen blocken. Die Sperre liegt auf dem Server, und die App des Blockenden verwirft zusätzlich selbst. Sie gilt nicht für Durchsagen und den Führungskreis. | DACH „Rechte“; E3 „Blockliste“ | `gebaut und auf dem Testserver` | Tests (auch: App verwirft, wenn der Server trotzdem zustellt) |
| ANF-FLU-08 | Grenzen: je Liste höchstens 32 Kanäle und 64 Personen; höchstens 250 Empfänger je Ziel und 500 über alle Ziele eines Senders. Ein Kanal zählt ganz oder gar nicht; ein ausgelassener Kanal wird dem Sender gemeldet. Listen anmelden: achtmal am Stück, danach einmal je 5 Sekunden. | E3 „Ziele und ihre Empfänger“ (Claude) | `gebaut und auf dem Testserver` | Tests |
| ANF-FLU-09 | Die App gibt Flüster-Schlüssel nur an Empfänger, die die eigene Liste erklärt (gelistete Person; Person in einem gelisteten Kanal laut Kanalliste; Commander derselben Kategorie). Alle anderen stehen als „nicht freigegeben“ da und hören nichts. | P-SEC R7 (Befund SG-03); CHANGELOG | `gebaut und auf dem Testserver` | Tests (untergeschobener Empfänger bekommt keinen Schlüssel) |
| ANF-FLU-10 | Listen und erwartete Fingerabdrücke gehen in einem Schritt mit Revisionsnummer an den Funk-Kern; der prüft sie selbst gegen die Mitgliederliste, auch nach jedem Wiederverbinden. Solange nichts Gültiges übergeben ist, gibt er keinen Flüster-Schlüssel heraus. Das gilt auch für kopflose Werkzeuge. | P-SEC Nachprüfung (Befund SG-06); CLAUDE „do not relax“ | `gebaut und auf dem Testserver` | Tests (Kern und Manager). Eine Prüfung über Oberfläche, Shell und Kern zusammen gibt es nicht (P-SEC, offen) |
| ANF-FLU-11 | Flüsterlisten leben auf dem Gerät, je Server; der Server speichert sie nicht. Die App meldet sie beim Betreten und nach jedem Wiederverbinden neu an. | E3 „Verhalten“, Nicht-Ziel | `gebaut und auf dem Testserver` | Tests |
| ANF-FLU-12 | Flüster- und Führungskreis-Tasten sind immer Halte-Tasten. Stummschalten sperrt auch Flüstern; „Ton aus“ macht auch Geflüstertes stumm. | E3 „Verhalten“ | `gebaut und auf dem Testserver` | Tests (`lib/transmit.ts`) |
| ANF-FLU-13 | Je Funkkanal gibt es höchstens einen Commander. Alle Mitglieder, die den Kanal sehen, erkennen ihn am `◆`. Der Status ist flüchtig: Er endet mit Verlassen, Verbindungsende oder Neustart des Servers. | E3 Ziel 2 (Torsten), Anti-Ziel, „Verhalten“ | `gebaut und auf dem Testserver` | Tests (zweiter Commander wird abgelehnt; Status endet beim Verlassen) |
| ANF-FLU-14 | Commander wird man auf zwei Wegen: sich den Status im eigenen Kanal selbst nehmen (Recht „Kanal-Commander“, wenn der Platz frei ist), oder ernannt werden von jemandem mit dem Recht „Commander ernennen“, der auch umhängen und entziehen kann. Ein Ernannter darf abgeben. | E3 Ziel 3 (Torsten, Variante c), „Rechte“ | `gebaut und auf dem Testserver` | Tests; von Torsten in der Mac-App benutzt |
| ANF-FLU-15 | Die Commander der Kanäle **einer Kategorie** bilden den Führungskreis. Mit der Führungskreis-Taste spricht ein Commander nur zu den anderen Commandern. Seit der Sichtbarkeit erreichen sich zwei Commander nur, wenn jeder den Kanal des anderen sieht. | E3 Ziel 2, „Führungskreis“; P-SICHT Task 3 | `gebaut, nicht ausgerollt` | Tests. Ohne die Sichtbarkeitsbedingung ist es auf dem Testserver |
| ANF-FLU-16 | Messlatte Flüstern: 5 Kanäle mit je 50 Leuten, einer flüstert 5 Minuten an alle 249 anderen; mindestens 99,5 % Zustellung, 99. Perzentil unter 40 ms, kein Unbeteiligter bekommt einen Frame. Der volle Kanal aus ANF-FUNK-13 wird dadurch nicht teurer. | E3 „Transport und Verteilung“ | `gebaut und auf dem Testserver` | Messung 2026-12-23: 100 %, p99 11 ms, 0 Frames bei Unbeteiligten |

Offen aus Teil 3: die Prüfliste zu dritt (P3, Task 16 Schritt 4: Durchsage, direktes Flüstern, Blocken, Commander umhängen, zwei Tasten, globale Tasten unter Windows mit Spiel im Vordergrund, WLAN aus und an).

### 3.5 Text, Dateien, Suche, Vorschau, GIFs (ANF-TXT)

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-TXT-01 | In einem Textkanal kann man schreiben und den Verlauf lesen. Der Verlauf kommt in Seiten (höchstens 50 Nachrichten) und überlebt Neustarts. | E4 Ziel 1; P4 Tasks 1 bis 3 | `gebaut und auf dem Testserver` | Tests; `e2e/text.sh` (mit Neustart); Oberfläche ungesehen |
| ANF-TXT-02 | Über jedem Verlauf steht dauerhaft und nicht wegklickbar: „Text und Dateien kann der Betreiber dieses Servers lesen.“ Text wird nie „verschlüsselt“ genannt, ohne das dazuzusagen. | DACH Anti-Ziel; E4 Anti-Ziel; CLAUDE „text rules“ | `gebaut und auf dem Testserver` | Tests (Konstante); Oberfläche ungesehen |
| ANF-TXT-03 | Text ist Markdown und gilt als nicht vertrauenswürdig: Er wird aus einem eigenen Baum ohne HTML- und ohne Bild-Knoten als Elemente dargestellt, nie als HTML. | DACH „Textformat“ (Torsten, 2026-12-21: Markdown); CLAUDE | `gebaut und auf dem Testserver` | Tests (feindliche Eingaben: Tags, `javascript:`- und `data:`-Links, Auszeichnungsbomben) |
| ANF-TXT-04 | Die Oberfläche ruft nie eine Adresse ab, weil eine Nachricht sie enthält. Links öffnen sich nur auf Klick, nur mit `http` oder `https`, im Systembrowser; weicht der sichtbare Text von der Adresse ab, zeigt die App die Adresse vorher. | E4 Anti-Ziel; CLAUDE (`open_link`, `link_ok`) | `gebaut und auf dem Testserver` | Tests (`link_ok`, Markdown); Oberfläche ungesehen |
| ANF-TXT-05 | Eigene Nachrichten lassen sich bearbeiten (Marke „bearbeitet“) und löschen. Bearbeiten kann nur der Verfasser. | E4 Ziel 1, „Rechte“ | `gebaut und auf dem Testserver` | Tests; `e2e/text.sh` |
| ANF-TXT-06 | Löschen entfernt jede gespeicherte Kopie des Textes und die Dateien der Nachricht vom Server. Bearbeiten und Löschen werden als Ereignisse gespeichert, und jede Nachricht heißt `(Ursprungsserver, Kennung)`, damit die Föderation (Teil 7) den Speicher nicht umbauen muss. | DACH „Föderation“ (Vorbereitung); E4 „Nachrichten“; CLAUDE | `gebaut und auf dem Testserver` | Tests; `e2e/text.sh` (Datei nach dem Löschen weg) |
| ANF-TXT-07 | Wer das Recht „Nachrichten anderer löschen“ hat, löscht fremde Nachrichten. | E4 „Rechte“ | `gebaut und auf dem Testserver` | Tests |
| ANF-TXT-08 | Beim Löschen fremder Nachrichten gilt die Rangregel, überall (Textkanäle, Funk-Chats, Forum): nur gegen Mitglieder mit niedrigerem Rang. Heute kann ein Moderator die Nachricht eines Besitzers löschen. | REG B8 (entschieden 2026-12-25: „Rangregel gilt“); E-FORUM „Entschieden“ 4 | `entschieden, Plan fehlt` | – |
| ANF-TXT-09 | Grenzen: 4000 Zeichen je Nachricht; je Verbindung fünf Nachrichten am Stück, danach eine je Sekunde. Eine wegen Verbindungsabbruch wiederholte Nachricht wird nicht doppelt angelegt. | E4 „Nachrichten“; P4 „Fixed values“ | `gebaut und auf dem Testserver` | Tests |
| ANF-TXT-10 | Kanäle mit Ungelesenem sind im Kanalbaum markiert. Der Lesestand liegt auf dem Gerät; der Server führt keinen und zeigt kein „gelesen von“. | E4 „Nachrichten“ | `gebaut und auf dem Testserver` | Tests (vitest); Oberfläche ungesehen |
| ANF-TXT-11 | Auf eine bestimmte Nachricht kann geantwortet werden. Die Antwort steht flach im Verlauf mit einer Zitatzeile; ein Klick springt zur beantworteten Nachricht. Gespeichert wird nur der Verweis: Wird das Original bearbeitet oder gelöscht, zeigen das die Antworten. | P4 Nachtrag (Torsten, 2026-12-23: „Reply muss gehen, so dass man auf eine spezielle Nachricht antwortet (Threading).“); E4 „Antworten“ | `gebaut und auf dem Testserver` | Tests; `e2e/text.sh`; Oberfläche ungesehen |
| ANF-TXT-12 | Jeder Funkkanal hat einen eigenen, dauerhaften Textverlauf („Chat“ an der Kanalzeile und in der Funk-Leiste). Lesen und schreiben darf, wer den Kanal betreten und schreiben darf, auch ohne gerade drin zu sein. | E4 Ziel 2, Entscheidung 1 (Torsten, 2026-12-23) | `gebaut und auf dem Testserver` | Tests; Oberfläche ungesehen |
| ANF-TXT-13 | Im Chat eines E2E-Funkkanals steht zusätzlich: „Der Funk in diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.“ | E4 Anti-Ziel; P4 „Global Constraints“ | `gebaut und auf dem Testserver` | Oberfläche ungesehen |
| ANF-TXT-14 | Die Rolle „Mitglied“ darf ab Werk schreiben und Dateien anhängen. | E4 Entscheidung 2 (Vorschlag, „noch nicht ausdrücklich entschieden“) | `gebaut und auf dem Testserver` | Tests (Migration setzt die Rechte) |
| ANF-TXT-15 | An eine Nachricht lassen sich bis zu zehn Dateien hängen, in Textkanälen und im Funk-Chat. Vorgaben des Betreibers: `FILE_MAX_MB` (25, höchstens 512) je Datei, `FILES_MAX_GB` (10) für den ganzen Server; ist er voll, wird mit klarer Meldung abgelehnt. | E4 Ziel 3 (Torsten, 2026-12-23), Entscheidung 3 (Vorschlag); P4 Nachtrag 4b | `gebaut und auf dem Testserver` | Tests; `e2e/text.sh` (300-KiB-Datei Byte für Byte) |
| ANF-TXT-16 | Die Oberfläche erreicht nie einen Server und nennt nie einen Pfad: Dateien wählt Rust aus und nennt sie als Griff; gesendet und geholt wird im Client-Kern über HTTP mit derselben Zertifikatsregel wie die Steuerverbindung, freigegeben durch Einmal-Tickets aus der WebSocket-Verbindung. Abrufen darf nur, wer den Kanal sieht. | E4 „Rahmenbedingungen“, „Dateien“, Entscheidung 5 (Vorschlag); CLAUDE „files rules“ | `gebaut und auf dem Testserver` | Tests (Rechte, abgelaufene Tickets) |
| ANF-TXT-17 | Dateien liegen auf dem Server versiegelt, mit einem Schlüssel aus `DATA_KEY`. Dateien ohne Nachricht verschwinden nach 15 Minuten. | E4 „Dateien“; BETR | `gebaut und auf dem Testserver` | Tests; `e2e/text.sh` (versiegelt auf der Platte) |
| ANF-TXT-18 | Ob eine Datei ein Bild ist, entscheiden ihre ersten Bytes: auf dem Server beim Hochladen und noch einmal in der Shell, bevor Bytes die Oberfläche erreichen. Angezeigt werden nur PNG, JPEG, GIF und WebP bis 10 MB; GIFs laufen. Alles andere wird nur zum Herunterladen angeboten und nie von der App geöffnet. | E4 „Dateien“, Anti-Ziel; CLAUDE | `gebaut und auf dem Testserver` | Tests (`sniff_image`, `sg_file_image`); Oberfläche ungesehen |
| ANF-TXT-19 | Dateien lassen sich auf einen Chat ziehen oder aus der Zwischenablage einfügen (auf diesem Weg bis 64 MB). | E4 „Was der Nutzer sieht“; REG „Erledigt seit Anlage der Liste“ | `gebaut und auf dem Testserver` | Tests (reine Regeln); Oberfläche ungesehen |
| ANF-TXT-20 | Suche im Verlauf: im offenen Kanal oder in allen Kanälen, die das Mitglied lesen darf; ohne Groß- und Kleinschreibung; höchstens 50 Treffer; ein Klick springt zur Nachricht. Gelöschtes ist nicht auffindbar. | E4 Ziel 6, „Suche“; P4 Nachtrag 4c | `gebaut und auf dem Testserver` | Tests; `e2e/text.sh`; auf dem Testserver hat ein kopfloses Mitglied gesucht. Oberfläche ungesehen |
| ANF-TXT-21 | Linkvorschau: Der **Server** holt Titel, Beschreibung, Seitennamen und ein Bild, nie eine App; höchstens die ersten 3 Links einer Nachricht. Was die Seite liefert, wird als reiner Text gezeigt. Betreiber-Schalter `LINK_PREVIEW`, ab Werk an. | E4 Ziel 5, Entscheidung 6 (Torsten, 2026-12-23) | `gebaut und auf dem Testserver` | Tests; auf dem Testserver nicht ausprobiert; Oberfläche ungesehen |
| ANF-TXT-22 | Der Zaun der Linkvorschau wird nicht gelockert: nur `http`/`https` auf Standardports; jede aufgelöste Adresse muss öffentlich sein; verbunden wird mit genau der geprüften Adresse; jede Weiterleitung wird neu geprüft; Grenzen für Größe und Zeit. | E4 „Linkvorschau“, Anti-Ziel; CLAUDE „4c rules“ | `gebaut und auf dem Testserver` | Tests (jede Regel gegen einen lokalen Testserver) |
| ANF-TXT-23 | GIF-Suche bei KLIPY, sofern der Betreiber `GIF_API_KEY` gesetzt hat; ohne Schlüssel fehlt der Knopf. Suche und Bilder kommen direkt von KLIPY: Das ist die eine bewusste Ausnahme von ANF-TXT-04. KLIPY sieht dabei Adresse und Suchwörter des Mitglieds. | E4 Ziel 4, Entscheidung 4 (Torsten, 2026-12-23: KLIPY), Änderung 2026-12-24 (Torsten: „Suche läuft auf Client, das ist vollkommen okay“); CLAUDE | `gebaut und auf dem Testserver` | Tests (Logik gegen die Form einer echten Antwort). P4: Der GIF-Wähler hat aus der App nie mit KLIPY gesprochen |
| ANF-TXT-24 | Ein GIF aus der Suche ist in der Nachricht ein Verweis, geprüft mit `gif_ok` auf dem Server, in der Shell und noch einmal in der Oberfläche. Die App lädt Bilder nur von den festen KLIPY-Adressen der CSP, zeigt KLIPYs Werbe-Einträge nie, und ein Schalter je Gerät („GIFs von KLIPY laden“) stellt das Laden ab. | CLAUDE „4c rules“; P4 Nachtrag 4c | `gebaut und auf dem Testserver` | Tests (`gif_ok` in drei Schichten, `lib/gifs.ts`); Oberfläche ungesehen |
| ANF-TXT-25 | Verlauf und Dateien bleiben, bis jemand sie löscht. | E4 Entscheidung 7 (Vorschlag, „noch nicht ausdrücklich entschieden“) | `gebaut und auf dem Testserver` | Tests (Neustart) |

### 3.6 Rollen, Ränge und Moderation (ANF-ROL)

Auslöser (Torsten, 2026-12-24, P4): „Rechtesystem: Kick/Bann, Create Channels, Delete Messages, Delete Channels, Serverpassword, Invite Generieren“, „user durch die Kanäle verschieben“, „Moderatorrollen“. Gebaut ohne eigenen Entwurf.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-ROL-01 | Jede Rolle hat einen Rang. Ein Mitglied handelt nur gegen Mitglieder und Rollen, die strikt unter seinem höchsten Rang stehen, und vergibt nie ein Recht, das es selbst nicht hat. | P4 Nachtrag Moderation; CLAUDE „moderation rules“ | `gebaut und auf dem Testserver` | Tests |
| ANF-ROL-02 | Diese Prüfungen sitzen im Server, in der Transaktion, die die Änderung macht. Die Oberfläche entscheidet nur, was sie anbietet. | CLAUDE „moderation rules“ | `gebaut und auf dem Testserver` | Tests |
| ANF-ROL-03 | Eingebaut sind die Rollen Besitzer, Admin (Rang 900, alle Rechte), Moderator (Rang 500) und Mitglied (Rang 0); sie behalten ihren Rang. Eigene Rollen (höchstens 50) legt an, wer „Rollen verwalten“ darf. | DACH „Rechte“ (Torsten, auf Vorschlag: „Rollen wie Discord“); P4 Nachtrag Moderation | `gebaut und auf dem Testserver` | Tests; Oberfläche ungesehen |
| ANF-ROL-04 | Rechte je Rolle (20): Kanal sehen, betreten, sprechen, schreiben, Dateien anhängen, Forum-Thema eröffnen, Kanäle verwalten, stummschalten, entfernen, bannen, Rollen verwalten, in Kanäle flüstern, Kanal-Commander, Einladungen verwalten, Server verwalten, verschlüsselten Modus schalten, Commander ernennen, Nachrichten anderer löschen, Mitglieder verschieben, Moderationsprotokoll lesen. Bestehende Rechte-Bits werden nie umnummeriert. | DACH „Rechte“; E2, E3, E4; P4 | `gebaut und auf dem Testserver` | Tests |
| ANF-ROL-05 | Entfernen (Kick) ist ein erzwungener Austritt; derselbe Schlüssel kann mit einer neuen Einladung wieder beitreten. | P4 Nachtrag Moderation; CLAUDE | `gebaut und auf dem Testserver` | Tests; auf dem Testserver nicht ausprobiert; Oberfläche ungesehen |
| ANF-ROL-06 | Ein Bann sperrt den Schlüssel eines Mitglieds, nie den Namen. Die Bannliste zeigt den Fingerabdruck und hebt Banne auf. | P4 Nachtrag Moderation; CLAUDE | `gebaut und auf dem Testserver` | Tests; auf dem Testserver nicht ausprobiert; Oberfläche ungesehen |
| ANF-ROL-07 | Ein Bann kann zusätzlich die Adresse sperren, von der das Mitglied gerade verbunden ist (IPv4 einzeln, IPv6 als /64). Von dort wird jede Anmeldung und jeder Beitritt abgewiesen. Loopback und `TRUSTED_PROXIES` lassen sich nie sperren. „Aufheben“ hebt Schlüssel und Adresse zusammen auf. Der Server merkt sich sonst keine Adressen von Mitgliedern. | REG A1 (Torsten); P4 Nachtrag Moderation 2; CLAUDE | `gebaut und auf dem Testserver` | Tests; auf dem Testserver nicht ausprobiert; Oberfläche ungesehen |
| ANF-ROL-08 | Stummschalten durch Moderatoren (Recht „Mitglieder stummschalten“, höherer Rang): Der Server verwirft alles, was das Mitglied im Funk sendet, im Kanal und beim Flüstern, über UDP und über den Rückfall. Auf die App des Mitglieds kommt es nicht an. Es gilt, bis es aufgehoben wird oder die Mitgliedschaft endet, auch über Neustarts, und ist für alle sichtbar. | REG A1 (Torsten); P4 Nachtrag Moderation 2; CLAUDE | `gebaut und auf dem Testserver` | Tests; auf dem Testserver nicht ausprobiert; Oberfläche ungesehen |
| ANF-ROL-09 | Mitglieder lassen sich in einen anderen Funkkanal verschieben (Recht „Mitglieder verschieben“), auch mit der Maus. Der Server beendet dabei die Funk-Sitzung selbst; eine App, die nicht folgt, ist trotzdem aus dem alten Kanal. | P4 Nachtrag Moderation (Torsten: „user durch die Kanäle verschieben“); CLAUDE | `gebaut und auf dem Testserver` | Tests; Oberfläche ungesehen |
| ANF-ROL-10 | Besitz: Besitzer macht nur der Besitzer-Code oder eine Übertragung. Ein Besitzer kann seine Rolle an ein Mitglied abgeben und wird danach Admin. Die Besitzer-Rolle wird nie bearbeitet und nie über die normale Rollenvergabe gegeben oder genommen. | REG A1 (Torsten: „Besitz übertragen“); P4 Nachtrag Moderation 2; CLAUDE | `gebaut und auf dem Testserver` | Tests; auf dem Testserver nicht ausprobiert; Oberfläche ungesehen |
| ANF-ROL-11 | Das Serverpasswort lässt sich in der App setzen, ändern und entfernen (Recht „Server verwalten“; 4 bis 128 Zeichen). Der Server speichert davon nur einen Hash. Sobald das einmal geschehen ist, zählt `SERVER_PASSWORD` aus der Konfiguration nicht mehr. | P4 Nachtrag (Torsten, 2026-12-24: „es muss aus der app heraus änderbar sein“) | `gebaut und auf dem Testserver` | Tests; auf dem Testserver nicht ausprobiert; Oberfläche ungesehen |
| ANF-ROL-12 | Moderationsprotokoll: Entfernen, Bann (mit oder ohne Adresse), Verschieben, Stummschalten, Rollenänderungen, gelöschte fremde Nachrichten, Besitzübertragung und geänderte Sichtbarkeit stehen darin. Lesen darf es, wer das eigene Recht dazu hat; gezeigt werden die letzten 200 Einträge. | P4 Nachträge; CLAUDE; P-SICHT Task 2 | `gebaut und auf dem Testserver` | Tests; Oberfläche ungesehen. Die Zeile zur Sichtbarkeit ist `gebaut, nicht ausgerollt` |
| ANF-ROL-13 | Melden von Inhalten und die Prüfung, was die Microsoft-Store-Richtlinie an Melden und Blockieren verlangt (die App zeigt Inhalte fremder Server). | DACH Teil 6 („Melden“), „Offene Prüfpunkte“ | `Entwurf offen` | – |

### 3.7 Sichtbarkeit von Kategorien und Kanälen (ANF-SICHT)

Register B1. Protokoll 12, Schema 11. Im Branch, nicht auf dem Testserver. `e2e/text.sh` deckt die Sichtbarkeit nur für ein namentlich freigegebenes Mitglied ab; Rollen und Funk decken die Server-Tests über echte Verbindungen. Die Oberfläche (Schloss, Dialog „Sichtbarkeit“) hat niemand geöffnet.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-SICHT-01 | Eine Kategorie oder ein Kanal (Text, Funk, Forum) ist entweder für alle sichtbar oder nur für aufgezählte Rollen und Mitglieder. Es gibt nur Erlaubnisse, keine Verbote. | E-SICHT „Entschieden“ 1 (Torsten: „erlauben reicht … ohne erlaubnis ist es ein verbot“); REG B1 | `gebaut, nicht ausgerollt` | Tests (reine Regel `sees`) |
| ANF-SICHT-02 | Mehrere Rollen addieren sich: Wer die Rolle „Warcrafter“ hat, sieht World of Warcraft; wer „Citizen“ hat, Star Citizen; wer beide hat, beides. | E-SICHT „Anforderung“, „Entschieden“ 2 | `gebaut, nicht ausgerollt` | Tests (das Beispiel als Test, auch über echte Verbindungen mit drei Mitgliedern) |
| ANF-SICHT-03 | Vor dem Besitzer ist nichts verborgen, und ebenso sieht jeder alles, der Kanäle verwalten darf (ab Werk Besitzer und Admin). Ein privater Kanal ist privat gegenüber Mitgliedern, nicht gegenüber diesen Rollen. Der Dialog sagt fest: „Wer Kanäle verwalten darf, sieht jeden Kanal.“ | E-SICHT „Entschieden“ 3 (Torsten: „vor dem besitzer ist nichts verborgen, das geht rechtlich schon nicht“), Nachtrag Admins (Torsten, per Dialog) | `gebaut, nicht ausgerollt` | Tests |
| ANF-SICHT-04 | Die Sichtbarkeit kennt nur „sehen“. Wer einen Kanal sieht, darf darin, was seine Rollen ihm überall erlauben; Rechte je Kanal gibt es nicht. | E-SICHT Punkt 3a (von Claude gesetzt, „bis du widersprichst“) | `gebaut, nicht ausgerollt` | Tests |
| ANF-SICHT-05 | Kanal schlägt Kategorie: Ein Kanal ohne eigene Freigabe folgt seiner Kategorie; hat er eine eigene, gilt nur seine. Wer einen Kanal sieht, sieht dessen Kategorie mit nur diesem Kanal darin. | E-SICHT Punkt 5 (von Claude gesetzt) | `gebaut, nicht ausgerollt` | Tests |
| ANF-SICHT-06 | Die Mitgliederliste bleibt für alle gleich: Jeder sieht alle Mitglieder und ihre Rollen. | E-SICHT Punkt 6 (von Claude gesetzt) | `gebaut, nicht ausgerollt` | Tests |
| ANF-SICHT-07 | Der Server setzt es durch, nicht die App: Was ein Mitglied nicht sieht, bekommt es weder bei der Anmeldung noch als Ereignis, nicht in Verlauf, Suche oder Dateien, und wer in einem solchen Funkkanal steht, ist für es „nicht im Funk“. Jeder Befehl auf einen solchen Kanal antwortet `not-found`, nie `forbidden`. | E-SICHT „Durchsetzung“; CLAUDE „visibility rules“ | `gebaut, nicht ausgerollt` | Tests über echte Verbindungen; `e2e/text.sh` (Verlauf, Suche, Datei-Ticket abgewiesen, vor und nach Neustart) |
| ANF-SICHT-08 | Im Server entscheiden genau zwei Stellen: eine, ob ein Mitglied einen Kanal sieht, und eine, wer ein Ereignis darüber bekommt. Der Kanalbaum verlässt den Server nur über die Anmeldung und über einen Abgleich je Mitglied; ein neuer Nachrichtentyp lässt sich nicht an alle senden, bevor jemand ihn einsortiert hat. | E-SICHT „Draht und Daten“; P-SICHT Task 3; CLAUDE | `gebaut, nicht ausgerollt` | Tests (darunter ein Test, der den Quelltext auf Umgehungen prüft) |
| ANF-SICHT-09 | Verliert jemand die Freigabe, verschwindet der Kanal bei ihm sofort. Steht er gerade in diesem Funkkanal, endet sein Funk mit „Du hast keinen Zugang mehr zu diesem Kanal.“ | E-SICHT „Was der Nutzer sieht“ | `gebaut, nicht ausgerollt` | Tests |
| ANF-SICHT-10 | Ein eingeschränkter Kanal trägt ein Schloss. Die Freigabe wird im Menü der Kategorie oder des Kanals unter „Sichtbarkeit“ eingestellt (Recht „Kanäle verwalten“) und lässt sich beim Anlegen eines Kanals gleich mitgeben, damit er keinen Moment offen ist. | E-SICHT „Was der Nutzer sieht“ | `gebaut, nicht ausgerollt` | Tests (`lib/access.ts`); Oberfläche ungesehen („the dialog itself was never opened“) |
| ANF-SICHT-11 | Grenzen: höchstens 50 Rollen und 200 einzeln genannte Mitglieder je Kategorie oder Kanal. Verlässt jemand den Server oder wird eine Rolle gelöscht, verschwinden sie aus allen Listen. | E-SICHT „Draht und Daten“; BETR „Sichtbarkeit“ | `gebaut, nicht ausgerollt` | Tests |
| ANF-SICHT-12 | Flüsterlisten und Verschieben achten die Sichtbarkeit: Ein gelisteter Kanal, den der Sender nicht sieht, erreicht niemanden; verschoben wird nur in einen Kanal, den beide sehen. Flüstern an einzelne Personen bleibt unabhängig von Kanälen. | E-SICHT Tabelle, „Grenzen“; P-SICHT Tasks 2 und 3 | `gebaut, nicht ausgerollt` | Tests |
| ANF-SICHT-13 | Wer einen eingeschränkten Kanal sieht, sieht auch, wer sonst Zugang dazu hat. Wer ihn nicht sieht, erfährt weiter nichts, auch nicht, wer ihn sieht. (Braucht einen eigenen Protokollschritt; heute bekommen nur Verwalter die Listen.) | E-SICHT Nachtrag (Torsten, 2026-12-25: „ja selbstverständlich“); REG B11 | `entschieden, Plan fehlt` | – |

### 3.8 Kanalsymbole und Erwähnungen (ANF-SYM)

Register B2 und B3. Der Plan folgt laut Register, „wenn B1 im Branch ist“; das ist seit heute der Fall. Ein angefangener, ungeprüfter Stand der reinen Logik liegt im Git-Stash „unplanned: mentions“.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-SYM-01 | Kanäle tragen ein Zeichen: Textkanäle die Raute `#`, Funkkanäle einen Lautsprecher (kein Mikrofon), Foren zwei überlappende Sprechblasen. Eigene Vektorgrafiken, keine Emoji. Die Wörter FUNK, TEXT, FORUM bleiben für Bildschirmleser und als Tooltip. Nur Oberfläche. | E-SYM „Anforderung“ (Torsten, 2026-12-25), „Entschieden“ 1 und 2; REG B2 | `entschieden, Plan fehlt` | – |
| ANF-SYM-02 | Dieselben Zeichen stehen überall, wo ein Kanal genannt wird (Kanalbaum, Kopfzeile, Suchtreffer, Dialoge, Erwähnungen). Das Schloss der Sichtbarkeit steht daneben und ersetzt das Zeichen nicht. | E-SYM Teil 1 | `entschieden, Plan fehlt` | – |
| ANF-SYM-03 | Mitglieder lassen sich mit `@`, Kanäle mit `#` im Text erwähnen. Eine Erwähnung nennt die Kennung, nicht den Namen; sie entsteht nur durch Auswahl aus der Vorschlagsliste (bei gleichen Namen mit Fingerabdruck). Ein getipptes „@Kira“ bleibt Text. | E-SYM „Anforderung“, „Grundsatz“; REG B3 | `entschieden, Plan fehlt` | – |
| ANF-SYM-04 | Eine Erwähnung zeigt immer den aktuellen Namen. Gibt es das Ziel nicht mehr oder sieht der Leser es nicht, steht „@unbekannt“ bzw. „#unbekannter-kanal“. Die Vorschlagsliste enthält nur Kanäle, die ich sehe. Werde ich erwähnt, ist die Nachricht bei mir hinterlegt. | E-SYM „Was der Nutzer sieht“, „Technik“ | `entschieden, Plan fehlt` | – |
| ANF-SYM-05 | Auch Funkkanäle und Foren lassen sich mit `#` erwähnen; beim Funkkanal öffnet der Klick dessen Chat. | E-SYM „Entschieden“ 5 | `entschieden, Plan fehlt` | – |
| ANF-SYM-06 | Stufe 2: Der Server führt je Mitglied und Kanal einen Zähler ungelesener Erwähnungen; der Kanalbaum zeigt ihn („@“ mit Zahl), und es gibt eine Benachrichtigung. Abschaltbar über drei Schalter: je Gerät, je Server, und getrennt für Erwähnungen von Rollen und allen. | E-SYM „Entschieden“ 3 und Nachtrag (Torsten, per Dialog: drei Schalter) | `entschieden, Plan fehlt` | – |
| ANF-SYM-07 | Rollen und alle zu erwähnen braucht ein eigenes Recht „Rollen und alle erwähnen“. Ohne das Recht bleibt ein gewähltes @Rolle normaler Text, und der Server benachrichtigt niemanden. | E-SYM „Entschieden“ 4 | `entschieden, Plan fehlt` | – |

### 3.9 Forum (ANF-FOR)

Register B4, Teil 5 des Dach-Entwurfs. Heute lässt sich ein Forum-Kanal anlegen, er nimmt aber keine Nachrichten an, und die App zeigt „Forum folgt in einem späteren Ausbauschritt.“ Der Entwurf ist vor dem Plan auf die Seitenaufteilung umzuarbeiten.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-FOR-01 | Ein Forum-Kanal enthält Themen. Ein Thema hat einen Titel (reiner Text, kein Markdown) und Beiträge. Themen eröffnen, Liste sehen, lesen, schreiben; alles überlebt Neustarts. | DACH Teil 5; E-FORUM Ziel 1 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-02 | Themen und die Themenliste werden in nummerierten Seiten gezeigt (erste, letzte, direkter Sprung): 20 Beiträge je Seite, 25 Themen je Seite, fest. Nichts wird eingeklappt, gekürzt oder weggelassen. | E-FORUM „Entschieden“ 1 und 5 (Torsten: „Foren werden eine Pagination haben – es werden Foreneinträge nicht ausgeblendet!“) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-03 | Ein Beitrag kann alles, was eine Nachricht im Textkanal kann: Markdown, Dateien, GIF, Linkvorschau, Antwort auf einen Beitrag. | E-FORUM Ziel 2 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-04 | Der Verfasser bearbeitet und löscht seine Beiträge und sein Thema (Titel, erster Beitrag). Fremde Beiträge ändert und löscht, wer „Nachrichten anderer löschen“ hat **und** im Rang über dem Verfasser steht. | E-FORUM „Entschieden“ 2 und 4 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-05 | Ändert die Moderation einen fremden Beitrag, steht dort sichtbar „bearbeitet von <Name> am <Zeit>“, und es gibt einen Eintrag im Moderationsprotokoll. | E-FORUM „Entschieden“ 3 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-06 | „Mitglied“ und „Moderator“ bekommen das Recht, Themen zu eröffnen, bei der Umstellung automatisch. | E-FORUM „Entschieden“ 6 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-07 | Ein gelöschtes Thema bleibt in der Liste sichtbar als „Dieses Thema wurde gelöscht“; der Inhalt ist weg. | E-FORUM „Entschieden“ 7 (gegen die Empfehlung) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-08 | Das Moderationsprotokoll nennt den Titel eines Themas; beim Löschen des Themas wird er dort geschwärzt. | E-FORUM „Entschieden“ 8 (gegen die Empfehlung) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-09 | Ersteller und Moderation können ein Thema schließen und wieder öffnen. Der Ersteller löscht sein Thema nur, solange niemand sonst darin geantwortet hat; danach nur die Moderation. | E-FORUM „Entschieden“ 11 und 12 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-10 | Über der Themenliste und über jedem Thema steht der Betreiber-Hinweis aus ANF-TXT-02. Ein Forum wird freigegeben wie jeder Kanal (ANF-SICHT); wer es nicht sieht, bekommt weder Themen noch Beiträge. | E-FORUM „Regeln, die unverändert gelten“ | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-FOR-11 | Drei Lieferungen nach der Sichtbarkeit: Themen (mit Löschen und Ungelesen-Marken); Moderation und Suche (Schließen, Anheften, Verschieben, Suche über Beiträge und Titel); Schlagworte. „Thema folgen“ kommt später, zusammen mit ANF-SYM-06. | E-FORUM „Entschieden“ 9, 10, 13; „Lieferungen“ | `entschieden, Entwurf ist umzuarbeiten` | – |

### 3.10 Bildschirm- und App-Freigabe (ANF-BILD)

Register B5, Teil 8 des Dach-Entwurfs. Nichts davon ist gebaut; im Projekt gibt es heute keine Bildaufnahme, keinen Video-Kodierer und keinen Video-Dekodierer. Der Entwurf ist vor dem Plan umzuarbeiten (Codec, Lieferungen); davor stehen Versuche und Messung.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-BILD-01 | Wer in einem Funkkanal steht, kann den anderen im Kanal einen Bildschirm oder ein einzelnes Programmfenster zeigen. | DACH Teil 8 (Torsten, 2026-12-23: „bei bis zu 4k (in stufen, angefangen von 420p)“); E-BILD Ziel 1 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-02 | Qualitätsstufen: 480, 720, 1080, 1440 und 2160 Zeilen; 480 ist die kleinste. | E-BILD „Entschieden“ 4 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-03 | Der Server leitet das Bild ungeöffnet weiter, wie beim Funk; er kodiert nie um und wählt nie die Qualität. In einem E2E-Kanal kann er das Bild so wenig öffnen wie den Ton. | E-BILD „Entschieden“ 3, Ziel 3, Anti-Ziel | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-04 | Nur lizenzfreie Codecs (VP9 oder AV1), kein H.264. Welche Stufe ein Rechner anbieten darf, prüft die App selbst, weil ältere Rechner dafür auf der CPU kodieren. | E-BILD „Entschieden“ 5 (gegen die Empfehlung) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-05 | Die Oberfläche darf das empfangene Bild dekodieren und anzeigen. Aufnahme, Kodierung, Netz und Schlüssel bleiben in Rust. | E-BILD „Entschieden“ 6 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-06 | Die erste brauchbare Lieferung kann auf Windows, macOS und Linux teilen und zuschauen. | E-BILD „Entschieden“ 7 (gegen die Empfehlung „zuerst nur Windows teilt“) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-07 | Zuerst ohne Ton. | E-BILD „Entschieden“ 8 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-08 | Mehrere Teilende je Kanal von Anfang an, vom Betreiber begrenzt. | E-BILD „Entschieden“ 9 (gegen die Empfehlung „zuerst einer“) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-09 | Die höchste Qualität ist am Server einstellbar, in zwei Ebenen: Der Betreiber setzt in der Konfiguration eine harte Obergrenze (Stufe, Bildrate, Gesamtbudget), über die niemand in der App hinauskommt; darunter stellen Admins mit „Server verwalten“ in der App ein, was gilt. | E-BILD „Entschieden“ 1 (Torsten: „so dass Serveradmins Bandbreite besser berechnen und sparen können“) und angenommener Vorschlag („ja das passt erstmal so“) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-10 | Freigeben ist ein eigenes Recht, über Rollen vergeben. Zusätzlich hat jede Rolle eine höchste Stufe; es gilt die höchste aus den Rollen eines Mitglieds, nie mehr als die Grenze des Servers. | E-BILD „Entschieden“ 2 (Torsten: „ggf. als Recht einbauen: Screensharing erlauben“) und angenommener Vorschlag | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-11 | Vorgabe ab Werk: Freigabe an, höchstens 1080 Zeilen mit 30 Bildern und 50 Mbit/s für den ganzen Server. | E-BILD „Entschieden“ 10 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-12 | Neben der Einstellung steht eine Rechenhilfe: was die Einstellung je Zuschauer und in Summe an Bandbreite kostet. Die Zahlen sind zu messen, nicht zu schätzen. | E-BILD angenommener Vorschlag | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BILD-13 | Sprache leidet nie unter Bild: Reicht die Leitung nicht, ruckelt das Bild, nicht der Funk. Erst wird gemessen (Versuche, Transport mit Testbildern); 4K wird erst zugesagt, wenn die Fehlerbehandlung steht. | E-BILD Ziel 5; „Entschieden“ (nach Empfehlung gesetzt) | `entschieden, Entwurf ist umzuarbeiten` | – |

### 3.11 Bots (ANF-BOT)

Register A2 (Planung) und B6 (Bau). Der Entwurf beschreibt durchgehend das Modell „Bot als Mitglied mit Schlüsselpaar“; entschieden ist das andere. Er muss umgearbeitet werden, bevor ein Plan entsteht.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-BOT-01 | Bots sprechen den Server über eine eigene HTTP-Schnittstelle mit Token an. | E-BOTS „Entschieden“ 1 (gegen die Empfehlung); REG A2 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-02 | Ereignisse bekommt ein Bot über eine dauerhafte Verbindung, die er selbst hält. Der Server ruft keine fremden Adressen auf (keine Webhooks). | E-BOTS „Entschieden“ 2 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-03 | Bots kommen nicht in Funkkanäle. Mithörende Bots sind ausgeschlossen. | E-BOTS „Entschieden“ 3 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-04 | Bots hinzufügen dürfen Besitzer und Admin, über ein neues Recht „Bots verwalten“. | E-BOTS „Entschieden“ 4 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-05 | Ein neuer Bot sieht nichts, bis ihm Kanäle oder Kategorien freigegeben werden (über die Sichtbarkeit). | E-BOTS „Entschieden“ 5 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-06 | In den freigegebenen Kanälen darf ein Bot Verlauf lesen **und** suchen. | E-BOTS „Entschieden“ 6 (gegen die Empfehlung „Suche nein“) | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-07 | Befehle: zuerst Präfix-Nachrichten, danach angemeldete `/`-Befehle als eigene Lieferung. | E-BOTS „Entschieden“ 7 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-08 | Für Bots gelten dieselben Grenzen wie für Mitglieder; höchstens 25 Bots je Server. | E-BOTS „Entschieden“ 8 | `entschieden, Entwurf ist umzuarbeiten` | – |
| ANF-BOT-09 | Die Marke „BOT“ und die Regeln zu Sichtbarkeit, Rang und Flüstern gelten für einen Token-Zugang genauso; die zweite Schnittstelle bekommt dieselben Grenzen je Adresse wie die erste. Ein Token wird nur als Hash gespeichert und lässt sich drehen und widerrufen (das Wie muss der umgearbeitete Entwurf beantworten). | E-BOTS „Entschieden“, Schlussabsatz | `entschieden, Entwurf ist umzuarbeiten` | – |

### 3.12 Community-Einstieg (ANF-EIN)

Register B9. Torsten, 2026-12-25: „Regeln akzeptieren -> weitere Rechte etc. / Interessen wählen -> automatische Rollenzuweisung etc. / Das alles konfigurierbar von den Singularity Admins.“ Gebaut wird nach der Sichtbarkeit.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-EIN-01 | Admins stellen den Einstieg in der App ein: Regeln, Fragen zu Interessen, Willkommenstext. Ein Server, der das nicht benutzt, verhält sich wie heute. | E-EINSTIEG „Anforderung“, Ziel 5 | `entschieden, Plan fehlt` | – |
| ANF-EIN-02 | Reihenfolge des Baus: erst Interessen und frei wählbare Rollen, dann Regeln. | E-EINSTIEG „Entschieden“ 1 | `entschieden, Plan fehlt` | – |
| ANF-EIN-03 | Fragen mit Antworten geben Rollen, ohne dass ein Admin jedes Mitglied von Hand einsortiert; die Rollen öffnen über die Sichtbarkeit die passenden Kategorien. Jedes Mitglied kann seine Wahl später ändern. | E-EINSTIEG „Absicht“, Ziel 3 | `entschieden, Plan fehlt` | – |
| ANF-EIN-04 | Frei wählbar sind nur harmlose Rollen: ohne Rang und nur mit den Grundrechten. Ein Mitglied kann sich nie selbst ein Moderations- oder Verwaltungsrecht oder einen höheren Rang geben. | E-EINSTIEG „Entschieden“ 5, Ziel 4, Anti-Ziel | `entschieden, Plan fehlt` | – |
| ANF-EIN-05 | Regeln sind ein Text der Admins mit Fassungsnummer. Vor der Zustimmung sieht ein neues Mitglied nichts außer den Regeln; es liest nirgends mit. Der Server setzt die Sperre durch, nicht die App. | E-EINSTIEG „Entschieden“ 2, Ziel 1, Anti-Ziel | `entschieden, Plan fehlt` | – |
| ANF-EIN-06 | Werden die Regeln geändert, können bestehende Mitglieder erneut zustimmen müssen, mit Frist (Vorgabe 14 Tage, einstellbar). | E-EINSTIEG „Entschieden“ 3 | `entschieden, Plan fehlt` | – |
| ANF-EIN-07 | Wer nie zustimmt, wird nach einer Frist automatisch entfernt (Vorgabe 7 Tage, einstellbar, 0 = nie). | E-EINSTIEG „Entschieden“ 4 | `entschieden, Plan fehlt` | – |
| ANF-EIN-08 | Regeln, Fragen und wählbare Rollen richtet ein, wer das eigene neue Recht „Einstieg verwalten“ hat. Eine Rolle als frei wählbar zu markieren bleibt an die Rangregel gebunden. | E-EINSTIEG „Entschieden“ 6 (gegen die Empfehlung „vorhandene Rechte“) | `entschieden, Plan fehlt` | – |
| ANF-EIN-09 | Wird eine Antwort gelöscht, behalten die Mitglieder die Rolle. | E-EINSTIEG „Entschieden“ 7 | `entschieden, Plan fehlt` | – |
| ANF-EIN-10 | Der Server merkt sich, wer welcher Fassung wann zugestimmt hat, und bewahrt diesen Nachweis auf, auch nach Austritt, Kick oder Bann. Er gehört zu einem Schlüssel, nicht zu einem Namen, und steht nicht im Moderationsprotokoll. | E-EINSTIEG „Entschieden“ 8 (gegen die Empfehlung „löschen“), Ziel 2 | `entschieden, Plan fehlt` | – |
| ANF-EIN-11 | „Wartend“ ist eine Marke am Mitglied, die seine Rechte ausblendet, keine Rolle „Neu“. | E-EINSTIEG „Entschieden“ (nicht gefragt, nach Empfehlung gesetzt) | `entschieden, Plan fehlt` | – |

### 3.13 Bedienbarkeit, Torstens Auswahl (ANF-BED)

Register B11, ausgewählt aus dem Review B7 (68 Befunde, aus dem Code gelesen, nicht am Bildschirm gesehen). Alles Oberfläche, bis auf ANF-SICHT-13.

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-BED-01 | Angefangener Text, angehängte Dateien und fehlgeschlagene Nachrichten überleben Verbindungsabbruch und Kanalwechsel. | REG B11 (1); REVIEW J2-3 | `entschieden, Plan fehlt` | – |
| ANF-BED-02 | Das Serverpasswort wird beim Beitritt nur abgefragt, wenn der Server eines verlangt. | REG B11 (2); REVIEW J1-4 | `entschieden, Plan fehlt` | – |
| ANF-BED-03 | Ungelesenes ist deutlicher: ein Punkt am Server-Reiter und im Verlauf die Trennlinie „Neu seit deinem letzten Besuch“. | REG B11 (3); REVIEW J2-5 | `entschieden, Plan fehlt` | – |
| ANF-BED-04 | Flüstern ist verständlich: ein Satz, dass der eigene Kanal dabei nicht mithört; ein Vokabular statt mehrerer; die Namen der Empfänger am Halte-Knopf. | REG B11 (4); REVIEW J3-1 bis J3-3 | `entschieden, Plan fehlt` | – |
| ANF-BED-05 | Veraltete und uneinheitliche Texte der Oberfläche sind bereinigt. | REG B11 (5); REVIEW J4-1, J5-6, Q2 | `entschieden, Plan fehlt` | – |
| ANF-BED-06 | Kleine Korrekturen: „Forum“ beim Anlegen ausgegraut, die echte Rolle in der Statuszeile, Tooltips, die Marke STANDARD in der Funk-Leiste, „Liste löschen“ mit Rückfrage. | REG B11 (6); REVIEW J4-7, J4-4, Q4, J3-11, J3-7 | `entschieden, Plan fehlt` | – |
| ANF-BED-07 | Wer von einem Moderator stummgeschaltet ist, sieht das ehrlich: ein gesperrter Sprechknopf statt „SENDET“. | REG B11 (7); REVIEW J5-8 | `entschieden, Plan fehlt` | – |
| ANF-BED-08 | Die Mitgliederliste steht in einer eigenen Spalte rechts und zeigt die Mitglieder des offenen Kanals, sortiert nach Serverrollen. Nach der Sichtbarkeit heißt „Mitglieder dieses Kanals“: wer ihn sehen darf (ANF-SICHT-13). | REG B11 (Torsten, 2026-12-25: „Für die Mitgliederliste sollte es eine eigene Spalte rechts geben: Dieser Kanal hat folgende Mitglieder, sortiert nach Serverrollen (Admin, Moderator etc.), wie bei Discord auch.“) | `entschieden, Plan fehlt` | – |
| ANF-BED-09 | Aktionen an einem Mitglied bleiben im Rechtsklick-Menü, auch in der neuen Spalte; es gibt keinen zusätzlichen Knopf. | REG B11 (Torsten, 2026-12-25: „Rechtsklick Kontextmenü ist da vollkommen ausreichend!“) | `entschieden, Plan fehlt` | – |

Ausdrücklich nicht gewählt (REG B11): Einladungslink bei ausgeschaltetem Server-Modus, Sprechtaste in der Funk-Leiste, der „⋯“-Knopf an jedem Mitglied.

### 3.14 Betrieb (ANF-BETR)

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-BETR-01 | Der Server wird nur als Docker-Image ausgeliefert: ein Container, ein Volume, ein TCP-Port, ein UDP-Port; er läuft nicht als root. Kein Installer, keine Pakete. | DACH „Speicher und Betrieb“ (Torsten), Nicht-Ziel; E1 Ziel 1 | `gebaut und auf dem Testserver` | `e2e/singularity.sh`; Betrieb auf LXC 115 |
| ANF-BETR-02 | Die Datenbank ist mit `DATA_KEY` verschlüsselt. Ohne `DATA_KEY` (mindestens 16 Zeichen) startet der Server nicht, außer mit `ALLOW_PLAINTEXT_DATA=1` (nur Entwicklung). Ein falscher Schlüssel wird erkannt, und die Datei bleibt unangetastet. | E1 „Festlegungen“ (Torsten, 2026-12-21: Der Server verschlüsselt selbst); CLAUDE | `gebaut und auf dem Testserver` | Tests; `e2e/singularity.sh` (falscher Schlüssel verweigert den Start) |
| ANF-BETR-03 | TLS auf drei Wegen: eigenes selbstsigniertes Zertifikat, einmal erzeugt und gespeichert, damit der Fingerabdruck stabil bleibt; eigenes Zertifikat des Betreibers; oder Klartext hinter einem Proxy, der TLS beendet. | DACH „Speicher und Betrieb“; E1 „Server“ | `gebaut und auf dem Testserver` | Tests; `e2e/singularity.sh` |
| ANF-BETR-04 | Hinter einem Proxy zählt der Server je echtem Client nur, wenn `TRUSTED_PROXIES` gesetzt ist. `X-Forwarded-For` gilt nur von Loopback und gelisteten Proxys. Ein ungültiger Eintrag ist ein Startfehler. | CLAUDE „fail-closed“; BETR | `gebaut und auf dem Testserver` | Tests |
| ANF-BETR-05 | UDP geht nie durch einen Reverse-Proxy: Der Funk-Port wird direkt veröffentlicht (`VOICE_PORT`, `VOICE_PUBLIC_PORT`). Ungültige Werte sind Startfehler. | E2 „Rahmenbedingungen“; CLAUDE „do not relax“ | `gebaut und auf dem Testserver` | Tests |
| ANF-BETR-06 | Server und App passen nur mit exakt derselben Protokollnummer zusammen; alles andere wird beim Verbinden abgewiesen. Jede Änderung am Draht erhöht die Nummer; es gibt keine Übergangswege. Das Singularity-Protokoll zählt unabhängig vom Mesh-Protokoll. | E1 „Protokoll“; CLAUDE | `gebaut und auf dem Testserver` | Tests (Versionsablehnung) |
| ANF-BETR-07 | Schemaänderungen gehen nur in eine Richtung. Vor jedem Update sagt die Doku: Volume sichern; zurück geht es nur mit Sicherung und altem Image. | P3, P4, P-SICHT (Rollout-Notizen); CHANGELOG „Breaking“; BETR | `gebaut und auf dem Testserver` | Tests (Migrationen); bei jedem Rollout auf LXC 115 so gemacht |
| ANF-BETR-08 | Sicherung: Server anhalten, das ganze Volume sichern (Datenbank mit WAL-Dateien, Zertifikat, `files/`), die `.env` mit `DATA_KEY` getrennt aufbewahren. Die Betreiber-Doku sagt deutlich: Schlüssel weg heißt Daten weg. | E1 „Festlegungen“ (Claude, Betreiber-README); BETR „Sicherung“ | `gebaut und auf dem Testserver` | Doku; bei den Rollouts angewandt |
| ANF-BETR-09 | Alle Einstellungen stehen mit Vorgabe und Bedeutung in der Betreiber-Doku, ebenso, was der Betreiber sehen kann und was nicht, und die gemessene Last mit der nötigen Leitung. | E2 „Messung“, „Bekannte Grenzen“; E3 „Betrieb und Doku“ | `gebaut und auf dem Testserver` | Doku vorhanden; in Teilen veraltet (Abschnitt 7) |
| ANF-BETR-10 | Die Warteschlange je Verbindung ist begrenzt; eine Verbindung, die nicht mehr liest, wird getrennt. | P-SEC R2 (Befund SUB-04) | `gebaut und auf dem Testserver` | Tests |
| ANF-BETR-11 | Der Server hat ein dauerhaftes Signatur-Schlüsselpaar; seine Kennung ist dessen Fingerabdruck (Vorbereitung der Föderation). | DACH „Föderation“; E1 „Festlegungen“ | `gebaut und auf dem Testserver` | Tests; bei Rollouts geprüft („same server id“) |
| ANF-BETR-12 | `GET /healthz` meldet den Zustand. Funk-Zähler im Log (`VOICE_STATS_SECS`) enthalten nur Zahlen: keine Inhalte, Schlüssel, Nutzer oder Adressen. | BETR „Wartung“ | `gebaut und auf dem Testserver` | Tests; bei jedem Rollout abgefragt |
| ANF-BETR-13 | Das gebündelte Senden von Funk-Paketen (`VOICE_SEND_BATCH` > 1) bleibt aus, bis es gemessen ist. | P3 (Torsten, 2026-12-23: Messungen später); CLAUDE | `gebaut und auf dem Testserver` | Tests (`SG_TEST_SEND_BATCH`); Messung zurückgestellt |
| ANF-BETR-14 | Betrieb unter Kubernetes: genau eine Replica, StatefulSet mit Volume; Manifest und Betreiber-Doku dazu. | DACH „Speicher und Betrieb“ (Claude), Teil 6 | `Entwurf offen` | – |

### 3.15 Föderation (ANF-FOED)

| ID | Anforderung | Quelle | Zustand | Geprüft durch |
| --- | --- | --- | --- | --- |
| ANF-FOED-01 | Mehrere Server, die sich gegenseitig erlaubt haben, teilen einzelne Textkanäle. Jeder hält eine Kopie des Verlaufs; fällt einer aus, läuft der Kanal auf den anderen weiter. Kein Funk über Föderation. | DACH „Föderation“ (Torsten, 2026-12-21), Teil 7 | `Entwurf offen` | – |

## 4. Was immer gelten muss

Diese Regeln stehen über einzelnen Funktionen. Wer etwas Neues baut, darf keine davon lockern.

| Nr. | Regel | Warum |
| --- | --- | --- |
| Q1 | Text, Dateien und Forum werden nie „verschlüsselt“ genannt, ohne den Betreiber-Hinweis; der feste Satz steht über jedem Verlauf. | Der Betreiber kann lesen; alles andere wäre ein falsches Versprechen. |
| Q2 | Funk wird nie pauschal „Ende-zu-Ende verschlüsselt“ genannt. Die App zeigt den Modus eines Kanals immer und jeden Wechsel mit Namen. | Im Standard-Modus kann der Betreiber mithören. |
| Q3 | Ein Kanal im E2E-Modus ist für den Server nicht zu öffnen; eine App im E2E-Modus nimmt nie ein Server-Geheimnis an. Der Server mischt nie und versiegelt nie je Hörer neu. | Sonst wäre der verschlüsselte Modus nur eine Anzeige. |
| Q4 | Ein Sende-Schlüssel wird nie zweimal mit demselben Zähler benutzt (ein Schlüssel = eine Funk-Sitzung des Senders und eine Epoche). | Doppelte Zähler brechen die Verschlüsselung. |
| Q5 | Flüstern ist immer Ende-zu-Ende. Wer hört, steht beim Sender sichtbar als Empfänger; wer angeflüstert wird, sieht von wem und wie. | Niemand soll unbemerkt mithören oder unbemerkt angesprochen werden. |
| Q6 | Was gesendet werden darf, entscheidet der Funk-Kern, nie die Oberfläche allein („Nur E2E senden“, Übergabe von Listen und Fingerabdrücken). | Eine hängende Oberfläche darf keine Sprache hinauslassen (Befunde SG-05, SG-06). |
| Q7 | Kein Sprecher-Deckel, auch nicht durch die Hintertür („nur die lautesten“). | Entscheidung Torsten, 2026-12-21: „Nicht wieder aufmachen.“ |
| Q8 | Im Server-Funk nur Sprechtaste: kein offenes Mikro, keine Sprachaktivierung. | „Wer schweigt, sendet nichts“ hält die Last tragbar. |
| Q9 | Der Server schickt Ton nie an eine unbestätigte UDP-Adresse. | Sonst ist er ein Verstärker für Angriffe auf Dritte. |
| Q10 | UDP nie durch einen Reverse-Proxy; die Befehlsgrenze je Verbindung wird nicht verkleinert. | Sonst gibt es keinen Funk bzw. kommen nach einem Neustart im vollen E2E-Kanal die Schlüssel nicht an. |
| Q11 | Ein Anzeigename identifiziert niemanden. Wo es zählt (Flüsterziele, Bann, Erwähnungen), gilt Kennung oder Fingerabdruck. | Namen sind nicht eindeutig und frei wählbar (Nutzerregel, 2026-12-23). |
| Q12 | Die Schlüssel eines Mitglieds ändern sich innerhalb einer Verbindung nie; meldet der Server neue, behält die App die alten. | Sonst könnte der Server einem Mitglied fremde Schlüssel unterschieben. |
| Q13 | Die App zeigt jeden, den ihr Funk-Kern als im Kanal behandelt, und markiert, wen die Kanalliste des Servers nicht nennt. | So bleibt ein eingeschleustes Geistmitglied sichtbar. |
| Q14 | Nachrichtentext ist nicht vertrauenswürdig: kein HTML, kein Bild-Knoten; Links nur `http`/`https` und nur im Systembrowser. | Inhalte kommen von fremden Servern. |
| Q15 | Die Oberfläche ruft keine fremde Adresse ab, weil eine Nachricht sie enthält. Einzige Ausnahme: die GIF-Suche bei KLIPY mit den festen Adressen der CSP. | Jeder Abruf verrät die Adresse des Lesers. |
| Q16 | Linkvorschauen holt nur der Server, hinter seinem Zaun; die lockere Testvariante bleibt in Tests. | Sonst lässt sich der Server als Abrufer für interne Adressen missbrauchen. |
| Q17 | Die Oberfläche erreicht nie einen Server und nennt nie einen Dateipfad; Schlüssel und Passphrase gelangen nie in die Oberfläche. Netz, Ton und Schlüssel leben in Rust. | Die Oberfläche ist der am leichtesten angreifbare Teil. |
| Q18 | Ob eine Datei ein Bild ist, entscheiden ihre ersten Bytes; nichts anderes wird angezeigt, nichts wird je geöffnet oder ausgeführt. | Dateien kommen von Fremden. |
| Q19 | Rechte, Rang und Sichtbarkeit setzt der Server durch, in der Transaktion der Änderung; die Oberfläche entscheidet nur, was sie anbietet. | Ein eigener Client darf nichts gewinnen. |
| Q20 | Sichtbarkeit: Zwei Funktionen entscheiden, sonst keine. Ein nicht sichtbarer Kanal antwortet wie ein nicht vorhandener (`not-found`). | Jede einzeln entscheidende Stelle ist ein mögliches Leck. |
| Q21 | Ein Bann nennt den Schlüssel. Loopback und `TRUSTED_PROXIES` werden nie gesperrt. Die Besitzer-Rolle bewegt nur der Besitzer-Code oder die Übertragung. | Namen lassen sich ändern; ein gesperrter Proxy sperrt alle aus. |
| Q22 | Fail-closed: kein Start ohne `DATA_KEY`; ungültige Einstellungen sind Startfehler. | Ein Server soll nicht still unsicher laufen. |
| Q23 | Kein Zusammenspiel verschiedener Protokollstände: exakte Nummer, keine Übergangswege im Drahtformat. | Entscheidung des Projekts; hält das Protokoll einfach. |
| Q24 | Der Mesh-Modus bleibt unverändert; mit ausgeschaltetem Server-Modus verhält sich die App exakt wie vorher. Mikrofon und Lautsprecher gehören immer genau einer Strecke. | Der Server-Modus ist experimentell und darf das veröffentlichte Produkt nicht stören. |
| Q25 | Code, Kommentare und Commits Englisch; Texte für Nutzer und Betreiber Deutsch zuerst. | Projektkonvention. |

## 5. Nicht-Ziele und Anti-Ziele

**Nicht-Ziele** (wird bewusst nicht gebaut)

- Kein Ersatz für das Mesh; keine Änderung am Mesh. Kein Flüstern, kein Text, keine Bots, keine Bildschirmfreigabe im Mesh (DACH, E3, E4, E-BOTS, E-BILD).
- Kein Ende-zu-Ende für Text, Forum und Dateien (DACH, Torsten auf Vorschlag).
- Kein horizontales Skalieren; kein Server-Installer und keine Pakete, nur das Container-Image (DACH).
- Kein Kamera-Video (DACH; E-BILD).
- Keine Kompatibilität mit TeamSpeak-, Mumble- oder Discord-Clients (DACH).
- Kein Flüstern über Servergrenzen mit der App als Brücke (DACH: verworfen von Torsten, „Nicht wieder aufmachen“). Kein Funk über Föderation.
- Kein STUN/TURN/ICE im Server-Modus; der Server hat eine öffentliche Adresse (DACH).
- Server-Modus und Funk nicht auf Mobilgeräten (E1, E2).
- Nicht mehrere Geräte gleichzeitig mit derselben Identität (E1).
- Keine Sprachaktivierung, kein offenes Mikro im Server-Funk; keine einstellbare Bitrate je Kanal, keine Aufnahme, keine Echo-Unterdrückung (E2).
- Flüsterlisten werden nicht auf dem Server gespeichert und nicht geteilt; kein Flüstern an Leute außerhalb des Funks; keine „Antworten“-Taste, keine Stream-Deck-Befehle fürs Flüstern (E3: Folgepunkte, nicht Teil 3).
- Keine Direktnachrichten, keine Reaktionen, keine Sprachnachrichten, keine eigene Thread-Ansicht neben dem Kanal (E4). Keine Grenze je Mitglied für Dateien (E4, Teil 4).
- Forum: keine Unterforen, keine verschachtelten Antworten, kein privates Thema im Forum, keine Umfragen, kein „als Lösung markieren“, kein automatisches Archivieren (E-FORUM).
- Bildschirm: keine Fernsteuerung, kein Einklinken in Spiele (Anti-Cheat), kein Umkodieren auf dem Server, kein Systemton (E-BILD).
- Bots: kein Bot-Verzeichnis, keine zentrale Anmeldung von Bots, keine Knöpfe oder Formulare in Nachrichten, keine eingehenden Webhooks (E-BOTS; „Entschieden“ 2).
- Einstieg: keine Verifizierung über E-Mail, Telefon oder Captcha; keine Bewerbung mit Freitext; keine Einladung, die Rollen mitbringt; keine Rechte je Kanal (E-EINSTIEG).
- Sichtbarkeit: keine Verbote, keine Rechte unterhalb von „sehen“ (E-SICHT).

**Anti-Ziele** (darf nie entstehen)

- Ein Server, der Funk in einem E2E-Kanal entschlüsseln kann, Funk selbst mischt oder je Hörer neu versiegelt (DACH).
- Oberfläche oder Doku, die Funk pauschal „Ende-zu-Ende“ nennt oder für Text „voll verschlüsselt“ behauptet; eine App, die den Modus eines Kanals nicht anzeigt (DACH, E2, E4).
- Konten mit E-Mail und Passwort (DACH).
- Ein Sprecher-Deckel durch die Hintertür (E2).
- Ein Server, der UDP an unbestätigte Adressen schickt (E2).
- Zwei Audiostrecken, die sich um Mikro und Lautsprecher streiten (E2).
- Geflüstertes, das der Server öffnen kann; jemand hört mein Flüstern, ohne dass meine App ihn als Empfänger zeigen kann; zwei Commander in einem Kanal (E3).
- Eine App, die von sich aus fremde Adressen abruft, weil eine Nachricht sie enthält; ein Server, der sich als Abrufer für interne Adressen missbrauchen lässt; Dateien, die die App ausführt oder ohne Nachfrage öffnet (E4).
- Privater Schlüssel oder Passphrase in der Oberfläche (E1).
- Mithörende Bots; ein Bot, der in der App nicht von einem Menschen zu unterscheiden ist; ein Bot, der Besitzer wird, andere Bots hinzufügt oder die Verschlüsselung eines Funkkanals abschaltet; ein Zugangsgeheimnis im Klartext auf dem Server oder in einer Adresse (E-BOTS).
- Bild, das dem Funk Bandbreite wegnimmt; eine Freigabe, die läuft, ohne dass der Freigebende es dauerhaft sieht, oder die von selbst wieder anläuft; H.264 (und damit auch HEVC, das schon der Entwurf mit „nie“ führt) in der Bildschirmfreigabe (E-BILD).
- Eine Aufnahme-Sperre, die nur die App zeigt; ein Weg, auf dem sich ein Mitglied selbst zu Moderations- oder Verwaltungsrechten verhilft; ein zweiter Weg zu einem Kanal neben der Sichtbarkeit (E-EINSTIEG).
- Eine Auswahl von Flüster-Empfängern nach Namen allein; ein wegklickbarer Betreiber-Hinweis (CLAUDE; REVIEW „feste Regel dagegen“).

## 6. Offene Entscheidungen

Was noch auf Torsten wartet, aus allen Quellen zusammengetragen.

**Aus der Anforderungsliste („Offen aus früheren Teilen“)**

1. **SUB-07:** Rechte und Versionsbindung der GitHub-Workflows (Build-Jobs nur lesend, ein Release-Job). Geplant, braucht einen Test-Tag (P-SEC).
2. **SUB-02, Folgepunkt:** Herkunftsnachweise (Attestations) für Installer; braucht einen Release-Lauf und `gh` auf dem Deploy-Host (P-SEC R5).
3. **e2e-Skripte in der CI:** `e2e/singularity.sh`, `e2e/whisper.sh` und `e2e/text.sh` gehören nicht zu `test-all.sh`.
4. **KLIPY-Produktivzugang:** Der Schlüssel läuft im Testmodus (100 Anfragen je Stunde). Dazu gehört: KLIPY bittet, Treffer nicht zu filtern, die App zeigt aber nur reine GIF-Einträge und nie Werbung; es wird keine `customer_id` gesendet (P4, Nachtrag 4c).
5. **Messung zum Bündeln von Funk-Paketen** ist zurückgestellt (`Enhancements.md`).

**Prüfungen am Bildschirm, die nur Torsten machen kann**

6. Text, Dateien, Suche, Linkvorschau, GIF-Suche, Moderation, Serverpasswort, Ziehen und Ablegen, Chat-Knopf, Sichtbarkeits-Dialog: „Nichts davon hat bisher jemand laufen sehen“ (REG). Die Checkliste im REVIEW nennt 18 Punkte.
7. Sendesperre „Nur E2E senden“ nach echter Unterbrechung (WLAN 20 Sekunden aus): Fragt die Leiste danach wieder? (P-SEC)
8. Die Prüfliste von Teil 3 zu dritt (P3, Task 16 Schritt 4).

**In Entwürfen als Vorschlag gebaut, nie ausdrücklich bestätigt**

9. Teil 4: Schreib- und Anhangsrecht ab Werk für „Mitglied“; Dateigrenzen 25 MB und 10 GB; Dateien nur für Mitglieder mit Sicht auf den Kanal; Aufbewahrung bis zum Löschen (E4, Entscheidungen 2, 3, 5, 7).
10. Sichtbarkeit: „nur sehen“, „Kanal schlägt Kategorie“, „Mitgliederliste bleibt für alle gleich“ (E-SICHT: „von mir so gesetzt, bis du widersprichst“).
11. Bildschirm: Zusehen nur auf Klick; Bild zunächst nur über UDP; kein Wiederanlauf nach Abbruch; subraum nimmt die eigenen Fenster von der Aufnahme aus (E-BILD: „von mir gesetzt, bis du widersprichst“).

**Fragen, die ein Entwurf oder Plan noch beantworten muss**

12. Bots: wie ein Token ausgestellt, gespeichert, gedreht und widerrufen wird; wie die zweite Schnittstelle dieselben Grenzen je Adresse bekommt (E-BOTS „Entschieden“). Ob sendende Bots im Funk später einen eigenen Entwurf bekommen, ist nach „jetzt gar nicht“ offen.
13. Einstieg: wer den Nachweis der Zustimmung einsehen darf, wie lange er bleibt; der Hinweis in der Datenschutzerklärung des Betreibers (E-EINSTIEG „Entschieden“ 8).
14. Bildschirm: die Ergebnisse der Versuche und der Messung entscheiden, welche Stufen zugesagt werden. Die Rechtsfrage zu Codecs aus der Entwurfsfrage 3 („musst du klären“) bezog sich auf H.264 und ist mit VP9/AV1 neu zu stellen.
15. Bedienbarkeit: Für ANF-SICHT-13 ist der Protokollschritt zu entwerfen.

**Größere Fragen ohne Eintrag in der Anforderungsliste**

16. „Strenger Kanalmodus“: Im E2E-Kanal bleibt die Belegung vom Server verwaltet; ein geänderter Fingerabdruck sperrt nur das Flüstern. P-SEC nennt das „a product decision for the user“.
17. Store-Richtlinie: ob Melden und Blockieren Pflicht sind, wenn die App Inhalte fremder Server zeigt (DACH „Offene Prüfpunkte“; ANF-ROL-13). Dazu Datenschutzerklärung und Store-Text (E4 „Betrieb und Doku“).
18. Rückkehr ausgetretener Identitäten („eigenes Thema für Teil 6“, E1).
19. Föderation: Entwurf fehlt; ob Forum-Kanäle teilbar sind (DACH).
20. „Singularity Cloud“ (`plans/2026-12-23-singularity-cloud.md`, nicht eingecheckt): Status „Vorschlag zur Entscheidung“, steht nicht in der Anforderungsliste und ist deshalb hier keine Anforderung.
21. Vorschläge des REVIEW, die ein Protokoll bräuchten und laut REVIEW „als neue Einträge“ in die Liste gehören: Einladungen mit Notiz, getrennte Fehlercodes statt eines `limit`, Bann auf Zeit.

## 7. Widersprüche zwischen den Quellen

Nicht aufgelöst; die Liste ist für Torsten und die Koordination. Je Punkt beide Stellen.

**Entscheidungen gegen ältere Entscheidungen**

1. **`#` und „wie Discord“.** DACH „Aussehen“ (Torsten, 2026-12-21) und E1 Anti-Ziel: „Darf nicht wie Discord aussehen … kein `#`, keine Sprechblasen“; P4 wiederholt es als Vorgabe. Dagegen E-SYM (Torsten, 2026-12-25): Textkanäle mit `#`, Foren mit zwei Sprechblasen als Zeichen; und REG B11: Mitgliederspalte „wie bei Discord auch“.
2. **Flüsterliste gemischt oder nicht.** E3 Ziel 1: „Eine Liste enthält Kanäle und/oder einzelne Personen“; CHANGELOG „Flüstern“: „jede mit Kanälen und Personen“; BETR: „jede mit höchstens 32 Kanälen und 64 Personen“. Dagegen CLAUDE und CHANGELOG „Flüsterlisten haben einen Modus“: entweder Gruppe oder Raum, nie beides.
3. **GIF-Suche.** E4 Abschnitt „Entscheidungen“ Punkt 4 und mehrere Absätze unter „GIFs“: Suche über den eigenen Server, Betreiber-Schlüssel bleibt dort. Dagegen E4 „Geändert am 2026-12-24“, P4 und CLAUDE: Suche im Client direkt bei KLIPY, der Schlüssel geht an jedes angemeldete Mitglied. E4 Anti-Ziel („GIFs von außen“) steht unverändert daneben.
4. **Commander beim Kanalwechsel.** E3 „Verhalten“ und BETR: Der Status endet beim Verlassen oder Wechseln. CHANGELOG „Commander bleibt beim Kanalwechsel“: Er wird im neuen Kanal wieder genommen, sofern frei.
5. **Erwähnungen.** E4 Nicht-Ziel: „keine Erwähnungen mit Benachrichtigung“; E-BOTS und E-FORUM wiederholen das. Dagegen E-SYM „Entschieden“ 3: Erwähnungen mit Zähler und Benachrichtigung.
6. **Ausnahmen je Kanal.** DACH „Rechte“: Rollen mit „Ausnahmen pro Kategorie und pro Kanal“; E1 legt dafür `channel_overrides` an. Dagegen E-SICHT 3a und Schema 11: nur „sehen“, die Tabelle ist entfernt; CLAUDE: „Not built: rights per channel“.
7. **„420p“.** DACH Teil 8 und Torstens Wortlaut: ab 420p. E-BILD „Entschieden“ 4: kleinste Stufe 480.

**Entwurf gegen seinen eigenen Abschnitt „Entschieden“**

8. **E-FORUM:** Kopfzeile „Entwurf, nichts entschieden“ gegen 13 Entscheidungen darunter. Der Text beschreibt weiter den nachladenden Verlauf („die 50 vor n“) statt Seiten; „Beitrag bearbeiten: Verfasser, sonst nie“ gegen Entscheidung 2; die Empfehlungen 6 und 7 am Ende (nur Platzhalter; Titel nie im Protokoll) gegen die Entscheidungen 7 und 8. Der Entwurf zählt die Abweichungen selbst auf.
9. **E-BILD:** Kopfzeile „Entwurf zur Entscheidung … Die zehn Fragen … müssen beantwortet sein“ gegen die Antworten darunter. Abschnitt 4 und Frage 3 empfehlen H.264, entschieden ist VP9/AV1 ohne H.264. Abschnitt 7: „erster Schritt eine je Kanal“, `SCREEN_PER_CHANNEL` Vorgabe 1, und „kein Zahlenwert je Rolle“ gegen „mehrere Teilende von Anfang an“ und „höchste Stufe je Rolle“. Abschnitt 8 Schritt 2: nur Windows teilt, gegen „alle drei Desktop-Systeme“. Der Entwurf kennt nur eine Ebene der Grenze, entschieden sind zwei.
10. **E-BOTS:** Kopfzeile „nichts entschieden“. Der ganze Entwurf beschreibt Modell A (Bot als Mitglied); Nicht-Ziel „Keine zweite Schnittstelle neben dem WebSocket (kein HTTP-API …)“ gegen Entscheidung 1; „Suche: nein“ gegen Entscheidung 6; die Bibliothek `sg-bot` und die Identitätsdatei des Bots entfallen mit dem Token-Modell. Außerdem: DACH führt „Konten mit E-Mail/Passwort“ als Anti-Ziel, und der Entwurf nennt ein Token je Bot „dasselbe in klein“. Der Entwurf benutzt „B1“ bis „B5“ für seine eigenen Lieferungen; in der Anforderungsliste bedeuten dieselben Kürzel anderes.
11. **E-EINSTIEG:** Kopfzeile „nichts entschieden“ und „In der Anforderungsliste … steht diese Anforderung noch nicht“ gegen REG B9. „Der Nachweis“: wird gelöscht, wenn die Mitgliedschaft endet, gegen Entscheidung 8 (bleibt, auch nach Kick und Bann). „Fragen anlegen … wer `MANAGE_SERVER` hält“, Marke mit `MANAGE_ROLES`, „kein neues Recht“ gegen Entscheidung 6 (eigenes Recht). „Wer sieht was“ legt die Einsicht in den Nachweis fest, die Entscheidung 8 als „zu klären im Plan“ führt. REG führt B9 trotzdem als „Plan fehlt“, nicht als „Entwurf umzuarbeiten“.
12. **E-SICHT:** Der Schluss „Offen bleibt eine kleinere Frage: Sollen Admins …“ gegen den Nachtrag weiter oben, der sie beantwortet; REG B1 nennt die Frage ebenfalls noch offen.

**Entwurf oder Plan gegen den Code**

13. **`SEE_CHANNEL`.** E-SICHT „Regel in einem Satz“: ohne das Recht „sieht man gar nichts, wie heute“; E-EINSTIEG baut seine Sperre darauf („Ohne `SEE_CHANNEL` sieht man gar nichts … Das hängt an B1“). P-SICHT Task 2: „`SEE_CHANNEL` is untouched: as before it gates text and the text heads, not the tree.“
14. **Wer Zugang hat.** E-SICHT Nachtrag und REG B11: Wer einen eingeschränkten Kanal sieht, sieht, wer sonst Zugang hat. Gebaut und in BETR beschrieben: „Nur sie [die Verwalter] erfahren auch, wer auf der Liste eines Kanals steht.“ (Als ANF-SICHT-13 offen geführt.)
15. **Sichtbarkeit, Einzelheiten.** E-SICHT Tabelle: wer in einem versteckten Kanal steht, erscheint als „nicht im Funk“ (so auch der Plan: `None` an alle, die den neuen Kanal nicht sehen). Gebaut (P-SICHT Task 3): `None` nur an die, die das Mitglied vorher gesehen haben. E-SICHT: Führungskreis „nur sichtbare Kanäle“; gebaut: zwei Commander erreichen sich nur, wenn jeder den Kanal des anderen sieht.
16. **Dateien.** E4: „stückweise, damit große Dateien nicht im Speicher stehen“. P4 Nachtrag 4b und CLAUDE: Eine Datei steht ganz im Speicher (daher höchstens 512 MB, vier Übertragungen zugleich).
17. **Linkvorschau.** E4: Bild bis 2 MB, auf dem Server auf höchstens 320 Pixel verkleinert, Original nie an Clients; Ergebnis 24 Stunden zwischengespeichert; begrenzte Abrufe je Mitglied und Minute. P4 Nachtrag 4c: Bild bis 1 MB unverändert durchgereicht, kein Zwischenspeicher, keine eigene Grenze (nur die Nachrichtenrate).
18. **Suche.** E4: Volltextsuche. P4: Teilwortsuche über die neuesten 20 000 Nachrichten, ohne Index („to be revisited with real volumes“).
19. **GIF-Einstellung.** E4: Einstellung „GIFs automatisch abspielen“. P4: nicht gebaut, hochgeladene GIFs laufen immer; es gibt nur den Schalter „GIFs von KLIPY laden“.
20. **Peer-Listen.** E2: „Listen, die größer als ein WebSocket-Frame würden, werden gestückelt.“ P2 und CLAUDE: Listen vom Server an den Client werden nicht gestückelt (rund 170 KB bei 100 Leuten, hingenommen).
21. **Pläne 1 und 2 ohne Haken.** P1 (69 Kästchen) und P2 (83 Kästchen) haben kein einziges abgehakt, obwohl beide Teile laut E2 und E3 auf `main` sind und der Server damit auf LXC 115 lief.
22. **P4, innere Widersprüche.** Der Nachtrag vom 2026-12-25 (Moderation 2) sagt „Not rolled out“; die Notiz direkt darunter meldet den Rollout und trägt das Datum 2026-12-24, 23:33 UTC, also vor dem Datum des Nachtrags. Tasks 7 und 8 haben offene Kästchen (App-Build, volle e2e-Läufe), während spätere Nachträge darauf aufbauen. P-SEC R9 sagt oben „Done … at the UI level, not in the core“, die Nachprüfung im selben Dokument verlegt die Sperre in den Kern.

**Doku gegen den Code**

23. **„Text gibt es noch nicht“.** CLAUDE (Beschreibung von `server/singularity`: „parts 1-2 … no text yet“), CHANGELOG (Eintrag „Server-Modus (experimentell)“), BETR („Bekannte Grenzen“) und `README.md` gegen Text, Dateien, Suche und Vorschau im Code und in denselben Dateien weiter oben. REG B10 führt das Aufräumen.
24. **„Bis die Rollen kommen“.** BETR („Bis die Rollen kommen (Teil 6), ist das nur der Besitzer“; „Bis es eine Rollenverwaltung gibt, hat diese drei nur der Besitzer“) und CHANGELOG („bis zu den Rollen: nur der Besitzer“) gegen die Rollenverwaltung seit Protokoll 9. Ebenso E3: „Bis Teil 6 bleiben die Rechte beim Besitzer.“
25. **Fremde Nachrichten löschen.** CHANGELOG „Textkanäle“ und BETR (Update Teil 4a): „Besitzer“ löschen fremde Nachrichten. Code: wer das Recht „Nachrichten anderer löschen“ hat, ab Werk auch Admin und Moderator.
26. **Protokollnummer der Rollen.** BETR: „Update (Rollen und Moderation): Protokoll 10, Schema 9“. P4: Rollen und Moderation sind Protokoll 9; Protokoll 10 ist das Serverpasswort.
27. **KLIPY-Adressen.** BETR nennt `api.klipy.com` und `static.klipy.com`; CLAUDE nennt `static[12].klipy.com` und „exactly those four hosts“; die CSP erlaubt `api`, `static`, `static1` und `static2`.
28. **Anforderungsliste.** Der Abschnitt „Vorgeschlagene Reihenfolge“ führt A1 und B1 noch als erste Schritte, beide sind laut Tabelle darüber fertig bzw. gebaut. B2 und B3: „Plan folgt, wenn B1 im Branch ist“; B1 ist im Branch.

## 8. Nicht belegt

Dinge, die naheliegen, die aber keine Quelle als Anforderung nennt. Sie sind hier keine Anforderungen; wer sie will, trägt sie in die Anforderungsliste ein.

- Benachrichtigungen des Betriebssystems für neue Nachrichten (E-FORUM schließt sie für das Forum aus; für Erwähnungen ist „eine Benachrichtigung“ entschieden, ohne zu sagen, welcher Art).
- Fortschritt und Abbruch beim Hochladen von Dateien (nur ein Vorschlag im REVIEW).
- Ein langsamer Hash für das Serverpasswort (P4 nennt SHA-256 als „known limit“, verlangt nichts).
- Trennen bereits verbundener Mitglieder hinter einer frisch gesperrten Adresse (CLAUDE: „Not built“).
- Ein Speicherkontingent je Mitglied für Dateien (E4: „Keine Grenze je Mitglied in Teil 4“).
- Prüfung hochgeladener Dateien auf Schadsoftware (E4 „Bekannte Grenzen“: tut der Server nicht).
- Ein Weg zurück nach vergessener Passphrase, Flüsterlisten auf ein zweites Gerät bringen (Vorschläge im REVIEW).
- Veröffentlichung eines Server-Images in einer Registry (E1 verschiebt die „Pipeline (Registry, Tags)“ auf Teil 2; kein späterer Plan greift sie auf).
- Wann und unter welchen Bedingungen der Server-Modus das Schild „experimentell“ verliert und in einem Release beworben wird.

## 9. Was sich nicht klären ließ

- **UDP auf dem Testserver.** P3 (2026-12-23): UDP 8443 kommt vor dem Host nicht an; bis der Port dort offen ist, läuft jeder Client des Testservers über den Rückfall. Ob das inzwischen behoben ist, steht in keiner Quelle.
- **Wer die Oberfläche der Teile 1 und 2 gesehen hat.** Die Pläne haken nichts ab. Belegt ist nur, dass Torsten am 2026-12-23 Funk, Flüstern und Führungskreis in der Mac-App benutzt hat.
- **Stand der Prüfung von B1.** Die Commits sind im Branch; ob sie wie bei Moderation 2 gegengelesen und auf dem zusammengeführten Stand neu geprüft wurden, sagt weder REG („Stand von Prüfung und Rollout steht im Plan“) noch P-SICHT.
- **Ob B11-Punkte schon teilweise im Code stehen**, habe ich nicht Zeile für Zeile geprüft; die Quellen führen alle als „Plan fehlt“.
- **Welche Anforderung gerade ein anderer Agent baut**, steht in keiner Datei; der Zustand `im Bau` ist deshalb nirgends vergeben.
