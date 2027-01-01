//! Małe pomocniki Win32.

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use ejectra_core::DeviceKind;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Kopiuje napis do bufora o stałym rozmiarze (z ucięciem i zerem na końcu).
pub fn copy_wide(target: &mut [u16], text: &str) {
    let limit = target.len() - 1;
    let mut n = 0;
    for unit in text.encode_utf16().take(limit) {
        target[n] = unit;
        n += 1;
    }
    target[n] = 0;
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(std::ptr::null()) }
}

/// Skaluje piksele zaprojektowane dla 96 DPI.
pub fn scale(px: i32) -> i32 {
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(std::ptr::null_mut(), dc);
        px * dpi.max(96) / 96
    }
}

/// Czcionka systemowa (Segoe UI), zwykła albo pogrubiona.
pub fn ui_font(bold: bool) -> HFONT {
    unsafe {
        let mut metrics: NONCLIENTMETRICSW = std::mem::zeroed();
        metrics.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            &mut metrics as *mut _ as *mut _,
            0,
        );
        let mut font = metrics.lfMessageFont;
        if bold {
            font.lfWeight = FW_BOLD as i32;
        }
        CreateFontIndirectW(&font)
    }
}

pub fn set_font(hwnd: HWND, font: HFONT) {
    unsafe { SendMessageW(hwnd, WM_SETFONT, font as usize, 1) };
}

/// Systemowa ikona napędu (ta sama, którą pokazuje Eksplorator).
pub fn stock_icon(id: SHSTOCKICONID, small: bool) -> HICON {
    unsafe {
        let mut info: SHSTOCKICONINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHSTOCKICONINFO>() as u32;
        let size = if small {
            SHGSI_SMALLICON
        } else {
            SHGSI_LARGEICON
        };
        if SHGetStockIconInfo(id, SHGSI_ICON | size, &mut info) == 0 && !info.hIcon.is_null() {
            info.hIcon
        } else {
            // Ikona programu jako zapas (kopiowana, bo wywołujący ją niszczy).
            CopyIcon(app_icon(if small { 16 } else { 32 }))
        }
    }
}

/// Numery ikon w zasobach exe (muszą się zgadzać z `build.rs`).
const ICON_APP: usize = 1;
const ICON_PENDRIVE: usize = 2;
const ICON_DISK: usize = 3;
const ICON_CARD: usize = 4;

/// Ikona z zasobów programu dokładnie w żądanym rozmiarze (ostra, bez skalowania).
fn resource_icon(id: usize, size: i32) -> Option<HICON> {
    // MAKEINTRESOURCE: numer zasobu przekazany jako wskaźnik.
    let icon = unsafe { LoadImageW(instance(), id as *const u16, IMAGE_ICON, size, size, 0) };
    (!icon.is_null()).then_some(icon)
}

/// Ikona urządzenia: własna (`plik.ico` albo `plik.dll,3`), a gdy jej brak — nasza
/// (pendrive / dysk zewnętrzny / czytnik kart) lub systemowa dla napędu optycznego.
/// Zwrócony uchwyt należy do wywołującego.
pub fn device_icon(custom: Option<&str>, kind: DeviceKind, removable: bool, size: i32) -> HICON {
    custom.and_then(load_icon).unwrap_or_else(|| {
        let id = match kind {
            DeviceKind::Optical => return stock_icon(SIID_DRIVECD, false),
            DeviceKind::UsbCardReader => ICON_CARD,
            DeviceKind::UsbDisk if removable => ICON_PENDRIVE,
            _ => ICON_DISK,
        };
        resource_icon(id, size).unwrap_or_else(|| stock_icon(SIID_DRIVEREMOVE, false))
    })
}

pub fn load_icon(spec: &str) -> Option<HICON> {
    let (path, index) = match spec.rsplit_once(',') {
        Some((path, n)) => match n.trim().parse::<i32>() {
            Ok(n) => (path, n),
            Err(_) => (spec, 0),
        },
        None => (spec, 0),
    };
    let mut large: HICON = std::ptr::null_mut();
    let found = unsafe {
        ExtractIconExW(
            wide(path).as_ptr(),
            index,
            &mut large,
            std::ptr::null_mut(),
            1,
        )
    };
    (found > 0 && !large.is_null()).then_some(large)
}

pub fn app_icon(size: i32) -> HICON {
    resource_icon(ICON_APP, size)
        .unwrap_or_else(|| unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) })
}

pub fn message(owner: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe {
        MessageBoxW(
            owner,
            wide(text).as_ptr(),
            wide("Ejectra").as_ptr(),
            flags | MB_SETFOREGROUND,
        )
    }
}

pub fn open_folder(path: &std::path::Path) {
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(&path.to_string_lossy()).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}
