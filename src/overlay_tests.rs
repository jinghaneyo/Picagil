use super::*;
use picagil::model::{Annotation, TextAlign, TextBox};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            StationsAndDesktops::*,
        },
    },
    core::{GUID, HSTRING, PCWSTR},
};

// 비활성 데스크톱도 실제 사용자의 클립보드를 공유하므로 기록 호출만 대체한다.
static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);

fn busy_then_success(
    _: &mut PreparedDib,
    owner: HWND,
) -> Result<(), CopyError> {
    assert!(unsafe { IsWindow(Some(owner)).as_bool() });
    if ATTEMPTS.fetch_add(1, Ordering::Relaxed) < 7 {
        return Err(CopyError::Busy);
    }
    Ok(())
}

fn send(hwnd: HWND, msg: u32, key: usize, x: i32, y: i32) {
    let lp = LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as isize);
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(key)), Some(lp)) };
}

fn drag(hwnd: HWND, from: (i32, i32), to: (i32, i32)) {
    send(hwnd, WM_LBUTTONDOWN, 1, from.0, from.1);
    send(hwnd, WM_MOUSEMOVE, 1, to.0, to.1);
    send(hwnd, WM_LBUTTONUP, 0, to.0, to.1);
}

fn inspect(check: impl FnOnce(&Session)) {
    SESSION.with(|s| check(s.borrow().as_ref().unwrap()));
}

fn button(hwnd: HWND, wanted: Action) -> (i32, i32) {
    SESSION.with(|cell| {
        let session = cell.borrow();
        let app = session.as_ref().unwrap();
        let bounds = app
            .monitors
            .iter()
            .find(|m| m.window.0 == hwnd)
            .unwrap()
            .bounds;
        for y in (bounds.top..bounds.bottom).step_by(4) {
            for x in (bounds.left..bounds.right).rev().step_by(4) {
                if app.toolbar.hit(Point::new(x as f64, y as f64))
                    == Some(wanted)
                {
                    return (x - bounds.left, y - bounds.top);
                }
            }
        }
        panic!("오른쪽 도구막대에서 {wanted:?} 버튼을 찾을 수 없습니다.");
    })
}

#[track_caller]
fn scenario(test: impl FnOnce(HWND, HWND)) {
    ATTEMPTS.store(0, Ordering::Relaxed);
    let tiles = [Rect::new(0, 0, 1280, 800), Rect::new(-640, 0, 0, 800)]
        .into_iter()
        .map(|bounds| Tile {
            bounds,
            pixels: vec![230; (bounds.width() * bounds.height() * 4) as usize],
        })
        .collect();
    let mut session = Session::new(tiles, busy_then_success).unwrap();
    session.capture_frame = || Err("시험용 캡처 실패".into());
    let main = session.owner();
    let other = session.monitors[1 - session.primary].window.0;
    SESSION.with(|s| s.replace(Some(session)));
    for hwnd in [main, other] {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(hwnd);
        }
    }
    let outcome =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            inspect(|app| assert!(!app.closing, "{:?}", app.fatal));
            test(main, other);
        }));
    let session = SESSION.with(|s| s.take()).unwrap();
    // 실패 시에도 스레드 로컬 소멸 전에 창을 정리해야 종료 콜백이 세션에 접근할 수 있다.
    if let Err(error) = outcome {
        drop(session);
        std::panic::resume_unwind(error);
    }
    assert!(
        session.closing && session.fatal.is_none(),
        "세션이 종료되지 않았거나 오류가 발생했습니다. {:?}",
        session.fatal
    );
    drop(session);
    unsafe {
        for hwnd in [main, other] {
            assert!(!IsWindow(Some(hwnd)).as_bool());
        }
        let mut message = MSG::default();
        assert!(
            PeekMessageW(&mut message, None, WM_QUIT, WM_QUIT, PM_REMOVE)
                .as_bool()
        );
        UnregisterClassW(CLASS, Some(GetModuleHandleW(None).unwrap().into()))
            .unwrap();
    }
}

