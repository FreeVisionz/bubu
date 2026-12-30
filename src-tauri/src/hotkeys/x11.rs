//! X11 global key grab fallback, used only when evdev is unavailable (for
//! example the user is not in the `input` group on an X11/XWayland session).
//! On a Wayland session XGrabKey only sees keys while an X11 window is focused,
//! so evdev remains the primary mechanism.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{self, ConnectionExt, GrabMode};
use x11rb::protocol::Event;

/// X11 keycodes are evdev keycodes + 8.
const X11_KEYCODE_OFFSET: u32 = 8;
const LOCK_MODIFIERS: [u16; 4] = [0, 2 /* CapsLock */, 16 /* NumLock */, 18];

/// X11 autorepeat is a synthetic KeyRelease immediately followed by a KeyPress
/// with the same keycode and timestamp. Consume matching pairs so a held key
/// behaves like evdev (which ignores repeat/release events).
struct RepeatFilter {
    last_release: Option<(u8, u32)>,
}

impl RepeatFilter {
    fn release(&mut self, detail: u8, time: u32) {
        self.last_release = Some((detail, time));
    }

    fn press_allowed(&mut self, detail: u8, time: u32) -> bool {
        let is_repeat = self
            .last_release
            .take()
            .is_some_and(|(d, t)| d == detail && t == time);
        !is_repeat
    }
}

/// Wakes the X11 listener when bindings change. The wake socket is polled with
/// the X11 connection so the fallback thread sleeps with zero idle wakeups.
pub struct X11Control {
    wake: UnixStream,
}

impl X11Control {
    pub fn refresh(&self) {
        let _ = (&self.wake).write(&[1]);
    }
}

pub fn spawn(
    get_keys: Arc<dyn Fn() -> Vec<u32> + Send + Sync>,
    on_key: Arc<dyn Fn(u32) + Send + Sync>,
) -> Result<X11Control, String> {
    if std::env::var_os("DISPLAY").is_none() {
        return Err("no X11 display".into());
    }
    let (wake_tx, wake_rx) =
        UnixStream::pair().map_err(|e| format!("create X11 wake socket: {e}"))?;
    wake_rx
        .set_nonblocking(true)
        .map_err(|e| format!("configure X11 wake socket: {e}"))?;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();

    thread::Builder::new()
        .name("bubu-x11-keys".into())
        .spawn(move || {
            let (conn, screen_num) = match x11rb::connect(None) {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("connect to X11: {e}")));
                    return;
                }
            };
            let Some(screen) = conn.setup().roots.get(screen_num) else {
                let _ = ready_tx.send(Err("X11 screen index out of range".into()));
                return;
            };
            let root = screen.root;
            let mut grabbed: Vec<u32> = Vec::new();

            // Initial grab must succeed before reporting ready; otherwise a
            // BadAccess would leave status as "x11" with no keys captured.
            if let Err(e) = regrab(&conn, root, &mut grabbed, &get_keys) {
                let _ = ready_tx.send(Err(e));
                return;
            }
            let x11_fd = conn.stream().as_raw_fd();
            let wake_fd = wake_rx.as_raw_fd();
            let _ = ready_tx.send(Ok(()));
            let mut repeat_filter = RepeatFilter { last_release: None };

            loop {
                // Poll both sockets with -1 timeout: no 12 ms polling loop, so
                // idle CPU/wakeups drop to zero and refresh is immediate.
                let mut fds = [
                    libc::pollfd {
                        fd: x11_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: wake_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                // SAFETY: two valid file descriptors for the whole loop; -1 sleeps.
                let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
                if rc < 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return;
                }

                if fds[1].revents & libc::POLLIN != 0 {
                    let mut drain = [0u8; 64];
                    loop {
                        match (&wake_rx).read(&mut drain) {
                            Ok(0) => break,
                            Ok(_) => continue,
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                            Err(_) => return,
                        }
                    }
                    if let Err(e) = regrab(&conn, root, &mut grabbed, &get_keys) {
                        eprintln!("bubu: X11 hotkey regrab failed: {e}");
                    }
                }

                if fds[0].revents & libc::POLLIN != 0 {
                    loop {
                        match conn.poll_for_event() {
                            Ok(Some(Event::KeyRelease(ev))) => {
                                repeat_filter.release(ev.detail, ev.time);
                            }
                            Ok(Some(Event::KeyPress(ev))) => {
                                if repeat_filter.press_allowed(ev.detail, ev.time) {
                                    let x11_code = ev.detail as u32;
                                    if let Some(evdev) = x11_code.checked_sub(X11_KEYCODE_OFFSET) {
                                        on_key(evdev);
                                    }
                                }
                            }
                            Ok(Some(_)) => {}
                            Ok(None) => break,
                            Err(_) => return,
                        }
                    }
                }

                // Closing the X11 connection or the control socket ends this
                // listener; HotkeyState owns the control for the app lifetime.
                if fds[0].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
                    || fds[1].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
                {
                    return;
                }
            }
        })
        .map_err(|e| format!("spawn X11 listener: {e}"))?;

    match ready_rx.recv_timeout(Duration::from_secs(2)) {
        Ok(Ok(())) => Ok(X11Control { wake: wake_tx }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("X11 listener did not start".into()),
    }
}

fn regrab(
    conn: &impl Connection,
    root: xproto::Window,
    grabbed: &mut Vec<u32>,
    get_keys: &Arc<dyn Fn() -> Vec<u32> + Send + Sync>,
) -> Result<(), String> {
    for keycode in grabbed.drain(..) {
        for &mods in &LOCK_MODIFIERS {
            let _ = conn.ungrab_key(keycode as u8, root, mods.into());
        }
    }
    let mut keys = get_keys();
    keys.sort_unstable();
    keys.dedup();
    let mut cookies = Vec::new();
    for evdev in keys {
        let Some(x11_code) = evdev.checked_add(X11_KEYCODE_OFFSET) else {
            continue;
        };
        if x11_code > u8::MAX as u32 {
            continue;
        }
        for &mods in &LOCK_MODIFIERS {
            cookies.push(
                conn.grab_key(
                    false,
                    root,
                    mods.into(),
                    x11_code as u8,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .map_err(|e| format!("X11 grab request: {e}"))?,
            );
        }
        grabbed.push(x11_code);
    }
    conn.flush().map_err(|e| format!("flush X11 grabs: {e}"))?;
    for cookie in cookies {
        if let Err(e) = cookie.check() {
            // Common cause: another client already owns the key (BadAccess).
            // Report it instead of silently advertising a dead listener.
            return Err(format!("X11 grab key failed: {e}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autorepeat_pairs_are_ignored_but_normal_presses_pass() {
        let mut filter = RepeatFilter { last_release: None };
        // Normal press without a synthetic release pair.
        assert!(filter.press_allowed(38, 100));
        // Autorepeat: release + press with identical timestamp.
        filter.release(38, 200);
        assert!(!filter.press_allowed(38, 200));
        // A different key or timestamp is a real press.
        filter.release(38, 300);
        assert!(filter.press_allowed(39, 300));
        filter.release(38, 400);
        assert!(filter.press_allowed(38, 401));
    }
}
