//! „Przywróć” — urządzenie z kodem 47 (odłączone, ale nadal w porcie) wraca do systemu.
//!
//! Samo wyłącz/włącz takiego węzła nie działa (patrz uwe-sieber.de/drivetools_e.html,
//! RestartSrDev). Działa reset portu koncentratora (`IOCTL_USB_HUB_CYCLE_PORT`), czyli to samo
//! co wyjęcie i włożenie wtyczki. Windows 8+ pozwala na to tylko administratorowi.
//!
//! Żeby nie pytać o zgodę przy każdym kliknięciu, jednorazowo tworzymy zadanie w Harmonogramie
//! zadań. Uruchamia ono kopię programu z `Program Files` (zwykły użytkownik jej nie podmieni),
//! która umie tylko jedno: przywrócić odłączone urządzenie USB.
//!
//! FFI: `cfgmgr32` (węzły i interfejsy), `shell32` (`IsUserAnAdmin`, `SHGetFolderPathW`).

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ejectra_core::error::{Error, Result};

use super::*;
use crate::restore_logic::{
    is_usb_device_id, port_from_location, task_xml, HELPER_EXE, IOCTL_USB_HUB_CYCLE_PORT, TASK_NAME,
};

/// cfgmgr32.h: `CM_DRP_*` = `SPDRP_*` + 1.
const CM_DRP_LOCATION_INFORMATION: u32 = 0x0E;
const CM_DRP_ADDRESS: u32 = 0x1D;
const DN_STARTED: u32 = 0x0000_0008;
const DN_HAS_PROBLEM: u32 = 0x0000_0400;
const CM_PROB_WILL_BE_REMOVED: u32 = 21;
const CM_PROB_DISABLED: u32 = 22;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CSIDL_PROGRAM_FILES: i32 = 0x26;

/// usbiodef.h: {F18A0E88-C30C-11D0-8815-00A0C906BED8}.
const GUID_DEVINTERFACE_USB_HUB: Guid = Guid {
    data1: 0xf18a_0e88,
    data2: 0xc30c,
    data3: 0x11d0,
    data4: [0x88, 0x15, 0x00, 0xa0, 0xc9, 0x06, 0xbe, 0xd8],
};

#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Get_Child(child: *mut u32, dev_inst: u32, flags: u32) -> u32;
    fn CM_Get_Sibling(sibling: *mut u32, dev_inst: u32, flags: u32) -> u32;
    fn CM_Get_Device_Interface_List_SizeW(
        length: *mut u32,
        class_guid: *const Guid,
        device_id: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        class_guid: *const Guid,
        device_id: *const u16,
        buffer: *mut u16,
        length: u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn SHGetFolderPathW(
        hwnd: Handle,
        folder: i32,
        token: Handle,
        flags: u32,
        path: *mut u16,
    ) -> i32;
}

// ---------------------------------------------------------------------------
// Stan węzła
// ---------------------------------------------------------------------------

fn status_of(dev_inst: u32) -> Option<(u32, u32)> {
    let (mut status, mut problem) = (0u32, 0u32);
    let cr = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, dev_inst, 0) };
    (cr == CR_SUCCESS).then(|| {
        if status & DN_HAS_PROBLEM == 0 {
            problem = 0;
        }
        (status, problem)
    })
}

/// Węzeł obecny w systemie (bez „widm” po wyjętych urządzeniach).
fn present_devnode(instance_id: &str) -> Option<u32> {
    let w = wide(instance_id);
    let mut dev_inst = 0u32;
    (unsafe { CM_Locate_DevNodeW(&mut dev_inst, w.as_ptr(), 0) } == CR_SUCCESS).then_some(dev_inst)
}

/// Urządzenie naprawdę działa: obecne, uruchomione, bez kodu problemu.
pub(super) fn is_working(instance_id: &str) -> bool {
    present_devnode(instance_id)
        .and_then(status_of)
        .is_some_and(|(status, problem)| status & DN_STARTED != 0 && problem == 0)
}

fn wait_working(instance_id: &str, timeout: Duration) -> bool {
    let started = Instant::now();
    loop {
        if is_working(instance_id) {
            return true;
        }
        if started.elapsed() > timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

// ---------------------------------------------------------------------------
// Trzy sposoby przywrócenia
// ---------------------------------------------------------------------------

fn port_number(dev_inst: u32) -> Option<u32> {
    let mut value = 0u32;
    let mut len = 4u32;
    let cr = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            dev_inst,
            CM_DRP_ADDRESS,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut c_void,
            &mut len,
            0,
        )
    };
    if cr == CR_SUCCESS && value > 0 {
        return Some(value);
    }
    port_from_location(&devnode_text(dev_inst, CM_DRP_LOCATION_INFORMATION))
}

