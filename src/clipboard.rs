use crate::{tr, trf};
use std::{mem, ptr};

use windows::Win32::{
    Foundation::{
        ERROR_SUCCESS, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND,
        SetLastError,
    },
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        },
        Memory::{
            GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
        },
        Ole::CF_DIB,
    },
    UI::WindowsAndMessaging::IsWindow,
};

use crate::model::Image;

#[derive(Debug, PartialEq, Eq)]
pub enum CopyError {
    Busy,
    Failed(String),
}

struct GlobalMemory(HGLOBAL);

impl Drop for GlobalMemory {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalFree(Some(self.0));
        }
    }
}

struct LockedMemory {
    handle: HGLOBAL,
    active: bool,
}

impl LockedMemory {
    fn unlock(&mut self) -> Result<(), String> {
        // 마지막 잠금의 정상 해제도 0을 반환하므로 이전 오류를 먼저 지운다.
        unsafe { SetLastError(ERROR_SUCCESS) };
        let result = unsafe { GlobalUnlock(self.handle) };
        if result.is_err() && unsafe { GetLastError() } != ERROR_SUCCESS {
            return Err(tr!(
                "클립보드 메모리 잠금을 해제하지 못했습니다.",
                "Couldn't unlock clipboard memory.",
                "クリップボードのメモリのロックを解除できませんでした。",
                "无法解除剪贴板内存锁定。"
            )
            .into());
        }
        self.active = false;
        Ok(())
    }
}

impl Drop for LockedMemory {
    fn drop(&mut self) {
        if self.active {
            let _ = self.unlock();
        }
    }
}

/// 등록 전에는 앱이 소유하며, 성공한 등록 뒤에는 Windows가 소유한다.
pub struct PreparedDib {
    memory: Option<GlobalMemory>,
}

impl PreparedDib {
    pub fn new(image: &Image) -> Result<Self, String> {
        let bytes = dib_bytes(image)?;
        let memory = GlobalMemory(
            unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len()) }
                .map_err(|error| {
                    trf!("클립보드 메모리를 확보하지 못했습니다: {error}", "Couldn't allocate clipboard memory: {error}", "クリップボード用のメモリを確保できませんでした: {error}", "无法分配剪贴板内存：{error}")
                })?,
        );
        let address = unsafe { GlobalLock(memory.0) };
        if address.is_null() {
            return Err(tr!(
                "클립보드 메모리를 잠그지 못했습니다.",
                "Couldn't lock clipboard memory.",
                "クリップボードのメモリをロックできませんでした。",
                "无法锁定剪贴板内存。"
            )
            .into());
        }
        let mut locked = LockedMemory {
            handle: memory.0,
            active: true,
        };
        unsafe {
            ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                address.cast::<u8>(),
                bytes.len(),
            )
        };
        locked.unlock()?;
        Ok(Self {
            memory: Some(memory),
        })
    }

    pub fn try_publish(&mut self, owner: HWND) -> Result<(), CopyError> {
        self.publish_with(owner, &mut WindowsClipboard)
    }

    fn publish_with(
        &mut self,
        owner: HWND,
        api: &mut impl ClipboardApi,
    ) -> Result<(), CopyError> {
        let handle = self
            .memory
            .as_ref()
            .ok_or_else(|| {
                CopyError::Failed(
                    tr!(
                        "이미 클립보드에 전달한 이미지입니다.",
                        "This image was already sent to the clipboard.",
                        "この画像はすでにクリップボードに渡されています。",
                        "该图像已传递到剪贴板。"
                    )
                    .into(),
                )
            })?
            .0;
        if !api.valid_owner(owner) {
            return Err(CopyError::Failed(
                tr!(
                    "클립보드를 소유할 편집 창이 없습니다.",
                    "There is no editing window to own the clipboard.",
                    "クリップボードを所有する編集ウィンドウがありません。",
                    "没有可拥有剪贴板的编辑窗口。"
                )
                .into(),
            ));
        }
        api.open(owner)?;
        let session = ClipboardSession { api, active: true };
        let operation = (|| {
            session.api.empty()?;
            session.api.set(handle)?;
            // SetClipboardData가 성공한 순간부터 닫기 결과와 무관하게 앱은 해제할 수 없다.
            mem::forget(self.memory.take().expect("등록 전 메모리 소유"));
            Ok::<(), String>(())
        })();
        let closed = session.close();
        match (operation, closed) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => {
                Err(CopyError::Failed(error))
            }
            (Err(error), Err(close_error)) => {
                Err(CopyError::Failed(format!("{error} {close_error}")))
            }
        }
    }
}

