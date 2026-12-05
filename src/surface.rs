//! A window's picture: a bitmap the size of the window that each frame is drawn into and
//! shown with per-pixel transparency.

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};

/// A memory DC holding a DIB section the size of the window, made once and reused for every
/// frame so hovering doesn't allocate GDI objects on each mouse move.
pub struct Surface {
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Surface {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let (width, height) = (width as i32, height as i32);
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) =
                CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(memory);
                return None;
            };
            let previous = SelectObject(memory, HGDIOBJ(bitmap.0));
            Some(Self {
                memory,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    pub fn present(&self, hwnd: HWND, canvas: &Pixmap, position: POINT) {
        self.present_faded(hwnd, canvas, position, 255);
    }

    /// Shows `canvas` as a whole `opacity` see-through.
    pub fn present_faded(&self, hwnd: HWND, canvas: &Pixmap, position: POINT, opacity: u8) {
        let len = (self.width * self.height * 4) as usize;
        let target = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        for (dst, src) in target
            .chunks_exact_mut(4)
            .zip(canvas.data().chunks_exact(4))
        {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
        self.fade(hwnd, position, opacity);
    }

    /// Shows what was last presented again, as a whole `opacity` see-through: a fade costs
    /// no drawing.
    pub fn fade(&self, hwnd: HWND, position: POINT, opacity: u8) {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let source = POINT::default();
        unsafe {
            let screen = GetDC(None);
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(screen),
                Some(&position),
                Some(&size),
                Some(self.memory),
                Some(&source),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memory, self.previous);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.memory);
        }
    }
}
