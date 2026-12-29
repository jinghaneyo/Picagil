use picagil::i18n::{self, Lang};
use picagil::{tr, trf};
use std::{cell::RefCell, task::Poll, time::Instant};

use picagil::{
    clipboard::{CopyError, PreparedDib},
    editor::Editor,
    model::{Point, Rect, TextStyle, Tile, Tool},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, UpdateWindow,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::{Ime::ImmGetVirtualKey, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, Result as WinResult, w},
};
use windows_numerics::Matrix3x2;

use crate::{
    dialogs,
    live_panel::{self, LIVE_RESULT},
    native_edit::EDIT_EVENT,
    render::{Graphics, Preview, paint_splash, splash_layout},
    shortcut_dialog,
    shortcuts::Shortcuts,
    text_box::{Grip, MAX_FONT, MIN_FONT, TextDrag},
    toolbar::{Action, Toolbar},
    update::StartupCheck,
    update_install::InstalledUpdate,
};

#[path = "text_session.rs"]
mod text_session;
use text_session::ActiveText;

const RETRY_TIMER: usize = 1;
const CARET_TIMER: usize = 2;
const SPLASH_TIMER: usize = 3;
const UPDATE_TIMER: usize = 4;
const SPLASH_MS: u32 = 1_000;
const SHOW_SETTINGS: u32 = WM_APP + 11;
const CLASS: windows::core::PCWSTR = w!("PicagilOverlay");

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;

fn capture_live_frame() -> Result<Vec<Tile>, String> {
    // 숨긴 창이 화면 합성에서 빠진 직후 원본을 한 번만 읽는다.
    unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.map_err(|e| {
        trf!(
            "실화면을 준비하지 못했습니다. {e}",
            "Couldn't prepare the live screen. {e}",
            "ライブ画面を準備できませんでした。{e}",
            "无法准备实时画面。{e}"
        )
    })?;
    picagil::capture::capture_desktop()
}

type Publish = fn(&mut PreparedDib, HWND) -> Result<(), CopyError>;

// 창과 Direct2D 자원은 창을 만든 스레드에서만 사용한다.
thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Monitor {
    preview: Preview,
    window: Window,
    bounds: Rect,
    dpi: f32,
}

struct PendingCopy {
    dib: PreparedDib,
    remaining: u8,
    exit_after_copy: bool,
}

#[derive(PartialEq, Eq)]
enum Splash {
    Pending,
    Visible { since: Instant, animated: bool },
    Hidden,
}

fn splash_animation_enabled() -> bool {
    let mut enabled = 0i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
        && enabled != 0
}

struct Session {
    // 입력 컨트롤을 부모 창보다 먼저 해제한다.
    active: Option<ActiveText>,
    text_drag: Option<TextDrag>,
    text_style: TextStyle,
    dialog: Option<Action>,
    record_checks: Option<crate::record_dialog::Checks>,
    live: Option<Window>,
    capture_frame: fn() -> Result<Vec<Tile>, String>,
    shortcuts: Shortcuts,
    custom_colors: [COLORREF; 16],
    monitors: Vec<Monitor>,
    primary: usize,
    splash: Splash,
    graphics: Graphics,
    tiles: Vec<Tile>,
    editor: Editor,
    toolbar: Toolbar,
    publish: Publish,
    pending: Option<PendingCopy>,
    update_check: Option<StartupCheck>,
    update_available: Option<String>,
    notice: Option<String>,
    fatal: Option<String>,
    closing: bool,
}

pub fn run(tiles: Vec<Tile>) -> Result<(), String> {
    let mut session =
        Session::new(tiles, PreparedDib::try_publish).map_err(|e| {
            trf!(
                "편집 창을 준비하지 못했습니다. {e}",
                "Couldn't prepare the editing window. {e}",
                "編集ウィンドウを準備できませんでした。{e}",
                "无法准备编辑窗口。{e}"
            )
        })?;
    match Shortcuts::load() {
        Ok(keys) => session.shortcuts = keys,
        Err(reason) => {
            session.notice = Some(trf!(
                "기본 단축키를 사용합니다. {reason}",
                "Using default shortcuts. {reason}",
                "既定のショートカットを使用します。{reason}",
                "将使用默认快捷键。{reason}"
            ))
        }
    }
    let windows: Vec<_> = session.monitors.iter().map(|m| m.window.0).collect();
    let active = session.owner();
    SESSION.with(|cell| cell.replace(Some(session)));
    unsafe {
        for &hwnd in &windows {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        let _ = SetForegroundWindow(active);
        let _ = SetFocus(Some(active));
        for hwnd in windows {
            let _ = UpdateWindow(hwnd);
        }
    }
    SESSION.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut()
            && !app.closing
            && let Ok(check) = StartupCheck::start()
            && unsafe { SetTimer(Some(active), UPDATE_TIMER, 200, None) } != 0
        {
            app.update_check = Some(check);
        }
    });
    let mut message = MSG::default();
    let mut result = Ok(());
    loop {
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            -1 => {
                result = Err(
                    trf!("창 메시지를 읽지 못했습니다. {}", "Couldn't read window messages. {}", "ウィンドウメッセージを読み取れませんでした。{}", "无法读取窗口消息。{}";
                        Error::from_thread()
                    ),
                );
                break;
            }
            0 => break,
            _ => dispatch_input(&mut message),
        }
    }
    // 창 소멸 중에도 Windows가 콜백을 보낼 수 있으므로 먼저 세션을 분리한다.
    if let Some(mut session) = SESSION.with(|cell| cell.take()) {
        session.stop_retry();
        session.release_mouse();
        if let Some(error) = session.fatal.take() {
            result = Err(error);
        }
    }
    result
}

