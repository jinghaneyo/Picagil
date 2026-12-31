use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Receiver},
};

use eframe::egui::{self, Event, Key, Modifiers};
use picagil::{
    i18n::{self, Lang},
    model::Tool,
    tr,
};
use serde_json::{Value, json};

pub(super) const RELEASES: &str = "https://github.com/jinghaneyo/Picagil/releases/latest";
const RELEASE_API: &str = "https://api.github.com/repos/jinghaneyo/Picagil/releases/latest";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Action {
    Select,
    Rectangle,
    Text,
    Ellipse,
    Arrow,
    Pen,
    Line,
    Copy,
    CopyClose,
}

impl Action {
    pub const ALL: [Self; 9] = [
        Self::Select,
        Self::Rectangle,
        Self::Text,
        Self::Ellipse,
        Self::Arrow,
        Self::Pen,
        Self::Line,
        Self::Copy,
        Self::CopyClose,
    ];
    pub const TOOLS: [Self; 7] = [
        Self::Rectangle,
        Self::Ellipse,
        Self::Arrow,
        Self::Pen,
        Self::Text,
        Self::Line,
        Self::Select,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Select => tr!("영역 선택", "Select", "範囲選択", "选择区域"),
            Self::Rectangle => tr!("사각형", "Rectangle", "四角形", "矩形"),
            Self::Text => tr!("글자", "Text", "文字", "文字"),
            Self::Ellipse => tr!("타원", "Ellipse", "楕円", "椭圆"),
            Self::Arrow => tr!("화살표", "Arrow", "矢印", "箭头"),
            Self::Pen => tr!("자유선", "Pen", "ペン", "画笔"),
            Self::Line => tr!("직선", "Line", "直線", "直线"),
            Self::Copy => tr!("복사", "Copy", "コピー", "复制"),
            Self::CopyClose => tr!(
                "복사 후 종료",
                "Copy and close",
                "コピーして終了",
                "复制并关闭"
            ),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Rectangle => "rectangle",
            Self::Text => "text",
            Self::Ellipse => "ellipse",
            Self::Arrow => "arrow",
            Self::Pen => "pen",
            Self::Line => "line",
            Self::Copy => "copy",
            Self::CopyClose => "copy_close",
        }
    }

    pub fn tool(self) -> Option<Tool> {
        Some(match self {
            Self::Select => Tool::Select,
            Self::Rectangle => Tool::Rectangle,
            Self::Text => Tool::Text,
            Self::Ellipse => Tool::Ellipse,
            Self::Arrow => Tool::Arrow,
            Self::Pen => Tool::Pen,
            Self::Line => Tool::Line,
            Self::Copy | Self::CopyClose => return None,
        })
    }
}

pub(super) struct Settings {
    language: Lang,
    keys: BTreeMap<Action, (Modifiers, Key)>,
}

impl Settings {
    pub fn load() -> Self {
        let mut settings = Self {
            language: Lang::system(),
            keys: BTreeMap::new(),
        };
        settings.reset_keys();
        let Some(value): Option<Value> =
            path().and_then(|path| serde_json::from_slice(&fs::read(path).ok()?).ok())
        else {
            return settings;
        };
        if let Some(lang) = value["language"].as_str().and_then(Lang::from_code) {
            settings.language = lang;
        }
        if let Some(keys) = value["shortcuts"].as_object() {
            settings.keys.clear();
            for action in Action::ALL {
                if let Some(pair) = keys.get(action.key()).and_then(decode_shortcut) {
                    if available(&settings.keys, action, pair) {
                        settings.keys.insert(action, pair);
                    }
                }
            }
        }
        settings
    }

