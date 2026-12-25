# Stand: Singularity (Server-Modus von subraum)

> **Nachtrag 2026-12-25, 12:15 UTC:** `main` ist lokal mit dem Feature-Branch zusammengeführt (Merge-Commit, Inhalt gleich dem Branch; davor liefen alle vier Stufen von `e2e/test-all.sh` und `e2e/singularity.sh` durch); gepusht wird vom Besitzer. Danach gebaut, nur Oberfläche: die sieben gewählten Punkte der Bedienbarkeit (B11): Entwürfe bleiben erhalten, Serverpasswort nur wenn nötig, Ungelesen-Punkt und Trennlinie, einheitliche Flüster-Wörter, ehrliche Stummschaltung, kleine Korrekturen. Frontend 392 Tests. Offen aus B11: die Mitgliederspalte je Kanal (Protokoll 13).
>
> **Nachtrag 2026-12-25, 10:30 UTC:** Chat-Gestaltung Schritt 1 (B15) ist gebaut und im Branch: Formatierungsleiste mit Tastenkürzeln, Emoji-Auswahl und `:`-Vorschläge, dazu durchgestrichen, Spoiler, Überschriften und farbiger Code. Kein Protokoll, kein Rollout. Frontend 386 Tests. App: `test-build/0.5.0-chat-f0bb1a7`. Die Textansicht wurde dabei erstmals gesehen, allerdings nur in einem Browser mit Beispieldaten, nicht in der App. Reaktionen sind entschieden und kommen mit Protokoll 13.
>
> **Nachtrag 2026-12-25, 10:16 UTC:** Kanalsymbole (B2), Erwähnungen Stufe 1 (B3) und die Rangregel beim Löschen fremder Nachrichten (B8) sind gebaut und im Branch; der Server mit der Rangregel läuft auf LXC 115 (Image `sym-67c63a6`, Protokoll 12 und Schema 11 unverändert, Sicherung `singularity-data-20261225-101632.tgz`). Geprüft: Server 375 + 4, Frontend 368, `e2e/text.sh` 24 Prüfungen. Passende App: `test-build/0.5.0-sym-67c63a6`. Gesehen hat auch diese Oberfläche niemand. Neu aufgenommen: B15 Chat-Gestaltung (Emoji, Reaktionen, Formatierungsleiste).
>
> **Nachtrag 2026-12-25, 09:55 UTC:** Nach dem Schreiben dieses Berichts wurde die Sichtbarkeit von Kategorien und Kanälen (B1) zusammengeführt, auf dem zusammengeführten Stand neu geprüft (Server 373 + 4, Protokoll 68, Client 283 + 30, Tauri-Schicht 130, Frontend 358, `e2e/text.sh` 24 Prüfungen, `e2e/whisper.sh` bestanden) und auf LXC 115 ausgerollt: Protokoll 12, Schema 11. Wo der Bericht unten „nicht ausgerollt“ und „Protokoll 11“ für den Testserver sagt, gilt das nicht mehr. Passende App: `test-build/0.5.0-vis-389c59c`. Gesehen hat die neue Oberfläche weiterhin niemand.

Stand: 2026-12-25, Commit `389c59c` (01:26 Uhr) auf dem Branch
`feat/singularity-fluestern`. Der Verlauf dahin steht in
[`Taetigkeiten.md`](Taetigkeiten.md).

Begriffe: **Singularity** ist der dauerhafte, selbst gehostete Server neben
dem Mesh. **Funk** ist die Sprache auf diesem Server, **Flüstern** das
Sprechen an eine gewählte Liste. **Protokollnummer:** Server und App
verbinden sich nur bei genau gleicher Nummer. **Schemanummer:** Stand der
Server-Datenbank; jede Umstellung geht nur vorwärts. **Testserver:** der
Container LXC 115 (`singularity.raumdock.org`). **Anforderungsliste:**
`docs/superpowers/plans/2026-12-25-anforderungen.md`, der Eingang für alles
Neue (Nummern A1, B1 … unten stammen von dort).

## 1. In einem Absatz

Auf dem Branch sind gebaut: Funk mit Flüstern, Commander und Führungskreis
(Teil 3), Textkanäle und Chat je Funkkanal mit Antworten, Dateien, Suche,
Linkvorschau und GIF-Suche (Teil 4), Rollen mit Rang, Entfernen, Bann,
Verschieben, Stummschalten, Bann nach Adresse, Besitzübertragung,
Serverpasswort aus der App, und seit heute die Sichtbarkeit von Kategorien
und Kanälen. Der Branch steht auf Protokoll 12 und Schema 11; der Testserver
läuft mit Protokoll 11 und Schema 10, die Sichtbarkeit ist dort also noch
nicht. Geprüft ist das alles durch Unit-Tests, Tests über echte Verbindungen
und Skripte ohne Bildschirm. **Am Bildschirm gesehen hat ein Mensch bisher
nur den Funk mit Flüstern und Führungskreis (am 2026-12-23 in der Mac-App).
Alles seit Teil 4 hat niemand laufen sehen.** Der nächste Schritt ist
zweigeteilt: Der Besitzer klickt den Stand auf dem Testserver durch
(Abschnitt 5), und die Sichtbarkeit wird nach einer Durchsicht ausgerollt;
danach folgen in der Reihenfolge der Anforderungsliste Kanalsymbole und
Erwähnungen.

