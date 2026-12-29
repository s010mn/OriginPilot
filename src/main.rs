mod audit;
mod batch;
mod calibrate;
mod com;
mod compose;
mod envelope;
mod gate;
mod plot;
mod revise;
mod sandbox;
mod scan;
mod types;
mod watch;

use clap::{Parser, Subcommand};
use std::{fs, io::Write, path::PathBuf, time::Instant};
use types::Receipt;

#[derive(Parser, Debug)]
#[command(
    name = "origin2027",
    version,
    about = "OriginPilot | OriginPro 2020+ 绘图、导出与检查。先运行 doctor，绘图用 plot。"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// 检查当前桌面会话中的 Origin 版本、工程名与弹窗。
    Status {
        #[arg(long, default_value_t = 30)]
        lock_timeout: u64,
        #[arg(long, default_value_t = 15)]
        timeout: u64,
    },
    /// 仅请求关闭已知的图层框架过小告警。
    Dismiss {
        #[arg(long, default_value_t = 30)]
        lock_timeout: u64,
    },
    /// 离线查阅 Origin 绘图和导出用法。
    Doc {
        /// 可选主题：plots | symbols | layers | text | objects | export | project
        #[arg(long)]
        topic: Option<String>,
        /// 以纯文本而非 JSON 回执输出，便于人工阅读。
        #[arg(long)]
        plain: bool,
    },
    /// 查询桌面工程。--exec 仅接受列出的诊断命令。
    Lt {
        #[arg(long, help = "支持 type -a; 或 type -a %H;")]
        exec: Option<String>,
        #[arg(long)]
        get_str: Option<String>,
        #[arg(long)]
        get_var: Option<String>,
        #[arg(long, default_value_t = 30)]
        lock_timeout: u64,
        #[arg(long, default_value_t = 20)]
        timeout: u64,
    },
    /// 在独立的 Origin 中检测 COM、Python 和绘图接口。
    Doctor {
        #[arg(long, value_enum, default_value_t)]
        engine: Engine,
        #[arg(long, default_value_t = 120, value_parser = clap::value_parser!(u64).range(1..))]
        timeout: u64,
    },
    /// 在全新实例里只读打开可信 OPJU，列出工作表行列数和各层曲线数。
    Inspect {
        #[arg(long, value_enum, default_value_t)]
        engine: Engine,
        project: PathBuf,
        /// 显式读取每个工作表和矩阵的前 N 行。默认不返回单元格内容。
        #[arg(long, value_parser=clap::value_parser!(u32).range(1..=100000))]
        rows: Option<u32>,
        #[arg(long, default_value_t = 120, value_parser = clap::value_parser!(u64).range(1..))]
        timeout: u64,
    },
    /// 从带表头的数值 CSV 生成 OPJU、PNG、PDF 和 SVG。
    #[command(visible_alias = "quick-csv")]
    Plot {
        #[command(flatten)]
        plot: plot::PlotArgs,
        /// 记录并复用同一绘图请求。仅在四个文件校验均通过时跳过 Origin。
        #[arg(long)]
        reuse: bool,
        #[command(flatten)]
        output: Output,
    },
    /// 从命名数据表、分析步骤和图层 JSON 组装原生 Origin 工程。
    Compose {
        #[command(flatten)]
        plan: compose::Args,
        #[command(flatten)]
        output: Output,
    },
    /// 标定图。上层为逐点误差棒和非加权线性拟合，下层为带符号残差和零线。
    Calibrate {
        #[command(flatten)]
        calibration: calibrate::Args,
        /// 校验数据和所有文件一致后复用以前的标定图。
        #[arg(long)]
        reuse: bool,
        #[command(flatten)]
        output: Output,
    },
    /// 在可信 OPJU 副本中修改指定图层，保存为新工程并核验。
    Revise {
        #[command(flatten)]
        change: revise::Args,
        #[command(flatten)]
        output: Output,
    },
    /// 预检整份 JSON 清单，在同一个后台实例依次绘图，全部通过后发布到新目录。
    Batch(batch::Args),
    /// 在独立 Origin 实例中执行可信 Python 绘图脚本。
    RunPy {
        #[arg(long)]
        script_file: PathBuf,
        #[command(flatten)]
        output: Output,
        /// 允许缺少部分格式，仍须生成至少一个有效产物。
        #[arg(long)]
        allow_partial: bool,
    },
    /// 一次检查多个 PNG，按输入顺序报告空图、近空图、尺寸和 SHA-256。
    Scan {
        /// 从标准输入逐行读取路径数组，每行返回一条独立 JSON 回执。
        #[arg(long, conflicts_with = "files")]
        jsonl: bool,
        #[arg(required_unless_present="jsonl",num_args=1..)]
        files: Vec<PathBuf>,
    },
    /// 离线检查 PNG、SVG、PDF 的图层、边界和文字。
    Audit {
        #[arg(long)]
        png: PathBuf,
        #[arg(long)]
        svg: Option<PathBuf>,
        #[arg(long)]
        pdf: Option<PathBuf>,
        #[arg(long, default_value_t = 140.0)]
        width_mm: f64,
        #[arg(long)]
        expect_layers: Option<usize>,
    },
}

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[default]
    Auto,
    Originpro,
    Pyorigin,
}

