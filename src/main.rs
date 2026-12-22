#![windows_subsystem = "windows"]

mod assoc;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs};

use percent_encoding::percent_decode_str;
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::{IconExtWindows, WindowExtWindows};
use tao::window::{Icon, Theme, Window, WindowBuilder};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use wry::{DragDropEvent, WebViewBuilder};
use wry::http::{Response, header::CONTENT_TYPE};

const TEMPLATE: &str = include_str!("../assets/index.html");
const BOM: &[u8] = b"\xEF\xBB\xBF";

enum PendingAction {
    Quit,
    Reload,
    OpenDialog,
    OpenPath(PathBuf),
}

enum Ev {
    Eval(String),
    Title(String),
    Show,
    Theme(bool),
    /// Есть несохранённые правки: спросить пользователя (диалог показывается из цикла окна, не из IPC).
    Confirm { action: PendingAction, text: String },
    DoReload,
    DoOpenDialog,
    DoOpenPath(PathBuf),
    DropFile(PathBuf),
    Error(String),
    Exit,
}

/// Кодировка файла на диске: сохраняем в той же, в какой открыли.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Enc {
    Utf8 { bom: bool },
    /// SSMS при «Сценарий → в файл» часто пишет UTF-16 с BOM.
    Utf16 { le: bool },
    /// Не UTF-8: старые .sql в кодировке Windows. Показываем верно, но только для чтения.
    Cp1251,
}

/// Байты файла -> текст и кодировка.
fn decode(bytes: &[u8]) -> (String, Enc) {
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return (utf16(rest, true), Enc::Utf16 { le: true });
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return (utf16(rest, false), Enc::Utf16 { le: false });
    }
    let bom = bytes.starts_with(BOM);
    let body = if bom { &bytes[3..] } else { bytes };
    match std::str::from_utf8(body) {
        Ok(s) => (s.to_string(), Enc::Utf8 { bom }),
        Err(_) => (body.iter().map(|&b| cp1251(b)).collect(), Enc::Cp1251),
    }
}

fn utf16(b: &[u8], le: bool) -> String {
    let units = b.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
    char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

fn cp1251(b: u8) -> char {
    const HI: [u16; 64] = [
        0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039, 0x040A, 0x040C, 0x040B, 0x040F,
        0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0xFFFD, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F,
        0x00A0, 0x040E, 0x045E, 0x0408, 0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x0407,
        0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB, 0x0458, 0x0405, 0x0455, 0x0457,
    ];
    match b {
        0..=0x7F => b as char,
        0x80..=0xBF => char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('\u{FFFD}'),
        _ => char::from_u32(0x0410 + (b - 0xC0) as u32).unwrap_or('\u{FFFD}'),
    }
}

/// Состояние открытого файла. Текст хранится с переводами строк `\n`.
struct State {
    path: PathBuf,
    saved: String,
    enc: Enc,
    crlf: bool,
    ro: bool,
    sql: bool,
}

struct Loaded {
    path: PathBuf,
    base: PathBuf,
    name: String,
    text: String,
    body: String,
    enc: Enc,
    crlf: bool,
    ro: bool,
    sql: bool,
    width: String,
}

fn load_file(path: PathBuf) -> std::io::Result<Loaded> {
    let bytes = fs::read(&path)?;
    // Не UTF-8 — читаем как Windows-1251 и не даём сохранять, чтобы не испортить символы.
    let (mut text, enc) = decode(&bytes);
    let ro = enc == Enc::Cp1251;
    let sql = is_sql(&path);
    let crlf = text.contains("\r\n");
    if text.contains('\r') {
        text = text.replace("\r\n", "\n").replace('\r', "\n");
    }
    let base = path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let body = if sql { sql_view(&text) } else { render(&text) };
    let width = assoc::width(sql).unwrap_or_else(|| if sql { "full".into() } else { "wide".into() });
    Ok(Loaded { path, base, name, text, body, enc, crlf, ro, sql, width })
}

fn pick_file(dir: Option<&Path>) -> Option<PathBuf> {
    let mut d = FileDialog::new()
        .add_filter("Markdown и SQL", &["md", "markdown", "mdown", "txt", "sql"])
        .add_filter("SQL", &["sql"])
        .add_filter("Все файлы", &["*"]);
    if let Some(p) = dir {
        if p.is_dir() {
            d = d.set_directory(p);
        }
    }
    d.pick_file()
}

impl State {
    fn save(&mut self, text: &str) -> std::io::Result<()> {
        let text_nl: Cow<str> = if self.crlf { Cow::Owned(text.replace('\n', "\r\n")) } else { Cow::Borrowed(text) };
        let mut out: Vec<u8> = Vec::with_capacity(text_nl.len() * 2 + 8);
        match self.enc {
            Enc::Utf8 { bom } => {
                if bom {
                    out.extend_from_slice(BOM);
                }
                out.extend_from_slice(text_nl.as_bytes());
            }
            Enc::Utf16 { le } => {
                for u in std::iter::once(0xFEFF).chain(text_nl.encode_utf16()) {
                    out.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
                }
            }
            Enc::Cp1251 => return Err(std::io::Error::other("файл открыт только для чтения")),
        }
        fs::write(&self.path, out)?;
        self.saved = text.to_string();
        Ok(())
    }
}

fn is_sql(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("sql"))
}

