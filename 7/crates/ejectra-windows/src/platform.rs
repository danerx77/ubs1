//! Implementacja Win32 (kompilowana tylko na Windows).
//!
//! Przegląd powierzchni FFI (każda funkcja ma poświadczenie w dokumentacji Microsoft):
//! * `kernel32`: `CreateFileW`, `DeviceIoControl`, `GetDriveTypeW`, `GetVolumeInformationW`,
//!   `GetDiskFreeSpaceExW`, `OpenProcess`, `GetProcessTimes`, `TerminateProcess`.
//! * `setupapi`: enumeracja interfejsów dysków (`GUID_DEVINTERFACE_DISK`) → mapowanie
//!   numeru dysku na identyfikator instancji PnP.
//! * `cfgmgr32`: `CM_Request_Device_EjectW` (odłączanie z wetami PnP), `CM_Locate_DevNodeW`,
//!   `CM_Enable_DevNode`, `CM_Get_Parent`, `CM_Reenumerate_DevNode`, `CM_Disable_DevNode`.
//! * `rstrtmgr`: Restart Manager — publiczna inspekcja blokad plików.
//! * `user32`: `WM_CLOSE` do głównego okna procesu blokującego (delikatne zamknięcie).
//! * `advapi32`: motyw Windows (`AppsUseLightTheme`).
//!
//! Kody IOCTL liczymy przez `ctl_code` z definicji `CTL_CODE` w `winioctl.h`
//! (`(DeviceType<<16)|(Access<<14)|(Function<<2)|Method`) zamiast wpisywać magiczne liczby.

#![allow(clippy::missing_safety_doc)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ejectra_core::device::{
    Device, DeviceId, DeviceKind, EjectOptions, EjectOutcome, LockOwner, LockSource, Volume,
};
use ejectra_core::error::{Error, Result};
use ejectra_core::provider::DeviceProvider;
use ejectra_core::service::{find_device, DeviceQuery};

mod restore;
use crate::restore_logic::{is_protected_process, Request};
/// Zlecenie od GUI (wyłączanie, włączanie, wymuszenie) przez pomocnika.
pub fn run_silently(request: &Request) -> Result<Option<String>> {
    restore::run_task(request).map_err(Error::from)
}

pub use restore::{
    install_silent_return, remove_silent_return, restart_device, run_return_request,
    silent_return_installed,
};

// ---------------------------------------------------------------------------
// Typy bazowe i stałe
// ---------------------------------------------------------------------------

type Handle = *mut c_void;
const INVALID_HANDLE: Handle = -1_isize as Handle;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const FILE_READ_ATTRIBUTES: u32 = 0x0000_0080;
const OPEN_EXISTING: u32 = 3;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

/// `(t<<16)|(a<<14)|(f<<2)|m` — definicja `CTL_CODE` z winioctl.h.
const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

const IOCTL_STORAGE_BASE: u32 = 45; // FILE_DEVICE_MASS_STORAGE
const FILE_ANY_ACCESS: u32 = 0;
const FILE_READ_ACCESS: u32 = 1;
const METHOD_BUFFERED: u32 = 0;

/// Z winioctl.h: `CTL_CODE(IOCTL_STORAGE_BASE, 0x0420, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 =
    ctl_code(IOCTL_STORAGE_BASE, 0x0420, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// Z winioctl.h: `CTL_CODE(IOCTL_STORAGE_BASE, 0x0500, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
const IOCTL_STORAGE_QUERY_PROPERTY: u32 =
    ctl_code(IOCTL_STORAGE_BASE, 0x0500, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// Z winioctl.h: `CTL_CODE(IOCTL_STORAGE_BASE, 0x0202, METHOD_BUFFERED, FILE_READ_ACCESS)`.
const IOCTL_STORAGE_EJECT_MEDIA: u32 = ctl_code(
    IOCTL_STORAGE_BASE,
    0x0202,
    METHOD_BUFFERED,
    FILE_READ_ACCESS,
);

// Wartości w `lib.rs` — test sprawdza je z winioctl.h na każdym systemie.
use crate::{FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, FSCTL_UNLOCK_VOLUME};
/// `IOCTL_STORAGE_LOAD_MEDIA` — cofa wysunięcie nośnika, gdy PnP jednak odmówi.
const IOCTL_STORAGE_LOAD_MEDIA: u32 = ctl_code(
    IOCTL_STORAGE_BASE,
    0x0203,
    METHOD_BUFFERED,
    FILE_READ_ACCESS,
);
/// `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` = CTL_CODE(0x56, 0, BUFFERED, ANY) = 0x560000.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 =
    ctl_code(0x56, 0, METHOD_BUFFERED, FILE_ANY_ACCESS);

// cfgmgr32: tylko te kody, których znaczenia jesteśmy pewni z cfgmgr32.h.
const CR_SUCCESS: u32 = 0x0000_0000;
const CR_ACCESS_DENIED: u32 = 0x0000_0033;
const CR_REMOVE_VETOED: u32 = 0x0000_0017;

const ERROR_SUCCESS: u32 = 0;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_MORE_DATA: u32 = 234;

/// GUID interfejsu dysku (setupapi.h): {53F56307-B6BF-11D0-94F2-00A0C91EFB8F}.
/// Wartość trzymana w `lib.rs`, gdzie test porównuje ją z dokumentacją na każdym systemie.
const GUID_DEVINTERFACE_DISK: Guid = Guid {
    data1: crate::DISK_GUID.0,
    data2: crate::DISK_GUID.1,
    data3: crate::DISK_GUID.2,
    data4: crate::DISK_GUID.3,
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn to_system_time(self) -> Option<SystemTime> {
        filetime_to_system_time(self.high, self.low)
    }
}

/// FILETIME (100-ns jednostki od 1601-01-01) → SystemTime. Czysta funkcja (testowalna).
fn filetime_to_system_time(high: u32, low: u32) -> Option<SystemTime> {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000; // 1601 -> 1970
    let ticks = ((high as u64) << 32) | (low as u64);
    let unix_100ns = ticks.checked_sub(EPOCH_DIFF_100NS)?;
    let secs = unix_100ns / 10_000_000;
    let nanos = ((unix_100ns % 10_000_000) * 100) as u32;
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

// ---------------------------------------------------------------------------
// Deklaracje FFI
// ---------------------------------------------------------------------------

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: Handle,
    ) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn DeviceIoControl(
        device: Handle,
        code: u32,
        in_buffer: *const c_void,
        in_size: u32,
        out_buffer: *mut c_void,
        out_size: u32,
        bytes_returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn GetDriveTypeW(root_path_name: *const u16) -> u32;
    fn GetWindowsDirectoryW(buffer: *mut u16, size: u32) -> u32;
    fn GetVolumeInformationW(
        root_path_name: *const u16,
        volume_name_buffer: *mut u16,
        volume_name_size: u32,
        volume_serial_number: *mut u32,
        maximum_component_length: *mut u32,
        file_system_flags: *mut u32,
        file_system_name_buffer: *mut u16,
        file_system_name_size: u32,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        directory_name: *const u16,
        free_bytes_available: *mut u64,
        total_number_of_bytes: *mut u64,
        total_number_of_free_bytes: *mut u64,
    ) -> i32;
    fn GetLastError() -> u32;
    fn SetErrorMode(mode: u32) -> u32;
    fn FormatMessageW(
        flags: u32,
        source: *const c_void,
        message_id: u32,
        language_id: u16,
        buffer: *mut u16,
        buffer_size: u32,
        arguments: *mut c_void,
    ) -> u32;
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> Handle;
    fn GetProcessTimes(
        process: Handle,
        creation_time: *mut FileTime,
        exit_time: *mut FileTime,
        kernel_time: *mut FileTime,
        user_time: *mut FileTime,
    ) -> i32;
    fn TerminateProcess(process: Handle, exit_code: u32) -> i32;
    fn ProcessIdToSessionId(process_id: u32, session_id: *mut u32) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // class_guid/dev_inst: pola układu struktury, odczytywane przez system
struct SpDevInfoData {
    cb_size: u32,
    class_guid: Guid,
    dev_inst: u32,
    reserved: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // flags/reserved: wymagane przez ABI SetupAPI
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: usize,
}

const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(
        class_guid: *const Guid,
        enumerator: *const u16,
        hwnd_parent: Handle,
        flags: u32,
    ) -> Handle;
    fn SetupDiDestroyDeviceInfoList(dev_info_set: Handle) -> i32;
    fn SetupDiEnumDeviceInterfaces(
        dev_info_set: Handle,
        device_info_data: *mut SpDevInfoData,
        interface_class_guid: *const Guid,
        member_index: u32,
        device_interface_data: *mut SpDeviceInterfaceData,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        dev_info_set: Handle,
        device_interface_data: *mut SpDeviceInterfaceData,
        device_interface_detail_data: *mut c_void,
        device_interface_detail_data_size: u32,
        required_size: *mut u32,
        device_info_data: *mut SpDevInfoData,
    ) -> i32;
    fn SetupDiGetDeviceInstanceIdW(
        dev_info_set: Handle,
        device_info_data: *mut SpDevInfoData,
        device_instance_id: *mut u16,
        device_instance_id_size: u32,
        required_size: *mut u32,
    ) -> i32;
}

#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Request_Device_EjectW(
        dev_inst: u32,
        veto_type: *mut u32,
        veto_name: *mut u16,
        name_length: u32,
        flags: u32,
    ) -> u32;
    fn CM_Locate_DevNodeW(dev_inst: *mut u32, device_id: *const u16, flags: u32) -> u32;
    fn CM_Enable_DevNode(dev_inst: u32, flags: u32) -> u32;
    fn CM_Query_And_Remove_SubTreeW(
        dev_inst: u32,
        veto_type: *mut u32,
        veto_name: *mut u16,
        name_length: u32,
        flags: u32,
    ) -> u32;
    fn CM_Get_Parent(parent_dev_inst: *mut u32, dev_inst: u32, flags: u32) -> u32;
    fn CM_Disable_DevNode(dev_inst: u32, flags: u32) -> u32;
    fn CM_Get_Device_IDW(dev_inst: u32, buffer: *mut u16, length: u32, flags: u32) -> u32;
    fn CM_Get_DevNode_Registry_PropertyW(
        dev_inst: u32,
        property: u32,
        value_type: *mut u32,
        buffer: *mut c_void,
        length: *mut u32,
        flags: u32,
    ) -> u32;
}

/// `CM_DRP_REMOVAL_POLICY` (cfgmgr32.h); wartości 2 i 3 oznaczają sprzęt wyjmowalny.
const CM_DRP_REMOVAL_POLICY: u32 = 0x20;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RmUniqueProcess {
    pid: u32,
    process_start_time: FileTime,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // service_short_name/app_status/session_id/restartable: część układu RM_PROCESS_INFO
struct RmProcessInfo {
    process: RmUniqueProcess,
    app_name: [u16; 256],
    service_short_name: [u16; 64],
    application_type: i32,
    app_status: u32,
    session_id: u32,
    restartable: i32,
}

#[link(name = "rstrtmgr")]
extern "system" {
    fn RmStartSession(session_handle: *mut u32, session_flags: u32, session_key: *mut u16) -> u32;
    fn RmEndSession(session_handle: u32) -> u32;
    fn RmRegisterResources(
        session_handle: u32,
        num_files: u32,
        files: *const *const u16,
        num_applications: u32,
        applications: *mut c_void,
        num_services: u32,
        services: *const *const u16,
    ) -> u32;
    fn RmGetList(
        session_handle: u32,
        num_processes_needed: *mut u32,
        num_processes: *mut u32,
        process_info: *mut RmProcessInfo,
        reboot_reasons: *mut u32,
    ) -> u32;
}

type WndEnumProc = Option<extern "system" fn(hwnd: Handle, lparam: isize) -> i32>;

/// Stan wyszukiwania głównego okna procesu (przekazywany przez `EnumWindows`).
struct WindowSearch {
    pid: u32,
    hwnd: Handle,
}

extern "system" fn enum_windows_proc(hwnd: Handle, lparam: isize) -> i32 {
    let search = unsafe { &mut *(lparam as *mut WindowSearch) };
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == search.pid && unsafe { IsWindowVisible(hwnd) } != 0 {
        search.hwnd = hwnd;
        return 0; // stop enumeracji — znaleziono
    }
    1
}

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(enum_func: WndEnumProc, lparam: isize) -> i32;
    fn IsWindowVisible(hwnd: Handle) -> i32;
    fn GetWindowThreadProcessId(hwnd: Handle, process_id: *mut u32) -> u32;
    fn PostMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn SendMessageTimeoutW(
        hwnd: Handle,
        msg: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    fn GetWindow(hwnd: Handle, command: u32) -> Handle;
    fn GetWindowTextLengthW(hwnd: Handle) -> i32;
}

const WM_CLOSE: u32 = 0x0010;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        hkey: Handle,
        sub_key: *const u16,
        options: u32,
        sam_desired: u32,
        phk_result: *mut Handle,
    ) -> i32;
    fn RegQueryValueExW(
        hkey: Handle,
        value_name: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_size: *mut u32,
    ) -> i32;
    fn RegCloseKey(hkey: Handle) -> i32;
}

