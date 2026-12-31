# B28: Beta-Seite und Autoupdate

Stand: 2026-12-31, von Torsten freigegeben („ja“, 2026-12-31). Register: B28.
Plan: `../plans/2026-12-31-beta-autoupdate.md`.

## Warum

Torsten: „Auf subraum.cc muss es eine /beta sektion geben in der der Subraum
Windows client und der server zum download angeboten wird. Autopdater für die
Beta wär geil! Weil dann können mehr leute testen.“ Heute liegen Testversionen
nur in `test-build/` auf seinem Rechner.

**Entschieden (Torsten, 2026-12-31): „nur A“**, also nur der Server-Modus; das
Mesh ist in der Beta ausgeblendet; „der aktuelle Server auf 115 ist der public
testserver“, also bekommt `/beta` eine öffentliche Einladung dorthin. Alles Übrige sind Vorschläge.

## Ziele

- `https://subraum.cc/beta` bietet die Windows-App und den Server an, in den
  fünf Sprachen der Website.
- Wer die Beta einmal installiert hat, bekommt neue Versionen in der App
  angeboten und installiert sie mit einem Klick.
- Eine neue Beta zu veröffentlichen ist ein Knopfdruck in GitHub Actions.

## Nicht-Ziele

- Mesh in der Beta; Linux-, macOS- und Android-Beta; Stream Deck mit der Beta.
- Autoupdate für die veröffentlichte App und für den Server.
- Windows-Signatur gegen SmartScreen (B20-B, wartet auf das Zertifikat).
- Übernahme von Daten aus der normalen App oder später aus der Beta.

## Darf nicht passieren

- Nutzer von 0.4.0 bekommen die Beta als Update gemeldet, oder `/get` zeigt sie.
- Die Beta überschreibt App, Daten, gemerkte Passphrase oder Link-Zuordnung
  der normalen App.
- Ein Update beendet die App mitten im Funk oder ohne Zustimmung.
- Das Ausrollen der Seite bringt Mesh-Protokoll 3 in die Produktion.

## Ansätze für die Auslieferung

1. **Fortlaufendes GitHub-Release `beta` (gewählt).** Dateien und
   `latest.json` liegen dort unter festen Adressen, die Website verlinkt nur.
   Nichts am Host zu ändern, kein Platzbedarf auf LXC 103 (82 % voll).
   Nachteil: Die App fragt GitHub, das tut die normale App schon heute.
2. **Spiegel auf subraum.cc wie bei `/get`.** Alles unter eigener Domain,
   braucht aber ein zweites Pull-Skript, einen neuen Ordner im Caddy und Platz
   auf der Produktionsmaschine.
3. **Normale Tags `subraum-v…-beta.N`.** Scheidet aus: 0.4.0 meldet jedes
   Release, in dessen Tag x.y.z steht, und `pull-installer.sh` spiegelt das
   höchste Tag nach `/get`. Das Tag heißt deshalb genau `beta`, ohne Nummer.

## Die Beta-App

- **Eigene App** „subraum beta“, Kennung `org.raumdock.subraum.beta`, über eine
  zusätzliche Tauri-Konfiguration beim Bauen; der Quellcode bleibt derselbe.
  Sie steht neben 0.4.0, mit eigenem Datenordner und erkennbarem Fenstertitel.
- `KEYSTORE_SERVICE` ist heute fest `org.raumdock.subraum`. Die Beta braucht
  einen eigenen Wert, sonst überschreiben sich die gemerkten Passphrasen.
- **Keine Link-Schemata.** Die App ruft bei jedem Start `register_all()` auf
  und auch der Installer trägt die Schemata aus `tauri.conf.json` ein
  (`plugins.deep-link.desktop.schemes`). In der Beta entfällt beides, sonst
  zieht sie `subraum://` an sich. Einladungslinks fügt man in der App ein.
