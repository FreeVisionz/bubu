//! Hardened read-only evdev keyboard listener.
//!
//! Works on Wayland and X11 because it reads kernel input events directly.
//! Security model (no helper daemon, no root, no device grabs):
//! - opens `/dev/input/event*` read-only (`O_RDONLY | O_CLOEXEC | O_NONBLOCK`);
//!   it never requests write access and never calls EVIOCGRAB, so the keyboard
//!   keeps working everywhere.
//! - only devices exposing real keyboard capabilities are opened, capped at
//!   `MAX_KEYBOARDS` to bound file descriptors and threads.
//! - sleeps in `poll(2)` between events (no busy polling); hotplug is handled by
//!   a slow rescan of `/dev/input`, and unplugged devices deactivate themselves.
//! - only key-press events (value 1; autorepeat/release ignored) are forwarded;
//!   the caller filters to bound keys and enqueues into a small bounded channel
//!   so a keyboard event can never block the reader or grow memory without bound.
//! - unbound keys are never stored or logged, and device names are not exposed
//!   in status/UI/debug output.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use evdev::{Device, EventSummary, KeyCode};

/// Defensive cap; a normal desktop has 1–4 keyboard-like event devices.
const MAX_KEYBOARDS: usize = 32;
const RESCAN_INTERVAL: Duration = Duration::from_secs(2);

pub struct EvdevReport {
    pub keyboards: usize,
    pub notes: Vec<String>,
}

fn is_keyboard(dev: &Device) -> bool {
    let Some(keys) = dev.supported_keys() else {
        return false;
    };
    // Full keyboards have alphabetical keys and a space bar. This filters out
    // mice, touchpads, consumer-control/multimedia-only HID interfaces and power buttons.
    keys.contains(KeyCode::KEY_A)
        && keys.contains(KeyCode::KEY_SPACE)
        && keys.contains(KeyCode::KEY_ENTER)
}

fn event_paths() -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir("/dev/input") else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = dir
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("event"))
                .unwrap_or(false)
        })
        .collect();
    paths.sort();
    paths
}

/// Open a device node read-only. `evdev::Device::open` first tries read/write,
/// which is unnecessary here and fails on read-only ACLs; open ourselves and
/// wrap the descriptor instead.
fn open_read_only(path: &Path) -> io::Result<Device> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)?;
    let fd: OwnedFd = file.into();
    Device::from_fd(fd)
}

enum Outcome {
    Keyboard,
    NotKeyboard,
    AlreadyOpen,
    Limit,
    Denied,
    Error(String),
}

fn try_add(
    path: &Path,
    forward: &Arc<dyn Fn(u32) + Send + Sync>,
    active: &Arc<Mutex<HashSet<PathBuf>>>,
    known: &Arc<Mutex<HashSet<PathBuf>>>,
) -> Outcome {
    if active.lock().unwrap().contains(path) {
        return Outcome::AlreadyOpen;
    }
    let dev = match open_read_only(path) {
        Ok(dev) => dev,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Outcome::Denied,
        Err(e) => return Outcome::Error(format!("{}: {e}", path.display())),
    };
    if !is_keyboard(&dev) {
        return Outcome::NotKeyboard;
    }
    {
        let mut open = active.lock().unwrap();
        if open.len() >= MAX_KEYBOARDS {
            return Outcome::Limit;
        }
        if !open.insert(path.to_path_buf()) {
            return Outcome::AlreadyOpen;
        }
    }
    let cb = forward.clone();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("event");
    let watch_path = path.to_path_buf();
    let watch_active = active.clone();
    let watch_known = known.clone();
    let spawned = thread::Builder::new()
        .name(format!("bubu-ev-{name}"))
        .spawn(move || {
            read_loop(dev, cb);
            // Unplugged, revoked or transient read error: forget the path in both
            // sets so the rescan thread retries it instead of skipping forever.
            watch_active.lock().unwrap().remove(&watch_path);
            watch_known.lock().unwrap().remove(&watch_path);
        });
    match spawned {
        Ok(_) => Outcome::Keyboard,
        Err(e) => {
            active.lock().unwrap().remove(path);
            known.lock().unwrap().remove(path);
            Outcome::Error(format!("thread for {}: {e}", path.display()))
        }
    }
}

fn read_loop(mut dev: Device, forward: Arc<dyn Fn(u32) + Send + Sync>) {
    let fd = dev.as_raw_fd();
    loop {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd; timeout -1 sleeps until input or hangup.
        let rc = unsafe { libc::poll(&mut pfd, 1, -1) };
        if rc < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return;
        }
        if pfd.revents & libc::POLLIN == 0 {
            continue;
        }
        loop {
            match dev.fetch_events() {
                Ok(events) => {
                    let mut any = false;
                    for event in events {
                        any = true;
                        if let EventSummary::Key(_, code, 1) = event.destructure() {
                            forward(code.code() as u32);
                        }
                    }
                    if !any {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        }
    }
}

/// Inspect `path` once; record it in `known` so the rescan loop does not reopen
/// the same non-keyboard node every tick.
fn scan_path(
    path: &Path,
    forward: &Arc<dyn Fn(u32) + Send + Sync>,
    active: &Arc<Mutex<HashSet<PathBuf>>>,
    known: &Arc<Mutex<HashSet<PathBuf>>>,
) -> Outcome {
    known.lock().unwrap().insert(path.to_path_buf());
    try_add(path, forward, active, known)
}

fn spawn_hotplug_scanner(
    forward: Arc<dyn Fn(u32) + Send + Sync>,
    active: Arc<Mutex<HashSet<PathBuf>>>,
    known: Arc<Mutex<HashSet<PathBuf>>>,
) {
    let _ = thread::Builder::new()
        .name("bubu-ev-scan".into())
        .spawn(move || loop {
            thread::sleep(RESCAN_INTERVAL);
            let current = event_paths();
            {
                // Forget nodes that disappeared so replugging the same eventN works.
                let mut known = known.lock().unwrap();
                known.retain(|p| current.iter().any(|c| c == p));
            }
            for path in current {
                if known.lock().unwrap().contains(&path) {
                    continue;
                }
                let _ = scan_path(&path, &forward, &active, &known);
            }
        });
}

pub fn spawn(forward: Arc<dyn Fn(u32) + Send + Sync>) -> EvdevReport {
    let mut keyboards = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let mut permission_denied = 0usize;
    let mut other_errors: Vec<String> = Vec::new();
    let active: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
    let known: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));

    for path in event_paths() {
        match scan_path(&path, &forward, &active, &known) {
            Outcome::Keyboard => keyboards += 1,
            Outcome::Denied => permission_denied += 1,
            Outcome::Limit => {
                if notes.is_empty() {
                    notes.push(format!(
                        "more than {MAX_KEYBOARDS} keyboards; extra devices ignored"
                    ));
                }
            }
            Outcome::Error(e) => {
                if other_errors.len() < 2 {
                    other_errors.push(e);
                }
            }
            Outcome::NotKeyboard | Outcome::AlreadyOpen => {}
        }
    }

    if permission_denied > 0 && keyboards == 0 {
        notes.push(format!(
            "{permission_denied} input device(s) are not readable — grant read access to /dev/input/event*"
        ));
    }
    notes.extend(other_errors);

    // Only keep watching for keyboards once evdev is actually working; a
    // permission-denied session falls back to X11/portal instead of hammering udev.
    if keyboards > 0 {
        spawn_hotplug_scanner(forward, active, known);
    }

    EvdevReport { keyboards, notes }
}
