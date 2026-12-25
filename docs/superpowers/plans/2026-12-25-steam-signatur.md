# Plan: Steam, Signieren der Pakete (B19, B20, B21)

Stand: 2026-12-25. Entwurf und Entscheidungen:
`specs/2026-12-25-steam-signatur-stores-design.md`. Begonnen ist nichts.

Die Schritte sind so geschnitten, dass jeder für sich übernommen werden kann.
„Torsten“ heißt: Das kann nur der Inhaber tun (Konto, Ausweis, Zahlung,
Vertrag). Alles andere ist Arbeit am Repository.

Reihenfolge: Teil A zuerst (kostet nichts, hängt an nichts). Teil B, sobald
das Zertifikat da ist. Teil C läuft bei Torsten parallel an, weil Valves
Fristen (21 Tage, Steuerprüfung bis 30 Tage) die längste Strecke sind. Teil
D braucht keinen Kauf.

## Teil A: Herkunftsnachweis für alle Pakete (B20, Linux und macOS)

Öffentliche, kostenlose Dienste, kein eigener Schlüssel.

- [ ] A1. In jedem Paket-Workflow (`build-companion.yml` mit den Jobs für
      Installer, MSIX und Stream-Deck-Plugin, `-linux`, `-flatpak`, `-macos`,
      `-android`) nach dem Bau und vor dem Anhängen ans Release:
      `actions/attest-build-provenance` für jede ausgelieferte Datei.
      Berechtigungen des Jobs: `id-token: write`, `attestations: write`,
      `contents` wie bisher. Die Action auf einen Commit festlegen, nicht auf
      ein Tag.
- [ ] A2. Im selben Schritt je Datei `cosign sign-blob --yes --bundle
      <Datei>.sigstore.json` und das Bündel ans Release hängen. Im
      Flatpak-Workflow im Job `release` (der SDK-Container hat weder `gh`
      noch cosign).
- [ ] A3. `deploy/pull-installer.sh`: Die Spiegelung ist ein Ersetzen nach
      Dateiendung. Entscheiden und umsetzen, ob `*.sigstore.json` auf `/get`
      mitkommt; wenn ja, die Endung aufnehmen und die Download-Seite
      (`i18n.rs`, fünf Sprachen) um den Hinweis ergänzen.
- [ ] A4. Prüfanleitung (Deutsch) in `README.md` und `docs/LINUX.md`:
      `gh attestation verify <Datei> -R cccdemon/RDOC-SquadLinkLite` und
      `cosign verify-blob` mit der Identität des Workflows und dem
      Aussteller `https://token.actions.githubusercontent.com`. Den Satz
      „Alle Builds sind unsigniert“ in `docs/LINUX.md` berichtigen.
- [ ] A5. Probe: Tag auf einem Fork oder ein `workflow_dispatch`-Lauf, eine
      Datei laden, beide Prüfungen von Hand, einmal mit einer veränderten
      Datei (muss scheitern).
- [ ] A6. `CHANGELOG.md` unter „Unveröffentlicht“; `ToDo-und-Done.md`, 4.5
      („Build-Bescheinigungen“) und 4.6 abhaken.

## Teil B: Windows-Installer signieren (B20, OV-Zertifikat)

- [ ] B1. **Torsten:** Anbieter wählen und OV-Zertifikat auf den
      bürgerlichen Namen kaufen. Bedingung: Der Schlüssel liegt in einem
      Cloud-HSM, das sich aus der CI ansprechen lässt (kein USB-Token). Vor
      dem Kauf drei Angebote mit Preis, Laufzeit und Signaturgrenze
      nebeneinanderlegen; die Liste liefere ich auf Zuruf.
- [ ] B2. `bundle.windows.signCommand` in `tauri.conf.json` oder ein eigener
      Schritt in `build-companion.yml`, der NSIS-Installer, MSI und die
      enthaltene `subraum.exe` signiert, mit Zeitstempel. Zugangsdaten als
      GitHub-Secrets. Ohne Secrets (Forks, Pull Requests) läuft der Bau
      unsigniert durch und sagt das im Protokoll.
- [ ] B3. Reihenfolge im Workflow: signieren, dann Prüfsummen, dann Teil A.
      Das MSIX bleibt unsigniert (der Store signiert neu).
- [ ] B4. Probe auf einem frischen Windows: Eigenschaften der Datei zeigen
      den Namen; SmartScreen-Dialog notieren (warnt anfangs weiter, mit
      Namen).
- [ ] B5. Texte berichtigen: Release-Hinweis „Unsigned — Windows SmartScreen
      will warn“ in `build-companion.yml`, `README.md`, Download-Seite.
- [ ] B6. Ablaufdatum des Zertifikats in `ToDo-und-Done.md` vermerken.

## Teil C: Steam (B19)

Entschieden: gleich zahlen und einreichen; Windows und Linux mit Steam Deck;
erscheinen erst mit dem veröffentlichten Server-Modus.

### Konto und Vertrag (Torsten)

- [ ] C1. Steamworks-Konto als „Sole Proprietorship“ mit bürgerlichem Namen;
      Bankkonto auf denselben Namen; Steuerfragebogen; Verträge
      unterschreiben. Klären, dass der zweite Rechteinhaber der Lizenzdatei
      dem Vertrieb über Steam zustimmt.
