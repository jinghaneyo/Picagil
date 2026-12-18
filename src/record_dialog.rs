use crate::{
    live_panel,
    recording::{Command, Options, Recorder},
};
use picagil::model::Rect;
use std::{
    cell::RefCell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, time::Instant,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{Dialogs::*, *},
            Input::KeyboardAndMouse::EnableWindow,
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

pub enum Choice {
    Cancel,
    Pick([bool; 4]),
    Start(Options, PathBuf),
}

fn path(owner: HWND) -> Result<Option<PathBuf>, String> {
    let mut buffer = vec![0u16; 32768];
    let name = format!(
        "Picagil_{}.mp4",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    );
    for (dst, src) in buffer.iter_mut().zip(name.encode_utf16()) {
        *dst = src;
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: w!("MP4 동영상 (*.mp4)\0*.mp4\0"),
        lpstrDefExt: w!("mp4"),
        lpstrTitle: w!("녹화 저장 위치"),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
        let code = unsafe { CommDlgExtendedError() }.0;
        return if code == 0 {
            Ok(None)
        } else {
            Err(format!("저장 대화상자를 열 수 없습니다. {code}"))
        };
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    let path = PathBuf::from(OsString::from_wide(&buffer[..end]));
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return Err("파일 이름 끝에 .mp4를 붙여 주세요.".into());
    }
    Ok(Some(path))
}

pub(crate) fn label(h: HWND, id: i32, s: &str) {
    if let Ok(control) = unsafe { GetDlgItem(Some(h), id) } {
        let mut old = [0u16; 128];
        let n = unsafe { GetWindowTextW(control, &mut old) } as usize;
        if !old[..n].iter().copied().eq(s.encode_utf16()) {
            let _ = unsafe { SetDlgItemTextW(h, id, &HSTRING::from(s)) };
        }
    }
}
pub(crate) fn enable(h: HWND, id: i32, on: bool) {
    if let Ok(control) = unsafe { GetDlgItem(Some(h), id) } {
        let _ = unsafe { EnableWindow(control, on) };
    }
}

pub(crate) trait Dialog {
    fn event(&mut self, h: HWND, msg: u32, id: usize) -> Result<bool, String>;
}
struct Modal<'a> {
    dialog: &'a mut dyn Dialog,
    error: Option<String>,
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(result) = crate::popup::handle(h, msg, wp, lp) {
        return result;
    }
    if msg == WM_INITDIALOG {
        unsafe { SetWindowLongPtrW(h, GWLP_USERDATA, lp.0) };
    }
    if !matches!(
        msg,
        WM_INITDIALOG | WM_COMMAND | WM_CLOSE | WM_TIMER | WM_DISPLAYCHANGE
    ) {
        return 0;
    }
    // 동기 모달 호출 동안만 유효한 상태다. 컨트롤 메시지의 재진입을 차단한다.
    let ptr = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as *const RefCell<Modal<'_>>;
    let Some(cell) = (unsafe { ptr.as_ref() }) else {
        return 0;
    };
    let Ok(mut state) = cell.try_borrow_mut() else {
        return 0;
    };
    match state.dialog.event(h, msg, wp.0) {
        Ok(false) => return 1,
        Ok(true) => {}
        Err(e) => state.error = Some(e),
    }
    unsafe {
        SetWindowLongPtrW(h, GWLP_USERDATA, 0);
        let _ = EndDialog(h, 1);
    }
    1
}

pub(crate) fn modal(owner: Option<HWND>, id: usize, dialog: &mut dyn Dialog) -> Result<(), String> {
    let instance = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
    let state = RefCell::new(Modal {
        dialog,
        error: None,
    });
    let result = unsafe {
        DialogBoxParamW(
            Some(instance.into()),
            PCWSTR(id as *const u16),
            owner,
            Some(proc),
            LPARAM(std::ptr::from_ref(&state) as isize),
        )
    };
    if result != 1 {
        return Err("대화상자가 예기치 않게 종료되었습니다.".into());
    }
    state.into_inner().error.map_or(Ok(()), Err)
}

struct Setup<'a> {
    screens: &'a [Rect],
    host: Rect,
    selection: Option<Rect>,
    choice: Choice,
    checks: [bool; 4],
}

