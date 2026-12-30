//! 读取 CSV，在接触 Origin 之前确定选列、标签与绘图数据。

use crate::types::Receipt;
use csv::{ReaderBuilder, StringRecord, Trim};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, clap::Args, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlotArgs {
    /// 带表头的 UTF-8 逗号分隔文件，允许 BOM。
    #[arg(value_name = "CSV")]
    pub csv: PathBuf,
    /// X 列，优先按表头匹配，其次从 0 开始编号，默认第一列。
    #[arg(long, value_name = "COLUMN")]
    x: Option<String>,
    /// 一个或多个 Y 列，默认使用 X 以外的所有列。
    #[arg(long, num_args = 1.., value_name = "COLUMN")]
    #[serde(default)]
    y: Vec<String>,
    /// 逐点对称 Y 误差。按 --y 的顺序指定配对列，用于 scatter 或 line-symbol。
    #[arg(long,num_args=1..,value_name="COLUMN")]
    #[serde(default)]
    yerr: Vec<String>,
    #[arg(long, value_enum, default_value = "line")]
    #[serde(default)]
    kind: PlotKind,
    /// X 轴标题，默认使用 X 列名。
    #[arg(long)]
    xlabel: Option<String>,
    /// Y 轴标题，默认使用单列名，多列时使用 Value。
    #[arg(long)]
    ylabel: Option<String>,
    /// 折线图显示误差上限（Y 轴原单位）。保留所有原始数据，要求 X 严格递增。
    #[arg(long)]
    max_y_error: Option<f64>,
    /// 二维版式。默认 publication，可用 classic 回退 0.5.0 外观。
    #[arg(long, value_enum)]
    #[serde(default)]
    pub style: Option<Style>,
    /// 只在本机检查 CSV 并返回绘图参数，不连接 Origin。
    #[arg(long)]
    #[serde(skip)]
    pub dry_run: bool,
}

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    clap::ValueEnum,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    /// 论文默认二维版式：克制色板、闭合四框内刻度、无框图例、Times New Roman 与中文宋体混排。
    #[default]
    Publication,
    /// 保留 0.5.0 原有 Arial 与默认色板版式。
    Classic,
}

#[derive(Debug, Clone, Copy, Default, clap::ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum PlotKind {
    #[default]
    Line,
    Scatter,
    LineSymbol,
    Column,
}

#[derive(Debug)]
pub struct PreparedPlot {
    pub script: String,
    pub summary: Value,
}

const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";
// 文件上限覆盖未选列，记录上限防止单行的字段索引或表头在选列前耗尽内存。
const MAX_CSV_BYTES: usize = 64 * 1024 * 1024;
const MAX_RECORD_BYTES: usize = 1024 * 1024;
// 原始 f64 数据至多 16 MB，给后续 JSON、脚本和显示索引留出空间。
const MAX_VALUES: usize = 2_000_000;

enum QuoteState {
    FieldStart,
    BareField,
    QuotedField,
    AfterQuote,
}

struct CheckedCsv<R> {
    source: R,
    state: QuoteState,
    bom_remaining: &'static [u8],
    max_bytes: usize,
    bytes_read: usize,
    record_bytes: usize,
}

impl<R: Read> Read for CheckedCsv<R> {
    /// 按逻辑记录检查大小和引号，状态跨读取缓冲区保留。
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use QuoteState::*;

        let len = self.source.read(buf)?;
        self.bytes_read += len;
        if self.bytes_read > self.max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("CSV exceeds {} bytes", self.max_bytes),
            ));
        }
        for &byte in &buf[..len] {
            if let Some((&first, rest)) = self.bom_remaining.split_first() {
                if byte == first {
                    self.bom_remaining = rest;
                    continue;
                }
                // BOM 前缀未匹配完整时, 已读字节属于普通字段。
                if self.bom_remaining.len() < UTF8_BOM.len() {
                    self.state = BareField;
                }
                self.bom_remaining = &[];
            }
            if matches!(byte, b'\r' | b'\n') && !matches!(self.state, QuotedField) {
                self.record_bytes = 0;
                self.state = FieldStart;
                continue;
            }
            self.state = match (&self.state, byte) {
                (FieldStart | AfterQuote, b'"') => QuotedField,
                (QuotedField, b'"') => AfterQuote,
                (QuotedField, _) => QuotedField,
                (_, b',') => FieldStart,
                (AfterQuote, _) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected character after closing CSV quote",
                    ));
                }
                (BareField, b'"') => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected quote in unquoted CSV field",
                    ));
                }
                _ => BareField,
            };
            self.record_bytes += 1;
            if self.record_bytes > MAX_RECORD_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "CSV record exceeds 1 MiB",
                ));
            }
        }
        if len == 0 && !buf.is_empty() && matches!(self.state, QuotedField) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "CSV ends with an unterminated quoted field",
            ));
        }
        Ok(len)
    }
}

