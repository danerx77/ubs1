//! Menu „Bezpiecznie odłącz” przy zasobniku: własnoręcznie rysowane pozycje
//! (ikona napędu, pogrubiona nazwa, pod spodem litera i pojemność).

use std::cell::RefCell;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::SHSTOCKICONID;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::util::*;

pub struct Row {
    pub title: String,
    pub detail: String,
    pub icon: SHSTOCKICONID,
}

thread_local! {
    static ROWS: RefCell<Vec<Row>> = const { RefCell::new(Vec::new()) };
}

pub fn clear() {
    ROWS.with(|r| r.borrow_mut().clear());
}

/// Dodaje do menu pozycję urządzenia.
pub fn append(menu: HMENU, command: usize, row: Row) {
    let index = ROWS.with(|r| {
        let mut rows = r.borrow_mut();
        rows.push(row);
        rows.len() - 1
    });
    unsafe { AppendMenuW(menu, MF_OWNERDRAW, command, index as *const u16) };
}

pub fn text(menu: HMENU, command: usize, label: &str) {
    unsafe { AppendMenuW(menu, MF_STRING, command, wide(label).as_ptr()) };
}

pub fn disabled(menu: HMENU, label: &str) {
    unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, wide(label).as_ptr()) };
}

pub fn separator(menu: HMENU) {
    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) };
}

fn text_width(dc: HDC, font: HFONT, text: &str) -> i32 {
    unsafe {
        let old = SelectObject(dc, font);
        let w = wide(text);
        let mut size = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32 - 1, &mut size);
        SelectObject(dc, old);
        size.cx
    }
}

pub fn measure(item: &mut MEASUREITEMSTRUCT) {
    ROWS.with(|r| {
        let rows = r.borrow();
        let Some(row) = rows.get(item.itemData) else {
            return;
        };
        let (normal, bold) = (ui_font(false), ui_font(true));
        unsafe {
            let dc = GetDC(std::ptr::null_mut());
            let width = text_width(dc, bold, &row.title).max(text_width(dc, normal, &row.detail));
            ReleaseDC(std::ptr::null_mut(), dc);
            DeleteObject(normal);
            DeleteObject(bold);
            item.itemWidth = (width + scale(62)).max(scale(250)) as u32;
            item.itemHeight = scale(46) as u32;
        }
    });
}

pub fn draw(item: &DRAWITEMSTRUCT) {
    ROWS.with(|r| {
        let rows = r.borrow();
        let Some(row) = rows.get(item.itemData) else {
            return;
        };
        let selected = item.itemState & ODS_SELECTED != 0;
        let dc = item.hDC;
        let rc = item.rcItem;
        unsafe {
            let (background, title, detail) = if selected {
                (COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HIGHLIGHTTEXT)
            } else {
                (COLOR_MENU, COLOR_MENUTEXT, COLOR_GRAYTEXT)
            };
            FillRect(dc, &rc, GetSysColorBrush(background));
            let icon = stock_icon(row.icon, false);
            DrawIconEx(
                dc,
                rc.left + scale(10),
                rc.top + scale(7),
                icon,
                scale(32),
                scale(32),
                0,
                std::ptr::null_mut(),
                DI_NORMAL,
            );
            DestroyIcon(icon);
            SetBkMode(dc, TRANSPARENT as i32);
            for (line, bold, color, top) in [
                (&row.title, true, title, 5),
                (&row.detail, false, detail, 24),
            ] {
                let font = ui_font(bold);
                let old = SelectObject(dc, font);
                SetTextColor(dc, GetSysColor(color));
                let mut area = RECT {
                    left: rc.left + scale(52),
                    top: rc.top + scale(top),
                    right: rc.right - scale(8),
                    bottom: rc.bottom,
                };
                let mut w = wide(line);
                DrawTextW(
                    dc,
                    w.as_mut_ptr(),
                    -1,
                    &mut area,
                    DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(dc, old);
                DeleteObject(font);
            }
        }
    });
}
