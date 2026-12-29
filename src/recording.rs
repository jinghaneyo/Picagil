use crate::{audio_capture::AudioCapture, video_writer::VideoWriter};
use picagil::{capture::FrameCapture, model::Rect};
use picagil::{tr, trf};
use std::{
    fs::{self, File},
    mem,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Graphics::Dwm::DwmFlush,
        Storage::FileSystem::{GetDiskFreeSpaceExW, MoveFileW},
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            Power::{
                ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
                SetThreadExecutionState,
            },
        },
    },
    core::HSTRING,
};

const FPS: u32 = 30;
const RATE: i64 = 48_000;
const SECOND: i64 = 10_000_000;
// MP4는 마무리할 때 색인을 더 써야 재생된다. 가득 차기 전에 멈춰 그 자리를 남긴다.
const RESERVE: u64 = 100 * 1024 * 1024;

#[derive(Clone, Copy)]
pub struct Options {
    pub area: Rect,
    pub pointer: bool,
    pub system: bool,
    pub mic: bool,
    pub countdown: bool,
    /// 파일을 나눌 간격(분). 없으면 한 파일로 저장한다.
    pub split: Option<u32>,
}

impl Options {
    /// 나눠 저장하면 `회의.mp4`를 `회의_001.mp4`처럼 순서가 붙은 이름으로 바꾼다.
    pub fn file(&self, path: &Path, number: u32) -> PathBuf {
        if self.split.is_none() {
            return path.to_owned();
        }
        let mut name = path.file_stem().unwrap_or_default().to_owned();
        name.push(format!("_{number:03}.mp4"));
        path.with_file_name(name)
    }
}

pub enum Command {
    Pause,
    Resume,
    Stop,
}

pub struct Recorder {
    tx: Sender<Command>,
    worker: Option<JoinHandle<Result<(), String>>>,
    seconds: Arc<AtomicU64>,
}

impl Recorder {
    pub fn start(options: Options, path: PathBuf) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let seconds = Arc::new(AtomicU64::new(0));
        let elapsed = seconds.clone();
        let worker = thread::Builder::new()
            .name("Picagil MP4".into())
            .spawn(move || {
                // 입력이 없어도 화면이 꺼지거나 절전으로 넘어가 녹화가 끊기지 않게 한다.
                // 이 요청은 녹화 스레드가 끝나면 함께 사라진다.
                unsafe {
                    SetThreadExecutionState(
                        ES_CONTINUOUS
                            | ES_SYSTEM_REQUIRED
                            | ES_DISPLAY_REQUIRED,
                    )
                };
                unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                    .ok()
                    .map_err(|e| e.to_string())?;
                let result = record(&path, options, rx, &elapsed);
                unsafe { CoUninitialize() };
                result
            })
            .map_err(|e| {
                trf!(
                    "녹화 스레드를 시작하지 못했습니다. {e}",
                    "Couldn't start the recording thread. {e}",
                    "録画スレッドを開始できませんでした。{e}",
                    "无法启动录制线程。{e}"
                )
            })?;
        Ok(Self {
            tx,
            worker: Some(worker),
            seconds,
        })
    }

    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }
    pub fn seconds(&self) -> u64 {
        self.seconds.load(Ordering::Relaxed)
    }
    pub fn result(&mut self) -> Option<Result<(), String>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some(join(self.worker.take()?))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.send(Command::Stop);
            let _ = worker.join();
        }
    }
}

fn join<T>(worker: JoinHandle<Result<T, String>>) -> Result<T, String> {
    worker.join().unwrap_or_else(|_| {
        Err(tr!(
            "녹화 스레드가 중단되었습니다.",
            "The recording thread stopped unexpectedly.",
            "録画スレッドが中断されました。",
            "录制线程已中断。"
        )
        .into())
    })
}

