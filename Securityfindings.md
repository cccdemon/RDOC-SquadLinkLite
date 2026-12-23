# RDOC-Subraum | Architektur- und Sicherheitsreview

22.12.2026 · Branch `feat/singularity-fluestern` · Beginn `e55d367`, Singularity-Nachprüfung bis `a48dc6d`. Parallel entstanden weitere Commits. Die Testläufe verwendeten den jeweiligen Arbeitsbaum.

## Singularity | Freigabe zurückstellen

Geprüft wurden der Dachentwurf und die drei Spezifikationen unter `docs/superpowers/specs/` sowie die zugehörigen Implementierungspläne unter `docs/superpowers/plans/`. Die Kurzbezeichnungen Fundament, Funk und Flüstern beziehen sich auf die Dateien mit den Nummern 1, 2 und 3. Die folgenden Punkte unterscheiden beobachtetes Verhalten, bewusst gewählte Grenzen und offene Anforderungen.

### SG-01 | Freigabeblocker | Protokoll 3 und Client sind nicht kompatibel

Der Flüsterplan definiert ab Zeile 131 neue Zielnachrichten. `crates/singularity-protocol/src/lib.rs:11` meldet bereits Version 3. Blocklisten sind pro Mitglied gespeichert (`server/singularity/src/store.rs:197`, Zeile 317), der Voice-Hub enthält Commander-Status (`server/singularity/src/voice.rs:84`). In `server/singularity/src/ws.rs:918` beschränkt sich die Schlüsselanforderung noch auf das Kanalziel. Der Client-Build scheitert mit E0027, E0308 und E0063 in `apps/singularity-client/src/voice/core.rs:331`, Zeilen 332, 381 und 426 sowie `apps/singularity-client/src/voice/keys.rs:909`. Das ist ein belegter Integrationsfehler im Entwicklungszweig. Eine Offenlegung von Audio ist damit nicht nachgewiesen.

- [x] Die Umstellung einschließlich Testhilfen abschließen. Unbekannte oder nicht unterstützte Ziele ablehnen. Prüfen, dass ein ungültiges oder leeres Flüsterziel bei gedrückter Taste stumm bleibt und niemals in den normalen Funkkanal wechselt.
- [x] Alle drei Pakete gemeinsam mit `cargo test --locked -p singularity-protocol -p subraum-singularity -p singularity-client` prüfen. Danach den in der Flüsterspezifikation ab Zeile 511 geforderten Zwei-Kanal-Test für UDP und WebSocket ergänzen und ausführen. Standardfunk, E2E-Funk, direkte Ansprache, Durchsage und Commander getrennt abnehmen.

**Stand 22.12.2026:** --partial

**Stand 23.12.2026:** Geschlossen bis auf einen Rest. Client, Shell und Oberfläche sprechen Protokoll 3 und können flüstern; der Dreier-Lauf ist grün (46 + 267 + 4 + 269 + 24). Ein ungültiges, unbekanntes oder leeres Flüsterziel bleibt bei gedrückter Taste stumm und wechselt nie in den Kanal: im Server (`frame_to_an_unknown_or_empty_slot_is_dropped`), im Sprachkern (`nothing_is_sealed_for_an_empty_target`), im Treiber (`an_item_with_a_bad_slot_is_dropped`) und in der Shell (`leaving_clears_the_transmit_slot`, `an_interrupted_session_cannot_open_any_slot`). Der Mehr-Kanal-Test `e2e/whisper.sh` läuft mit Server und bis zu fünf Mitgliedern in getrennten Containern über UDP und über den WebSocket-Ausweichweg: 72 Prüfungen grün, darunter Standardfunk, direkte Ansprache, Durchsage und Commander je für sich. Seit dem zweiten Lauf am 23.12. gehört auch E2E-Funk im Kanal dazu (80 Prüfungen grün): ein verschlüsselter Kanal für sich, und ein Flüstern aus ihm heraus, das der Kanal selbst nicht hört. **Rest:** `e2e/singularity.sh` und `e2e/test-all.sh` sind auf dem Notebook nicht gelaufen (sie brauchen das große Test-Image).

### SG-02 | Hoch bei geteiltem Logzugriff | Besitzer-Code im Dienstprotokoll

