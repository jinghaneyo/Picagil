use crate::{audio_capture::AudioCapture, video_writer::VideoWriter};
use picagil::{capture::FrameCapture, model::Rect};
use picagil::{tr, trf};
use std::{
    fs::{self, File},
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
                let result =
                    save(&path, |temp| record(temp, options, rx, &elapsed));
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
        Some(self.worker.take()?.join().unwrap_or_else(|_| {
            Err(tr!(
                "녹화 스레드가 중단되었습니다.",
                "The recording thread stopped unexpectedly.",
                "録画スレッドが中断されました。",
                "录制线程已中断。"
            )
            .into())
        }))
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

// 같은 폴더에서 인코딩을 완료한 뒤 이동한다. 녹화 중 생긴 동명 파일도 보호한다.
// encode가 중단 원인을 돌려주면 그때까지의 영상을 저장한 뒤 원인을 오류로 알린다.
fn save(
    path: &Path,
    encode: impl FnOnce(&Path) -> Result<Option<String>, String>,
) -> Result<(), String> {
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
    let stopped = match encode(&temp) {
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
) -> Result<Option<String>, String> {
    let r = opt.area;
    let mut source = FrameCapture::new(r)?;
    let sound = opt.system || opt.mic;
    let mut writer = VideoWriter::new(
        path,
        (r.width() as u32).next_multiple_of(2),
        (r.height() as u32).next_multiple_of(2),
        FPS,
        sound,
    )?;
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
                writer.video(image, pts, end - pts)?;
                if let Some(a) = &mut audio {
                    let target = end * RATE / SECOND;
                    while samples < target {
                        let next = target.min(samples + RATE / 10);
                        let pcm = a.read((next - samples) as usize)?;
                        let time = samples * SECOND / RATE;
                        writer.audio(
                            &pcm,
                            time,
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
    match (stopped, writer.finish()) {
        (stopped, Ok(())) => Ok(stopped),
        (None, Err(e)) => Err(e),
        (Some(stopped), Err(e)) => Err(format!("{stopped}\n\n{e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_destination_is_never_overwritten() {
        let path = std::env::temp_dir()
            .join(format!("picagil-conflict-{}.mp4", std::process::id()));
        let mut recovery = PathBuf::new();
        let result = save(&path, |p| {
            recovery = p.to_owned();
            fs::write(p, b"video").unwrap();
            File::create_new(&path).unwrap();
            fs::write(&path, b"other").unwrap();
            Ok(None)
        });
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
        let mut partial = PathBuf::new();
        assert!(
            save(&path, |p| {
                partial = p.to_owned();
                fs::write(p, b"partial").unwrap();
                Err("중단".into())
            })
            .is_err()
        );
        assert!(!partial.exists());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn interrupted_recording_is_saved_and_reported() {
        let path = std::env::temp_dir()
            .join(format!("picagil-stopped-{}.mp4", std::process::id()));
        let mut temp = PathBuf::new();
        let mut interrupted = || {
            let result = save(&path, |p| {
                temp = p.to_owned();
                fs::write(p, b"video").unwrap();
                Ok(Some("장치 연결 끊김".into()))
            });
            (result.unwrap_err(), temp.clone())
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
    fn low_space_compares_the_destination_drive() {
        let path = std::env::temp_dir().join("picagil-space.mp4");
        assert!(!low_space(&path, 0));
        assert!(low_space(&path, u64::MAX));
    }
}