fn dib_bytes(image: &Image) -> Result<Vec<u8>, String> {
    if image.width == 0
        || image.height == 0
        || image.width > i32::MAX as u32
        || image.height > i32::MAX as u32
    {
        return Err(tr!(
            "복사할 이미지 크기가 유효하지 않습니다.",
            "The size of the image to copy isn't valid.",
            "コピーする画像のサイズが無効です。",
            "要复制的图像尺寸无效。"
        )
        .into());
    }
    let width = image.width as usize;
    let height = image.height as usize;
    let source_stride = width.checked_mul(4).ok_or(tr!(
        "이미지 행 크기가 너무 큽니다.",
        "The image row is too large.",
        "画像の行サイズが大きすぎます。",
        "图像行过大。"
    ))?;
    let expected = source_stride.checked_mul(height).ok_or(tr!(
        "이미지 크기가 너무 큽니다.",
        "The image is too large.",
        "画像サイズが大きすぎます。",
        "图像过大。"
    ))?;
    if expected > isize::MAX as usize || image.pixels.len() != expected {
        return Err(tr!(
            "이미지 픽셀 수가 가로·세로 크기와 다릅니다.",
            "The image pixel count doesn't match its width and height.",
            "画像のピクセル数が縦横のサイズと一致しません。",
            "图像像素数与宽高不符。"
        )
        .into());
    }
    let stride = width
        .checked_mul(3)
        .and_then(|n| n.checked_add(3))
        .map(|n| n & !3)
        .ok_or(tr!(
            "클립보드 행 크기가 너무 큽니다.",
            "The clipboard row is too large.",
            "クリップボードの行サイズが大きすぎます。",
            "剪贴板行过大。"
        ))?;
    let payload = stride
        .checked_mul(height)
        .filter(|&n| n <= u32::MAX as usize)
        .ok_or(tr!(
            "클립보드 이미지 크기가 지원 범위를 넘었습니다.",
            "The clipboard image is larger than the supported size.",
            "クリップボードの画像サイズがサポート範囲を超えています。",
            "剪贴板图像尺寸超出支持范围。"
        ))?;
    let total = payload
        .checked_add(40)
        .filter(|&n| n <= isize::MAX as usize)
        .ok_or(tr!(
            "클립보드 메모리 크기가 너무 큽니다.",
            "The clipboard memory size is too large.",
            "クリップボードのメモリサイズが大きすぎます。",
            "剪贴板内存过大。"
        ))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(total).map_err(|_| {
        tr!(
            "클립보드 변환 메모리를 확보하지 못했습니다.",
            "Not enough memory to convert the image for the clipboard.",
            "クリップボード変換用のメモリを確保できませんでした。",
            "无法为剪贴板转换分配内存。"
        )
    })?;
    bytes.resize(total, 0);
    // CF_DIB는 BMP 파일 헤더 없이 40바이트 BITMAPINFOHEADER부터 시작한다.
    bytes[0..4].copy_from_slice(&40u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&image.width.to_le_bytes());
    bytes[8..12].copy_from_slice(&image.height.to_le_bytes());
    bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&24u16.to_le_bytes());
    bytes[20..24].copy_from_slice(&(payload as u32).to_le_bytes());
    for output_y in 0..height {
        let source_y = height - 1 - output_y;
        let source = &image.pixels
            [source_y * source_stride..(source_y + 1) * source_stride];
        let target =
            &mut bytes[40 + output_y * stride..40 + (output_y + 1) * stride];
        for (input, output) in
            source.chunks_exact(4).zip(target.chunks_exact_mut(3))
        {
            output.copy_from_slice(&input[..3]);
        }
    }
    Ok(bytes)
}

trait ClipboardApi {
    fn valid_owner(&self, owner: HWND) -> bool;
    fn open(&mut self, owner: HWND) -> Result<(), CopyError>;
    fn empty(&mut self) -> Result<(), String>;
    fn set(&mut self, handle: HGLOBAL) -> Result<(), String>;
    fn close(&mut self) -> Result<(), String>;
}

struct WindowsClipboard;

