//! Paint only the popup owned by the tray icon. Windows still handles layout,
//! accessibility, keyboard navigation, activation and cancellation.
use std::{cell::RefCell, mem::size_of, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{
            DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_GRAYED, ODS_SELECTED, ODT_MENU,
        },
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI, SystemParametersInfoForDpi},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SUBCLASS: usize = 0x4c554d41;
const ITEM: usize = 0x4c550000;

fn shade(palette: &str) -> u8 {
    // Match the native menu surface (27) and the background brightness scale.
    match palette {
        "black" => 19,
        "silver" => 32,
        _ => 27,
    }
}

fn gray(level: u8) -> u32 {
    u32::from(level) * 0x010101
}

/// # Safety
/// Called on the icon owner thread with its live, dedicated window handle.
pub(crate) unsafe fn attach(hwnd: HWND, palette: &str) {
    // Updating the same subclass changes the next popup, with no global theme flags.
    unsafe { SetWindowSubclass(hwnd, Some(popup_proc), SUBCLASS, shade(palette) as usize) };
}

struct Row {
    text: Vec<u16>,
    original: MENUITEMINFOW,
}

struct Popup {
    menu: HMENU,
    previous: MENUINFO,
    brush: HBRUSH,
    font: HFONT,
    level: u8,
    dpi: i32,
    rows: Vec<Row>,
}

thread_local! {
    // One flat menu per tray thread. Item data is an index, never a pointer.
    static OPEN: RefCell<Option<Popup>> = const { RefCell::new(None) };
}

unsafe fn high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: SPI_GETHIGHCONTRAST fills the structure of the specified size.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            ptr::from_mut(&mut hc).cast(),
            0,
        ) == 0
            || hc.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

unsafe fn menu_dpi(hwnd: HWND) -> i32 {
    // The icon may be on a different monitor than the playback window.
    unsafe {
        let mut point = POINT::default();
        let (mut x, mut y) = (0, 0);
        if GetCursorPos(&mut point) != 0
            && GetDpiForMonitor(
                MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST),
                MDT_EFFECTIVE_DPI,
                &mut x,
                &mut y,
            ) == 0
            && x > 0
        {
            x as i32
        } else {
            GetDpiForWindow(hwnd).max(96) as i32
        }
    }
}

