use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn cli(dir: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_origin2027"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(code), "{text}");
    assert_eq!(text.lines().count(), 1);
    let receipt: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(receipt["ok"], code == 0);
    assert_eq!(receipt["exit_code"], code);
    receipt
}

#[test]
fn resolves_inputs_next_to_manifest_and_preserves_peaks() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("配置 文件");
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("波形.csv"),
        "t,y\n0,0\n1,0\n2,0\n3,12\n4,0\n5,0\n6,0\n",
    )
    .unwrap();
    let spec = json!({"jobs":[{"name":"完整","csv":"波形.csv"},{"name":"简图","csv":"波形.csv","max_y_error":0.1}]});
    fs::write(dir.join("fig.json"), format!("\u{feff}{spec}")).unwrap();
    let r = cli(
        tmp.path(),
        &[
            "batch",
            "配置 文件/fig.json",
            "--out-dir",
            "out",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(r["command"], "batch");
    assert!(r["result"]["dry_run"].as_bool().unwrap());
    let jobs = &r["result"]["jobs"];
    assert_eq!(jobs[0]["plot"]["rows"], 7);
    assert_eq!(jobs[0]["plot"]["display"], Value::Null);
    assert_eq!(jobs[1]["plot"]["display"]["rows"], 5);
    assert_eq!(
        jobs[1]["plot"]["display"]["measured_y_errors"],
        json!([0.0])
    );
    assert!(!tmp.path().join("out").exists());
}

#[test]
fn rejects_unknown_fields_and_lists_bad_jobs_before_any_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("plan.json");
    let cmd = &["batch", "plan.json", "--out-dir", "out", "--dry-run"];
    for spec in [
        json!({"jobs":[]}),
        json!({"jobs":[{"name":"a","csv":"a.csv","ys":["y"]}]}),
        json!({"jobs":[{"name":"a","csv":"a.csv","source":"arbitrary script"}]}),
        json!({"jobs":[{"name":"a","csv":"a.csv","dry_run":true}]}),
    ] {
        fs::write(&path, spec.to_string()).unwrap();
        let r = cli(tmp.path(), cmd, 2);
        assert_eq!(r["error"], "invalid_manifest");
        assert!(r["result"].is_null());
    }
    let spec = json!({"jobs":[{"name":"ok","csv":"ok.csv"},{"name":"OK","csv":"ok.csv"},
        {"name":"../x","csv":"ok.csv"},{"name":"bad","csv":"unknown.csv"},{"name":"fault","csv":"ok.csv","y":["bad"]}]});
    fs::write(tmp.path().join("ok.csv"), "a,b\n0,0\n1,2\n").unwrap();
    fs::write(path, spec.to_string()).unwrap();
    let r = cli(tmp.path(), &cmd[..4], 2);
    let issues = r["result"]["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 4);
    assert_eq!(issues[2]["error"], "csv_open");
    assert_eq!(issues[3]["error"], "unknown_column");
    assert!(!tmp.path().join("out").exists());
}

#[test]
fn reuse_never_repairs_or_replaces_a_partial_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("out");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("a.png"), b"original").unwrap();
    fs::write(dir.join("batch.originpilot.json"), b"{").unwrap();
    fs::write(tmp.path().join("a.csv"), "a,b\n0,0\n1,2\n").unwrap();
    fs::write(
        tmp.path().join("plan.json"),
        r#"{"jobs":[{"name":"a","csv":"a.csv"}]}"#,
    )
    .unwrap();
    let cmd = &["batch", "plan.json", "--out-dir", "out", "--reuse"];
    assert_eq!(cli(tmp.path(), cmd, 9)["error"], "reuse_mismatch");
    assert_eq!(cli(tmp.path(), &cmd[..4], 9)["error"], "output_exists");
    assert_eq!(fs::read(dir.join("a.png")).unwrap(), b"original");
}

