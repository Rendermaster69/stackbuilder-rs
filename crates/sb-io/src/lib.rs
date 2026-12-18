//! # sb-io — everything around the StackBuilder RS engine that touches files
//!
//! * [`import`] — Excel (.xlsx/.xls/.ods) and CSV article lists -> [`sb_core::SolveRequest`]s,
//!   with the same header recognition as the old StackBuilder plugin.
//! * [`export`] — results to a nicely formatted `.xlsx` or an Excel-friendly CSV.
//! * [`legacy`] — drop-in compatibility with the plugin's `sbcli.exe` JSON requests/responses.
//! * [`scene`], [`svg`], [`render`], [`report`] — the visuals the owner always wants: 4-view
//!   overview plates (isometric, front, side, top) as SVG and PNG, and a self-contained HTML report.
//! * [`paths`] — Documents folder, output folder naming, `klanten.json` loading.
//! * [`sample`] — deterministic sample results (tests, benchmarks, demos).

pub mod export;
pub mod import;
pub mod legacy;
pub mod num;
pub mod paths;
pub mod render;
pub mod report;
pub mod sample;
pub mod scene;
pub mod svg;

pub use export::{ResultRow, to_csv, to_xlsx};
pub use import::{ImportOptions, ImportResult, RowError, Units, import_bytes, import_path};
pub use legacy::{LegacyContext, run_legacy};
pub use render::svg_to_png;
