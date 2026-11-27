//! 显示器枚举（GDI EnumDisplayMonitors）。
//! v0.1 只用它来「认出 VDD 那块虚拟屏」并拿到它的屏幕坐标。

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::mem::size_of;

use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT, TRUE};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};

pub const MONITORINFOF_PRIMARY: u32 = 1;

#[derive(Clone, Debug)]
pub struct Monitor {
    pub index: usize,
    pub device: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

unsafe extern "system" fn enum_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let out = &mut *(data as *mut Vec<Monitor>);
    let mut info: MONITORINFOEXW = std::mem::zeroed();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let as_base = &mut info as *mut MONITORINFOEXW as *mut MONITORINFO;
    if GetMonitorInfoW(hmon, as_base) == 0 {
        return TRUE;
    }
    let name_len = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());
    let device = String::from_utf16_lossy(&info.szDevice[..name_len]);
    let rc = info.monitorInfo.rcMonitor;
    out.push(Monitor {
        index: out.len(),
        device,
        left: rc.left,
        top: rc.top,
        width: rc.right - rc.left,
        height: rc.bottom - rc.top,
        primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
    });
    TRUE
}

pub fn list() -> Vec<Monitor> {
    let mut out: Vec<Monitor> = Vec::new();
    let null_dc: HDC = unsafe { std::mem::zeroed() };
    unsafe {
        EnumDisplayMonitors(
            null_dc,
            std::ptr::null(),
            Some(enum_cb),
            &mut out as *mut Vec<Monitor> as LPARAM,
        );
    }
    out
}