impl ClipboardApi for WindowsClipboard {
    fn valid_owner(&self, owner: HWND) -> bool {
        !owner.is_invalid() && unsafe { IsWindow(Some(owner)) }.as_bool()
    }

    fn open(&mut self, owner: HWND) -> Result<(), CopyError> {
        unsafe { OpenClipboard(Some(owner)) }.map_err(|_| CopyError::Busy)
    }

    fn empty(&mut self) -> Result<(), String> {
        unsafe { EmptyClipboard() }.map_err(|error| {
            trf!(
                "클립보드를 비우지 못했습니다: {error}",
                "Couldn't clear the clipboard: {error}",
                "クリップボードを空にできませんでした: {error}",
                "无法清空剪贴板：{error}"
            )
        })
    }

    fn set(&mut self, handle: HGLOBAL) -> Result<(), String> {
        unsafe { SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(handle.0))) }
            .map(|_| ())
            .map_err(|error| {
                trf!(
                    "클립보드에 이미지를 등록하지 못했습니다: {error}",
                    "Couldn't put the image on the clipboard: {error}",
                    "クリップボードに画像を登録できませんでした: {error}",
                    "无法将图像放入剪贴板：{error}"
                )
            })
    }

    fn close(&mut self) -> Result<(), String> {
        unsafe { CloseClipboard() }.map_err(|error| {
            trf!(
                "클립보드를 닫지 못했습니다: {error}",
                "Couldn't close the clipboard: {error}",
                "クリップボードを閉じられませんでした: {error}",
                "无法关闭剪贴板：{error}"
            )
        })
    }
}

struct ClipboardSession<'a, A: ClipboardApi> {
    api: &'a mut A,
    active: bool,
}

impl<A: ClipboardApi> ClipboardSession<'_, A> {
    fn close(mut self) -> Result<(), String> {
        self.active = false;
        self.api.close()
    }
}

