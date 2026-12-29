//! Environment commands shared by the main window and unattended builds.
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use smallest_guitar::{
    i18n::Lang,
    portable::{Archive, Home},
};
use std::io;
use std::path::{Path, PathBuf};

pub fn startup(args: &[String]) -> io::Result<bool> {
    let home = Home::current()?;
    let mut mode = None;
    for (i, s) in args.iter().enumerate().skip(1) {
        let command = match s.as_str() {
            "--backup" => Some(Archive::Backup),
            "--package" => Some(Archive::Personal),
            "--package-clean" => Some(Archive::Clean),
            "--restore" => None,
            _ => continue,
        };
        let path = args
            .get(i + 1)
            .filter(|v| !v.starts_with("--") && !v.is_empty())
            .ok_or_else(|| io::Error::other(format!("{s} requires a ZIP path")))?;
        if mode.replace((command, Path::new(path))).is_some() {
            return Err(io::Error::other("Use one ZIP command at a time"));
        }
    }
    if let Some((command, path)) = mode {
        if let Some(kind) = command {
            home.export(path, kind)?;
            println!("Created {}", path.display());
        } else {
            let old = home.restore(path)?;
            println!("Restored. Previous environment: {}", old.display());
        }
        return Ok(true);
    }
    home.prepare(args.iter().any(|s| s == "--portable"))?;
    Ok(false)
}

fn message(text: &str, error: bool) {
    MessageDialog::new()
        .set_title("Smallest Guitar")
        .set_level(if error {
            MessageLevel::Error
        } else {
            MessageLevel::Info
        })
        .set_description(text)
        .show();
}

pub fn choose_restore(lang: Lang) -> Option<PathBuf> {
    let path = FileDialog::new()
        .add_filter("Smallest Guitar backup", &["zip"])
        .pick_file()?;
    let warning = match lang {
        Lang::Ko => {
            "직접 만든 백업만 여세요. ZIP에는 실행되는 플러그인이 들어 있을 수 있습니다.\n앱을 닫고 현재 설정과 플러그인을 자동 백업한 뒤 교체합니다. 계속할까요?"
        }
        Lang::En => {
            "Use your own trusted backups only. Plugins can run code.\nClose the app, back up and replace the current settings and plugins?"
        }
    };
    let answer = MessageDialog::new()
        .set_title("Smallest Guitar")
        .set_level(MessageLevel::Warning)
        .set_buttons(MessageButtons::YesNo)
        .set_description(format!("{warning}\n\n{}", path.display()))
        .show();
    (answer == MessageDialogResult::Yes).then_some(path)
}

pub fn restore(path: &Path, lang: Lang) {
    match Home::current().and_then(|home| home.restore(path)) {
        Ok(old) => {
            let msg = match lang {
                Lang::Ko => "복원했습니다. 앱을 다시 실행하세요.\n이전 환경 백업",
                Lang::En => "Restored. Reopen the app.\nPrevious backup",
            };
            message(&format!("{msg}\n{}", old.display()), false);
        }
        Err(e) => message(
            &format!(
                "{} \n{e}",
                if lang == Lang::Ko {
                    "복원 실패"
                } else {
                    "Restore failed"
                }
            ),
            true,
        ),
    }
}

pub fn export(lang: Lang, kind: Archive, save: impl FnOnce() -> io::Result<()>) {
    let name = if kind == Archive::Backup {
        "Backup"
    } else {
        "Personal"
    };
    let title = match (lang, kind) {
        (Lang::Ko, Archive::Backup) => "개인 환경 백업 · 설정 및 플러그인 포함",
        (Lang::Ko, _) => "개인용 포터블 ZIP · 앱, 악보, 설정 및 플러그인 포함",
        (Lang::En, Archive::Backup) => "Back up settings and plugins",
        _ => "Personal portable ZIP with scores, settings and plugins",
    };
    let Some(path) = FileDialog::new()
        .set_title(title)
        .set_file_name(format!("SmallestGuitar-{name}.zip"))
        .add_filter("ZIP", &["zip"])
        .save_file()
    else {
        return;
    };
    let result = save().and_then(|()| Home::current()?.export(&path, kind));
    match result {
        Ok(()) => message(
            &format!(
                "{}\n{}",
                if lang == Lang::Ko {
                    "저장했습니다."
                } else {
                    "Saved."
                },
                path.display()
            ),
            false,
        ),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => message(
            if lang == Lang::Ko {
                "이미 존재하는 파일입니다. 다른 이름을 선택하세요."
            } else {
                "Choose a new file name."
            },
            true,
        ),
        Err(e) => message(&e.to_string(), true),
    }
}
