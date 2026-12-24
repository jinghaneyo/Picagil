use picagil::{tr, trf};
use std::collections::VecDeque;

use windows::Win32::{
    Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
        IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
        eCapture, eConsole, eRender,
    },
    System::Com::{CLSCTX_ALL, CoCreateInstance},
};

const SAMPLE_RATE: usize = 48_000;
const CHANNELS: usize = 2;
const BUFFER_MARGIN_SAMPLES: usize = SAMPLE_RATE / 10 * CHANNELS;

pub struct AudioCapture {
    devices: Vec<CaptureDevice>,
}

impl AudioCapture {
    // 호출 스레드의 COM MTA 초기화와 해제는 호출자가 담당한다.
    pub fn new(system: bool, mic: bool) -> Result<Self, String> {
        let mut devices = Vec::new();
        if system || mic {
            let enumerator: IMMDeviceEnumerator = unsafe {
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            }
            .map_err(|error| {
                trf!(
                    "오디오 장치 열거기를 만들 수 없습니다. {error}",
                    "Couldn't list audio devices. {error}",
                    "オーディオデバイスを列挙できません。{error}",
                    "无法枚举音频设备。{error}"
                )
            })?;
            if system {
                devices.push(CaptureDevice::new(&enumerator, true)?);
            }
            if mic {
                devices.push(CaptureDevice::new(&enumerator, false)?);
            }
        }
        Ok(Self { devices })
    }

    pub fn read(&mut self, frames: usize) -> Result<Vec<i16>, String> {
        let sample_count = frames.checked_mul(CHANNELS).ok_or_else(|| {
            tr!(
                "요청한 오디오 프레임 수가 너무 큽니다.",
                "Too many audio frames were requested.",
                "要求されたオーディオフレーム数が多すぎます。",
                "请求的音频帧数过大。"
            )
            .to_string()
        })?;
        let limit = sample_count
            .checked_add(BUFFER_MARGIN_SAMPLES)
            .ok_or_else(|| {
                tr!(
                    "요청한 오디오 버퍼 크기가 너무 큽니다.",
                    "The requested audio buffer is too large.",
                    "要求されたオーディオバッファーが大きすぎます。",
                    "请求的音频缓冲区过大。"
                )
                .to_string()
            })?;
        for device in &mut self.devices {
            device.collect(limit)?;
        }
        let mut buffers: Vec<_> = self
            .devices
            .iter_mut()
            .map(|device| &mut device.samples)
            .collect();
        Ok(mix_buffers(&mut buffers, sample_count))
    }
}

struct CaptureDevice {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    samples: VecDeque<i16>,
    name: &'static str,
}

