//! 只在临时副本中修改指定图层。源工程不交给 Origin。
use crate::{
    Output,
    sandbox::{self, Source},
    types::Receipt,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, clap::Args, serde::Serialize)]
pub struct Args {
    /// 只打开来源可信的工程。源文件不会被覆盖。
    #[serde(skip)]
    project: PathBuf,
    /// 图页短名。工程有多个图页时必填，见 inspect。
    #[arg(long)]
    graph: Option<String>,
    /// 图层序号，从 1 开始。
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
    layer: u32,
    #[arg(long)]
    xlabel: Option<String>,
    #[arg(long)]
    ylabel: Option<String>,
    /// 线性坐标轴的显示范围。
    #[arg(long,num_args=2,allow_negative_numbers=true,value_names=["MIN","MAX"])]
    xlim: Option<Vec<f64>>,
    #[arg(long,num_args=2,allow_negative_numbers=true,value_names=["MIN","MAX"])]
    ylim: Option<Vec<f64>>,
    /// 当前层内绘图对象编号，含误差棒，见 inspect。
    #[arg(long,requires="color",value_parser=clap::value_parser!(u32).range(1..))]
    plot: Option<u32>,
    /// 修改指定绘图对象的颜色，例如 '#1765A4'。
    #[arg(long, requires = "plot")]
    color: Option<String>,
    /// 检查本地文件和参数。图页、图层与数据必须实机验证。
    #[arg(long)]
    #[serde(skip)]
    dry_run: bool,
}

fn invalid(message: impl Into<String>) -> Receipt {
    Receipt::err(
        Some("revise"),
        2,
        "invalid_revision",
        "admit",
        message,
        "Use inspect to choose the graph and one-based layer. Supply an axis title, limits or a plot color.",
    )
}

fn digest(path: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut header = [0u8; 6];
    file.read_exact(&mut header)?;
    if &header != b"CPYUA " || file.metadata()?.len() < 64 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Missing OPJU header",
        ));
    }
    let mut hash = Sha256::new();
    hash.update(header);
    std::io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

pub fn run(change: Args, mut output: Output) -> Receipt {
    if let Err(r) = output.validate() {
        let mut r = *r;
        r.command = Some("revise".into());
        return r;
    }
    if !change.project.is_file()
        || !change
            .project
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("opju"))
    {
        return invalid("Expected an existing .opju project");
    }
    if change.xlabel.is_none()
        && change.ylabel.is_none()
        && change.color.is_none()
        && change.xlim.is_none()
        && change.ylim.is_none()
    {
        return invalid("No changes requested");
    }
    for range in [&change.xlim, &change.ylim].into_iter().flatten() {
        if range.len() != 2 || range.iter().any(|n| !n.is_finite()) || range[0] >= range[1] {
            return invalid("Each range needs two increasing finite values");
        }
    }
    if change.color.as_ref().is_some_and(|s| {
        s.len() != 7 || !s.starts_with('#') || !s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    }) {
        return invalid("Colors must be written as #RRGGBB");
    }
    let input_hash = match digest(&change.project) {
        Ok(hash) => hash,
        Err(e) => return invalid(format!("Cannot validate source project: {e}")),
    };
    let mut spec = json!(change);
    spec["source_sha256"] = json!(input_hash);
    if change.dry_run {
        return Receipt::ok("revise", Some(json!({"dry_run":true,"change":spec})));
    }
    let temp = match tempfile::Builder::new()
        .prefix("originpilot-revise-")
        .tempdir()
    {
        Ok(t) => t,
        Err(e) => return invalid(format!("Cannot create temporary workspace: {e}")),
    };
    let copy = temp.path().join("input.opju");
    if let Err(e) = fs::copy(&change.project, &copy) {
        return invalid(format!("Could not prepare a private copy: {e}"));
    }
    if digest(&copy).ok().as_ref() != Some(&input_hash) {
        return invalid("Project changed while preparing its copy");
    }
    let data = json!([copy, spec]).to_string();
    let script = format!(
        "{}\nrevise(*json.loads({}))\n",
        include_str!("../assets/revise.py"),
        json!(data)
    );
    output.audit = true;
    let mut receipt = sandbox::render(Source::Figure(script, false), &output, false);
    receipt.command = Some("revise".into());
    if let Some(result) = receipt.result.as_mut() {
        result["change"] = spec;
    }
    receipt
}
