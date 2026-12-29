use picagil::{tr, trf};
use std::path::Path;

use windows::{
    Win32::{Media::MediaFoundation::*, System::LibraryLoader::LoadLibraryW},
    core::{GUID, HSTRING, w},
};

struct MediaFoundation;

impl MediaFoundation {
    fn start() -> Result<Self, String> {
        // 미디어 구성 요소가 없는 Windows N에서는 지연 로드가 앱을 끝내므로 먼저 확인한다.
        unsafe {
            LoadLibraryW(w!("mfreadwrite.dll"))
                .and_then(|_| MFStartup(MF_VERSION, MFSTARTUP_FULL))
        }
        .map_err(|error| {
            trf!(
                "영상 저장 환경을 초기화하지 못했습니다. {error}",
                "Couldn't initialize video saving. {error}",
                "動画の保存環境を初期化できませんでした。{error}",
                "无法初始化视频保存环境。{error}"
            )
        })?;
        Ok(Self)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

/// 호출 스레드의 COM MTA 초기화와 출력 파일 예약은 호출부에서 담당한다.
pub struct VideoWriter {
    // Rust의 필드 해제 순서에 따라 COM 객체를 MFShutdown보다 먼저 해제한다.
    writer: IMFSinkWriter,
    video_stream: u32,
    audio_stream: Option<u32>,
    frame_bytes: usize,
    _foundation: MediaFoundation,
}

// SAFETY: 모든 호출 스레드가 같은 COM MTA에 있고 한 번에 한 스레드만 사용한다.
unsafe impl Send for VideoWriter {}

impl VideoWriter {
    pub fn new(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        audio: bool,
    ) -> Result<Self, String> {
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || fps == 0
        {
            return Err(
                tr!("영상 크기는 양의 짝수이고 초당 프레임 수는 양수여야 합니다.", "The video size must be positive and even, and the frame rate must be positive.", "動画のサイズは正の偶数、フレームレートは正の数である必要があります。", "视频尺寸必须为正偶数，帧率必须为正数。")
                    .into(),
            );
        }
        let stride = width
            .checked_mul(4)
            .filter(|stride| *stride <= i32::MAX as u32)
            .ok_or(tr!(
                "영상 한 행의 크기가 지원 범위를 벗어났습니다.",
                "The video row size is out of the supported range.",
                "動画の 1 行のサイズがサポート範囲を超えています。",
                "视频单行大小超出支持范围。"
            ))?;
        let frame_bytes = stride.checked_mul(height).ok_or(tr!(
            "영상 프레임의 크기가 지원 범위를 벗어났습니다.",
            "The video frame size is out of the supported range.",
            "動画フレームのサイズがサポート範囲を超えています。",
            "视频帧大小超出支持范围。"
        ))?;
        let bitrate = (u64::from(width) * u64::from(height) * u64::from(fps)
            / 5)
        .clamp(1_000_000, 100_000_000) as u32;
        let foundation = MediaFoundation::start()?;
        let configured = unsafe {
            (|| -> windows::core::Result<_> {
                let writer = MFCreateSinkWriterFromURL(
                    &HSTRING::from(path.as_os_str()),
                    None,
                    None,
                )?;

                let output =
                    video_type(MFVideoFormat_H264, width, height, fps)?;
                output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
                // High 프로파일은 4K 프레임을 지원하며 레벨은 인코더가 선택한다.
                output.SetUINT32(&MF_MT_MPEG2_PROFILE, 100)?;
                let video_stream = writer.AddStream(&output)?;

                let input =
                    video_type(MFVideoFormat_RGB32, width, height, fps)?;
                // 양수 stride는 첫 행이 영상 상단인 BGRA 메모리 배치를 뜻한다.
                input.SetUINT32(&MF_MT_DEFAULT_STRIDE, stride)?;
                input.SetUINT32(&MF_MT_SAMPLE_SIZE, frame_bytes)?;
                input.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
                input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
                writer.SetInputMediaType(video_stream, &input, None)?;

                let audio_stream = if audio {
                    let output = audio_type(MFAudioFormat_AAC)?;
                    output
                        .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)?;
                    let stream = writer.AddStream(&output)?;
                    let input = audio_type(MFAudioFormat_PCM)?;
                    input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                    input.SetUINT32(
                        &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                        48_000 * 4,
                    )?;
                    input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
                    writer.SetInputMediaType(stream, &input, None)?;
                    Some(stream)
                } else {
                    None
                };
                writer.BeginWriting()?;
                Ok((writer, video_stream, audio_stream))
            })()
        };
        let (writer, video_stream, audio_stream) =
            configured.map_err(|error| {
                trf!(
                    "MP4 영상 인코더를 준비하지 못했습니다. {error}",
                    "Couldn't prepare the MP4 video encoder. {error}",
                    "MP4 動画エンコーダーを準備できませんでした。{error}",
                    "无法准备 MP4 视频编码器。{error}"
                )
            })?;
        Ok(Self {
            writer,
            video_stream,
            audio_stream,
            frame_bytes: frame_bytes as usize,
            _foundation: foundation,
        })
    }

    pub fn video(
        &mut self,
        bgra: &[u8],
        time: i64,
        duration: i64,
    ) -> Result<(), String> {
        if bgra.len() != self.frame_bytes {
            return Err(
                trf!("영상 프레임 크기가 일치하지 않습니다. 필요: {}, 입력: {} 바이트", "The video frame size doesn't match. Expected {} bytes, got {}.", "動画フレームのサイズが一致しません。必要: {}、入力: {} バイト", "视频帧大小不匹配。需要：{}，输入：{} 字节";
                    self.frame_bytes,
                    bgra.len()
                ),
            );
        }
        self.write(self.video_stream, bgra, time, duration)
            .map_err(|error| {
                trf!(
                    "영상 프레임을 저장하지 못했습니다. {error}",
                    "Couldn't save a video frame. {error}",
                    "動画フレームを保存できませんでした。{error}",
                    "无法保存视频帧。{error}"
                )
            })
    }

    pub fn audio(
        &mut self,
        pcm: &[i16],
        time: i64,
        duration: i64,
    ) -> Result<(), String> {
        let stream = self.audio_stream.ok_or(tr!(
            "이 영상에는 오디오 트랙이 없습니다.",
            "This video has no audio track.",
            "この動画にはオーディオトラックがありません。",
            "此视频没有音轨。"
        ))?;
        if pcm.is_empty() || !pcm.len().is_multiple_of(2) {
            return Err(tr!("오디오 입력은 비어 있지 않은 2채널 interleaved PCM이어야 합니다.", "Audio input must be non-empty two-channel interleaved PCM.", "オーディオ入力は空でない 2 チャンネルの interleaved PCM である必要があります。", "音频输入必须是非空的双声道 interleaved PCM。").into());
        }
        // Windows의 i16 메모리 배치는 PCM 입력과 같은 little-endian이다.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                pcm.as_ptr().cast::<u8>(),
                std::mem::size_of_val(pcm),
            )
        };
        self.write(stream, bytes, time, duration).map_err(|error| {
            trf!(
                "오디오를 저장하지 못했습니다. {error}",
                "Couldn't save the audio. {error}",
                "オーディオを保存できませんでした。{error}",
                "无法保存音频。{error}"
            )
        })
    }

    fn write(
        &self,
        stream: u32,
        bytes: &[u8],
        time: i64,
        duration: i64,
    ) -> Result<(), String> {
        if time < 0 || duration <= 0 || time.checked_add(duration).is_none() {
            return Err(
                tr!("샘플 시각과 길이는 유효한 100ns 단위의 양수 범위여야 합니다.", "The sample time and duration must be valid positive 100 ns values.", "サンプルの時刻と長さは 100ns 単位の有効な正の範囲である必要があります。", "样本时间和时长必须是有效的 100ns 单位正值。")
                    .into(),
            );
        }
        let length = u32::try_from(bytes.len()).map_err(|_| {
            tr!(
                "샘플 크기가 너무 큽니다.",
                "The sample is too large.",
                "サンプルサイズが大きすぎます。",
                "样本过大。"
            )
        })?;
        unsafe {
            (|| -> windows::core::Result<()> {
                let buffer = MFCreateMemoryBuffer(length)?;
                let mut data = std::ptr::null_mut();
                buffer.Lock(&mut data, None, None)?;
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    data,
                    bytes.len(),
                );
                buffer.Unlock()?;
                buffer.SetCurrentLength(length)?;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(time)?;
                sample.SetSampleDuration(duration)?;
                self.writer.WriteSample(stream, &sample)
            })()
        }
        .map_err(|error| {
            trf!(
                "미디어 샘플 쓰기에 실패했습니다. {error}",
                "Couldn't write a media sample. {error}",
                "メディアサンプルの書き込みに失敗しました。{error}",
                "写入媒体样本失败。{error}"
            )
        })
    }

    pub fn finish(self) -> Result<(), String> {
        unsafe { self.writer.Finalize() }.map_err(|error| {
            trf!(
                "MP4 파일 마무리에 실패했습니다. {error}",
                "Couldn't finish the MP4 file. {error}",
                "MP4 ファイルの最終処理に失敗しました。{error}",
                "完成 MP4 文件失败。{error}"
            )
        })
    }
}

