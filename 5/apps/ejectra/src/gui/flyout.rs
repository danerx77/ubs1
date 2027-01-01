//! Małe okienko przy zegarze (lewy klik ikony), jak w Zentimo: lista urządzeń, jeden klik
//! odłącza. Moduł rysuje i rozpoznaje kliknięcia — polecenia wykonuje `mod.rs`.

use std::cell::{Cell, RefCell};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::util::*;
use super::view::{self, Tone};

const CLASS: &str = "EjectraFlyout";
const WIDTH: i32 = 312;
const HEADER: i32 = 32;
const ROW: i32 = 56;
const FOOTER: i32 = 30;
const WM_MOUSELEAVE_: u32 = 0x02A3;

/// Jedno urządzenie na liście.
pub struct Item {
    pub title: String,
    /// Litery i etykiety, np. `E: [MARIA]`.
    pub volumes: String,
    pub size: String,
    pub used: Option<f32>,
    pub status: Option<(&'static str, Tone)>,
    /// Ikona — niszczona razem z pozycją.
    pub icon: HICON,
}

impl Drop for Item {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.icon) };
    }
}

/// Co zostało kliknięte.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Window,
    Close,
    Row(usize),
    /// Prawy klik na urządzeniu.
    Menu(usize),
    Refresh,
    EjectAll,
    Hidden,
}

#[derive(Default)]
struct State {
    items: Vec<Item>,
    hidden: usize,
    show_hidden: bool,
    /// Pierwszy widoczny wiersz (przewijanie kółkiem).
    first: usize,
    visible: usize,
    hover: Option<Hit>,
}

/// Obsługa kliknięcia (z `mod.rs`).
type Action = fn(HWND, Hit);

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static HWND_: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    /// Otwarte menu kontekstowe nie może zamknąć okienka.
    static MENU: Cell<bool> = const { Cell::new(false) };
    static ACTION: Cell<Option<Action>> = const { Cell::new(None) };
}

pub fn window() -> HWND {
    HWND_.with(Cell::get)
}

pub fn visible() -> bool {
    !window().is_null() && unsafe { IsWindowVisible(window()) != 0 }
}

pub fn showing_hidden() -> bool {
    STATE.with(|s| s.borrow().show_hidden)
}

pub fn toggle_hidden() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.show_hidden = !s.show_hidden;
    });
}

pub fn hide() {
    if !window().is_null() {
        unsafe { ShowWindow(window(), SW_HIDE) };
    }
}

pub fn set_menu_open(open: bool) {
    MENU.with(|m| m.set(open));
}

pub fn create(owner: HWND, action: fn(HWND, Hit)) {
    ACTION.with(|a| a.set(Some(action)));
    unsafe {
        let class = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        // CS_DROPSHADOW
        wc.style = 0x0002_0000;
        wc.lpfnWndProc = Some(proc);
        wc.hInstance = instance();
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.as_ptr(),
            wide("Ejectra — urządzenia").as_ptr(),
            WS_POPUP,
            0,
            0,
            scale(WIDTH),
            scale(HEADER + ROW + FOOTER),
            owner,
            std::ptr::null_mut(),
            instance(),
            std::ptr::null(),
        );
        // Zaokrąglone rogi w Windows 11 (DWMWA_WINDOW_CORNER_PREFERENCE); starsze ignorują.
        let round = 2i32;
        DwmSetWindowAttribute(hwnd, 33, &round as *const i32 as *const _, 4);
        HWND_.with(|h| h.set(hwnd));
    }
}

/// Podmienia listę; widoczne okienko od razu dopasowuje rozmiar.
pub fn set_items(items: Vec<Item>, hidden: usize) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.items = items;
        s.hidden = hidden;
    });
    if visible() {
        place(false);
    }
}

/// Pokazuje okienko przy kursorze, przy pasku zadań.
pub fn show() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.first = 0;
        s.hover = None;
    });
    place(true);
    unsafe {
        ShowWindow(window(), SW_SHOW);
        SetForegroundWindow(window());
        SetFocus(window());
    }
}

