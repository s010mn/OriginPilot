//! 先验证所有输入，再由一个私有 Origin 依次绘制。整批核验成功后才发布目录。
use crate::{
    Output,
    plot::{self, PlotArgs},
    sandbox::{self, Source, sha256_hex},
    types::Receipt,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashSet,
    fs, io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::Instant,
};
use windows::{Win32::Storage::FileSystem::MoveFileW, core::PCWSTR};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// 选择绘图接口，全批次共用。
    #[arg(long, value_enum, default_value_t)]
    engine: crate::Engine,
    /// 覆盖整批任务的二维版式。未指定时按各任务设置或默认 publication 执行。
    #[arg(long, value_enum)]
    style: Option<plot::Style>,
    /// UTF-8 JSON 清单，CSV 相对路径从清单所在目录解析。
    manifest: PathBuf,
    /// 整批交付的新目录，不可指向已有目录。
    #[arg(long)]
    out_dir: PathBuf,
    /// 只检查清单和所有 CSV，不启动 Origin。
    #[arg(long)]
    dry_run: bool,
    /// 仅当请求和每一份文件都通过核验时才复用。
    #[arg(long)]
    reuse: bool,
    /// 一个批次的总执行时限，单位为秒。
    #[arg(long, default_value_t=600,value_parser=clap::value_parser!(u64).range(1..))]
    timeout: u64,
    #[arg(long, default_value_t = 180)]
    lock_timeout: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    jobs: Vec<Job>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    name: String,
    #[serde(flatten)]
    plot: PlotArgs,
}

#[derive(Serialize)]
pub struct Task {
    pub base_name: String,
    pub source_file: PathBuf,
    pub source_sha256: String,
    #[serde(skip)]
    pub plot: serde_json::Value,
}

fn invalid(message: impl Into<String>) -> Receipt {
    Receipt::err(
        Some("batch"),
        2,
        "invalid_manifest",
        "admit",
        message,
        "Check the manifest and CSV paths. See examples/batch.json.",
    )
}

fn io_error(error: impl std::fmt::Display) -> Receipt {
    Receipt::err(
        Some("batch"),
        11,
        "io_error",
        "publish",
        error.to_string(),
        "Use a writable parent and a fresh destination directory.",
    )
}

pub fn run(args: Args) -> Receipt {
    let start = Instant::now();
    let mut receipt = run_batch(args);
    receipt.command = Some("batch".into());
    receipt.elapsed_ms = start.elapsed().as_millis() as u64;
    receipt
}

fn run_batch(args: Args) -> Receipt {
    match fs::metadata(&args.manifest) {
        Ok(m) if m.is_file() && m.len() <= 1024 * 1024 => (),
        Ok(_) => return invalid("Expected a regular manifest up to 1 MiB"),
        Err(e) => return invalid(format!("{}: {e}", args.manifest.display())),
    }
    let text = match fs::read_to_string(&args.manifest) {
        Ok(s) => s,
        Err(e) => return invalid(format!("{}: {e}", args.manifest.display())),
    };
    let manifest: Manifest = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(m) => m,
        Err(e) => return invalid(e.to_string()),
    };
    if !(1..=256).contains(&manifest.jobs.len()) {
        return invalid("Expected 1 to 256 jobs");
    }
    // 脚本包含整份选列数据。只保留摘要，按需加载单份脚本。
    let spool = if args.dry_run {
        None
    } else {
        match tempfile::Builder::new()
            .prefix("originpilot-input-")
            .tempdir()
        {
            Ok(dir) => Some(dir),
            Err(e) => return io_error(e),
        }
    };
    let parent = args.manifest.parent().unwrap_or(Path::new("."));
    let mut names = HashSet::new();
    let mut tasks = Vec::new();
    let mut issues = Vec::new();
    let mut output = Output {
        engine: args.engine,
        out_dir: PathBuf::new(),
        base_name: String::new(),
        timeout: args.timeout,
        lock_timeout: args.lock_timeout,
        audit: true,
        expect_layers: Some(1),
        width_mm: 140.0,
    };
    for (i, mut job) in manifest.jobs.into_iter().enumerate() {
        output.base_name = job.name.clone();
        if output.validate().is_err() || !names.insert(job.name.to_uppercase()) {
            issues.push(json!({"index":i,"name":job.name,"error":"invalid_or_duplicate_name"}));
            continue;
        }
        job.plot.csv = parent.join(&job.plot.csv);
        if args.style.is_some() {
            job.plot.style = args.style;
        }
        match plot::prepare(&job.plot) {
            Ok(plan) => {
                let mut source_file = PathBuf::new();
                if let Some(dir) = &spool {
                    source_file = dir.path().join(format!("{i}.py"));
                    if let Err(e) = fs::write(&source_file, &plan.script) {
                        return io_error(e);
                    }
                }
                tasks.push(Task {
                    base_name: job.name,
                    source_file,
                    source_sha256: sha256_hex(plan.script.as_bytes()),
                    plot: plan.summary,
                });
            }
            Err(err) => issues.push(json!({
                "index":i, "name":job.name, "error":err.error, "detail":err.detail, "hint":err.hint
            })),
        }
    }
    if !issues.is_empty() {
        let mut err = invalid(format!(
            "{} invalid job(s). No jobs executed.",
            issues.len()
        ));
        err.result = Some(json!({"issues":issues}));
        return err;
    }
    let target = match std::path::absolute(&args.out_dir) {
        Ok(p) if p.file_name().is_some() && !p.to_string_lossy().contains(['%', '$']) => p,
        _ => return invalid("Use a new directory without % or $ in the path"),
    };
    if args.dry_run {
        let plans: Vec<_> = tasks
            .iter()
            .map(|j| json!({"name":j.base_name,"plot":j.plot}))
            .collect();
        return Receipt::ok(
            "batch",
            Some(json!({"dry_run":true,"jobs":plans,"out_dir":target})),
        );
    }
    let key = request_key(&tasks, args.engine);
    if !matches!(fs::symlink_metadata(&target),Err(e) if e.kind()==io::ErrorKind::NotFound) {
        if args.reuse {
            return replay(&target, &key, &tasks).unwrap_or_else(|| {
                Receipt::err(
                    Some("batch"),
                    9,
                    "reuse_mismatch",
                    "verify",
                    "Request or output files changed, or the receipt is missing",
                    "Choose a different --out-dir. No files were changed.",
                )
            });
        }
        return Receipt::err(
            Some("batch"),
            9,
            "output_exists",
            "admit",
            "Batch destination already exists",
            "Use a fresh --out-dir or request --reuse for an identical batch.",
        );
    }
    let parent = target.parent().expect("destination has a file name");
    if let Err(e) = fs::create_dir_all(parent) {
        return io_error(e);
    }
    let stage = match tempfile::Builder::new()
        .prefix(".batch-")
        .tempdir_in(parent)
    {
        Ok(dir) => dir,
        Err(e) => return io_error(e),
    };
    output.out_dir = stage.path().to_owned();
    let mut receipt = sandbox::render(Source::Batch(tasks), &output, false);
    if !receipt.ok {
        receipt.artifacts.clear();
        return receipt;
    }
    receipt.command = Some("batch".into());
    if let Some(result) = receipt.result.as_mut() {
        result["out_dir"] = json!(&target);
    }
    let data = json!({"key":key,"receipt":receipt});
    if let Err(e) = fs::write(
        stage.path().join("batch.originpilot.json"),
        data.to_string(),
    ) {
        return io_error(e);
    }
    if let Err(e) = publish(stage.path(), &target) {
        return io_error(e);
    }
    receipt
}

