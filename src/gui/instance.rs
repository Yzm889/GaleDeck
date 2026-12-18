//! Process-wide GUI ownership.
//!
//! A named kernel mutex, rather than a window-name check, is the authority:
//! it is race-free, scoped to the current Windows session, and released by
//! the kernel even if the owning process crashes. The window lookup is only
//! used afterwards to bring the existing UI to the foreground.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, IsIconic, IsWindowVisible, MessageBoxW, SetForegroundWindow,
    ShowWindow, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, SW_RESTORE, SW_SHOW,
};

const INSTANCE_MUTEX: &str = "Local\\GaleDeck.PerformanceCenter.SingleInstance";
const WINDOW_CLASS: &str = "GaleDeckNativeWindow";
const NOTICE_CAPTION: &str = "GaleDeck · 已有实例在运行";
pub const NOTICE_TEXT: &str = "GaleDeck 已经在运行，无需重复启动。\n\n为避免多个实例同时控制风扇和显卡，本次启动已取消。\n\n已尝试切换到现有窗口；如未显示，请单击任务栏或系统托盘中的 GaleDeck 图标。";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Owning handle for the sole GUI instance in this Windows session.
pub struct InstanceGuard {
    handle: HANDLE,
}

impl InstanceGuard {
    /// Returns `Ok(None)` when another instance already owns the mutex.
    pub fn acquire() -> Result<Option<Self>, String> {
        Self::acquire_named(INSTANCE_MUTEX)
    }

    fn acquire_named(name: &str) -> Result<Option<Self>, String> {
        let name = wide(name);
        unsafe {
            match CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
                Ok(handle) => {
                    let last = GetLastError();
                    if last == ERROR_ALREADY_EXISTS {
                        // This call still returned its own reference; release it.
                        let _ = CloseHandle(handle);
                        Ok(None)
                    } else {
                        Ok(Some(Self { handle }))
                    }
                }
                // An elevated first instance can expose a mutex that this
                // lower-integrity launcher is not allowed to open. Its
                // existence is already proof that GaleDeck is running.
                Err(error) if (error.code().0 as u32 & 0xFFFF) == ERROR_ACCESS_DENIED.0 => Ok(None),
                Err(error) => Err(format!("创建 GaleDeck 单实例互斥量失败：{error}")),
            }
        }
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Upgrade bridge: releases before the mutex existed are still real GUI
/// instances. Their native window class is stable, including while hidden
/// in the notification area.
pub fn legacy_window_present() -> bool {
    let class = wide(WINDOW_CLASS);
    unsafe {
        FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null())
            .map(|hwnd| !hwnd.0.is_null())
            .unwrap_or(false)
    }
}

/// Non-owning preflight for the unelevated launcher. It releases its probe
/// immediately so the elevated child can become the sole owner.
pub fn already_running() -> Result<bool, String> {
    Ok(InstanceGuard::acquire()?.is_none() || legacy_window_present())
}

/// Bring the existing top-level window back from the tray or the taskbar.
pub fn activate_existing() -> bool {
    let class = wide(WINDOW_CLASS);
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) else {
            return false;
        };
        if hwnd.0.is_null() {
            return false;
        }
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        true
    }
}

/// Explain why this second launch exits. The dialog belongs to this launcher,
/// so it is still shown even when the first instance is elevated or hidden.
pub fn notify_existing_instance() -> bool {
    let activated = activate_existing();
    let text = wide(NOTICE_TEXT);
    let caption = wide(NOTICE_CAPTION);
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
        );
    }
    activated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutex_rejects_second_owner_and_recovers_after_release() {
        let name = format!(
            "Local\\GaleDeck.Test.{}.{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("instance")
        );
        let first = InstanceGuard::acquire_named(&name)
            .expect("mutex creation")
            .expect("first owner");
        assert!(
            InstanceGuard::acquire_named(&name)
                .expect("second probe")
                .is_none(),
            "a second owner must be rejected while the first guard is alive"
        );
        drop(first);
        assert!(
            InstanceGuard::acquire_named(&name)
                .expect("post-release acquire")
                .is_some(),
            "closing the owning handle must release the instance slot"
        );
    }

    #[test]
    fn notice_clearly_explains_the_duplicate_launch() {
        assert!(NOTICE_TEXT.contains("已经在运行"));
        assert!(NOTICE_TEXT.contains("本次启动已取消"));
        assert!(NOTICE_CAPTION.contains("已有实例在运行"));
    }
}