/// `at_cursor` = nowe miejsce; inaczej dolna krawędź zostaje tam, gdzie była.
fn place(at_cursor: bool) {
    let hwnd = window();
    unsafe {
        let mut area: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut RECT as *mut _, 0);
        let mut old: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut old);
        let room = (area.bottom - area.top - scale(HEADER + FOOTER + 24)) / scale(ROW);
        let rows = STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.visible = s.items.len().min(room.max(1) as usize);
            s.first = s.first.min(s.items.len() - s.visible);
            s.visible.max(1) as i32
        });
        let (w, h) = (scale(WIDTH), scale(HEADER + FOOTER) + rows * scale(ROW) + 2);
        let (x, y) = if at_cursor {
            let mut point = POINT { x: 0, y: 0 };
            GetCursorPos(&mut point);
            let x = (point.x - w / 2)
                .min(area.right - w - scale(8))
                .max(area.left + scale(8));
            // Pasek zadań może być u góry.
            let y = if point.y < (area.top + area.bottom) / 2 {
                area.top + scale(8)
            } else {
                area.bottom - h - scale(8)
            };
            (x, y)
        } else if old.top > (area.top + area.bottom) / 2 || old.bottom >= area.bottom - scale(16) {
            (old.left, old.bottom - h)
        } else {
            (old.left, old.top)
        };
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        InvalidateRect(hwnd, std::ptr::null(), 0);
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

/// Klikalne obszary — te same dla rysowania i myszy.
fn areas(state: &State, client: RECT) -> Vec<(RECT, Hit)> {
    let w = client.right;
    let mut out = vec![
        (
            rect(w - scale(30), scale(3), w - scale(4), scale(29)),
            Hit::Close,
        ),
        (
            rect(w - scale(58), scale(3), w - scale(32), scale(29)),
            Hit::Window,
        ),
    ];
    for slot in 0..state.visible {
        let top = scale(HEADER) + slot as i32 * scale(ROW);
        out.push((
            rect(scale(4), top, w - scale(4), top + scale(ROW)),
            Hit::Row(state.first + slot),
        ));
    }
    let top = client.bottom - scale(FOOTER);
    let bottom = client.bottom - scale(2);
    out.push((rect(scale(6), top, scale(36), bottom), Hit::Refresh));
    if state.items.len() > 1 {
        out.push((rect(scale(40), top, scale(160), bottom), Hit::EjectAll));
    }
    if state.hidden > 0 {
        out.push((rect(w - scale(140), top, w - scale(6), bottom), Hit::Hidden));
    }
    out
}

fn hit_at(lp: LPARAM) -> Option<Hit> {
    let point = POINT {
        x: (lp & 0xffff) as i16 as i32,
        y: ((lp >> 16) & 0xffff) as i16 as i32,
    };
    let mut client: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(window(), &mut client) };
    STATE.with(|s| {
        areas(&s.borrow(), client)
            .into_iter()
            .find(|(r, _)| unsafe { PtInRect(r, point) != 0 })
            .map(|(_, hit)| hit)
    })
}

fn act(hit: Hit) {
    // Zwykła kopia wskaźnika: w trakcie polecenia nie trzymamy żadnej pożyczki.
    if let Some(action) = ACTION.with(Cell::get) {
        action(window(), hit);
    }
}

fn hover(hit: Option<Hit>) {
    let changed = STATE.with(|s| {
        let mut s = s.borrow_mut();
        std::mem::replace(&mut s.hover, hit) != hit
    });
    if changed {
        unsafe { InvalidateRect(window(), std::ptr::null(), 0) };
    }
}

