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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ejectra_core::error::{Error, Result};

use super::*;
use crate::restore_logic::{
    is_storage_service, is_usb_device_id, port_from_location, task_xml, Request, HELPER_EXE,
    IOCTL_USB_HUB_CYCLE_PORT, OLD_HELPERS, TASK_NAME,
};

/// cfgmgr32.h: `CM_DRP_*` = `SPDRP_*` + 1.
const CM_DRP_SERVICE: u32 = 0x05;
const CM_DRP_LOCATION_INFORMATION: u32 = 0x0E;
const CM_DRP_ADDRESS: u32 = 0x1D;
const DN_STARTED: u32 = 0x0000_0008;
const DN_HAS_PROBLEM: u32 = 0x0000_0400;
const CM_PROB_DISABLED: u32 = 22;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CSIDL_PROGRAM_FILES: i32 = 0x26;
/// setupapi.h: `DIF_PROPERTYCHANGE`, `DICS_PROPCHANGE`, `DICS_FLAG_CONFIGSPECIFIC`.
const DIF_PROPERTYCHANGE: u32 = 0x12;
const DICS_PROPCHANGE: u32 = 3;
const DICS_FLAG_CONFIGSPECIFIC: u32 = 2;

/// `SP_PROPCHANGE_PARAMS`: nagłówek (`cbSize`, `InstallFunction`) i trzy pola.
#[repr(C)]
struct PropChangeParams {
    header_size: u32,
    install_function: u32,
    state_change: u32,
    scope: u32,
    hw_profile: u32,
}

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiCreateDeviceInfoList(class_guid: *const Guid, hwnd: Handle) -> Handle;
    fn SetupDiOpenDeviceInfoW(
        set: Handle,
        instance_id: *const u16,
        hwnd: Handle,
        flags: u32,
        info: *mut SpDevInfoData,
    ) -> i32;
    fn SetupDiSetClassInstallParamsW(
        set: Handle,
        info: *mut SpDevInfoData,
        params: *const PropChangeParams,
        size: u32,
    ) -> i32;
    fn SetupDiCallClassInstaller(function: u32, set: Handle, info: *mut SpDevInfoData) -> i32;
}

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

/// „Uruchom urządzenie ponownie” — to samo, co robi `devcon restart` i Menedżer urządzeń.
/// Dla kodu 21 (po odłączeniu przez `CM_Query_And_Remove_SubTree`) to wystarcza.
fn property_change(instance_id: &str) -> std::result::Result<(), String> {
    let set = unsafe { SetupDiCreateDeviceInfoList(std::ptr::null(), std::ptr::null_mut()) };
    if set == INVALID_HANDLE || set.is_null() {
        return Err("brak listy urządzeń".into());
    }
    let id = wide(instance_id);
    let mut info: SpDevInfoData = unsafe { std::mem::zeroed() };
    info.cb_size = std::mem::size_of::<SpDevInfoData>() as u32;
    let params = PropChangeParams {
        header_size: 8,
        install_function: DIF_PROPERTYCHANGE,
        state_change: DICS_PROPCHANGE,
        scope: DICS_FLAG_CONFIGSPECIFIC,
        hw_profile: 0,
    };
    let ok = unsafe {
        SetupDiOpenDeviceInfoW(set, id.as_ptr(), std::ptr::null_mut(), 0, &mut info) != 0
            && SetupDiSetClassInstallParamsW(
                set,
                &mut info,
                &params,
                std::mem::size_of::<PropChangeParams>() as u32,
            ) != 0
            && SetupDiCallClassInstaller(DIF_PROPERTYCHANGE, set, &mut info) != 0
    };
    let code = last_os_code();
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    if ok {
        Ok(())
    } else {
        Err(format!("ponowne uruchomienie odrzucone (błąd {code:#x})"))
    }
}