## 2. Was gebaut ist

**Die wichtigste Einschränkung zuerst:** Die Spalte „Von einem Menschen
laufen gesehen“ steht fast überall auf **nein**. Die Oberfläche des
Server-Modus ist über Code, Logiktests und Skripte ohne Bildschirm
entstanden. Die React-Komponenten selbst haben keine Tests, und es gibt kein
Testgerüst, das die echte Oberfläche gegen einen Server fährt. „Geprüft“
heißt unten deshalb nie „am Bildschirm geprüft“, außer wo es dasteht.

| Bereich | Gebaut | Auf dem Testserver | Wie geprüft | Von einem Menschen laufen gesehen |
| --- | --- | --- | --- | --- |
| Fundament (Teil 1): Server, Identität, Einladung, Kanalbaum | ja, auf `main` | ja | Unit-Tests; `e2e/singularity.sh` (zuletzt 2026-12-23) | **nicht festgehalten** als eigene Prüfung; die Prüfpunkte im Plan von Teil 1 sind nicht abgehakt |
| Funk (Teil 2): Sprache im Kanal, Standard und Ende-zu-Ende, Rückfall auf WebSocket | ja, auf `main` | ja | Unit-Tests; `e2e/singularity.sh` mit `sg-load` in beiden Modi über UDP und Rückfall (zuletzt 2026-12-23); Lastmessung | **ja, teilweise:** Kanalfunk am 2026-12-23 in der Mac-App gegen Gegenstellen ohne Oberfläche. Die Prüfliste von Teil 2 (zwei Personen, Windows) ist nicht abgehakt |
| Flüstern, Commander, Führungskreis, Blockieren (Teil 3) | ja | ja | Unit-Tests; `e2e/whisper.sh` (80 Prüfungen, 2026-12-23); Flüsterläufe in `e2e/singularity.sh`; Lastmessung | **ja, teilweise:** beide Flüsterarten und der Führungskreis am 2026-12-23 in der Mac-App. **Offen:** die Prüfliste mit drei Personen und Windows (10 Punkte) |
| „Nur E2E senden“ und Vertrauen beim Flüstern im Client-Kern (SG-05, SG-06) | ja | ja | Kern- und Manager-Tests gegen einen echten Server | **nein** für den Stand nach der Korrektur; die Prüfung nach echter Unterbrechung ist offen |
| Tasten außerhalb von Windows, Einstellungen im Servermenü | ja | (nur App) | Build, Logiktests | nicht festgehalten |
| Textkanäle und Chat je Funkkanal (4a), Antworten | ja | ja | Unit-Tests; `e2e/text.sh` | **nein** |
| Dateien, Bilder, GIFs als Anhang (4b) | ja | ja | Unit-Tests; `e2e/text.sh` (Datei Byte für Byte, versiegelt auf der Platte, nach dem Löschen weg) | **nein** |
| Dateien ablegen und einfügen, „Chat“ in der Funk-Leiste | ja | (nur App) | Logiktests, Tests der Hülle | **nein** |
| Suche im Verlauf (4c) | ja | ja | Unit-Tests; `e2e/text.sh`; nach dem Rollout lieferte eine Suche Nachrichten | **nein** |
| Linkvorschau durch den Server (4c) | ja | ja, eingeschaltet | Unit-Tests | **nein**; auf dem Testserver auch ohne Oberfläche nicht geprüft |
| GIF-Suche bei KLIPY (4c) | ja | Schlüssel gesetzt | Logiktests gegen die Form einer einzigen echten Antwort | **nein**; der Auswahldialog hat aus der App noch nie mit KLIPY gesprochen |
| Rollen mit Rang, Entfernen, Bann, Verschieben, Bannliste, Moderationsprotokoll | ja | ja | Unit-Tests über echte Verbindungen | **nein**; auch nicht, ob Ziehen und Ablegen im App-Fenster jetzt geht. Kein Moderationsbefehl wurde auf dem Testserver ausgeführt |
| Serverpasswort aus der App | ja | ja | Unit-Tests | **nein**; auf dem Testserver wurde kein Passwort gesetzt |
| Stummschalten durch Moderatoren, Bann nach Adresse, Besitz übertragen (A1) | ja | ja | Unit-Tests; kein e2e-Skript | **nein**; auf dem Testserver nichts davon ausgeführt |
| Sichtbarkeit von Kategorien und Kanälen (B1) | ja, seit heute | **nein** | Unit-Tests über echte Verbindungen; `e2e/text.sh` (24 Prüfungen, 10 davon zum privaten Kanal) | **nein**; der Dialog wurde nie geöffnet |
| Gebündeltes Senden (`VOICE_SEND_BATCH`) | ja, abgeschaltet | ja, auf Vorgabe 1 | Unit-Tests mit Bündelgröße 1 und 32 | entfällt; **nicht gemessen** |