impl<A: ClipboardApi> Drop for ClipboardSession<'_, A> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.api.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Image {
        Image {
            width: 1,
            height: 2,
            pixels: vec![1, 2, 3, 255, 4, 5, 6, 99],
        }
    }

    #[derive(Default)]
    struct FakeClipboard {
        busy: bool,
        fail_empty: bool,
        fail_set: bool,
        fail_close: bool,
        calls: Vec<&'static str>,
        transferred: Option<GlobalMemory>,
        handles: Vec<HGLOBAL>,
    }

    impl ClipboardApi for FakeClipboard {
        fn valid_owner(&self, _: HWND) -> bool {
            true
        }
        fn open(&mut self, _: HWND) -> Result<(), CopyError> {
            self.calls.push("open");
            if self.busy {
                Err(CopyError::Busy)
            } else {
                Ok(())
            }
        }
        fn empty(&mut self) -> Result<(), String> {
            self.calls.push("empty");
            if self.fail_empty {
                Err("시험 비우기 오류".into())
            } else {
                Ok(())
            }
        }
        fn set(&mut self, handle: HGLOBAL) -> Result<(), String> {
            self.calls.push("set");
            self.handles.push(handle);
            if self.fail_set {
                Err("시험 기록 오류".into())
            } else {
                self.transferred = Some(GlobalMemory(handle));
                Ok(())
            }
        }
        fn close(&mut self) -> Result<(), String> {
            self.calls.push("close");
            if self.fail_close {
                Err("시험 닫기 오류".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn dib_is_24_bit_bottom_up_with_zero_padding() {
        let bytes = dib_bytes(&image()).unwrap();
        assert_eq!(bytes.len(), 48);
        assert_eq!(&bytes[0..4], &40u32.to_le_bytes());
        assert_eq!(&bytes[4..12], &[1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(&bytes[12..20], &[1, 0, 24, 0, 0, 0, 0, 0]);
        assert_eq!(&bytes[20..24], &8u32.to_le_bytes());
        assert_eq!(&bytes[40..], &[4, 5, 6, 0, 1, 2, 3, 0]);
        for width in 1..=4 {
            let image = Image {
                width,
                height: 1,
                pixels: vec![9; width as usize * 4],
            };
            let bytes = dib_bytes(&image).unwrap();
            let row = &bytes[40..];
            assert_eq!(row.len() % 4, 0);
            assert!(row[..width as usize * 3].iter().all(|&b| b == 9));
            assert!(row[width as usize * 3..].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn invalid_dimensions_and_pixel_lengths_are_rejected() {
        for (width, height, pixels) in [
            (0, 1, vec![]),
            (1, 0, vec![]),
            (1, 1, vec![0; 3]),
            (1, 1, vec![0; 5]),
            (u32::MAX, 1, vec![]),
            (i32::MAX as u32, i32::MAX as u32, vec![]),
        ] {
            assert!(
                PreparedDib::new(&Image {
                    width,
                    height,
                    pixels
                })
                .is_err()
            );
        }
    }

    #[test]
    fn prepared_dib_uses_unlocked_moveable_memory() {
        let dib = PreparedDib::new(&image()).unwrap();
        let handle = dib.memory.as_ref().unwrap().0;
        let address = unsafe { GlobalLock(handle) };
        assert!(!address.is_null());
        assert_eq!(
            unsafe { std::slice::from_raw_parts(address.cast::<u8>(), 48) },
            dib_bytes(&image()).unwrap()
        );
        let mut locked = LockedMemory {
            handle,
            active: true,
        };
        locked.unlock().unwrap();
    }

    #[test]
    fn busy_can_retry_same_memory_without_emptying_clipboard() {
        let mut dib = PreparedDib::new(&image()).unwrap();
        let handle = dib.memory.as_ref().unwrap().0;
        let mut api = FakeClipboard {
            busy: true,
            ..Default::default()
        };
        assert_eq!(
            dib.publish_with(HWND::default(), &mut api),
            Err(CopyError::Busy)
        );
        assert_eq!(api.calls, ["open"]);
        assert_eq!(dib.memory.as_ref().unwrap().0, handle);
        api.busy = false;
        assert_eq!(dib.publish_with(HWND::default(), &mut api), Ok(()));
        assert_eq!(api.calls, ["open", "open", "empty", "set", "close"]);
        assert_eq!(api.handles, [handle]);
        assert!(dib.memory.is_none());
        assert!(dib.publish_with(HWND::default(), &mut api).is_err());
        assert_eq!(api.handles.len(), 1);
    }

    #[test]
    fn write_failure_closes_clipboard_and_retains_memory_for_retry() {
        let mut dib = PreparedDib::new(&image()).unwrap();
        let handle = dib.memory.as_ref().unwrap().0;
        let mut api = FakeClipboard {
            fail_set: true,
            ..Default::default()
        };
        assert_eq!(
            dib.publish_with(HWND::default(), &mut api),
            Err(CopyError::Failed("시험 기록 오류".into()))
        );
        assert_eq!(api.calls, ["open", "empty", "set", "close"]);
        assert_eq!(dib.memory.as_ref().unwrap().0, handle);
        assert!(api.transferred.is_none());
        api.fail_set = false;
        assert!(dib.publish_with(HWND::default(), &mut api).is_ok());
        assert_eq!(api.handles, [handle, handle]);
    }

    #[test]
    fn empty_failure_still_closes_and_does_not_transfer() {
        let mut dib = PreparedDib::new(&image()).unwrap();
        let mut api = FakeClipboard {
            fail_empty: true,
            ..Default::default()
        };
        assert!(dib.publish_with(HWND::default(), &mut api).is_err());
        assert_eq!(api.calls, ["open", "empty", "close"]);
        assert!(dib.memory.is_some());
        assert!(api.transferred.is_none());
    }

    #[test]
    fn close_failure_is_error_but_successful_write_has_transferred_ownership() {
        let mut dib = PreparedDib::new(&image()).unwrap();
        let mut api = FakeClipboard {
            fail_close: true,
            ..Default::default()
        };
        assert_eq!(
            dib.publish_with(HWND::default(), &mut api),
            Err(CopyError::Failed("시험 닫기 오류".into()))
        );
        assert!(dib.memory.is_none());
        assert!(api.transferred.is_some());
        assert_eq!(api.calls, ["open", "empty", "set", "close"]);
        drop(dib);
        let handle = api.transferred.as_ref().unwrap().0;
        let address = unsafe { GlobalLock(handle) };
        assert!(!address.is_null());
        let mut locked = LockedMemory {
            handle,
            active: true,
        };
        locked.unlock().unwrap();
    }

    #[test]
    fn invalid_owner_is_rejected_before_opening() {
        let mut dib = PreparedDib::new(&image()).unwrap();
        assert!(matches!(
            dib.try_publish(HWND::default()),
            Err(CopyError::Failed(_))
        ));
        assert!(dib.memory.is_some());
    }
}
