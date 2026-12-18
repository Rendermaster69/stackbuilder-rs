# StackBuilder RS

StackBuilder RS berekent de beste verpakkings-, pallet- en containerbelading voor een artikel:
van product en blister via binnendoos en omdoos naar pallet en container. Het is een snelle
Rust-herbouw van de StackBuilder-rekenmotor die Ruby Toys gebruikt, met een 3D-weergave, een
API voor het CRM en dezelfde motor in de desktop-app, op de server en op de opdrachtregel.

*English summary below.*

## Wat het doet

- **3D drill-down**: container, pallet, omdoos, binnendoos en blister. Klik een niveau open en
  bekijk de opbouw tot op het product, met aanzichten en een PNG-export.
- **Exploded view**: trek de lagen en dozen uit elkaar om de stapeling te zien (sneltoets `E`).
- **Slimme voorstellen**: welke kleine maatwijziging (in hele mm, binnen een tolerantie) levert
  meer op per pallet of container? Een wijziging werkt door in de hele keten
  (blister, binnendoos, omdoos, pallet, container).
- **Marges en grenzen**: bolling, speling, overstek, maximale pallethoogte en -gewicht,
  containerlading en vaste oriëntaties.
- **Klantprofielen**: eisen per klant (palletsoort, hoogte, gewicht en meer) in `klanten.json`,
  met duidelijke meldingen als een berekening een eis overschrijdt. Onbekende eisen blijven leeg
  (bijvoorbeeld het profiel "Action" heeft nog een TODO), er wordt niets verzonnen.
- **Batch vanuit Excel**: een artikellijst (`.xlsx`, `.xls`, `.ods` of `.csv`) in één keer
  doorrekenen, met resultaten als opgemaakt Excel-bestand of CSV.
- **CRM-API**: REST/JSON-API met API-sleutels, opgeslagen berekeningen, idempotente aanvragen
  en webhooks (HMAC-ondertekend). Compatibel met de JSON van de oude `sbcli.exe`.
- **Overal dezelfde motor**: desktop-app (Windows, macOS, Linux), server (ook als
  Docker-image) en opdrachtregel. Maten in mm, gewichten in kg, JSON in camelCase.

## Snel starten

### Desktop (Windows eerst)

Download de installer van de pagina *Releases* (`.exe` of `.msi` voor Windows, `.dmg` voor
macOS, `.AppImage` of `.deb` voor Linux) en start **StackBuilder RS**. De app start op de
achtergrond een lokale rekenserver die alleen op deze computer bereikbaar is (`127.0.0.1`,
vrije poort, willekeurige sleutel) en stopt die weer bij afsluiten.

Zelf bouwen:

```powershell
cargo build --release -p stackbuilder-desktop      # alleen het programma
# of installers maken met de Tauri-CLI:
cargo install tauri-cli --version "^2" --locked
cd app/src-tauri; cargo tauri build
```

### Opdrachtregel

```powershell
cargo build --release -p sb-cli                    # -> target/release/stackbuilder(.exe)
stackbuilder --help                                # alle commando's
stackbuilder serve                                 # web-UI + API op http://127.0.0.1:7878
```

De CLI kent onder meer `serve`, `solve`, `batch`, `presets`, `profiles`, `sbcli` en `bench`;
`stackbuilder <commando> --help` toont de opties.

### Server en Docker

```bash
docker build -t stackbuilder-rs .
docker run -d --name stackbuilder -p 7878:7878 \
  -e SB_API_KEYS="sleutel-crm,sleutel-team" -v stackbuilder-data:/data stackbuilder-rs
```

Zonder API-sleutel weigert de server te luisteren op een netwerkadres. Open de web-UI met
`http://<server>:7878/?token=<sleutel>`. Zet de server voor gebruik buiten het eigen netwerk
achter een reverse proxy met TLS: zie [docs/DEPLOY.md](docs/DEPLOY.md).

## Documentatie

- [docs/ENGINE.md](docs/ENGINE.md): de rekenmotor (keten, patronen, voorstellen, kengetallen)
- [docs/API.md](docs/API.md): REST-API voor het CRM (ook `GET /api/v1/openapi.json`)
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): opbouw van de code en de beveiliging
- [docs/DEPLOY.md](docs/DEPLOY.md): installeren, server, Docker, reverse proxy met TLS

## Projectindeling

| Map | Inhoud |
| --- | --- |
| `crates/sb-core` | rekenmotor (puur Rust, geen I/O) |
| `crates/sb-io` | Excel/CSV in en uit, SVG/PNG, rapport, compatibiliteit met `sbcli` |
| `crates/sb-server` | HTTP-API (axum) en de ingebouwde web-UI |
| `crates/sb-cli` | het programma `stackbuilder` |
| `app/src-tauri` | desktop-app (Tauri 2) |
| `web` | web-UI (ES-modules, three.js meegeleverd, geen build-stap) |

## Ontwikkelen

```powershell
cargo test                                         # motor, IO, server en CLI
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo run -p sb-cli -- serve                       # UI op http://127.0.0.1:7878
```

Tip voor Windows: staat de map erg diep, zet dan `CARGO_TARGET_DIR` op een kort pad (de linker
loopt anders tegen de padlengte van 260 tekens aan). Linux heeft voor de desktop-app
`libwebkit2gtk-4.1-dev` nodig (zie `.github/workflows/ci.yml`).

## Licentie

Eigendom van Ruby Toys, alle rechten voorbehouden. Zie [LICENSE](LICENSE).

---

## English

StackBuilder RS computes the best packaging, pallet and container load for an article, from
product and blister through inner and outer case to pallet and container. It is a fast Rust
rewrite of the StackBuilder engine used at Ruby Toys.

**Features:** 3D drill-down (container, pallet, outer, inner, blister) with an exploded view;
smart suggestions for small size changes that cascade through the whole chain; margins and
limits; customer profiles; batch runs from Excel/CSV; a CRM REST API with API keys, stored
calculations and signed webhooks (plus `sbcli.exe` JSON compatibility); one engine in the
desktop app, the server (Docker) and the CLI. Units are mm and kg, JSON is camelCase.

**Quick start:** install the desktop app from *Releases*, or build it with
`cargo build --release -p stackbuilder-desktop`. Build the CLI with
`cargo build --release -p sb-cli` and run `stackbuilder serve` for the web UI and API on
`http://127.0.0.1:7878`. For a server, use the Dockerfile with `SB_API_KEYS` and a `/data`
volume, behind a TLS reverse proxy ([docs/DEPLOY.md](docs/DEPLOY.md)). Further reading:
[ENGINE](docs/ENGINE.md), [API](docs/API.md), [ARCHITECTURE](docs/ARCHITECTURE.md).

**License:** proprietary, all rights reserved (Ruby Toys). See [LICENSE](LICENSE).
