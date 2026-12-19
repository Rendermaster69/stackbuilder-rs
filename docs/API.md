# StackBuilder RS: REST-API

De API draait in de desktop-app (lokaal), met `stackbuilder serve` en in Docker. Alle routes
staan onder `/api/v1`. De machineleesbare beschrijving (OpenAPI 3.1) staat op
`GET /api/v1/openapi.json`.

- Eenheden: **mm** en **kg**. `maxHeight` is **inclusief pallet**.
- JSON-velden zijn camelCase. Onbekende velden in `extra` gaan ongewijzigd mee terug.
- Body's tot 20 MB, time-out 5 minuten, maximaal 10.000 verzoeken of regels per aanroep.

## Authenticatie

| Situatie | Wat is nodig |
|---|---|
| Server op een netwerkadres (`--bind 0.0.0.0:7878`) | API-sleutel (`--api-key` of `SB_API_KEYS`). Zonder sleutel start de server niet, behalve met `--insecure`. |
| Lokaal (`127.0.0.1`) met `--token` of in de desktop-app | het token |
| Lokaal zonder token | niets |

De sleutel of het token mag op vier manieren mee: de header `x-api-key: <sleutel>`, de header
`Authorization: Bearer <sleutel>`, de header `x-sb-token: <token>` (web-interface) of
`?token=<sleutel>` in de URL (handig voor downloadlinks; de waarde mag URL-gecodeerd zijn,
zoals `encodeURIComponent` hem maakt). `GET /api/v1/health` en `GET /api/v1/openapi.json`
zijn altijd vrij.

Een lokale server (loopback) accepteert als `Host` alleen `localhost`, `*.localhost` en
loopback-adressen (`127.x.x.x`, `::1`). Elke andere naam, ook een die met `127.` begint
(`127.0.0.1.voorbeeld.nl`), en een verzoek zonder `Host` krijgen `403 forbiddenHost`
(DNS-rebinding).
Draait hij zonder token of sleutel, dan weigert hij ook schrijfverzoeken vanaf een andere
website (`403 forbiddenOrigin`, tegen CSRF). Origins die u met `--cors` toestaat, mogen wel.
Achter een reverse proxy: stel API-sleutels in (zie DEPLOY.md).

```bash
export SB=http://127.0.0.1:7878/api/v1 KEY=uw-sleutel
curl -H "x-api-key: $KEY" $SB/version
```

## Foutformaat

Bij elke fout (4xx/5xx) komt dit terug:

```json
{ "ok": false,
  "error": { "status": 400, "code": "invalidJson", "message": "SolveRequest: expected value at line 1 column 3" },
  "messages": [ { "level": "error", "code": "invalidJson", "text": "..." } ] }
```

Veelvoorkomende codes: `unauthorized` (401), `forbiddenHost`/`forbiddenOrigin`/
`excelPathNotAllowed` (403), `notFound` (404), `exists` (409), `invalidJson`/`emptyBody`/
`missingFile`/`oneItem`/`invalidWebhookUrl`/`webhookUrlNotAllowed`/`webhookPayload` (400),
`importFailed`/`noRows` (422), `tooMany` (413), `internal` (500).

Een berekening die niet past, of ongeldige maten, is **geen** HTTP-fout. `POST /solve` geeft
dan `200` met `"ok": false` en de reden in `messages`.

## Routes

### Info

| Route | Wat het doet |
|---|---|
| `GET /health` | `{"ok":true,"status":"ok","engine":"stackbuilder-rs 0.1.0","version":"0.1.0","uptimeS":12}` |
| `GET /version` (ook `GET /api/v1`) | versie, rekenmotor, authenticatiemodus, limieten, im- en exportformaten |
| `GET /openapi.json` | het OpenAPI 3.1-document |
| `GET /presets` | `{pallets, containers, flutes}`: pallets, containers en trailers, golfkarton |

### Rekenen

`POST /solve`: één berekening. Het enige verplichte veld is `product` (L × B × H).

```bash
curl -H "x-api-key: $KEY" -H "content-type: application/json" $SB/solve -d '{
  "product": { "name": "Puzzel 1000", "sku": "RT-2040", "length": 310, "width": 230, "height": 240, "weight": 7.1 },
  "pallet": "EUR", "container": "40HC", "quantity": 800,
  "extra": { "externalId": "DEAL-1042" } }'
```

Het antwoord (`SolveResponse`) bevat:

- `ok`;
- `chain`: verpakkingsniveaus, van product tot omdoos;
- `pallets`: gerangschikte opties, `[0]` is het advies, met `count`, `tiHi`, `layers`,
  `totalHeight`, `totalWeight`, `airPct` en de laagpatronen;
