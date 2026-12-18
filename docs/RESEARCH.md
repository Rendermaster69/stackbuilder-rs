# StackBuilder RS: market research (Dec 2026)

This is a lean desk study: 12 web searches plus a few page fetches, mostly vendor or aggregator pages. **[U]** marks claims that are unverified, secondary or my own interpretation. The EUR-Lex full text could not be fetched, so the PPWR section relies on official summaries and legal commentary.

## 1. Competitor landscape

| Tool | Focus | Notable features |
|---|---|---|
| **Cape Pack** (Esko) | Packaging-led design | Designs a case around a fixed primary pack or fills a stock case. Handles KDF/carton bundles, pallet patterns and truck/container loads. Shows CO2e per scenario through CarbonQuota (paid LCA). Offers cloud sharing and ArtiosCAD/WebCenter links. [esko](https://www.esko.com/en/lp/brochures/cape-pack) |
| **TOPS Pro** | Packaging-led design | Sets case size, quantity and pallet arrangement. What-if runs cover intermediate packs, carton size, overhang and layer limits. Includes McKee compression, board-grade choice, interlocking patterns and 3D. Desktop; WMS links need custom API work. [capterra](https://capterra.com/p/178165/TOPS-Pro/), [optioryx](https://www.optioryx.com/blog/best-palletization-software) |
| **treeDiM StackBuilder** | Case, pallet and truck | Single and mixed pallets, several pallet types compared, pallet loads fed into container loads. This is our current engine. [U] |
| **Quick Pallet Maker** | Pallet patterns | Regular, optimised, display and custom patterns. Can size a box from the primary pack and a count. [sourceforge](https://www.sourceforge.net/software/product/Quick-Pallet-Maker) |
| **EasyCargo** | Container and truck | 3D, manual edits, priority groups per destination. Excel, SAP and API connections. Shares plans as reports or public links. 15 languages; weight distribution listed. [easycargo3d](https://easycargo3d.com/en/try-online-for-free), [getapp](https://www.getapp.com/transportation-logistics-software/a/easycargo) |
| **Goodloading** | Container and truck | Free tier, API, axle loads, PDF plans. [slashdot](https://slashdot.org/software/p/Goodloading/) |
| **Cargo-Planner** | Web, multi-mode | Turns an Excel packing list into a plan in seconds, with an interactive 3D editor. [capterra](https://www.capterra.com/p/183189/Cargo-Planner/) |
| **PackVol** | Container, truck and rail | Load planning. [sourceforge](https://www.sourceforge.net/software/product/packVol) |

**Newer tools (2024–2026):**
- **Optioryx Pulse:** digital twin for mixed-case pallets, with step-by-step 2D/3D instructions and an API. Buyers can test it on their own data.
- **Lucas Dynamic Pallet Builder:** launched in 2025 ([sc247](https://www.supplychain247.com/article/lucas-systems-dynamic-pallet-builder-launch/lucas_systems)).
- **Cube-IQ:** checks crush and weight distribution; REST API.
- **Paccurate:** cartonisation that cuts corrugate.
- **Pack Studio:** landed cost per part, with carbon still in development.
- **Fraunhofer IML CASTN:** optimises a set of carton sizes ([packagingeurope](https://packagingeurope.com/news/a-closer-look-at-fraunhofer-imls-new-carton-set-optimization-tool-castn/14562.article)) [U].

## 2. What users ask for and complain about

- **Duopoly.** A reviewer says there are "really only two choices: Cape and Tops". Both are desktop tools for packaging engineers ([capterra](https://capterra.com/p/178165/TOPS-Pro/)).
- **Excel import friction.** This is Cargo-Planner's only listed con ([capterra](https://www.capterra.com/p/183189/Cargo-Planner/)).
- **No web app or operator instructions** (TOPS). Cube-IQ needs professional services to tune ([optioryx](https://www.optioryx.com/blog/best-palletization-software); vendor-biased source).
- **Buyer pain points:**
  - unstable loads and transit damage;
  - 15–25% of trailer space wasted [U: vendor figure];
  - inconsistent stacking;
  - wrong pallet counts that lead to wrong bookings.

  Buyers also want to test on their own data before buying.
- **Thin evidence.** Review data is sparse, and I found no verified complaints about price or learning curve [U].

## 3. EU PPWR: Regulation (EU) 2025/40

- **Timeline.** The regulation entered into force on 11 Feb 2025 and has applied generally since **12 Aug 2026** ([EP summary](https://oeil.europarl.europa.eu/oeil/en/document-summary?id=1802233)).
- **Empty space ratio (Art. 24).** Whoever *fills* grouped, transport or e-commerce packaging must keep the ESR at or below **50%**.
  - **Start date:** from **1 Jan 2030**, or 3 years after the methodology implementing act if later. That act is due **12 Feb 2028**; a review follows by 12 Feb 2032 ([EP](https://oeil.europarl.europa.eu/oeil/en/document-summary?id=1802233), [KPMG](https://assets.kpmg.com/content/dam/kpmgsites/es/pdf/2025/02/legal.alert-ingles-reglamento-2025-envases-residuos.pdf), [BRC](https://brc.org.uk/news-and-events/news/associate-insight/2026/european-packaging-and-packaging-waste-regulation-ppwr/)).
  - **40% is outdated.** Some guides still quote 40%, a figure from earlier drafts.
- **Definition.** Empty space is the total volume of the outer pack minus the volume of the **sales packaging** inside it. ESR is empty space divided by total volume. **Filling material counts as empty space** ([fulfill](https://www.fulfill.com/blog-posts/ppwr-empty-space-rule), [ERP](https://erp-recycling.org/wp-content/uploads/2025/05/PPWR-Packaging-and-Packaging-Waste-Regulation-EN-final.pdf)).
  - **Open [U]:** whether "total volume" means external or internal volume is not settled until the 2028 act.
- **Exemptions.** Sales packaging used as e-commerce packaging is exempt, as is reusable packaging, but both must still meet Art. 10. Extra volume needed for protection may be allowed [U].
- **Containers [U].** Ship containers are excluded from "transport packaging" (from memory of Art. 3). So the 40HC itself is not measured, but master cartons are. Whether a wrapped pallet unit is measured is unclear.
- **Minimisation (Art. 10).** From 1 Jan 2030, weight and volume must be the **minimum needed for functionality**. Features that only add perceived volume, such as double walls and false bottoms, are not allowed ([ppwrconnect](https://ppwrconnect.com/blog/ppwr-packaging-minimisation-empty-space), [tracextech](https://tracextech.com/?p=27001)). The Annex VII technical file must name the criterion that blocks further reduction, and may cite simulations.
- **Implication for toys.** The blister or retail box is sales packaging; inner and outer cartons are not. So **air inside inner boxes counts against the outer carton**.
  - `LevelInfo.emptySpacePct` currently compares against *product* volume, which overstates the ratio whenever a retail box exists.
  - **Proposal (additive change):** add `ppwrEsrPct`, measured against sales-unit volume, with a setting to choose external or internal volume as the basis.

## 4. Sustainability and cost metrics tools now show

- **What tools report:**
  - CO2e per scenario or per unit (Cape/CarbonQuota, [esko blog](https://www.esko.com/en/blog/design-smarter-ship-greener));
  - corrugate saved per box or order (Paccurate about 1 ft²/box, [report](https://paccurate.io/posts/how-to-save-the-planet-think-inside-the-box-report); cubing -12.5%, [SCB](https://www.supplychainbrain.com/technology/all-technology/article/15879906/three-ways-that-right-sizing-packaging-benefits-the-environment));
  - cartons per pallet (Antalis 140 to 180, [packagingeurope](https://www.packagingeurope.com/antalis-reduces-co2-emissions-and-packaging-materials-for-shipping-cartons.md));
  - landed cost per part (Pack Studio);
  - carton dimensions linked to CO2e ([MDPI](https://www.mdpi.com/2076-3417/16/3/1274)).
- **Our gaps.** `Totals` already has air shipped, freight per unit, board m² per unit and CO2 per unit. It is missing board kg, ESR per level, pallet movements, and annual EUR/tCO2e savings (which need CRM volumes).

## 5. Prioritised backlog (toy importer, Asia to EU, 40HC)

### MUST (v1)
1. **Minimal input.** Product size and weight (or blister) plus a count builds the whole chain: blister, inner, outer, pallet, 40HC. Everything else sits under "more options" with presets.
2. **40HC loaded loose vs on pallets, side by side.** Show units per container and freight per unit for both. Loose loading should be shown first, since Asian toy freight is usually floor-loaded [U].
3. **PPWR ESR per level on the legal basis.** Measure against sales packaging and flag levels over 50% in red. Label it "provisional, method due 2028", with a choice of external or internal volume.
4. **Margins and limits.** Margins per level (bulge, clearance), overhang, maximum pallet height and weight, container payload, orientation locks.
5. **Customer profiles (Action, ...).** Pallet type, height and weight limits, label side. Show violations clearly.
6. **Case-strength check.** McKee BCT derated for sea-freight humidity; cases stack 2.6 m high in a 40HC.
7. **Small-change suggestions.** Ranked by gain per mm, for example "-3 mm on the blister gives +14% per 40HC", in Dutch and English.
8. **3D view.** Orbit, exploded view, drill-down from 40HC to pallet, outer, inner, blister and product, and layer-by-layer stepping.
9. **Excel batch.** Tolerant column mapping, plus a PDF sheet per article showing TiHi, pattern and label side.
10. **JSON API and CLI that match the UI.** These are for the CRM. Solves should take under 100 ms per article and work offline on Windows.

### SHOULD (v1.x)
- **Mixed-SKU 40HC per purchase order.** Priority groups, plus checks on weight distribution and centre of gravity.
- **Cost and CO2 panel.** Per unit: EUR, board m² and kg, CO2e (GLEC default). Plus annual savings from CRM volumes.
- **PPWR Annex VII export.** The binding constraint per article, with the simulation stored as evidence.
- **Stock-carton library.** Prefer existing factory carton sizes.
- **Factory sharing.** Read-only links and bilingual PDFs (EN/中文).
- **Pattern choice.** Interlock vs column.
- **What-if compare.** Two to four scenarios side by side.
- **Deployment.** Server/Docker mode with multiple users; macOS and Linux builds.

### WOW
- **Goal seek.** "+1,000 units per 40HC: what is the smallest product or blister change?" solved across the whole chain.
- **Live cascade.** Dragging a dimension instantly updates units per container, ESR and EUR per unit, which makes the speed visible.
- **Standard outer portfolio.** The fewest carton sizes that cover the whole range (CASTN-style) [U].
- **Factory loading guide.** Animated step-by-step container loading, with a QR code on the PDF that opens the 3D view.
- **Annual "air shipped" report.** m³ of air and tCO2e removed across all articles, from CRM data.
