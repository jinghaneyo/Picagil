use crate::{
    live_panel,
    popup::dialog_text,
    recording::{Command, Options, Recorder},
};
use picagil::model::Rect;
use picagil::{tr, trf};
use std::{
    cell::RefCell, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf,
    time::Instant,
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

/// 녹화 옵션 네 개와 파일을 나눌 간격(분). 한 파일로 저장하면 간격이 없다.
pub type Checks = ([bool; 4], Option<u32>);

/// 파일을 나눌 간격(분)의 기본값.
const MINUTES: u32 = 10;

pub enum Choice {
    Cancel,
    Pick(Checks),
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
    // 저장 대화상자가 닫힐 때까지 문자열 메모리를 유지한다.
    let filter = HSTRING::from(tr!(
        "MP4 동영상 (*.mp4)\0*.mp4\0",
        "MP4 video (*.mp4)\0*.mp4\0",
        "MP4 動画 (*.mp4)\0*.mp4\0",
        "MP4 视频 (*.mp4)\0*.mp4\0"
    ));
    let title = HSTRING::from(tr!(
        "녹화 저장 위치",
        "Save recording as",
        "録画の保存先",
        "录制保存位置"
    ));
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrDefExt: w!("mp4"),
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
        let code = unsafe { CommDlgExtendedError() }.0;
        return if code == 0 {
            Ok(None)
        } else {
            Err(trf!(
                "저장 대화상자를 열 수 없습니다. {code}",
                "Couldn't open the save dialog. {code}",
                "保存ダイアログを開けません。{code}",
                "无法打开保存对话框。{code}"
            ))
        };
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    let path = PathBuf::from(OsString::from_wide(&buffer[..end]));
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return Err(tr!(
            "파일 이름 끝에 .mp4를 붙여 주세요.",
            "The file name must end with .mp4.",
            "ファイル名の末尾に .mp4 を付けてください。",
            "文件名必须以 .mp4 结尾。"
        )
        .into());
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

unsafe extern "system" fn proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> isize {
    if let Some(result) = crate::popup::handle(h, msg, wp, lp) {
        return result;
    }
    if msg == WM_INITDIALOG {
        unsafe { SetWindowLongPtrW(h, GWLP_USERDATA, lp.0) };
    }
    if !matches!(
        msg,
        WM_INITDIALOG
            | WM_COMMAND
            | WM_CLOSE
            | WM_TIMER
            | WM_DISPLAYCHANGE
            | WM_ENDSESSION
    ) {
        return 0;
    }
    // 동기 모달 호출 동안만 유효한 상태다. 컨트롤 메시지의 재진입을 차단한다.
    let ptr = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) }
        as *const RefCell<Modal<'_>>;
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

pub(crate) fn modal(
    owner: Option<HWND>,
    id: usize,
    dialog: &mut dyn Dialog,
) -> Result<(), String> {
    let instance =
        unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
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
        return Err(tr!(
            "대화상자가 예기치 않게 종료되었습니다.",
            "The dialog closed unexpectedly.",
            "ダイアログが予期せず終了しました。",
            "对话框意外关闭。"
        )
        .into());
    }
    state.into_inner().error.map_or(Ok(()), Err)
}

struct Setup<'a> {
    screens: &'a [Rect],
    host: Rect,
    selection: Option<Rect>,
    choice: Choice,
    checks: Checks,
}