fn msg(level: MessageLevel, text: &str) {
    MessageDialog::new()
        .set_title("mdLister")
        .set_description(text)
        .set_level(level)
        .set_buttons(MessageButtons::Ok)
        .show();
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn render(md: &str) -> String {
    let mut o = comrak::Options::default();
    o.extension.table = true;
    o.extension.strikethrough = true;
    o.extension.tasklist = true;
    o.extension.autolink = true;
    o.extension.footnotes = true;
    o.extension.header_id_prefix = Some(String::new());
    o.render.r#unsafe = true; // README часто содержит <img>, <details>; скрипты, фреймы и сеть режет CSP
    comrak::markdown_to_html(md, &o)
}

/// .sql целиком: подсветку и разметку опасных мест делает страница (как для блоков ```sql в Markdown).
fn sql_view(text: &str) -> String {
    format!("<pre class=\"sqlfile\"><code class=\"language-sql\">{}</code></pre>", html_escape(text))
}

fn nonce() -> String {
    let s = RandomState::new();
    let mut a = s.build_hasher();
    a.write_u8(1);
    let mut b = s.build_hasher();
    b.write_u8(2);
    format!("{:016x}{:016x}", a.finish(), b.finish())
}

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("ogg") => "audio/ogg",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Ссылка из документа: веб/почта — в браузер, относительная — открыть файл системой.
fn open_link(url: &str, base: &Path) {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://md.localhost/") || lower.starts_with("md://localhost/") {
        let rest = url.splitn(4, '/').nth(3).unwrap_or("");
        let rest = rest.split(['?', '#']).next().unwrap_or("");
        let rel = percent_decode_str(rest).decode_utf8_lossy().to_string();
        if safe_rel(&rel) {
            let full = base.join(&rel);
            if full.is_file() {
                let _ = open::that(full);
            }
        }
    } else if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        let _ = open::that(url);
    }
}

/// Только вложенные пути: без `..`, дисков и абсолютных.
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Предложить mdLister для открытия файлов этого типа (.md или .sql — спрашиваем про каждый отдельно).
fn offer_association(sql: bool) {
    if assoc::is_default(sql) || assoc::no_ask(sql) {
        return;
    }
    let ext = if sql { ".sql" } else { ".md" };
    let r = MessageDialog::new()
        .set_title("mdLister")
        .set_description(format!(
            "Сделать mdLister программой для открытия {ext} файлов?\n\n\
             Да — откроется страница настроек Windows, там нужно выбрать mdLister для {ext}.\n\
             Нет — больше не спрашивать (вернуть вопрос: mdlister.exe --associate)."
        ))
        .set_level(MessageLevel::Info)
        .set_buttons(MessageButtons::YesNo)
        .show();
    if r == MessageDialogResult::Yes {
        associate();
    } else {
        assoc::set_no_ask(sql, true);
    }
}

fn associate() {
    match assoc::register() {
        Ok(()) => assoc::open_settings(),
        Err(e) => msg(MessageLevel::Error, &format!("Не удалось записать ассоциацию в реестр:\n{e}")),
    }
}

/// DWM скрывает окно на экране, но Windows уже может развернуть его и передать
/// WebView2 окончательный размер. Обычный set_visible(false) откладывает разворот.
fn cloak(window: &Window, hidden: bool) -> bool {
    let value = i32::from(hidden);
    // SAFETY: HWND принадлежит живому окну, DWMWA_CLOAK принимает указатель на BOOL.
    unsafe {
        DwmSetWindowAttribute(
            window.hwnd() as _,
            DWMWA_CLOAK as u32,
            std::ptr::from_ref(&value).cast(),
            size_of_val(&value) as u32,
        ) >= 0
    }
}

