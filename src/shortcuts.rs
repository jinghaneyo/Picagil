use picagil::{tr, trf};
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

const SHIFT: u16 = 0x0100;
const CONTROL: u16 = 0x0200;
const ALT: u16 = 0x0400;
const KEYS: [&str; 8] = [
    "region",
    "rectangle",
    "text",
    "ellipse",
    "arrow",
    "freehand",
    "copy",
    "copy_and_exit",
];
fn labels() -> [&'static str; 8] {
    [
        tr!("영역 선택", "Select area", "範囲選択", "选择区域"),
        tr!("사각형", "Rectangle", "四角形", "矩形"),
        tr!("글자", "Text", "文字", "文字"),
        tr!("타원", "Ellipse", "楕円", "椭圆"),
        tr!("화살표", "Arrow", "矢印", "箭头"),
        tr!("자유선", "Pen", "ペン", "画笔"),
        tr!("복사", "Copy", "コピー", "复制"),
        tr!(
            "복사 후 종료",
            "Copy & exit",
            "コピーして終了",
            "复制并退出"
        ),
    ]
}

/// 하위 바이트는 가상 키, 상위 바이트는 Win32 HOTKEYF 수정 키이다.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shortcuts(pub [u16; 8]);

impl Default for Shortcuts {
    fn default() -> Self {
        Self([
            CONTROL | u16::from(b'R'),
            SHIFT | u16::from(b'R'),
            SHIFT | u16::from(b'T'),
            SHIFT | u16::from(b'E'),
            0,
            0,
            0,
            0,
        ])
    }
}

impl Shortcuts {
    pub fn lookup(
        &self,
        key: u16,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Option<usize> {
        if !allowed_key(key) {
            return None;
        }
        let mut chord = key;
        if ctrl {
            chord |= CONTROL;
        }
        if shift {
            chord |= SHIFT;
        }
        if alt {
            chord |= ALT;
        }
        self.0.iter().position(|&value| value == chord)
    }

    pub fn validate(&self) -> Result<(), String> {
        for (index, &hotkey) in self.0.iter().enumerate() {
            if hotkey == 0 {
                continue;
            }
            let key = hotkey & 0xff;
            if hotkey & !0x07ff != 0 || !allowed_key(key) {
                return Err(
                    trf!("{} 단축키가 올바르지 않습니다. A–Z, 0–9, F1–F12와 Ctrl, Shift, Alt만 사용할 수 있습니다.", "The shortcut for {} isn't valid. Use only A–Z, 0–9, F1–F12 with Ctrl, Shift and Alt.", "「{}」のショートカットが正しくありません。A–Z、0–9、F1–F12 と Ctrl、Shift、Alt のみ使用できます。", "“{}”的快捷键无效。只能使用 A–Z、0–9、F1–F12 以及 Ctrl、Shift、Alt。";
                        labels()[index]
                    ),
                );
            }
            let modifiers = hotkey & 0xff00;
            let reserved = match modifiers {
                0 => key == u16::from(b'S') || key == u16::from(b'T'),
                CONTROL => {
                    b"0ZYABIU".iter().any(|&value| key == u16::from(value))
                }
                value if value == CONTROL | SHIFT => key == u16::from(b'Z'),
                ALT => key == 0x73,
                _ => false,
            };
            if reserved {
                return Err(
                    trf!("{}의 {}은(는) 고정 단축키이므로 사용할 수 없습니다.", "{}: {} is a built-in shortcut and can't be used.", "{}: {} は固定ショートカットのため使用できません。", "{}：{} 是固定快捷键，无法使用。";
                        labels()[index],
                        format_hotkey(hotkey)
                    ),
                );
            }
            if let Some(previous) =
                self.0[..index].iter().position(|&value| value == hotkey)
            {
                return Err(
                    trf!("{}과 {}의 단축키 {}이(가) 중복됩니다.", "{} and {} use the same shortcut: {}.", "{} と {} のショートカット {} が重複しています。", "{}和{}的快捷键 {} 重复。";
                        labels()[previous],
                        labels()[index],
                        format_hotkey(hotkey)
                    ),
                );
            }
        }
        Ok(())
    }

    pub fn load() -> Result<Self, String> {
        Self::load_from(&settings_path("shortcuts.ini")?)
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&settings_path("shortcuts.ini")?)
    }

