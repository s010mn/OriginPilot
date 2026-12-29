//! Exercise the public, offline planning path. Never hand a synthetic project to Origin.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn dry(dir: &Path, args: &[&str], error: Option<&str>) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_origin2027"))
        .current_dir(dir)
        .arg(args[0])
        .args(["--dry-run", "--out-dir", "unused"])
        .args(&args[1..])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let code = if error.is_some() { 2 } else { 0 };
    assert_eq!(output.status.code(), Some(code), "{args:?}: {text}");
    let r: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(r["exit_code"], code);
    assert_eq!(r["error"].as_str(), error, "{text}");
    assert_eq!(r["ok"], error.is_none());
    assert_eq!(r["artifacts"], json!([]));
    assert!(!dir.join("unused").exists());
    if error != Some("usage") {
        assert_eq!(r["command"], args[0]);
    }
    if error.is_none() {
        assert_eq!(r["result"]["dry_run"], true);
    }
    r
}

#[test]
fn calibrate_resolves_numeric_headers_before_indices_and_keeps_ols_unweighted() {
    let dir = tempfile::tempdir().unwrap();
    let csv = "\u{feff}标记,剂量,1,误差甲,乙,误差乙\r\nA,-1,1,0.1,4,2\r\nB,0,0,7,3,2\r\nC,1,5,0.2,2,2\r\n";
    fs::write(dir.path().join("标定.csv"), csv).unwrap();
    let args = [
        "calibrate",
        "标定.csv",
        "--x",
        "剂量",
        "--y",
        "1",
        "4",
        "--residual-label",
        "实测减拟合",
    ];
    let plain = dry(dir.path(), &args, None);
    let paired = dry(
        dir.path(),
        &[&args[..], &["--yerr", "3", "误差乙"]].concat(),
        None,
    );
    let plan = &paired["result"]["calibration"];
    assert_eq!(plan["rows"], 3);
    assert_eq!(plan["xlabel"], "剂量");
    assert_eq!(plan["y"], json!(["1", "乙"]));
    assert_eq!(plan["yerr"], json!(["误差甲", "误差乙"]));
    assert_eq!(plan["residual_label"], "实测减拟合");
    let fits = &plan["fits"];
    assert_eq!(*fits, plain["result"]["calibration"]["fits"]);
    assert_eq!(fits[0]["series"], "1");
    assert_eq!(fits[0]["slope"], 2.0);
    assert_eq!(fits[0]["intercept"], 2.0);
    assert!((fits[0]["r_squared"].as_f64().unwrap() - 4.0 / 7.0).abs() < 1e-12);
    assert_eq!(fits[0]["rmse"], 2_f64.sqrt());
    assert_eq!(fits[1]["series"], "乙");
    assert_eq!(fits[1]["slope"], -1.0);
    assert_eq!(fits[1]["rmse"], 0.0);
    for (csv, error) in [
        ("x,y,y\n0,1,1\n1,2,2\n2,3,3", "invalid_header"),
        ("x,y\n0,1\n1,2\n2,inf", "invalid_number"),
    ] {
        fs::write(dir.path().join("标定.csv"), csv).unwrap();
        dry(
            dir.path(),
            &["calibrate", "标定.csv", "--y", "y"],
            Some(error),
        );
    }
}

#[test]
fn plot_and_batch_keep_error_order_and_report_original_cells() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("sample.csv");
    let manifest = dir.path().join("jobs.json");
    let csv = "x,ua,a,b,ub\n0,1,4,6,1\n1,2,5,7,0.5\n";
    fs::write(&data, csv).unwrap();
    let plot = [
        "plot",
        "sample.csv",
        "--kind",
        "line-symbol",
        "--y",
        "b",
        "a",
        "--yerr",
        "ub",
        "ua",
    ];
    let batch = ["batch", "jobs.json"];
    let mut spec = json!({"jobs":[{"name":"paired", "csv":"sample.csv", "kind":"line-symbol",
                                  "y":["b","a"],"yerr":["ub","ua"]}]});
    fs::write(&manifest, spec.to_string()).unwrap();
    let via_plot = dry(dir.path(), &plot, None);
    let via_batch = dry(dir.path(), &batch, None);
    let plan = &via_plot["result"]["plot"];
    assert_eq!(plan["yerr"], json!(["ub", "ua"]));
    assert_eq!(plan["y"], json!(["b", "a"]));
    assert_eq!(*plan, via_batch["result"]["jobs"][0]["plot"]);
    dry(dir.path(), &plot[..9], Some("invalid_yerr"));
    spec["jobs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"short", "csv":"sample.csv",
                                       "kind":"scatter", "y":["a","b"],"yerr":["ua"]}));
    fs::write(&manifest, spec.to_string()).unwrap();
    for bad in ["0", "-0.1"] {
        fs::write(&data, csv.replace("0.5", bad)).unwrap();
        let r = dry(dir.path(), &plot, Some("invalid_yerr"));
        let b = dry(dir.path(), &batch, Some("invalid_manifest"));
        let issues = &b["result"]["issues"];
        assert_eq!(issues.as_array().unwrap().len(), 2);
        assert_eq!(issues[0]["error"], "invalid_yerr");
        assert_eq!(issues[0]["detail"], r["detail"]);
        assert_eq!(r["detail"]["line"], 3);
        assert_eq!(r["detail"]["column"], 5);
        assert_eq!(issues[1]["name"], "short");
        assert_eq!(issues[1]["error"], "invalid_yerr");
    }
}

#[test]
fn revise_checks_only_the_local_header_and_hashes_the_complete_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("源.OPJU");
    let args = [
        "revise", "源.OPJU", "--layer", "1", "--xlim", "-2", "0", "--plot", "1", "--color",
        "#1b2AC0",
    ];
    let mut bytes = [0u8; 64];
    fs::write(&path, bytes).unwrap();
    dry(dir.path(), &args, Some("invalid_revision"));
    bytes[..6].copy_from_slice(b"CPYUA ");
    fs::write(&path, &bytes[..63]).unwrap();
    dry(dir.path(), &args, Some("invalid_revision"));
    bytes[63] = 42;
    fs::write(&path, bytes).unwrap();
    let r = dry(dir.path(), &args, None);
    let change = &r["result"]["change"];
    assert_eq!(
        change["source_sha256"],
        format!("{:x}", Sha256::digest(bytes))
    );
    assert_eq!(change["layer"], 1);
    assert_eq!(change["xlim"], json!([-2.0, 0.0]));
    assert_eq!(change["plot"], 1);
    assert_eq!(change["color"], "#1b2AC0");
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn revise_rejects_no_op_bad_limits_and_unpaired_plot_edits() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.opju"),
        format!("CPYUA {}", " ".repeat(58)),
    )
    .unwrap();
    let cases: &[(&[&str], &str)] = &[
        (&[], "invalid_revision"),
        (&["--ylim", "2", "2"], "invalid_revision"),
        (&["--xlim", "0", "-1"], "invalid_revision"),
        (&["--ylim", "0", "inf"], "invalid_revision"),
        (&["--plot", "1", "--color", "#12345G"], "invalid_revision"),
        (&["--plot", "1"], "usage"),
        (&["--color", "#112233"], "usage"),
        (&["--plot", "0", "--color", "#112233"], "usage"),
    ];
    for &(options, error) in cases {
        let base = ["revise", "a.opju", "--layer", "1"];
        dry(dir.path(), &[&base[..], options].concat(), Some(error));
    }
    dry(
        dir.path(),
        &["revise", "a.opju", "--layer", "0", "--xlabel", "x"],
        Some("usage"),
    );
}
