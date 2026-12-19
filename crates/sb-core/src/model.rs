//! Domain model and **JSON contract** shared by the engine, the HTTP API, the CLI, the CRM
//! integration and the 3D web UI.
//!
//! Conventions (do not break them, the UI and external clients rely on them):
//! * All lengths in **millimetres**, all weights in **kilograms**, money in **EUR**.
//! * JSON field names are `camelCase`. Every request field except the product size is optional:
//!   the engine fills in sensible defaults ("super simple, extra values when you need them").
//! * Coordinates: x = pallet/container length, y = width, z = up. Origin is the lower-left-front
//!   corner of the carrier (pallet deck / container floor). Placements are lower-left corners.
//! * `maxHeight` is **including** the pallet, exactly like the existing StackBuilder plugin.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

pub type Mm = f64;
pub type Kg = f64;

// ---------------------------------------------------------------------------------------------
// Basic geometry
// ---------------------------------------------------------------------------------------------

/// A box size. Accepts `{length,width,height}` or the short `{l,w,h}` / `{L,W,H}` spellings.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Dims {
    #[serde(alias = "l", alias = "L")]
    pub length: Mm,
    #[serde(alias = "w", alias = "W")]
    pub width: Mm,
    #[serde(alias = "h", alias = "H")]
    pub height: Mm,
}

impl Dims {
    pub const fn new(length: Mm, width: Mm, height: Mm) -> Self {
        Self {
            length,
            width,
            height,
        }
    }
    pub fn volume(&self) -> f64 {
        self.length * self.width * self.height
    }
    pub fn as_array(&self) -> [Mm; 3] {
        [self.length, self.width, self.height]
    }
    pub fn from_array(a: [Mm; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }
    pub fn is_valid(&self) -> bool {
        self.length > 0.0
            && self.width > 0.0
            && self.height > 0.0
            && self.length.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }
}

/// One of the three box axes, in terms of the box's *own* length/width/height.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Axis {
    Length,
    Width,
    Height,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::Length, Axis::Width, Axis::Height];
    pub fn index(self) -> usize {
        match self {
            Axis::Length => 0,
            Axis::Width => 1,
            Axis::Height => 2,
        }
    }
}

/// How a box is placed: which of its own axes points up, and whether the remaining two are
/// swapped on the floor. `placed()` gives the size along (x, y, z).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Orient {
    pub vertical: Axis,
    /// false: the lower-index remaining axis runs along x. true: it runs along y.
    pub swapped: bool,
}

impl Orient {
    pub const UPRIGHT: Orient = Orient {
        vertical: Axis::Height,
        swapped: false,
    };

    /// Size of `d` along x, y, z when placed with this orientation.
    pub fn placed(&self, d: Dims) -> Dims {
        let a = d.as_array();
        let (i, j) = match self.vertical {
            Axis::Length => (1, 2),
            Axis::Width => (0, 2),
            Axis::Height => (0, 1),
        };
        let (x, y) = if self.swapped {
            (a[j], a[i])
        } else {
            (a[i], a[j])
        };
        Dims::new(x, y, a[self.vertical.index()])
    }
}

/// Which of the box's own axes may point up. JSON: `"upright"`, `"all"`, `"flat"` (= height or
/// width up, never on its length) or a mask `[lengthUp, widthUp, heightUp]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Orientations(pub [bool; 3]);

impl Orientations {
    pub const ALL: Orientations = Orientations([true, true, true]);
    pub const UPRIGHT: Orientations = Orientations([false, false, true]);
    pub fn allows(&self, axis: Axis) -> bool {
        self.0[axis.index()]
    }
    pub fn any(&self) -> bool {
        self.0.iter().any(|b| *b)
    }
    /// Axes allowed by both.
    pub fn intersect(self, other: Orientations) -> Orientations {
        Orientations([
            self.0[0] && other.0[0],
            self.0[1] && other.0[1],
            self.0[2] && other.0[2],
        ])
    }
}