fn parent_of(dev_inst: u32) -> Option<u32> {
    let mut parent = 0u32;
    (unsafe { CM_Get_Parent(&mut parent, dev_inst, 0) } == CR_SUCCESS).then_some(parent)
}

fn hub_path(hub: u32) -> Option<String> {
    let id = wide(&device_id_of(hub)?);
    let mut len = 0u32;
    if unsafe {
        CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVINTERFACE_USB_HUB, id.as_ptr(), 0)
    } != CR_SUCCESS
        || len < 2
    {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    if unsafe {
        CM_Get_Device_Interface_ListW(
            &GUID_DEVINTERFACE_USB_HUB,
            id.as_ptr(),
            buf.as_mut_ptr(),
            len,
            0,
        )
    } != CR_SUCCESS
    {
        return None;
    }
    Some(wide_slice_to_string(&buf)).filter(|p| !p.is_empty())
}

/// Reset portu, w którym tkwi urządzenie (jak wyjęcie i włożenie wtyczki).
fn cycle_port(dev_inst: u32) -> std::result::Result<(), String> {
    let port = port_number(dev_inst).ok_or("nie znam numeru portu")?;
    let hub = parent_of(dev_inst).ok_or("brak koncentratora nad urządzeniem")?;
    let path = hub_path(hub).ok_or("koncentrator nie ma interfejsu")?;
    let handle = open_path(&path, GENERIC_WRITE)
        .ok_or_else(|| format!("nie można otworzyć koncentratora (błąd {})", last_os_code()))?;
    // USB_CYCLE_PORT_PARAMS { ULONG ConnectionIndex; ULONG StatusReturned; }
    let mut params = [0u8; 8];
    params[..4].copy_from_slice(&port.to_le_bytes());
    let input = params;
    device_io_control(
        handle.get(),
        IOCTL_USB_HUB_CYCLE_PORT,
        Some(&input),
        &mut params,
    )
    .map(|_| ())
    .ok_or_else(|| format!("port {port}: reset odrzucony (błąd {})", last_os_code()))
}

fn restart_node(dev_inst: u32) -> std::result::Result<(), String> {
    let disabled = unsafe { CM_Disable_DevNode(dev_inst, 0) };
    // Włączamy zawsze — nie wolno zostawić urządzenia wyłączonego.
    let mut enabled = unsafe { CM_Enable_DevNode(dev_inst, 0) };
    if enabled != CR_SUCCESS {
        std::thread::sleep(Duration::from_millis(500));
        enabled = unsafe { CM_Enable_DevNode(dev_inst, 0) };
    }
    if enabled == CR_SUCCESS {
        Ok(())
    } else {
        Err(format!("wyłącz={disabled:#x}, włącz={enabled:#x}"))
    }
}

/// Czy nad koncentratorem wisi tylko to urządzenie (wtedy restart nikomu nie przeszkodzi).
fn only_child(hub: u32, dev_inst: u32) -> bool {
    let mut child = 0u32;
    if unsafe { CM_Get_Child(&mut child, hub, 0) } != CR_SUCCESS || child != dev_inst {
        return false;
    }
    let mut sibling = 0u32;
    unsafe { CM_Get_Sibling(&mut sibling, child, 0) != CR_SUCCESS }
}

