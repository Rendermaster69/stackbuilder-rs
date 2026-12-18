//! `stackbuilder` — command line of StackBuilder RS.
//!
//! ```text
//! stackbuilder serve [--bind 127.0.0.1:7878] [--data-dir DIR] [--api-key KEY]... [--open]
//! stackbuilder solve [verzoek.json | -] [--dims 310x230x240 --weight 7.1] [--json]
//! stackbuilder batch artikelen.xlsx [-o resultaten.xlsx]
//! stackbuilder presets | profiles | bench
//! stackbuilder sbcli verzoek.json        (or rename/copy the exe to sbcli.exe)
//! ```
//!
//! Units: mm and kg. Progress and errors go to stderr, results to stdout.

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use sb_core::{
    ContainerInput, CustomerBook, Dims, Orientations, PalletInput, ProductSpec, SolveRequest,
    SolveResponse, SuggestOptions,
};
use sb_io::num::{nl, nl_auto};
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

#[derive(Parser, Debug)]
#[command(
    name = "stackbuilder",
    version,
    about = "StackBuilder RS: palletindeling, containerbelading en maatoptimalisatie (mm, kg)"
)]
struct Cli {
    /// More log output (-v info, -vv debug).
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Start the HTTP API + web-interface.
    Serve(ServeArgs),
    /// One calculation: JSON request (file or stdin) or quick flags.
    Solve(SolveArgs),
    /// Excel/CSV article list in, formatted .xlsx out.
    Batch(BatchArgs),
    /// Pallets, containers and board grades.
    Presets {
        #[arg(long)]
        json: bool,
    },
    /// Customer profiles (klanten.json).
    Profiles {
        #[arg(long, env = "SB_DATA_DIR")]
        data_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Speed and reference check of the engine.
    Bench {
        /// Repetitions per case.
        #[arg(short = 'n', long, default_value_t = 20)]
        iterations: usize,
        #[arg(long)]
        json: bool,
    },
    /// Drop-in for the old plugin's sbcli.exe: `sbcli verzoek.json` (or `-` / stdin).
    Sbcli {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Args, Debug)]
struct ServeArgs {
    /// Address to listen on (port 0 = free port).
    #[arg(long, env = "SB_BIND", default_value = "127.0.0.1:7878")]
    bind: SocketAddr,
    /// Overrides the port of --bind.
    #[arg(long, env = "SB_PORT")]
    port: Option<u16>,
    /// Data folder (profiles, settings, products, calculations, batches).
    #[arg(long, env = "SB_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// API key(s) for the CRM / other machines; required off loopback. Env: comma separated.
    #[arg(
        long = "api-key",
        env = "SB_API_KEYS",
        value_delimiter = ',',
        hide_env_values = true
    )]
    api_keys: Vec<String>,
    /// Token for the web-interface (x-sb-token / ?token=). "random" = generate one.
    #[arg(long, env = "SB_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// Serve the web-interface from this folder instead of the built-in copy.
    #[arg(long, env = "SB_WEB_DIR")]
    web_dir: Option<PathBuf>,
    /// Extra allowed browser origins (CORS), "*" = any. Env: comma separated.
    #[arg(long = "cors", env = "SB_CORS_ORIGINS", value_delimiter = ',')]
    cors_origins: Vec<String>,
    /// Open the web-interface in the browser.
    #[arg(long)]
    open: bool,
    /// Allow a non-loopback bind without API keys (anyone on the network can use the API).
    #[arg(long)]
    insecure: bool,
}

