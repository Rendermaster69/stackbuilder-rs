# Installeren en uitrollen

Drie manieren om StackBuilder RS te gebruiken: de **desktop-app** (één gebruiker, werkt
offline), de **server** (team en CRM, via de browser en de API) en de **CLI** (scripts).
Alle drie gebruiken dezelfde rekenmotor. Zie [ARCHITECTURE.md](ARCHITECTURE.md) voor de opbouw.

## 1. Desktop op Windows

1. Download van de GitHub-release:
   - `StackBuilder RS_<versie>_x64-setup.exe`: installeert per gebruiker, geen
     beheerdersrechten nodig;
   - `StackBuilder RS_<versie>_x64_en-US.msi`: installatie per computer (voor uitrol via
     Intune, GPO en dergelijke).
2. Start **StackBuilder RS** vanuit het Startmenu. De app start een lokale rekenserver op
   `127.0.0.1` (vrije poort, willekeurige sleutel) die alleen vanaf deze computer bereikbaar
   is; er gaat niets over het netwerk.
3. WebView2 zit standaard in Windows 10 en 11. Ontbreekt het, dan downloadt de installer het
   (internet nodig).
4. Zolang de installers niet digitaal ondertekend zijn, waarschuwt SmartScreen: kies
   *Meer informatie* en dan *Toch uitvoeren*. Ondertekenen kan later in
   `app/src-tauri/tauri.conf.json` (`bundle.windows`) met een codesigning-certificaat in de
   CI-secrets.

**Gegevens** staan in `%APPDATA%\stackbuilder-rs\StackBuilderRS\data` (klantprofielen,
instellingen, artikelen, berekeningen). Maak een back-up door die map te kopiëren. Bij de
eerste start worden de klantprofielen van de oude StackBuilder-plugin
(`Documenten\StackBuilder-resultaten\klanten.json`) overgenomen als dat bestand bestaat.

**Problemen zoeken:** het logbestand staat in
`%LOCALAPPDATA%\com.stackbuilder-rs.desktop\logs\stackbuilder-desktop.log`. Meer detail krijgt
u door de app te starten met `RUST_LOG=debug`:

```powershell
$env:RUST_LOG = "debug"; & "$env:LOCALAPPDATA\StackBuilder RS\stackbuilder-desktop.exe"
```

(Het pad hangt af van de gekozen installer; de MSI installeert in `C:\Program Files`.)

## 2. Server op Windows (team / CRM)

```powershell
# sterke sleutel maken (één per gebruiker of systeem)
$key = -join ((1..32) | ForEach-Object { '{0:x2}' -f (Get-Random -Max 256) })
stackbuilder serve --bind 0.0.0.0:7878 --api-key $key --data-dir D:\StackBuilder\data
New-NetFirewallRule -DisplayName "StackBuilder RS" -Direction Inbound -Protocol TCP -LocalPort 7878 -Action Allow
```

- Zonder API-sleutel weigert de server op een netwerkadres te starten (alleen met
  `--insecure`, niet doen buiten een testnetwerk). Meerdere sleutels: herhaal `--api-key`, of
  zet ze met komma's in de omgevingsvariabele `SB_API_KEYS` (dan staan ze niet in de
  procesregel). Zo ook `SB_BIND` en `SB_DATA_DIR`.
- Collega's openen `http://<server>:7878/?token=<hun sleutel>`; het CRM stuurt de sleutel mee
  als header `x-api-key` (of `Authorization: Bearer`). Zie [API.md](API.md).
- Automatisch starten: maak een geplande taak *Bij het opstarten* die bovenstaande
  `stackbuilder serve`-regel uitvoert onder een serviceaccount, of gebruik een
  service-wrapper zoals NSSM. Stoppen met Ctrl-C (of het stoppen van de taak) rondt lopende
  verzoeken netjes af.
- Alle opties: `stackbuilder serve --help`.

## 3. macOS

- Desktop: open de `.dmg` en sleep **StackBuilder RS** naar *Apps*. Zolang de app niet
  ondertekend en genotariseerd is, start u hem de eerste keer met rechtsklik, *Open*, of:
  `xattr -dr com.apple.quarantine "/Applications/StackBuilder RS.app"`.
