use crate::{types::ModalAlert, watch::DialogWatchdog};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    io::{BufRead, BufReader, Read, Write},
    marker::PhantomData,
    mem::ManuallyDrop,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Command, Stdio},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            DISP_E_EXCEPTION, DISP_E_PARAMNOTFOUND, DISP_E_TYPEMISMATCH, HANDLE,
            RPC_E_CALL_REJECTED, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Media::{
            Audio::{CoRegisterMessageFilter, IMessageFilter, IMessageFilter_Impl},
            HTASK,
        },
        System::{
            Com::{
                CLSCTX_LOCAL_SERVER, CLSIDFromProgID, COINIT_APARTMENTTHREADED, CoCreateInstance,
                CoInitializeEx, CoUninitialize, DISPATCH_FLAGS, DISPATCH_METHOD,
                DISPATCH_PROPERTYGET, DISPPARAMS, EXCEPINFO, IDispatch, INTERFACEINFO,
                PENDINGMSG_WAITDEFPROCESS, SERVERCALL_ISHANDLED, SERVERCALL_REJECTED,
                SERVERCALL_RETRYLATER,
            },
            Threading::{CREATE_NO_WINDOW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
            Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_R8},
        },
    },
    core::{BSTR, Error, GUID, HRESULT, PCWSTR, implement, w},
};

const LCID: u32 = 0x0400;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkerRequest {
    Status,
    LtQuery {
        exec: Option<String>,
        get_str: Option<String>,
        get_var: Option<String>,
    },
    RunWrapper {
        wrapper_path_slash: String,
        receipt_path: std::path::PathBuf,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerResponse {
    pub ok: bool,
    pub error: Option<String>,
    pub hresult: Option<String>,
    pub detail: Option<String>,
    pub origin_version: Option<String>,
    pub project_path: Option<String>,
    pub sdo: Option<f64>,
    pub modified: Option<bool>,
    pub exec_ok: Option<bool>,
    pub str_val: Option<String>,
    pub var_val: Option<f64>,
}

impl WorkerResponse {
    fn err(code: &str, hresult: Option<HRESULT>, detail: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(code.to_owned()),
            hresult: hresult.map(|h| format!("0x{:08X}", h.0 as u32)),
            detail: Some(detail.into()),
            origin_version: None,
            project_path: None,
            sdo: None,
            modified: None,
            exec_ok: None,
            str_val: None,
            var_val: None,
        }
    }
}

#[derive(Debug)]
pub struct SupervisedResult {
    pub timed_out: bool,
    pub response: Option<WorkerResponse>,
    pub modal_alerts: Vec<ModalAlert>,
    pub worker_stderr: String,
}

pub fn run_supervised(
    req: &WorkerRequest,
    origin_pids: Vec<u32>,
    timeout_sec: u64,
    phase: &'static str,
) -> Result<SupervisedResult, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let mut child = Command::new(exe)
        .arg("--internal-com-worker")
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn com worker failed: {e}"))?;

    let timeout_ms = timeout_sec.saturating_mul(1000).min((u32::MAX - 1) as u64) as u32;
    let payload = serde_json::to_string(&(req, timeout_ms))
        .map_err(|e| format!("serialize req failed: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{payload}");
        let _ = stdin.flush();
    }

    // 先排空管道，较长的 LabTalk 返回值可能超过 Windows 管道缓冲区。
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let output = thread::spawn(move || {
        let mut s = String::new();
        stdout.read_to_string(&mut s).map(|_| s)
    });
    let errors = thread::spawn(move || {
        let mut s = String::new();
        stderr.read_to_string(&mut s).map(|_| s)
    });
    let watchdog = DialogWatchdog::start(origin_pids, phase);
    let raw_handle = HANDLE(child.as_raw_handle());
    let wait_rc = unsafe { WaitForSingleObject(raw_handle, timeout_ms) };
    let modal_alerts = watchdog.stop();

    if wait_rc == WAIT_TIMEOUT {
        let _ = child.kill();
        let _ = unsafe { WaitForSingleObject(raw_handle, 3000) };
        let _ = child.wait();
        return Ok(SupervisedResult {
            timed_out: true,
            response: None,
            modal_alerts,
            worker_stderr: String::new(),
        });
    }

    if wait_rc != WAIT_OBJECT_0 {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!(
            "WaitForSingleObject returned unexpected code 0x{:X}",
            wait_rc.0
        ));
    }

    let _ = child.wait();
    let stdout_str = output
        .join()
        .map_err(|_| "stdout thread failed")?
        .map_err(|e| e.to_string())?;
    let stderr_str = errors
        .join()
        .map_err(|_| "stderr thread failed")?
        .map_err(|e| e.to_string())?;

    let trimmed = stdout_str.trim();
    let response = if trimmed.is_empty() {
        None
    } else {
        let last_line = trimmed.lines().last().unwrap_or(trimmed);
        serde_json::from_str::<WorkerResponse>(last_line).ok()
    };

    Ok(SupervisedResult {
        timed_out: false,
        response,
        modal_alerts,
        worker_stderr: stderr_str,
    })
}

