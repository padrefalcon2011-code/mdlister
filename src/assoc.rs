//! Регистрация mdLister как обработчика .md/.markdown и .sql (только HKCU, права админа не нужны).
//!
//! Windows 10/11 не даёт программе самой стать «по умолчанию» (защита UserChoice),
//! поэтому мы регистрируемся как возможный обработчик и открываем системную
//! страницу «Приложения по умолчанию», где остаётся выбрать mdLister для .md.

use std::io;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};

const PROG_ID: &str = "mdLister.md";
const APP_NAME: &str = "mdLister";
const EXTS: [&str; 2] = [".md", ".markdown"];
/// .sql — свой ProgID («SQL (mdLister)»); выбрать mdLister для .sql можно там же, в «Приложениях по умолчанию».
const SQL_PROG_ID: &str = "mdLister.sql";
const SQL_EXT: &str = ".sql";

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

/// Назначен ли mdLister программой по умолчанию для .md (sql = false) или .sql (sql = true).
pub fn is_default(sql: bool) -> bool {
    let (ext, id) = if sql { (SQL_EXT, SQL_PROG_ID) } else { (".md", PROG_ID) };
    hkcu()
        .open_subkey_with_flags(
            format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice"),
            KEY_READ,
        )
        .and_then(|k| k.get_value::<String, _>("ProgId"))
        .map(|v| v == id)
        .unwrap_or(false)
}

fn no_ask_name(sql: bool) -> &'static str {
    if sql { "NoAskSql" } else { "NoAsk" }
}

/// Просили ли пользователя «больше не спрашивать» (для .md и .sql — отдельно).
pub fn no_ask(sql: bool) -> bool {
    hkcu()
        .open_subkey_with_flags(r"Software\mdLister", KEY_READ)
        .and_then(|k| k.get_value::<u32, _>(no_ask_name(sql)))
        .map(|v| v != 0)
        .unwrap_or(false)
}

pub fn set_no_ask(sql: bool, v: bool) {
    if let Ok((k, _)) = hkcu().create_subkey(r"Software\mdLister") {
        let _ = k.set_value(no_ask_name(sql), &(v as u32));
    }
}

/// Сохранённая тема: "light" / "dark"; None — следовать системной.
pub fn theme() -> Option<String> {
    hkcu()
        .open_subkey_with_flags(r"Software\mdLister", KEY_READ)
        .and_then(|k| k.get_value::<String, _>("Theme"))
        .ok()
        .filter(|t| t == "light" || t == "dark")
}

pub fn set_theme(t: &str) {
    if t != "light" && t != "dark" {
        return;
    }
    if let Ok((k, _)) = hkcu().create_subkey(r"Software\mdLister") {
        let _ = k.set_value("Theme", &t);
    }
}

fn width_name(sql: bool) -> &'static str {
    if sql { "WidthSql" } else { "Width" }
}

pub fn width(sql: bool) -> Option<String> {
    hkcu()
        .open_subkey_with_flags(r"Software\mdLister", KEY_READ)
        .and_then(|k| k.get_value::<String, _>(width_name(sql)))
        .ok()
        .filter(|w| is_width(w))
}

pub fn set_width(sql: bool, w: &str) {
    if !is_width(w) {
        return;
    }
    if let Ok((k, _)) = hkcu().create_subkey(r"Software\mdLister") {
        let _ = k.set_value(width_name(sql), &w);
    }
}

fn is_width(w: &str) -> bool {
    matches!(w, "narrow" | "wide" | "full")
}

