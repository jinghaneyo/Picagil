use picagil::model::Rect;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const FPS: u64 = 30;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct Settings {
    pub area: Rect,
    pub monitor_id: u32,
    pub monitor_bounds: Rect,
    pub path: PathBuf,
    pub pointer: bool,
    pub system: bool,
    pub mic: bool,
    /// 분 단위의 분할 간격. 각 파일은 `_001.mp4`부터 저장한다.
    pub split: Option<u32>,
}

pub struct Recording {
    stop: Arc<AtomicBool>,
    seconds: Arc<AtomicU64>,
    worker: Option<JoinHandle<Result<Vec<PathBuf>, String>>>,
}

impl Recording {
    pub fn start(settings: Settings) -> Result<Self, String> {
        validate(&settings)?;
        let audio = audio_inputs(&settings)?;
        check_ffmpeg(&audio)?;
        let stop = Arc::new(AtomicBool::new(false));
        let seconds = Arc::new(AtomicU64::new(0));
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let stopping = stop.clone();
        let elapsed = seconds.clone();
        let worker = thread::Builder::new()
            .name("Picagil MP4".into())
            .spawn(move || {
                let result = record(settings, audio, stopping, elapsed, &ready_tx);
                if let Err(error) = &result {
                    let _ = ready_tx.send(Err(error.clone()));
                }
                result
            })
            .map_err(|e| format!("녹화 스레드를 시작할 수 없습니다. {e}"))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                seconds,
                worker: Some(worker),
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(_) => {
                let _ = worker.join();
                Err("녹화 시작 중 스레드가 중단되었습니다.".into())
            }
        }
    }

    pub fn seconds(&self) -> u64 {
        self.seconds.load(Ordering::Relaxed)
    }

    /// UI에서 완료를 기다리지 않고 종료를 요청한다. 이후 `poll`로 결과를 받는다.
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn poll(&mut self) -> Option<Result<Vec<PathBuf>, String>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some(join(self.worker.take().unwrap()))
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.request_stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn join(worker: JoinHandle<Result<Vec<PathBuf>, String>>) -> Result<Vec<PathBuf>, String> {
    worker
        .join()
        .unwrap_or_else(|_| Err("녹화 스레드가 예기치 않게 중단되었습니다.".into()))
}

fn validate(settings: &Settings) -> Result<(), String> {
    let width = i64::from(settings.area.right) - i64::from(settings.area.left);
    let height = i64::from(settings.area.bottom) - i64::from(settings.area.top);
    if !(2..=32_768).contains(&width) || !(2..=32_768).contains(&height) {
        return Err("녹화 영역의 가로와 세로는 2~32768픽셀이어야 합니다.".into());
    }
    if settings.split == Some(0) {
        return Err("녹화 분할 간격은 1분 이상이어야 합니다.".into());
    }
    if settings.path.file_stem().is_none() {
        return Err("녹화를 저장할 MP4 파일 이름을 지정하세요.".into());
    }
    if !settings
        .path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
    {
        return Err("녹화 파일 확장자는 .mp4여야 합니다.".into());
    }
    if fs::symlink_metadata(final_path(settings, 1)).is_ok() {
        return Err("녹화 저장 위치에 이미 파일이 있습니다. 다른 이름을 선택하세요.".into());
    }
    #[cfg(not(target_os = "macos"))]
    if settings.pointer {
        return Err("이 플랫폼의 xcap 녹화는 마우스 포인터 표시를 제어할 수 없습니다. 포인터 옵션을 끄세요.".into());
    }
    #[cfg(target_os = "macos")]
    if settings.system {
        return Err("macOS 시스템 소리 녹화에는 별도의 루프백 입력 장치가 필요합니다. 현재 기본 입력 녹화에서는 시스템 소리 옵션을 끄세요.".into());
    }
    Ok(())
}

#[derive(Debug)]
struct AudioInput {
    format: &'static str,
    device: String,
}

