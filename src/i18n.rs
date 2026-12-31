use std::sync::atomic::{AtomicU8, Ordering};
#[cfg(windows)]
use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lang {
    Ko,
    En,
    Ja,
    Zh,
}

pub const LANGS: [Lang; 4] = [Lang::Ko, Lang::En, Lang::Ja, Lang::Zh];

// 녹화·네트워크 스레드의 오류 문구도 같은 언어를 사용한다.
static CURRENT: AtomicU8 = AtomicU8::new(Lang::Ko as u8);

pub fn current() -> Lang {
    LANGS[CURRENT.load(Ordering::Relaxed) as usize]
}

pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Self::Ko => "ko",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Zh => "zh",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ko => "한국어",
            Self::En => "English",
            Self::Ja => "日本語",
            Self::Zh => "简体中文",
        }
    }

    pub fn font(self) -> &'static str {
        match self {
            Self::Ko => "맑은 고딕",
            Self::En => "Segoe UI",
            Self::Ja => "Yu Gothic UI",
            Self::Zh => "Microsoft YaHei UI",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        LANGS.into_iter().find(|lang| lang.code() == code)
    }

    /// 운영체제의 표시 언어를 따르고 지원하지 않는 언어는 영어로 표시한다.
    #[cfg(windows)]
    pub fn system() -> Self {
        Self::from_langid(unsafe { GetUserDefaultUILanguage() })
    }

    #[cfg(windows)]
    fn from_langid(id: u16) -> Self {
        // 하위 10비트는 지역과 무관한 기본 언어다.
        match id & 0x3ff {
            0x12 => Self::Ko,
            0x11 => Self::Ja,
            0x04 => Self::Zh,
            _ => Self::En,
        }
    }

    #[cfg(not(windows))]
    pub fn system() -> Self {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
            .and_then(|locale| Self::from_code(locale.split(['_', '-', '.', '@']).next()?))
            .unwrap_or(Self::En)
    }
}

/// 한국어, 영어, 일본어, 중국어(간체) 순서의 문구에서 현재 언어를 고른다.
#[macro_export]
macro_rules! tr {
    ($ko:literal, $en:literal, $ja:literal, $zh:literal $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::Ko => $ko,
            $crate::i18n::Lang::En => $en,
            $crate::i18n::Lang::Ja => $ja,
            $crate::i18n::Lang::Zh => $zh,
        }
    };
}

/// `tr!`과 같은 순서의 서식 문자열을 사용하며 인수는 `;` 뒤에 둔다.
#[macro_export]
macro_rules! trf {
    ($ko:literal, $en:literal, $ja:literal, $zh:literal $(,)?) => {
        $crate::trf!($ko, $en, $ja, $zh;)
    };
    ($ko:literal, $en:literal, $ja:literal, $zh:literal; $($arg:tt)*) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::Ko => format!($ko, $($arg)*),
            $crate::i18n::Lang::En => format!($en, $($arg)*),
            $crate::i18n::Lang::Ja => format!($ja, $($arg)*),
            $crate::i18n::Lang::Zh => format!($zh, $($arg)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes_round_trip() {
        #[cfg(windows)]
        for (id, lang) in [
            (0x0412, Lang::Ko),
            (0x0409, Lang::En),
            (0x0411, Lang::Ja),
            (0x0804, Lang::Zh),
            (0x0404, Lang::Zh),
            (0x0407, Lang::En),
        ] {
            assert_eq!(Lang::from_langid(id), lang);
        }
        for lang in LANGS {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("한국어"), None);
    }
}
