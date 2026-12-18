use crate::{
    render::{Canvas, Graphics, PopupCanvas, area},
    toolbar::{ACTIVE, HOVER, INK, MINT, PANEL, SUBTLE, SURFACE, TEXT},
};
use std::cell::RefCell;
use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{Dwm::*, Gdi::*},
    UI::{
        Controls::{BST_CHECKED, HKM_GETHOTKEY, HKM_SETHOTKEY, WM_MOUSELEAVE},
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const CORAL: u32 = 0xff838b;
thread_local! {
    static PAINTER:RefCell<Option<PopupCanvas>>=const {RefCell::new(None)};
}

fn color(rgb: u32) -> COLORREF {
    COLORREF(rgb.swap_bytes() >> 8)
}

pub fn handle(h: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> Option<isize> {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                let dark = 1u32;
                let _ = DwmSetWindowAttribute(
                    h,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&dark as *const u32).cast(),
                    4,
                );
                for (attr, value) in [
                    (DWMWA_CAPTION_COLOR, PANEL),
                    (DWMWA_TEXT_COLOR, TEXT),
                    (DWMWA_BORDER_COLOR, HOVER),
                ] {
                    let rgb = color(value);
                    let _ = DwmSetWindowAttribute(h, attr, (&rgb as *const COLORREF).cast(), 4);
                }
                if PAINTER.with(|p| {
                    *p.borrow_mut() = PopupCanvas::new().ok();
                    p.borrow().is_some()
                }) {
                    for id in [
                        1, 2, 1300, 1301, 1302, 1303, 1304, 1305, 1306, 1307, 1310, 1311, 1320,
                        1321, 1322, 1200, 1340, 1341,
                    ]
                    .into_iter()
                    .chain(1100..=1107)
                    .chain(1400..=1407)
                    {
                        if let Ok(child) = GetDlgItem(Some(h), id) {
                            if id == 1302
                                && let Ok(button) = GetDlgItem(Some(h), 1300)
                            {
                                let mut r = RECT::default();
                                if GetClientRect(button, &mut r).is_ok() {
                                    SendMessageW(
                                        child,
                                        CB_SETITEMHEIGHT,
                                        Some(WPARAM(usize::MAX)),
                                        Some(LPARAM((r.bottom - 6).max(1) as isize)),
                                    );
                                }
                            }
                            let _ = SetWindowSubclass(child, Some(control), id as usize, 0);
                        }
                    }
                }
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
                let dc = HDC(wp.0 as *mut _);
                let fill = color(if msg == WM_CTLCOLORLISTBOX {
                    SURFACE
                } else {
                    PANEL
                });
                SetTextColor(dc, color(TEXT));
                SetBkColor(dc, fill);
                SetDCBrushColor(dc, fill);
                return Some(GetStockObject(DC_BRUSH).0 as isize);
            }
            WM_NCDESTROY => {
                PAINTER.with(|p| p.borrow_mut().take());
            }
            _ => {}
        }
    }
    None
}

// 원래 컨트롤이 키보드·접근성·클릭과 체크 상태를 계속 관리한다.
unsafe extern "system" fn control(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT | WM_PRINTCLIENT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT {
                    BeginPaint(h, &mut ps)
                } else {
                    HDC(wp.0 as *mut _)
                };
                if !dc.is_invalid() && !paint(h, dc, id) {
                    DefSubclassProc(
                        h,
                        WM_PRINTCLIENT,
                        WPARAM(dc.0 as usize),
                        LPARAM(PRF_CLIENT as isize),
                    );
                }
                if msg == WM_PAINT {
                    let _ = EndPaint(h, &ps);
                }
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    ..Default::default()
                };
                let _ = TrackMouseEvent(&mut track);
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(h, Some(control), id);
            }
            _ => {}
        }
        let result = DefSubclassProc(h, msg, wp, lp);
        if matches!(
            msg,
            WM_MOUSEMOVE
                | WM_MOUSELEAVE
                | WM_SETFOCUS
                | WM_KILLFOCUS
                | WM_ENABLE
                | WM_SETTEXT
                | BM_SETCHECK
                | BM_SETSTATE
                | CB_SETCURSEL
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_KEYUP
                | WM_KEYDOWN
                | WM_SYSKEYUP
                | WM_SYSKEYDOWN
                | HKM_SETHOTKEY
        ) {
            let _ = InvalidateRect(Some(h), None, false);
        }
        result
    }
}

