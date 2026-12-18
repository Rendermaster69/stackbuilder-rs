// Tiny i18n: Dutch by default, English toggle. Static HTML uses data-i18n / data-i18n-title /
// data-i18n-placeholder attributes; JS uses t('key', {vars}).

const nl = {
  tabDesign: 'Ontwerp', tabBatch: 'Batch', margins: 'Marges', export: 'Export', demo: 'demo data',
  demoTitle: 'Server niet bereikbaar of ?mock=1: dit is het rekenmodel in de browser (indicatief).',
  product: 'Product', dimsLWH: 'L × B × H', weight: 'Gewicht', auto: 'auto',
  blister: 'Blister', inner: 'Inner', outer: 'Omdoos', pallet: 'Pallet', container: 'Container', customer: 'Klant',
  perBlister: 'st./blister', perInner: 'per inner', perOuter: 'per omdoos', none: 'Geen', noCustomer: 'Geen klantprofiel',
  priority: 'Prioriteit', prioSmart: 'Slim', prioCount: 'Aantal', prioAir: 'Minste lucht', prioStability: 'Stabiel', prioSimple: 'Eenvoudig',
  prioHint: 'Ctrl/Shift-klik voor een tweede prioriteit',
  more: 'Meer', less: 'Minder',
  secProduct: 'Product', name: 'Naam', sku: 'Artikelnr.', color: 'Kleur', shape: 'Vorm', orientations: 'Oriëntatie',
  orAll: 'Alle', orUpright: 'Rechtop', orFlat: 'Plat',
  shapeBox: 'Doos', shapeCylinder: 'Cilinder', shapeBag: 'Zak',
  secBlister: 'Blister', hangTab: 'Ophangoog (euro-gat)', headerHeight: 'Kopkaart', cardThickness: 'Kaartdikte', fixedDims: 'Vaste maat',
  secCases: 'Inner & omdoos', innerDims: 'Inner vaste maat', outerDims: 'Omdoos vaste maat', flute: 'Golf', wall: 'Wand', fluteAuto: 'standaard',
  secPallet: 'Pallet & stapelen', maxHeight: 'Max. hoogte (incl. pallet)', maxWeight: 'Max. gewicht lading', overhang: 'Overhang L / B',
  maxLayers: 'Max. lagen', maxCount: 'Max. dozen', uprightOnly: 'Omdoos rechtop (this side up)', mixedLayers: 'Gemengde lagen toestaan',
  mixedOrient: 'Gedraaide dozen in een laag', stackable: 'Pallets stapelbaar in container', caseGap: 'Ruimte tussen dozen',
  secQty: 'Aantal & kosten', quantity: 'Te verschepen (st.)', freight: 'Vracht per container', perPallet: 'Kosten per pallet', boardPrice: 'Karton €/m²', co2: 'CO₂ per container (kg)',
  secExtra: 'Extra velden (CRM)', addField: '+ veld', key: 'sleutel', value: 'waarde',
  perPalletKpi: 'Per pallet', perContainerKpi: 'Per container', airKpi: 'Lucht', tihiKpi: 'TiHi', heightKpi: 'Hoogte', weightKpi: 'Gewicht', ppwrKpi: 'PPWR lege ruimte',
  units: 'st.', cases: 'dozen', pallets: 'pallets', layers: 'lagen', loose: 'los', layer: 'Laag',
  calcIn: 'berekend in {ms}', calcBusy: 'rekenen…', calcErr: 'fout',
  options: 'Palletopties', suggestions: 'Slimme voorstellen', alternatives: 'Alternatieven', messages: 'Meldingen',
  apply: 'Toepassen', use: 'Gebruik', applied: 'Toegepast: {what}', undo: 'Ongedaan maken',
  noSuggestions: 'Geen kleine maatwijziging die meer oplevert. Mooi zo.', noAlternatives: 'Geen alternatieven.',
  rank: '#{n}', recommended: 'Advies', air: 'lucht', stability: 'stabiel',
  views: 'Aanzichten', iso: 'ISO', front: 'Voor', side: 'Zij', top: 'Boven', ortho: 'Ortho', fit: 'Passend', explode: 'Exploded', build: 'Bouw', dimsToggle: 'Maten', ao: 'Schaduw',
  explodeTitle: 'Exploded view (E)', buildTitle: 'Bouw-animatie (B)', layerTitle: 'Lagen tonen',
  lvl_container: 'Container', lvl_pallet: 'Pallet', lvl_outer: 'Omdoos', lvl_inner: 'Inner', lvl_blister: 'Blister', lvl_product: 'Product',
  clickToOpen: 'klik om te openen', escUp: 'Esc = niveau omhoog',
  pngExport: 'Afbeelding (PNG)', report: 'Rapport (print/PDF)', jsonExport: 'JSON (request + response)', copyLink: 'API-request kopiëren',
  copied: 'Gekopieerd', saved: 'Opgeslagen',
  marginsTitle: 'Marges & toleranties', marginsSub: 'Speling en wanddiktes die de engine gebruikt bij het ontwerpen van blister, inner en omdoos.',
  reset: 'Standaard herstellen', close: 'Sluiten',
  m_productInBlister: 'Product → blister', m_productInBlister_h: 'Totale speling per maat tussen product en blisterholte (2 mm = 1 mm per kant).',
  m_inInner: 'Inhoud → inner', m_inInner_h: 'Totale speling per maat tussen blisters/producten en de inner.',
  m_inOuter: 'Inhoud → omdoos', m_inOuter_h: 'Totale speling per maat tussen inhoud en omdoos.',
  m_innerWall: 'Wand inner', m_innerWall_h: 'Wanddikte per kant als er geen golf gekozen is.',
  m_outerWall: 'Wand omdoos', m_outerWall_h: 'Wanddikte per kant als er geen golf gekozen is (C-golf ≈ 4 mm).',
  m_heightWallLayers: 'Kartonlagen in hoogte', m_heightWallLayers_h: 'Vouwdoos (RSC): 2 kleppen boven + 2 onder = 4 lagen.',
  m_caseBulge: 'Bolling gevulde doos', m_caseBulge_h: 'Extra ruimte per maat op de pallet voor bolling/meettolerantie.',
  m_containerDoorGap: 'Vrij bij deuren', m_containerDoorGap_h: 'Ruimte die vrij blijft bij de containerdeuren (in de lengte).',
  m_containerSideGap: 'Vrij langs wanden', m_containerSideGap_h: 'Totale vrije ruimte langs de zijwanden.',
  m_containerTopGap: 'Vrij onder dak', m_containerTopGap_h: 'Ruimte die vrij blijft onder het containerdak.',
  m_palletGap: 'Tussen pallets', m_palletGap_h: 'Ruimte tussen pallets in de container.',
  unitMm: 'mm', unitLayers: 'lagen',
  batchTitle: 'Batch: Excel of CSV doorrekenen', batchDrop: 'Sleep een Excel- of CSV-bestand hierheen', batchOr: 'of', batchPick: 'Kies bestand',
  batchHint: 'Kolommen: naam, sku, lengte, breedte, hoogte, gewicht, aantal, omdoos. Instellingen van het ontwerpscherm (pallet, container, klant, marges) worden gebruikt.',
  batchTemplate: 'Voorbeeld-CSV', batchRunning: 'Bezig met {n} artikelen…', batchDone: '{n} artikelen in {ms}', batchDownload: 'Download resultaat',
  batchXlsxMock: 'Excel vereist de server. In demo-modus werkt CSV.', batchErr: 'Batch mislukt: {err}',
  colName: 'Artikel', colDims: 'Maat (mm)', colCase: 'Omdoos', colTihi: 'TiHi', colPallet: 'Per pallet', colContainer: 'Per container', colAir: 'Lucht', colPattern: 'Laag',
  open: 'Openen',
  reportTitle: 'Verpakkingsrapport', reportDate: 'Datum', reportChain: 'Verpakkingsketen', reportPallet: 'Pallet', reportLayers: 'Laagpatronen', reportViews: 'Aanzichten',
  level: 'Niveau', dimsCol: 'Buitenmaat', countCol: 'Aantal', weightCol: 'Gewicht', fillCol: 'Vulling', emptyCol: 'Lege ruimte',
  tip_dims: 'Maat', tip_weight: 'Gewicht', tip_units: 'Inhoud', tip_layer: 'Laag', tip_pos: 'Positie',
  errEngine: 'De engine gaf een fout', errNetwork: 'Server niet bereikbaar, overgeschakeld op demo-model',
  shortcuts: 'Sneltoetsen', sc_e: 'exploded view', sc_14: 'aanzichten', sc_esc: 'niveau omhoog', sc_f: 'passend maken', sc_b: 'bouw-animatie', sc_o: 'orthografisch', sc_d: 'maatlijnen',
  bct: 'BCT', limit_height: 'hoogte', limit_weight: 'gewicht', limit_maxLayers: 'max. lagen', limit_maxCount: 'max. dozen', limitBy: 'begrensd door {x}',
  board: 'karton', perUnit: 'per stuk', freightUnit: 'vracht/st.', co2Unit: 'CO₂/st.', palletsNeeded: 'pallets nodig', containersNeeded: 'containers nodig',
};