Dazu drei Dinge, die die Tabelle nicht zeigt:

- **`e2e/test-all.sh`, `e2e/singularity.sh` und `e2e/whisper.sh` liefen
  zuletzt am 2026-12-23, vor Teil 4.** Seitdem liefen die Unit-Tests aller
  Crates, Clippy, der Build der Oberfläche und `e2e/text.sh`. Ob Funk und
  Flüstern nach neun Protokollschritten in den Skripten noch durchlaufen,
  ist nicht geprüft. Die e2e-Skripte laufen nicht in der CI.
- **Nach jedem Rollout seit Teil 4 wurde auf dem Testserver nur geprüft:**
  gleiche Server-ID, `healthz` antwortet, ein Mitglied ohne Oberfläche meldet
  sich mit der neuen Protokollnummer an. Geschrieben wurde dort bewusst
  nichts (keine Testnachrichten in den Kanälen des Besitzers). Funk nach den
  Umstellungen ist auf dem Testserver nicht geprüft.
- Ob die Sichtbarkeit vor der Übernahme in den Branch von jemand anderem als
  dem bauenden Agenten durchgesehen wurde, ist nicht festgehalten. Der Plan
  sieht eine Durchsicht vor dem Rollout vor.

## 3. Was gerade läuft

- **B1 Sichtbarkeit:** in der Anforderungsliste „gebaut“; Durchsicht und
  Rollout stehen aus (Sicherung des Volumes, Image bauen, umstellen; Schema
  11 geht nur vorwärts). Für den Testserver braucht es danach einen neuen
  App-Build; der letzte Build (`0.5.0-mod2-d1c30a0`) spricht Protokoll 11.
- **Projektdokumentation:** Dieser Bericht, `Taetigkeiten.md` und
  `Anforderungen.md` entstehen gerade.
- Im Arbeitsverzeichnis liegen nicht eingecheckte Änderungen an der
  Statustabelle der Webseite (`server/init/src/i18n.rs`, `main.rs`) und
  Dateien des Besitzers oder Prüfers (`Securityfindings.md`,
  `Enhancements.md`, `docs/Singularity-Verschluesselung.md`, der
  Cloud-Vorschlag). Sie gehören nicht zu diesem Stand. Der Plan der
  Sichtbarkeit vermerkt, dass die Statustabelle der Webseite nicht
  angepasst wurde, weil nichts ausgerollt ist.

Sonst baut laut Anforderungsliste gerade niemand: Neben B1 läuft am
Protokoll nichts parallel.

## 4. Geplant oder entschieden, aber nicht gebaut

In der Reihenfolge der Anforderungsliste. „Entwurf“ und „Plan“ meinen die
Dateien unter `docs/superpowers/specs/` und `docs/superpowers/plans/`.

| Nr. | Was | Zustand |
| --- | --- | --- |
| A2 | Bots, nur Planung | Entschieden: HTTP-Schnittstelle mit Token, gegen die Empfehlung des Entwurfs. **Der Entwurf muss umgearbeitet werden**, dann Plan. |
| B2 | Kanalsymbole (Raute, Lautsprecher, zwei Sprechblasen) | Entwurf entschieden. **Plan fehlt**; er folgt, sobald B1 im Branch ist (das ist jetzt der Fall). Nur Oberfläche. |
| B3 | Erwähnungen mit @ und # | Entwurf entschieden (beide Stufen, drei Schalter, Rollen und alle nur mit eigenem Recht). **Plan fehlt.** Stufe 2 braucht einen Protokollschritt. Ein ungeplant begonnener, ungeprüfter Stand liegt im Git-Stash „unplanned: mentions“. |
| B4 | Forum (Teil 5) | Alle Fragen entschieden. **Der Entwurf muss auf echte Seiten umgearbeitet werden**, dann Plan. |
| B5 | Bildschirm- und App-Übertragung bis 4K (Teil 8) | Alle Fragen entschieden. **Der Entwurf muss umgearbeitet werden** (nur VP9/AV1, drei Systeme, mehrere Teilende), dann Versuche und Messung, dann Plan. |
| B6 | Bots bauen | wartet auf A2. |
| B8 | Rangregel beim Löschen fremder Nachrichten | Entschieden: gilt überall. **Plan fehlt** (kleiner Eingriff). Heute kann ein Moderator die Nachricht eines Besitzers löschen. |
| B9 | Community-Einstieg (Regeln, Interessen, automatische Rollen) | Alle Fragen entschieden. **Plan fehlt.** Im Plan zu klären: wer den Nachweis der Zustimmung einsehen darf und wie lange er bleibt. |
| B10 | Doku aufräumen | aufgenommen. `deploy/singularity/README.md` sagt an einer Stelle noch „Text gibt es noch nicht“. |
| B11 | Bedienbarkeit: sieben gewählte Punkte und eine Mitgliederspalte rechts, sortiert nach Rollen | aufgenommen, **Plan fehlt**. Ein Punkt braucht einen Protokollschritt: Wer einen eingeschränkten Kanal sieht, soll sehen, wer sonst Zugang hat. |