const HKEY_CURRENT_USER: Handle = 0x8000_0001_isize as Handle;
const KEY_QUERY_VALUE: u32 = 0x0001;

// ---------------------------------------------------------------------------
// Pomocnicze
// ---------------------------------------------------------------------------

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_slice_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

/// Błąd bieżącego `GetLastError()` z komunikatem systemowym (FormatMessageW).
fn last_error(context: &str) -> Error {
    let code = unsafe { GetLastError() };
    let mut buf = [0u16; 512];
    // FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS
    let len = unsafe {
        FormatMessageW(
            0x0000_1000 | 0x0000_0200,
            std::ptr::null(),
            code,
            0x0409,
            buf.as_mut_ptr(),
            buf.len() as u32,
            std::ptr::null_mut(),
        )
    };
    let message = if len > 0 {
        let end = (len as usize).min(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_owned()
    } else {
        String::new()
    };
    if code == 5 {
        // ERROR_ACCESS_DENIED — GUI/CLI podpowiada uruchomienie jako administrator.
        return Error::AccessDenied { code };
    }
    Error::win32(code, format!("{context}: {message}"))
}

struct OwnedHandle(Handle);

impl OwnedHandle {
    fn get(&self) -> Handle {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn open_path(path: &str, access: u32) -> Option<OwnedHandle> {
    let w = wide(path);
    let handle = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE || handle.is_null() {
        None
    } else {
        Some(OwnedHandle(handle))
    }
}

/// Otwiera wolumen `\\.\X:` — najpierw pełnego dostępu, potem łagodniej
/// (część czytników kart bez nośnika odmawia GENERIC_READ|WRITE).
fn open_volume(letter: char) -> Option<OwnedHandle> {
    let path = format!(r"\\.\{letter}:");
    open_path(&path, GENERIC_READ | GENERIC_WRITE)
        .or_else(|| open_path(&path, GENERIC_READ))
        .or_else(|| open_path(&path, FILE_READ_ATTRIBUTES))
}

fn device_io_control(
    handle: Handle,
    code: u32,
    input: Option<&[u8]>,
    output: &mut [u8],
) -> Option<u32> {
    let mut bytes_returned: u32 = 0;
    let (in_ptr, in_size) = match input {
        Some(buf) => (buf.as_ptr() as *const c_void, buf.len() as u32),
        None => (std::ptr::null(), 0),
    };
    let ok = unsafe {
        DeviceIoControl(
            handle,
            code,
            in_ptr,
            in_size,
            output.as_mut_ptr() as *mut c_void,
            output.len() as u32,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Some(bytes_returned)
    } else {
        None
    }
}

/// Surowe wywołanie `IOCTL_STORAGE_QUERY_PROPERTY`: zwraca (bytes_returned, sukces).
/// Przy ERROR_INSUFFICIENT_BUFFER sterownik zwraca wymagany rozmiar w polu Size
/// deskryptora, więc wywołujący może ponowić z większym buforem zamiast porzucać wynik.
fn query_storage_property_raw(handle: Handle, property_id: u32, output: &mut [u8]) -> (u32, bool) {
    let mut input = [0u8; 12];
    input[0..4].copy_from_slice(&property_id.to_le_bytes());
    let mut bytes_returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            input.as_ptr() as *const c_void,
            input.len() as u32,
            output.as_mut_ptr() as *mut c_void,
            output.len() as u32,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    (bytes_returned, ok != 0)
}

/// Pobieranie STORAGE_DEVICE_DESCRIPTOR z ponowieniem przy zbyt małym buforze
/// (2-pass wg dokumentacji Microsoft). Zwraca pusty wynik, gdy sterownik odmawia.
fn query_storage_descriptor(handle: Handle) -> StorageDescriptorInfo {
    let mut buf = vec![0u8; 1024];
    let (returned, ok) =
        query_storage_property_raw(handle, 0 /* StorageDeviceProperty */, &mut buf);
    if ok {
        let n = (returned as usize).min(buf.len());
        return parse_storage_descriptor(&buf[..n.max(28).min(buf.len())]);
    }
    // Pole Size (offset 4) mówi, ile bajtów naprawdę trzeba — ponawiamy raz z nim.
    let needed = u32_at(&buf, 4) as usize;
    if needed > buf.len() && needed <= 65536 {
        buf.resize(needed, 0);
        let (returned2, ok2) =
            query_storage_property_raw(handle, 0 /* StorageDeviceProperty */, &mut buf);
        if ok2 {
            let n = (returned2 as usize).min(buf.len());
            return parse_storage_descriptor(&buf[..n.max(28).min(buf.len())]);
        }
    }
    // Nawet nieudane wywołanie mogło wypełnić początek bufora (nagłówek + część napisów).
    parse_storage_descriptor(&buf)
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    let mut buf = [0u8; 4];
    if offset + 4 <= bytes.len() {
        buf.copy_from_slice(&bytes[offset..offset + 4]);
    }
    u32::from_le_bytes(buf)
}

fn cstr_at(bytes: &[u8], offset: u32) -> Option<String> {
    let start = offset as usize;
    if start == 0 || start >= bytes.len() {
        return None;
    }
    let slice = &bytes[start..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let text = String::from_utf8_lossy(&slice[..end]).trim().to_owned();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Wynik parsowania `STORAGE_DEVICE_DESCRIPTOR`.
#[derive(Debug, Default)]
struct StorageDescriptorInfo {
    vendor: Option<String>,
    product: Option<String>,
    serial: Option<String>,
    /// `DeviceType` z deskryptora (7 = FILE_DEVICE_DISK).
    device_type: u8,
    /// Bajty `RemovableMedia` z deskryptora (sygnatura pomocnicza).
    removable_media: bool,
    /// `STORAGE_BUS_TYPE` (7 = USB, 4 = 1394, 12 = SD, 13 = MMC, 11 = SATA).
    bus_type: u32,
}

/// Parsuje `STORAGE_DEVICE_DESCRIPTOR`:
/// Version(0) Size(4) DeviceType(8) DeviceTypeModifier(9) RemovableMedia(10) CommandQueueing(11)
/// VendorIdOffset(12) ProductIdOffset(16) ProductRevisionOffset(20) SerialNumberOffset(24), potem napisy.
fn parse_storage_descriptor(bytes: &[u8]) -> StorageDescriptorInfo {
    if bytes.len() < 28 {
        return StorageDescriptorInfo::default();
    }
    StorageDescriptorInfo {
        vendor: cstr_at(bytes, u32_at(bytes, 12)),
        product: cstr_at(bytes, u32_at(bytes, 16)),
        serial: cstr_at(bytes, u32_at(bytes, 24)),
        device_type: bytes[8],
        removable_media: bytes[10] != 0,
        bus_type: if bytes.len() >= 32 {
            u32_at(bytes, 28)
        } else {
            0
        },
    }
}

/// Wyciąga VEN_/PROD_ z identyfikatora instancji PnP, np.
/// `USBSTOR\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\...` -> ("SANDISK", "ULTRA").
/// Wiele tanich pendrive'ów raportuje puste napisy w STORAGE_DEVICE_DESCRIPTOR,
/// a instance ID i tak niesie producenta/model — to nasz fallback nazwy.
fn instance_id_vendor_product(instance_id: &str) -> (Option<String>, Option<String>) {
    let upper = instance_id.to_ascii_uppercase();
    let token = |key: &str| {
        upper
            .split('&')
            .find_map(|part| part.strip_prefix(key))
            .map(|v| v.replace('_', " ").trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    (token("VEN_"), token("PROD_"))
}

/// Heurystyka rozpoznania rodzaju urządzenia (czysta funkcja — testowalna).
fn classify_device(
    vendor: Option<&str>,
    product: Option<&str>,
    instance_id: Option<&str>,
    descriptor_type: u8,
) -> DeviceKind {
    let haystack = format!(
        "{} {}",
        vendor.unwrap_or_default(),
        product.unwrap_or_default()
    )
    .to_ascii_uppercase();
    // Czytnik kart: nazwa sugeruje kartę/czytnik albo jest to typowy „Generic Storage Device”
    // z magistrali USBSTOR (tak zgłasza się większość tanich czytników).
    let looks_like_generic_reader = haystack.contains("STORAGE DEVICE")
        && instance_id.is_some_and(|i| i.to_ascii_uppercase().contains("USBSTOR"));
    if haystack.contains("CARD")
        || haystack.contains("READER")
        || haystack.contains("CRW")
        || looks_like_generic_reader
    {
        return DeviceKind::UsbCardReader;
    }
    // Instancja USB/USBSTOR jest sama w sobie mocnym sygnałem dysku USB —
    // część pendrive'ów zwraca DeviceType != 7 albo puste stringsi deskryptora.
    if instance_id.is_some_and(|i| {
        let upper = i.to_ascii_uppercase();
        upper.contains("USBSTOR") || upper.contains("USB\\") || upper.starts_with("USB")
    }) {
        return DeviceKind::UsbDisk;
    }
    if descriptor_type == 7 {
        // FILE_DEVICE_DISK spoza USB (NVMe/SATA raportowane jako Unknown).
        return DeviceKind::Unknown;
    }
    DeviceKind::Unknown
}

/// Etykieta typu weta PnP (`PNP_VETO_TYPE` z cfgmgr32.h).
fn veto_type_label(code: u32) -> String {
    let names = [
        "Unknown",
        "LegacyDevice",
        "PendingClose",
        "WindowsApp",
        "WindowsService",
        "OutstandingOpen",
        "Device",
        "Driver",
        "IllegalDeviceRequest",
        "InsufficientPower",
        "NonDisableable",
        "LegacyDriver",
    ];
    names
        .get(code as usize)
        .map(|n| format!("PNP_Veto{n}"))
        .unwrap_or_else(|| format!("Unknown({code})"))
}

// ---------------------------------------------------------------------------
// SetupAPI: numer dysku -> identyfikator instancji PnP
// ---------------------------------------------------------------------------

/// Dysk fizyczny znaleziony przez SetupAPI.
struct DiskNode {
    number: u32,
    instance_id: String,
    path: String,
    dev_inst: u32,
}

/// Numery zastępcze dla dysków, które nie odpowiedziały na zapytanie o numer.
const UNKNOWN_DISK: u32 = 0x1000_0000;

/// Dla każdego interfejsu dysku (`GUID_DEVINTERFACE_DISK`) pyta o numer dysku i instance ID.
fn enumerate_disks() -> Vec<DiskNode> {
    let mut disks = Vec::new();
    let set = unsafe {
        SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_DISK,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if set == INVALID_HANDLE || set.is_null() {
        return disks;
    }

    let mut index: u32 = 0;
    loop {
        let mut iface: SpDeviceInterfaceData = unsafe { std::mem::zeroed() };
        iface.cb_size = std::mem::size_of::<SpDeviceInterfaceData>() as u32;
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(
                set,
                std::ptr::null_mut(),
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut iface,
            )
        };
        index += 1;
        if ok == 0 {
            break;
        }

        let mut required: u32 = 0;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &mut iface,
                std::ptr::null_mut(),
                0,
                &mut required,
                std::ptr::null_mut(),
            );
        }
        if required < 8 {
            continue;
        }
        // Bufor u32 (wyrównanie); pierwsze pole to `cbSize` struktury DETAIL_DATA.
        // Bez jego ustawienia wywołanie ZAWSZE kończy się błędem.
        let mut detail = vec![0u32; required as usize / 4 + 2];
        detail[0] = if cfg!(target_pointer_width = "64") {
            8
        } else {
            6
        };
        let mut dev_info: SpDevInfoData = unsafe { std::mem::zeroed() };
        dev_info.cb_size = std::mem::size_of::<SpDevInfoData>() as u32;
        let ok = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &mut iface,
                detail.as_mut_ptr() as *mut c_void,
                required,
                std::ptr::null_mut(),
                &mut dev_info,
            )
        };
        if ok == 0 {
            continue;
        }
        let chars: &[u16] = unsafe {
            std::slice::from_raw_parts(
                (detail.as_ptr() as *const u8).add(4) as *const u16,
                (required as usize - 4) / 2,
            )
        };
        let path = wide_slice_to_string(chars);
        // Brak numeru dysku (kapryśny mostek USB-SATA) nie może ukryć urządzenia.
        let number = disk_number_of(&path).unwrap_or(UNKNOWN_DISK + index);
        let mut instance = vec![0u16; 1024];
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(
                set,
                &mut dev_info,
                instance.as_mut_ptr(),
                instance.len() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }
        disks.push(DiskNode {
            number,
            instance_id: wide_slice_to_string(&instance),
            path,
            dev_inst: dev_info.dev_inst,
        });
    }

    unsafe {
        SetupDiDestroyDeviceInfoList(set);
    }
    disks
}

/// Numer dysku wolumenu; zapasowo z listy zakresów wolumenu (`VOLUME_DISK_EXTENTS`).
fn volume_disk_number(letter: char) -> Option<u32> {
    let path = format!(r"\\.\{letter}:");
    if let Some(number) = disk_number_of(&path) {
        return Some(number);
    }
    let handle = open_path(&path, 0)?;
    // NumberOfDiskExtents(0), wyrównanie, Extents[0].DiskNumber(8)
    let mut buf = [0u8; 256];
    device_io_control(
        handle.get(),
        IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
        None,
        &mut buf,
    )?;
    (u32_at(&buf, 0) > 0).then(|| u32_at(&buf, 8))
}

/// Magistrala (`STORAGE_BUS_TYPE`) dysku, na którym leży wolumen. Nie wymaga administratora
/// ani SetupAPI — to niezależna, druga droga rozpoznania dysku USB.
fn volume_bus_type(letter: char) -> u32 {
    open_path(&format!(r"\\.\{letter}:"), 0)
        .map(|h| query_storage_descriptor(h.get()).bus_type)
        .unwrap_or(0)
}

/// Numer dysku fizycznego. Dostęp 0 wystarcza i nie wymaga administratora.
fn disk_number_of(path: &str) -> Option<u32> {
    let handle = open_path(path, 0)?;
    let mut buf = [0u8; 12];
    device_io_control(
        handle.get(),
        IOCTL_STORAGE_GET_DEVICE_NUMBER,
        None,
        &mut buf,
    )?;
    Some(u32_at(&buf, 4))
}

fn device_id_of(dev_inst: u32) -> Option<String> {
    let mut buf = [0u16; 512];
    let cr = unsafe { CM_Get_Device_IDW(dev_inst, buf.as_mut_ptr(), buf.len() as u32, 0) };
    (cr == CR_SUCCESS).then(|| wide_slice_to_string(&buf))
}

/// Węzeł USB nad dyskiem. TO jego trzeba wysuwać: żądanie skierowane do samego
/// `USBSTOR\DISK` nie odłącza pendrive'a. Dla SATA zwraca `None` — nigdy nie
/// wysuwamy kontrolera dysków.
fn usb_parent(disk: u32) -> Option<(u32, String)> {
    let mut node = disk;
    for _ in 0..3 {
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            return None;
        }
        let id = device_id_of(parent)?;
        let upper = id.to_ascii_uppercase();
        if !upper.starts_with("USB\\") || upper.contains("ROOT_HUB") {
            return None;
        }
        // Interfejs urządzenia złożonego (&MI_xx) — idziemy jeszcze poziom wyżej.
        if !upper.contains("&MI_") {
            return Some((parent, id));
        }
        node = parent;
    }
    None
}

fn removal_policy_removable(dev_inst: u32) -> bool {
    let mut value = 0u32;
    let mut len = 4u32;
    let cr = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            dev_inst,
            CM_DRP_REMOVAL_POLICY,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut c_void,
            &mut len,
            0,
        )
    };
    cr == CR_SUCCESS && (value == 2 || value == 3)
}

/// Czy devnode nadal istnieje (urządzenie fizycznie w porcie).
fn devnode_present(instance_id: &str) -> bool {
    let w = wide(instance_id);
    let mut dev_inst = 0u32;
    unsafe { CM_Locate_DevNodeW(&mut dev_inst, w.as_ptr(), 0) == CR_SUCCESS }
}

/// Zbiera pliki z dysku (z limitem liczby i czasu). Restart Manager przyjmuje
/// wyłącznie pliki — zarejestrowanie samego katalogu `E:\` kończy się błędem.
fn collect_files(root: std::path::PathBuf, out: &mut Vec<Vec<u16>>) {
    let started = std::time::Instant::now();
    let mut queue = std::collections::VecDeque::from([root]);
    while let Some(dir) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if out.len() >= 1500 || started.elapsed() > Duration::from_secs(2) {
                return;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => queue.push_back(entry.path()),
                Ok(t) if t.is_file() => out.push(wide(&entry.path().to_string_lossy())),
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// cfgmgr32: lokalizacja devnode, odłączanie, przywracanie, power-off
// ---------------------------------------------------------------------------

fn last_os_code() -> u32 {
    unsafe { GetLastError() }
}

/// Znajduje devnode po identyfikatorze instancji. Próbujemy też wariantu „phantom”
/// (urządzenie odłączone, ale fizycznie nadal w porcie) — potrzebny przy przywracaniu.
fn locate_devnode(instance_id: &str) -> Result<u32> {
    let w = wide(instance_id);
    for flags in [0u32, 1, 4] {
        let mut dev_inst: u32 = 0;
        let cr = unsafe { CM_Locate_DevNodeW(&mut dev_inst, w.as_ptr(), flags) };
        if cr == CR_SUCCESS {
            return Ok(dev_inst);
        }
    }
    Err(Error::win32(
        last_os_code(),
        format!("CM_Locate_DevNodeW nie znalazł urządzenia {instance_id}"),
    ))
}

fn cr_to_error(cr: u32, context: &str) -> Error {
    if cr == CR_ACCESS_DENIED {
        Error::AccessDenied { code: cr }
    } else {
        Error::win32(cr, format!("{context} zwrócił CR=0x{cr:08X}"))
    }
}

/// Zrzuca bufory i demontuje tylko te wolumeny, które dają się zablokować, czyli takie,
/// na których nikt nie ma otwartych plików. Nic nie jest zamykane siłą.
fn release_volumes(device: &Device) {
    for letter in device.volumes.iter().filter_map(|v| v.letter) {
        if let Some(handle) = open_volume(letter) {
            unsafe { FlushFileBuffers(handle.get()) };
            if lock_volume(handle.get()) {
                let _ = device_io_control(handle.get(), FSCTL_DISMOUNT_VOLUME, None, &mut []);
            }
        }
    }
}

/// Pendrive (nośnik wymienny), którego nikt nie używa: wysyłamy jeszcze „wysuń nośnik”,
/// po którym wiele pendrive’ów gasi diodę. Zwraca litery, dla których się to udało.
fn spin_down_removable(device: &Device) -> Vec<char> {
    if !device.removable || device.kind == DeviceKind::UsbCardReader {
        return Vec::new();
    }
    let mut locked = Vec::new();
    for letter in device.volumes.iter().filter_map(|v| v.letter) {
        let Some(handle) = open_volume(letter) else {
            return Vec::new();
        };
        unsafe { FlushFileBuffers(handle.get()) };
        // Choć jedna partycja zajęta — nie ruszamy nośnika wcale.
        if !lock_volume(handle.get()) {
            return Vec::new();
        }
        locked.push((letter, handle));
    }
    let mut ejected = Vec::new();
    for (letter, handle) in &locked {
        let _ = device_io_control(handle.get(), FSCTL_DISMOUNT_VOLUME, None, &mut []);
        if device_io_control(handle.get(), IOCTL_STORAGE_EJECT_MEDIA, None, &mut []).is_some() {
            ejected.push(*letter);
        }
    }
    // Uchwyty zamykają się tutaj — inaczej same zablokowałyby usunięcie urządzenia.
    ejected
}

fn reload_media(letters: &[char]) {
    for letter in letters {
        if let Some(handle) = open_volume(*letter) {
            let _ = device_io_control(handle.get(), IOCTL_STORAGE_LOAD_MEDIA, None, &mut []);
        }
    }
}

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

/// Provider Windows: enumeracja przez IOCTL + SetupAPI, odłączanie przez cfgmgr32.
pub struct WindowsProvider {
    show_all_storage: AtomicBool,
    /// DeviceId -> instance ID węzła, który faktycznie wysuwamy (rodzic USB).
    targets: Mutex<HashMap<String, String>>,
    stopped: Mutex<Vec<Device>>,
}

impl WindowsProvider {
    /// `show_all_storage` = pokaż także urządzenia nieremovable (opcja z konfiguracji).
    pub fn new(show_all_storage: bool) -> Self {
        WindowsProvider {
            show_all_storage: AtomicBool::new(show_all_storage),
            targets: Mutex::new(HashMap::new()),
            stopped: Mutex::new(Vec::new()),
        }
    }

    fn remember_stopped(&self, device: Device) {
        let mut stopped = self.stopped.lock().unwrap();
        if !stopped.iter().any(|d| d.id == device.id) {
            stopped.push(device);
        }
    }

    fn forget_stopped(&self, id: &DeviceId) {
        self.stopped.lock().unwrap().retain(|d| &d.id != id);
    }

    /// Świeże wykrywanie + walidacja: zawsze pracujemy na aktualnym stanie systemu.
    fn fresh_device(&self, id: &DeviceId) -> Result<Device> {
        let devices = self.discover()?;
        find_device(&devices, &DeviceQuery::InstanceId(id.0.clone())).cloned()
    }

    /// Wysunięcie nośnika: lock → dismount → `IOCTL_STORAGE_EJECT_MEDIA`.
    /// Ścieżka dla czytników kart i urządzeń bez devnode PnP.
    fn eject_media(&self, device: &Device) -> Result<()> {
        let letter = device
            .primary_volume()
            .and_then(|v| v.letter)
            .ok_or_else(|| {
                Error::Unsupported("brak litery dysku — nie można wysunąć nośnika".into())
            })?;
        let handle = open_volume(letter)
            .ok_or_else(|| last_error(&format!("otwarcie wolumenu {letter}:")))?;
        // Bez blokady wolumenu NIE demontujemy: ktoś ma otwarte pliki.
        let locked = (0..10).any(|_| {
            let ok = device_io_control(handle.get(), FSCTL_LOCK_VOLUME, None, &mut []).is_some();
            if !ok {
                std::thread::sleep(Duration::from_millis(150));
            }
            ok
        });
        if !locked {
            return Err(Error::Vetoed {
                veto_type: "PNP_VetoOutstandingOpen".into(),
                veto_name: format!("otwarte pliki na dysku {letter}:"),
            });
        }
        let _ = device_io_control(handle.get(), FSCTL_DISMOUNT_VOLUME, None, &mut []);
        let mut sink = [0u8; 8];
        if device_io_control(handle.get(), IOCTL_STORAGE_EJECT_MEDIA, None, &mut sink).is_some() {
            Ok(())
        } else {
            let err = last_error("IOCTL_STORAGE_EJECT_MEDIA");
            let _ = device_io_control(handle.get(), FSCTL_UNLOCK_VOLUME, None, &mut []);
            Err(err)
        }
    }

    /// Klasowe odłączenie przez PnP — ścieżka używana przez natywne „Bezpieczne usuwanie sprzętu”.
    /// Sukces wyłącznie przy `CR_SUCCESS`. Weto wraca jako `Error::Vetoed` z nazwiskiem winowajcy.
    fn target_of(&self, device: &Device) -> Option<String> {
        let known = self
            .targets
            .lock()
            .ok()
            .and_then(|t| t.get(&device.id.0).cloned());
        known.or_else(|| device.instance_id.clone())
    }

    fn eject_via_pnp(&self, device: &Device) -> Result<()> {
        let instance = self
            .target_of(device)
            .ok_or_else(|| Error::Unsupported("urządzenie bez identyfikatora PnP".into()))?;
        let dev_inst = locate_devnode(&instance)?;
        let mut veto_type: u32 = 0;
        let mut veto_name = [0u16; 260];
        let mut cr = CR_REMOVE_VETOED;
        let spun_down = spin_down_removable(device);
        // Pierwsze żądanie często dostaje chwilowe weto (antywirus, indeksowanie).
        // Między próbami zrzucamy bufory i demontujemy wolumeny, których nikt nie trzyma.
        for attempt in 0..3 {
            cr = unsafe {
                CM_Request_Device_EjectW(
                    dev_inst,
                    &mut veto_type,
                    veto_name.as_mut_ptr(),
                    veto_name.len() as u32,
                    0,
                )
            };
            if cr != CR_REMOVE_VETOED || attempt == 2 {
                break;
            }
            release_volumes(device);
            std::thread::sleep(Duration::from_millis(300));
        }
        if cr != CR_SUCCESS {
            // Nie udało się — pendrive ma zostać dostępny jak przed próbą.
            reload_media(&spun_down);
        }
        match cr {
            CR_SUCCESS => Ok(()),
            CR_REMOVE_VETOED => Err(Error::Vetoed {
                veto_type: veto_type_label(veto_type),
                veto_name: {
                    let name = wide_slice_to_string(&veto_name);
                    if name.is_empty() {
                        "nieznany (sterownik nie podał nazwy)".to_owned()
                    } else {
                        name
                    }
                },
            }),
            other => Err(cr_to_error(other, "CM_Request_Device_EjectW")),
        }
    }

    /// Dysk USB o typie „stałym” (obudowy SATA/NVMe, dyski przenośne) — nie pendrive
    /// i nie czytnik kart. Te działają po staremu.
    fn is_restorable_disk(&self, device: &Device) -> bool {
        !device.removable
            && device.kind != DeviceKind::UsbCardReader
            && self
                .target_of(device)
                .is_some_and(|t| t.to_ascii_uppercase().starts_with("USB\\"))
    }

    /// Odłączenie węzła. Dla dysku USB z uprawnieniami: zatrzymanie talerzy i usunięcie
    /// poddrzewa (kod 21), które da się cofnąć. Gdy Windows tego nie przyjmie (inaczej niż
    /// wetem) — zwykłe „Bezpieczne usuwanie”.
    fn detach(&self, device: &Device) -> Result<Option<String>> {
        if restore::elevated() && self.is_restorable_disk(device) {
            match self.remove_for_return(device) {
                Err(error) if !matches!(error, Error::Vetoed { .. }) => {}
                result => return result,
            }
        }
        self.eject_via_pnp(device).map(|()| None)
    }

    fn remove_for_return(&self, device: &Device) -> Result<Option<String>> {
        let instance = self
            .target_of(device)
            .ok_or_else(|| Error::Unsupported("urządzenie bez identyfikatora PnP".into()))?;
        let dev_inst = locate_devnode(&instance)?;
        let disk = device
            .disk_number
            .filter(|n| *n < UNKNOWN_DISK)
            .and_then(|n| {
                open_path(
                    &format!(r"\\.\PhysicalDrive{n}"),
                    GENERIC_READ | GENERIC_WRITE,
                )
            });
        // Najpierw wszystkie blokady: otwarty plik przerywa całość, zanim dysk stanie.
        let mut locked = Vec::new();
        for letter in device.volumes.iter().filter_map(|v| v.letter) {
            let handle = open_volume(letter)
                .ok_or_else(|| last_error(&format!("otwarcie wolumenu {letter}:")))?;
            unsafe { FlushFileBuffers(handle.get()) };
            let ok = (0..10).any(|_| {
                let ok = lock_volume(handle.get());
                if !ok {
                    std::thread::sleep(Duration::from_millis(150));
                }
                ok
            });
            if !ok {
                return Err(Error::Vetoed {
                    veto_type: "PNP_VetoOutstandingOpen".into(),
                    veto_name: format!("otwarte pliki na dysku {letter}:"),
                });
            }
            locked.push(handle);
        }
        for handle in &locked {
            let _ = device_io_control(handle.get(), FSCTL_DISMOUNT_VOLUME, None, &mut []);
        }
        let stopped = disk.as_ref().is_some_and(|d| scsi_stop_unit(d.get()));
        drop(locked);
        drop(disk);

        let mut veto_type = 0u32;
        let mut veto_name = [0u16; 260];
        let mut cr = CR_REMOVE_VETOED;
        for attempt in 0..3 {
            // CM_REMOVE_NO_RESTART = 2
            cr = unsafe {
                CM_Query_And_Remove_SubTreeW(
                    dev_inst,
                    &mut veto_type,
                    veto_name.as_mut_ptr(),
                    veto_name.len() as u32,
                    2,
                )
            };
            if cr != CR_REMOVE_VETOED || attempt == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        match cr {
            CR_SUCCESS => Ok((!stopped).then(|| {
                "Dysk odłączono, ale nie przyjął polecenia zatrzymania (mostek USB go nie obsługuje)."
                    .to_owned()
            })),
            CR_REMOVE_VETOED => Err(Error::Vetoed {
                veto_type: veto_type_label(veto_type),
                veto_name: wide_slice_to_string(&veto_name),
            }),
            other => Err(cr_to_error(other, "CM_Query_And_Remove_SubTreeW")),
        }
    }

    /// Wymuszone odłączenie (po zgodzie użytkownika): `FSCTL_DISMOUNT_VOLUME` unieważnia
    /// wszystkie otwarte uchwyty na wolumenie, potem zwykłe żądanie PnP. Dla dysków USB
    /// typu „stałego” otwarcie wolumenu do zapisu wymaga administratora → `AccessDenied`,
    /// a GUI ponawia operację przez UAC.
    fn force_eject(&self, device: &Device, media_only: bool) -> Result<()> {
        let mut last = Ok(());
        let mut dismount_error = None;
        for _ in 0..3 {
            for letter in device.volumes.iter().filter_map(|v| v.letter) {
                let path = format!(r"\\.\{letter}:");
                let Some(handle) = open_path(&path, GENERIC_READ | GENERIC_WRITE) else {
                    let code = last_os_code();
                    return Err(if code == ERROR_ACCESS_DENIED {
                        Error::AccessDenied { code }
                    } else {
                        Error::win32(code, format!("otwarcie wolumenu {letter}:"))
                    });
                };
                unsafe { FlushFileBuffers(handle.get()) };
                // Blokada może się nie udać (otwarte pliki) — demontaż działa i bez niej.
                let _ = lock_volume(handle.get());
                if device_io_control(handle.get(), FSCTL_DISMOUNT_VOLUME, None, &mut []).is_none() {
                    // Nie kończymy tutaj: PnP i tak może się udać.
                    dismount_error = Some(last_error(&format!("demontaż wolumenu {letter}:")));
                }
                // Uchwyt zamykamy tutaj: nasz własny też zablokowałby usunięcie.
            }
            last = if media_only {
                self.eject_media(device)
            } else {
                self.detach(device).map(|_| ())
            };
            if last.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        match (last, dismount_error) {
            (Err(_), Some(error)) => Err(error),
            (result, _) => result,
        }
    }

    /// „Odłącz i zatrzymaj dysk”: zrzut buforów, blokada i demontaż wolumenów,
    /// SCSI START STOP UNIT (zatrzymuje talerze), potem zwykłe odłączenie PnP.
    /// Wymaga administratora. Gdy ktoś trzyma pliki — nic nie jest zatrzymywane.
    fn stop_and_eject(&self, device: &Device) -> Result<Option<String>> {
        if device.instance_id.is_none() {
            return Err(Error::Unsupported(
                "urządzenie bez identyfikatora PnP — użyj zwykłego odłączenia".into(),
            ));
        }
        let number = device
            .disk_number
            .filter(|n| *n < UNKNOWN_DISK)
            .ok_or_else(|| Error::Unsupported("nieznany numer dysku".into()))?;
        let disk = open_path(
            &format!(r"\\.\PhysicalDrive{number}"),
            GENERIC_READ | GENERIC_WRITE,
        )
        .ok_or_else(|| last_error(&format!("otwarcie PhysicalDrive{number}")))?;

        // Uchwyty trzymają blokady do końca zatrzymywania dysku.
        let mut locked = Vec::new();
        for letter in device.volumes.iter().filter_map(|v| v.letter) {
            let handle = open_volume(letter)
                .ok_or_else(|| last_error(&format!("otwarcie wolumenu {letter}:")))?;
            unsafe { FlushFileBuffers(handle.get()) };
            if !lock_volume(handle.get()) {
                return Err(Error::Vetoed {
                    veto_type: "PNP_VetoOutstandingOpen".into(),
                    veto_name: format!("otwarte pliki na dysku {letter}:"),
                });
            }
            let _ = device_io_control(handle.get(), FSCTL_DISMOUNT_VOLUME, None, &mut []);
            locked.push(handle);
        }
        let stopped = scsi_stop_unit(disk.get());
        drop(locked);
        drop(disk);
        self.eject_via_pnp(device)?;
        Ok((!stopped).then(|| {
            "Dysk odłączono, ale nie przyjął polecenia zatrzymania (mostek USB go nie obsługuje)."
                .to_owned()
        }))
    }

    /// Blokady plików wg Restart Managera.
    fn restart_manager_locks(&self, device: &Device) -> Result<Vec<LockOwner>> {
        let mut wide_paths: Vec<Vec<u16>> = Vec::new();
        for volume in &device.volumes {
            if let Some(root) = volume.root_path() {
                collect_files(root, &mut wide_paths);
            }
        }
        if wide_paths.is_empty() {
            return Ok(Vec::new());
        }

        // Guard sesji Restart Managera — zawsze kończymy sesję (Drop).
        struct SessionGuard(u32);
        impl Drop for SessionGuard {
            fn drop(&mut self) {
                unsafe {
                    RmEndSession(self.0);
                }
            }
        }

        let mut session: u32 = 0;
        let mut key = [0u16; 33];
        let rc = unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) };
        if rc != ERROR_SUCCESS {
            return Err(Error::win32(rc, format!("RmStartSession zwrócił {rc}")));
        }
        let _guard = SessionGuard(session);

        let file_ptrs: Vec<*const u16> = wide_paths.iter().map(|p| p.as_ptr()).collect();
        let rc = unsafe {
            RmRegisterResources(
                session,
                file_ptrs.len() as u32,
                file_ptrs.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(Error::win32(
                rc,
                format!("RmRegisterResources zwrócił {rc}"),
            ));
        }

        let mut needed: u32 = 0;
        let mut total: u32 = 0;
        let mut reasons: u32 = 0;
        let rc = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut total,
                std::ptr::null_mut(),
                &mut reasons,
            )
        };
        if rc == ERROR_SUCCESS {
            return Ok(Vec::new()); // zero blokujących procesów
        }
        if rc != ERROR_MORE_DATA {
            return Err(Error::win32(rc, format!("RmGetList zwrócił {rc}")));
        }

        let zeroed: RmProcessInfo = unsafe { std::mem::zeroed() };
        let mut infos = vec![zeroed; needed as usize];
        total = 0;
        let rc = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut total,
                infos.as_mut_ptr(),
                &mut reasons,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(Error::win32(rc, format!("RmGetList zwrócił {rc}")));
        }
        infos.truncate(total as usize);

        let own_pid = std::process::id();
        let owners = infos
            .iter()
            .filter(|info| info.process.pid != own_pid)
            .map(|info| {
                // RM_APPLICATION_TYPE: 0 Unknown, 1 MainWindow, 2 OtherWindow, 3 Service,
                // 4 Explorer, 5 Console, 6 Critical. Delikatny WM_CLOSE ma sens tylko dla okienkowych.
                let graceful = matches!(info.application_type, 1 | 2 | 4);
                LockOwner {
                    pid: info.process.pid,
                    process_name: wide_slice_to_string(&info.app_name),
                    // Restart Manager nie zwraca ścieżki pliku; dokładną ścieżkę pokaże dopiero
                    // opcjonalna faza natywnych uchwytów (patrz plan-dzialania.md).
                    path: None,
                    source: LockSource::RestartManager,
                    can_close_gracefully: graceful,
                    process_started_at: info.process.process_start_time.to_system_time(),
                    handle: None,
                }
            })
            .collect();
        Ok(owners)
    }
}

impl DeviceProvider for WindowsProvider {
    fn set_show_all_storage_devices(&self, show_all: bool) {
        self.show_all_storage.store(show_all, Ordering::SeqCst);
    }

    fn discover(&self) -> Result<Vec<Device>> {
        // Puste czytniki kart nie mogą wywoływać systemowych okienek „Włóż dysk”.
        unsafe { SetErrorMode(0x0001 | 0x8000) };
        let show_all = self.show_all_storage.load(Ordering::SeqCst);

        struct Vol {
            volume: Volume,
            disk: Option<u32>,
            removable: bool,
            media: bool,
        }
        let mut volumes = Vec::new();
        for letter in 'A'..='Z' {
            let root_w = wide(&format!("{letter}:\\"));
            let drive_type = unsafe { GetDriveTypeW(root_w.as_ptr()) };
            if drive_type != DRIVE_REMOVABLE && drive_type != DRIVE_FIXED {
                continue;
            }
            let disk = volume_disk_number(letter);
            let mut label = [0u16; 261];
            let mut fs = [0u16; 32];
            let media = unsafe {
                GetVolumeInformationW(
                    root_w.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    fs.as_mut_ptr(),
                    fs.len() as u32,
                )
            } != 0;
            let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
            if media {
                unsafe { GetDiskFreeSpaceExW(root_w.as_ptr(), &mut avail, &mut total, &mut free) };
            }
            volumes.push(Vol {
                volume: Volume {
                    letter: Some(letter),
                    mount_point: None,
                    label: wide_slice_to_string(&label),
                    filesystem: wide_slice_to_string(&fs),
                    total_bytes: total,
                    free_bytes: free,
                },
                disk,
                removable: drive_type == DRIVE_REMOVABLE,
                media,
            });
        }

        let system_letter = system_drive_letter();
        let system_disk = system_letter.and_then(|l| disk_number_of(&format!(r"\\.\{l}:")));

        let mut devices: Vec<Device> = Vec::new();
        let mut targets = HashMap::new();
        let mut covered = Vec::new();

        for disk in enumerate_disks() {
            if Some(disk.number) == system_disk {
                continue;
            }
            let mut desc = open_path(&disk.path, 0)
                .map(|h| query_storage_descriptor(h.get()))
                .unwrap_or_default();
            let (inst_vendor, inst_product) = instance_id_vendor_product(&disk.instance_id);
            desc.vendor = desc.vendor.or(inst_vendor);
            desc.product = desc.product.or(inst_product);

            let parent = usb_parent(disk.dev_inst);
            // Magistrala decyduje, nie nazwa: dyski UASP widnieją jako `SCSI\DISK`.
            let hotplug = parent.is_some()
                || matches!(desc.bus_type, 4 | 7 | 12 | 13)
                || desc.removable_media
                || removal_policy_removable(disk.dev_inst);
            covered.push(disk.number);
            if !hotplug && !show_all {
                continue;
            }

            let mine: Vec<&Vol> = volumes
                .iter()
                .filter(|v| v.disk == Some(disk.number))
                .collect();
            let mut kind = classify_device(
                desc.vendor.as_deref(),
                desc.product.as_deref(),
                Some(disk.instance_id.as_str()),
                desc.device_type,
            );
            if kind == DeviceKind::Unknown {
                kind = match desc.bus_type {
                    7 => DeviceKind::UsbDisk,
                    4 => DeviceKind::FirewireDisk,
                    11 => DeviceKind::SataDisk,
                    _ => DeviceKind::Unknown,
                };
            }
            if parent.is_some() && kind == DeviceKind::Unknown {
                kind = DeviceKind::UsbDisk;
            }
            let label = mine
                .iter()
                .map(|v| v.volume.label.as_str())
                .find(|l| !l.is_empty());
            let display_name =
                device_display_name(desc.vendor.as_deref(), desc.product.as_deref(), label, "");
            let target = parent
                .map(|p| p.1)
                .unwrap_or_else(|| disk.instance_id.clone());
            targets.insert(disk.instance_id.clone(), target);
            devices.push(Device {
                id: DeviceId(disk.instance_id.clone()),
                display_name,
                vendor: desc.vendor,
                product: desc.product,
                serial: desc.serial,
                kind,
                instance_id: Some(disk.instance_id),
                disk_number: Some(disk.number),
                // Dysk bez czytelnego systemu plików (BitLocker, ext4, niesformatowany)
                // nadal jest w porcie i musi dać się odłączyć — „brak nośnika” tylko w czytnikach.
                media_present: kind != DeviceKind::UsbCardReader || mine.iter().any(|v| v.media),
                volumes: mine.iter().map(|v| v.volume.clone()).collect(),
                removable: desc.removable_media,
            });
        }

        // Siatka bezpieczeństwa: wolumeny wymienne oraz dyski USB/FireWire/SD, których
        // nie zwróciło SetupAPI. Dyski USB HDD/SSD mają typ „stały”, więc sam typ
        // napędu nie wystarcza — pytamy też o magistralę.
        for v in &volumes {
            let listed = v
                .disk
                .is_some_and(|d| covered.contains(&d) || Some(d) == system_disk);
            if listed || v.volume.letter == system_letter {
                continue;
            }
            let letter = v.volume.letter.unwrap_or('?');
            if !v.removable && !crate::is_hotplug_bus(volume_bus_type(letter)) {
                continue;
            }
            devices.push(Device {
                id: DeviceId(format!("volume-{letter}")),
                display_name: device_display_name(None, None, Some(&v.volume.label), ""),
                vendor: None,
                product: None,
                serial: None,
                kind: DeviceKind::UsbDisk,
                instance_id: None,
                disk_number: v.disk,
                volumes: vec![v.volume.clone()],
                removable: v.removable,
                media_present: v.media,
            });
        }

        // Przywrócone (lub włożone ponownie) urządzenie nie jest już „odłączone”.
        if let Ok(mut stopped) = self.stopped.lock() {
            stopped.retain(|s| !devices.iter().any(|d| d.id == s.id));
        }
        if let Ok(mut map) = self.targets.lock() {
            map.extend(targets);
        }
        devices.sort_by_key(|d| {
            let letters = d.letters_label();
            if letters.is_empty() {
                format!("~{}", d.disk_number.unwrap_or(u32::MAX))
            } else {
                letters
            }
        });
        Ok(devices)
    }

    fn eject(&self, id: &DeviceId, opts: &EjectOptions) -> Result<EjectOutcome> {
        // Świeże dane + rewalidacja tożsamości tuż przed operacją (urządzenie mogło zniknąć).
        let device = self.fresh_device(id)?;
        let done = |warning| {
            Ok(EjectOutcome {
                device_id: id.clone(),
                warning,
            })
        };
        // Dysk USB (SATA/NVMe w obudowie): odłączamy przez pomocnika, bo tylko tak
        // da się go potem przywrócić na każdym sterowniku USB.
        let restorable = !opts.eject_media_only && self.is_restorable_disk(&device);
        if restorable && !restore::elevated() && silent_return_installed() {
            let request = Request::Eject {
                device: id.0.clone(),
                force: opts.force,
                power_off: opts.power_off,
                close_windows: opts.close_windows,
                kill_programs: opts.kill_programs,
            };
            match restore::run_task(&request) {
                Ok(warning) => {
                    self.remember_stopped(device);
                    return done(warning);
                }
                // Pomocnika nie dało się uruchomić — zostaje zwykła droga.
                Err(restore::TaskError::Unavailable(_)) => {}
                Err(restore::TaskError::Failed(error)) => return Err(error),
            }
        }

        let letters: Vec<char> = device.volumes.iter().filter_map(|v| v.letter).collect();
        if opts.close_windows {
            ask_programs_to_leave(&letters);
        }
        if opts.kill_programs {
            kill_programs_on(&letters);
        }

        if restorable && !opts.force && restore::elevated() {
            let warning = self.detach(&device)?;
            self.remember_stopped(device);
            return done(warning);
        }

        if opts.power_off && device.kind != DeviceKind::UsbCardReader {
            let warning = self.stop_and_eject(&device)?;
            self.remember_stopped(device);
            return done(warning);
        }

        // Bez węzła PnP „wysunięcie nośnika” dysku stałego byłoby fałszywym sukcesem.
        if device.instance_id.is_none() && !device.removable {
            return Err(Error::Unsupported(
                "Windows nie udostępnił węzła tego dysku — uruchom Diagnostykę wykrywania".into(),
            ));
        }

        let media_only = opts.eject_media_only
            || (device.kind == DeviceKind::UsbCardReader && !opts.eject_entire_device);

        if opts.force {
            let media_only = media_only || device.instance_id.is_none();
            self.force_eject(&device, media_only)?;
            if !media_only {
                self.remember_stopped(device);
            }
        } else if media_only || device.instance_id.is_none() {
            // Po wysunięciu samego nośnika czytnik zostaje — nie ma czego „przywracać”.
            self.eject_media(&device)?;
        } else {
            self.eject_via_pnp(&device)?;
            self.remember_stopped(device);
        }
        Ok(EjectOutcome {
            device_id: id.clone(),
            warning: None,
        })
    }

    fn return_target(&self, id: &DeviceId) -> Option<String> {
        self.targets.lock().ok().and_then(|t| t.get(&id.0).cloned())
    }

    fn return_device(&self, id: &DeviceId) -> Result<()> {
        let known = self.targets.lock().ok().and_then(|t| t.get(&id.0).cloned());
        let instance = known
            .or_else(|| id.0.contains('\\').then(|| id.0.clone()))
            .ok_or_else(|| Error::NotFound(id.to_string()))?;
        match restart_device(&instance) {
            // Zwykłe uprawnienia: przez zadanie (bez okna UAC), o ile użytkownik je włączył.
            Err(Error::AccessDenied { .. }) if silent_return_installed() => {
                restore::run_task(&Request::Return(instance.clone()))?;
                if !restore::is_working(&instance) {
                    return Err(Error::Other("Urządzenie nie wróciło.".into()));
                }
            }
            other => other?,
        }
        self.forget_stopped(id);
        Ok(())
    }

    fn locks(&self, id: &DeviceId) -> Result<Vec<LockOwner>> {
        let device = self.fresh_device(id)?;
        let letters: Vec<char> = device.volumes.iter().filter_map(|v| v.letter).collect();
        let mut owners = processes_on_drives(&letters);
        match self.restart_manager_locks(&device) {
            Ok(found) => {
                for owner in found {
                    if !owners.iter().any(|o| o.pid == owner.pid) {
                        owners.push(owner);
                    }
                }
                Ok(owners)
            }
            Err(err) if owners.is_empty() => Err(err),
            Err(_) => Ok(owners),
        }
    }

    fn quick_locks(&self, id: &DeviceId) -> Result<Vec<LockOwner>> {
        let device = self.fresh_device(id)?;
        let letters: Vec<char> = device.volumes.iter().filter_map(|v| v.letter).collect();
        Ok(processes_on_drives(&letters))
    }

    fn disable_device(&self, instance_id: &str) -> Result<()> {
        disable_usb(instance_id)
    }

    fn enable_device(&self, instance_id: &str) -> Result<()> {
        enable_usb(instance_id)
    }

    fn note_stopped(&self, device: Device) {
        self.remember_stopped(device);
    }

    fn diagnostics(&self) -> String {
        diagnostics_report(self)
    }
    fn close_locking_app(&self, owner: &LockOwner) -> Result<()> {
        // Szukamy głównego okna procesu i wysyłamy WM_CLOSE (aplikacja może pokazać
        // dialog „Zapisać zmiany?” — to celowe: nigdy nie niszczymy niezapisanej pracy po cichu).
        let mut search = WindowSearch {
            pid: owner.pid,
            hwnd: std::ptr::null_mut(),
        };
        let _ = unsafe {
            EnumWindows(
                Some(enum_windows_proc),
                &mut search as *mut WindowSearch as isize,
            )
        };
        // EnumWindows zwraca 0 także po naszym „stop” w callbacku, więc o powodzeniu
        // decyduje znalezienie okna, a nie wartość zwracana.
        if search.hwnd.is_null() {
            return Err(Error::Unsupported(format!(
                "nie znaleziono głównego okna procesu {} (PID {}); aplikacja może nie mieć okna",
                owner.process_name, owner.pid
            )));
        }
        let posted = unsafe { PostMessageW(search.hwnd, WM_CLOSE, 0, 0) };
        if posted == 0 {
            return Err(last_error("PostMessageW(WM_CLOSE)"));
        }
        Ok(())
    }

    fn terminate_owner(&self, owner: &LockOwner, confirmed: bool) -> Result<()> {
        // Brama bezpieczeństwa niezależna od GUI (trait też ją ma — obrona w głąb):
        if !confirmed {
            return Err(Error::NotPermitted(
                "zakończenie procesu wymaga potwierdzenia użytkownika".into(),
            ));
        }
        // Chronimy przed ponownym użyciem PID: bez czasu startu nie zabijamy.
        let expected_start = owner.process_started_at.ok_or_else(|| {
            Error::NotPermitted(
                "brak czasu startu procesu właściciela — nie można wykluczyć ponownego użycia PID"
                    .into(),
            )
        })?;

        match terminate(owner.pid, expected_start) {
            Err(Error::AccessDenied { .. }) if silent_return_installed() => {
                let path = owner
                    .path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned());
                let started = expected_start
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos() as u64);
                restore::run_task(&Request::Kill {
                    pid: owner.pid,
                    started,
                    name: owner.process_name.clone(),
                    path: path.unwrap_or_default(),
                })?;
                Ok(())
            }
            result => result,
        }
    }

    fn close_file(&self, owner: &LockOwner) -> Result<()> {
        let (Some(handle), Some(path)) = (owner.handle, owner.path.as_ref()) else {
            return Err(Error::Unsupported(
                "to nie jest otwarty plik — użyj „Zamknij program”".into(),
            ));
        };
        let path = path.to_string_lossy().into_owned();
        match close_handle(owner.pid, handle, &path) {
            // Program z wyższymi uprawnieniami — przez pomocnika, bez pytania UAC.
            Err(Error::AccessDenied { .. }) if silent_return_installed() => {
                restore::run_task(&Request::CloseFile {
                    pid: owner.pid,
                    handle,
                    path,
                })?;
                Ok(())
            }
            result => result,
        }
    }

    fn stopped_devices(&self) -> Vec<Device> {
        let mut list = {
            let mut stopped = self.stopped.lock().unwrap_or_else(|e| e.into_inner());
            // Fizycznie wyjęte urządzenia znikają z listy „przywróć”.
            // Znikają też te, które już działają (przywrócone przez zadanie lub inny program).
            stopped.retain(|d| {
                self.target_of(d)
                    .is_some_and(|t| devnode_present(&t) && !restore::is_working(&t))
            });
            stopped.clone()
        };
        // Węzły „wstrzymane do wysunięcia” (kod 47) — odłączone przed restartem programu
        // albo przez systemowe „Bezpieczne usuwanie sprzętu”.
        for node in usb_storage_nodes() {
            if !matches!(
                node.problem,
                CM_PROB_HELD_FOR_EJECT | CM_PROB_WILL_BE_REMOVED
            ) {
                continue;
            }
            let known = list.iter().any(|d| {
                self.target_of(d)
                    .is_some_and(|t| t.eq_ignore_ascii_case(&node.instance_id))
            });
            if !known {
                if let Ok(mut targets) = self.targets.lock() {
                    targets.insert(node.instance_id.clone(), node.instance_id.clone());
                }
                list.push(Device {
                    id: DeviceId(node.instance_id.clone()),
                    display_name: node.name,
                    vendor: None,
                    product: None,
                    serial: None,
                    kind: DeviceKind::UsbDisk,
                    instance_id: Some(node.instance_id),
                    disk_number: None,
                    volumes: Vec::new(),
                    removable: true,
                    media_present: true,
                });
            }
        }
        list
    }
}