// 설정 창의 입력란 순서와 동일하다. 기존 S, T, Enter는 별도로 유지한다.
const SHORTCUT_ACTIONS: [Action; 8] = [
    Action::Tool(Tool::Select),
    Action::Tool(Tool::Rectangle),
    Action::Tool(Tool::Text),
    Action::Tool(Tool::Ellipse),
    Action::Tool(Tool::Arrow),
    Action::Tool(Tool::Pen),
    Action::CopyOnly,
    Action::Copy,
];

fn dispatch_input(message: &mut MSG) {
    let mut translate = true;
    if matches!(
        message.message,
        WM_KEYDOWN
            | WM_KEYUP
            | WM_CHAR
            | WM_IME_CHAR
            | WM_SYSKEYDOWN
            | WM_SYSKEYUP
    ) {
        let (overlay, input) = SESSION.with(|cell| {
            let session = cell.borrow();
            let Some(app) = session.as_ref().filter(|s| {
                !s.closing && s.dialog.is_none() && s.live.is_none()
            }) else {
                return (false, None);
            };
            (
                app.monitors.iter().any(|m| m.window.0 == message.hwnd),
                app.active.as_ref().map(|a| a.input.hwnd()),
            )
        });
        if matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN)
            && (overlay || input == Some(message.hwnd))
        {
            let ime = message.wParam.0 == VK_PROCESSKEY.0 as usize;
            let key = if ime {
                VIRTUAL_KEY(unsafe { ImmGetVirtualKey(message.hwnd) } as u16)
            } else {
                VIRTUAL_KEY(message.wParam.0 as u16)
            };
            let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
            let ctrl = down(VK_CONTROL);
            let shift = down(VK_SHIFT);
            let alt = down(VK_MENU)
                || (message.message == WM_SYSKEYDOWN
                    && message.lParam.0 & (1 << 29) != 0);
            // 문자 변환 전에 처리해 글상자에 단축키의 제어 문자가 남지 않게 한다.
            // 편집 중에는 일반 문자, Shift 입력과 AltGr 조합을 입력기에 맡긴다.
            let text_clipboard =
                ctrl && !shift && !alt && [VK_C, VK_X, VK_V].contains(&key);
            let editing_text = input.is_some()
                && !(VK_F1.0..=VK_F12.0).contains(&key.0)
                && ((!ctrl && !alt) || (ctrl && alt) || text_clipboard);
            if !editing_text
                && !down(VK_LWIN)
                && !down(VK_RWIN)
                && SESSION.with(|cell| {
                    let mut session = cell.borrow_mut();
                    let Some(app) = session.as_mut() else {
                        return false;
                    };
                    let Some(index) =
                        app.shortcuts.lookup(key.0, ctrl, shift, alt)
                    else {
                        return false;
                    };
                    if message.lParam.0 & (1 << 30) == 0
                        && !app.interacting()
                        && app.pending.is_none()
                    {
                        app.action(SHORTCUT_ACTIONS[index]);
                    }
                    true
                })
            {
                return;
            }
            if ime && !alt {
                let fixed = match (input.is_some(), ctrl) {
                    _ if [VK_RETURN, VK_ESCAPE, VK_TAB].contains(&key) => true,
                    (true, true) => {
                        [VK_A, VK_B, VK_I, VK_U, VK_Y, VK_Z, VK_0, VK_NUMPAD0]
                            .contains(&key)
                    }
                    (false, true) => {
                        [VK_Y, VK_Z, VK_0, VK_NUMPAD0].contains(&key)
                    }
                    (false, false) => !shift && [VK_T, VK_S].contains(&key),
                    _ => false,
                };
                if fixed {
                    message.wParam = WPARAM(key.0 as usize);
                    translate = false;
                }
            }
        }
        // 다른 모니터의 창에 먼저 도착한 문자도 현재 편집기에 한 번만 전달한다.
        if overlay && let Some(child) = input {
            unsafe {
                let _ = SetFocus(Some(child));
            }
            message.hwnd = child;
        }
    }
    unsafe {
        if translate {
            let _ = TranslateMessage(message);
        }
        DispatchMessageW(message);
    }
    // 메뉴는 열려 있는 동안 받은 종료 메시지를 꺼내 버리므로 다시 넣는다.
    if SESSION
        .with(|cell| cell.borrow().as_ref().is_some_and(|app| app.closing))
    {
        unsafe { PostQuitMessage(0) };
    }
}

