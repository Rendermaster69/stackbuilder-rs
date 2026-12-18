# Architectuur

StackBuilder RS is één Rust-workspace. De rekenmotor staat los van alle I/O; de desktop-app,
de server en de CLI gebruiken exact dezelfde code en hetzelfde JSON-contract.

```text
  webview (desktop)    browser (server)          CRM
         └──── web-UI (web/) ────┘                │
                    │ HTTP/JSON + token           │ HTTP/JSON + API-sleutel
                    ▼                             ▼
              sb-server   (axum: /api/v1, web-UI, opslag, webhooks)
                    ▲  gestart door de desktop-app (loopback), `stackbuilder serve` of Docker
                    │
  stackbuilder ──►  sb-io     (Excel/CSV, SVG/PNG, rapport, sbcli-compatibiliteit)
  (CLI)             │
                    ▼
                  sb-core     (motor: keten, patronen, voorstellen, kengetallen)
```

## Crates

| Crate | Rol |
| --- | --- |
| `sb-core` | Pure motor zonder I/O, deterministisch, geeft nooit een panic op foute invoer. `solve` (één aanvraag), `solve_many` (parallel met rayon), presets (pallets, containers, trucks, golfkarton) en klantprofielen. Het JSON-contract staat in `model.rs`. |
| `sb-io` | Alles met bestanden: Excel/CSV-import met tolerante kolomherkenning, Excel/CSV-export, SVG- en PNG-platen (resvg), HTML-rapport, drop-in compatibiliteit met de oude `sbcli.exe`. |
| `sb-server` | HTTP-API (axum) onder `/api/v1`, de ingebouwde web-UI (rust-embed), JSON-bestandsopslag, CRM-webhooks. `start()` geeft een `RunningServer` terug, `serve()` draait tot Ctrl-C. |
| `sb-cli` | Het programma `stackbuilder`: `serve`, `solve`, `batch`, `presets`, `profiles`, `sbcli`, `bench`. |
| `stackbuilder-desktop` | Tauri 2-venster rond een lokale `sb-server` (zie hieronder). Geen default member: `cargo build` in de root slaat het over, `cargo build -p stackbuilder-desktop` bouwt het. |

## Rekenstroom

1. Een `SolveRequest` (product, optioneel blister, binnendoos, omdoos, pallet, container,
   klantprofiel, marges) komt binnen via UI, API, CLI of Excel-batch.
2. Instellingen worden samengevoegd: `standaard <- klantprofiel <- aanvraag` (de aanvraag wint).
3. De keten wordt van binnen naar buiten opgebouwd (product, blister, binnendoos, omdoos);
   dozen zonder vaste maten worden ontworpen door alle telling- en rasteropties te scoren op
   het eindresultaat per pallet of container.
4. Pallet- en containerpatronen (ook gemengde lagen) en de kengetallen (stuks per niveau,
   lucht, vracht en CO2 per stuk) volgen; de voorstellen-module zoekt kleine maatwijzigingen
   die meer opleveren.
5. De `SolveResponse` gaat als JSON terug; de web-UI tekent er de 3D-scène mee.

Details: [ENGINE.md](ENGINE.md). API: [API.md](API.md).

## Desktop-app

`app/src-tauri/src/main.rs` start bij het opstarten `sb_server::start` op `127.0.0.1` met een
willekeurig token en opent het hoofdvenster (1440 x 900, kleiner op kleine schermen) op
`http://127.0.0.1:<poort>/?token=<token>`. Bij afsluiten wordt de server gestopt (maximaal 3 s
voor lopende verzoeken). Een tweede start activeert het bestaande venster.

De poort kiest het besturingssysteem bij de eerste start (`127.0.0.1:0`); daarna wordt dezelfde
poort hergebruikt zolang die vrij is (`local-port.txt` in de lokale app-map). De UI bewaart
voorkeuren in `localStorage`, en dat hoort bij de origin inclusief poort.

- De UI praat alleen via HTTP met de lokale server. Het venster krijgt daarom **geen** Tauri
  IPC-rechten (`capabilities/main.json` is leeg).
- Links naar andere sites openen in de standaardbrowser; downloads gaan op macOS/Linux naar de
  map Downloads (Windows gebruikt de downloadbalk van WebView2).
- Lukt het starten van de server niet, dan toont het venster een Nederlandse foutpagina.
- Logbestand: `stackbuilder-desktop.log` in de logmap van de app (Windows:
  `%LOCALAPPDATA%\com.stackbuilder-rs.desktop\logs`).
- Ontwikkelen: `SB_WEB_DIR=web` laadt de UI van schijf, `SB_DATA_DIR` kiest een andere
  datamap, `RUST_LOG=debug` geeft meer logging.
- Iconen: `app/src-tauri/icons/icon.svg` is de bron; `python make_icons.py` maakt de
  PNG/ICO/ICNS-bestanden opnieuw.

## Web-UI

`web/` bestaat uit gewone ES-modules met een meegeleverde three.js; er is geen bundler of
npm-stap. De server sluit de map bij het compileren in. Zonder server (of met `?mock=1`) draait
de UI een indicatief rekenmodel in de browser. Teksten zijn eerst Nederlands, daarna Engels.

## Opslag

De server bewaart alles als JSON in de datamap (atomisch geschreven, in het geheugen gecachet):

```text
klanten.json                 klantprofielen (zelfde formaat als de oude plugin)
settings.json                instellingen (marges, standaardwaarden, webhook)
products.json                artikelbibliotheek
calculations/<id>.json       opgeslagen berekeningen (aanvraag + resultaat) + index.json
batches/<id>/                batchresultaten (xlsx, csv, json)
```

Standaardmap: `%APPDATA%\stackbuilder-rs\StackBuilderRS\data` (Windows),
`~/Library/Application Support/com.stackbuilder-rs.StackBuilderRS` (macOS),
`~/.local/share/stackbuilderrs` (Linux), `/data` in Docker.

## Beveiliging

- **Loopback** (desktop, lokale `serve`): met een token of sleutel vereist elke `/api`-aanroep
  die; daarnaast moet de `Host`-header een lokale naam zijn (bescherming tegen DNS-rebinding).
- **Netwerk** (server): API-sleutels zijn verplicht (`x-api-key`, `Authorization: Bearer` of
  `?token=`); zonder sleutel weigert de server te starten, tenzij expliciet `--insecure`.
  Alleen health en het OpenAPI-document zijn openbaar.
- Verzoeken zijn begrensd op 20 MB en 5 minuten. Webhooks worden ondertekend met
  `X-SB-Signature: sha256=<HMAC>` als er een geheim is ingesteld.
- TLS wordt afgehandeld door een reverse proxy; zie [DEPLOY.md](DEPLOY.md).

## Bouwen, CI en releases

- `rustfmt.toml`: edition 2024, regelbreedte 100. `.gitattributes`: LF in de repository.
- `.github/workflows/ci.yml`: `cargo fmt --check`, `clippy -D warnings` (hele workspace,
  inclusief desktop) en `cargo test` op Windows, macOS en Linux, met cargo-cache.
- `.github/workflows/release.yml`: bij een tag `v*` CLI-archieven voor Windows, macOS (arm64 en
  x64) en Linux, plus installers via `tauri-apps/tauri-action`, in één GitHub-release.
- `Dockerfile`: multi-stage, draait als gebruiker zonder rechten met data op `/data`.
