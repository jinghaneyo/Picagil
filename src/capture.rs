use crate::{tr, trf};
use std::{ffi::c_void, mem::size_of, ptr};

use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT,
            CreateCompatibleDC, CreateDCW, CreateDIBSection, DIB_RGB_COLORS,
            DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, HBITMAP,
            HDC, HGDIOBJ, HMONITOR, SRCCOPY, SelectObject,
        },
    },
    core::{BOOL, w},
};

use crate::model::{Rect, Tile};

#[derive(Default)]
struct MonitorList {
    monitors: Vec<Rect>,
    allocation_failed: bool,
}

unsafe extern "system" fn enumerate_monitor(
    _: HMONITOR,
    _: HDC,
    bounds: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // EnumDisplayMonitors는 호출이 끝날 때까지 이 포인터를 동기적으로 사용한다.
    let list = unsafe { &mut *(data.0 as *mut MonitorList) };
    if list.monitors.try_reserve(1).is_err() {
        list.allocation_failed = true;
        return BOOL(0);
    }
    let bounds = unsafe { *bounds };
    list.monitors.push(Rect::new(
        bounds.left,
        bounds.top,
        bounds.right,
        bounds.bottom,
    ));
    BOOL(1)
}

/// 모든 모니터를 확보한 경우에만 완성된 원본 목록을 반환한다.
pub fn capture_desktop() -> Result<Vec<Tile>, String> {
    let mut list = MonitorList::default();
    let enumerated = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enumerate_monitor),
            LPARAM((&mut list as *mut MonitorList) as isize),
        )
    };
    if list.allocation_failed {
        return Err(tr!(
            "모니터 목록 메모리를 확보하지 못했습니다.",
            "Not enough memory for the monitor list.",
            "モニター一覧用のメモリを確保できませんでした。",
            "无法为显示器列表分配内存。"
        )
        .into());
    }
    if !enumerated.as_bool() {
        return Err(tr!(
            "모니터 목록을 읽지 못했습니다.",
            "Couldn't read the monitor list.",
            "モニター一覧を読み取れませんでした。",
            "无法读取显示器列表。"
        )
        .into());
    }
    capture_all(&list.monitors, capture_monitor)
}

fn capture_all(
    monitors: &[Rect],
    mut capture: impl FnMut(Rect) -> Result<Vec<u8>, String>,
) -> Result<Vec<Tile>, String> {
    if monitors.is_empty() {
        return Err(tr!(
            "캡처할 모니터가 없습니다.",
            "There is no monitor to capture.",
            "キャプチャするモニターがありません。",
            "没有可截取的显示器。"
        )
        .into());
    }
    let mut tiles: Vec<Tile> = Vec::new();
    tiles.try_reserve_exact(monitors.len()).map_err(|_| {
        tr!(
            "캡처 목록 메모리를 확보하지 못했습니다.",
            "Not enough memory for the capture list.",
            "キャプチャ一覧用のメモリを確保できませんでした。",
            "无法为截图列表分配内存。"
        )
    })?;
    for &bounds in monitors {
        if tiles.iter().any(|tile| tile.bounds == bounds) {
            continue;
        }
        let (_, _, expected) = dimensions(bounds)?;
        let pixels = capture(bounds)?;
        if pixels.len() != expected {
            return Err(tr!(
                "캡처 픽셀 크기가 모니터 크기와 다릅니다.",
                "The captured pixels don't match the monitor size.",
                "キャプチャしたピクセルサイズがモニターのサイズと異なります。",
                "截取的像素尺寸与显示器尺寸不符。"
            )
            .into());
        }
        tiles.push(Tile { bounds, pixels });
    }
    Ok(tiles)
}

fn dimensions(bounds: Rect) -> Result<(i32, i32, usize), String> {
    let width = bounds.right.checked_sub(bounds.left).filter(|&v| v > 0);
    let height = bounds.bottom.checked_sub(bounds.top).filter(|&v| v > 0);
    let (Some(width), Some(height)) = (width, height) else {
        return Err(tr!(
            "모니터 경계가 유효한 픽셀 크기가 아닙니다.",
            "The monitor bounds aren't a valid pixel size.",
            "モニターの境界が有効なピクセルサイズではありません。",
            "显示器边界不是有效的像素尺寸。"
        )
        .into());
    };
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul(4))
        .filter(|&v| v <= u32::MAX as usize && v <= isize::MAX as usize)
        .ok_or(tr!(
            "모니터 픽셀 크기가 지원 범위를 넘었습니다.",
            "The monitor is larger than the supported size.",
            "モニターのピクセルサイズがサポート範囲を超えています。",
            "显示器像素尺寸超出支持范围。"
        ))?;
    Ok((width, height, bytes))
}