fn paint(h: HWND, dc: HDC, id: usize) -> bool {
    unsafe {
        let mut r = RECT::default();
        if GetClientRect(h, &mut r).is_err() || r.right <= 0 || r.bottom <= 0 {
            return false;
        }
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.;
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(h, &mut buf) as usize;
        let text = if (1100..=1107).contains(&id) {
            let value = SendMessageW(h, HKM_GETHOTKEY, None, None).0 as u16;
            let key = value & 0xff;
            if key == 0 {
                String::new()
            } else if crate::shortcuts::allowed_key(key) {
                crate::shortcuts::format_hotkey(value)
            } else {
                "지원하지 않는 키".into()
            }
        } else {
            String::from_utf16_lossy(&buf[..n])
        };
        let mut pt = POINT::default();
        let hot = GetCursorPos(&mut pt).is_ok() && WindowFromPoint(pt) == h;
        let enabled = IsWindowEnabled(h).as_bool();
        let focus = GetFocus() == h;
        let state = if matches!(id, 1 | 2 | 1200 | 1300 | 1301 | 1303..=1307 | 1311) {
            SendMessageW(h, BM_GETSTATE, None, None).0 as u32
        } else {
            0
        };
        let style = Style {
            id,
            text: &text,
            focus,
            hot,
            enabled,
            checked: state & BST_CHECKED.0 != 0,
            pressed: state & BST_PUSHED != 0,
        };
        PAINTER.with(|p| {
            let Ok(p) = p.try_borrow() else { return false };
            p.as_ref().is_some_and(|target| {
                target
                    .paint(dc, &r, scale, |c, g| {
                        style.draw(c, g, r.right as f32 / scale, r.bottom as f32 / scale)
                    })
                    .is_ok()
            })
        })
    }
}

struct Style<'a> {
    id: usize,
    text: &'a str,
    focus: bool,
    hot: bool,
    enabled: bool,
    checked: bool,
    pressed: bool,
}

