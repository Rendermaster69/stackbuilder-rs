//! Deterministic, hand-made sample results (a 385 x 285 x 230 mm case on a EUR pallet and in a
//! 40HC container). Used by tests, `stackbuilder bench` and demos; independent of the engine.

use sb_core::*;
use std::collections::BTreeMap;

pub fn eur_pallet() -> PalletDef {
    PalletDef {
        id: "EUR".into(),
        name: "EUR-pallet 1200 x 800".into(),
        length: 1200.0,
        width: 800.0,
        height: 144.0,
        weight: 25.0,
        max_load: Some(1500.0),
    }
}

pub fn container_40hc() -> ContainerDef {
    ContainerDef {
        id: "40HC".into(),
        name: "40ft High Cube".into(),
        length: 12032.0,
        width: 2352.0,
        height: 2698.0,
        door_width: Some(2340.0),
        door_height: Some(2585.0),
        max_payload: Some(26500.0),
        tare: Some(3900.0),
    }
}

pub fn sample_request() -> SolveRequest {
    SolveRequest {
        product: ProductSpec {
            name: "RT-1001 Knuffel".into(),
            sku: Some("RT-1001".into()),
            dims: Dims::new(385.0, 285.0, 230.0),
            weight: Some(6.4),
            ..Default::default()
        },
        pallet: Some(PalletInput::Preset("EUR".into())),
        container: Some(ContainerInput::Preset("40HC".into())),
        quantity: Some(1200),
        ..Default::default()
    }
}

fn place(x: f64, y: f64, rot: bool) -> Place2 {
    Place2 { x, y, rot }
}

/// Pattern of upright cases: a row of 4 turned cases and a row of 3 straight ones (7 per layer).
fn two_block() -> LayerPattern {
    let (ox, oy) = (22.5, 65.0);
    let mut places = Vec::new();
    for i in 0..4 {
        places.push(place(ox + i as f64 * 285.0, oy, true));
    }
    for i in 0..3 {
        places.push(place(ox + i as f64 * 385.0, oy + 385.0, false));
    }
    LayerPattern {
        kind: PatternKind::TwoBlock,
        orient: Orient::UPRIGHT,
        a: 385.0,
        b: 285.0,
        height: 230.0,
        count: places.len() as u32,
        places,
        span: [1155.0, 670.0],
        area_pct: 80.0,
    }
}

/// Cases tipped on their side (285 mm up), 3 x 3.
fn tipped_block() -> LayerPattern {
    let (ox, oy) = (22.5, 55.0);
    let mut places = Vec::new();
    for j in 0..3 {
        for i in 0..3 {
            places.push(place(ox + i as f64 * 385.0, oy + j as f64 * 230.0, false));
        }
    }
    LayerPattern {
        kind: PatternKind::Block,
        orient: Orient {
            vertical: Axis::Width,
            swapped: false,
        },
        a: 385.0,
        b: 230.0,
        height: 285.0,
        count: 9,
        places,
        span: [1155.0, 690.0],
        area_pct: 83.0,
    }
}

fn block_6() -> LayerPattern {
    let (ox, oy) = (22.5, 115.0);
    let mut places = Vec::new();
    for j in 0..2 {
        for i in 0..3 {
            places.push(place(ox + i as f64 * 385.0, oy + j as f64 * 285.0, false));
        }
    }
    LayerPattern {
        kind: PatternKind::Column,
        orient: Orient::UPRIGHT,
        a: 385.0,
        b: 285.0,
        height: 230.0,
        count: 6,
        places,
        span: [1155.0, 570.0],
        area_pct: 68.6,
    }
}