/// Litera dysku z katalogiem Windows (zwykle C:) — do wykluczenia dysku systemowego z listy.
fn system_drive_letter() -> Option<char> {
    let mut buf = [0u16; 260];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len == 0 {
        return None;
    }
    let path = wide_slice_to_string(&buf[..(len as usize).min(buf.len())]);
    path.chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
}

/// Nazwa początkowa urządzenia: model producenta z literą dysku, np. „SanDisk Ultra (E:)”.
/// Gdy deskryptor i instance ID nie dają producenta/modelu, używamy etykiety wolumenu
/// (tak robi Safely Remove — użytkownik widzi swoją nazwę pendrive'a, nie generyk).
fn device_display_name(
    vendor: Option<&str>,
    product: Option<&str>,
    volume_label: Option<&str>,
    letter: &str,
) -> String {
    let mut technical = match (vendor, product) {
        (Some(v), Some(p)) if !p.trim().is_empty() => format!("{v} {p}").trim().to_owned(),
        (_, Some(p)) if !p.trim().is_empty() => p.to_owned(),
        (Some(v), _) if !v.trim().is_empty() => v.to_owned(),
        _ => String::new(),
    };
    if technical.trim().is_empty() {
        technical = volume_label
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .unwrap_or("")
            .to_owned();
    }
    if technical.is_empty() {
        if letter.is_empty() {
            "USB Mass Storage Device".to_owned()
        } else {
            format!("USB Mass Storage Device ({letter}:)")
        }
    } else if letter.is_empty() {
        technical
    } else {
        format!("{technical} ({letter}:)")
    }
}