/// Strzałki przesuwają zaznaczenie po urządzeniach.
fn step(down: bool) {
    let next = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let count = s.items.len();
        if count == 0 {
            return None;
        }
        let row = match s.hover {
            Some(Hit::Row(i)) if down => (i + 1).min(count - 1),
            Some(Hit::Row(i)) => i.saturating_sub(1),
            _ => 0,
        };
        if row < s.first {
            s.first = row;
        } else if row >= s.first + s.visible {
            s.first = row + 1 - s.visible;
        }
        Some(Hit::Row(row))
    });
    hover(next);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
            hover(hit_at(lp));
            0
        }
        WM_MOUSELEAVE_ => {
            if !MENU.with(Cell::get) {
                hover(None);
            }
            0
        }
        WM_LBUTTONUP => {
            if let Some(hit) = hit_at(lp) {
                act(hit);
            }
            0
        }
        WM_RBUTTONUP => {
            if let Some(Hit::Row(i)) = hit_at(lp) {
                act(Hit::Menu(i));
            }
            0
        }
        WM_MOUSEWHEEL => {
            let up = ((wp >> 16) & 0xffff) as i16 > 0;
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                let last = s.items.len().saturating_sub(s.visible);
                s.first = if up {
                    s.first.saturating_sub(1)
                } else {
                    (s.first + 1).min(last)
                };
            });
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_KEYDOWN => {
            match wp as u16 {
                VK_ESCAPE => hide(),
                VK_UP => step(false),
                VK_DOWN => step(true),
                VK_RETURN => {
                    if let Some(hit @ Hit::Row(_)) = STATE.with(|s| s.borrow().hover) {
                        act(hit);
                    }
                }
                _ => {}
            }
            0
        }
        // Kliknięcie obok zamyka okienko, jak menu.
        WM_ACTIVATE => {
            if (wp & 0xffff) == 0 && !MENU.with(Cell::get) {
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn fill(dc: HDC, rc: &RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, rc, brush);
        DeleteObject(brush);
    }
}

fn text(dc: HDC, value: &str, mut rc: RECT, color: COLORREF, bold: bool, flags: u32) {
    unsafe {
        let font = ui_font(bold);
        let old = SelectObject(dc, font);
        SetTextColor(dc, color);
        let mut w = wide(value);
        DrawTextW(
            dc,
            w.as_mut_ptr(),
            -1,
            &mut rc,
            DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER | flags,
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Close,
    Gear,
    Refresh,
    Eject,
}

/// Małe znaki rysujemy sami — nie każda czcionka ma ⚙ ✕ ↻ ⏏.
fn glyph(dc: HDC, area: RECT, kind: Glyph, color: COLORREF) {
    let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
    let s = |v: i32| scale(v);
    unsafe {
        let pen = CreatePen(PS_SOLID, s(2).max(2), color);
        let brush = CreateSolidBrush(color);
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let line = |x1: i32, y1: i32, x2: i32, y2: i32| {
            MoveToEx(dc, x1, y1, std::ptr::null_mut());
            LineTo(dc, x2, y2);
        };
        match kind {
            Glyph::Close => {
                line(x - s(4), y - s(4), x + s(5), y + s(5));
                line(x + s(4), y - s(4), x - s(5), y + s(5));
            }
            Glyph::Gear => {
                Ellipse(dc, x - s(4), y - s(4), x + s(5), y + s(5));
                for (dx, dy) in [(0, 7), (7, 0), (5, 5), (5, -5)] {
                    for sign in [-1, 1] {
                        let (ex, ey) = (s(dx) * sign, s(dy) * sign);
                        line(x + ex * 2 / 3, y + ey * 2 / 3, x + ex, y + ey);
                    }
                }
            }
            Glyph::Refresh => {
                // Łuk przeciwnie do zegara od prawej do góry, z grotem na końcu.
                Arc(
                    dc,
                    x - s(6),
                    y - s(6),
                    x + s(7),
                    y + s(7),
                    x,
                    y - s(9),
                    x + s(9),
                    y,
                );
                SelectObject(dc, brush);
                let head = [
                    POINT {
                        x: x + s(6),
                        y: y - s(4),
                    },
                    POINT {
                        x: x + s(9),
                        y: y + s(1),
                    },
                    POINT {
                        x: x + s(3),
                        y: y + s(1),
                    },
                ];
                Polygon(dc, head.as_ptr(), 3);
            }
            Glyph::Eject => {
                SelectObject(dc, brush);
                let triangle = [
                    POINT { x, y: y - s(6) },
                    POINT {
                        x: x + s(6),
                        y: y + s(1),
                    },
                    POINT {
                        x: x - s(6),
                        y: y + s(1),
                    },
                ];
                Polygon(dc, triangle.as_ptr(), 3);
                line(x - s(6), y + s(5), x + s(6), y + s(5));
            }
        }
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(pen);
        DeleteObject(brush);
    }
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut client: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut client);
        // Rysujemy do bufora, żeby podświetlanie nie migało.
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, client.right, client.bottom);
        let old = SelectObject(dc, bitmap);
        STATE.with(|s| draw(dc, client, &s.borrow()));
        BitBlt(screen, 0, 0, client.right, client.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        EndPaint(hwnd, &ps);
    }
}