#[derive(clap::Args, Debug)]
pub struct Output {
    /// auto 优先使用 originpro，2020 系列用 PyOrigin。显式指定时禁止切换。
    #[arg(long, value_enum, default_value_t)]
    engine: Engine,
    /// 输出目录。同名文件存在时拒绝覆盖。
    #[arg(long, default_value = "out")]
    out_dir: PathBuf,
    /// 文件名，不含扩展名。
    #[arg(long, default_value = "figure")]
    base_name: String,
    #[arg(long, default_value_t = 120, value_parser=clap::value_parser!(u64).range(1..))]
    timeout: u64,
    #[arg(long, default_value_t = 180)]
    lock_timeout: u64,
    /// 检查导出文件。review 表示需看图确认。
    #[arg(long)]
    audit: bool,
    #[arg(long, default_value_t = 140.0)]
    width_mm: f64,
    /// 检查图层数，自动开启 --audit。
    #[arg(long)]
    expect_layers: Option<usize>,
}

impl Output {
    fn validate(&self) -> Result<(), Box<Receipt>> {
        let stem = &self.base_name;
        let prefix = stem
            .split('.')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let reserved = matches!(
            prefix.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || (prefix.starts_with("COM") || prefix.starts_with("LPT"))
            && prefix.chars().count() == 4
            && prefix.ends_with(|c: char| c.is_ascii_digit() || "¹²³".contains(c));
        if reserved
            || stem.trim() != stem
            || stem.is_empty()
            || stem.starts_with('.')
            || stem.ends_with('.')
            || stem
                .chars()
                .any(|c| c.is_control() || r#"\/:*?"<>|%$"#.contains(c))
        {
            return Err(Box::new(Receipt::err(
                Some("run-py"),
                2,
                "usage",
                "args",
                "Invalid --base-name",
                "Use a plain filename stem such as figure",
            )));
        }
        if !self.width_mm.is_finite() || self.width_mm <= 0.0 || self.expect_layers == Some(0) {
            return Err(Box::new(Receipt::err(
                Some("run-py"),
                2,
                "usage",
                "args",
                "Invalid audit dimensions",
                "Use a positive --width-mm and --expect-layers",
            )));
        }
        Ok(())
    }
}

fn emit_receipt(r: &Receipt) -> i32 {
    if let Ok(line) = serde_json::to_string(r) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
    r.exit_code
}

fn main() {
    if std::env::args_os()
        .skip(1)
        .eq([std::ffi::OsString::from("--internal-com-worker")])
    {
        let code = com::run_worker_main();
        std::process::exit(code);
    }

    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            match e.kind() {
                ErrorKind::DisplayHelp => {
                    print!("{e}");
                    return;
                }
                ErrorKind::DisplayVersion => {
                    print!("{e}");
                    return;
                }
                _ => {
                    let r = Receipt::err(
                        None,
                        2,
                        "usage",
                        "args",
                        e.to_string().trim().to_owned(),
                        "run 'origin2027 --help' for supported subcommands: doctor, plot, compose, calibrate, revise, batch, inspect, run-py, scan, audit, status, dismiss, doc, lt",
                    );
                    std::process::exit(emit_receipt(&r));
                }
            }
        }
    };

