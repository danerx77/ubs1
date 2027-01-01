//! Natywny interfejs Win32: ikona w zasobniku, menu odłączania i okno z listą urządzeń.
//!
//! Wszystkie wolne operacje (wykrywanie, odłączanie) idą w osobnych wątkach i wracają
//! jako `Event` + komunikat `WM_EVENT`. Pożyczki stanu `APP` nigdy nie obejmują wywołań,
//! które pompują komunikaty (menu, okienka), bo procedura okna jest wielowejściowa.

mod dialogs;
mod menu;
mod util;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use ejectra_core::config::{default_config_path, AutorunEvent, Config};
use ejectra_core::{
    autorun, Device, DeviceId, DeviceProvider, EjectOptions, Error, LockOwner, MockProvider,
};

use menu::Row;
use util::*;

const CLASS: &str = "EjectraMain";
const WM_TRAY: u32 = WM_APP + 1;
const WM_EVENT: u32 = WM_APP + 2;
const WM_SHOWAPP: u32 = WM_APP + 3;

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
/// Pozycje urządzeń w menu zasobnika: podłączone od 1000, odłączone od 2000.
const CMD_DEVICE: usize = 1000;
const CMD_STOPPED: usize = 2000;

enum Event {
    Devices(Result<(Vec<Device>, Vec<Device>), String>),
    Ejected(Device, Result<(), Failure>),
    Returned(Result<(), String>),
    Locks(Device, String, Vec<LockOwner>),
}

struct Failure {
    text: String,
    busy: bool,
    owners: Vec<LockOwner>,
}

#[derive(Clone, Copy)]
struct Ui {
    hwnd: HWND,
    toolbar: HWND,
    list: HWND,
    empty: HWND,
    status: HWND,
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
    /// Wiersze listy: (urządzenie, czy odłączone).
    rows: Vec<(DeviceId, bool)>,
    /// `None` przed pierwszym wykrywaniem (bez powiadomień o już podłączonych).
    known: Option<HashMap<DeviceId, Device>>,
    scanning: bool,
    scan_again: bool,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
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