fn audio_inputs(settings: &Settings) -> Result<Vec<AudioInput>, String> {
    let mut inputs = Vec::new();
    #[cfg(target_os = "linux")]
    {
        if settings.system {
            let sink = pulse_default("get-default-sink")?;
            inputs.push(AudioInput {
                format: "pulse",
                device: format!("{sink}.monitor"),
            });
        }
        if settings.mic {
            let source = pulse_default("get-default-source")?;
            if source.ends_with(".monitor") {
                return Err("기본 녹음 장치가 시스템 소리 모니터입니다. 오디오 설정에서 마이크를 기본 입력으로 지정하세요.".into());
            }
            inputs.push(AudioInput {
                format: "pulse",
                device: source,
            });
        }
    }
    #[cfg(target_os = "macos")]
    if settings.mic {
        inputs.push(AudioInput {
            format: "avfoundation",
            device: ":default".into(),
        });
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    if settings.system || settings.mic {
        return Err("이 플랫폼에서는 휴대용 녹화 오디오 입력을 지원하지 않습니다.".into());
    }
    Ok(inputs)
}

#[cfg(target_os = "linux")]
fn pulse_default(argument: &str) -> Result<String, String> {
    let output = Command::new("pactl").arg(argument).output()
        .map_err(|e| format!("PulseAudio/PipeWire 기본 음원을 확인할 수 없습니다. pactl과 Pulse 호환 서버를 확인하세요. {e}"))?;
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || value.is_empty() || value.contains('\n') {
        return Err(format!(
            "PulseAudio/PipeWire 기본 음원을 확인할 수 없습니다. {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(value)
}

fn ffmpeg_command() -> Command {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;

        let executable = |path: &Path| {
            path.metadata().is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        };
        // Finder 실행 시에도 PATH를 우선하고 Homebrew의 표준 설치 위치를 확인한다.
        if let Some(paths) = std::env::var_os("PATH") {
            for directory in std::env::split_paths(&paths) {
                let candidate = directory.join("ffmpeg");
                if executable(&candidate)
                    && let Ok(absolute) = candidate.canonicalize()
                {
                    return Command::new(absolute);
                }
            }
        }
        for installed in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
            if executable(Path::new(installed)) {
                return Command::new(installed);
            }
        }
    }
    Command::new("ffmpeg")
}

fn check_ffmpeg(audio: &[AudioInput]) -> Result<(), String> {
    let output = ffmpeg_command()
        .args(["-hide_banner", "-encoders"])
        .output()
        .map_err(|e| {
            format!("FFmpeg를 실행할 수 없습니다. FFmpeg 설치 위치와 실행 권한을 확인하세요. {e}")
        })?;
    if !output.status.success() || !String::from_utf8_lossy(&output.stdout).contains("libx264") {
        return Err("녹화에는 libx264 인코더를 포함한 FFmpeg가 필요합니다.".into());
    }
    if !audio.is_empty() {
        if !String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some("aac"))
        {
            return Err("소리 녹화에는 AAC 인코더를 포함한 FFmpeg가 필요합니다.".into());
        }
        let devices = ffmpeg_command()
            .args(["-hide_banner", "-devices"])
            .output()
            .map_err(|e| format!("FFmpeg 입력 장치를 확인할 수 없습니다. {e}"))?;
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&devices.stdout),
            String::from_utf8_lossy(&devices.stderr)
        );
        for input in audio {
            if !devices.status.success()
                || !text
                    .lines()
                    .any(|line| line.split_whitespace().nth(1) == Some(input.format))
            {
                return Err(format!(
                    "FFmpeg에 {} 오디오 입력 지원이 없습니다.",
                    input.format
                ));
            }
        }
    }
    Ok(())
}

