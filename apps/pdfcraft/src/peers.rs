//! PdfCraft windows that take each other's tabs.
//!
//! Each window is a process of its own (`--new-window`), so a tab dragged out of one window and let
//! go over another has to be handed over between processes. Every window keeps two files in a
//! folder only the user can reach: `<pid>.sock`, a Unix domain socket that accepts the same
//! one-line open request a launch hands the running PdfCraft (`single_instance::request`), and
//! `<pid>.json`, where on screen the window is and when it last had focus. A window letting a tab
//! go outside itself reads the others' `.json`, picks the one under the pointer that had focus
//! last (the one most likely in front), and sends it `<file>#page=<n>`; the receiving window opens
//! it as File ▸ Open would and comes to the front. A window that doesn't answer is gone (it
//! crashed): its files are removed. With no window under the pointer, the tab gets a new window.
//!
//! The folder is `$TMPDIR/pdfcraft-windows` on macOS (a folder of the user's own) and
//! `$XDG_RUNTIME_DIR/pdfcraft/windows` on Linux and the BSDs. Windows isn't covered: a tab let go
//! over another window there opens a new window.

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use pdfcraft_ui_egui::OsEventsFn;

/// How long a window waits for another to take a tab.
const TIMEOUT: Duration = Duration::from_secs(3);

/// Where another window is, read from its `.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Left, top, right, bottom of its content area on screen, in points.
    pub rect: [f32; 4],
    /// When it last had focus, in milliseconds since the Unix epoch.
    pub active: u64,
    pub minimized: bool,
}

impl Place {
    fn to_json(&self) -> String {
        serde_json::json!({ "rect": self.rect, "active": self.active, "minimized": self.minimized }).to_string()
    }

    fn from_json(text: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let r = v.get("rect")?.as_array()?;
        let rect: Vec<f32> = r.iter().map(|x| x.as_f64().map(|f| f as f32)).collect::<Option<_>>()?;
        let rect: [f32; 4] = rect.try_into().ok()?;
        Some(Self { rect, active: v.get("active")?.as_u64()?, minimized: v.get("minimized").and_then(serde_json::Value::as_bool).unwrap_or(false) })
    }

    fn contains(&self, at: egui::Pos2) -> bool {
        let [l, t, r, b] = self.rect;
        (l..=r).contains(&at.x) && (t..=b).contains(&at.y)
    }
}

/// Of the windows in `places` (pid, place), the ones under `at`, the most recently focused first.
pub fn under(places: &[(u32, Place)], at: egui::Pos2) -> Vec<u32> {
    let mut hits: Vec<&(u32, Place)> = places.iter().filter(|(_, p)| !p.minimized && p.contains(at)).collect();
    hits.sort_by_key(|(_, p)| std::cmp::Reverse(p.active));
    hits.into_iter().map(|(pid, _)| *pid).collect()
}

/// This window's end: its socket, its `.json`, and what it last wrote there.
pub struct Peers {
    dir: PathBuf,
    pid: u32,
    written: Option<Place>,
    focused: bool,
}

