use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn invoke(dir: &Path, args: &[&str], code: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_origin2027"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?}: {text}");
    assert_eq!(text.lines().count(), 1, "{text}");
    let receipt: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(receipt["exit_code"], code);
    assert_eq!(receipt["ok"], code == 0);
    assert_eq!(receipt["artifacts"], json!([]));
    receipt
}

fn compose(raw: &str, extra: &[&str], error: Option<&str>) -> Value {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("子目录");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("a b.csv"), "t,v,z\n0,1,1\n1,3,2\n2,1,3\n").unwrap();
    fs::write(dir.join("plan.json"), raw).unwrap();
    let mut args = vec!["compose", "子目录/plan.json", "--dry-run"];
    args.extend_from_slice(extra);
    let receipt = invoke(temp.path(), &args, if error.is_some() { 2 } else { 0 });
    assert_eq!(receipt["command"], "compose");
    assert!(!temp.path().join("out").exists());
    if let Some(key) = error {
        assert_eq!(receipt["error"], key, "{raw}: {receipt}");
    } else {
        assert_eq!(receipt["result"]["dry_run"], true);
    }
    receipt["result"]["plan"].clone()
}

fn plan() -> Value {
    json!({
        "tables":{"raw":"a b.csv"},
        "layers":[{"plots":[{"kind":"line","table":"raw","x":"t","y":"v"}]}]
    })
}

fn reject(value: &Value) {
    compose(&value.to_string(), &[], Some("invalid_plan"));
}

#[test]
fn resolves_relative_paths_and_chained_columns_from_a_bom_manifest() {
    let spec = json!({
        "tables":{"raw":"a b.csv","other":{"csv":"a b.csv","columns":["z","v"]}},
        "steps":[
            {"op":"transform","table":"raw","name":"net","y":"v","subtract":"z","scale":2},
            {"op":"peaks","table":"raw","name":"peaks","x":"t","y":"v","baseline":"linear",
             "slope":0.0,"intercept":1.0,"windows":[[0,2]]},
            {"op":"fit","table":"raw","name":"model","model":"Line","x":"t","y":"net",
             "initial":{"B":1},"fixed":{"A":0},"lower":{"B":0},"upper":{"B":2}}
        ],
        "layers":[
            {"plots":[
                {"kind":"scatter","table":"raw","x":"t","y":"net","yerr":"z"},
                {"kind":"line","table":"raw","x":"t","y":"model_fit","dashed":true},
                {"kind":"scatter","table":"peaks","x":"x","y":"height"},
                {"kind":"scatter","table":"model","x":"param_A","y":"rmse"}
            ]},
            {"zero":true,"plots":[
                {"kind":"line","table":"raw","x":"t","y":"model_residual"},
                {"kind":"line","table":"other","x":"z","y":"v"}
            ]}
        ]
    });
    let raw = format!("\u{feff}{spec}");
    let result = compose(&raw, &["--expect-layers", "2"], None);
    assert_eq!(result["source_rows"], json!({"raw":3,"other":3}));
    assert_eq!(
        result["columns"]["raw"],
        json!([
            "t",
            "v",
            "z",
            "net",
            "peaks_baseline",
            "peaks_corrected",
            "peaks_smoothed",
            "model_fit",
            "model_residual"
        ])
    );
    assert_eq!(result["columns"]["other"], json!(["z", "v"]));
    assert_eq!(
        result["columns"]["peaks"],
        json!(["x", "y", "height", "area", "fwhm", "left", "right"])
    );
    assert_eq!(result["steps"], 3);
    assert_eq!(result["layers"], 2);
    assert_eq!(result["style"], "publication");
    compose(&raw, &["--expect-layers", "1"], Some("invalid_plan"));
}

#[test]
fn resolves_style_defaults_overrides_and_spatial_restrictions() {
    let mut spec = plan();
    assert_eq!(
        compose(&spec.to_string(), &[], None)["style"],
        "publication"
    );
    assert_eq!(
        compose(&spec.to_string(), &["--style", "classic"], None)["style"],
        "classic"
    );
    spec["style"] = json!("classic");
    assert_eq!(compose(&spec.to_string(), &[], None)["style"], "classic");
    assert_eq!(
        compose(&spec.to_string(), &["--style", "publication"], None)["style"],
        "publication"
    );
    spec["layers"][0]["show_x_labels"] = json!(false);
    compose(&spec.to_string(), &[], None);

    // Spatial plots default to classic and reject explicit publication or show_x_labels.
    let mut spatial = plan();
    spatial["layers"][0]["plots"][0]["kind"] = json!("contour");
    spatial["layers"][0]["plots"][0]["z"] = json!("z");
    assert_eq!(compose(&spatial.to_string(), &[], None)["style"], "classic");
    assert_eq!(
        compose(&spatial.to_string(), &["--style", "classic"], None)["style"],
        "classic"
    );
    compose(
        &spatial.to_string(),
        &["--style", "publication"],
        Some("invalid_plan"),
    );
    spatial["style"] = json!("publication");
    reject(&spatial);
    spatial["style"] = json!("classic");
    spatial["layers"][0]["show_x_labels"] = json!(false);
    reject(&spatial);
}