fn record(
    settings: Settings,
    audio: Vec<AudioInput>,
    stopping: Arc<AtomicBool>,
    seconds: Arc<AtomicU64>,
    ready: &mpsc::SyncSender<Result<(), String>>,
) -> Result<Vec<PathBuf>, String> {
    let monitors =
        xcap::Monitor::all().map_err(|e| format!("녹화할 화면을 찾을 수 없습니다. {e}"))?;
    let monitor = monitors
        .into_iter()
        .find(|monitor| monitor.id().ok() == Some(settings.monitor_id))
        .ok_or("캡처한 모니터를 찾을 수 없습니다. 화면을 다시 캡처하세요.")?;
    #[cfg(target_os = "macos")]
    let (recorder, receiver) = monitor
        .video_recorder_with_options(
            xcap::VideoRecorderOptions::default()
                .fps(FPS as u32)
                .captures_cursor(settings.pointer)
                .excludes_own_windows(true),
        )
        .map_err(|e| format!("화면 녹화를 준비할 수 없습니다. 화면 기록 권한을 확인하세요. {e}"))?;
    #[cfg(not(target_os = "macos"))]
    let (recorder, receiver) = monitor
        .video_recorder()
        .map_err(|e| format!("화면 녹화를 준비할 수 없습니다. 화면 공유 권한을 확인하세요. {e}"))?;
    recorder
        .start()
        .map_err(|e| format!("화면 녹화를 시작할 수 없습니다. {e}"))?;
    let result = (|| {
        let first = receiver.recv_timeout(Duration::from_secs(30))
            .map_err(|e| format!("녹화 프레임을 받지 못했습니다. 화면 기록/공유 권한과 선택한 모니터를 확인하세요. {e}"))?;
        let crop = Crop::new(
            settings.monitor_bounds,
            settings.area,
            first.width,
            first.height,
        )?;
        let mut frame = crop.copy(first.width, first.height, &first.raw)?;
        let work = reserve_work(&settings.path)?;
        let mut encoder = Encoder::start(
            &settings,
            &audio,
            &work,
            crop.width,
            crop.height,
            stopping.clone(),
        )
        .inspect_err(|_| {
            let _ = fs::remove_dir(&work);
        })?;
        let started = Instant::now();
        let recording = (|| {
            encoder.write(&frame)?;
            let _ = ready.send(Ok(()));
            let mut count = 1u64;
            while !stopping.load(Ordering::Relaxed) {
                let deadline = started + Duration::from_nanos(count * 1_000_000_000 / FPS);
                let wait = deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(50));
                match receiver.recv_timeout(wait) {
                    Ok(next) => frame = crop.copy(next.width, next.height, &next.raw)?,
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err("화면 녹화 스트림이 끊겼습니다.".into());
                    }
                }
                // 정지된 화면에도 마지막 프레임을 반복하여 영상과 소리 시간을 유지한다.
                if Instant::now() >= deadline {
                    encoder.write(&frame)?;
                    count += 1;
                    seconds.store(count / FPS, Ordering::Relaxed);
                }
            }
            Ok::<(), String>(())
        })();
        let encoded = encoder.finish();
        match (recording, encoded) {
            (Ok(()), Ok(())) => publish(&settings, &work),
            (a, b) => Err(format!(
                "{}\n녹화 중간 파일을 보존했습니다: {}",
                combine(a, b).unwrap_err(),
                work.display()
            )),
        }
    })();
    combine_value(
        result,
        recorder
            .stop()
            .map_err(|e| format!("화면 녹화 종료 오류: {e}")),
    )
}

fn contains(outer: Rect, inner: Rect) -> bool {
    inner.left >= outer.left
        && inner.top >= outer.top
        && inner.right <= outer.right
        && inner.bottom <= outer.bottom
}

