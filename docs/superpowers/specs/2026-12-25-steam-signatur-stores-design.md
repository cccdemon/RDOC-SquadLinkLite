# Steam, Signieren der Pakete, Kosten der Mobil-Stores: Entwurf

Stand: 2026-12-25. Anforderungen B19, B20 und B21 der Anforderungsliste.
Auftrag (Torsten, 2026-12-25): „Bereite alles für eine Veröffentlichung auf
Steam vor. Ebenfalls das Code Signing. Finde raus, was mich eine iOS- und
Android-App im Jahr kosten würde. Ebenso die Linux- und macOS-Binary für den
Client muss ich signieren können, ggf. durch einen öffentlichen Dienst.“

Dieser Entwurf enthält die Recherche (alle Angaben am 2026-12-25 von den
Seiten der Anbieter gelesen, Quellen am Ende), die offenen Entscheidungen und
die Folgen für das Projekt. Gebaut ist nichts. Der Plan entsteht nach den
Entscheidungen in Abschnitt 7.

## 1. Kurzfassung

| Frage | Antwort |
| --- | --- |
| Kommt subraum auf Steam? | **Unsicher.** Steam nimmt „in erster Linie Spiele“ an und Nicht-Spiele nur in acht Kategorien. Keine heißt Kommunikation; passen könnte nur „Player Tools“. Vor der Zahlung von 100 USD bei Valve anfragen. |
| Was kostet Steam? | 100 USD einmalig je App, nicht erstattbar. Keine Jahresgebühr. |
| Windows signieren | Store-Paket (MSIX) signiert Microsoft schon kostenlos. Für die Installer von `/get` bleibt einer Privatperson in Deutschland: Certum „Open Source Code Signing“ (49 € in der Cloud) oder ein OV-Zertifikat (150 bis 300 USD im Jahr). Azure Artifact Signing (etwa 10 USD im Monat) gibt es in der EU nur für Organisationen. |
| macOS signieren | Nur über Apple: Apple Developer Program, 99 USD im Jahr. Einen öffentlichen Dienst, den Gatekeeper anerkennt, gibt es nicht. |
| Linux signieren | Kostenlos über öffentliche Dienste: Sigstore (cosign, ohne eigenen Schlüssel) und GitHub-Build-Bescheinigungen. Linux verlangt keine Signatur zum Starten; es geht nur um den Nachweis der Herkunft. |
| iOS und Android im Jahr | **99 USD im Jahr** (Apple) **plus 25 USD einmalig** (Google Play). Dieselbe Apple-Mitgliedschaft deckt auch das Signieren der macOS-App. |

## 2. Steam (B19)

### 2.1 Annahme

Valve schreibt auf der Steam-Direct-Seite: Angenommen werden in erster Linie
Spiele. Nicht-Spiele können angenommen werden, wenn sie in eine dieser
Kategorien passen: Animation und Modellierung, Audio- und Videoproduktion,
Design und Illustration, Fotobearbeitung, Bildung und Anleitungen, Finanzen
und Buchhaltung, **Player Tools**, SteamVR-Werkzeuge.

Eine Sprach- und Text-App steht nicht in der Liste. „Player Tools“ ist die
einzige Kategorie, die passen kann (Sprachfunk für Spielgruppen, Overlay im
Spiel, Sprechtaste, Stream Deck); das ist meine Lesart, keine Aussage von
Valve. Valve entscheidet im Einzelfall. Die 100 USD werden nicht erstattet,
wenn die App abgelehnt wird. Darum zuerst über
<https://help.steampowered.com/en/wizard/HelpWithPublishing> anfragen
(Textentwurf in Abschnitt 2.5).

Verboten sind unter anderem Apps mit werbefinanziertem Geschäftsmodell; das
trifft subraum nicht.

### 2.2 Kosten und Fristen

- 100 USD (oder Gegenwert, zuzüglich Umsatzsteuer) je App, einmalig. Wird erst
  bei 1.000 USD Umsatz verrechnet, bei einer kostenlosen App also nie.
