# Singularity (Server)

Dauerhafter Server für Mitgliederliste, Rollen und Kanalstruktur einer
subraum-Gruppe. Sprache (ab Teil 2) wird Ende-zu-Ende verschlüsselt über den
Server geleitet: Der Betreiber kann nicht mithören, sieht aber, wer wann an wen
sendet. Text (ab Teil 4) ist für den Betreiber lesbar.

## Starten

```sh
cd deploy/singularity
cp .env.example .env        # DATA_KEY eintragen (mindestens 16 Zeichen)
docker compose up -d --build
```

Der Build-Kontext ist das Repo-Root. Die Daten liegen im Volume
`singularity-data` (`/data`), der Container läuft als Benutzer `singularity`
(uid 10001), nicht als root.

`docker-compose.yml` veröffentlicht fest Port **8443** (TCP und UDP), unabhängig
von `PORT` in der `.env`. Wer `PORT` ändert, muss die `ports:`-Zeilen in
`docker-compose.yml` mit ändern, sonst ist der Server von außen nicht erreichbar.

Der Server bringt sein eigenes TLS-Zertifikat mit (selbstsigniert, beim ersten
Start erzeugt und im Volume gespeichert). Dessen Fingerabdruck steht im Log und
gehört in den Einladungslink, damit Clients dem Zertifikat vertrauen können:

```sh
docker compose logs singularity | grep "TLS fingerprint"
```

## Besitzer werden

Solange der Server keinen Besitzer hat, schreibt er beim Start einen
einmaligen Code ins Log:

```sh
docker compose logs singularity | grep "OWNER CODE"
# OWNER CODE: 7KQ4-M2XD-9WTE
```

Wer sich zuerst registriert und diesen Code im Client eingibt, wird Besitzer
(alle Rechte). Der Code gilt einmal. Ist schon ein Besitzer da, erzeugt ein
Neustart keinen neuen Code.

**Solange es keinen Besitzer gibt, erzeugt jeder Neustart einen NEUEN Code und
macht den vorigen ungültig.** `grep "OWNER CODE"` zeigt dann mehrere Zeilen;
gültig ist nur die letzte:

```sh
docker compose logs singularity | grep "OWNER CODE" | tail -1
```

Einen **neuen Code** (zusätzlicher Besitzer, oder der alte ging verloren)
gibt es auf Abruf, auch bei laufendem Server:

```sh
docker compose exec singularity subraum-singularity owner-code
```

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

## Einstellungen (Umgebung / `.env`)

| Variable | Standard | Bedeutung |
| --- | --- | --- |
| `DATA_KEY` | – (Pflicht) | Schlüssel der Datenbank, mindestens 16 Zeichen |
| `DATA_DIR` | `/data` | Ordner der Datenbank und des Zertifikats |
| `PORT` | `8443` | Port des Servers |
| `VOICE_PORT` | `8443` | Port der Sprachverbindungen (Teil 2) |
| `TLS_CERT`, `TLS_KEY` | leer | eigenes Zertifikat, nur zusammen; die Dateien müssen für uid 10001 lesbar sein |
| `TLS_SAN` | leer | zusätzliche Namen/IPs im selbstsignierten Zertifikat |
| `PLAIN_HTTP` | aus | `1` = Klartext, TLS macht ein Proxy |
| `SERVER_PASSWORD` | leer | Passwort zusätzlich zur Einladung |
| `TRUSTED_PROXIES` | leer | Proxys (IPs/CIDR, IPv4/IPv6), deren `X-Forwarded-For` gilt; leer = nur Loopback |
| `ALLOW_PLAINTEXT_DATA` | aus | `1` = unverschlüsselte Datenbank, nur Entwicklung |

Ohne `DATA_KEY` startet der Server nicht. Ein ungültiger Eintrag in
`TRUSTED_PROXIES` ist ein Startfehler.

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
den Betreiber lesbar. Sprache (Teil 2) wird über den Server geleitet, ist aber
Ende-zu-Ende verschlüsselt: Der Server leitet versiegelte Pakete weiter und
kann nicht mithören. Er sieht dabei die Metadaten, also wer wann an wen
sendet.

## Wartung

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