    let Some(cmd) = cli.command else {
        let r = Receipt::err(
            None,
            2,
            "usage",
            "args",
            "missing subcommand",
            "use one of: doctor, plot, compose, calibrate, revise, batch, inspect, run-py, scan, audit, status, dismiss, doc, lt",
        );
        std::process::exit(emit_receipt(&r));
    };

    let exit_code = match cmd {
        Commands::Doc { topic, plain } => handle_doc(topic.as_deref(), plain),
        Commands::Status {
            lock_timeout,
            timeout,
        } => emit_receipt(&handle_status(lock_timeout, timeout)),
        Commands::Dismiss { lock_timeout } => emit_receipt(&handle_dismiss(lock_timeout)),
        Commands::Lt {
            exec,
            get_str,
            get_var,
            lock_timeout,
            timeout,
        } => emit_receipt(&handle_lt(exec, get_str, get_var, lock_timeout, timeout)),
        Commands::Doctor { timeout, engine } => {
            emit_receipt(&sandbox::probe(None, timeout, engine, None))
        }
        Commands::Inspect {
            project,
            rows,
            timeout,
            engine,
        } => emit_receipt(&sandbox::probe(Some(project), timeout, engine, rows)),
        Commands::Compose { plan, output } => emit_receipt(&compose::run(plan, output)),
        Commands::Calibrate {
            calibration,
            mut output,
            reuse,
        } => {
            output.expect_layers.get_or_insert(2);
            let mut r = match calibrate::prepare(&calibration) {
                Err(err) => *err,
                Ok(_) if output.expect_layers != Some(2) => Receipt::err(
                    Some("calibrate"),
                    2,
                    "invalid_layers",
                    "admit",
                    "A calibration always has two layers",
                    "Omit --expect-layers or set it to 2",
                ),
                Ok(plan) if calibration.dry_run => match output.validate() {
                    Ok(()) => Receipt::ok(
                        "calibrate",
                        Some(serde_json::json!({"dry_run":true,"calibration":plan.summary})),
                    ),
                    Err(err) => *err,
                },
                Ok(plan) => {
                    let mut r = sandbox::render(
                        sandbox::Source::Figure(plan.script, reuse),
                        &output,
                        false,
                    );
                    if let Some(result) = r.result.as_mut() {
                        result["calibration"] = plan.summary;
                    }
                    r
                }
            };
            r.command = Some("calibrate".into());
            emit_receipt(&r)
        }
        Commands::Revise { change, output } => emit_receipt(&revise::run(change, output)),
        Commands::Batch(args) => emit_receipt(&batch::run(args)),
        Commands::Plot {
            plot,
            output,
            reuse,
        } => {
            let mut receipt = match plot::prepare(&plot) {
                Ok(plan) if plot.dry_run => match output.validate() {
                    Ok(()) => Receipt::ok(
                        "plot",
                        Some(serde_json::json!({"dry_run":true, "plot": plan.summary})),
                    ),
                    Err(r) => *r,
                },
                Ok(plan) => {
                    let mut r = sandbox::render(
                        sandbox::Source::Inline(plan.script, reuse),
                        &output,
                        false,
                    );
                    if let Some(result) = r.result.as_mut() {
                        result["plot"] = plan.summary;
                    }
                    r
                }
                Err(err) => *err,
            };
            receipt.command = Some("plot".into());
            emit_receipt(&receipt)
        }
        Commands::RunPy {
            script_file,
            output,
            allow_partial,
        } => emit_receipt(&sandbox::render(
            sandbox::Source::File(script_file),
            &output,
            allow_partial,
        )),
        Commands::Scan { files, jsonl } => {
            if jsonl {
                scan::serve()
            } else {
                emit_receipt(&scan::run(files))
            }
        }
        Commands::Audit {
            png,
            svg,
            pdf,
            width_mm,
            expect_layers,
        } => emit_receipt(&handle_audit(png, svg, pdf, width_mm, expect_layers)),
    };

    std::process::exit(exit_code);
}