fn on_inactive_desktop(run: fn()) {
    use std::os::windows::process::CommandExt;
    const PREFIX: &str = "PicagilTest-";
    let access = DESKTOP_CREATEWINDOW.0
        | DESKTOP_CREATEMENU.0
        | DESKTOP_WRITEOBJECTS.0
        | DESKTOP_READOBJECTS.0;
    // 입력기 보조 스레드가 참조를 유지할 수 있으므로 시험 프로세스가 끝난 후 부모가 닫는다.
    if let Some(name) = std::env::args().find(|a| a.starts_with(PREFIX)) {
        let mut active = 1i32;
        unsafe {
            let isolated = OpenDesktopW(
                &HSTRING::from(name),
                DESKTOP_CONTROL_FLAGS(0),
                false,
                access,
            )
            .unwrap();
            GetUserObjectInformationW(
                HANDLE(isolated.0),
                UOI_IO,
                Some((&raw mut active).cast()),
                size_of_val(&active) as u32,
                None,
            )
            .unwrap();
            assert_eq!(active, 0);
            SetThreadDesktop(isolated).unwrap();
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        let result = std::panic::catch_unwind(run);
        unsafe { CoUninitialize() };
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
        return;
    }
    let name = format!("{PREFIX}{:?}", GUID::new().unwrap());
    let desk = unsafe {
        CreateDesktopW(
            &HSTRING::from(&name),
            PCWSTR::null(),
            None,
            DESKTOP_CONTROL_FLAGS(0),
            access,
            None,
        )
        .unwrap()
    };
    let test = "overlay::tests::native_window_input_and_shutdown_on_an_inactive_desktop";
    // 두 번째 필터는 이 실행에서만 생성한 비활성 데스크톱의 이름이다.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, &name, "--nocapture"])
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .output();
    unsafe { CloseDesktop(desk).unwrap() };
    let output = output.unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn native_window_input_and_shutdown_on_an_inactive_desktop() {
    on_inactive_desktop(|| {
        scenario(|main, other| {
            inspect(|app| {
                assert!(matches!(app.splash, Splash::Visible { .. }))
            });
            send(other, WM_TIMER, SPLASH_TIMER, 0, 0);
            send(main, WM_MOUSEMOVE, 0, 640, 400);
            inspect(|app| {
                assert!(matches!(app.splash, Splash::Visible { .. }))
            });
            let start = std::time::Instant::now();
            while SESSION
                .with(|s| s.borrow().as_ref().unwrap().splash != Splash::Hidden)
            {
                assert!(
                    start.elapsed().as_secs() < 4,
                    "시작 안내 타이머가 도착하지 않았습니다."
                );
                let mut timer = MSG::default();
                if unsafe {
                    PeekMessageW(
                        &mut timer,
                        Some(main),
                        WM_TIMER,
                        WM_TIMER,
                        PM_REMOVE,
                    )
                }
                .as_bool()
                {
                    assert_eq!(timer.wParam.0, SPLASH_TIMER);
                    dispatch_input(&mut timer);
                    unsafe {
                        let _ = UpdateWindow(main);
                    }
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            inspect(|app| {
                assert!(app.splash == Splash::Hidden && !app.closing)
            });
            send(main, WM_CLOSE, 0, 0, 0);
        });
        scenario(|main, _| {
            // 안내 바로 아래에 도구막대가 겹치는 배치를 재현한다.
            let grip = button(main, Action::MoveToolbar);
            SESSION.with(|s| {
                let mut session = s.borrow_mut();
                let app = session.as_mut().unwrap();
                app.toolbar
                    .begin_move(Point::new(grip.0 as f64, grip.1 as f64));
                app.move_toolbar(Point::new(720.0, 160.0));
                app.toolbar.end_move();
                let center = Point::new(640.0, 400.0);
                assert!(app.toolbar.hit(center).is_some());
                assert_eq!(app.hit(center), None);
            });
            drag(main, (640, 400), (770, 510));
            inspect(|app| {
                assert!(app.splash == Splash::Hidden);
                assert_eq!(
                    app.editor.copy_rect(),
                    Some(Rect::new(640, 400, 771, 511))
                );
            });
            send(main, WM_CLOSE, 0, 0, 0);
        });
        scenario(|main, _| {
            send(main, WM_KEYDOWN, VK_RETURN.0 as usize, 0, 0);
            click_tool(main, Action::Tool(Tool::Rectangle));
            drag(main, (640, 1), (710, 80));
            send(main, WM_MOUSEWHEEL, 360 << 16, 100, 60);
            inspect(|app| {
                assert_eq!(app.editor.marks.len(), 1);
                assert_eq!(app.editor.view.zoom(), 2.0);
            });
            send(main, WM_KEYDOWN, VK_S.0 as usize, 0, 0);
            drag(main, (700, 412), (100, 60));
            inspect(|app| {
                assert_eq!(
                    app.editor.copy_rect(),
                    Some(Rect::new(100, 60, 401, 237))
                )
            });
            let close = button(main, Action::Close);
            drag(main, close, (200, 300));
            inspect(|app| assert!(!app.closing));
            drag(main, close, close);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        });
        scenario(|main, other| {
            send(main, WM_LBUTTONDOWN, 1, 100, 120);
            send(other, WM_SYSCOMMAND, SC_CLOSE as usize, 0, 0);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        });
        scenario(|main, _| {
            // 캔버스에서 그리기 시작하면 닫기 버튼 위에서 놓아도 마킹으로 끝난다.
            click_tool(main, Action::Tool(Tool::Rectangle));
            let close = button(main, Action::Close);
            drag(main, (210, 4), close);
            inspect(|app| assert!(!app.closing && app.editor.marks.len() == 1));
            send(main, WM_KEYDOWN, VK_TAB.0 as usize, 0, 0);
            drag(main, close, (210, 4));
            inspect(|app| {
                assert!(!app.toolbar.visible && app.editor.marks.len() == 2)
            });
            send(main, WM_KEYDOWN, VK_TAB.0 as usize, 0, 0);
            drag(main, close, close);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        });
        scenario(|main, other| {
            drag(main, (100, 60), (400, 236));
            inspect(|app| {
                assert_eq!(app.editor.tool, Tool::Select);
                assert_eq!(
                    app.editor.copy_rect(),
                    Some(Rect::new(100, 60, 401, 237))
                );
                assert!(app.editor.marks.is_empty());
            });
            unsafe {
                SendMessageW(
                    other,
                    WM_SYSKEYDOWN,
                    Some(WPARAM(VK_F4.0 as usize)),
                    Some(LPARAM(1 << 29)),
                );
            }
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        });
        scenario(|main, _| {
            let select = button(main, Action::Tool(Tool::Select));
            drag(main, select, select);
            drag(main, (50, 50), (350, 226));
            send(main, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0, 0);
            inspect(|app| {
                assert!(!app.closing && app.editor.copy_rect().is_none());
                assert_eq!(app.editor.tool, Tool::Select);
            });
            send(main, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0, 0);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        });
        scenario(|main, _| {
            click_tool(main, Action::Tool(Tool::Arrow));
            send(main, WM_KEYDOWN, VK_S.0 as usize, 0, 0);
            click_tool(main, Action::Tool(Tool::Select));
            drag(main, (50, 50), (350, 226));
            send(main, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0, 0);
            inspect(|app| {
                assert!(!app.closing && app.editor.copy_rect().is_none());
                assert_eq!(app.editor.tool, Tool::Arrow);
            });
            send(main, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0, 0);
        });
        scenario(|main, _| {
            click_tool(main, Action::Tool(Tool::Rectangle));
            drag(main, (125, 75), (245, 140));
            send(main, WM_KEYDOWN, VK_S.0 as usize, 0, 0);
            drag(main, (100, 60), (400, 236));
            send(main, WM_KEYDOWN, VK_RETURN.0 as usize, 0, 0);
            send(main, WM_KEYDOWN, VK_RETURN.0 as usize, 0, 0);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 1);
            for _ in 0..6 {
                send(main, WM_TIMER, RETRY_TIMER, 0, 0);
            }
            inspect(|app| {
                assert!(
                    app.notice.is_some()
                        && !app.closing
                        && app.pending.is_none()
                );
                assert_eq!(
                    app.editor.copy_rect(),
                    Some(Rect::new(100, 60, 401, 237))
                );
                assert_eq!(app.editor.marks.len(), 1);
            });
            let copy = button(main, Action::Copy);
            drag(main, copy, copy);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 8);
        });
        scenario(|main, _| {
            send(main, WM_KEYDOWN, VK_S.0 as usize, 0, 0);
            drag(main, (80, 50), (280, 170));
            send(main, WM_KEYDOWN, VK_RETURN.0 as usize, 0, 0);
            inspect(|app| assert!(app.pending.is_some()));
            let close = button(main, Action::Close);
            drag(main, close, close);
            send(main, WM_TIMER, RETRY_TIMER, 0, 0);
            inspect(|app| assert!(app.closing && app.pending.is_none()));
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 1);
        });
        scenario(|main, _| {
            modified_key(main, VK_E, false, true);
            inspect(|app| {
                assert!(app.splash == Splash::Hidden);
                assert_eq!(app.editor.tool, Tool::Ellipse);
            });
            modified_key(main, VK_R, false, true);
            inspect(|app| assert_eq!(app.editor.tool, Tool::Rectangle));
            key(main, VK_R, true);
            inspect(|app| assert_eq!(app.editor.tool, Tool::Select));
            modified_key(main, VK_T, false, true);
            inspect(|app| assert_eq!(app.editor.tool, Tool::Text));
            drag(main, (100, 120), (490, 265));
            type_text("RTE");
            key(text_hwnd(), VK_R, true);
            inspect(|app| {
                assert_eq!(app.editor.tool, Tool::Select);
                assert!(app.active.is_none() && app.editor.marks.len() == 1);
                assert!(app.selection_buttons().is_none());
            });
            drag(main, (100, 100), (499, 299));
            let [(exit, left), (stay, right)] = SESSION.with(|s| {
                s.borrow().as_ref().unwrap().selection_buttons().unwrap().1
            });
            assert_eq!(
                (exit, stay),
                (Action::SelectionCopyAndExit, Action::CopyOnly)
            );
            assert_eq!(right.right, 500);
            let center =
                |r: Rect| ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            ATTEMPTS.store(6, Ordering::Relaxed);
            drag(main, center(right), center(right));
            inspect(|app| assert!(app.pending.is_some()));
            send(main, WM_TIMER, RETRY_TIMER, 0, 0);
            inspect(|app| {
                assert!(!app.closing && app.pending.is_none());
                assert_eq!(
                    app.editor.copy_rect(),
                    Some(Rect::new(100, 100, 500, 300))
                );
            });
            drag(main, center(left), center(left));
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 9);
        });
        scenario(|main, _| {
            let update = button(main, Action::Update);
            let settings = button(main, Action::Shortcuts);
            assert!(update.0 < settings.0);
            inspect(|app| {
                assert_eq!(
                    app.hit(Point::new(settings.0 as f64, settings.1 as f64)),
                    Some(Action::Shortcuts)
                )
            });
            SESSION.with(|s| {
                let mut session = s.borrow_mut();
                let app = session.as_mut().unwrap();
                app.shortcuts = Shortcuts([
                    0x0247, 0, 0, 0, VK_F2.0, 0x0444, 0x0243, VK_F5.0,
                ]);
                app.shortcuts.validate().unwrap();
            });
            key(main, VK_F2, false);
            inspect(|app| assert_eq!(app.editor.tool, Tool::Arrow));
            key(main, VK_R, true);
            modified_key(main, VK_R, false, true);
            modified_key(main, VK_T, false, true);
            modified_key(main, VK_E, false, true);
            inspect(|app| assert_eq!(app.editor.tool, Tool::Arrow));
            dispatch_input(&mut MSG {
                hwnd: main,
                message: WM_SYSKEYDOWN,
                wParam: WPARAM(VK_D.0 as usize),
                lParam: LPARAM(1 << 29),
                ..Default::default()
            });
            inspect(|app| assert_eq!(app.editor.tool, Tool::Pen));
            key(main, VK_T, false);
            drag(main, (100, 120), (490, 265));
            type_text("입력");
            let bold = SESSION
                .with(|s| s.borrow().as_ref().unwrap().font_style().bold);
            chord(text_hwnd(), VK_B, true, false, true);
            inspect(|app| assert_eq!(app.font_style().bold, bold));
            key(text_hwnd(), VK_G, true);
            inspect(|app| {
                assert!(app.active.is_none());
                assert_eq!(app.editor.tool, Tool::Select);
                assert_eq!(app.editor.marks.len(), 1);
            });
            key(main, VK_F5, false);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
            drag(main, (100, 100), (499, 299));
            ATTEMPTS.store(7, Ordering::Relaxed);
            key(main, VK_C, true);
            inspect(|app| assert!(!app.closing && app.pending.is_none()));
            key(main, VK_F5, false);
            assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 9);
        });
        live_capture_and_return();
        recording_area_returns_to_settings();
        native_multiline_text_reedit_resize_and_copy_are_separate();
        right_drag_is_zoom_only_and_text_cancellation_keeps_the_original();
        text_input_survives_overlay_focus_changes();
        ime_completion_precedes_line_break_commit_and_tool_change();
        ime_preedit_is_not_inserted_in_native_text();
        return_to_text_and_resize_large_font_from_top_left();
        move_toolbar_and_draw_on_the_uncovered_image();
        draft_and_finished_history_are_independent();
        close_during_text_input_skips_copy();
        clicking_outside_the_language_menu_keeps_the_selection();
        closing_while_a_menu_is_open_still_quits();
    });
}

