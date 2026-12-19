# Rekenmotor (`sb-core`)

Puur Rust, zonder I/O, deterministisch en zonder panics op foute invoer (`ok = false` plus een
Nederlandse melding). Eenheden mm en kg, JSON in camelCase. Server, CLI, desktop-app en
Excel-batch gebruiken allemaal `solve()` / `solve_many()`.

## Pijplijn van `solve()`

1. **Validatie** van maten, gewichten, aantallen en marges (`engine.rs`).
2. **Instellingen**: standaard ← klantprofiel ← verzoek; het verzoek wint (`profiles.rs`).
3. **Ketenontwerp**: product → blister → binnendoos → omdoos; wat geen maten heeft wordt ontworpen.
4. **Pallet**: gerangschikte opties voor de verzenddoos (`pallet.rs`).
5. **Container/truck**: geladen pallets én losse dozen (`container.rs`).
6. **Totalen**, **alternatieve verpakkingen** en **maatvoorstellen** (`metrics.rs`, `suggest.rs`).

## Laagpatronen (`pattern.rs`)

Gelijke rechthoeken `a x b` op een drager `L x B` (pallet + overstek, of containervloer).

- **Homogeen**: alle dozen in één richting; beide draairichtingen worden geprobeerd.
- **Guillotine-DP** over rasterpunten (alle `i*a + j*b`, de "normal patterns" van Herz):
  exact, met gememoriseerde deelrechthoeken. Elke snede mag een andere oriëntatie geven, dus ook
  **stroken (lanes) met gemengde oriëntatie** over de volle lengte of breedte.
- **5-blok** (eerste orde niet-guillotine, o.a. pinwheel) bovenop de DP-tabel, voor lagen tot
  ca. 260 dozen en 2600 rastercellen.
- **Veel kleine dozen** (raster te groot): grof raster-DP (120 punten per as) plus een exacte
  drietraps-knapsack *strook → rij → doos* in beide richtingen. Het grove raster houdt zich aan
  hetzelfde werkbudget als de exacte DP: bij één heel kleine zijde (bijvoorbeeld een vel van
  0,7 mm op zijn kant) worden de exacte kleine rasterpunten uitgedund. Een laag blijft enkele tot
  tientallen ms (een containervloer met tienduizenden dozen tot ca. 0,2 s).
- **Tussenruimte** (`caseGap`): doos en drager groeien met de gap. Meer dan 100.000 dozen per
  laag wordt geweigerd.

Uitvoer: het beste patroon plus het beste homogene patroon als eenvoudiger alternatief.

## Palletstapeling (`pallet.rs`)

- **Kandidaten**: per toegestane staande as (max. 3) een laagoplossing, parallel (rayon) en
  gecachet. `uprightOnly` laat alleen "deze kant boven" toe.
- **Eén laagtype** (`12 x 7`) en **gemengde lagen** met twee laagtypes (`14 x 3 + 8 x 2`):
  onderaan het type met de grootste dekking, daarboven zoveel mogelijk van het tweede type binnen
  de laadhoogte (`maxHeight` incl. pallet) en `maxLayers`.
- **Limieten**: gewicht (`maxWeight`, anders de draaglast van de pallet) en `maxCount` geven een
  gedeeltelijke bovenlaag. Valt de limiet al binnen de eerste laag, dan bestaat de stapel alleen
  uit die gedeeltelijke laag (bijvoorbeeld 14 dozen van 8 kg bij 113 kg).
- **In verband**: per laag wordt de spiegeling (x/y) gekozen met de meeste dozen die op minstens
  twee dozen rusten (overlap > 1 mm en ≥ 5% van het grondvlak). Stabiliteit = het percentage
  bovenliggende dozen dat zo gedragen wordt. Dozen met een zijde van 1 mm of minder tellen nooit
  mee (die overlap kan niet); het zoekrooster gebruikt per as de grootste doosmaat, zodat ook lange
  dunne dozen lineair blijven.
- **Kengetallen per optie**: volume-efficiëntie (productvolume / (palletvlak incl. overstek ×
  laadhoogte)), lucht, vulling van de stapel, oppervlakte-efficiëntie van de onderste laag,
  stabiliteit, BCT-check en Nederlandse tags ("Eén patroon", "In verband", "Gewichtslimiet", ...).
- **Rangschikking** (zie Prioriteiten), dubbele opties worden verwijderd, standaard top 5.

## Container en truck (`container.rs`)

- **Via pallets**: de vloer is een laagprobleem met de voetafdruk van de geladen pallet op de
  bruikbare vloer (lengte − `containerDoorGap`, breedte − `containerSideGap`). Gemengde
  oriëntatie en 5-blok staan aan, dus bijvoorbeeld 15 EUR-pallets met 1200 dwars in de ene strook
  plus 10 met 800 dwars in de andere: 15 × 800 = 12.000 mm van 12.032 mm → **25 in een 40HC**,
  net als de oude motor. Stapelbare pallets geven lagen (tiers); daarna gelden max. lading,
  deurhoogte en deurbreedte.
- **Losse dozen**: de palletsolver met de containervloer als drager (hoogte − `containerTopGap`),
  prioriteit `count`, zonder 5-blok (grote vloeren).