#[test]
fn only_simplifies_explicitly_requested_continuous_series() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("a.csv"), "x,y\n1,0\n2,4\n3,0\n").unwrap();
    for opts in [
        vec!["--kind", "scatter"],
        vec!["--kind", "line-symbol"],
        vec!["--kind", "column"],
    ] {
        let mut cmd = vec!["plot", "a.csv", "--dry-run", "--max-y-error", "0.1"];
        cmd.extend(opts);
        assert_eq!(cli(tmp.path(), &cmd, 2)["error"], "invalid_envelope");
    }
    for err in ["0", "NaN", "inf"] {
        assert_eq!(
            cli(
                tmp.path(),
                &["plot", "a.csv", "--dry-run", "--max-y-error", err],
                2
            )["error"],
            "invalid_envelope"
        );
    }
    fs::write(tmp.path().join("a.csv"), "x,y\n2,0\n2,4\n3,0\n").unwrap();
    assert_eq!(
        cli(
            tmp.path(),
            &["plot", "a.csv", "--dry-run", "--max-y-error", "1"],
            2
        )["error"],
        "invalid_envelope"
    );
    cli(tmp.path(), &["plot", "a.csv", "--dry-run"], 0);
}

#[test]
fn scan_returns_all_files_even_when_one_is_damaged() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let r = cli(
        dir,
        &[
            "scan",
            "docs/demo.png",
            "examples/demo.csv",
            "benchmarks/png/09-white.png",
            "docs/comparison.png",
        ],
        10,
    );
    assert_eq!(
        r["result"]["counts"],
        json!({"blank":1,"error":1,"ok":2,"review":0})
    );
    let files = &r["result"]["files"];
    assert_eq!(files[0]["pixels"], 2400 * 1701);
    assert_eq!(files[1]["status"], "error");
    assert_eq!(files[2]["status"], "blank");
    assert_eq!(files[3]["file"], "docs/comparison.png");
    let r = cli(dir, &["scan", "docs/demo.png"], 0);
    assert_eq!(r["result"]["files"][0], files[0]);
}

#[test]
fn stream_recovers_after_malformed_and_oversized_batches() {
    use std::{io::Write, process::Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_origin2027"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["scan", "--jsonl"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(&vec![b'x'; 1024 * 1024 + 1]).unwrap();
    stdin
        .write_all(b"\n[]\n[\xff]\n[\"missing.png\"]\r\n[\"docs/demo.png\"]")
        .unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let lines: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(lines.len(), 5);
    assert!(lines[..3].iter().all(|r| r["exit_code"] == 2));
    assert_eq!(lines[3]["exit_code"], 10);
    assert_eq!(lines[4]["exit_code"], 0);
    assert_eq!(lines[4]["result"]["files"][0]["width"], 2400);
}

#[test]
fn engine_is_explicit_and_batch_is_bounded() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = json!({"jobs":vec![json!({"name":"a","csv":"demo.csv"});257]});
    fs::write(tmp.path().join("batch.json"), spec.to_string()).unwrap();
    for engine in ["originpro", "auto", "pyorigin"] {
        let r = cli(
            tmp.path(),
            &[
                "batch",
                "batch.json",
                "--out-dir",
                "out",
                "--engine",
                engine,
                "--dry-run",
            ],
            2,
        );
        assert_eq!(r["error"], "invalid_manifest");
        assert!(r["detail"]["message"].as_str().unwrap().contains("256"));
    }
    cli(tmp.path(), &["doctor", "--engine", "unsafe"], 2);
    assert!(!tmp.path().join("out").exists());
}

#[test]
fn batch_supports_per_job_style_and_cli_override() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("a.csv"), "x,y\n0,1\n1,2\n").unwrap();
    let spec = json!({
        "jobs": [
            {"name": "default_pub", "csv": "a.csv"},
            {"name": "explicit_classic", "csv": "a.csv", "style": "classic"}
        ]
    });
    fs::write(tmp.path().join("mix.json"), spec.to_string()).unwrap();
    let mixed = cli(
        tmp.path(),
        &["batch", "mix.json", "--out-dir", "out", "--dry-run"],
        0,
    );
    assert_eq!(mixed["result"]["jobs"][0]["plot"]["style"], "publication");
    assert_eq!(mixed["result"]["jobs"][1]["plot"]["style"], "classic");

    let forced = cli(
        tmp.path(),
        &[
            "batch",
            "mix.json",
            "--out-dir",
            "out",
            "--style",
            "classic",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(forced["result"]["jobs"][0]["plot"]["style"], "classic");
    assert_eq!(forced["result"]["jobs"][1]["plot"]["style"], "classic");
}