fn invalid(code: &str, message: impl Into<String>, hint: &str) -> Box<Receipt> {
    Box::new(Receipt::err(Some("plot"), 2, code, "csv", message, hint))
}

fn csv_error(err: csv::Error) -> Box<Receipt> {
    let message = match err.kind() {
        csv::ErrorKind::UnequalLengths {
            expected_len, len, ..
        } => {
            format!("expected {expected_len} fields, found {len}")
        }
        csv::ErrorKind::Utf8 { .. } => "CSV is not valid UTF-8".to_owned(),
        _ => err.to_string(),
    };
    let mut receipt = invalid(
        "invalid_csv",
        message,
        "use UTF-8 CSV with closed quotes and equal row lengths",
    );
    if let Some(detail) = &mut receipt.detail {
        detail.line = err.position().map(row_number);
    }
    receipt
}

// CRLF 下 csv 可能把记录起点标在上一行。按逻辑记录计数，表头为第 1 行。
fn row_number(position: &csv::Position) -> u64 {
    position.record() + 1
}

fn resolve(headers: &StringRecord, selector: &str) -> Result<usize, Box<Receipt>> {
    headers
        .iter()
        .position(|h| h == selector)
        .or_else(|| {
            selector
                .parse::<usize>()
                .ok()
                .filter(|&i| i < headers.len())
        })
        .ok_or_else(|| {
            invalid(
                "unknown_column",
                format!("no column {selector:?}"),
                "use a header name or zero-based index",
            )
        })
}

fn selected(
    x: Option<&str>,
    y: &[String],
    headers: &StringRecord,
) -> Result<Vec<usize>, Box<Receipt>> {
    let mut names = HashSet::new();
    if headers.len() < 2
        || headers
            .iter()
            .any(|h| h.is_empty() || h.contains('\0') || !names.insert(h))
    {
        return Err(invalid(
            "invalid_header",
            "expected at least two distinct, non-empty column names",
            "give each column a unique header",
        ));
    }
    let x = x.map(|s| resolve(headers, s)).transpose()?.unwrap_or(0);
    let mut indices = vec![x];
    if y.is_empty() {
        indices.extend((0..headers.len()).filter(|&i| i != x));
    } else {
        for name in y {
            let y = resolve(headers, name)?;
            if indices.contains(&y) {
                return Err(invalid(
                    "duplicate_column",
                    format!("column {name:?} selected twice"),
                    "choose distinct X and Y columns",
                ));
            }
            indices.push(y);
        }
    }
    Ok(indices)
}

/// 各字段按选列顺序排列，indices 保留原始列号以供错误定位。
pub(crate) struct CsvData {
    pub names: Vec<String>,
    pub indices: Vec<usize>,
    pub columns: Vec<Vec<f64>>,
}

pub(crate) fn load_series(
    path: &Path,
    x: Option<&str>,
    y: &[String],
    yerr: &[String],
) -> Result<CsvData, Box<Receipt>> {
    if !yerr.is_empty() && yerr.len() != y.len() {
        return Err(invalid(
            "invalid_yerr",
            "expected one uncertainty column per Y column",
            "match the order of --y or omit --yerr",
        ));
    }
    let selectors = [y, yerr].concat();
    let data = load_csv(path, x, &selectors)?;
    for i in data.columns.len() - yerr.len()..data.columns.len() {
        if let Some(row) = data.columns[i].iter().position(|&v| v <= 0.0) {
            let mut err = invalid(
                "invalid_yerr",
                format!(
                    "expected positive uncertainty in column {:?}",
                    data.names[i]
                ),
                "supply positive absolute uncertainties or omit --yerr",
            );
            if let Some(detail) = &mut err.detail {
                detail.line = Some(row as u64 + 2);
                detail.column = Some(data.indices[i] as u64 + 1);
            }
            return Err(err);
        }
    }
    Ok(data)
}

