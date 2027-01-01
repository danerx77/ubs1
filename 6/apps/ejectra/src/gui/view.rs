//! Wygląd głównego okna: nagłówek, przyciski i karty urządzeń (rysowane samodzielnie),
//! w palecie jasnej albo ciemnej. Moduł tylko rysuje — logika jest w `mod.rs`.

use std::cell::{Cell, RefCell};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::util::*;

/// Identyfikator listy kart w `WM_COMMAND`.
pub const LIST_ID: usize = 500;

const HEADER: i32 = 64;
const ACTIONS: i32 = 48;
const FOOTER: i32 = 28;
const CARD: i32 = 88;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ready,
    Busy,
    Safe,
    Off,
}

/// Jedna karta na liście.
pub struct Card {
    pub title: String,
    pub details: String,
    pub badge: String,
    pub tone: Tone,
    /// Zajęta część pojemności 0..1.
    pub used: Option<f32>,
    pub note: String,
    /// Ikona — należy do karty i jest niszczona razem z nią.
    pub icon: HICON,
}

impl Drop for Card {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.icon) };
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    window: COLORREF,
    pub surface: COLORREF,
    pub selected: COLORREF,
    pub border: COLORREF,
    pub text: COLORREF,
    pub muted: COLORREF,
    pub accent: COLORREF,
    on_accent: COLORREF,
    pub green: COLORREF,
    pub amber: COLORREF,
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const LIGHT: Palette = Palette {
    window: rgb(243, 244, 246),
    surface: rgb(255, 255, 255),
    selected: rgb(232, 240, 254),
    border: rgb(218, 221, 226),
    text: rgb(23, 28, 36),
    muted: rgb(98, 106, 118),
    accent: rgb(29, 95, 214),
    on_accent: rgb(255, 255, 255),
    green: rgb(21, 128, 61),
    amber: rgb(180, 101, 0),
};

const DARK: Palette = Palette {
    window: rgb(27, 29, 33),
    surface: rgb(39, 42, 48),
    selected: rgb(38, 52, 78),
    border: rgb(61, 66, 75),
    text: rgb(236, 238, 242),
    muted: rgb(156, 163, 175),
    accent: rgb(110, 165, 255),
    on_accent: rgb(12, 20, 36),
    green: rgb(92, 205, 130),
    amber: rgb(240, 180, 80),
};

thread_local! {
    static DARK_MODE: Cell<bool> = const { Cell::new(false) };
    static CARDS: RefCell<Vec<Card>> = const { RefCell::new(Vec::new()) };
    static SUMMARY: RefCell<String> = const { RefCell::new(String::new()) };
    static FOOTNOTE: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn palette() -> Palette {
    if DARK_MODE.with(|d| d.get()) {
        DARK
    } else {
        LIGHT
    }
}

#[derive(Clone, Copy)]
pub struct View {
    pub list: HWND,
    buttons: [HWND; 7],
}

/// Przyciski: (polecenie, napis, szerokość, czy przy prawej krawędzi).
pub type Button = (usize, &'static str, i32, bool);

fn create_child(parent: HWND, class: &str, text: &str, style: u32, id: usize) -> HWND {
    unsafe {
        CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            parent,
            id as HMENU,
            instance(),
            std::ptr::null(),
        )
    }
}

pub fn create(parent: HWND, buttons: &[Button; 7]) -> View {
    let font = ui_font(false);
    let mut handles = [std::ptr::null_mut(); 7];
    for (i, (id, label, _, _)) in buttons.iter().enumerate() {
        handles[i] = create_child(
            parent,
            "BUTTON",
            label,
            WS_TABSTOP | BS_OWNERDRAW as u32,
            *id,
        );
        set_font(handles[i], font);
    }
    let list = create_child(
        parent,
        "LISTBOX",
        "",
        WS_TABSTOP
            | WS_VSCROLL
            | (LBS_OWNERDRAWFIXED | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_HASSTRINGS) as u32,
        LIST_ID,
    );
    unsafe {
        SetWindowTheme(list, wide("Explorer").as_ptr(), std::ptr::null());
        SendMessageW(list, LB_SETITEMHEIGHT, 0, scale(CARD) as LPARAM);
    }
    View {
        list,
        buttons: handles,
    }
}

pub fn set_theme(window: HWND, view: View, dark: bool) {
    DARK_MODE.with(|d| d.set(dark));
    let value = dark as i32;
    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Windows 10 20H1+); starsze wersje ignorują.
        DwmSetWindowAttribute(window, 20, &value as *const i32 as *const _, 4);
        let theme = wide(if dark {
            "DarkMode_Explorer"
        } else {
            "Explorer"
        });
        SetWindowTheme(view.list, theme.as_ptr(), std::ptr::null());
        RedrawWindow(
            window,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME,
        );
    }
}