impl Default for Orientations {
    fn default() -> Self {
        Orientations::ALL
    }
}

impl Serialize for Orientations {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            [true, true, true] => s.serialize_str("all"),
            [false, false, true] => s.serialize_str("upright"),
            m => m.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Orientations {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Name(String),
            Mask([bool; 3]),
        }
        match Raw::deserialize(d)? {
            Raw::Mask(m) => Ok(Orientations(m)),
            Raw::Name(n) => match n.trim().to_ascii_lowercase().as_str() {
                "all" | "any" | "alle" | "" => Ok(Orientations::ALL),
                "upright" | "up" | "rechtop" | "thissideup" | "this side up" => {
                    Ok(Orientations::UPRIGHT)
                }
                "flat" | "plat" => Ok(Orientations([false, true, true])),
                other => Err(serde::de::Error::custom(format!(
                    "unknown orientations '{other}', use upright | all | flat | [l,w,h]"
                ))),
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Packaging levels
// ---------------------------------------------------------------------------------------------

/// The packaging hierarchy, from the smallest unit up. Used for drill-down in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Product,
    Blister,
    Inner,
    Outer,
    Pallet,
    Container,
}

/// Visual hint for the 3D renderer; does not change the maths (everything is a box).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    #[default]
    Box,
    Cylinder,
    BlisterCard,
    Clamshell,
    WindowBox,
    Bag,
}

/// The thing being packed. Only the size is required.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProductSpec {
    pub name: String,
    pub sku: Option<String>,
    #[serde(flatten)]
    pub dims: Dims,
    /// Gross weight per unit (kg). If absent the engine estimates it (density 0.15 kg/dm3) and warns.
    pub weight: Option<Kg>,
    pub orientations: Orientations,
    pub shape: Shape,
    /// Hex colour for the 3D view, e.g. "#ff4d6d".
    pub color: Option<String>,
    /// Free extra fields (e.g. from the CRM) that are carried through untouched.
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Optional blister / clamshell / card around the product.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlisterSpec {
    pub enabled: bool,
    /// External size. `None` = derive from the product + margins (+ hang-tab header).
    pub dims: Option<Dims>,
    /// Products per blister.
    pub units: u32,
    /// Packaging weight per blister (kg), added to the product weight.
    pub tare: Option<Kg>,
    pub shape: Shape,
    /// Euro-hole / hang tab: adds `headerHeight` on top of the cavity.
    pub hang_tab: bool,
    pub header_height: Mm,
    /// Card thickness when the blister is derived (mm).
    pub card_thickness: Mm,
}

impl Default for BlisterSpec {
    fn default() -> Self {
        Self {
            enabled: true,
            dims: None,
            units: 1,
            tare: None,
            shape: Shape::BlisterCard,
            hang_tab: false,
            header_height: 30.0,
            card_thickness: 1.0,
        }
    }
}

/// How many child units go in a case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CountSpec {
    /// Exactly this many.
    Fixed(u32),
    /// The engine picks the best count in this range (inclusive).
    Range { min: u32, max: u32 },
    /// The engine picks the best count from this list.
    List(Vec<u32>),
    /// `"auto"`: the engine picks from common retail counts (2..96).
    Auto(String),
}

impl Default for CountSpec {
    fn default() -> Self {
        CountSpec::Auto("auto".into())
    }
}

/// Corrugated board grade, used for wall thickness defaults and the BCT (box compression) check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Flute {
    F,
    E,
    B,
    #[default]
    C,
    A,
    Eb,
    Bc,
    /// Folding carton / board, no flute.
    Carton,
}