- Gegevens: `~/Library/Application Support/com.stackbuilder-rs.StackBuilderRS`.
- CLI: pak `stackbuilder-<versie>-aarch64-apple-darwin.tar.gz` (Apple silicon) of
  `x86_64-apple-darwin` (Intel) uit en zet `stackbuilder` in het `PATH`.

## 4. Linux

- Desktop: `.AppImage` (uitvoerbaar maken en starten) of `.deb`
  (`sudo apt install ./StackBuilder*_amd64.deb`). Vereist WebKitGTK 4.1.
- Gegevens: `~/.local/share/stackbuilderrs`.
- Server als systemd-dienst (`/etc/systemd/system/stackbuilder.service`):

```ini
[Unit]
Description=StackBuilder RS
After=network-online.target

[Service]
User=stackbuilder
EnvironmentFile=/etc/stackbuilder.env
ExecStart=/usr/local/bin/stackbuilder serve --bind 127.0.0.1:7878 --data-dir /var/lib/stackbuilder
KillSignal=SIGINT
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

Zet de sleutels in `/etc/stackbuilder.env` (`SB_API_KEYS=sleutel1,sleutel2`, rechten 600) en
start met
`sudo systemctl enable --now stackbuilder`.

## 5. Docker

```bash
docker build -t stackbuilder-rs .
docker run -d --name stackbuilder --restart unless-stopped \
  -p 127.0.0.1:7878:7878 \
  -e SB_API_KEYS="sleutel-crm,sleutel-team" \
  -v stackbuilder-data:/data \
  stackbuilder-rs