/// Przywraca odłączone urządzenie USB. Wymaga administratora (inaczej `AccessDenied`).
/// Sukces tylko wtedy, gdy węzeł naprawdę znów działa.
pub fn restart_device(instance_id: &str) -> Result<()> {
    if !is_usb_device_id(instance_id) {
        return Err(Error::NotPermitted(
            "przywracać można tylko urządzenia USB".into(),
        ));
    }
    if is_working(instance_id) {
        return Ok(());
    }
    if unsafe { IsUserAnAdmin() } == 0 {
        return Err(Error::AccessDenied {
            code: ERROR_ACCESS_DENIED,
        });
    }
    let dev_inst = present_devnode(instance_id)
        .ok_or_else(|| Error::Other("Urządzenia nie ma już w porcie. Włóż je ponownie.".into()))?;
    let mut log = Vec::new();

    if status_of(dev_inst).is_some_and(|s| s.1 == CM_PROB_DISABLED) {
        unsafe { CM_Enable_DevNode(dev_inst, 0) };
        if wait_working(instance_id, Duration::from_secs(8)) {
            return Ok(());
        }
    }

    match cycle_port(dev_inst) {
        Ok(()) if wait_working(instance_id, Duration::from_secs(12)) => return Ok(()),
        Ok(()) => log.push("reset portu: urządzenie nie wstało".to_owned()),
        Err(e) => log.push(e),
    }

    if let Some(dev_inst) = present_devnode(instance_id) {
        match restart_node(dev_inst) {
            Ok(()) if wait_working(instance_id, Duration::from_secs(5)) => return Ok(()),
            Ok(()) => log.push("restart urządzenia: nadal stoi".to_owned()),
            Err(e) => log.push(e),
        }
        match parent_of(dev_inst) {
            Some(hub) if only_child(hub, dev_inst) => match restart_node(hub) {
                Ok(()) if wait_working(instance_id, Duration::from_secs(10)) => return Ok(()),
                Ok(()) => log.push("restart koncentratora: nadal stoi".to_owned()),
                Err(e) => log.push(e),
            },
            _ => log.push("koncentratora nie restartuję — są na nim inne urządzenia".to_owned()),
        }
    }

    Err(Error::Other(format!(
        "Nie udało się przywrócić urządzenia. Wyjmij je i włóż ponownie.\n\nSzczegóły: {}",
        log.join("; ")
    )))
}

// ---------------------------------------------------------------------------
// Przywracanie bez pytań UAC (zadanie w Harmonogramie zadań)
// ---------------------------------------------------------------------------

fn install_dir() -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    let hr = unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            CSIDL_PROGRAM_FILES,
            std::ptr::null_mut(),
            0,
            buf.as_mut_ptr(),
        )
    };
    (hr == 0).then(|| PathBuf::from(wide_slice_to_string(&buf)).join("Ejectra"))
}

fn request_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("Ejectra").join("przywroc.txt"))
}

fn log_path() -> Option<PathBuf> {
    install_dir().map(|dir| dir.join("przywracanie.log"))
}

/// `schtasks.exe` zawsze z katalogu Windows (nigdy z `PATH`), bez migającego okna konsoli.
fn schtasks(args: &[&str]) -> bool {
    let mut buf = [0u16; 260];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len == 0 {
        return false;
    }
    let exe = PathBuf::from(wide_slice_to_string(&buf))
        .join("System32")
        .join("schtasks.exe");
    Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Czy przywracanie bez pytań jest włączone.
pub fn silent_return_installed() -> bool {
    install_dir().is_some_and(|dir| dir.join(HELPER_EXE).is_file())
        && schtasks(&["/Query", "/TN", TASK_NAME])
}

/// Jednorazowe włączenie (proces musi mieć uprawnienia administratora).
pub fn install_silent_return() -> Result<()> {
    if unsafe { IsUserAnAdmin() } == 0 {
        return Err(Error::AccessDenied {
            code: ERROR_ACCESS_DENIED,
        });
    }
    let dir = install_dir().ok_or_else(|| Error::Other("brak folderu Program Files".into()))?;
    std::fs::create_dir_all(&dir)?;
    let helper = dir.join(HELPER_EXE);
    let current = std::env::current_exe()?;
    if current != helper {
        if let Err(err) = std::fs::copy(&current, &helper) {
            // Kopia może akurat działać — wtedy zostaje poprzednia.
            if !helper.is_file() {
                return Err(err.into());
            }
        }
    }
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(name)) => format!("{domain}\\{name}"),
        _ => return Err(Error::Other("nie znam nazwy użytkownika".into())),
    };
    let xml = task_xml(&user, &helper.to_string_lossy());
    // schtasks oczekuje UTF-16 z BOM.
    let bytes: Vec<u8> = std::iter::once(0xFEFFu16)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let file = dir.join("zadanie.xml");
    std::fs::write(&file, bytes)?;
    if schtasks(&[
        "/Create",
        "/TN",
        TASK_NAME,
        "/XML",
        &file.to_string_lossy(),
        "/F",
    ]) {
        Ok(())
    } else {
        Err(Error::Other(
            "Harmonogram zadań odmówił utworzenia zadania.".into(),
        ))
    }
}

