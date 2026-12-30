use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NowPlaying {
    pub sound_id: String,
    pub name: String,
}

struct Entry {
    sound_id: String,
    name: String,
    ends_at: Instant,
}

struct Inner {
    entries: Vec<Entry>,
    dirty: bool,
    stop: bool,
}

/// Tracks which sounds are audible so the UI can highlight cards and show a
/// now-playing list. Expiry is driven by decoded duration, independent of the
/// realtime audio threads.
///
/// State changes only mark the tracker dirty and wake its thread; Tauri event
/// serialisation never runs on the hotkey dispatch thread.
pub struct Tracker {
    inner: Mutex<Inner>,
    wake: Condvar,
    app: AppHandle,
}

impl Tracker {
    pub fn start(app: AppHandle) -> Arc<Self> {
        let tracker = Arc::new(Self {
            inner: Mutex::new(Inner {
                entries: Vec::new(),
                dirty: false,
                stop: false,
            }),
            wake: Condvar::new(),
            app,
        });
        let weak: Weak<Self> = Arc::downgrade(&tracker);
        let _ = thread::Builder::new()
            .name("bubu-tracker".into())
            .spawn(move || loop {
                let Some(tracker) = weak.upgrade() else {
                    return;
                };
                let mut inner = tracker.inner.lock().unwrap();
                loop {
                    if inner.stop {
                        return;
                    }
                    if inner.dirty {
                        inner.dirty = false;
                        let snapshot = snapshot_from(&inner.entries, Instant::now());
                        drop(inner);
                        let _ = tracker.app.emit("playback", snapshot);
                        break;
                    }
                    // Prune finished sounds; mark dirty so the UI sees the change.
                    let now = Instant::now();
                    let before = inner.entries.len();
                    inner.entries.retain(|e| e.ends_at > now);
                    if inner.entries.len() != before {
                        inner.dirty = true;
                        continue;
                    }
                    let wait = inner
                        .entries
                        .iter()
                        .map(|e| e.ends_at.saturating_duration_since(now))
                        .min()
                        .unwrap_or(Duration::from_secs(60))
                        .max(Duration::from_millis(1));
                    let (guard, _) = tracker.wake.wait_timeout(inner, wait).unwrap();
                    inner = guard;
                }
            });
        tracker
    }

    /// Mark a sound as playing. `exclusive` mirrors the mixer's overlap=false
    /// mode: the new sound replaced everything that was playing before it.
    /// Repeated presses of the same sound keep one entry with the latest end.
    pub fn started(&self, sound_id: &str, name: &str, duration_ms: u64, exclusive: bool) {
        let ends_at = Instant::now() + Duration::from_millis(duration_ms.max(120));
        {
            let mut inner = self.inner.lock().unwrap();
            record_started(&mut inner.entries, sound_id, name, ends_at, exclusive);
            inner.dirty = true;
        }
        self.wake.notify_one();
    }

    pub fn stopped(&self, sound_id: &str) {
        let changed = {
            let mut inner = self.inner.lock().unwrap();
            let before = inner.entries.len();
            inner.entries.retain(|e| e.sound_id != sound_id);
            let changed = inner.entries.len() != before;
            if changed {
                inner.dirty = true;
            }
            changed
        };
        if changed {
            self.wake.notify_one();
        }
    }

    pub fn stop_all(&self) {
        let changed = {
            let mut inner = self.inner.lock().unwrap();
            let had = !inner.entries.is_empty();
            inner.entries.clear();
            if had {
                inner.dirty = true;
            }
            had
        };
        if changed {
            self.wake.notify_one();
        }
    }

    pub fn snapshot(&self) -> Vec<NowPlaying> {
        let inner = self.inner.lock().unwrap();
        snapshot_from(&inner.entries, Instant::now())
    }

    pub fn shutdown(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.stop = true;
        self.wake.notify_all();
    }
}

fn record_started(
    entries: &mut Vec<Entry>,
    sound_id: &str,
    name: &str,
    ends_at: Instant,
    exclusive: bool,
) {
    if exclusive {
        entries.clear();
    }
    if let Some(existing) = entries.iter_mut().find(|e| e.sound_id == sound_id) {
        existing.name = name.to_string();
        if ends_at > existing.ends_at {
            existing.ends_at = ends_at;
        }
    } else {
        entries.push(Entry {
            sound_id: sound_id.to_string(),
            name: name.to_string(),
            ends_at,
        });
    }
}

fn snapshot_from(entries: &[Entry], now: Instant) -> Vec<NowPlaying> {
    entries
        .iter()
        .filter(|e| e.ends_at > now)
        .map(|e| NowPlaying {
            sound_id: e.sound_id.clone(),
            name: e.name.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_start_replaces_and_same_sound_keeps_latest_end() {
        let mut entries = Vec::new();
        let now = Instant::now();
        let t1 = now + Duration::from_millis(500);
        let t2 = now + Duration::from_millis(900);
        record_started(&mut entries, "a", "A", t1, false);
        record_started(
            &mut entries,
            "a",
            "A",
            now + Duration::from_millis(200),
            false,
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].ends_at, t1,
            "shorter repeat must not shorten playback"
        );

        record_started(&mut entries, "b", "B", t2, true);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].sound_id, "b");
        let snap = snapshot_from(&entries, now);
        assert_eq!(
            snap,
            vec![NowPlaying {
                sound_id: "b".into(),
                name: "B".into()
            }]
        );
        assert!(snapshot_from(&entries, t2).is_empty());
    }
}