Aus der Teileliste des Dachentwurfs ohne Eintrag in der Anforderungsliste:

- **Teil 6, Rest:** Rechte je Kanal („alle lesen, nur manche schreiben“),
  Melden, Kubernetes-Manifest, Betreiber-Doku. Kein Entwurf.
- **Teil 7, Föderation** (Server teilen sich Textkanäle): Entwurf steht aus.
  Vorbereitet ist nur die Form der Nachrichten-ID und das Speichern von
  Änderungen als Ereignisse.
- **Singularity Cloud:** ein Vorschlag zur Entscheidung
  (`docs/superpowers/plans/2026-12-23-singularity-cloud.md`, nicht
  eingecheckt, Datei des Besitzers). Kein Code.

Die „vorgeschlagene Reihenfolge“ am Ende der Anforderungsliste nennt B8 bis
B11 nicht; ihre Stelle ergibt sich nur aus der Bemerkung „nach B1“.

## 5. Was der Besitzer prüfen muss

**Womit:** Testserver LXC 115 (Protokoll 11) und der App-Build
`test-build/0.5.0-mod2-d1c30a0`, wie in der neuesten Rollout-Notiz genannt.
Ältere Builds verbinden sich nicht mehr. Die Sichtbarkeit (Block F) geht erst
nach ihrem Rollout und mit einem neuen Build.

Die Blöcke A bis D gehen allein in einer Sitzung, wenn ein zweites Mitglied
zur Verfügung steht (ein zweites Gerät oder `sg-smoke`). Block E braucht
drei Personen.

### A. Text (aus dem Plan von 4a und seinen Nachträgen)

1. In einen Textkanal schreiben; bearbeiten; löschen (zweiter Klick).
2. Im Chat eines Funkkanals schreiben, während man dort spricht. Steht über
   dem Verlauf „Text und Dateien kann der Betreiber dieses Servers lesen.“,
   und im Ende-zu-Ende-Kanal zusätzlich der Satz zum Chat?
3. Ungelesen-Marken am Kanal; App neu starten: Stimmen sie noch?
4. „Antworten“ auf eine Nachricht; Sprung zur beantworteten Nachricht.
5. „Chat“ in der Funk-Leiste für den eigenen Kanal.
6. Ältere Nachrichten über den Knopf oben nachladen.

### B. Dateien, Suche, Vorschau, GIFs

7. Datei anhängen; ein Bild erscheint im Verlauf, Klick vergrößert; eine
   andere Datei lässt sich herunterladen.
8. Eine Datei ins Fenster ziehen; ein Bild aus der Zwischenablage einfügen.
9. Suche über dem Verlauf; einen Treffer anklicken.
10. Eine Nachricht mit Link senden: Erscheint die Vorschau mit Bild? Ein
    Klick öffnet den Systembrowser, nicht das App-Fenster.
11. GIF-Suche: Findet sie etwas (der Schlüssel ist im Testbetrieb, 100
    Abfragen je Stunde)? Der Geräteschalter „GIFs von KLIPY laden“.

### C. Moderation und Verwaltung

12. Rolle anlegen, Rechte und Rang setzen, einem Mitglied geben.
13. Rechtsklick auf ein Mitglied: Rollen, Entfernen und Bann mit Grund;
    Bannliste; Bann aufheben; Moderationsprotokoll lesen.
14. Ein Mitglied in einen anderen Funkkanal verschieben, über das Menü und
    durch Ziehen. Geht Ziehen und Ablegen im App-Fenster überhaupt (auch
    für Kanäle im Baum)?