Fundament-Spezifikation Zeile 120 und `deploy/singularity/README.md:50` sehen Logausgabe vor. `server/singularity/src/main.rs:143` schreibt den Einmalcode auf Info-Ebene. Bis zur Einlösung oder Ersetzung haben Logleser damit Zugriff auf den Berechtigungsnachweis. Zur Einlösung ist eine angemeldete Sitzung erforderlich (`server/singularity/src/ws.rs:868`). Der separat gespeicherte Hash schützt die Logkopie nicht. Betroffen ist insbesondere der erste Start mit zentraler Logweiterleitung.

- [x] Den vorhandenen lokalen Befehl `owner-code` als expliziten administrativen Ausgabekanal verwenden. Startprotokoll, Betriebsanleitung und E2E-Skript gemeinsam ändern.
- [x] Bei Erststart und Neustart ohne Besitzer darf kein Code im regulären Log erscheinen. Einlösung, Ersetzung und einmalige Gültigkeit automatisiert prüfen.

**Stand 22.12.2026:** Behoben. Der Server erzeugt beim Start keinen Code mehr und schreibt nie einen ins Log, nur den Hinweis auf `subraum-singularity owner-code`. Ein abgeholter Code übersteht jetzt einen Neustart (vorher ersetzte ihn jeder Start ohne Besitzer). Test `a_start_mints_no_owner_code_and_keeps_a_fetched_one` (Abholen, Neustart, Einlösen, zweite Einlösung abgelehnt); Betriebsanleitung und `e2e/singularity.sh` umgestellt. Das E2E-Skript ist auf dem Notebook nicht gelaufen (braucht den Client-Build, siehe SG-01).

### SG-03 | Hoch bei vertraulichen Durchsagen | Empfängeranzeige und Freigabe

Der Flüsterentwurf behandelt unerwartete Empfänger durch Markierung (Zeilen 507–508). Der Plan sieht eine vorzeitige Verteilung vor (Zeile 371) und verarbeitet die Abweichung erst in der Anzeige (Zeilen 459 und 473). Damit ist die Anzeige als Warnung konzipiert. Sie liefert keine Entscheidung des Senders vor der Freigabe. Die Spezifikation nennt die Abhängigkeit von der serverseitigen Mitgliedschaft selbst ab Zeile 527. Dieser Punkt betrifft die Planung.

- [x] Als Freigaberegel festlegen, dass der Client lokal nicht erklärbare Empfänger bis zur Klärung ausschließt. Bei reinen Personenlisten dürfen nur die ausdrücklich gewählten Identitäten teilnehmen. Bei dynamischen Kanälen und Commander-Gruppen die Abhängigkeit vom Server sichtbar machen.
- [x] Den vorgesehenen Test `an_injected_recipient_shows_in_the_target_event` um eine Prüfung der tatsächlich freigegebenen Empfänger erweitern. Änderungen der Liste, Kanalwechsel und Neuverbindung mit ausstehender Aktualisierung abdecken.

**Stand 23.12.2026:** Umgesetzt im Sprachkern. Ein vom Server genannter Empfänger bekommt nur dann einen Schlüssel, wenn die eigene Liste ihn erklärt: direkt nur als gelistete Person, Durchsage nur, wenn die Kanalliste ihn in einem gelisteten Kanal zeigt, Führungskreis nur als Commander der eigenen Kategorie. Alle anderen werden zurückgehalten, mit Grund angezeigt und bei jeder Zustandsänderung neu geprüft; vor dem ersten Snapshot nach einer (Wieder-)Verbindung wird niemand freigegeben. Reine Personenlisten erreichen damit nur die gewählten Identitäten. Bei Kanälen und beim Führungskreis sagt der Editor: „Wer in einem Kanal ist und wer Commander ist, bestimmt der Server.“ Tests: `an_injected_recipient_shows_in_the_target_event` (prüft auch, dass keine Schlüsselnachricht entsteht), `a_person_list_keys_only_the_chosen`, `held_back_recipient_is_released_when_it_becomes_explainable` (Listenänderung, Kanalwechsel), `nobody_is_keyed_before_the_snapshot`.

### SG-04 | Mittel | Reichweite der Identitätsprüfung und der E2E-Anzeige

Der Dachentwurf ab Zeile 75 und der Flüsterplan Zeile 21 formulieren den Schutz absolut. Die Funk-Spezifikation ab Zeile 287 und die Flüster-Spezifikation ab Zeile 527 setzen dagegen eine vertrauenswürdige Zuordnung der Teilnehmer voraus. `apps/singularity-client/src/manager.rs:272` hält die zuerst gesehenen Mitgliedsschlüssel pro Verbindung fest. Beim neuen Snapshot wird die Zuordnung geleert und neu aufgebaut (Zeile 1364). `apps/companion/src/singularity/MemberList.tsx:36` zeigt Fingerabdrücke. Die Zertifikatsprüfung in `apps/singularity-client/src/conn.rs:138` betrifft den Server. Sie bestätigt nicht die persönliche Identität jedes Mitglieds.