#[derive(Default)]
struct CaptureSurface {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Drop for CaptureSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_invalid() {
                let _ = SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
            if !self.memory.is_invalid() {
                let _ = DeleteDC(self.memory);
            }
            if !self.screen.is_invalid() {
                let _ = DeleteDC(self.screen);
            }
        }
    }
}

/// 같은 메모리 DC를 재사용하며 원본 영역 밖은 검정으로 채운다.
pub struct FrameCapture {
    surface: CaptureSurface,
    bounds: Rect,
    bits: *mut u8,
    bytes: usize,
}

impl FrameCapture {
    pub fn new(bounds: Rect) -> Result<Self, String> {
        let source = unsafe { CreateDCW(w!("DISPLAY"), None, None, None) };
        Self::from_dc(bounds, source)
    }

    fn from_dc(bounds: Rect, source: HDC) -> Result<Self, String> {
        let mut surface = CaptureSurface {
            screen: source,
            ..Default::default()
        };
        if source.is_invalid() {
            return Err(tr!(
                "녹화할 화면을 열 수 없습니다.",
                "Couldn't open the screen to record.",
                "録画する画面を開けません。",
                "无法打开要录制的屏幕。"
            )
            .into());
        }
        let (w, h, _) = dimensions(bounds)?;
        let (width, height, bytes) =
            dimensions(Rect::new(0, 0, w + w % 2, h + h % 2))?;
        surface.memory = unsafe { CreateCompatibleDC(Some(source)) };
        if surface.memory.is_invalid() {
            return Err(tr!(
                "녹화용 메모리 DC를 만들 수 없습니다.",
                "Couldn't create a memory DC for recording.",
                "録画用のメモリ DC を作成できません。",
                "无法创建录制用内存 DC。"
            )
            .into());
        }
        let bits =
            create_selected_dib(&mut surface, source, width, height, bytes)?
                .cast::<u8>();
        unsafe {
            ptr::write_bytes(bits, 0, bytes);
            windows::Win32::Graphics::Gdi::IntersectClipRect(
                surface.memory,
                0,
                0,
                w,
                h,
            );
        }
        Ok(Self {
            surface,
            bounds,
            bits,
            bytes,
        })
    }

    pub fn frame(&mut self, pointer: bool) -> Result<&[u8], String> {
        let r = self.bounds;
        let dc = self.surface.memory;
        unsafe {
            BitBlt(
                dc,
                0,
                0,
                r.width(),
                r.height(),
                Some(self.surface.screen),
                r.left,
                r.top,
                SRCCOPY | CAPTUREBLT,
            )
            .map_err(|e| {
                trf!(
                    "녹화 화면을 읽지 못했습니다. {e}",
                    "Couldn't read the recorded screen. {e}",
                    "録画画面を読み取れませんでした。{e}",
                    "无法读取录制画面。{e}"
                )
            })?;
            if pointer {
                draw_pointer(dc, r);
            }
            if !GdiFlush().as_bool() {
                return Err(tr!(
                    "녹화 화면을 동기화하지 못했습니다.",
                    "Couldn't synchronize the recorded screen.",
                    "録画画面を同期できませんでした。",
                    "无法同步录制画面。"
                )
                .into());
            }
            Ok(std::slice::from_raw_parts(self.bits, self.bytes))
        }
    }
}

fn draw_pointer(dc: HDC, r: Rect) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut cursor = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetCursorInfo(&mut cursor).is_err() || cursor.flags != CURSOR_SHOWING
        {
            return;
        }
        let icon = HICON(cursor.hCursor.0);
        let mut info = ICONINFO::default();
        if GetIconInfo(icon, &mut info).is_err() {
            return;
        }
        let _ = DrawIconEx(
            dc,
            cursor.ptScreenPos.x - r.left - info.xHotspot as i32,
            cursor.ptScreenPos.y - r.top - info.yHotspot as i32,
            icon,
            0,
            0,
            0,
            None,
            DI_NORMAL,
        );
        for bitmap in [info.hbmMask, info.hbmColor] {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(bitmap.into());
            }
        }
    }
}