15. Stummschalten und aufheben: Marke in Mitgliederliste und Kanalbaum, Zeile
    in der Funk-Leiste des Stummgeschalteten.
16. Bann mit Adresse (Schalter im Dialog); die Bannliste zeigt die Adresse.
    Achtung: Er sperrt alle, die von derselben Adresse kommen.
17. Serverpasswort setzen, ändern, entfernen; Beitritt eines neuen Mitglieds
    mit und ohne Passwort.
18. Besitz übertragen (mit Rückfrage). Auf dem Testserver nur mit einem
    Gegenüber, das ihn zurückgibt; sonst hilft nur der Befehl `owner-code`
    am Server.

### D. Funk allein (aus dem Sicherheitsplan)

19. Sendesperre nach echter Unterbrechung: „Nur E2E senden“ an, in einem
    Standard-Kanal zustimmen, WLAN aus, bis die Leiste „Unterbrochen“ zeigt
    (20 Sekunden), WLAN an. Der Hinweis mit „In diesem Kanal trotzdem
    senden“ muss wieder da sein und die Sprechtaste gesperrt. Kam
    „Unterbrochen“ und danach keine Frage, ist es ein Fehler in der
    Oberfläche.
20. Funk über UDP: Zeigt die Leiste „Im Funk“ `UDP` oder `Rückfall`? Die
    Quellen sagen dazu Widersprüchliches (Abschnitt 8).

### E. Funk zu dritt (Prüfliste von Teil 3; drei Personen, zwei Kanäle, mindestens eine unter Windows)

21. Durchsage in den anderen Kanal: dort gehört, im eigenen nicht; die
    Leiste zeigt „SENDET an …“; Hörer sehen `◂ … · Durchsage`.
22. Direktes Flüstern an eine Person; `◂ … · direkt`; die dritte hört nichts.
23. Blockieren: Die Liste des Blockierten zeigt den Empfänger als nicht
    erreichbar; eine Durchsage derselben Person kommt weiter an.
24. Der Besitzer ernennt je Kanal einen Commander; `◆` bei allen; der Knopf
    des Führungskreises erscheint; `◂ … · Führungskreis`; die Trupps hören
    nichts davon.
25. Status im Kanal umhängen; abgeben; weg nach dem Verlassen und nach einem
    Neustart des Servers.
26. Zwei Tasten gehalten: Die zuletzt gedrückte gewinnt; loslassen fällt
    zurück.
27. Globale Tasten unter Windows mit dem Spiel im Vordergrund; die
    Halte-Knöpfe unter Linux und macOS.
28. Ein Empfänger wechselt während des Flüsterns den Kanal: Der Ton kommt
    wieder, kein dauerhaftes „Schlüssel fehlt“.
29. WLAN aus und an beim Flüstern: Nach dem Wiedereintritt gehen die Listen,
    ohne den Editor zu öffnen.
30. Ein Ende-zu-Ende-Kanal und ein Standard-Kanal in einer Liste: Beide
    hören die Durchsage.

Dazu die Prüfliste von Teil 2 (zwei Personen, Windows-Build), soweit nicht
schon abgedeckt: Stumm und Taub beim Gegenüber sichtbar, Ende-zu-Ende an und
aus mit Hinweisen, Wechsel zwischen Mesh und Funk.

### F. Sichtbarkeit (erst nach Rollout von Protokoll 12)

31. Kanal anlegen mit „nur für“ eine Rolle; Schloss am Kanal; ein Mitglied
    ohne die Rolle sieht ihn nicht.
32. Das Beispiel aus der Anforderung: zwei Kategorien, zwei Rollen, drei
    Mitglieder, eines mit beiden Rollen.
33. Freigabe entziehen, während das Mitglied im Funkkanal steht: Es wird
    herausgenommen, mit „Du hast keinen Zugang mehr zu diesem Kanal.“
34. Dialog „Sichtbarkeit“: Rollenliste, Mitgliedersuche, „Wie die
    Kategorie“, der Satz „Wer Kanäle verwalten darf, sieht jeden Kanal.“

### G. Bedienbarkeit (Prüfliste des Reviews, 18 Punkte)

Die vollständige Liste steht am Ende von
`docs/superpowers/specs/2026-12-25-bedienbarkeit-review.md`. Sie bestätigt
oder widerlegt Befunde, die nur aus dem Code gelesen sind. Die Punkte, die
sich nicht schon mit A bis E erledigen: erster Kontakt mit frischem Profil
und ausgeschaltetem Server-Modus (1, 2); Beitritt mit leerem Passwortfeld
(3); ist beim ersten Betreten erkennbar, welche Taste spricht (4); Text und
Anhang nach kurzem Serverausfall und nach Kanalwechsel (5); Mitgliederliste
finden, wenn ein Textkanal offen ist (6); Neustart ohne „Passphrase merken“
(7); Ungelesenes auf einem anderen Server (8); Treffer auf eine alte
Nachricht (9); versehentlicher Kanalwechsel neben „Chat“ (10); Halte-Knopf
mit verrutschter Maus (12); Moderation aus dem Funkkanal heraus und nur mit
Tastatur (13); Besitzer werden nur nach den Texten der App (14);
Fehlertexte herbeiführen (15); KLIPY-GIF als reiner Leser (16); schmales
Fenster (17); 200 Mitglieder simulieren (18).