struct Crop {
    source_width: u32,
    source_height: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Crop {
    fn new(bounds: Rect, area: Rect, width: u32, height: u32) -> Result<Self, String> {
        if !contains(bounds, area)
            || bounds.width() <= 0
            || bounds.height() <= 0
            || width == 0
            || height == 0
        {
            return Err("녹화 화면 크기 또는 영역이 잘못되었습니다.".into());
        }
        let sx = |x: i32| {
            (i64::from(x - bounds.left) * i64::from(width) / i64::from(bounds.width())) as u32
        };
        let sy = |y: i32| {
            (i64::from(y - bounds.top) * i64::from(height) / i64::from(bounds.height())) as u32
        };
        let x = sx(area.left);
        let y = sy(area.top);
        let crop_width = sx(area.right) - x;
        let crop_height = sy(area.bottom) - y;
        if crop_width == 0 || crop_height == 0 {
            return Err("녹화 영역이 한 픽셀보다 작습니다.".into());
        }
        Ok(Self {
            source_width: width,
            source_height: height,
            x,
            y,
            width: crop_width,
            height: crop_height,
        })
    }

    fn copy(&self, width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
        if width != self.source_width
            || height != self.source_height
            || rgba.len() != width as usize * height as usize * 4
        {
            return Err("녹화 중 화면 해상도가 바뀌었거나 프레임 형식이 잘못되었습니다. 녹화를 다시 시작하세요.".into());
        }
        let mut result = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        for row in self.y..self.y + self.height {
            let offset = (row as usize * width as usize + self.x as usize) * 4;
            result.extend_from_slice(&rgba[offset..offset + self.width as usize * 4]);
        }
        Ok(result)
    }
}

fn encoder_command(
    settings: &Settings,
    audio: &[AudioInput],
    work: &Path,
    width: u32,
    height: u32,
) -> Command {
    let mut command = ffmpeg_command();
    // 분할 패턴은 상대 파일명에만 적용하여 저장 폴더의 '%'를 그대로 보존한다.
    command.current_dir(work);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-n",
            "-thread_queue_size",
            "8",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
        ])
        .arg(format!("{width}x{height}"))
        .args(["-framerate", &FPS.to_string(), "-i", "pipe:0"]);
    for input in audio {
        command.args([
            "-thread_queue_size",
            "512",
            "-f",
            input.format,
            "-i",
            &input.device,
        ]);
    }
    command.args(["-map", "0:v:0"]);
    if audio.len() == 2 {
        command.args([
            "-filter_complex",
            "[1:a:0][2:a:0]amix=inputs=2:duration=longest:dropout_transition=0,aresample=async=1:first_pts=0[a]",
            "-map",
            "[a]",
        ]);
    } else if audio.len() == 1 {
        command.args(["-map", "1:a:0"]);
    }
    command.args([
        "-vf",
        "pad=ceil(iw/2)*2:ceil(ih/2)*2",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-pix_fmt",
        "yuv420p",
        "-g",
        &(FPS * 2).to_string(),
    ]);
    if !audio.is_empty() {
        command.args(["-c:a", "aac", "-ar", "48000", "-ac", "2", "-shortest"]);
        if audio.len() == 1 {
            command.args(["-af", "aresample=async=1:first_pts=0"]);
        }
    }
    if let Some(minutes) = settings.split {
        command
            .args([
                "-force_key_frames",
                &format!("expr:gte(t,n_forced*{})", u64::from(minutes) * 60),
                "-f",
                "segment",
                "-segment_time",
                &(u64::from(minutes) * 60).to_string(),
                "-segment_time_delta",
                "0.016667",
                "-reset_timestamps",
                "1",
                "-segment_format",
                "mp4",
                "-segment_format_options",
                "movflags=+faststart",
            ])
            .arg("part_%06d.mp4");
    } else {
        command
            .args(["-movflags", "+faststart", "-f", "mp4"])
            .arg("part_000001.mp4");
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

struct Encoder {
    stdin: Option<std::process::ChildStdin>,
    process: Option<JoinHandle<Result<ExitStatus, String>>>,
    stderr: Option<JoinHandle<String>>,
    ending: Arc<AtomicBool>,
    progress: Arc<AtomicU64>,
    origin: Instant,
}

impl Encoder {
    fn start(
        settings: &Settings,
        audio: &[AudioInput],
        work: &Path,
        width: u32,
        height: u32,
        stopping: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let mut child = encoder_command(settings, audio, work, width, height)
            .spawn()
            .map_err(|e| format!("FFmpeg를 시작할 수 없습니다. {e}"))?;
        let stdin = child.stdin.take();
        let errors = child.stderr.take().unwrap();
        let stderr = thread::spawn(move || error_tail(errors));
        let ending = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU64::new(0));
        let origin = Instant::now();
        let done = ending.clone();
        let written = progress.clone();
        let process = thread::spawn(move || supervise(&mut child, stopping, done, written, origin));
        Ok(Self {
            stdin,
            process: Some(process),
            stderr: Some(stderr),
            ending,
            progress,
            origin,
        })
    }

    fn write(&mut self, rgba: &[u8]) -> Result<(), String> {
        self.stdin
            .as_mut()
            .ok_or("FFmpeg 입력이 닫혔습니다.")?
            .write_all(rgba)
            .map_err(|e| format!("FFmpeg에 녹화 프레임을 전달할 수 없습니다. {e}"))?;
        self.progress
            .store(self.origin.elapsed().as_millis() as u64, Ordering::Relaxed);
        Ok(())
    }

    fn finish(mut self) -> Result<(), String> {
        self.close();
        let status = self
            .process
            .take()
            .unwrap()
            .join()
            .map_err(|_| "FFmpeg 감시 스레드가 중단되었습니다.".to_owned())?;
        let errors = self.stderr.take().unwrap().join().unwrap_or_default();
        match status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("FFmpeg 녹화 실패 ({status}): {errors}")),
            Err(error) => Err(format!("{error}\n{errors}")),
        }
    }

    fn close(&mut self) {
        self.ending.store(true, Ordering::Relaxed);
        self.stdin.take();
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.close();
        if let Some(process) = self.process.take() {
            let _ = process.join();
        }
        if let Some(stderr) = self.stderr.take() {
            let _ = stderr.join();
        }
    }
}