- `container`: `viaPallets` en `loose`;
- `totals`: `unitsPerPallet`, `palletsPerContainer`, `palletsNeeded`, enz.;
- `suggestions`, `messages`, `resolved` (de eisen die echt zijn toegepast), `elapsedMs`;
- `extra`, met hetzelfde `externalId`.

Volgorde van eisen: standaard ← instellingen ← klantprofiel (`customer`) ← verzoek. Wat in het
verzoek staat, wint altijd. Uit de instellingen komen alleen `defaultPallet`,
`defaultMaxHeight`, `margins` en `costs`, en alleen als verzoek en klantprofiel ze leeg laten.

`POST /solve-many`: een array van verzoeken, of `{"requests": [...]}`. Ze worden parallel
berekend en het antwoord is een array in dezelfde volgorde.

### Klantprofielen en instellingen

| Route | Wat het doet |
|---|---|
| `GET /profiles` | klantprofielen in het formaat van `klanten.json`: `{"_uitleg": "...", "klanten": {"Standaard": {...}, "Action": {...}}}` |
| `PUT /profiles` | vervangt alle profielen (zelfde formaat; `klanten` is verplicht) |
| `GET /settings` | instellingen; `webhookSecret` komt terug als `********` |
| `PUT /settings` | **samenvoegen**: velden die u weglaat, blijven staan; `"webhookSecret": "********"` houdt het geheim |

```bash
curl -X PUT -H "x-api-key: $KEY" $SB/settings -d '{"companyName":"Ruby Toys","defaultMaxHeight":1800}'
```

Velden: `companyName`, `language` (`nl`/`en`), `units`, `margins`, `defaultPallet`,
`defaultContainer`, `defaultCustomer`, `defaultMaxHeight`, `costs`, `webhookUrl`,
`webhookSecret`. Andere velden worden bewaard voor de web-interface.

### Productbibliotheek

| Route | Wat het doet |
|---|---|
| `GET /products?q=puzzel&customer=Action` | lijst, met zoekterm op id, naam en sku |
| `POST /products` | nieuw product (`201` + `Location`); `id` = opgegeven id, anders de sku, anders een gegenereerde id; `409` als het id al bestaat |
| `GET` / `PUT` / `DELETE /products/{id}` | één product lezen, maken of vervangen, verwijderen (`204`) |
| `POST /products/{id}/solve` | product doorrekenen; een optionele body overschrijft velden, bv. `{"container":"40HC","quantity":1200}` |

```json
{ "name": "Speelgoedauto", "sku": "RT-3300", "customer": "Action",
  "product": { "length": 140, "width": 55, "height": 75, "weight": 0.18 },
  "outer": { "count": 24 }, "pallet": "EUR", "tags": ["auto's"] }
```

### Berekeningen bewaren (CRM)

`POST /calculations` rekent, bewaart en verstuurt de webhook. De body is een van deze vormen:

```json
{ "externalId": "DEAL-1042", "name": "Offerte puzzel", "meta": { "owner": "verkoop" },
  "request": { "product": { "length": 310, "width": 230, "height": 240, "weight": 7.1 }, "container": "40HC" } }
```

- `{"productId": "RT-2040", "externalId": "..."}`: rekent een opgeslagen product door;
- een kaal `SolveRequest` (met `product`); `externalId` of `crmId` mag dan in `extra` staan.
  Een webhookbericht van StackBuilder zelf (`event` + `calculation`) wordt geweigerd
  (`400 webhookPayload`), zodat een webhook die naar deze server wijst geen lus maakt.

Antwoord: `201 Created`, header `Location: /api/v1/calculations/<id>`, en de `Calculation`
(`id`, `externalId`, `name`, `createdAt`, `request`, `response`, `meta`).

| Route | Wat het doet |
|---|---|
| `GET /calculations?externalId=DEAL-1042&limit=20` | `{count, items}` met samenvattingen (`unitsPerPallet`, `tiHi`, `palletsPerContainer`, ...), nieuwste eerst |
| `GET /calculations/{id}` | volledige berekening |
| `DELETE /calculations/{id}` | verwijderen (`204`) |
| `GET /calculations/{id}/export/{format}` | export zonder opnieuw te rekenen (formaten zie hieronder) |

### Batch (Excel/CSV)

`POST /batch`, met `multipart/form-data` en deze velden:

