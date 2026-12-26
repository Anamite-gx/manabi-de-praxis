#![windows_subsystem = "windows"]
//! Manabi De Praxis 1.1.5: the workspace page in its own window, served from inside the program.
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
use std::{
    collections::hash_map::RandomState,
    fs::{self, File, OpenOptions},
    hash::{BuildHasher, Hasher},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Fullscreen, Icon, WindowBuilder},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND, ProcessFailedEventHandler};
use wry::{MemoryUsageLevel, NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

const PAGE: &[u8] = include_bytes!("../assets/index.html");
/// Only the page's own script (matched by its hash) may run.
const CSP: &str = concat!(
    "default-src 'none'; script-src '", include_str!("../assets/script.sha"), "'; ",
    "style-src 'unsafe-inline'; font-src 'self'; img-src 'self' blob: data:; ",
    "media-src 'self' blob:; connect-src 'self'; frame-src https://www.youtube.com; ",
    "object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
);
const SCRIPT: &str = "
const send = m => window.ipc.postMessage(m);
document.addEventListener('fullscreenchange', () => send(document.fullscreenElement ? 'on' : 'off'));
addEventListener('keydown', e => { if (e.key === 'F11') { e.preventDefault(); send('f11'); } });
addEventListener('error', e => send('err:' + e.message + ' (line ' + e.lineno + ')'));
addEventListener('unhandledrejection', e => send('err:promise: ' + e.reason));";

/// Both windows must pass identical arguments to share one profile.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI --autoplay-policy=no-user-gesture-required --process-per-site --disk-cache-size=33554432 --media-cache-size=33554432 --disable-background-networking --js-flags=--max-old-space-size=256";

static LOG: OnceLock<PathBuf> = OnceLock::new();

/// Appends to Logs\crash.log. The file is rotated at 256 KB so it cannot grow without limit.
fn log(text: &str) {
    let Some(path) = LOG.get() else { return };
    if fs::metadata(path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = fs::rename(path, path.with_extension("old.log"));
    }
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let short: String = text.chars().take(600).collect();
        let _ = writeln!(f, "[{secs}] v{} {short}", env!("CARGO_PKG_VERSION"));
    }
}

fn say(text: &str, buttons: MessageButtons) -> bool {
    matches!(MessageDialog::new().set_title("Manabi De Praxis").set_description(text).set_buttons(buttons).show(), MessageDialogResult::Ok)
}

fn token() -> String {
    // RandomState is seeded from the operating system's random source.
    (0..2).map(|_| format!("{:016x}", RandomState::new().build_hasher().finish())).collect()
}

/// A fixed port keeps the same address every launch, so settings and wallpaper are remembered.
fn serve(token: String, info: String) -> std::io::Result<u16> {
    let listener = (47615..47625)
        .find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok())
        .ok_or_else(|| std::io::Error::other("no free port"))?;
    let port = listener.local_addr()?.port();
    let shared = Arc::new((token, info));
    thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let shared = shared.clone();
            let _ = thread::Builder::new().stack_size(128 * 1024).spawn(move || answer(s, port, &shared.0, &shared.1));
        }
    });
    Ok(port)
}

fn answer(mut s: TcpStream, port: u16, token: &str, info: &str) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
    let (mut buf, mut n) = ([0u8; 8192], 0);
    while n < buf.len() && !buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut buf[n..]) { Ok(0) | Err(_) => return, Ok(k) => n += k }
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut parts = req.split(' ');
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let header = |name: &str| req.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
    // Refuse other host names (DNS rebinding) and anyone without this launch's secret.
    let host_ok = header("host") == Some(format!("localhost:{port}").as_str());
    let first = path == format!("/?k={token}");
    let known = first || header("cookie").is_some_and(|c| c.split(';').any(|p| p.trim() == format!("k={token}")));
    let crash;
    let (status, kind, body): (&str, &str, &[u8]) = if method != "GET" || !host_ok || !known {
        ("403 Forbidden", "text/plain", b"")
    } else {
        match path {
            _ if first => ("200 OK", "text/html; charset=utf-8", PAGE),
            "/welcome.mp3" => ("200 OK", "audio/mpeg", include_bytes!("../assets/welcome.mp3")),
            "/serif.ttf" => ("200 OK", "font/ttf", include_bytes!("../assets/serif.ttf")),
            "/sans.ttf" => ("200 OK", "font/ttf", include_bytes!("../assets/sans.ttf")),
            "/miorine1.webp" => ("200 OK", "image/webp", include_bytes!("../assets/miorine1.webp")),
            "/miorine2.webp" => ("200 OK", "image/webp", include_bytes!("../assets/miorine2.webp")),
            "/index.html" => ("200 OK", "application/octet-stream", PAGE),
            "/main.rs" => ("200 OK", "application/octet-stream", include_bytes!("main.rs")),
            "/source.zip" => ("200 OK", "application/zip", include_bytes!("../assets/source.zip")),
            "/info.json" => ("200 OK", "application/json", info.as_bytes()),
            "/crash.log" => {
                crash = LOG.get().and_then(|p| fs::read(p).ok()).unwrap_or_else(|| b"No crashes logged.".to_vec());
                ("200 OK", "application/octet-stream", &crash)
            }
            _ => ("404 Not Found", "text/plain", b""),
        }
    };
    let cookie = if first && host_ok { format!("Set-Cookie: k={token}; HttpOnly; SameSite=Strict; Path=/\r\n") } else { String::new() };
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{cookie}Content-Security-Policy: {CSP}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: strict-origin-when-cross-origin\r\nCross-Origin-Resource-Policy: same-origin\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(body));
}

