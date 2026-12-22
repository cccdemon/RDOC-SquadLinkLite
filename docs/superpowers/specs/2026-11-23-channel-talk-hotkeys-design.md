# Gezielt in Channels sprechen (Channel-Hotkeys + Talk-to-all) — Design

Stand: 2026-11-23 · Größe: Projekt (Protokoll, Engine, Tauri-Shell, UI)

## Absicht

Wer einen Einsatz leitet, sitzt in seinem eigenen Channel und will einzelne
Trupps oder alle ansprechen, ohne den Channel zu wechseln. Heute geht das nur
über Umschalten: Man verlässt den eigenen Channel, hört dort nichts mehr und
taucht bei allen im Roster woanders auf.

## Was heute da ist

- Benannte Channels („Frequenzen“) pro Raum: anlegen, wechseln, löschen,
  geteiltes Verzeichnis (max. 64), Start „Funk 1“. Jeder steht auf genau einem
  Channel („Heimat-Channel“) und hört nur Leute, die dort stehen.
- Der Empfänger filtert: `ChanState::hears(peer)` (`companion-core/src/lib.rs`)
  vergleicht den vom Sprecher angesagten Channel mit dem eigenen;
  `mesh.rs` fragt das pro RTP-Paket ab. Tonpakete tragen kein Ziel.
- Ton wird einmal kodiert und einmal mit dem Raum-Schlüssel versiegelt
  (`RoomAudio::seal_outbound`), dann an alle Peers verteilt.
- Hotkeys: zwei PTT-Tasten und Channel vor/zurück, je feste Zweier-Arrays in
  `src-tauri/src/lib.rs`, global nur unter Windows (Raw Input), Zuweisung in
  den Einstellungen.

## Ziele

1. **Channel-Sprechtaste.** Rechtsklick auf einen Channel-Chip in der
   Hauptansicht → Taste zuweisen. Solange die Taste gehalten wird, hört mich
   dieser Channel. Ich bleibe in meinem Heimat-Channel und höre ihn weiter.
2. **Nur das Ziel hört mich** (Entscheidung Torsten, 2026-11-23): Halte ich
   die Taste für B und stehe in A, hört A nichts. Die normale PTT-Taste
   bleibt für A. Mehrere Tasten gleichzeitig = Vereinigung der Ziele.
3. **Talk-to-all-Taste.** Eine Taste, mit der mich jeder im Raum hört, egal
   auf welchem Channel.
4. **Zuweisung in der Hauptansicht**, nicht in den Einstellungen.
5. **Empfänger verstehen, was passiert.** Spricht jemand von außerhalb in
   meinen Channel oder an alle, zeigt das Roster das an.

## Nicht-Ziele

- Mehrere Channels gleichzeitig **hören**.
- Rollen oder Rechte (wer wen anfunken darf). Es gibt keine Konten; jeder
  darf jeden Channel und „alle“ anfunken.
- Vertraulichkeit zwischen Channels. Wie bisher bekommt jeder im Raum alle
  Pakete und den Raum-Schlüssel; der Filter sitzt beim Empfänger.
- Stream-Deck-/Steuer-API-Befehle für gezieltes Sprechen (Folgeschritt).
- Serverloser 1:1-Modus: eigener Tonpfad ohne Raum-Schlüssel, bleibt
  unberührt.
- Globale Hotkeys auf Linux/macOS.

## Anti-Ziele

- Gezielte Ansprache darf nie im Heimat-Channel hörbar werden, auch nicht für
  die ersten Millisekunden nach dem Tastendruck. (Einzige geduldete Unschärfe:
  siehe „Ziel gilt ab Kodierung“ unter Technik.)
- Einmal kodieren, einmal versiegeln bleibt. Kein zweiter Encoder, kein
  Versiegeln pro Ziel.
- Kein Kompatibilitätspfad für alte Clients (Projektregel).
- Mikro stumm heißt stumm, auch für Channel- und Alle-Tasten.