- `file`: `.xlsx`, `.xls`, `.ods` of `.csv`;
- optioneel `defaults`: JSON-`SolveRequest` zonder product (pallet, container, klant, eisen);
- optioneel `sheet`, `units` (`auto`, `mm`, `cm` of `m`) en `columns`: JSON
  `{"length":"L doos", ...}` voor afwijkende kolomkoppen.

Kolommen worden herkend op de kopnaam: naam, artikelnummer/sku, lengte, breedte, hoogte,
gewicht, aantal, klant, deze kant boven, enz. Per werkblad worden hoogstens 100.000 gevulde
regels en de eerste 200 kolommen gelezen (verdere kolommen geven een waarschuwing); een
werkblad dat meer dan 4 miljoen cellen zou vullen, wordt geweigerd (`422 importFailed`). Een
kale body werkt ook:
`content-type: text/csv` of de xlsx-bytes, met `?filename=lijst.xlsx`. Opties mogen dan als
queryparameters mee.

```bash
curl -H "x-api-key: $KEY" $SB/batch -F file=@artikelen.xlsx -F 'defaults={"pallet":"EUR","container":"40HC"}'
```

Het antwoord bevat:

- `id`, `count`, `okCount`;
- `results`: `SolveResponse`'s, in dezelfde volgorde als `requests`;
- `requests`, `rows` (bronregel per resultaat), `errors` (regels die niet te lezen waren) en
  `warnings`;
- `downloadUrl` (`/api/v1/batch/<id>/results.xlsx`), `csvUrl`, `jsonUrl`.

Batchbestanden blijven 7 dagen staan. `GET /batch/{id}/{results.xlsx|results.csv|results.json}`
haalt ze op; zet `?token=` erachter als u ze in de browser opent. Suggesties staan in een batch
uit, tenzij `defaults.suggest` ze aanzet.

### Export

`POST /export/{format}` rekent (tenzij er al een `response` bij zit) en levert een bestand.
De body is een van deze vormen:

- een `SolveRequest`;
- een array van `SolveRequest`'s;
- `{"items": [...]}`;
- items van de vorm `{"request": ..., "response": ...}`.

| Formaat | Inhoud | Aantal |
|---|---|---|
| `xlsx` | opgemaakte werkmap (Resultaten + Info) | meerdere |
| `csv` | puntkomma, komma-decimalen, UTF-8 met BOM | meerdere |
| `json` | `SolveResponse` (of een array) | meerdere |
| `html` | zelfstandig rapport met aanzichten | één |
| `svg`, `png` | overzichtsplaat of één aanzicht | één |
| `sbcli` | JSON in het formaat van de oude plugin (`docs/compat/`) | één |

Opties voor `svg` en `png`:

- `?target=pallet|containerPallets|containerCases`;
- `?option=1` (palletoptie);
- `?view=plate|iso|front|side|top|thumb` (`overzicht`, `voor`, `zij` en `boven` werken ook),
  bij `thumb` met `?w=` en `?h=` (16 tot 4000);
- `?scale=2` (alleen png, 0,25 tot 4). Een png is hoogstens 16 megapixel; is het groter, dan
  wordt de schaal verlaagd;
- `?download=1`, voor een bijlage in plaats van inline.

Een pallet met meer dan 10.000 dozen wordt per laag als blok getekend (in een container per
pallet), en een meegestuurde `response` wordt getekend naar de laagpatronen die erin staan,
niet naar `count`. In `csv` krijgen tekstcellen die met `=`, `+`, `-` of `@` beginnen een `'`
ervoor, zodat Excel ze niet als formule uitvoert.

```bash
curl -H "x-api-key: $KEY" "$SB/export/png?view=plate&scale=1" --data-binary @verzoek.json -o pallet.png
```

### Oude plugin (sbcli)

`POST /sbcli` neemt hetzelfde JSON-verzoek als de oude `sbcli.exe` en geeft hetzelfde
antwoord terug. De modes zijn `pallet`, `container`, `optimize`, `batch` en `profiles`; zie
`docs/compat/*.json`. Een lokale server maakt standaard ook de uitvoermap met afbeeldingen en
het rapport; `?files=false` geeft alleen JSON. Een server op een netwerkadres maakt alleen een
map met `?files=true`; paden in het antwoord zijn dan relatief ten opzichte van de
uitvoermap van de server (`<map>/rapport.html`), en die mappen worden na 7 dagen opgeruimd.
Het veld `excel` (een pad op de server) mag alleen op een lokale server; gebruik anders
`items` of `/batch`. Een batch heeft hoogstens 10.000 artikelen.

Verschillen met de oude plugin:

- Er komt geen apart PDF-bestand: bij `"pdf": true` staat `pdf` op `null` en legt `pdfNote`
  uit hoe u `rapport.html` als PDF afdrukt (A4 liggend staat al ingesteld).