- **Meldingen**: `containerTight` (info) als er minder dan 50 mm vrij blijft in de lengte of
  breedte en in die richting geen marge is opgegeven, zodat de gebruiker een laadmarge kan
  toevoegen. Verder `doorGapHint` (met minder deurmarge past er meer), `palletTooHigh`,
  `doorHeight` en `containerNoFit`.

## Ketenontwerp (`chain.rs`)

- **Blister zonder maten**: product + speling (`productInBlister`), plus kaart en ophangkop;
  `units` producten naast elkaar. Tarra ca. 0,6 kg/m² kaartvlak.
- **Doos met maten**: bij een vast aantal het raster dat past, bij `auto` het maximum dat past.
  Meer dan 100.000 stuks per doos (expliciet aantal wordt begrensd, `auto` geeft een foutmelding
  met het verzoek een aantal op te geven).
- **Oriëntatie door de keten**: de toegestane staande assen van het product gaan mee omhoog. Een
  doos (of blister) mag alleen zo geplaatst worden dat de inhoud een van zijn eigen toegestane assen
  omhoog houdt, gegeven hoe de inhoud in de doos ligt. Een rechtop-product (`"upright"`) maakt dus
  blister, binnendoos en omdoos ook rechtop; een `"flat"`-product laat de doos alleen op de
  bijbehorende zijde kantelen. De eigen `orientations` van een doos worden daarmee verder
  ingeperkt; mag de doos zelf niet rechtop, dan wordt de inhoud gedraaid zodat het past.
- **Doos zonder maten** wordt ontworpen: elk aantal (`auto` = 2..96; een binnendoos in een
  omdoos max. 24), elk raster `nx·ny·nz = n` en elke toegestane oriëntatie van de inhoud.
  Binnenmaat = raster × inhoud + speling; buitenmaat = + 2 × wand (hoogte: `heightWallLayers` ×
  wand). Handlingsgrenzen: 25 kg, 800 mm per zijde, verhouding 1:4; past niets, dan worden ze
  losgelaten met een waarschuwing.
- **Zoeken**: op het bovenste niveau een snelle schatting als voorfilter (de 24 beste plus de
  beste per aantal), daarna een snelle pallet- en containerberekening. Tussenniveaus: per aantal
  het meest compacte ontwerp, 6 aantallen. Score: eenheden per container (anders per pallet);
  past geen enkele pallet in de container (alles 0), dan eenheden per pallet; daarna karton per
  eenheid, gewicht en aantal. Maximaal 5 alternatieven.
- **Karton**: RSC (FEFCO 0201), blank = (2L + 2B + 35) × (B + H); tarra = blank × m²-gewicht van
  de golf.

## Maatvoorstellen (`suggest.rs`)

- Varieert één niveau binnen de tolerantie per as (standaard ±10 mm). Standaard is dat het
  hoogste niveau met door de gebruiker opgegeven maten. `direction`: both, shrink of grow.
- `step = 0` (standaard, "slim"): alleen breekpunten waar een aantal kan veranderen. Per niveau
  boven het gevarieerde is de maat een affiene functie van de variatie (helling = rastervermenig-
  vuldiger). Breekpunten zijn `p·s + q·u = L | B | H` (pallet, stapelhoogte, ook gemengde lagen)
  en `p·s = binnenmaat − speling` voor een vaste ouderdoos. Met `caseGap` groeien doos en drager
  met de gap, net als in de laagsolver: `p·(s+g) + q·(u+g) = L + g` (de stapelhoogte zonder gap).
  Met `step > 0` een vast raster.
- **Cascade**: elke variant wordt eerst snel door de hele keten herberekend (zelfde ontwerpkeuzes,
  snelle palletrangschikking zonder stabiliteit) om kandidaten te vinden.
- **Controle**: de kandidaten die het Pareto-front kunnen verbeteren (max. 64 per niveau) worden
  daarna precies zo doorgerekend als `solve()` na het toepassen zou doen: keten opnieuw ontworpen,
  volledige palletrangschikking (met stabiliteit), container via die pallet. Alleen die uitkomst
  wordt gemeld, dus een toegepast voorstel geeft exact het beloofde `after`.
- `before` is altijd het hoofdresultaat in dezelfde maat als `after`. Past de aanbevolen pallet niet
  in de container, dan is `before` 0 per container en zegt de tekst "de pallet past nu in de
  container" in plaats van een percentage (`gainPct` is dan 100).
- Parallel, gecachet, met een bovengrens om varianten over te slaan, maximaal 900 varianten en
  4 s (per variant gecontroleerd; de controle krijgt altijd één ronde). Resultaat: een
  Pareto-front (per winstniveau de kleinste wijziging).
- `text` is volledig Nederlands, `textEn` volledig Engels, bijvoorbeeld: "Product: breedte 6 mm
  kleiner (230 → 224 mm) → 12 x 7 wordt 12 x 6 + 15 x 1 per pallet → +3,6% per container
  (2.100 → 2.175 st.)".

## Kengetallen

