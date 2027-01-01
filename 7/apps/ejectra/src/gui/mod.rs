//! Natywny interfejs Win32: ikona w zasobniku, menu odłączania i okno z listą urządzeń.
//!
//! Wszystkie wolne operacje (wykrywanie, odłączanie) idą w osobnych wątkach i wracają
//! jako `Event` + komunikat `WM_EVENT`. Pożyczki stanu `APP` nigdy nie obejmują wywołań,
//! które pompują komunikaty (menu, okienka), bo procedura okna jest wielowejściowa.

mod dialogs;
mod flyout;
mod menu;
mod util;
mod view;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetExitCodeProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use ejectra_core::config::{default_config_path, AutorunEvent, Config, DisabledDevice, ThemePref};
use ejectra_core::{
    autorun, reminder, Device, DeviceId, DeviceKind, DeviceProvider, EjectOptions, Error,
    LockOwner, MockProvider,
};
use ejectra_windows::Request;

use menu::Row;
use util::*;

const CLASS: &str = "EjectraMain";
const WM_TRAY: u32 = WM_APP + 1;
const WM_EVENT: u32 = WM_APP + 2;
const WM_SHOWAPP: u32 = WM_APP + 3;
/// Odśwież karty (np. tuż po kliknięciu „Odłącz”, żeby było widać, że coś się dzieje).
const WM_REFRESH: u32 = WM_APP + 4;

const TIMER_CHANGE: usize = 1;
const TIMER_POLL: usize = 2;
const HOTKEY_ID: i32 = 1;

const CMD_EJECT: usize = 100;
const CMD_RETURN: usize = 101;
const CMD_OPEN: usize = 102;
const CMD_LOCKS: usize = 103;
const CMD_RENAME: usize = 104;
const CMD_HIDE: usize = 105;
const CMD_EJECT_ALL: usize = 106;
const CMD_REFRESH: usize = 107;
const CMD_OPTIONS: usize = 108;
const CMD_ABOUT: usize = 109;
const CMD_EXIT: usize = 110;
const CMD_SHOW: usize = 111;
const CMD_POWEROFF: usize = 112;
const CMD_DISABLE: usize = 113;
const CMD_ENABLE: usize = 114;
const CMD_DEVSET: usize = 115;
const CMD_AUTORUN: usize = 116;
const CMD_DIAG: usize = 117;
const CMD_MORE: usize = 118;
const CMD_FORCE: usize = 119;
const CMD_SILENT: usize = 120;
/// Skróty urządzeń mają identyfikatory od 10 w górę.
const HOTKEY_DEVICE: i32 = 10;

/// Przyciski pod nagłówkiem (kolejność = indeksy w `update_buttons`).
const BUTTONS: [view::Button; 7] = [
    (CMD_EJECT, "Odłącz", 110, false),
    (CMD_RETURN, "Przywróć", 100, false),
    (CMD_OPEN, "Otwórz", 90, false),
    (CMD_LOCKS, "Co blokuje?", 110, false),
    (CMD_MORE, "Więcej…", 100, false),
    (CMD_OPTIONS, "Opcje", 80, true),
    (CMD_REFRESH, "Odśwież", 90, true),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Ready,
    Stopped,
    Disabled,
}
/// Pozycje urządzeń w menu zasobnika: podłączone od 1000, odłączone od 2000.
const CMD_DEVICE: usize = 1000;
const CMD_STOPPED: usize = 2000;

enum Event {
    Devices(Result<(Vec<Device>, Vec<Device>), String>),
    Ejected(Device, Result<Option<String>, Failure>),
    Returned(Device, Returned),
    /// Wyłączenie (`true`) albo włączenie (`false`) urządzenia o danym węźle.
    Toggled(bool, DisabledDevice, Result<(), String>),
    Diagnostics(String),
}

enum Returned {
    Done,
    /// Potrzebny administrator, a przywracanie bez pytań nie jest jeszcze włączone.
    NeedsSetup,
    Failed(String),
}

struct Failure {
    text: String,
    busy: bool,
    owners: Vec<LockOwner>,
}

#[derive(Clone, Copy)]
struct Ui {
    hwnd: HWND,
    view: view::View,
}