- Er komt geen `.stb`-projectbestand voor treeDiM StackBuilder; alle maten, lagen en
  patronen staan in `resultaat.json` en het rapport.
- `optimize` met een fijn raster (bijvoorbeeld `step` 1 bij `tolerance` 15) rekent niet elk
  rasterpunt apart door, maar zoekt alle maten waarbij het aantal verandert en legt die op het
  raster (`search.method: "breakpoints"`). Een klein raster wordt punt voor punt doorgerekend
  (`"grid"`). `search.variantsEvaluated` is het aantal rasterpunten dat zo is gedekt; werd de
  zoektocht ingekort, dan staat `search.complete` op `false` met een melding in `messages`.

Op de opdrachtregel: `stackbuilder sbcli verzoek.json`, of kopieer `stackbuilder.exe` naar
`sbcli.exe`. Die gedraagt zich dan als de oude CLI: resultaat naar stdout, voortgang naar
stderr, en exitcode 1 bij `ok: false`.

### Webhooks

| Route | Wat het doet |
|---|---|
| `GET /webhooks` | `{url, secretSet, events}` |
| `PUT /webhooks` | `{"url": "https://crm.example.com/hooks/stackbuilder", "secret": "..."}`; `url: null` zet de webhook uit |
| `POST /webhooks/test` | stuurt nu een `ping` en geeft `{ok, status}` of `{ok:false, error}`; bij geen verbinding alleen een algemene melding (details staan in het serverlog) |

Een webhook mag niet naar een loopback-adres (`localhost`, `127.x.x.x`, `::1`), een
link-local adres (zoals `169.254.169.254`), `0.x.x.x`, multicast of broadcast wijzen:
`PUT` geeft dan `400 webhookUrlNotAllowed`. Draait het ontvangende systeem op dezelfde
machine, zet dan `SB_WEBHOOK_ALLOW_LOCAL=1` in de omgeving van de server. Adressen in het
eigen netwerk (bijvoorbeeld `192.168.x.x`) mogen wel. De server zoekt het adres bij elke
verzending opnieuw op en volgt geen redirects.

Bij elke **nieuw** opgeslagen berekening stuurt de server een `POST` naar `webhookUrl`, met
deze body:

```json
{ "event": "calculation.created", "deliveryId": "6f1c...", "sentAt": "2026-12-18T10:15:00.000Z",
  "calculation": { "id": "...", "externalId": "DEAL-1042", "request": {...}, "response": {...}, "meta": {...} } }
```

De headers zijn:

- `X-SB-Event`;
- `X-SB-Delivery`: hetzelfde bij elke nieuwe poging;
- `X-SB-Signature: sha256=<hex HMAC-SHA256 van de ruwe body met webhookSecret>`.

Een `2xx` geldt als ontvangen. Anders probeert de server het nog 3 keer: na 1 s, 4 s en 16 s,
met 10 s time-out per poging. De webhook vertraagt het API-antwoord niet.

## CRM-koppeling: aandachtspunten

- **Eigen referentie**: zet uw deal- of artikel-id in `externalId`, op het hoogste niveau van
  `/calculations` of in `request.extra`. Het komt terug in `response.extra`, in de bewaarde
  berekening, in `GET /calculations?externalId=` en in de webhook. Andere velden in `extra`
  (bv. `crmId`, `userId`) gaan ook ongewijzigd mee.
- **Idempotent opslaan**: stuur bij een nieuwe poging dezelfde header `Idempotency-Key` (of
  `idempotencyKey` in de body). U krijgt dan de bestaande berekening terug: `200`, header
  `idempotent-replayed: true`, geen nieuwe webhook. Hetzelfde gebeurt bij hetzelfde
  `externalId` met precies hetzelfde verzoek, ook als de herhaling binnenkomt voordat de
  eerste aanroep klaar is. Een gewijzigd verzoek met hetzelfde
  `externalId` maakt een nieuwe berekening; de oude blijven als historie staan (nieuwste
  eerst in de lijst).
- **Alleen rekenen, niets bewaren**: `POST /solve` of `/solve-many`.
- **Handtekening controleren**: bereken de HMAC-SHA256 van de ruwe body met het geheim en
  vergelijk die in constante tijd met `X-SB-Signature`. Ontdubbel op `X-SB-Delivery`.
- **Klanteisen**: profielen (zoals `Action`) staan in `GET/PUT /profiles`. Een veld dat leeg
  is, betekent "nog niet ingevuld"; dan geldt de standaard en staat er een melding in
  `messages`.
