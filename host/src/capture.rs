//! GDI 抓帧：BitBlt 屏幕 -> 兼容位图 -> GetDIBits 取 BGRA。
//!
//! v0.1 选 GDI 不是因为它快，而是因为它对「虚拟显示器输出」没有特殊要求：
//! 只要 VDD 那块屏被 Windows 当成真显示器合成，BitBlt 就能拿到内容。

use std::ffi::c_void;
use std::io;

use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, SRCCOPY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

fn null_handle<T>() -> T {
    unsafe { std::mem::zeroed() }
}

pub struct Capturer {
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bitmap_in_dc: bool,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    buf: Vec<u8>,
}

impl Capturer {
    /// `x`/`y` 是虚拟桌面坐标系（和 `--list` 打印的一致）。
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> io::Result<Self> {
        if width <= 0 || height <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("显示器尺寸非法: {width}x{height}"),
            ));
        }
        let screen_dc = unsafe { GetDC(null_handle()) };
        if screen_dc == null_handle() {
            return Err(io::Error::last_os_error());
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        if mem_dc == null_handle() {
            unsafe { ReleaseDC(null_handle(), screen_dc) };
            return Err(io::Error::last_os_error());
        }
        let bitmap = unsafe { CreateCompatibleBitmap(screen_dc, width, height) };
        if bitmap == null_handle() {
            unsafe {
                DeleteDC(mem_dc);
                ReleaseDC(null_handle(), screen_dc);
            }
            return Err(io::Error::last_os_error());
        }
        let old_bitmap = unsafe { SelectObject(mem_dc, bitmap as HGDIOBJ) };
        Ok(Self {
            screen_dc,
            mem_dc,
            bitmap,
            old_bitmap,
            bitmap_in_dc: true,
            x,
            y,
            width,
            height,
            buf: vec![0u8; (width as usize) * (height as usize) * 4],
        })
    }

    pub fn dimensions(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    /// 抓一帧，返回 top-down BGRA。
    pub fn grab(&mut self) -> io::Result<&[u8]> {
        let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let _ = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let _ = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        let src_x = self.x - vx;
        let src_y = self.y - vy;

        if !self.bitmap_in_dc {
            unsafe { SelectObject(self.mem_dc, self.bitmap as HGDIOBJ) };
            self.bitmap_in_dc = true;
        }
        let ok = unsafe {
            BitBlt(
                self.mem_dc,
                0,
                0,
                self.width,
                self.height,
                self.screen_dc,
                src_x,
                src_y,
                SRCCOPY,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // GetDIBits 要求位图不被 DC 选中。
        unsafe { SelectObject(self.mem_dc, self.old_bitmap) };
        self.bitmap_in_dc = false;

        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.width,
            biHeight: -self.height, // 负值 = top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: (self.width as u32) * (self.height as u32) * 4,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let lines = unsafe {
            GetDIBits(
                self.mem_dc,
                self.bitmap,
                0,
                self.height as u32,
                self.buf.as_mut_ptr() as *mut c_void,
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        if lines == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(&self.buf)
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        unsafe {
            if self.bitmap_in_dc {
                SelectObject(self.mem_dc, self.old_bitmap);
            }
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.mem_dc);
            ReleaseDC(null_handle(), self.screen_dc);
        }
    }
}

/// 最近邻缩放（够用且无额外依赖）。
pub fn scale_bgra(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return out;
    }
    let need = (sw as usize) * (sh as usize) * 4;
    if src.len() < need {
        return out;
    }
    for y in 0..dh {
        let sy = (y as u64 * sh as u64 / dh as u64) as u32;
        let src_row = (sy as usize) * (sw as usize) * 4;
        let dst_row = (y as usize) * (dw as usize) * 4;
        for x in 0..dw {
            let sx = (x as u64 * sw as u64 / dw as u64) as u32;
            let si = src_row + (sx as usize) * 4;
            let di = dst_row + (x as usize) * 4;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::scale_bgra;

    #[test]
    fn scale_identity_keeps_pixels() {
        let src: Vec<u8> = (0..4 * 4 * 4).map(|i| i as u8).collect();
        let out = scale_bgra(&src, 4, 4, 4, 4);
        assert_eq!(out, src);
    }

    #[test]
    fn scale_down_picks_corners() {
        // 2x2 图，每个像素 BGRA 固定值
        let src = vec![
            1, 1, 1, 255, 2, 2, 2, 255, // 第一行
            3, 3, 3, 255, 4, 4, 4, 255, // 第二行
        ];
        let out = scale_bgra(&src, 2, 2, 1, 1);
        assert_eq!(out, vec![1, 1, 1, 255]);
    }

    #[test]
    fn scale_handles_short_input() {
        let out = scale_bgra(&[0u8; 4], 4, 4, 2, 2);
        assert_eq!(out.len(), 2 * 2 * 4);
        assert!(out.iter().all(|&b| b == 0));
    }
}