- 21 Tage Wartezeit zwischen Zahlung und Veröffentlichung.
- Die Seite „Demnächst verfügbar“ muss mindestens zwei Wochen öffentlich sein.
- Prüfung von Shopseite und Build: je 1 bis 5 Tage; Valve empfiehlt, die
  Shopseite 7 Werktage vorher einzureichen.
- Steuerprüfung durch einen Dienstleister: bis zu 30 Tage.
- Realistisch: vier bis sechs Wochen von der Anmeldung bis zum Erscheinen.

### 2.3 Was Valve von dir braucht (kann nur Torsten tun)

- Steamworks-Konto mit dem **bürgerlichen Namen** oder dem Namen einer
  juristischen Person. Kein Künstlername, kein „Doing Business As“. Als
  Privatperson: „Sole Proprietorship“ mit Vor- und Nachname als Firmenname.
- Bankkonto, dessen Inhaber genau so heißt.
- Steuerfragebogen (außerhalb der USA entspricht er dem Formular W-8BEN).
- Elektronische Unterschrift unter die Geheimhaltungsvereinbarung und den
  Vertriebsvertrag von Steam.
- Auf der Shopseite stehen frei wählbare Namen für Entwickler und
  Herausgeber („subraum“ oder „Raumdock“).

### 2.4 Was am Projekt zu tun ist

Nichts davon ist gebaut. Reihenfolge und Aufwand gehören in den Plan.

1. **Build ohne eigenen Update-Hinweis.** Die App fragt heute GitHub nach
   neuen Versionen (`REPO` in `App.tsx`) und verweist auf den Download. Im
   Steam-Build aktualisiert Steam; der Hinweis muss dort aus sein. Vorschlag:
   ein Schalter zur Bauzeit, wie beim Store-Paket zu prüfen.
2. **Start über Steam.** Der Build muss sich über Steam laden und starten
   lassen, und Steam muss alles installieren, was die App braucht.
   - Windows: Die App braucht die WebView2-Laufzeit. Auf Windows 11 ist sie
     vorhanden, auf Windows 10 nicht immer. Lösung: die Laufzeit als
     Installationsschritt im Steam-Paket (Installationsskript des Depots)
     oder die feste Laufzeit im Paket. Zu messen: Größe.
   - Linux und Steam Deck: Die Steam-Laufzeit enthält kein webkit2gtk. Das
     AppImage bringt es mit; es ist der Kandidat für das Linux-Depot. Zu
     prüfen auf einem Steam Deck im Spielmodus: Start, Mikrofon über
     PipeWire, Fenster unter Gamescope.
   - macOS: optional. Ohne Apple-Signatur (Abschnitt 4) nicht einplanen.
3. **Steamworks-SDK ist nicht Pflicht.** Die gelesenen Seiten verlangen weder
   SDK noch Steam-DRM. Erste Lieferung ohne SDK; „Rich Presence“ oder
   Einladungen über Steam wären ein späterer, eigener Wunsch.
4. **Hochladen aus der CI.** SteamPipe (`steamcmd`) mit einem eigenen
   Build-Konto und dessen Anmeldedaten als GitHub-Secret; ein Job je Tag
   `subraum-v*`, der die fertigen Pakete in die Depots lädt. Der Job hängt
   nicht an `notify-pull` (er legt nichts ans GitHub-Release).
5. **Shopseite.** Kapselbilder in Valves festen Größen (Erweiterung von
   `store-art/generate.mjs`), mindestens fünf Bildschirmfotos, Kurz- und
   Langbeschreibung (Deutsch und Englisch; Grundlage `docs/STORE-LISTING.md`),
   Systemanforderungen, Inhaltsfragebogen. Im Fragebogen anzugeben: Die App
   überträgt Sprache, Text und Dateien zwischen Nutzern, ohne Moderation
   durch uns. Ein Konto bei einem Dritten braucht die App nicht.