impl Dialog for Setup<'_> {
    fn event(&mut self, h: HWND, msg: u32, id: usize) -> Result<bool, String> {
        let button = (id & 65535) as i32;
        let checked = |n| unsafe { IsDlgButtonChecked(h, n) == BST_CHECKED.0 };
        // 비어 있거나 숫자가 아니면 0으로 읽힌다.
        let minutes = || unsafe { GetDlgItemInt(h, 1312, None, false) };
        // 비워 둔 채 영역을 다시 지정해도 나눠 저장이 풀리지 않게 한다.
        let split = || {
            checked(1309).then(|| match minutes() {
                0 => MINUTES,
                m => m,
            })
        };
        match msg {
            WM_INITDIALOG => unsafe {
                for (i, r) in self.screens.iter().enumerate() {
                    let text = HSTRING::from(
                        trf!("모니터 {}   {} × {}   ({}, {})", "Monitor {}   {} × {}   ({}, {})", "モニター {}   {} × {}   ({}, {})", "显示器 {}   {} × {}   ({}, {})";
                            i + 1,
                            r.width(),
                            r.height(),
                            r.left,
                            r.top
                        ),
                    );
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
                SendDlgItemMessageW(
                    h,
                    1302,
                    CB_SETCURSEL,
                    WPARAM(index),
                    LPARAM(0),
                );
                let radio = if let Some(r) = self.selection {
                    label(
                        h,
                        1301,
                        &trf!("선택 영역   {} × {}", "Selected area   {} × {}", "選択範囲   {} × {}", "所选区域   {} × {}"; r.width(), r.height()),
                    );
                    1301
                } else {
                    1300
                };
                CheckRadioButton(h, 1300, 1301, radio)
                    .map_err(|e| e.to_string())?;
                let (checks, split) = self.checks;
                for (n, on) in (1304..=1307).zip(checks) {
                    if on {
                        CheckDlgButton(h, n, BST_CHECKED)
                            .map_err(|e| e.to_string())?;
                    }
                }
                SetDlgItemInt(h, 1312, split.unwrap_or(MINUTES), false)
                    .map_err(|e| e.to_string())?;
                let radio = if split.is_some() { 1309 } else { 1308 };
                CheckRadioButton(h, 1308, 1309, radio)
                    .map_err(|e| e.to_string())?;
            },
            WM_COMMAND
                if button == 1302 && id >> 16 == CBN_SELCHANGE as usize =>
            unsafe {
                CheckRadioButton(h, 1300, 1301, 1300)
                    .map_err(|e| e.to_string())?;
            },
            WM_COMMAND if matches!(button, 1308 | 1309 | 1312) => {
                if button == 1312 && id >> 16 == EN_CHANGE as usize {
                    unsafe { CheckRadioButton(h, 1308, 1309, 1309) }
                        .map_err(|e| e.to_string())?;
                }
                enable(h, IDOK.0, checked(1308) || minutes() > 0);
            }
            WM_COMMAND
                if button == 1303
                    || (button == 1301 && self.selection.is_none()) =>
            {
                self.choice = Choice::Pick((
                    [1304, 1305, 1306, 1307].map(checked),
                    split(),
                ));
                return Ok(true);
            }
            WM_COMMAND if button == IDOK.0 => {
                let area = if checked(1301) {
                    self.selection.ok_or(tr!(
                        "녹화 영역을 먼저 지정하세요.",
                        "Choose a recording area first.",
                        "先に録画範囲を指定してください。",
                        "请先指定录制区域。"
                    ))?
                } else {
                    let index = unsafe {
                        SendDlgItemMessageW(
                            h,
                            1302,
                            CB_GETCURSEL,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    }
                    .0;
                    *self.screens.get(index as usize).ok_or(tr!(
                        "녹화할 모니터를 선택하세요.",
                        "Choose a monitor to record.",
                        "録画するモニターを選択してください。",
                        "请选择要录制的显示器。"
                    ))?
                };
                if area.width() < 33 || area.height() < 33 {
                    return Err(tr!("녹화 영역은 가로와 세로가 각각 33픽셀 이상이어야 합니다.", "The recording area must be at least 33 pixels wide and 33 pixels high.", "録画範囲は縦横それぞれ 33 ピクセル以上必要です。", "录制区域的宽和高都必须至少为 33 像素。").into());
                }
                let options = Options {
                    area,
                    pointer: checked(1304),
                    countdown: checked(1305),
                    system: checked(1306),
                    mic: checked(1307),
                    split: split(),
                };
                if let Some(file) = path(h)? {
                    let first = options.file(&file, 1);
                    if first.try_exists().map_err(|e| e.to_string())? {
                        unsafe {
                            MessageBoxW(
                                Some(h),
                                &HSTRING::from(trf!(
                                    "같은 이름의 파일이 있습니다. 새 이름을 선택하세요.\n\n{}",
                                    "A file with this name already exists. Choose a new name.\n\n{}",
                                    "同じ名前のファイルがあります。別の名前を選択してください。\n\n{}",
                                    "已存在同名文件。请选择新名称。\n\n{}";
                                    first.display()
                                )),
                                &HSTRING::from(tr!(
                                    "Picagil · 녹화 저장",
                                    "Picagil · Save recording",
                                    "Picagil · 録画の保存",
                                    "Picagil · 保存录制"
                                )),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                        return Ok(false);
                    }
                    self.choice = Choice::Start(options, file);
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
    checks: Option<Checks>,
) -> Result<Choice, String> {
    let mut setup = Setup {
        screens,
        host,
        selection,
        checks: checks.unwrap_or(([true, true, false, false], None)),
        choice: Choice::Cancel,
    };
    modal(Some(owner), 104, &mut setup)?;
    Ok(setup.choice)
}

pub(crate) fn status(paused: bool, system: bool, mic: bool, t: u64) -> String {
    let status = if paused {
        tr!("일시정지", "Paused", "一時停止中", "已暂停")
    } else {
        tr!("● 녹화 중", "● Recording", "● 録画中", "● 录制中")
    };
    let sound = match (system, mic) {
        (true, true) => {
            tr!("소리+마이크", "Audio + mic", "音声+マイク", "声音+麦克风")
        }
        (true, false) => {
            tr!("시스템 소리", "System audio", "システム音声", "系统声音")
        }
        (false, true) => tr!("마이크", "Microphone", "マイク", "麦克风"),
        _ => tr!("무음", "No audio", "音声なし", "无声音"),
    };
    format!(
        "{status}  {:02}:{:02}:{:02}  ·  {sound}",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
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
                .map_err(|e| {
                    trf!("녹화 창을 영상에서 제외할 수 없습니다. {e}", "Couldn't exclude the recording window from the video. {e}", "録画ウィンドウを動画から除外できません。{e}", "无法将录制窗口从视频中排除。{e}")
                })?;
            enable(h, 1311, false);
            label(h, IDCANCEL.0, tr!("취소", "Cancel", "キャンセル", "取消"));
            self.start = Instant::now();
            if unsafe { SetTimer(Some(h), 1, 100, None) } == 0 {
                return Err(tr!(
                    "녹화 타이머를 만들 수 없습니다.",
                    "Couldn't create the recording timer.",
                    "録画タイマーを作成できません。",
                    "无法创建录制计时器。"
                )
                .into());
            }
        } else if msg == WM_ENDSESSION && id != 0 {
            // 응답하면 Windows가 곧 프로세스를 끝내므로 저장을 마칠 때까지 기다린다.
            self.worker = None;
            return Ok(true);
        } else if matches!(msg, WM_CLOSE | WM_DISPLAYCHANGE)
            || (msg == WM_COMMAND && button == IDCANCEL.0)
        {
            let Some(worker) = &self.worker else {
                return Ok(true);
            };
            if !self.saving {
                worker.send(Command::Stop);
                self.saving = true;
                label(
                    h,
                    1310,
                    tr!(
                        "MP4 저장 중…",
                        "Saving MP4…",
                        "MP4 を保存中…",
                        "正在保存 MP4…"
                    ),
                );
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
            if let Some(text) = dialog_text(if self.paused {
                "재개"
            } else {
                "일시정지"
            }) {
                label(h, 1311, text);
            }
        } else if msg == WM_TIMER && id == 1 {
            if self.worker.is_none() {
                let delay = if self.options.countdown { 3u64 } else { 0 };
                let left = delay.saturating_sub(self.start.elapsed().as_secs());
                if left > 0 {
                    label(
                        h,
                        1310,
                        &trf!(
                            "{left}초 후 녹화 시작",
                            "Recording starts in {left} s",
                            "{left}秒後に録画開始",
                            "{left} 秒后开始录制"
                        ),
                    );
                    return Ok(false);
                }
                self.worker =
                    Some(Recorder::start(self.options, self.path.clone())?);
                if let Some(text) = dialog_text("중지 및 저장") {
                    label(h, IDCANCEL.0, text);
                }
                enable(h, 1311, true);
            }
            if let Some(worker) = &mut self.worker {
                if let Some(result) = worker.result() {
                    result?;
                    return Ok(true);
                }
                if !self.saving {
                    let t = worker.seconds();
                    label(
                        h,
                        1310,
                        &status(
                            self.paused,
                            self.options.system,
                            self.options.mic,
                            t,
                        ),
                    );
                }
            }
        }
        Ok(false)
    }
}

pub fn run(
    host: Rect,
    options: Options,
    path: PathBuf,
) -> Result<bool, String> {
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
pub fn probe(
    owner: HWND,
    host: Rect,
    area: Option<Rect>,
    split: Option<u32>,
) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    struct Probe<'a>(Setup<'a>, bool);
    impl Dialog for Probe<'_> {
        fn event(
            &mut self,
            h: HWND,
            msg: u32,
            id: usize,
        ) -> Result<bool, String> {
            if msg == WM_INITDIALOG {
                self.0.event(h, msg, id)?;
                let checked =
                    |n| unsafe { IsDlgButtonChecked(h, n) == BST_CHECKED.0 };
                self.1 = checked(1301) == self.0.selection.is_some()
                    && checked(1300) != checked(1301)
                    && checked(1304)
                    && checked(1305)
                    && !checked(1306)
                    && !checked(1307)
                    && checked(1308) == self.0.checks.1.is_none()
                    && checked(1308) != checked(1309);
                // 분을 고치면 나눠 저장으로 바뀌고, 비우면 시작할 수 없다.
                // 비운 채 영역을 지정하러 가면 기본값으로 나눠 저장을 유지한다.
                for (minutes, valid, kept) in
                    [(w!(""), false, MINUTES), (w!("25"), true, 25)]
                {
                    unsafe { SetDlgItemTextW(h, 1312, minutes) }
                        .map_err(|e| e.to_string())?;
                    let edited = EN_CHANGE as usize;
                    self.0.event(h, WM_COMMAND, 1312 | edited << 16)?;
                    let start = unsafe { GetDlgItem(Some(h), IDOK.0) }
                        .map_err(|e| e.to_string())?;
                    self.0.event(h, WM_COMMAND, 1303)?;
                    self.1 &= checked(1309)
                        && unsafe { IsWindowEnabled(start) }.as_bool() == valid
                        && matches!(
                            self.0.choice,
                            Choice::Pick((_, Some(m))) if m == kept
                        );
                }
                return Ok(true);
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
            checks: ([true, true, false, false], split),
            choice: Choice::Cancel,
        },
        false,
    );
    modal(Some(owner), 104, &mut probe)?;
    if !probe.1
        || !matches!(
            probe.0.choice,
            Choice::Pick(([true, true, false, false], Some(25)))
        )
    {
        return Err("녹화 기본 설정이 올바르지 않습니다.".into());
    }
    Ok(())
}
