use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn handles_one_hundred_offline_plot_requests() {
    let profiles = [
        ("input.csv", "plot", false, false, None),
        ("实验 数据.csv", "plot", true, false, Some("时间 (s)")),
        (
            "résumé 🪨.csv",
            "quick-csv",
            false,
            true,
            Some("压差 Δp\n(MPa)"),
        ),
        (
            "第二组 (复核).csv",
            "quick-csv",
            true,
            true,
            Some("\"A,B\" \\ μm"),
        ),
        ("03. 压力.csv", "plot", false, true, Some("-压力")),
    ];
    let valid_cases = [
        (
            "default selection and whitespace",
            " x , response , reference \n 0 , -2.5 , 3e-2 \n 1 , +4 , .2 \n",
            &[] as &[&str],
            json!({"rows": 2, "kind": "line", "x": "x", "y": ["response", "reference"], "ylabel": "Value"}),
        ),
        (
            "quoted and reordered headers",
            "时间,\"A,B\",\"读数\"\"1\"\n0,1,2\n1,3,4\n",
            &["--x", "时间", "--y", "读数\"1", "A,B"],
            json!({"rows": 2, "kind": "line", "x": "时间", "y": ["读数\"1", "A,B"], "ylabel": "Value"}),
        ),
        (
            "zero-based indices without headers that look like indices",
            "a,b,c\n0,1,2\n1,3,4\n",
            &["--x", "2", "--y", "0", "1"],
            json!({"rows": 2, "kind": "line", "x": "c", "y": ["a", "b"], "ylabel": "Value"}),
        ),
        (
            "numeric header wins over the index",
            "x,value,0\n0,1,2\n1,3,4\n",
            &["--x", "0", "--y", "x"],
            json!({"rows": 2, "kind": "line", "x": "0", "y": ["x"], "ylabel": "x"}),
        ),
        (
            "unselected text with an embedded line break",
            "notes,x,Δp\n\"line one\nline two\",0,2\n文本,1,4\n",
            &["--x", "x", "--y", "Δp", "--ylabel", "压差 (MPa)"],
            json!({"rows": 2, "kind": "line", "x": "x", "y": ["Δp"], "ylabel": "压差 (MPa)"}),
        ),
        (
            "one-point scatter without a final newline",
            "x,y\n1,2",
            &["--kind", "scatter"],
            json!({"rows": 1, "kind": "scatter", "x": "x", "y": ["y"], "ylabel": "y"}),
        ),
        (
            "line with symbols",
            "x,y\n1,2\n3,4\n",
            &["--kind", "line-symbol"],
            json!({"rows": 2, "kind": "line-symbol", "x": "x", "y": ["y"], "ylabel": "y"}),
        ),
        (
            "one-row column plot with a hyphenated header",
            "x,-压力\n1,2\n",
            &["--kind", "column", "--y=-压力"],
            json!({"rows": 1, "kind": "column", "x": "x", "y": ["-压力"], "ylabel": "-压力"}),
        ),
    ];
    let invalid_cases = [
        (
            "empty file",
            Some(b"" as &[u8]),
            &[] as &[&str],
            "invalid_header",
        ),
        ("header only", Some(b"x,y\n"), &[], "empty_csv"),
        ("one-point line", Some(b"x,y\n1,2\n"), &[], "too_few_rows"),
        (
            "headers collide after trimming",
            Some(b"x, x\n0,1\n"),
            &[],
            "invalid_header",
        ),
        ("blank header", Some(b"x, \n0,1\n"), &[], "invalid_header"),
        (
            "ragged third record",
            Some(b"x,y,z\n1,2,3\n4,5\n"),
            &[],
            "invalid_csv",
        ),
        ("invalid UTF-8", Some(b"x,y\n1,\xff\n"), &[], "invalid_csv"),
        (
            "nonfinite number",
            Some(b"x,y\n1,2\n3,1e400\n"),
            &[],
            "invalid_number",
        ),
        ("missing file", None, &[], "csv_open"),
        (
            "a comma-separated selection is one selector",
            Some(b"x,y,z\n1,2,3\n4,5,6\n"),
            &["--y", "y,z"],
            "unknown_column",
        ),
        (
            "name and index select the same column",
            Some(b"x,y\n1,2\n3,4\n"),
            &["--y", "1", "y"],
            "duplicate_column",
        ),
        (
            "plot type with a space",
            Some(b"x,y\n1,2\n3,4\n"),
            &["--kind", "line symbol"],
            "usage",
        ),
    ];

    for (filename, command, bom, crlf, label) in profiles {
        let plot_receipt = |csv: Option<&[u8]>, options: &[&str], exit_code, context: &str| {
            let workspace = tempfile::tempdir().unwrap();
            if let Some(csv) = csv {
                let mut bytes = Vec::new();
                if bom {
                    bytes.extend_from_slice(b"\xef\xbb\xbf");
                }
                for &byte in csv {
                    if crlf && byte == b'\n' {
                        bytes.push(b'\r');
                    }
                    bytes.push(byte);
                }
                fs::write(workspace.path().join(filename), bytes).unwrap();
            }

            let mut cli = Command::new(env!("CARGO_BIN_EXE_origin2027"));
            cli.current_dir(workspace.path())
                .args([command, filename, "--dry-run", "--out-dir", "导出 预览"])
                .args(options);
            if let Some(label) = label {
                cli.arg(format!("--xlabel={label}"));
            }
            let output = cli.output().unwrap();
            let stdout = String::from_utf8(output.stdout).expect(context);
            assert_eq!(output.status.code(), Some(exit_code), "{context}: {stdout}");
            assert!(
                output.stderr.is_empty(),
                "{context}: {:?}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(stdout.lines().count(), 1, "{context}: {stdout}");
            let receipt: Value = serde_json::from_str(&stdout).expect(context);
            assert_eq!(receipt["schema_version"], 1, "{context}");
            assert_eq!(receipt["exit_code"], exit_code, "{context}");
            assert_eq!(receipt["ok"], exit_code == 0, "{context}");
            assert_eq!(receipt["artifacts"], json!([]), "{context}");
            assert!(!workspace.path().join("导出 预览").exists(), "{context}");
            assert_eq!(
                fs::read_dir(workspace.path()).unwrap().count(),
                usize::from(csv.is_some()),
                "{context}"
            );
            receipt
        };
        for (case, csv, options, mut expected) in valid_cases.iter().cloned() {
            let context = format!("{case} ({filename})");
            expected["xlabel"] = json!(label.unwrap_or(expected["x"].as_str().unwrap()));
            expected["style"] = json!("publication");
            let receipt = plot_receipt(Some(csv.as_bytes()), options, 0, &context);
            assert_eq!(receipt["command"], "plot", "{context}");
            assert_eq!(receipt["error"], Value::Null, "{context}");
            assert_eq!(
                receipt["result"],
                json!({"dry_run": true, "plot": expected}),
                "{context}"
            );
        }
        for (case, csv, options, error) in invalid_cases {
            let context = format!("{case} ({filename})");
            let receipt = plot_receipt(csv, options, 2, &context);
            assert_eq!(receipt["error"], error, "{context}");
            assert_eq!(receipt["result"], Value::Null, "{context}");
            assert!(receipt["detail"]["message"].is_string(), "{context}");
            assert!(receipt["hint"].is_string(), "{context}");
        }
    }
}
