use picagil::model::Point;
use picagil::tr;
use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        UI::{
            Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETSEL},
            Input::{
                Ime::{
                    CANDIDATEFORM, CFS_CANDIDATEPOS, CPS_COMPLETE, GCS_COMPSTR,
                    GCS_RESULTSTR, HIMC, ISC_SHOWUICOMPOSITIONWINDOW,
                    ImmGetCompositionStringW, ImmGetContext, ImmNotifyIME,
                    ImmReleaseContext, ImmSetCandidateWindow,
                    NI_COMPOSITIONSTR,
                },
                KeyboardAndMouse::{
                    GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE,
                    VK_F4, VK_MENU, VK_NUMPAD0, VK_RETURN, VK_SHIFT, VK_TAB,
                },
            },
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, Result, w},
};

pub const EDIT_EVENT: u32 = WM_APP + 10;
pub const CHANGED: usize = 1;
pub const COMMIT: usize = 2;
pub const CANCEL: usize = 3;
pub const TOGGLE_PANEL: usize = 4;
pub const BOLD: usize = 5;
pub const ITALIC: usize = 6;
pub const UNDERLINE: usize = 7;
pub const RESET_ZOOM: usize = 8;
pub const UNDO: usize = 9;
pub const REDO: usize = 10;

const SUBCLASS_ID: usize = 1;

/// 표시와 편집 입력을 분리하기 위한 화면 밖 유니코드 EDIT다.
pub struct NativeEdit {
    hwnd: HWND,
}

impl NativeEdit {
    pub fn new(parent: HWND, text: &str) -> Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                &HSTRING::from(text),
                WS_CHILD
                    | WS_VISIBLE
                    | WINDOW_STYLE(
                        (ES_MULTILINE
                            | ES_AUTOHSCROLL
                            | ES_AUTOVSCROLL
                            | ES_WANTRETURN) as u32,
                    ),
                -64,
                -64,
                1,
                1,
                Some(parent),
                None,
                None,
                None,
            )?
        };
        let edit = Self { hwnd };
        if !unsafe {
            SetWindowSubclass(
                hwnd,
                Some(edit_proc),
                SUBCLASS_ID,
                parent.0 as usize,
            )
        }
        .as_bool()
        {
            return Err(Error::new(
                E_FAIL,
                tr!(
                    "텍스트 입력 창의 처리를 연결하지 못했습니다.",
                    "Couldn't set up the text input window.",
                    "テキスト入力ウィンドウを準備できませんでした。",
                    "无法设置文字输入窗口。"
                ),
            ));
        }
        Ok(edit)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn focus(&self) {
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    /// 문자열과 선택 양끝은 네이티브 EDIT의 CRLF 및 UTF-16 기준이다.
    pub fn snapshot(&self) -> (String, u32, u32, bool) {
        let length = unsafe { GetWindowTextLengthW(self.hwnd) }.max(0) as usize;
        let mut text = vec![0u16; length + 1];
        let copied =
            unsafe { GetWindowTextW(self.hwnd, &mut text) }.max(0) as usize;
        text.truncate(copied);
        let mut start = 0u32;
        let mut end = 0u32;
        let mut composing = false;
        unsafe {
            SendMessageW(
                self.hwnd,
                EM_GETSEL,
                Some(WPARAM((&mut start as *mut u32) as usize)),
                Some(LPARAM((&mut end as *mut u32) as isize)),
            );
        }
        if unsafe { GetFocus() } == self.hwnd
            && let Some(context) = ImeContext::get(self.hwnd)
            && let Some(composition) = context.composition()
            && start <= end
            && end as usize <= text.len()
            && let Some(composition_end) =
                start.checked_add(composition.len() as u32)
        {
            // 조합은 미리보기용 복사본에만 합치고 네이티브 EDIT에는 쓰지 않는다.
            text.splice(start as usize..end as usize, composition);
            end = composition_end;
            composing = true;
        }
        (String::from_utf16_lossy(&text), start, end, composing)
    }

    pub fn restore(&self, text: &str, selection: (u32, u32)) -> Result<()> {
        unsafe {
            SetWindowTextW(self.hwnd, &HSTRING::from(text))?;
        }
        self.select(selection.0, selection.1);
        Ok(())
    }

    pub fn select(&self, anchor: u32, caret: u32) {
        unsafe {
            SendMessageW(
                self.hwnd,
                EM_SETSEL,
                Some(WPARAM(anchor as usize)),
                Some(LPARAM(caret as isize)),
            );
        }
    }

    pub fn ime_position(&self, screen: Point) {
        let mut position = POINT {
            x: screen.x.round() as i32,
            y: screen.y.round() as i32,
        };
        if !unsafe { ScreenToClient(self.hwnd, &mut position) }.as_bool() {
            return;
        }
        let Some(context) = ImeContext::get(self.hwnd) else {
            return;
        };
        let candidate = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_CANDIDATEPOS,
            ptCurrentPos: position,
            ..Default::default()
        };
        unsafe {
            let _ = ImmSetCandidateWindow(context.handle, &candidate);
        }
    }

    pub fn complete_ime(&self) {
        complete_composition(self.hwnd);
    }
}