fn request_key(tasks: &[Task], engine: crate::Engine) -> String {
    let inputs: Vec<_> = tasks
        .iter()
        .map(|j| (&j.base_name, &j.source_sha256))
        .collect();
    sha256_hex(
        json!([
            env!("CARGO_PKG_VERSION"),
            sandbox::runner_hash(),
            engine,
            inputs
        ])
        .to_string()
        .as_bytes(),
    )
}

/// 目录和目标位于同一父目录。MoveFileW 在目标已存在时拒绝替换。
fn publish(source: &Path, destination: &Path) -> windows::core::Result<()> {
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let from = wide(source);
    let to = wide(destination);
    unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) }
}

fn replay(dir: &Path, key: &str, tasks: &[Task]) -> Option<Receipt> {
    #[derive(Deserialize)]
    struct Cached {
        key: String,
        receipt: Receipt,
    }
    if !fs::symlink_metadata(dir).ok()?.is_dir() {
        return None;
    }
    let cache = dir.join("batch.originpilot.json");
    let meta = fs::symlink_metadata(&cache).ok()?;
    if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
        return None;
    }
    let saved: Cached = serde_json::from_slice(&fs::read(cache).ok()?).ok()?;
    let mut r = saved.receipt;
    if saved.key != key
        || r.command.as_deref() != Some("batch")
        || !r.ok
        || r.exit_code != 0
        || r.schema_version != 1
        || r.artifacts.len() != tasks.len() * 4
    {
        return None;
    }
    let result = r.result.as_mut()?.as_object_mut()?;
    let jobs = result.get("jobs")?.as_array()?;
    if jobs.len() != tasks.len() {
        return None;
    }
    for ((task, job), files) in tasks.iter().zip(jobs).zip(r.artifacts.chunks_exact(4)) {
        if job["name"] != task.base_name
            || job["plot"] != task.plot
            || job["verified_rows"] != task.plot["rows"]
            || !sandbox::files_match(dir, &task.base_name, files)
        {
            return None;
        }
    }
    result.insert("replayed".into(), true.into());
    result.insert("origin_pid".into(), serde_json::Value::Null);
    result.insert("out_dir".into(), json!(dir));
    r.modal_alerts.clear();
    r.lock_wait_ms = 0;
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_directory_is_not_replaced() {
        let parent = tempfile::tempdir().unwrap();
        let old = parent.path().join("old");
        let new = parent.path().join("new");
        fs::create_dir(&old).unwrap();
        fs::create_dir(&new).unwrap();
        fs::write(old.join("keep"), "original").unwrap();
        assert!(publish(&new, &old).is_err());
        assert_eq!(fs::read(old.join("keep")).unwrap(), b"original");
    }
}