/// An inner box or an outer (shipper) case. `"outer": {}` means: design an outer case for me
/// (`enabled` defaults to true when the object is present).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CaseSpec {
    pub enabled: bool,
    pub name: String,
    /// Fixed external size. `None` = the engine designs the case around its contents.
    pub dims: Option<Dims>,
    pub count: CountSpec,
    /// Force the arrangement of the contents [nx, ny, nz].
    pub grid: Option<[u32; 3]>,
    pub flute: Option<Flute>,
    /// Wall thickness override (mm). Default comes from the flute.
    pub wall: Option<Mm>,
    /// Empty case weight (kg). Default is estimated from the board area.
    pub tare: Option<Kg>,
    /// Edge crush test value of the board (kN/m) for the BCT check. Default from the flute.
    pub ect: Option<f64>,
    /// How the case may be placed (default: any way). The engine narrows this further so that
    /// the product inside keeps one of its own allowed axes up (an upright product makes every
    /// case around it upright too).
    pub orientations: Option<Orientations>,
}

impl Default for CaseSpec {
    fn default() -> Self {
        Self {
            enabled: true,
            name: String::new(),
            dims: None,
            count: CountSpec::default(),
            grid: None,
            flute: None,
            wall: None,
            tare: None,
            ect: None,
            orientations: None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Carriers: pallets, containers, trucks
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PalletDef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(alias = "l")]
    pub length: Mm,
    #[serde(alias = "w")]
    pub width: Mm,
    /// Deck height of the empty pallet.
    #[serde(alias = "h")]
    pub height: Mm,
    /// Tare weight (kg).
    #[serde(default)]
    pub weight: Kg,
    /// Max load (kg).
    #[serde(default)]
    pub max_load: Option<Kg>,
}

/// `"EUR"` or a full custom pallet object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PalletInput {
    Preset(String),
    Custom(PalletDef),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerDef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Internal dimensions.
    #[serde(alias = "l")]
    pub length: Mm,
    #[serde(alias = "w")]
    pub width: Mm,
    #[serde(alias = "h")]
    pub height: Mm,
    #[serde(default)]
    pub door_width: Option<Mm>,
    #[serde(default)]
    pub door_height: Option<Mm>,
    /// Max payload (kg).
    #[serde(default, alias = "maxLoad")]
    pub max_payload: Option<Kg>,
    #[serde(default)]
    pub tare: Option<Kg>,
}

/// `"40HC"` or a full custom container / trailer object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContainerInput {
    Preset(String),
    Custom(ContainerDef),
}

// ---------------------------------------------------------------------------------------------
// Constraints, margins, priorities, costs
// ---------------------------------------------------------------------------------------------

/// Overhang per side: a number for both directions or `[length, width]`. Negative = inset.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Overhang {
    pub length: Mm,
    pub width: Mm,
}

impl Serialize for Overhang {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        [self.length, self.width].serialize(s)
    }
}