- Der Server-Modus ist an und nicht abschaltbar, der Mesh-Reiter fehlt. Die
  alte Update-Meldung (`App.tsx`) ist aus. Geräte- und Audio-Einstellungen
  bleiben erreichbar.
- Nur NSIS, je Benutzer, ohne Administratorrechte. Kein MSI.
- Version `<Version>-beta.<Laufnummer>`, zum Beispiel `0.5.0-beta.12`; die
  Laufnummer kommt aus dem Workflow und steigt immer.

## Autoupdate

`tauri-plugin-updater`, nur in Beta-Builds, gesteuert aus Rust.

- Prüfung beim Start und alle sechs Stunden, dazu „Nach Updates suchen“ in den
  App-Einstellungen. Offline oder Fehler: beim automatischen Prüfen still, beim
  Klick mit Meldung.
- Gibt es etwas Neues, erscheint eine Leiste, kein Fenster:

  ```
  Beta 0.5.0-beta.13 ist da.   [Was ist neu]  [Später]  [Jetzt aktualisieren]
  ```

- **Nie automatisch.** Im Funk ist „Jetzt aktualisieren“ gesperrt („Erst den
  Funk verlassen“). „Später“ gilt bis zum nächsten Start.
- **Protokollwechsel.** Server und App brauchen exakt dasselbe
  Singularity-Protokoll. `latest.json` trägt deshalb zusätzlich
  `singularity_proto` (lesbar über `raw_json`). Weicht es ab, steht in der
  Leiste: „Braucht Server mit Protokoll 15. Ältere Server erreichst du danach
  nicht mehr, bis sie aktualisiert sind.“
- Vor dem Beenden schließt die App Audio und Verbindungen sauber
  (`on_before_exit`). Unter Windows beendet der Installer die App; dass sie
  danach wieder startet, sagt die Doku nicht zu: beim Bauen prüfen.
- Installer sind mit einem Tauri-Schlüssel signiert, die App prüft vor dem
  Installieren. `latest.json` selbst ist nicht signiert: Wer das Release
  verändern kann, könnte eine ältere, echte Beta als neu ausgeben, aber keine
  fremde Datei. Angenommen.
- **Schlüssel:** wird einmal erzeugt; privater Teil und Passwort liegen als
  GitHub-Secrets und bei Torsten in Sicherung. Geht er verloren, müssen alle
  Tester neu installieren.

## Der Server

- Image `ghcr.io/cccdemon/subraum-singularity`, Tags `beta` und
  `<Version>-beta.<n>`, nur Linux amd64. Das Paket muss einmal auf öffentlich stehen.
- `subraum-server-beta.zip`: Compose-Datei mit diesem Image statt `build:`,
  `.env.example`, kurze Anleitung (Start, Besitzer-Code, Ports 8443 TCP und
  UDP, Sicherung).
- Kein Autoupdate: Schema-Umstellungen gehen nur in eine Richtung. Die
  Anleitung nennt die Reihenfolge: Volume sichern, `docker compose pull`,
  `docker compose up -d`.

## Veröffentlichen

Ein neuer Workflow, nur von Hand gestartet, auf `main`:

1. Testsuite; schlägt sie fehl, endet der Lauf.
2. Windows-Installer bauen und signieren, Server-Image bauen.
3. Image hochladen, dann die Dateien ans Release `beta`: Installer mit
   Versionsnamen, Kopie als `subraum-beta-setup.exe`, Server-Zip, Prüfsummen.
   **`latest.json` zuletzt**, damit nie eine Version angeboten wird, deren
   Datei fehlt. Die letzten drei Installer bleiben liegen.
4. Das Release ist als Vorabversion markiert.

Text „Was ist neu“ ist ein Eingabefeld beim Start des Workflows. Bei neuem
Protokoll wird der Testserver LXC 115 vor `latest.json` aktualisiert; dafür
wartet der letzte Schritt auf eine Freigabe in GitHub.

## Die Seite /beta

