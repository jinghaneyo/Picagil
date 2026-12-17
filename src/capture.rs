use std::{ffi::c_void, mem::size_of, ptr};

use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
            CreateDCW, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
            EnumDisplayMonitors, GdiFlush, HBITMAP, HDC, HGDIOBJ, HMONITOR, SRCCOPY, SelectObject,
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
        return Err("모니터 목록 메모리를 확보하지 못했습니다.".into());
    }
    if !enumerated.as_bool() {
        return Err("모니터 목록을 읽지 못했습니다.".into());
    }
    capture_all(&list.monitors, capture_monitor)
}

fn capture_all(
    monitors: &[Rect],
    mut capture: impl FnMut(Rect) -> Result<Vec<u8>, String>,
) -> Result<Vec<Tile>, String> {
    if monitors.is_empty() {
        return Err("캡처할 모니터가 없습니다.".into());
    }
    let mut tiles: Vec<Tile> = Vec::new();
    tiles
        .try_reserve_exact(monitors.len())
        .map_err(|_| "캡처 목록 메모리를 확보하지 못했습니다.")?;
    for &bounds in monitors {
        if tiles.iter().any(|tile| tile.bounds == bounds) {
            continue;
        }
        let (_, _, expected) = dimensions(bounds)?;
        let pixels = capture(bounds)?;
        if pixels.len() != expected {
            return Err("캡처 픽셀 크기가 모니터 크기와 다릅니다.".into());
        }
        tiles.push(Tile { bounds, pixels });
    }
    Ok(tiles)
}

fn dimensions(bounds: Rect) -> Result<(i32, i32, usize), String> {
    let width = bounds.right.checked_sub(bounds.left).filter(|&v| v > 0);
    let height = bounds.bottom.checked_sub(bounds.top).filter(|&v| v > 0);
    let (Some(width), Some(height)) = (width, height) else {
        return Err("모니터 경계가 유효한 픽셀 크기가 아닙니다.".into());
    };
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul(4))
        .filter(|&v| v <= u32::MAX as usize && v <= isize::MAX as usize)
        .ok_or("모니터 픽셀 크기가 지원 범위를 넘었습니다.")?;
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
    pixels
        .try_reserve_exact(bytes)
        .map_err(|_| "원본 픽셀 메모리를 확보하지 못했습니다.")?;
    let mut surface = CaptureSurface::default();
    let source = source_dc(&mut surface);
    if source.is_invalid() {
        return Err("모니터 화면 DC를 만들지 못했습니다.".into());
    }
    surface.memory = unsafe { CreateCompatibleDC(Some(source)) };
    if surface.memory.is_invalid() {
        return Err("캡처 메모리 DC를 만들지 못했습니다.".into());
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
    .map_err(|error| format!("모니터 픽셀을 복사하지 못했습니다: {error}"))?;
    if !unsafe { GdiFlush() }.as_bool() {
        return Err("캡처 픽셀 복사를 완료하지 못했습니다.".into());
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
    .map_err(|error| format!("캡처 비트맵을 만들지 못했습니다: {error}"))?;
    if bits.is_null() {
        return Err("캡처 비트맵의 픽셀 주소가 없습니다.".into());
    }
    let previous = unsafe { SelectObject(surface.memory, HGDIOBJ(surface.bitmap.0)) };
    if previous.is_invalid() {
        return Err("캡처 비트맵을 메모리 DC에 연결하지 못했습니다.".into());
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
        let bits = create_selected_dib(&mut source_surface, source, 5, 4, 5 * 4 * 4).unwrap();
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
        let captured = capture_from(Rect::new(1, 1, 4, 3), |_| source_surface.memory).unwrap();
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
        assert!(capture_all(&[Rect::new(0, 0, 1, 1)], |_| Ok(vec![0; 3])).is_err());
    }
}