fn load_csv(path: &Path, x: Option<&str>, y: &[String]) -> Result<CsvData, Box<Receipt>> {
    let file = File::open(path).map_err(|err| {
        invalid(
            "csv_open",
            format!("cannot read {}: {err}", path.display()),
            "check the CSV path and permissions",
        )
    })?;
    read_csv(file, x, y, MAX_CSV_BYTES, MAX_VALUES)
}

fn read_csv(
    input: impl Read,
    x: Option<&str>,
    y: &[String],
    max_bytes: usize,
    max_values: usize,
) -> Result<CsvData, Box<Receipt>> {
    let input = CheckedCsv {
        source: input,
        state: QuoteState::FieldStart,
        bom_remaining: UTF8_BOM,
        max_bytes,
        bytes_read: 0,
        record_bytes: 0,
    };
    let mut reader = ReaderBuilder::new().trim(Trim::All).from_reader(input);
    let headers = reader.headers().map_err(csv_error)?.clone();
    let indices = selected(x, y, &headers)?;
    let max_rows = max_values / indices.len();
    let mut columns = vec![Vec::new(); indices.len()];
    for record in reader.records() {
        let record = record.map_err(csv_error)?;
        if columns[0].len() >= max_rows {
            return Err(invalid(
                "invalid_csv",
                format!("selected CSV columns exceed {max_values} numeric values"),
                "select fewer columns or split the CSV into smaller files",
            ));
        }
        for (&index, column) in indices.iter().zip(&mut columns) {
            let Some(value) = record[index].parse::<f64>().ok().filter(|n| n.is_finite()) else {
                let mut receipt = invalid(
                    "invalid_number",
                    format!("expected a finite number in column {:?}", &headers[index]),
                    "Check the source value or select numeric columns with --x and --y. Do not silently fill missing data.",
                );
                if let Some(detail) = &mut receipt.detail {
                    detail.line = record.position().map(row_number);
                    detail.column = Some(index as u64 + 1);
                }
                return Err(receipt);
            };
            column.push(value);
        }
    }
    if columns[0].is_empty() {
        return Err(invalid(
            "empty_csv",
            "CSV contains no data rows",
            "add numeric rows below the header",
        ));
    }
    let names = indices.iter().map(|&i| headers[i].to_owned()).collect();
    Ok(CsvData {
        names,
        indices,
        columns,
    })
}

pub fn prepare(args: &PlotArgs) -> Result<PreparedPlot, Box<Receipt>> {
    if !args.yerr.is_empty() && !matches!(args.kind, PlotKind::Scatter | PlotKind::LineSymbol) {
        return Err(invalid(
            "invalid_yerr",
            "Error bars require --kind scatter or line-symbol",
            "For a regression and a residual panel use calibrate.",
        ));
    }
    build_plot(
        args,
        load_series(&args.csv, args.x.as_deref(), &args.y, &args.yerr)?,
    )
}

