use crate::shortcuts::Shortcuts;
use picagil::{tr, trf};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR},
};

const DIALOG: u16 = 102;
const FIRST_HOTKEY: i32 = 1100;
const RESTORE_DEFAULTS: usize = 1200;

struct State {
    current: Shortcuts,
    saved: Option<Shortcuts>,
    error: Option<String>,
    #[cfg(test)]
    probe: bool,
    #[cfg(test)]
    observed: Option<[[u16; 8]; 2]>,
}

impl State {
    fn new(current: Shortcuts) -> Self {
        Self {
            current,
            saved: None,
            error: None,
            #[cfg(test)]
            probe: false,
            #[cfg(test)]
            observed: None,
        }
    }
}

fn set_controls(dialog: HWND, shortcuts: Shortcuts) -> Result<(), String> {
    for (index, value) in shortcuts.0.into_iter().enumerate() {
        let control =
            unsafe { GetDlgItem(Some(dialog), FIRST_HOTKEY + index as i32) }
                .map_err(|error| {
                    trf!(
                        "단축키 입력란을 찾을 수 없습니다. {error}",
                        "Couldn't find the shortcut field. {error}",
                        "ショートカットの入力欄が見つかりません。{error}",
                        "找不到快捷键输入框。{error}"
                    )
                })?;
        unsafe {
            SendMessageW(
                control,
                HKM_SETRULES,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            );
            SendMessageW(
                control,
                HKM_SETHOTKEY,
                Some(WPARAM(value as usize)),
                Some(LPARAM(0)),
            );
        }
    }
    Ok(())
}

fn read_controls(dialog: HWND) -> Result<Shortcuts, String> {
    let mut values = [0; 8];
    for (index, value) in values.iter_mut().enumerate() {
        let control =
            unsafe { GetDlgItem(Some(dialog), FIRST_HOTKEY + index as i32) }
                .map_err(|error| {
                    trf!(
                        "단축키 입력란을 찾을 수 없습니다. {error}",
                        "Couldn't find the shortcut field. {error}",
                        "ショートカットの入力欄が見つかりません。{error}",
                        "找不到快捷键输入框。{error}"
                    )
                })?;
        *value = unsafe { SendMessageW(control, HKM_GETHOTKEY, None, None) }.0
            as u16;
    }
    Ok(Shortcuts(values))
}

fn fail(dialog: HWND, state: &mut State, error: String) {
    state.error = Some(error);
    unsafe {
        let _ = EndDialog(dialog, IDCANCEL.0 as isize);
    }
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    if let Some(result) = crate::popup::handle(dialog, message, wparam, lparam)
    {
        return result;
    }
    if message == WM_INITDIALOG {
        let state = lparam.0 as *mut State;
        unsafe { SetWindowLongPtrW(dialog, GWLP_USERDATA, state as isize) };
        if let Err(error) = set_controls(dialog, unsafe { (*state).current }) {
            fail(dialog, unsafe { &mut *state }, error);
        } else {
            #[cfg(test)]
            if unsafe { (*state).probe } {
                unsafe { probe_before_display(dialog, state) };
            }
        }
        return 1;
    }

    let state =
        unsafe { GetWindowLongPtrW(dialog, GWLP_USERDATA) } as *mut State;
    if state.is_null() {
        return 0;
    }
    match message {
        WM_COMMAND => match wparam.0 & 0xffff {
            RESTORE_DEFAULTS => {
                if let Err(error) = set_controls(dialog, Shortcuts::default()) {
                    fail(dialog, unsafe { &mut *state }, error);
                }
                1
            }
            command if command == IDOK.0 as usize => {
                match read_controls(dialog).and_then(|candidate| {
                    candidate.save()?;
                    Ok(candidate)
                }) {
                    Ok(candidate) => unsafe {
                        (*state).saved = Some(candidate);
                        let _ = EndDialog(dialog, IDOK.0 as isize);
                    },
                    Err(error) => unsafe {
                        MessageBoxW(
                            Some(dialog),
                            &HSTRING::from(error),
                            &HSTRING::from(tr!(
                                "단축키 설정",
                                "Shortcuts",
                                "キー設定",
                                "快捷键设置"
                            )),
                            MB_OK | MB_ICONWARNING,
                        );
                    },
                }
                1
            }
            command if command == IDCANCEL.0 as usize => {
                unsafe {
                    let _ = EndDialog(dialog, IDCANCEL.0 as isize);
                }
                1
            }
            _ => 0,
        },
        WM_CLOSE => {
            unsafe {
                let _ = EndDialog(dialog, IDCANCEL.0 as isize);
            }
            1
        }
        _ => 0,
    }
}