- **PPWR lege ruimte** per niveau: `emptySpacePct = 100 − productvolume / buitenvolume`. Let op:
  de verordening (EU) 2025/40, art. 24, rekent tegen de *verkoopverpakking* en de meetmethode
  volgt pas in 2028; zie `docs/RESEARCH.md`. Grens 50% vanaf 2030.
- **Totalen**: eenheden per doos, pallet en container, benodigde pallets en containers
  (`quantity`), verscheepte lucht, vracht per eenheid, karton (m²) per eenheid en CO2 per eenheid
  (standaard 2000 kg CO2e per 40HC-reis Azië → Rotterdam, te overschrijven).
- **BCT (McKee)**: BCT[N] = 5,87 × ECT[N/mm] × √(t[mm] × Z[mm]), Z = omtrek van het grondvlak.
  Op de zijkant ×0,5. Veiligheidsfactor 3, of 4 bij stapelen in verband (≥ 50% stabiliteit).
  OK als BCT / factor ≥ de last op de onderste doos. Typische ECT per golf: F 3,5, E 4,5, B 5,5,
  C 6,5, A 7,0, EB 9,0, BC 11,0 kN/m; vraag echte waarden op bij de leverancier.

## Prioriteiten (`priority`)

| Sleutel | Betekenis |
|---|---|
| `smart` (standaard) | Maximaal aantal, maar elke optie binnen 2% van het maximum gaat voor; daarbinnen wint eenvoud (één laagtype, geen gemengde oriëntatie), dan stabiliteit, dan aantal. |
| `count` / `cost` | Zoveel mogelijk dozen. |
| `air` | Zo min mogelijk lucht (volume-efficiëntie). |
| `gaps` | Zo vol mogelijke stapel. |
| `stability` | Zoveel mogelijk in verband. |
| `simple` | Eenvoudig stapelschema. |
| `low` | Zo laag mogelijke pallet. |

Combinaties: `"count,stability"` (de eerste weegt het zwaarst) of `{ "count": 1, "air": 0.5 }`.

## Standaardwaarden

| Instelling | Standaard |
|---|---|
| Pallet / max. hoogte | EUR 1200 × 800 × 144 mm, 1800 mm incl. pallet, max. lading 1500 kg |
| Overstek, `caseGap` | 0 mm |
| Gemengde lagen / oriëntatie | aan |
| Speling product→blister / →binnendoos / →omdoos | 2 / 2 / 3 mm (totaal per maat) |
| Wand binnendoos / omdoos, lagen in de hoogte | 1,5 / 4 mm, 4 |
| `caseBulge` | 0 mm |
| `containerDoorGap` / `containerSideGap` | 0 / 0 mm (zoals de oude motor; bij < 50 mm vrij volgt `containerTight`) |
| `containerTopGap` / `palletGap` | 30 / 0 mm |
| Maatvoorstellen | aan, ±10 mm, beide richtingen, max. 6 |

## Vergelijking met de oude motor (tests in `tests/benchmarks.rs` en `tests/suggest.rs`)

| Geval (EUR, 1800 mm) | Oude motor | sb-core |
|---|---|---|
| Knuffel 385×285×230, 6,4 kg | 58 (14 x 2 + 10 x 3) | 58 (14 x 3 + 8 x 2); 56 als één type |
| Puzzel 310×230×240, 7,1 kg | 84 (12 x 7) | 84 (12 x 7), rang 1 |
| Puzzel, breedte −6 mm (310×224×240) | 87 (15 x 1 + 12 x 6) | 87, gevonden als maatvoorstel |
| 40HC met EUR-pallets | 25 | 25 (Knuffel 1450, Puzzel 2100 st.) |

De "87" van de oude motor hoort bij de variant van 224 mm: de laadhoogte van 1654 mm = 310 +
6 × 224. Met 230 mm is 84 het maximum. Een dwarsdoorsnede van 800 mm verliest altijd ≥ 30 mm
(310 + 2 × 230 = 770), dus 13 dozen van 310 × 230 passen niet in één laag. Bij 230 × 240 is dat
≥ 80 mm (3 × 240 = 720), dus maximaal 15 per laag.

## Prestaties (release-build, `cargo run --release -p sb-core --example bench`)

Alleen pallet: ca. 0,2 ms (Knuffel/Puzzel), 1,5 ms (blister, 3572 dozen). Met 40HC en
maatvoorstellen: 3-4 ms, kleine blister ca. 30 ms, ontworpen binnen- en omdoos ca. 12 ms.
Batch van 500 verzoeken: ca. 1,1 ms per verzoek.

## Beperkingen

- Maximaal twee laagtypes per pallet; één artikel per pallet en container (geen mixed SKU).
- Geen gewichtsverdeling, zwaartepunt of asbelasting; nooit pallets en losse dozen samen.
- 5-blok alleen voor kleinere lagen, niet voor losse dozen in een container.
- BCT is een schatting met typische kartonwaarden, zonder correctie voor vocht/zeetransport.
- PPWR-percentage nog tegen productvolume (niet de wettelijke basis), voorlopig tot 2028.
- Andere vormen (cilinder, zak, ...) worden als hun omhullende doos gerekend.