## Ansätze

1. **Ziel im Tonpaket** — gewählt (meine Entscheidung; Torsten hat über
   Ergebnisse gesprochen, nicht über den Weg). Jedes Paket trägt vor den
   Opus-Daten einen kleinen Kopf mit dem Ziel, innerhalb des versiegelten
   Teils. Der Empfänger entscheidet pro Paket. Exakt ab dem ersten Paket,
   fälschungssicher, einmal versiegeln bleibt. Preis: 1 Byte pro Paket bei
   normalem Sprechen (≈0,4 kbit/s), 5 Byte bei einem Ziel-Channel; neues
   Paketformat → `PROTOCOL_VERSION` 3.
2. **Ziel über den Datenkanal ansagen** („ich spreche jetzt zu B“), Empfänger
   filtert danach. Kein Zusatz pro Paket, aber Ansage und Ton laufen auf
   getrennten Wegen: Kommt die Ansage später als der Ton, hört der
   Heimat-Channel den Anfang mit oder B verpasst ihn. Verstößt gegen das
   erste Anti-Ziel. Braucht ebenfalls einen Versionssprung.
3. **Taste schaltet kurz den Channel um** und beim Loslassen zurück. Keine
   Protokolländerung, aber ich höre meinen Channel währenddessen nicht, springe
   bei allen im Roster hin und her, dasselbe Zeitproblem wie bei 2, und
   Talk-to-all ginge damit gar nicht.

## Verhalten

### Sprechen

| Gehalten | Wer hört mich |
| --- | --- |
| PTT (wie heute, inkl. Einrasten per Doppeltipp) | mein Heimat-Channel |
| Taste von Channel B | nur B |
| Taste von B + Taste von C | B und C |
| PTT + Taste von B | Heimat-Channel und B |
| Talk-to-all | alle im Raum |

- Channel- und Alle-Tasten sind reine Halte-Tasten, kein Einrasten (meine
  Entscheidung: Ein versehentlich eingerastetes „an alle“ wäre teuer).
- Taste für den eigenen Heimat-Channel wirkt wie PTT.
- Mikro-Stummschaltung sperrt alle Sprechtasten.
- Ein Ziel-Channel ohne Leute: Es wird trotzdem gesendet, niemand hört es.

### Hauptansicht (Channel-Leiste)

```
📻 Kanal · Funk 1
[ 📢 Alle · F9 ]  [ Funk 1 · 3 ]  [ Alpha · 4 · F5 ]  [ Bravo · 2 ]
                                     └ Rechtsklick:
                                        Sprechtaste zuweisen…
                                        Sprechtaste entfernen
                                        Kanal entfernen (nur wenn leer)
```

- Neuer fester Chip „📢 Alle“ am Anfang; Rechtsklick wie bei Channels.
- Die zugewiesene Taste steht am Chip.
- „Zuweisen…“ → Chip zeigt „Drücke Taste / Maus / Gamepad…“, nächste Eingabe
  wird gebunden (gleicher Mechanismus wie beim PTT-Belegen, inkl.
  Modifier-Kombinationen). Esc bricht ab (neu; heute würde Esc gebunden).
- Solange ich in ein Ziel spreche, leuchtet dessen Chip.
- Linksklick wechselt wie bisher den Heimat-Channel.
- Die bisherigen Hotkey-Einstellungen (PTT, vor/zurück) bleiben, wo sie sind.

### Tastenkollisionen (meine Entscheidungen)

Die Shell duldet heute zusätzlich gehaltene Modifier (`mods_ok`): Liegt PTT
auf `F8` und ein Channel auf `Strg+F8`, würden beide auslösen und der
Heimat-Channel hörte die gezielte Ansprache mit. Deshalb:

- **Gleiche Grundtaste = Kollision**, unabhängig von Modifiern (`F8` und
  `Strg+F8` schließen sich aus). Die PTT-Erkennung selbst bleibt unverändert.