fn restart_node(dev_inst: u32) -> std::result::Result<(), String> {
    let disabled = unsafe { CM_Disable_DevNode(dev_inst, 0) };
    // Włączamy zawsze — nie wolno zostawić urządzenia wyłączonego.
    let mut enabled = unsafe { CM_Enable_DevNode(dev_inst, 0) };
    if enabled != CR_SUCCESS {
        std::thread::sleep(Duration::from_millis(500));
        enabled = unsafe { CM_Enable_DevNode(dev_inst, 0) };
    }
    if disabled == CR_SUCCESS && enabled == CR_SUCCESS {
        Ok(())
    } else {
        Err(format!("wyłącz={disabled:#x}, włącz={enabled:#x}"))
    }
}

/// Nazwa działającej pamięci masowej pod koncentratorem (poza przywracaną). Restart
/// koncentratora wyrwałby ją w trakcie pracy. Mysz i klawiatura wracają same po sekundzie.
fn other_storage_under(hub: u32, target: u32, depth: u32) -> Option<String> {
    let mut node = 0u32;
    if depth > 6 || unsafe { CM_Get_Child(&mut node, hub, 0) } != CR_SUCCESS {
        return None;
    }
    loop {
        if node != target {
            let working = status_of(node).is_some_and(|(s, p)| s & DN_STARTED != 0 && p == 0);
            if working && is_storage_service(&devnode_text(node, CM_DRP_SERVICE)) {
                return Some(device_id_of(node).unwrap_or_default());
            }
            if let Some(found) = other_storage_under(node, target, depth + 1) {
                return Some(found);
            }
        }
        let mut next = 0u32;
        if unsafe { CM_Get_Sibling(&mut next, node, 0) } != CR_SUCCESS {
            return None;
        }
        node = next;
    }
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
    if !elevated() {
        return Err(Error::AccessDenied {
            code: ERROR_ACCESS_DENIED,
        });
    }
    let dev_inst = present_devnode(instance_id)
        .ok_or_else(|| Error::Other("Urządzenia nie ma już w porcie. Włóż je ponownie.".into()))?;
    let mut log = Vec::new();
    let came_back = |step: std::result::Result<(), String>,
                     label: &str,
                     seconds: u64,
                     log: &mut Vec<String>| {
        match step {
            Ok(()) if wait_working(instance_id, Duration::from_secs(seconds)) => return true,
            Ok(()) => log.push(format!("{label}: urządzenie nie wstało")),
            Err(e) => log.push(format!("{label}: {e}")),
        }
        false
    };

    let problem = status_of(dev_inst).map_or(0, |s| s.1);
    if problem == CM_PROB_DISABLED {
        unsafe { CM_Enable_DevNode(dev_inst, 0) };
        if wait_working(instance_id, Duration::from_secs(8)) {
            return Ok(());
        }
    }
    // Kod 21: wystarczy uruchomić sam węzeł — działa na każdym sterowniku USB (także VIA).
    if problem != CM_PROB_HELD_FOR_EJECT
        && came_back(property_change(instance_id), "uruchomienie", 10, &mut log)
    {
        return Ok(());
    }
    // Reset portu: obsługują go sterowniki Microsoftu; cudze zwykle zwracają błąd 1.
    if came_back(cycle_port(dev_inst), "reset portu", 12, &mut log) {
        return Ok(());
    }
    if let Some(dev_inst) = present_devnode(instance_id) {
        if came_back(property_change(instance_id), "uruchomienie", 4, &mut log)
            || came_back(restart_node(dev_inst), "restart urządzenia", 5, &mut log)
        {
            return Ok(());
        }
        if let Some(hub) = parent_of(dev_inst) {
            match other_storage_under(hub, dev_inst, 0) {
                None => {
                    if came_back(restart_node(hub), "restart koncentratora", 15, &mut log) {
                        return Ok(());
                    }
                    if let Some(id) = device_id_of(hub) {
                        if came_back(property_change(&id), "koncentrator", 15, &mut log) {
                            return Ok(());
                        }
                    }
                }
                Some(other) => log.push(format!(
                    "na tym samym koncentratorze pracuje inny dysk ({other}) — odłącz go \
                     i kliknij „Przywróć” jeszcze raz"
                )),
            }
        }
    }

    Err(Error::Other(format!(
        "Nie udało się przywrócić urządzenia. Wyjmij je i włóż ponownie.\n\nSzczegóły: {}",
        log.join("; ")
    )))
}