/// Czy system jest w trybie ciemnym (rejestr Personalize → AppsUseLightTheme).
/// Brak odczytu = jasny (zgodnie z konwencją „jeżeli preferencja niedostępna, jasny”).
pub fn system_prefers_dark() -> bool {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let mut hkey: Handle = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if rc != 0 || hkey.is_null() {
        return false;
    }
    let value_name = wide("AppsUseLightTheme");
    let mut value_type: u32 = 0;
    let mut value: u32 = 0;
    let mut value_size: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            &mut value as *mut u32 as *mut u8,
            &mut value_size,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    rc == 0 && value == 0
}

// ---------------------------------------------------------------------------
// Testy czystych funkcji (parsowanie deskryptora, klasyfikacja, FILETIME)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Zatrzymanie dysku (SCSI pass-through)
// ---------------------------------------------------------------------------

/// `IOCTL_SCSI_PASS_THROUGH` = CTL_CODE(4, 0x0401, BUFFERED, READ|WRITE).
const IOCTL_SCSI_PASS_THROUGH: u32 = ctl_code(4, 0x0401, METHOD_BUFFERED, 3);

#[repr(C)]
#[derive(Clone, Copy)]
struct ScsiPassThrough {
    length: u16,
    scsi_status: u8,
    path_id: u8,
    target_id: u8,
    lun: u8,
    cdb_length: u8,
    sense_info_length: u8,
    data_in: u8,
    data_transfer_length: u32,
    timeout_seconds: u32,
    data_buffer_offset: usize,
    sense_info_offset: u32,
    cdb: [u8; 16],
}

