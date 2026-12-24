use picagil::i18n::{self, LANGS, Lang};
use picagil::model::TextStyle;
use picagil::trf;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, POINT},
        Graphics::Gdi::{DEFAULT_CHARSET, FW_BOLD, FW_NORMAL, LOGFONTW},
        UI::{
            Controls::Dialogs::*, HiDpi::GetDpiForWindow,
            WindowsAndMessaging::*,
        },
    },
    core::HSTRING,
};

use crate::shortcuts::settings_path;
use crate::text_box::{MAX_FONT, MIN_FONT};

const LANGUAGE_FILE: &str = "language.ini";

fn swap_rgb(value: u32) -> u32 {
    value.swap_bytes() >> 8
}

fn dismissed<T>() -> Result<Option<T>, String> {
    let code = unsafe { CommDlgExtendedError() };
    if code.0 == 0 {
        Ok(None)
    } else {
        Err(
            trf!("설정 창을 열 수 없습니다. 오류 {:#x}", "Couldn't open the settings window. Error {:#x}", "設定ウィンドウを開けません。エラー {:#x}", "无法打开设置窗口。错误 {:#x}"; code.0),
        )
    }
}

/// 저장한 선택이 없거나 읽을 수 없으면 Windows 표시 언어를 사용한다.
pub fn load_language() -> Lang {
    settings_path(LANGUAGE_FILE)
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| {
            Lang::from_code(text.trim().strip_prefix("language=")?)
        })
        .unwrap_or_else(Lang::system)
}

pub fn save_language(lang: Lang) -> Result<(), String> {
    let path = settings_path(LANGUAGE_FILE)?;
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| {
            std::fs::write(&path, format!("language={}\n", lang.code()))
        })
        .map_err(|error| {
            trf!(
                "언어 설정을 저장할 수 없습니다. {error}",
                "Couldn't save the language setting. {error}",
                "言語設定を保存できません。{error}",
                "无法保存语言设置。{error}"
            )
        })
}

pub fn language(owner: HWND) -> Result<Option<Lang>, String> {
    unsafe {
        let menu = CreatePopupMenu().map_err(|e| e.to_string())?;
        let chosen = (|| {
            for (index, lang) in LANGS.into_iter().enumerate() {
                let flags = if lang == i18n::current() {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                AppendMenuW(
                    menu,
                    flags,
                    index + 1,
                    &HSTRING::from(lang.name()),
                )?;
            }
            let mut p = POINT::default();
            // 위치를 읽지 못해도 화면 왼쪽 위에 메뉴를 연다.
            let _ = GetCursorPos(&mut p);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                p.x,
                p.y,
                None,
                owner,
                None,
            );
            // 바깥을 눌러 메뉴를 닫은 클릭은 큐에 남는다. 편집 화면이 받으면
            // 선택 영역이 지워지거나 다른 버튼이 눌리므로 버린다.
            let _ = PeekMessageW(
                &mut MSG::default(),
                None,
                WM_LBUTTONDOWN,
                WM_LBUTTONDOWN,
                PM_REMOVE,
            );
            // 취소하면 0이므로 1부터 시작하는 항목 번호와 구분된다.
            Ok::<_, windows::core::Error>(
                (command.0 as usize)
                    .checked_sub(1)
                    .and_then(|index| LANGS.get(index).copied()),
            )
        })();
        let _ = DestroyMenu(menu);
        chosen.map_err(|e| e.to_string())
    }
}

pub fn color(
    owner: HWND,
    rgb: u32,
    swatches: &mut [COLORREF; 16],
) -> Result<Option<u32>, String> {
    let mut dialog = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(swap_rgb(rgb)),
        lpCustColors: swatches.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut dialog) }.as_bool() {
        Ok(Some(swap_rgb(dialog.rgbResult.0)))
    } else {
        dismissed()
    }
}

fn to_logfont(style: &TextStyle, dpi: u32) -> LOGFONTW {
    let mut log = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        lfHeight: -((style.size * dpi + 48) as i32 / 96),
        lfWeight: if style.bold { FW_BOLD } else { FW_NORMAL }.0 as i32,
        lfItalic: style.italic as u8,
        ..Default::default()
    };
    for (dest, ch) in log.lfFaceName[..31]
        .iter_mut()
        .zip(style.font.encode_utf16())
    {
        *dest = ch;
    }
    log
}

fn from_logfont(style: &TextStyle, log: &LOGFONTW, tenths: i32) -> TextStyle {
    let end = log
        .lfFaceName
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(log.lfFaceName.len());
    // Windows는 1/10 포인트로 반환한다. 출력의 96 DPI에서 원본 픽셀 크기로 변환한다.
    let size =
        ((tenths.max(0) as u32 * 96 + 360) / 720).clamp(MIN_FONT, MAX_FONT);
    TextStyle {
        font: String::from_utf16_lossy(&log.lfFaceName[..end]),
        size,
        bold: log.lfWeight >= 600,
        italic: log.lfItalic != 0,
        ..style.clone()
    }
}

pub fn font(
    owner: HWND,
    style: &TextStyle,
) -> Result<Option<TextStyle>, String> {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let mut log = to_logfont(style, dpi);
    let mut dialog = CHOOSEFONTW {
        lStructSize: size_of::<CHOOSEFONTW>() as u32,
        hwndOwner: owner,
        lpLogFont: &mut log,
        Flags: CF_SCREENFONTS
            | CF_FORCEFONTEXIST
            | CF_LIMITSIZE
            | CF_INITTOLOGFONTSTRUCT
            | CF_NOVERTFONTS
            | CF_SCALABLEONLY,
        nSizeMin: (MIN_FONT * 3 / 4) as i32,
        nSizeMax: (MAX_FONT * 3 / 4) as i32,
        ..Default::default()
    };
    if unsafe { ChooseFontW(&mut dialog) }.as_bool() {
        Ok(Some(from_logfont(style, &log, dialog.iPointSize)))
    } else {
        dismissed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_and_color_conversions_are_in_source_pixels() {
        let style = TextStyle {
            bold: true,
            italic: true,
            underline: true,
            ..Default::default()
        };
        let log = to_logfont(&style, 144);
        assert_eq!(log.lfHeight, -36);
        assert_eq!(from_logfont(&style, &log, 180), style);
        assert_eq!(from_logfont(&style, &log, 270).size, 36);
        assert_eq!(swap_rgb(0x123456), 0x563412);
        assert_eq!(swap_rgb(swap_rgb(0x123456)), 0x123456);
    }
}
