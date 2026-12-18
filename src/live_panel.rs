use picagil::model::Rect;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute},
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PCWSTR},
};

pub const LIVE_RESULT: u32 = WM_APP + 12;
const DIALOG: u16 = 103;

fn notify(dialog: HWND, capture: bool) {
    let owner = HWND(unsafe { GetWindowLongPtrW(dialog, GWLP_USERDATA) } as *mut _);
    if owner.is_invalid() {
        return;
    }
    if unsafe {
        PostMessageW(
            Some(owner),
            LIVE_RESULT,
            WPARAM(usize::from(capture)),
            LPARAM(dialog.0 as isize),
        )
    }
    .is_ok()
    {
        unsafe { SetWindowLongPtrW(dialog, GWLP_USERDATA, 0) };
    }
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    if let Some(result) = crate::popup::handle(dialog, message, wparam, lparam) {
        return result;
    }
    match message {
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(dialog, GWLP_USERDATA, lparam.0) };
            0
        }
        WM_MOUSEACTIVATE => {
            unsafe {
                SetWindowLongPtrW(
                    dialog,
                    WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32),
                    MA_NOACTIVATE as isize,
                )
            };
            1
        }
        WM_COMMAND => match wparam.0 & 0xffff {
            command if command == IDOK.0 as usize => {
                notify(dialog, true);
                1
            }
            command if command == IDCANCEL.0 as usize => {
                notify(dialog, false);
                1
            }
            _ => 0,
        },
        WM_CLOSE => {
            notify(dialog, false);
            1
        }
        WM_NCDESTROY => {
            unsafe { SetWindowLongPtrW(dialog, GWLP_USERDATA, 0) };
            0
        }
        _ => 0,
    }
}

pub(crate) fn position(dialog: HWND, bounds: Rect) -> Result<(), String> {
    let rect = RECT {
        left: bounds.left,
        top: bounds.top,
        right: bounds.right,
        bottom: bounds.bottom,
    };
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return Err(format!(
            "실화면 창을 배치할 모니터를 확인할 수 없습니다. {}",
            windows::core::Error::from_thread()
        ));
    }
    let work = info.rcWork;
    // 대상 모니터로 먼저 이동하면 기본 대화상자 처리가 해당 DPI로 자동 조정한다.
    unsafe {
        SetWindowPos(
            dialog,
            Some(HWND_TOPMOST),
            work.left + 16,
            work.top + 16,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .map_err(|error| format!("실화면 창을 모니터로 이동할 수 없습니다. {error}"))?;
    let mut window = RECT::default();
    unsafe { GetWindowRect(dialog, &mut window) }
        .map_err(|error| format!("실화면 창 크기를 확인할 수 없습니다. {error}"))?;
    unsafe {
        SetWindowPos(
            dialog,
            Some(HWND_TOPMOST),
            (work.right - (window.right - window.left) - 16).max(work.left),
            work.top + 16,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .map_err(|error| format!("실화면 창을 배치할 수 없습니다. {error}"))
}

pub fn create(owner: HWND, bounds: Rect) -> Result<HWND, String> {
    let instance = unsafe { GetModuleHandleW(None) }
        .map_err(|error| format!("실화면 창 리소스를 찾을 수 없습니다. {error}"))?;
    let dialog = unsafe {
        CreateDialogParamW(
            Some(instance.into()),
            PCWSTR(DIALOG as usize as *const u16),
            None,
            Some(dialog_proc),
            LPARAM(owner.0 as isize),
        )
    }
    .map_err(|error| format!("실화면 창을 만들 수 없습니다. {error}"))?;
    let result = (|| {
        let disabled = BOOL::from(true);
        unsafe {
            DwmSetWindowAttribute(
                dialog,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &disabled as *const BOOL as *const _,
                size_of::<BOOL>() as u32,
            )
        }
        .map_err(|error| format!("실화면 창 전환 효과를 끌 수 없습니다. {error}"))?;
        position(dialog, bounds)
    })();
    if let Err(error) = result {
        unsafe {
            let _ = DestroyWindow(dialog);
        }
        return Err(error);
    }
    Ok(dialog)
}