#[derive(Args, Debug, Default)]
struct SolveArgs {
    /// SolveRequest JSON file, or "-" for stdin.
    file: Option<PathBuf>,
    /// Product size LxBxH in mm, e.g. 310x230x240.
    #[arg(long)]
    dims: Option<String>,
    /// Gross weight per product in kg.
    #[arg(long)]
    weight: Option<f64>,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    sku: Option<String>,
    /// Pallet preset (EUR, EUR2, EUR6, UK, US, CHEP, ...).
    #[arg(long)]
    pallet: Option<String>,
    /// Container preset (20ft, 40ft, 40HC, 45HC, trailer, ...).
    #[arg(long)]
    container: Option<String>,
    /// Customer profile (e.g. Standaard).
    #[arg(long)]
    customer: Option<String>,
    /// Max height incl. pallet (mm).
    #[arg(long)]
    max_height: Option<f64>,
    /// Max load weight (kg).
    #[arg(long)]
    max_weight: Option<f64>,
    /// Units to ship (pallets/containers needed).
    #[arg(long)]
    quantity: Option<u64>,
    /// Number of pallet options.
    #[arg(long)]
    top: Option<usize>,
    /// "This side up".
    #[arg(long)]
    upright: bool,
    /// Also search small size changes that give more per pallet.
    #[arg(long)]
    suggest: bool,
    /// Print the full SolveResponse JSON.
    #[arg(long)]
    json: bool,
    #[arg(long, env = "SB_DATA_DIR")]
    data_dir: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct BatchArgs {
    /// Excel (.xlsx/.xls/.ods) or CSV file.
    input: PathBuf,
    /// Output .xlsx (default: <input>_resultaten.xlsx next to the input).
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Also write a CSV (semicolon, comma decimals) next to the output.
    #[arg(long)]
    csv: bool,
    /// Base request for every row (JSON file: pallet, container, customer, constraints, ...).
    #[arg(long)]
    defaults: Option<PathBuf>,
    #[arg(long)]
    sheet: Option<String>,
    /// auto, mm, cm or m.
    #[arg(long, default_value = "auto")]
    units: String,
    #[arg(long)]
    pallet: Option<String>,
    #[arg(long)]
    container: Option<String>,
    #[arg(long)]
    customer: Option<String>,
    #[arg(long)]
    max_height: Option<f64>,
    /// Print the results as JSON on stdout.
    #[arg(long)]
    json: bool,
    #[arg(long, env = "SB_DATA_DIR")]
    data_dir: Option<PathBuf>,
}

fn main() -> ExitCode {
    // Drop-in: an exe called sbcli(.exe) behaves like the old plugin CLI.
    let mut argv: Vec<String> = std::env::args().collect();
    let exe_stem = argv
        .first()
        .map(|a| {
            Path::new(a)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if exe_stem == "sbcli" {
        init_logging(0, "warn");
        return finish(run_sbcli(&argv.split_off(1)));
    }
    let cli = Cli::parse();
    let default_level = if matches!(cli.cmd, Cmd::Serve(_)) {
        "info"
    } else {
        "warn"
    };
    init_logging(cli.verbose, default_level);
    let res = match cli.cmd {
        Cmd::Serve(a) => serve(a),
        Cmd::Solve(a) => solve(a),
        Cmd::Batch(a) => batch(a),
        Cmd::Presets { json } => presets(json),
        Cmd::Profiles { data_dir, json } => profiles(data_dir, json),
        Cmd::Bench { iterations, json } => bench(iterations, json),
        Cmd::Sbcli { args } => run_sbcli(&args),
    };
    finish(res)
}

fn finish(res: Result<ExitCode>) -> ExitCode {
    match res {
        Ok(c) => c,
        Err(e) => {
            eprintln!("fout: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn init_logging(verbose: u8, default_level: &str) {
    let level = match verbose {
        0 => default_level,
        1 => "info",
        _ => "debug",
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(level));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_target(false)
        .try_init();
}

// ------------------------------------------------------------------------------------------
// serve
// ------------------------------------------------------------------------------------------

fn serve(a: ServeArgs) -> Result<ExitCode> {
    let mut bind = a.bind;
    if let Some(p) = a.port {
        bind.set_port(p);
    }
    let local_token = a.token.map(|t| {
        if t.trim().eq_ignore_ascii_case("random") {
            String::new()
        } else {
            t.trim().to_string()
        }
    });
    let cfg = sb_server::ServerConfig {
        bind,
        data_dir: a.data_dir,
        api_keys: a
            .api_keys
            .into_iter()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .collect(),
        local_token,
        web_dir: a.web_dir,
        cors_origins: a
            .cors_origins
            .into_iter()
            .map(|o| o.trim().to_string())
            .filter(|o| !o.is_empty())
            .collect(),
    };
    let has_keys = !cfg.api_keys.is_empty();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let running = sb_server::start_with(
            cfg,
            sb_server::ServeOptions {
                insecure: a.insecure,
            },
        )
        .await?;
        let shown = if running.addr.ip().is_unspecified() {
            format!("http://127.0.0.1:{}", running.addr.port())
        } else {
            running.url()
        };
        let ui = match &running.token {
            Some(t) => format!("{shown}/?token={t}"),
            None if has_keys => format!("{shown}/?token=<API-sleutel>"),
            None => format!("{shown}/"),
        };
        println!(
            "StackBuilder RS draait op {} (stoppen: Ctrl+C)",
            running.url()
        );
        println!("  web-interface: {ui}");
        println!("  API:           {shown}/api/v1  (OpenAPI: {shown}/api/v1/openapi.json)");
        if has_keys {
            println!("  API-sleutels:  vereist (header x-api-key of Authorization: Bearer)");
        }
        if a.open && !ui.contains('<') {
            if let Err(e) = open::that(&ui) {
                eprintln!("kan de browser niet openen: {e}");
            }
        }
        tokio::signal::ctrl_c().await?;
        eprintln!("stoppen...");
        running.stop().await
    })?;
    Ok(ExitCode::SUCCESS)
}

// ------------------------------------------------------------------------------------------
// solve
// ------------------------------------------------------------------------------------------

/// `310x230x240`, `310 x 230 x 240`, `31,0*23*24` (always mm).
fn parse_dims(s: &str) -> Result<Dims> {
    let parts: Vec<&str> = s
        .split(['x', 'X', '×', '*', '/'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 3 {
        bail!("--dims verwacht LxBxH in mm, bv. 310x230x240 (kreeg '{s}')");
    }
    let mut v = [0.0; 3];
    for (i, p) in parts.iter().enumerate() {
        v[i] =
            sb_io::num::parse_number(p).with_context(|| format!("--dims: '{p}' is geen getal"))?;
    }
    let d = Dims::new(v[0], v[1], v[2]);
    if !d.is_valid() {
        bail!("--dims: maten moeten groter dan 0 zijn");
    }
    Ok(d)
}

fn read_input(file: &Path) -> Result<String> {
    let mut text = String::new();
    if file.as_os_str() == "-" {
        std::io::stdin()
            .read_to_string(&mut text)
            .context("stdin lezen")?;
    } else {
        text =
            std::fs::read_to_string(file).with_context(|| format!("{} lezen", file.display()))?;
    }
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn build_request(a: &SolveArgs) -> Result<SolveRequest> {
    let mut req = match &a.file {
        Some(f) => {
            let text = read_input(f)?;
            serde_json::from_str::<SolveRequest>(&text)
                .with_context(|| format!("{}: geen geldig SolveRequest", f.display()))?
        }
        None => {
            let Some(d) = &a.dims else {
                bail!(
                    "geef een JSON-bestand (of - voor stdin) of --dims LxBxH, bv. stackbuilder solve --dims 310x230x240 --weight 7.1"
                );
            };
            SolveRequest {
                product: ProductSpec {
                    dims: parse_dims(d)?,
                    ..Default::default()
                },
                ..Default::default()
            }
        }
    };
    if let Some(d) = &a.dims {
        req.product.dims = parse_dims(d)?;
    }
    if let Some(w) = a.weight {
        req.product.weight = Some(w);
    }
    if let Some(n) = &a.name {
        req.product.name = n.clone();
    }
    if let Some(s) = &a.sku {
        req.product.sku = Some(s.clone());
    }
    if let Some(p) = &a.pallet {
        req.pallet = Some(PalletInput::Preset(p.clone()));
    }
    if let Some(c) = &a.container {
        req.container = Some(ContainerInput::Preset(c.clone()));
    }
    if let Some(c) = &a.customer {
        req.customer = Some(c.clone());
    }
    if let Some(h) = a.max_height {
        req.constraints.max_height = Some(h);
    }
    if let Some(w) = a.max_weight {
        req.constraints.max_weight = Some(w);
    }
    if let Some(q) = a.quantity {
        req.quantity = Some(q);
    }
    if let Some(t) = a.top {
        req.top = Some(t);
    }
    if a.upright {
        req.product.orientations = Orientations::UPRIGHT;
        req.constraints.upright_only = Some(true);
    }
    if a.suggest {
        req.suggest = Some(SuggestOptions::default());
    } else if req.suggest.is_none() && a.file.is_none() {
        req.suggest = Some(SuggestOptions {
            enabled: false,
            ..Default::default()
        });
    }
    Ok(req)
}

fn book_for(data_dir: Option<&Path>) -> CustomerBook {
    sb_io::paths::find_customer_book(data_dir).0
}

fn solve(a: SolveArgs) -> Result<ExitCode> {
    let req = build_request(&a)?;
    let book = book_for(a.data_dir.as_deref());
    let resp = sb_core::solve(&req, &book);
    if a.json {
        println!("{}", serde_json::to_string_pretty(&resp)?);
    } else {
        print!("{}", summary(&req, &resp));
    }
    Ok(if resp.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn mm(v: f64) -> String {
    nl(v, 0)
}

fn dims_txt(d: &Dims) -> String {
    format!(
        "{} × {} × {} mm",
        nl_auto(d.length, 1),
        nl_auto(d.width, 1),
        nl_auto(d.height, 1)
    )
}

/// Short Dutch summary of a result.
fn summary(req: &SolveRequest, r: &SolveResponse) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let name = if req.product.name.is_empty() {
        "Product".to_string()
    } else {
        req.product.name.clone()
    };
    let w = req
        .product
        .weight
        .map(|w| format!(", {} kg", nl_auto(w, 3)))
        .unwrap_or_default();
    let _ = writeln!(s, "{name}: {}{w}", dims_txt(&req.product.dims));
    for m in r.messages.iter().filter(|m| m.level == "error") {
        let _ = writeln!(s, "  FOUT: {}", m.text);
    }
    if !r.ok || r.pallets.is_empty() {
        if r.messages.iter().all(|m| m.level != "error") {
            let _ = writeln!(s, "  Geen oplossing gevonden.");
        }
        return s;
    }
    if r.chain.len() > 1 {
        if let Some(top) = r.chain.last() {
            let _ = writeln!(
                s,
                "Verpakking: {} per {} ({}, {} kg)",
                nl(top.units as f64, 0),
                top.name,
                dims_txt(&top.dims),
                nl_auto(top.weight, 2)
            );
        }
    }
    let best = &r.pallets[0];
    let pallet = if best.pallet.id.is_empty() {
        best.pallet.name.clone()
    } else {
        best.pallet.id.clone()
    };
    let _ = writeln!(
        s,
        "Pallet {pallet} ({} × {} mm), max {} mm incl. pallet",
        mm(best.pallet.length),
        mm(best.pallet.width),
        mm(r.resolved.max_height)
    );
    let units = if best.units != best.count as u64 {
        format!(" = {} stuks", nl(best.units as f64, 0))
    } else {
        String::new()
    };
    let _ = writeln!(
        s,
        "Beste indeling: {} dozen per pallet{units} ({}, {} lagen)",
        nl(best.count as f64, 0),
        best.ti_hi,
        best.layers
    );
    let _ = writeln!(
        s,
        "  hoogte {} mm · gewicht {} kg · lucht {}% · beperkt door: {}",
        mm(best.total_height),
        nl_auto(best.total_weight, 1),
        nl(best.air_pct, 1),
        if best.limit.is_empty() {
            "-"
        } else {
            &best.limit
        }
    );
    if let Some(c) = &r.container {
        let id = if c.container.id.is_empty() {
            c.container.name.clone()
        } else {
            c.container.id.clone()
        };
        if let Some(v) = &c.via_pallets {
            let stacked = if v.tiers > 1 {
                format!(", {} hoog", v.tiers)
            } else {
                String::new()
            };
            let _ = writeln!(
                s,
                "Container {id}: {} pallets{stacked} = {} stuks",
                nl(v.count as f64, 0),
                nl(v.units as f64, 0)
            );
        }
        if let Some(l) = &c.loose {
            let _ = writeln!(
                s,
                "Container {id} los gestapeld: {} dozen = {} stuks",
                nl(l.count as f64, 0),
                nl(l.units as f64, 0)
            );
        }
    }
    let t = &r.totals;
    if let Some(p) = t.pallets_needed {
        let cont = t
            .containers_needed
            .map(|c| format!(", {} container(s)", nl(c as f64, 0)))
            .unwrap_or_default();
        let _ = writeln!(
            s,
            "Voor {} stuks: {} pallets{cont}",
            nl(req.quantity.unwrap_or(0) as f64, 0),
            nl(p as f64, 0)
        );
    }
    if r.pallets.len() > 1 {
        let _ = writeln!(s, "Alternatieven:");
        for p in r.pallets.iter().skip(1) {
            let _ = writeln!(
                s,
                "  {}. {} dozen ({}) · {} mm · lucht {}%",
                p.rank,
                nl(p.count as f64, 0),
                p.ti_hi,
                mm(p.total_height),
                nl(p.air_pct, 1)
            );
        }
    }
    for sg in r.suggestions.iter().take(6) {
        let _ = writeln!(s, "Tip: {}", sg.text);
    }
    for m in r.messages.iter().filter(|m| m.level == "warning") {
        let _ = writeln!(s, "Let op: {}", m.text);
    }
    let _ = writeln!(s, "({} ms, {})", nl(r.elapsed_ms, 1), r.engine);
    s
}

// ------------------------------------------------------------------------------------------
// batch
// ------------------------------------------------------------------------------------------

fn batch(a: BatchArgs) -> Result<ExitCode> {
    let mut template: SolveRequest = match &a.defaults {
        Some(p) => serde_json::from_str(&read_input(p)?)
            .with_context(|| format!("{}: geen geldig SolveRequest", p.display()))?,
        None => SolveRequest::default(),
    };
    if let Some(p) = &a.pallet {
        template.pallet = Some(PalletInput::Preset(p.clone()));
    }
    if let Some(c) = &a.container {
        template.container = Some(ContainerInput::Preset(c.clone()));
    }
    if let Some(c) = &a.customer {
        template.customer = Some(c.clone());
    }
    if let Some(h) = a.max_height {
        template.constraints.max_height = Some(h);
    }
    if template.suggest.is_none() {
        template.suggest = Some(SuggestOptions {
            enabled: false,
            ..Default::default()
        });
    }
    let opts = sb_io::ImportOptions {
        sheet: a.sheet.clone(),
        units: sb_io::Units::parse(&a.units),
        columns: Default::default(),
        template,
    };
    let imp = sb_io::import_path(&a.input, &opts)?;
    for e in &imp.errors {
        eprintln!("rij {}: {}", e.row, e.message);
    }
    for w in &imp.warnings {
        eprintln!("let op: {w}");
    }
    if imp.requests.is_empty() {
        bail!(
            "geen bruikbare regels in {} (controleer de kolomkoppen: naam, lengte, breedte, hoogte, gewicht)",
            a.input.display()
        );
    }
    let book = book_for(a.data_dir.as_deref());
    let t0 = Instant::now();
    let resps = sb_core::solve_many(&imp.requests, &book);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let rows: Vec<sb_io::ResultRow> = imp
        .requests
        .iter()
        .zip(&resps)
        .enumerate()
        .map(|(i, (q, r))| sb_io::ResultRow {
            row: imp.rows.get(i).copied(),
            request: q,
            response: r,
        })
        .collect();
    let out = a.output.clone().unwrap_or_else(|| {
        let stem = a
            .input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("artikelen");
        a.input.with_file_name(format!("{stem}_resultaten.xlsx"))
    });
    std::fs::write(&out, sb_io::to_xlsx(&rows)?)
        .with_context(|| format!("{} schrijven", out.display()))?;
    if a.csv {
        let csv = out.with_extension("csv");
        std::fs::write(&csv, sb_io::to_csv(&rows))
            .with_context(|| format!("{} schrijven", csv.display()))?;
        eprintln!("CSV: {}", csv.display());
    }
    let failed = resps.iter().filter(|r| !r.ok).count();
    if a.json {
        println!("{}", serde_json::to_string_pretty(&resps)?);
    }
    eprintln!(
        "{} artikelen doorgerekend in {} ms{}; Excel: {}",
        nl(resps.len() as f64, 0),
        nl(ms, 0),
        if failed > 0 {
            format!(", {failed} zonder oplossing")
        } else {
            String::new()
        },
        out.display()
    );
    Ok(if failed == resps.len() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

// ------------------------------------------------------------------------------------------
// presets / profiles
// ------------------------------------------------------------------------------------------

fn presets(json: bool) -> Result<ExitCode> {
    let p = sb_core::presets();
    if json {
        println!("{}", serde_json::to_string_pretty(&p)?);
        return Ok(ExitCode::SUCCESS);
    }
    println!("Pallets (L × B × H mm, gewicht, max belasting):");
    for x in &p.pallets {
        let load = x
            .max_load
            .map(|l| format!(", max {} kg", nl(l, 0)))
            .unwrap_or_default();
        println!(
            "  {:<10} {} × {} × {} mm, {} kg{load}  {}",
            x.id,
            mm(x.length),
            mm(x.width),
            mm(x.height),
            nl_auto(x.weight, 1),
            x.name
        );
    }
    println!("Containers en trailers (binnenmaten mm, max lading):");
    for c in &p.containers {
        let load = c
            .max_payload
            .map(|l| format!(", max {} kg", nl(l, 0)))
            .unwrap_or_default();
        println!(
            "  {:<10} {} × {} × {} mm{load}  {}",
            c.id,
            mm(c.length),
            mm(c.width),
            mm(c.height),
            c.name
        );
    }
    println!("Golfkarton:");
    for f in &p.flutes {
        println!(
            "  {:<10} {} mm, ECT {} kN/m, {} kg/m²",
            f.name,
            nl_auto(f.thickness, 1),
            nl_auto(f.ect, 1),
            nl_auto(f.grammage, 2)
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn opt<T: std::fmt::Display>(v: &Option<T>, unit: &str) -> String {
    v.as_ref()
        .map(|x| format!("{x}{unit}"))
        .unwrap_or_else(|| "-".into())
}

fn profiles(data_dir: Option<PathBuf>, json: bool) -> Result<ExitCode> {
    let (book, path) = sb_io::paths::find_customer_book(data_dir.as_deref());
    if json {
        println!("{}", serde_json::to_string_pretty(&book)?);
        return Ok(ExitCode::SUCCESS);
    }
    match &path {
        Some(p) => println!("Klantprofielen uit {}:", p.display()),
        None => println!("Klantprofielen (ingebouwde standaard):"),
    }
    for (name, p) in &book.klanten {
        println!(
            "  {name}: pallet {}, max hoogte {}, max gewicht {}, deze kant boven {}, container {}",
            opt(&p.pallet, ""),
            opt(&p.max_height.map(mm), " mm"),
            opt(&p.max_weight.map(|w| nl_auto(w, 1)), " kg"),
            opt(&p.upright_only.map(|u| if u { "ja" } else { "nee" }), ""),
            opt(&p.container, "")
        );
        for n in &p.notes {
            println!("      {n}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

// ------------------------------------------------------------------------------------------
// bench
// ------------------------------------------------------------------------------------------

/// name, L, B, H (mm), kg, reference count of the old plugin engine (EUR, 1800 mm).
type BenchCase = (&'static str, f64, f64, f64, f64, Option<u32>);

fn bench(iterations: usize, json: bool) -> Result<ExitCode> {
    let cases: [BenchCase; 5] = [
        ("Knuffel beer", 385.0, 285.0, 230.0, 6.4, Some(58)),
        ("Puzzel 1000", 310.0, 230.0, 240.0, 7.1, Some(84)),
        ("Speelgoedauto", 140.0, 55.0, 75.0, 0.18, None),
        ("Bouwdoos groot", 600.0, 400.0, 300.0, 9.0, None),
        ("Bordspel", 400.0, 270.0, 80.0, 1.4, None),
    ];
    let book = sb_core::default_customer_book();
    let n = iterations.max(1);
    let mut rows = Vec::new();
    for (name, l, w, h, kg, reference) in cases {
        let req = SolveRequest {
            product: ProductSpec {
                name: name.into(),
                dims: Dims::new(l, w, h),
                weight: Some(kg),
                ..Default::default()
            },
            pallet: Some(PalletInput::Preset("EUR".into())),
            suggest: Some(SuggestOptions {
                enabled: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        let first = sb_core::solve(&req, &book);
        let t0 = Instant::now();
        for _ in 0..n {
            std::hint::black_box(sb_core::solve(std::hint::black_box(&req), &book));
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
        let count = first.pallets.first().map(|p| p.count);
        let ti_hi = first
            .pallets
            .first()
            .map(|p| p.ti_hi.clone())
            .unwrap_or_default();
        rows.push(serde_json::json!({
            "name": name, "dims": [l, w, h], "count": count, "tiHi": ti_hi, "reference": reference,
            "msPerSolve": ms, "ok": first.ok,
        }));
    }
    // throughput: many requests in parallel
    let many: Vec<SolveRequest> = (0..200)
        .map(|i| SolveRequest {
            product: ProductSpec {
                dims: Dims::new(
                    200.0 + (i % 40) as f64 * 5.0,
                    150.0 + (i % 17) as f64 * 5.0,
                    100.0 + (i % 9) as f64 * 20.0,
                ),
                weight: Some(3.0),
                ..Default::default()
            },
            suggest: Some(SuggestOptions {
                enabled: false,
                ..Default::default()
            }),
            ..Default::default()
        })
        .collect();
    let t0 = Instant::now();
    let res = sb_core::solve_many(&many, &book);
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let per_s = res.len() as f64 / (total_ms / 1000.0).max(1e-9);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({ "engine": sb_core::ENGINE, "cases": rows, "parallel": { "requests": res.len(), "ms": total_ms, "perSecond": per_s } })
            )?
        );
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "{} — {} herhalingen per geval (EUR-pallet, max 1800 mm)",
        sb_core::ENGINE,
        n
    );
    for r in &rows {
        let count = r["count"]
            .as_u64()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "-".into());
        let reference = r["reference"]
            .as_u64()
            .map(|c| format!(" (oude motor: {c})"))
            .unwrap_or_default();
        println!(
            "  {:<16} {:>4} per pallet {:<14} {:>9} ms{reference}",
            r["name"].as_str().unwrap_or(""),
            count,
            r["tiHi"].as_str().unwrap_or(""),
            nl(r["msPerSolve"].as_f64().unwrap_or(0.0), 2)
        );
    }
    println!(
        "  parallel: {} verzoeken in {} ms ({} per seconde)",
        res.len(),
        nl(total_ms, 0),
        nl(per_s, 0)
    );
    Ok(ExitCode::SUCCESS)
}

// ------------------------------------------------------------------------------------------
// sbcli (legacy drop-in)
// ------------------------------------------------------------------------------------------

const SBCLI_USAGE: &str = "gebruik: sbcli <verzoek.json>   (of '-' / stdin, of de JSON zelf als argument)\n\
modes: pallet (standaard), container, optimize, batch, profiles — zie docs/compat/*.json";

/// Old CLI contract: request JSON from a file (or stdin), result JSON on stdout (pretty),
/// progress on stderr, output folder in Documents/StackBuilder-resultaten. Exit code 1 when ok=false.
fn run_sbcli(args: &[String]) -> Result<ExitCode> {
    let args: Vec<&String> = args.iter().filter(|a| !a.trim().is_empty()).collect();
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "-h" | "--help" | "/?"))
    {
        println!("{SBCLI_USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let text = match args.first() {
        None => {
            let mut t = String::new();
            std::io::stdin()
                .read_to_string(&mut t)
                .context("stdin lezen")?;
            t
        }
        Some(a) if a.trim_start().starts_with('{') => a.to_string(),
        Some(a) => read_input(Path::new(a.as_str()))?,
    };
    let text = text.trim_start_matches('\u{feff}');
    let req: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            let out = serde_json::json!({ "ok": false, "error": format!("Ongeldige JSON: {e}"), "hint": SBCLI_USAGE });
            println!("{}", serde_json::to_string_pretty(&out)?);
            return Ok(ExitCode::FAILURE);
        }
    };
    let data_dir = std::env::var_os("SB_DATA_DIR").map(PathBuf::from);
    let (book, book_path) = sb_io::paths::find_customer_book(data_dir.as_deref());
    let progress = |m: &str| eprintln!("{m}");
    let ctx = sb_io::LegacyContext {
        book_path,
        progress: Some(&progress),
        ..sb_io::LegacyContext::new(book)
    };
    let out = sb_io::run_legacy(&req, &ctx);
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(
        if out
            .get("ok")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
        {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dims() {
        let d = parse_dims("310x230x240").unwrap();
        assert_eq!((d.length, d.width, d.height), (310.0, 230.0, 240.0));
        let d = parse_dims("31,5 × 23 × 24").unwrap();
        assert_eq!(d.length, 31.5);
        assert!(parse_dims("310x230").is_err());
        assert!(parse_dims("0x1x1").is_err());
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        let cli = Cli::try_parse_from([
            "stackbuilder",
            "solve",
            "--dims",
            "310x230x240",
            "--weight",
            "7.1",
            "--json",
        ])
        .unwrap();
        assert!(matches!(cli.cmd, Cmd::Solve(SolveArgs { json: true, .. })));
        let cli = Cli::try_parse_from(["stackbuilder", "sbcli", "-", "--x"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Sbcli { ref args } if args.len() == 2));
    }

    #[test]
    fn quick_solve_and_summary() {
        let a = SolveArgs {
            dims: Some("385x285x230".into()),
            weight: Some(6.4),
            name: Some("Knuffel".into()),
            ..Default::default()
        };
        let req = build_request(&a).unwrap();
        let resp = sb_core::solve(&req, &sb_core::default_customer_book());
        assert!(resp.ok);
        let s = summary(&req, &resp);
        assert!(s.contains("Knuffel: 385 × 285 × 230 mm"), "{s}");
        assert!(s.contains("Beste indeling:"), "{s}");
        assert!(build_request(&SolveArgs::default()).is_err());
    }
}