impl Dialog for Setup<'_> {
    fn event(&mut self, h: HWND, msg: u32, id: usize) -> Result<bool, String> {
        let button = (id & 65535) as i32;
        let checked = |n| unsafe { IsDlgButtonChecked(h, n) == BST_CHECKED.0 };
        match msg {
            WM_INITDIALOG => unsafe {
                for (i, r) in self.screens.iter().enumerate() {
                    let text = HSTRING::from(format!(
                        "모니터 {}   {} × {}   ({}, {})",
                        i + 1,
                        r.width(),
                        r.height(),
                        r.left,
                        r.top
                    ));
                    SendDlgItemMessageW(
                        h,
                        1302,
                        CB_ADDSTRING,
                        WPARAM(0),
                        LPARAM(text.as_ptr() as isize),
                    );
                }
                let index = self
                    .screens
                    .iter()
                    .position(|r| *r == self.host)
                    .unwrap_or_default();
                SendDlgItemMessageW(h, 1302, CB_SETCURSEL, WPARAM(index), LPARAM(0));
                let radio = if let Some(r) = self.selection {
                    label(
                        h,
                        1301,
                        &format!("선택 영역   {} × {}", r.width(), r.height()),
                    );
                    1301
                } else {
                    1300
                };
                CheckRadioButton(h, 1300, 1301, radio).map_err(|e| e.to_string())?;
                for (n, on) in (1304..=1307).zip(self.checks) {
                    if on {
                        CheckDlgButton(h, n, BST_CHECKED).map_err(|e| e.to_string())?;
                    }
                }
            },
            WM_COMMAND if button == 1302 && id >> 16 == CBN_SELCHANGE as usize => unsafe {
                CheckRadioButton(h, 1300, 1301, 1300).map_err(|e| e.to_string())?;
            },
            WM_COMMAND if button == 1303 || (button == 1301 && self.selection.is_none()) => {
                self.choice = Choice::Pick([1304, 1305, 1306, 1307].map(checked));
                return Ok(true);
            }
            WM_COMMAND if button == IDOK.0 => {
                let area = if checked(1301) {
                    self.selection.ok_or("녹화 영역을 먼저 지정하세요.")?
                } else {
                    let index =
                        unsafe { SendDlgItemMessageW(h, 1302, CB_GETCURSEL, WPARAM(0), LPARAM(0)) }
                            .0;
                    *self
                        .screens
                        .get(index as usize)
                        .ok_or("녹화할 모니터를 선택하세요.")?
                };
                if area.width() < 33 || area.height() < 33 {
                    return Err("녹화 영역은 가로와 세로가 각각 33픽셀 이상이어야 합니다.".into());
                }
                if let Some(file) = path(h)? {
                    if file.try_exists().map_err(|e| e.to_string())? {
                        unsafe {
                            MessageBoxW(
                                Some(h),
                                w!("같은 이름의 파일이 있습니다. 새 이름을 선택하세요."),
                                w!("Picagil · 녹화 저장"),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                        return Ok(false);
                    }
                    self.choice = Choice::Start(
                        Options {
                            area,
                            pointer: checked(1304),
                            countdown: checked(1305),
                            system: checked(1306),
                            mic: checked(1307),
                        },
                        file,
                    );
                    return Ok(true);
                }
            }
            WM_CLOSE | WM_DISPLAYCHANGE => return Ok(true),
            WM_COMMAND if button == IDCANCEL.0 => return Ok(true),
            _ => {}
        }
        Ok(false)
    }
}

pub fn choose(
    owner: HWND,
    screens: &[Rect],
    host: Rect,
    selection: Option<Rect>,
    checks: Option<[bool; 4]>,
) -> Result<Choice, String> {
    let mut setup = Setup {
        screens,
        host,
        selection,
        checks: checks.unwrap_or([true, true, false, false]),
        choice: Choice::Cancel,
    };
    modal(Some(owner), 104, &mut setup)?;
    Ok(setup.choice)
}

struct Panel {
    host: Rect,
    options: Options,
    path: PathBuf,
    start: Instant,
    worker: Option<Recorder>,
    paused: bool,
    saving: bool,
}

impl Dialog for Panel {
    fn event(&mut self, h: HWND, msg: u32, id: usize) -> Result<bool, String> {
        let button = (id & 65535) as i32;
        if msg == WM_INITDIALOG {
            live_panel::position(h, self.host)?;
            unsafe { SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE) }
                .map_err(|e| format!("녹화 창을 영상에서 제외할 수 없습니다. {e}"))?;
            enable(h, 1311, false);
            label(h, IDCANCEL.0, "취소");
            self.start = Instant::now();
            if unsafe { SetTimer(Some(h), 1, 100, None) } == 0 {
                return Err("녹화 타이머를 만들 수 없습니다.".into());
            }
        } else if matches!(msg, WM_CLOSE | WM_DISPLAYCHANGE)
            || (msg == WM_COMMAND && button == IDCANCEL.0)
        {
            let Some(worker) = &self.worker else {
                return Ok(true);
            };
            if !self.saving {
                worker.send(Command::Stop);
                self.saving = true;
                label(h, 1310, "MP4 저장 중…");
                enable(h, 1311, false);
                enable(h, IDCANCEL.0, false);
            }
        } else if msg == WM_COMMAND
            && button == 1311
            && !self.saving
            && let Some(worker) = &self.worker
        {
            self.paused = !self.paused;
            worker.send(if self.paused {
                Command::Pause
            } else {
                Command::Resume
            });
            label(
                h,
                1311,
                if self.paused {
                    "재개"
                } else {
                    "일시정지"
                },
            );
        } else if msg == WM_TIMER && id == 1 {
            if self.worker.is_none() {
                let delay = if self.options.countdown { 3u64 } else { 0 };
                let left = delay.saturating_sub(self.start.elapsed().as_secs());
                if left > 0 {
                    label(h, 1310, &format!("{left}초 후 녹화 시작"));
                    return Ok(false);
                }
                self.worker = Some(Recorder::start(self.options, self.path.clone())?);
                label(h, IDCANCEL.0, "중지 및 저장");
                enable(h, 1311, true);
            }
            if let Some(worker) = &mut self.worker {
                if let Some(result) = worker.result() {
                    result?;
                    return Ok(true);
                }
                if !self.saving {
                    let t = worker.seconds();
                    let status = if self.paused {
                        "일시정지"
                    } else {
                        "● 녹화 중"
                    };
                    let sound = match (self.options.system, self.options.mic) {
                        (true, true) => "소리+마이크",
                        (true, false) => "시스템 소리",
                        (false, true) => "마이크",
                        _ => "무음",
                    };
                    label(
                        h,
                        1310,
                        &format!(
                            "{status}  {:02}:{:02}:{:02}  ·  {sound}",
                            t / 3600,
                            t / 60 % 60,
                            t % 60
                        ),
                    );
                }
            }
        }
        Ok(false)
    }
}