## 6. Offene Entscheidungen

- **SUB-07, Rechte der GitHub-Workflows:** geplant, nicht blind ausgeführt;
  ändert den Veröffentlichungsweg und braucht einen Test-Tag.
- **SUB-02, Herkunftsnachweis der Installer** (Attestierung): braucht einen
  Veröffentlichungslauf und `gh` auf der Zielmaschine.
- **e2e-Skripte in die CI aufnehmen?**
- **KLIPY-Produktivzugang** beantragen? Offen ist auch, dass KLIPY darum
  bittet, Ergebnisse nicht zu filtern, die App aber alles außer schlichten
  GIFs verwirft.
- **Singularity Cloud:** Vorschlag liegt vor; Preis, Kontingent, Katalog und
  Abrechnung sind dort als offen geführt.
- **Strenger Kanalmodus:** Ein geänderter bestätigter Fingerabdruck schließt
  heute nur vom Flüstern aus, nicht vom Schlüssel eines Ende-zu-Ende-Kanals.
  Der Sicherheitsplan führt das als Produktentscheidung.
- **Teil 4, nach Vorschlag gebaut, nie ausdrücklich entschieden:**
  Schreibrecht und Anhänge für die Rolle „Mitglied“ ab Werk; 25 MB je Datei
  und 10 GB je Server; Abruf nur für Mitglieder mit Sicht auf den Kanal;
  Verlauf und Dateien bleiben, bis jemand sie löscht.
- **Store-Richtlinie:** Vor Teil 6 gegen die Richtlinie des Microsoft Store
  prüfen, ob Melden und Blockieren Pflicht sind (offener Prüfpunkt des
  Dachentwurfs).
- **Zurückgestellt, nicht offen:** die Messung zum gebündelten Senden.
  Entschieden am 2026-12-23: später.

## 7. Bekannte Grenzen und Risiken

Was die Quellen selbst nennen.

**Vertraulichkeit**

- Text und Dateien kann der Betreiber des Servers lesen, auch im Chat eines
  Ende-zu-Ende-Funkkanals und in privaten Kanälen.
- Ein privater Kanal ist privat gegenüber Mitgliedern, nicht gegenüber
  Besitzer, Admins und jeder Rolle, die Kanäle verwalten darf.
- Im verschlüsselten Funkmodus kann ein böswilliger Betreiber ein
  Geistmitglied in einen Kanal setzen, das Schlüssel bekommt; verstecken
  kann er es nicht. Er kann den Modus ausschalten (sichtbar) und Schlüssel
  zurückhalten. Wer wann mit wem spricht oder flüstert, sieht der Server
  immer.
- Flüstern an eine Person erreicht sie auch in einem Kanal, den der
  Flüsternde nicht sieht; er erfährt dabei, dass sie im Funk ist (eine
  Kennung des Kanals, nicht den Namen). Das Moderationsprotokoll nennt
  Kanalnamen auch denen, die den Kanal nicht sehen.
- Die GIF-Suche geht aus der App direkt an KLIPY; KLIPY sieht IP-Adressen
  und Suchwörter der Mitglieder. Die Linkvorschau verrät der verlinkten
  Seite die Adresse des Servers.

**Technik**

- **Serverpasswort mit schnellem Hash** (SHA-256 mit Salz); ein langsamer
  bräuchte eine neue Abhängigkeit. Das Raten begrenzt nur die Drossel je
  Adresse.
- **Ein Bann nach Adresse trifft alle hinter der Adresse** (Haushalt,
  Wohnheim, Mobilfunk-NAT). Fehlt hinter einem Proxy `TRUSTED_PROXIES`,
  sperrt er alle aus. Schon Verbundene bleiben bis zum nächsten
  Verbindungsaufbau.
- **Eine Datei steht beim Übertragen ganz im Arbeitsspeicher**, bis zu vier
  gleichzeitig; der Server braucht bis zum Vierfachen von `FILE_MAX_MB`.
  Keine Grenze je Mitglied. Dateien werden nicht auf Schadsoftware geprüft.
