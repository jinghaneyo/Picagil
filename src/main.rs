#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
include!("windows_main.rs");

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod portable;

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() -> std::process::ExitCode {
    portable::run()
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
compile_error!("Picagil은 Windows, macOS, Linux를 지원합니다.");