// 인코더를 여닫는 데 걸리는 시간이 소리 장치의 버퍼(0.1초)보다 길다.
// 파일을 바꾸는 동안 화면과 소리가 끊기지 않도록 녹화 스레드 밖에서 처리한다.
fn aside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<JoinHandle<Result<T, String>>, String> {
    thread::Builder::new()
        .spawn(move || {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .map_err(|e| e.to_string())?;
            let result = work();
            unsafe { CoUninitialize() };
            result
        })
        .map_err(|e| e.to_string())
}

/// 녹화 파일 하나. 마무리할 때까지 같은 폴더의 임시 파일에 쓴다.
struct Part {
    writer: VideoWriter,
    temp: PathBuf,
    path: PathBuf,
}

impl Part {
    fn create(path: PathBuf, area: Rect, sound: bool) -> Result<Self, String> {
        let temp = reserve(&path)?;
        let writer = VideoWriter::new(
            &temp,
            (area.width() as u32).next_multiple_of(2),
            (area.height() as u32).next_multiple_of(2),
            FPS,
            sound,
        )
        .inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })?;
        Ok(Self { writer, temp, path })
    }

    fn finish(self, stopped: Option<String>) -> Result<(), String> {
        let encoded = match (stopped, self.writer.finish()) {
            (stopped, Ok(())) => Ok(stopped),
            (None, Err(e)) => Err(e),
            (Some(stopped), Err(e)) => Err(format!("{stopped}\n\n{e}")),
        };
        save(&self.temp, &self.path, encoded)
    }

    fn discard(self) {
        drop(self.writer);
        let _ = fs::remove_file(self.temp);
    }
}

fn reserve(path: &Path) -> Result<PathBuf, String> {
    let temp = path.with_file_name(format!(
        ".picagil-{}-{}.mp4",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    File::create_new(&temp).map_err(|e| {
        trf!(
            "녹화 파일을 만들 수 없습니다. {e}",
            "Couldn't create the recording file. {e}",
            "録画ファイルを作成できません。{e}",
            "无法创建录制文件。{e}"
        )
    })?;
    Ok(temp)
}

// 인코딩을 완료한 임시 파일을 옮긴다. 녹화 중 생긴 동명 파일도 보호한다.
// 중단 원인이 있으면 그때까지의 영상을 저장한 뒤 원인을 오류로 알린다.
fn save(
    temp: &Path,
    path: &Path,
    encoded: Result<Option<String>, String>,
) -> Result<(), String> {
    let stopped = match encoded {
        Ok(stopped) => stopped.map(|e| {
            trf!(
                "녹화가 중간에 멈춰 그때까지의 영상만 저장했습니다. {e}",
                "Recording stopped early. The video up to that point was saved. {e}",
                "録画が途中で止まったため、それまでの動画を保存しました。{e}",
                "录制中途停止，已保存停止前的视频。{e}"
            )
        }),
        Err(e) => {
            let _ = fs::remove_file(temp);
            return Err(e);
        }
    };
    let moved = unsafe {
        MoveFileW(
            &HSTRING::from(temp.as_os_str()),
            &HSTRING::from(path.as_os_str()),
        )
    }
    .map_err(|e| {
        trf!("저장 위치를 변경할 수 없습니다. 녹화 파일은 {}에 있습니다. {e}", "Couldn't move the recording to the chosen location. The file is at {}. {e}", "保存先に移動できません。録画ファイルは {} にあります。{e}", "无法移动到保存位置。录制文件位于 {}。{e}";
            temp.display()
        )
    });
    match (stopped, moved) {
        (None, moved) => moved,
        (Some(stopped), Ok(())) => Err(stopped),
        (Some(stopped), Err(e)) => Err(format!("{stopped}\n\n{e}")),
    }
}

fn low_space(path: &Path, reserve: u64) -> bool {
    // 네트워크 폴더는 경로가 구분자로 끝나야 읽을 수 있다.
    let folder = HSTRING::from(path.with_file_name("").as_os_str());
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&folder, Some(&mut free), None, None) }.is_ok()
        && free < reserve
}

