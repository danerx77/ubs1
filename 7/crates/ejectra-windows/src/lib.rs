//! Ejectra Windows — implementacja providera oparta o publiczne API Win32.
//!
//! Świadomie BEZ crate `windows-rs` i BEZ własnego drivera jądrowego:
//! * cała powierzchnia FFI to kilkanaście funkcji z `kernel32`/`setupapi`/`cfgmgr32`/
//!   `rstrtmgr`/`user32`/`advapi32`, zadeklarowanych ręcznie i audytowalnie (moduł `platform`),
//! * wysuwanie robi sam Windows (`CM_Request_Device_EjectW` — ta sama ścieżka, którą używa
//!   natywne „Bezpieczne usuwanie sprzętu”), więc działają podpisane sterowniki producentów
//!   (disk.sys, storport.sys, usbhub.sys, uaspstor.sys…) bez żadnego dodatkowego drivera z naszej strony,
//! * brak `.sys` = brak wymogu certyfikatu EV/WHQL dla sterownika (podpisujemy tylko `.exe`;
//!   szczegóły w plan-dzialania.md, faza 7).
//!
//! Poza Windows (`#[cfg(not(windows))]`) crate zwraca `MockProvider`, dzięki czemu CLI i GUI
//! kompilują się i działają jako bezpieczne demo na Linuksie/macOS.

use ejectra_core::{Config, DeviceProvider};

#[cfg(windows)]
mod platform;

mod restore_logic;
pub use restore_logic::Request;

/// `GUID_DEVINTERFACE_DISK` z `ntddstor.h`: `{53F56307-B6BF-11D0-94F2-00A0C91EFB8B}`.
///
/// UWAGA: jeden zły bajt (`…FB8F`) sprawiał, że program nie widział ŻADNEGO dysku.
/// Wartości nie wolno zmieniać — pilnuje tego test poniżej.
#[cfg_attr(not(windows), allow(dead_code))]
const DISK_GUID: (u32, u16, u16, [u8; 8]) = (
    0x53f5_6307,
    0xb6bf,
    0x11d0,
    [0x94, 0xf2, 0x00, 0xa0, 0xc9, 0x1e, 0xfb, 0x8b],
);

/// Czy `STORAGE_BUS_TYPE` oznacza urządzenie, które da się wyjąć w czasie pracy:
/// 4 = IEEE 1394, 7 = USB, 12 = SD, 13 = MMC.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_hotplug_bus(bus_type: u32) -> bool {
    matches!(bus_type, 4 | 7 | 12 | 13)
}

/// Nazwa aktywnej implementacji (do paska statusu GUI / diagnostyki CLI).
pub fn provider_kind() -> &'static str {
    #[cfg(windows)]
    {
        "windows"
    }
    #[cfg(not(windows))]
    {
        "mock"
    }
}

/// Tworzy providera zgodnego z konfiguracją użytkownika (m.in. `show_all_storage_devices`).
pub fn create_provider(config: &Config) -> Box<dyn DeviceProvider> {
    #[cfg(windows)]
    {
        Box::new(platform::WindowsProvider::new(
            config.show_all_storage_devices,
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = config;
        Box::new(ejectra_core::MockProvider::new())
    }
}

/// Przywraca odłączone urządzenie USB (wymaga administratora).
pub fn restart_device(instance_id: &str) -> ejectra_core::Result<()> {
    #[cfg(windows)]
    {
        platform::restart_device(instance_id)
    }
    #[cfg(not(windows))]
    {
        let _ = instance_id;
        Ok(())
    }
}

/// Czy włączone jest przywracanie bez pytań UAC.
pub fn silent_return_installed() -> bool {
    #[cfg(windows)]
    {
        platform::silent_return_installed()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Zlecenie dla pomocnika bez pytania UAC. Zwraca ostrzeżenie pomocnika.
pub fn run_silently(request: &Request) -> ejectra_core::Result<Option<String>> {
    #[cfg(windows)]
    {
        platform::run_silently(request)
    }
    #[cfg(not(windows))]
    {
        let _ = request;
        Ok(None)
    }
}

/// Włącza przywracanie bez pytań (jednorazowo, jako administrator).
pub fn install_silent_return() -> ejectra_core::Result<()> {
    #[cfg(windows)]
    {
        platform::install_silent_return()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Wyłącza przywracanie bez pytań (jako administrator).
pub fn remove_silent_return() -> ejectra_core::Result<()> {
    #[cfg(windows)]
    {
        platform::remove_silent_return()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Wywoływane przez zadanie z Harmonogramu (`--return-request`).
pub fn run_return_request() -> ejectra_core::Result<()> {
    #[cfg(windows)]
    {
        platform::run_return_request()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Czy Windows jest ustawiony na motyw ciemny (GUI podąża za systemem, jak Let Go).
/// Poza Windows zwraca `true` (ciemny motyw demonstracyjny).
pub fn system_prefers_dark() -> bool {
    #[cfg(windows)]
    {
        platform::system_prefers_dark()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// winioctl.h: `CTL_CODE(FILE_DEVICE_FILE_SYSTEM, n, METHOD_BUFFERED, FILE_ANY_ACCESS)`,
/// gdzie LOCK = 6, UNLOCK = 7, DISMOUNT = 8. Do wersji 0.1.1 dwie ostatnie były zamienione,
/// więc „demontaż” w rzeczywistości odblokowywał wolumen (błąd Win32 158).
pub const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
pub const FSCTL_UNLOCK_VOLUME: u32 = 0x0009_001C;
pub const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_interface_guid_matches_documentation() {
        let (a, b, c, d) = DISK_GUID;
        let text = format!(
            "{a:08X}-{b:04X}-{c:04X}-{:02X}{:02X}-{}",
            d[0],
            d[1],
            d[2..]
                .iter()
                .map(|x| format!("{x:02X}"))
                .collect::<String>()
        );
        assert_eq!(text, "53F56307-B6BF-11D0-94F2-00A0C91EFB8B");
    }

    #[test]
    fn usb_hard_disk_is_hotplug_but_sata_and_nvme_are_not() {
        assert!(is_hotplug_bus(7));
        assert!(!is_hotplug_bus(11)); // SATA
        assert!(!is_hotplug_bus(17)); // NVMe
    }
}

#[cfg(test)]
mod fsctl_tests {
    #[test]
    fn volume_fsctl_codes_match_winioctl_h() {
        let code = |function: u32| (9u32 << 16) | (function << 2);
        assert_eq!(super::FSCTL_LOCK_VOLUME, code(6));
        assert_eq!(super::FSCTL_UNLOCK_VOLUME, code(7));
        assert_eq!(super::FSCTL_DISMOUNT_VOLUME, code(8));
    }
}