fn on_system_drive(p: &Path) -> bool {
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_ascii_uppercase();
    let full = p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_ascii_uppercase();
    full.trim_start_matches(r"\\?\").starts_with(&sys)
}

/// The chosen folder is remembered in location.txt beside the exe.
fn data_folder() -> Option<PathBuf> {
    let note = std::env::current_exe().ok()?.parent()?.join("location.txt");
    if let Ok(t) = fs::read_to_string(&note) {
        let p = PathBuf::from(t.trim());
        if p.is_dir() && !on_system_drive(&p) { return Some(p); }
    }
    loop {
        if !say("Choose a folder for the app's files. It must not be on your Windows drive (usually C:).", MessageButtons::OkCancel) { return None; }
        let picked = FileDialog::new().set_title("Folder for Manabi De Praxis files").pick_folder()?;
        if on_system_drive(&picked) { say("That folder is on your Windows drive. Please choose another drive.", MessageButtons::Ok); continue; }
        let folder = picked.join("ManabiData");
        if fs::create_dir_all(&folder).is_err() || fs::write(&note, folder.to_string_lossy().as_bytes()).is_err() {
            say("Couldn't write there. Check that both the app folder and the chosen folder allow saving.", MessageButtons::Ok);
            continue;
        }
        return Some(folder);
    }
}

enum App { Page(String), Failed(i32) }

fn main() {
    let Some(data) = data_folder() else { return };
    let _ = fs::create_dir_all(data.join("Logs"));
    let _ = LOG.set(data.join("Logs").join("crash.log"));
    std::panic::set_hook(Box::new(|info| {
        log(&format!("panic: {info}"));
        say("Manabi De Praxis hit a problem and must close. Details are in Logs\\crash.log in your data folder.", MessageButtons::Ok);
    }));
    // Holding this file open blocks a second copy. Windows releases it even after a crash.
    let Ok(lock) = OpenOptions::new().create(true).write(true).truncate(false).share_mode(0).open(data.join("running.lock")) else {
        say("Manabi De Praxis is already running.", MessageButtons::Ok);
        return;
    };
    if let Err(e) = run(data, lock) {
        log(&format!("start failed: {e}"));
        say(&format!("Couldn't start: {e}\nCheck that the WebView2 Runtime is installed."), MessageButtons::Ok);
    }
}

/// Runs at start-up, before the browser engine holds any files.
fn apply_reset(data: &Path) {
    let flag = data.join("reset.flag");
    if !flag.exists() { return; }
    for _ in 0..20 {
        let _ = fs::remove_dir_all(data.join("Profile"));
        if !data.join("Profile").exists() { break; }
        thread::sleep(Duration::from_millis(250));
    }
    if data.join("Profile").exists() {
        say("Some files are still in use, so the reset is not finished. Close the app and open it again.", MessageButtons::Ok);
        return;
    }
    let _ = fs::remove_file(data.join("Logs").join("crash.log"));
    let _ = fs::remove_file(data.join("Logs").join("crash.old.log"));
    let _ = fs::remove_file(data.join("native.txt"));
    let _ = fs::remove_file(flag);
}

fn signin_site(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("");
    url == "about:blank" || ["youtube.com", "google.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

fn run(data: PathBuf, lock: File) -> Result<(), Box<dyn std::error::Error>> {
    apply_reset(&data);
    let (tmp, downloads) = (data.join("Temp"), data.join("Downloads"));
    fs::create_dir_all(&tmp)?;
    fs::create_dir_all(&downloads)?;
    std::env::set_var("TEMP", &tmp);
    std::env::set_var("TMP", &tmp);
    let secret = token();
    let shown = data.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let port = serve(secret.clone(), format!("{{\"data\":\"{shown}\"}}"))?;
    let origin = format!("http://localhost:{port}");
    let start = format!("{origin}/?k={secret}");

    let events = EventLoopBuilder::<App>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Manabi De Praxis")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(800.0, 560.0))
        .with_window_icon(Icon::from_rgba(include_bytes!("../assets/icon.rgba").to_vec(), 64, 64).ok())
        .with_maximized(true)
        .build(&events)?;

    let (ipc, own, nav, dl) = (events.create_proxy(), format!("{origin}/"), format!("{origin}/"), origin.clone());
    let mut context = WebContext::new(Some(data.join("Profile")));
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(&start)
        .with_initialization_script(SCRIPT)
        .with_devtools(false)
        // SmartScreen stays on: it is not listed among the disabled features.
        .with_additional_browser_args(BROWSER_ARGS)
        .with_ipc_handler(move |msg| {
            if msg.uri().to_string().starts_with(&own) { let _ = ipc.send_event(App::Page(msg.body().clone())); }
        })
        // The window itself can never leave the app; web links open in the normal browser.
        .with_navigation_handler(move |url| url.starts_with(&nav))
        .with_new_window_req_handler(|url, _| {
            if url.starts_with("https://") { let _ = open::that(url); }
            NewWindowResponse::Deny
        })
        .with_download_started_handler(move |url, path| {
            if !url.trim_start_matches("blob:").starts_with(&dl) { return false; }
            let name = path.file_name().map(|n| n.to_owned()).unwrap_or_else(|| "download".into());
            *path = downloads.join(name);
            true
        })
        .build(&window)?;

    let failed = events.create_proxy();
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(a) = args { unsafe { a.ProcessFailedKind(&mut kind)? } }
        let _ = failed.send_event(App::Failed(kind.0));
        Ok(())
    }));
    let mut id = 0i64;
    unsafe { webview.webview().add_ProcessFailed(&handler, &mut id)? };

    let data_dir = data.clone();
    let mut music = None;
    let (mut lock, mut errors, mut reloads) = (Some(lock), 0, Vec::<Instant>::new());
    events.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                if window_id == window.id() {
                    *flow = ControlFlow::Exit;
                } else {
                    music = None;
                }
            }
            // A minimised window reports a zero size: ask WebView2 to give memory back.
            Event::WindowEvent { window_id, event: WindowEvent::Resized(size), .. } if window_id == window.id() => {
                let level = if size.width == 0 { MemoryUsageLevel::Low } else { MemoryUsageLevel::Normal };
                let _ = webview.set_memory_usage_level(level);
            }
            Event::UserEvent(App::Page(m)) => {
                if let Some(e) = m.strip_prefix("err:") {
                    if errors < 20 { errors += 1; log(&format!("page: {e}")); }
                    return;
                }
                if m == "reset" {
                    if fs::write(data_dir.join("reset.flag"), "").is_ok() {
                        lock.take();
                        if let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).spawn(); }
                        *flow = ControlFlow::Exit;
                    }
                    return;
                }
                if m == "ytmusic" {
                    if music.is_some() { return; }
                    let opened = WindowBuilder::new().with_title("YouTube Music").with_inner_size(LogicalSize::new(1100.0, 760.0)).build(target).ok().and_then(|w| {
                        WebViewBuilder::new_with_web_context(&mut context)
                            .with_url("https://music.youtube.com/")
                            .with_devtools(false)
                            .with_additional_browser_args(BROWSER_ARGS)
                            .with_navigation_handler(|u| signin_site(&u))
                            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                            .build(&w)
                            .map_err(|e| log(&format!("music window: {e}")))
                            .ok()
                            .map(|v| (v, w))
                    });
                    music = opened;
                    return;
                }
                let full = match m.as_str() { "on" => true, "off" => false, "f11" => window.fullscreen().is_none(), _ => return };
                window.set_fullscreen(full.then(|| Fullscreen::Borderless(None)));
            }
            Event::UserEvent(App::Failed(kind)) => {
                log(&format!("webview process failed, kind {kind}"));
                // 1: page process exited, 2: page not responding. Other helper processes recover by themselves.
                if kind > 2 { return; }
                reloads.retain(|t| t.elapsed() < Duration::from_secs(60));
                if kind != 0 && reloads.len() < 3 {
                    reloads.push(Instant::now());
                    let _ = webview.load_url(&start);
                } else if say("The display engine stopped. Restart Manabi De Praxis?", MessageButtons::OkCancel) {
                    lock.take();
                    if let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).spawn(); }
                    *flow = ControlFlow::Exit;
                } else {
                    *flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    })
}