- **Kollision mit der ersten PTT-Taste: Zuweisung wird abgelehnt**, mit
  Hinweis. Diese Taste kann heute nicht unbelegt sein (fällt auf `F8` zurück).
- **Kollision mit allem anderen** (zweite PTT-Taste, vor/zurück, anderer
  Channel, Alle): Die neue Zuweisung gewinnt, die alte wird entfernt, ein
  Hinweis sagt das.
- Dieselbe Prüfung gilt umgekehrt, wenn in den Einstellungen PTT oder
  vor/zurück neu belegt wird.

### Halte-Knopf am Chip (alle Plattformen)

Jeder Channel-Chip trägt einen kleinen 🎙-Knopf: Maus oder Finger gedrückt
halten = in diesen Channel sprechen. Der „📢 Alle“-Chip ist selbst so ein
Halte-Knopf. Das ist der Weg ohne globale Hotkeys (Linux, macOS, Android,
Projektregel „Windows-only braucht Ersatz“) und unter Windows der Weg ohne
zugewiesene Taste. „Sprechtaste zuweisen“ im Kontextmenü gibt es nur unter
Windows; auf Android gibt es kein Kontextmenü (Löschen bleibt das „×“).

### Empfänger

- **Marke:** Spricht jemand, der nicht in meinem Channel steht, zu mir, wird
  seine Roster-Zeile für die Dauer nicht abgeblendet und trägt eine Marke:
  „➜ an euren Kanal“ oder „📢 an alle“.
- **Funk-Klick:** ertönt, wenn ich jemanden tatsächlich zu hören beginne, also
  auch bei gezielter Ansprache von außen, und nicht, wenn ein Channel-Kollege
  gerade woandershin spricht.
- **„Sendet“-Anzeige bleibt raumweit** (meine Entscheidung): Wie heute sieht
  jeder im Raum, dass jemand sendet, auch ohne ihn zu hören. Der eigene Trupp
  sieht also, dass die Leitung gerade spricht, hört sie aber nicht. Wohin sie
  spricht, erfährt der Server nicht.

### Speicherung

Zuweisungen liegen lokal (`localStorage`), nach kanonischem Channel-Namen:
„Alpha“ behält seine Taste über Sitzungen und Räume hinweg. Existiert der
Channel in der Sitzung nicht, ruht die Taste. Höchstens 16 Sprechtasten
(meine Entscheidung, hält die Prüfung pro Tastenereignis billig).

## Technik

### Paketformat (Protokoll 3)

Vor den Opus-Daten, im Klartext, der versiegelt wird (bzw. im rohen Paket
vor dem ersten Schlüssel), steht ein Zielkopf:

```
Byte 0:  Bit 0 = HOME, Bit 1 = ALL, Bits 2–5 = Anzahl n der Ziel-Tags (0–8)
danach:  n × 4 Byte Ziel-Tag = die ersten 4 Byte von SHA-256(kanonischer Name)
```

- Empfänger spielt ein Paket, wenn `ALL`, oder `HOME` und die bisherige Regel
  `hears(peer)` zutrifft, oder das Tag des eigenen Channels unter den Zielen
  ist.
- Kein Bit gesetzt und keine Tags, unbekannte Bits, zu kurzer Kopf: Paket
  verwerfen.
- Tag statt Name wegen der Größe; bei höchstens 64 Channels ist eine Kollision
  praktisch ausgeschlossen, und sie würde nur dazu führen, dass ein Channel
  mithört, was ohnehin nicht vertraulich ist.
- Die Prüfung muss nach dem Entsiegeln stattfinden (heute steht `hears` davor).
- `PROTOCOL_VERSION` 2 → 3, mit Eintrag in der Versionshistorie im Kommentar.
  Der Signaling-Server ändert sein Verhalten nicht, muss aber mit derselben
  Version gebaut und zusammen mit dem Release ausgerollt werden.