impl<'de> Deserialize<'de> for Overhang {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            One(f64),
            Two([f64; 2]),
        }
        Ok(match Raw::deserialize(d)? {
            Raw::One(v) => Overhang {
                length: v,
                width: v,
            },
            Raw::Two([l, w]) => Overhang {
                length: l,
                width: w,
            },
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Constraints {
    /// Max total height including the pallet (mm). Default 1800.
    pub max_height: Option<Mm>,
    /// Max load weight on the pallet (kg), excluding the pallet itself.
    pub max_weight: Option<Kg>,
    pub overhang: Option<Overhang>,
    /// "This side up" for the shipping case.
    pub upright_only: Option<bool>,
    pub max_layers: Option<u32>,
    pub max_count: Option<u32>,
    /// Allow two different layer types (e.g. `14 x 2 + 10 x 3`).
    pub allow_mixed_layers: bool,
    /// Allow a layer pattern that mixes rotated and non-rotated cases.
    pub allow_mixed_orientation: bool,
    /// Pallets may be stacked on each other in the container/truck.
    pub pallets_stackable: bool,
    /// Gap between cases on a pallet (mm), on top of the margins.
    pub case_gap: Mm,
}

impl Default for Constraints {
    fn default() -> Self {
        Self {
            max_height: None,
            max_weight: None,
            overhang: None,
            upright_only: None,
            max_layers: None,
            max_count: None,
            allow_mixed_layers: true,
            allow_mixed_orientation: true,
            pallets_stackable: false,
            case_gap: 0.0,
        }
    }
}

/// Packaging tolerances ("marges"). Clearances are the **total** extra space per dimension
/// (so 4 mm = 2 mm on each side). Walls are per side.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Margins {
    /// Cavity clearance product -> blister (total per dimension).
    pub product_in_blister: Mm,
    /// Clearance blister (or product) -> inner box (total per dimension).
    pub in_inner: Mm,
    /// Clearance contents -> outer case (total per dimension).
    pub in_outer: Mm,
    /// Default inner wall thickness (mm) when no flute is given.
    pub inner_wall: Mm,
    /// Default outer wall thickness (mm) when no flute is given.
    pub outer_wall: Mm,
    /// Board layers in the height (RSC: 2 flaps top + 2 bottom = 4 walls; 2 = single overlap).
    pub height_wall_layers: u32,
    /// Allowed bulge / measurement tolerance of a filled case (mm, total per dimension).
    pub case_bulge: Mm,
    /// Free space kept at the container doors (mm, along the length). Default 0, like the old
    /// engine (25 EUR pallets in a 40HC); a tight load gives an info message instead.
    pub container_door_gap: Mm,
    /// Free space kept along the container side walls (mm, total). Default 0 (see above).
    pub container_side_gap: Mm,
    /// Free space kept under the container roof (mm).
    pub container_top_gap: Mm,
    /// Gap between pallets in the container (mm).
    pub pallet_gap: Mm,
}

impl Default for Margins {
    fn default() -> Self {
        Self {
            product_in_blister: 2.0,
            in_inner: 2.0,
            in_outer: 3.0,
            inner_wall: 1.5,
            outer_wall: 4.0,
            height_wall_layers: 4,
            case_bulge: 0.0,
            container_door_gap: 0.0,
            container_side_gap: 0.0,
            container_top_gap: 30.0,
            pallet_gap: 0.0,
        }
    }
}

/// Ranking weights. JSON: `"count"`, `"count,stability"` (first weighs most) or
/// `{ "count": 1, "air": 0.5 }`. Keys: smart (default), count, air (alias lucht),
/// gaps (alias vulling), stability, simple, low, cost, board.
///
/// `smart` (the default): maximise count, but an option within ~2% of the best count that is
/// clearly simpler to stack (one layer type, no mixed orientations, good interlock) ranks first.
/// This is what the planners asked for: a simple repeating pattern beats +1.7% with 4 layer types.
#[derive(Debug, Clone, PartialEq)]
pub struct Priority(pub BTreeMap<String, f64>);

impl Default for Priority {
    fn default() -> Self {
        let mut m = BTreeMap::new();
        m.insert("smart".to_string(), 1.0);
        Priority(m)
    }
}

impl Priority {
    pub fn weight(&self, key: &str) -> f64 {
        self.0.get(key).copied().unwrap_or(0.0)
    }
    fn normalise_key(k: &str) -> String {
        match k.trim().to_ascii_lowercase().as_str() {
            "lucht" | "air" | "minair" => "air".into(),
            "vulling" | "gaps" | "fill" => "gaps".into(),
            "stabiliteit" | "stability" | "interlock" => "stability".into(),
            "eenvoudig" | "simple" => "simple".into(),
            "laag" | "low" => "low".into(),
            "aantal" | "count" | "max" => "count".into(),
            "slim" | "smart" | "auto" => "smart".into(),
            "kosten" | "cost" => "cost".into(),
            "karton" | "board" | "cardboard" => "board".into(),
            other => other.to_string(),
        }
    }
}

impl Serialize for Priority {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Priority {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Text(String),
            Weights(BTreeMap<String, f64>),
        }
        let mut m = BTreeMap::new();
        match Raw::deserialize(d)? {
            Raw::Text(t) => {
                let parts: Vec<_> = t.split(',').filter(|p| !p.trim().is_empty()).collect();
                let n = parts.len().max(1) as f64;
                for (i, p) in parts.iter().enumerate() {
                    // first weighs most: 1.0, then decreasing
                    m.insert(Priority::normalise_key(p), (n - i as f64) / n);
                }
            }
            Raw::Weights(w) => {
                for (k, v) in w {
                    m.insert(Priority::normalise_key(&k), v);
                }
            }
        }
        if m.is_empty() {
            return Ok(Priority::default());
        }
        Ok(Priority(m))
    }
}

