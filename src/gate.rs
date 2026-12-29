//! 跨进程 OS 命名互斥锁模块（单 Origin 会话串行化排队，支持 WAIT_ABANDONED 接管）。

use std::{marker::PhantomData, rc::Rc, time::Instant};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    core::PCWSTR,
};

/// 跨进程互斥锁名称（仅限当前登录会话，隔离多进程并发调用同一 Origin 实例）。
pub const MUTEX_NAME: &str = "Local\\OriginPro2027_CLI_Mutex";

struct MutexHandle(HANDLE);

impl Drop for MutexHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// 持有跨进程互斥锁的 RAII 守卫（!Send + !Sync，保证释放与获取在同一线程）。
#[allow(dead_code)]
pub struct MutexGuard {
    handle: MutexHandle,
    pub abandoned: bool,
    pub wait_ms: u64,
    _local: PhantomData<Rc<()>>,
}

impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.handle.0);
        }
    }
}

/// 获取互斥锁失败原因。
#[derive(Debug)]
pub struct LockError {
    pub code: &'static str,
    pub win32_err: u32,
    pub wait_ms: u64,
}

/// 获取全局 OriginPro 2027 串行互斥锁。
pub fn acquire(timeout_sec: u64) -> Result<MutexGuard, LockError> {
    acquire_named(MUTEX_NAME, timeout_sec.saturating_mul(1000))
}

/// 获取指定名称的命名互斥锁（便于单元测试独立命名）。
pub fn acquire_named(name: &str, timeout_ms: u64) -> Result<MutexGuard, LockError> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let handle =
        unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }.map_err(|e| LockError {
            code: "lock_failed",
            win32_err: e.code().0 as u32,
            wait_ms: 0,
        })?;
    let wrapped = MutexHandle(handle);

    let clamped_ms = timeout_ms.min((u32::MAX - 1) as u64) as u32;
    let start = Instant::now();
    let rc = unsafe { WaitForSingleObject(wrapped.0, clamped_ms) };
    let wait_ms = start.elapsed().as_millis() as u64;

    match rc {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(MutexGuard {
            handle: wrapped,
            abandoned: rc == WAIT_ABANDONED,
            wait_ms,
            _local: PhantomData,
        }),
        WAIT_TIMEOUT => Err(LockError {
            code: "lock_timeout",
            win32_err: 0,
            wait_ms,
        }),
        WAIT_FAILED => Err(LockError {
            code: "lock_failed",
            win32_err: unsafe { GetLastError().0 },
            wait_ms,
        }),
        other => Err(LockError {
            code: "lock_failed",
            win32_err: other.0,
            wait_ms,
        }),
    }
}
