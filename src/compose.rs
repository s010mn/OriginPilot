use crate::{
    Output, plot,
    sandbox::{self, Source},
    types::Receipt,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// UTF-8 JSON。相对 CSV 路径以此文件所在目录为基准。
    pub file: PathBuf,
    /// 覆盖清单中的二维版式。三维与等高线图仅允许省略或使用 classic。
    #[arg(long, value_enum)]
    pub style: Option<plot::Style>,
    /// 离线检查列引用、变换和布局。实际拟合与绘图需执行时验证。
    #[arg(long)]
    pub dry_run: bool,
    /// 核对请求和全部输出后复用。
    #[arg(long)]
    pub reuse: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    #[serde(deserialize_with = "unique_map")]
    tables: BTreeMap<String, Input>,
    #[serde(default)]
    steps: Vec<Step>,
    layers: Vec<Layer>,
    #[serde(default)]
    columns: usize,
    #[serde(default)]
    share_x: bool,
    #[serde(default)]
    style: Option<plot::Style>,
}
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum Input {
    Path(PathBuf),
    Selection(Selection),
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    csv: PathBuf,
    columns: Vec<String>,
}

fn unique_map<'de, D: serde::Deserializer<'de>, V: Deserialize<'de>>(
    de: D,
) -> Result<BTreeMap<String, V>, D::Error> {
    struct Unique<V>(std::marker::PhantomData<V>);
    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Unique<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with unique keys")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, v)) = map.next_entry::<String, V>()? {
                if out.contains_key(&k) {
                    return Err(serde::de::Error::custom(format!("duplicate key {k}")));
                }
                out.insert(k, v);
            }
            Ok(out)
        }
    }
    de.deserialize_map(Unique(std::marker::PhantomData))
}
type Params = BTreeMap<String, f64>;
#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Fit {
        name: String,
        table: String,
        x: String,
        y: String,
        model: String,
        #[serde(default, deserialize_with = "unique_map")]
        initial: Params,
        #[serde(default, deserialize_with = "unique_map")]
        fixed: Params,
        #[serde(default, deserialize_with = "unique_map")]
        lower: Params,
        #[serde(default, deserialize_with = "unique_map")]
        upper: Params,
    },
    Peaks {
        name: String,
        table: String,
        x: String,
        y: String,
        baseline: Option<String>,
        edge_points: Option<usize>,
        slope: Option<f64>,
        intercept: Option<f64>,
        min_height: Option<f64>,
        min_distance: Option<f64>,
        max_peaks: Option<usize>,
        #[serde(default)]
        windows: Vec<[f64; 2]>,
        #[serde(default)]
        smooth: usize,
    },
    Transform {
        name: String,
        table: String,
        y: String,
        subtract: Option<String>,
        scale: Option<f64>,
        offset: Option<f64>,
        #[serde(default)]
        smooth: usize,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    plots: Vec<Plot>,
    xlabel: Option<String>,
    ylabel: Option<String>,
    zlabel: Option<String>,
    xlim: Option<[f64; 2]>,
    ylim: Option<[f64; 2]>,
    zlim: Option<[f64; 2]>,
    title: Option<String>,
    legend: Option<bool>,
    x_group: Option<String>,
    rect: Option<[f64; 4]>,
    #[serde(default)]
    show_x_labels: Option<bool>,
    #[serde(default)]
    zero: bool,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    Line,
    Scatter,
    LineSymbol,
    Column,
    Scatter3d,
    Surface,
    Contour,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Plot {
    table: String,
    x: String,
    y: String,
    kind: Kind,
    z: Option<String>,
    color: Option<String>,
    label: Option<String>,
    size: Option<f64>,
    yerr: Option<String>,
    annotate: Option<String>,
    #[serde(default)]
    dashed: bool,
}

fn bad(msg: impl Into<String>) -> Box<Receipt> {
    Box::new(Receipt::err(
        Some("compose"),
        2,
        "invalid_plan",
        "plan",
        msg,
        "Check table IDs, column names and step order. See examples/compose.json.",
    ))
}

type Checked<T> = Result<T, Box<Receipt>>;
type Columns = BTreeMap<String, Vec<String>>;
fn identifier(s: &str) -> bool {
    s.len() <= 24
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && s.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
}
fn check_ref(cols: &Columns, table: &str, key: &str, ctx: &str) -> Checked<()> {
    if !cols.get(table).is_some_and(|h| h.iter().any(|x| x == key)) {
        return Err(bad(format!("{ctx}: unknown table or column {table}.{key}")));
    }
    Ok(())
}

fn add_column(cols: &mut Columns, table: &str, name: String, ctx: &str) -> Checked<()> {
    let h = cols
        .get_mut(table)
        .ok_or_else(|| bad(format!("{ctx}: unknown table {table}")))?;
    if h.contains(&name) {
        return Err(bad(format!(
            "{ctx}: overwriting {table}.{name} is forbidden"
        )));
    }
    h.push(name);
    Ok(())
}

fn check_steps(plan: &Plan, cols: &mut Columns) -> Checked<()> {
    let mut ids: BTreeSet<_> = cols.keys().map(|k| k.to_ascii_lowercase()).collect();
    if ids.len() != cols.len() {
        return Err(bad("Table names must also be unique ignoring case"));
    }
    for (i, step) in plan.steps.iter().enumerate() {
        let ctx = format!("steps[{i}]");
        let (name, table, y) = match step {
            Step::Fit { name, table, y, .. }
            | Step::Peaks { name, table, y, .. }
            | Step::Transform { name, table, y, .. } => (name, table, y),
        };
        if !identifier(name) || !ids.insert(name.to_ascii_lowercase()) {
            return Err(bad(format!(
                "{ctx}: use a unique step identifier, got {name}"
            )));
        }
        check_ref(cols, table, y, &ctx)?;
        match step {
            Step::Fit {
                x,
                model,
                initial,
                fixed,
                lower,
                upper,
                ..
            } => {
                check_ref(cols, table, x, &ctx)?;
                if x == y
                    || !identifier(model)
                    || [initial, fixed, lower, upper]
                        .into_iter()
                        .flat_map(|p| p.keys())
                        .any(|s| !identifier(s))
                {
                    return Err(bad(format!(
                        "{ctx}: use distinct X/Y and simple Origin function and parameter identifiers"
                    )));
                }
                if lower
                    .iter()
                    .any(|(p, min)| upper.get(p).is_some_and(|max| max <= min))
                    || initial.keys().any(|k| fixed.contains_key(k))
                    || fixed
                        .keys()
                        .any(|k| lower.contains_key(k) || upper.contains_key(k))
                    || initial.iter().any(|(p, v)| {
                        lower.get(p).is_some_and(|lo| lo > v)
                            || upper.get(p).is_some_and(|hi| hi < v)
                    })
                {
                    return Err(bad(format!(
                        "{ctx}: inconsistent initial, fixed or bound settings"
                    )));
                }
                for suffix in ["fit", "residual"] {
                    add_column(cols, table, format!("{name}_{suffix}"), &ctx)?;
                }
                let mut summary: Vec<String> =
                    ["r_squared", "rmse", "sse"].map(String::from).into();
                let declared: BTreeSet<_> = [initial, fixed, lower, upper]
                    .into_iter()
                    .flat_map(|m| m.keys())
                    .collect();
                summary.extend(declared.into_iter().map(|p| format!("param_{p}")));
                cols.insert(name.clone(), summary);
            }
            Step::Peaks {
                x,
                baseline,
                edge_points,
                slope,
                intercept,
                min_distance,
                max_peaks,
                windows,
                smooth,
                ..
            } => {
                check_ref(cols, table, x, &ctx)?;
                if *smooth > 501
                    || (*smooth != 0 && smooth.is_multiple_of(2))
                    || min_distance.is_some_and(|v| v < 0.)
                    || max_peaks.is_some_and(|n| !(1..=512).contains(&n) || windows.len() > n)
                    || windows.len() > 512
                    || windows.iter().any(|r| r[0] >= r[1])
                    || windows.windows(2).any(|ab| ab[0][1] > ab[1][0])
                {
                    return Err(bad(format!(
                        "{ctx}: use odd smoothing width, nonnegative distance and ordered non-overlapping windows"
                    )));
                }
                let base = baseline.as_deref().unwrap_or("zero");
                if edge_points.is_some_and(|n| n == 0 || base != "endpoints") {
                    return Err(bad(format!(
                        "{ctx}: edge_points requires endpoints and a positive count"
                    )));
                }
                if base != "linear" && (slope.is_some() || intercept.is_some()) {
                    return Err(bad(format!(
                        "{ctx}: slope/intercept require baseline=linear"
                    )));
                }
                if !matches!(base, "zero" | "linear" | "endpoints") {
                    check_ref(cols, table, base, &ctx)?
                }
                for suffix in ["baseline", "corrected", "smoothed"] {
                    add_column(cols, table, format!("{name}_{suffix}"), &ctx)?;
                }
                cols.insert(
                    name.clone(),
                    ["x", "y", "height", "area", "fwhm", "left", "right"]
                        .map(String::from)
                        .into(),
                );
            }
            Step::Transform {
                subtract, smooth, ..
            } => {
                if let Some(other) = subtract {
                    check_ref(cols, table, other, &ctx)?
                }
                if *smooth > 501 || (*smooth != 0 && smooth.is_multiple_of(2)) {
                    return Err(bad(format!("{ctx}: smooth must be zero or odd up to 501")));
                }
                add_column(cols, table, name.clone(), &ctx)?;
            }
        }
    }
    Ok(())
}

fn check_layers(
    plan: &Plan,
    cols: &Columns,
    cli_style: Option<plot::Style>,
) -> Checked<plot::Style> {
    let manual = plan.layers.iter().any(|l| l.rect.is_some());
    if plan.layers.is_empty()
        || plan.layers.len() > 9
        || plan.columns > plan.layers.len()
        || (manual && (plan.columns > 0 || plan.layers.iter().any(|l| l.rect.is_none())))
        || (!manual && (plan.columns > 3 || plan.layers.len() > 3 * plan.columns.max(1)))
    {
        return Err(bad(
            "Use 1..9 layers and either one rect per layer or a grid up to 3 by 3 (default one column)",
        ));
    }
    let mut shared = BTreeMap::new();
    for (i, l) in plan.layers.iter().enumerate() {
        let ctx = format!("layers[{i}]");
        if l.plots.is_empty() || l.plots.len() > 32 {
            return Err(bad(format!("{ctx}: supply 1..32 plots")));
        }
        for range in [l.xlim, l.ylim, l.zlim].into_iter().flatten() {
            if range[0] >= range[1] {
                return Err(bad(format!("{ctx}: limits must increase")));
            }
        }
        if l.x_group
            .as_ref()
            .is_some_and(|g| !identifier(g) || plan.share_x)
        {
            return Err(bad("Choose either share_x or named x_group values"));
        }
        if let Some(group) = l.x_group.as_deref().or(plan.share_x.then_some("*"))
            && let Some(r) = l.xlim
            && shared.insert(group, r).is_some_and(|v| v != r)
        {
            return Err(bad("share_x/x_group requires consistent xlim"));
        }
        if let Some([x, y, w, h]) = l.rect {
            if x < 0. || y < 0. || w <= 0. || h <= 0. || x + w > 100. || y + h > 100. {
                return Err(bad(format!(
                    "{ctx}: rect is [left, top, width, height] in page percent"
                )));
            }
            for prior in &plan.layers[..i] {
                if let Some([a, b, c, d]) = prior.rect
                    && x < a + c
                    && a < x + w
                    && y < b + d
                    && b < y + h
                {
                    return Err(bad(format!("{ctx}: overlapping layer frames")));
                }
            }
        }
        for (j, p) in l.plots.iter().enumerate() {
            let at = format!("{ctx}.plots[{j}]");
            for key in [
                Some(&p.x),
                Some(&p.y),
                p.z.as_ref(),
                p.yerr.as_ref(),
                p.annotate.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                check_ref(cols, &p.table, key, &at)?;
            }
            let spatial = matches!(p.kind, Kind::Scatter3d | Kind::Surface | Kind::Contour);
            if spatial != p.z.is_some()
                || spatial
                    && (plan.layers.len() != 1
                        || l.plots.len() != 1
                        || l.zero
                        || plan.share_x
                        || l.x_group.is_some()
                        || p.annotate.is_some())
                || !spatial && (l.zlim.is_some() || l.zlabel.is_some())
            {
                return Err(bad(format!(
                    "{at}: surface, contour and XYZ require z and a dedicated single layer. Use X and Y on 2D plots"
                )));
            }
            if p.color.as_deref().is_some_and(|s| {
                s.len() != 7
                    || !s.starts_with('#')
                    || !s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
            }) || p.size.is_some_and(|v| !(1.0..=48.0).contains(&v))
            {
                return Err(bad(format!("{at}: expected #RRGGBB and marker size 1..48")));
            }
            if p.yerr.is_some() && (!matches!(p.kind, Kind::Scatter | Kind::LineSymbol) || i > 0) {
                return Err(bad(format!(
                    "{at}: checked Y error bars require first-layer scatter or line-symbol"
                )));
            }
            if (p.dashed && !matches!(p.kind, Kind::Line | Kind::LineSymbol))
                || (p.size.is_some()
                    && !matches!(p.kind, Kind::Scatter | Kind::LineSymbol | Kind::Scatter3d))
                || (spatial && (p.label.is_some() || l.legend == Some(true)))
                || (matches!(p.kind, Kind::Contour | Kind::Surface) && p.color.is_some())
                || (matches!(p.kind, Kind::Contour) && (l.zlim.is_some() || l.zlabel.is_some()))
            {
                return Err(bad(format!(
                    "{at}: unsupported style or axis for this kind"
                )));
            }
        }
    }
    let is_spatial = plan
        .layers
        .first()
        .and_then(|l| l.plots.first())
        .is_some_and(|p| matches!(p.kind, Kind::Scatter3d | Kind::Surface | Kind::Contour));
    let requested = cli_style.or(plan.style);
    if is_spatial {
        if requested == Some(plot::Style::Publication) {
            return Err(bad(
                "publication style applies to 2D XY plots; omit style or use classic for surface, contour and scatter3d",
            ));
        }
        if plan.layers.iter().any(|l| l.show_x_labels.is_some()) {
            return Err(bad("show_x_labels applies only to 2D XY layers"));
        }
        return Ok(plot::Style::Classic);
    }
    Ok(requested.unwrap_or(plot::Style::Publication))
}

fn prepare(file: &Path, cli_style: Option<plot::Style>) -> Checked<(Value, String)> {
    let read_err = |e: std::io::Error| bad(format!("Cannot read manifest {}: {e}", file.display()));
    if fs::metadata(file).map_err(read_err)?.len() > 1024 * 1024 {
        return Err(bad("Manifest exceeds 1 MiB"));
    }
    let raw = fs::read_to_string(file).map_err(read_err)?;
    let mut stream = serde_json::Deserializer::from_str(raw.trim_start_matches('\u{feff}'));
    let mut spec = Plan::deserialize(&mut stream).map_err(|e| bad(e.to_string()))?;
    stream.end().map_err(|e| bad(e.to_string()))?;
    if !(1..=16).contains(&spec.tables.len()) || spec.steps.len() > 32 {
        return Err(bad("Expected 1..16 input tables and at most 32 steps"));
    }
    let parent = file.parent().unwrap_or_else(|| Path::new("."));
    let mut cols = Columns::new();
    let mut data = BTreeMap::new();
    let mut rows = BTreeMap::new();
    let mut cells = 0;
    for (name, input) in &spec.tables {
        if !identifier(name) {
            return Err(bad(format!("Use a short ASCII table ID: {name}")));
        }
        let (path, selected) = match input {
            Input::Path(p) => (p, &[][..]),
            Input::Selection(s) if s.columns.len() >= 2 => (&s.csv, s.columns.as_slice()),
            _ => return Err(bad("Select at least two numeric columns")),
        };
        let values = plot::load_series(
            &parent.join(path),
            selected.first().map(String::as_str),
            selected.get(1..).unwrap_or_default(),
            &[],
        )
        .map_err(|mut e| {
            if let Some(detail) = e.detail.as_mut() {
                detail.message = format!("tables.{name}: {}", detail.message)
            }
            e
        })?;
        let n = values.columns[0].len();
        cells += n * values.names.len();
        if cells > 2_000_000 {
            return Err(bad(
                "Combined CSV input exceeds two million selected values",
            ));
        }
        rows.insert(name, n);
        cols.insert(name.clone(), values.names.clone());
        data.insert(
            name,
            values
                .names
                .into_iter()
                .zip(values.columns)
                .collect::<Vec<_>>(),
        );
    }
    check_steps(&spec, &mut cols)?;
    let effective_style = check_layers(&spec, &cols, cli_style)?;
    spec.style = Some(effective_style);
    let summary = json!({"columns":cols,"source_rows":rows,"layers":spec.layers.len(),"steps":spec.steps.len(),"style":effective_style});
    let payload = serde_json::to_string(&(&spec, &data)).expect("finite input");
    let script = format!(
        "{}\n{}\n{}\n_compose(*json.loads({}))\n",
        include_str!("../assets/operations.py"),
        include_str!("../assets/peaks.py"),
        include_str!("../assets/compose.py"),
        Value::String(payload)
    );
    Ok((summary, script))
}

pub fn run(args: Args, output: Output) -> Receipt {
    let mut r = match output
        .validate()
        .and_then(|()| prepare(&args.file, args.style))
    {
        Err(e) => *e,
        Ok((s, _))
            if output
                .expect_layers
                .is_some_and(|n| Some(n as u64) != s["layers"].as_u64()) =>
        {
            *bad("Expected layer count differs from the manifest")
        }
        Ok((s, _)) if args.dry_run => {
            Receipt::ok("compose", Some(json!({"dry_run":true,"plan":s})))
        }
        Ok((s, script)) => {
            let mut r = sandbox::render(Source::Figure(script, args.reuse), &output, false);
            if let Some(v) = r.result.as_mut() {
                v["plan"] = s;
            }
            r
        }
    };
    r.command = Some("compose".into());
    r
}
