//! Origin2027 CLI 回执与公共数据结构定义。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 顶层单行 JSON 回执（所有子命令统一格式）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub schema_version: u32,
    pub command: Option<String>,
    pub ok: bool,
    pub exit_code: i32,
    pub run_id: Option<String>,
    pub elapsed_ms: u64,
    pub lock_wait_ms: u64,
    pub modal_alerts: Vec<ModalAlert>,
    pub origin_python_traceback: Option<String>,
    pub windows: Option<WindowCounts>,
    pub artifacts: Vec<ArtifactEntry>,
    pub audit: Option<AuditEnvelope>,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
    pub detail: Option<ErrorDetail>,
    pub hint: Option<String>,
}

impl Receipt {
    /// 构造基础失败回执。
    pub fn err(
        command: Option<&str>,
        exit_code: i32,
        error: &str,
        stage: &str,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: 1,
            command: command.map(str::to_owned),
            ok: false,
            exit_code,
            run_id: None,
            elapsed_ms: 0,
            lock_wait_ms: 0,
            modal_alerts: Vec::new(),
            origin_python_traceback: None,
            windows: None,
            artifacts: Vec::new(),
            audit: None,
            result: None,
            error: Some(error.to_owned()),
            detail: Some(ErrorDetail {
                stage: stage.to_owned(),
                message: message.into(),
                line: None,
                column: None,
            }),
            hint: Some(hint.into()),
        }
    }

    /// 构造基础成功回执。
    pub fn ok(command: &str, result: Option<serde_json::Value>) -> Self {
        Self {
            schema_version: 1,
            command: Some(command.to_owned()),
            ok: true,
            exit_code: 0,
            run_id: None,
            elapsed_ms: 0,
            lock_wait_ms: 0,
            modal_alerts: Vec::new(),
            origin_python_traceback: None,
            windows: None,
            artifacts: Vec::new(),
            audit: None,
            result,
            error: None,
            detail: None,
            hint: None,
        }
    }
}

/// Origin 模态弹窗告警记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModalAlert {
    pub pid: u32,
    pub hwnd: String,
    pub phase: String,
    pub title: String,
    pub message: String,
    pub action: String,
}

/// 失败细节（阶段、消息与可选源码行列号）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorDetail {
    pub stage: String,
    pub message: String,
    pub line: Option<u64>,
    pub column: Option<u64>,
}

/// Learning Edition 12 窗口硬限计数。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowCounts {
    pub limit: u32,
    pub complete: bool,
    pub before: Option<u32>,
    pub clean: Option<u32>,
    pub peak_observed: Option<u32>,
    pub after: Option<u32>,
    pub reopened: Option<u32>,
    #[serde(rename = "final")]
    pub final_count: Option<u32>,
}

/// 已核验落盘产物清单条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactEntry {
    pub kind: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub last_write_unix_ms: u64,
}

/// 体检外层包。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEnvelope {
    pub v: u32,
    pub status: String,
    pub report: AuditReport,
}

/// 六项客观能力覆盖率。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditCoverage {
    pub canvas: String,
    pub layers: String,
    pub text: String,
    pub font: String,
    pub words: String,
    pub legend: String,
}

/// 单条客观几何/合规发现（无主观审美建议）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditIssue {
    pub code: String,
    pub level: String,
    pub src: String,
    pub evidence: String,
    pub a: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_a: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_b: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub box_a: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub box_b: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iou: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_px2: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth_px: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over_px: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length_px: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap_px: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<[usize; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// 印前几何体检报告主体（序列化后总 `AuditEnvelope` 严格 < 3000 B）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub policy: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub src: Vec<String>,
    pub width_mm: f64,
    pub px: [u32; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect: Option<f64>,
    pub ink: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    pub margin: Option<[u32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<Vec<[f64; 5]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<[usize; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<[usize; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pt: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ban: Option<usize>,
    pub cov: AuditCoverage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts: Option<BTreeMap<String, usize>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete: Option<bool>,
    pub n: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
    pub more: usize,
    pub issues: Vec<AuditIssue>,
}
