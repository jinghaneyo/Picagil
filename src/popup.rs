use crate::{
    render::{Canvas, Graphics, PopupCanvas, area},
    toolbar::{ACTIVE, HOVER, INK, MINT, PANEL, SUBTLE, SURFACE, TEXT},
};
use picagil::{i18n, tr};
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        UI::{
            Controls::{
                BST_CHECKED, HKM_GETHOTKEY, HKM_SETHOTKEY, WM_MOUSELEAVE,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING},
};

const CORAL: u32 = 0xff838b;

/// `picagil.rc`의 한국어 문구와 영어, 일본어, 중국어(간체) 번역이다.
const DIALOG_TEXT: [[&str; 4]; 45] = [
    [
        "Picagil   ·   단축키 설정",
        "Picagil   ·   Shortcuts",
        "Picagil   ·   ショートカット設定",
        "Picagil   ·   快捷键设置",
    ],
    [
        "입력란을 선택하고 원하는 키를 누르세요.",
        "Select a field and press the keys you want.",
        "入力欄を選び、使いたいキーを押してください。",
        "请选择输入框，然后按下所需按键。",
    ],
    [
        "Ctrl · Shift · Alt  +  영문, 숫자 또는 F1~F12",
        "Ctrl · Shift · Alt  +  a letter, number or F1–F12",
        "Ctrl · Shift · Alt  +  英字、数字または F1~F12",
        "Ctrl · Shift · Alt  +  字母、数字或 F1~F12",
    ],
    ["도구 선택", "Tools", "ツール", "工具"],
    ["영역 선택", "Select area", "範囲選択", "选择区域"],
    ["사각형", "Rectangle", "四角形", "矩形"],
    ["글자", "Text", "文字", "文字"],
    ["타원", "Ellipse", "楕円", "椭圆"],
    ["화살표", "Arrow", "矢印", "箭头"],
    ["자유선", "Pen", "ペン", "画笔"],
    ["복사 동작", "Copying", "コピー", "复制操作"],
    ["복사", "Copy", "コピー", "复制"],
    [
        "복사 후 종료",
        "Copy & exit",
        "コピーして終了",
        "复制并退出",
    ],
    [
        "등록한 키는 Backspace로 해제할 수 있습니다.",
        "Press Backspace to clear a shortcut.",
        "登録したキーは Backspace で解除できます。",
        "按 Backspace 可清除已设置的按键。",
    ],
    [
        "기본값 복원",
        "Restore defaults",
        "既定値に戻す",
        "恢复默认值",
    ],
    ["취소", "Cancel", "キャンセル", "取消"],
    ["저장", "Save", "保存", "保存"],
    [
        "Picagil   ·   실화면",
        "Picagil   ·   Live",
        "Picagil   ·   ライブ画面",
        "Picagil   ·   实时画面",
    ],
    ["순간캡쳐", "Capture", "キャプチャ", "截取画面"],
    ["편집 복귀", "Back to edit", "編集に戻る", "返回编辑"],
    [
        "새로 캡처하면 이전 편집은 사라집니다.",
        "A new capture discards your current edits.",
        "新しくキャプチャすると以前の編集は消えます。",
        "重新截取后，之前的编辑将丢失。",
    ],
    [
        "Picagil   ·   화면 녹화",
        "Picagil   ·   Screen recording",
        "Picagil   ·   画面録画",
        "Picagil   ·   屏幕录制",
    ],
    ["녹화 범위", "Area", "録画範囲", "录制范围"],
    ["전체 화면", "Full screen", "全画面", "全屏"],
    ["선택 영역", "Selected area", "選択範囲", "所选区域"],
    ["영역 지정", "Choose area", "範囲を指定", "指定区域"],
    ["녹화 옵션", "Options", "録画設定", "录制选项"],
    ["마우스 포인터", "Mouse pointer", "ポインター", "鼠标指针"],
    ["3초 후 시작", "Start in 3 s", "3秒後に開始", "3 秒后开始"],
    ["시스템 소리", "System audio", "システム音声", "系统声音"],
    ["마이크", "Microphone", "マイク", "麦克风"],
    ["저장 방식", "Saving", "保存方法", "保存方式"],
    ["한 파일로 저장", "Single file", "1つのファイル", "单个文件"],
    ["나눠 저장", "Split every", "分割保存", "分段保存"],
    ["분마다", "min", "分ごと", "分钟"],
    [
        "저장 위치를 고르면 MP4 녹화가 시작됩니다.",
        "MP4 recording starts after you choose where to save.",
        "保存先を選ぶと MP4 の録画が始まります。",
        "选择保存位置后开始录制 MP4。",
    ],
    ["녹화 시작…", "Record…", "録画開始…", "录制…"],
    [
        "녹화 준비 중",
        "Preparing to record",
        "録画の準備中",
        "正在准备录制",
    ],
    ["일시정지", "Pause", "一時停止", "暂停"],
    ["재개", "Resume", "再開", "继续"],
    ["중지 및 저장", "Stop & save", "停止して保存", "停止并保存"],
    [
        "Picagil   ·   업데이트",
        "Picagil   ·   Update",
        "Picagil   ·   更新",
        "Picagil   ·   更新",
    ],
    [
        "GitHub에서 새 버전 확인 중…",
        "Checking GitHub for a new version…",
        "GitHub で新しいバージョンを確認中…",
        "正在 GitHub 上检查新版本…",
    ],
    ["업데이트", "Update", "更新", "更新"],
    ["닫기", "Close", "閉じる", "关闭"],
];

