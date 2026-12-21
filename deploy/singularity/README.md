# Singularity (Server)

Dauerhafter Server für Mitgliederliste, Rollen und Kanalstruktur einer
subraum-Gruppe. Sprache läuft weiterhin direkt zwischen den Teilnehmern (P2P);
der Server sieht keine Audiodaten.

## Starten

```sh
cd deploy/singularity
cp .env.example .env        # DATA_KEY eintragen (mindestens 16 Zeichen)
docker compose up -d --build
```

Der Build-Kontext ist das Repo-Root. Die Daten liegen im Volume
`singularity-data` (`/data`), der Container läuft als Benutzer `singularity`
(uid 10001), nicht als root.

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
über die Adresse des Proxys. Ohne weiteres würde die Begrenzung „pro IP“
(höchstens 8 unfertige Verbindungen, 10 Fehlversuche in 10 Minuten) alle
Mitglieder gemeinsam treffen. Mit `TRUSTED_PROXIES` glaubt der Server dem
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
| `TLS_CERT`, `TLS_KEY` | leer | eigenes Zertifikat, nur zusammen |
| `TLS_SAN` | leer | zusätzliche Namen/IPs im selbstsignierten Zertifikat |
| `PLAIN_HTTP` | aus | `1` = Klartext, TLS macht ein Proxy |
| `SERVER_PASSWORD` | leer | Passwort zusätzlich zur Einladung |
| `TRUSTED_PROXIES` | leer | Proxys (IPs/CIDR, IPv4/IPv6), deren `X-Forwarded-For` gilt; leer = nur Loopback |
| `ALLOW_PLAINTEXT_DATA` | aus | `1` = unverschlüsselte Datenbank, nur Entwicklung |

Ohne `DATA_KEY` startet der Server nicht. Ein ungültiger Eintrag in
`TRUSTED_PROXIES` ist ein Startfehler.

## Verschlüsselung

Die Datenbank ist mit `DATA_KEY` verschlüsselt (SQLCipher).

- **`DATA_KEY` verloren heißt Daten verloren.** Es gibt keine Wiederherstellung.
  Den Schlüssel getrennt vom Server sichern, zum Beispiel im Passwortmanager.
- Der Schlüssel schützt die Datei, nicht den laufenden Server: Wer den Host
  oder den Container kontrolliert, hat auch den Schlüssel im Speicher.
  **Die Platte des Hosts verschlüsseln.**
- **Backups des Volumes dürfen die `.env` nicht enthalten**, sonst liegt der
  Schlüssel neben den Daten und die Verschlüsselung bringt nichts.
- Den Schlüssel nicht ändern: ein falscher `DATA_KEY` wird erkannt, der Server
  startet nicht und fasst die Datei nicht an.

Was der Betreiber lesen kann: Text (Teil 4) liegt auf dem Server und ist für
den Betreiber lesbar. Sprache (Teil 2) läuft direkt zwischen den Teilnehmern
und ist für den Betreiber nicht lesbar.

## Wartung

- Gesundheitsprüfung: `GET /healthz` antwortet `ok`. Das Image enthält kein
  `curl`; eine Prüfung in Compose braucht ein eigenes Werkzeug.
- Stoppen: `docker compose stop` (SIGTERM, der Server schließt sauber).
- Die Datenbank liegt in `/data/singularity.db`; Zertifikat und Schlüssel des
  selbstsignierten Zertifikats daneben (`tls-cert.pem`, `tls-key.pem`).