/// Wyłącza przywracanie bez pytań i sprząta pliki (wymaga administratora).
pub fn remove_silent_return() -> Result<()> {
    if unsafe { IsUserAnAdmin() } == 0 {
        return Err(Error::AccessDenied {
            code: ERROR_ACCESS_DENIED,
        });
    }
    if schtasks(&["/Query", "/TN", TASK_NAME]) && !schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]) {
        return Err(Error::Other("nie udało się usunąć zadania".into()));
    }
    if let Some(dir) = install_dir() {
        for name in [HELPER_EXE, "zadanie.xml", "przywracanie.log"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let _ = std::fs::remove_dir(dir);
    }
    Ok(())
}

/// Przywraca przez zadanie — bez żadnego okna z pytaniem. Wynik sprawdzamy sami
/// (czy węzeł działa), więc pomocnik nie musi nic zapisywać w folderze użytkownika.
pub fn silent_return(instance_id: &str) -> Result<()> {
    // Jeden plik żądania → jedno przywracanie naraz.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());

    let request = request_path().ok_or_else(|| Error::Other("brak LOCALAPPDATA".into()))?;
    if let Some(dir) = request.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&request, instance_id)?;
    // Po dacie zapisu poznajemy, że pomocnik skończył właśnie to żądanie.
    let log_time = || log_path().and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
    let before = log_time();
    if !schtasks(&["/Run", "/TN", TASK_NAME]) {
        return Err(Error::Other(
            "Nie udało się uruchomić zadania przywracania.".into(),
        ));
    }
    let started = Instant::now();
    let mut details = "zadanie nie zapisało wyniku".to_owned();
    let mut ok = false;
    while started.elapsed() < Duration::from_secs(50) {
        if is_working(instance_id) {
            ok = true;
            break;
        }
        if log_time() != before {
            // Pomocnik skończył; sukces potwierdza tylko stan urządzenia.
            ok = wait_working(instance_id, Duration::from_secs(2));
            if let Some(text) = log_path().and_then(|p| std::fs::read_to_string(p).ok()) {
                details = text;
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = std::fs::remove_file(&request);
    if ok {
        return Ok(());
    }
    Err(Error::Other(format!(
        "Nie udało się przywrócić urządzenia. Wyjmij je i włóż ponownie.\n\n{details}"
    )))
}

/// Strona zadania (`--return-request`): czyta żądanie i przywraca tylko urządzenie,
/// które faktycznie zostało odłączone (kod 47 albo 21). Wyłączonych na stałe nie rusza.
pub fn run_return_request() -> Result<()> {
    use std::io::Read;
    let result = (|| {
        let path = request_path().ok_or_else(|| Error::Other("brak LOCALAPPDATA".into()))?;
        let mut text = String::new();
        std::fs::File::open(path)?
            .take(512)
            .read_to_string(&mut text)?;
        let id = text.trim();
        if !is_usb_device_id(id) {
            return Err(Error::NotPermitted("to nie jest urządzenie USB".into()));
        }
        let held = present_devnode(id)
            .and_then(status_of)
            .is_some_and(|s| matches!(s.1, CM_PROB_HELD_FOR_EJECT | CM_PROB_WILL_BE_REMOVED));
        if !held {
            return Err(Error::NotPermitted(
                "urządzenie nie czeka na przywrócenie".into(),
            ));
        }
        restart_device(id)
    })();
    if let Some(path) = log_path() {
        let line = match &result {
            Ok(()) => "przywrócono".to_owned(),
            Err(e) => e.to_string(),
        };
        let _ = std::fs::write(path, line);
    }
    result
}

/// Sekcja „Przywracanie” w diagnostyce.
pub(super) fn report() -> String {
    let mut out = format!(
        "administrator={} zadanieBezPytań={}\r\n",
        unsafe { IsUserAnAdmin() } != 0,
        silent_return_installed()
    );
    for node in usb_storage_nodes() {
        if let Some(dev_inst) = present_devnode(&node.instance_id) {
            let hub = parent_of(dev_inst).and_then(hub_path);
            out += &format!(
                "{}\r\n  port={:?} koncentrator={}\r\n",
                node.instance_id,
                port_number(dev_inst),
                hub.as_deref().unwrap_or("brak interfejsu")
            );
        }
    }
    if let Some(log) = log_path().and_then(|p| std::fs::read_to_string(p).ok()) {
        out += &format!("ostatni wynik zadania: {log}\r\n");
    }
    out
}