fn draw(dc: HDC, client: RECT, state: &State) {
    let p = view::palette();
    let (w, h) = (client.right, client.bottom);
    unsafe { SetBkMode(dc, TRANSPARENT as i32) };
    fill(dc, &client, p.border);
    fill(dc, &rect(1, 1, w - 1, h - 1), p.surface);

    text(
        dc,
        "Ejectra",
        rect(scale(12), 0, w - scale(64), scale(HEADER)),
        p.text,
        true,
        DT_LEFT,
    );
    fill(
        dc,
        &rect(scale(8), scale(HEADER) - 1, w - scale(8), scale(HEADER)),
        p.border,
    );

    for (area, hit) in areas(state, client) {
        let hot = state.hover == Some(hit);
        if hot {
            fill(dc, &area, p.selected);
        }
        match hit {
            Hit::Close => glyph(dc, area, Glyph::Close, p.muted),
            Hit::Window => glyph(dc, area, Glyph::Gear, p.muted),
            Hit::Refresh => glyph(dc, area, Glyph::Refresh, p.muted),
            Hit::EjectAll => text(dc, "Odłącz wszystkie", area, p.muted, false, DT_CENTER),
            Hit::Hidden => {
                let label = if state.show_hidden {
                    format!("Schowaj ukryte ({})", state.hidden)
                } else {
                    format!("Ukryte: {}", state.hidden)
                };
                text(dc, &label, area, p.amber, false, DT_RIGHT);
            }
            Hit::Row(i) => {
                if let Some(item) = state.items.get(i) {
                    row(dc, area, item, hot);
                }
            }
            Hit::Menu(_) => {}
        }
    }
    if state.items.is_empty() {
        text(
            dc,
            "Brak urządzeń do odłączenia",
            rect(0, scale(HEADER), w, scale(HEADER + ROW)),
            p.muted,
            false,
            DT_CENTER,
        );
    }
    fill(
        dc,
        &rect(
            scale(8),
            h - scale(FOOTER) - 1,
            w - scale(8),
            h - scale(FOOTER),
        ),
        p.border,
    );
}

fn row(dc: HDC, area: RECT, item: &Item, hot: bool) {
    let p = view::palette();
    let (top, right) = (area.top, area.right - scale(8));
    unsafe {
        DrawIconEx(
            dc,
            scale(12),
            top + scale(11),
            item.icon,
            scale(32),
            scale(32),
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        );
    }
    let left = scale(54);
    text(
        dc,
        &item.title,
        rect(left, top + scale(4), right - scale(22), top + scale(22)),
        p.text,
        false,
        DT_LEFT,
    );
    text(
        dc,
        &item.volumes,
        rect(left, top + scale(22), right - scale(76), top + scale(40)),
        p.text,
        true,
        DT_LEFT,
    );
    match item.status {
        Some((label, tone)) => {
            let color = match tone {
                Tone::Safe => p.green,
                Tone::Busy => p.amber,
                _ => p.muted,
            };
            let area = rect(right - scale(110), top + scale(22), right, top + scale(40));
            text(dc, label, area, color, true, DT_RIGHT);
        }
        None => {
            let area = rect(right - scale(74), top + scale(22), right, top + scale(40));
            text(dc, &item.size, area, p.muted, false, DT_RIGHT);
        }
    }
    // Znak „wysuń” pokazuje, co zrobi kliknięcie.
    if hot && item.status.is_none() {
        let area = rect(right - scale(20), top + scale(4), right, top + scale(22));
        glyph(dc, area, Glyph::Eject, p.accent);
    }
    if let Some(used) = item.used {
        let bar = rect(left, top + scale(43), left + scale(150), top + scale(48));
        fill(dc, &bar, p.border);
        let filled = (scale(150) as f32 * used.clamp(0.0, 1.0)) as i32;
        let color = if used > 0.9 { p.amber } else { p.green };
        fill(
            dc,
            &rect(bar.left, bar.top, bar.left + filled, bar.bottom),
            color,
        );
    }
}
