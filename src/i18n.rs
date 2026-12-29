//! UI language (English / Korean). Note names, scale names and chord
//! symbols stay in letters (C, G Major, V7 ...) in every language.

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Ko,
}

impl Lang {
    pub fn toggle(self) -> Self {
        match self {
            Lang::En => Lang::Ko,
            Lang::Ko => Lang::En,
        }
    }

    fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
        }
    }

    pub fn from_code(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "en" | "english" => Some(Lang::En),
            "ko" | "kr" | "korean" | "한국어" => Some(Lang::Ko),
            _ => None,
        }
    }
}

/// Font files that contain Hangul, tried in order.
pub const KOREAN_FONT_PATHS: &[&str] = &[
    "C:\\Windows\\Fonts\\malgun.ttf",
    "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
    "/usr/share/fonts/nanum/NanumGothic.ttf",
    "/System/Library/Fonts/Supplemental/AppleGothic.ttf",
    "/Library/Fonts/NanumGothic.ttf",
];

fn settings_path() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|p| p.with_file_name("smallest_guitar.cfg"))
}

/// Language from `--lang en|ko`, else the saved setting, else English.
pub fn initial_lang(args: &[String]) -> Lang {
    if let Some(i) = args.iter().position(|a| a == "--lang") {
        if let Some(l) = args.get(i + 1).and_then(|s| Lang::from_code(s)) {
            return l;
        }
    }
    settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("lang=").and_then(Lang::from_code))
        })
        .unwrap_or(Lang::En)
}

pub fn save_lang(lang: Lang) {
    if let Some(p) = settings_path() {
        let _ = std::fs::write(p, format!("lang={}\n", lang.code()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_language_codes() {
        assert_eq!(Lang::from_code("ko"), Some(Lang::Ko));
        assert_eq!(Lang::from_code(" EN\n"), Some(Lang::En));
        assert_eq!(Lang::from_code("fr"), None);
        assert_eq!(Lang::Ko.toggle(), Lang::En);
    }

    #[test]
    fn cli_flag_wins() {
        let args = vec!["x".to_string(), "--lang".to_string(), "ko".to_string()];
        assert_eq!(initial_lang(&args), Lang::Ko);
    }
}