#[test]
fn rejects_ambiguous_names_overwrites_and_unresolved_references() {
    let mut spec = plan();
    spec["tables"]["RAW"] = json!("a b.csv");
    reject(&spec);
    spec["tables"] = json!({"raw":{"csv":"a b.csv","columns":["t","v","v"]}});
    compose(&spec.to_string(), &[], Some("duplicate_column"));
    spec["tables"]["raw"]["columns"] = json!(["t", "z"]);
    reject(&spec);
    for steps in [
        json!([{"op":"transform","table":"raw","name":"v","y":"t"}]),
        json!([{"op":"transform","table":"raw","name":"Raw","y":"v"}]),
        json!([{"op":"transform","table":"raw","name":"a","y":"b"},
               {"op":"transform","table":"raw","name":"b","y":"v"}]),
        json!([{"op":"peaks","table":"raw","name":"a","x":"t","y":"v","baseline":"missing"}]),
        json!([{"op":"peaks","table":"raw","name":"a","x":"t","y":"v","windows":[[0,1.5],[1,2]]}]),
    ] {
        let mut spec = plan();
        spec["steps"] = steps;
        reject(&spec);
    }
}

#[test]
fn rejects_conflicting_fit_settings() {
    for options in [
        json!({"initial":{"B":2},"fixed":{"B":2}}),
        json!({"lower":{"B":1},"upper":{"B":1}}),
        json!({"lower":{"B":1},"fixed":{"B":2}}),
        json!({"initial":{"B":3},"upper":{"B":2}}),
        json!({"initial":{"bad key":1}}),
        json!({"x":"v"}),
    ] {
        let mut fit =
            json!({"op":"fit","table":"raw","name":"model","model":"Line","x":"t","y":"v"});
        fit.as_object_mut()
            .unwrap()
            .extend(options.as_object().unwrap().clone());
        let mut spec = plan();
        spec["steps"] = json!([fit]);
        reject(&spec);
    }
}

#[test]
fn requires_a_dedicated_xyz_layer_and_valid_z_column() {
    let mut spec = plan();
    spec["layers"][0]["plots"][0]["kind"] = json!("scatter3d");
    reject(&spec);
    spec["layers"][0]["plots"][0]["z"] = json!("missing");
    reject(&spec);
    spec["layers"][0]["plots"][0]["z"] = json!("z");
    compose(&spec.to_string(), &[], None);
    spec["share_x"] = json!(true);
    reject(&spec);
    spec["share_x"] = json!(false);
    spec["layers"][0]["plots"][0]["kind"] = json!("line");
    reject(&spec);
}

#[test]
fn rejects_removed_trajectory3d_kind() {
    let mut spec = plan();
    spec["layers"][0]["plots"][0]["kind"] = json!("trajectory3d");
    spec["layers"][0]["plots"][0]["z"] = json!("z");
    reject(&spec);
}

#[test]
fn manual_frames_may_touch_but_must_fit_and_use_consistent_limits() {
    let mut spec = plan();
    let mut layer = spec["layers"][0].clone();
    layer["rect"] = json!([0, 0, 100, 50]);
    layer["xlim"] = json!([0, 2]);
    spec["layers"] = json!([layer, layer]);
    spec["share_x"] = json!(true);
    for rect in [
        Value::Null,
        json!([0, 49, 100, 50]),
        json!([0, 50, 100, 51]),
    ] {
        spec["layers"][1]["rect"] = rect;
        reject(&spec);
    }
    spec["layers"][1]["rect"] = json!([0, 50, 100, 50]);
    compose(&spec.to_string(), &[], None);
    spec["columns"] = json!(1);
    reject(&spec);
    spec["columns"] = json!(0);
    spec["layers"][1]["xlim"] = json!([0, 3]);
    reject(&spec);
}

#[test]
fn rejects_invalid_json_trailing_values_and_unknown_fields() {
    compose("{", &[], Some("invalid_plan"));
    compose(&format!("{} {{}}", plan()), &[], Some("invalid_plan"));
    let mut spec = plan();
    spec["layers"][0]["plots"][0]["colour"] = json!("#ab0033");
    reject(&spec);
}

#[test]
fn inspect_rejects_out_of_range_rows_at_argument_parsing() {
    let temp = tempfile::tempdir().unwrap();
    for count in ["0", "100001"] {
        let receipt = invoke(
            temp.path(),
            &["inspect", "missing.opju", "--rows", count],
            2,
        );
        assert_eq!(receipt["error"], "usage");
        assert!(
            receipt["detail"]["message"]
                .as_str()
                .unwrap()
                .contains("--rows")
        );
    }
}
