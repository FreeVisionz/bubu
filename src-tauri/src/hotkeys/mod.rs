pub mod evdev;
pub mod keymap;
pub mod x11;

use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex, RwLock};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct HotkeyStatus {
    /// "evdev", "x11", "unavailable" or "starting"
    pub status: String,
    pub detail: String,
}

pub struct HotkeyState {
    sound_keys: RwLock<HashMap<u32, String>>,
    stop_key: RwLock<Option<u32>>,
    status: RwLock<HotkeyStatus>,
    x11_refresh: Mutex<Option<x11::X11Control>>,
}

impl HotkeyState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            sound_keys: RwLock::new(HashMap::new()),
            stop_key: RwLock::new(None),
            status: RwLock::new(HotkeyStatus {
                status: "starting".into(),
                detail: String::new(),
            }),
            x11_refresh: Mutex::new(None),
        })
    }

    pub fn status(&self) -> HotkeyStatus {
        self.status.read().unwrap().clone()
    }

    /// Rebuild the keycode maps from saved bindings. Unknown codes are ignored.
    pub fn apply(&self, bindings: &[(String, Option<String>)], stop_code: Option<&str>) {
        let mut map = HashMap::new();
        for (sound_id, code) in bindings {
            if let Some(kc) = code.as_deref().and_then(keymap::code_to_evdev) {
                map.insert(kc, sound_id.clone());
            }
        }
        *self.sound_keys.write().unwrap() = map;
        *self.stop_key.write().unwrap() = stop_code.and_then(keymap::code_to_evdev);
        if let Some(control) = self.x11_refresh.lock().unwrap().as_ref() {
            control.refresh();
        }
    }

    fn action_for(&self, evdev: u32) -> Option<Action> {
        if *self.stop_key.read().unwrap() == Some(evdev) {
            return Some(Action::StopAll);
        }
        self.sound_keys
            .read()
            .unwrap()
            .get(&evdev)
            .cloned()
            .map(Action::Play)
    }

    /// True when `evdev` is currently bound to a sound or to stop-all. Used to
    /// drop unbound typing before it reaches the dispatcher channel.
    fn is_bound(&self, evdev: u32) -> bool {
        *self.stop_key.read().unwrap() == Some(evdev)
            || self.sound_keys.read().unwrap().contains_key(&evdev)
    }

    fn current_keycodes(&self) -> Vec<u32> {
        let mut keys: Vec<u32> = self.sound_keys.read().unwrap().keys().copied().collect();
        if let Some(stop) = *self.stop_key.read().unwrap() {
            keys.push(stop);
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// Start the best available global key listener and return once its status is known.
    pub fn start(
        self: &Arc<Self>,
        play: Arc<dyn Fn(String) + Send + Sync>,
        stop: Arc<dyn Fn() + Send + Sync>,
    ) {
        // A single dispatcher thread keeps device readers non-blocking: evdev/X11
        // callbacks only enqueue the key code and return. Bounded channel drops
        // excess synthetic input instead of growing memory or blocking readers.
        let filter_state = self.clone();
        let (tx, rx) = mpsc::sync_channel::<u32>(128);
        let dispatcher = {
            let state = self.clone();
            let play = play.clone();
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("bubu-hotkeys".into())
                .spawn(move || {
                    while let Ok(evdev) = rx.recv() {
                        match state.action_for(evdev) {
                            Some(Action::Play(sound_id)) => play(sound_id),
                            Some(Action::StopAll) => stop(),
                            None => {}
                        }
                    }
                })
        };
        let on_key: Arc<dyn Fn(u32) + Send + Sync> = if dispatcher.is_ok() {
            let tx = Mutex::new(tx);
            Arc::new(move |evdev: u32| {
                if !filter_state.is_bound(evdev) {
                    return;
                }
                if let Ok(tx) = tx.lock() {
                    let _ = tx.try_send(evdev);
                }
            })
        } else {
            // Extremely unlikely thread-spawn failure: keep hotkeys working,
            // accepting the small blocking cost on the device reader thread.
            eprintln!("bubu: could not spawn hotkey dispatcher; running inline");
            let state = self.clone();
            Arc::new(move |evdev: u32| match state.action_for(evdev) {
                Some(Action::Play(sound_id)) => play(sound_id),
                Some(Action::StopAll) => stop(),
                None => {}
            })
        };

        let report = evdev::spawn(on_key.clone());
        if report.keyboards > 0 {
            // Device names are intentionally not exposed in status; only totals
            // and actionable warnings (permission/limits) appear.
            let mut detail = format!(
                "{} keyboard{}",
                report.keyboards,
                if report.keyboards == 1 { "" } else { "s" }
            );
            if !report.notes.is_empty() {
                detail.push_str("; ");
                detail.push_str(&report.notes.join("; "));
            }
            *self.status.write().unwrap() = HotkeyStatus {
                status: "evdev".into(),
                detail,
            };
            return;
        }

        let notes = if report.notes.is_empty() {
            "no keyboards found".to_string()
        } else {
            report.notes.join("; ")
        };

        let state_for_keys = self.clone();
        let get_keys = Arc::new(move || state_for_keys.current_keycodes());
        match x11::spawn(get_keys, on_key) {
            Ok(tx) => {
                *self.status.write().unwrap() = HotkeyStatus {
                    status: "x11".into(),
                    detail: format!("X11 key grab ({notes})"),
                };
                *self.x11_refresh.lock().unwrap() = Some(tx);
            }
            Err(x11_err) => {
                *self.status.write().unwrap() = HotkeyStatus {
                    status: "unavailable".into(),
                    detail: format!("{notes}; {x11_err}"),
                };
            }
        }
    }
}

enum Action {
    Play(String),
    StopAll,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_maps_codes_and_ignores_unknown() {
        let state = HotkeyState::new();
        state.apply(
            &[
                ("a.mp3".into(), Some("KeyA".into())),
                ("b.mp3".into(), Some("NoSuchKey".into())),
                ("c.mp3".into(), None),
            ],
            Some("F12"),
        );
        assert!(matches!(state.action_for(30), Some(Action::Play(id)) if id == "a.mp3"));
        assert!(matches!(state.action_for(88), Some(Action::StopAll)));
        assert!(state.action_for(999).is_none());
        let keys = state.current_keycodes();
        assert_eq!(keys, vec![30, 88]);
    }
}