fn handle_doc(topic: Option<&str>, plain: bool) -> i32 {
    let started = Instant::now();
    match sandbox::get_doc_text(topic) {
        Ok(text) => {
            if plain {
                println!("{text}");
                0
            } else {
                let mut r = Receipt::ok("doc", Some(serde_json::json!({ "text": text })));
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                emit_receipt(&r)
            }
        }
        Err(msg) => {
            let mut r = Receipt::err(
                Some("doc"),
                2,
                "usage",
                "args",
                msg,
                "valid topics: plots, symbols, layers, text, objects, export, project",
            );
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            emit_receipt(&r)
        }
    }
}

fn handle_status(lock_timeout: u64, timeout: u64) -> Receipt {
    let started = Instant::now();
    let pids = watch::find_origin_pids();
    if pids.is_empty() {
        let mut r = Receipt::err(
            Some("status"),
            5,
            "origin_not_open",
            "probe",
            "no Origin64.exe process found in current Windows session",
            "open OriginPro desktop window first",
        );
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    let guard = match gate::acquire(lock_timeout) {
        Ok(g) => g,
        Err(le) => {
            let mut r = Receipt::err(
                Some("status"),
                4,
                le.code,
                "lock",
                format!("mutex wait failed after {} ms", le.wait_ms),
                "retry or increase --lock-timeout",
            );
            r.lock_wait_ms = le.wait_ms;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };
    let pids = watch::find_origin_pids();
    if pids.len() != 1 {
        return Receipt::err(
            Some("status"),
            5,
            "ambiguous_session",
            "probe",
            format!("Expected one desktop Origin process, found {}", pids.len()),
            "Check the desktop instances. Plot and run-py use a separate instance.",
        );
    }
    let lock_wait_ms = guard.wait_ms;
    let visible_dialogs = watch::inspect_origin_dialogs(&pids);

    let sup = com::run_supervised(&com::WorkerRequest::Status, pids.clone(), timeout, "pre");
    drop(guard);

    match sup {
        Ok(s) if s.timed_out => {
            let mut r = Receipt::err(
                Some("status"),
                6,
                "timeout",
                "probe",
                format!("Origin COM status query timed out after {timeout}s"),
                "check if OriginPro has a modal dialog blocking COM and run 'origin2027 dismiss'",
            );
            r.lock_wait_ms = lock_wait_ms;
            r.modal_alerts = s.modal_alerts;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            r
        }
        Ok(s) => match s.response {
            Some(wr) if wr.ok => {
                let mut r = Receipt::ok(
                    "status",
                    Some(serde_json::json!({
                        "pid": pids[0],
                        "pids": pids,
                        "origin_version": wr.origin_version.unwrap_or_else(|| "unknown".to_owned()),
                        "project_name": wr.project_path.unwrap_or_default(),
                        "sdo": wr.sdo,
                        "modified": wr.modified,
                        "visible_modal_count": visible_dialogs.len(),
                    })),
                );
                r.lock_wait_ms = lock_wait_ms;
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            }
            Some(wr) => {
                let mut r = Receipt::err(
                    Some("status"),
                    6,
                    wr.error.as_deref().unwrap_or("com_error"),
                    "probe",
                    wr.detail.unwrap_or_else(|| "COM status failed".to_owned()),
                    "verify OriginPro COM automation is responsive",
                );
                r.lock_wait_ms = lock_wait_ms;
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            }
            None => {
                let mut r = Receipt::err(
                    Some("status"),
                    6,
                    "com_error",
                    "probe",
                    format!(
                        "empty response from private COM worker ({})",
                        s.worker_stderr.trim()
                    ),
                    "retry 'origin2027 status'",
                );
                r.lock_wait_ms = lock_wait_ms;
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            }
        },
        Err(msg) => {
            let mut r = Receipt::err(Some("status"), 6, "com_error", "probe", msg, "retry");
            r.lock_wait_ms = lock_wait_ms;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            r
        }
    }
}

fn handle_dismiss(lock_timeout: u64) -> Receipt {
    let started = Instant::now();
    let pids = watch::find_origin_pids();
    if pids.is_empty() {
        let mut r = Receipt::err(
            Some("dismiss"),
            5,
            "origin_not_open",
            "probe",
            "no Origin64.exe process found in current Windows session",
            "open OriginPro desktop window first",
        );
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    let guard = match gate::acquire(lock_timeout) {
        Ok(g) => g,
        Err(le) => {
            let mut r = Receipt::err(
                Some("dismiss"),
                4,
                le.code,
                "lock",
                format!("mutex wait failed after {} ms", le.wait_ms),
                "retry or increase --lock-timeout",
            );
            r.lock_wait_ms = le.wait_ms;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };
    let pids = watch::find_origin_pids();
    if pids.len() != 1 {
        return Receipt::err(
            Some("dismiss"),
            5,
            "ambiguous_session",
            "probe",
            format!("Expected one desktop Origin process, found {}", pids.len()),
            "Check the desktop instances. Plot and run-py use a separate instance.",
        );
    }
    let lock_wait_ms = guard.wait_ms;
    let (alerts, closed, remaining) = watch::dismiss_origin_dialogs(&pids);
    drop(guard);

    if remaining > 0 {
        let mut r = Receipt::err(
            Some("dismiss"),
            6,
            "modal_alert",
            "cleanup",
            format!("closed {closed} known warning dialog(s), but {remaining} dialog(s) remain"),
            "inspect the remaining Origin dialog manually on desktop",
        );
        r.lock_wait_ms = lock_wait_ms;
        r.modal_alerts = alerts;
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    let mut r = Receipt::ok(
        "dismiss",
        Some(serde_json::json!({ "closed": closed, "remaining": 0 })),
    );
    r.lock_wait_ms = lock_wait_ms;
    r.modal_alerts = alerts;
    r.elapsed_ms = started.elapsed().as_millis() as u64;
    r
}

fn handle_lt(
    exec: Option<String>,
    get_str: Option<String>,
    get_var: Option<String>,
    lock_timeout: u64,
    timeout: u64,
) -> Receipt {
    let started = Instant::now();
    if exec.is_none() && get_str.is_none() && get_var.is_none() {
        let mut r = Receipt::err(
            Some("lt"),
            2,
            "usage",
            "args",
            "specify at least one of --exec, --get-str, or --get-var",
            "example: origin2027 lt --get-var @V",
        );
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }
    for query in [&get_var, &get_str].into_iter().flatten() {
        if query.is_empty()
            || !query
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "@%._$".contains(c))
        {
            return Receipt::err(
                Some("lt"),
                3,
                "forbidden_lt",
                "scan",
                "Expected a variable or string name",
                "Use --get-var @V or --get-str %G",
            );
        }
    }
    if let Some(ref code) = exec
        && let Err(msg) = sandbox::validate_safe_labtalk(code)
    {
        let mut r = Receipt::err(
            Some("lt"),
            3,
            "forbidden_lt",
            "scan",
            msg,
            "Use lt --get-var @V or run-py for a trusted script in a separate instance",
        );
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    let pids = watch::find_origin_pids();
    if pids.is_empty() {
        let mut r = Receipt::err(
            Some("lt"),
            5,
            "origin_not_open",
            "probe",
            "no Origin64.exe process found",
            "open OriginPro desktop window first",
        );
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    let guard = match gate::acquire(lock_timeout) {
        Ok(g) => g,
        Err(le) => {
            let mut r = Receipt::err(
                Some("lt"),
                4,
                le.code,
                "lock",
                format!("mutex wait failed after {} ms", le.wait_ms),
                "retry or increase --lock-timeout",
            );
            r.lock_wait_ms = le.wait_ms;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };
    let pids = watch::find_origin_pids();
    if pids.len() != 1 {
        return Receipt::err(
            Some("lt"),
            5,
            "ambiguous_session",
            "probe",
            format!("Expected one desktop Origin process, found {}", pids.len()),
            "Check the desktop instances. Plot and run-py use a separate instance.",
        );
    }
    let lock_wait_ms = guard.wait_ms;
    let sup = com::run_supervised(
        &com::WorkerRequest::LtQuery {
            exec,
            get_str,
            get_var,
        },
        pids,
        timeout,
        "execute",
    );
    drop(guard);

    match sup {
        Ok(s) if s.timed_out => {
            let mut r = Receipt::err(
                Some("lt"),
                6,
                "timeout",
                "execute",
                format!("LabTalk query timed out after {timeout}s"),
                "check OriginPro status",
            );
            r.lock_wait_ms = lock_wait_ms;
            r.modal_alerts = s.modal_alerts;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            r
        }
        Ok(s) => match s.response {
            Some(wr) if wr.ok => {
                let mut map = serde_json::Map::new();
                if let Some(b) = wr.exec_ok {
                    map.insert("exec_ok".to_owned(), serde_json::Value::Bool(b));
                }
                if let Some(sv) = wr.str_val {
                    map.insert("str".to_owned(), serde_json::Value::String(sv));
                }
                if let Some(nv) = wr.var_val {
                    map.insert("var".to_owned(), serde_json::json!(nv));
                }
                let mut r = Receipt::ok("lt", Some(serde_json::Value::Object(map)));
                r.lock_wait_ms = lock_wait_ms;
                r.modal_alerts = s.modal_alerts;
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            }
            Some(wr) => {
                let mut r = Receipt::err(
                    Some("lt"),
                    6,
                    wr.error.as_deref().unwrap_or("com_error"),
                    "execute",
                    wr.detail
                        .unwrap_or_else(|| "LabTalk call failed".to_owned()),
                    "check LabTalk expression",
                );
                r.lock_wait_ms = lock_wait_ms;
                r.modal_alerts = s.modal_alerts;
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            }
            None => {
                let mut r = Receipt::err(
                    Some("lt"),
                    6,
                    "com_error",
                    "execute",
                    "empty worker response",
                    "retry",
                );
                r.lock_wait_ms = lock_wait_ms;
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            }
        },
        Err(msg) => {
            let mut r = Receipt::err(Some("lt"), 6, "com_error", "execute", msg, "retry");
            r.lock_wait_ms = lock_wait_ms;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            r
        }
    }
}

fn handle_audit(
    png: PathBuf,
    svg: Option<PathBuf>,
    pdf: Option<PathBuf>,
    width_mm: f64,
    expect_layers: Option<usize>,
) -> Receipt {
    let started = Instant::now();
    let png_bytes = match fs::read(&png) {
        Ok(b) => b,
        Err(e) => {
            let mut r = Receipt::err(
                Some("audit"),
                9,
                "missing_artifact",
                "admit",
                format!("cannot read PNG '{}': {e}", png.display()),
                "verify --png path exists",
            );
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };
    let svg_bytes = match svg {
        Some(p) => match fs::read(&p) {
            Ok(b) => Some(b),
            Err(e) => {
                let mut r = Receipt::err(
                    Some("audit"),
                    9,
                    "missing_artifact",
                    "admit",
                    format!("cannot read SVG '{}': {e}", p.display()),
                    "verify --svg path exists",
                );
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                return r;
            }
        },
        None => None,
    };
    let pdf_bytes = match pdf {
        Some(p) => match fs::read(&p) {
            Ok(b) => Some(b),
            Err(e) => {
                let mut r = Receipt::err(
                    Some("audit"),
                    9,
                    "missing_artifact",
                    "admit",
                    format!("cannot read PDF '{}': {e}", p.display()),
                    "verify --pdf path exists",
                );
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                return r;
            }
        },
        None => None,
    };

    match audit::run_audit(
        &png_bytes,
        svg_bytes.as_deref(),
        pdf_bytes.as_deref(),
        "diag1",
        width_mm,
        expect_layers,
        None,
    ) {
        Ok(env) => {
            if env.status == "fail" || env.status == "incomplete" {
                let err_code = if env.status == "fail" {
                    "audit_failed"
                } else {
                    "audit_incomplete"
                };
                let mut r = Receipt::err(
                    Some("audit"),
                    10,
                    err_code,
                    "audit",
                    format!(
                        "audit status is '{}'; inspect audit.report.issues",
                        env.status
                    ),
                    "resolve hard-gate issues and re-export",
                );
                r.audit = Some(env);
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            } else {
                let mut r = Receipt::ok("audit", None);
                r.audit = Some(env);
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r
            }
        }
        Err(msg) => {
            let mut r = Receipt::err(
                Some("audit"),
                10,
                "audit_error",
                "audit",
                msg,
                "verify PNG/SVG/PDF file integrity",
            );
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            r
        }
    }
}