impl Popup {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    /// The HMENU is supplied by Windows between INITMENUPOPUP and UNINITMENUPOPUP.
    unsafe fn begin(hwnd: HWND, menu: HMENU, level: u8) -> Option<Self> {
        unsafe {
            if high_contrast() {
                return None;
            }
            let count = GetMenuItemCount(menu);
            let mut previous = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND,
                ..Default::default()
            };
            if !(1..=16).contains(&count) || GetMenuInfo(menu, &mut previous) == 0 {
                return None;
            }
            let dpi = menu_dpi(hwnd);
            let mut metrics = NONCLIENTMETRICSW {
                cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
                ..Default::default()
            };
            if SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                ptr::from_mut(&mut metrics).cast(),
                0,
                dpi as u32,
            ) == 0
            {
                return None;
            }
            let mut view = Self {
                menu,
                previous,
                level,
                dpi,
                font: CreateFontIndirectW(&metrics.lfMenuFont),
                brush: CreateSolidBrush(gray(level)),
                rows: Vec::with_capacity(count as usize),
            };
            if view.brush.is_null() || view.font.is_null() {
                return None;
            }
            // Keep the command IDs and the original strings in the menu.
            // Roll back partial changes on failure via Drop.
            for i in 0..count as u32 {
                let mut text = [0u16; 256];
                let mut info = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE | MIIM_DATA | MIIM_STRING,
                    dwTypeData: text.as_mut_ptr(),
                    cch: text.len() as u32,
                    ..Default::default()
                };
                if GetMenuItemInfoW(menu, i, 1, &mut info) == 0 || info.fType & MFT_OWNERDRAW != 0 {
                    return None;
                }
                let len = (info.cch as usize).min(text.len());
                info.fMask = MIIM_FTYPE | MIIM_DATA;
                info.dwTypeData = ptr::null_mut();
                let styled = MENUITEMINFOW {
                    fType: info.fType | MFT_OWNERDRAW,
                    dwItemData: ITEM + i as usize,
                    ..info
                };
                if SetMenuItemInfoW(menu, i, 1, &styled) == 0 {
                    return None;
                }
                view.rows.push(Row {
                    text: text[..len].to_vec(),
                    original: info,
                });
            }
            if SetMenuInfo(
                menu,
                &MENUINFO {
                    hbrBack: view.brush,
                    ..previous
                },
            ) == 0
            {
                return None;
            }
            Some(view)
        }
    }

    unsafe fn measure(&self, m: &mut MEASUREITEMSTRUCT) -> bool {
        let Some(row) = self.rows.get(m.itemData.wrapping_sub(ITEM)) else {
            return false;
        };
        if row.original.fType & MFT_SEPARATOR != 0 {
            m.itemWidth = 1;
            m.itemHeight = self.px(9) as u32;
            return true;
        }
        // SAFETY: the screen DC is released here, with its previous font restored.
        unsafe {
            let dc = GetDC(ptr::null_mut());
            if dc.is_null() {
                return false;
            }
            let old = SelectObject(dc, self.font);
            let mut size = SIZE::default();
            GetTextExtentPoint32W(dc, row.text.as_ptr(), row.text.len() as i32, &mut size);
            SelectObject(dc, old);
            ReleaseDC(ptr::null_mut(), dc);
            m.itemWidth = (size.cx + self.px(24)).clamp(self.px(186), self.px(390)) as u32;
            m.itemHeight = (size.cy + self.px(10)).max(self.px(28)) as u32;
        }
        true
    }

    unsafe fn draw(&self, d: &DRAWITEMSTRUCT) -> bool {
        let Some(row) = self.rows.get(d.itemData.wrapping_sub(ITEM)) else {
            return false;
        };
        if d.hwndItem != self.menu {
            return false;
        }
        let dc = d.hDC;
        let mut r = d.rcItem;
        let disabled = d.itemState & (ODS_GRAYED | ODS_DISABLED) != 0;
        // SAFETY: Windows lends the DC only during WM_DRAWITEM. Restore all
        // selected objects and colours before returning it to the menu loop.
        unsafe {
            let saved = SaveDC(dc);
            if saved == 0 {
                return false;
            }
            FillRect(dc, &r, self.brush);
            if row.original.fType & MFT_SEPARATOR != 0 {
                r.top = (r.top + r.bottom) / 2;
                r.bottom = r.top + self.px(1);
                r.left += self.px(10);
                r.right -= self.px(10);
                SetDCBrushColor(dc, gray(self.level + 35));
                FillRect(dc, &r, GetStockObject(DC_BRUSH));
            } else {
                if !disabled && d.itemState & ODS_SELECTED != 0 {
                    let pad = self.px(4);
                    SelectObject(dc, GetStockObject(NULL_PEN));
                    SelectObject(dc, GetStockObject(DC_BRUSH));
                    SetDCBrushColor(dc, gray(self.level + 40));
                    RoundRect(
                        dc,
                        r.left + pad,
                        r.top,
                        r.right - pad,
                        r.bottom,
                        self.px(13),
                        self.px(13),
                    );
                }
                r.left += self.px(14);
                r.right -= self.px(14);
                SelectObject(dc, self.font);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, gray(if disabled { 172 } else { 246 }));
                DrawTextW(
                    dc,
                    row.text.as_ptr(),
                    row.text.len() as i32,
                    &mut r,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_HIDEPREFIX,
                );
            }
            RestoreDC(dc, saved);
        }
        true
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: the menu remains owned by tray-icon. Remove references to
        // our resources before releasing the GDI objects.
        unsafe {
            if IsMenu(self.menu) != 0 {
                for (i, row) in self.rows.iter().enumerate() {
                    SetMenuItemInfoW(self.menu, i as u32, 1, &row.original);
                }
                SetMenuInfo(self.menu, &self.previous);
            }
            DeleteObject(self.font);
            DeleteObject(self.brush);
        }
    }
}

unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    level: usize,
) -> LRESULT {
    // SAFETY: only installed on the hidden tray owner. The WM_* contracts
    // provide the popup handle or the draw/measure structure for this call.
    unsafe {
        match message {
            WM_INITMENUPOPUP if (lp as usize >> 16) == 0 => {
                let menu = wp as HMENU;
                // Do not keep a RefCell borrow while calling the window manager.
                if OPEN.with_borrow(Option::is_none) {
                    OPEN.set(Popup::begin(hwnd, menu, level as u8));
                }
            }
            WM_UNINITMENUPOPUP => {
                if OPEN.with_borrow(|p| p.as_ref().is_some_and(|p| p.menu == wp as HMENU)) {
                    OPEN.take();
                }
            }
            WM_MEASUREITEM if wp == 0 && lp != 0 => {
                let m = &mut *(lp as *mut MEASUREITEMSTRUCT);
                if m.CtlType == ODT_MENU
                    && OPEN.with_borrow(|p| p.as_ref().is_some_and(|p| p.measure(m)))
                {
                    return 1;
                }
            }
            WM_DRAWITEM if wp == 0 && lp != 0 => {
                let d = &*(lp as *const DRAWITEMSTRUCT);
                if d.CtlType == ODT_MENU
                    && OPEN.with_borrow(|p| p.as_ref().is_some_and(|p| p.draw(d)))
                {
                    return 1;
                }
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(popup_proc), id);
                OPEN.take();
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::menu::{ContextMenu, Menu, MenuItem, PredefinedMenuItem};

    #[test]
    fn colours_follow_the_player_and_unknown_values_use_graphite() {
        assert_eq!(gray(shade("black")), 0x131313);
        assert_eq!(gray(shade("graphite")), 0x1b1b1b);
        assert_eq!(gray(shade("silver")), 0x202020);
        assert_eq!(shade(""), shade("graphite"));
    }

    #[test]
    fn repeated_popup_preserves_commands_text_separators_and_item_data() {
        let menu = Menu::new();
        menu.append(&MenuItem::with_id("status", "Paused · X && Y", false, None))
            .unwrap();
        menu.append(&PredefinedMenuItem::separator()).unwrap();
        menu.append(&MenuItem::with_id("open", "Открыть Luma", true, None))
            .unwrap();
        let handle = menu.hpopupmenu() as HMENU;
        // SAFETY: this test owns a real menu on the current thread. It is
        // never displayed and remains alive until each view has been dropped.
        unsafe {
            let snapshot = || {
                (0..3)
                    .map(|i| {
                        let mut buf = [0u16; 128];
                        let mut info = MENUITEMINFOW {
                            cbSize: size_of::<MENUITEMINFOW>() as u32,
                            fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_DATA | MIIM_STRING,
                            dwTypeData: buf.as_mut_ptr(),
                            cch: buf.len() as u32,
                            ..Default::default()
                        };
                        assert_ne!(GetMenuItemInfoW(handle, i, 1, &mut info), 0);
                        (info.wID, info.fType, info.fState, info.dwItemData, buf)
                    })
                    .collect::<Vec<_>>()
            };
            let original = snapshot();
            for palette in ["black", "graphite", "silver", "black"] {
                let view = Popup::begin(ptr::null_mut(), handle, shade(palette));
                if high_contrast() {
                    assert!(view.is_none());
                } else {
                    let view = view.unwrap();
                    let styled = snapshot();
                    assert_eq!(styled[2].0, original[2].0);
                    assert_eq!(styled[0].2, original[0].2);
                    assert_ne!(styled[1].1 & MFT_SEPARATOR, 0);
                    assert!(styled.iter().all(|row| row.1 & MFT_OWNERDRAW != 0));
                    assert_eq!(String::from_utf16_lossy(&view.rows[2].text), "Открыть Luma");
                }
                assert_eq!(snapshot(), original);
            }
        }
    }
}