fn supervise(
    child: &mut Child,
    stopping: Arc<AtomicBool>,
    ending: Arc<AtomicBool>,
    progress: Arc<AtomicU64>,
    origin: Instant,
) -> Result<ExitStatus, String> {
    let mut closing = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => (),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("FFmpeg 상태를 확인할 수 없습니다. {error}"));
            }
        }
        if stopping.load(Ordering::Relaxed) || ending.load(Ordering::Relaxed) {
            closing.get_or_insert_with(Instant::now);
        }
        let stalled = origin
            .elapsed()
            .as_millis()
            .saturating_sub(u128::from(progress.load(Ordering::Relaxed)))
            > PROCESS_TIMEOUT.as_millis();
        if closing.is_some_and(|start: Instant| start.elapsed() > PROCESS_TIMEOUT)
            || (closing.is_none() && stalled)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err("FFmpeg가 15초 동안 응답하지 않아 녹화를 중단했습니다.".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn error_tail(mut reader: impl Read) -> String {
    let mut tail = Vec::new();
    let mut buffer = [0; 4096];
    while let Ok(count) = reader.read(&mut buffer) {
        if count == 0 {
            break;
        }
        tail.extend_from_slice(&buffer[..count]);
        if tail.len() > 16_384 {
            tail.drain(..tail.len() - 16_384);
        }
    }
    String::from_utf8_lossy(&tail).trim().to_owned()
}

fn reserve_work(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let work = parent.join(format!(".picagil-record-{}-{nonce}", std::process::id()));
    fs::create_dir(&work).map_err(|e| format!("녹화 임시 폴더를 만들 수 없습니다. {e}"))?;
    Ok(work)
}

fn final_path(settings: &Settings, number: usize) -> PathBuf {
    if settings.split.is_none() {
        return settings.path.clone();
    }
    let mut name = settings.path.file_stem().unwrap_or_default().to_owned();
    name.push(format!("_{number:03}.mp4"));
    settings.path.with_file_name(name)
}

fn publish(settings: &Settings, work: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = fs::read_dir(work)
        .map_err(|e| format!("녹화 결과를 확인할 수 없습니다. {}: {e}", work.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("녹화 결과를 확인할 수 없습니다. {}: {e}", work.display()))?;
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "FFmpeg가 녹화 파일을 만들지 않았습니다. {}",
            work.display()
        ));
    }
    let mut saved = Vec::new();
    for (index, source) in files.into_iter().enumerate() {
        let destination = final_path(settings, index + 1);
        // 같은 파일시스템의 hard_link는 기존 파일을 덮어쓰지 않고 원자적으로 공개한다.
        publish_file(&source, &destination).map_err(|e| format!("녹화 파일을 저장하지 못했습니다. 기존 파일을 덮어쓰지 않습니다. {}: {e}\n남은 녹화 파일: {}", destination.display(), work.display()))?;
        saved.push(destination);
        let _ = fs::remove_file(source);
    }
    let _ = fs::remove_dir(work);
    Ok(saved)
}