/// SCSI START STOP UNIT z bitem START=0. `true` tylko przy statusie GOOD.
fn scsi_stop_unit(disk: Handle) -> bool {
    let header = std::mem::size_of::<ScsiPassThrough>();
    let mut request: ScsiPassThrough = unsafe { std::mem::zeroed() };
    request.length = header as u16;
    request.cdb_length = 6;
    request.sense_info_length = 32;
    request.data_in = 2; // SCSI_IOCTL_DATA_UNSPECIFIED
    request.timeout_seconds = 20;
    request.sense_info_offset = header as u32;
    request.cdb[0] = 0x1B;
    let mut buffer = vec![0u8; header + 32];
    unsafe { std::ptr::write_unaligned(buffer.as_mut_ptr().cast(), request) };
    let input = buffer.clone();
    device_io_control(disk, IOCTL_SCSI_PASS_THROUGH, Some(&input), &mut buffer).is_some()
        && buffer[2] == 0
}

fn lock_volume(handle: Handle) -> bool {
    (0..10).any(|_| {
        let ok = device_io_control(handle, FSCTL_LOCK_VOLUME, None, &mut []).is_some();
        if !ok {
            std::thread::sleep(Duration::from_millis(150));
        }
        ok
    })
}

// ---------------------------------------------------------------------------
// Węzły USB magazynujące: wyłączanie, włączanie, urządzenia bez dysku
// ---------------------------------------------------------------------------