    fn eject(&mut self, id: &DeviceId) {
        let Some(device) = self.devices.iter().find(|d| &d.id == id).cloned() else {
            return;
        };
        if !self.busy.insert(device.id.0.clone()) {
            return;
        }
        self.spawn(move |provider, config| {
            let result = autorun::run(&config, AutorunEvent::BeforeEject, &device)
                .and_then(|_| {
                    provider
                        .eject(&device.id, &EjectOptions::default())
                        .map(|_| ())
                })
                .map_err(|err| {
                    let busy = matches!(err, Error::Vetoed { .. });
                    Failure {
                        text: err.to_string(),
                        busy,
                        owners: if busy {
                            provider.locks(&device.id).unwrap_or_default()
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
        self.spawn(move |provider, _| {
            let result = match provider.return_device(&device.id) {
                Err(Error::AccessDenied { .. }) => elevate_return(provider.as_ref(), &device.id),
                other => other.map_err(|e| e.to_string()),
            };
            Event::Returned(result)
        });
    }
}

/// Przywracanie wymaga administratora: uruchamiamy ten sam program z UAC.
fn elevate_return(provider: &dyn DeviceProvider, id: &DeviceId) -> Result<(), String> {
    let target = provider
        .return_target(id)
        .ok_or("Nie znam tego urządzenia — wyjmij je i włóż ponownie.")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let started = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("runas").as_ptr(),
            wide(&exe.to_string_lossy()).as_ptr(),
            wide(&format!("--return \"{target}\"")).as_ptr(),
            std::ptr::null(),
            SW_HIDE,
        )
    };
    if started as usize > 32 {
        Ok(())
    } else {
        Err("Przywracanie wymaga uprawnień administratora.".into())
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

/// Menu po lewym kliknięciu ikony: odłączanie jednym kliknięciem.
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
                    icon: kind_icon(d.kind),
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
                        detail: "Odłączone — można wyjąć".into(),
                        icon: kind_icon(d.kind),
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
        a.ui.hwnd
    }) else {
        return;
    };
    track(hwnd, popup);
}

/// Menu po prawym kliknięciu ikony.
fn program_menu(hwnd: HWND) {
    let popup = unsafe { CreatePopupMenu() };
    menu::text(popup, CMD_SHOW, "Otwórz Ejectrę");
    menu::text(popup, CMD_REFRESH, "Wyszukaj urządzenia");
    menu::text(popup, CMD_EJECT_ALL, "Odłącz wszystkie");
    menu::separator(popup);
    menu::text(popup, CMD_OPTIONS, "Opcje…");
    menu::text(popup, CMD_ABOUT, "O programie");
    menu::separator(popup);
    menu::text(popup, CMD_EXIT, "Zakończ");
    unsafe { SetMenuDefaultItem(popup, CMD_SHOW as u32, 0) };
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
    let popup = unsafe { CreatePopupMenu() };
    menu::text(popup, CMD_EJECT, "Odłącz");
    menu::text(popup, CMD_OPEN, "Otwórz w Eksploratorze");
    menu::text(popup, CMD_LOCKS, "Co blokuje urządzenie?");
    menu::separator(popup);
    menu::text(popup, CMD_RENAME, "Zmień nazwę…");
    menu::text(popup, CMD_HIDE, "Ukryj w tym menu");
    let choice = unsafe {
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        let c = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RECURSE,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(popup);
        c as usize
    };
    if choice != 0 {
        unsafe { EndMenu() };
        run_command(choice, Some(id));
    }
}

// ---------------------------------------------------------------------------
// Okno główne
// ---------------------------------------------------------------------------

fn create_main_menu() -> HMENU {
    unsafe {
        let bar = CreateMenu();
        let add = |title: &str, items: &[(usize, &str)]| {
            let sub = CreatePopupMenu();
            for (id, label) in items {
                if *id == 0 {
                    menu::separator(sub);
                } else {
                    menu::text(sub, *id, label);
                }
            }
            AppendMenuW(bar, MF_POPUP, sub as usize, wide(title).as_ptr());
        };
        add(
            "&Urządzenie",
            &[
                (CMD_EJECT, "&Odłącz"),
                (CMD_RETURN, "&Przywróć"),
                (CMD_OPEN, "Otwórz w &Eksploratorze"),
                (CMD_LOCKS, "Co &blokuje urządzenie?"),
                (0, ""),
                (CMD_RENAME, "&Zmień nazwę…"),
                (CMD_HIDE, "&Ukryj / pokaż w menu"),
                (0, ""),
                (CMD_EJECT_ALL, "Odłącz &wszystkie"),
                (CMD_EXIT, "Za&kończ program"),
            ],
        );
        add(
            "&Narzędzia",
            &[
                (CMD_REFRESH, "&Wyszukaj urządzenia\tF5"),
                (CMD_OPTIONS, "&Opcje…"),
            ],
        );
        add("Pomo&c", &[(CMD_ABOUT, "O &programie")]);
        bar
    }
}

fn child(parent: HWND, class: *const u16, text: &str, style: u32, ex: u32) -> HWND {
    unsafe {
        CreateWindowExW(
            ex,
            class,
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            parent,
            std::ptr::null_mut(),
            instance(),
            std::ptr::null(),
        )
    }
}

fn create_toolbar(parent: HWND) -> HWND {
    let toolbar = child(
        parent,
        TOOLBARCLASSNAMEW,
        "",
        TBSTYLE_FLAT | TBSTYLE_TOOLTIPS,
        0,
    );
    let buttons = [
        (CMD_EJECT, "Odłącz", SIID_DRIVEREMOVE),
        (CMD_RETURN, "Przywróć", SIID_DRIVEFIXED),
        (CMD_OPEN, "Otwórz", SIID_FOLDEROPEN),
        (CMD_LOCKS, "Co blokuje?", SIID_FIND),
        (CMD_REFRESH, "Wyszukaj", SIID_MYNETWORK),
        (CMD_OPTIONS, "Opcje", SIID_SETTINGS),
    ];
    unsafe {
        let size = scale(32);
        let images = ImageList_Create(size, size, ILC_COLOR32 | ILC_MASK, buttons.len() as i32, 0);
        for (_, _, icon) in buttons {
            let h = stock_icon(icon, false);
            ImageList_ReplaceIcon(images, -1, h);
            DestroyIcon(h);
        }
        SendMessageW(
            toolbar,
            TB_BUTTONSTRUCTSIZE,
            std::mem::size_of::<TBBUTTON>(),
            0,
        );
        SendMessageW(toolbar, TB_SETIMAGELIST, 0, images as LPARAM);
        for (i, (id, label, _)) in buttons.iter().enumerate() {
            let text = wide(label);
            let mut button: TBBUTTON = std::mem::zeroed();
            button.iBitmap = i as i32;
            button.idCommand = *id as i32;
            button.fsState = TBSTATE_ENABLED as u8;
            button.fsStyle = BTNS_BUTTON as u8;
            button.iString = text.as_ptr() as isize;
            SendMessageW(toolbar, TB_ADDBUTTONSW, 1, &button as *const _ as LPARAM);
        }
        SendMessageW(
            toolbar,
            TB_SETBUTTONSIZE,
            0,
            (scale(82) | (scale(58) << 16)) as LPARAM,
        );
        SendMessageW(toolbar, TB_AUTOSIZE, 0, 0);
    }
    toolbar
}

fn create_list(parent: HWND) -> HWND {
    let list = child(
        parent,
        WC_LISTVIEWW,
        "",
        LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | WS_TABSTOP,
        0,
    );
    unsafe {
        SetWindowTheme(list, wide("Explorer").as_ptr(), std::ptr::null());
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM,
        );
        let columns = [
            ("Urządzenie", 270),
            ("Dyski", 70),
            ("Pojemność", 85),
            ("Wolne", 85),
            ("System plików", 95),
            ("Stan", 180),
        ];
        for (i, (title, width)) in columns.iter().enumerate() {
            let mut text = wide(title);
            let mut column: LVCOLUMNW = std::mem::zeroed();
            column.mask = LVCF_TEXT | LVCF_WIDTH;
            column.cx = scale(*width);
            column.pszText = text.as_mut_ptr();
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &column as *const _ as LPARAM);
        }
    }
    list
}

fn layout(ui: Ui) {
    unsafe {
        SendMessageW(ui.toolbar, TB_AUTOSIZE, 0, 0);
        SendMessageW(ui.status, WM_SIZE, 0, 0);
        let mut client: RECT = std::mem::zeroed();
        let mut bar: RECT = std::mem::zeroed();
        let mut status: RECT = std::mem::zeroed();
        GetClientRect(ui.hwnd, &mut client);
        GetWindowRect(ui.toolbar, &mut bar);
        GetWindowRect(ui.status, &mut status);
        let top = bar.bottom - bar.top + scale(2);
        let height = (client.bottom - top - (status.bottom - status.top)).max(0);
        MoveWindow(ui.list, 0, top, client.right, height, 1);
        SetWindowPos(
            ui.empty,
            HWND_TOP,
            scale(20),
            top + height / 2 - scale(10),
            (client.right - scale(40)).max(0),
            scale(44),
            SWP_NOACTIVATE,
        );
    }
}

fn selected_row(list: HWND) -> Option<usize> {
    let index = unsafe { SendMessageW(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as LPARAM) };
    usize::try_from(index).ok()
}

fn selected_id() -> Option<DeviceId> {
    let list = app(|a| a.ui.list)?;
    let row = selected_row(list)?;
    app(|a| a.rows.get(row).map(|r| r.0.clone()))?
}

struct Line {
    cells: [String; 6],
    icon: SHSTOCKICONID,
}

fn refresh_view() {
    let selected = selected_id();
    let Some((ui, lines, select, summary)) = app(|a| {
        let mut lines = Vec::new();
        a.rows.clear();
        let all = a
            .devices
            .iter()
            .map(|d| (d, false))
            .chain(a.stopped.iter().map(|d| (d, true)));
        for (d, stopped) in all {
            let state = if stopped {
                "Odłączone — można wyjąć"
            } else if a.busy.contains(&d.id.0) {
                "Odłączanie…"
            } else if !d.media_present {
                "Brak nośnika"
            } else if a.config.is_hidden(&d.id.0) {
                "Gotowe (ukryte w menu)"
            } else {
                "Gotowe"
            };
            let free: u64 = d.volumes.iter().map(|v| v.free_bytes).sum();
            let size = |n: u64| {
                if d.total_bytes() > 0 && !stopped {
                    format_size(n)
                } else {
                    String::new()
                }
            };
            let filesystems: Vec<&str> = d.volumes.iter().map(|v| v.filesystem.as_str()).collect();
            lines.push(Line {
                cells: [
                    a.name(d),
                    d.letters_label(),
                    size(d.total_bytes()),
                    size(free),
                    filesystems.join(", "),
                    state.to_owned(),
                ],
                icon: kind_icon(d.kind),
            });
            a.rows.push((d.id.clone(), stopped));
        }
        let select = selected
            .and_then(|id| a.rows.iter().position(|r| r.0 == id))
            .or_else(|| (!a.rows.is_empty()).then_some(0));
        let mut summary = format!("Urządzenia: {}", a.devices.len());
        if !a.stopped.is_empty() {
            summary += &format!("   •   odłączone: {}", a.stopped.len());
        }
        if a.demo {
            summary += "   •   TRYB DEMO (prawdziwe dyski nie są ruszane)";
        }
        (a.ui, lines, select, summary)
    }) else {
        return;
    };
    unsafe {
        SendMessageW(ui.list, WM_SETREDRAW, 0, 0);
        SendMessageW(ui.list, LVM_DELETEALLITEMS, 0, 0);
        let size = scale(32);
        let images = ImageList_Create(
            size,
            size,
            ILC_COLOR32 | ILC_MASK,
            lines.len().max(1) as i32,
            4,
        );
        for line in &lines {
            let icon = stock_icon(line.icon, false);
            ImageList_ReplaceIcon(images, -1, icon);
            DestroyIcon(icon);
        }
        let old = SendMessageW(
            ui.list,
            LVM_SETIMAGELIST,
            LVSIL_SMALL as usize,
            images as LPARAM,
        );
        if old != 0 {
            ImageList_Destroy(old as HIMAGELIST);
        }
        for (row, line) in lines.iter().enumerate() {
            for (column, cell) in line.cells.iter().enumerate() {
                let mut text = wide(cell);
                let mut item: LVITEMW = std::mem::zeroed();
                item.iItem = row as i32;
                item.iSubItem = column as i32;
                item.pszText = text.as_mut_ptr();
                item.mask = LVIF_TEXT;
                let msg = if column == 0 {
                    item.mask |= LVIF_IMAGE;
                    item.iImage = row as i32;
                    LVM_INSERTITEMW
                } else {
                    LVM_SETITEMW
                };
                SendMessageW(ui.list, msg, 0, &item as *const _ as LPARAM);
            }
        }
        if let Some(row) = select {
            let mut item: LVITEMW = std::mem::zeroed();
            item.state = LVIS_SELECTED | LVIS_FOCUSED;
            item.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
            SendMessageW(ui.list, LVM_SETITEMSTATE, row, &item as *const _ as LPARAM);
        }
        SendMessageW(ui.list, WM_SETREDRAW, 1, 0);
        InvalidateRect(ui.list, std::ptr::null(), 1);
        ShowWindow(ui.empty, if lines.is_empty() { SW_SHOW } else { SW_HIDE });
        SetWindowTextW(ui.status, wide(&summary).as_ptr());
    }
    update_buttons();
}

fn update_buttons() {
    let row = app(|a| a.ui.list).and_then(selected_row);
    let Some((toolbar, stopped)) =
        app(|a| (a.ui.toolbar, row.and_then(|r| a.rows.get(r)).map(|r| r.1)))
    else {
        return;
    };
    let connected = stopped == Some(false);
    for (id, enabled) in [
        (CMD_EJECT, connected),
        (CMD_RETURN, stopped == Some(true)),
        (CMD_OPEN, connected),
        (CMD_LOCKS, connected),
    ] {
        unsafe { SendMessageW(toolbar, TB_ENABLEBUTTON, id, enabled as LPARAM) };
    }
}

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

// ---------------------------------------------------------------------------
// Polecenia i zdarzenia
// ---------------------------------------------------------------------------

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
        CMD_RETURN => {
            if let Some(id) = target {
                app(|a| a.give_back(&id));
            }
        }
        CMD_OPEN => {
            let root = target
                .and_then(|id| app(|a| a.find(&id)).flatten())
                .and_then(|d| d.primary_volume().and_then(|v| v.root_path()));
            if let Some(root) = root {
                open_folder(&root);
            }
        }
        CMD_LOCKS => {
            if let Some(id) = target {
                app(|a| {
                    if let Some(device) = a.devices.iter().find(|d| d.id == id).cloned() {
                        a.spawn(move |provider, _| {
                            let owners = provider.locks(&device.id);
                            let reason = match &owners {
                                Ok(_) => "Sprawdzono otwarte pliki na tym urządzeniu.".to_owned(),
                                Err(err) => err.to_string(),
                            };
                            Event::Locks(device, reason, owners.unwrap_or_default())
                        });
                    }
                });
            }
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
                    register_hotkey(hwnd, &a.config.hotkey);
                    a.scan();
                });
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
                    "Lewy klik ikony w zasobniku: menu odłączania.\n",
                    "Prawy klik na urządzeniu w menu: więcej poleceń."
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
                    Ok(()) => {
                        if notify {
                            balloon(
                                hwnd,
                                "Można bezpiecznie wyjąć",
                                &format!("{name} {}", device.letters_label()),
                                false,
                            );
                        }
                    }
                    Err(failure) if failure.busy && dialogs::current().is_null() => {
                        if dialogs::blocked(
                            hwnd,
                            provider.as_ref(),
                            &device,
                            &name,
                            &failure.text,
                            failure.owners,
                        ) {
                            app(|a| a.eject(&device.id));
                        }
                    }
                    Err(failure) => {
                        balloon(hwnd, &format!("Nie odłączono: {name}"), &failure.text, true);
                    }
                }
                refresh_view();
            }
            Event::Returned(result) => {
                if let Err(err) = result {
                    message(hwnd, &err, MB_ICONWARNING);
                }
                // Pomocnik z UAC działa obok — odświeży nas też WM_DEVICECHANGE.
                unsafe { SetTimer(hwnd, TIMER_CHANGE, 1500, None) };
            }
            Event::Locks(device, reason, owners) => {
                let Some((name, provider)) = app(|a| (a.name(&device), a.provider.clone())) else {
                    continue;
                };
                if dialogs::current().is_null()
                    && dialogs::blocked(hwnd, provider.as_ref(), &device, &name, &reason, owners)
                {
                    app(|a| a.eject(&device.id));
                    refresh_view();
                }
            }
        }
    }
}