impl Style<'_> {
    fn hotkey(&self, c: &Canvas, g: &Graphics, w: f32, h: f32) {
        let field = area(1., 1., w - 2., h - 2.);
        let bg = if self.focus {
            ACTIVE
        } else if self.hot {
            HOVER
        } else {
            SURFACE
        };
        c.panel(field, 7., bg, 1.);
        if self.focus || self.hot {
            c.border(field, 7., if self.focus { MINT } else { SUBTLE }, 1.4);
        }
        if self.text.is_empty() {
            let (hint, color) = if self.focus {
                ("키를 누르세요", MINT)
            } else {
                ("미등록", SUBTLE)
            };
            return c.text(hint, field, &g.label, color);
        }
        if self.text == "지원하지 않는 키" {
            return c.text(self.text, field, &g.label, CORAL);
        }

        // 가장 긴 수정 키 조합도 입력란 안에 들어가도록 키캡의 폭을 맞춘다.
        let count = self.text.split('+').count() as f32;
        let gap = 16.;
        let width = ((w - 14. - gap * (count - 1.)) / count).min(54.);
        let mut x = (w - count * width - (count - 1.) * gap) / 2.;
        for (index, key) in self.text.split('+').enumerate() {
            if index > 0 {
                c.text("+", area(x - gap, 0., gap, h), &g.small, SUBTLE);
            }
            let cap = area(x, 5., width, h - 10.);
            c.panel(cap, 4., if self.focus { MINT } else { 0x39485d }, 1.);
            c.text(key, cap, &g.label, if self.focus { INK } else { TEXT });
            x += width + gap;
        }
    }

    fn tool_label(&self, c: &Canvas, g: &Graphics, w: f32, h: f32) {
        let x = 18.;
        let y = h / 2.;
        let line = |a, b| c.line(a, b, MINT, 1.6);
        match self.id {
            1400 => {
                for dx in [-1., 1.] {
                    for dy in [-1., 1.] {
                        let corner = (x + dx * 8., y + dy * 7.);
                        line(corner, (x + dx * 3., corner.1));
                        line(corner, (corner.0, y + dy * 2.));
                    }
                }
            }
            1401 => c.border(area(x - 8., y - 6., 16., 12.), 1., MINT, 1.6),
            1402 => {
                line((x - 7., y - 7.), (x + 7., y - 7.));
                line((x, y - 7.), (x, y + 7.));
                line((x - 4., y + 7.), (x + 4., y + 7.));
            }
            1403 => {
                c.dot(x, y, 8., MINT);
                c.dot(x, y, 6.3, PANEL);
            }
            1404 => {
                let tip = (x + 7., y - 7.);
                line((x - 7., y + 7.), tip);
                line((x - 2., y - 7.), tip);
                line((x + 7., y + 2.), tip);
            }
            1405 => {
                line((x - 9., y + 5.), (x - 3., y - 6.));
                line((x - 3., y - 6.), (x + 2., y + 5.));
                line((x + 2., y + 5.), (x + 9., y - 5.));
            }
            _ => {
                c.border(area(x - 8., y - 8., 11., 12.), 2., MINT, 1.5);
                let front = area(x - 3., y - 4., 11., 12.);
                c.panel(front, 2., PANEL, 1.);
                c.border(front, 2., MINT, 1.5);
                if self.id == 1407 {
                    line((x, y + 2.), (x + 2., y + 4.));
                    line((x + 2., y + 4.), (x + 6., y));
                }
            }
        }
        c.text(self.text, area(34., 0., w - 34., h), &g.label, TEXT);
    }

    fn draw(&self, c: &Canvas, g: &Graphics, w: f32, h: f32) {
        let full = area(0., 0., w, h);
        let y = h / 2.;
        c.fill(full, PANEL, 1.);
        match self.id {
            1100..=1107 => return self.hotkey(c, g, w, h),
            1400..=1407 => return self.tool_label(c, g, w, h),
            1340 => return c.text(self.text, full, &g.heading, TEXT),
            1320 | 1341 => return c.text(self.text, full, &g.label, SUBTLE),
            1321 | 1322 => {
                c.panel(area(1., y - 6., 3., 12.), 1.5, MINT, 1.);
                c.text(self.text, area(8., 0., 66., h), &g.label, TEXT);
                c.fill(area(83., y, w - 84., 1.), HOVER, 1.);
                return;
            }
            1310 => {
                if let Some((status, sound)) = self.text.split_once('·') {
                    let recording = status.starts_with('●');
                    c.dot(13., y, 4., if recording { CORAL } else { MINT });
                    c.text(
                        status.trim_start_matches('●').trim(),
                        area(29., 0., w - 127., h),
                        &g.heading,
                        TEXT,
                    );
                    c.panel(area(w - 92., y - 12., 88., 24.), 12., SURFACE, 1.);
                    c.text(sound.trim(), area(w - 92., 0., 88., h), &g.small, SUBTLE);
                } else {
                    c.text(self.text, full, &g.label, MINT);
                }
                return;
            }
            _ => {}
        }
        let stop = self.id == 2 && self.text == "중지 및 저장";
        let primary = self.id == 1;
        let accent = if stop { CORAL } else { MINT };
        let (bg, fg) = if !self.enabled {
            (SURFACE, 0x758499)
        } else if primary || stop {
            (
                if self.pressed {
                    if stop { 0xe96a72 } else { 0x38c6ab }
                } else if self.hot {
                    if stop { 0xffa1a7 } else { 0x91f5df }
                } else {
                    accent
                },
                INK,
            )
        } else if self.checked {
            (ACTIVE, MINT)
        } else if self.pressed {
            (0x36495d, TEXT)
        } else if self.hot {
            (HOVER, TEXT)
        } else {
            (SURFACE, TEXT)
        };
        let card = area(1., 1., w - 2., h - 2.);
        c.panel(card, 8., bg, 1.);
        if self.focus || self.checked || self.hot {
            c.border(
                card,
                8.,
                if self.focus {
                    TEXT
                } else if self.checked {
                    MINT
                } else {
                    0x647487
                },
                if self.focus { 1.6 } else { 1. },
            );
        }
        match self.id {
            1300 | 1301 => {
                c.dot(17., y, 6.5, if self.checked { MINT } else { SUBTLE });
                c.dot(17., y, 4.8, bg);
                if self.checked {
                    c.dot(17., y, 3., MINT);
                }
                c.text(self.text, area(34., 0., w - 40., h), &g.heading, fg);
            }
            1302 => {
                c.text(self.text, area(4., 0., w - 29., h), &g.small, TEXT);
                c.line((w - 20., y - 2.), (w - 15., y + 3.), SUBTLE, 1.7);
                c.line((w - 15., y + 3.), (w - 10., y - 2.), SUBTLE, 1.7);
            }
            1304..=1307 => {
                let icon = if self.checked { MINT } else { SUBTLE };
                let line = |a, b| c.line(a, b, icon, 1.7);
                match self.id {
                    1304 => {
                        line((14., y - 8.), (29., y - 1.));
                        line((29., y - 1.), (22., y + 1.));
                        line((22., y + 1.), (19., y + 8.));
                        line((19., y + 8.), (14., y - 8.));
                        line((23., y + 2.), (28., y + 7.));
                    }
                    1305 => {
                        c.dot(21., y, 8., icon);
                        c.dot(21., y, 6.3, bg);
                        line((21., y - 4.), (21., y));
                        line((21., y), (24., y + 2.));
                    }
                    1306 => {
                        for (dx, len) in [(-7., 3.), (-3.5, 6.), (0., 4.), (3.5, 8.), (7., 3.)] {
                            line((21. + dx, y - len), (21. + dx, y + len));
                        }
                    }
                    _ => {
                        c.border(area(18., y - 9., 6., 11.), 3., icon, 1.6);
                        line((15., y - 2.), (15., y + 2.));
                        line((27., y - 2.), (27., y + 2.));
                        line((15., y + 2.), (18., y + 5.));
                        line((27., y + 2.), (24., y + 5.));
                        line((18., y + 5.), (24., y + 5.));
                        line((21., y + 5.), (21., y + 9.));
                    }
                }
                c.text(self.text, area(39., 0., w - 83., h), &g.heading, TEXT);
                c.panel(
                    area(w - 41., y - 8., 30., 16.),
                    8.,
                    if self.checked { MINT } else { 0x526075 },
                    1.,
                );
                c.dot(
                    if self.checked { w - 19. } else { w - 33. },
                    y,
                    5.7,
                    if self.checked { INK } else { TEXT },
                );
            }
            _ => {
                let x = w / 2.
                    - if stop {
                        46.
                    } else if self.text.starts_with("녹화") {
                        42.
                    } else if self.text == "재개" {
                        23.
                    } else {
                        35.
                    };
                if primary && self.text == "순간캡쳐" {
                    c.border(area(x - 8., y - 5., 16., 11.), 2., fg, 1.6);
                    c.panel(area(x - 4., y - 8., 8., 3.), 1., fg, 1.);
                    c.dot(x, y, 3.5, fg);
                    c.dot(x, y, 2., bg);
                } else if primary && self.text.starts_with("녹화") {
                    c.dot(x, y, 5.5, fg);
                } else if stop {
                    c.panel(area(x - 5., y - 5., 10., 10.), 2., fg, 1.);
                } else if self.id == 1311 {
                    if self.text == "재개" {
                        c.line((x - 3., y - 6.), (x + 5., y), fg, 2.);
                        c.line((x + 5., y), (x - 3., y + 6.), fg, 2.);
                        c.line((x - 3., y + 6.), (x - 3., y - 6.), fg, 2.);
                    } else {
                        for dx in [-4., 2.] {
                            c.panel(area(x + dx, y - 6., 3., 12.), 1., fg, 1.);
                        }
                    }
                } else {
                    return c.text(self.text, full, &g.label, fg);
                }
                c.text(self.text, area(18., 0., w - 18., h), &g.label, fg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{
        Win32::{System::LibraryLoader::GetModuleHandleW, UI::Controls::CheckDlgButton},
        core::{PCWSTR, w},
    };
    unsafe extern "system" fn dialog(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
        handle(h, msg, wp, lp).unwrap_or(0)
    }
    #[test]
    fn popup_buttons_render_without_desktop_capture() {
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            for id in [103usize, 104, 105] {
                let h = CreateDialogParamW(
                    Some(instance.into()),
                    PCWSTR(id as *const u16),
                    None,
                    Some(dialog),
                    LPARAM(0),
                )
                .unwrap();
                if id == 104 {
                    for n in [1300, 1304, 1305] {
                        CheckDlgButton(h, n, BST_CHECKED).unwrap();
                    }
                    SendDlgItemMessageW(
                        h,
                        1302,
                        CB_ADDSTRING,
                        WPARAM(0),
                        LPARAM(w!("모니터 1   3840 × 2160   (-3840, 0)").as_ptr() as isize),
                    );
                    SendDlgItemMessageW(h, 1302, CB_SETCURSEL, WPARAM(0), LPARAM(0));
                    SetDlgItemTextW(h, 1301, w!("선택 영역   1920 × 1080")).unwrap();
                }
                if id == 105 {
                    SetDlgItemTextW(h, 1310, w!("● 녹화 중  01:02:03  ·  소리+마이크")).unwrap();
                }
                let mut r = RECT::default();
                GetClientRect(h, &mut r).unwrap();
                let dc = CreateCompatibleDC(None);
                let mut bits = std::ptr::null_mut();
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: r.right,
                        biHeight: -r.bottom,
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let bmp =
                    CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                let prev = SelectObject(dc, bmp.into());
                SetDCBrushColor(dc, color(PANEL));
                FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
                let mut origin = POINT::default();
                let _ = ClientToScreen(h, &mut origin);
                let mut window = RECT::default();
                GetWindowRect(h, &mut window).unwrap();
                let _ = SetViewportOrgEx(dc, window.left - origin.x, window.top - origin.y, None);
                SendMessageW(
                    h,
                    WM_PRINT,
                    Some(WPARAM(dc.0 as usize)),
                    Some(LPARAM(
                        (PRF_CLIENT | PRF_CHILDREN | PRF_ERASEBKGND) as isize,
                    )),
                );
                let _ = SetViewportOrgEx(dc, 0, 0, None);
                let _ = GdiFlush();
                let pixels =
                    std::slice::from_raw_parts(bits.cast::<u32>(), (r.right * r.bottom) as usize);
                let accent = if id == 105 { CORAL } else { MINT };
                let count = pixels.iter().filter(|&&p| p & 0xffffff == accent).count();
                SelectObject(dc, prev);
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(dc);
                DestroyWindow(h).unwrap();
                assert!(count > 100, "{id} 창 강조 색상 픽셀 {count}");
            }
        }
    }
}
