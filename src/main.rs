#![windows_subsystem = "windows"]

mod dialogs;
mod native_edit;
mod overlay;
mod render;
mod shortcut_dialog;
mod shortcuts;
mod text_box;
mod toolbar;

use std::process::ExitCode;
use windows::{
    Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    },
    core::{HSTRING, w},
};

fn run() -> Result<(), String> {
    // 캡처가 끝날 때까지 Picagil 창을 만들지 않는다.
    let tiles = picagil::capture::capture_desktop()?;
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .map_err(|e| format!("그래픽 환경을 초기화할 수 없습니다. {e}"))?;
    let result = overlay::run(tiles);
    unsafe { CoUninitialize() };
    result
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(error),
                    w!("Picagil"),
                    MB_OK | MB_ICONERROR,
                )
            };
            ExitCode::FAILURE
        }
    }
}