pub fn dialog_text(korean: &str) -> Option<&'static str> {
    DIALOG_TEXT
        .iter()
        .find(|row| row[0] == korean)
        .map(|row| row[i18n::current() as usize])
}

fn localize(dialog: HWND) {
    unsafe extern "system" fn translate(h: HWND, _: LPARAM) -> BOOL {
        let mut buffer = [0u16; 256];
        unsafe {
            let n = GetWindowTextW(h, &mut buffer) as usize;
            let korean = String::from_utf16_lossy(&buffer[..n]);
            if let Some(text) = dialog_text(&korean) {
                let _ = SetWindowTextW(h, &HSTRING::from(text));
            }
        }
        true.into()
    }
    unsafe {
        let _ = translate(dialog, LPARAM(0));
        let _ = EnumChildWindows(Some(dialog), Some(translate), LPARAM(0));
    }
}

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
                localize(h);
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
                    let _ = DwmSetWindowAttribute(
                        h,
                        attr,
                        (&rgb as *const COLORREF).cast(),
                        4,
                    );
                }
                if PAINTER.with(|p| {
                    *p.borrow_mut() = PopupCanvas::new().ok();
                    p.borrow().is_some()
                }) {
                    for id in [
                        1, 2, 1300, 1301, 1302, 1303, 1304, 1305, 1306, 1307,
                        1308, 1309, 1310, 1311, 1313, 1320, 1321, 1322, 1323,
                        1200, 1340, 1341,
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
                                        Some(LPARAM(
                                            (r.bottom - 6).max(1) as isize
                                        )),
                                    );
                                }
                            }
                            let _ = SetWindowSubclass(
                                child,
                                Some(control),
                                id as usize,
                                0,
                            );
                        }
                    }
                }
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX
            | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                let dc = HDC(wp.0 as *mut _);
                let fill = color(
                    if matches!(msg, WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT) {
                        SURFACE
                    } else {
                        PANEL
                    },
                );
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
                unsupported().into()
            }
        } else {
            String::from_utf16_lossy(&buf[..n])
        };
        let mut pt = POINT::default();
        let hot = GetCursorPos(&mut pt).is_ok() && WindowFromPoint(pt) == h;
        let enabled = IsWindowEnabled(h).as_bool();
        let focus = GetFocus() == h;
        let state =
            if matches!(id, 1 | 2 | 1200 | 1300 | 1301 | 1303..=1309 | 1311) {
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
                        style.draw(
                            c,
                            g,
                            r.right as f32 / scale,
                            r.bottom as f32 / scale,
                        )
                    })
                    .is_ok()
            })
        })
    }
}

