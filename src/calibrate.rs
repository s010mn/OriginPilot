//! 对每条响应序列做带截距的普通最小二乘拟合，保留原始行序和重复观测。

use crate::{
    plot::{self, PreparedPlot},
    types::Receipt,
};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct Args {
    /// 带表头的 UTF-8 逗号分隔文件，允许 BOM。
    #[arg(value_name = "CSV")]
    csv: PathBuf,
    /// X 列，优先按表头匹配，其次从 0 开始编号，默认第一列。
    #[arg(long, value_name = "COLUMN")]
    x: Option<String>,
    /// 一至四列响应值，各自独立拟合。
    #[arg(long, required = true, num_args = 1.., value_name = "COLUMN")]
    y: Vec<String>,
    /// 与 Y 列一一对应的正误差量，与 Y 同单位，仅绘制对称误差棒，不参与加权。
    #[arg(long, num_args = 1.., value_name = "COLUMN")]
    yerr: Vec<String>,
    /// X 轴标题，默认使用 X 列名。
    #[arg(long)]
    xlabel: Option<String>,
    /// Y 轴标题，默认使用单列名，多列时使用 Value。
    #[arg(long)]
    ylabel: Option<String>,
    /// 残差轴标题，默认 Residual。残差为实测值减预测值。
    #[arg(long)]
    residual_label: Option<String>,
    /// 二维版式。默认 publication，可用 classic 回退 0.5.0 外观。
    #[arg(long, value_enum, default_value_t)]
    style: plot::Style,
    /// 只在本机检查 CSV 并返回拟合结果，不连接 Origin。
    #[arg(long)]
    pub dry_run: bool,
}

fn invalid(code: &str, message: impl Into<String>, hint: &str) -> Box<Receipt> {
    Box::new(Receipt::err(
        Some("calibrate"),
        2,
        code,
        "calibration",
        message,
        hint,
    ))
}

/// 补偿求和，减少不同数量级的加数混合时丢失的低位。
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut total, mut correction) = (0.0_f64, 0.0);
    for v in values {
        let next = total + v;
        correction += if total.abs() >= v.abs() {
            (total - next) + v
        } else {
            (v - next) + total
        };
        total = next;
    }
    total + correction
}

struct Fit {
    summary: Value,
    predicted: Vec<f64>,
    residuals: Vec<f64>,
}

fn fit(x: &[f64], y: &[f64], series: &str) -> Result<Fit, Box<Receipt>> {
    let invalid_scale = || {
        invalid(
            "invalid_fit",
            format!("cannot represent the linear fit for {series:?} at this numeric scale"),
            "rescale X and Y to avoid overflow or underflow",
        )
    };
    if x.iter().all(|v| *v == x[0]) {
        return Err(invalid(
            "constant_x",
            "constant X has no identifiable slope",
            "supply at least two distinct X values",
        ));
    }
    if y.iter().all(|v| *v == y[0]) {
        return Err(invalid(
            "constant_y",
            format!("constant response {series:?} has no defined R²"),
            "select a varying response",
        ));
    }

    // 以首个观测为原点，再中心化。避免大基数吞掉不可精确表示的均值小数部分。
    let n = x.len() as f64;
    let mx = sum(x.iter().map(|v| v - x[0])) / n;
    let my = sum(y.iter().map(|v| v - y[0])) / n;
    let dx = x.iter().map(|v| (v - x[0]) - mx);
    let dy = y.iter().map(|v| (v - y[0]) - my);
    let xx = sum(dx.clone().map(|d| d * d));
    let yy = sum(dy.clone().map(|d| d * d));
    let xy = sum(dx.clone().zip(dy.clone()).map(|(a, b)| a * b));
    if !xx.is_normal() || !yy.is_normal() || !xy.is_finite() {
        return Err(invalid_scale());
    }
    let slope = xy / xx;
    let intercept = (-slope).mul_add(x[0], y[0]) + (-slope).mul_add(mx, my);
    if !slope.is_finite() || !intercept.is_finite() || (slope == 0.0 && xy != 0.0) {
        return Err(invalid_scale());
    }
    let mut predicted = Vec::with_capacity(x.len());
    let mut residuals = Vec::with_capacity(x.len());
    for (a, b) in dx.zip(dy) {
        let prediction = y[0] + slope.mul_add(a, my);
        let residual = (-slope).mul_add(a, b);
        if !prediction.is_finite() || !residual.is_finite() {
            return Err(invalid_scale());
        }
        predicted.push(prediction);
        residuals.push(residual);
    }
    let sse = sum(residuals.iter().map(|r| r * r));
    let r_squared = 1.0 - sse / yy;
    let rmse = (sse / n).sqrt();
    if !r_squared.is_finite() || !rmse.is_finite() {
        return Err(invalid_scale());
    }
    Ok(Fit {
        summary: json!({ "series": series, "slope": slope, "intercept": intercept, "r_squared": r_squared, "rmse": rmse }),
        predicted,
        residuals,
    })
}