6. **Angaben für die Prüfer.** Valve verlangt funktionierende Testdaten, wenn
   ein Server gebraucht wird: ein Raum auf subraum.cc mit Einladungslink.
7. **Rechtliches vor dem Erscheinen.** Das Impressum ist seit dem Audit offen
   (`ToDo-und-Done.md`, 4.6); mit einer Steam-Seite wird es dringend. Die
   Datenschutzerklärung (`docs/PRIVACY-POLICY.md`) braucht einen Satz zu
   Steam als Vertriebsweg.
8. **Lizenz.** PolyForm Noncommercial steht dem nicht im Weg: Die
   Rechteinhaber vertreiben selbst und kostenlos. Zu klären ist nur, wer als
   Vertragspartner von Valve auftritt, weil die Lizenzdatei zwei Inhaber
   nennt (head87x und justcallmedeimos).

**Welche Fassung?** Veröffentlicht ist 0.4.0 (Mesh). Der Server-Modus ist
experimentell und unveröffentlicht. Eine Steam-Seite, die den Server-Modus
bewirbt, setzt dessen Veröffentlichung voraus (`ToDo-und-Done.md`, 4.1).
Vorschlag: Steam startet mit der Mesh-App nach der Version mit Protokoll 3.

### 2.5 Anfrage an Valve (Entwurf, Englisch, weil der Support so arbeitet)

> We develop "subraum", a free voice and text communication tool for gaming
> squads: push-to-talk voice with an in-game overlay, global hotkeys, Stream
> Deck integration, native builds for Windows, Linux and Steam Deck. It has
> no ads, no accounts and no in-app purchases. Before paying the Steam Direct
> fee we would like to know whether it can be accepted as non-game software
> in the "Player Tools" category. Website: https://subraum.cc

## 3. Windows signieren (B20)

Heute: NSIS- und MSI-Installer sind unsigniert (SmartScreen warnt). Das
MSIX-Paket signiert der Microsoft Store kostenlos neu; Store-Nutzer sehen
keine Warnung. Über Steam geladene Dateien tragen kein Internet-Kennzeichen;
SmartScreen prüft sie in der Regel nicht (ungeprüfte Annahme, im Plan zu
bestätigen).

| Weg | Kosten | Für wen | Name im Zertifikat | Für subraum |
| --- | --- | --- | --- | --- |
| Microsoft Store (MSIX) | 0 | alle | Microsoft signiert | läuft schon |
| Azure Artifact Signing | etwa 9,99 USD im Monat | Organisationen in der EU; **Einzelpersonen nur USA und Kanada** | die Organisation | nur mit einer juristischen Person (Prüfung 1 bis 30 Werktage) |
| Certum Open Source Code Signing, Cloud | 49 € (Laufzeit auf der Seite nicht genannt, üblich ein Jahr) | „Entwickler, die ihre Software frei und als Open Source teilen“ | „Open Source Developer“ und dein bürgerlicher Name | günstigster Weg für eine Privatperson. **Risiko:** PolyForm Noncommercial ist keine anerkannte Open-Source-Lizenz. Vorher bei Certum nachfragen. 5.000 Signaturen im Monat. |
| OV-Zertifikat einer Zertifizierungsstelle | 150 bis 300 USD im Jahr | weltweit, auch Privatpersonen | dein Name oder die Organisation | geht sicher; Schlüssel muss in einem Hardware-Token oder Cloud-HSM liegen |
| EV-Zertifikat | ab 400 USD im Jahr | Organisationen | die Organisation | kein Vorteil mehr: sofortiges SmartScreen-Vertrauen wurde 2024 abgeschafft |
| SignPath Foundation | 0 | Open-Source-Projekte | SignPath Foundation | **scheidet aus:** verlangt eine OSI-Lizenz für alle Teile |

Bei jedem bezahlten Weg baut sich das SmartScreen-Vertrauen erst über die
Zeit auf; die ersten Versionen warnen weiter, aber mit Namen des
Herausgebers statt „Unbekannter Herausgeber“.