    fn load_from(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(contents) => Self::parse(&contents),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Self::default())
            }
            Err(error) => Err(trf!(
                "단축키 설정 파일을 읽을 수 없습니다. {error}",
                "Couldn't read the shortcut settings file. {error}",
                "ショートカット設定ファイルを読み取れません。{error}",
                "无法读取快捷键设置文件。{error}"
            )),
        }
    }

    fn parse(contents: &str) -> Result<Self, String> {
        let mut values = [None; 8];
        for (line_index, line) in
            contents.trim_start_matches('\u{feff}').lines().enumerate()
        {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';')
            {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| {
                trf!("단축키 설정 {}행은 key=value 형식이어야 합니다.", "Line {} of the shortcut settings must be key=value.", "ショートカット設定の {} 行目は key=value 形式にしてください。", "快捷键设置第 {} 行必须为 key=value 格式。";
                    line_index + 1
                )
            })?;
            let index = KEYS
                .iter()
                .position(|&known| known == key.trim())
                .ok_or_else(|| {
                    trf!("단축키 설정 {}행에 알 수 없는 항목이 있습니다.", "Line {} of the shortcut settings has an unknown item.", "ショートカット設定の {} 行目に不明な項目があります。", "快捷键设置第 {} 行包含未知项目。";
                        line_index + 1
                    )
                })?;
            if values[index].is_some() {
                return Err(
                    trf!("단축키 설정 항목 {}이(가) 중복됩니다.", "The shortcut setting {} appears more than once.", "ショートカット設定の項目 {} が重複しています。", "快捷键设置项目 {} 重复。";
                        KEYS[index]
                    ),
                );
            }
            values[index] =
                Some(parse_hotkey(value.trim()).map_err(|error| {
                    trf!("{} 단축키 설정이 올바르지 않습니다. {error}", "The shortcut setting for {} isn't valid. {error}", "「{}」のショートカット設定が正しくありません。{error}", "“{}”的快捷键设置无效。{error}";
                        labels()[index]
                    )
                })?);
        }
        let mut shortcuts = Self([0; 8]);
        for (index, value) in values.into_iter().enumerate() {
            shortcuts.0[index] = value.ok_or_else(|| {
                trf!("단축키 설정에 필수 항목 {}이(가) 없습니다.", "The shortcut settings are missing {}.", "ショートカット設定に必須項目 {} がありません。", "快捷键设置缺少必需项目 {}。";
                    KEYS[index]
                )
            })?;
        }
        shortcuts.validate()?;
        Ok(shortcuts)
    }

    fn serialize(&self) -> String {
        let mut contents = String::from("# Picagil 단축키 (None은 미등록)\n");
        for (key, &hotkey) in KEYS.iter().zip(&self.0) {
            contents.push_str(&format!("{key}={}\n", format_hotkey(hotkey)));
        }
        contents
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let parent = path.parent().ok_or(tr!(
            "단축키 설정 파일 경로가 올바르지 않습니다.",
            "The shortcut settings path isn't valid.",
            "ショートカット設定ファイルのパスが正しくありません。",
            "快捷键设置文件路径无效。"
        ))?;
        fs::create_dir_all(parent).map_err(|error| {
            trf!(
                "단축키 설정 폴더를 만들 수 없습니다. {error}",
                "Couldn't create the shortcut settings folder. {error}",
                "ショートカット設定フォルダーを作成できません。{error}",
                "无法创建快捷键设置文件夹。{error}"
            )
        })?;
        let temporary =
            parent.join(format!(".shortcuts-{}.tmp", unique_suffix()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| {
                trf!("단축키 임시 설정 파일을 만들 수 없습니다. {error}", "Couldn't create a temporary shortcut settings file. {error}", "ショートカット設定の一時ファイルを作成できません。{error}", "无法创建快捷键设置临时文件。{error}")
            })?;
        let result = (|| {
            file.write_all(self.serialize().as_bytes())?;
            file.sync_all()?;
            drop(file);
            // 같은 폴더의 완성된 파일로 교체하여 기존 설정의 부분 덮어쓰기를 방지한다.
            fs::rename(&temporary, path)
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&temporary);
            return Err(trf!(
                "단축키 설정 파일을 저장할 수 없습니다. {error}",
                "Couldn't save the shortcut settings file. {error}",
                "ショートカット設定ファイルを保存できません。{error}",
                "无法保存快捷键设置文件。{error}"
            ));
        }
        Ok(())
    }
}