fn build_plot(args: &PlotArgs, data: CsvData) -> Result<PreparedPlot, Box<Receipt>> {
    let CsvData { names, columns, .. } = data;
    let rows = columns[0].len();
    if rows < 2 && matches!(args.kind, PlotKind::Line) {
        return Err(invalid(
            "too_few_rows",
            "A line needs at least two points",
            "Use --kind scatter for one row",
        ));
    }
    let x = &names[0];
    let (y, yerr) = names[1..].split_at(names.len() - 1 - args.yerr.len());
    let style = args.style.unwrap_or_default();
    let mut summary = json!({
        "rows": rows, "kind": args.kind, "x": x, "y": y,
        "xlabel": args.xlabel.as_deref().unwrap_or(x),
        "ylabel": args.ylabel.as_deref().unwrap_or(if y.len() == 1 {&y[0]} else {"Value"}),
        "style": style,
    });
    if !yerr.is_empty() {
        summary["yerr"] = json!(yerr);
    }
    let keep = if let Some(limit) = args.max_y_error {
        if !matches!(args.kind, PlotKind::Line) {
            return Err(invalid(
                "invalid_envelope",
                "Only continuous line charts can be simplified",
                "Use --kind line or remove --max-y-error",
            ));
        }
        let (indices, measured) = crate::envelope::select(&columns, limit).map_err(|msg|
            invalid("invalid_envelope", msg, "Use a positive absolute Y tolerance and strictly increasing X. Otherwise omit --max-y-error."))?;
        summary["display"] =
            json!({"rows":indices.len(), "max_y_error":limit, "measured_y_errors":measured});
        Some(indices)
    } else {
        None
    };
    let mut payload_spec = summary.clone();
    payload_spec["style_explicit"] = json!(args.style.is_some());
    let data =
        serde_json::to_string(&(&payload_spec, &columns, &keep)).expect("serializable plot data");
    let script = format!(
        "{}\ndraw_plot(*json.loads({}))\n",
        include_str!("../assets/plot.py"),
        Value::String(data)
    );
    Ok(PreparedPlot { script, summary })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn read_plot(args: &PlotArgs, input: impl Read) -> Result<PreparedPlot, Box<Receipt>> {
        read_limited_plot(args, input, MAX_CSV_BYTES, MAX_VALUES)
    }

    fn read_limited_plot(
        args: &PlotArgs,
        input: impl Read,
        max_bytes: usize,
        max_values: usize,
    ) -> Result<PreparedPlot, Box<Receipt>> {
        let data = read_csv(input, args.x.as_deref(), &args.y, max_bytes, max_values)?;
        build_plot(args, data)
    }

    #[derive(Parser)]
    struct Command {
        #[command(flatten)]
        plot: PlotArgs,
    }

    fn args(options: &[&str]) -> PlotArgs {
        Command::parse_from(["plot", "examples/demo.csv"].iter().chain(options)).plot
    }

    #[test]
    fn demo_defaults_to_first_column_against_the_rest() {
        let args = args(&["--dry-run"]);
        assert!(args.dry_run);
        let result = prepare(&args).unwrap();
        assert_eq!(
            result.summary,
            json!({
                "rows": 9, "kind": "line", "x": "time", "y": ["reference", "response"],
                "xlabel": "time", "ylabel": "Value", "style": "publication"
            })
        );
        crate::sandbox::fast_precheck_python(&result.script).unwrap();
    }

    #[test]
    fn preserves_order_and_quoted_names_while_ignoring_text_columns() {
        let args = args(&[
            "--x",
            "时间",
            "--y",
            "3",
            "A,B",
            "--kind",
            "line-symbol",
            "--ylabel",
            "量值",
        ]);
        let csv = "\u{feff}备注,时间,\"A,B\",B\r\n文本,2,3.5,1e-3\r\n第二行,3,2,7";
        let result = read_plot(&args, csv.as_bytes()).unwrap();
        assert_eq!(
            result.summary,
            json!({
                "rows": 2, "kind": "line-symbol", "x": "时间", "y": ["B", "A,B"],
                "xlabel": "时间", "ylabel": "量值", "style": "publication"
            })
        );
    }

    #[test]
    fn treats_python_like_titles_as_data() {
        let title = "\")); exec('bad')\n#\\";
        let result = prepare(&args(&["--xlabel", title, "--y", "1"])).unwrap();
        assert_eq!(result.summary["xlabel"], title);
        assert_eq!(result.summary["ylabel"], "reference");
        crate::sandbox::fast_precheck_python(&result.script).unwrap();
    }

    #[test]
    fn reports_original_csv_location_for_invalid_numbers() {
        for newline in ["\n", "\r\n"] {
            for value in ["", "NaN", "inf", "1e400", "missing"] {
                let csv = format!("x,y,z{newline}0,1,2{newline}1,2,{value}");
                let err = read_plot(&args(&["--y", "z"]), csv.as_bytes()).unwrap_err();
                assert_eq!(err.error.as_deref(), Some("invalid_number"));
                let detail = err.detail.unwrap();
                assert_eq!((detail.line, detail.column), (Some(3), Some(3)));
            }
        }
    }

    #[test]
    fn rejects_duplicate_or_missing_columns_and_incomplete_rows() {
        for (csv, options, code) in [
            ("x,x\n0,1", vec![], "invalid_header"),
            ("x, \n0,1", vec![], "invalid_header"),
            ("x,y\n", vec![], "empty_csv"),
            ("x,y\n1", vec![], "invalid_csv"),
            ("x,y\n0,1", vec!["--y", "x"], "duplicate_column"),
            ("x,y\n0,1", vec!["--y", "1", "y"], "duplicate_column"),
            ("x,y\n0,1", vec!["--x", "2"], "unknown_column"),
        ] {
            let err = read_plot(&args(&options), csv.as_bytes()).unwrap_err();
            assert_eq!(err.error.as_deref(), Some(code));
            assert_eq!(err.exit_code, 2);
        }
    }

    #[test]
    fn rejects_malformed_quotes_even_in_unselected_columns() {
        let args = args(&["--y", "y"]);
        for row in [
            "1,ok,\"3\"4",
            "1,\"text\" ,3",
            "1,a\"b,3",
            "1,\"a\"\"b\"c,3",
        ] {
            let csv = format!("x,note,y\r\n0,ok,1\r\n{row}");
            let err = read_plot(&args, csv.as_bytes()).unwrap_err();
            assert_eq!(err.error.as_deref(), Some("invalid_csv"), "{row}");
        }
    }

    #[test]
    fn checks_quotes_split_across_reads() {
        let args = args(&["--y", "y"]);
        let start = b"x,note,y\r\n0,\"a\"".as_slice();
        let valid = start.chain(b"\"b\r\nc\",1\r\n1,d,2".as_slice());
        assert_eq!(read_plot(&args, valid).unwrap().summary["rows"], 2);
        let invalid = start.chain(b"b,1\r\n1,d,2".as_slice());
        assert_eq!(
            read_plot(&args, invalid).unwrap_err().error.as_deref(),
            Some("invalid_csv")
        );
    }

    #[test]
    fn caps_all_input_bytes_but_counts_only_selected_values() {
        let args = args(&["--y", "y"]);
        let csv = b"x,note,y\n0,ignored,1\n1,ignored,2".as_slice();
        assert!(read_limited_plot(&args, csv, csv.len(), 4).is_ok());
        for (bytes, values, message) in [
            (csv.len() - 1, 4, "bytes"),
            (csv.len(), 3, "numeric values"),
        ] {
            let err = read_limited_plot(&args, csv, bytes, values).unwrap_err();
            assert_eq!(err.error.as_deref(), Some("invalid_csv"));
            assert!(err.detail.unwrap().message.contains(message));
        }
    }

    #[test]
    fn record_limit_counts_embedded_newlines_but_excludes_terminators() {
        let args = args(&["--y", "y"]);
        let prefix = "0,\"a\r\n";
        let suffix = "\",1";
        let padding = "b".repeat(MAX_RECORD_BYTES - prefix.len() - suffix.len());
        let csv = |extra: &str| format!("x,note,y\r\n{prefix}{padding}{extra}{suffix}\r\n1,d,2");
        assert!(read_plot(&args, csv("").as_bytes()).is_ok());
        let err = read_plot(&args, csv("b").as_bytes()).unwrap_err();
        assert_eq!(err.error.as_deref(), Some("invalid_csv"));
        assert!(err.detail.unwrap().message.contains("record exceeds"));
    }

    #[test]
    fn rejects_unterminated_quotes_while_accepting_multiline_and_escaped_quotes() {
        let args = args(&["--y", "y"]);
        for newline in ["\n", "\r\n"] {
            for bom in ["", "\u{feff}"] {
                let prefix = format!(
                    "{bom}\"x\",note,y{newline}0,\"first{newline}line \"\"one\"\"\",1{newline}2,last,"
                );
                let valid = format!("{prefix}\"3\"");
                assert_eq!(
                    read_plot(&args, valid.as_bytes()).unwrap().summary["rows"],
                    2
                );

                let invalid = format!("{prefix}\"3");
                let err = read_plot(&args, invalid.as_bytes()).unwrap_err();
                assert_eq!(err.exit_code, 2);
                assert_eq!(err.error.as_deref(), Some("invalid_csv"));
                let detail = err.detail.unwrap();
                assert_eq!(detail.stage, "csv");
                assert!(detail.message.contains("unterminated quoted field"));
            }
        }
    }
}