pub(super) fn elevated() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Nazwa usługi koncentratora nad urządzeniem (do diagnostyki: `USBHUB3` to Microsoft).
fn hub_service(hub: u32) -> String {
    devnode_text(hub, CM_DRP_SERVICE)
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
    if !elevated() {
        return Err(Error::AccessDenied {
            code: ERROR_ACCESS_DENIED,
        });
    }
    let dir = install_dir().ok_or_else(|| Error::Other("brak folderu Program Files".into()))?;
    std::fs::create_dir_all(&dir)?;
    for old in OLD_HELPERS {
        let _ = std::fs::remove_file(dir.join(old));
    }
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
    if !elevated() {
        return Err(Error::AccessDenied {
            code: ERROR_ACCESS_DENIED,
        });
    }
    if schtasks(&["/Query", "/TN", TASK_NAME]) && !schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]) {
        return Err(Error::Other("nie udało się usunąć zadania".into()));
    }
    if let Some(dir) = install_dir() {
        for name in [HELPER_EXE, "zadanie.xml", "przywracanie.log"]
            .into_iter()
            .chain(OLD_HELPERS)
        {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let _ = std::fs::remove_dir(dir);
    }
    Ok(())
}

/// Dlaczego zlecenie dla pomocnika się nie powiodło.
pub(super) enum TaskError {
    /// Nie dało się go nawet przekazać — wolno spróbować zwykłą drogą.
    Unavailable(String),
    /// Pomocnik wykonał zlecenie i zgłosił błąd.
    Failed(Error),
}

impl From<TaskError> for Error {
    fn from(error: TaskError) -> Error {
        match error {
            TaskError::Unavailable(text) => Error::Other(text),
            TaskError::Failed(error) => error,
        }
    }
}