/// Optional cost / sustainability inputs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Costs {
    /// Freight per container (EUR), e.g. Asia -> Rotterdam 40HC.
    pub container_freight: Option<f64>,
    /// Handling / storage cost per pallet (EUR).
    pub per_pallet: Option<f64>,
    /// Corrugated board price (EUR / m2).
    pub board_per_m2: Option<f64>,
    /// CO2e per container trip (kg). Default from a GLEC-style estimate.
    pub co2_per_container: Option<f64>,
}

/// Options for the "small change, big win" search.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SuggestOptions {
    pub enabled: bool,
    /// Which level to vary. Default: the lowest level the user entered (product).
    pub levels: Vec<Level>,
    /// +/- tolerance per dimension (mm) [length, width, height].
    pub tolerance: [Mm; 3],
    /// Step (mm). 0 = smart: only evaluate breakpoints where a count changes.
    pub step: Mm,
    /// "both", "shrink" or "grow".
    pub direction: String,
    pub max_suggestions: usize,
    /// Only allow variants that keep at least this fraction of the original volume (e.g. 0.98).
    pub min_volume_ratio: Option<f64>,
}

impl Default for SuggestOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            levels: vec![],
            tolerance: [10.0, 10.0, 10.0],
            step: 0.0,
            direction: "both".into(),
            max_suggestions: 6,
            min_volume_ratio: None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The request
// ---------------------------------------------------------------------------------------------

/// One calculation. Minimal valid request: `{ "product": { "length": 385, "width": 285, "height": 230 } }`
/// -> the product itself is the shipping case, on a EUR pallet, max 1800 mm.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SolveRequest {
    pub product: ProductSpec,
    pub blister: Option<BlisterSpec>,
    pub inner: Option<CaseSpec>,
    pub outer: Option<CaseSpec>,
    /// Default `"EUR"`.
    pub pallet: Option<PalletInput>,
    pub container: Option<ContainerInput>,
    /// Customer profile name (e.g. "Action"); its rules sit between the defaults and the request.
    pub customer: Option<String>,
    pub constraints: Constraints,
    pub margins: Option<Margins>,
    pub priority: Priority,
    /// Units to ship, for pallets/containers needed.
    pub quantity: Option<u64>,
    pub costs: Costs,
    /// Number of ranked pallet options to return (default 5).
    pub top: Option<usize>,
    pub suggest: Option<SuggestOptions>,
    /// Free extra fields carried through (CRM ids etc).
    pub extra: BTreeMap<String, serde_json::Value>,
}

// ---------------------------------------------------------------------------------------------
// The response
// ---------------------------------------------------------------------------------------------

/// Arrangement of identical children inside a case: `nx * ny * nz`, each child placed with `orient`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grid {
    pub nx: u32,
    pub ny: u32,
    pub nz: u32,
    pub orient: Orient,
    /// Child size along x, y, z after orientation.
    pub child_placed: Dims,
}

impl Grid {
    pub fn count(&self) -> u32 {
        self.nx * self.ny * self.nz
    }
}

