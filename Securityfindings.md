# RDOC-Subraum | Architektur- und Sicherheitsreview

22.12.2026 · Branch `feat/singularity-fluestern` · Stand `e55d367`

**Empfehlung zur Freigabe.** Vor dem nächsten öffentlichen Installer die Herkunftsprüfung absichern. Vor einem eigenen TURN-Betrieb die Secret-Verwaltung ändern. Die Prioritäten richten sich nach dem jeweils eingesetzten Betriebsmodell. Es liegt kein Nachweis eines abgeflossenen Schlüssels vor.

## Arbeitsaufträge für Claude Code

Alle Punkte sind offen. Pro ID die genannten Randbedingungen prüfen, einen Regressionstest ergänzen und das Ergebnis beim Schließen vermerken. Die Belege beziehen sich auf den oben genannten Commit.

### SUB-01 | Hoch bei eigenem TURN-Betrieb | Betriebsgeheimnisse im Build

`deploy/README.md:11` verlangt das Eintragen des gemeinsamen TURN-Secrets in die versionierte `deploy/turnserver.conf:8`. Im geprüften Stand steht dort ein Platzhalter. Zusätzlich entstehen unter `deploy/certs` private Schlüssel (`deploy/docker-compose.yml:21`). Beide Server übernehmen mit `COPY . .` den Kontext aus dem Projektstamm (`server/init/Dockerfile:9`, `server/singularity/Dockerfile:9`). Die Ausschlüsse in `.dockerignore` erfassen weder diese Konfiguration noch die Zertifikate. Nach lokaler Einrichtung können die Daten dadurch in Build-Stufen und Caches gelangen. Die finalen Images kopieren jeweils nur die Binärdatei aus der Build-Stufe.