pub fn run_worker_main() -> i32 {
    let mut line = String::new();
    let mut reader = BufReader::new(std::io::stdin());
    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
        emit_worker(&WorkerResponse::err("worker_io", None, "empty request"));
        return 1;
    }
    let (req, timeout_ms): (WorkerRequest, u32) = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(e) => {
            emit_worker(&WorkerResponse::err("worker_parse", None, format!("{e}")));
            return 1;
        }
    };

    let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
    let resp = execute_worker_request(&req, deadline);
    let exit_code = if resp.ok { 0 } else { 1 };
    emit_worker(&resp);
    exit_code
}

fn emit_worker(resp: &WorkerResponse) {
    if let Ok(s) = serde_json::to_string(resp) {
        println!("{s}");
        let _ = std::io::stdout().flush();
    }
}

struct Sta(PhantomData<Rc<()>>);

impl Sta {
    fn enter() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Sta {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[implement(IMessageFilter)]
struct BusyFilter {
    until: Instant,
    attempt: Rc<Cell<usize>>,
}

impl IMessageFilter_Impl for BusyFilter_Impl {
    fn HandleInComingCall(&self, _: u32, _: HTASK, _: u32, _: *const INTERFACEINFO) -> u32 {
        SERVERCALL_ISHANDLED.0 as u32
    }

    fn MessagePending(&self, _: HTASK, _: u32, _: u32) -> u32 {
        PENDINGMSG_WAITDEFPROCESS.0 as u32
    }

    fn RetryRejectedCall(&self, _: HTASK, _: u32, why: u32) -> u32 {
        if why != SERVERCALL_RETRYLATER.0 as u32 && why != SERVERCALL_REJECTED.0 as u32 {
            return u32::MAX;
        }
        let i = self.attempt.get();
        let Some(&ms) = [100u32, 200, 400, 800].get(i) else {
            return u32::MAX;
        };
        if self.until.saturating_duration_since(Instant::now()) <= Duration::from_millis(ms as u64)
        {
            return u32::MAX;
        }
        self.attempt.set(i + 1);
        ms
    }
}

struct MessageFilterGuard {
    prev: Option<IMessageFilter>,
}

impl MessageFilterGuard {
    fn register(budget: Duration) -> Option<Self> {
        let filter: IMessageFilter = BusyFilter {
            until: Instant::now() + budget,
            attempt: Rc::new(Cell::new(0)),
        }
        .into();
        let mut prev = None;
        if unsafe { CoRegisterMessageFilter(&filter, Some(&mut prev)) }.is_ok() {
            Some(Self { prev })
        } else {
            None
        }
    }
}

impl Drop for MessageFilterGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CoRegisterMessageFilter(self.prev.as_ref(), None);
        }
    }
}

struct ExcepWrap(EXCEPINFO);

impl Drop for ExcepWrap {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.0.bstrSource);
            ManuallyDrop::drop(&mut self.0.bstrDescription);
            ManuallyDrop::drop(&mut self.0.bstrHelpFile);
        }
    }
}

struct OriginApp {
    app: IDispatch,
    id_execute: i32,
    id_ltstr: i32,
    id_ltvar: i32,
    id_is_modified: i32,
}