- [x] Nutzertexte und Freigabetests in `apps/companion/src/lib/singularity.test.ts:572` und Zeile 732 angleichen. Empfohlener Hinweis „E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten.“ Für sensible Kontakte eine explizite, lokal gespeicherte Bestätigung pro Server und Mitglied anbieten.
- [x] Bei einem neu verbundenen, zuvor bestätigten Kontakt muss ein geänderter Fingerabdruck vor erneuter Freigabe sichtbar sein. Unbekannt, bestätigt und geändert unterscheiden.

**Stand 23.12.2026:** Umgesetzt, in der laufenden App noch nicht ausprobiert.
- **Texte:** Der Hinweis zum verschlüsselten Modus und die Fußzeile sagen jetzt „E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten.“ (`E2E_SCOPE`, Tests in `singularity.test.ts` angeglichen). Für das Flüstern gilt der feste Satz „Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert.“
- **Bestätigung je Server und Mitglied:** Rechtsklick auf ein Mitglied → „Fingerabdruck bestätigen“. Die App speichert den bestätigten Fingerabdruck lokal (`sa.sg.confirmed.<serverId>`) und unterscheidet unbekannt, bestätigt (Marke „BESTÄTIGT“) und geändert (Marke „GEÄNDERT“). Ein geändertes Mitglied – auch nach einer Neuverbindung, bei der der Server andere Schlüssel für dieselbe ID zeigt – bekommt vom Sprachkern keinen Flüster-Schlüssel mehr, wird im Listen-Editor mit „nicht freigegeben: Fingerabdruck hat sich seit deiner Bestätigung geändert“ gezeigt und erst nach erneuter Bestätigung wieder freigegeben. Solange der aktuelle Fingerabdruck noch nicht berechnet ist, gilt ein bestätigtes Mitglied vorsorglich als nicht freigegeben. Tests: `a_contact_whose_confirmed_identity_changed_is_held_back` (Sprachkern), der Abschnitt dazu in `block_round_trips_into_the_snapshot_and_the_core` (Manager, echter Server) und „confirmed contacts“ (Frontend).
- **Grenze:** Die Sperre gilt für Flüster-Schlüssel. Im verschlüsselten Kanal-Funk bekommt weiterhin jeder im Kanal den Kanalschlüssel; dort bleibt es bei der Marke in der Mitgliederliste.

### SG-05 | Mittel | Moduswechsel und Entzug zeitlich präzisieren

Der Funkentwurf ab Zeile 141 fordert eine sichtbare Meldung. `apps/singularity-client/src/voice/core.rs:308` verarbeitet den angekündigten Moduswechsel, Zeile 622 gibt ein Ereignis aus. Der Test ab Zeile 1269 grenzt eine bloße Kanalaktualisierung ab. Der Dialog in `apps/companion/src/singularity/ChannelTree.tsx:317` richtet sich an die umschaltende Person. Für andere Teilnehmer ist eine Meldung keine Zustimmung zum Senden im Standardmodus.

Weiterhin unterscheiden sich die Zeitpunkte für die serverseitige Entfernung und die Erneuerung im Client. Funk bündelt Wechsel zwei Sekunden lang (`apps/singularity-client/src/voice/core.rs:29`, Zeile 597). Der Flüsterplan Zeile 371 sieht fünf Sekunden vor, die Spezifikation Zeilen 282 und 394–397 unterscheidet sofortige Mengenänderung und gebündelte Erneuerung. Dieser Unterschied ist kein Beleg für weitere Zustellung.

- [x] Einen optionalen Modus „Nur E2E“ festlegen. Bei Wechsel zum Standardmodus laufendes Senden stoppen und erst nach bewusster Zustimmung wieder zulassen. Auch gehaltene Sprechtasten, Wiederverbindung und die WebSocket-Ausweichverbindung testen.
- [x] Abnahmekriterien für Austritt, Blockieren und Rechteentzug separat definieren. Sofortige Entfernung aus der Zustellung und abgeschlossene Aktualisierung getrennt beobachten. Bei strenger Vertraulichkeit das betroffene Ziel bis zum Abschluss pausieren. Tests mit kontrollierter Uhr und mehreren aufeinanderfolgenden Austritten ergänzen.