/// Wysyła zlecenie przez zadanie z Harmonogramu — bez żadnego okna z pytaniem.
/// Zwraca ostrzeżenie pomocnika (np. „dysk nie przyjął polecenia zatrzymania”).
pub(super) fn run_task(request: &Request) -> std::result::Result<Option<String>, TaskError> {
    // Jeden plik żądania → jedno zlecenie naraz.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());

    let unavailable = |text: &str| TaskError::Unavailable(text.to_owned());
    let nonce = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let text = request
        .encode(&nonce)
        .ok_or_else(|| unavailable("niedozwolone znaki w zleceniu"))?;
    let path = request_path().ok_or_else(|| unavailable("brak LOCALAPPDATA"))?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, text).map_err(|e| unavailable(&e.to_string()))?;
    if !schtasks(&["/Run", "/TN", TASK_NAME]) {
        return Err(unavailable("Nie udało się uruchomić zadania pomocnika."));
    }
    let started = Instant::now();
    let mut answer = None;
    while started.elapsed() < Duration::from_secs(75) {
        let log = log_path().and_then(|p| std::fs::read_to_string(p).ok());
        // Wynik jest kompletny dopiero, gdy po statusie stoi znak nowej linii.
        let result = log
            .as_deref()
            .and_then(|l| l.strip_prefix(&format!("{nonce}\n")))
            .and_then(|rest| rest.split_once('\n'));
        if let Some((status, message)) = result {
            answer = Some((status.to_owned(), message.to_owned()));
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = std::fs::remove_file(&path);
    match answer {
        Some((status, message)) => match status.as_str() {
            "ok" => Ok(Some(message).filter(|m| !m.is_empty())),
            "veto" => Err(TaskError::Failed(Error::Vetoed {
                veto_type: message,
                veto_name: "otwarte pliki na urządzeniu".into(),
            })),
            _ => Err(TaskError::Failed(Error::Other(message))),
        },
        // Nie wiemy, czy pomocnik jeszcze działa — nie powtarzamy operacji.
        None => Err(TaskError::Failed(Error::Other(
            "Pomocnik nie odpowiedział. Wyłącz i włącz „Działanie bez pytań UAC”.".into(),
        ))),
    }
}

/// Wykonuje zlecenie po stronie pomocnika. Plik zlecenia może podmienić każdy program
/// tego użytkownika, więc każde pole sprawdzamy: wolno ruszać tylko urządzenia USB.
fn execute(request: Request) -> Result<Option<String>> {
    let provider = WindowsProvider::new(false);
    let storage_node = |id: &str| {
        is_usb_device_id(id)
            && locate_devnode(id)
                .is_ok_and(|node| is_storage_service(&devnode_text(node, CM_DRP_SERVICE)))
    };
    let denied = || Error::NotPermitted("to nie jest pamięć USB".into());
    match request {
        Request::Return(id) => {
            let held = is_usb_device_id(&id)
                && present_devnode(&id).and_then(status_of).is_some_and(|s| {
                    matches!(s.1, CM_PROB_HELD_FOR_EJECT | CM_PROB_WILL_BE_REMOVED)
                });
            if !held {
                return Err(Error::NotPermitted(
                    "urządzenie nie czeka na przywrócenie".into(),
                ));
            }
            restart_device(&id).map(|()| None)
        }
        Request::Eject {
            device,
            force,
            power_off,
            close_windows,
            kill_programs,
        } => provider
            .eject(
                &DeviceId(device),
                &EjectOptions {
                    force,
                    power_off,
                    close_windows,
                    kill_programs,
                    ..EjectOptions::default()
                },
            )
            .map(|outcome| outcome.warning),
        Request::CloseFile { pid, handle, path } => close_handle(pid, handle, &path).map(|()| None),
        Request::Kill {
            pid,
            started,
            name,
            path,
        } => kill_user_of(pid, started, &name, &path).map(|()| None),
        Request::Disable(id) if storage_node(&id) => disable_usb(&id).map(|()| None),
        Request::Enable(id) if storage_node(&id) => enable_usb(&id).map(|()| None),
        Request::Disable(_) | Request::Enable(_) => Err(denied()),
    }
}

/// Strona zadania (`--return-request`): czyta zlecenie, wykonuje i zapisuje wynik.
pub fn run_return_request() -> Result<()> {
    use std::io::Read;
    let path = request_path().ok_or_else(|| Error::Other("brak LOCALAPPDATA".into()))?;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(4096)
        .read_to_string(&mut text)?;
    let (nonce, request) =
        Request::decode(&text).ok_or_else(|| Error::Other("błędne zlecenie".into()))?;
    let result = execute(request);
    if let Some(log) = log_path() {
        let (status, message) = match &result {
            Ok(warning) => ("ok", warning.clone().unwrap_or_default()),
            Err(Error::Vetoed { veto_type, .. }) => ("veto", veto_type.clone()),
            Err(e) => ("err", e.to_string()),
        };
        let _ = std::fs::write(log, format!("{nonce}\n{status}\n{message}"));
    }
    result.map(|_| ())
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
            let parent = parent_of(dev_inst);
            let hub = parent.and_then(hub_path);
            out += &format!(
                "{}\r\n  port={:?} sterownikKoncentratora={} koncentrator={}\r\n",
                node.instance_id,
                port_number(dev_inst),
                parent.map(hub_service).unwrap_or_default(),
                hub.as_deref().unwrap_or("brak interfejsu")
            );
        }
    }
    if let Some(log) = log_path().and_then(|p| std::fs::read_to_string(p).ok()) {
        out += &format!("ostatni wynik zadania: {log}\r\n");
    }
    out
}