- **Kein Volltextindex:** Die Suche läuft über die neuesten 20 000
  Nachrichten. Für einen Testserver in Ordnung, bei echten Mengen neu zu
  bewerten.
- **Linkvorschau:** Der Server baut selbst Verbindungen ins Internet auf.
  Das Vorschaubild wird nicht verkleinert, nur nach Größe und Art geprüft
  weitergereicht. Kein eigenes Limit, kein Zwischenspeicher.
- **Stummschaltung:** Wer den Server verlässt und mit neuer Einladung
  wiederkommt, ist ein neues Mitglied und nicht stumm.
- **Rangregel fehlt beim Löschen** fremder Nachrichten (B8).
- Eine ungesendete Nachricht geht verloren, wenn man den Kanal wechselt,
  bevor sie bestätigt ist (in B11 gewählt, nicht gebaut).
- Der Arbeitsspeicher des Servers blieb nach dem ersten vollen Kanal bei 68
  MiB; nicht untersucht.
- Die fest verdrahteten Annahmen über KLIPY stammen aus einer einzigen
  echten Antwort.

**Verfahren**

- **Fast die ganze Oberfläche ist ungesehen** (Abschnitt 2).
- **Verschobene Messungen:** gebündeltes Senden; 100 Teilnehmer über das
  Internet wurden nie gemessen (die Lastzahlen stammen aus dem internen Netz
  eines Rechners).
- **e2e-Skripte laufen nicht in der CI** und liefen für Funk und Flüstern
  zuletzt vor Teil 4.
- **Jede Schema-Umstellung ist eine Einbahnstraße.** Zurück geht es nur mit
  dem älteren Image und der Sicherung von davor; beides liegt je Rollout auf
  LXC 115.
- **Produktion:** Der Signalisierungsserver des Mesh läuft auf einem
  Hotfix-Zweig mit Mesh-Protokoll 2. Er darf nicht aus `main` oder diesem
  Branch neu gebaut werden, bevor eine App mit Mesh-Protokoll 3
  veröffentlicht ist; sonst sperrt er alle Nutzer der veröffentlichten App
  aus.
- **Die Baumaschine LXC 103 teilt Platte und Docker-Cache mit der
  Produktion**; am 2026-12-23 lagen dort etwa 23 GB Build-Cache bei 70 %
  Belegung.
- **Unsignierte Builds:** macOS, Android und Flatpak sind unsigniert; die
  Builds in `test-build/` sind lokale Entwicklungsstände.
- **Arbeit auf dem Notebook:** langsame Leitung; Hintergrund-Agenten brechen
  ab, wenn es schläft.
- Im Git-Stash liegt ungeprüfter Code zu Erwähnungen.

## 8. Zahlen

### Protokoll und Schema

| | Protokoll | Schema |
| --- | --- | --- |
| Branch `feat/singularity-fluestern` (`389c59c`) | 12 | 11 |
| Testserver LXC 115 (Image `mod2-d1c30a0`, seit 2026-12-24, 23:33 UTC) | 11 | 10 |
| `main` | 2 | nicht festgehalten |

Das Mesh hat eine eigene Protokollnummer (3 auf `main`, 2 in der
Produktion); sie hängt mit den Zahlen oben nicht zusammen.

### Tests (Stand des Plans der Sichtbarkeit und `CLAUDE.md`, 2026-12-25)

| Was | Anzahl |
| --- | --- |
| `singularity-protocol` | 68 |
| `subraum-singularity` (Server, mit `test-hooks`) | 373 + 4 |
| `singularity-client` | 283, dazu `sg-load` 30 |
| `src-tauri` (App-Hülle) | 130 |
| Oberfläche, reine Logik (vitest) | 358 in 14 Dateien |
| `init` (Signalisierungsserver des Mesh) | 145 |
| `companion-core`, `protocol` (Mesh) | 214, 18 (Stand von Teil 2) |
| Stream-Deck-Plugin | 59 |
| `e2e/text.sh` | 24 Prüfungen (2026-12-25) |
| `e2e/whisper.sh` | 80 Prüfungen (2026-12-23, seitdem nicht gelaufen) |

Clippy ist in beiden Cargo-Wurzeln ohne Warnung.

### Gemessene Last

Bedingungen: Server im Container LXC 115 mit 2 Kernen und 2 GB RAM,
Release-Build; Lastgenerator `sg-load` in einem eigenen Container auf
demselben Rechner; je Lauf 300 Sekunden; alle über UDP; 80-Byte-Frames alle
20 ms; echte Verschlüsselung. Internes Netz eines Rechners, also ohne
Paketverlust und ohne Laufzeit einer echten Leitung.