fn text_hwnd() -> HWND {
    SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .unwrap()
            .active
            .as_ref()
            .unwrap()
            .input
            .hwnd()
    })
}

fn pump_text() {
    let mut msg = MSG::default();
    while unsafe {
        PeekMessageW(&mut msg, None, EDIT_EVENT, EDIT_EVENT, PM_REMOVE)
    }
    .as_bool()
    {
        // WM_QUIT는 메시지 범위와 무관하게 반환된다. 세션 종료 확인까지 남겨 둔다.
        if msg.message == WM_QUIT {
            unsafe {
                PostQuitMessage(msg.wParam.0 as i32);
            }
            break;
        }
        dispatch_input(&mut msg);
    }
}

fn key(hwnd: HWND, key: VIRTUAL_KEY, ctrl: bool) {
    modified_key(hwnd, key, ctrl, false);
}

fn modified_key(hwnd: HWND, key: VIRTUAL_KEY, ctrl: bool, shift: bool) {
    chord(hwnd, key, ctrl, shift, false);
}

fn chord(hwnd: HWND, key: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) {
    // 가상 키 상태는 이 비활성 데스크톱의 시험 스레드에만 적용한다.
    let mut old = [0u8; 256];
    unsafe {
        GetKeyboardState(&mut old).unwrap();
    }
    let mut state = [0u8; 256];
    if ctrl {
        state[VK_CONTROL.0 as usize] = 0x80;
    }
    if shift {
        state[VK_SHIFT.0 as usize] = 0x80;
    }
    if alt {
        state[VK_MENU.0 as usize] = 0x80;
    }
    unsafe {
        SetKeyboardState(&state).unwrap();
    }
    if key == VK_RETURN {
        send(hwnd, WM_KEYDOWN, key.0 as usize, 0, 0);
        send(hwnd, WM_CHAR, if ctrl { 10 } else { 13 }, 0, 0);
    } else {
        dispatch_input(&mut MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            ..Default::default()
        });
    }
    send(hwnd, WM_KEYUP, key.0 as usize, 0, 0);
    unsafe {
        SetKeyboardState(&old).unwrap();
    }
    pump_text();
}