/// One level of the packaging chain (product, blister, inner, outer).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelInfo {
    pub level: Level,
    pub name: String,
    /// External size.
    pub dims: Dims,
    /// Internal (usable) size, for cases.
    pub inner_dims: Option<Dims>,
    /// Gross weight of one unit of this level (kg).
    pub weight: Kg,
    pub tare: Kg,
    /// Products contained in one unit of this level.
    pub units: u32,
    /// The level directly inside, and how many of it.
    pub child: Option<Level>,
    pub child_count: u32,
    pub grid: Option<Grid>,
    /// Child volume / internal volume (%).
    pub fill_pct: f64,
    /// PPWR empty space ratio (%) = 100 - product volume / external volume of this level.
    pub empty_space_pct: f64,
    /// Board area of this case (m2), if a case.
    pub board_m2: Option<f64>,
    pub flute: Option<Flute>,
    pub shape: Shape,
    /// true when the engine designed this level (vs. fixed by the user).
    pub designed: bool,
}

/// A case placed in a layer: lower-left corner; `rot` = the footprint is turned 90 degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place2 {
    pub x: Mm,
    pub y: Mm,
    pub rot: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PatternKind {
    Column,
    Block,
    TwoBlock,
    Guillotine,
    FiveBlock,
    Pinwheel,
    Spiral,
}

/// One layer pattern. Footprint of an un-rotated case is `a` (x) by `b` (y), height `height`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerPattern {
    pub kind: PatternKind,
    /// Orientation of the case for an un-rotated placement.
    pub orient: Orient,
    pub a: Mm,
    pub b: Mm,
    pub height: Mm,
    pub places: Vec<Place2>,
    pub count: u32,
    /// Bounding box of the layer (x, y).
    pub span: [Mm; 2],
    /// Layer area / carrier area (%).
    pub area_pct: f64,
}

/// A layer in the stack: which pattern, at which height, and whether it is mirrored/turned to
/// interlock with the layer below.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackLayer {
    pub pattern: u32,
    /// Bottom of the layer, measured from the pallet deck (mm).
    pub z: Mm,
    pub flip_x: bool,
    pub flip_y: bool,
}

/// Box compression check (McKee) for the bottom case.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BctCheck {
    /// Estimated box compression strength (kgf).
    pub bct_kg: f64,
    /// Load on the bottom case (kg).
    pub load_kg: f64,
    /// Overall safety factor applied (humidity, time, pattern).
    pub safety_factor: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PalletSolution {
    pub rank: u32,
    pub score: f64,
    /// Cases on the pallet.
    pub count: u32,
    /// Products on the pallet.
    pub units: u64,
    /// e.g. "12 x 7" or "14 x 2 + 10 x 3".
    pub ti_hi: String,
    pub layers: u32,
    pub patterns: Vec<LayerPattern>,
    pub stack: Vec<StackLayer>,
    pub pallet: PalletDef,
    /// Bounding box of the load (without pallet).
    pub load_dims: Dims,
    /// Height including pallet.
    pub total_height: Mm,
    pub load_weight: Kg,
    pub total_weight: Kg,
    /// Product volume / (pallet area x allowed height) (%).
    pub volume_eff_pct: f64,
    pub air_pct: f64,
    /// Case volume / load bounding box (%).
    pub fill_of_stack_pct: f64,
    pub area_eff_pct: f64,
    /// 0..100, share of cases resting on two or more cases below.
    pub stability_pct: f64,
    pub layer_types: u32,
    pub mixed_orientation: bool,
    /// What stopped the stack: "height", "weight", "maxLayers", "maxCount".
    pub limit: String,
    pub bct: Option<BctCheck>,
    /// Short Dutch labels for the UI, e.g. "Eén patroon", "In verband".
    pub tags: Vec<String>,
}

/// Pallets (or loose cases) on the container floor.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerLoad {
    /// "pallets" or "cases".
    pub kind: String,
    /// Pallets (or cases) in the container.
    pub count: u32,
    pub units: u64,
    /// Floor pattern of pallet footprints (a x b) or case layers.
    pub floor: LayerPattern,
    /// Pallets stacked per floor position (1 = not stacked).
    pub tiers: u32,
    /// For loose cases: the full stack (patterns + layers) like a pallet without the pallet.
    pub stack: Option<PalletSolution>,
    pub weight: Kg,
    pub volume_eff_pct: f64,
    pub limit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerSolution {
    pub container: ContainerDef,
    pub via_pallets: Option<ContainerLoad>,
    pub loose: Option<ContainerLoad>,
}