const en = {
  tabDesign: 'Design', tabBatch: 'Batch', margins: 'Margins', export: 'Export', demo: 'demo data',
  demoTitle: 'Server unreachable or ?mock=1: this is the in-browser model (indicative).',
  product: 'Product', dimsLWH: 'L × W × H', weight: 'Weight', auto: 'auto',
  blister: 'Blister', inner: 'Inner', outer: 'Case', pallet: 'Pallet', container: 'Container', customer: 'Customer',
  perBlister: 'pcs/blister', perInner: 'per inner', perOuter: 'per case', none: 'None', noCustomer: 'No customer profile',
  priority: 'Priority', prioSmart: 'Smart', prioCount: 'Count', prioAir: 'Least air', prioStability: 'Stable', prioSimple: 'Simple',
  prioHint: 'Ctrl/Shift-click for a second priority',
  more: 'More', less: 'Less',
  secProduct: 'Product', name: 'Name', sku: 'SKU', color: 'Colour', shape: 'Shape', orientations: 'Orientation',
  orAll: 'All', orUpright: 'Upright', orFlat: 'Flat',
  shapeBox: 'Box', shapeCylinder: 'Cylinder', shapeBag: 'Bag',
  secBlister: 'Blister', hangTab: 'Hang tab (euro hole)', headerHeight: 'Header card', cardThickness: 'Card thickness', fixedDims: 'Fixed size',
  secCases: 'Inner & case', innerDims: 'Inner fixed size', outerDims: 'Case fixed size', flute: 'Flute', wall: 'Wall', fluteAuto: 'default',
  secPallet: 'Pallet & stacking', maxHeight: 'Max height (incl. pallet)', maxWeight: 'Max load weight', overhang: 'Overhang L / W',
  maxLayers: 'Max layers', maxCount: 'Max cases', uprightOnly: 'Case upright (this side up)', mixedLayers: 'Allow mixed layers',
  mixedOrient: 'Rotated cases within a layer', stackable: 'Pallets stackable in container', caseGap: 'Gap between cases',
  secQty: 'Quantity & costs', quantity: 'To ship (pcs)', freight: 'Freight per container', perPallet: 'Cost per pallet', boardPrice: 'Board €/m²', co2: 'CO₂ per container (kg)',
  secExtra: 'Extra fields (CRM)', addField: '+ field', key: 'key', value: 'value',
  perPalletKpi: 'Per pallet', perContainerKpi: 'Per container', airKpi: 'Air', tihiKpi: 'TiHi', heightKpi: 'Height', weightKpi: 'Weight', ppwrKpi: 'PPWR empty space',
  units: 'pcs', cases: 'cases', pallets: 'pallets', layers: 'layers', loose: 'loose', layer: 'Layer',
  calcIn: 'computed in {ms}', calcBusy: 'computing…', calcErr: 'error',
  options: 'Pallet options', suggestions: 'Smart suggestions', alternatives: 'Alternatives', messages: 'Messages',
  apply: 'Apply', use: 'Use', applied: 'Applied: {what}', undo: 'Undo',
  noSuggestions: 'No small size change gives more. Nice.', noAlternatives: 'No alternatives.',
  rank: '#{n}', recommended: 'Advice', air: 'air', stability: 'stable',
  views: 'Views', iso: 'ISO', front: 'Front', side: 'Side', top: 'Top', ortho: 'Ortho', fit: 'Fit', explode: 'Exploded', build: 'Build', dimsToggle: 'Dims', ao: 'Shadows',
  explodeTitle: 'Exploded view (E)', buildTitle: 'Build animation (B)', layerTitle: 'Show layers',
  lvl_container: 'Container', lvl_pallet: 'Pallet', lvl_outer: 'Case', lvl_inner: 'Inner', lvl_blister: 'Blister', lvl_product: 'Product',
  clickToOpen: 'click to open', escUp: 'Esc = level up',
  pngExport: 'Image (PNG)', report: 'Report (print/PDF)', jsonExport: 'JSON (request + response)', copyLink: 'Copy API request',
  copied: 'Copied', saved: 'Saved',
  marginsTitle: 'Margins & tolerances', marginsSub: 'Clearances and wall thicknesses the engine uses when designing blister, inner and case.',
  reset: 'Restore defaults', close: 'Close',
  m_productInBlister: 'Product → blister', m_productInBlister_h: 'Total clearance per dimension between product and blister cavity (2 mm = 1 mm per side).',
  m_inInner: 'Contents → inner', m_inInner_h: 'Total clearance per dimension between blisters/products and the inner.',
  m_inOuter: 'Contents → case', m_inOuter_h: 'Total clearance per dimension between contents and the shipping case.',
  m_innerWall: 'Inner wall', m_innerWall_h: 'Wall thickness per side when no flute is chosen.',
  m_outerWall: 'Case wall', m_outerWall_h: 'Wall thickness per side when no flute is chosen (C flute ≈ 4 mm).',
  m_heightWallLayers: 'Board layers in height', m_heightWallLayers_h: 'RSC: 2 flaps on top + 2 at the bottom = 4 layers.',
  m_caseBulge: 'Filled case bulge', m_caseBulge_h: 'Extra space per dimension on the pallet for bulge / measuring tolerance.',
  m_containerDoorGap: 'Free at doors', m_containerDoorGap_h: 'Space kept free at the container doors (along the length).',
  m_containerSideGap: 'Free along walls', m_containerSideGap_h: 'Total free space along the side walls.',
  m_containerTopGap: 'Free under roof', m_containerTopGap_h: 'Space kept free under the container roof.',
  m_palletGap: 'Between pallets', m_palletGap_h: 'Space between pallets in the container.',
  unitMm: 'mm', unitLayers: 'layers',
  batchTitle: 'Batch: run an Excel or CSV file', batchDrop: 'Drop an Excel or CSV file here', batchOr: 'or', batchPick: 'Choose file',
  batchHint: 'Columns: name, sku, length, width, height, weight, quantity, outer. Settings from the design screen (pallet, container, customer, margins) are used.',
  batchTemplate: 'Sample CSV', batchRunning: 'Running {n} items…', batchDone: '{n} items in {ms}', batchDownload: 'Download result',
  batchXlsxMock: 'Excel needs the server. CSV works in demo mode.', batchErr: 'Batch failed: {err}',
  colName: 'Item', colDims: 'Size (mm)', colCase: 'Case', colTihi: 'TiHi', colPallet: 'Per pallet', colContainer: 'Per container', colAir: 'Air', colPattern: 'Layer',
  open: 'Open',
  reportTitle: 'Packaging report', reportDate: 'Date', reportChain: 'Packaging chain', reportPallet: 'Pallet', reportLayers: 'Layer patterns', reportViews: 'Views',
  level: 'Level', dimsCol: 'Outside size', countCol: 'Count', weightCol: 'Weight', fillCol: 'Fill', emptyCol: 'Empty space',
  tip_dims: 'Size', tip_weight: 'Weight', tip_units: 'Contents', tip_layer: 'Layer', tip_pos: 'Position',
  errEngine: 'The engine returned an error', errNetwork: 'Server unreachable, switched to the demo model',
  shortcuts: 'Shortcuts', sc_e: 'exploded view', sc_14: 'views', sc_esc: 'level up', sc_f: 'fit to view', sc_b: 'build animation', sc_o: 'orthographic', sc_d: 'dimension lines',
  bct: 'BCT', limit_height: 'height', limit_weight: 'weight', limit_maxLayers: 'max layers', limit_maxCount: 'max cases', limitBy: 'limited by {x}',
  board: 'board', perUnit: 'per unit', freightUnit: 'freight/pc', co2Unit: 'CO₂/pc', palletsNeeded: 'pallets needed', containersNeeded: 'containers needed',
};