fn capture_monitor(bounds: Rect) -> Result<Vec<u8>, String> {
    capture_from(bounds, |surface| {
        surface.screen = unsafe { CreateDCW(w!("DISPLAY"), None, None, None) };
        surface.screen
    })
}

fn capture_from(
    bounds: Rect,
    source_dc: impl FnOnce(&mut CaptureSurface) -> HDC,
) -> Result<Vec<u8>, String> {
    let (width, height, bytes) = dimensions(bounds)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(bytes).map_err(|_| {
        tr!(
            "원본 픽셀 메모리를 확보하지 못했습니다.",
            "Not enough memory for the captured pixels.",
            "元のピクセル用のメモリを確保できませんでした。",
            "无法为原始像素分配内存。"
        )
    })?;
    let mut surface = CaptureSurface::default();
    let source = source_dc(&mut surface);
    if source.is_invalid() {
        return Err(tr!(
            "모니터 화면 DC를 만들지 못했습니다.",
            "Couldn't create a DC for the monitor.",
            "モニター画面の DC を作成できませんでした。",
            "无法创建显示器屏幕 DC。"
        )
        .into());
    }
    surface.memory = unsafe { CreateCompatibleDC(Some(source)) };
    if surface.memory.is_invalid() {
        return Err(tr!(
            "캡처 메모리 DC를 만들지 못했습니다.",
            "Couldn't create a memory DC for capture.",
            "キャプチャ用のメモリ DC を作成できませんでした。",
            "无法创建截图内存 DC。"
        )
        .into());
    }
    let bits = create_selected_dib(&mut surface, source, width, height, bytes)?;
    // 전체 화면 DC에서 모니터의 부호 있는 가상 화면 좌표를 원본 시작점으로 쓴다.
    unsafe {
        BitBlt(
            surface.memory,
            0,
            0,
            width,
            height,
            Some(source),
            bounds.left,
            bounds.top,
            SRCCOPY | CAPTUREBLT,
        )
    }
    .map_err(|error| {
        trf!(
            "모니터 픽셀을 복사하지 못했습니다: {error}",
            "Couldn't copy the monitor pixels: {error}",
            "モニターのピクセルをコピーできませんでした: {error}",
            "无法复制显示器像素：{error}"
        )
    })?;
    if !unsafe { GdiFlush() }.as_bool() {
        return Err(tr!(
            "캡처 픽셀 복사를 완료하지 못했습니다.",
            "Couldn't finish copying the captured pixels.",
            "キャプチャしたピクセルのコピーを完了できませんでした。",
            "无法完成截图像素的复制。"
        )
        .into());
    }
    unsafe {
        ptr::copy_nonoverlapping(bits.cast::<u8>(), pixels.as_mut_ptr(), bytes);
        pixels.set_len(bytes);
    }
    Ok(pixels)
}