fn register_hotkey(hwnd: HWND, spec: &str) {
    unsafe { UnregisterHotKey(hwnd, HOTKEY_ID) };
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
    if key != 0 && unsafe { RegisterHotKey(hwnd, HOTKEY_ID, modifiers, key) } == 0 {
        balloon(
            hwnd,
            "Skrót zajęty",
            &format!("{spec} używa inny program. Wybierz inny w Opcjach."),
            true,
        );
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            run_command(wp & 0xffff, None);
            0
        }
        WM_TRAY => {
            let mouse = lp as u32;
            if (mouse == WM_LBUTTONUP || mouse == WM_RBUTTONUP) && !dialogs::current().is_null() {
                SetForegroundWindow(dialogs::current());
            } else if mouse == WM_LBUTTONUP {
                stop_menu();
            } else if mouse == WM_RBUTTONUP {
                program_menu(hwnd);
            }
            0
        }
        WM_HOTKEY => {
            if dialogs::current().is_null() {
                stop_menu();
            }
            0
        }
        WM_MENURBUTTONUP => {
            device_submenu(hwnd, wp as i32, lp as HMENU);
            0
        }
        WM_MEASUREITEM => {
            menu::measure(&mut *(lp as *mut MEASUREITEMSTRUCT));
            1
        }
        WM_DRAWITEM => {
            menu::draw(&*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_EVENT => {
            handle_events();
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
                layout(ui);
            }
            0
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lp as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT {
                x: scale(560),
                y: scale(260),
            };
            0
        }
        WM_NOTIFY => {
            let header = &*(lp as *const NMHDR);
            if app(|a| a.ui.list) == Some(header.hwndFrom) {
                match header.code {
                    LVN_ITEMCHANGED => update_buttons(),
                    NM_DBLCLK => run_command(CMD_OPEN, None),
                    NM_RCLICK => {
                        if let Some(id) = selected_id() {
                            let popup = CreatePopupMenu();
                            let stopped =
                                app(|a| a.stopped.iter().any(|d| d.id == id)) == Some(true);
                            if stopped {
                                menu::text(popup, CMD_RETURN, "Przywróć");
                            } else {
                                menu::text(popup, CMD_EJECT, "Odłącz");
                                menu::text(popup, CMD_OPEN, "Otwórz w Eksploratorze");
                                menu::text(popup, CMD_LOCKS, "Co blokuje urządzenie?");
                            }
                            menu::separator(popup);
                            menu::text(popup, CMD_RENAME, "Zmień nazwę…");
                            menu::text(popup, CMD_HIDE, "Ukryj / pokaż w menu");
                            let mut point = POINT { x: 0, y: 0 };
                            GetCursorPos(&mut point);
                            TrackPopupMenu(popup, 0, point.x, point.y, 0, hwnd, std::ptr::null());
                            DestroyMenu(popup);
                        }
                    }
                    _ => {}
                }
            }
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

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, instance_id] = args.as_slice() {
        if flag == "--return" {
            if let Err(err) = ejectra_windows::restart_device(instance_id) {
                message(
                    std::ptr::null_mut(),
                    &format!(
                        "Nie udało się przywrócić urządzenia.\n{err}\n\nWyjmij je i włóż ponownie."
                    ),
                    MB_ICONWARNING,
                );
            }
            return;
        }
    }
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
            dwICC: ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&controls);
        dialogs::register();

        let class = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance();
        wc.hIcon = app_icon(32);
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        wc.hbrBackground = (COLOR_WINDOW + 1) as usize as HBRUSH;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("Ejectra — bezpieczne odłączanie").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            scale(820),
            scale(420),
            std::ptr::null_mut(),
            create_main_menu(),
            instance(),
            std::ptr::null(),
        );
        let font = ui_font(false);
        let ui = Ui {
            hwnd,
            toolbar: create_toolbar(hwnd),
            list: create_list(hwnd),
            empty: child(
                hwnd,
                wide("STATIC").as_ptr(),
                "Brak urządzeń do odłączenia. Podłącz pamięć USB, dysk zewnętrzny lub kartę.",
                1, // SS_CENTER
                0,
            ),
            status: child(hwnd, STATUSCLASSNAMEW, "Wyszukiwanie urządzeń…", 0, 0),
        };
        for control in [ui.toolbar, ui.list, ui.empty, ui.status] {
            set_font(control, font);
        }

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
        let hotkey = config.hotkey.clone();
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
                rows: Vec::new(),
                known: None,
                scanning: false,
                scan_again: false,
                taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            })
        });

        tray_add(hwnd);
        register_hotkey(hwnd, &hotkey);
        layout(ui);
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
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