impl CaptureDevice {
    fn new(
        enumerator: &IMMDeviceEnumerator,
        loopback: bool,
    ) -> Result<Self, String> {
        let name = if loopback {
            tr!("시스템 소리", "System audio", "システム音声", "系统声音")
        } else {
            tr!("마이크", "Microphone", "マイク", "麦克风")
        };
        let endpoint = unsafe {
            enumerator.GetDefaultAudioEndpoint(
                if loopback { eRender } else { eCapture },
                eConsole,
            )
        }
        .map_err(|error| {
            trf!(
                "{name} 기본 장치를 찾을 수 없습니다. {error}",
                "{name}: no default device was found. {error}",
                "{name}: 既定のデバイスが見つかりません。{error}",
                "{name}：找不到默认设备。{error}"
            )
        })?;
        let client: IAudioClient = unsafe {
            endpoint.Activate(CLSCTX_ALL, None)
        }
        .map_err(|error| {
            trf!(
                "{name} 오디오 클라이언트를 만들 수 없습니다. {error}",
                "{name}: couldn't create the audio client. {error}",
                "{name}: オーディオクライアントを作成できません。{error}",
                "{name}：无法创建音频客户端。{error}"
            )
        })?;
        let format = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: SAMPLE_RATE as u32,
            nAvgBytesPerSec: (SAMPLE_RATE * CHANNELS * size_of::<i16>()) as u32,
            nBlockAlign: (CHANNELS * size_of::<i16>()) as u16,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if loopback {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                1_000_000,
                0,
                &format,
                None,
            )
        }
        .map_err(|error| {
            trf!(
                "{name} 48kHz 스테레오 캡처를 초기화할 수 없습니다. {error}",
                "{name}: couldn't initialize 48 kHz stereo capture. {error}",
                "{name}: 48kHz ステレオキャプチャを初期化できません。{error}",
                "{name}：无法初始化 48kHz 立体声采集。{error}"
            )
        })?;
        let capture: IAudioCaptureClient = unsafe { client.GetService() }
            .map_err(|error| {
                trf!(
                    "{name} 캡처 서비스를 가져올 수 없습니다. {error}",
                    "{name}: couldn't get the capture service. {error}",
                    "{name}: キャプチャサービスを取得できません。{error}",
                    "{name}：无法获取采集服务。{error}"
                )
            })?;
        unsafe { client.Start() }.map_err(|error| {
            trf!(
                "{name} 캡처를 시작할 수 없습니다. {error}",
                "{name}: couldn't start capture. {error}",
                "{name}: キャプチャを開始できません。{error}",
                "{name}：无法开始采集。{error}"
            )
        })?;
        Ok(Self {
            client,
            capture,
            samples: VecDeque::new(),
            name,
        })
    }

    fn collect(&mut self, limit: usize) -> Result<(), String> {
        trim_samples(&mut self.samples, limit);
        loop {
            let packet_frames = unsafe { self.capture.GetNextPacketSize() }
                .map_err(|error| {
                    trf!("{} 오디오 패킷 크기를 확인할 수 없습니다. {error}", "{}: couldn't check the audio packet size. {error}", "{}: オーディオパケットのサイズを確認できません。{error}", "{}：无法确认音频数据包大小。{error}";
                        self.name
                    )
                })?;
            if packet_frames == 0 {
                return Ok(());
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0;
            let mut flags = 0;
            unsafe {
                self.capture.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    None,
                    None,
                )
            }
            .map_err(|error| {
                trf!("{} 오디오 버퍼를 읽을 수 없습니다. {error}", "{}: couldn't read the audio buffer. {error}", "{}: オーディオバッファーを読み取れません。{error}", "{}：无法读取音频缓冲区。{error}"; self.name)
            })?;

            if frames == 0 {
                return Ok(());
            }
            let count = frames as usize * CHANNELS;
            let packet_error = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32
                != 0
            {
                append_samples(
                    &mut self.samples,
                    std::iter::repeat_n(0, count),
                    limit,
                );
                None
            } else if data.is_null() {
                Some(
                    trf!("{} 오디오 버퍼 주소가 비어 있습니다.", "{}: the audio buffer address is empty.", "{}: オーディオバッファーのアドレスが空です。", "{}：音频缓冲区地址为空。"; self.name),
                )
            } else {
                // WASAPI 버퍼의 유효 범위는 ReleaseBuffer 전까지이며 정렬을 가정하지 않는다.
                let samples = (0..count).map(|index| unsafe {
                    data.add(index * size_of::<i16>())
                        .cast::<i16>()
                        .read_unaligned()
                });
                append_samples(&mut self.samples, samples, limit);
                None
            };
            let release_result = unsafe { self.capture.ReleaseBuffer(frames) }
                .map_err(|error| {
                    trf!("{} 오디오 버퍼를 반환할 수 없습니다. {error}", "{}: couldn't release the audio buffer. {error}", "{}: オーディオバッファーを解放できません。{error}", "{}：无法释放音频缓冲区。{error}";
                        self.name
                    )
                });
            match (packet_error, release_result) {
                (Some(packet_error), Err(release_error)) => {
                    return Err(format!("{packet_error} {release_error}"));
                }
                (Some(error), Ok(())) | (None, Err(error)) => {
                    return Err(error);
                }
                (None, Ok(())) => {}
            }
        }
    }
}