struct App {
    ui: Ui,
    provider: Arc<dyn DeviceProvider>,
    config: Config,
    config_path: PathBuf,
    demo: bool,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    devices: Vec<Device>,
    stopped: Vec<Device>,
    busy: HashSet<String>,
    /// Odłączone urządzenia, o których trzeba jeszcze przypomnieć (kiedy).
    remind: HashMap<DeviceId, Instant>,
    /// Wiersze listy: (urządzenie, stan).
    rows: Vec<(DeviceId, RowKind)>,
    /// Zarejestrowane skróty urządzeń: (identyfikator skrótu, urządzenie).
    device_keys: Vec<(i32, DeviceId)>,
    /// `None` przed pierwszym wykrywaniem (bez powiadomień o już podłączonych).
    known: Option<HashMap<DeviceId, Device>>,
    scanning: bool,
    scan_again: bool,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

thread_local! {
    static SKIP_CLICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

impl App {
    fn name(&self, d: &Device) -> String {
        self.config
            .custom_name_for(&d.id.0, d.serial.as_deref())
            .unwrap_or(&d.display_name)
            .to_owned()
    }

    fn find(&self, id: &DeviceId) -> Option<Device> {
        self.devices
            .iter()
            .chain(&self.stopped)
            .find(|d| &d.id == id)
            .cloned()
    }

    fn save_config(&self) {
        if !self.demo {
            if let Err(err) = self.config.save(&self.config_path) {
                balloon(
                    self.ui.hwnd,
                    "Nie zapisano ustawień",
                    &err.to_string(),
                    true,
                );
            }
        }
    }

    /// Uruchamia pracę w tle; wynik wraca do wątku okna.
    fn spawn(&self, job: impl FnOnce(Arc<dyn DeviceProvider>, Config) -> Event + Send + 'static) {
        let (tx, provider, config) = (self.tx.clone(), self.provider.clone(), self.config.clone());
        let hwnd = self.ui.hwnd as usize;
        std::thread::spawn(move || {
            if tx.send(job(provider, config)).is_ok() {
                unsafe { PostMessageW(hwnd as HWND, WM_EVENT, 0, 0) };
            }
        });
    }

    fn scan(&mut self) {
        // W trakcie odłączania nie zaglądamy na dyski; wynik odłączania sam wywoła skan.
        if !self.busy.is_empty() {
            return;
        }
        if self.scanning {
            self.scan_again = true;
            return;
        }
        self.scanning = true;
        self.spawn(|provider, _| {
            Event::Devices(
                provider
                    .discover()
                    .map(|d| (d, provider.stopped_devices()))
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// Dymek o urządzeniu, które odłączono kilka minut temu i nadal tkwi w porcie.
    fn remind_forgotten(&mut self) {
        let now = Instant::now();
        let due: Vec<DeviceId> = self
            .remind
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            self.remind.remove(&id);
            if let Some(d) = self.stopped.iter().find(|d| d.id == id) {
                unsafe { MessageBeep(MB_ICONWARNING) };
                balloon(
                    self.ui.hwnd,
                    "Nie zapomnij wyjąć urządzenia",
                    &format!("{} nadal jest w porcie.", self.name(d)),
                    true,
                );
            }
        }
    }

    /// Powód wstrzymania zamykania Windows albo `None`, gdy nie ma o czym przypominać.
    fn shutdown_reason(&self) -> Option<String> {
        if !self.config.remind_on_shutdown {
            return None;
        }
        let names: Vec<String> = reminder::forgotten(&self.devices, &self.stopped)
            .iter()
            .map(|d| self.name(d))
            .collect();
        (!names.is_empty()).then(|| format!("Nie zapomnij wyjąć: {}", names.join(", ")))
    }

    fn icon(&self, d: &Device, size: i32) -> HICON {
        device_icon(
            self.config.device_icons.get(&d.id.0).map(String::as_str),
            d.kind,
            d.removable,
            size,
        )
    }

    fn eject(&mut self, id: &DeviceId) {
        let power_off = self.config.power_off_on_eject;
        self.eject_with(id, power_off, false);
    }

    /// Wyłącza na stałe albo włącza węzeł USB, w razie potrzeby przez UAC.
    fn toggle(&mut self, disable: bool, entry: DisabledDevice) {
        let demo = self.demo;
        self.spawn(move |provider, _| {
            let first = if disable {
                provider.disable_device(&entry.instance_id)
            } else {
                provider.enable_device(&entry.instance_id)
            };
            let result = match first {
                Err(Error::AccessDenied { .. }) if !demo => {
                    let (flag, request) = if disable {
                        ("--disable", Request::Disable(entry.instance_id.clone()))
                    } else {
                        ("--enable", Request::Enable(entry.instance_id.clone()))
                    };
                    match privileged(&request, flag, &entry.instance_id) {
                        Ok(0) => Ok(()),
                        Ok(_) => Err("Operacja się nie udała.".to_owned()),
                        Err(e) => Err(e),
                    }
                }
                other => other.map_err(|e| e.to_string()),
            };
            Event::Toggled(disable, entry, result)
        });
    }

    fn eject_with(&mut self, id: &DeviceId, power_off: bool, force: bool) {
        let Some(device) = self.devices.iter().find(|d| &d.id == id).cloned() else {
            return;
        };
        if !self.busy.insert(device.id.0.clone()) {
            return;
        }
        // Natychmiastowa informacja zwrotna: Windows potrafi odpowiadać kilka sekund.
        unsafe {
            if IsWindowVisible(self.ui.hwnd) == 0 && self.config.notifications {
                balloon(self.ui.hwnd, "Odłączam…", &self.name(&device), false);
            }
            PostMessageW(self.ui.hwnd, WM_REFRESH, 0, 0);
        }
        let demo = self.demo;
        self.spawn(move |provider, config| {
            let options = EjectOptions {
                power_off: power_off && !force,
                force,
                close_windows: config.close_windows_on_eject,
                kill_programs: config.kill_programs_on_eject,
                ..EjectOptions::default()
            };
            let result = autorun::run(&config, AutorunEvent::BeforeEject, &device)
                .and_then(|_| match provider.eject(&device.id, &options) {
                    Ok(outcome) => Ok(outcome.warning),
                    // Zatrzymanie i wymuszenie wymagają administratora — robi to pomocnik z UAC.
                    Err(Error::AccessDenied { .. }) if (power_off || force) && !demo => {
                        let flag = if force { "--force" } else { "--poweroff" };
                        let request = Request::Eject {
                            device: device.id.0.clone(),
                            force,
                            power_off: power_off && !force,
                            close_windows: options.close_windows,
                            kill_programs: options.kill_programs,
                        };
                        match privileged(&request, flag, &device.id.0) {
                            Ok(0) => {
                                if device.kind != DeviceKind::UsbCardReader {
                                    provider.note_stopped(device.clone());
                                }
                                Ok(None)
                            }
                            Ok(3) => Err(Error::Vetoed {
                                veto_type: "PNP_VetoOutstandingOpen".into(),
                                veto_name: "otwarte pliki na urządzeniu".into(),
                            }),
                            Ok(_) => Err(Error::Other("nie udało się odłączyć dysku".into())),
                            Err(e) => Err(Error::Other(e)),
                        }
                    }
                    Err(e) => Err(e),
                })
                .map_err(|err| {
                    let busy = matches!(err, Error::Vetoed { .. });
                    Failure {
                        text: match &err {
                            Error::Vetoed { veto_type, .. } => format!(
                                "Windows odmówił odłączenia, bo coś nadal korzysta z dysku \
                                 ({veto_type}). Zamknij programy z listy albo użyj „Wymuś odłączenie”."
                            ),
                            other => other.to_string(),
                        },
                        busy,
                        owners: if busy {
                            // Tylko szybkie sprawdzenie; pełne robi okienko w tle.
                            provider.quick_locks(&device.id).unwrap_or_default()
                        } else {
                            Vec::new()
                        },
                    }
                });
            if result.is_ok() {
                let _ = autorun::run(&config, AutorunEvent::AfterEject, &device);
            }
            Event::Ejected(device, result)
        });
    }

    fn give_back(&mut self, id: &DeviceId) {
        let Some(device) = self.stopped.iter().find(|d| &d.id == id).cloned() else {
            return;
        };
        if !self.busy.insert(device.id.0.clone()) {
            return;
        }
        self.remind.remove(&device.id);
        unsafe { PostMessageW(self.ui.hwnd, WM_REFRESH, 0, 0) };
        self.spawn(move |provider, _| {
            let result = match provider.return_device(&device.id) {
                Ok(()) => Returned::Done,
                Err(Error::AccessDenied { .. }) => Returned::NeedsSetup,
                Err(e) => Returned::Failed(e.to_string()),
            };
            Event::Returned(device, result)
        });
    }

    /// Jedyne pytanie UAC: włącza przywracanie bez pytań i od razu przywraca urządzenie.
    fn setup_and_give_back(&mut self, device: Device) {
        if !self.busy.insert(device.id.0.clone()) {
            return;
        }
        unsafe { PostMessageW(self.ui.hwnd, WM_REFRESH, 0, 0) };
        self.spawn(move |provider, _| {
            let result = match provider.return_target(&device.id) {
                None => {
                    Returned::Failed("Nie znam tego urządzenia — wyjmij je i włóż ponownie.".into())
                }
                Some(target) => match run_elevated("--setup-return", &target) {
                    Ok(0) => Returned::Done,
                    // Pomocnik sam pokazał, co się nie udało.
                    Ok(_) => Returned::Failed(String::new()),
                    Err(e) => Returned::Failed(e),
                },
            };
            Event::Returned(device, result)
        });
    }

    /// Włącza albo wyłącza przywracanie bez pytań (menu „Więcej…”).
    fn toggle_silent_return(&self) {
        let hwnd = self.ui.hwnd as usize;
        std::thread::spawn(move || {
            let installed = ejectra_windows::silent_return_installed();
            let flag = if installed {
                "--remove-return"
            } else {
                "--install-return"
            };
            if run_elevated(flag, "-") == Ok(0) {
                message(
                    hwnd as HWND,
                    if installed {
                        "Wyłączono działanie bez pytań UAC."
                    } else {
                        "Gotowe. Ejectra nie będzie już pytać o zgodę."
                    },
                    MB_ICONINFORMATION,
                );
            }
        });
    }
}

/// Operacja wymagająca administratora. Z włączonym pomocnikiem idzie bez okna UAC;
/// bez niego raz na uruchomienie proponujemy włączenie. Kody jak w `helper`: 0, 3 (weto), 1.
fn privileged(request: &Request, flag: &str, argument: &str) -> Result<u32, String> {
    static ASKED: AtomicBool = AtomicBool::new(false);
    let mut installed = ejectra_windows::silent_return_installed();
    if !installed && !ASKED.swap(true, Ordering::SeqCst) {
        let yes = message(
            std::ptr::null_mut(),
            "Ta operacja wymaga uprawnień administratora.\n\nWłączyć działanie bez pytań UAC? \
             Zgodę dasz JEDEN RAZ, potem Ejectra nie będzie już pytać.",
            MB_YESNO | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST,
        ) == IDYES;
        installed = yes && run_elevated("--install-return", "-") == Ok(0);
    }
    if !installed {
        return run_elevated(flag, argument);
    }
    match ejectra_windows::run_silently(request) {
        Ok(warning) => {
            if let Some(warning) = warning {
                message(std::ptr::null_mut(), &warning, MB_ICONINFORMATION);
            }
            Ok(0)
        }
        Err(Error::Vetoed { .. }) => Ok(3),
        Err(e) => Err(e.to_string()),
    }
}

/// Uruchamia ten sam program jako administrator i czeka na jego kod wyjścia.
fn run_elevated(flag: &str, argument: &str) -> Result<u32, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let parameters = wide(&format!("{flag} \"{argument}\""));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = parameters.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err("Ta operacja wymaga uprawnień administratora.".into());
        }
        WaitForSingleObject(info.hProcess, 120_000);
        let mut code = 1u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        Ok(code)
    }
}

// ---------------------------------------------------------------------------
// Zasobnik
// ---------------------------------------------------------------------------

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data
}

fn tray_add(hwnd: HWND) {
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = app_icon(unsafe { GetSystemMetrics(SM_CXSMICON) });
    copy_wide(&mut data.szTip, "Ejectra — bezpieczne odłączanie USB");
    unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
}

fn balloon(hwnd: HWND, title: &str, text: &str, warning: bool) {
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
    copy_wide(&mut data.szInfoTitle, title);
    copy_wide(&mut data.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

fn detail_line(d: &Device) -> String {
    let mut parts = Vec::new();
    let letters = d.letters_label();
    if !letters.is_empty() {
        parts.push(letters);
    }
    let labels: Vec<&str> = d
        .volumes
        .iter()
        .map(|v| v.label.as_str())
        .filter(|l| !l.is_empty())
        .collect();
    if !labels.is_empty() {
        parts.push(labels.join(", "));
    }
    if d.total_bytes() > 0 {
        parts.push(format_size(d.total_bytes()));
    }
    if parts.is_empty() {
        parts.push(d.kind.label_pl().to_owned());
    }
    parts.join("  •  ")
}

/// Menu zasobnika (prawy klik i skrót globalny): odłączanie jednym kliknięciem,
/// pod spodem polecenia programu.
fn stop_menu() {
    let popup = unsafe { CreatePopupMenu() };
    menu::clear();
    let Some(hwnd) = app(|a| {
        menu::disabled(popup, "Bezpiecznie odłącz:");
        let mut any = false;
        for (i, d) in a.devices.iter().enumerate() {
            if a.config.is_hidden(&d.id.0) || !d.media_present {
                continue;
            }
            any = true;
            let busy = a.busy.contains(&d.id.0);
            menu::append(
                popup,
                CMD_DEVICE + i,
                Row {
                    title: a.name(d),
                    detail: if busy {
                        "Odłączanie…".into()
                    } else {
                        detail_line(d)
                    },
                    icon: a.icon(d, scale(32)),
                },
            );
        }
        if !any {
            menu::disabled(popup, "    (brak urządzeń)");
        }
        if !a.stopped.is_empty() {
            menu::separator(popup);
            menu::disabled(popup, "Przywróć urządzenie:");
            for (i, d) in a.stopped.iter().enumerate() {
                menu::append(
                    popup,
                    CMD_STOPPED + i,
                    Row {
                        title: a.name(d),
                        detail: if a.busy.contains(&d.id.0) {
                            "Przywracanie…".into()
                        } else {
                            "Odłączone — można wyjąć".into()
                        },
                        icon: a.icon(d, scale(32)),
                    },
                );
            }
        }
        menu::separator(popup);
        if a.devices.len() > 1 {
            menu::text(popup, CMD_EJECT_ALL, "Odłącz wszystkie");
        }
        menu::text(popup, CMD_SHOW, "Otwórz Ejectrę");
        menu::text(popup, CMD_OPTIONS, "Opcje…");
        menu::text(popup, CMD_AUTORUN, "Reguły autorun…");
        menu::text(popup, CMD_DIAG, "Diagnostyka wykrywania");
        menu::text(popup, CMD_REFRESH, "Wyszukaj urządzenia");
        menu::text(popup, CMD_ABOUT, "O programie");
        menu::separator(popup);
        menu::text(popup, CMD_EXIT, "Zakończ");
        unsafe { SetMenuDefaultItem(popup, CMD_SHOW as u32, 0) };
        a.ui.hwnd
    }) else {
        return;
    };
    track(hwnd, popup);
}

fn track(hwnd: HWND, popup: HMENU) {
    let command = unsafe {
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        // Bez tego menu z zasobnika nie zamyka się po kliknięciu obok.
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_BOTTOMALIGN,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(popup);
        command as usize
    };
    if command == 0 {
        return;
    }
    if command >= CMD_STOPPED {
        app(|a| {
            if let Some(id) = a.stopped.get(command - CMD_STOPPED).map(|d| d.id.clone()) {
                a.give_back(&id);
            }
        });
    } else if command >= CMD_DEVICE {
        app(|a| {
            if let Some(id) = a.devices.get(command - CMD_DEVICE).map(|d| d.id.clone()) {
                a.eject(&id);
            }
        });
    } else {
        run_command(command, None);
    }
}

/// Prawy klik na urządzeniu w menu: otwórz / zmień nazwę / ukryj.
fn device_submenu(hwnd: HWND, position: i32, parent: HMENU) {
    let command = unsafe { GetMenuItemID(parent, position) } as usize;
    if !(CMD_DEVICE..CMD_STOPPED).contains(&command) {
        return;
    }
    let Some(Some(id)) = app(|a| a.devices.get(command - CMD_DEVICE).map(|d| d.id.clone())) else {
        return;
    };
    let choice = device_menu(hwnd, TPM_RECURSE);
    if choice != 0 {
        unsafe { EndMenu() };
        run_command(choice, Some(id));
    }
}

/// Menu poleceń jednego urządzenia; zwraca wybrane polecenie albo 0.
fn device_menu(hwnd: HWND, extra: u32) -> usize {
    let popup = unsafe { CreatePopupMenu() };
    menu::text(popup, CMD_EJECT, "Odłącz");
    menu::text(popup, CMD_OPEN, "Otwórz w Eksploratorze");
    menu::text(popup, CMD_LOCKS, "Co blokuje urządzenie?");
    menu::separator(popup);
    menu::text(popup, CMD_RENAME, "Zmień nazwę…");
    menu::text(popup, CMD_DEVSET, "Ikona i skrót klawiszowy…");
    menu::text(popup, CMD_HIDE, "Ukryj w tym menu");
    menu::separator(popup);
    menu::text(
        popup,
        CMD_POWEROFF,
        "Odłącz i zatrzymaj dysk (administrator)",
    );
    menu::text(popup, CMD_FORCE, "Wymuś odłączenie…");
    menu::text(popup, CMD_DISABLE, "Wyłącz na stałe…");
    unsafe {
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        let c = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | extra,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(popup);
        c as usize
    }
}

// ---------------------------------------------------------------------------
// Małe okienko przy zegarze
// ---------------------------------------------------------------------------

/// Urządzenia w okienku, w tej kolejności: podłączone, potem odłączone.
fn flyout_rows(a: &App) -> Vec<(&Device, RowKind)> {
    let shown = flyout::showing_hidden();
    a.devices
        .iter()
        .filter(|d| d.media_present && (shown || !a.config.is_hidden(&d.id.0)))
        .map(|d| (d, RowKind::Ready))
        .chain(a.stopped.iter().map(|d| (d, RowKind::Stopped)))
        .collect()
}

fn update_flyout() {
    let Some((items, hidden)) = app(|a| {
        let items = flyout_rows(a)
            .into_iter()
            .map(|(d, kind)| {
                let volumes: Vec<String> = d
                    .volumes
                    .iter()
                    .map(|v| {
                        let letter = v.letter.map(|l| format!("{l}: ")).unwrap_or_default();
                        if v.label.is_empty() {
                            letter
                        } else {
                            format!("{letter}[{}]", v.label)
                        }
                    })
                    .collect();
                let total = d.total_bytes();
                let free: u64 = d.volumes.iter().map(|v| v.free_bytes).sum();
                let measured = total > 0 && kind == RowKind::Ready;
                let status = if kind == RowKind::Stopped && a.busy.contains(&d.id.0) {
                    Some(("Przywracanie…", view::Tone::Busy))
                } else if kind == RowKind::Stopped {
                    Some(("Można wyjąć", view::Tone::Safe))
                } else if a.busy.contains(&d.id.0) {
                    Some(("Odłączanie…", view::Tone::Busy))
                } else {
                    None
                };
                flyout::Item {
                    title: a.name(d),
                    volumes: volumes.join("  "),
                    size: if measured {
                        format_size(total)
                    } else {
                        String::new()
                    },
                    used: measured.then(|| total.saturating_sub(free) as f32 / total as f32),
                    status,
                    icon: a.icon(d, scale(32)),
                }
            })
            .collect();
        let hidden = a
            .devices
            .iter()
            .filter(|d| d.media_present && a.config.is_hidden(&d.id.0))
            .count();
        (items, hidden)
    }) else {
        return;
    };
    flyout::set_items(items, hidden);
}

fn show_flyout() {
    update_flyout();
    flyout::show();
    app(|a| a.scan());
}

fn flyout_action(window: HWND, hit: flyout::Hit) {
    let row = |i: usize| app(|a| flyout_rows(a).get(i).map(|(d, k)| (d.id.clone(), *k))).flatten();
    match hit {
        flyout::Hit::Close => flyout::hide(),
        flyout::Hit::Window => {
            flyout::hide();
            show_near_tray();
        }
        flyout::Hit::Refresh => {
            app(|a| a.scan());
        }
        flyout::Hit::EjectAll => run_command(CMD_EJECT_ALL, None),
        flyout::Hit::Hidden => {
            flyout::toggle_hidden();
            update_flyout();
        }
        flyout::Hit::Row(i) => {
            let Some((id, kind)) = row(i) else { return };
            app(|a| match kind {
                RowKind::Stopped => a.give_back(&id),
                _ => a.eject(&id),
            });
            refresh_view();
        }
        flyout::Hit::Menu(i) => {
            let Some((id, RowKind::Ready)) = row(i) else {
                return;
            };
            flyout::set_menu_open(true);
            let choice = device_menu(window, 0);
            flyout::set_menu_open(false);
            if choice != 0 {
                flyout::hide();
                run_command(choice, Some(id));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Okno główne
// ---------------------------------------------------------------------------

fn show_window() {
    let Some(hwnd) = app(|a| a.ui.hwnd) else {
        return;
    };
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

/// Otwiera okno w prawym dolnym rogu, przy ikonie zasobnika (jak dymek USB Safely Remove).
/// Okno już widoczne zostaje tam, gdzie postawił je użytkownik.
fn show_near_tray() {
    let Some(hwnd) = app(|a| a.ui.hwnd) else {
        return;
    };
    unsafe {
        if IsWindowVisible(hwnd) == 0 && IsZoomed(hwnd) == 0 {
            let mut area: RECT = std::mem::zeroed();
            let mut window: RECT = std::mem::zeroed();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut RECT as *mut _, 0);
            GetWindowRect(hwnd, &mut window);
            let width = (window.right - window.left).min(area.right - area.left);
            let height = (window.bottom - window.top).min(area.bottom - area.top);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                (area.right - width - scale(8)).max(area.left),
                (area.bottom - height - scale(8)).max(area.top),
                width,
                height,
                SWP_NOZORDER,
            );
        }
    }
    show_window();
    app(|a| a.scan());
}

fn selected_row(list: HWND) -> Option<usize> {
    let index = unsafe { SendMessageW(list, LB_GETCURSEL, 0, 0) };
    usize::try_from(index).ok()
}

fn selected() -> Option<(DeviceId, RowKind)> {
    let list = app(|a| a.ui.view.list)?;
    let row = selected_row(list)?;
    app(|a| a.rows.get(row).cloned())?
}

fn selected_id() -> Option<DeviceId> {
    selected().map(|r| r.0)
}

fn is_dark(config: &Config) -> bool {
    match config.theme {
        ThemePref::Dark => true,
        ThemePref::Light => false,
        ThemePref::System => ejectra_windows::system_prefers_dark(),
    }
}

fn apply_theme() {
    if let Some((ui, dark)) = app(|a| (a.ui, is_dark(&a.config))) {
        view::set_theme(ui.hwnd, ui.view, dark);
    }
}

fn card(a: &App, d: &Device, kind: RowKind) -> view::Card {
    let (badge, tone) = if kind == RowKind::Stopped && a.busy.contains(&d.id.0) {
        ("Przywracanie…", view::Tone::Busy)
    } else if kind == RowKind::Stopped {
        ("Można wyjąć", view::Tone::Safe)
    } else if a.busy.contains(&d.id.0) {
        ("Odłączanie…", view::Tone::Busy)
    } else if !d.media_present {
        ("Brak nośnika", view::Tone::Off)
    } else {
        ("Gotowe", view::Tone::Ready)
    };
    let mut details = vec![d.kind.label_pl().to_owned()];
    let letters = d.letters_label();
    if !letters.is_empty() {
        details.insert(0, letters);
    }
    let mut filesystems: Vec<&str> = Vec::new();
    for v in &d.volumes {
        if !v.label.is_empty() {
            details.push(v.label.clone());
        }
        if !v.filesystem.is_empty() && !filesystems.contains(&v.filesystem.as_str()) {
            filesystems.push(&v.filesystem);
        }
    }
    details.extend(filesystems.iter().map(|f| f.to_string()));
    let total = d.total_bytes();
    let free: u64 = d.volumes.iter().map(|v| v.free_bytes).sum();
    let measured = total > 0 && kind == RowKind::Ready;
    let mut notes = Vec::new();
    if measured {
        notes.push(format!(
            "wolne {} z {}",
            format_size(free),
            format_size(total)
        ));
    }
    if let Some(key) = a.config.device_hotkeys.get(&d.id.0) {
        notes.push(key.clone());
    } else if a.config.is_hidden(&d.id.0) {
        notes.push("ukryte w menu".to_owned());
    }
    view::Card {
        title: a.name(d),
        details: details.join("  •  "),
        badge: badge.to_owned(),
        tone,
        used: measured.then(|| (total.saturating_sub(free)) as f32 / total as f32),
        note: notes.join("  •  "),
        icon: a.icon(d, scale(40)),
    }
}

fn refresh_view() {
    update_flyout();
    let selected = selected_id();
    let Some((ui, cards, select, summary, footnote)) = app(|a| {
        let mut cards = Vec::new();
        let mut rows = Vec::new();
        let all = a
            .devices
            .iter()
            .map(|d| (d, RowKind::Ready))
            .chain(a.stopped.iter().map(|d| (d, RowKind::Stopped)));
        for (d, kind) in all {
            cards.push(card(a, d, kind));
            rows.push((d.id.clone(), kind));
        }
        for off in &a.config.disabled_devices {
            cards.push(view::Card {
                title: off.name.clone(),
                details: "Wyłączone na stałe — zaznacz i kliknij „Przywróć”".to_owned(),
                badge: "Wyłączone".to_owned(),
                tone: view::Tone::Off,
                used: None,
                note: String::new(),
                icon: device_icon(None, DeviceKind::UsbDisk, false, scale(40)),
            });
            rows.push((DeviceId(off.instance_id.clone()), RowKind::Disabled));
        }
        a.rows = rows;
        let select = selected
            .and_then(|id| a.rows.iter().position(|r| r.0 == id))
            .or_else(|| (!a.rows.is_empty()).then_some(0));
        let mut summary = format!("Podłączone: {}", a.devices.len());
        if !a.stopped.is_empty() {
            summary += &format!("   •   odłączone: {}", a.stopped.len());
        }
        if a.demo {
            summary += "   •   TRYB DEMO (prawdziwe dyski nie są ruszane)";
        }
        let footnote = if a.config.hotkey.is_empty() {
            "Prawy klik na urządzeniu: więcej poleceń".to_owned()
        } else {
            format!(
                "Prawy klik na urządzeniu: więcej poleceń   •   {} otwiera menu odłączania",
                a.config.hotkey
            )
        };
        (a.ui, cards, select, summary, footnote)
    }) else {
        return;
    };
    view::show(ui.hwnd, ui.view, cards, select, summary, footnote);
    update_buttons();
}

fn update_buttons() {
    let Some(ui) = app(|a| a.ui) else { return };
    let kind = selected().map(|r| r.1);
    let ready = kind == Some(RowKind::Ready);
    let busy = selected_id().is_some_and(|id| app(|a| a.busy.contains(&id.0)) == Some(true));
    view::enable(ui.view, 0, ready && !busy);
    view::enable(
        ui.view,
        1,
        !busy && matches!(kind, Some(RowKind::Stopped | RowKind::Disabled)),
    );
    view::enable(ui.view, 2, ready);
    view::enable(ui.view, 3, ready);
}

/// Menu urządzenia (prawy klik i przycisk „Więcej”).
fn context_menu(hwnd: HWND, with_program: bool) {
    let popup = unsafe { CreatePopupMenu() };
    match selected().map(|r| r.1) {
        Some(RowKind::Ready) => {
            menu::text(popup, CMD_EJECT, "Odłącz");
            menu::text(
                popup,
                CMD_POWEROFF,
                "Odłącz i zatrzymaj dysk (administrator)",
            );
            menu::text(popup, CMD_OPEN, "Otwórz w Eksploratorze");
            menu::text(popup, CMD_LOCKS, "Co blokuje urządzenie?");
            menu::text(popup, CMD_FORCE, "Wymuś odłączenie…");
            menu::separator(popup);
            menu::text(popup, CMD_RENAME, "Zmień nazwę…");
            menu::text(popup, CMD_DEVSET, "Ikona i skrót klawiszowy…");
            menu::text(popup, CMD_HIDE, "Ukryj / pokaż w menu zasobnika");
            menu::text(popup, CMD_DISABLE, "Wyłącz na stałe…");
        }
        Some(RowKind::Stopped) => menu::text(popup, CMD_RETURN, "Przywróć"),
        Some(RowKind::Disabled) => menu::text(popup, CMD_ENABLE, "Włącz urządzenie"),
        None => {}
    }
    if with_program {
        menu::separator(popup);
        menu::text(popup, CMD_EJECT_ALL, "Odłącz wszystkie");
        menu::text(popup, CMD_AUTORUN, "Reguły autorun…");
        menu::text(popup, CMD_DIAG, "Diagnostyka wykrywania");
        menu::text(popup, CMD_SILENT, "Działanie bez pytań UAC: włącz / wyłącz");
        menu::text(popup, CMD_ABOUT, "O programie");
        menu::text(popup, CMD_EXIT, "Zakończ program");
    }
    let command = unsafe {
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        let c = TrackPopupMenu(
            popup,
            TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(popup);
        c as usize
    };
    if command != 0 {
        run_command(command, None);
    }
}

fn run_command(command: usize, target: Option<DeviceId>) {
    let Some(hwnd) = app(|a| a.ui.hwnd) else {
        return;
    };
    if !dialogs::current().is_null() {
        unsafe { SetForegroundWindow(dialogs::current()) };
        return;
    }
    let target = target.or_else(selected_id);
    match command {
        CMD_EJECT => {
            if let Some(id) = target {
                app(|a| a.eject(&id));
            }
        }
        CMD_SILENT => {
            app(|a| a.toggle_silent_return());
        }
        CMD_RETURN | CMD_ENABLE => {
            if let Some(id) = target {
                app(|a| {
                    let off = a
                        .config
                        .disabled_devices
                        .iter()
                        .find(|d| d.instance_id == id.0)
                        .cloned();
                    match off {
                        Some(entry) => a.toggle(false, entry),
                        None => a.give_back(&id),
                    }
                });
            }
        }
        CMD_POWEROFF => {
            if let Some(id) = target {
                app(|a| a.eject_with(&id, true, false));
            }
        }
        CMD_FORCE => {
            let Some(id) = target else { return };
            let Some(Some(name)) = app(|a| a.find(&id).map(|d| a.name(&d))) else {
                return;
            };
            if dialogs::confirm_force(hwnd, &name) {
                app(|a| a.eject_with(&id, false, true));
            }
        }
        CMD_DISABLE => {
            let Some(id) = target else { return };
            let Some(Some(entry)) = app(|a| {
                a.devices
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| DisabledDevice {
                        instance_id: a
                            .provider
                            .return_target(&d.id)
                            .unwrap_or_else(|| d.id.0.clone()),
                        name: a.name(d),
                    })
            }) else {
                return;
            };
            let question = format!(
                "Wyłączyć na stałe „{}”?\n\nUrządzenie nie będzie działać, dopóki go tu nie włączysz \
                 (także po restarcie i ponownym włożeniu do tego samego portu). Wymaga administratora.",
                entry.name
            );
            if message(hwnd, &question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES {
                app(|a| a.toggle(true, entry));
            }
        }
        CMD_DEVSET => {
            let Some(id) = target else { return };
            let Some(Some((name, icon, key))) = app(|a| {
                a.find(&id).map(|d| {
                    (
                        a.name(&d),
                        a.config
                            .device_icons
                            .get(&id.0)
                            .cloned()
                            .unwrap_or_default(),
                        a.config
                            .device_hotkeys
                            .get(&id.0)
                            .cloned()
                            .unwrap_or_default(),
                    )
                })
            }) else {
                return;
            };
            // Na czas okna skróty są zdjęte, żeby dało się je wpisać ponownie.
            unregister_hotkeys(hwnd);
            if let Some((icon, key)) = dialogs::device_settings(hwnd, &name, &icon, &key) {
                app(|a| {
                    if icon.is_empty() {
                        a.config.device_icons.remove(&id.0);
                    } else {
                        a.config.device_icons.insert(id.0.clone(), icon);
                    }
                    a.config.device_hotkeys.remove(&id.0);
                    if !key.is_empty() {
                        // Jeden skrót = jedno urządzenie.
                        a.config.device_hotkeys.retain(|_, k| k != &key);
                        a.config.device_hotkeys.insert(id.0.clone(), key);
                    }
                    a.save_config();
                });
                refresh_view();
            }
            register_hotkeys(hwnd);
        }
        CMD_AUTORUN => {
            let Some((rules, names)) = app(|a| {
                let names: Vec<String> = a
                    .devices
                    .iter()
                    .map(|d| d.serial.clone().unwrap_or_else(|| d.display_name.clone()))
                    .collect();
                (a.config.autorun.clone(), names)
            }) else {
                return;
            };
            if let Some(rules) = dialogs::autorun_rules(hwnd, rules, &names) {
                app(|a| {
                    a.config.autorun = rules;
                    a.save_config();
                });
            }
        }
        CMD_DIAG => {
            app(|a| a.spawn(|provider, _| Event::Diagnostics(provider.diagnostics())));
        }
        CMD_MORE => context_menu(hwnd, true),
        CMD_OPEN => {
            let root = target
                .and_then(|id| app(|a| a.find(&id)).flatten())
                .and_then(|d| d.primary_volume().and_then(|v| v.root_path()));
            if let Some(root) = root {
                open_folder(&root);
            }
        }
        CMD_LOCKS => {
            let Some(id) = target else { return };
            let Some(Some((device, name, provider))) = app(|a| {
                a.devices
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| (d.clone(), a.name(d), a.provider.clone()))
            }) else {
                return;
            };
            let reason = "Sprawdzam otwarte pliki i programy na tym urządzeniu.";
            let choice = dialogs::blocked(hwnd, provider, &device, &name, reason, Vec::new());
            apply_choice(&device.id, choice);
        }
        CMD_RENAME => {
            let Some(id) = target else { return };
            let Some(Some((device, name))) = app(|a| a.find(&id).map(|d| (d.clone(), a.name(&d))))
            else {
                return;
            };
            if let Some(new_name) = dialogs::rename(hwnd, &name) {
                app(|a| {
                    if let Some(serial) = &device.serial {
                        a.config.custom_device_names.remove(serial);
                    }
                    if new_name.is_empty() || new_name == device.display_name {
                        a.config.custom_device_names.remove(&device.id.0);
                    } else {
                        a.config
                            .custom_device_names
                            .insert(device.id.0.clone(), new_name);
                    }
                    a.save_config();
                });
                refresh_view();
            }
        }
        CMD_HIDE => {
            let Some(id) = target else { return };
            app(|a| {
                if a.config.is_hidden(&id.0) {
                    a.config.hidden_device_ids.retain(|h| h != &id.0);
                } else {
                    a.config.hidden_device_ids.push(id.0.clone());
                }
                a.save_config();
            });
            refresh_view();
        }
        CMD_EJECT_ALL => {
            app(|a| {
                let ids: Vec<DeviceId> = a
                    .devices
                    .iter()
                    .filter(|d| d.media_present && !a.config.is_hidden(&d.id.0))
                    .map(|d| d.id.clone())
                    .collect();
                for id in ids {
                    a.eject(&id);
                }
            });
            refresh_view();
        }
        CMD_REFRESH => {
            app(|a| a.scan());
        }
        CMD_OPTIONS => {
            let Some(config) = app(|a| a.config.clone()) else {
                return;
            };
            if let Some(new) = dialogs::options(hwnd, &config) {
                app(|a| {
                    a.provider
                        .set_show_all_storage_devices(new.show_all_storage_devices);
                    a.config = new;
                    a.save_config();
                    a.scan();
                });
                register_hotkeys(hwnd);
                apply_theme();
                refresh_view();
            }
        }
        CMD_ABOUT => {
            message(
                hwnd,
                concat!(
                    "Ejectra ",
                    env!("CARGO_PKG_VERSION"),
                    "\nBezpieczne odłączanie urządzeń USB.\n\n",
                    "Lewy klik ikony w zasobniku: małe okienko.\n",
                    "Dwuklik ikony: główne okno.\n",
                    "Prawy klik ikony: menu szybkiego odłączania.\n",
                    "Prawy klik na urządzeniu: więcej poleceń."
                ),
                MB_ICONINFORMATION,
            );
        }
        CMD_EXIT => unsafe {
            DestroyWindow(hwnd);
        },
        CMD_SHOW => show_window(),
        _ => {}
    }
}

fn handle_events() {
    loop {
        let Some(Some((hwnd, event))) = app(|a| a.rx.try_recv().ok().map(|e| (a.ui.hwnd, e)))
        else {
            return;
        };
        match event {
            Event::Devices(result) => {
                app(|a| {
                    a.scanning = false;
                    match result {
                        Ok((devices, stopped)) => {
                            let now: HashMap<_, _> =
                                devices.iter().map(|d| (d.id.clone(), d.clone())).collect();
                            if let Some(known) = a.known.replace(now) {
                                for d in devices.iter().filter(|d| !known.contains_key(&d.id)) {
                                    if a.config.notifications {
                                        balloon(
                                            a.ui.hwnd,
                                            "Podłączono urządzenie",
                                            &format!("{} {}", a.name(d), d.letters_label()),
                                            false,
                                        );
                                    }
                                    let _ = autorun::run(&a.config, AutorunEvent::Connected, d);
                                }
                                for (id, d) in &known {
                                    if !devices.iter().any(|x| &x.id == id) {
                                        let _ =
                                            autorun::run(&a.config, AutorunEvent::Disconnected, d);
                                    }
                                }
                            }
                            a.devices = devices;
                            a.stopped = stopped;
                            a.remind_forgotten();
                        }
                        Err(err) => balloon(a.ui.hwnd, "Błąd wykrywania urządzeń", &err, true),
                    }
                    if std::mem::take(&mut a.scan_again) {
                        a.scan();
                    }
                });
                refresh_view();
            }
            Event::Ejected(device, result) => {
                let Some((name, notify, provider)) = app(|a| {
                    a.busy.remove(&device.id.0);
                    a.scan();
                    (a.name(&device), a.config.notifications, a.provider.clone())
                }) else {
                    continue;
                };
                match result {
                    Ok(warning) => {
                        app(|a| {
                            let minutes = a.config.remind_after_eject_minutes.min(24 * 60);
                            if minutes > 0 && device.kind != DeviceKind::UsbCardReader {
                                let at = Instant::now() + Duration::from_secs(60 * minutes);
                                a.remind.insert(device.id.clone(), at);
                            }
                        });
                        if let Some(warning) = warning {
                            balloon(hwnd, &format!("Odłączono: {name}"), &warning, true);
                        } else if notify {
                            balloon(
                                hwnd,
                                "Można bezpiecznie wyjąć",
                                &format!("{name} {}", device.letters_label()),
                                false,
                            );
                        }
                    }
                    Err(failure) if failure.busy && dialogs::current().is_null() => {
                        flyout::hide();
                        refresh_view();
                        let choice = dialogs::blocked(
                            hwnd,
                            provider,
                            &device,
                            &name,
                            &failure.text,
                            failure.owners,
                        );
                        apply_choice(&device.id, choice);
                    }
                    Err(failure) => {
                        balloon(hwnd, &format!("Nie odłączono: {name}"), &failure.text, true);
                    }
                }
                refresh_view();
            }
            Event::Returned(device, result) => {
                let Some(name) = app(|a| {
                    a.busy.remove(&device.id.0);
                    a.name(&device)
                }) else {
                    return;
                };
                refresh_view();
                match result {
                    // „Podłączono urządzenie” pokaże się samo po wykryciu dysku.
                    Returned::Done => {}
                    Returned::NeedsSetup => {
                        if dialogs::confirm_silent_return(hwnd, &name) {
                            app(|a| a.setup_and_give_back(device));
                            refresh_view();
                        }
                    }
                    Returned::Failed(text) if !text.is_empty() => {
                        message(hwnd, &format!("{name}\n\n{text}"), MB_ICONWARNING);
                    }
                    Returned::Failed(_) => {}
                }
                // Windows potrzebuje chwili na zamontowanie wolumenów.
                unsafe { SetTimer(hwnd, TIMER_CHANGE, 1500, None) };
                app(|a| a.scan());
            }
            Event::Toggled(disable, entry, result) => {
                match result {
                    Ok(()) => {
                        app(|a| {
                            a.config
                                .disabled_devices
                                .retain(|d| d.instance_id != entry.instance_id);
                            if disable {
                                a.config.disabled_devices.push(entry.clone());
                            }
                            a.save_config();
                            a.scan();
                        });
                    }
                    Err(err) => {
                        message(hwnd, &format!("{}\n{err}", entry.name), MB_ICONWARNING);
                    }
                }
                refresh_view();
            }
            Event::Diagnostics(report) => {
                let path = std::env::temp_dir().join("ejectra-diagnostyka.txt");
                match std::fs::write(&path, format!("\u{feff}{report}")) {
                    Ok(()) => open_folder(&path),
                    Err(err) => {
                        message(hwnd, &err.to_string(), MB_ICONWARNING);
                    }
                }
            }
        }
    }
}

/// Co użytkownik wybrał w okienku blokad.
fn apply_choice(id: &DeviceId, choice: dialogs::Blocked) {
    match choice {
        dialogs::Blocked::Retry => {
            app(|a| a.eject(id));
        }
        dialogs::Blocked::Force => {
            app(|a| a.eject_with(id, false, true));
        }
        dialogs::Blocked::Cancel => {}
    }
}

fn unregister_hotkeys(hwnd: HWND) {
    let mut ids: Vec<i32> =
        app(|a| a.device_keys.drain(..).map(|k| k.0).collect()).unwrap_or_default();
    ids.push(HOTKEY_ID);
    for id in ids {
        unsafe { UnregisterHotKey(hwnd, id) };
    }
}

fn register_hotkeys(hwnd: HWND) {
    unregister_hotkeys(hwnd);
    let Some((main, devices)) = app(|a| {
        let devices: Vec<(DeviceId, String)> = a
            .config
            .device_hotkeys
            .iter()
            .map(|(id, key)| (DeviceId(id.clone()), key.clone()))
            .collect();
        (a.config.hotkey.clone(), devices)
    }) else {
        return;
    };
    register_hotkey(hwnd, HOTKEY_ID, &main);
    for (number, (device, spec)) in (HOTKEY_DEVICE..).zip(devices) {
        if register_hotkey(hwnd, number, &spec) {
            app(|a| a.device_keys.push((number, device)));
        }
    }
}

fn register_hotkey(hwnd: HWND, id: i32, spec: &str) -> bool {
    let mut modifiers = MOD_NOREPEAT;
    let mut key = 0u32;
    for part in spec.split('+').map(|p| p.trim().to_ascii_uppercase()) {
        match part.as_str() {
            "CTRL" => modifiers |= MOD_CONTROL,
            "ALT" => modifiers |= MOD_ALT,
            "SHIFT" => modifiers |= MOD_SHIFT,
            "WIN" => modifiers |= MOD_WIN,
            p if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() => {
                key = p.as_bytes()[0] as u32
            }
            p => {
                if let Some(n) = p.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
                    if (1..=24).contains(&n) {
                        key = 0x70 + n - 1;
                    }
                }
            }
        }
    }
    if key == 0 {
        return false;
    }
    if unsafe { RegisterHotKey(hwnd, id, modifiers, key) } == 0 {
        balloon(
            hwnd,
            "Skrót zajęty",
            &format!("{spec} używa inny program. Wybierz inny w Opcjach."),
            true,
        );
        return false;
    }
    true
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            if wp & 0xffff == view::LIST_ID {
                match (wp >> 16) as u32 {
                    LBN_SELCHANGE => update_buttons(),
                    LBN_DBLCLK => match selected().map(|r| r.1) {
                        Some(RowKind::Ready) => run_command(CMD_OPEN, None),
                        Some(_) => run_command(CMD_RETURN, None),
                        None => {}
                    },
                    _ => {}
                }
            } else {
                run_command(wp & 0xffff, None);
            }
            0
        }
        WM_CONTEXTMENU => {
            if let Some(ui) = app(|a| a.ui) {
                if wp as HWND == ui.view.list {
                    // Zaznaczamy kartę pod kursorem (klawisz Menu daje -1, -1).
                    let mut point = POINT {
                        x: (lp & 0xffff) as i16 as i32,
                        y: ((lp >> 16) & 0xffff) as i16 as i32,
                    };
                    if point.x != -1 {
                        ScreenToClient(ui.view.list, &mut point);
                        let at = (point.x as u16 as u32 | (point.y as u32) << 16) as LPARAM;
                        let hit = SendMessageW(ui.view.list, LB_ITEMFROMPOINT, 0, at) as u32;
                        if hit >> 16 == 0 {
                            SendMessageW(ui.view.list, LB_SETCURSEL, (hit & 0xffff) as usize, 0);
                            update_buttons();
                        }
                    }
                    context_menu(hwnd, false);
                }
            }
            0
        }
        WM_PAINT => {
            view::paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLORLISTBOX => view::list_background() as LRESULT,
        WM_SETTINGCHANGE => {
            apply_theme();
            0
        }
        WM_TRAY => {
            let mouse = lp as u32;
            let click = matches!(mouse, WM_LBUTTONUP | WM_RBUTTONUP | WM_LBUTTONDBLCLK);
            if click && !dialogs::current().is_null() {
                SetForegroundWindow(dialogs::current());
            } else if mouse == WM_RBUTTONUP {
                flyout::hide();
                stop_menu();
            } else if mouse == WM_LBUTTONDBLCLK {
                // Po dwukliku przyjdzie jeszcze jedno „puszczenie” — pomijamy je.
                SKIP_CLICK.with(|s| s.set(true));
                flyout::hide();
                show_near_tray();
            } else if mouse == WM_LBUTTONUP && !SKIP_CLICK.with(|s| s.replace(false)) {
                if app(|a| a.config.tray_click_opens_menu) == Some(true) {
                    stop_menu();
                } else {
                    show_flyout();
                }
            }
            0
        }
        WM_HOTKEY => {
            if dialogs::current().is_null() {
                if wp as i32 == HOTKEY_ID {
                    stop_menu();
                } else {
                    app(|a| {
                        let key = a.device_keys.iter().find(|k| k.0 == wp as i32);
                        let Some(id) = key.map(|k| k.1.clone()) else {
                            return;
                        };
                        if a.devices.iter().any(|d| d.id == id) {
                            a.eject(&id);
                        } else {
                            balloon(
                                a.ui.hwnd,
                                "Skrót urządzenia",
                                "To urządzenie nie jest podłączone.",
                                false,
                            );
                        }
                    });
                    refresh_view();
                }
            }
            0
        }
        WM_MENURBUTTONUP => {
            device_submenu(hwnd, wp as i32, lp as HMENU);
            0
        }
        WM_MEASUREITEM => {
            let item = &mut *(lp as *mut MEASUREITEMSTRUCT);
            if item.CtlType == ODT_MENU {
                menu::measure(item);
            } else {
                item.itemHeight = scale(88) as u32;
            }
            1
        }
        WM_DRAWITEM => {
            let item = &*(lp as *const DRAWITEMSTRUCT);
            match item.CtlType {
                ODT_MENU => menu::draw(item),
                ODT_BUTTON => view::draw_button(item, item.CtlID as usize == CMD_EJECT),
                _ => view::draw_card(item),
            }
            1
        }
        WM_EVENT => {
            handle_events();
            0
        }
        WM_REFRESH => {
            refresh_view();
            0
        }
        WM_QUERYENDSESSION => {
            // ENDSESSION_CRITICAL: system i tak nas zamknie.
            if lp as u32 & 0x4000_0000 == 0 {
                if let Some(reason) = app(|a| a.shutdown_reason()).flatten() {
                    ShutdownBlockReasonCreate(hwnd, wide(&reason).as_ptr());
                    // Windows pozwala wstrzymać zamykanie tylko programowi z widocznym oknem.
                    ShowWindow(hwnd, SW_SHOWNA);
                    return 0;
                }
            }
            1
        }
        WM_ENDSESSION => {
            ShutdownBlockReasonDestroy(hwnd);
            0
        }
        WM_SHOWAPP => {
            show_window();
            0
        }
        WM_DEVICECHANGE => {
            // Seria komunikatów przy jednym podłączeniu — czekamy, aż się uspokoi.
            SetTimer(hwnd, TIMER_CHANGE, 800, None);
            1
        }
        WM_TIMER => {
            if wp == TIMER_CHANGE {
                KillTimer(hwnd, TIMER_CHANGE);
            }
            app(|a| a.scan());
            0
        }
        WM_SIZE => {
            if let Some(ui) = app(|a| a.ui) {
                view::layout(ui.hwnd, ui.view, &BUTTONS);
            }
            0
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lp as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT {
                x: scale(720),
                y: scale(320),
            };
            0
        }
        WM_CLOSE => {
            if app(|a| a.config.minimize_to_tray) == Some(true) {
                ShowWindow(hwnd, SW_HIDE);
            } else {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            PostQuitMessage(0);
            0
        }
        _ => {
            // Explorer się zrestartował — ikonę trzeba dodać ponownie.
            if app(|a| a.taskbar_created) == Some(msg) {
                tray_add(hwnd);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

/// Pomocnik uruchamiany z UAC. Kody: 0 sukces, 3 weto, 1 inny błąd.
fn helper(flag: &str, argument: &str) -> Option<i32> {
    if !matches!(
        flag,
        "--return"
            | "--disable"
            | "--enable"
            | "--poweroff"
            | "--force"
            | "--setup-return"
            | "--install-return"
            | "--remove-return"
    ) {
        return None;
    }
    let provider = ejectra_windows::create_provider(&Config::default());
    // Dla `--poweroff` argumentem jest identyfikator dysku; lista obejmuje tylko hot-plug.
    let result = match flag {
        "--return" => ejectra_windows::restart_device(argument),
        "--install-return" => ejectra_windows::install_silent_return(),
        "--remove-return" => ejectra_windows::remove_silent_return(),
        // Najpierw przywracamy; nieudana instalacja zadania nie może tego zablokować.
        "--setup-return" => {
            let installed = ejectra_windows::install_silent_return();
            ejectra_windows::restart_device(argument).and(installed)
        }
        "--disable" => provider.disable_device(argument),
        "--enable" => provider.enable_device(argument),
        _ => provider
            .eject(
                &DeviceId(argument.to_owned()),
                &EjectOptions {
                    power_off: flag == "--poweroff",
                    force: flag == "--force",
                    ..EjectOptions::default()
                },
            )
            .map(|outcome| {
                if let Some(warning) = outcome.warning {
                    message(std::ptr::null_mut(), &warning, MB_ICONINFORMATION);
                }
            }),
    };
    Some(match result {
        Ok(()) => 0,
        Err(Error::Vetoed { .. }) => 3,
        Err(err) => {
            message(std::ptr::null_mut(), &err.to_string(), MB_ICONWARNING);
            1
        }
    })
}

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Zadanie z Harmonogramu: działa bez okna i nie czyta ustawień użytkownika.
    if args == ["--return-request"] {
        let code = i32::from(ejectra_windows::run_return_request().is_err());
        std::process::exit(code);
    }
    if let [flag, argument] = args.as_slice() {
        if let Some(code) = helper(flag, argument) {
            std::process::exit(code);
        }
    }
    // Folder roboczy programu nie może leżeć na odłączanym dysku (sam byłby blokadą).
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let demo = args.iter().any(|a| a == "--demo");
    let start_hidden = args.iter().any(|a| a == "--tray");

    unsafe {
        let mutex_name = wide(if demo {
            "Local\\EjectraDemo"
        } else {
            "Local\\Ejectra"
        });
        CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(wide(CLASS).as_ptr(), std::ptr::null());
            if !other.is_null() {
                PostMessageW(other, WM_SHOWAPP, 0, 0);
            }
            return;
        }

        let controls = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_HOTKEY_CLASS | ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&controls);
        dialogs::register();

        let class = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance();
        wc.hIcon = app_icon(32);
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("Ejectra — bezpieczne odłączanie").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            scale(840),
            scale(500),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance(),
            std::ptr::null(),
        );
        // Mała ikona (pasek tytułu) w natywnym rozmiarze, nie zmniejszana z dużej.
        SendMessageW(
            hwnd,
            WM_SETICON,
            ICON_SMALL as WPARAM,
            app_icon(GetSystemMetrics(SM_CXSMICON)) as LPARAM,
        );
        let ui = Ui {
            hwnd,
            view: view::create(hwnd, &BUTTONS),
        };

        let config_path = default_config_path();
        let config = Config::load(&config_path).unwrap_or_else(|err| {
            message(
                hwnd,
                &format!("Błędny plik ustawień, używam domyślnych.\n{err}"),
                MB_ICONWARNING,
            );
            Config::default()
        });
        let provider: Arc<dyn DeviceProvider> = if demo {
            Arc::new(MockProvider::new())
        } else {
            Arc::from(ejectra_windows::create_provider(&config))
        };
        let (tx, rx) = channel();
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                ui,
                provider,
                config,
                config_path,
                demo,
                tx,
                rx,
                devices: Vec::new(),
                stopped: Vec::new(),
                busy: HashSet::new(),
                remind: HashMap::new(),
                rows: Vec::new(),
                device_keys: Vec::new(),
                known: None,
                scanning: false,
                scan_again: false,
                taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            })
        });

        tray_add(hwnd);
        register_hotkeys(hwnd);
        view::layout(hwnd, ui.view, &BUTTONS);
        flyout::create(hwnd, flyout_action);
        apply_theme();
        refresh_view();
        app(|a| a.scan());
        SetTimer(hwnd, TIMER_POLL, 10_000, None);
        if !start_hidden {
            ShowWindow(hwnd, SW_SHOW);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN && msg.wParam == VK_F5 as usize {
                run_command(CMD_REFRESH, None);
                continue;
            }
            // Esc chowa okno do zasobnika.
            if msg.message == WM_KEYDOWN
                && msg.wParam == VK_ESCAPE as usize
                && (msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd) != 0)
            {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
                continue;
            }
            // Enter / Delete na liście: otwórz / odłącz.
            if msg.message == WM_KEYDOWN && msg.hwnd == ui.view.list {
                if msg.wParam == VK_RETURN as usize {
                    run_command(CMD_OPEN, None);
                    continue;
                }
                if msg.wParam == VK_DELETE as usize {
                    run_command(CMD_EJECT, None);
                    continue;
                }
            }
            if IsDialogMessageW(hwnd, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