- [ ] Eine Vorlage versionieren, die echte Konfiguration außerhalb des Build-Kontexts erzeugen und nur zur Laufzeit einbinden. Den Start mit Platzhalter verhindern. Bei bestätigter Weitergabe betroffene Secrets rotieren.
- [ ] Mit künstlichen Testdateien nachweisen, dass beide Builds ohne Betriebsdaten auskommen, keine Testgeheimnisse im Builder liegen und die Einrichtung keine versionierte Datei ändert. Siehe [Docker Build-Kontext](https://docs.docker.com/build/concepts/context/).

### SUB-02 | Hoch bei öffentlicher Verteilung | Installer ohne verifizierte Herkunft

`deploy/pull-installer.sh:47` ignoriert Abruffehler der Prüfsummen. Bleibt die Liste leer, akzeptiert Zeile 101 auch neue Artefakte mit einem lokal berechneten Hash. Zeile 94 sucht nur den Hash in der Gesamtliste. Damit fehlt die Zuordnung zum konkreten Artefakt. Die Windows-Direktdownloads sind laut `.github/workflows/build-companion.yml:81` unsigniert. Ein Übertragungsfehler der Prüfsummen kann die vorgesehene Kontrolle abschalten. Prüfsummen aus derselben Quelle belegen allein auch keine unabhängige Herkunft.

- [ ] Release, Plattform, Dateiname und Digest in einem signierten Manifest oder über [Build-Attestierungen](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) prüfen. Erwartetes Repository und Workflow festlegen. Umbenennungen explizit abbilden.
- [ ] Offline mit Testdaten für fehlende, unvollständige, vertauschte und korrekte Einträge prüfen. Jeder Fehler muss die Veröffentlichung abbrechen und das bestehende Ziel unverändert lassen.

### SUB-03 | Mittel | Lokaler Zugriff auf die Desktop-Steuerung

`apps/companion/src-tauri/src/control.rs:85` bindet an Loopback und erzeugt bei jedem Start ein neues Token. Zeile 201 schreibt es mit `std::fs::write` nach `control.json`. Die Lesbarkeit hängt von Verzeichnisrechten und Systemvorgaben ab. Bei zugänglichem Profilverzeichnis kann ein anderer lokaler Benutzer mit Leserechten Steuerbefehle wie PTT, Mikrofonumschaltung oder Trennen auslösen (Zeile 55). Der Plugin-Client liest diese Datei in `streamdeck-plugin/org.raumdock.subraum.sdPlugin/bin/plugin.js:38`.

- [ ] Datei atomar mit restriktiven Rechten ersetzen, unter Unix 0600, unter Windows benutzerspezifische ACL prüfen. Das Muster in `apps/singularity-client/src/vault.rs:199` und die [Rust-Dokumentation](https://doc.rust-lang.org/std/os/unix/fs/trait.OpenOptionsExt.html) berücksichtigen.
- [ ] Neuanlage und Ersatz einer zu offenen Datei testen. Das Plugin muss nach Neustart funktionieren und das alte Token abgelehnt werden.

### SUB-04 | Mittel | Unbegrenzte Warteschlange für Singularity-Steuernachrichten

`server/singularity/src/ws.rs:645` legt für jede angemeldete Verbindung einen unbegrenzten Kanal an. Antworten und Ereignisse aus `server/singularity/src/hub.rs:39` teilen sich diesen Pfad. Das Sendetimeout in `ws.rs:280` begrenzt einen einzelnen Schreibvorgang. Bei dauerhaft langsamer Abnahme kann der Rückstand trotzdem wachsen. Die Sprachwarteschlange ist separat begrenzt (`voice_udp.rs:93`). Siehe [Tokio zur Speichergrenze](https://docs.rs/tokio/latest/tokio/sync/mpsc/fn.unbounded_channel.html).

- [ ] Pro Verbindung ein Budget festlegen. Bei Überlauf geordnet trennen und beim Wiederverbinden den Snapshot neu laden. Keine blockierenden Wartevorgänge unter der Hub-Sperre.
- [ ] Mit einem künstlich langsamen Empfänger prüfen, dass der Rückstand begrenzt bleibt, andere Nutzer weiter Ereignisse erhalten und die Präsenz korrekt bereinigt wird.

### SUB-05 | Mittel, abhängig vom Zugangsmodell | Raumzugang nach Ablauf der Einladung

`server/init/src/sessions.rs:131` entfernt abgelaufene Einladungen. Der WebSocket-Beitritt in `server/init/src/main.rs:1138` prüft das Raumtoken über `server/init/src/auth.rs:54` unabhängig vom Einladungsspeicher. Ein bereits ausgegebenes Token bleibt bei unverändertem Servergeheimnis für denselben Raum gültig. Das betrifft zukünftige Beitritte, nicht den Zugriff auf frühere Nachrichten.

- [ ] Festlegen, ob der Ablauf nur die Auflösung per PIN oder auch den erneuten Beitritt beschränken soll. Beide Zeiträume in der UI erklären. Bei zeitlich begrenztem Raumzugang die Berechtigung serverseitig beim Join prüfen. Dauerhafte Integrationsräume separat berücksichtigen.
- [ ] Mit kontrollierter Uhr die PIN-Auflösung und den erneuten WebSocket-Beitritt vor und nach Ablauf sowie nach Neustart getrennt testen.

### SUB-06 | Mittel, Topologie prüfen | Gemeinsames IP-Limit im Proxybetrieb

`server/init/src/main.rs:160` akzeptiert Weiterleitungsdaten ausschließlich von Loopback. `deploy/docker-compose.proxy.yml:39` bindet den Port am Host an Loopback. Im Container kann als Gegenstelle das Bridge-Gateway erscheinen. In diesem Fall teilen sich unabhängige Nutzer die Limits für Erstellung und Beitritt (Zeilen 367 und 392). Der tatsächlich sichtbare Peer wurde im Produktionsnetz nicht gemessen.

- [ ] Die vorgesehene Proxykette in einem Testnetz nachstellen. Nur eindeutig konfigurierte Proxy-Peers zulassen und die übermittelte Adresse als IP validieren. Keine pauschale Freigabe privater Netze.
- [ ] Zwei unabhängige Clients müssen getrennte Budgets erhalten. Bei direktem Zugriff dürfen Weiterleitungsheader die Zuordnung nicht ändern.

### SUB-07 | Mittel | Schreibrechte im Windows-Build

`.github/workflows/build-companion.yml:11` startet auch für Main und manuelle Builds. Die Jobs ab Zeilen 26, 141 und 211 erhalten jeweils `contents: write`. Damit verfügen auch reine Build-Schritte und eingebundene Actions über weitreichende Rechte. Mehrere Actions nutzen bewegliche Versionsreferenzen.

- [ ] Builds mit Leserechten ausführen, Veröffentlichung auf freigegebene Tags in einem separaten Job beschränken und Actions auf geprüfte Commit-IDs festlegen.
- [ ] Die effektiven Berechtigungen bei Main-, manuellen und Tag-Läufen prüfen. Ausschließlich der freigegebene Veröffentlichungsjob darf Releases schreiben.

### SUB-08 | Niedrig bis mittel | Ressourcen der lokalen Steuerverbindung

`apps/companion/src-tauri/src/control.rs:99` startet pro Verbindung eine Aufgabe. Ab Zeile 127 warten WebSocket-Aufbau und Anmeldung ohne eigene Frist. Die Anwendung prüft die Nachrichtengröße erst nach dem Empfang. Die drei Fehlversuche zählen ausschließlich Authentisierungsnachrichten. Das betrifft die lokale Schnittstelle.

- [ ] Gleichzeitige Verbindungen begrenzen, eine gemeinsame Anmeldefrist und Frame- sowie Nachrichtenlimits im WebSocket-Decoder setzen. Ausgehende Warteschlangen begrenzen.
- [ ] Tests für stille Verbindungen, abgelaufene Anmeldung, zu große Nachrichten und Wiederverbindung mit dem Plugin ergänzen.

## Prüfrahmen

Statische Prüfung ausgewählter sicherheitsrelevanter Pfade in InitConnection, Singularity, Sprachtransport, Client-Speicher, React- und Tauri-Anbindung, Stream Deck, Deployment und Release-Pipeline. Vorhandene Schutzmaßnahmen umfassen Größenlimits beim Signalisieren, eine Zugangsschranke vor der Singularity-Anmeldung, Berechtigungsprüfungen gegen die Datenbank, eine Webview-CSP und einen eigenen unprivilegierten Benutzer im Singularity-Image.

Das Flüstern-Konzept liegt als Entwurf in `docs/superpowers/specs/2026-12-22-singularity-3-fluestern-design.md` vor. Für eine Freigabe der Funktion fehlen in diesem Review Nachweise zu Empfängerauswahl, Rechteentzug und Verbindungswechsel.

Keine Prüfung produktiver Systeme, keine plattformspezifischen Installer- oder Mikrofontests, kein vollständiger Abgleich mit aktuellen Abhängigkeitswarnungen und keine kryptografische Begutachtung. Die Ergebnisse sind keine pauschale Sicherheitsfreigabe.
