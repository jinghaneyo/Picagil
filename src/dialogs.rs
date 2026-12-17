use picagil::model::TextStyle;
use windows::Win32::{
    Foundation::{COLORREF, HWND},
    Graphics::Gdi::{DEFAULT_CHARSET, FW_BOLD, FW_NORMAL, LOGFONTW},
    UI::{Controls::Dialogs::*, HiDpi::GetDpiForWindow},
};

use crate::text_box::{MAX_FONT, MIN_FONT};

fn swap_rgb(value: u32) -> u32 {
    value.swap_bytes() >> 8
}

fn dismissed<T>() -> Result<Option<T>, String> {
    let code = unsafe { CommDlgExtendedError() };
    if code.0 == 0 {
        Ok(None)
    } else {
        Err(format!("설정 창을 열 수 없습니다. 오류 {:#x}", code.0))
    }
}

pub fn color(owner: HWND, rgb: u32, swatches: &mut [COLORREF; 16]) -> Result<Option<u32>, String> {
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
    let size = ((tenths.max(0) as u32 * 96 + 360) / 720).clamp(MIN_FONT, MAX_FONT);
    TextStyle {
        font: String::from_utf16_lossy(&log.lfFaceName[..end]),
        size,
        bold: log.lfWeight >= 600,
        italic: log.lfItalic != 0,
        ..style.clone()
    }
}

pub fn font(owner: HWND, style: &TextStyle) -> Result<Option<TextStyle>, String> {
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
