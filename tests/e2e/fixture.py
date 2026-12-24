"""원본과 분리된 소스 사본에서만 화면·클립보드·설정 경계를 대체한다."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import uuid

ROOT = Path(__file__).resolve().parents[2]
TEMP = Path(tempfile.gettempdir()).resolve() / 'Picagil-E2E'


def create():
    token = uuid.uuid4().hex
    work = TEMP / token
    work.mkdir(parents=True)
    (work / 'PICAGIL-E2E.marker').write_text(token, encoding='ascii')
    return work


def cleanup(work):
    if (
        work.resolve().parent != TEMP
        or work.is_symlink()
        or work.is_junction()
        or (work / 'PICAGIL-E2E.marker').read_text(encoding='ascii')
        != work.name
    ):
        raise RuntimeError('시험 경로 또는 표지 불일치')
    shutil.rmtree(work)


def prepare(work):
    for name in ['Cargo.toml', 'Cargo.lock', 'LICENSE', 'build.rs']:
        shutil.copyfile(ROOT / name, work / name)
    for name in ['resources', 'src', '.cargo']:
        shutil.copytree(ROOT / name, work / name)


def build(work):
    subprocess.run(
        [
            'cargo',
            'build',
            '--offline',
            '--locked',
            '--quiet',
            '--target-dir',
            str(work / 'target'),
        ],
        cwd=work,
        timeout=300,
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    return work / 'target/x86_64-pc-windows-msvc/debug/picagil.exe'


def replace(work, file, start, end, body):
    path = work / 'src' / file
    text = path.read_text(encoding='utf8')
    if text.count(start) != 1:
        raise RuntimeError('시험 사본의 교체 지점 확인 필요')
    i = text.index(start)
    j = text.index(end, i + len(start)) if end else i + len(start)
    path.write_text(text[:i] + body + text[j:], encoding='utf8')


def devices(work):
    replace(
        work,
        'capture.rs',
        '    capture_all(&list.monitors, capture_monitor)',
        None,
        """
    if let Ok(layout) = std::fs::read_to_string("layout") {
        let other = match layout.as_str() {
            "above" => Rect::new(0,-800,1280,0),
            "gap" => Rect::new(-1280,300,0,1100),
            _ => Rect::new(-1280,0,0,1024),
        };
        return capture_all(&[Rect::new(0,0,1920,1080),other], |bounds| {
            if bounds.left < 0 && layout == "error" {
                return Err("시험 보조 모니터 읽기 실패".into());
            }
            let shade = if bounds.left < 0 || bounds.top < 0 { 160 } else { 255 };
            Ok(vec![shade; dimensions(bounds)?.2])
        });
    }
    capture_all(&list.monitors, capture_monitor)""",
    )
    replace(
        work,
        'overlay.rs',
        '        let _ = unsafe { GetCursorPos(&mut pointer) };',
        None,
        """
        if let Ok(layout) = std::fs::read_to_string("layout") {
            pointer = POINT { x: if layout == "left" { -400 } else { 400 }, y: 400 };
        } else {
            let _ = unsafe { GetCursorPos(&mut pointer) };
        }
""",
    )
    replace(
        work,
        'overlay.rs',
        'let dpi =\n                '
        'unsafe { GetDpiForWindow(window.0) }.max(96) as f32 / 96.0;',
        None,
        """let dpi = if bounds.left < 0 || bounds.top < 0 { 1.5 } else {
                unsafe { GetDpiForWindow(window.0) }.max(96) as f32 / 96.0
            };""",
    )
    replace(
        work,
        'capture.rs',
        '    capture_from(bounds, |surface| {',
        '\n}',
        """
    let (w, _, bytes) = dimensions(bounds)?;
    let mut data = vec![255; bytes];
    for (x, y, rgb) in [(111,71,[22,100,216]), (390,71,[255,159,28]),
                        (111,226,[16,148,107]), (390,226,[153,70,204])] {
        for dy in -7..=7 {
            for dx in -7..=7 {
                let (a,b) = (x + dx - bounds.left, y + dy - bounds.top);
                if a >= 0 && b >= 0 && a < w && b < bounds.height() {
                    let i = (b * w + a) as usize * 4;
                    data[i..i+3].copy_from_slice(&[rgb[2],rgb[1],rgb[0]]);
                }
            }
        }
    }
    static FRAME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let offset = FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if std::path::Path::new("frame-id").exists() && offset != 0 && bounds.left == 0 && bounds.top == 0 && w >= 210 && bounds.height() >= 160 {
        for y in 150..160 {
            for x in 200..210 {
                data[((y * w + x) * 4 + 2) as usize] = offset;
            }
        }
    }
    Ok(data)""",
    )
    replace(
        work,
        'capture.rs',
        '            BitBlt(\n                dc,',
        '            if !GdiFlush',
        """
            let tick = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
            for y in 0..r.height() {
                let row = self.bits.add((y * (r.width() + r.width() % 2) * 4) as usize);
                ptr::write_bytes(row, (tick / 10 % 240 + 10) as u8, r.width() as usize * 4);
            }