impl OriginApp {
    fn connect(isolated: bool) -> Result<Self, (HRESULT, String)> {
        let prog_id = if isolated {
            w!("Origin.Application")
        } else {
            w!("Origin.ApplicationSI")
        };
        let clsid = unsafe { CLSIDFromProgID(prog_id) }
            .map_err(|e| (e.code(), format!("CLSIDFromProgID(Origin COM): {e}")))?;
        let app: IDispatch = unsafe { CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER) }
            .map_err(|e| (e.code(), format!("CoCreateInstance(Origin COM): {e}")))?;
        let id_execute = lookup(&app, w!("Execute"))?;
        let id_ltstr = lookup(&app, w!("LTStr"))?;
        let id_ltvar = lookup(&app, w!("LTVar"))?;
        let id_is_modified = lookup(&app, w!("IsModified"))?;
        Ok(Self {
            app,
            id_execute,
            id_ltstr,
            id_ltvar,
            id_is_modified,
        })
    }

    fn execute(&self, cmd: &str) -> Result<bool, (HRESULT, String)> {
        let v = invoke_retry(&self.app, self.id_execute, DISPATCH_METHOD, Some(cmd))?;
        read_bool(&v).map_err(|e| (e.code(), format!("Execute return type mismatch: {e}")))
    }

    fn lt_str(&self, var: &str) -> Result<String, (HRESULT, String)> {
        let v = invoke_retry(&self.app, self.id_ltstr, DISPATCH_PROPERTYGET, Some(var))?;
        read_string(&v).map_err(|m| (DISP_E_TYPEMISMATCH, format!("LTStr({var}): {m}")))
    }

    fn lt_var(&self, var: &str) -> Result<f64, (HRESULT, String)> {
        let v = invoke_retry(&self.app, self.id_ltvar, DISPATCH_PROPERTYGET, Some(var))?;
        read_number(&v).map_err(|e| (e.code(), format!("LTVar({var}): {e}")))
    }

    fn is_modified(&self) -> Result<bool, (HRESULT, String)> {
        let v = invoke_retry(&self.app, self.id_is_modified, DISPATCH_PROPERTYGET, None)?;
        read_bool(&v).map_err(|e| (e.code(), format!("IsModified: {e}")))
    }
}

fn lookup(app: &IDispatch, name: PCWSTR) -> Result<i32, (HRESULT, String)> {
    let mut id = -1;
    unsafe { app.GetIDsOfNames(&GUID::zeroed(), &name, 1, LCID, &mut id) }
        .map_err(|e| (e.code(), format!("GetIDsOfNames failed: {e}")))?;
    Ok(id)
}

fn invoke_retry(
    app: &IDispatch,
    id: i32,
    flags: DISPATCH_FLAGS,
    arg: Option<&str>,
) -> Result<VARIANT, (HRESULT, String)> {
    let backoffs = [100u64, 200, 400, 800];
    for attempt in 0..=backoffs.len() {
        match invoke_once(app, id, flags, arg) {
            Ok(v) => return Ok(v),
            Err((hr, _msg)) if hr == RPC_E_CALL_REJECTED && attempt < backoffs.len() => {
                thread::sleep(Duration::from_millis(backoffs[attempt]));
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn invoke_once(
    app: &IDispatch,
    id: i32,
    flags: DISPATCH_FLAGS,
    arg: Option<&str>,
) -> Result<VARIANT, (HRESULT, String)> {
    let mut input = arg.map(VARIANT::from);
    let count = u32::from(input.is_some());
    let dp = DISPPARAMS {
        rgvarg: input.as_mut().map_or(std::ptr::null_mut(), |v| v),
        cArgs: count,
        ..Default::default()
    };
    let mut out = VARIANT::default();
    let mut ex = ExcepWrap(EXCEPINFO::default());
    let mut bad = u32::MAX;
    let call = unsafe {
        app.Invoke(
            id,
            &GUID::zeroed(),
            LCID,
            flags,
            &dp,
            Some(&mut out),
            Some(&mut ex.0),
            Some(&mut bad),
        )
    };
    if let Err(e) = call {
        let hr = e.code();
        if hr == DISP_E_EXCEPTION
            && let Some(fill) = ex.0.pfnDeferredFillIn.take()
        {
            unsafe {
                let _ = fill(&mut ex.0);
            }
        }
        let desc = String::from_utf16_lossy(&ex.0.bstrDescription);
        let src = String::from_utf16_lossy(&ex.0.bstrSource);
        let extra = if !desc.is_empty() || !src.is_empty() {
            format!(" [{src}: {desc}]")
        } else if matches!(hr, DISP_E_TYPEMISMATCH | DISP_E_PARAMNOTFOUND) && bad < dp.cArgs {
            format!(" [bad_arg={}]", dp.cArgs - 1 - bad)
        } else {
            String::new()
        };
        return Err((hr, format!("COM Invoke failed ({e}){extra}")));
    }
    Ok(out)
}

fn read_string(v: &VARIANT) -> Result<String, &'static str> {
    if v.vt() != VT_BSTR {
        return Err("unexpected_vt");
    }
    let b: &BSTR = unsafe { &v.Anonymous.Anonymous.Anonymous.bstrVal };
    String::from_utf16(b).map_err(|_| "invalid_utf16")
}

fn read_bool(v: &VARIANT) -> windows::core::Result<bool> {
    if v.vt() != VT_BOOL {
        return Err(Error::from_hresult(DISP_E_TYPEMISMATCH));
    }
    bool::try_from(v)
}

fn read_number(v: &VARIANT) -> windows::core::Result<f64> {
    if v.vt() != VT_R8 {
        return Err(Error::from_hresult(DISP_E_TYPEMISMATCH));
    }
    f64::try_from(v)
}

pub(crate) fn read_owner(path: &Path) -> Option<serde_json::Value> {
    use std::io::Read;
    let file = std::fs::File::open(path.with_extension("owner")).ok()?;
    let mut bytes = Vec::new();
    file.take(1025).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 1024 {
        return None;
    }
    let value = serde_json::from_slice(&bytes).ok()?;
    private_pid(path, &value)?;
    Some(value)
}

fn private_pid(path: &Path, receipt: &serde_json::Value) -> Option<u32> {
    let run_id = path.file_stem()?.to_str()?.strip_prefix("_rcpt_")?;
    if run_id.is_empty() || receipt["run_id"] != run_id || receipt["private_instance"] != true {
        return None;
    }
    u32::try_from(receipt["pid"].as_u64()?)
        .ok()
        .filter(|&pid| pid != 0)
}

/// 在请求退出前固定进程对象，只申请等待权限，避免退出后按已复用的 PID 查找。
fn open_for_exit(pid: u32) -> windows::core::Result<OwnedHandle> {
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }?;
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn wait_for_exit(process: &OwnedHandle, timeout_ms: u32) -> windows::core::Result<bool> {
    match unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), timeout_ms) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(Error::from_thread()),
    }
}