fn unsupported() -> &'static str {
    tr!(
        "지원하지 않는 키",
        "Unsupported key",
        "対応していないキー",
        "不支持的按键"
    )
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
    fn is(&self, korean: &str) -> bool {
        dialog_text(korean) == Some(self.text)
    }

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
                (
                    tr!(
                        "키를 누르세요",
                        "Press a key",
                        "キーを押してください",
                        "请按键"
                    ),
                    MINT,
                )
            } else {
                (tr!("미등록", "Not set", "未登録", "未设置"), SUBTLE)
            };
            return c.text(hint, field, &g.label, color);
        }
        if self.text == unsupported() {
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
            1313 => {
                // 숫자 입력란은 이 카드 위에 놓이므로 그 아래에 밑줄을 긋는다.
                c.panel(area(1., 1., w - 2., h - 2.), 8., SURFACE, 1.);
                c.fill(area(9., h - 9., 42., 1.), SUBTLE, 1.);
                let unit = area(w / 2., 0., w / 2. - 6., h);
                return c.text(self.text, unit, &g.label, TEXT);
            }
            1321..=1323 => {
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
                    c.text(
                        sound.trim(),
                        area(w - 92., 0., 88., h),
                        &g.small,
                        SUBTLE,
                    );
                } else {
                    c.text(self.text, full, &g.label, MINT);
                }
                return;
            }
            _ => {}
        }
        let stop = self.id == 2 && self.is("중지 및 저장");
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
            1300 | 1301 | 1308 | 1309 => {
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
                        for (dx, len) in [
                            (-7., 3.),
                            (-3.5, 6.),
                            (0., 4.),
                            (3.5, 8.),
                            (7., 3.),
                        ] {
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
                    } else if self.is("녹화 시작…") {
                        42.
                    } else if self.is("재개") && self.text.chars().count() < 3
                    {
                        23.
                    } else {
                        35.
                    };
                if primary && self.is("순간캡쳐") {
                    c.border(area(x - 8., y - 5., 16., 11.), 2., fg, 1.6);
                    c.panel(area(x - 4., y - 8., 8., 3.), 1., fg, 1.);
                    c.dot(x, y, 3.5, fg);
                    c.dot(x, y, 2., bg);
                } else if primary && self.is("녹화 시작…") {
                    c.dot(x, y, 5.5, fg);
                } else if stop {
                    c.panel(area(x - 5., y - 5., 10., 10.), 2., fg, 1.);
                } else if self.id == 1311 {
                    if self.is("재개") {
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
pub(crate) mod tests {
    use super::*;
    use picagil::trf;
    use windows::{
        Win32::{
            System::LibraryLoader::GetModuleHandleW,
            UI::Controls::{
                CheckDlgButton, ICC_HOTKEY_CLASS, INITCOMMONCONTROLSEX,
                InitCommonControlsEx,
            },
        },
        core::PCWSTR,
    };
    unsafe extern "system" fn dialog(
        h: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> isize {
        handle(h, msg, wp, lp).unwrap_or(0)
    }
    pub(crate) fn draw_dialog(id: usize) -> (Vec<String>, Vec<u32>) {
        unsafe {
            let controls = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_HOTKEY_CLASS,
            };
            assert!(InitCommonControlsEx(&controls).as_bool());
            let instance = GetModuleHandleW(None).unwrap();
            let h = CreateDialogParamW(
                Some(instance.into()),
                PCWSTR(id as *const u16),
                None,
                Some(dialog),
                LPARAM(0),
            )
            .unwrap();
            let monitor = HSTRING::from(trf!(
                "모니터 {}   {} × {}   ({}, {})",
                "Monitor {}   {} × {}   ({}, {})",
                "モニター {}   {} × {}   ({}, {})",
                "显示器 {}   {} × {}   ({}, {})";
                1, 3840, 2160, -3840, 0
            ));
            if id == 104 {
                for n in [1300, 1304, 1305] {
                    CheckDlgButton(h, n, BST_CHECKED).unwrap();
                }
                SendDlgItemMessageW(
                    h,
                    1302,
                    CB_ADDSTRING,
                    WPARAM(0),
                    LPARAM(monitor.as_ptr() as isize),
                );
                SendDlgItemMessageW(
                    h,
                    1302,
                    CB_SETCURSEL,
                    WPARAM(0),
                    LPARAM(0),
                );
                SetDlgItemTextW(
                    h,
                    1301,
                    &HSTRING::from(trf!(
                        "선택 영역   {} × {}",
                        "Selected area   {} × {}",
                        "選択範囲   {} × {}",
                        "所选区域   {} × {}";
                        1920,
                        1080
                    )),
                )
                .unwrap();
            }
            if id == 105 {
                SetDlgItemTextW(
                    h,
                    1310,
                    &HSTRING::from(crate::record_dialog::status(
                        false, true, true, 3723,
                    )),
                )
                .unwrap();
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
            let bmp = CreateDIBSection(
                Some(dc),
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                None,
                0,
            )
            .unwrap();
            let prev = SelectObject(dc, bmp.into());
            SetDCBrushColor(dc, color(PANEL));
            FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
            let mut origin = POINT::default();
            let _ = ClientToScreen(h, &mut origin);
            let mut window = RECT::default();
            GetWindowRect(h, &mut window).unwrap();
            let _ = SetViewportOrgEx(
                dc,
                window.left - origin.x,
                window.top - origin.y,
                None,
            );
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
            let pixels = std::slice::from_raw_parts(
                bits.cast::<u32>(),
                (r.right * r.bottom) as usize,
            );
            let pixels = pixels.to_vec();
            SelectObject(dc, prev);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            let mut texts = vec![window_text(h)];
            let _ = EnumChildWindows(
                Some(h),
                Some(collect),
                LPARAM(&raw mut texts as isize),
            );
            DestroyWindow(h).unwrap();
            (texts, pixels)
        }
    }

    fn window_text(h: HWND) -> String {
        let mut buffer = [0u16; 256];
        let n = unsafe { GetWindowTextW(h, &mut buffer) } as usize;
        String::from_utf16_lossy(&buffer[..n])
    }

    unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
        unsafe { (*(lp.0 as *mut Vec<String>)).push(window_text(h)) };
        true.into()
    }

    #[test]
    fn popup_buttons_render_without_desktop_capture() {
        for id in [103, 104, 105] {
            let (_, pixels) = draw_dialog(id);
            let accent = if id == 105 { CORAL } else { MINT };
            let count =
                pixels.iter().filter(|&&p| p & 0xffffff == accent).count();
            assert!(count > 100, "{id} 창 강조 색상 픽셀 {count}");
        }
    }
}