pub(crate) fn settings_path(file: &str) -> Result<PathBuf, String> {
    unsafe {
        let allocated =
            SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)
                .map_err(|error| {
                    trf!(
                        "사용자 설정 폴더를 찾을 수 없습니다. {error}",
                        "Couldn't find the user settings folder. {error}",
                        "ユーザー設定フォルダーが見つかりません。{error}",
                        "找不到用户设置文件夹。{error}"
                    )
                })?;
        let path = PathBuf::from(OsString::from_wide(allocated.as_wide()));
        CoTaskMemFree(Some(allocated.0.cast()));
        Ok(path.join("Picagil").join(file))
    }
}

pub(crate) fn allowed_key(key: u16) -> bool {
    (0x30..=0x39).contains(&key)
        || (0x41..=0x5a).contains(&key)
        || (0x70..=0x7b).contains(&key)
}

fn parse_hotkey(value: &str) -> Result<u16, String> {
    if value.eq_ignore_ascii_case("None") {
        return Ok(0);
    }
    let parts: Vec<_> = value.split('+').map(str::trim).collect();
    let mut modifiers = 0;
    for part in &parts[..parts.len() - 1] {
        let modifier =
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => CONTROL,
                "shift" => SHIFT,
                "alt" => ALT,
                _ => return Err(tr!(
                    "수정 키는 Ctrl, Shift, Alt만 허용됩니다.",
                    "Only Ctrl, Shift and Alt are allowed as modifier keys.",
                    "修飾キーは Ctrl、Shift、Alt のみ使用できます。",
                    "修饰键只允许 Ctrl、Shift、Alt。"
                )
                .into()),
            };
        if modifiers & modifier != 0 {
            return Err(tr!(
                "같은 수정 키를 두 번 지정할 수 없습니다.",
                "The same modifier key can't be used twice.",
                "同じ修飾キーを 2 回指定できません。",
                "不能重复指定同一修饰键。"
            )
            .into());
        }
        modifiers |= modifier;
    }
    let name = parts.last().unwrap().to_ascii_uppercase();
    let key = if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        u16::from(name.as_bytes()[0])
    } else if let Some(function) = name.strip_prefix('F') {
        match function.parse::<u16>() {
            Ok(number @ 1..=12) if function == number.to_string() => {
                0x6f + number
            }
            _ => {
                return Err(tr!(
                    "기능 키는 F1–F12만 허용됩니다.",
                    "Only F1–F12 are allowed as function keys.",
                    "ファンクションキーは F1–F12 のみ使用できます。",
                    "功能键只允许 F1–F12。"
                )
                .into());
            }
        }
    } else {
        return Err(tr!(
            "키는 A–Z, 0–9, F1–F12 또는 미등록을 뜻하는 None이어야 합니다.",
            "The key must be A–Z, 0–9, F1–F12, or None for no shortcut.",
            "キーは A–Z、0–9、F1–F12、または未登録を表す None にしてください。",
            "按键必须为 A–Z、0–9、F1–F12，或表示未设置的 None。"
        )
        .into());
    };
    Ok(modifiers | key)
}

pub(crate) fn format_hotkey(hotkey: u16) -> String {
    if hotkey == 0 {
        return "None".into();
    }
    let mut text = String::new();
    for (modifier, name) in
        [(CONTROL, "Ctrl+"), (SHIFT, "Shift+"), (ALT, "Alt+")]
    {
        if hotkey & modifier != 0 {
            text.push_str(name);
        }
    }
    let key = hotkey & 0xff;
    if (0x70..=0x7b).contains(&key) {
        text.push_str(&format!("F{}", key - 0x6f));
    } else {
        text.push(char::from(key as u8));
    }
    text
}

