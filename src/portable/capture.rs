use picagil::model::{Rect, Tile};
use xcap::Monitor;

#[derive(Default)]
pub(super) struct Desktop {
    pub tiles: Vec<Tile>,
    pub monitor_ids: Vec<u32>,
}

pub(super) fn capture_desktop() -> Result<Desktop, String> {
    let monitors =
        Monitor::all().map_err(|error| capture_error("모니터 목록을 읽지 못했습니다", error))?;
    if monitors.is_empty() {
        return Err("캡처할 모니터가 없습니다.".into());
    }
    let mut desktop = Desktop::default();
    desktop
        .tiles
        .try_reserve_exact(monitors.len())
        .map_err(|_| "캡처 목록을 저장할 메모리를 확보하지 못했습니다.".to_owned())?;
    for monitor in monitors {
        let bounds = monitor_bounds(&monitor)?;
        let image = monitor
            .capture_image()
            .map_err(|error| capture_error("모니터 화면을 캡처하지 못했습니다", error))?;
        // 캡처 크기는 논리 크기나 배율의 곱 대신 실제 이미지에서 얻는다.
        let tile = make_tile(
            bounds.left,
            bounds.top,
            image.width(),
            image.height(),
            image.into_raw(),
        )?;
        if !desktop
            .tiles
            .iter()
            .any(|other| other.bounds == tile.bounds)
        {
            let id = monitor
                .id()
                .map_err(|e| capture_error("모니터 ID를 읽지 못했습니다", e))?;
            desktop.monitor_ids.push(id);
            desktop.tiles.push(tile);
        }
    }
    Ok(desktop)
}

/// xcap의 논리 좌표를 원본 픽셀 좌표로 바꾼다.
/// 서로 다른 배율의 모니터에서는 OS의 논리 배치와 픽셀 배치가 다를 수 있다.
fn monitor_bounds(monitor: &Monitor) -> Result<Rect, String> {
    let metadata_error = |error| capture_error("모니터 좌표를 읽지 못했습니다", error);
    let x = monitor.x().map_err(metadata_error)?;
    let y = monitor.y().map_err(metadata_error)?;
    let width = monitor.width().map_err(metadata_error)?;
    let height = monitor.height().map_err(metadata_error)?;
    let scale = monitor.scale_factor().map_err(metadata_error)?;
    scaled_bounds(x, y, width, height, scale)
}

fn scaled_bounds(x: i32, y: i32, width: u32, height: u32, scale: f32) -> Result<Rect, String> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err("모니터의 픽셀 배율이 올바르지 않습니다.".into());
    }
    let scaled = |value: f64| -> Result<i32, String> {
        let value = (value * f64::from(scale)).round();
        if value < f64::from(i32::MIN) || value > f64::from(i32::MAX) {
            return Err("모니터 좌표가 지원 범위를 넘었습니다.".into());
        }
        Ok(value as i32)
    };
    let left = scaled(f64::from(x))?;
    let top = scaled(f64::from(y))?;
    let width = scaled(f64::from(width))?;
    let height = scaled(f64::from(height))?;
    pixel_bounds(left, top, width as u32, height as u32)
}

fn pixel_bounds(left: i32, top: i32, width: u32, height: u32) -> Result<Rect, String> {
    let width = i32::try_from(width).ok().filter(|&value| value > 0);
    let height = i32::try_from(height).ok().filter(|&value| value > 0);
    let (Some(width), Some(height)) = (width, height) else {
        return Err("모니터의 픽셀 크기가 올바르지 않습니다.".into());
    };
    let right = left.checked_add(width);
    let bottom = top.checked_add(height);
    match (right, bottom) {
        (Some(right), Some(bottom)) => Ok(Rect::new(left, top, right, bottom)),
        _ => Err("모니터의 픽셀 경계가 지원 범위를 넘었습니다.".into()),
    }
}

fn make_tile(
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    mut pixels: Vec<u8>,
) -> Result<Tile, String> {
    let bounds = pixel_bounds(left, top, width, height)?;
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|value| value.checked_mul(4))
        .filter(|&value| value <= isize::MAX as usize)
        .ok_or("캡처 이미지 크기가 지원 범위를 넘었습니다.")?;
    if pixels.len() != bytes {
        return Err("캡처 픽셀 크기가 모니터 이미지 크기와 다릅니다.".into());
    }
    // xcap은 위에서 아래 순서 RGBA를 반환하며 Tile은 같은 행 순서 BGRX다.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    Ok(Tile { bounds, pixels })
}

fn capture_error(context: &str, error: impl std::fmt::Display) -> String {
    let hint = if cfg!(target_os = "macos") {
        " macOS 시스템 설정에서 이 앱의 화면 기록 권한을 확인해 주세요."
    } else if cfg!(target_os = "linux") {
        " Wayland에서는 화면 공유 승인이 필요할 수 있으며 compositor의 캡처 지원과 데스크톱 포털을 확인해 주세요."
    } else {
        ""
    };
    format!("{context}. {error}{hint}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_negative_origins_and_fractional_scale_use_pixels() {
        assert_eq!(
            scaled_bounds(-1280, -720, 1280, 720, 1.5).unwrap(),
            Rect::new(-1920, -1080, 0, 0),
        );
        assert_eq!(
            scaled_bounds(1440, 0, 1920, 1080, 1.0).unwrap(),
            Rect::new(1440, 0, 3360, 1080),
        );
    }

    #[test]
    fn image_dimensions_and_row_order_are_preserved_as_bgrx() {
        let tile = make_tile(
            -2,
            -1,
            2,
            2,
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        )
        .unwrap();
        assert_eq!(tile.bounds, Rect::new(-2, -1, 0, 1));
        assert_eq!(
            tile.pixels,
            [3, 2, 1, 255, 7, 6, 5, 255, 11, 10, 9, 255, 15, 14, 13, 255],
        );
    }

    #[test]
    fn invalid_scale_bounds_and_pixel_lengths_are_rejected() {
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(scaled_bounds(0, 0, 1, 1, scale).is_err());
        }
        assert!(scaled_bounds(i32::MAX, 0, 1, 1, 2.0).is_err());
        assert!(pixel_bounds(i32::MAX, 0, 1, 1).is_err());
        assert!(make_tile(0, 0, 0, 1, vec![]).is_err());
        assert!(make_tile(0, 0, u32::MAX, 1, vec![]).is_err());
        assert!(make_tile(0, 0, 1, 1, vec![0; 3]).is_err());
    }
}