Am Projekt: ein Signierschritt in `build-companion.yml` nach dem Bau und vor
den Prüfsummen (Tauri kennt dafür `bundle.windows.signCommand`), Geheimnisse
als GitHub-Secrets. Der Schritt muss fehlen dürfen, solange kein Zertifikat
da ist.

## 4. macOS signieren (B20)

Gatekeeper erkennt nur eine „Developer ID“-Signatur mit Beglaubigung
(Notarization) von Apple an. Beides setzt das **Apple Developer Program**
voraus: 99 USD je Mitgliedsjahr „oder in Landeswährung“; der Euro-Preis wird
erst bei der Anmeldung gezeigt (bisher 99 €). Die Beglaubigung kostet nichts
zusätzlich. Einen öffentlichen oder kostenlosen Dienst dafür gibt es nicht;
eine Sigstore-Signatur ändert am Gatekeeper-Dialog nichts.

- Als Einzelperson: Apple-Konto mit Zwei-Faktor-Anmeldung, bürgerlicher Name.
  Der Name steht im Zertifikat und im App Store als Verkäufer.
- Als Organisation: juristische Person, D-U-N-S-Nummer (kostenlos, dauert),
  eigene Domain und Webseite.
- Gebührenbefreiung nur für gemeinnützige Körperschaften, Bildungs-
  einrichtungen und Behörden, ausdrücklich nicht für Einzelpersonen.
- Läuft die Mitgliedschaft aus, bleiben bereits signierte und beglaubigte
  Mac-Apps startbar; neue Versionen lassen sich nicht mehr signieren, und
  iOS-Apps verschwinden aus dem App Store. (Aus meinem Wissen, heute nicht
  auf einer Apple-Seite nachgelesen: die Seite lud nicht.)

Am Projekt: Der Ablauf steht schon in `docs/MACOS-IOS-PLAN.md` (Zertifikat in
einen temporären Schlüsselbund, `APPLE_SIGNING_IDENTITY`, Beglaubigung durch
Tauri, gehärtete Laufzeit mit Mikrofon-Berechtigung). Offen ist nur das
Konto.

## 5. Linux signieren (B20)

Linux prüft beim Start keine Signatur. Signieren heißt hier: Wer ein Paket
lädt, kann nachweisen, dass es aus unserer CI und aus diesem Quellstand
stammt. Dafür gibt es zwei öffentliche, kostenlose Dienste, beide ohne
eigenen Schlüssel, den man verlieren oder hüten müsste:

1. **GitHub-Build-Bescheinigungen** (`actions/attest-build-provenance`):
   kostenlos für öffentliche Repositorys, unseres ist öffentlich. Prüfen mit
   `gh attestation verify <Datei> -R cccdemon/RDOC-SquadLinkLite`. Steht
   schon als offene Entscheidung in `ToDo-und-Done.md`, 4.5.
2. **Sigstore cosign, schlüssellos** (`cosign sign-blob --bundle`): Die
   Signatur ist an die Identität des Workflows gebunden und in einem
   öffentlichen Protokoll eingetragen. Prüfen mit `cosign verify-blob`.

Beide gelten für jede Datei, also auch für die Windows- und macOS-Pakete und
das Stream-Deck-Plugin; sie ersetzen dort aber nicht die Signatur des
Betriebssystems. Folge: Der Name des Repositorys und des Workflows steht
dauerhaft in einem öffentlichen Protokoll.

Daneben, nur bei Bedarf:

- **GPG** für `.deb`, `.rpm`, AppImage und Flatpak: kostenlos, aber ein
  eigener Schlüssel, der sicher liegen muss. Nötig erst, wenn wir ein
  eigenes Paketquellen-Verzeichnis (apt, dnf) oder ein Flatpak-Repository
  anbieten.