fn run(owner: HWND, state: &mut State) -> Result<Option<Shortcuts>, String> {
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_HOTKEY_CLASS,
    };
    if !unsafe { InitCommonControlsEx(&controls) }.as_bool() {
        return Err(tr!(
            "단축키 입력 컨트롤을 초기화할 수 없습니다.",
            "Couldn't initialize the shortcut input control.",
            "ショートカット入力コントロールを初期化できません。",
            "无法初始化快捷键输入控件。"
        )
        .into());
    }
    let instance = unsafe { GetModuleHandleW(None) }.map_err(|error| {
        trf!(
            "프로그램 리소스를 열 수 없습니다. {error}",
            "Couldn't open the program resources. {error}",
            "プログラムのリソースを開けません。{error}",
            "无法打开程序资源。{error}"
        )
    })?;
    // 모달 루프가 끝날 때까지 state의 스택 주소가 유지된다.
    let result = unsafe {
        DialogBoxParamW(
            Some(instance.into()),
            PCWSTR(DIALOG as usize as *const u16),
            Some(owner),
            Some(dialog_proc),
            LPARAM(state as *mut State as isize),
        )
    };
    if result == -1 || result == 0 {
        return Err(
            trf!("단축키 설정 창을 열 수 없습니다. {}", "Couldn't open the shortcut settings. {}", "ショートカット設定を開けません。{}", "无法打开快捷键设置窗口。{}";
                windows::core::Error::from_thread()
            ),
        );
    }
    if let Some(error) = state.error.take() {
        return Err(error);
    }
    Ok(state.saved)
}

pub fn show(
    owner: HWND,
    current: Shortcuts,
) -> Result<Option<Shortcuts>, String> {
    run(owner, &mut State::new(current))
}

#[cfg(test)]
unsafe fn probe_before_display(dialog: HWND, state: *mut State) {
    let result = (|| {
        let initial = read_controls(dialog)?.0;
        let control = unsafe { GetDlgItem(Some(dialog), FIRST_HOTKEY + 1) }
            .map_err(|error| error.to_string())?;
        unsafe {
            use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_F5};
            for key in [VK_F5, VK_BACK] {
                SendMessageW(
                    control,
                    WM_KEYDOWN,
                    Some(WPARAM(key.0 as usize)),
                    None,
                );
                SendMessageW(
                    control,
                    WM_KEYUP,
                    Some(WPARAM(key.0 as usize)),
                    None,
                );
                let expected = if key == VK_BACK { 0 } else { key.0 };
                if read_controls(dialog)?.0[1] != expected {
                    return Err(
                        "단축키 입력 또는 해제에 실패했습니다.".to_owned()
                    );
                }
            }
        }
        unsafe {
            SendMessageW(
                dialog,
                WM_COMMAND,
                Some(WPARAM(RESTORE_DEFAULTS)),
                None,
            );
        }
        let defaults = read_controls(dialog)?.0;
        Ok::<_, String>([initial, defaults])
    })();
    match result {
        Ok(observed) => unsafe { (*state).observed = Some(observed) },
        Err(error) => unsafe { (*state).error = Some(error) },
    }
    // WM_INITDIALOG가 반환되기 전에 닫으면 사용자 화면에 창이 표시되지 않는다.
    unsafe {
        SendMessageW(
            dialog,
            WM_COMMAND,
            Some(WPARAM(IDCANCEL.0 as usize)),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_initial_values_defaults_and_cancel_without_display_or_save() {
        let current = Shortcuts([
            0, 0x0241, 0x0142, 0x0443, 0x0770, 0x0230, 0x037b, 0x0644,
        ]);
        let mut state = State::new(current);
        state.probe = true;
        let result = run(HWND::default(), &mut state).unwrap();
        assert!(result.is_none());
        assert_eq!(state.observed, Some([current.0, Shortcuts::default().0]));
    }
}