fn publish_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    match fs::hard_link(source, destination) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Err(error),
        Err(_) => (),
    }
    // FAT/exFAT처럼 hard link가 없는 저장 장치에서도 기존 파일을 보호한다.
    let mut input = fs::File::open(source)?;
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    let result = std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}

fn combine(a: Result<(), String>, b: Result<(), String>) -> Result<(), String> {
    combine_value(a, b)
}

fn combine_value<T>(a: Result<T, String>, b: Result<(), String>) -> Result<T, String> {
    match (a, b) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Err(a), Err(b)) => Err(format!("{a}\n{b}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(path: PathBuf) -> Settings {
        Settings {
            area: Rect::new(0, 0, 101, 99),
            monitor_id: 0,
            monitor_bounds: Rect::new(0, 0, 101, 99),
            path,
            pointer: false,
            system: false,
            mic: false,
            split: None,
        }
    }

    #[test]
    fn crop_accepts_entire_screenshot_when_frame_rounding_differs() {
        let bounds = Rect::new(0, 0, 1366, 900);
        let crop = Crop::new(bounds, bounds, 1365, 900).unwrap();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (0, 0, 1365, 900));
    }

    #[test]
    fn crop_handles_negative_monitor_and_scaled_frames() {
        let crop = Crop::new(
            Rect::new(-100, 0, 0, 100),
            Rect::new(-75, 25, -25, 75),
            200,
            200,
        )
        .unwrap();
        assert_eq!(
            (crop.x, crop.y, crop.width, crop.height),
            (50, 50, 100, 100)
        );
        let mut pixels = vec![0; 200 * 200 * 4];
        pixels[(50 * 200 + 50) * 4] = 91;
        assert_eq!(crop.copy(200, 200, &pixels).unwrap()[0], 91);
        assert!(crop.copy(199, 200, &pixels).is_err());
        assert!(crop.copy(200, 200, &pixels[..4]).is_err());
    }

    #[test]
    fn publish_preserves_existing_files_and_keeps_recovery_copy() {
        let base = std::env::temp_dir().join(format!(
            "picagil-record-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&base).unwrap();
        let settings = settings(base.join("existing.mp4"));
        let work = reserve_work(&settings.path).unwrap();
        fs::write(work.join("part_000001.mp4"), b"recording").unwrap();
        fs::write(&settings.path, b"original").unwrap();
        assert!(publish(&settings, &work).is_err());
        assert_eq!(fs::read(&settings.path).unwrap(), b"original");
        assert_eq!(
            fs::read(work.join("part_000001.mp4")).unwrap(),
            b"recording"
        );
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn split_paths_preserve_unicode_and_ffmpeg_uses_private_directory() {
        let mut settings = settings(PathBuf::from("한글 영상.mp4"));
        settings.split = Some(15);
        assert_eq!(final_path(&settings, 2), PathBuf::from("한글 영상_002.mp4"));
        let audio = [
            AudioInput {
                format: "pulse",
                device: "sink.monitor".into(),
            },
            AudioInput {
                format: "pulse",
                device: "microphone".into(),
            },
        ];
        let command = encoder_command(&settings, &audio, Path::new("private%folder"), 101, 99);
        let args: Vec<_> = command
            .get_args()
            .map(|v| v.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|s| s == "900"));
        assert!(args.iter().any(|s| s.contains("amix=inputs=2")));
        assert!(args.iter().any(|s| s == "-shortest"));
        assert!(args.iter().any(|s| s == "pad=ceil(iw/2)*2:ceil(ih/2)*2"));
    }

    #[test]
    fn ffmpeg_encodes_odd_sized_silent_frames() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("FFmpeg가 없어 실제 인코딩 검증을 생략합니다.");
            return;
        }
        check_ffmpeg(&[]).unwrap();
        let path = std::env::temp_dir().join(format!(
            "picagil-encode-{}-{}.mp4",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let settings = settings(path);
        let work = reserve_work(&settings.path).unwrap();
        let mut encoder = Encoder::start(
            &settings,
            &[],
            &work,
            101,
            99,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        for _ in 0..30 {
            encoder.write(&vec![80; 101 * 99 * 4]).unwrap();
        }
        encoder.finish().unwrap();
        let files = publish(&settings, &work).unwrap();
        assert!(fs::metadata(&files[0]).unwrap().len() > 100);
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&files[0])
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::remove_file(&files[0]).unwrap();
    }

    #[test]
    fn ffmpeg_mixes_two_inputs_and_reports_device_errors() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let path = std::env::temp_dir().join(format!(
            "picagil-audio-{}-{}.mp4",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let settings = settings(path);
        let work = reserve_work(&settings.path).unwrap();
        let audio = [
            AudioInput {
                format: "lavfi",
                device: "sine=frequency=440:duration=1".into(),
            },
            AudioInput {
                format: "lavfi",
                device: "sine=frequency=880:duration=1".into(),
            },
        ];
        let mut encoder = Encoder::start(
            &settings,
            &audio,
            &work,
            16,
            16,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        for _ in 0..30 {
            encoder.write(&[80; 16 * 16 * 4]).unwrap();
        }
        encoder.finish().unwrap();
        let files = publish(&settings, &work).unwrap();
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&files[0])
            .args(["-map", "0:a:0", "-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::remove_file(&files[0]).unwrap();
        let work = reserve_work(&settings.path).unwrap();
        let bad = [AudioInput {
            format: "lavfi",
            device: "picagil_missing_input".into(),
        }];
        let encoder = Encoder::start(
            &settings,
            &bad,
            &work,
            16,
            16,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        let error = encoder.finish().unwrap_err();
        assert!(error.contains("picagil_missing_input"), "{error}");
        fs::remove_dir(work).unwrap();
    }

    #[test]
    fn ffmpeg_splits_video_in_a_folder_containing_percent() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let base = std::env::temp_dir().join(format!(
            "picagil-split-%-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&base).unwrap();
        let mut settings = settings(base.join("분할.mp4"));
        settings.split = Some(1);
        let work = reserve_work(&settings.path).unwrap();
        let mut encoder = Encoder::start(
            &settings,
            &[],
            &work,
            16,
            16,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        for _ in 0..(61 * FPS) {
            encoder.write(&[80; 16 * 16 * 4]).unwrap();
        }
        encoder.finish().unwrap();
        let files = publish(&settings, &work).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].file_name().unwrap(), "분할_001.mp4");
        assert_eq!(files[1].file_name().unwrap(), "분할_002.mp4");
        fs::remove_dir_all(base).unwrap();
    }
}