impl Session {
    fn new(tiles: Vec<Tile>, publish: Publish) -> WinResult<Self> {
        let mut pointer = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pointer) };
        let primary = tiles
            .iter()
            .position(|t| t.bounds.contains(point(pointer)))
            .unwrap_or(0);
        let graphics = Graphics::new()?;
        let instance = unsafe { GetModuleHandleW(None)? }.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            lpszClassName: CLASS,
            hIcon: unsafe {
                LoadIconW(Some(instance), windows::core::PCWSTR(101 as _))?
            },
            hInstance: instance,
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return Err(Error::from_thread());
        }
        let mut monitors = Vec::with_capacity(tiles.len());
        for tile in &tiles {
            let bounds = tile.bounds;
            let window = Window(unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    CLASS,
                    w!("Picagil"),
                    WS_POPUP,
                    bounds.left,
                    bounds.top,
                    bounds.width(),
                    bounds.height(),
                    None,
                    None,
                    Some(instance),
                    None,
                )?
            });
            let dpi =
                unsafe { GetDpiForWindow(window.0) }.max(96) as f32 / 96.0;
            let preview = Preview::new(&graphics, window.0, bounds, false)
                .or_else(|_| Preview::new(&graphics, window.0, bounds, true))?;
            monitors.push(Monitor {
                preview,
                window,
                bounds,
                dpi,
            });
        }
        let toolbar =
            Toolbar::new(monitors[primary].bounds, monitors[primary].dpi);
        let editor = Editor::new(tiles.iter().map(|t| t.bounds).collect());
        Ok(Self {
            active: None,
            text_drag: None,
            text_style: TextStyle::default(),
            dialog: None,
            record_checks: None,
            live: None,
            capture_frame: capture_live_frame,
            shortcuts: Shortcuts::default(),
            custom_colors: [COLORREF(0xffffff); 16],
            monitors,
            primary,
            splash: Splash::Pending,
            graphics,
            tiles,
            editor,
            toolbar,
            publish,
            pending: None,
            update_check: None,
            update_available: None,
            notice: None,
            fatal: None,
            closing: false,
        })
    }

    fn owner(&self) -> HWND {
        self.monitors[self.primary].window.0
    }

    // 도구막대를 다른 모니터로 옮겨도 타이머와 클립보드를 소유한 창은 유지한다.
    fn toolbar_monitor(&self) -> &Monitor {
        self.monitors
            .iter()
            .find(|m| m.bounds == self.toolbar.bounds)
            .unwrap_or(&self.monitors[self.primary])
    }

    fn move_toolbar(&mut self, point: Point) {
        if let Some(m) = self.monitors.iter().find(|m| m.bounds.contains(point))
        {
            self.toolbar.move_to(point, m.bounds, m.dpi);
            self.repaint();
        }
    }

    fn repaint(&self) {
        for monitor in &self.monitors {
            unsafe {
                let _ = InvalidateRect(Some(monitor.window.0), None, false);
            }
        }
    }

    fn stop_update_check(&mut self) {
        if self.update_check.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(self.owner()), UPDATE_TIMER);
            }
        }
    }

    fn selection_buttons(&self) -> Option<(Rect, [(Action, Rect); 2])> {
        let selection = self.editor.copy_rect()?;
        let view = &self.editor.view;
        let a = view
            .to_screen(Point::new(selection.left as f64, selection.top as f64));
        let b = view.to_screen(Point::new(
            selection.right as f64,
            selection.bottom as f64,
        ));
        let screen = Rect::new(
            a.x.floor() as i32,
            a.y.floor() as i32,
            b.x.ceil() as i32,
            b.y.ceil() as i32,
        );
        let (monitor, visible) = self
            .monitors
            .iter()
            .filter_map(|m| screen.intersection(m.bounds).map(|r| (m, r)))
            .max_by_key(|(_, r)| (r.right, r.bottom))?;
        let corner = Point::new(visible.right as f64, visible.bottom as f64);
        Some((
            monitor.bounds,
            self.toolbar
                .selection_buttons(monitor.bounds, corner, monitor.dpi),
        ))
    }

    fn hit(&self, p: Point) -> Option<Action> {
        // 세로 화면에서 시작 안내에 가려진 버튼은 첫 드래그를 가로채지 않는다.
        if matches!(self.splash, Splash::Visible { .. }) {
            let m = &self.monitors[self.primary];
            if splash_layout(m.bounds, m.dpi).0.contains(p) {
                return None;
            }
        }
        self.toolbar.hit(p).or_else(|| {
            self.selection_buttons()?
                .1
                .into_iter()
                .find(|(_, r)| r.contains(p))
                .map(|(action, _)| action)
        })
    }

    fn paint(&mut self, index: usize) -> WinResult<()> {
        let buttons = self.selection_buttons();
        let style = self.font_style().clone();
        let draft = self.active.as_ref().map(|a| &a.draft);
        let monitor = &mut self.monitors[index];
        let bounds = monitor.bounds;
        let dpi = monitor.dpi;
        let show_splash =
            index == self.primary && self.splash != Splash::Hidden;
        let animated = match self.splash {
            Splash::Pending if show_splash => splash_animation_enabled(),
            Splash::Visible { animated, .. } => animated,
            _ => false,
        };
        let progress = match self.splash {
            Splash::Visible {
                since,
                animated: true,
            } => since.elapsed().as_secs_f32() * 1000.0 / SPLASH_MS as f32,
            Splash::Pending if animated => 0.0,
            _ => 0.5,
        };
        let paint_ui = |canvas: &crate::render::Canvas| {
            if bounds == self.toolbar.bounds
                && let Some(tag) = &self.update_available
            {
                self.toolbar.paint_update_hint(
                    canvas,
                    &self.graphics,
                    &self.editor,
                    tag,
                );
            }
            if let Some((host, buttons)) = buttons
                && bounds == host
            {
                self.toolbar.paint_selection_buttons(
                    canvas,
                    &self.graphics,
                    bounds,
                    buttons,
                );
            }
            if bounds != self.toolbar.bounds {
                return;
            }
            self.toolbar.paint(
                canvas,
                &self.graphics,
                &self.editor,
                bounds,
                &style,
            );
            if let Some(notice) = &self.notice {
                let button_top = buttons
                    .filter(|(host, pair)| {
                        *host == bounds
                            && pair[0].1.bottom
                                > bounds.bottom - (60.0 * dpi).ceil() as i32
                    })
                    .map(|(_, pair)| pair[0].1.top);
                let (scale, r) = self.toolbar.notice_layout(bounds, button_top);
                canvas.transform(Matrix3x2::scale(scale, scale));
                canvas.panel(r, 10.0, 0x401923, 0.98);
                canvas.text(notice, r, &self.graphics.label, 0xffe9ec);
            }
            if show_splash {
                paint_splash(canvas, &self.graphics, bounds, dpi, progress);
            }
        };
        if monitor
            .preview
            .paint(
                &self.graphics,
                &self.tiles,
                &self.editor,
                draft,
                dpi,
                paint_ui,
            )
            .is_err()
        {
            // 장치가 사라지면 원본과 편집 상태를 유지한 채 소프트웨어 타깃으로 재생성한다.
            monitor.preview =
                Preview::new(&self.graphics, monitor.window.0, bounds, true)?;
            monitor.preview.paint(
                &self.graphics,
                &self.tiles,
                &self.editor,
                draft,
                dpi,
                paint_ui,
            )?;
        }
        // 첫 프레임을 그린 뒤부터 시간을 재고, 다시 그릴 때는 연장하지 않는다.
        if show_splash && self.splash == Splash::Pending {
            let interval = if animated { 20 } else { SPLASH_MS };
            if unsafe {
                SetTimer(Some(self.owner()), SPLASH_TIMER, interval, None)
            } != 0
            {
                self.splash = Splash::Visible {
                    since: Instant::now(),
                    animated,
                };
            } else {
                self.dismiss_splash();
            }
        }
        Ok(())
    }

    fn dismiss_splash(&mut self) {
        if self.splash == Splash::Hidden {
            return;
        }
        let owner = self.owner();
        unsafe {
            if matches!(self.splash, Splash::Visible { .. }) {
                let _ = KillTimer(Some(owner), SPLASH_TIMER);
            }
            let _ = InvalidateRect(Some(owner), None, false);
        }
        self.splash = Splash::Hidden;
    }

    fn release_mouse(&self) {
        unsafe {
            if self.monitors.iter().any(|m| m.window.0 == GetCapture()) {
                let _ = ReleaseCapture();
            }
        }
    }

    fn close(&mut self) {
        self.closing = true;
        self.stop_update_check();
        self.stop_retry();
        self.release_mouse();
        unsafe { PostQuitMessage(0) };
    }

    fn restart(&mut self, installed: InstalledUpdate) {
        // 새 프로세스가 시작하며 캡처하는 화면에서 현재 편집 창을 제외한다.
        for monitor in &self.monitors {
            unsafe {
                let _ = ShowWindow(monitor.window.0, SW_HIDE);
            }
        }
        let launch = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }
            .map_err(|e| e.to_string())
            .and_then(|_| installed.restart());
        match launch {
            Ok(()) => self.close(),
            Err(error) => {
                self.notice = Some(trf!(
                    "업데이트 완료 · 재시작 실패: {error}",
                    "Updated, but restart failed: {error}",
                    "更新完了 · 再起動に失敗: {error}",
                    "更新完成 · 重启失败：{error}"
                ));
                self.show_editor();
            }
        }
    }

    fn stop_retry(&mut self) {
        if self.pending.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(self.owner()), RETRY_TIMER);
            }
        }
    }

    fn start_copy(&mut self, region: Rect, exit_after_copy: bool) {
        if self.active.is_some() || self.interacting() || self.pending.is_some()
        {
            return;
        }
        self.notice = None;
        let dib = self
            .graphics
            .compose(&self.tiles, &self.editor.marks, region)
            .map_err(|e| {
                trf!(
                    "복사할 이미지를 합성할 수 없습니다. {e}",
                    "Couldn't compose the image to copy. {e}",
                    "コピーする画像を合成できません。{e}",
                    "无法合成要复制的图像。{e}"
                )
            })
            .and_then(|image| PreparedDib::new(&image));
        match dib {
            Ok(dib) => {
                self.pending = Some(PendingCopy {
                    dib,
                    remaining: 6,
                    exit_after_copy,
                });
                self.try_copy();
            }
            Err(reason) => self.copy_failed(reason),
        }
    }

    fn try_copy(&mut self) {
        let owner = self.owner();
        let Some(copy) = self.pending.as_mut() else {
            return;
        };
        match (self.publish)(&mut copy.dib, owner) {
            Ok(()) if copy.exit_after_copy => self.close(),
            Ok(()) => self.stop_retry(),
            Err(CopyError::Busy) => {
                if copy.remaining > 0
                    && unsafe { SetTimer(Some(owner), RETRY_TIMER, 60, None) }
                        != 0
                {
                    copy.remaining -= 1;
                } else {
                    self.copy_failed(
                        tr!("클립보드를 열 수 없습니다. 잠시 후 복사 버튼을 다시 누르세요.", "Couldn't open the clipboard. Wait a moment and copy again.", "クリップボードを開けません。しばらくしてからもう一度コピーしてください。", "无法打开剪贴板。请稍后再次点击复制。").into(),
                    );
                }
            }
            Err(CopyError::Failed(reason)) => self.copy_failed(reason),
        }
    }

    fn copy_failed(&mut self, reason: String) {
        self.stop_retry();
        self.notice = Some(reason);
        self.toolbar.visible = true;
        self.repaint();
    }

    fn interacting(&self) -> bool {
        self.editor.dragging()
            || self.editor.panning()
            || self.text_drag.is_some()
            || self.toolbar.pressed.is_some()
    }

    fn enter_live(&mut self) {
        let panel = match live_panel::create(self.owner(), self.toolbar.bounds)
        {
            Ok(hwnd) => Window(hwnd),
            Err(reason) => {
                self.notice = Some(reason);
                self.repaint();
                return;
            }
        };
        if let Some(active) = &self.active {
            active.input.complete_ime();
            self.sync_text();
        }
        self.toolbar.hover = None;
        unsafe {
            for m in &self.monitors {
                let _ = ShowWindow(m.window.0, SW_HIDE);
            }
            let _ = ShowWindow(panel.0, SW_SHOWNOACTIVATE);
        }
        self.live = Some(panel);
    }

    fn replace_capture(&mut self) -> Result<(), String> {
        let tiles = (self.capture_frame)()?;
        if tiles.len() != self.monitors.len()
            || self
                .monitors
                .iter()
                .any(|m| !tiles.iter().any(|t| t.bounds == m.bounds))
        {
            return Err(tr!(
                "모니터 구성이 바뀌었습니다. 다시 실행하세요.",
                "The monitor setup changed. Please restart Picagil.",
                "モニター構成が変わりました。もう一度起動してください。",
                "显示器配置已更改。请重新运行。"
            )
            .into());
        }
        // 모든 모니터를 확보한 뒤에만 이전 작업을 새 원본으로 교체한다.
        self.finish_text(false);
        self.editor
            .reset_for_capture(tiles.iter().map(|t| t.bounds).collect());
        self.tiles = tiles;
        for m in &mut self.monitors {
            m.preview.clear_capture();
        }
        self.update_toolbar();
        Ok(())
    }

    fn leave_live(&mut self, capture: bool) {
        let Some(panel) = self.live.take() else {
            return;
        };
        unsafe {
            let _ = ShowWindow(panel.0, SW_HIDE);
        }
        if capture {
            let still_visible = unsafe {
                IsWindowVisible(panel.0).as_bool()
                    || self
                        .monitors
                        .iter()
                        .any(|m| IsWindowVisible(m.window.0).as_bool())
            };
            self.notice = if still_visible {
                Some(tr!("캡처 창을 숨길 수 없습니다. 다시 시도하세요.", "Couldn't hide the capture window. Please try again.", "キャプチャウィンドウを非表示にできません。もう一度お試しください。", "无法隐藏截图窗口。请重试。").into())
            } else {
                self.replace_capture().err()
            };
        }
        drop(panel);
        self.show_editor();
    }

    fn show_editor(&mut self) {
        unsafe {
            for m in &self.monitors {
                let _ = ShowWindow(m.window.0, SW_SHOWNOACTIVATE);
            }
            let host = self.toolbar_monitor().window.0;
            let _ = SetForegroundWindow(host);
            let _ = SetFocus(Some(host));
        }
        self.refocus_text();
        self.repaint();
    }

    fn set_language(&mut self, lang: Lang) {
        let previous = i18n::current();
        i18n::set(lang);
        if let Err(error) = self.graphics.reload_fonts() {
            i18n::set(previous);
            self.notice = Some(error.to_string());
            return;
        }
        // 사용자가 글꼴을 고르지 않았을 때만 새 언어의 기본 글꼴로 바꾼다.
        if self.text_style.font == previous.font() {
            self.text_style.font = lang.font().to_owned();
        }
        self.notice = dialogs::save_language(lang).err();
    }

    fn toggle_toolbar(&mut self) {
        self.toolbar.visible = !self.toolbar.visible;
        self.toolbar.hover = None;
        self.repaint();
    }

    fn action(&mut self, action: Action) {
        self.dismiss_splash();
        if action == Action::Close {
            return self.close();
        }
        if self.pending.is_some() || !self.toolbar.enabled(action, &self.editor)
        {
            return;
        }
        self.notice = None;
        if action == Action::Update {
            self.stop_update_check();
            self.update_available = None;
        }
        if action != Action::Record {
            self.record_checks = None;
        }
        match action {
            Action::Live => return self.enter_live(),
            Action::Tool(tool) => {
                if tool != Tool::Text {
                    self.finish_text(true);
                }
                self.editor.set_tool(tool);
                self.update_toolbar();
            }
            Action::Width(w) => self.editor.style.width = w as f32,
            Action::Color(rgb) if self.editor.tool == Tool::Text => {
                self.change_font(|s| s.color = rgb)
            }
            Action::Color(rgb) => self.editor.style.color = rgb,
            Action::Record
            | Action::Update
            | Action::Shortcuts
            | Action::Language
            | Action::PickColor
            | Action::Font
            | Action::Size(0) => {
                if let Some(a) = &self.active {
                    a.input.complete_ime();
                    self.sync_text();
                }
                self.dialog = Some(action);
                let host = self.toolbar_monitor().window.0;
                if unsafe {
                    PostMessageW(
                        Some(host),
                        SHOW_SETTINGS,
                        WPARAM(0),
                        LPARAM(0),
                    )
                }
                .is_err()
                {
                    self.dialog = None;
                    self.notice = Some(
                        tr!(
                            "설정 창을 열 수 없습니다.",
                            "Couldn't open the settings window.",
                            "設定ウィンドウを開けません。",
                            "无法打开设置窗口。"
                        )
                        .into(),
                    );
                }
            }
            Action::Size(delta) => self.change_font(|s| {
                s.size = s
                    .size
                    .saturating_add_signed(delta)
                    .clamp(MIN_FONT, MAX_FONT)
            }),
            Action::Bold => self.change_font(|s| s.bold = !s.bold),
            Action::Italic => self.change_font(|s| s.italic = !s.italic),
            Action::Underline => {
                self.change_font(|s| s.underline = !s.underline)
            }
            Action::Align(align) => self.change_font(|s| s.align = align),
            Action::FinishText => self.finish_text(true),
            Action::DeleteText => self.delete_text(),
            Action::Undo | Action::Redo if self.active.is_some() => {
                self.restore_draft(action == Action::Redo);
            }
            Action::Undo => self.editor.undo(),
            Action::Redo => self.editor.redo(),
            Action::ResetZoom => {
                self.editor.reset_view();
                self.position_ime();
            }
            Action::Copy | Action::SelectionCopyAndExit | Action::CopyOnly => {
                if let Some(selection) = self.editor.copy_rect() {
                    self.start_copy(selection, action != Action::CopyOnly);
                }
                return;
            }
            Action::CopyFullScreen => {
                return self.start_copy(self.editor.bounds(), true);
            }
            Action::MoveToolbar | Action::Close => return,
        }
        self.refocus_text();
        self.repaint();
    }

    fn key(&mut self, key: u16) {
        if key == VK_ESCAPE.0 {
            if self.record_checks.take().is_some() {
                self.editor.cancel_drag();
                self.toolbar.pressed = None;
                self.toolbar.cancel_move();
            } else if self.pending.is_some() {
                self.stop_retry();
            } else if self.interacting() {
                self.cancel_text_drag();
                self.editor.cancel_drag();
                self.toolbar.cancel_move();
                self.toolbar.pressed = None;
            } else if self.active.is_some() {
                self.finish_text(false);
            } else if self.editor.esc() {
                return self.close();
            }
            self.update_toolbar();
            self.release_mouse();
            self.notice = None;
            self.repaint();
            return;
        }
        if self.interacting() || self.pending.is_some() {
            return;
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        if let Some(a) = &self.active {
            // 다른 모니터의 창이 활성화된 순간에도 편집 키를 복사 명령으로 해석하지 않는다.
            a.input.focus();
            unsafe {
                SendMessageW(
                    a.input.hwnd(),
                    WM_KEYDOWN,
                    Some(WPARAM(key as usize)),
                    Some(LPARAM(0)),
                );
            }
            return;
        }
        if unsafe { GetKeyState(VK_MENU.0 as i32) } < 0 {
            return;
        }
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        match (key, ctrl) {
            (k, true) if k == VK_Y.0 || (k == VK_Z.0 && shift) => {
                self.action(Action::Redo)
            }
            (k, true) if k == VK_Z.0 => self.action(Action::Undo),
            (k, true) if k == VK_0.0 || k == VK_NUMPAD0.0 => {
                self.action(Action::ResetZoom)
            }
            (k, false) if k == VK_S.0 && !shift => {
                self.action(Action::Tool(Tool::Select))
            }
            (k, false) if k == VK_T.0 && !shift => {
                self.action(Action::Tool(Tool::Text))
            }
            (k, false) if k == VK_RETURN.0 => self.action(Action::Copy),
            (k, false) if k == VK_TAB.0 => self.toggle_toolbar(),
            _ => {}
        }
    }

    fn set_cursor(&self, p: Point, dpi: f32) {
        let id = if self.editor.panning()
            || self.toolbar.pressed == Some(Action::MoveToolbar)
        {
            IDC_SIZEALL
        } else if self.editor.dragging() {
            IDC_CROSS
        } else if let Some(action) = self.hit(p) {
            if action == Action::MoveToolbar {
                IDC_SIZEALL
            } else if self.toolbar.enabled(action, &self.editor) {
                IDC_HAND
            } else {
                IDC_ARROW
            }
        } else {
            match self.grip_at(p, dpi) {
                Some(Grip::Move) => IDC_SIZEALL,
                Some(Grip::Resize(0, _)) => IDC_SIZENS,
                Some(Grip::Resize(_, 0)) => IDC_SIZEWE,
                Some(Grip::Resize(x, y)) if x == y => IDC_SIZENWSE,
                Some(Grip::Resize(_, _)) => IDC_SIZENESW,
                None if self.editor.tool == Tool::Text
                    || (self.editor.tool != Tool::Select
                        && self.editor.text_at(p).is_some()) =>
                {
                    IDC_IBEAM
                }
                None => IDC_CROSS,
            }
        };
        unsafe {
            if let Ok(cursor) = LoadCursorW(None, id) {
                SetCursor(Some(cursor));
            }
        }
    }

    fn pointer(&mut self, hwnd: HWND, msg: u32, p: Point, dpi: f32) {
        let hit = self.hit(p);
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
            self.dismiss_splash();
        }
        match msg {
            WM_RBUTTONDOWN => {
                if self.interacting()
                    || hit.is_some()
                    || self.pending.is_some()
                    || !self.editor.begin_pan(p)
                {
                    return;
                }
                unsafe {
                    SetCapture(hwnd);
                }
                self.toolbar.hover = None;
                self.set_cursor(p, dpi);
            }
            WM_RBUTTONUP if self.editor.panning() => {
                self.editor.pan_to(p);
                self.editor.end_pan();
                self.release_mouse();
                self.set_cursor(p, dpi);
                self.refocus_text();
                self.repaint();
            }
            WM_LBUTTONDOWN => {
                if self.interacting() {
                    return;
                }
                self.editor.clear_wheel();
                if self.pending.is_some() && hit != Some(Action::Close) {
                    return;
                }
                if let Some(action) = hit {
                    if !self.toolbar.enabled(action, &self.editor) {
                        return;
                    }
                    if action == Action::MoveToolbar {
                        self.toolbar.begin_move(p);
                    }
                    self.toolbar.pressed = hit;
                    self.toolbar.hover = hit;
                } else {
                    self.notice = None;
                    if !self.text_down(hwnd, p, dpi) && !self.editor.begin(p) {
                        return;
                    }
                    self.toolbar.hover = None;
                }
                unsafe {
                    SetCapture(hwnd);
                }
                self.repaint();
            }
            WM_MOUSEMOVE => {
                if self.toolbar.pressed == Some(Action::MoveToolbar) {
                    self.move_toolbar(p);
                } else if self.editor.panning() {
                    self.editor.pan_to(p);
                    self.position_ime();
                    self.repaint();
                } else if self.text_drag.is_some() {
                    self.drag_text(p);
                } else if self.editor.dragging() {
                    self.editor.drag(p);
                    self.repaint();
                } else if self.toolbar.hover != hit {
                    self.toolbar.hover = hit;
                    self.repaint();
                }
            }
            WM_LBUTTONUP if !self.editor.panning() => {
                let pressed = self.toolbar.pressed.take();
                if pressed == Some(Action::MoveToolbar) {
                    self.move_toolbar(p);
                    self.toolbar.end_move();
                } else if self.text_drag.is_some() {
                    self.drag_text(p);
                    self.finish_text_drag();
                } else if self.editor.dragging() {
                    self.editor.finish(p);
                    if self.record_checks.is_some()
                        && self.editor.copy_rect().is_some()
                    {
                        self.release_mouse();
                        self.action(Action::Record);
                        return;
                    }
                }
                self.release_mouse();
                self.toolbar.hover = self.hit(p);
                if let Some(action) = pressed
                    && action != Action::MoveToolbar
                    && hit == Some(action)
                {
                    self.action(action);
                }
                if !self.closing && self.live.is_none() {
                    self.refocus_text();
                    self.repaint();
                }
            }
            _ => {}
        }
    }

    fn handle(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
        if self.closing {
            return;
        }
        if msg == WM_TIMER && wp.0 == UPDATE_TIMER && hwnd == self.owner() {
            if let Some(check) = &mut self.update_check
                && let Poll::Ready(tag) = check.poll()
            {
                self.stop_update_check();
                if let Some(tag) = tag {
                    self.update_available = Some(tag);
                    self.repaint();
                }
            }
            return;
        }
        if let Some(panel) = &self.live {
            if msg == LIVE_RESULT
                && hwnd == self.owner()
                && lp.0 == panel.0.0 as isize
            {
                self.leave_live(wp.0 == 1);
                return;
            }
            if !matches!(msg, WM_CLOSE | WM_DISPLAYCHANGE) {
                return;
            }
        }
        if self.dialog.is_some()
            && !matches!(msg, WM_PAINT | WM_CLOSE | WM_DISPLAYCHANGE)
        {
            return;
        }
        let Some(index) = self.monitors.iter().position(|m| m.window.0 == hwnd)
        else {
            return;
        };
        match msg {
            WM_PAINT => {
                if let Err(error) = self.paint(index) {
                    self.fatal = Some(trf!(
                        "화면을 그릴 수 없습니다. {error}",
                        "Couldn't draw the screen. {error}",
                        "画面を描画できません。{error}",
                        "无法绘制画面。{error}"
                    ));
                    self.close();
                }
            }
            WM_CLOSE => self.close(),
            WM_DISPLAYCHANGE => {
                self.fatal =
                    Some(tr!("모니터 구성이 변경되었습니다. 다시 실행해 화면을 캡처하세요.", "The monitor setup changed. Restart Picagil to capture the screen.", "モニター構成が変更されました。もう一度起動して画面をキャプチャしてください。", "显示器配置已更改。请重新运行并截取屏幕。").into());
                self.close();
            }
            WM_KEYDOWN if lp.0 & (1 << 30) == 0 => {
                self.dismiss_splash();
                self.key(wp.0 as u16);
            }
            EDIT_EVENT => self.text_event(lp.0, wp.0),
            WM_TIMER if wp.0 == SPLASH_TIMER && index == self.primary => {
                if let Splash::Visible { since, animated } = self.splash {
                    if !animated
                        || since.elapsed().as_millis() >= u128::from(SPLASH_MS)
                    {
                        self.dismiss_splash();
                    } else {
                        unsafe {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
            }
            WM_TIMER if wp.0 == CARET_TIMER => {
                if let Some(active) = self.active.as_mut() {
                    let draft = &mut active.draft;
                    if draft.selection.0 == draft.selection.1 {
                        draft.caret_on = !draft.caret_on;
                        self.repaint();
                    }
                }
            }
            WM_TIMER if wp.0 == RETRY_TIMER => self.try_copy(),
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                self.cancel_text_drag();
                self.editor.cancel_drag();
                self.toolbar.cancel_move();
                self.toolbar.pressed = None;
                if msg == WM_CANCELMODE {
                    self.release_mouse();
                }
                self.repaint();
            }
            WM_SETCURSOR => {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    self.set_cursor(point(pt), self.monitors[index].dpi);
                }
            }
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONDOWN
            | WM_RBUTTONUP => {
                let bounds = self.monitors[index].bounds;
                let local = mouse_position(lp);
                self.pointer(
                    hwnd,
                    msg,
                    Point::new(
                        local.x + bounds.left as f64,
                        local.y + bounds.top as f64,
                    ),
                    self.monitors[index].dpi,
                );
            }
            WM_MOUSEWHEEL => {
                // 휠은 창 내부가 아닌 화면 좌표로 도착한다.
                let p = mouse_position(lp);
                let hit = self.hit(p);
                self.dismiss_splash();
                if hit.is_some() || self.interacting() || self.pending.is_some()
                {
                    self.editor.clear_wheel();
                } else {
                    self.editor.wheel(p, (wp.0 >> 16) as i16 as i32);
                    self.position_ime();
                    self.repaint();
                }
            }
            _ => {}
        }
    }
}