/// Прописать приложение в реестре (идемпотентно).
pub fn register() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy().to_string();
    let exe_name = std::path::Path::new(&exe)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "mdlister.exe".into());
    let cmd = format!("\"{exe}\" \"%1\"");
    let classes = hkcu().create_subkey(r"Software\Classes")?.0;

    // ProgID
    let (prog, _) = classes.create_subkey(PROG_ID)?;
    prog.set_value("", &"Markdown (mdLister)")?;
    prog.create_subkey("DefaultIcon")?.0.set_value("", &format!("\"{exe}\",0"))?;
    prog.create_subkey(r"shell\open\command")?.0.set_value("", &cmd)?;

    let (sprog, _) = classes.create_subkey(SQL_PROG_ID)?;
    sprog.set_value("", &"SQL (mdLister)")?;
    sprog.create_subkey("DefaultIcon")?.0.set_value("", &format!("\"{exe}\",0"))?;
    sprog.create_subkey(r"shell\open\command")?.0.set_value("", &cmd)?;
    classes.create_subkey(format!(r"{SQL_EXT}\OpenWithProgids"))?.0.set_value(SQL_PROG_ID, &"")?;

    // Приложение в списке «Открыть с помощью»
    let (app, _) = classes.create_subkey(format!(r"Applications\{exe_name}"))?;
    app.set_value("FriendlyAppName", &APP_NAME)?;
    app.create_subkey(r"shell\open\command")?.0.set_value("", &cmd)?;

    // Расширения -> наш ProgID среди возможных
    for ext in EXTS {
        let (k, _) = classes.create_subkey(format!(r"{ext}\OpenWithProgids"))?;
        k.set_value(PROG_ID, &"")?;
    }

    // Capabilities: чтобы приложение появилось в «Приложения по умолчанию»
    let (cap, _) = hkcu().create_subkey(r"Software\mdLister\Capabilities")?;
    cap.set_value("ApplicationName", &APP_NAME)?;
    cap.set_value("ApplicationDescription", &"Быстрый просмотр и правка Markdown и SQL")?;
    let (fa, _) = cap.create_subkey("FileAssociations")?;
    for ext in EXTS {
        fa.set_value(ext, &PROG_ID)?;
    }
    fa.set_value(SQL_EXT, &SQL_PROG_ID)?;
    hkcu()
        .create_subkey(r"Software\RegisteredApplications")?
        .0
        .set_value(APP_NAME, &r"Software\mdLister\Capabilities")?;
    Ok(())
}

/// Убрать все следы регистрации.
pub fn unregister() {
    let exe_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_else(|| "mdlister.exe".into());
    let h = hkcu();
    let _ = h.delete_subkey_all(format!(r"Software\Classes\{PROG_ID}"));
    let _ = h.delete_subkey_all(format!(r"Software\Classes\{SQL_PROG_ID}"));
    if let Ok(k) = h.open_subkey_with_flags(format!(r"Software\Classes\{SQL_EXT}\OpenWithProgids"), winreg::enums::KEY_WRITE) {
        let _ = k.delete_value(SQL_PROG_ID);
    }
    let _ = h.delete_subkey_all(format!(r"Software\Classes\Applications\{exe_name}"));
    for ext in EXTS {
        if let Ok(k) = h.open_subkey_with_flags(
            format!(r"Software\Classes\{ext}\OpenWithProgids"),
            winreg::enums::KEY_WRITE,
        ) {
            let _ = k.delete_value(PROG_ID);
        }
    }
    let _ = h.delete_subkey_all(r"Software\mdLister");
    if let Ok(k) = h.open_subkey_with_flags(r"Software\RegisteredApplications", winreg::enums::KEY_WRITE) {
        let _ = k.delete_value(APP_NAME);
    }
}

/// Открыть системную страницу выбора программ по умолчанию.
pub fn open_settings() {
    let _ = open::that("ms-settings:defaultapps?registeredAppUser=mdLister");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_roundtrip_and_validation() {
        let old = theme();
        set_theme("light");
        assert_eq!(theme().as_deref(), Some("light"));
        set_theme("dark");
        assert_eq!(theme().as_deref(), Some("dark"));
        set_theme("garbage"); // мусор не записывается
        assert_eq!(theme().as_deref(), Some("dark"));
        match old {
            Some(t) => set_theme(&t),
            None => {
                if let Ok(k) = hkcu().open_subkey_with_flags(r"Software\mdLister", winreg::enums::KEY_WRITE) {
                    let _ = k.delete_value("Theme");
                }
            }
        }
    }
}