    pub fn save(&self) -> Result<(), String> {
        let path = path().ok_or_else(|| "설정을 저장할 사용자 폴더가 없습니다.".to_owned())?;
        let shortcuts = self
            .keys
            .iter()
            .map(|(action, &(m, key))| {
                (
                    action.key().to_owned(),
                    json!([m.alt, m.ctrl, m.shift, m.mac_cmd, key.name()]),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        let content = json!({ "language": self.language.code(), "shortcuts": shortcuts });
        let directory = path.parent().unwrap();
        fs::create_dir_all(directory).map_err(|e| e.to_string())?;
        let temp = directory.join(format!("settings.{}.tmp", std::process::id()));
        fs::write(&temp, content.to_string()).map_err(|e| e.to_string())?;
        if let Err(error) = fs::rename(&temp, path) {
            let _ = fs::remove_file(temp);
            return Err(error.to_string());
        }
        Ok(())
    }

    pub fn reset_keys(&mut self) {
        let cmd = command_modifier();
        self.keys = [
            (Action::Select, (cmd, Key::R)),
            (Action::Rectangle, (cmd, Key::A)),
            (Action::Text, (cmd, Key::T)),
            (Action::Ellipse, (cmd, Key::E)),
        ]
        .into();
    }

    pub fn language(&self) -> Lang {
        self.language
    }

    pub fn set_language(&mut self, lang: Lang) {
        self.language = lang;
        i18n::set(lang);
    }

    pub fn label(&self, action: Action) -> String {
        self.keys.get(&action).map_or_else(
            || tr!("미등록", "Unassigned", "未登録", "未设置").to_owned(),
            |&(m, key)| {
                egui::KeyboardShortcut::new(m, key)
                    .format(&egui::ModifierNames::NAMES, cfg!(target_os = "macos"))
            },
        )
    }

    pub fn matched(&self, ctx: &egui::Context) -> Option<Action> {
        ctx.input_mut(|input| {
            let (index, action) = input.events.iter().enumerate().find_map(|(index, event)| {
                let Event::Key {
                    modifiers,
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } = event
                else {
                    return None;
                };
                self.keys.iter().find_map(|(&action, &chord)| {
                    (chord == (*modifiers, *key)).then_some((index, action))
                })
            })?;
            input.events.remove(index);
            Some(action)
        })
    }

    pub fn read_key(&mut self, ctx: &egui::Context, action: Action) -> Option<Result<(), String>> {
        let (key, modifiers) = ctx.input(|input| {
            input.events.iter().find_map(|event| {
                if let Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } = event
                {
                    Some((*key, *modifiers))
                } else {
                    None
                }
            })
        })?;
        if key == Key::Escape {
            return Some(Ok(()));
        }
        if key == Key::Backspace {
            self.keys.remove(&action);
            return Some(self.save());
        }
        let chord = (modifiers, key);
        if !available(&self.keys, action, chord) {
            return Some(Err(tr!(
                "이미 사용 중인 단축키입니다.",
                "This shortcut is already in use.",
                "使用済みのショートカットです。",
                "此快捷键已被使用。"
            )
            .to_owned()));
        }
        self.keys.insert(action, chord);
        Some(self.save())
    }
}

pub(super) fn command_modifier() -> Modifiers {
    Modifiers {
        command: true,
        mac_cmd: cfg!(target_os = "macos"),
        ctrl: cfg!(not(target_os = "macos")),
        ..Modifiers::NONE
    }
}

pub(super) fn consume_key(ctx: &egui::Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|input| {
        let Some(index) = input.events.iter().position(|event| {
            matches!(event, Event::Key { key: k, modifiers: m, pressed: true, repeat: false, .. }
                if (*m, *k) == (modifiers, key))
        }) else {
            return false;
        };
        input.events.remove(index);
        true
    })
}

fn available(
    keys: &BTreeMap<Action, (Modifiers, Key)>,
    action: Action,
    chord: (Modifiers, Key),
) -> bool {
    let (modifiers, key) = chord;
    let reserved = if modifiers.is_none() {
        matches!(
            key,
            Key::S | Key::T | Key::Escape | Key::Tab | Key::Enter | Key::Backspace
        )
    } else {
        modifiers.command && matches!(key, Key::Z | Key::Y)
    };
    !reserved
        && !keys
            .iter()
            .any(|(other, binding)| *other != action && *binding == chord)
}

fn decode_shortcut(value: &Value) -> Option<(Modifiers, Key)> {
    let fields = value.as_array()?;
    let [alt, ctrl, shift, mac_cmd, key] = fields.as_slice() else {
        return None;
    };
    let (ctrl, mac_cmd) = (ctrl.as_bool()?, mac_cmd.as_bool()?);
    Some((
        Modifiers {
            alt: alt.as_bool()?,
            ctrl,
            shift: shift.as_bool()?,
            mac_cmd,
            command: if cfg!(target_os = "macos") {
                mac_cmd
            } else {
                ctrl
            },
        },
        Key::from_name(key.as_str()?)?,
    ))
}

fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        home?.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(home?.join(".config")))?
    };
    Some(base.join("Picagil/settings.json"))
}

