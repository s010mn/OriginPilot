//! Origin64.exe 同会话进程发现与 #32770 模态弹窗看门狗（绝不杀 Origin，绝不误关开始中心）。

use crate::types::ModalAlert;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_FILES, ERROR_SUCCESS,
            ERROR_TIMEOUT, GetLastError, HWND, LPARAM, SetLastError, WPARAM,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::GetCurrentProcessId,
        },
        UI::WindowsAndMessaging::{
            EnumChildWindows, EnumWindows, GetClassNameW, GetWindowThreadProcessId,
            IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT,
            SendMessageTimeoutW, WM_CLOSE, WM_GETTEXT,
        },
    },
    core::BOOL,
};

/// 查询当前登录会话中正在运行的所有 Origin64.exe PID。
pub fn find_origin_pids() -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let mut own_session = 0u32;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut own_session).is_err() {
            return pids;
        }
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("Origin64.exe") {
                    let mut other_session = 0u32;
                    if ProcessIdToSessionId(entry.th32ProcessID, &mut other_session).is_ok()
                        && other_session == own_session
                    {
                        pids.push(entry.th32ProcessID);
                    }
                }
                match Process32NextW(snap, &mut entry) {
                    Ok(()) => {}
                    Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
                    Err(_) => break,
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    pids.sort_unstable();
    pids
}

fn hwnd_class(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

/// 使用带超时的 SendMessageTimeoutW 安全读取跨进程窗口文本，防止挂起弹窗卡死调用线程。
fn safe_window_text(h: HWND, timeout_ms: u32) -> Result<String, u32> {
    let mut buf = vec![0u16; 256];
    let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
    loop {
        let rem = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if rem == 0 {
            return Err(ERROR_TIMEOUT.0);
        }
        let step_ms = rem.min(40) as u32;
        let mut written = 0usize;
        unsafe { SetLastError(ERROR_SUCCESS) };
        let rc = unsafe {
            SendMessageTimeoutW(
                h,
                WM_GETTEXT,
                WPARAM(buf.len()),
                LPARAM(buf.as_mut_ptr() as isize),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                step_ms,
                Some(&mut written),
            )
        };
        if rc.0 == 0 {
            return Err(unsafe { GetLastError().0 });
        }
        if written < buf.len().saturating_sub(1) {
            buf.truncate(written);
            return Ok(String::from_utf16_lossy(&buf));
        }
        if buf.len() >= 16384 {
            return Err(ERROR_INSUFFICIENT_BUFFER.0);
        }
        buf.resize(buf.len() * 2, 0);
    }
}

struct EnumDialogCtx<'a> {
    pids: &'a [u32],
    found: Vec<(u32, HWND)>,
}

unsafe extern "system" fn enum_top_dialogs(w: HWND, ctx: LPARAM) -> BOOL {
    unsafe {
        let state = &mut *(ctx.0 as *mut EnumDialogCtx<'_>);
        let mut pid = 0u32;
        if GetWindowThreadProcessId(w, Some(&mut pid)) > 0
            && state.pids.contains(&pid)
            && IsWindowVisible(w).as_bool()
            && hwnd_class(w) == "#32770"
        {
            state.found.push((pid, w));
        }
    }
    BOOL(1)
}

unsafe extern "system" fn enum_child_cb(w: HWND, ctx: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(ctx.0 as *mut Vec<HWND>);
        if out.len() >= 64 {
            return BOOL(0);
        }
        out.push(w);
    }
    BOOL(1)
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct InspectedDialog {
    pub pid: u32,
    pub hwnd_raw: usize,
    pub hwnd: HWND,
    pub title: String,
    pub message: String,
    pub is_start_center: bool,
    pub is_known_warning: bool,
}

/// 枚举并检查指定 Origin64.exe 进程的可见 #32770 弹窗（跳过开始中心 / OCef 浏览器窗口）。
pub fn inspect_origin_dialogs(pids: &[u32]) -> Vec<InspectedDialog> {
    if pids.is_empty() {
        return Vec::new();
    }
    let mut ctx = EnumDialogCtx {
        pids,
        found: Vec::new(),
    };
    let _ = unsafe { EnumWindows(Some(enum_top_dialogs), LPARAM(&mut ctx as *mut _ as isize)) };

    let mut out = Vec::new();
    for (pid, hwnd) in ctx.found {
        let title = safe_window_text(hwnd, 80).unwrap_or_default();
        let mut children = Vec::with_capacity(16);
        let _ = unsafe {
            EnumChildWindows(
                Some(hwnd),
                Some(enum_child_cb),
                LPARAM(&mut children as *mut _ as isize),
            )
        };

        let mut is_ocef = title.trim() == "开始" || title.contains("OCefClientRoot");
        let mut body_parts = Vec::new();
        for c in children {
            let cls = hwnd_class(c);
            if cls.starts_with("OCef") {
                is_ocef = true;
            }
            if cls.eq_ignore_ascii_case("Static")
                && let Ok(t) = safe_window_text(c, 60)
            {
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    body_parts.push(trimmed.to_owned());
                }
            }
        }
        if is_ocef {
            continue;
        }
        let message = body_parts.join(" | ");
        let combined = format!("{} {}", title, message);
        let is_known_warning = is_safe_warning_dialog(&title, &combined);
        out.push(InspectedDialog {
            pid,
            hwnd_raw: hwnd.0 as usize,
            hwnd,
            title,
            message,
            is_start_center: false,
            is_known_warning,
        });
    }
    out
}