| Lauf (2026-12-23, mit Flüstern) | Zustellung | Verzögerung p50 / p99 / Maximum | CPU des Servers, Median / Spitze (100 % = ein Kern) | Arbeitsspeicher, Spitze | Ausgehend |
| --- | --- | --- | --- | --- | --- |
| 100 in einem Kanal, alle senden, Standard | 100 % | 15,5 / 21,1 / 69,8 ms | 51 % / 60 % | 70 MiB | 463 Mbit/s |
| 100 in einem Kanal, alle senden, Ende-zu-Ende | 100 % | 9,4 / 14,5 / 43,1 ms | 51 % / 68 % | 68 MiB | 463 Mbit/s |
| Durchsage: einer an 249 in 5 × 50, 2 Unbeteiligte | 100 %, 0 Frames bei Unbeteiligten | 9,4 / 11,1 / 23,9 ms | 13 % / 91 % | 86 MiB | 23 Mbit/s |

- Die Messung von Teil 2 am 2026-12-22 (ohne Flüstern) ergab für die ersten
  beiden Läufe p99 21,5 und 20,7 ms bei 59 % und 58 % CPU.
- Die Grenze ist die Leitung, nicht der Rechner: etwa 4,6 Mbit/s je Hörer,
  rund 460 Mbit/s ausgehend, wenn wirklich alle 100 gleichzeitig senden.
- Die Spitze von 91 % bei der Durchsage ist der Augenblick, in dem alle 252
  Teilnehmer gleichzeitig beitreten.
- Über das Internet gemessen wurde nur eine Gegenprobe mit 4 Teilnehmern und
  30 Sekunden (Teil 2).
- Mit einer Bündelgröße über 1 (`VOICE_SEND_BATCH`) wurde nichts gemessen.

### Widersprüche in den Quellen

- **UDP-Port des Testservers:** Der Plan von Teil 3 hält fest, dass UDP 8443
  vor dem Host verworfen wird und jeder Client über den Rückfall läuft. Die
  Arbeitsnotizen der Sitzung sagen, der Port sei am selben Tag beim Hoster
  geöffnet worden und funktioniere. Im Plan ist das nicht nachgetragen.
  Prüfpunkt 20 klärt es.
- **Admins und private Kanäle:** Die Anforderungsliste führt bei B1 noch
  „einer davon als Frage: Sehen Admins private Kanäle?“. Der Entwurf hat
  dazu einen Nachtrag vom 2026-12-25: entschieden, sie sehen alle.
- **GIF-Suche:** Der Entwurf von Teil 4 sagt unter „Entscheidungen“ noch
  „über den eigenen Server“. Gebaut ist nach der späteren Entscheidung vom
  2026-12-24 die Suche direkt aus der App.
- **`deploy/singularity/README.md`:** nennt für „Rollen und Moderation“
  Protokoll 10 (der Plan: Protokoll 9, Protokoll 10 ist das Serverpasswort)
  und sagt unter „Bekannte Grenzen“ noch „Text gibt es noch nicht“ (B10).
- **Stufen der Bildschirmübertragung:** Der Dachentwurf spricht von „ab
  420p“, die Entscheidung vom 2026-12-25 von 480p als kleinster Stufe.
- **Datum der letzten Rollouts:** Die Notizen nennen den 2026-12-24 (UTC),
  die Commits dazu tragen den 2026-12-25 (Ortszeit). Beides stimmt.

## 9. Wie dieser Bericht aktuell bleibt

Vor jeder Auffrischung neu lesen:

1. `git log --date=iso --pretty='%h %ad %s' main..HEAD` für den Kopf des
   Branches und das Datum.
2. `docs/superpowers/plans/2026-12-25-anforderungen.md` für Abschnitt 3, 4
   und 6.
3. Die jeweils neueste Rollout-Notiz („Rolled out …“) in den Plänen, zurzeit
   in `plans/2026-12-23-singularity-4a-text.md` und künftig in
   `plans/2026-12-25-singularity-sichtbarkeit.md`: Protokoll, Schema, Image,
   Sicherung, passender App-Build, geprüft und nicht geprüft.
4. Die „Done“-Notizen des zuletzt gebauten Plans für Testzahlen und für
   jeden Satz „nobody has seen“.
5. `CLAUDE.md` (Testzahlen, Protokollnummer) und
   `deploy/singularity/README.md` (Lasttabelle, Grenzen).
6. Die Abschnitte „Entschieden“ der Entwürfe unter `docs/superpowers/specs/`.
7. `docs/superpowers/plans/2026-12-22-security-review.md` für offene
   Sicherheitspunkte.

Die Spalte „Von einem Menschen laufen gesehen“ in Abschnitt 2 ändert sich
nur, wenn der Besitzer einen Block aus Abschnitt 5 durchgeklickt hat und das
Ergebnis im zugehörigen Plan vermerkt ist.