fn execute_worker_request(req: &WorkerRequest, deadline: Instant) -> WorkerResponse {
    let sta = match Sta::enter() {
        Ok(s) => s,
        Err(e) => {
            return WorkerResponse::err(
                "com_error",
                Some(e.code()),
                format!("CoInitializeEx: {e}"),
            );
        }
    };
    let filter = MessageFilterGuard::register(Duration::from_secs(10));
    let app = match OriginApp::connect(matches!(req, WorkerRequest::RunWrapper { .. })) {
        Ok(a) => a,
        Err((hr, msg)) => return WorkerResponse::err("com_error", Some(hr), msg),
    };

    match req {
        WorkerRequest::Status => {
            let ver = match app.lt_var("@V") {
                Ok(v) if v > 0.0 => format!("{v:.6}"),
                _ => return WorkerResponse::err("com_error", None, "Cannot read Origin version"),
            };
            let proj = app.lt_str("%G").unwrap_or_default();
            let sdo = app.lt_var("@SDO").ok();
            let modified = app.is_modified().ok();
            WorkerResponse {
                ok: true,
                error: None,
                hresult: None,
                detail: None,
                origin_version: Some(ver),
                project_path: Some(proj),
                sdo,
                modified,
                exec_ok: None,
                str_val: None,
                var_val: None,
            }
        }
        WorkerRequest::LtQuery {
            exec,
            get_str,
            get_var,
        } => {
            let mut exec_ok = None;
            if let Some(code) = exec {
                match app.execute(code) {
                    Ok(true) => exec_ok = Some(true),
                    Ok(false) => {
                        return WorkerResponse::err(
                            "lt_failed",
                            None,
                            "Origin rejected the LabTalk statement",
                        );
                    }
                    Err((hr, msg)) => return WorkerResponse::err("com_error", Some(hr), msg),
                }
            }
            let str_val = match get_str {
                Some(var) => match app.lt_str(var) {
                    Ok(s) => Some(s),
                    Err((hr, msg)) => return WorkerResponse::err("com_error", Some(hr), msg),
                },
                None => None,
            };
            let var_val = match get_var {
                Some(var) => match app.lt_var(var) {
                    Ok(n) => Some(n),
                    Err((hr, msg)) => return WorkerResponse::err("com_error", Some(hr), msg),
                },
                None => None,
            };
            WorkerResponse {
                ok: true,
                error: None,
                hresult: None,
                detail: None,
                origin_version: None,
                project_path: None,
                sdo: None,
                modified: None,
                exec_ok,
                str_val,
                var_val,
            }
        }
        WorkerRequest::RunWrapper {
            wrapper_path_slash,
            receipt_path,
        } => {
            let cmd = format!("run -pyf \"{wrapper_path_slash}\";");
            let executed = app.execute(&cmd);
            let receipt = read_owner(receipt_path);
            if let Some(pid) = receipt.as_ref().and_then(|r| private_pid(receipt_path, r)) {
                let process = open_for_exit(pid);
                let exit = lookup(&app.app, w!("Exit"))
                    .and_then(|id| invoke_retry(&app.app, id, DISPATCH_METHOD, None))
                    .and_then(|v| read_bool(&v).map_err(|e| (e.code(), e.to_string())));
                // Exit 返回 true 只表示请求已接受。保留代理或 STA 可能阻止服务器退出。
                drop(app);
                drop(filter);
                drop(sta);
                if !matches!(exit, Ok(true)) {
                    return WorkerResponse::err(
                        "exit_failed",
                        None,
                        format!("Origin could not close the private instance: {exit:?}"),
                    );
                }
                let remaining_ms = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis() as u32;
                match process.and_then(|handle| wait_for_exit(&handle, remaining_ms)) {
                    Ok(true) => {}
                    Ok(false) => {
                        return WorkerResponse::err(
                            "timeout",
                            None,
                            format!(
                                "Timed out waiting for private Origin PID {pid} to exit; it may still be running"
                            ),
                        );
                    }
                    Err(e) => {
                        return WorkerResponse::err(
                            "exit_wait_failed",
                            Some(e.code()),
                            format!("Could not confirm exit of private Origin PID {pid}: {e}"),
                        );
                    }
                }
            } else if matches!(executed, Ok(true)) && !receipt_path.is_file() {
                return WorkerResponse::err(
                    "receipt_missing",
                    None,
                    "Wrapper did not confirm a private Origin process for this run",
                );
            }
            match executed {
                Ok(false) => WorkerResponse::err("lt_failed", None, "Origin rejected run -pyf"),
                Ok(b) => WorkerResponse {
                    ok: true,
                    error: None,
                    hresult: None,
                    detail: None,
                    origin_version: None,
                    project_path: None,
                    sdo: None,
                    modified: None,
                    exec_ok: Some(b),
                    str_val: None,
                    var_val: None,
                },
                Err((hr, msg)) => WorkerResponse::err("com_error", Some(hr), msg),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_current_private_receipt_identifies_process() {
        let path = Path::new("_rcpt_current.json");
        let mut receipt = json!({"run_id":"current", "pid":42, "ok":false});
        assert_eq!(private_pid(path, &receipt), None);
        receipt["private_instance"] = json!(true);
        assert_eq!(private_pid(path, &receipt), Some(42));
        assert_eq!(private_pid(Path::new("_rcpt_stale.json"), &receipt), None);
        for pid in [
            json!(null),
            json!(0),
            json!(-1),
            json!(4294967296u64),
            json!("42"),
        ] {
            receipt["pid"] = pid;
            assert_eq!(private_pid(path, &receipt), None);
        }
        assert!(open_for_exit(0).is_err());
    }

    #[test]
    fn ownership_survives_incomplete_receipt_and_rejects_foreign_or_oversized_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("_rcpt_local.json");
        let owner = path.with_extension("owner");
        let data = json!({"run_id":"local","pid":42,"private_instance":true,"phase":"save"});
        std::fs::write(&owner, data.to_string()).unwrap();
        assert_eq!(read_owner(&path), Some(data));
        assert!(read_owner(&dir.path().join("_rcpt_old.json")).is_none());
        std::fs::write(&owner, vec![0_u8; 1025]).unwrap();
        assert!(read_owner(&path).is_none());
    }

    #[test]
    fn wait_observes_child_exit_without_terminating_it() {
        let mut child = Command::new("cmd.exe")
            .args(["/d", "/q", "/c", "set /p value="])
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let handle = open_for_exit(child.id()).unwrap();
        assert!(!wait_for_exit(&handle, 10).unwrap());
        assert!(child.try_wait().unwrap().is_none());
        writeln!(child.stdin.take().unwrap(), "done").unwrap();
        assert!(wait_for_exit(&handle, 5000).unwrap());
        assert!(child.wait().unwrap().success());
        assert!(wait_for_exit(&handle, 0).unwrap());
    }
}