impl Peers {
    /// Start listening for tabs from other windows. `None` where there is no private folder for
    /// the socket or it can't be made; tabs then always get a new window.
    #[cfg(unix)]
    pub fn start(ctx: &egui::Context) -> Option<(Self, OsEventsFn)> {
        let dir = folder()?;
        if let Err(e) = make_private(&dir) {
            log::warn!("window peers off: {} ({e})", dir.display());
            return None;
        }
        let pid = std::process::id();
        let socket = dir.join(format!("{pid}.sock"));
        // A crashed process with this pid left it behind.
        let _ = std::fs::remove_file(&socket);
        let listener = match UnixListener::bind(&socket) {
            Ok(l) => l,
            Err(e) => {
                log::warn!("window peers off: {} ({e})", socket.display());
                return None;
            }
        };
        let server = crate::single_instance::Server::new();
        let inbox = server.handle();
        let started = std::thread::Builder::new().name("window-peers".into()).spawn(move || {
            for stream in listener.incoming() {
                if let Err(e) = stream.and_then(|s| receive(&s, &inbox)) {
                    log::warn!("window peers: a request failed ({e})");
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        if let Err(e) = started {
            log::warn!("window peers off: no listener thread ({e})");
            let _ = std::fs::remove_file(&socket);
            return None;
        }
        let events = server.connect(ctx, false);
        Some((Self { dir, pid, written: None, focused: false }, events))
    }

    #[cfg(not(unix))]
    pub fn start(_ctx: &egui::Context) -> Option<(Self, OsEventsFn)> {
        None
    }

    /// Say where this window is (every frame; the file is only written when that changes).
    pub fn update(&mut self, rect: Option<egui::Rect>, focused: bool, minimized: bool) {
        let Some(rect) = rect else { return };
        let gained = focused && !self.focused;
        self.focused = focused;
        let active = match &self.written {
            Some(p) if !gained => p.active,
            _ => now_millis(),
        };
        let place = Place { rect: [rect.min.x, rect.min.y, rect.max.x, rect.max.y].map(f32::round), active, minimized };
        if self.written.as_ref() == Some(&place) {
            return;
        }
        // Written beside and renamed over, so a reader never sees half of it.
        let path = self.dir.join(format!("{}.json", self.pid));
        let part = self.dir.join(format!("{}.json.part", self.pid));
        match std::fs::write(&part, place.to_json()).and_then(|()| std::fs::rename(&part, &path)) {
            Ok(()) => self.written = Some(place),
            Err(e) => log::warn!("window peers: {} ({e})", path.display()),
        }
    }

    /// Hand `file#page=<page>` to the window under `at`: `Ok(true)` when one took it, `Ok(false)`
    /// when no window is there.
    #[cfg(unix)]
    pub fn hand_over(&self, path: &str, page: usize, at: egui::Pos2) -> Result<bool, String> {
        let places = self.others();
        let request = crate::single_instance::request(&[format!("{path}#page={page}")], false);
        for pid in under(&places, at) {
            match send(&self.dir.join(format!("{pid}.sock")), &request) {
                Ok(()) => return Ok(true),
                Err(e) => {
                    log::info!("window peers: window {pid} didn't answer ({e}); forgetting it");
                    forget(&self.dir, pid);
                }
            }
        }
        Ok(false)
    }

    #[cfg(not(unix))]
    pub fn hand_over(&self, _path: &str, _page: usize, _at: egui::Pos2) -> Result<bool, String> {
        Ok(false)
    }

    /// The other windows' places.
    fn others(&self) -> Vec<(u32, Place)> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        entries
            .filter_map(|e| {
                let path = e.ok()?.path();
                if path.extension()? != "json" {
                    return None;
                }
                let pid: u32 = path.file_stem()?.to_str()?.parse().ok()?;
                if pid == self.pid {
                    return None;
                }
                Some((pid, Place::from_json(&std::fs::read_to_string(&path).ok()?)?))
            })
            .collect()
    }
}

/// Hand `files` to the Mekuri window that had focus last, from a launch that has no window of its
/// own yet (an editor's forward search, `file.pdf#src=…`). `true` when one took them.
#[cfg(unix)]
pub fn hand_to_latest(files: &[String]) -> bool {
    let Some(dir) = folder() else { return false };
    let Ok(entries) = std::fs::read_dir(&dir) else { return false };
    let mut windows: Vec<(u32, Place)> = entries
        .filter_map(|e| {
            let path = e.ok()?.path();
            if path.extension()? != "json" {
                return None;
            }
            let pid: u32 = path.file_stem()?.to_str()?.parse().ok()?;
            Some((pid, Place::from_json(&std::fs::read_to_string(&path).ok()?)?))
        })
        .collect();
    // Shown windows before minimized ones, the most recently used first.
    windows.sort_by_key(|(_, p)| (p.minimized, std::cmp::Reverse(p.active)));
    let request = crate::single_instance::request(files, false);
    for (pid, _) in windows {
        match send(&dir.join(format!("{pid}.sock")), &request) {
            Ok(()) => return true,
            Err(e) => {
                log::info!("window peers: window {pid} didn't answer ({e}); forgetting it");
                forget(&dir, pid);
            }
        }
    }
    false
}

impl Drop for Peers {
    fn drop(&mut self) {
        forget(&self.dir, self.pid);
    }
}

/// Remove a window's files.
fn forget(dir: &Path, pid: u32) {
    for ext in ["sock", "json"] {
        let _ = std::fs::remove_file(dir.join(format!("{pid}.{ext}")));
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The folder for the sockets: private to the user, never a shared `/tmp`.
#[cfg(target_os = "macos")]
fn folder() -> Option<PathBuf> {
    // `$TMPDIR` on macOS is the user's own (`/var/folders/…/T/`, mode 0700).
    std::env::var_os("TMPDIR").filter(|v| !v.is_empty()).map(|d| PathBuf::from(d).join("mekuri-windows"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn folder() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()).map(|d| PathBuf::from(d).join("mekuri").join("windows"))
}

#[cfg(unix)]
fn make_private(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Send one request and wait for `ok`.
#[cfg(unix)]
fn send(socket: &Path, request: &str) -> std::io::Result<()> {
    use std::io::{BufRead, Read, Write};
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    (&stream).write_all(request.as_bytes())?;
    let mut reply = String::new();
    std::io::BufReader::new((&stream).take(16)).read_line(&mut reply)?;
    if reply == "ok\n" { Ok(()) } else { Err(std::io::Error::other("no confirmation")) }
}

/// Read one window's request, queue its file and confirm.
#[cfg(unix)]
fn receive(stream: &UnixStream, server: &crate::single_instance::Server) -> std::io::Result<()> {
    use std::io::{BufRead, Read, Write};
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut line = String::new();
    std::io::BufReader::new(stream.take(crate::single_instance::MAX_REQUEST)).read_line(&mut line)?;
    let (paths, _) =
        crate::single_instance::parse_request(&line).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not an open request"))?;
    server.deliver(paths, false);
    (&*stream).write_all(b"ok\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(rect: [f32; 4], active: u64) -> Place {
        Place { rect, active, minimized: false }
    }

    #[test]
    fn the_window_under_the_pointer_that_had_focus_last_comes_first() {
        let places = vec![
            (1, place([0.0, 0.0, 800.0, 600.0], 10)),
            (2, place([400.0, 300.0, 1200.0, 900.0], 30)),
            (3, place([2000.0, 0.0, 2800.0, 600.0], 50)),
            (4, Place { minimized: true, ..place([0.0, 0.0, 1200.0, 900.0], 90) }),
        ];
        assert_eq!(under(&places, egui::pos2(500.0, 400.0)), [2, 1], "overlap: the one focused last first; minimized never");
        assert_eq!(under(&places, egui::pos2(100.0, 100.0)), [1]);
        assert!(under(&places, egui::pos2(1500.0, 100.0)).is_empty(), "between windows");
    }

    #[test]
    fn a_place_round_trips_and_garbage_is_refused() {
        let p = place([1.0, 2.0, 3.0, 4.0], 7);
        assert_eq!(Place::from_json(&p.to_json()), Some(p));
        for text in ["", "{}", r#"{"rect":[1,2,3],"active":1}"#, r#"{"rect":"x","active":1}"#, r#"{"rect":[1,2,3,4]}"#] {
            assert_eq!(Place::from_json(text), None, "{text:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_tab_reaches_the_window_under_the_pointer_and_a_dead_one_is_forgotten() {
        let dir = std::env::temp_dir().join(format!("pdfcraft-peers-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        make_private(&dir).unwrap();
        // A live window (pid 1001) listening, and a dead one (pid 1002) in front of it.
        let listener = UnixListener::bind(dir.join("1001.sock")).unwrap();
        std::fs::write(dir.join("1001.json"), place([0.0, 0.0, 500.0, 500.0], 1).to_json()).unwrap();
        std::fs::write(dir.join("1002.json"), place([0.0, 0.0, 500.0, 500.0], 2).to_json()).unwrap();
        let server = crate::single_instance::Server::new();
        let inbox = server.handle();
        let accept = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            receive(&stream, &inbox).unwrap();
        });
        let me = Peers { dir: dir.clone(), pid: 1000, written: None, focused: false };
        assert_eq!(me.hand_over("/docs/a.pdf", 3, egui::pos2(100.0, 100.0)), Ok(true));
        accept.join().unwrap();
        assert_eq!(server.take(), vec![pdfcraft_ui_egui::OsEvent::Open(vec!["/docs/a.pdf#page=3".into()])]);
        assert!(!dir.join("1002.json").exists(), "the window that didn't answer is forgotten");
        assert_eq!(me.hand_over("/docs/a.pdf", 1, egui::pos2(900.0, 900.0)), Ok(false), "no window there");
        drop(me);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