fn unique_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_with_all_required_keys() {
        let shortcuts = Shortcuts::default();
        assert_eq!(shortcuts.0, [0x0252, 0x0152, 0x0154, 0x0145, 0, 0, 0, 0]);
        assert_eq!(shortcuts.validate(), Ok(()));
        assert_eq!(Shortcuts::parse(&shortcuts.serialize()), Ok(shortcuts));
        assert!(shortcuts.serialize().contains("region=Ctrl+R\n"));
    }

    #[test]
    fn key_names_round_trip_in_every_modifier_combination() {
        for key in (0x30..=0x39).chain(0x41..=0x5a).chain(0x70..=0x7b) {
            for modifiers in 0..=7 {
                let hotkey = key | (modifiers << 8);
                assert_eq!(parse_hotkey(&format_hotkey(hotkey)), Ok(hotkey));
            }
        }
        assert_eq!(parse_hotkey(" ctrl + shift + alt + f12 "), Ok(0x077b));
        assert_eq!(parse_hotkey("none"), Ok(0));
    }

    #[test]
    fn rejects_reserved_duplicate_and_invalid_hotkeys() {
        for text in [
            "S",
            "T",
            "Ctrl+0",
            "Ctrl+Z",
            "Ctrl+Y",
            "Ctrl+A",
            "Ctrl+B",
            "Ctrl+I",
            "Ctrl+U",
            "Ctrl+Shift+Z",
            "Alt+F4",
        ] {
            let mut shortcuts = Shortcuts([0; 8]);
            shortcuts.0[0] = parse_hotkey(text).unwrap();
            assert!(
                shortcuts.validate().unwrap_err().contains("고정 단축키"),
                "{text}"
            );
        }
        let mut shortcuts = Shortcuts::default();
        shortcuts.0[4] = shortcuts.0[0];
        assert!(shortcuts.validate().unwrap_err().contains("중복"));
        for invalid in [0x0800, 0x0841, 0x0100, 0x20, 0x7c] {
            shortcuts.0[4] = invalid;
            assert!(shortcuts.validate().is_err());
        }
        shortcuts.0[4] = ALT | u16::from(b'S');
        assert_eq!(shortcuts.validate(), Ok(()));
    }

    #[test]
    fn rejects_malformed_values_and_incomplete_files() {
        for invalid in [
            "",
            "0x0252",
            "Ctrl",
            "Ctrl+",
            "Ctrl+Ctrl+R",
            "Win+R",
            "F0",
            "F13",
            "F01",
            "Ctrl+None",
            "Ctrl++R",
            "Space",
            "한",
        ] {
            assert!(parse_hotkey(invalid).is_err(), "{invalid}");
        }
        let contents = Shortcuts::default().serialize();
        for invalid in [
            contents.replace("region=Ctrl+R\n", ""),
            format!("{contents}region=Alt+R\n"),
            format!("{contents}unknown=R\n"),
            format!("{contents}invalid line\n"),
            contents.replace("region=Ctrl+R", "region=Ctrl+Z"),
            contents.replace("region=Ctrl+R", "region=Shift+R"),
        ] {
            assert!(Shortcuts::parse(&invalid).is_err());
        }
        assert_eq!(
            Shortcuts::parse(&format!("\u{feff}; 주석\r\n{contents}")),
            Ok(Shortcuts::default())
        );
    }

    struct TemporaryDirectory(PathBuf);

    impl TemporaryDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("picagil-shortcuts-test-{}", unique_suffix()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TemporaryDirectory {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn temporary_settings_load_save_replace_and_reject_corruption() {
        let directory = TemporaryDirectory::new();
        let path = directory.0.join("Picagil").join("shortcuts.ini");
        assert_eq!(Shortcuts::load_from(&path), Ok(Shortcuts::default()));
        let mut shortcuts = Shortcuts::default();
        shortcuts.save_to(&path).unwrap();
        assert_eq!(Shortcuts::load_from(&path), Ok(shortcuts));
        shortcuts.0[4] = parse_hotkey("Ctrl+Shift+Alt+F12").unwrap();
        shortcuts.save_to(&path).unwrap();
        assert_eq!(Shortcuts::load_from(&path), Ok(shortcuts));
        let previous = fs::read(&path).unwrap();
        shortcuts.0[4] = shortcuts.0[0];
        assert!(shortcuts.save_to(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        fs::write(&path, "region=invalid\n").unwrap();
        assert!(Shortcuts::load_from(&path).is_err());
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(Shortcuts::load_from(&path).is_err());
    }

    #[test]
    fn failed_replacement_preserves_destination_and_cleans_temporary_file() {
        let directory = TemporaryDirectory::new();
        let path = directory.0.join("shortcuts.ini");
        fs::create_dir(&path).unwrap();
        assert!(Shortcuts::default().save_to(&path).is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    }
}