fn type_text(text: &str) {
    let hwnd = text_hwnd();
    for ch in text.encode_utf16() {
        send(hwnd, WM_CHAR, ch as usize, 0, 0);
    }
    pump_text();
}

// 실제 한국어 입력기가 있으면 현재 시험 창의 조합 버퍼에 마지막 음절을 넣는다.
// 그 밖의 환경에서도 확정 문자와 다음 편집 명령의 순서는 동일하게 검증한다.
fn compose_syllable(ch: char) {
    use windows::Win32::UI::Input::Ime::*;
    let edit = text_hwnd();
    let mut composed = false;
    unsafe {
        let layout = GetKeyboardLayout(0);
        if layout.0 as usize & 0xffff == 0x0412 && ImmIsIME(layout).as_bool() {
            let context = ImmGetContext(edit);
            if !context.is_invalid() {
                let syllable = ch as u16;
                composed = ImmSetCompositionStringW(
                    context,
                    SCS_SETSTR,
                    Some((&raw const syllable).cast()),
                    size_of::<u16>() as u32,
                    None,
                    0,
                )
                .as_bool()
                    && ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0)
                        > 0;
                let _ = ImmReleaseContext(edit, context);
            }
        }
    }
    if !composed {
        send(edit, WM_IME_CHAR, ch as usize, 1, 0);
    }
}

fn ime_completion_precedes_line_break_commit_and_tool_change() {
    scenario(|main, _| {
        key(main, VK_T, false);
        drag(main, (100, 120), (490, 265));
        type_text("한");
        compose_syllable('글');
        pump_text();
        inspect(|app| {
            assert_eq!(app.active.as_ref().unwrap().draft.value.text, "한글")
        });
        key(text_hwnd(), VK_RETURN, true);
        inspect(|app| {
            assert_eq!(
                app.active.as_ref().unwrap().draft.value.text,
                "한글\r\n"
            )
        });
        type_text("테스");
        compose_syllable('트');
        pump_text();
        inspect(|app| {
            assert_eq!(
                app.active.as_ref().unwrap().draft.value.text,
                "한글\r\n테스트"
            )
        });
        key(text_hwnd(), VK_RETURN, false);
        inspect(|app| assert_eq!(text_at(app, 0).text, "한글\r\n테스트"));
        drag(main, (520, 420), (520, 420));
        type_text("전");
        compose_syllable('환');
        click_tool(main, Action::Tool(Tool::Select));
        inspect(|app| {
            assert_eq!(text_at(app, 1).text, "전환");
            assert!(app.active.is_none() && !app.closing);
        });
        assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        click_tool(main, Action::Close);
    });
}

