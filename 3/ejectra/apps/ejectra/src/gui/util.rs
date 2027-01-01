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

pub fn kind_icon(kind: DeviceKind) -> SHSTOCKICONID {
    match kind {
        DeviceKind::UsbDisk | DeviceKind::UsbCardReader => SIID_DRIVEREMOVE,
        DeviceKind::Optical => SIID_DRIVECD,
        _ => SIID_DRIVEFIXED,
    }
}

/// Ikona urządzenia: własna (`plik.ico` albo `plik.dll,3`), a gdy jej brak — systemowa.
/// Zwrócony uchwyt należy do wywołującego.
pub fn device_icon(custom: Option<&str>, kind: DeviceKind) -> HICON {
    custom
        .and_then(load_icon)
        .unwrap_or_else(|| stock_icon(kind_icon(kind), false))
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
    unsafe {
        let icon = LoadImageW(
            instance(),
            std::ptr::dangling::<u16>(),
            IMAGE_ICON,
            size,
            size,
            0,
        );
        if icon.is_null() {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    }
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