/// Option 1: `7 x 5 + 9 x 1`, interlocked, with a tipped top layer.
pub fn sample_pallet_solution() -> PalletSolution {
    let mut stack = Vec::new();
    for i in 0..5 {
        stack.push(StackLayer {
            pattern: 0,
            z: i as f64 * 230.0,
            flip_x: i % 2 == 1,
            flip_y: i % 2 == 1,
        });
    }
    stack.push(StackLayer {
        pattern: 1,
        z: 1150.0,
        flip_x: false,
        flip_y: false,
    });
    PalletSolution {
        rank: 1,
        score: 1.0,
        count: 44,
        units: 44,
        ti_hi: "7 x 5 + 9 x 1".into(),
        layers: 6,
        patterns: vec![two_block(), tipped_block()],
        stack,
        pallet: eur_pallet(),
        load_dims: Dims::new(1155.0, 690.0, 1435.0),
        total_height: 1579.0,
        load_weight: 281.6,
        total_weight: 306.6,
        volume_eff_pct: 69.8,
        air_pct: 30.2,
        fill_of_stack_pct: 97.1,
        area_eff_pct: 80.0,
        stability_pct: 85.0,
        layer_types: 2,
        mixed_orientation: true,
        limit: "height".into(),
        bct: Some(BctCheck {
            bct_kg: 410.0,
            load_kg: 268.8,
            safety_factor: 3.5,
            ok: false,
        }),
        tags: vec!["In verband".into()],
    }
}

/// Option 2: a plain `6 x 7` column stack.
pub fn sample_pallet_solution_simple() -> PalletSolution {
    let stack = (0..7)
        .map(|i| StackLayer {
            pattern: 0,
            z: i as f64 * 230.0,
            flip_x: false,
            flip_y: false,
        })
        .collect();
    PalletSolution {
        rank: 2,
        score: 0.95,
        count: 42,
        units: 42,
        ti_hi: "6 x 7".into(),
        layers: 7,
        patterns: vec![block_6()],
        stack,
        pallet: eur_pallet(),
        load_dims: Dims::new(1155.0, 570.0, 1610.0),
        total_height: 1754.0,
        load_weight: 268.8,
        total_weight: 293.8,
        volume_eff_pct: 66.7,
        air_pct: 33.3,
        fill_of_stack_pct: 100.0,
        area_eff_pct: 68.6,
        stability_pct: 0.0,
        layer_types: 1,
        mixed_orientation: false,
        limit: "height".into(),
        bct: None,
        tags: vec!["Eén patroon".into()],
    }
}

/// 25 EUR pallets (15 turned + 10 straight) and 2728 loose cases in a 40HC.
pub fn sample_container() -> ContainerSolution {
    let mut places = Vec::new();
    for i in 0..15 {
        places.push(place(i as f64 * 800.0, 0.0, true));
    }
    for i in 0..10 {
        places.push(place(i as f64 * 1200.0, 1200.0, false));
    }
    let floor = LayerPattern {
        kind: PatternKind::TwoBlock,
        orient: Orient::UPRIGHT,
        a: 1200.0,
        b: 800.0,
        height: 1579.0,
        count: 25,
        places,
        span: [12000.0, 2000.0],
        area_pct: 84.8,
    };
    let via = ContainerLoad {
        kind: "pallets".into(),
        count: 25,
        units: 1100,
        floor,
        tiers: 1,
        stack: None,
        weight: 7665.0,
        volume_eff_pct: 37.2,
        limit: "floor".into(),
    };
    let mut cplaces = Vec::new();
    for j in 0..8 {
        for i in 0..31 {
            cplaces.push(place(i as f64 * 385.0, j as f64 * 285.0, false));
        }
    }
    let cpat = LayerPattern {
        kind: PatternKind::Column,
        orient: Orient::UPRIGHT,
        a: 385.0,
        b: 285.0,
        height: 230.0,
        count: cplaces.len() as u32,
        places: cplaces,
        span: [11935.0, 2280.0],
        area_pct: 96.2,
    };
    let floor_def = PalletDef {
        id: "floor".into(),
        name: "Containervloer".into(),
        length: 12032.0,
        width: 2352.0,
        height: 0.0,
        weight: 0.0,
        max_load: None,
    };
    let stack_sol = PalletSolution {
        rank: 1,
        score: 1.0,
        count: 2728,
        units: 2728,
        ti_hi: "248 x 11".into(),
        layers: 11,
        patterns: vec![cpat.clone()],
        stack: (0..11)
            .map(|i| StackLayer {
                pattern: 0,
                z: i as f64 * 230.0,
                flip_x: false,
                flip_y: false,
            })
            .collect(),
        pallet: floor_def,
        load_dims: Dims::new(11935.0, 2280.0, 2530.0),
        total_height: 2530.0,
        load_weight: 17459.2,
        total_weight: 17459.2,
        volume_eff_pct: 90.3,
        air_pct: 9.7,
        fill_of_stack_pct: 100.0,
        area_eff_pct: 96.2,
        stability_pct: 0.0,
        layer_types: 1,
        mixed_orientation: false,
        limit: "height".into(),
        bct: None,
        tags: vec![],
    };
    let loose = ContainerLoad {
        kind: "cases".into(),
        count: 2728,
        units: 2728,
        floor: cpat,
        tiers: 11,
        stack: Some(stack_sol),
        weight: 17459.2,
        volume_eff_pct: 90.3,
        limit: "height".into(),
    };
    ContainerSolution {
        container: container_40hc(),
        via_pallets: Some(via),
        loose: Some(loose),
    }
}