impl Drop for NativeEdit {
    fn drop(&mut self) {
        unsafe {
            let _ =
                RemoveWindowSubclass(self.hwnd, Some(edit_proc), SUBCLASS_ID);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

struct ImeContext {
    hwnd: HWND,
    handle: HIMC,
}

impl ImeContext {
    fn get(hwnd: HWND) -> Option<Self> {
        let handle = unsafe { ImmGetContext(hwnd) };
        if handle.is_invalid() {
            None
        } else {
            Some(Self { hwnd, handle })
        }
    }

    fn composition(&self) -> Option<Vec<u16>> {
        let bytes = unsafe {
            ImmGetCompositionStringW(self.handle, GCS_COMPSTR, None, 0)
        };
        if bytes <= 0 || bytes % 2 != 0 {
            return None;
        }
        let units = bytes as usize / 2;
        let mut text = Vec::new();
        text.try_reserve_exact(units).ok()?;
        text.resize(units, 0u16);
        let copied = unsafe {
            ImmGetCompositionStringW(
                self.handle,
                GCS_COMPSTR,
                Some(text.as_mut_ptr().cast()),
                bytes as u32,
            )
        };
        if copied <= 0 || copied % 2 != 0 || copied > bytes {
            return None;
        }
        text.truncate(copied as usize / 2);
        Some(text)
    }
}

impl Drop for ImeContext {
    fn drop(&mut self) {
        unsafe {
            let _ = ImmReleaseContext(self.hwnd, self.handle);
        }
    }
}

fn complete_composition(hwnd: HWND) {
    if unsafe { GetFocus() } != hwnd {
        return;
    }
    if let Some(context) = ImeContext::get(hwnd)
        && unsafe {
            ImmGetCompositionStringW(context.handle, GCS_COMPSTR, None, 0)
        } > 0
    {
        unsafe {
            let _ = ImmNotifyIME(
                context.handle,
                NI_COMPOSITIONSTR,
                CPS_COMPLETE,
                0,
            );
        }
    }
}

fn notify(parent: HWND, hwnd: HWND, event: usize) {
    unsafe {
        let _ = PostMessageW(
            Some(parent),
            EDIT_EVENT,
            WPARAM(event),
            LPARAM(hwnd.0 as isize),
        );
    }
}

unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    parent: usize,
) -> LRESULT {
    let parent = HWND(parent as *mut _);
    let mut lp = lp;
    if message == WM_IME_COMPOSITION && lp.0 != 0 {
        // 조합 중인 글자는 snapshot이 그린다. EDIT에는 확정 문자열만 전달한다.
        lp.0 &= GCS_RESULTSTR.0 as isize;
        if lp.0 == 0 {
            notify(parent, hwnd, CHANGED);
            return LRESULT(0);
        }
    }
    // 조합 확정 문자를 동기적으로 반영해 뒤따르는 줄바꿈보다 먼저 입력한다.
    let message = if message == WM_IME_CHAR {
        WM_CHAR
    } else {
        message
    };
    let lp = if message == WM_IME_SETCONTEXT {
        // 조합 문자열은 부모가 그리므로 기본 조합창만 숨기고 후보창은 유지한다.
        LPARAM(lp.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize))
    } else {
        lp
    };
    if message == WM_NCDESTROY {
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(edit_proc), SUBCLASS_ID);
            return DefSubclassProc(hwnd, message, wp, lp);
        }
    }
    if message == WM_MOUSEWHEEL || message == WM_MOUSEHWHEEL {
        unsafe {
            let _ = PostMessageW(Some(parent), message, wp, lp);
        }
        return LRESULT(0);
    }
    if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_IME_KEYDOWN) {
        let key = wp.0 as u16;
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0
            || message == WM_SYSKEYDOWN && lp.0 & (1 << 29) != 0;
        let event = match key {
            _ if alt => None,
            k if k == VK_RETURN.0 && !ctrl => Some(COMMIT),
            k if k == VK_ESCAPE.0 => Some(CANCEL),
            k if k == VK_TAB.0 && !ctrl => Some(TOGGLE_PANEL),
            0x42 if ctrl => Some(BOLD),
            0x49 if ctrl => Some(ITALIC),
            0x55 if ctrl => Some(UNDERLINE),
            0x5a if ctrl && shift => Some(REDO),
            0x59 if ctrl => Some(REDO),
            0x5a if ctrl => Some(UNDO),
            k if ctrl && (k == 0x30 || k == VK_NUMPAD0.0) => Some(RESET_ZOOM),
            _ => None,
        };
        let newline = key == VK_RETURN.0 && ctrl && !alt;
        let select_all = key == 0x41 && ctrl && !alt;
        let close = key == VK_F4.0 && alt;
        if event.is_some() || newline || select_all || close {
            // 반복 WM_KEYDOWN 뒤의 WM_CHAR도 아래에서 소비한다.
            if lp.0 & (1 << 30) != 0 {
                return LRESULT(0);
            }
            complete_composition(hwnd);
            if close {
                unsafe {
                    let _ = PostMessageW(
                        Some(parent),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            } else if newline {
                unsafe {
                    SendMessageW(
                        hwnd,
                        EM_REPLACESEL,
                        Some(WPARAM(1)),
                        Some(LPARAM(w!("\r\n").0 as isize)),
                    );
                }
            } else if select_all {
                unsafe {
                    SendMessageW(
                        hwnd,
                        EM_SETSEL,
                        Some(WPARAM(0)),
                        Some(LPARAM(-1)),
                    );
                }
                notify(parent, hwnd, CHANGED);
            } else if let Some(event) = event {
                notify(parent, hwnd, event);
            }
            return LRESULT(0);
        }
    }
    // Ctrl+B/I/U/A/Y/Z, Enter, Esc, Tab의 문자 통지는 명령 처리와 중복된다.
    // Backspace의 0x08은 포함하지 않고 표준 EDIT에 전달한다.
    if matches!(message, WM_CHAR | WM_SYSCHAR)
        && matches!(
            wp.0,
            0x01 | 0x02 | 0x09 | 0x0a | 0x0d | 0x15 | 0x19 | 0x1a | 0x1b
        )
    {
        return LRESULT(0);
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
    if matches!(
        message,
        WM_KEYDOWN
            | WM_KEYUP
            | WM_SYSKEYDOWN
            | WM_SYSKEYUP
            | WM_CHAR
            | WM_IME_STARTCOMPOSITION
            | WM_IME_COMPOSITION
            | WM_IME_ENDCOMPOSITION
            | WM_IME_KEYDOWN
            | WM_IME_KEYUP
            | WM_CUT
            | WM_PASTE
            | WM_CLEAR
            | WM_UNDO
            | EM_REPLACESEL
    ) {
        // 조회와 외부 선택 변경 메시지는 제외해 부모의 동기화가 재귀하지 않게 한다.
        notify(parent, hwnd, CHANGED);
    }
    result
}