- **Flathub** würde bauen und signieren. Zwei Hürden: Eine nicht freie Lizenz
  wird als „proprietär“ geführt, und Flathub schließt seit Mai 2026 Apps
  aus, die mit generativer KI entstanden sind (Bericht von GamingOnLinux;
  die Regel selbst habe ich nicht gelesen). Nicht einplanen.

## 6. Kosten iOS und Android (B21)

| Posten | Betrag | Rhythmus |
| --- | --- | --- |
| Apple Developer Program (iOS-App-Store, dazu macOS-Signatur und Beglaubigung) | 99 USD, in Deutschland bisher 99 € | **jährlich** |
| Google Play Console | 25 USD | **einmalig** |
| Provision der Stores | 0 | die App ist kostenlos und verkauft nichts |
| D-U-N-S-Nummer (nur bei Anmeldung als Organisation) | 0 | einmalig, bis 28 Tage |
| **Summe im ersten Jahr** | **etwa 124 USD** | |
| **Summe in jedem weiteren Jahr** | **99 USD** | |

Was nicht in Geld steht:

- **Google Play, persönliches Konto:** Vor der Freigabe verlangt Google einen
  geschlossenen Test mit mindestens 12 Testern, die 14 Tage ohne
  Unterbrechung dabei sind. Organisationskonten sind laut mehreren Berichten
  davon befreit (auf Googles Seite heute nicht gefunden). Dazu Ausweis,
  Kreditkarte auf den eigenen Namen und ein Android-Gerät zur Bestätigung.
- **Android ohne Play (die APK von `/get`):** Google führt die
  Entwickler-Verifizierung ein. Seit 2026-09-30 gilt sie in wenigen Ländern
  (Brasilien, Indonesien, Singapur, Thailand), 2027 soll sie weltweit für
  zertifizierte Geräte gelten. Dann lässt sich die APK eines nicht
  verifizierten Entwicklers nur noch über einen Sonderweg für
  Fortgeschrittene installieren. Volles Konto: 25 USD einmalig mit Ausweis;
  kostenloses Konto: höchstens 50 Geräte. Die APK ist heute nur mit einem
  Debug-Schlüssel signiert; für beides braucht es einen eigenen, dauerhaft
  verwahrten Signierschlüssel.
- **iOS gibt es nicht.** Es existiert kein iOS-Build, nur der Plan in
  `docs/MACOS-IOS-PLAN.md`. Die 99 USD laufen ab der Anmeldung, auch wenn die
  App noch nicht fertig ist. Die Android-App ist ein Sideload-Prototyp
  (`workflow_dispatch`), nicht Store-reif.
- **EU-Recht (DSA):** Beide Stores fragen, ob du als „Händler“ auftrittst;
  Händler müssen Anschrift und Telefonnummer veröffentlichen. Für eine
  kostenlose, nicht gewerbliche App ist das zu klären, nicht von mir
  beantwortet.

## 7. Offene Entscheidungen

1. **Wer tritt als Herausgeber auf?** Privatperson mit bürgerlichem Namen
   oder eine juristische Person. Davon hängen ab: der Name im
   Windows-Zertifikat und bei Apple, ob Azure Artifact Signing möglich ist,
   der Vertragspartner von Valve, der 12-Tester-Test bei Google.
2. **Steam:** erst bei Valve anfragen, gleich zahlen und einreichen, oder
   zurückstellen.
3. **Windows:** Certum (49 €, mit Rückfrage zur Lizenz), OV-Zertifikat, Azure
   (nur als Organisation) oder weiter nur der Store.
4. **Apple Developer Program:** jetzt (macOS wird signiert, iOS später),
   oder erst, wenn ein iOS-Build ansteht.
5. **Linux und alle Pakete:** Build-Bescheinigungen und cosign in die
   Workflows aufnehmen (meine Empfehlung: ja, beides, es kostet nichts).
6. **Android:** Play-Konto jetzt anlegen (25 USD, hält die Verifizierung für
   2027 bereit) oder warten.