pub(super) fn load_fonts(ctx: &egui::Context) -> Vec<String> {
    use fontdb::{Database, Family, Query};
    let mut db = Database::new();
    db.load_system_fonts();
    let candidates = [
        "Apple SD Gothic Neo",
        "Noto Sans CJK KR",
        "NanumGothic",
        "Hiragino Sans",
        "Noto Sans CJK JP",
        "PingFang SC",
        "Noto Sans CJK SC",
        "Arial Unicode MS",
        "WenQuanYi Zen Hei",
    ];
    let mut fonts = egui::FontDefinitions::default();
    let mut available = Vec::new();
    for name in candidates {
        let Some(id) = db.query(&Query {
            families: &[Family::Name(name)],
            ..Default::default()
        }) else {
            continue;
        };
        if let Some(data) = db.with_face_data(id, |bytes, index| {
            let mut font = egui::FontData::from_owned(bytes.to_vec());
            font.index = index;
            font
        }) {
            fonts
                .font_data
                .insert(name.to_owned(), std::sync::Arc::new(data));
            for names in fonts.families.values_mut() {
                names.push(name.to_owned());
            }
            available.push(name.to_owned());
        }
    }
    let fallback = fonts.families[&egui::FontFamily::Proportional].clone();
    for name in &available {
        let family = std::iter::once(name.clone())
            .chain(fallback.iter().filter(|other| *other != name).cloned())
            .collect();
        fonts
            .families
            .insert(egui::FontFamily::Name(name.clone().into()), family);
    }
    ctx.set_fonts(fonts);
    available
}

pub(super) fn check_update(ctx: &egui::Context) -> Receiver<Result<Option<String>, String>> {
    let (sender, receiver) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = fetch_update();
        let _ = sender.send(result);
        ctx.request_repaint();
    });
    receiver
}

fn fetch_update() -> Result<Option<String>, String> {
    let result = Command::new("curl")
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--max-time",
            "12",
            "--max-filesize",
            "1048576",
            "--user-agent",
            "Picagil",
            RELEASE_API,
        ])
        .output()
        .map_err(|e| format!("업데이트 확인 실패: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "업데이트 확인 실패: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    let response: Value = serde_json::from_slice(&result.stdout).map_err(|e| e.to_string())?;
    let tag = response["tag_name"]
        .as_str()
        .and_then(|tag| tag.strip_prefix('v'))
        .unwrap_or_default();
    let Some(remote) = version(tag) else {
        return Ok(None);
    };
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let asset_prefix = format!("Picagil-{platform}-{}", std::env::consts::ARCH);
    let has_asset = response["assets"].as_array().is_some_and(|assets| {
        assets.iter().any(|asset| {
            asset["name"]
                .as_str()
                .is_some_and(|name| name.starts_with(&asset_prefix))
        })
    });
    Ok((has_asset && Some(remote) > version(env!("CARGO_PKG_VERSION"))).then(|| tag.to_owned()))
}

fn version(tag: &str) -> Option<(u64, u64, u64)> {
    let mut parts = tag.split('.');
    let version = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

#[cfg(target_os = "linux")]
pub(super) fn copy_and_hold(image: &arboard::ImageData<'_>) -> Result<(), String> {
    use std::{
        io::Write,
        process::Stdio,
        time::{Duration, Instant},
    };
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg("--clipboard-image")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().unwrap();
    let result = (|| -> std::io::Result<()> {
        input.write_all(&(image.width as u64).to_le_bytes())?;
        input.write_all(&(image.height as u64).to_le_bytes())?;
        input.write_all(&image.bytes)?;
        drop(input);
        // 보조 프로세스가 한 번만 등록한 이미지를 읽을 수 있을 때 편집 창을 닫는다.
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            if child.try_wait()?.is_some() || Instant::now() >= deadline {
                return Err(std::io::Error::other("복사한 이미지를 확인할 수 없습니다."));
            }
            if clipboard.get_image().is_ok_and(|copy| {
                copy.width == image.width
                    && copy.height == image.height
                    && copy.bytes == image.bytes
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("클립보드에 이미지를 유지하지 못했습니다: {error}"));
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn hold_clipboard() -> Result<(), String> {
    use arboard::SetExtLinux;
    use std::{
        borrow::Cow,
        io::{self, Read},
    };
    let mut input = io::stdin().lock();
    let mut read_size = || -> Result<usize, String> {
        let mut raw = [0; 8];
        input.read_exact(&mut raw).map_err(|e| e.to_string())?;
        usize::try_from(u64::from_le_bytes(raw)).map_err(|e| e.to_string())
    };
    let width = read_size()?;
    let height = read_size()?;
    let size = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n > 0 && n <= 512 * 1024 * 1024)
        .ok_or_else(|| "클립보드 이미지 크기가 잘못됐습니다.".to_owned())?;
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    let image = arboard::ImageData {
        width,
        height,
        bytes: Cow::Owned(bytes),
    };
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard
        .set()
        .wait()
        .image(image)
        .map_err(|e| e.to_string())
}