/// Roll-up numbers for the whole chain.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub units_per_case: u32,
    pub cases_per_pallet: u32,
    pub units_per_pallet: u64,
    pub pallets_per_container: Option<u32>,
    pub units_per_container_pallets: Option<u64>,
    pub units_per_container_loose: Option<u64>,
    pub pallets_needed: Option<u64>,
    pub containers_needed: Option<u64>,
    /// Product volume / carrier volume used for shipping (%), i.e. how much air we ship.
    pub air_shipped_pct: f64,
    pub freight_per_unit: Option<f64>,
    pub board_m2_per_unit: Option<f64>,
    pub co2_g_per_unit: Option<f64>,
}

/// "Make the blister 3 mm narrower -> 2 more cases per layer -> +14% per container".
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub level: Level,
    pub from: Dims,
    pub to: Dims,
    /// Sum of absolute changes (mm).
    pub change_mm: f64,
    /// The metric that improves, e.g. "unitsPerContainer" or "unitsPerPallet".
    pub metric: String,
    /// The main result's value of `metric`; 0 per container when its pallet does not fit the
    /// container.
    pub before: f64,
    /// What `solve()` reports for the changed size (the chain is designed afresh).
    pub after: f64,
    /// `(after - before) / before` in %; 100 when `before` is 0.
    pub gain_pct: f64,
    pub units_per_pallet_before: u64,
    pub units_per_pallet_after: u64,
    pub air_before_pct: f64,
    pub air_after_pct: f64,
    /// Ready-to-show sentence (Dutch).
    pub text: String,
    /// Same in English.
    pub text_en: String,
    /// Resulting chain summary, e.g. "24/omdoos, 12x8 per pallet".
    pub detail: String,
}

/// An alternative packaging design (other count per case / arrangement).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainAlternative {
    pub chain: Vec<LevelInfo>,
    pub totals: Totals,
    pub score: f64,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// "info", "warning" or "error".
    pub level: String,
    pub code: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SolveResponse {
    pub ok: bool,
    pub engine: String,
    /// From the smallest level up to the shipping case.
    pub chain: Vec<LevelInfo>,
    /// Ranked pallet options; `pallets[0]` is the recommendation.
    pub pallets: Vec<PalletSolution>,
    /// Container result for the recommended pallet.
    pub container: Option<ContainerSolution>,
    pub totals: Totals,
    pub alternatives: Vec<ChainAlternative>,
    pub suggestions: Vec<Suggestion>,
    pub messages: Vec<Message>,
    /// Effective settings after merging defaults <- customer profile <- request.
    pub resolved: ResolvedSettings,
    pub elapsed_ms: f64,
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSettings {
    pub pallet: Option<PalletDef>,
    pub container: Option<ContainerDef>,
    pub max_height: Mm,
    pub max_weight: Option<Kg>,
    pub overhang: Overhang,
    pub upright_only: bool,
    pub customer: Option<String>,
    pub margins: Margins,
    pub priority: Priority,
}

// ---------------------------------------------------------------------------------------------
// Customer profiles (compatible with the plugin's klanten.json)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomerProfile {
    pub pallet: Option<String>,
    pub max_height: Option<Mm>,
    pub max_weight: Option<Kg>,
    pub overhang: Option<Overhang>,
    pub upright_only: Option<bool>,
    pub max_layers: Option<u32>,
    pub container: Option<String>,
    pub margins: Option<Margins>,
    pub notes: Vec<String>,
}

/// File format of `klanten.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomerBook {
    #[serde(rename = "_uitleg", skip_serializing_if = "Option::is_none")]
    pub uitleg: Option<String>,
    pub klanten: BTreeMap<String, CustomerProfile>,
}