pub fn layout(window: HWND, view: View, buttons: &[Button; 7]) {
    unsafe {
        let mut client: RECT = std::mem::zeroed();
        GetClientRect(window, &mut client);
        let (mut left, mut right) = (scale(16), client.right - scale(16));
        for (i, (_, _, width, at_right)) in buttons.iter().enumerate() {
            let width = scale(*width);
            let x = if *at_right {
                right -= width;
                let x = right;
                right -= scale(8);
                x
            } else {
                let x = left;
                left += width + scale(8);
                x
            };
            MoveWindow(view.buttons[i], x, scale(HEADER + 4), width, scale(32), 1);
        }
        let top = scale(HEADER + ACTIONS);
        MoveWindow(
            view.list,
            scale(16),
            top,
            (client.right - scale(24)).max(0),
            (client.bottom - top - scale(FOOTER)).max(0),
            1,
        );
        InvalidateRect(window, std::ptr::null(), 1);
    }
}

pub fn enable(view: View, index: usize, enabled: bool) {
    unsafe {
        EnableWindow(view.buttons[index], enabled as i32);
        InvalidateRect(view.buttons[index], std::ptr::null(), 1);
    }
}

/// Podmienia zawartość listy i zaznacza wskazany wiersz.
pub fn show(
    window: HWND,
    view: View,
    cards: Vec<Card>,
    select: Option<usize>,
    summary: String,
    footnote: String,
) {
    let count = cards.len();
    let titles: Vec<Vec<u16>> = cards
        .iter()
        .map(|c| wide(&format!("{}, {}, {}", c.title, c.details, c.badge)))
        .collect();
    CARDS.with(|c| *c.borrow_mut() = cards);
    SUMMARY.with(|s| *s.borrow_mut() = summary);
    FOOTNOTE.with(|s| *s.borrow_mut() = footnote);
    unsafe {
        let top = SendMessageW(view.list, LB_GETTOPINDEX, 0, 0);
        SendMessageW(view.list, WM_SETREDRAW, 0, 0);
        SendMessageW(view.list, LB_RESETCONTENT, 0, 0);
        // Tekst pozycji czytają czytniki ekranu; rysujemy ją sami.
        for title in &titles {
            SendMessageW(view.list, LB_ADDSTRING, 0, title.as_ptr() as LPARAM);
        }
        SendMessageW(view.list, LB_SETTOPINDEX, top as usize, 0);
        if let Some(row) = select {
            SendMessageW(view.list, LB_SETCURSEL, row, 0);
        }
        SendMessageW(view.list, WM_SETREDRAW, 1, 0);
        ShowWindow(view.list, if count == 0 { SW_HIDE } else { SW_SHOW });
        InvalidateRect(window, std::ptr::null(), 1);
        InvalidateRect(view.list, std::ptr::null(), 1);
    }
}

fn fill(dc: HDC, rc: &RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, rc, brush);
        DeleteObject(brush);
    }
}

fn rounded(dc: HDC, rc: &RECT, radius: i32, background: COLORREF, border: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(background);
        let pen = CreatePen(PS_SOLID, 1, border);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, pen);
        RoundRect(
            dc,
            rc.left,
            rc.top,
            rc.right,
            rc.bottom,
            scale(radius),
            scale(radius),
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(brush);
        DeleteObject(pen);
    }
}

