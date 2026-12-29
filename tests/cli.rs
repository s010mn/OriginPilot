use serde_json::Value;
use std::process::Command;

fn call(args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_origin2027"))
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(code), "{text}");
    assert_eq!(text.lines().count(), 1);
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["exit_code"], code);
    assert_eq!(json["ok"], code == 0);
    json
}

#[test]
fn maps_named_series_without_starting_origin() {
    let r = call(
        &[
            "plot",
            "examples/demo.csv",
            "--x",
            "time",
            "--y",
            "response",
            "reference",
            "--xlabel",
            "时间 (s)",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(r["result"]["plot"]["rows"], 9);
    assert_eq!(r["result"]["plot"]["xlabel"], "时间 (s)");
    assert_eq!(
        r["result"]["plot"]["y"],
        serde_json::json!(["response", "reference"])
    );
    assert_eq!(r["artifacts"], serde_json::json!([]));
}

#[test]
fn explains_missing_columns() {
    let r = call(
        &["plot", "examples/demo.csv", "--y", "absent", "--dry-run"],
        2,
    );
    assert_eq!(r["error"], "unknown_column");
    assert!(r["hint"].is_string());
}

#[test]
fn rejects_invalid_names_before_com() {
    for stem in [
        "..",
        r"..\outside",
        "CON",
        "Lpt3.txt",
        "trailing.",
        "a/b",
        "x%H",
        "a:b",
        "prn ",
    ] {
        assert_eq!(
            call(
                &[
                    "plot",
                    "examples/demo.csv",
                    "--dry-run",
                    "--base-name",
                    stem
                ],
                2
            )["error"],
            "usage"
        );
    }
}

#[test]
fn rejects_silent_overwrites() {
    let dir = std::env::temp_dir().join(format!("originpilot_test_{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let existing = dir.join("figure.png");
    std::fs::write(&existing, b"original").unwrap();
    let result = call(
        &[
            "plot",
            "examples/demo.csv",
            "--out-dir",
            dir.to_str().unwrap(),
        ],
        9,
    );
    assert_eq!(result["error"], "output_exists");
    assert_eq!(std::fs::read(&existing).unwrap(), b"original");
    std::fs::remove_file(existing).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn desktop_query_rejects_mutations() {
    for (option, value) in [
        ("--exec", "doc -s;"),
        ("--exec", "type -a; run -pyf x;"),
        ("--get-var", "@V;doc -s;"),
    ] {
        assert_eq!(call(&["lt", option, value], 3)["error"], "forbidden_lt");
    }
}

#[test]
fn inspect_requires_an_opju() {
    assert_eq!(
        call(&["inspect", "examples/demo.csv"], 2)["error"],
        "invalid_project"
    );
}

#[test]
fn malformed_audit_does_not_pass() {
    for more in [
        vec![],
        vec!["--width-mm", "NaN"],
        vec!["--expect-layers", "1"],
    ] {
        let mut args = vec!["audit", "--png", "examples/demo.csv"];
        args.extend(more);
        assert_eq!(call(&args, 10)["error"], "audit_error");
    }
}

#[test]
fn docs_and_argument_errors_are_machine_readable() {
    assert!(
        call(&["doc", "--topic", "export"], 0)["result"]["text"]
            .as_str()
            .unwrap()
            .contains("expGraph")
    );
    assert_eq!(call(&["plot", "--missing-argument"], 2)["error"], "usage");
}