// Tags from the engine are Dutch; translate the known ones for English.
const TAGS_EN = {
  'Eén patroon': 'One pattern', 'In verband': 'Interlocked', 'Kolommen': 'Columns', 'Gemengde lagen': 'Mixed layers',
  'Gemengd gedraaid': 'Mixed rotation', 'Op zijkant': 'On its side', 'Gewichtslimiet': 'Weight limit', 'Overhang': 'Overhang',
  'BCT ok': 'BCT ok', 'BCT krap': 'BCT tight', 'Rechtop': 'Upright',
};

const DICTS = { nl, en };
let lang = 'nl';
const listeners = new Set();

export function setLang(l) {
  lang = DICTS[l] ? l : 'nl';
  document.documentElement.lang = lang;
  applyStatic(document);
  listeners.forEach((f) => f(lang));
}
export const getLang = () => lang;
export const onLang = (f) => listeners.add(f);

export function t(key, vars) {
  let s = DICTS[lang][key] ?? DICTS.nl[key] ?? key;
  if (vars) for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, v);
  return s;
}

export const tag = (s) => (lang === 'en' ? TAGS_EN[s] || s : s);

export function applyStatic(root) {
  root.querySelectorAll('[data-i18n]').forEach((el) => { el.textContent = t(el.dataset.i18n); });
  root.querySelectorAll('[data-i18n-title]').forEach((el) => { el.title = t(el.dataset.i18nTitle); });
  root.querySelectorAll('[data-i18n-ph]').forEach((el) => { el.placeholder = t(el.dataset.i18nPh); });
  root.querySelectorAll('[data-i18n-aria]').forEach((el) => { el.setAttribute('aria-label', t(el.dataset.i18nAria)); });
}