fn text(dc: HDC, value: &str, rc: RECT, color: COLORREF, bold: bool, big: bool, flags: u32) {
    unsafe {
        let mut font = ui_font(bold);
        if big {
            let mut logical: LOGFONTW = std::mem::zeroed();
            GetObjectW(
                font,
                std::mem::size_of::<LOGFONTW>() as i32,
                &mut logical as *mut _ as *mut _,
            );
            DeleteObject(font);
            logical.lfHeight = logical.lfHeight * 8 / 5;
            font = CreateFontIndirectW(&logical);
        }
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let mut area = rc;
        let mut w = wide(value);
        DrawTextW(
            dc,
            w.as_mut_ptr(),
            -1,
            &mut area,
            DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | flags,
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

/// `WM_PAINT` głównego okna: tło, nagłówek, stopka i pusty stan.
pub fn paint(window: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(window, &mut ps);
        let p = palette();
        let mut client: RECT = std::mem::zeroed();
        GetClientRect(window, &mut client);
        fill(dc, &client, p.window);
        let (w, h) = (client.right, client.bottom);

        let logo = app_icon(scale(32));
        DrawIconEx(
            dc,
            scale(16),
            scale(16),
            logo,
            scale(32),
            scale(32),
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        );
        // Bez tego każde odrysowanie okna gubiłoby jeden uchwyt ikony.
        DestroyIcon(logo);
        text(
            dc,
            "Ejectra",
            rect(scale(60), scale(8), w, scale(40)),
            p.text,
            true,
            true,
            0,
        );
        SUMMARY.with(|s| {
            text(
                dc,
                &s.borrow(),
                rect(scale(61), scale(40), w - scale(16), scale(60)),
                p.muted,
                false,
                false,
                0,
            )
        });
        FOOTNOTE.with(|s| {
            text(
                dc,
                &s.borrow(),
                rect(scale(16), h - scale(FOOTER), w - scale(16), h),
                p.muted,
                false,
                false,
                DT_VCENTER,
            )
        });
        if CARDS.with(|c| c.borrow().is_empty()) {
            let middle = (scale(HEADER + ACTIONS) + h - scale(FOOTER)) / 2;
            text(
                dc,
                "Brak urządzeń do odłączenia",
                rect(0, middle - scale(30), w, middle),
                p.text,
                true,
                false,
                DT_CENTER,
            );
            text(
                dc,
                "Podłącz pamięć USB, dysk zewnętrzny albo kartę. Nie widać dysku? Prawy klik ikony → Diagnostyka.",
                rect(scale(16), middle + scale(4), w - scale(16), middle + scale(30)),
                p.muted,
                false,
                false,
                DT_CENTER,
            );
        }
        EndPaint(window, &ps);
    }
}

/// `WM_CTLCOLORLISTBOX` — tło listy w kolorze okna.
pub fn list_background() -> HBRUSH {
    thread_local! {
        static BRUSHES: (HBRUSH, HBRUSH) = unsafe {
            (CreateSolidBrush(LIGHT.window), CreateSolidBrush(DARK.window))
        };
    }
    BRUSHES.with(|b| {
        if DARK_MODE.with(|d| d.get()) {
            b.1
        } else {
            b.0
        }
    })
}

pub fn draw_button(item: &DRAWITEMSTRUCT, primary: bool) {
    let p = palette();
    let dc = item.hDC;
    let rc = item.rcItem;
    let disabled = item.itemState & ODS_DISABLED != 0;
    let pressed = item.itemState & ODS_SELECTED != 0;
    fill(dc, &rc, p.window);
    let (background, border, color) = if disabled {
        (p.window, p.border, p.muted)
    } else if primary {
        (p.accent, p.accent, p.on_accent)
    } else if pressed {
        (p.selected, p.accent, p.text)
    } else {
        (p.surface, p.border, p.text)
    };
    rounded(dc, &rc, 8, background, border);
    let mut label = [0u16; 64];
    let len = unsafe { GetWindowTextW(item.hwndItem, label.as_mut_ptr(), label.len() as i32) };
    text(
        dc,
        &String::from_utf16_lossy(&label[..len.max(0) as usize]),
        rc,
        color,
        primary,
        false,
        DT_CENTER | DT_VCENTER,
    );
    if item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0 {
        let inner = rect(rc.left + 3, rc.top + 3, rc.right - 3, rc.bottom - 3);
        unsafe { DrawFocusRect(dc, &inner) };
    }
}

pub fn draw_card(item: &DRAWITEMSTRUCT) {
    CARDS.with(|cards| {
        let cards = cards.borrow();
        let Some(card) = cards.get(item.itemID as usize) else {
            return;
        };
        let p = palette();
        let dc = item.hDC;
        let rc = item.rcItem;
        let selected = item.itemState & ODS_SELECTED != 0;
        fill(dc, &rc, p.window);
        let body = rect(
            rc.left,
            rc.top + scale(3),
            rc.right - scale(6),
            rc.bottom - scale(3),
        );
        rounded(
            dc,
            &body,
            12,
            if selected { p.selected } else { p.surface },
            if selected { p.accent } else { p.border },
        );
        unsafe {
            DrawIconEx(
                dc,
                body.left + scale(16),
                body.top + scale(20),
                card.icon,
                scale(40),
                scale(40),
                0,
                std::ptr::null_mut(),
                DI_NORMAL,
            );
        }
        let left = body.left + scale(72);
        let badge_left = body.right - scale(270);
        text(
            dc,
            &card.title,
            rect(left, body.top + scale(9), badge_left, body.top + scale(30)),
            p.text,
            true,
            false,
            0,
        );
        text(
            dc,
            &card.details,
            rect(left, body.top + scale(31), badge_left, body.top + scale(51)),
            p.muted,
            false,
            false,
            0,
        );
        if let Some(used) = card.used {
            let width = (badge_left - left - scale(16)).clamp(0, scale(360));
            let bar = rect(
                left,
                body.top + scale(60),
                left + width,
                body.top + scale(66),
            );
            rounded(dc, &bar, 6, p.border, p.border);
            let filled = (width as f32 * used.clamp(0.0, 1.0)) as i32;
            if filled > 0 {
                let color = if used > 0.9 { p.amber } else { p.accent };
                rounded(
                    dc,
                    &rect(bar.left, bar.top, bar.left + filled, bar.bottom),
                    6,
                    color,
                    color,
                );
            }
        }
        let color = match card.tone {
            Tone::Ready => p.accent,
            Tone::Busy => p.amber,
            Tone::Safe => p.green,
            Tone::Off => p.muted,
        };
        text(
            dc,
            &card.badge,
            rect(
                badge_left,
                body.top + scale(16),
                body.right - scale(16),
                body.top + scale(38),
            ),
            color,
            true,
            false,
            DT_RIGHT,
        );
        text(
            dc,
            &card.note,
            rect(
                badge_left,
                body.top + scale(44),
                body.right - scale(16),
                body.top + scale(66),
            ),
            p.muted,
            false,
            false,
            DT_RIGHT,
        );
    });
}