fn ime_preedit_is_not_inserted_in_native_text() {
    use windows::Win32::UI::Input::Ime::{CS_INSERTCHAR, CS_NOMOVECARET};

    scenario(|main, _| {
        key(main, VK_T, false);
        drag(main, (100, 120), (490, 265));
        type_text("한");
        let edit = text_hwnd();
        send(edit, WM_IME_STARTCOMPOSITION, 0, 0, 0);
        unsafe {
            SendMessageW(
                edit,
                WM_IME_COMPOSITION,
                Some(WPARAM('한' as usize)),
                Some(LPARAM((CS_INSERTCHAR | CS_NOMOVECARET) as isize)),
            );
        }
        pump_text();
        inspect(|app| {
            assert_eq!(app.active.as_ref().unwrap().draft.value.text, "한");
        });
        send(edit, WM_IME_CHAR, '한' as usize, 1, 0);
        send(edit, WM_IME_ENDCOMPOSITION, 0, 0, 0);
        key(edit, VK_RETURN, false);
        inspect(|app| assert_eq!(text_at(app, 0).text, "한한"));
        click_tool(main, Action::Close);
    });
}

fn return_to_text_and_resize_large_font_from_top_left() {
    scenario(|main, _| {
        key(main, VK_T, false);
        key(main, VK_S, false);
        key(main, VK_ESCAPE, false);
        inspect(|app| assert_eq!(app.editor.tool, Tool::Text));
        click_tool(main, Action::Size(1));
        inspect(|app| assert_eq!(app.font_style().size, 25));
        SESSION.with(|s| {
            s.borrow_mut()
                .as_mut()
                .unwrap()
                .change_font(|f| f.size = 144)
        });
        drag(main, (100, 100), (400, 460));
        type_text("가");
        drag(main, (100, 100), (350, 428));
        inspect(|app| {
            let value = &app.active.as_ref().unwrap().draft.value;
            assert_eq!(value.bounds.left, 244);
            assert_eq!(value.bounds.right, 400);
            assert_eq!(value.bounds.bottom, 460);
            assert_eq!(
                value.bounds.height(),
                app.graphics.layout(value).unwrap().height().unwrap()
            );
        });
        click_tool(main, Action::Close);
    });
}

fn close_during_text_input_skips_copy() {
    scenario(|main, _| {
        key(main, VK_T, false);
        drag(main, (180, 240), (180, 240));
        type_text("확정 전");
        let edit = text_hwnd();
        key(edit, VK_TAB, false);
        inspect(|app| assert!(!app.toolbar.visible));
        unsafe {
            SendMessageW(
                edit,
                WM_SYSKEYDOWN,
                Some(WPARAM(VK_F4.0 as usize)),
                Some(LPARAM(1 << 29)),
            );
            let mut message = MSG::default();
            assert!(
                PeekMessageW(
                    &mut message,
                    Some(main),
                    WM_CLOSE,
                    WM_CLOSE,
                    PM_REMOVE
                )
                .as_bool()
            );
            dispatch_input(&mut message);
        }
        inspect(|app| assert!(app.closing && app.editor.marks.is_empty()));
        assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
    });
}

fn text_input_survives_overlay_focus_changes() {
    scenario(|main, other| {
        key(main, VK_T, false);
        drag(other, (100, 200), (450, 300));
        let input = text_hwnd();
        send(input, WM_IME_CHAR, '한' as usize, 1, 0);
        let mut queued = MSG::default();
        while unsafe {
            PeekMessageW(&mut queued, Some(input), WM_CHAR, WM_CHAR, PM_REMOVE)
        }
        .as_bool()
        {
            dispatch_input(&mut queued);
        }
        pump_text();
        inspect(|app| {
            assert_eq!(app.active.as_ref().unwrap().draft.value.text, "한")
        });
        unsafe {
            let _ = SetFocus(Some(main));
        }
        let mut message = MSG {
            hwnd: main,
            message: WM_CHAR,
            wParam: WPARAM('글' as usize),
            ..Default::default()
        };
        dispatch_input(&mut message);
        pump_text();
        inspect(|app| {
            assert_eq!(app.active.as_ref().unwrap().draft.value.text, "한글")
        });
        assert_eq!(unsafe { GetFocus() }, input);
        key(input, VK_RETURN, false);
        inspect(|app| {
            assert_eq!(text_at(app, 0).text, "한글");
            assert_eq!(text_at(app, 0).bounds.left, -540);
            assert!(!app.closing);
        });
        click_tool(main, Action::Close);
        assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
    });
}

fn click_tool(hwnd: HWND, action: Action) {
    let p = button(hwnd, action);
    drag(hwnd, p, p);
    pump_text();
}