pub fn sample_response() -> SolveResponse {
    let req = sample_request();
    let chain = vec![LevelInfo {
        level: Level::Product,
        name: req.product.name.clone(),
        dims: req.product.dims,
        inner_dims: None,
        weight: 6.4,
        tare: 0.0,
        units: 1,
        child: None,
        child_count: 0,
        grid: None,
        fill_pct: 100.0,
        empty_space_pct: 0.0,
        board_m2: None,
        flute: None,
        shape: Shape::Box,
        designed: false,
    }];
    let suggestion = Suggestion {
        level: Level::Product,
        from: Dims::new(385.0, 285.0, 230.0),
        to: Dims::new(385.0, 280.0, 230.0),
        change_mm: 5.0,
        metric: "unitsPerPallet".into(),
        before: 44.0,
        after: 48.0,
        gain_pct: 9.1,
        units_per_pallet_before: 44,
        units_per_pallet_after: 48,
        air_before_pct: 30.2,
        air_after_pct: 25.0,
        text: "Maak de doos 5 mm smaller (285 -> 280 mm): 48 i.p.v. 44 per pallet (+9,1%)".into(),
        text_en: "Make the case 5 mm narrower (285 -> 280 mm): 48 instead of 44 per pallet (+9.1%)"
            .into(),
        detail: "8 x 6 per pallet".into(),
    };
    SolveResponse {
        ok: true,
        engine: ENGINE.to_string(),
        chain,
        pallets: vec![sample_pallet_solution(), sample_pallet_solution_simple()],
        container: Some(sample_container()),
        totals: Totals {
            units_per_case: 1,
            cases_per_pallet: 44,
            units_per_pallet: 44,
            pallets_per_container: Some(25),
            units_per_container_pallets: Some(1100),
            units_per_container_loose: Some(2728),
            pallets_needed: Some(28),
            containers_needed: Some(2),
            air_shipped_pct: 62.8,
            freight_per_unit: None,
            board_m2_per_unit: None,
            co2_g_per_unit: None,
        },
        alternatives: vec![],
        suggestions: vec![suggestion],
        messages: vec![],
        resolved: ResolvedSettings {
            pallet: Some(eur_pallet()),
            container: Some(container_40hc()),
            max_height: 1800.0,
            max_weight: None,
            overhang: Overhang::default(),
            upright_only: false,
            customer: None,
            margins: Margins::default(),
            priority: Priority::default(),
        },
        elapsed_ms: 3.2,
        extra: BTreeMap::new(),
    }
}

pub fn sample_pair() -> (SolveRequest, SolveResponse) {
    (sample_request(), sample_response())
}
