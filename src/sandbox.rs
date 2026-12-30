use crate::{
    audit,
    com::{self, WorkerRequest},
    gate,
    types::{ArtifactEntry, Receipt, WindowCounts},
    watch,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub const API_DOC: &str = include_str!("../assets/origin2027-doc.txt");

const BANNED_MODULES: &[&str] = &[
    "matplotlib",
    "pylab",
    "mpl_toolkits",
    "seaborn",
    "plotly",
    "bokeh",
    "altair",
    "pil",
    "pillow",
    "cairo",
    "pycairo",
    "reportlab",
    "fitz",
    "pymupdf",
    "cv2",
    "skimage",
    "win32com",
    "comtypes",
    "pythoncom",
    "subprocess",
    "ctypes",
    "pyautogui",
    "pywinauto",
    "playwright",
    "selenium",
    "shutil",
    "importlib",
    "runpy",
    "code",
    "pty",
    "urllib",
    "http",
    "requests",
    "httpx",
    "socket",
];

pub fn get_doc_text(topic: Option<&str>) -> Result<String, String> {
    let Some(topic) = topic else {
        return Ok(API_DOC.to_owned());
    };
    let needle = format!("[{}]", topic.trim().to_ascii_lowercase());
    let mut collecting = false;
    let mut lines = Vec::new();
    for line in API_DOC.lines() {
        if line.starts_with('[') && line.ends_with(']') {
            if collecting {
                break;
            }
            if line.eq_ignore_ascii_case(&needle) {
                collecting = true;
                lines.push(line);
            }
        } else if collecting {
            lines.push(line);
        }
    }
    if lines.is_empty() {
        return Err(format!(
            "unknown doc topic '{topic}'; valid topics: plots, symbols, layers, text, objects, export, project"
        ));
    }
    Ok(lines.join("\n").trim_end().to_owned())
}

pub fn validate_safe_labtalk(expr: &str) -> Result<(), String> {
    match expr.trim().to_ascii_lowercase().as_str() {
        "type -a;" | "type -a %h;" => Ok(()),
        _ => Err("Only type -a; and type -a %H; are supported for desktop diagnostics".into()),
    }
}

pub fn fast_precheck_python(src: &str) -> Result<(), (u64, String)> {
    let mut in_triple: Option<char> = None;
    for (idx, raw_line) in src.lines().enumerate() {
        let lineno = (idx + 1) as u64;
        let code = strip_line_strings_and_comments(raw_line, &mut in_triple);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        for stmt in trimmed.split(';') {
            let s = stmt.trim();
            if let Some(rest) = s.strip_prefix("import ") {
                for part in rest.split(',') {
                    let mod_name = part
                        .trim()
                        .split_ascii_whitespace()
                        .next()
                        .unwrap_or("")
                        .split('.')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if BANNED_MODULES.contains(&mod_name.as_str()) {
                        return Err((lineno, format!("forbidden import '{mod_name}'")));
                    }
                }
            } else if let Some(rest) = s.strip_prefix("from ") {
                let mod_name = rest
                    .trim()
                    .split_ascii_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_start_matches('.')
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if BANNED_MODULES.contains(&mod_name.as_str()) {
                    return Err((lineno, format!("forbidden from-import '{mod_name}'")));
                }
            }
            for call in ["__import__(", "eval(", "exec(", "compile("] {
                if has_bare_call(s, call) {
                    return Err((lineno, format!("forbidden dynamic call '{call}'")));
                }
            }
        }
    }
    Ok(())
}

fn has_bare_call(stmt: &str, call: &str) -> bool {
    let bytes = stmt.as_bytes();
    let mut start = 0;
    while let Some(pos) = stmt[start..].find(call) {
        let abs = start + pos;
        let ok_prefix = abs == 0
            || !matches!(
                bytes[abs - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.'
            );
        if ok_prefix {
            return true;
        }
        start = abs + call.len();
    }
    false
}

fn strip_line_strings_and_comments(line: &str, in_triple: &mut Option<char>) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        if let Some(tq) = *in_triple {
            if i + 2 < chars.len() && chars[i] == tq && chars[i + 1] == tq && chars[i + 2] == tq {
                *in_triple = None;
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '#' {
            break;
        }
        if c == '\'' || c == '"' {
            if i + 2 < chars.len() && chars[i + 1] == c && chars[i + 2] == c {
                *in_triple = Some(c);
                i += 3;
                continue;
            }
            quote = Some(c);
            out.push(' ');
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn make_run_id(script_sha: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(script_sha.as_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(now_unix_ms().to_le_bytes());
    let digest = hasher.finalize();
    hex_lower(&digest[..16])
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_lower(&hasher.finalize())
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[derive(Debug, serde::Serialize, Deserialize)]
struct SheetInfo {
    book: String,
    sheet: String,
    rows: usize,
    columns: usize,
}

#[derive(Debug, Deserialize)]
struct WrapperReceipt {
    run_id: String,
    ok: bool,
    error_code: Option<String>,
    error_message: Option<String>,
    line: Option<u64>,
    column: Option<u64>,
    traceback: Option<String>,
    graph: Option<String>,
    windows_before: Option<u32>,
    windows_clean: Option<u32>,
    windows_after: Option<u32>,
    reopened: Option<u32>,
    pid: u32,
    python: Option<String>,
    origin_version: Option<f64>,
    engine: Option<String>,
    compatibility: Option<String>,
    plot_counts: Option<Vec<usize>>,
    graphs: Option<serde_json::Value>,
    verification: Option<serde_json::Value>,
    sheets: Option<Vec<SheetInfo>>,
    verified_rows: Option<usize>,
    verified_display_rows: Option<usize>,
    base_name: Option<String>,
    #[serde(default)]
    items: Vec<WrapperReceipt>,
    #[serde(default)]
    layer_frames_pct: Vec<[f64; 5]>,
}

const RUNNER: &str = concat!(
    include_str!("../assets/legacy.py"),
    "\n",
    include_str!("../assets/intervals.py"),
    "\n",
    include_str!("../assets/figures.py"),
    "\n",
    include_str!("../assets/runner.py")
);

pub fn runner_hash() -> String {
    sha256_hex(RUNNER.as_bytes())
}

fn build_wrapper_python(job_json_path: &Path) -> String {
    RUNNER
        .replace(
            "__MODULES__",
            &serde_json::to_string(BANNED_MODULES).unwrap(),
        )
        .replace(
            "__JOB_JSON__",
            &serde_json::to_string(&job_json_path.to_string_lossy()).unwrap(),
        )
}

pub enum Source {
    File(PathBuf),
    Inline(String, bool),
    Figure(String, bool),
    Batch(Vec<crate::batch::Task>),
    Probe(Option<PathBuf>, Option<u32>),
}

pub fn probe(
    project: Option<PathBuf>,
    timeout: u64,
    engine: crate::Engine,
    rows: Option<u32>,
) -> Receipt {
    let name = if project.is_some() {
        "inspect"
    } else {
        "doctor"
    };
    let mut r = render(
        Source::Probe(project, rows),
        &crate::Output {
            engine,
            out_dir: std::env::temp_dir(),
            base_name: "probe".into(),
            timeout,
            lock_timeout: 30,
            audit: false,
            width_mm: 140.0,
            expect_layers: None,
        },
        false,
    );
    r.command = Some(name.into());
    r
}

const MAX_WRAPPER_RECEIPT_BYTES: usize = 16 * 1024 * 1024;

fn read_capped(path: &Path, limit: usize) -> std::io::Result<Option<String>> {
    use std::io::Read;

    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Ok(None);
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn read_wrapper_receipt(path: &Path) -> std::io::Result<Option<String>> {
    read_capped(path, MAX_WRAPPER_RECEIPT_BYTES)
}

pub fn render(source: Source, output: &crate::Output, allow_partial: bool) -> Receipt {
    let started = Instant::now();
    if let Err(r) = output.validate() {
        return *r;
    }
    let base_name = &output.base_name;
    let out_dir = &output.out_dir;
    let timeout_sec = output.timeout;
    let lock_timeout_sec = output.lock_timeout;
    let expect_layers = output.expect_layers;
    let do_audit = output.audit || expect_layers.is_some();
    let width_mm = output.width_mm;
    let probe = matches!(source, Source::Probe(..));
    let sample_rows = match &source {
        Source::Probe(_, rows) => *rows,
        _ => None,
    };
    let project = match &source {
        Source::Probe(Some(path), _) => match path.canonicalize() {
            Ok(abs)
                if abs.is_file()
                    && abs
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("opju")) =>
            {
                Some(strip_win_verbatim(abs))
            }
            _ => {
                return Receipt::err(
                    Some("inspect"),
                    2,
                    "invalid_project",
                    "admit",
                    "Expected an existing .opju file",
                    "Pass the path to a trusted Origin project",
                );
            }
        },
        _ => None,
    };
    let reuse = matches!(source, Source::Inline(_, true) | Source::Figure(_, true));
    let mut batch = Vec::new();
    let (script_clean, script_bytes) = match source {
        Source::Batch(jobs) => {
            batch = jobs;
            (PathBuf::from("<batch>"), Vec::new())
        }
        Source::Probe(..) => (PathBuf::from("<doctor>"), Vec::new()),
        Source::Figure(src, _) => (PathBuf::from("<figure>"), src.into_bytes()),
        Source::Inline(src, _) => (PathBuf::from("<plot>"), src.into_bytes()),
        Source::File(path) => match fs::canonicalize(&path)
            .and_then(|abs| fs::read(&abs).map(|bytes| (strip_win_verbatim(abs), bytes)))
        {
            Ok(pair) => pair,
            Err(e) => {
                return Receipt::err(
                    Some("run-py"),
                    11,
                    "io_error",
                    "admit",
                    format!("Cannot read {}: {e}", path.display()),
                    "Check --script-file",
                );
            }
        },
    };
    let script_text = match std::str::from_utf8(&script_bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}'),
        Err(_) => {
            let mut r = Receipt::err(
                Some("run-py"),
                2,
                "invalid_utf8",
                "admit",
                "script file is not valid UTF-8",
                "save script as UTF-8",
            );
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };

    if let Err((line, msg)) = fast_precheck_python(script_text) {
        let mut r = Receipt::err(
            Some("run-py"),
            3,
            "forbidden_import",
            "scan",
            msg,
            "use OriginPro built-in originpro/LabTalk and Python standard library only",
        );
        if let Some(d) = r.detail.as_mut() {
            d.line = Some(line);
        }
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    if let Err(e) = fs::create_dir_all(out_dir) {
        let mut r = Receipt::err(
            Some("run-py"),
            11,
            "io_error",
            "admit",
            format!("cannot create --out-dir '{}': {e}", out_dir.display()),
            "check output directory path",
        );
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }
    let out_abs =
        strip_win_verbatim(fs::canonicalize(out_dir).unwrap_or_else(|_| out_dir.to_path_buf()));
    let guard = match gate::acquire(lock_timeout_sec) {
        Ok(g) => g,
        Err(le) => {
            let mut r = Receipt::err(
                Some("run-py"),
                4,
                le.code,
                "lock",
                format!(
                    "mutex wait failed after {} ms (win32={})",
                    le.wait_ms, le.win32_err
                ),
                "retry or increase --lock-timeout",
            );
            r.lock_wait_ms = le.wait_ms;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };
    let lock_wait_ms = guard.wait_ms;

    let script_sha = sha256_hex(&script_bytes);
    let cache_file = out_abs.join(format!("{base_name}.originpilot.json"));
    let key = sha256_hex(
        format!(
            "{}:{}:{:?}:{script_sha}:{do_audit}:{width_mm}:{expect_layers:?}",
            env!("CARGO_PKG_VERSION"),
            runner_hash(),
            output.engine
        )
        .as_bytes(),
    );
    if reuse && cache_file.try_exists().unwrap_or(true) {
        return match replay(&cache_file, &out_abs, base_name, &key) {
            Some(mut r) => {
                r.elapsed_ms = started.elapsed().as_millis() as u64;
                r.lock_wait_ms = lock_wait_ms;
                r
            }
            None => Receipt::err(
                Some("plot"),
                9,
                "reuse_mismatch",
                "verify",
                "Request or files no longer match the saved receipt",
                "Choose a fresh --base-name. Existing files were left untouched.",
            ),
        };
    }
    if !probe {
        for ext in ["opju", "png", "pdf", "svg", "originpilot.json"] {
            let file = out_abs.join(format!("{base_name}.{ext}"));
            if !matches!(fs::symlink_metadata(&file),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Receipt::err(
                    Some("run-py"),
                    9,
                    "output_exists",
                    "admit",
                    format!("Destination exists or is inaccessible: {}", file.display()),
                    "Choose a new --base-name or --out-dir",
                );
            }
        }
    }
    if !probe && out_abs.to_string_lossy().contains(['%', '$']) {
        return Receipt::err(
            Some("run-py"),
            2,
            "usage",
            "args",
            "Origin may expand % or $ in export paths",
            "Use another --out-dir",
        );
    }
    let stage = match tempfile::Builder::new()
        .prefix(".originpilot-")
        .tempdir_in(&out_abs)
    {
        Ok(dir) => dir,
        Err(e) => {
            return Receipt::err(
                Some("run-py"),
                11,
                "io_error",
                "admit",
                e.to_string(),
                "Check output directory permissions",
            );
        }
    };
    let run_id = make_run_id(&script_sha);
    let tmp_dir = std::env::temp_dir().join("origin2027_cli");
    if let Err(e) = fs::create_dir_all(&tmp_dir) {
        return Receipt::err(
            Some("run-py"),
            11,
            "io_error",
            "admit",
            e.to_string(),
            "Check TEMP",
        );
    }
    let job_path = tmp_dir.join(format!("_job_{run_id}.json"));
    let wrapper_path = tmp_dir.join(format!("_wrap_{run_id}.py"));
    let receipt_path = tmp_dir.join(format!("_rcpt_{run_id}.json"));

    let job_json = serde_json::json!({
        "run_id": run_id,
        "script_file": script_clean.to_string_lossy(),
        "source":script_text,
        "engine":output.engine,
        "batch":batch,
        "desktop_pids": watch::find_origin_pids(),
        "probe":probe, "sample_rows":sample_rows,
        "project":project,
        "out_dir": stage.path().to_string_lossy(),
        "destination": out_abs.to_string_lossy(),
        "base_name": base_name,
        "receipt_path": receipt_path.to_string_lossy(),
    });
    if let Err(e) = fs::write(&job_path, job_json.to_string().as_bytes()) {
        let mut r = Receipt::err(
            Some("run-py"),
            11,
            "io_error",
            "execute",
            format!("write temp job failed: {e}"),
            "check %TEMP% permissions",
        );
        r.run_id = Some(run_id);
        r.lock_wait_ms = lock_wait_ms;
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }
    let wrapper_src = build_wrapper_python(&job_path);
    if let Err(e) = fs::write(&wrapper_path, wrapper_src.as_bytes()) {
        let _ = fs::remove_file(&job_path);
        let mut r = Receipt::err(
            Some("run-py"),
            11,
            "io_error",
            "execute",
            format!("write temp wrapper failed: {e}"),
            "check %TEMP% permissions",
        );
        r.run_id = Some(run_id);
        r.lock_wait_ms = lock_wait_ms;
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    let started_unix_ms = now_unix_ms();
    let wrapper_slash = wrapper_path.to_string_lossy().replace('\\', "/");
    let sup = com::run_supervised(
        &WorkerRequest::RunWrapper {
            wrapper_path_slash: wrapper_slash,
            receipt_path: receipt_path.clone(),
        },
        Vec::new(),
        timeout_sec,
        "execute",
    );

    let _ = fs::remove_file(&job_path);
    let _ = fs::remove_file(&wrapper_path);
    let owner = com::read_owner(&receipt_path);
    let origin_context = owner
        .as_ref()
        .map(|o| {
            format!(
                " [private Origin PID {}, last phase: {}]",
                o["pid"],
                o["phase"].as_str().unwrap_or("unknown")
            )
        })
        .unwrap_or_default();
    let _ = fs::remove_file(receipt_path.with_extension("owner"));
    let raw_wrapper_receipt = read_wrapper_receipt(&receipt_path);
    let _ = fs::remove_file(&receipt_path);

    let sup = match sup {
        Ok(s) => s,
        Err(msg) => {
            let mut r = Receipt::err(
                Some("run-py"),
                6,
                "com_error",
                "execute",
                msg,
                "retry command",
            );
            r.run_id = Some(run_id);
            r.lock_wait_ms = lock_wait_ms;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };

    if sup.timed_out {
        let mut r = Receipt::err(
            Some("run-py"),
            6,
            "timeout",
            "execute",
            format!(
                "COM worker exceeded {timeout_sec}s timeout; terminated private worker only (Origin64.exe untouched){origin_context}"
            ),
            "A timed-out Origin job can still be running. Inspect processes and use a fresh output name.",
        );
        r.run_id = Some(run_id);
        r.lock_wait_ms = lock_wait_ms;
        r.modal_alerts = sup.modal_alerts;
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    if sup.response.is_none() {
        return Receipt::err(
            Some("run-py"),
            6,
            "worker_error",
            "execute",
            sup.worker_stderr,
            "Run doctor to check Origin",
        );
    }
    if let Some(ref wr) = sup.response
        && !wr.ok
    {
        let mut r = Receipt::err(
            Some("run-py"),
            6,
            wr.error.as_deref().unwrap_or("com_error"),
            "execute",
            wr.detail
                .clone()
                .unwrap_or_else(|| "COM execution error".to_owned())
                + &origin_context,
            "Check whether a private Origin process is still running before retrying. Never terminate a desktop session.",
        );
        r.run_id = Some(run_id);
        r.lock_wait_ms = lock_wait_ms;
        r.modal_alerts = sup.modal_alerts;
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    let receipt_too_large = matches!(&raw_wrapper_receipt, Ok(None));
    let wrec: WrapperReceipt = match raw_wrapper_receipt
        .ok()
        .flatten()
        .as_deref()
        .and_then(|s| serde_json::from_str::<WrapperReceipt>(s).ok())
    {
        Some(w)
            if w.run_id == run_id
                && (!w.ok || owner.as_ref().is_some_and(|record| record["pid"] == w.pid)) =>
        {
            w
        }
        Some(_) => {
            let mut r = Receipt::err(
                Some("run-py"),
                7,
                "receipt_invalid",
                "receipt",
                "wrapper receipt run_id mismatch or missing instance ownership",
                "stale receipt rejected; retry",
            );
            r.run_id = Some(run_id);
            r.lock_wait_ms = lock_wait_ms;
            r.modal_alerts = sup.modal_alerts;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
        None => {
            let (code, message, hint) = if receipt_too_large {
                if sample_rows.is_some() {
                    (
                        "receipt_too_large",
                        "inspect --rows wrapper receipt exceeds 16 MiB",
                        "Reduce --rows and retry",
                    )
                } else {
                    (
                        "receipt_too_large",
                        "Origin Python wrapper receipt exceeds 16 MiB",
                        "Reduce project metadata or verification output size and retry",
                    )
                }
            } else {
                (
                    "receipt_missing",
                    "Origin Python wrapper did not produce a receipt (Origin may have rejected run -pyf or shown a blocking modal)",
                    "Run origin2027 doctor and check the Origin Python installation",
                )
            };
            let mut r = Receipt::err(Some("run-py"), 7, code, "receipt", message, hint);
            r.run_id = Some(run_id);
            r.lock_wait_ms = lock_wait_ms;
            r.modal_alerts = sup.modal_alerts;
            r.elapsed_ms = started.elapsed().as_millis() as u64;
            return r;
        }
    };

    let win_counts = window_counts(&wrec);

    if !wrec.ok {
        let code = wrec.error_code.as_deref().unwrap_or("python_exception");
        let exit_code = match code {
            "forbidden_import" | "forbidden_call" | "forbidden_lt" => 3,
            _ => 7,
        };
        let mut r = Receipt::err(
            Some("run-py"),
            exit_code,
            code,
            "execute",
            wrec.error_message
                .unwrap_or_else(|| "script execution failed".to_owned()),
            match code {
                "engine_unavailable" => {
                    "This operation requires Origin with the originpro Python package. Run doctor --engine originpro."
                }
                "unsupported_style" => {
                    "Explicit publication style requires the originpro backend. Use --style classic or Origin 2021+ with originpro."
                }
                "target_not_found" => {
                    "Run inspect on the source OPJU and use the exact graph name and one-based layer or plot index."
                }
                "verification_failed" => {
                    "Reopened data or graph settings did not match. No files published. Check the requested operation and the selected graph."
                }
                _ => "Inspect detail.message and origin_python_traceback.",
            },
        );
        if let Some(d) = r.detail.as_mut() {
            d.line = wrec.line;
            d.column = wrec.column;
        }
        r.run_id = Some(run_id);
        r.lock_wait_ms = lock_wait_ms;
        r.modal_alerts = sup.modal_alerts;
        r.origin_python_traceback = wrec.traceback;
        r.windows = Some(win_counts);
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }

    if probe {
        let mut r = Receipt::ok(
            "doctor",
            Some(serde_json::json!({
                "origin_pid":wrec.pid,"origin_version":wrec.origin_version,
                "engine":wrec.engine,"compatibility":wrec.compatibility,"python":wrec.python,"isolated":true,"graphs":wrec.graphs,"samples":wrec.verification,"sheets":wrec.sheets,"plot_counts":wrec.plot_counts
            })),
        );
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        return r;
    }
    let export = Export {
        stage: stage.path(),
        out_abs: &out_abs,
        started_unix_ms,
        output,
        allow_partial,
    };
    let mut receipt = if batch.is_empty() {
        export.finish(wrec, base_name, &script_sha)
    } else {
        export.finish_batch(wrec, &batch)
    };
    receipt.run_id = Some(run_id);
    receipt.lock_wait_ms = lock_wait_ms;
    receipt.modal_alerts = sup.modal_alerts;
    receipt.elapsed_ms = started.elapsed().as_millis() as u64;
    if !receipt.ok {
        return receipt;
    }
    if reuse {
        let data = serde_json::json!({"key":key, "receipt":receipt});
        let saved = fs::write(stage.path().join("cache.json"), data.to_string())
            .and_then(|_| publish_as(stage.path().join("cache.json"), cache_file));
        if let Err(e) = saved {
            let mut r = Receipt::err(
                Some("plot"),
                11,
                "cache_write_failed",
                "publish",
                e.to_string(),
                "Files were exported but cannot be reused automatically. Keep them or use a new name.",
            );
            r.artifacts = receipt.artifacts;
            return r;
        }
    }
    receipt
}

fn window_counts(wrec: &WrapperReceipt) -> WindowCounts {
    WindowCounts {
        limit: 12,
        complete: wrec.windows_after.is_some(),
        before: wrec.windows_before,
        clean: wrec.windows_clean,
        peak_observed: None,
        after: wrec.windows_after,
        reopened: wrec.reopened,
        final_count: wrec.reopened.or(wrec.windows_after),
    }
}
struct Export<'a> {
    stage: &'a Path,
    out_abs: &'a Path,
    output: &'a crate::Output,
    started_unix_ms: u64,
    allow_partial: bool,
}

impl Export<'_> {
    fn finish_batch(&self, wrapper: WrapperReceipt, jobs: &[crate::batch::Task]) -> Receipt {
        let mismatch = || {
            Receipt::err(
                Some("batch"),
                7,
                "receipt_invalid",
                "verify",
                "Batch items do not match the requested data or jobs",
                "No results published. Check the Origin installation.",
            )
        };
        if jobs.len() != wrapper.items.len() {
            return mismatch();
        }
        let mut results = Vec::with_capacity(jobs.len());
        let mut response = Receipt::ok("batch", None);
        for (record, job) in wrapper.items.into_iter().zip(jobs) {
            if !record.ok
                || record.pid != wrapper.pid
                || record.run_id != wrapper.run_id
                || record.base_name.as_ref() != Some(&job.base_name)
                || record.verified_rows.map(|n| n as u64) != job.plot["rows"].as_u64()
                || record.verified_display_rows.map(|n| n as u64)
                    != job.plot["display"]["rows"].as_u64()
            {
                return mismatch();
            }
            let r = self.finish(record, &job.base_name, &job.source_sha256);
            if !r.ok {
                let mut err = r;
                if let Some(d) = err.detail.as_mut() {
                    d.message = format!("{}: {}", job.base_name, d.message);
                }
                err.artifacts.clear();
                return err;
            }
            let data = r.result.unwrap_or_default();
            results.push(serde_json::json!({"name":job.base_name,"plot":job.plot,
                "verified_rows":data["verified_rows"],"verified_display_rows":data["verified_display_rows"],
                "plot_counts":data["plot_counts"], "verification":data["verification"], "audit":r.audit}));
            response.artifacts.extend(r.artifacts);
        }
        response.result = Some(
            serde_json::json!({"origin_pid":wrapper.pid,"origin_version":wrapper.origin_version,"engine":wrapper.engine,"compatibility":wrapper.compatibility,"jobs":results,"replayed":false}),
        );
        response
    }

    fn finish(&self, wrec: WrapperReceipt, base_name: &str, script_sha: &str) -> Receipt {
        let stage = self.stage;
        let out_abs = self.out_abs;
        let allow_partial = self.allow_partial;
        let started_unix_ms = self.started_unix_ms;
        let expect_layers = self.output.expect_layers;
        let width_mm = self.output.width_mm;
        let do_audit = self.output.audit || expect_layers.is_some();
        let win_counts = window_counts(&wrec);
        if wrec.windows_after.is_none() || (wrec.plot_counts.is_some() && wrec.reopened.is_none()) {
            return Receipt::err(
                Some("run-py"),
                8,
                "window_count_unknown",
                "verify",
                "Cannot count Origin windows",
                "Check the project in Origin",
            );
        }

        if let Some(after) = wrec.windows_after.max(wrec.reopened)
            && after > 12
        {
            let mut r = Receipt::err(
                Some("run-py"),
                8,
                "window_limit",
                "verify",
                format!(
                    "Origin project contains {after} windows, exceeding Learning Edition limit of 12"
                ),
                "consolidate data into fewer workbooks/sheets so total windows <= 12",
            );
            r.windows = Some(win_counts);
            return r;
        }

        let expected = [
            ("opju", format!("{base_name}.opju")),
            ("png", format!("{base_name}.png")),
            ("pdf", format!("{base_name}.pdf")),
            ("svg", format!("{base_name}.svg")),
        ];
        let mut verified_entries: Vec<ArtifactEntry> = Vec::new();
        let mut png_bytes: Option<Vec<u8>> = None;
        let mut svg_bytes: Option<Vec<u8>> = None;
        let mut pdf_bytes: Option<Vec<u8>> = None;

        for (kind, fname) in &expected {
            let p = stage.join(fname);
            let meta = match fs::symlink_metadata(&p) {
                Ok(m) if m.is_file() => m,
                _ => {
                    if allow_partial {
                        continue;
                    }
                    let hint = if *kind == "pdf" || *kind == "svg" {
                        "ensure expGraph passes path:= and filename:= separately (never put full path in filename:=)"
                    } else {
                        "verify script writes all 4 outputs (<base_name>.opju/.png/.pdf/.svg) into ORIGIN2027_OUT_DIR"
                    };
                    let mut r = Receipt::err(
                        Some("run-py"),
                        9,
                        "missing_artifact",
                        "verify",
                        format!(
                            "expected output '{}' was not created in '{}'",
                            fname,
                            out_abs.display()
                        ),
                        hint,
                    );
                    r.windows = Some(win_counts);
                    return r;
                }
            };
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            const MTIME_GRANULARITY_SLACK_MS: u64 = 1500;
            if mtime_ms + MTIME_GRANULARITY_SLACK_MS < started_unix_ms {
                let mut r = Receipt::err(
                    Some("run-py"),
                    9,
                    "stale_artifact",
                    "verify",
                    format!(
                        "artifact '{fname}' mtime ({mtime_ms}) is older than run start ({started_unix_ms})"
                    ),
                    "ensure script overwrites target files during this run (overwrite:=replace)",
                );
                r.windows = Some(win_counts);
                return r;
            }
            let bytes = match fs::read(&p) {
                Ok(b) if !b.is_empty() => b,
                _ => {
                    let mut r = Receipt::err(
                        Some("run-py"),
                        9,
                        "format_invalid",
                        "verify",
                        format!("artifact '{fname}' is empty or unreadable"),
                        "verify Origin export succeeded",
                    );
                    r.windows = Some(win_counts);
                    return r;
                }
            };

            if let Err((err_code, msg, hint)) = verify_artifact_magic(kind, &bytes) {
                let mut r = Receipt::err(Some("run-py"), 9, err_code, "verify", msg, hint);
                r.windows = Some(win_counts);
                return r;
            }

            let digest = sha256_hex(&bytes);
            verified_entries.push(ArtifactEntry {
                kind: (*kind).to_owned(),
                file: fname.clone(),
                bytes: bytes.len() as u64,
                sha256: digest,
                last_write_unix_ms: mtime_ms,
            });

            match *kind {
                "png" => png_bytes = Some(bytes),
                "svg" => svg_bytes = Some(bytes),
                "pdf" => pdf_bytes = Some(bytes),
                _ => {}
            }
        }

        if verified_entries.is_empty() || (do_audit && png_bytes.is_none()) {
            return Receipt::err(
                Some("run-py"),
                9,
                "missing_artifact",
                "verify",
                "Expected at least one artifact and a PNG when auditing",
                "Call export_graph(graph) in the script",
            );
        }
        for (i, entry) in verified_entries.iter().enumerate() {
            if let Err(e) = publish(stage, out_abs, &entry.file) {
                let mut r = Receipt::err(
                    Some("run-py"),
                    9,
                    "publish_failed",
                    "publish",
                    format!("Cannot publish {}: {e}", entry.file),
                    "Check the listed files and use a fresh output name. Existing files were not replaced.",
                );
                r.artifacts = verified_entries[..i].to_vec();
                return r;
            }
        }
        let mut audit_env = None;
        let mut audit_failed_code: Option<&'static str> = None;
        if do_audit && let Some(ref png) = png_bytes {
            let native_3d_layers = wrec
                .graphs
                .as_ref()
                .and_then(|v| v.as_array())
                .filter(|g| g.len() == 1)
                .and_then(|g| g[0]["layers"].as_array())
                .filter(|layers| layers.iter().any(|l| l.get("z").is_some()))
                .map(Vec::len);
            match audit::run_audit(
                png,
                svg_bytes.as_deref(),
                pdf_bytes.as_deref(),
                "pre1",
                width_mm,
                expect_layers,
                native_3d_layers,
            ) {
                Ok(env) => {
                    if env.status == "fail" {
                        audit_failed_code = Some("audit_failed");
                    } else if env.status == "incomplete" {
                        audit_failed_code = Some("audit_incomplete");
                    }
                    audit_env = Some(env);
                }
                Err(msg) => {
                    let mut r = Receipt::err(
                        Some("run-py"),
                        10,
                        "audit_error",
                        "audit",
                        msg,
                        "inspect exported PNG/SVG/PDF files",
                    );
                    r.windows = Some(win_counts);
                    r.artifacts = verified_entries;
                    return r;
                }
            }
        }

        let finished_unix_ms = now_unix_ms();

        if let Some(acode) = audit_failed_code {
            let mut r = Receipt::err(
                Some("run-py"),
                10,
                acode,
                "audit",
                format!("preflight audit returned '{acode}'; inspect audit.report.issues"),
                "fix reported hard-gate issues (blank canvas, layer overlap, or missing evidence) and re-run",
            );
            r.windows = Some(win_counts);
            r.artifacts = verified_entries;
            r.audit = audit_env;
            return r;
        }

        let mut receipt = Receipt::ok(
            "run-py",
            Some(serde_json::json!({
                "graph": wrec.graph,
                "graphs": wrec.graphs,
                "verification": wrec.verification,
                "origin_pid":wrec.pid,
                "origin_version":wrec.origin_version,
                "engine":wrec.engine,"compatibility":wrec.compatibility,
                "plot_counts":wrec.plot_counts,
                "out_dir":out_abs,
                "verified_rows":wrec.verified_rows,
                "verified_display_rows":wrec.verified_display_rows,
                "sheets":wrec.sheets,
                "script_sha256": script_sha,
                "started_unix_ms": started_unix_ms,
                "finished_unix_ms": finished_unix_ms,
                "replayed": false,
                "layer_frames_pct": wrec.layer_frames_pct,
            })),
        );
        receipt.windows = Some(win_counts);
        receipt.artifacts = verified_entries;
        receipt.audit = audit_env;
        receipt
    }
}

fn publish(stage: &Path, dest: &Path, file: &str) -> std::io::Result<()> {
    publish_as(stage.join(file), dest.join(file))
}

fn publish_as(from: PathBuf, to: PathBuf) -> std::io::Result<()> {
    tempfile::TempPath::try_from_path(from)?
        .persist_noclobber(to)
        .map_err(|e| e.error)
}

pub(crate) fn files_match(dir: &Path, stem: &str, files: &[ArtifactEntry]) -> bool {
    files.len() == 4
        && files
            .iter()
            .zip(["opju", "png", "pdf", "svg"])
            .all(|(entry, ext)| {
                let name = format!("{stem}.{ext}");
                if entry.file != name || entry.kind != ext || entry.bytes == 0 {
                    return false;
                }
                let path = dir.join(name);
                fs::symlink_metadata(&path)
                    .is_ok_and(|meta| meta.is_file() && meta.len() == entry.bytes)
                    && fs::read(&path).is_ok_and(|bytes| sha256_hex(&bytes) == entry.sha256)
            })
}

fn replay(cache: &Path, dir: &Path, stem: &str, key: &str) -> Option<Receipt> {
    #[derive(Deserialize)]
    struct Cached {
        key: String,
        receipt: Receipt,
    }
    let meta = fs::symlink_metadata(cache).ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    let saved: Cached = serde_json::from_slice(&fs::read(cache).ok()?).ok()?;
    let mut r = saved.receipt;
    if saved.key != key
        || !r.ok
        || r.exit_code != 0
        || r.schema_version != 1
        || r.artifacts.len() != 4
    {
        return None;
    }
    if !files_match(dir, stem, &r.artifacts) {
        return None;
    }
    let result = r.result.as_mut()?.as_object_mut()?;
    result.insert("replayed".into(), true.into());
    result.insert("origin_pid".into(), serde_json::Value::Null);
    result.insert("out_dir".into(), serde_json::json!(dir));
    r.modal_alerts.clear();
    r.windows = None;
    Some(r)
}

fn verify_artifact_magic(
    kind: &str,
    bytes: &[u8],
) -> Result<(), (&'static str, String, &'static str)> {
    match kind {
        "opju" if (bytes.len() < 64 || !bytes.starts_with(b"CPYUA ")) => {
            return Err((
                "format_invalid",
                "OPJU file does not start with valid OriginPro 'CPYUA ' header".to_owned(),
                "save project using op.save(path) inside OriginPro",
            ));
        }
        "png" if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
            return Err((
                "format_invalid",
                "PNG file lacks valid PNG signature".to_owned(),
                "export PNG using gp.save_fig(path, width=...)",
            ));
        }
        "pdf" => {
            if !bytes.starts_with(b"%PDF-") {
                return Err((
                    "format_invalid",
                    "PDF file lacks valid %PDF- header".to_owned(),
                    "export PDF using expGraph type:=pdf path:=... filename:=... overwrite:=replace;",
                ));
            }
            if let Some(mb) = audit::inspect_pdf_mediabox(bytes) {
                let w = (mb[2] - mb[0]).abs();
                let h = (mb[3] - mb[1]).abs();
                if w <= 10.0 || h <= 10.0 {
                    return Err((
                        "export_failed",
                        format!("PDF MediaBox is degenerate ({w:.1} x {h:.1} pt)"),
                        "ensure active graph page is valid and expGraph passes path:= and filename:= separately",
                    ));
                }
            }
        }
        "svg" => {
            let Ok(text) = std::str::from_utf8(bytes) else {
                return Err((
                    "format_invalid",
                    "SVG file is not valid UTF-8".to_owned(),
                    "export SVG using expGraph type:=svg path:=... filename:=... overwrite:=replace;",
                ));
            };
            if !text.contains("<svg") {
                return Err((
                    "format_invalid",
                    "SVG file does not contain <svg root element".to_owned(),
                    "export SVG from OriginPro",
                ));
            }
            if !text.contains("Generated by Origin")
                && !text.contains("http://www.originlab.com/namespaces/olab")
            {
                return Err((
                    "origin_unverified",
                    "SVG file lacks OriginPro provenance marker ('Generated by Origin' / olab namespace)".to_owned(),
                    "SVG must be exported natively by OriginPro via expGraph type:=svg",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

fn strip_win_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_never_replaces_a_late_arrival() {
        let out = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(out.path()).unwrap();
        let file = "图.png";
        fs::write(stage.path().join(file), b"new").unwrap();
        fs::write(out.path().join(file), b"original").unwrap();
        assert!(publish(stage.path(), out.path(), file).is_err());
        assert_eq!(fs::read(out.path().join(file)).unwrap(), b"original");
    }

    #[test]
    fn damaged_cache_never_authorizes_reuse() {
        let out = tempfile::tempdir().unwrap();
        let cache = out.path().join("figure.originpilot.json");
        for data in ["{", "{}", "null", "[]"] {
            fs::write(&cache, data).unwrap();
            assert!(replay(&cache, out.path(), "figure", "test").is_none());
        }
    }

    #[test]
    fn wrapper_receipt_read_enforces_size_cap() {
        let dir = tempfile::tempdir().unwrap();
        let small = dir.path().join("small.json");
        fs::write(&small, "0123456789abcdef").unwrap();
        assert_eq!(
            read_capped(&small, 16).unwrap().as_deref(),
            Some("0123456789abcdef")
        );
        assert_eq!(read_capped(&small, 15).unwrap(), None);
        assert_eq!(
            read_wrapper_receipt(&small).unwrap().as_deref(),
            Some("0123456789abcdef")
        );

        let oversized = dir.path().join("oversized.json");
        let file = fs::File::create(&oversized).unwrap();
        file.set_len((MAX_WRAPPER_RECEIPT_BYTES + 1) as u64)
            .unwrap();
        assert_eq!(read_wrapper_receipt(&oversized).unwrap(), None);
    }
}