impl Drop for CaptureDevice {
    fn drop(&mut self) {
        if let Err(error) = unsafe { self.client.Stop() } {
            eprintln!(
                "{} 오디오 캡처를 중지할 수 없습니다. {error}",
                self.name
            );
        }
    }
}

fn trim_samples(buffer: &mut VecDeque<i16>, limit: usize) {
    let excess = buffer.len().saturating_sub(limit);
    buffer.drain(..excess);
}

fn append_samples(
    buffer: &mut VecDeque<i16>,
    samples: impl ExactSizeIterator<Item = i16>,
    limit: usize,
) {
    let incoming = samples.len().min(limit);
    trim_samples(buffer, limit - incoming);
    let skip = samples.len() - incoming;
    buffer.extend(samples.skip(skip));
}

fn mix_buffers(
    buffers: &mut [&mut VecDeque<i16>],
    sample_count: usize,
) -> Vec<i16> {
    let mut output = vec![0; sample_count];
    if buffers.is_empty() {
        return output;
    }
    for sample in &mut output {
        let sum: i32 = buffers
            .iter_mut()
            .map(|buffer| i32::from(buffer.pop_front().unwrap_or(0)))
            .sum();
        *sample = (sum / buffers.len() as i32) as i16;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_missing_samples_and_keeps_stereo_order() {
        let mut buffer = VecDeque::from([11, -11, 22, -22]);
        let mut buffers = [&mut buffer];
        assert_eq!(mix_buffers(&mut buffers, 6), [11, -11, 22, -22, 0, 0]);
    }

    #[test]
    fn empty_sources_produce_silence() {
        assert_eq!(mix_buffers(&mut [], 4), [0, 0, 0, 0]);
    }

    #[test]
    fn averages_extremes_without_overflow_or_channel_swapping() {
        let mut system =
            VecDeque::from([i16::MAX, i16::MIN, i16::MAX, i16::MIN]);
        let mut mic = VecDeque::from([i16::MAX, i16::MIN, i16::MIN, i16::MAX]);
        assert_eq!(
            mix_buffers(&mut [&mut system, &mut mic], 4),
            [i16::MAX, i16::MIN, 0, 0]
        );
    }

    #[test]
    fn pads_each_source_before_averaging() {
        let mut system = VecDeque::from([100, -100, 200, -200]);
        let mut mic = VecDeque::from([300, -300]);
        assert_eq!(
            mix_buffers(&mut [&mut system, &mut mic], 4),
            [200, -200, 100, -100]
        );
    }

    #[test]
    fn keeps_excess_frames_for_the_next_read() {
        let mut buffer = VecDeque::from([1, 2, 3, 4, 5, 6]);
        assert_eq!(mix_buffers(&mut [&mut buffer], 2), [1, 2]);
        assert_eq!(mix_buffers(&mut [&mut buffer], 4), [3, 4, 5, 6]);
    }

    #[test]
    fn caps_accumulation_and_preserves_latest_stereo_frames() {
        let mut buffer = VecDeque::from([1, -1, 2, -2]);
        append_samples(&mut buffer, [3, -3, 4, -4].into_iter(), 6);
        assert_eq!(buffer, VecDeque::from([2, -2, 3, -3, 4, -4]));
        append_samples(
            &mut buffer,
            [5, -5, 6, -6, 7, -7, 8, -8].into_iter(),
            6,
        );
        assert_eq!(buffer, VecDeque::from([6, -6, 7, -7, 8, -8]));
        trim_samples(&mut buffer, 2);
        assert_eq!(buffer, VecDeque::from([8, -8]));
    }

    #[test]
    fn silent_packets_replace_old_data_with_bounded_zeros() {
        let mut buffer = VecDeque::from([1, -1]);
        append_samples(&mut buffer, std::iter::repeat_n(0, 10), 4);
        assert_eq!(buffer, VecDeque::from([0, 0, 0, 0]));
    }
}