```

| Variabele | Betekenis |
| --- | --- |
| `SB_API_KEYS` | API-sleutels, gescheiden door komma's (verplicht) |
| `SB_DATA_DIR` | datamap (standaard `/data`, een volume) |
| `SB_CORS_ORIGINS` | extra toegestane browser-origins, gescheiden door komma's |
| `SB_WEBHOOK_ALLOW_LOCAL` | `1`: webhooks mogen naar loopback- en link-local adressen (alleen als het CRM op dezelfde machine draait) |
| `RUST_LOG` | logniveau (standaard `info`) |

Het standaardcommando is `stackbuilder serve --bind 0.0.0.0:7878`; andere commando's kunnen
ook, bijvoorbeeld `docker run --rm stackbuilder-rs presets`.

De container draait als gebruiker zonder rechten (uid 10001); gebruikt u een map op de host
in plaats van een volume, maak die dan schrijfbaar voor uid 10001. `docker stop` stuurt SIGINT,
waarop de server netjes afsluit. Health check: `GET /api/v1/health` (zonder sleutel).
Back-up: kopieer het volume (`docker run --rm -v stackbuilder-data:/data -v "$PWD":/b
debian:bookworm-slim tar czf /b/stackbuilder-data.tgz -C /data .`).

De server schrijft zijn bestanden atomisch (tijdelijk bestand, naar schijf geschreven, dan
hernoemd). Is `products.json`, `settings.json` of `klanten.json` bij het starten toch
onleesbaar (bijvoorbeeld na een handmatige wijziging met een tikfout), dan zet de server het
bestand opzij als `<naam>.corrupt-<tijd>`, meldt dat in het log (niveau ERROR) en start met
een lege lijst. Herstel het bestand daarna uit die kopie of de back-up. Lukt het opzij zetten
niet, dan start de server niet, zodat er niets wordt overschreven.

## 6. Achter een reverse proxy met TLS

Zet de server buiten het eigen netwerk altijd achter een proxy die HTTPS afhandelt, en laat
de server zelf alleen lokaal luisteren (`--bind 127.0.0.1:7878`, of in Docker
`-p 127.0.0.1:7878:7878`).

Let op: luistert de server op een **loopback-adres**, dan accepteert hij alleen een lokale
`Host`-header (bescherming tegen DNS-rebinding). De proxy moet dan de upstream-host doorgeven,
zoals in de voorbeelden hieronder. In Docker (bind `0.0.0.0` in de container) speelt dit niet.

**Caddy** (haalt zelf een Let's Encrypt-certificaat):

```caddy
stackbuilder.example.com {
    request_body max_size 20MB
    reverse_proxy 127.0.0.1:7878 {
        header_up Host {upstream_hostport}
        transport http {
            read_timeout 300s
        }
    }
}
```

**nginx:**

```nginx
server {
    listen 443 ssl;
    http2 on;
    server_name stackbuilder.example.com;
    ssl_certificate     /etc/ssl/certs/stackbuilder.pem;
    ssl_certificate_key /etc/ssl/private/stackbuilder.key;

    client_max_body_size 20m;      # zelfde grens als de server
    proxy_read_timeout   300s;     # grote batches mogen tot 5 minuten duren

    location / {
        proxy_pass http://127.0.0.1:7878;
        proxy_set_header Host 127.0.0.1:7878;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

**IIS** (Windows): gebruik *Application Request Routing* + *URL Rewrite* met een
reverse-proxyregel naar `http://127.0.0.1:7878`, en zet *Preserve host header* uit
(`system.webServer/proxy preserveHostHeader="false"`).

Aanbevolen:

- **API-sleutels**: lang en willekeurig (bijvoorbeeld `openssl rand -hex 32`), één per
  systeem of gebruiker, zodat u er één kunt intrekken. Wisselen: start met oude en nieuwe
  sleutel tegelijk, pas het CRM aan, en verwijder daarna de oude.
- Stuur sleutels alleen over HTTPS. `?token=` in de URL is handig voor de browser, maar
  belandt in de browsergeschiedenis; het CRM gebruikt de header `x-api-key`.
- Moet een andere webapplicatie de API rechtstreeks vanuit de browser aanroepen, sta dan
  alleen die origin toe: `--cors https://crm.example.com` (of `SB_CORS_ORIGINS`).
- Webhooks naar het CRM: stel een geheim in, zodat het CRM de `X-SB-Signature` (HMAC-SHA256)
  kan controleren. Webhooks naar `localhost` of link-local adressen worden geweigerd, tenzij
  `SB_WEBHOOK_ALLOW_LOCAL=1` is gezet. Zie [API.md](API.md).
- `stackbuilder serve` zonder `--token` of `--api-key` is open voor iedereen op deze pc
  (andere websites kunnen niets lezen of wijzigen: de server accepteert alleen een lokale
  `Host` en controleert de `Origin`). Wilt u dat elk programma een sleutel nodig heeft, start
  dan met `--token random`.

## 7. Bijwerken

- Desktop: installeer de nieuwe versie over de oude heen; de gegevens blijven staan.
- Server/Docker: stop, vervang het programma of de image, start opnieuw. De datamap blijft
  compatibel; maak voor de zekerheid eerst een back-up.
- Releases maken: zet een tag `vX.Y.Z` (met de versie in de root-`Cargo.toml`). De workflow
  `release.yml` bouwt de CLI en de installers en publiceert de GitHub-release.

---

## English (short)

- **Desktop:** install the `.exe`/`.msi` (Windows), `.dmg` (macOS) or `.AppImage`/`.deb`
  (Linux) from the release. The app runs a local server on `127.0.0.1` with a random token.
- **Server:** `stackbuilder serve --bind 0.0.0.0:7878 --api-key <key>` (keys are mandatory
  off loopback), or Docker with `SB_API_KEYS` and a `/data` volume. Health: `GET /api/v1/health`.
- **TLS:** put Caddy, nginx or IIS in front and bind the server to `127.0.0.1`. On a loopback
  bind the server only accepts local `Host` headers, so the proxy must send the upstream host
  (`header_up Host {upstream_hostport}` / `proxy_set_header Host 127.0.0.1:7878`). Allow 20 MB
  bodies and 300 s timeouts.
- **Webhooks** to loopback or link-local addresses are refused unless
  `SB_WEBHOOK_ALLOW_LOCAL=1` is set. A data file that cannot be parsed on start-up is moved
  aside as `<name>.corrupt-<time>` (logged as ERROR) instead of being overwritten.