pub fn prepare(args: &Args) -> Result<PreparedPlot, Box<Receipt>> {
    let count = args.y.len();
    if !(1..=4).contains(&count) {
        return Err(invalid(
            "invalid_series_count",
            "expected one to four Y columns",
            "supply --y with one to four distinct columns",
        ));
    }
    let plot::CsvData {
        names, mut columns, ..
    } = plot::load_series(&args.csv, args.x.as_deref(), &args.y, &args.yerr).map_err(
        |mut err| {
            err.command = Some("calibrate".into());
            err
        },
    )?;
    let rows = columns[0].len();
    if rows < 3 {
        return Err(invalid(
            "too_few_rows",
            "calibration needs at least three observations",
            "add more data rows",
        ));
    }
    let x = &names[0];
    let (y, yerr) = names[1..].split_at(count);
    let mut fits = Vec::with_capacity(count);
    let mut residuals = Vec::with_capacity(count);
    for (i, name) in y.iter().enumerate() {
        let result = fit(&columns[0], &columns[i + 1], name)?;
        fits.push(result.summary);
        columns.push(result.predicted);
        residuals.push(result.residuals);
    }
    columns.extend(residuals);
    let summary = json!({
        "rows": rows, "x": x, "y": y, "yerr": yerr,
        "xlabel": args.xlabel.as_deref().unwrap_or(x),
        "ylabel": args.ylabel.as_deref().unwrap_or(if count == 1 { &y[0] } else { "Value" }),
        "residual_label": args.residual_label.as_deref().unwrap_or("Residual"),
        "style": args.style,
        "fits": fits,
    });
    let data = serde_json::to_string(&(&summary, &columns)).expect("serializable calibration data");
    let script = format!(
        "{}\ndraw_calibration(*json.loads({}))\n",
        include_str!("../assets/calibrate.py"),
        Value::String(data)
    );
    Ok(PreparedPlot { script, summary })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Command {
        #[command(flatten)]
        args: Args,
    }

    fn run(csv: &str, options: &[&str]) -> Result<PreparedPlot, Box<Receipt>> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("标定.csv");
        std::fs::write(&path, csv).unwrap();
        let args =
            Command::parse_from(["calibrate", path.to_str().unwrap()].iter().chain(options)).args;
        prepare(&args)
    }

    fn payload(plan: &PreparedPlot) -> Vec<Vec<f64>> {
        let literal = plan
            .script
            .rsplit_once("\ndraw_calibration(*json.loads(")
            .unwrap()
            .1
            .strip_suffix("))\n")
            .unwrap();
        let text: String = serde_json::from_str(literal).unwrap();
        let (summary, columns): (Value, Vec<Vec<f64>>) = serde_json::from_str(&text).unwrap();
        assert_eq!(plan.summary, summary);
        columns
    }

    #[test]
    fn keeps_unsorted_replicates_and_pairs_error_bars_without_weighting() {
        let csv = "\u{feff}备注,浓度,乙,甲,误差甲,误差乙\r\n样本,2,0,6,1,5\r\n样本,0,2,2,2,6\r\n样本,1,1,5,3,7\r\n样本,1,1,3,4,8";
        let plan = run(
            csv,
            &[
                "--x",
                "浓度",
                "--y",
                "3",
                "乙",
                "--yerr",
                "误差甲",
                "5",
                "--xlabel",
                "浓度 (mg/L)",
                "--ylabel",
                "响应",
                "--residual-label",
                "残差",
            ],
        )
        .unwrap();
        assert_eq!(
            plan.summary,
            json!({
                "rows": 4, "x": "浓度", "y": ["甲","乙"], "yerr": ["误差甲","误差乙"],
                "xlabel": "浓度 (mg/L)", "ylabel": "响应", "residual_label": "残差",
                "style": "publication",
                "fits": [
                    {"series":"甲","slope":2.0,"intercept":2.0,"r_squared":0.8,"rmse":0.5_f64.sqrt()},
                    {"series":"乙","slope":-1.0,"intercept":2.0,"r_squared":1.0,"rmse":0.0},
                ]
            })
        );
        assert_eq!(
            payload(&plan),
            [
                [2., 0., 1., 1.],
                [6., 2., 5., 3.],
                [0., 2., 1., 1.],
                [1., 2., 3., 4.],
                [5., 6., 7., 8.],
                [6., 2., 4., 4.],
                [0., 2., 1., 1.],
                [0., 0., 1., -1.],
                [0., 0., 0., 0.],
            ]
        );
    }

    #[test]
    fn resolves_a_large_offset_even_when_the_mean_is_between_floats() {
        let csv = "x,y\n10000000000000000,1\n10000000000000002,3\n10000000000000004,5\n10000000000000006,7";
        let plan = run(csv, &["--y", "y", "--dry-run"]).unwrap();
        assert_eq!(plan.summary["xlabel"], "x");
        assert_eq!(plan.summary["ylabel"], "y");
        assert_eq!(plan.summary["residual_label"], "Residual");
        assert_eq!(plan.summary["yerr"], json!([]));
        let fit = &plan.summary["fits"][0];
        assert_eq!(fit["slope"], 1.0);
        assert_eq!(fit["r_squared"], 1.0);
        let columns = payload(&plan);
        assert_eq!(columns.len(), 4);
        assert_eq!(columns[1], columns[2]);
        assert_eq!(columns[3], [0.; 4]);
    }

    #[test]
    fn accepts_zero_slope_with_varying_y() {
        let plan = run("x,y\n-1,2\n0,-1\n1,2", &["--y", "y"]).unwrap();
        let fit = &plan.summary["fits"][0];
        assert_eq!(fit["slope"], 0.0);
        assert_eq!(fit["intercept"], 1.0);
        assert_eq!(fit["r_squared"], 0.0);
        assert_eq!(fit["rmse"], 2_f64.sqrt());
    }

    #[test]
    fn rejects_ambiguous_selections_degenerate_fits_and_overflow() {
        assert!(Command::try_parse_from(["calibrate", "a.csv"]).is_err());
        let simple = ["--y", "y"];
        let cases: &[(&str, &[&str], &str)] = &[
            ("x,y\n1,2\n2,3", &simple, "too_few_rows"),
            ("x,y\n1,2\n1,3\n1,4", &simple, "constant_x"),
            ("x,y\n1,2\n2,2\n3,2", &simple, "constant_y"),
            ("x,y\n1,2\n2,NaN\n3,4", &simple, "invalid_number"),
            ("x,y\n1,2\n2,3\n3,4e307", &simple, "invalid_fit"),
            (
                "x,y\n1,2\n2,3\n3,4",
                &["--y", "y", "--yerr", "1"],
                "duplicate_column",
            ),
            ("", &["--y", "a", "b", "--yerr", "u"], "invalid_yerr"),
            (
                "",
                &["--y", "a", "b", "c", "d", "e"],
                "invalid_series_count",
            ),
        ];
        for &(csv, options, code) in cases {
            let err = run(csv, options).unwrap_err();
            assert_eq!(err.command.as_deref(), Some("calibrate"));
            assert_eq!(err.error.as_deref(), Some(code));
            assert_eq!(err.exit_code, 2);
        }
    }

    #[test]
    fn reports_original_csv_coordinates_for_bad_uncertainties() {
        for value in ["0", "-0.5", "inf"] {
            let csv = format!("x,note,y,u\n0,A,2,1\n1,B,3,{value}\n2,C,4,1");
            let err = run(&csv, &["--y", "y", "--yerr", "u"]).unwrap_err();
            let detail = err.detail.unwrap();
            assert_eq!((detail.line, detail.column), (Some(3), Some(4)));
        }
    }
}