""",
    )
    replace(
        work,
        'clipboard.rs',
        'self.publish_with(owner, &mut WindowsClipboard)',
        None,
        """
        use std::io::Write;
        let exists = |path: &str| std::path::Path::new(path).exists();
        std::fs::OpenOptions::new().create(true).append(true).open("attempts")
            .and_then(|mut file| file.write_all(b"x"))
            .map_err(|e| CopyError::Failed(e.to_string()))?;
        if exists("busy") { return Err(CopyError::Busy); }
        if exists("deny") { return Err(CopyError::Failed("클립보드 기록 실패".into())); }
        let memory = self.memory.as_ref().unwrap().0;
        unsafe {
            let address = GlobalLock(memory);
            if address.is_null() { return Err(CopyError::Busy); }
            let p = address.cast::<u8>();
            let len = 40 + ptr::read_unaligned(p.add(20).cast::<u32>()) as usize;
            if len > windows::Win32::System::Memory::GlobalSize(memory) {
                let _ = GlobalUnlock(memory);
                return Err(CopyError::Failed("DIB 크기 오류".into()));
            }
            let result = std::fs::write("output.tmp", std::slice::from_raw_parts(p,len));
            let _ = GlobalUnlock(memory);
            result.and_then(|_| std::fs::rename("output.tmp","output.dib"))
                .map_err(|e| CopyError::Failed(e.to_string()))
        }""",
    )
    replace(
        work,
        'shortcuts.rs',
        'Ok(path.join("Picagil").join(file))',
        None,
        'Ok(std::env::current_dir().unwrap().join(file))',
    )
    replace(
        work,
        'record_dialog.rs',
        '    let mut buffer = vec![0u16; 32768];',
        '    if !path',
        """
    let filename = if std::path::Path::new("badext").exists() { "시험 녹화.txt" } else { "시험 녹화.MP4" };
    let path = std::env::current_dir().unwrap().join(filename);
""",
    )
    replace(
        work,
        'recording.rs',
        'fn low_space(path: &Path, reserve: u64) -> bool {',
        None,
        """
fn low_space(path: &Path, reserve: u64) -> bool {
    if Path::new("full").exists() { return true; }
""",
    )
    replace(
        work,
        'update_http.rs',
        '    let check = || {',
        '\n}',
        """
    let kind = if binary { "asset" } else if path.ends_with("/latest") { "latest" } else { "repo" };
    if binary && std::path::Path::new("slow").exists() {
        for _ in 0..200 {
            if cancelled.load(Ordering::Relaxed) { return Err("취소".into()); }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    let bytes = std::fs::read(kind).map_err(|_| access())?;
    let status = std::str::from_utf8(&bytes[..3]).unwrap().parse::<u32>().unwrap();
    Ok(Response { status, bytes: bytes[3..].to_vec() })""",
    )
    replace(
        work,
        'audio_capture.rs',
        'pub struct AudioCapture {',
        'struct CaptureDevice {',
        """
pub struct AudioCapture {
    tones: Vec<f64>,
    position: usize,
}

impl AudioCapture {
    pub fn new(system: bool, mic: bool) -> Result<Self, String> {
        if std::path::Path::new("noaudio").exists() { return Err("시험 오디오 장치 없음".into()); }
        let mut tones = vec![];
        if system { tones.push(1000.0); }
        if mic { tones.push(440.0); }
        Ok(Self { tones, position: 0 })
    }

    pub fn read(&mut self, frames: usize) -> Result<Vec<i16>, String> {
        let exists = |s: &str| std::path::Path::new(s).exists();
        if exists("lost") { return Err("시험 장치 연결 끊김".into()); }
        if exists("mute") { return Ok(vec![0; frames * 2]); }
        let stereo = exists("stereo");
        let mut inputs: Vec<VecDeque<i16>> = self.tones.iter().map(|tone| {
            (self.position..self.position + frames).flat_map(|i| {
                let phase = std::f64::consts::TAU * tone * i as f64 / 48000.0;
                let sample = (4125.0 * phase.sin()) as i16;
                if !stereo { [sample; 2] } else if *tone == 440.0 { [0,sample] } else { [sample,0] }
            }).collect()
        }).collect();
        self.position += frames;
        let mut buffers: Vec<_> = inputs.iter_mut().collect();
        Ok(mix_buffers(&mut buffers, frames * 2))
    }
}

""",
    )
    replace(
        work,
        'update_install.rs',
        '    fn create(current: &Path) -> Result<Self, String> {',
        None,
        """
    fn create(current: &Path) -> Result<Self, String> {
        if Path::new("deny-stage").exists() { return Err("시험 폴더 쓰기 거부".into()); }
""",
    )
    replace(
        work,
        'update_install.rs',
        'fn move_no_replace(source: &Path, destination: &Path) -> io::Result<()> {',
        None,
        """
fn move_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    if Path::new("deny-move").exists() && source.extension().is_some_and(|ext| ext == "tmp") {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
""",
    )


def upgrade_pair(work):
    """격리 사본에서만 상위 버전 패키지를 빌드하고 소스와 원본 바이너리를 복원한다."""
    import tomllib

    paths = [
        work / name
        for name in ('Cargo.toml', 'Cargo.lock', 'resources/version.rc')
    ]
    originals = [p.read_bytes() for p in paths]
    current = tomllib.loads(originals[0].decode())['package']['version']
    target = '9.10.0'
    old = f'name = "picagil"\nversion = "{current}"'
    try:
        for p in paths:
            text = p.read_text(encoding='utf8')
            if p.suffix == '.rc':
                text = text.replace(current + '.0', target + '.0').replace(
                    current.replace('.', ',') + ',0',
                    target.replace('.', ',') + ',0',
                )
            elif text.count(old) == 1:
                text = text.replace(old, old.replace(current, target))
            else:
                raise RuntimeError('시험 버전 대체 지점 오류')
            p.write_text(text, encoding='utf8')
        shutil.copyfile(build(work), work / 'next.exe')
    finally:
        for p, original in zip(paths, originals):
            p.write_bytes(original)
    return build(work)