fn create_selected_dib(
    surface: &mut CaptureSurface,
    source: HDC,
    width: i32,
    height: i32,
    bytes: usize,
) -> Result<*mut c_void, String> {
    let bitmap_info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: bytes as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = ptr::null_mut();
    surface.bitmap = unsafe {
        CreateDIBSection(
            Some(source),
            &bitmap_info,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )
    }
    .map_err(|error| {
        trf!(
            "캡처 비트맵을 만들지 못했습니다: {error}",
            "Couldn't create the capture bitmap: {error}",
            "キャプチャ用ビットマップを作成できませんでした: {error}",
            "无法创建截图位图：{error}"
        )
    })?;
    if bits.is_null() {
        return Err(tr!(
            "캡처 비트맵의 픽셀 주소가 없습니다.",
            "The capture bitmap has no pixel address.",
            "キャプチャ用ビットマップのピクセルアドレスがありません。",
            "截图位图没有像素地址。"
        )
        .into());
    }
    let previous =
        unsafe { SelectObject(surface.memory, HGDIOBJ(surface.bitmap.0)) };
    if previous.is_invalid() {
        return Err(tr!(
            "캡처 비트맵을 메모리 DC에 연결하지 못했습니다.",
            "Couldn't attach the capture bitmap to the memory DC.",
            "キャプチャ用ビットマップをメモリ DC に接続できませんでした。",
            "无法将截图位图连接到内存 DC。"
        )
        .into());
    }
    surface.previous = previous;
    Ok(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_memory_dc_captures_offset_region_in_top_down_order() {
        let mut source_surface = CaptureSurface {
            memory: unsafe { CreateCompatibleDC(None) },
            ..Default::default()
        };
        assert!(!source_surface.memory.is_invalid());
        let source = source_surface.memory;
        let bits =
            create_selected_dib(&mut source_surface, source, 5, 4, 5 * 4 * 4)
                .unwrap();
        // 화면 대신 메모리 비트맵에 위치마다 구별되는 BGR 값을 직접 채운다.
        let mut source_pixels = [0u8; 5 * 4 * 4];
        for y in 0..4 {
            for x in 0..5 {
                let index = (y * 5 + x) * 4;
                source_pixels[index..index + 4].copy_from_slice(&[
                    10 + x as u8,
                    40 + y as u8,
                    70 + (y * 5 + x) as u8,
                    255,
                ]);
            }
        }
        unsafe {
            ptr::copy_nonoverlapping(
                source_pixels.as_ptr(),
                bits.cast::<u8>(),
                source_pixels.len(),
            )
        };
        let captured =
            capture_from(Rect::new(1, 1, 4, 3), |_| source_surface.memory)
                .unwrap();
        assert_eq!(captured.len(), 24);
        let expected_bgr = [
            [11, 41, 76],
            [12, 41, 77],
            [13, 41, 78],
            [11, 42, 81],
            [12, 42, 82],
            [13, 42, 83],
        ];
        for (pixel, expected) in captured.chunks_exact(4).zip(expected_bgr) {
            assert_eq!(&pixel[..3], expected);
        }
        // 홀수 크기 영역을 반복해서 읽을 때 인접 픽셀이 패딩에 섞이지 않아야 한다.
        let dc = std::mem::take(&mut source_surface.memory);
        let mut video =
            FrameCapture::from_dc(Rect::new(1, 1, 4, 4), dc).unwrap();
        for _ in 0..2 {
            let image = video.frame(false).unwrap();
            assert_eq!(image.len(), 4 * 4 * 4);
            assert_eq!(&image[..3], &[11, 41, 76]);
            assert_eq!(&image[40..43], &[13, 43, 88]);
            assert_eq!(&image[12..16], &[0; 4]);
            assert_eq!(&image[48..], &[0; 16]);
        }
        source_surface.memory = std::mem::take(&mut video.surface.screen);
    }

    #[test]
    fn duplicate_monitor_rectangles_are_captured_once() {
        let a = Rect::new(-2, -1, 0, 1);
        let b = Rect::new(0, 0, 1, 1);
        let mut captured = Vec::new();
        let tiles = capture_all(&[a, a, b], |bounds| {
            captured.push(bounds);
            Ok(vec![7; dimensions(bounds)?.2])
        })
        .unwrap();
        assert_eq!(captured, [a, b]);
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].pixels.len(), 16);
    }

    #[test]
    fn one_monitor_failure_discards_all_partial_results() {
        let monitors = [
            Rect::new(-1, 0, 0, 1),
            Rect::new(0, 0, 1, 1),
            Rect::new(1, 0, 2, 1),
        ];
        let mut calls = 0;
        let result = capture_all(&monitors, |_| {
            calls += 1;
            if calls == 2 {
                Err("시험 캡처 오류".into())
            } else {
                Ok(vec![0; 4])
            }
        });
        assert_eq!(result.err().as_deref(), Some("시험 캡처 오류"));
        assert_eq!(calls, 2);
    }

    #[test]
    fn invalid_or_overflowing_monitor_size_is_rejected() {
        for bounds in [
            Rect::new(1, 0, 1, 1),
            Rect::new(i32::MIN, 0, i32::MAX, 1),
            Rect::new(0, 0, i32::MAX, i32::MAX),
        ] {
            assert!(dimensions(bounds).is_err());
        }
        assert!(capture_all(&[], |_| unreachable!()).is_err());
        assert!(
            capture_all(&[Rect::new(0, 0, 1, 1)], |_| Ok(vec![0; 3])).is_err()
        );
    }
}