## Verschlüsselungsmodell

| Bereich | Schutz und Grenze | Codebeleg |
|---|---|---|
| Fundament | TLS mit Vertrauenskette oder bestätigtem Zertifikat. Lokaler Tresor und Mitgliedsidentität haben eigene Aufgaben. | `apps/singularity-client/src/conn.rs:138`, `apps/singularity-client/src/vault.rs:199` |
| Standardfunk | Der Server ist am Sprachinhalt beteiligt. Eine verschlüsselte Transportstrecke allein bietet hier keine E2E-Zusage. | `apps/companion/src/singularity/ChannelTree.tsx:317` |
| E2E-Funk | Sprecher verteilen Schlüssel an die Kanalteilnehmer. Die Teilnehmerzuordnung und der angezeigte Modus bleiben relevant. Metadaten bleiben serverseitig sichtbar. | `apps/singularity-client/src/voice/core.rs:614`, `apps/singularity-client/src/voice/driver.rs:909` |
| Flüstern | Der Plan fordert E2E für alle Flüsterziele unabhängig vom Kanalmodus. Direktblockaden gelten laut Spezifikation Zeile 249 nur für direkte Ansprache. Der betriebsfähige Gesamtpfad wurde nicht nachgewiesen. | `crates/singularity-protocol/src/lib.rs:276`, `server/singularity/src/ws.rs:918` |

Im Quelltext lehnt `apps/singularity-client/src/voice/keys.rs:458` im E2E-Modus neue Servergeheimnisse ab. Zeile 657 verwirft beim Wechsel die aktiven und ausstehenden Sendeschlüssel. Für bereits unterwegs befindliche Pakete gibt es eine begrenzte Übergangszeit auf der Empfangsseite. Diese Beobachtung ist statisch, da der Client-Build scheiterte.

Die Bewertung umfasst Vertrauensannahmen, Berechtigungen, Lebenszyklus und funktionale Tests. Sie ist kein kryptografischer Sicherheitsbeweis.

**Empfehlung zur Freigabe.** Vor dem nächsten öffentlichen Installer die Herkunftsprüfung absichern. Vor einem eigenen TURN-Betrieb die Secret-Verwaltung ändern. Die Prioritäten richten sich nach dem jeweils eingesetzten Betriebsmodell. Es liegt kein Nachweis eines abgeflossenen Schlüssels vor.

## Arbeitsaufträge für Claude Code

Alle Punkte sind offen. Pro ID die genannten Randbedingungen prüfen, einen Regressionstest ergänzen und das Ergebnis beim Schließen vermerken. Die Belege beziehen sich auf den oben genannten Commit.

**Stand 23.12.2026:** Beide Punkte umgesetzt, mit einer Einschränkung.
- „Nur E2E senden“ gibt es jetzt als Schalter je Server in der Funk-Leiste. Ist er an und meldet der Sprachkern für den eigenen Kanal nicht den verschlüsselten Modus (Standard, Moduswechsel dorthin, oder noch unbekannt beim Beitreten und nach einer Unterbrechung), sendet die App nicht in den Kanal: Gehaltene und eingerastete Sprechtasten stoppen sofort, der Sprechen-Knopf ist gesperrt, und erst „In diesem Kanal trotzdem senden“ gibt genau diesen Kanal wieder frei (bis zum Neustart der App). Flüstern ist davon nicht betroffen, es ist immer Ende-zu-Ende. Der Übertragungsweg (UDP oder WebSocket) spielt keine Rolle. Tests: `standardBlocked` (Beitritt, Moduswechsel, Unterbrechung und Wiederverbindung, anderer Kanal) und `transmitTarget` mit gesperrtem Kanal (gehalten, eingerastet, nach Ende eines Flüsterns). **Einschränkung:** Die Sperre sitzt in der Oberfläche der App, nicht im Sprachkern; der Kern nimmt das Servergeheimnis weiterhin an, damit man im Standard-Modus zuhören kann. Im laufenden Programm hat das noch niemand ausprobiert.
- Entfernen und Erneuern sind getrennt geprüft: Der Server stellt sofort nicht mehr zu (`whisper_frame_reaches_exactly_the_recipients`, `non_recipient_gets_no_frame`, `frame_to_an_unknown_or_empty_slot_is_dropped`); die Erneuerung läuft mit kontrollierter Uhr gebündelt 5 s nach dem ersten Austritt (`leaves_are_bundled_into_one_rotation`: zwei Austritte, eine Rotation, die Ausgetretenen öffnen danach nichts mehr, auch wenn der Server ihnen weiter Pakete gibt). Ein strenger Modus, der das Ziel bis zur abgeschlossenen Erneuerung pausiert, ist nicht gebaut: In den 5 Sekunden kann ein Ausgetretener nur dann noch mithören, wenn der Server ihm entgegen seiner eigenen Liste weiter zustellt.