## Entschieden (Torsten, 2026-12-25, per Dialog)

| Frage | Entscheidung | Folge |
| --- | --- | --- |
| Herausgeber | **Torsten als Privatperson** | Bürgerlicher Name im Windows-Zertifikat und bei Valve. Azure Artifact Signing entfällt. |
| Steam, Vorgehen | **Gleich zahlen und einreichen** (gegen meine Empfehlung, erst zu fragen) | 100 USD ohne Zusage von Valve; bei Ablehnung verloren. Die Einordnung als „Player Tool“ muss die Shopseite tragen. |
| Steam, Fassung | **Erst mit dem Server-Modus** | Konto, Zahlung und die Seite „Demnächst verfügbar“ können vorher stehen; erscheinen kann die App erst nach der Veröffentlichung des Server-Modus (`ToDo-und-Done.md`, 4.1). |
| Steam, Systeme | **Windows und Linux mit Steam Deck** | Zwei Depots. macOS folgt mit der Apple-Signatur. |
| Windows | **OV-Zertifikat** | 150 bis 300 USD im Jahr; Anbieter mit Cloud-HSM wählen, damit die CI ohne Token am Rechner signieren kann. |
| Apple Developer Program | **Erst mit dem iOS-Build** | macOS bleibt bis dahin unsigniert und unbeglaubigt (Rechtsklick, Öffnen). Die macOS-Pakete bekommen aber den Herkunftsnachweis. |
| Herkunftsnachweis | **Build-Bescheinigungen und cosign**, für alle Pakete | Erledigt zugleich die offene Entscheidung „Build-Bescheinigungen“ aus `ToDo-und-Done.md`, 4.5. Kein GPG. |
| Android | **Nur eigener Signierschlüssel**, kein Konto | Die APK bekommt einen dauerhaften Schlüssel. Das Konto folgt, wenn Google den Termin für Deutschland nennt. |

Laufende Kosten nach diesen Entscheidungen: 150 bis 300 USD im Jahr für das
Windows-Zertifikat; einmalig 100 USD für Steam. Apple (99 USD im Jahr) und
Google (25 USD einmalig) fallen erst mit den Mobil-Apps an.

Plan: `plans/2026-12-25-steam-signatur.md`.

## 8. Quellen (gelesen am 2026-12-25)

- Steam: <https://partner.steamgames.com/steamdirect>,
  <https://partner.steamgames.com/doc/gettingstarted/appfee>,
  <https://partner.steamgames.com/doc/gettingstarted/onboarding>,
  <https://partner.steamgames.com/doc/store/review_process>
- Microsoft: <https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options>,
  <https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart>
- SignPath Foundation: <https://signpath.org/terms>
- Certum: <https://shop.certum.eu/open-source-code-signing-on-simplysign.html>,
  <https://shop.certum.eu/open-source-code-signing-code.html>
- Apple: <https://developer.apple.com/programs/whats-included/>,
  <https://developer.apple.com/support/enrollment/>,
  <https://developer.apple.com/support/membership-fee-waiver/>
- Google: <https://support.google.com/googleplay/android-developer/answer/6112435>,
  <https://support.google.com/googleplay/android-developer/answer/14151465>,
  <https://support.google.com/android-developer-console/answer/16561738>,
  <https://developer.android.com/developer-verification>
- Sigstore und GitHub: <https://docs.sigstore.dev/cosign/signing_with_blobs/>,
  <https://docs.github.com/en/actions/concepts/security/artifact-attestations>
- Flathub: <https://docs.flathub.org/docs/for-app-authors/requirements>

Nicht von einer Anbieterseite bestätigt und darum als Annahme zu lesen: der
Euro-Preis bei Apple, die Folgen einer ausgelaufenen Apple-Mitgliedschaft,
die Befreiung der Organisationskonten vom 12-Tester-Test, das Verhalten von
SmartScreen bei Steam-Downloads, Flathubs KI-Regel, die Laufzeit des
Certum-Zertifikats.