fn live_panel_button(main: HWND, id: i32) {
    click_tool(main, Action::Live);
    let panel = SESSION.with(|s| {
        let session = s.borrow();
        let app = session.as_ref().unwrap();
        assert!(
            app.monitors
                .iter()
                .all(|m| !unsafe { IsWindowVisible(m.window.0) }.as_bool()),
            "{:?}",
            app.notice
        );
        app.live.as_ref().unwrap().0
    });
    unsafe {
        assert!(IsWindowVisible(panel).as_bool());
        let button = GetDlgItem(Some(panel), id).unwrap();
        SendMessageW(button, BM_CLICK, None, None);
        let mut response = MSG::default();
        assert!(
            PeekMessageW(
                &mut response,
                Some(main),
                LIVE_RESULT,
                LIVE_RESULT,
                PM_REMOVE
            )
            .as_bool()
        );
        dispatch_input(&mut response);
        assert!(!IsWindow(Some(panel)).as_bool());
        assert!(IsWindowVisible(main).as_bool());
        let _ = UpdateWindow(main);
    }
    inspect(|app| assert!(app.live.is_none() && !app.closing));
}

fn recording_area_returns_to_settings() {
    scenario(|main, _| {
        let host = Rect::new(0, 0, 1280, 800);
        crate::record_dialog::probe(main, host, None, None).unwrap();
        SESSION.with(|s| {
            let mut session = s.borrow_mut();
            let app = session.as_mut().unwrap();
            app.action(Action::Tool(Tool::Select));
            app.record_checks = Some(([false, false, true, false], Some(15)));
        });
        drag(main, (100, 100), (300, 204));
        inspect(|app| {
            assert_eq!(
                app.record_checks,
                Some(([false, false, true, false], Some(15)))
            );
            assert_eq!(app.dialog, Some(Action::Record));
            assert_eq!(
                app.editor.copy_rect(),
                Some(Rect::new(100, 100, 301, 205))
            );
        });
        let mut message = MSG::default();
        assert!(
            unsafe {
                PeekMessageW(
                    &mut message,
                    None,
                    SHOW_SETTINGS,
                    SHOW_SETTINGS,
                    PM_REMOVE,
                )
            }
            .as_bool()
        );
        crate::record_dialog::probe(
            main,
            host,
            Some(Rect::new(100, 100, 301, 205)),
            Some(15),
        )
        .unwrap();
        send(main, WM_CLOSE, 0, 0, 0);
    });
}

fn clicking_outside_the_language_menu_keeps_the_selection() {
    scenario(|main, _| {
        drag(main, (100, 60), (400, 236));
        let language = button(main, Action::Language);
        drag(main, language, language);
        // 메뉴는 열린 동안 이 스레드의 메시지를 직접 꺼내므로 클릭을 먼저 넣는다.
        // 비활성 데스크톱에서는 메뉴가 화면 왼쪽 위에 열린다.
        for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            unsafe {
                PostMessageW(
                    Some(main),
                    message,
                    WPARAM(0),
                    LPARAM(500 << 16 | 700),
                )
            }
            .unwrap();
        }
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, Some(main), 0, 0, PM_REMOVE) }
            .as_bool()
        {
            dispatch_input(&mut message);
        }
        inspect(|app| {
            assert!(app.dialog.is_none() && !app.closing);
            assert_eq!(
                app.editor.copy_rect(),
                Some(Rect::new(100, 60, 401, 237))
            );
        });
        send(main, WM_CLOSE, 0, 0, 0);
    });
}

