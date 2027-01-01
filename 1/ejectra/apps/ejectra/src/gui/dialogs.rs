//! Proste okna modalne: „co blokuje urządzenie”, zmiana nazwy i opcje.

use std::cell::Cell;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use ejectra_core::{Config, Device, DeviceProvider, LockOwner};

use super::util::*;

const CLASS: &str = "EjectraDialog";
const OK: u32 = 1;
const CANCEL: u32 = 2;

thread_local! {
    static CLICKED: Cell<Option<u32>> = const { Cell::new(None) };
    static OPEN: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
}

/// Otwarte okno modalne (albo null) — zasobnik je wtedy tylko uaktywnia.
pub fn current() -> HWND {
    OPEN.with(|o| o.get())
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // BN_CLICKED = 0
        WM_COMMAND if (wp >> 16) == 0 => {
            CLICKED.with(|c| c.set(Some((wp & 0xffff) as u32)));
            0
        }
        WM_CLOSE => {
            CLICKED.with(|c| c.set(Some(CANCEL)));
            0
        }
        WM_CTLCOLORSTATIC => {
            SetBkMode(wp as HDC, TRANSPARENT as i32);
            GetSysColorBrush(COLOR_BTNFACE) as LRESULT
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn register() {
    unsafe {
        let class = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(proc);
        wc.hInstance = instance();
        wc.hIcon = app_icon(32);
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as HBRUSH;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
    }
}

struct Dialog {
    hwnd: HWND,
    owner: HWND,
    font: HFONT,
}

impl Dialog {
    fn new(owner: HWND, title: &str, width: i32, height: i32) -> Dialog {
        unsafe {
            let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: scale(width),
                bottom: scale(height),
            };
            AdjustWindowRectEx(&mut rc, style, 0, 0);
            let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
            let visible_owner = if IsWindowVisible(owner) != 0 {
                owner
            } else {
                std::ptr::null_mut()
            };
            let hwnd = CreateWindowExW(
                WS_EX_CONTROLPARENT | WS_EX_TOPMOST,
                wide(CLASS).as_ptr(),
                wide(title).as_ptr(),
                style,
                (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
                (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
                w,
                h,
                visible_owner,
                std::ptr::null_mut(),
                instance(),
                std::ptr::null(),
            );
            OPEN.with(|o| o.set(hwnd));
            Dialog {
                hwnd,
                owner: visible_owner,
                font: ui_font(false),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &self,
        class: &str,
        text: &str,
        style: u32,
        id: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> HWND {
        unsafe {
            let ex = if class == "EDIT" || class == "LISTBOX" {
                WS_EX_CLIENTEDGE
            } else {
                0
            };
            let child = CreateWindowExW(
                ex,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                scale(x),
                scale(y),
                scale(w),
                scale(h),
                self.hwnd,
                id as usize as HMENU,
                instance(),
                std::ptr::null(),
            );
            set_font(child, self.font);
            child
        }
    }

    fn label(&self, text: &str, x: i32, y: i32, w: i32, h: i32) {
        self.add("STATIC", text, 0, 0, x, y, w, h);
    }

    fn button(&self, text: &str, id: u32, x: i32, y: i32, w: i32) -> HWND {
        let default = if id == OK {
            BS_DEFPUSHBUTTON
        } else {
            BS_PUSHBUTTON
        };
        self.add("BUTTON", text, WS_TABSTOP | default as u32, id, x, y, w, 28)
    }

    fn checkbox(&self, text: &str, id: u32, y: i32, checked: bool) -> HWND {
        let c = self.add(
            "BUTTON",
            text,
            WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            id,
            16,
            y,
            400,
            22,
        );
        unsafe { SendMessageW(c, BM_SETCHECK, checked as usize, 0) };
        c
    }

    fn show(&self, focus: HWND) {
        unsafe {
            if !self.owner.is_null() {
                EnableWindow(self.owner, 0);
            }
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
            SetFocus(focus);
        }
    }

    /// Czeka na następne kliknięcie przycisku.
    fn next(&self) -> u32 {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            loop {
                if GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) <= 0 {
                    PostQuitMessage(msg.wParam as i32);
                    return CANCEL;
                }
                if IsDialogMessageW(self.hwnd, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Some(id) = CLICKED.with(|c| c.take()) {
                    return id;
                }
            }
        }
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        unsafe {
            if !self.owner.is_null() {
                EnableWindow(self.owner, 1);
            }
            DestroyWindow(self.hwnd);
            DeleteObject(self.font);
        }
        OPEN.with(|o| o.set(std::ptr::null_mut()));
    }
}

fn checked(control: HWND) -> bool {
    unsafe { SendMessageW(control, BM_GETCHECK, 0, 0) == 1 }
}

/// „Nie można odłączyć” — lista programów z otwartymi plikami.
/// Zwraca `true`, gdy użytkownik chce ponowić odłączanie.
pub fn blocked(
    owner: HWND,
    provider: &dyn DeviceProvider,
    device: &Device,
    name: &str,
    reason: &str,
    mut owners: Vec<LockOwner>,
) -> bool {
    const CLOSE: u32 = 10;
    const KILL: u32 = 11;
    const RESCAN: u32 = 12;
    let d = Dialog::new(owner, "Nie można odłączyć urządzenia", 540, 330);
    d.label(
        &format!(
            "Urządzenie „{name}” {} jest w użyciu.",
            device.letters_label()
        ),
        16,
        14,
        508,
        20,
    );
    d.label(reason, 16, 36, 508, 40);
    d.label("Programy z otwartymi plikami:", 16, 82, 508, 18);
    let list = d.add(
        "LISTBOX",
        "",
        WS_TABSTOP | WS_VSCROLL | LBS_NOINTEGRALHEIGHT as u32,
        100,
        16,
        104,
        508,
        165,
    );
    let fill = |owners: &[LockOwner]| unsafe {
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for o in owners {
            let line = wide(&format!("{}   (PID {})", o.process_name, o.pid));
            SendMessageW(list, LB_ADDSTRING, 0, line.as_ptr() as LPARAM);
        }
        if owners.is_empty() {
            let line =
                wide("Nie wykryto programu — zamknij okna z tym dyskiem i spróbuj ponownie.");
            SendMessageW(list, LB_ADDSTRING, 0, line.as_ptr() as LPARAM);
        }
        SendMessageW(list, LB_SETCURSEL, 0, 0);
    };
    fill(&owners);
    d.button("Zamknij program", CLOSE, 16, 284, 120);
    d.button("Zakończ proces", KILL, 142, 284, 112);
    d.button("Sprawdź", RESCAN, 260, 284, 76);
    let retry = d.button("Spróbuj ponownie", OK, 342, 284, 112);
    d.button("Anuluj", CANCEL, 460, 284, 64);
    d.show(retry);
    loop {
        let id = d.next();
        let index = unsafe { SendMessageW(list, LB_GETCURSEL, 0, 0) };
        let selected = owners.get(index as usize).cloned();
        let result = match (id, selected) {
            (OK, _) => return true,
            (CANCEL, _) => return false,
            (CLOSE, Some(o)) => {
                let r = provider.close_locking_app(&o);
                std::thread::sleep(std::time::Duration::from_millis(700));
                r
            }
            (KILL, Some(o)) => {
                let question = format!(
                    "Zakończyć proces „{}”?\n\nNiezapisane dane w tym programie przepadną.",
                    o.process_name
                );
                if message(d.hwnd, &question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) != IDYES {
                    continue;
                }
                let r = provider.terminate_owner(&o, true);
                std::thread::sleep(std::time::Duration::from_millis(300));
                r
            }
            (RESCAN, _) => Ok(()),
            _ => continue,
        };
        if let Err(err) = result {
            message(d.hwnd, &err.to_string(), MB_ICONWARNING);
        }
        owners = provider.locks(&device.id).unwrap_or_default();
        fill(&owners);
    }
}

/// Zwraca nową nazwę; pusty napis przywraca domyślną.
pub fn rename(owner: HWND, current_name: &str) -> Option<String> {
    let d = Dialog::new(owner, "Zmień nazwę urządzenia", 360, 120);
    d.label("Nazwa (puste pole przywraca domyślną):", 16, 14, 328, 18);
    let edit = d.add(
        "EDIT",
        current_name,
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        100,
        16,
        38,
        328,
        24,
    );
    d.button("OK", OK, 176, 78, 80);
    d.button("Anuluj", CANCEL, 264, 78, 80);
    d.show(edit);
    unsafe {
        SendMessageW(edit, 0x00B1 /* EM_SETSEL */, 0, -1)
    };
    if d.next() != OK {
        return None;
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32) };
    Some(
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
            .trim()
            .to_owned(),
    )
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn autostart_enabled() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide("Ejectra").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == 0
    }
}

fn set_autostart(enabled: bool) {
    let key = wide(RUN_KEY);
    let name = wide("Ejectra");
    unsafe {
        if !enabled {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        } else if let Ok(exe) = std::env::current_exe() {
            let value = wide(&format!("\"{}\" --tray", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            );
        }
    }
}

pub const HOTKEYS: [&str; 6] = [
    "Ctrl+Alt+E",
    "Ctrl+Alt+U",
    "Ctrl+Shift+E",
    "Ctrl+Alt+S",
    "Win+Shift+E",
    "",
];

/// Okno opcji. Zwraca zmienioną konfigurację po „OK”.
pub fn options(owner: HWND, config: &Config) -> Option<Config> {
    let mut config = config.clone();
    let d = Dialog::new(owner, "Opcje — Ejectra", 440, 280);
    let autostart = d.checkbox(
        "Uruchamiaj razem z Windows (w zasobniku)",
        101,
        16,
        autostart_enabled(),
    );
    let tray = d.checkbox(
        "Przycisk zamknięcia chowa okno do zasobnika",
        102,
        44,
        config.minimize_to_tray,
    );
    let notify = d.checkbox("Pokazuj powiadomienia", 103, 72, config.notifications);
    let all = d.checkbox(
        "Pokazuj wszystkie dyski (także wewnętrzne)",
        104,
        100,
        config.show_all_storage_devices,
    );
    d.label("Skrót otwierający menu:", 16, 138, 170, 18);
    let combo = d.add(
        "COMBOBOX",
        "",
        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        105,
        190,
        134,
        234,
        200,
    );
    for key in HOTKEYS {
        let text = wide(if key.is_empty() { "(wyłączony)" } else { key });
        unsafe { SendMessageW(combo, CB_ADDSTRING, 0, text.as_ptr() as LPARAM) };
    }
    // Skrót ustawiony ręcznie w config.toml zostaje, dopóki użytkownik nie wybierze innego.
    let current = HOTKEYS.iter().position(|k| *k == config.hotkey);
    unsafe { SendMessageW(combo, CB_SETCURSEL, current.unwrap_or(usize::MAX), 0) };
    let hidden = d.button(
        &format!(
            "Przywróć ukryte urządzenia ({})",
            config.hidden_device_ids.len()
        ),
        106,
        16,
        178,
        260,
    );
    d.button("OK", OK, 256, 236, 80);
    d.button("Anuluj", CANCEL, 344, 236, 80);
    d.show(autostart);
    loop {
        match d.next() {
            OK => break,
            CANCEL => return None,
            106 => {
                config.hidden_device_ids.clear();
                unsafe {
                    SetWindowTextW(hidden, wide("Ukryte urządzenia wrócą po OK").as_ptr())
                };
            }
            _ => {}
        }
    }
    set_autostart(checked(autostart));
    config.minimize_to_tray = checked(tray);
    config.notifications = checked(notify);
    config.show_all_storage_devices = checked(all);
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) };
    if let Some(key) = HOTKEYS.get(index as usize) {
        config.hotkey = (*key).to_owned();
    }
    Some(config)
}