// 공용 대화상자 자체가 Windows 메시지를 처리하므로 세션 대여를 풀고 창을 연다.
fn show_recording(hwnd: HWND) {
    use crate::record_dialog::{self, Choice};
    let (screens, host, selection, checks) = SESSION.with(|cell| {
        let mut session = cell.borrow_mut();
        let app = session.as_mut().unwrap();
        (
            app.monitors.iter().map(|m| m.bounds).collect::<Vec<_>>(),
            app.toolbar.bounds,
            app.editor.copy_rect(),
            app.record_checks.take(),
        )
    });
    let choice = record_dialog::choose(hwnd, &screens, host, selection, checks);
    let mut hidden = false;
    let outcome = match choice {
        Ok(Choice::Start(options, path)) => {
            let ready = SESSION.with(|cell| {
                let mut session = cell.borrow_mut();
                let app = session.as_mut().unwrap();
                if app.closing {
                    return false;
                }
                hidden = true;
                app.toolbar.hover = None;
                for m in &app.monitors {
                    unsafe {
                        let _ = ShowWindow(m.window.0, SW_HIDE);
                    }
                }
                app.monitors
                    .iter()
                    .all(|m| !unsafe { IsWindowVisible(m.window.0) }.as_bool())
            });
            if ready {
                record_dialog::run(host, options, path).map(|saved| {
                    saved.then(|| {
                        tr!(
                            "녹화 파일을 저장했습니다.",
                            "The recording was saved.",
                            "録画ファイルを保存しました。",
                            "录制文件已保存。"
                        )
                        .to_string()
                    })
                })
            } else {
                Err(tr!(
                    "편집 화면을 숨길 수 없습니다.",
                    "Couldn't hide the editing window.",
                    "編集画面を非表示にできません。",
                    "无法隐藏编辑界面。"
                )
                .into())
            }
        }
        Ok(Choice::Pick(checks)) => {
            SESSION.with(|cell| {
                let mut session = cell.borrow_mut();
                let app = session.as_mut().unwrap();
                app.action(Action::Tool(Tool::Select));
                app.record_checks = Some(checks);
            });
            Ok(Some(
                tr!(
                    "녹화 영역을 드래그하세요. Esc · 취소",
                    "Drag to choose the recording area. Esc · Cancel",
                    "録画する範囲をドラッグしてください。Esc · キャンセル",
                    "请拖动选择录制区域。Esc · 取消"
                )
                .into(),
            ))
        }
        Ok(Choice::Cancel) => Ok(None),
        Err(e) => Err(e),
    };
    SESSION.with(|cell| {
        let mut session = cell.borrow_mut();
        let app = session.as_mut().unwrap();
        app.dialog = None;
        if app.closing {
            return;
        }
        app.notice = outcome.as_ref().ok().cloned().flatten();
        if hidden {
            app.show_editor();
        } else {
            app.refocus_text();
            app.repaint();
        }
    });
    if let Err(error) = outcome {
        unsafe {
            MessageBoxW(
                Some(hwnd),
                &HSTRING::from(error),
                &HSTRING::from(tr!(
                    "Picagil · 화면 녹화",
                    "Picagil · Screen recording",
                    "Picagil · 画面録画",
                    "Picagil · 屏幕录制"
                )),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
}

fn show_settings(hwnd: HWND) {
    enum Choice {
        Color(u32),
        Font(TextStyle),
        Shortcuts(Shortcuts),
        Language(Lang),
        Restart(InstalledUpdate),
    }
    let request = SESSION.with(|cell| {
        let session = cell.try_borrow().ok()?;
        let app = session.as_ref()?;
        let action = app.dialog?;
        if app.closing || app.toolbar_monitor().window.0 != hwnd {
            return None;
        }
        let color = if app.editor.tool == Tool::Text {
            app.font_style().color
        } else {
            app.editor.style.color
        };
        Some((
            action,
            color,
            app.font_style().clone(),
            app.custom_colors,
            app.shortcuts,
        ))
    });
    let Some((action, color, style, mut swatches, shortcuts)) = request else {
        return;
    };
    if action == Action::Record {
        show_recording(hwnd);
        return;
    }
    let chosen = if action == Action::Update {
        crate::update::show(hwnd).map(|update| update.map(Choice::Restart))
    } else if action == Action::Shortcuts {
        shortcut_dialog::show(hwnd, shortcuts).map(|v| v.map(Choice::Shortcuts))
    } else if action == Action::Language {
        dialogs::language(hwnd).map(|v| v.map(Choice::Language))
    } else if action == Action::PickColor {
        dialogs::color(hwnd, color, &mut swatches)
            .map(|rgb| rgb.map(Choice::Color))
    } else {
        dialogs::font(hwnd, &style).map(|font| font.map(Choice::Font))
    };
    SESSION.with(|cell| {
        let mut session = cell.borrow_mut();
        let Some(app) = session.as_mut() else {
            return;
        };
        app.dialog = None;
        if app.closing {
            return;
        }
        app.custom_colors = swatches;
        match chosen {
            Ok(Some(Choice::Restart(installed))) => {
                return app.restart(installed);
            }
            Ok(Some(Choice::Shortcuts(keys))) => app.shortcuts = keys,
            Ok(Some(Choice::Language(lang))) => app.set_language(lang),
            Ok(Some(Choice::Color(rgb))) => app.action(Action::Color(rgb)),
            Ok(Some(Choice::Font(font))) => {
                app.change_font(|style| *style = font)
            }
            Ok(None) => {}
            Err(reason) => app.notice = Some(reason),
        }
        app.refocus_text();
        app.repaint();
    });
}

fn point(p: POINT) -> Point {
    Point::new(p.x as f64, p.y as f64)
}

fn mouse_position(lp: LPARAM) -> Point {
    Point::new(lp.0 as i16 as f64, (lp.0 >> 16) as i16 as f64)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    // 시스템 메뉴가 없는 팝업에서도 닫기 명령과 Alt+F4가 같은 세션을 종료한다.
    let msg = match msg {
        WM_SYSCOMMAND if wp.0 & 0xfff0 == SC_CLOSE as usize => WM_CLOSE,
        WM_SYSKEYDOWN if wp.0 == VK_F4.0 as usize && lp.0 & (1 << 29) != 0 => {
            WM_CLOSE
        }
        other => other,
    };
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_CONTEXTMENU => return LRESULT(0),
        SHOW_SETTINGS => {
            show_settings(hwnd);
            return LRESULT(0);
        }
        LIVE_RESULT | WM_PAINT | WM_CLOSE | WM_KEYDOWN | WM_TIMER
        | WM_CANCELMODE | WM_CAPTURECHANGED | WM_LBUTTONDOWN | WM_LBUTTONUP
        | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL
        | WM_DISPLAYCHANGE | EDIT_EVENT => {}
        WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 => {}
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    let mut painting = PAINTSTRUCT::default();
    if msg == WM_PAINT {
        unsafe {
            let _ = BeginPaint(hwnd, &mut painting);
        }
    }
    SESSION.with(|cell| {
        // ReleaseCapture처럼 동기적으로 재진입하는 알림은 바깥 입력 처리가 정리한다.
        if let Ok(mut session) = cell.try_borrow_mut()
            && let Some(app) = session.as_mut()
        {
            app.handle(hwnd, msg, wp, lp);
        } else if msg == WM_CLOSE {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, wp, lp);
            }
        }
    });
    if msg == WM_PAINT {
        unsafe {
            let _ = EndPaint(hwnd, &painting);
        }
    }
    LRESULT((msg == WM_SETCURSOR) as isize)
}