fn is_safe_warning_dialog(_title: &str, combined: &str) -> bool {
    combined.contains("指定的图层框架太小不可接受")
        || combined
            .to_ascii_lowercase()
            .contains("specified layer frame is too small")
}

/// 显式关闭当前可见的已知 Origin 告警弹窗（对应 `origin2027 dismiss`）。
pub fn dismiss_origin_dialogs(pids: &[u32]) -> (Vec<ModalAlert>, usize, usize) {
    let dialogs = inspect_origin_dialogs(pids);
    let mut alerts = Vec::new();
    let mut closed = 0usize;

    for d in dialogs {
        if d.is_known_warning {
            let posted =
                unsafe { PostMessageW(Some(d.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
            let action = if posted {
                closed += 1;
                "requested"
            } else {
                "close_failed"
            };
            alerts.push(ModalAlert {
                pid: d.pid,
                hwnd: d.hwnd_raw.to_string(),
                phase: "dismiss".to_owned(),
                title: d.title,
                message: d.message,
                action: action.to_owned(),
            });
        } else {
            alerts.push(ModalAlert {
                pid: d.pid,
                hwnd: d.hwnd_raw.to_string(),
                phase: "dismiss".to_owned(),
                title: d.title,
                message: d.message,
                action: "blocked".to_owned(),
            });
        }
    }
    if closed > 0 {
        thread::sleep(Duration::from_millis(120));
    }
    let current = inspect_origin_dialogs(pids);
    let mut confirmed = 0;
    for alert in &mut alerts {
        if alert.action == "requested"
            && !current
                .iter()
                .any(|d| d.pid == alert.pid && d.hwnd_raw.to_string() == alert.hwnd)
        {
            confirmed += 1;
            alert.action = "closed".to_owned();
        }
    }
    (alerts, confirmed, current.len())
}

/// COM 调用期间 150 ms 周期并发看门狗：只观察，不向窗口发送关闭消息。
pub struct DialogWatchdog {
    stop_tx: Option<mpsc::Sender<()>>,
    handle: Option<JoinHandle<()>>,
    records: Arc<Mutex<Vec<ModalAlert>>>,
}

impl DialogWatchdog {
    /// 启动并发看门狗。
    pub fn start(pids: Vec<u32>, phase: &'static str) -> Self {
        let records = Arc::new(Mutex::new(Vec::new()));
        let rec_clone = Arc::clone(&records);
        let (stop_tx, stop_rx) = mpsc::channel();

        let handle = thread::spawn(move || {
            let mut seen_sent: HashSet<usize> = HashSet::new();
            loop {
                match stop_rx.recv_timeout(Duration::from_millis(150)) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let dialogs = inspect_origin_dialogs(&pids);
                        for d in dialogs {
                            if seen_sent.contains(&d.hwnd_raw) {
                                continue;
                            }
                            seen_sent.insert(d.hwnd_raw);
                            if let Ok(mut guard) = rec_clone.lock() {
                                guard.push(ModalAlert {
                                    pid: d.pid,
                                    hwnd: d.hwnd_raw.to_string(),
                                    phase: phase.to_owned(),
                                    title: d.title,
                                    message: d.message,
                                    action: "observed".to_owned(),
                                });
                            }
                        }
                    }
                }
            }
        });

        Self {
            stop_tx: Some(stop_tx),
            handle: Some(handle),
            records,
        }
    }

    /// 停止看门狗并收集全部弹窗记录。
    pub fn stop(mut self) -> Vec<ModalAlert> {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.records.lock().map(|g| g.clone()).unwrap_or_default()
    }
}