const CM_DISABLE_PERSIST: u32 = 0x0000_0008;
const CM_PROB_HELD_FOR_EJECT: u32 = 47;
const CM_PROB_WILL_BE_REMOVED: u32 = 21;
const DIGCF_ALLCLASSES: u32 = 0x0000_0004;

struct UsbNode {
    instance_id: String,
    name: String,
    service: String,
    problem: u32,
}

fn devnode_text(dev_inst: u32, property: u32) -> String {
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let cr = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            dev_inst,
            property,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
            0,
        )
    };
    if cr == CR_SUCCESS {
        wide_slice_to_string(&buf)
    } else {
        String::new()
    }
}

/// Obecne urządzenia USB pamięci masowej (sterowniki USBSTOR / UASPStor), także te,
/// które nie wystawiają dysku (odłączone, wyłączone, bez sterownika).
fn usb_storage_nodes() -> Vec<UsbNode> {
    let mut nodes = Vec::new();
    let enumerator = wide("USB");
    let set = unsafe {
        SetupDiGetClassDevsW(
            std::ptr::null(),
            enumerator.as_ptr(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    };
    if set == INVALID_HANDLE || set.is_null() {
        return nodes;
    }
    for index in 0.. {
        let mut info: SpDevInfoData = unsafe { std::mem::zeroed() };
        info.cb_size = std::mem::size_of::<SpDevInfoData>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(set, index, &mut info) } == 0 {
            break;
        }
        let service = devnode_text(info.dev_inst, 0x05); // CM_DRP_SERVICE
        let upper = service.to_ascii_uppercase();
        if upper != "USBSTOR" && upper != "UASPSTOR" {
            continue;
        }
        let Some(instance_id) = device_id_of(info.dev_inst) else {
            continue;
        };
        let mut name = devnode_text(info.dev_inst, 0x0D); // CM_DRP_FRIENDLYNAME
        if name.is_empty() {
            name = devnode_text(info.dev_inst, 0x01); // CM_DRP_DEVICEDESC
        }
        let (mut status, mut problem) = (0u32, 0u32);
        if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.dev_inst, 0) }
            != CR_SUCCESS
            || status & 0x0000_0400 == 0
        {
            problem = 0; // DN_HAS_PROBLEM nieustawione
        }
        nodes.push(UsbNode {
            instance_id,
            name,
            service,
            problem,
        });
    }
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    nodes
}

fn usb_only(instance_id: &str) -> Result<()> {
    let upper = instance_id.to_ascii_uppercase();
    if upper.starts_with("USB\\") && !upper.contains("ROOT_HUB") {
        Ok(())
    } else {
        Err(Error::NotPermitted(
            "wyłączać i włączać można tylko urządzenia USB".into(),
        ))
    }
}

/// Trwałe wyłączenie (uprzejme: sterownik i otwarte pliki mogą je zawetować).
fn disable_usb(instance_id: &str) -> Result<()> {
    usb_only(instance_id)?;
    let dev_inst = locate_devnode(instance_id)?;
    match unsafe { CM_Disable_DevNode(dev_inst, CM_DISABLE_PERSIST) } {
        CR_SUCCESS => Ok(()),
        CR_REMOVE_VETOED => Err(Error::Vetoed {
            veto_type: "PNP_VetoOutstandingOpen".into(),
            veto_name: "urządzenie jest w użyciu".into(),
        }),
        cr => Err(cr_to_error(cr, "CM_Disable_DevNode")),
    }
}

fn enable_usb(instance_id: &str) -> Result<()> {
    usb_only(instance_id)?;
    let dev_inst = locate_devnode(instance_id)?;
    match unsafe { CM_Enable_DevNode(dev_inst, 0) } {
        CR_SUCCESS => Ok(()),
        cr => Err(cr_to_error(cr, "CM_Enable_DevNode")),
    }
}

// ---------------------------------------------------------------------------
// Procesy „stojące” na urządzeniu (folder roboczy / plik programu)
// ---------------------------------------------------------------------------

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    default_heap: usize,
    module_id: u32,
    threads: u32,
    parent_pid: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

fn on_drive(path: &str, letters: &[char]) -> bool {
    let path = path.trim_start_matches(r"\\?\").trim_start_matches(r"\??\");
    let mut chars = path.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) => letters.contains(&letter.to_ascii_uppercase()),
        _ => false,
    }
}

fn read_memory<const N: usize>(process: Handle, address: usize) -> Option<[u8; N]> {
    let mut out = [0u8; N];
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            process,
            address as *const c_void,
            out.as_mut_ptr() as *mut c_void,
            N,
            &mut read,
        )
    };
    (ok != 0 && read == N).then_some(out)
}

/// Folder roboczy obcego procesu, czytany z jego PEB. Układ `RTL_USER_PROCESS_PARAMETERS`
/// nie jest w pełni udokumentowany, więc to wynik „best effort” (tylko build x64).
fn working_directory(process: Handle) -> Option<String> {
    if !cfg!(target_pointer_width = "64") {
        return None;
    }
    // Proces 32-bitowy: ProcessWow64Information (26) daje adres PEB32.
    let mut peb32 = 0usize;
    unsafe {
        NtQueryInformationProcess(
            process,
            26,
            &mut peb32 as *mut usize as *mut c_void,
            8,
            std::ptr::null_mut(),
        )
    };
    let (address, length) = if peb32 != 0 {
        let params = u32::from_le_bytes(read_memory::<4>(process, peb32 + 0x10)?) as usize;
        let text = read_memory::<8>(process, params + 0x24)?;
        (
            u32::from_le_bytes(text[4..8].try_into().ok()?) as usize,
            u16::from_le_bytes([text[0], text[1]]) as usize,
        )
    } else {
        // PROCESS_BASIC_INFORMATION: PebBaseAddress to drugie pole.
        let mut basic = [0usize; 6];
        let status = unsafe {
            NtQueryInformationProcess(
                process,
                0,
                basic.as_mut_ptr() as *mut c_void,
                48,
                std::ptr::null_mut(),
            )
        };
        if status < 0 {
            return None;
        }
        let params = u64::from_le_bytes(read_memory::<8>(process, basic[1] + 0x20)?) as usize;
        let text = read_memory::<16>(process, params + 0x38)?;
        (
            u64::from_le_bytes(text[8..16].try_into().ok()?) as usize,
            u16::from_le_bytes([text[0], text[1]]) as usize,
        )
    };
    if length == 0 || length > 4096 {
        return None;
    }
    let mut raw = vec![0u8; length];
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            process,
            address as *const c_void,
            raw.as_mut_ptr() as *mut c_void,
            length,
            &mut read,
        )
    };
    if ok == 0 || read != length {
        return None;
    }
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

fn process_image(process: Handle) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// Programy korzystające z dysku: uruchomione z niego, stojące w jego folderze oraz
/// każdy otwarty plik osobno (żeby dało się zamknąć tylko jego).
fn processes_on_drives(letters: &[char]) -> Vec<LockOwner> {
    let mut owners = processes_running_on(letters);
    if !letters.is_empty() {
        for (pid, handle, path) in handle_holders(letters) {
            owners.extend(owner_of_handle(pid, handle, path));
        }
    }
    owners
}