fn closing_while_a_menu_is_open_still_quits() {
    unsafe extern "system" fn escape(hwnd: HWND, _: u32, id: usize, _: u32) {
        unsafe {
            let _ = KillTimer(Some(hwnd), id);
            let _ = PostMessageW(
                Some(hwnd),
                WM_KEYDOWN,
                WPARAM(VK_ESCAPE.0 as usize),
                LPARAM(0),
            );
        }
    }
    // 메뉴가 열린 동안 닫기 요청을 받고, 이어진 Esc로 메뉴만 닫힌다. 타이머는
    // 종료 메시지보다 늦게 도착하므로 메뉴가 그 메시지를 꺼낸 뒤에 닫힌다.
    // 종료 메시지가 다시 들어왔는지는 scenario가 마지막에 확인한다.
    let close_then_escape = |main| unsafe {
        PostMessageW(Some(main), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        assert_ne!(SetTimer(Some(main), 99, 10, Some(escape)), 0);
    };
    scenario(|main, _| {
        let language = button(main, Action::Language);
        drag(main, language, language);
        close_then_escape(main);
        let mut open = MSG::default();
        assert!(
            unsafe {
                PeekMessageW(
                    &mut open,
                    Some(main),
                    SHOW_SETTINGS,
                    SHOW_SETTINGS,
                    PM_REMOVE,
                )
            }
            .as_bool()
        );
        dispatch_input(&mut open);
    });
    scenario(|main, _| {
        click_tool(main, Action::Tool(Tool::Text));
        drag(main, (100, 120), (490, 265));
        close_then_escape(main);
        dispatch_input(&mut MSG {
            hwnd: text_hwnd(),
            message: WM_CONTEXTMENU,
            lParam: LPARAM(130 << 16 | 110),
            ..Default::default()
        });
    });
}

fn live_capture_and_return() {
    scenario(|main, _| {
        key(main, VK_T, false);
        drag(main, (100, 120), (450, 240));
        type_text("보존할 글자");
        live_panel_button(main, IDCANCEL.0);
        inspect(|app| {
            assert!(app.notice.is_none());
            assert_eq!(
                app.active.as_ref().unwrap().draft.value.text,
                "보존할 글자"
            );
        });
        key(text_hwnd(), VK_RETURN, false);
        key(main, VK_S, false);
        drag(main, (50, 60), (460, 250));
        send(main, WM_MOUSEWHEEL, 360 << 16, 100, 60);
        live_panel_button(main, IDOK.0);
        inspect(|app| {
            assert_eq!(app.notice.as_deref(), Some("시험용 캡처 실패"));
            assert_eq!(text_at(app, 0).text, "보존할 글자");
            assert_eq!(
                app.editor.copy_rect(),
                Some(Rect::new(50, 60, 461, 251))
            );
            assert_eq!(app.editor.view.zoom(), 2.0);
            assert_eq!(app.tiles[0].pixels[0], 230);
        });
        SESSION.with(|s| {
            s.borrow_mut().as_mut().unwrap().capture_frame = || {
                Ok([Rect::new(-640, 0, 0, 800), Rect::new(0, 0, 1280, 800)]
                    .into_iter()
                    .map(|bounds| Tile {
                        bounds,
                        pixels: vec![
                            75;
                            (bounds.width() * bounds.height() * 4)
                                as usize
                        ],
                    })
                    .collect())
            };
        });
        live_panel_button(main, IDOK.0);
        inspect(|app| {
            assert!(app.notice.is_none() && app.splash == Splash::Hidden);
            assert_eq!(app.editor.view.zoom(), 1.0);
            assert_eq!(app.editor.tool, Tool::Select);
            assert!(
                app.editor.marks.is_empty() && app.editor.copy_rect().is_none()
            );
            assert!(!app.editor.can_undo() && !app.editor.can_redo());
            assert_eq!(app.tiles[0].pixels[0], 75);
        });
        drag(main, (100, 60), (400, 236));
        inspect(|app| {
            assert_eq!(
                app.editor.copy_rect(),
                Some(Rect::new(100, 60, 401, 237))
            )
        });
        key(main, VK_ESCAPE, false);
        inspect(|app| {
            assert_eq!(app.editor.tool, Tool::Text);
            assert!(app.active.is_none() && app.editor.copy_rect().is_none());
        });
        assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        click_tool(main, Action::Close);
    });
}

fn move_toolbar_and_draw_on_the_uncovered_image() {
    scenario(|main, other| {
        click_tool(main, Action::Tool(Tool::Rectangle));
        let old = button(main, Action::Tool(Tool::Rectangle));
        let grip = button(main, Action::MoveToolbar);
        drag(main, grip, (245, 85));
        inspect(|app| {
            assert!(app.editor.marks.is_empty());
            assert!(
                app.toolbar
                    .hit(Point::new(old.0 as f64, old.1 as f64))
                    .is_none()
            );
        });
        drag(main, old, (old.0 - 80, old.1 + 60));
        click_tool(main, Action::Undo);
        inspect(|app| {
            assert!(app.editor.marks.is_empty() && app.editor.can_redo())
        });
        let moved = button(main, Action::MoveToolbar);
        send(main, WM_LBUTTONDOWN, 1, moved.0, moved.1);
        send(main, WM_MOUSEMOVE, 1, -220, 100);
        key(main, VK_ESCAPE, false);
        assert_eq!(button(main, Action::MoveToolbar), moved);
        drag(main, moved, (-220, 100));
        click_tool(other, Action::Redo);
        inspect(|app| {
            assert_eq!(app.editor.marks.len(), 1);
            assert!(!app.editor.can_redo());
            assert_eq!(app.toolbar_monitor().window.0, other);
        });
        key(main, VK_TAB, false);
        key(main, VK_TAB, false);
        click_tool(other, Action::Close);
    });
}

fn draft_and_finished_history_are_independent() {
    scenario(|main, _| {
        click_tool(main, Action::Tool(Tool::Rectangle));
        drag(main, (55, 30), (110, 80));
        key(main, VK_T, false);
        drag(main, (200, 210), (480, 320));
        type_text("한글");
        let edit = text_hwnd();
        key(edit, VK_B, true);
        drag(main, (480, 320), (560, 375));
        key(edit, VK_Z, true);
        inspect(|app| {
            let value = &app.active.as_ref().unwrap().draft.value;
            assert_eq!(value.bounds, Rect::new(200, 210, 480, 320));
            assert!(value.style.bold);
        });
        click_tool(main, Action::Undo);
        inspect(|app| assert!(!app.font_style().bold));
        modified_key(edit, VK_Z, true, true);
        click_tool(main, Action::Redo);
        inspect(|app| {
            let value = &app.active.as_ref().unwrap().draft.value;
            assert_eq!(value.bounds, Rect::new(200, 210, 560, 375));
            assert!(value.style.bold);
            assert_eq!(app.editor.marks.len(), 1);
        });
        key(edit, VK_RETURN, true);
        type_text("두 번째");
        key(edit, VK_Z, true);
        inspect(|app| {
            assert_eq!(
                app.active.as_ref().unwrap().draft.value.text,
                "한글\r\n"
            )
        });
        key(edit, VK_Y, true);
        key(edit, VK_RETURN, false);
        key(main, VK_Z, true);
        inspect(|app| assert_eq!(app.editor.marks.len(), 1));
        modified_key(main, VK_Z, true, true);
        inspect(|app| assert_eq!(text_at(app, 1).text, "한글\r\n두 번째"));
        key(main, VK_Z, true);
        key(main, VK_Y, true);
        inspect(|app| assert_eq!(app.editor.marks.len(), 2));
        click_tool(main, Action::Close);
    });
}

fn text_at(app: &Session, index: usize) -> &TextBox {
    let Annotation::Text(block) = &app.editor.marks[index] else {
        panic!("글자 상자가 필요합니다")
    };
    block
}

fn native_multiline_text_reedit_resize_and_copy_are_separate() {
    scenario(|main, _| {
        click_tool(main, Action::Tool(Tool::Text));
        drag(main, (100, 100), (400, 210));
        let edit = text_hwnd();
        assert_eq!(unsafe { GetFocus() }, edit);
        type_text("한글 St");
        key(edit, VK_RETURN, true);
        type_text("두 번째 줄");
        inspect(|app| {
            let d = &app.active.as_ref().unwrap().draft;
            assert_eq!(d.value.text, "한글 St\r\n두 번째 줄");
            assert_eq!(
                d.selection.1 as usize,
                d.value.text.encode_utf16().count()
            );
            assert!(!app.closing && app.editor.marks.is_empty());
        });
        click_tool(main, Action::Color(0x3986ff));
        click_tool(main, Action::Size(1));
        click_tool(main, Action::Align(TextAlign::Center));
        key(edit, VK_B, true);
        key(edit, VK_I, true);
        key(edit, VK_U, true);
        drag(main, (400, 210), (455, 245));
        inspect(|app| {
            let block = &app.active.as_ref().unwrap().draft.value;
            assert_eq!(block.bounds, Rect::new(100, 100, 455, 245));
            assert_eq!(block.style.size, 25);
            assert!(
                block.style.bold && block.style.italic && block.style.underline
            );
            assert_eq!(block.style.align, TextAlign::Center);
            assert_eq!(block.style.color, 0x3986ff);
        });
        unsafe {
            let _ = UpdateWindow(main);
        }
        key(edit, VK_RETURN, false);
        assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
        inspect(|app| {
            assert!(app.active.is_none() && !app.closing);
            assert_eq!(text_at(app, 0).text, "한글 St\r\n두 번째 줄");
        });
        drag(main, (520, 320), (520, 320));
        type_text("보존할 글");
        click_tool(main, Action::Color(0xffffff));
        click_tool(main, Action::FinishText);
        click_tool(main, Action::Tool(Tool::Arrow));
        drag(main, (190, 145), (190, 145));
        key(text_hwnd(), VK_A, true);
        type_text("첫 상자만 수정");
        drag(main, (165, 100), (210, 120));
        key(text_hwnd(), VK_RETURN, false);
        inspect(|app| {
            assert_eq!(app.editor.marks.len(), 2);
            assert_eq!(text_at(app, 0).text, "첫 상자만 수정");
            assert_eq!(text_at(app, 0).bounds, Rect::new(145, 120, 500, 265));
            assert_eq!(text_at(app, 0).style.color, 0x3986ff);
            assert_eq!(text_at(app, 1).text, "보존할 글");
            assert_eq!(text_at(app, 1).style.color, 0xffffff);
        });
        key(main, VK_S, false);
        drag(main, (95, 95), (850, 430));
        key(main, VK_RETURN, false);
        assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 1);
        inspect(|app| assert!(app.pending.is_some()));
        send(main, WM_CLOSE, 0, 0, 0);
    });
}