### SUB-01 | Hoch bei eigenem TURN-Betrieb | Betriebsgeheimnisse im Build

`deploy/README.md:11` verlangt das Eintragen des gemeinsamen TURN-Secrets in die versionierte `deploy/turnserver.conf:8`. Im geprüften Stand steht dort ein Platzhalter. Zusätzlich entstehen unter `deploy/certs` private Schlüssel (`deploy/docker-compose.yml:21`). Beide Server übernehmen mit `COPY . .` den Kontext aus dem Projektstamm (`server/init/Dockerfile:9`, `server/singularity/Dockerfile:9`). Die Ausschlüsse in `.dockerignore` erfassen weder diese Konfiguration noch die Zertifikate. Nach lokaler Einrichtung können die Daten dadurch in Build-Stufen und Caches gelangen. Die finalen Images kopieren jeweils nur die Binärdatei aus der Build-Stufe.

- [x] Eine Vorlage versionieren, die echte Konfiguration außerhalb des Build-Kontexts erzeugen und nur zur Laufzeit einbinden. Den Start mit Platzhalter verhindern. Bei bestätigter Weitergabe betroffene Secrets rotieren.
- [x] Mit künstlichen Testdateien nachweisen, dass beide Builds ohne Betriebsdaten auskommen, keine Testgeheimnisse im Builder liegen und die Einrichtung keine versionierte Datei ändert. Siehe [Docker Build-Kontext](https://docs.docker.com/build/concepts/context/).

**Stand 22.12.2026:** Behoben, coturn-Teil ungetestet im Container. `deploy/turnserver.conf` ist jetzt eine Vorlage ohne Secret; `deploy/turn-entrypoint.sh` erzeugt die laufende Konfiguration im Container aus der `.env` (im Speicher, 0600), die Einrichtung ändert keine versionierte Datei mehr. Ein fehlendes, zu kurzes oder Platzhalter-Secret (`change-me…`) verhindert den Start – im Entrypoint und in `init-connection` (auch für `ROOM_AUTH_SECRET`). `.dockerignore` schließt Zertifikate, Schlüssel und lokale Konfiguration aus. Nachweise: `sh deploy/test-turn-entrypoint.sh` (offline) und `sh deploy/check-build-context.sh` (pflanzt Testgeheimnisse, schlägt ohne die neuen Regeln fehl, mit ihnen grün, Gegenprobe eingebaut); Test `a_placeholder_secret_refuses_to_start`. Nicht geprüft: der Start des echten coturn-Images mit dem neuen Entrypoint (TURN ist nicht ausgerollt, das Image liegt hier nicht vor). Es gab kein echtes Secret im Repository, also nichts zu rotieren.

### SUB-02 | Hoch bei öffentlicher Verteilung | Installer ohne verifizierte Herkunft

`deploy/pull-installer.sh:47` ignoriert Abruffehler der Prüfsummen. Bleibt die Liste leer, akzeptiert Zeile 101 auch neue Artefakte mit einem lokal berechneten Hash. Zeile 94 sucht nur den Hash in der Gesamtliste. Damit fehlt die Zuordnung zum konkreten Artefakt. Die Windows-Direktdownloads sind laut `.github/workflows/build-companion.yml:81` unsigniert. Ein Übertragungsfehler der Prüfsummen kann die vorgesehene Kontrolle abschalten. Prüfsummen aus derselben Quelle belegen allein auch keine unabhängige Herkunft.

- [ ] Release, Plattform, Dateiname und Digest in einem signierten Manifest oder über [Build-Attestierungen](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) prüfen. Erwartetes Repository und Workflow festlegen. Umbenennungen explizit abbilden.
- [ ] Offline mit Testdaten für fehlende, unvollständige, vertauschte und korrekte Einträge prüfen. Jeder Fehler muss die Veröffentlichung abbrechen und das bestehende Ziel unverändert lassen.

**Stand 22.12.2026:** --partial

### SUB-03 | Mittel | Lokaler Zugriff auf die Desktop-Steuerung

`apps/companion/src-tauri/src/control.rs:85` bindet an Loopback und erzeugt bei jedem Start ein neues Token. Zeile 201 schreibt es mit `std::fs::write` nach `control.json`. Die Lesbarkeit hängt von Verzeichnisrechten und Systemvorgaben ab. Bei zugänglichem Profilverzeichnis kann ein anderer lokaler Benutzer mit Leserechten Steuerbefehle wie PTT, Mikrofonumschaltung oder Trennen auslösen (Zeile 55). Der Plugin-Client liest diese Datei in `streamdeck-plugin/org.raumdock.subraum.sdPlugin/bin/plugin.js:38`.

- [x] Datei atomar mit restriktiven Rechten ersetzen, unter Unix 0600, unter Windows benutzerspezifische ACL prüfen. Das Muster in `apps/singularity-client/src/vault.rs:199` und die [Rust-Dokumentation](https://doc.rust-lang.org/std/os/unix/fs/trait.OpenOptionsExt.html) berücksichtigen.
- [x] Neuanlage und Ersatz einer zu offenen Datei testen. Das Plugin muss nach Neustart funktionieren und das alte Token abgelehnt werden.

**Stand 22.12.2026:** Behoben. `control.json` wird in eine nur für den Besitzer angelegte Datei (Unix 0600) geschrieben und per Umbenennen ersetzt; eine zu offene Datei eines älteren Builds wird ersetzt statt weiterbenutzt. Tests `discovery_file_is_private_also_when_it_replaces_an_open_one`, `the_token_of_an_earlier_start_is_refused`. Geprüft in einem Hilfs-Crate mit der Lock-Datei der App (22 Tests grün, clippy sauber), weil `src-tauri` auf diesem Zweig bis Aufgabe 12 des Flüster-Plans nicht baut; der Lauf im echten Crate und der Plugin-Test nach Neustart stehen damit noch aus. Windows: keine eigene ACL gesetzt – die Datei erbt die des Benutzerprofils; das ist dokumentiert, aber nicht auf Windows gemessen.

**Stand 23.12.2026:** Jetzt auch im echten Crate geprüft: `cargo test` in `apps/companion/src-tauri` nativ auf macOS, 112 Tests grün (die 22 der Steuer-API darunter), clippy sauber. Offen bleibt der Test mit dem echten Stream-Deck-Plugin nach einem Neustart der App.

### SUB-04 | Mittel | Unbegrenzte Warteschlange für Singularity-Steuernachrichten

`server/singularity/src/ws.rs:645` legt für jede angemeldete Verbindung einen unbegrenzten Kanal an. Antworten und Ereignisse aus `server/singularity/src/hub.rs:39` teilen sich diesen Pfad. Das Sendetimeout in `ws.rs:280` begrenzt einen einzelnen Schreibvorgang. Bei dauerhaft langsamer Abnahme kann der Rückstand trotzdem wachsen. Die Sprachwarteschlange ist separat begrenzt (`voice_udp.rs:93`). Siehe [Tokio zur Speichergrenze](https://docs.rs/tokio/latest/tokio/sync/mpsc/fn.unbounded_channel.html).

- [x] Pro Verbindung ein Budget festlegen. Bei Überlauf geordnet trennen und beim Wiederverbinden den Snapshot neu laden. Keine blockierenden Wartevorgänge unter der Hub-Sperre.
- [x] Mit einem künstlich langsamen Empfänger prüfen, dass der Rückstand begrenzt bleibt, andere Nutzer weiter Ereignisse erhalten und die Präsenz korrekt bereinigt wird.

**Stand 22.12.2026:** Behoben. Jede Verbindung hat jetzt ein Budget von 8192 wartenden Nachrichten (`hub::CONN_QUEUE_MAX`). Senden wartet nie (auch nicht unter der Hub-Sperre). Läuft die Schlange voll, wird die Verbindung markiert, von ihrer eigenen Aufgabe geschlossen und über den normalen Weg abgemeldet; der Client verbindet neu und bekommt einen frischen Snapshot. Tests: `a_full_queue_overflows_instead_of_growing`, `overflow_wakes_the_connection_task`, `a_connection_that_does_not_read_is_closed_and_the_others_go_on` (Rückstand begrenzt, andere erhalten weiter Ereignisse, Präsenz wird bereinigt).

### SUB-05 | Mittel, abhängig vom Zugangsmodell | Raumzugang nach Ablauf der Einladung

`server/init/src/sessions.rs:131` entfernt abgelaufene Einladungen. Der WebSocket-Beitritt in `server/init/src/main.rs:1138` prüft das Raumtoken über `server/init/src/auth.rs:54` unabhängig vom Einladungsspeicher. Ein bereits ausgegebenes Token bleibt bei unverändertem Servergeheimnis für denselben Raum gültig. Das betrifft zukünftige Beitritte, nicht den Zugriff auf frühere Nachrichten.

- [x] Festlegen, ob der Ablauf nur die Auflösung per PIN oder auch den erneuten Beitritt beschränken soll. Beide Zeiträume in der UI erklären. Bei zeitlich begrenztem Raumzugang die Berechtigung serverseitig beim Join prüfen. Dauerhafte Integrationsräume separat berücksichtigen.
- [x] Mit kontrollierter Uhr die PIN-Auflösung und den erneuten WebSocket-Beitritt vor und nach Ablauf sowie nach Neustart getrennt testen.

**Stand 22.12.2026:** Entschieden: Der Ablauf beschränkt nur die Auflösung von Link und PIN (solange jemand im Raum ist, 5 Minuten danach, höchstens 24 Stunden). Das Raumtoken läuft nicht ab; wer Raum und Token schon hat, kann wieder beitreten. Integrationsräume und angepinnte Direktlinks hängen daran. Der Zugang endet für alle, wenn `ROOM_AUTH_SECRET` wechselt. Die Oberfläche sagt das jetzt neben der PIN; im Code steht die Entscheidung an `auth::check`, Test `a_room_token_does_not_expire_and_is_bound_to_room_and_secret`. Die bestehenden Tests in `sessions.rs` decken den Ablauf der PIN-Auflösung ab. Ein Test des erneuten WebSocket-Beitritts nach Ablauf und nach Neustart fehlt noch; der Frontend-Build ist auf dem Notebook nicht gelaufen.

**Stand 23.12.2026:** Der Frontend-Build ist nachgeholt: `pnpm build` (Typprüfung und Build) und 208 Vitest-Tests grün.

**Stand 23.12.2026 (2):** Der fehlende Socket-Test ist da: `a_held_room_token_outlives_the_invite_and_a_restart` prüft die PIN-Auflösung und den WebSocket-Beitritt vor und nach Ablauf der Einladung, nach einem Neustart mit demselben Secret und mit einem anderen Secret. Der Signalisierungsserver steht bei 145 Tests.

### SUB-06 | Mittel, Topologie prüfen | Gemeinsames IP-Limit im Proxybetrieb

`server/init/src/main.rs:160` akzeptiert Weiterleitungsdaten ausschließlich von Loopback. `deploy/docker-compose.proxy.yml:39` bindet den Port am Host an Loopback. Im Container kann als Gegenstelle das Bridge-Gateway erscheinen. In diesem Fall teilen sich unabhängige Nutzer die Limits für Erstellung und Beitritt (Zeilen 367 und 392). Der tatsächlich sichtbare Peer wurde im Produktionsnetz nicht gemessen.

- [x] Die vorgesehene Proxykette in einem Testnetz nachstellen. Nur eindeutig konfigurierte Proxy-Peers zulassen und die übermittelte Adresse als IP validieren. Keine pauschale Freigabe privater Netze.
- [x] Zwei unabhängige Clients müssen getrennte Budgets erhalten. Bei direktem Zugriff dürfen Weiterleitungsheader die Zuordnung nicht ändern.

**Stand 22.12.2026:** --partial

**Stand 22.12.2026, Produktion:** Ausgerollt. Produktion läuft jetzt auf dem Zweig `hotfix/init-trusted-proxies` (`5a036fb`, aufgesetzt auf dem bisherigen Produktions-Commit, weiterhin Mesh-Protokoll 2 wie die veröffentlichte App 0.4.0), mit `TRUSTED_PROXIES=172.21.0.1` in `deploy/.env` (Sicherung daneben). Das Start-Log meldet den vertrauten Proxy, Startseite, `/get` und `/healthz` antworten. Der Host leitet Port 8090 über `docker-proxy` weiter, der Container sieht den Proxy also vom Bridge-Gateway. Nicht gemessen: getrennte Budgets mit zwei echten Clients gegen Produktion – ein solcher Test hätte bei einem Irrtum alle Nutzer fünf Minuten gesperrt; das Verhalten ist durch die Unit-Tests belegt. Wichtig für später: `main` spricht Protokoll 3 und darf erst mit einem passenden App-Release auf Produktion.

### SUB-07 | Mittel | Schreibrechte im Windows-Build

`.github/workflows/build-companion.yml:11` startet auch für Main und manuelle Builds. Die Jobs ab Zeilen 26, 141 und 211 erhalten jeweils `contents: write`. Damit verfügen auch reine Build-Schritte und eingebundene Actions über weitreichende Rechte. Mehrere Actions nutzen bewegliche Versionsreferenzen.

- [ ] Builds mit Leserechten ausführen, Veröffentlichung auf freigegebene Tags in einem separaten Job beschränken und Actions auf geprüfte Commit-IDs festlegen.
- [ ] Die effektiven Berechtigungen bei Main-, manuellen und Tag-Läufen prüfen. Ausschließlich der freigegebene Veröffentlichungsjob darf Releases schreiben.

### SUB-08 | Niedrig bis mittel | Ressourcen der lokalen Steuerverbindung

`apps/companion/src-tauri/src/control.rs:99` startet pro Verbindung eine Aufgabe. Ab Zeile 127 warten WebSocket-Aufbau und Anmeldung ohne eigene Frist. Die Anwendung prüft die Nachrichtengröße erst nach dem Empfang. Die drei Fehlversuche zählen ausschließlich Authentisierungsnachrichten. Das betrifft die lokale Schnittstelle.

- [x] Gleichzeitige Verbindungen begrenzen, eine gemeinsame Anmeldefrist und Frame- sowie Nachrichtenlimits im WebSocket-Decoder setzen. Ausgehende Warteschlangen begrenzen.
- [x] Tests für stille Verbindungen, abgelaufene Anmeldung, zu große Nachrichten und Wiederverbindung mit dem Plugin ergänzen.

**Stand 22.12.2026:** Behoben. Höchstens 16 gleichzeitige Verbindungen, eine gemeinsame Frist von 5 s für WebSocket-Aufbau und Anmeldung, Frame- und Nachrichtenlimit (4096 Bytes) schon im Decoder, begrenzte Ausgangsschlange (32) und Schreib-Timeout – ein Client, der nicht liest, wird getrennt. Tests: `a_silent_connection_is_closed_at_the_deadline`, `auth_after_the_deadline_comes_too_late`, `an_oversized_message_is_refused_before_and_after_auth`, `connections_over_the_cap_are_dropped_and_slots_come_back`, `a_client_that_does_not_read_is_dropped_not_queued_for`. Gleiche Einschränkung wie SUB-03: im Hilfs-Crate geprüft, Wiederverbindung mit dem echten Plugin noch nicht.

**Stand 23.12.2026:** Wie SUB-03: im echten Crate nativ auf macOS geprüft, 112 Tests grün, clippy sauber.

## Prüfrahmen

`bash e2e/test-all.sh` endete mit Exitcode 1. Im Rust-Workspace scheiterte ein Build-Schritt für `libc v0.2.186` mit ungeklärter Ursache. Tauri scheiterte an SG-01. Frontend-Build und Vitest (9 Testdateien) sowie Stream Deck einschließlich Test-Harness bestanden.

Statische Prüfung ausgewählter sicherheitsrelevanter Pfade in InitConnection, Singularity, Sprachtransport, Client-Speicher, React- und Tauri-Anbindung, Stream Deck, Deployment und Release-Pipeline. Vorhandene Schutzmaßnahmen umfassen Größenlimits beim Signalisieren, eine Zugangsschranke vor der Singularity-Anmeldung, Berechtigungsprüfungen gegen die Datenbank, eine Webview-CSP und einen eigenen unprivilegierten Benutzer im Singularity-Image.

Der separate Docker-Lauf mit `cargo test --locked -p singularity-protocol -p subraum-singularity --no-fail-fast` bestand mit 46 Protokolltests, 225 Serverbibliothekstests und 4 Tests der Server-CLI. Alle 59 lokalen Stream-Deck-Unit-Tests bestanden. Der gemeinsame Lauf einschließlich Singularity-Client scheiterte beim Kompilieren (SG-01). Der Singularity-E2E-Lauf wurde wegen dieses Buildfehlers nicht gestartet.

Keine Prüfung produktiver Systeme, keine plattformspezifischen Installer- oder Mikrofontests, kein vollständiger Abgleich mit aktuellen Abhängigkeitswarnungen und keine kryptografische Begutachtung. Die Ergebnisse sind keine pauschale Sicherheitsfreigabe.