unsafe fn video_type(
    subtype: GUID,
    width: u32,
    height: u32,
    fps: u32,
) -> windows::core::Result<IMFMediaType> {
    unsafe {
        let media_type = MFCreateMediaType()?;
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        media_type.SetUINT32(
            &MF_MT_INTERLACE_MODE,
            MFVideoInterlace_Progressive.0 as u32,
        )?;
        media_type.SetUINT64(
            &MF_MT_FRAME_SIZE,
            (u64::from(width) << 32) | u64::from(height),
        )?;
        media_type.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)?;
        media_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        Ok(media_type)
    }
}

unsafe fn audio_type(subtype: GUID) -> windows::core::Result<IMFMediaType> {
    unsafe {
        let media_type = MFCreateMediaType()?;
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        media_type.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        media_type.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
        media_type.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        Ok(media_type)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::{self, OpenOptions},
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };
    use windows::Win32::System::Com::{
        COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
    };

    struct Com;

    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    struct TemporaryVideo(PathBuf);

    impl TemporaryVideo {
        fn reserve() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "picagil-video-test-{}-{}-{}.mp4",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap();
            drop(file);
            Self(path)
        }
    }

    impl Drop for TemporaryVideo {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn write_synthetic_video(audio_packets: Option<u32>) {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .unwrap();
        let _com = Com;
        let path = TemporaryVideo::reserve();
        let mut writer =
            VideoWriter::new(&path.0, 320, 240, 30, audio_packets.is_some())
                .unwrap();
        let mut frame = vec![0; 320 * 240 * 4];
        for (index, pixel) in frame.chunks_exact_mut(4).enumerate() {
            pixel.copy_from_slice(if index / 320 < 120 {
                &[0, 0, 255, 255]
            } else {
                &[255, 0, 0, 255]
            });
        }
        assert!(writer.video(&frame[..frame.len() - 1], 0, 333_333).is_err());
        if audio_packets.is_none() {
            assert!(writer.audio(&[0, 0], 0, 1).is_err());
        }
        for frame_index in 0..30_u32 {
            let time = i64::from(frame_index) * 10_000_000 / 30;
            let end = i64::from(frame_index + 1) * 10_000_000 / 30;
            writer.video(&frame, time, end - time).unwrap();
            if audio_packets.is_some_and(|count| frame_index < count) {
                let mut pcm = Vec::with_capacity(1600 * 2);
                for index in 0..1600 {
                    let phase = f64::from(frame_index * 1600 + index)
                        * 440.0
                        * std::f64::consts::TAU
                        / 48_000.0;
                    let sample = (phase.sin() * 6000.0) as i16;
                    pcm.extend_from_slice(&[sample, sample]);
                }
                writer.audio(&pcm, time, end - time).unwrap();
            }
        }
        writer.finish().unwrap();
        let bytes = fs::read(&path.0).unwrap();
        assert!(
            bytes.len() > 1024,
            "완료된 MP4 파일에 데이터가 있어야 합니다."
        );
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.windows(4).any(|part| part == b"moov"));
        assert!(bytes.windows(4).any(|part| part == b"mdat"));
    }

    #[test]
    fn writes_mp4_with_synthetic_stereo_audio() {
        write_synthetic_video(Some(30));
    }

    #[test]
    fn writes_mp4_without_audio_track() {
        write_synthetic_video(None);
    }

    #[test]
    fn writes_mp4_when_audio_ends_one_packet_earlier() {
        write_synthetic_video(Some(29));
    }
}
