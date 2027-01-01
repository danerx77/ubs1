//! Proste okna modalne: „co blokuje urządzenie”, zmiana nazwy i opcje.

use std::cell::Cell;
use std::sync::mpsc::channel;
use std::sync::Arc;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::{HKM_GETHOTKEY, HKM_SETHOTKEY};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use ejectra_core::config::{AutorunEvent, AutorunRule, ThemePref};
use ejectra_core::{Config, Device, DeviceProvider, LockOwner};

use super::util::*;

const CLASS: &str = "EjectraDialog";
const OK: u32 = 1;
const CANCEL: u32 = 2;
/// Lista reguł autorun.
const RULES: usize = 200;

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
        // LBN_SELCHANGE = 1 z listy reguł też budzi pętlę okna.
        WM_COMMAND if (wp >> 16) == 0 || ((wp >> 16) == 1 && (wp & 0xffff) == RULES) => {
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

/// Wybór użytkownika w okienku blokad.
pub enum Blocked {
    Retry,
    Force,
    Cancel,
}

/// Potwierdzenie przed wymuszonym odłączeniem (domyślnie „Nie”).
pub fn confirm_force(owner: HWND, name: &str) -> bool {
    let question = format!(
        "Wymusić odłączenie „{name}”?\n\nProgramy stracą dostęp do dysku. Jeśli któryś właśnie \
         zapisuje, niezapisane dane przepadną.\n\nWindows może poprosić o zgodę administratora."
    );
    message(owner, &question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES
}

/// Pierwsze „Przywróć”: propozycja jednorazowej zgody, po której pytań już nie ma.
pub fn confirm_silent_return(owner: HWND, name: &str) -> bool {
    let question = format!(
        "Włączyć przywracanie bez pytań i przywrócić „{name}”?\n\n\
         Windows pozwala przywrócić urządzenie tylko administratorowi. Zobaczysz teraz okno \
         z pytaniem o zgodę JEDEN RAZ. Potem „Przywróć” działa od razu, bez żadnych pytań \
         (także po restarcie komputera)."
    );
    message(owner, &question, MB_YESNO | MB_ICONINFORMATION) == IDYES
}

/// „Nie można odłączyć” — lista programów korzystających z dysku. Wszystkie wolne
/// operacje (pełne sprawdzenie, zamykanie programu) idą w tle, więc okno od razu reaguje.
pub fn blocked(
    owner: HWND,
    provider: Arc<dyn DeviceProvider>,
    device: &Device,
    name: &str,
    reason: &str,
    mut owners: Vec<LockOwner>,
) -> Blocked {
    const CLOSE: u32 = 10;
    const KILL: u32 = 11;
    const RESCAN: u32 = 12;
    const FORCE: u32 = 13;
    const CLOSE_FILE: u32 = 15;
    /// Komunikat od wątku roboczego: przyszły nowe wyniki.
    const DONE: u32 = 14;
    type Action = Box<dyn FnOnce(&dyn DeviceProvider) -> Result<(), String> + Send>;
    type Answer = (Option<String>, Vec<LockOwner>);

    let d = Dialog::new(owner, "Nie można odłączyć urządzenia", 800, 330);
    d.label(
        &format!("Urządzenie „{name}” {}", device.letters_label()),
        16,
        14,
        768,
        20,
    );
    d.label(reason, 16, 36, 768, 40);
    let status = d.add("STATIC", "", 0, 0, 16, 82, 768, 18);
    let list = d.add(
        "LISTBOX",
        "",
        WS_TABSTOP | WS_VSCROLL | WS_HSCROLL | LBS_NOINTEGRALHEIGHT as u32,
        100,
        16,
        104,
        768,
        165,
    );
    // Długie ścieżki otwartych plików da się przewinąć w bok.
    unsafe { SendMessageW(list, LB_SETHORIZONTALEXTENT, scale(1600) as usize, 0) };
    let close = d.button("Zamknij program", CLOSE, 16, 284, 120);
    let close_file = d.button("Zamknij plik", CLOSE_FILE, 142, 284, 104);
    let kill = d.button("Zakończ proces", KILL, 252, 284, 112);
    let rescan = d.button("Sprawdź", RESCAN, 370, 284, 76);
    d.button("Wymuś odłączenie", FORCE, 452, 284, 132);
    let retry = d.button("Spróbuj ponownie", OK, 590, 284, 120);
    d.button("Anuluj", CANCEL, 716, 284, 68);

    let fill = |owners: &[LockOwner], busy: bool| unsafe {
        let heading = wide(if busy {
            "Sprawdzam, co korzysta z dysku…"
        } else {
            "Programy korzystające z urządzenia:"
        });
        SetWindowTextW(status, heading.as_ptr());
        for button in [close, close_file, kill, rescan] {
            EnableWindow(button, (!busy) as i32);
        }
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for o in owners {
            let what = o
                .path
                .as_ref()
                .map(|p| format!(" {}", p.display()))
                .unwrap_or_default();
            let line = wide(&format!(
                "{}   (PID {}) — {}{what}",
                o.process_name,
                o.pid,
                o.source.label_pl()
            ));
            SendMessageW(list, LB_ADDSTRING, 0, line.as_ptr() as LPARAM);
        }
        if owners.is_empty() && !busy {
            for text in [
                "Nie wykryto programu. To może być antywirus, indeksowanie lub usługa Windows.",
                "Poczekaj chwilę i spróbuj ponownie albo użyj „Wymuś odłączenie”.",
            ] {
                SendMessageW(list, LB_ADDSTRING, 0, wide(text).as_ptr() as LPARAM);
            }
        }
        SendMessageW(list, LB_SETCURSEL, 0, 0);
    };

    let (tx, rx) = channel::<Answer>();
    let hwnd = d.hwnd as usize;
    let run = |action: Action| {
        let (tx, provider, id) = (tx.clone(), provider.clone(), device.id.clone());
        std::thread::spawn(move || {
            let error = action(provider.as_ref()).err();
            let found = provider.locks(&id).unwrap_or_default();
            if tx.send((error, found)).is_ok() {
                unsafe { PostMessageW(hwnd as HWND, WM_COMMAND, DONE as WPARAM, 0) };
            }
        });
    };

    fill(&owners, true);
    d.show(retry);
    run(Box::new(|_| Ok(())));
    loop {
        let id = d.next();
        let index = unsafe { SendMessageW(list, LB_GETCURSEL, 0, 0) };
        let selected = owners.get(index as usize).cloned();
        match (id, selected) {
            (OK, _) => return Blocked::Retry,
            (CANCEL, _) => return Blocked::Cancel,
            (FORCE, _) => {
                if confirm_force(d.hwnd, name) {
                    return Blocked::Force;
                }
            }
            (DONE, _) => {
                if let Ok((error, found)) = rx.try_recv() {
                    owners = found;
                    fill(&owners, false);
                    if let Some(err) = error {
                        message(d.hwnd, &err, MB_ICONWARNING);
                    }
                }
            }
            (CLOSE, Some(o)) => {
                fill(&owners, true);
                run(Box::new(move |p| {
                    let result = p.close_locking_app(&o).map_err(|e| e.to_string());
                    std::thread::sleep(std::time::Duration::from_millis(700));
                    result
                }));
            }
            (CLOSE_FILE, Some(o)) => {
                let Some(file) = o.path.as_ref().filter(|_| o.handle.is_some()) else {
                    message(
                        d.hwnd,
                        "Zaznacz pozycję „ma otwarty plik lub folder”.",
                        MB_ICONINFORMATION,
                    );
                    continue;
                };
                let question = format!(
                    "Zamknąć plik w programie „{}”?\n\n{}\n\nProgram zostanie otwarty, ale \
                     niezapisane zmiany w tym pliku mogą przepaść.",
                    o.process_name,
                    file.display()
                );
                if message(d.hwnd, &question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES {
                    fill(&owners, true);
                    run(Box::new(move |p| {
                        p.close_file(&o).map_err(|e| e.to_string())
                    }));
                }
            }
            (KILL, Some(o)) => {
                let question = format!(
                    "Zakończyć proces „{}”?\n\nNiezapisane dane w tym programie przepadną.",
                    o.process_name
                );
                if message(d.hwnd, &question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES {
                    fill(&owners, true);
                    run(Box::new(move |p| {
                        let result = p.terminate_owner(&o, true).map_err(|e| e.to_string());
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        result
                    }));
                }
            }
            (RESCAN, _) => {
                fill(&owners, true);
                run(Box::new(|_| Ok(())));
            }
            _ => {}
        }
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
    let d = Dialog::new(owner, "Opcje — Ejectra", 440, 480);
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
    let stop = d.checkbox(
        "Zatrzymuj dysk przy odłączaniu (wymaga administratora)",
        107,
        128,
        config.power_off_on_eject,
    );
    let click_menu = d.checkbox(
        "Lewy klik ikony otwiera menu zamiast okienka",
        109,
        156,
        config.tray_click_opens_menu,
    );
    let leave = d.checkbox(
        "Przy odłączaniu zamykaj okna i karty z tego dysku",
        110,
        184,
        config.close_windows_on_eject,
    );
    let kill = d.checkbox(
        "Kończ programy uruchomione z dysku (bez pytania)",
        111,
        212,
        config.kill_programs_on_eject,
    );
    let remind = d.checkbox(
        "Przypomnij o niewyjętym urządzeniu po odłączeniu",
        112,
        240,
        config.remind_after_eject_minutes > 0,
    );
    let shutdown = d.checkbox(
        "Ostrzegaj o pendrivie przy zamykaniu Windows",
        113,
        268,
        config.remind_on_shutdown,
    );
    d.label("Motyw:", 16, 348, 170, 18);
    let theme = d.add(
        "COMBOBOX",
        "",
        WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        108,
        190,
        344,
        234,
        200,
    );
    const THEMES: [(ThemePref, &str); 3] = [
        (ThemePref::System, "Jak w Windows"),
        (ThemePref::Light, "Jasny"),
        (ThemePref::Dark, "Ciemny"),
    ];
    for (_, label) in THEMES {
        let text = wide(label);
        unsafe { SendMessageW(theme, CB_ADDSTRING, 0, text.as_ptr() as LPARAM) };
    }
    let now = THEMES.iter().position(|t| t.0 == config.theme).unwrap_or(0);
    unsafe { SendMessageW(theme, CB_SETCURSEL, now, 0) };
    d.label("Skrót otwierający menu:", 16, 310, 170, 18);
    let combo = d.add(
        "COMBOBOX",
        "",
        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        105,
        190,
        306,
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
        384,
        260,
    );
    d.button("OK", OK, 256, 436, 80);
    d.button("Anuluj", CANCEL, 344, 436, 80);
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
    config.power_off_on_eject = checked(stop);
    config.tray_click_opens_menu = checked(click_menu);
    config.close_windows_on_eject = checked(leave);
    config.kill_programs_on_eject = checked(kill);
    config.remind_on_shutdown = checked(shutdown);
    // Własna liczba minut z config.toml zostaje, dopóki opcja jest włączona.
    config.remind_after_eject_minutes = match (checked(remind), config.remind_after_eject_minutes) {
        (false, _) => 0,
        (true, 0) => Config::default().remind_after_eject_minutes,
        (true, minutes) => minutes,
    };
    let chosen = unsafe { SendMessageW(theme, CB_GETCURSEL, 0, 0) };
    if let Some((value, _)) = THEMES.get(chosen as usize) {
        config.theme = *value;
    }
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) };
    if let Some(key) = HOTKEYS.get(index as usize) {
        config.hotkey = (*key).to_owned();
    }
    Some(config)
}

fn text_of(control: HWND) -> String {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetWindowTextW(control, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
        .trim()
        .to_owned()
}

fn set_text(control: HWND, text: &str) {
    unsafe { SetWindowTextW(control, wide(text).as_ptr()) };
}

/// Systemowe okno wyboru pliku. `filter` w formacie `Opis|*.a;*.b`.
fn pick_file(owner: HWND, filter: &str) -> Option<String> {
    let mut filter: Vec<u16> = wide(filter);
    for c in filter.iter_mut() {
        if *c == u16::from(b'|') {
            *c = 0;
        }
    }
    filter.push(0);
    let mut path = [0u16; 1024];
    unsafe {
        let mut dialog: OPENFILENAMEW = std::mem::zeroed();
        dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = owner;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.lpstrFile = path.as_mut_ptr();
        dialog.nMaxFile = path.len() as u32;
        // Bez zmiany katalogu roboczego — inaczej sami zablokowalibyśmy pendrive.
        dialog.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
        if GetOpenFileNameW(&mut dialog) == 0 {
            return None;
        }
    }
    let end = path.iter().position(|&c| c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&path[..end]))
}

/// Wartość kontrolki skrótu (kod klawisza + HOTKEYF_*) → `Ctrl+Alt+E`.
fn hotkey_text(value: usize) -> Option<String> {
    let (vk, mods) = ((value & 0xff) as u8, (value >> 8) & 0xff);
    let key = match vk {
        b'0'..=b'9' | b'A'..=b'Z' => (vk as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => return None,
    };
    let mut parts = Vec::new();
    for (bit, name) in [(2, "Ctrl"), (4, "Alt"), (1, "Shift")] {
        if mods & bit != 0 {
            parts.push(name);
        }
    }
    // Sama litera jako skrót globalny zabrałaby ją wszystkim programom.
    if mods & 6 == 0 && !key.starts_with('F') {
        return None;
    }
    parts.push(&key);
    Some(parts.join("+"))
}

fn hotkey_value(text: &str) -> usize {
    let (mut vk, mut mods) = (0usize, 0usize);
    for part in text.split('+').map(|p| p.trim().to_ascii_uppercase()) {
        match part.as_str() {
            "SHIFT" => mods |= 1,
            "CTRL" => mods |= 2,
            "ALT" => mods |= 4,
            p if p.len() == 1 => vk = p.as_bytes()[0] as usize,
            p => {
                if let Some(n) = p.strip_prefix('F').and_then(|n| n.parse::<usize>().ok()) {
                    vk = 0x6F + n;
                }
            }
        }
    }
    vk | mods << 8
}

/// Własna ikona i skrót urządzenia. Zwraca `(ikona, skrót)`; puste = domyślne.
pub fn device_settings(
    owner: HWND,
    name: &str,
    icon: &str,
    hotkey: &str,
) -> Option<(String, String)> {
    const BROWSE: u32 = 20;
    const DEFAULT: u32 = 21;
    const CLEAR: u32 = 22;
    let d = Dialog::new(owner, "Ikona i skrót urządzenia", 460, 220);
    d.label(name, 16, 12, 428, 18);
    d.label(
        "Ikona (plik .ico, .exe albo .dll,numer; puste = systemowa):",
        16,
        40,
        428,
        18,
    );
    let path = d.add(
        "EDIT",
        icon,
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        100,
        16,
        62,
        248,
        24,
    );
    d.button("Wybierz…", BROWSE, 272, 60, 80);
    d.button("Domyślna", DEFAULT, 360, 60, 84);
    d.label(
        "Skrót odłączający to urządzenie (np. Ctrl+Alt+1):",
        16,
        102,
        428,
        18,
    );
    let key = d.add(
        "msctls_hotkey32",
        "",
        WS_TABSTOP | WS_BORDER,
        101,
        16,
        124,
        248,
        24,
    );
    unsafe { SendMessageW(key, HKM_SETHOTKEY, hotkey_value(hotkey), 0) };
    d.button("Usuń skrót", CLEAR, 272, 122, 100);
    d.button("OK", OK, 276, 178, 80);
    d.button("Anuluj", CANCEL, 364, 178, 80);
    d.show(path);
    loop {
        match d.next() {
            BROWSE => {
                if let Some(file) = pick_file(d.hwnd, "Ikony|*.ico;*.exe;*.dll|Wszystkie pliki|*.*")
                {
                    set_text(path, &file);
                }
            }
            DEFAULT => set_text(path, ""),
            CLEAR => unsafe {
                SendMessageW(key, HKM_SETHOTKEY, 0, 0);
            },
            OK => {
                let icon = text_of(path);
                if !icon.is_empty()
                    && load_icon(&icon)
                        .map(|h| unsafe { DestroyIcon(h) })
                        .is_none()
                {
                    message(d.hwnd, "W tym pliku nie ma takiej ikony.", MB_ICONWARNING);
                    continue;
                }
                let value = unsafe { SendMessageW(key, HKM_GETHOTKEY, 0, 0) } as usize;
                let spec = hotkey_text(value);
                if value & 0xff != 0 && spec.is_none() {
                    message(
                        d.hwnd,
                        "Skrót to litera lub cyfra z Ctrl albo Alt, ewentualnie klawisz F1–F24.",
                        MB_ICONWARNING,
                    );
                    continue;
                }
                return Some((icon, spec.unwrap_or_default()));
            }
            CANCEL => return None,
            _ => {}
        }
    }
}

const EVENTS: [(AutorunEvent, &str); 4] = [
    (AutorunEvent::Connected, "Po podłączeniu"),
    (AutorunEvent::BeforeEject, "Przed odłączeniem"),
    (AutorunEvent::AfterEject, "Po odłączeniu"),
    (AutorunEvent::Disconnected, "Po wyjęciu"),
];

/// `a "b c"` → `["a", "b c"]`.
fn split_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let (mut quoted, mut started) = (false, false);
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}

fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() || a.contains(char::is_whitespace) {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Edytor reguł autorun. Zwraca nową listę po „OK”.
pub fn autorun_rules(
    owner: HWND,
    mut rules: Vec<AutorunRule>,
    devices: &[String],
) -> Option<Vec<AutorunRule>> {
    const ADD: u32 = 30;
    const CHANGE: u32 = 31;
    const REMOVE: u32 = 32;
    const BROWSE: u32 = 33;
    let d = Dialog::new(owner, "Reguły autorun", 600, 420);
    let list = d.add(
        "LISTBOX",
        "",
        WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
        RULES as u32,
        16,
        16,
        568,
        130,
    );
    d.label(
        "Urządzenie (nazwa, numer seryjny lub etykieta; * = każde):",
        16,
        160,
        400,
        18,
    );
    let device = d.add(
        "COMBOBOX",
        "",
        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32,
        201,
        16,
        180,
        330,
        200,
    );
    for name in std::iter::once("*").chain(devices.iter().map(String::as_str)) {
        let text = wide(name);
        unsafe { SendMessageW(device, CB_ADDSTRING, 0, text.as_ptr() as LPARAM) };
    }
    d.label("Kiedy:", 362, 160, 200, 18);
    let event = d.add(
        "COMBOBOX",
        "",
        WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        202,
        362,
        180,
        222,
        200,
    );
    for (_, label) in EVENTS {
        let text = wide(label);
        unsafe { SendMessageW(event, CB_ADDSTRING, 0, text.as_ptr() as LPARAM) };
    }
    d.label(
        "Program (%DRIVE% = litera dysku, bez dwukropka):",
        16,
        216,
        400,
        18,
    );
    let command = d.add(
        "EDIT",
        "",
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        203,
        16,
        236,
        478,
        24,
    );
    d.button("Wybierz…", BROWSE, 504, 234, 80);
    d.label("Argumenty, np. /sync %DRIVE%:\\", 16, 270, 400, 18);
    let args = d.add(
        "EDIT",
        "",
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        204,
        16,
        290,
        568,
        24,
    );
    let cwd = d.checkbox("Uruchom w folderze głównym dysku", 205, 324, false);
    d.button("Dodaj", ADD, 16, 374, 80);
    d.button("Zapisz zmiany", CHANGE, 104, 374, 120);
    d.button("Usuń", REMOVE, 232, 374, 80);
    d.button("OK", OK, 416, 374, 80);
    d.button("Anuluj", CANCEL, 504, 374, 80);

    let fill = |rules: &[AutorunRule], select: usize| unsafe {
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for r in rules {
            let when = EVENTS.iter().find(|e| e.0 == r.event).map_or("", |e| e.1);
            let line = wide(&format!("{}  •  {when}  •  {}", r.device, r.command));
            SendMessageW(list, LB_ADDSTRING, 0, line.as_ptr() as LPARAM);
        }
        SendMessageW(list, LB_SETCURSEL, select, 0);
    };
    let load = |rule: Option<&AutorunRule>| unsafe {
        set_text(device, rule.map_or("*", |r| &r.device));
        let index = rule
            .and_then(|r| EVENTS.iter().position(|e| e.0 == r.event))
            .unwrap_or(0);
        SendMessageW(event, CB_SETCURSEL, index, 0);
        set_text(command, rule.map_or("", |r| &r.command));
        set_text(args, &rule.map_or(String::new(), |r| join_args(&r.args)));
        SendMessageW(
            cwd,
            BM_SETCHECK,
            rule.is_some_and(|r| r.cwd_drive_root) as usize,
            0,
        );
    };
    let read = || -> Option<AutorunRule> {
        let index = unsafe { SendMessageW(event, CB_GETCURSEL, 0, 0) };
        let rule = AutorunRule {
            device: text_of(device),
            event: EVENTS.get(index as usize)?.0,
            command: text_of(command).trim_matches('"').to_owned(),
            args: split_args(&text_of(args)),
            cwd_drive_root: checked(cwd),
        };
        (!rule.device.is_empty() && !rule.command.is_empty()).then_some(rule)
    };
    fill(&rules, 0);
    load(rules.first());
    d.show(list);
    loop {
        let id = d.next();
        let index = unsafe { SendMessageW(list, LB_GETCURSEL, 0, 0) };
        let index = usize::try_from(index).ok().filter(|i| *i < rules.len());
        match id {
            x if x == RULES as u32 => load(index.map(|i| &rules[i])),
            ADD | CHANGE => {
                let Some(rule) = read() else {
                    message(d.hwnd, "Podaj urządzenie i program.", MB_ICONWARNING);
                    continue;
                };
                let at = match (id, index) {
                    (CHANGE, Some(i)) => {
                        rules[i] = rule;
                        i
                    }
                    _ => {
                        rules.push(rule);
                        rules.len() - 1
                    }
                };
                fill(&rules, at);
            }
            REMOVE => {
                if let Some(i) = index {
                    rules.remove(i);
                    fill(&rules, i.min(rules.len().saturating_sub(1)));
                    load(rules.get(i.min(rules.len().saturating_sub(1))));
                }
            }
            BROWSE => {
                if let Some(file) =
                    pick_file(d.hwnd, "Programy|*.exe;*.bat;*.cmd|Wszystkie pliki|*.*")
                {
                    set_text(command, &file);
                }
            }
            OK => return Some(rules),
            CANCEL => return None,
            _ => {}
        }
    }
}