```
Beta
Neue Funktionen vor allen anderen testen. Kann Fehler haben,
Daten können verloren gehen. Läuft neben der normalen App.

Client für Windows               Server für Linux
[ Beta herunterladen ]           [ Server-Paket ]
Aktualisiert sich selbst.        Docker, amd64. Anleitung im Paket.
Unsigniert: SmartScreen warnt.   Text und Dateien kann der
                                 Betreiber lesen.

So geht's: 1. installieren
           2. Einladung zum öffentlichen Testserver kopieren
              subraum://s/singularity.raumdock.org/…   [ Kopieren ]
           3. in der App einfügen und beitreten
Prüfsummen · Fehler melden (GitHub Issues)
```

Feste Links, keine Versionsnummer auf der Seite, damit sie nicht veraltet.
Verlinkt von `/get` und in der Fußzeile.

**Server-Anleitung auf der Startseite:** Sie lässt heute das Repo klonen und
`main` bauen. Sobald `main` ein neueres Protokoll hat als die letzte Beta,
passt so ein Server nicht zur Beta-App. Sie wird durch einen Verweis auf
`/beta` ersetzt (fünf Sprachen).

**Ausrollen:** Die Produktion läuft auf `prod-init-2026-12-25b` mit
Mesh-Protokoll 2, `main` hat 3. Die Seite wird deshalb auf `main` gebaut **und**
auf die Produktionslinie übertragen und von dort ausgerollt, mit neuem
`prod-init-…`-Tag. Zuerst muss das erste Beta-Release existieren.

## Der öffentliche Testserver (LXC 115)

- Bleibt, wie er ist (`singularity.raumdock.org`, Daten behalten). Er bekommt
  eine Einladung ohne Ablauf und ohne Höchstzahl, in der App widerrufbar.
- Der Link steht nicht im Code, sondern als Umgebungsvariable des
  Website-Containers. Bei Missbrauch: widerrufen, neuen Link eintragen,
  Container neu starten. Ohne Variable zeigt die Seite Schritt 2 nicht.
- `/beta` sagt dazu: öffentlicher Server, jeder kann beitreten, Raumdock als
  Betreiber kann Text und Dateien lesen, Daten können jederzeit gelöscht werden.
- Vor dem Start richtet Torsten in der App ein: Regeln (Aufnahme), wer
  moderiert, und welche vorhandenen Kanäle neue Mitglieder nicht sehen sollen.
- Tägliche Sicherung mit sieben Ständen; heute gibt es nur Sicherungen von Hand.
  Die Datenschutzerklärung sagt „bis zu 7 Tage“ zu: Vor ihrer Veröffentlichung
  müssen die älteren Stände in `/root/backups` gelöscht sein (mit Torsten klären).
- Grenzen: 2 Kerne, 2 GB RAM, 13 GB frei. Der Dateispeicher wird so begrenzt,
  dass Platz für Sicherungen bleibt.
- Impressum (Angaben von raumdock.org) und Datenschutzerklärung mit Abschnitt
  zum Testserver sind auf `main` geschrieben; Torsten liest sie vor dem
  Ausrollen gegen.

## Fertig, wenn

- Beta n installiert, neben 0.4.0; Beta n+1 kommt per Klick, Server und Vault
  sind danach noch da. Echter Durchlauf unter Windows.
- Falsch signierter Installer wird abgelehnt.
- 0.4.0 meldet kein Update, `/get` zeigt weiter 0.4.0, `subraum://` öffnet
  weiter 0.4.0.
- Server-Paket startet auf leerer Maschine, die Beta-App tritt bei.
- Ein Fremder kommt nur mit der Seite `/beta` auf den Testserver.

## Bleibt dem Bauenden

Schalter für Beta-Builds (Cargo-Feature, Vite-Variable), Aufteilung der
Module, genaue Texte, Aussehen der Leiste im Rahmen von Entwurf A.