- [ ] C2. 100 USD zahlen (nicht aus dem Steam-Guthaben). Ab hier laufen die
      21 Tage.
- [ ] C3. App als Software der Kategorie „Player Tools“ anlegen; mir die
      App-ID und die Depot-IDs nennen.
- [ ] C4. Build-Konto für die CI anlegen (eigenes Steam-Konto nur mit dem
      Recht, Builds hochzuladen) und dessen Anmeldedaten als GitHub-Secrets
      hinterlegen.

### Voraussetzungen im Projekt

- [ ] C5. Impressum (offen seit dem Audit) und ein Satz zu Steam in
      `docs/PRIVACY-POLICY.md` samt Website.
- [ ] C6. Server-Modus veröffentlichen (`ToDo-und-Done.md`, 4.1 und 4.2:
      Version mit Protokoll 3, Prüfungen am Bildschirm). Ohne das erscheint
      nichts auf Steam.

### Steam-Build

- [ ] C7. Schalter zur Bauzeit für den Vertriebsweg (Vorschlag: Vite-Variable
      `VITE_CHANNEL=steam`): schaltet die Update-Abfrage bei GitHub und den
      Download-Hinweis ab. Reine Hilfsfunktion in `src/lib/` mit vitest.
- [ ] C8. Windows-Depot: Programmdateien ohne Installer. WebView2 sichern:
      Laufzeit über das Installationsskript des Depots nachinstallieren
      oder feste Laufzeit beilegen; Größe messen und entscheiden.
- [ ] C9. Linux-Depot: AppImage als Startdatei. Auf einem Steam Deck im
      Spielmodus und im Desktop-Modus prüfen: Start, Mikrofon und Ausgabe
      über PipeWire, Fenster unter Gamescope, Bildschirmtastatur. Ergebnis
      in `docs/LINUX.md`.
- [ ] C10. Deep-Links (`subraum://`) und Autostart im Steam-Build: prüfen,
      dass die Registrierung auf die von Steam installierte Datei zeigt.
- [ ] C11. Workflow `build-companion-steam.yml`: nimmt die fertigen Pakete
      des Tags, baut die Depots und lädt sie mit `steamcmd` in einen
      Beta-Zweig; auf den Standardzweig stellt Torsten von Hand. Der Job
      hängt nichts ans GitHub-Release und ist keine Abhängigkeit von
      `notify-pull`.

### Shopseite

- [ ] C12. `store-art/generate.mjs` um Valves Bildformate erweitern (Kapseln,
      Kopfbild, Bibliotheksbilder; die genauen Maße aus der
      Steamworks-Doku im angemeldeten Bereich).
- [ ] C13. Texte Deutsch und Englisch aus `docs/STORE-LISTING.md`: kurz,
      lang, Systemanforderungen. Der erste Absatz stellt den Nutzen für
      Spielgruppen nach vorn (Sprechtaste im Spiel, Overlay, Stream Deck,
      Steam Deck), weil die Annahme an „Player Tools“ hängt. Kein Wort
      „verschlüsselt“ für Text ohne den Betreiber-Vorbehalt.
- [ ] C14. Mindestens fünf Bildschirmfotos des Server-Modus und des Overlays.
- [ ] C15. Inhaltsfragebogen: Sprache, Text und Dateien zwischen Nutzern,
      keine Moderation durch den Herausgeber, kein Konto bei Dritten, keine
      Werbung, keine Käufe.
- [ ] C16. Angaben für die Prüfer: Testserver mit Einladung und Passwort.
- [ ] C17. **Torsten:** Shopseite einreichen, „Demnächst verfügbar“
      mindestens zwei Wochen stehen lassen, Build zur Prüfung geben,
      veröffentlichen.
- [ ] C18. Danach: Steam als Bezugsquelle auf der Website (`i18n.rs`,
      Statustabelle) und in `README.md`.

Fällt Valves Prüfung negativ aus, endet Teil C nach C3; C7 bis C11 sind dann
nicht zu bauen. Darum C1 bis C3 zuerst und C7 bis C11 erst nach der Annahme
der App-Anlage oder der Shopseite.

## Teil D: Android-Signierschlüssel (B21)

- [ ] D1. **Torsten:** Schlüsselspeicher erzeugen (Anleitung liefere ich),
      zweimal außerhalb des Rechners sichern. Geht er verloren, kann keine
      installierte App mehr aktualisiert werden.
- [ ] D2. Den auskommentierten Abschnitt „Release signing“ in
      `build-companion-android.yml` aktivieren: Schlüsselspeicher und
      Passwörter als Secrets, Release-APK statt Debug-APK. Ohne Secrets
      bleibt es beim Debug-Build.
- [ ] D3. Hinweis für Nutzer: Der Wechsel des Schlüssels verlangt einmal
      Deinstallieren und Neuinstallieren.
- [ ] D4. Wiedervorlage 2027: Googles Termin der Entwickler-Verifizierung für
      Deutschland prüfen; dann über das Konto (25 USD) entscheiden.

## Nicht in diesem Plan

- Apple Developer Program, macOS-Signatur, iOS: zurückgestellt bis zum
  iOS-Build (Ablauf in `docs/MACOS-IOS-PLAN.md`).
- Google Play: zurückgestellt.
- GPG, Flathub, Steamworks-SDK.