fn right_drag_is_zoom_only_and_text_cancellation_keeps_the_original() {
    scenario(|main, _| {
        let pan = |from: (i32, i32), to: (i32, i32)| {
            send(main, WM_RBUTTONDOWN, 2, from.0, from.1);
            send(main, WM_MOUSEMOVE, 2, to.0, to.1);
            send(main, WM_RBUTTONUP, 0, to.0, to.1);
        };
        pan((500, 400), (420, 340));
        inspect(|app| assert_eq!(app.editor.view.offset(), Point::new(0., 0.)));
        key(main, VK_T, false);
        drag(main, (200, 160), (440, 235));
        type_text("원본");
        send(main, WM_MOUSEWHEEL, 360 << 16, 200, 160);
        pan((500, 400), (420, 340));
        inspect(|app| {
            assert_eq!(app.editor.view.offset(), Point::new(-280., -220.));
            assert_eq!(
                app.active.as_ref().unwrap().draft.value.bounds,
                Rect::new(200, 160, 440, 235)
            );
        });
        drag(main, (600, 250), (660, 290));
        key(text_hwnd(), VK_RETURN, false);
        inspect(|app| {
            assert_eq!(text_at(app, 0).bounds, Rect::new(200, 160, 470, 255))
        });
        drag(main, (230, 160), (230, 160));
        key(text_hwnd(), VK_A, true);
        type_text("취소");
        key(text_hwnd(), VK_ESCAPE, false);
        inspect(|app| assert_eq!(text_at(app, 0).text, "원본"));
        drag(main, (230, 160), (230, 160));
        click_tool(main, Action::DeleteText);
        inspect(|app| assert!(app.editor.marks.is_empty()));
        key(main, VK_Z, true);
        inspect(|app| assert_eq!(text_at(app, 0).text, "원본"));
        key(main, VK_S, false);
        drag(main, (100, 80), (680, 305));
        let expected = Rect::new(190, 150, 481, 263);
        inspect(|app| assert_eq!(app.editor.copy_rect(), Some(expected)));
        pan((520, 350), (580, 380));
        inspect(|app| assert_eq!(app.editor.copy_rect(), Some(expected)));
        key(main, VK_0, true);
        inspect(|app| {
            assert_eq!(app.editor.view.zoom(), 1.0);
            assert_eq!(app.editor.view.offset(), Point::new(0., 0.));
            assert_eq!(app.editor.copy_rect(), Some(expected));
        });
        click_tool(main, Action::Close);
        assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
    });
}