/// Procesy, których program albo folder roboczy leży na którejś z liter urządzenia.
/// Procesy niedostępne bez uprawnień są pomijane.
fn processes_running_on(letters: &[char]) -> Vec<LockOwner> {
    let mut owners = Vec::new();
    if letters.is_empty() {
        return owners;
    }
    // TH32CS_SNAPPROCESS
    let snapshot = OwnedHandle(unsafe { CreateToolhelp32Snapshot(0x2, 0) });
    if snapshot.get() == INVALID_HANDLE || snapshot.get().is_null() {
        return owners;
    }
    let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
    entry.size = std::mem::size_of::<ProcessEntry>() as u32;
    let mut more = unsafe { Process32FirstW(snapshot.get(), &mut entry) };
    while more != 0 {
        let pid = entry.pid;
        let name = wide_slice_to_string(&entry.exe);
        more = unsafe { Process32NextW(snapshot.get(), &mut entry) };
        if pid == std::process::id() || pid == 0 {
            continue;
        }
        // QUERY_INFORMATION | VM_READ, a gdy się nie da — QUERY_LIMITED_INFORMATION.
        let mut process = OwnedHandle(unsafe { OpenProcess(0x0400 | 0x0010, 0, pid) });
        if process.get().is_null() {
            process = OwnedHandle(unsafe { OpenProcess(0x1000, 0, pid) });
        }
        if process.get().is_null() {
            continue;
        }
        let image = process_image(process.get()).filter(|p| on_drive(p, letters));
        let cwd = working_directory(process.get()).filter(|p| on_drive(p, letters));
        let (path, source) = match (cwd, image) {
            (_, Some(image)) => (image, LockSource::ProcessImage),
            (Some(cwd), None) => (cwd, LockSource::WorkingDirectory),
            (None, None) => continue,
        };
        let mut created = FileTime::default();
        let (mut a, mut b, mut c) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        let timed =
            unsafe { GetProcessTimes(process.get(), &mut created, &mut a, &mut b, &mut c) } != 0;
        let mut window = WindowSearch {
            pid,
            hwnd: std::ptr::null_mut(),
        };
        unsafe {
            EnumWindows(
                Some(enum_windows_proc),
                &mut window as *mut WindowSearch as isize,
            )
        };
        owners.push(LockOwner {
            pid,
            process_name: name,
            path: Some(path.into()),
            source,
            can_close_gracefully: !window.hwnd.is_null(),
            process_started_at: timed.then(|| created.to_system_time()).flatten(),
            handle: None,
        });
    }
    owners
}

fn owner_of_handle(pid: u32, handle: u64, path: String) -> Option<LockOwner> {
    // QUERY_LIMITED_INFORMATION
    let process = OwnedHandle(unsafe { OpenProcess(0x1000, 0, pid) });
    if process.get().is_null() {
        return None;
    }
    let image = process_image(process.get()).unwrap_or_default();
    let name = image.rsplit('\\').next().unwrap_or_default().to_owned();
    let mut times = [FileTime::default(); 4];
    let [created, exit, kernel, user] = &mut times;
    let timed = unsafe { GetProcessTimes(process.get(), created, exit, kernel, user) } != 0;
    let mut window = WindowSearch {
        pid,
        hwnd: std::ptr::null_mut(),
    };
    unsafe {
        EnumWindows(
            Some(enum_windows_proc),
            &mut window as *mut WindowSearch as isize,
        )
    };
    Some(LockOwner {
        pid,
        process_name: name,
        path: Some(path.into()),
        source: LockSource::NativeHandleTable,
        can_close_gracefully: !window.hwnd.is_null(),
        process_started_at: timed.then(|| times[0].to_system_time()).flatten(),
        handle: Some(handle),
    })
}

/// `SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX` (układ znany z ntdll, nieudokumentowany).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct HandleEntry {
    object: usize,
    pid: usize,
    handle: usize,
    access: u32,
    backtrace: u16,
    type_index: u16,
    attributes: u32,
    reserved: u32,
}

fn system_handles() -> Vec<HandleEntry> {
    let mut words = 1usize << 18;
    while words <= 1 << 26 {
        let mut buffer = vec![0usize; words];
        // SystemExtendedHandleInformation = 64
        let status = unsafe {
            NtQuerySystemInformation(
                64,
                buffer.as_mut_ptr().cast(),
                (words * std::mem::size_of::<usize>()) as u32,
                std::ptr::null_mut(),
            )
        };
        // STATUS_INFO_LENGTH_MISMATCH
        if status as u32 == 0xC000_0004 {
            words *= 2;
            continue;
        }
        if status < 0 {
            break;
        }
        let room = (words - 2) * std::mem::size_of::<usize>() / std::mem::size_of::<HandleEntry>();
        let count = buffer[0].min(room);
        // Dwa słowa nagłówka (liczba, zarezerwowane), dalej wpisy.
        let first = unsafe { buffer.as_ptr().add(2) }.cast::<HandleEntry>();
        return unsafe { std::slice::from_raw_parts(first, count) }.to_vec();
    }
    Vec::new()
}