pub fn run(host: Rect, options: Options, path: PathBuf) -> Result<bool, String> {
    let mut panel = Panel {
        host,
        options,
        path,
        start: Instant::now(),
        worker: None,
        paused: false,
        saving: false,
    };
    modal(None, 105, &mut panel)?;
    Ok(panel.worker.is_some())
}

#[cfg(test)]
pub fn probe(owner: HWND, host: Rect, area: Option<Rect>) -> Result<(), String> {
    struct Probe<'a>(Setup<'a>, bool);
    impl Dialog for Probe<'_> {
        fn event(&mut self, h: HWND, msg: u32, id: usize) -> Result<bool, String> {
            if msg == WM_INITDIALOG {
                self.0.event(h, msg, id)?;
                let checked = |n| unsafe { IsDlgButtonChecked(h, n) == BST_CHECKED.0 };
                self.1 = checked(1301) == self.0.selection.is_some()
                    && checked(1300) != checked(1301)
                    && checked(1304)
                    && checked(1305)
                    && !checked(1306)
                    && !checked(1307);
                return self.0.event(h, WM_COMMAND, 1303);
            }
            Ok(false)
        }
    }
    let screens = [host];
    let mut probe = Probe(
        Setup {
            screens: &screens,
            host,
            selection: area,
            checks: [true, true, false, false],
            choice: Choice::Cancel,
        },
        false,
    );
    modal(Some(owner), 104, &mut probe)?;
    if !probe.1 || !matches!(probe.0.choice, Choice::Pick([true, true, false, false])) {
        return Err("녹화 기본 설정이 올바르지 않습니다.".into());
    }
    Ok(())
}