### Engine

- Sendezustand wird von „an/aus“ zu einem Ziel: `{ home, all, channels }`.
  Gesendet wird, solange das Ziel nicht leer ist. `set_transmit`/
  `toggle_transmit` bleiben und setzen `home`.
- **Ziel gilt ab Kodierung.** Kodieren und Versiegeln sind getrennte Tasks mit
  einer Warteschlange dazwischen (`lib.rs`, Seal-Task an `opus_rx`). Das Ziel
  wird deshalb beim Kodieren an den Frame geheftet und reist mit ihm durch die
  Warteschlange; das Versiegeln liest nie den aktuellen Zustand. Geduldete
  Unschärfe: Wer ohne Pause von der B-Taste auf PTT wechselt und dabei
  weiterspricht, dessen letzte ein bis zwei Frames (Vorlauf der
  Rauschunterdrückung, ≤ 40 ms) können schon das neue Ziel tragen. Beim
  Drücken einer Taste aus der Ruhe gibt es das nicht.
- **„Sendet“ läuft weiter über den Server** (`ClientMsg::Ptt`, unverändert,
  ohne Ziel): aktiv, solange irgendein Ziel aktiv ist.
- **Marke und Klick kommen aus den Paketen**, nicht aus `ServerMsg::Ptt`: Der
  Empfangspfad meldet der Engine, dass er von einem Peer Pakete spielt und
  mit welcher Art Ziel (Heimat, gezielt, alle); nach einer Pause, die
  DTX-Lücken übersteht, erlischt das. Der Klick in `ServerMsg::Ptt` entfällt
  zugunsten dieses Signals. `Participant` bekommt dafür ein Feld.
- `UiEvent::Status.transmitting` bleibt „irgendein Ziel aktiv“.

### Tauri-Shell

- Neben den festen PTT- und Vor/Zurück-Slots eine dynamische Liste
  Sprechtasten: Kennung (`"all"` oder kanonischer Channel-Name) → Tastencode.
- Kommandos nach dem bestehenden Muster: Liste setzen, Erfassen starten;
  Ereignisse: „gebunden“ (Kennung, Code) und „gedrückt/losgelassen“ (Kennung).
  Eingaben werden an der IPC-Grenze geprüft wie die bestehenden
  (`binding_code`, `valid_channel`).
- Wie bisher besitzt die WebView die Sprechlogik (Stumm-Sperre, Einrasten):
  Sie bildet aus den gehaltenen Tasten das Ziel und schickt es an die Engine.
- Schneller Pfad wie bei `CHAN_ANY_BOUND`: ohne Sprechtasten keine Sperre pro
  Eingabeereignis.

### Tests

- Zielkopf kodieren/dekodieren und die Entscheidung „spielen oder nicht“ als
  reine Funktionen mit Unit-Tests (alle Zeilen der Tabelle oben, plus
  fehlerhafte Köpfe).
- Shell: Bindungsliste, Kollisionen, Erfassen, Kanten nur bei Wechsel.
- Frontend: Zuweisungs-Map (laden, speichern, stehlen, Obergrenze) als reine
  Helfer in `src/lib/` mit vitest.
- Clippy `-D warnings` bleibt sauber, `bash e2e/test-all.sh` grün.

## Dem Umsetzer überlassen

- Namen der neuen Kommandos, Ereignisse, Typen und Dateien.
- Ob der Zielkopf in `crypto.rs` oder `mesh.rs` gebaut wird.
- Gestaltung des Kontextmenüs und der Chip-Marken im vorhandenen Stil.
- Ob `e2e/run.sh` um einen gezielten Sprechfall erweitert wird.

## Auslieferung

Protokollsprung → eigenes Release mit Server-Deploy. `CHANGELOG.md` (deutsch,
unter „Unveröffentlicht“) und `README.md` bekommen die Funktion beschrieben;
`CLAUDE.md` den neuen Protokollstand.