/// Procesy trzymające uchwyt do pliku lub folderu na podanych literach. Bez sterownika
/// i bez administratora widać programy tego samego użytkownika. Skan ma limit czasu, bo
/// zapytanie o niektóre uchwyty potrafi się zawiesić — wtedy zwracamy to, co już mamy.
fn handle_holders(letters: &[char]) -> Vec<(u32, u64, String)> {
    let found = std::sync::Arc::new(Mutex::new(Vec::new()));
    let (done, wait) = std::sync::mpsc::channel();
    let (out, letters) = (found.clone(), letters.to_vec());
    std::thread::spawn(move || {
        scan_handles(&letters, &out);
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(Duration::from_secs(3));
    let result = found.lock().map(|f| f.clone()).unwrap_or_default();
    result
}

fn scan_handles(letters: &[char], found: &Mutex<Vec<(u32, u64, String)>>) {
    // Numer typu „File” zależy od wersji Windows — odczytujemy go z własnego uchwytu.
    let Some(probe) = open_path("NUL", GENERIC_READ) else {
        return;
    };
    let handles = system_handles();
    let me = std::process::id() as usize;
    let Some(file_type) = handles
        .iter()
        .find(|h| h.pid == me && h.handle == probe.get() as usize)
        .map(|h| h.type_index)
    else {
        return;
    };
    let mut processes: HashMap<usize, OwnedHandle> = HashMap::new();
    let mut matched = std::collections::HashSet::new();
    let mut name = [0u16; 1024];
    for entry in handles {
        // 0x0012019F to typowe potoki, na których zapytanie o nazwę się zawiesza.
        if entry.type_index != file_type
            || entry.pid == me
            || entry.pid <= 4
            || entry.access == 0x0012_019F
            || matched.len() >= 200
        {
            continue;
        }
        // PROCESS_DUP_HANDLE
        let process = processes
            .entry(entry.pid)
            .or_insert_with(|| OwnedHandle(unsafe { OpenProcess(0x40, 0, entry.pid as u32) }));
        if process.get().is_null() {
            continue;
        }
        let mut copy: Handle = std::ptr::null_mut();
        // DUPLICATE_SAME_ACCESS = 2
        let ok = unsafe {
            DuplicateHandle(
                process.get(),
                entry.handle as Handle,
                GetCurrentProcess(),
                &mut copy,
                0,
                0,
                2,
            )
        };
        if ok == 0 {
            continue;
        }
        let copy = OwnedHandle(copy);
        // FILE_TYPE_DISK = 1
        if unsafe { GetFileType(copy.get()) } != 1 {
            continue;
        }
        let length = unsafe {
            GetFinalPathNameByHandleW(copy.get(), name.as_mut_ptr(), name.len() as u32, 0)
        } as usize;
        if length == 0 || length >= name.len() {
            continue;
        }
        let path = String::from_utf16_lossy(&name[..length]);
        // Ten sam plik otwarty kilka razy przez jeden program pokazujemy raz.
        if on_drive(&path, letters) && matched.insert((entry.pid, path.clone())) {
            if let Ok(mut list) = found.lock() {
                list.push((
                    entry.pid as u32,
                    entry.handle as u64,
                    path.trim_start_matches(r"\\?\").to_owned(),
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Zamykanie okien z odłączanego dysku (jak Eksplorator i USB Disk Ejector)
// ---------------------------------------------------------------------------

/// `DEV_BROADCAST_VOLUME` z dbt.h.
#[repr(C)]
struct DevBroadcastVolume {
    size: u32,
    device_type: u32,
    reserved: u32,
    unit_mask: u32,
    flags: u16,
}

struct WindowList {
    pids: Vec<u32>,
    windows: Vec<(Handle, u32)>,
}

extern "system" fn collect_windows_proc(hwnd: Handle, lparam: isize) -> i32 {
    // SAFETY: `windows_of` przekazuje wskaźnik na żywy `WindowList`.
    let list = unsafe { &mut *(lparam as *mut WindowList) };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if list.pids.contains(&pid) {
        list.windows.push((hwnd, pid));
    }
    1
}

fn windows_of(pids: Vec<u32>) -> Vec<(Handle, u32)> {
    let mut list = WindowList {
        pids,
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(
            Some(collect_windows_proc),
            &mut list as *mut WindowList as isize,
        )
    };
    list.windows
}

/// Programy, które wolno poprosić o zamknięcie: nigdy powłoka Windows (zamknięcie
/// pulpitu otwiera okno zamykania systemu) i nigdy my sami.
fn closable_users(letters: &[char]) -> Vec<u32> {
    let mut pids: Vec<u32> = processes_on_drives(letters)
        .into_iter()
        .filter(|o| o.pid != std::process::id())
        .filter(|o| !o.process_name.eq_ignore_ascii_case("explorer.exe"))
        .map(|o| o.pid)
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// 1. Mówi programom „tego dysku już nie ma” (`DBT_DEVICEREMOVECOMPLETE` z `DBTF_MEDIA`) —
///    WinRust zamyka wtedy karty z tego dysku, a gdy były tam wszystkie, całe okno.
/// 2. Kto nadal korzysta z dysku, dostaje zwykłe `WM_CLOSE` (może zapytać o zapis).
///    Nic nie jest zabijane siłą.
fn ask_programs_to_leave(letters: &[char]) {
    if letters.is_empty() {
        return;
    }
    let users = closable_users(letters);
    if users.is_empty() {
        return;
    }
    let notice = DevBroadcastVolume {
        size: std::mem::size_of::<DevBroadcastVolume>() as u32,
        device_type: 2, // DBT_DEVTYP_VOLUME
        reserved: 0,
        unit_mask: letters
            .iter()
            .filter(|l| l.is_ascii_uppercase())
            .fold(0, |mask, l| mask | 1u32 << (*l as u32 - 'A' as u32)),
        flags: 1, // DBTF_MEDIA
    };
    for (hwnd, _) in windows_of(users) {
        let mut answer = 0usize;
        // WM_DEVICECHANGE, DBT_DEVICEREMOVECOMPLETE, SMTO_ABORTIFHUNG
        unsafe {
            SendMessageTimeoutW(
                hwnd,
                0x0219,
                0x8004,
                &notice as *const DevBroadcastVolume as isize,
                0x0002,
                500,
                &mut answer,
            )
        };
    }
    std::thread::sleep(Duration::from_millis(900));

    let mut asked = false;
    for (hwnd, _) in windows_of(closable_users(letters)) {
        // Tylko główne, widoczne okna z tytułem (GW_OWNER = 4).
        let main = unsafe {
            IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, 4).is_null()
                && GetWindowTextLengthW(hwnd) > 0
        };
        if main {
            asked |= unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) } != 0;
        }
    }
    if asked {
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(300));
            if closable_users(letters).is_empty() {
                break;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Kończenie programów z dysku i zamykanie pojedynczych plików
// ---------------------------------------------------------------------------

fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0;
    (unsafe { ProcessIdToSessionId(pid, &mut session) } != 0).then_some(session)
}

/// Czy wolno ruszać ten program: nie systemowy, nie my i z tej samej sesji.
fn may_touch(pid: u32, name: &str) -> bool {
    pid > 4
        && pid != std::process::id()
        && !is_protected_process(name)
        && session_of(pid) == session_of(std::process::id())
}

/// Kończy proces, o ile to nadal ten sam (czas startu).
fn terminate(pid: u32, started: SystemTime) -> Result<()> {
    // PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION
    let process = OwnedHandle(unsafe { OpenProcess(0x0001 | 0x1000, 0, pid) });
    if process.get().is_null() {
        return Err(last_error(&format!("OpenProcess(PID {pid})")));
    }
    let mut times = [FileTime::default(); 4];
    let [created, exit, kernel, user] = &mut times;
    if unsafe { GetProcessTimes(process.get(), created, exit, kernel, user) } == 0 {
        return Err(last_error("GetProcessTimes"));
    }
    if times[0].to_system_time() != Some(started) {
        return Err(Error::NotPermitted(format!(
            "PID {pid} należy już do innego programu — przerwano"
        )));
    }
    if unsafe { TerminateProcess(process.get(), 1) } == 0 {
        return Err(last_error("TerminateProcess"));
    }
    Ok(())
}

/// Programy uruchomione z odłączanego dysku: najpierw `WM_CLOSE`, po 2 s koniec procesu.
/// Bez pytania — opcja `kill_programs_on_eject`.
fn kill_programs_on(letters: &[char]) {
    // Nigdy na dyskach wewnętrznych (opcja „Pokazuj wszystkie dyski”).
    let letters: Vec<char> = letters
        .iter()
        .copied()
        .filter(|l| external_letter(&format!("{l}:")).is_some())
        .collect();
    let letters = letters.as_slice();
    let targets = || -> Vec<LockOwner> {
        processes_running_on(letters)
            .into_iter()
            .filter(|o| o.source == LockSource::ProcessImage)
            .filter(|o| may_touch(o.pid, &o.process_name))
            .collect()
    };
    let running = targets();
    if running.is_empty() {
        return;
    }
    for (hwnd, _) in windows_of(running.iter().map(|o| o.pid).collect()) {
        if unsafe { IsWindowVisible(hwnd) } != 0 {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
    }
    for _ in 0..8 {
        if targets().is_empty() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    for owner in targets() {
        if let Some(started) = owner.process_started_at {
            let _ = terminate(owner.pid, started);
        }
    }
    std::thread::sleep(Duration::from_millis(400));
}

/// Litera dysku zewnętrznego (nigdy systemowego) — tylko tam zamykamy pliki i programy.
fn external_letter(path: &str) -> Option<char> {
    let mut chars = path.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    if chars.next() != Some(':') || system_drive_letter() == Some(letter) {
        return None;
    }
    let root = wide(&format!("{letter}:\\"));
    let removable = unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_REMOVABLE;
    (removable || crate::is_hotplug_bus(volume_bus_type(letter))).then_some(letter)
}

/// Zamyka jeden uchwyt w cudzym procesie (`DUPLICATE_CLOSE_SOURCE`). Tuż przedtem
/// sprawdza, że pod tym numerem nadal jest ten sam plik na dysku zewnętrznym.
fn close_handle(pid: u32, handle: u64, path: &str) -> Result<()> {
    if external_letter(path).is_none() {
        return Err(Error::NotPermitted(
            "zamykać można tylko pliki z dysku zewnętrznego".into(),
        ));
    }
    // PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION
    let process = OwnedHandle(unsafe { OpenProcess(0x40 | 0x1000, 0, pid) });
    if process.get().is_null() {
        return Err(last_error(&format!("OpenProcess(PID {pid})")));
    }
    let image = process_image(process.get()).unwrap_or_default();
    let name = image.rsplit('\\').next().unwrap_or_default();
    // Okno Eksploratora wolno: zamykamy plik, nie program.
    if !name.eq_ignore_ascii_case("explorer.exe") && !may_touch(pid, name) {
        return Err(Error::NotPermitted(format!(
            "nie zamykam plików programu {name}"
        )));
    }
    let source = handle as usize as Handle;
    let mut copy: Handle = std::ptr::null_mut();
    // DUPLICATE_SAME_ACCESS = 2
    let ok = unsafe {
        DuplicateHandle(
            process.get(),
            source,
            GetCurrentProcess(),
            &mut copy,
            0,
            0,
            2,
        )
    };
    if ok == 0 {
        return Err(last_error("DuplicateHandle"));
    }
    let copy = OwnedHandle(copy);
    let mut buffer = [0u16; 1024];
    let same = unsafe { GetFileType(copy.get()) } == 1 && {
        let length = unsafe {
            GetFinalPathNameByHandleW(copy.get(), buffer.as_mut_ptr(), buffer.len() as u32, 0)
        } as usize;
        length > 0
            && length < buffer.len()
            && String::from_utf16_lossy(&buffer[..length]).trim_start_matches(r"\\?\") == path
    };
    drop(copy);
    if !same {
        return Err(Error::Other("Ten plik jest już zamknięty.".into()));
    }
    // DUPLICATE_CLOSE_SOURCE = 1
    let ok = unsafe {
        DuplicateHandle(
            process.get(),
            source,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            0,
            1,
        )
    };
    if ok == 0 {
        return Err(last_error("zamknięcie pliku"));
    }
    Ok(())
}

/// Zlecenie „Zakończ proces” dla pomocnika: program musi teraz korzystać z dysku zewnętrznego.
fn kill_user_of(pid: u32, started: u64, name: &str, path: &str) -> Result<()> {
    let letter = external_letter(path)
        .ok_or_else(|| Error::NotPermitted("to nie jest dysk zewnętrzny".into()))?;
    if !may_touch(pid, name)
        || !processes_on_drives(&[letter])
            .iter()
            .any(|o| o.pid == pid && o.process_name == name)
    {
        return Err(Error::NotPermitted(format!(
            "{name} nie korzysta z dysku {letter}:"
        )));
    }
    terminate(pid, UNIX_EPOCH + Duration::from_nanos(started))
}

// ---------------------------------------------------------------------------
// Diagnostyka
// ---------------------------------------------------------------------------

/// Co widzi system — do wysłania, gdy jakiegoś dysku brakuje na liście.
fn diagnostics_report(provider: &WindowsProvider) -> String {
    use std::fmt::Write;
    let mut out = format!(
        "Ejectra {} — diagnostyka wykrywania\r\n\r\n== Litery dysków ==\r\n",
        env!("CARGO_PKG_VERSION")
    );
    unsafe { SetErrorMode(0x0001 | 0x8000) };
    let system = system_drive_letter();
    for letter in 'A'..='Z' {
        let root = wide(&format!("{letter}:\\"));
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        if kind <= 1 {
            continue;
        }
        let _ = writeln!(
            out,
            "{letter}: typ={kind} dysk={:?} magistrala={} systemowy={}\r",
            volume_disk_number(letter),
            volume_bus_type(letter),
            system == Some(letter)
        );
    }
    let _ = writeln!(out, "\r\n== Dyski fizyczne (GUID_DEVINTERFACE_DISK) ==\r");
    let disks = enumerate_disks();
    if disks.is_empty() {
        let _ = writeln!(
            out,
            "BŁĄD: Windows nie zwrócił żadnego dysku (ostatni kod {}). To usterka programu \
             lub uprawnień — każdy komputer ma co najmniej dysk systemowy.\r",
            last_os_code()
        );
    }
    for disk in disks {
        let desc = open_path(&disk.path, 0)
            .map(|h| query_storage_descriptor(h.get()))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "nr={} magistrala={} wymienny={} politykaUsuwania={}\r\n  id={}\r\n  węzełUSB={:?}\r\n  nazwa={:?} {:?}\r",
            disk.number,
            desc.bus_type,
            desc.removable_media,
            removal_policy_removable(disk.dev_inst),
            disk.instance_id,
            usb_parent(disk.dev_inst).map(|p| p.1),
            desc.vendor,
            desc.product
        );
    }
    let _ = writeln!(out, "\r\n== Urządzenia USB pamięci masowej ==\r");
    for node in usb_storage_nodes() {
        let _ = writeln!(
            out,
            "{} [{}] kodProblemu={}\r\n  {}\r",
            node.name, node.service, node.problem, node.instance_id
        );
    }
    let _ = writeln!(out, "\r\n== Przywracanie ==\r");
    out.push_str(&restore::report());
    let _ = writeln!(out, "\r\n== Lista programu ==\r");
    match provider.discover() {
        Ok(devices) => {
            for d in devices {
                let _ = writeln!(
                    out,
                    "{} | {} | {} | nośnik={}\r",
                    d.display_name,
                    d.letters_label(),
                    d.kind.label_pl(),
                    d.media_present
                );
            }
        }
        Err(e) => {
            let _ = writeln!(out, "błąd: {e}\r");
        }
    }
    out
}

#[link(name = "kernel32")]
extern "system" {
    // kernel32: zrzut buforów, lista procesów, ścieżka i pamięć procesu.
    fn FlushFileBuffers(file: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn DuplicateHandle(
        source_process: Handle,
        source: Handle,
        target_process: Handle,
        target: *mut Handle,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn GetFileType(file: Handle) -> u32;
    fn GetFinalPathNameByHandleW(file: Handle, path: *mut u16, size: u32, flags: u32) -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn QueryFullProcessImageNameW(
        process: Handle,
        flags: u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn ReadProcessMemory(
        process: Handle,
        address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    // ntdll: adres PEB obcego procesu.
    fn NtQuerySystemInformation(
        class: u32,
        buffer: *mut c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
    fn NtQueryInformationProcess(
        process: Handle,
        class: u32,
        info: *mut c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
}

#[link(name = "setupapi")]
extern "system" {
    // setupapi: enumeracja wszystkich urządzeń USB.
    fn SetupDiEnumDeviceInfo(set: Handle, index: u32, info: *mut SpDevInfoData) -> i32;
}

#[link(name = "cfgmgr32")]
extern "system" {
    // cfgmgr32: kod problemu węzła.
    fn CM_Get_DevNode_Status(status: *mut u32, problem: *mut u32, dev_inst: u32, flags: u32)
        -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctl_codes_match_winioctl_h() {
        // Wartości policzone ręcznie z definicji winioctl.h.
        assert_eq!(IOCTL_STORAGE_GET_DEVICE_NUMBER, 0x002D_1080);
        assert_eq!(IOCTL_STORAGE_QUERY_PROPERTY, 0x002D_1400);
        assert_eq!(IOCTL_STORAGE_EJECT_MEDIA, 0x002D_4808);
        assert_eq!(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, 0x0056_0000);
    }

    #[test]
    fn parses_storage_descriptor() {
        let mut buf = vec![0u8; 128];
        buf[8] = 7; // FILE_DEVICE_DISK
        buf[10] = 1; // RemovableMedia
        let put = |buf: &mut [u8], at: usize, s: &[u8]| {
            buf[at..at + s.len()].copy_from_slice(s);
        };
        let off = |buf: &mut [u8], at: usize, v: u32| {
            buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
        };
        put(&mut buf, 28, b"SanDisk\0");
        put(&mut buf, 40, b"Ultra\0");
        put(&mut buf, 52, b"4C530001\0");
        off(&mut buf, 12, 28);
        off(&mut buf, 16, 40);
        off(&mut buf, 24, 52);

        let info = parse_storage_descriptor(&buf);
        assert_eq!(info.vendor.as_deref(), Some("SanDisk"));
        assert_eq!(info.product.as_deref(), Some("Ultra"));
        assert_eq!(info.serial.as_deref(), Some("4C530001"));
        assert_eq!(info.device_type, 7);
        assert!(info.removable_media);
    }

    #[test]
    fn classifies_card_reader_and_usb_disk() {
        assert_eq!(
            classify_device(
                Some("Generic"),
                Some("Storage Device"),
                Some("USBSTOR\\X"),
                7
            ),
            DeviceKind::UsbCardReader
        );
        assert_eq!(
            classify_device(
                Some("SanDisk"),
                Some("Ultra"),
                Some("USBSTOR\\DISK&VEN_SANDISK"),
                7
            ),
            DeviceKind::UsbDisk
        );
        assert_eq!(
            classify_device(Some("WDC"), Some("WD Elements"), Some("USBSTOR\\DISK"), 7),
            DeviceKind::UsbDisk
        );
        assert_eq!(
            classify_device(None, None, Some("SCSI\\DISK"), 7),
            DeviceKind::Unknown
        );
        // Pusty deskryptor (DeviceType 0), ale instancja USBSTOR — to wciąż dysk USB.
        assert_eq!(
            classify_device(None, None, Some("USBSTOR\\DISK&VEN_GENERIC&PROD_FLASH"), 0),
            DeviceKind::UsbDisk
        );
    }

    #[test]
    fn parses_instance_id_tokens_and_label_fallback() {
        let (vendor, product) =
            instance_id_vendor_product("USBSTOR\\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\\4C530001&0");
        assert_eq!(vendor.as_deref(), Some("SANDISK"));
        assert_eq!(product.as_deref(), Some("ULTRA"));

        // Brak producenta/modelu -> nazwa z etykiety wolumenu (priorytet przed generykiem).
        assert_eq!(
            device_display_name(None, None, Some("PENDRIVE"), "E"),
            "PENDRIVE (E:)"
        );
        // Producent/model wygrywają z etykietą.
        assert_eq!(
            device_display_name(Some("SanDisk"), Some("Ultra"), Some("PENDRIVE"), "E"),
            "SanDisk Ultra (E:)"
        );
        // Wszystko puste -> generyk jak dawniej.
        assert_eq!(
            device_display_name(None, None, Some(""), "E"),
            "USB Mass Storage Device (E:)"
        );
    }

    #[test]
    fn filetime_epoch_conversion() {
        // 116444736000000000 ticków 100ns = 0x019D_B1DE_D53E_8000 = 1970-01-01T00:00:00Z.
        let t = filetime_to_system_time(0x019D_B1DE, 0xD53E_8000).unwrap();
        assert_eq!(t, UNIX_EPOCH);
        assert_eq!(filetime_to_system_time(0, 0), None);
    }

    #[test]
    fn veto_labels() {
        assert_eq!(veto_type_label(3), "PNP_VetoWindowsApp");
        assert_eq!(veto_type_label(99), "Unknown(99)");
    }
}
