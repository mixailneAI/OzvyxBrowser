//! Win32 presentation for the native renderer.
//!
//! All GDI calls stay on the event-loop thread. softbuffer's Win32 backend
//! allocates device contexts on another thread, which can minimize a window
//! that also contains a WebView2 child.

use std::{mem, ptr};

use tao::{dpi::PhysicalSize, platform::windows::WindowExtWindows, window::Window};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi};

const ZERO_QUAD: Gdi::RGBQUAD = Gdi::RGBQUAD {
    rgbBlue: 0,
    rgbGreen: 0,
    rgbRed: 0,
    rgbReserved: 0,
};

#[repr(C)]
struct BitmapInfo {
    header: Gdi::BITMAPINFOHEADER,
    colors: [Gdi::RGBQUAD; 3],
}

pub fn present(window: &Window, pixels: &[u32], size: PhysicalSize<u32>) -> Result<(), String> {
    let width = size.width as i32;
    let height = size.height as i32;
    if width <= 0 || height <= 0 {
        return Ok(());
    }
    let expected = width as usize * height as usize;
    if pixels.len() != expected {
        return Err(format!(
            "Native framebuffer size mismatch: expected {}, got {}",
            expected,
            pixels.len()
        ));
    }

    let hwnd: HWND = window.hwnd() as _;
    present_hwnd(hwnd, pixels, width, height)
}

fn present_hwnd(hwnd: HWND, pixels: &[u32], width: i32, height: i32) -> Result<(), String> {
    unsafe {
        let window_dc = Gdi::GetDC(hwnd);
        if window_dc.is_null() {
            return Err(last_error("GetDC failed"));
        }

        let memory_dc = Gdi::CreateCompatibleDC(window_dc);
        let mut bitmap = ptr::null_mut();
        let mut old_object = ptr::null_mut();
        let result = (|| {
            if memory_dc.is_null() {
                return Err(last_error("CreateCompatibleDC failed"));
            }

            let info = BitmapInfo {
                header: Gdi::BITMAPINFOHEADER {
                    biSize: mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: Gdi::BI_BITFIELDS,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                colors: [
                    Gdi::RGBQUAD {
                        rgbRed: 0xff,
                        ..ZERO_QUAD
                    },
                    Gdi::RGBQUAD {
                        rgbGreen: 0xff,
                        ..ZERO_QUAD
                    },
                    Gdi::RGBQUAD {
                        rgbBlue: 0xff,
                        ..ZERO_QUAD
                    },
                ],
            };
            let mut pixel_pointer: *mut u32 = ptr::null_mut();
            bitmap = Gdi::CreateDIBSection(
                memory_dc,
                &info as *const BitmapInfo as *const _,
                Gdi::DIB_RGB_COLORS,
                &mut pixel_pointer as *mut *mut u32 as _,
                ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || pixel_pointer.is_null() {
                return Err(last_error("CreateDIBSection failed"));
            }

            old_object = Gdi::SelectObject(memory_dc, bitmap);
            if old_object.is_null() {
                return Err(last_error("SelectObject failed"));
            }
            ptr::copy_nonoverlapping(pixels.as_ptr(), pixel_pointer, pixels.len());
            let copied = Gdi::BitBlt(
                window_dc,
                0,
                0,
                width,
                height,
                memory_dc,
                0,
                0,
                Gdi::SRCCOPY,
            );
            if copied == 0 {
                return Err(last_error("BitBlt failed"));
            }
            Ok(())
        })();

        if !old_object.is_null() && !memory_dc.is_null() {
            Gdi::SelectObject(memory_dc, old_object);
        }
        if !bitmap.is_null() {
            Gdi::DeleteObject(bitmap);
        }
        if !memory_dc.is_null() {
            Gdi::DeleteDC(memory_dc);
        }
        Gdi::ReleaseDC(hwnd, window_dc);
        result
    }
}

fn last_error(message: &str) -> String {
    format!("{}: {}", message, std::io::Error::last_os_error())
}