fn record(
    path: &Path,
    opt: Options,
    rx: Receiver<Command>,
    elapsed: &AtomicU64,
) -> Result<(), String> {
    let r = opt.area;
    let mut source = FrameCapture::new(r)?;
    let sound = opt.system || opt.mic;
    let mut number = 1;
    let mut part = Part::create(opt.file(path, number), r, sound)?;
    let mut opening: Option<JoinHandle<Result<Part, String>>> = None;
    let mut closing = Vec::new();
    // 여러 파일 중 어느 것의 오류인지 알 수 있게 이름을 붙인다.
    let finish = move |part: Part, stopped| {
        let name = part.path.display().to_string();
        part.finish(stopped).map_err(|e| match opt.split {
            Some(_) => format!("{name}\n{e}"),
            None => e,
        })
    };
    // 지금 파일을 시작한 시각. 파일마다 0초부터 재생되도록 뺀다.
    let mut cut = 0;
    let mut pts = 0;
    let mut samples = 0;
    let mut checked = -1;
    let stopped = (|| -> Result<(), String> {
        loop {
            unsafe { DwmFlush() }.map_err(|e| {
                trf!(
                    "화면 준비 실패. {e}",
                    "Couldn't prepare the screen. {e}",
                    "画面の準備に失敗しました。{e}",
                    "画面准备失败。{e}"
                )
            })?;
            // 인코더를 준비하는 중에 중지했다면 입력 장치를 열지 않는다.
            if let Ok(command) = rx.try_recv() {
                if matches!(command, Command::Pause)
                    && matches!(rx.recv(), Ok(Command::Resume))
                {
                    continue;
                }
                break;
            }
            let mut audio = sound
                .then(|| AudioCapture::new(opt.system, opt.mic))
                .transpose()?;
            let start = Instant::now();
            let base = pts;
            let command = loop {
                // 이전 프레임을 쓰는 동안 도착한 명령을 먼저 처리한다.
                if let Ok(command) = rx.try_recv() {
                    break command;
                }
                if checked != pts / SECOND {
                    checked = pts / SECOND;
                    if low_space(path, RESERVE) {
                        return Err(trf!(
                            "저장할 드라이브의 남은 공간이 {} MB보다 적습니다.",
                            "The drive has less than {} MB of free space.",
                            "保存先ドライブの空き容量が {} MB 未満です。",
                            "保存位置的可用空间不足 {} MB。";
                            RESERVE >> 20
                        ));
                    }
                }
                let image = source.frame(opt.pointer)?;
                let deadline = Duration::from_secs_f64(
                    (pts - base) as f64 / SECOND as f64 + 1.0 / FPS as f64,
                );
                let command =
                    rx.recv_timeout(deadline.saturating_sub(start.elapsed()));
                let end = (base + (start.elapsed().as_nanos() / 100) as i64)
                    .max(pts + 1);
                if let Some(ready) = opening.take_if(|o| o.is_finished()) {
                    let full = mem::replace(&mut part, join(ready)?);
                    closing.push(aside(move || finish(full, None))?);
                    cut = pts;
                } else if opening.is_none()
                    && opt.split.is_some_and(|minutes| {
                        pts - cut >= i64::from(minutes) * 60 * SECOND
                    })
                {
                    number += 1;
                    while opt.file(path, number).exists() {
                        number += 1;
                    }
                    let path = opt.file(path, number);
                    opening =
                        Some(aside(move || Part::create(path, r, sound))?);
                }
                part.writer.video(image, pts - cut, end - pts)?;
                if let Some(a) = &mut audio {
                    let target = end * RATE / SECOND;
                    while samples < target {
                        let next = target.min(samples + RATE / 10);
                        let pcm = a.read((next - samples) as usize)?;
                        let time = samples * SECOND / RATE;
                        part.writer.audio(
                            &pcm,
                            (time - cut).max(0),
                            next * SECOND / RATE - time,
                        )?;
                        samples = next;
                    }
                }
                pts = end;
                elapsed.store((pts / SECOND) as u64, Ordering::Relaxed);
                match command {
                    Ok(command) => break command,
                    Err(RecvTimeoutError::Disconnected) => break Command::Stop,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            };
            drop(audio);
            if !matches!(command, Command::Pause)
                || !matches!(rx.recv(), Ok(Command::Resume))
            {
                break;
            }
        }
        Ok(())
    })()
    .err();
    if pts == 0 {
        part.discard();
        return Err(stopped.unwrap_or_else(|| {
            tr!(
                "녹화 준비 중 취소했습니다. 파일을 저장하지 않았습니다.",
                "Cancelled before recording started. No file was saved.",
                "録画の準備中にキャンセルしました。ファイルは保存されていません。",
                "已在录制准备期间取消。未保存文件。"
            )
            .into()
        }));
    }
    let last = finish(part, stopped);
    // 다음 파일을 준비하는 사이에 멈췄다면 쓰지 않은 파일을 지운다.
    if let Some(Ok(unused)) = opening.map(join) {
        unused.discard();
    }
    let errors: Vec<_> = closing
        .into_iter()
        .map(join)
        .chain([last])
        .filter_map(Result::err)
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_destination_is_never_overwritten() {
        let path = std::env::temp_dir()
            .join(format!("picagil-conflict-{}.mp4", std::process::id()));
        let recovery = reserve(&path).unwrap();
        fs::write(&recovery, b"video").unwrap();
        File::create_new(&path).unwrap();
        fs::write(&path, b"other").unwrap();
        let result = save(&recovery, &path, Ok(None));
        assert!(
            result
                .unwrap_err()
                .contains(&recovery.display().to_string())
        );
        assert_eq!(fs::read(&path).unwrap(), b"other");
        assert_eq!(fs::read(&recovery).unwrap(), b"video");
        fs::remove_file(path).unwrap();
        fs::remove_file(recovery).unwrap();
    }

    #[test]
    fn failed_encoding_preserves_original_and_cleans_temp() {
        let path = std::env::temp_dir()
            .join(format!("picagil-save-{}.mp4", std::process::id()));
        File::create_new(&path).unwrap();
        fs::write(&path, b"original").unwrap();
        let partial = reserve(&path).unwrap();
        fs::write(&partial, b"partial").unwrap();
        assert!(save(&partial, &path, Err("중단".into())).is_err());
        assert!(!partial.exists());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn interrupted_recording_is_saved_and_reported() {
        let path = std::env::temp_dir()
            .join(format!("picagil-stopped-{}.mp4", std::process::id()));
        let interrupted = || {
            let temp = reserve(&path).unwrap();
            fs::write(&temp, b"video").unwrap();
            let result = save(&temp, &path, Ok(Some("장치 연결 끊김".into())));
            (result.unwrap_err(), temp)
        };
        assert!(interrupted().0.contains("장치 연결 끊김"));
        assert_eq!(fs::read(&path).unwrap(), b"video");
        // 같은 이름의 파일이 있어 옮기지 못해도 중단 원인과 파일 위치를 함께 알린다.
        let (error, temp) = interrupted();
        assert!(error.contains("장치 연결 끊김"), "{error}");
        assert!(error.contains(&temp.display().to_string()), "{error}");
        fs::remove_file(temp).unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn split_files_are_numbered_in_order() {
        let path = Path::new(r"D:\녹화\주간 회의.v2.MP4");
        let name = |split, number| {
            let options = Options {
                area: Rect::new(0, 0, 64, 64),
                pointer: false,
                system: false,
                mic: false,
                countdown: false,
                split,
            };
            options.file(path, number)
        };
        assert_eq!(name(None, 1), path);
        assert_eq!(
            [1, 12, 1000].map(|n| name(Some(10), n)),
            ["001", "012", "1000"].map(|n| PathBuf::from(format!(
                r"D:\녹화\주간 회의.v2_{n}.mp4"
            )))
        );
    }

    #[test]
    fn low_space_compares_the_destination_drive() {
        let path = std::env::temp_dir().join("picagil-space.mp4");
        assert!(!low_space(&path, 0));
        assert!(low_space(&path, u64::MAX));
    }
}