fn main() {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    if let Some(first) = args.first() {
        if first == "--associate" {
            assoc::set_no_ask(false, false);
            assoc::set_no_ask(true, false);
            associate();
            return;
        }
        if first == "--unregister" {
            assoc::unregister();
            msg(MessageLevel::Info, "Ассоциация mdLister удалена из реестра.");
            return;
        }
    }

    let path = match args.first() {
        Some(p) => PathBuf::from(p),
        None => match pick_file(None) {
            Some(p) => p,
            None => return,
        },
    };

    let loaded = match load_file(path.clone()) {
        Ok(l) => l,
        Err(e) => {
            msg(MessageLevel::Error, &format!("Не удалось открыть файл:\n{}\n\n{e}", path.display()));
            return;
        }
    };
    offer_association(loaded.sql);

    // Страница собирается один раз; пользовательский текст подставляется последним (без повторных замен).
    let nonce = nonce();
    let saved_theme = assoc::theme();
    let (head, rest) = TEMPLATE.split_once("{{BODY}}").expect("template: BODY");
    let (mid, tail) = rest.split_once("{{RAW}}").expect("template: RAW");
    let fill = |s: &str| {
        s.replace("{{NAME}}", &html_escape(&loaded.name))
            .replace("{{RO}}", if loaded.ro { "1" } else { "0" })
            .replace("{{KIND}}", if loaded.sql { "sql" } else { "md" })
            .replace("{{NONCE}}", &nonce)
            .replace("{{THEME}}", saved_theme.as_deref().unwrap_or(""))
            .replace("{{WIDTH}}", &loaded.width)
    };
    let index = Rc::new(format!(
        "{}{}{}{}{}",
        fill(head),
        loaded.body,
        fill(mid),
        html_escape(&loaded.text),
        fill(tail)
    ));
    let csp = format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; \
         img-src 'self' https: data: blob:; media-src 'self' https:; font-src data:; \
         base-uri 'none'; form-action 'none'"
    );

    let shared_base = Arc::new(Mutex::new(loaded.base));
    let state = Rc::new(RefCell::new(State {
        path: loaded.path,
        saved: loaded.text,
        enc: loaded.enc,
        crlf: loaded.crlf,
        ro: loaded.ro,
        sql: loaded.sql,
    }));
    let pending_drop: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));

    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let pref_theme = match saved_theme.as_deref() {
        Some("dark") => Some(Theme::Dark),
        Some("light") => Some(Theme::Light),
        _ => None,
    };
    let window = WindowBuilder::new()
        .with_title(format!("{} — mdLister", loaded.name))
        .with_inner_size(LogicalSize::new(960.0, 820.0)) // размер при выходе из развёрнутого режима
        .with_maximized(true)
        .with_visible(false)
        .with_theme(pref_theme)
        .with_window_icon(Icon::from_resource(1, None).ok()) // иконка из ресурсов exe (app.rc)
        .build(&event_loop)
        .expect("window");
    let dark = match saved_theme.as_deref() {
        Some("dark") => true,
        Some(_) => false,
        None => window.theme() == Theme::Dark,
    };
    let bg = if dark { (24, 24, 27, 255) } else { (255, 255, 255, 255) };
    window.set_background_color(Some(bg));
    let cloaked = cloak(&window, true);
    if cloaked {
        window.set_visible(true);
    }

    let index_bytes: Vec<u8> = index.as_bytes().to_vec();
    let proto_base = shared_base.clone();
    let ipc_state = state.clone();
    let ipc_proxy = proxy.clone();
    let ipc_drop = pending_drop.clone();
    let title_proxy = proxy.clone();
    let drag_proxy = proxy.clone();
    let link_base = shared_base.clone();

    // По умолчанию WebView2 держит профиль (кэш, cookies и т. п.) рядом с exe — в target,
    // а у пользователя рядом со скачанным mdlister.exe. Выносим профиль в данные пользователя:
    // оттуда WebView2 может писать, даже если exe лежит в папке только для чтения.
    let data_dir = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("mdLister")
        .join("WebView2");
    let mut web_context = wry::WebContext::new(Some(data_dir));
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_background_color(bg)
        .with_devtools(false)
        .with_custom_protocol("md".into(), move |_id, req| {
            let p = req.uri().path();
            if p == "/" || p.is_empty() {
                return Response::builder()
                    .header(CONTENT_TYPE, "text/html; charset=utf-8")
                    .header("Content-Security-Policy", csp.as_str())
                    .body(Cow::Owned(index_bytes.clone()))
                    .unwrap();
            }
            let rel = percent_decode_str(p.trim_start_matches('/')).decode_utf8_lossy().to_string();
            let found = if safe_rel(&rel) {
                let base = proto_base.lock().unwrap().clone();
                let full = base.join(&rel);
                fs::read(&full).ok().map(|b| (b, mime(&full)))
            } else {
                None
            };
            match found {
                Some((b, m)) => Response::builder().header(CONTENT_TYPE, m).body(Cow::Owned(b)).unwrap(),
                None => Response::builder().status(404).body(Cow::Borrowed(&b""[..])).unwrap(),
            }
        })
        .with_drag_drop_handler(move |ev| {
            match ev {
                DragDropEvent::Enter { paths, .. } => {
                    if paths.iter().any(|p| p.is_file()) {
                        let _ = drag_proxy.send_event(Ev::Eval("window.setDragOver && window.setDragOver(true)".into()));
                    }
                }
                DragDropEvent::Leave => {
                    let _ = drag_proxy.send_event(Ev::Eval("window.setDragOver && window.setDragOver(false)".into()));
                }
                DragDropEvent::Drop { paths, .. } => {
                    let _ = drag_proxy.send_event(Ev::Eval("window.setDragOver && window.setDragOver(false)".into()));
                    if let Some(p) = paths.into_iter().find(|p| p.is_file()) {
                        let _ = drag_proxy.send_event(Ev::DropFile(p));
                    }
                }
                _ => {}
            }
            true
        })
        .with_navigation_handler(|url| {
            let u = url.to_ascii_lowercase();
            u.starts_with("http://md.localhost/") || u.starts_with("md://localhost/")
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_document_title_changed_handler(move |t| {
            let _ = title_proxy.send_event(Ev::Title(t));
        })
        .with_ipc_handler(move |req| {
            let body: &str = req.body();
            let (cmd, rest) = body.split_once('\n').unwrap_or((body, ""));
            let is_dirty = |text: &str| {
                let s = ipc_state.borrow();
                !s.ro && s.saved != text
            };
            match cmd {
                "render" => {
                    let js = format!("window.setView({})", serde_json::to_string(&render(rest)).unwrap());
                    let _ = ipc_proxy.send_event(Ev::Eval(js));
                }
                "save" => {
                    let r = ipc_state.borrow_mut().save(rest);
                    match r {
                        Ok(()) => {
                            let _ = ipc_proxy.send_event(Ev::Eval("window.onSaved(true)".into()));
                        }
                        Err(e) => {
                            let _ = ipc_proxy.send_event(Ev::Error(format!("Не удалось сохранить файл:\n{e}")));
                            let _ = ipc_proxy.send_event(Ev::Eval("window.onSaved(false)".into()));
                        }
                    }
                }
                "quit" => {
                    let ev = if is_dirty(rest) {
                        Ev::Confirm { action: PendingAction::Quit, text: rest.to_string() }
                    } else {
                        Ev::Exit
                    };
                    let _ = ipc_proxy.send_event(ev);
                }
                "reload" => {
                    let ev = if is_dirty(rest) {
                        Ev::Confirm { action: PendingAction::Reload, text: rest.to_string() }
                    } else {
                        Ev::DoReload
                    };
                    let _ = ipc_proxy.send_event(ev);
                }
                "open_file" => {
                    let ev = if is_dirty(rest) {
                        Ev::Confirm { action: PendingAction::OpenDialog, text: rest.to_string() }
                    } else {
                        Ev::DoOpenDialog
                    };
                    let _ = ipc_proxy.send_event(ev);
                }
                "drop_ready" => {
                    if let Some(p) = ipc_drop.borrow_mut().take() {
                        let ev = if is_dirty(rest) {
                            Ev::Confirm { action: PendingAction::OpenPath(p), text: rest.to_string() }
                        } else {
                            Ev::DoOpenPath(p)
                        };
                        let _ = ipc_proxy.send_event(ev);
                    }
                }
                "ready" => {
                    let _ = ipc_proxy.send_event(Ev::Show);
                }
                "theme" => {
                    assoc::set_theme(rest);
                    if rest == "light" || rest == "dark" {
                        let _ = ipc_proxy.send_event(Ev::Theme(rest == "dark"));
                    }
                }
                "width" => {
                    let sql = ipc_state.borrow().sql;
                    assoc::set_width(sql, rest);
                }
                "open" => {
                    let base = link_base.lock().unwrap().clone();
                    open_link(rest, &base);
                }
                _ => {}
            }
        })
        .with_url("md://localhost/")
        .build(&window)
        .expect("webview");

    let open_path = move |p: PathBuf, reloaded: bool, wv: &wry::WebView, st_ref: &Rc<RefCell<State>>, sb: &Arc<Mutex<PathBuf>>| {
        match load_file(p.clone()) {
            Ok(ld) => {
                if !reloaded {
                    offer_association(ld.sql);
                }
                *sb.lock().unwrap() = ld.base;
                {
                    let mut st = st_ref.borrow_mut();
                    st.path = ld.path;
                    st.saved = ld.text.clone();
                    st.enc = ld.enc;
                    st.crlf = ld.crlf;
                    st.ro = ld.ro;
                    st.sql = ld.sql;
                }
                let payload = serde_json::json!({
                    "name": ld.name,
                    "kind": if ld.sql { "sql" } else { "md" },
                    "ro": ld.ro,
                    "width": ld.width,
                    "body": ld.body,
                    "raw": ld.text,
                    "reloaded": reloaded,
                });
                let js = format!("window.onFileLoaded && window.onFileLoaded({payload})");
                let _ = wv.evaluate_script(&js);
            }
            Err(e) => msg(MessageLevel::Error, &format!("Не удалось открыть файл:\n{}\n\n{e}", p.display())),
        }
    };

    // Страховка на случай сбоя скрипта или отсутствия уведомления об отрисовке.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut shown = false;
    event_loop.run(move |event, _, control_flow| {
        if !shown && (matches!(event, Event::UserEvent(Ev::Show)) || Instant::now() >= deadline) {
            shown = true;
            if cloaked {
                cloak(&window, false);
            } else {
                window.set_visible(true);
            }
            window.set_focus();
            let _ = webview.focus();
        }
        *control_flow = if shown { ControlFlow::Wait } else { ControlFlow::WaitUntil(deadline) };
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // Текст знает страница: она ответит командой quit с актуальным содержимым.
                let _ = webview.evaluate_script("window.__quit && window.__quit()");
            }
            Event::UserEvent(Ev::Eval(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::UserEvent(Ev::Title(t)) => window.set_title(&t),
            Event::UserEvent(Ev::Theme(is_dark)) => {
                let c = if is_dark { (24, 24, 27, 255) } else { (255, 255, 255, 255) };
                window.set_theme(Some(if is_dark { Theme::Dark } else { Theme::Light }));
                window.set_background_color(Some(c));
                let _ = webview.set_background_color(c);
            }
            Event::UserEvent(Ev::Error(text)) => msg(MessageLevel::Error, &text),
            Event::UserEvent(Ev::DropFile(p)) => {
                *pending_drop.borrow_mut() = Some(p);
                let _ = webview.evaluate_script("window.__checkDrop && window.__checkDrop()");
            }
            Event::UserEvent(Ev::DoReload) => {
                let p = state.borrow().path.clone();
                open_path(p, true, &webview, &state, &shared_base);
            }
            Event::UserEvent(Ev::DoOpenDialog) => {
                let dir = shared_base.lock().unwrap().clone();
                if let Some(p) = pick_file(Some(&dir)) {
                    open_path(p, false, &webview, &state, &shared_base);
                }
            }
            Event::UserEvent(Ev::DoOpenPath(p)) => {
                open_path(p, false, &webview, &state, &shared_base);
            }
            Event::UserEvent(Ev::Confirm { action, text }) => match action {
                PendingAction::Reload => {
                    let r = MessageDialog::new()
                        .set_title("mdLister")
                        .set_description("Есть несохранённые изменения.\n\nПерезагрузить файл с диска и потерять правки?")
                        .set_level(MessageLevel::Warning)
                        .set_buttons(MessageButtons::YesNo)
                        .show();
                    if r == MessageDialogResult::Yes {
                        let p = state.borrow().path.clone();
                        open_path(p, true, &webview, &state, &shared_base);
                    }
                }
                PendingAction::Quit => {
                    let r = MessageDialog::new()
                        .set_title("mdLister")
                        .set_description(
                            "Есть несохранённые изменения.\n\n\
                             Да — сохранить и выйти\nНет — выйти без сохранения\nОтмена — остаться",
                        )
                        .set_level(MessageLevel::Warning)
                        .set_buttons(MessageButtons::YesNoCancel)
                        .show();
                    match r {
                        MessageDialogResult::Yes => match state.borrow_mut().save(&text) {
                            Ok(()) => *control_flow = ControlFlow::Exit,
                            Err(e) => msg(MessageLevel::Error, &format!("Не удалось сохранить файл:\n{e}")),
                        },
                        MessageDialogResult::No => *control_flow = ControlFlow::Exit,
                        _ => {}
                    }
                }
                PendingAction::OpenDialog | PendingAction::OpenPath(_) => {
                    let r = MessageDialog::new()
                        .set_title("mdLister")
                        .set_description(
                            "Есть несохранённые изменения.\n\n\
                             Да — сохранить и открыть другой файл\nНет — открыть без сохранения\nОтмена — остаться",
                        )
                        .set_level(MessageLevel::Warning)
                        .set_buttons(MessageButtons::YesNoCancel)
                        .show();
                    let proceed = match r {
                        MessageDialogResult::Yes => match state.borrow_mut().save(&text) {
                            Ok(()) => {
                                let _ = webview.evaluate_script("window.onSaved && window.onSaved(true)");
                                true
                            }
                            Err(e) => {
                                msg(MessageLevel::Error, &format!("Не удалось сохранить файл:\n{e}"));
                                false
                            }
                        },
                        MessageDialogResult::No => true,
                        _ => false,
                    };
                    if proceed {
                        match action {
                            PendingAction::OpenPath(p) => open_path(p, false, &webview, &state, &shared_base),
                            PendingAction::OpenDialog => {
                                let dir = shared_base.lock().unwrap().clone();
                                if let Some(p) = pick_file(Some(&dir)) {
                                    open_path(p, false, &webview, &state, &shared_base);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            },
            Event::UserEvent(Ev::Exit) => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(initial: &[u8], new_text: &str) -> Vec<u8> {
        let p = env::temp_dir().join(format!("mdlister_test_{}.md", nonce()));
        fs::write(&p, initial).unwrap();
        let (text, enc) = decode(initial);
        let crlf = text.contains("\r\n");
        let mut st = State { path: p.clone(), saved: String::new(), enc, crlf, ro: false, sql: false };
        st.save(new_text).unwrap();
        let out = fs::read(&p).unwrap();
        let _ = fs::remove_file(&p);
        out
    }

    #[test]
    fn keeps_bom_and_crlf() {
        let out = roundtrip(b"\xEF\xBB\xBFa\r\nb\r\n", "a\nb\nc\n");
        assert_eq!(out, b"\xEF\xBB\xBFa\r\nb\r\nc\r\n");
    }

    #[test]
    fn keeps_lf_without_bom() {
        let out = roundtrip(b"a\nb\n", "a\nb\nz\n");
        assert_eq!(out, b"a\nb\nz\n");
    }

    #[test]
    fn keeps_utf16le() {
        let src: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Я\r\n".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        let (t, enc) = decode(&src);
        assert_eq!((t.as_str(), enc), ("Я\r\n", Enc::Utf16 { le: true }));
        let out = roundtrip(&src, "Я\nб\n");
        let want: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Я\r\nб\r\n".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(out, want);
    }

    #[test]
    fn reads_cp1251_readonly() {
        let (t, enc) = decode(b"select '\xCF\xF0\xE8\xE2\xE5\xF2 \xA8\xB8 \xB9'");
        assert_eq!(t, "select 'Привет Ёё №'");
        assert_eq!(enc, Enc::Cp1251);
        let mut st = State { path: env::temp_dir().join("never_written.sql"), saved: String::new(), enc, crlf: false, ro: true, sql: false };
        assert!(st.save("x").is_err());
    }

    #[test]
    fn rel_paths_are_confined() {
        assert!(safe_rel("img/a b.png"));
        assert!(!safe_rel("../x.png"));
        assert!(!safe_rel("C:/Windows/win.ini"));
        assert!(!safe_rel(""));
    }
}
