use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::audio::decode::{self, Decoded, PlaybackClip, StreamClip};
use crate::audio::tracker::{NowPlaying, Tracker};
use crate::backend::{self, AppEntry, AppKind, AudioBackend, BackendInfo, StartConfig};
use crate::config::{self, Config, KeyBinding, SavedSound, Settings};
use crate::diagnostics;
use crate::hotkeys::{keymap, HotkeyState, HotkeyStatus};

#[derive(Debug, Clone, Serialize)]
pub struct SoundDto {
    pub id: String,
    pub name: String,
    pub duration_ms: u64,
    pub hotkey: Option<KeyBinding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackendState {
    pub available: bool,
    pub kind: Option<String>,
    pub label: String,
    /// Preference that launched this process; compare with settings.backend to
    /// know whether a restart is required to apply a backend change.
    pub preference: String,
    pub virtual_sink: Option<String>,
    pub virtual_mic: Option<String>,
    pub default_mic: Option<String>,
    pub mic_passthrough: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StateDto {
    pub settings: Settings,
    pub sounds: Vec<SoundDto>,
    pub backend: BackendState,
    pub hotkeys: HotkeyStatus,
    pub now_playing: Vec<NowPlaying>,
    /// True inside a Flatpak sandbox; native PipeWire is intentionally hidden.
    pub flatpak: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportOutcome {
    pub file: String,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibrarySummary {
    pub added: usize,
    pub removed: usize,
    pub total: usize,
}

/// Decoded PCM is big: 48 kHz stereo f32 is 384 bytes per millisecond (~92 MiB
/// for a 4-minute song). Keep a bounded LRU cache of short clips instead of
/// preloading the whole library; long clips decode on demand and are released
/// when playback finishes unless they fit in the budget.
const PCM_CACHE_BUDGET: usize = 32 * 1024 * 1024;
const PCM_BYTES_PER_MS: usize = 384;
/// Hard ceiling for an imported source file; prevents copying a multi-GiB
/// file to disk before the decoder rejects it. 1 GiB comfortably covers a
/// 10-minute 96 kHz/24-bit WAV (~346 MiB) or a 48 kHz/32-bit float WAV.
const MAX_IMPORT_BYTES: u64 = 1024 * 1024 * 1024;

struct PcmEntry {
    pcm: Arc<Decoded>,
    bytes: usize,
    last_used: u64,
}

struct PcmCache {
    entries: HashMap<String, PcmEntry>,
    bytes: usize,
    tick: u64,
    budget: usize,
}

impl Default for PcmCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            tick: 0,
            budget: PCM_CACHE_BUDGET,
        }
    }
}

impl PcmCache {
    fn pcm_bytes(pcm: &Decoded) -> usize {
        pcm.pcm.len().saturating_mul(std::mem::size_of::<f32>())
    }

    fn peek_duration(&self, id: &str) -> Option<u64> {
        self.entries.get(id).map(|entry| entry.pcm.duration_ms)
    }

    fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    fn get(&mut self, id: &str) -> Option<Arc<Decoded>> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(id)?;
        entry.last_used = tick;
        Some(entry.pcm.clone())
    }

    fn insert(&mut self, id: String, pcm: Arc<Decoded>) {
        let bytes = Self::pcm_bytes(&pcm);
        if let Some(old) = self.entries.remove(&id) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        if bytes == 0 || bytes > self.budget {
            return;
        }
        while self.bytes.saturating_add(bytes) > self.budget {
            let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            self.remove(&victim);
        }
        self.tick = self.tick.wrapping_add(1);
        let last_used = self.tick;
        self.entries.insert(
            id,
            PcmEntry {
                pcm,
                bytes,
                last_used,
            },
        );
        self.bytes = self.bytes.saturating_add(bytes);
    }

    fn remove(&mut self, id: &str) {
        if let Some(entry) = self.entries.remove(id) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    /// Snapshot for the debug export: (entries, bytes, budget, bytes_by_id).
    fn snapshot(&self) -> (usize, usize, usize, HashMap<String, usize>) {
        (
            self.entries.len(),
            self.bytes,
            self.budget,
            self.entries
                .iter()
                .map(|(id, entry)| (id.clone(), entry.bytes))
                .collect(),
        )
    }

    fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let mut freed = 0usize;
        self.entries.retain(|id, entry| {
            let keep_it = keep(id);
            if !keep_it {
                freed = freed.saturating_add(entry.bytes);
            }
            keep_it
        });
        self.bytes = self.bytes.saturating_sub(freed);
    }
}

fn estimate_pcm_bytes(duration_ms: u64) -> usize {
    usize::try_from(duration_ms)
        .unwrap_or(usize::MAX)
        .saturating_mul(PCM_BYTES_PER_MS)
}

/// Shared application state. Owned by Tauri as `Arc<AppState>`.
pub struct AppState {
    pub settings: RwLock<Settings>,
    pub sounds: RwLock<Vec<SavedSound>>,
    pcm: RwLock<PcmCache>,
    pub config_path: PathBuf,
    pub library_dir: PathBuf,
    started_at: Instant,
    started_backend_pref: String,
    backend: RwLock<Option<Arc<dyn AudioBackend>>>,
    backend_error: RwLock<Option<String>>,
    pub tracker: Arc<Tracker>,
    pub hotkeys: Arc<HotkeyState>,
    pub app: AppHandle,
    pub tray_available: AtomicBool,
    save_lock: Mutex<()>,
    /// Serialises library mutations (import/refresh/clear/remove) so concurrent
    /// commands or drag-drop cannot interleave file copies and metadata edits.
    library_op: Mutex<()>,
    /// Serialises playback/stop commands so two concurrent cold plays cannot
    /// prepare unbounded stream buffers or race each other's stop state.
    play_op: Mutex<()>,
    /// Serialises full-settings updates, volume updates and hotkey binds so
    /// out-of-order UI patches cannot clobber a newer setting or rollback.
    settings_op: Mutex<()>,
    /// Serialises cache-miss decodes so a hotkey and UI click for an unloaded
    /// clip don't decode the same file twice.
    decode_op: Mutex<()>,
}

impl AppState {
    pub fn new(app: AppHandle) -> Result<Arc<Self>, String> {
        let config_path = config::config_path();
        let library_dir = config::library_dir();
        fs::create_dir_all(&library_dir).map_err(|e| format!("create library dir: {e}"))?;
        let library_meta =
            fs::symlink_metadata(&library_dir).map_err(|e| format!("inspect library dir: {e}"))?;
        if !library_meta.file_type().is_dir() {
            return Err("library path must be a real directory (not a symlink)".into());
        }
        let mut config = config::load_config(&config_path);
        let mut dirty = !config_path.exists();

        // Merge the on-disk library with saved metadata.
        if sync_library_metadata(&mut config.sounds, &library_dir) {
            dirty = true;
        }

        let settings = config.settings.clone();
        let started_backend_pref = settings.backend.clone();
        let (backend, backend_error) = match backend::detect_backend(&settings.backend) {
            Ok(kind) => {
                let cfg = StartConfig {
                    local_volume: settings.local_volume,
                    remote_volume: settings.remote_volume,
                    allow_overlap: settings.allow_overlap,
                    mic_passthrough: settings.mic_passthrough,
                };
                match backend::start_backend(cfg, kind) {
                    Ok(b) => (Some(Arc::from(b)), None),
                    Err(e) => (None, Some(e)),
                }
            }
            Err(e) => (None, Some(e)),
        };
        if let Some(err) = &backend_error {
            eprintln!("bubu: audio backend unavailable: {err}");
        }

        let tracker = Tracker::start(app.clone());
        let state = Arc::new(Self {
            settings: RwLock::new(settings),
            sounds: RwLock::new(config.sounds),
            pcm: RwLock::new(PcmCache::default()),
            config_path,
            library_dir,
            started_at: Instant::now(),
            started_backend_pref,
            backend: RwLock::new(backend),
            backend_error: RwLock::new(backend_error),
            tracker,
            hotkeys: HotkeyState::new(),
            app,
            tray_available: AtomicBool::new(false),
            save_lock: Mutex::new(()),
            library_op: Mutex::new(()),
            play_op: Mutex::new(()),
            settings_op: Mutex::new(()),
            decode_op: Mutex::new(()),
        });

        if dirty {
            if let Err(e) = state.save_config() {
                eprintln!("bubu: could not save config: {e}");
            }
        }
        Ok(state)
    }

    /// Start background services: hotkey listeners and PCM preloading.
    pub fn start(self: &Arc<Self>) {
        self.sync_hotkey_state();

        let state = self.clone();
        let play: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |sound_id| {
            if let Err(e) = state.play_sound(&sound_id) {
                state.notice(e);
            }
        });
        let state = self.clone();
        let stop: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            state.stop_all();
        });
        let hotkeys = self.hotkeys.clone();
        let app = self.app.clone();
        if let Err(e) = thread::Builder::new()
            .name("bubu-hotkeys-init".into())
            .spawn(move || {
                hotkeys.start(play, stop);
                // The initial get_state may have raced with listener startup.
                let _ = app.emit("state-changed", ());
            })
        {
            eprintln!("bubu: could not start hotkey thread: {e}");
        }

        let state = self.clone();
        if let Err(e) = thread::Builder::new()
            .name("bubu-preload".into())
            .spawn(move || state.preload_all())
        {
            eprintln!("bubu: could not start preload thread: {e}");
        }
    }

    fn preload_all(self: Arc<Self>) {
        // Short clips are the hotkey path: preload as many as fit within the
        // cache budget (shorter first). Long clips stay on disk until played.
        let mut candidates: Vec<(String, u64)> = self
            .sounds
            .read()
            .unwrap()
            .iter()
            .map(|sound| (sound.id.clone(), sound.duration_ms))
            .collect();
        candidates.sort_by_key(|(_, duration_ms)| *duration_ms);
        let mut planned = 0usize;
        let mut decode_errors = 0usize;
        for (id, duration_ms) in candidates {
            if duration_ms == 0 || duration_ms > decode::STREAM_THRESHOLD_MS {
                continue; // unknown or long clips stream lazily on first play
            }
            let estimate = estimate_pcm_bytes(duration_ms);
            if estimate > PCM_CACHE_BUDGET || planned.saturating_add(estimate) > PCM_CACHE_BUDGET {
                continue;
            }
            if self.pcm.read().unwrap().contains(&id) {
                planned = planned.saturating_add(estimate);
                continue;
            }
            match self.ensure_pcm(&id) {
                Ok(Some(_)) => planned = planned.saturating_add(estimate),
                Ok(None) => {}
                Err(e) => {
                    decode_errors += 1;
                    eprintln!("bubu: could not decode {id}: {e}");
                }
            }
        }
        let _ = self.app.emit("library-changed", ());
        if decode_errors > 0 {
            self.notice(format!(
                "{decode_errors} sound(s) in the library could not be decoded; check the files or remove them"
            ));
        }
    }

    pub fn notice(&self, message: String) {
        eprintln!("bubu: {message}");
        let _ = self.app.emit("notice", message);
    }

    pub fn save_config(&self) -> Result<(), String> {
        let _guard = self.save_lock.lock().unwrap();
        let config = Config {
            settings: self.settings.read().unwrap().clone(),
            sounds: self.sounds.read().unwrap().clone(),
        };
        config::save_config(&self.config_path, &config)
    }

    pub fn sound_path(&self, id: &str) -> PathBuf {
        self.library_dir.join(id)
    }

    fn backend(&self) -> Option<Arc<dyn AudioBackend>> {
        self.backend.read().unwrap().clone()
    }

    pub fn backend_state(&self) -> BackendState {
        match self.backend() {
            Some(backend) => {
                let info: BackendInfo = backend.info();
                BackendState {
                    available: true,
                    kind: info.kind,
                    label: info.label,
                    preference: self.started_backend_pref.clone(),
                    virtual_sink: info.virtual_sink,
                    virtual_mic: info.virtual_mic,
                    default_mic: info.default_mic,
                    mic_passthrough: info.mic_passthrough,
                    error: None,
                }
            }
            None => {
                let error = self.backend_error.read().unwrap().clone();
                let info = BackendInfo::unavailable();
                BackendState {
                    available: false,
                    kind: None,
                    label: info.label,
                    preference: self.started_backend_pref.clone(),
                    virtual_sink: None,
                    virtual_mic: None,
                    default_mic: None,
                    mic_passthrough: false,
                    error,
                }
            }
        }
    }

    pub fn state_dto(&self) -> StateDto {
        let settings = self.settings.read().unwrap().clone();
        let pcm = self.pcm.read().unwrap();
        let sounds = self
            .sounds
            .read()
            .unwrap()
            .iter()
            .map(|s| SoundDto {
                id: s.id.clone(),
                name: s.name.clone(),
                duration_ms: pcm.peek_duration(&s.id).unwrap_or(s.duration_ms),
                hotkey: s.hotkey.clone(),
            })
            .collect();
        StateDto {
            settings,
            sounds,
            backend: self.backend_state(),
            hotkeys: self.hotkeys.status(),
            now_playing: self.tracker.snapshot(),
            flatpak: backend::running_in_flatpak(),
        }
    }

    /// Return cached PCM for a short clip, or Ok(None) when the file exceeds
    /// the in-memory threshold (the caller then uses bounded streaming).
    fn ensure_pcm(&self, id: &str) -> Result<Option<Arc<Decoded>>, String> {
        if let Some(pcm) = self.pcm.write().unwrap().get(id) {
            return Ok(Some(pcm));
        }
        let _decode_guard = self.decode_op.lock().unwrap();
        if let Some(pcm) = self.pcm.write().unwrap().get(id) {
            return Ok(Some(pcm));
        }
        let exists = self.sounds.read().unwrap().iter().any(|s| s.id == id);
        if !exists {
            return Err("sound is no longer in the library".into());
        }
        let Some(decoded) =
            decode::decode_file_up_to(&self.sound_path(id), decode::STREAM_THRESHOLD_MS)?
        else {
            return Ok(None);
        };
        let decoded = Arc::new(decoded);
        {
            // Update the persisted metadata in memory; the next config save
            // (settings/binding/library change) persists it. Never block the
            // hotkey path on a disk write.
            let mut sounds = self.sounds.write().unwrap();
            let Some(sound) = sounds.iter_mut().find(|sound| sound.id == id) else {
                return Err("sound is no longer in the library".into());
            };
            sound.duration_ms = decoded.duration_ms;
        }
        self.pcm
            .write()
            .unwrap()
            .insert(id.to_string(), decoded.clone());
        Ok(Some(decoded))
    }

    /// Decide between cached PCM (short clips) and bounded streaming (long
    /// clips) using the header probe, which stays truthful even if a file was
    /// replaced outside bubu after it was imported.
    fn ensure_playable(&self, id: &str) -> Result<(PlaybackClip, u64), String> {
        if let Some(pcm) = self.pcm.write().unwrap().get(id) {
            let duration_ms = pcm.duration_ms;
            return Ok((PlaybackClip::Pcm(pcm), duration_ms));
        }
        let (saved_duration, display_name) = {
            let sounds = self.sounds.read().unwrap();
            let sound = sounds
                .iter()
                .find(|s| s.id == id)
                .ok_or_else(|| "sound is no longer in the library".to_string())?;
            (sound.duration_ms, sound.name.clone())
        };
        let path = self.sound_path(id);
        let probed = decode::probe_duration_ms(&path);
        let mut duration_hint = probed.unwrap_or(saved_duration);
        if duration_hint > decode::MAX_DURATION_MS {
            return Err("audio is longer than 10 minutes (bubu is a soundboard)".into());
        }
        if duration_hint == 0 {
            // A file whose header lacked duration (or a stale zero entry): try
            // the bounded in-memory decode first, then stream-validate once so
            // duration/tracker and the 10-minute cap are accurate.
            if let Some(pcm) = self.ensure_pcm(id)? {
                let duration_ms = pcm.duration_ms;
                return Ok((PlaybackClip::Pcm(pcm), duration_ms));
            }
            duration_hint = decode::validate_stream_duration_ms(&path)?;
            if let Some(sound) = self.sounds.write().unwrap().iter_mut().find(|s| s.id == id) {
                sound.duration_ms = duration_hint;
            }
        }
        let stream_clip = |expected_duration_ms: u64| {
            let app = self.app.clone();
            let tracker = self.tracker.clone();
            let sound_id = id.to_string();
            let label = display_name.clone();
            let on_error: decode::NoticeFn = Arc::new(move |msg| {
                // Mid-stream corruption: stop the now-playing marker and tell
                // the user instead of silently truncating.
                tracker.stopped(&sound_id);
                let text = format!("{label}: {msg}");
                eprintln!("bubu: {text}");
                let _ = app.emit("notice", text);
            });
            StreamClip {
                path: self.sound_path(id),
                on_error: Some(on_error),
                expected_duration_ms,
            }
        };
        if duration_hint > decode::STREAM_THRESHOLD_MS {
            return Ok((
                PlaybackClip::Stream(stream_clip(duration_hint)),
                duration_hint,
            ));
        }
        match self.ensure_pcm(id)? {
            Some(pcm) => {
                let duration_ms = pcm.duration_ms;
                Ok((PlaybackClip::Pcm(pcm), duration_ms))
            }
            None => {
                // Header claimed a short clip but the decoded stream exceeded
                // the in-memory threshold: measure it and stream it.
                let actual = decode::validate_stream_duration_ms(&path)?;
                if let Some(sound) = self.sounds.write().unwrap().iter_mut().find(|s| s.id == id) {
                    sound.duration_ms = actual;
                }
                Ok((PlaybackClip::Stream(stream_clip(actual)), actual))
            }
        }
    }

    pub fn play_sound(&self, id: &str) -> Result<(), String> {
        let _play_guard = self.play_op.lock().unwrap();
        let name = self
            .sounds
            .read()
            .unwrap()
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .ok_or_else(|| "sound is no longer in the library".to_string())?;
        let exclusive = !self.settings.read().unwrap().allow_overlap;
        let Some(backend) = self.backend() else {
            let err = self.backend_error.read().unwrap().clone();
            return Err(err.unwrap_or_else(|| "no audio backend is available".into()));
        };
        let (clip, duration_ms) = self.ensure_playable(id)?;
        backend.play(id, clip)?;
        self.tracker.started(id, &name, duration_ms, exclusive);
        Ok(())
    }

    pub fn stop_sound(&self, id: &str) {
        let _play_guard = self.play_op.lock().unwrap();
        if let Some(backend) = self.backend() {
            backend.stop(id);
        }
        self.tracker.stopped(id);
    }

    pub fn stop_all(&self) {
        let _play_guard = self.play_op.lock().unwrap();
        if let Some(backend) = self.backend() {
            backend.stop_all();
        }
        self.tracker.stop_all();
    }

    pub fn set_volumes(&self, local: u8, remote: u8) {
        let _settings_guard = self.settings_op.lock().unwrap();
        let local = local.min(100);
        let remote = remote.min(100);
        if let Some(backend) = self.backend() {
            backend.set_volumes(local, remote);
        }
        let mut settings = self.settings.write().unwrap();
        settings.local_volume = local;
        settings.remote_volume = remote;
    }

    pub fn update_settings(&self, mut new: Settings) -> Result<(), String> {
        let _settings_guard = self.settings_op.lock().unwrap();
        new.normalize();
        let old = {
            let mut settings = self.settings.write().unwrap();
            // Stop hotkey changes only through bind_stop_key.
            new.stop_hotkey = settings.stop_hotkey.clone();
            std::mem::replace(&mut *settings, new.clone())
        };

        let backend = self.backend();
        let mut result = Ok(());
        if let Some(backend) = &backend {
            if old.local_volume != new.local_volume || old.remote_volume != new.remote_volume {
                backend.set_volumes(new.local_volume, new.remote_volume);
            }
            if old.allow_overlap != new.allow_overlap {
                backend.set_overlap(new.allow_overlap);
            }
            if old.mic_passthrough != new.mic_passthrough {
                if let Err(e) = backend.set_mic_passthrough(new.mic_passthrough) {
                    self.settings.write().unwrap().mic_passthrough = old.mic_passthrough;
                    result = Err(e);
                }
            }
        }
        if let Err(e) = self.save_config() {
            if result.is_ok() {
                result = Err(e);
            }
        }
        result
    }

    fn validate_binding(code: &str) -> Result<KeyBinding, String> {
        let label = keymap::label_for(code).ok_or_else(|| format!("unsupported key: {code}"))?;
        Ok(KeyBinding {
            code: code.to_string(),
            label: label.to_string(),
        })
    }

    pub fn bind_sound_key(&self, id: &str, code: Option<String>) -> Result<(), String> {
        let _settings_guard = self.settings_op.lock().unwrap();
        let binding = match code {
            Some(code) => Some(Self::validate_binding(&code)?),
            None => None,
        };
        {
            let mut settings = self.settings.write().unwrap();
            let mut sounds = self.sounds.write().unwrap();
            let Some(index) = sounds.iter().position(|s| s.id == id) else {
                return Err("sound is no longer in the library".into());
            };
            if let Some(binding) = &binding {
                for other in sounds.iter_mut() {
                    if other.id != id
                        && other
                            .hotkey
                            .as_ref()
                            .is_some_and(|h| h.code == binding.code)
                    {
                        other.hotkey = None;
                    }
                }
                if settings
                    .stop_hotkey
                    .as_ref()
                    .is_some_and(|h| h.code == binding.code)
                {
                    settings.stop_hotkey = None;
                }
            }
            sounds[index].hotkey = binding;
        }
        self.sync_hotkey_state();
        self.save_config()
    }

    pub fn bind_stop_key(&self, code: Option<String>) -> Result<(), String> {
        let _settings_guard = self.settings_op.lock().unwrap();
        let binding = match code {
            Some(code) => Some(Self::validate_binding(&code)?),
            None => None,
        };
        {
            let mut settings = self.settings.write().unwrap();
            let mut sounds = self.sounds.write().unwrap();
            if let Some(binding) = &binding {
                for sound in sounds.iter_mut() {
                    if sound
                        .hotkey
                        .as_ref()
                        .is_some_and(|h| h.code == binding.code)
                    {
                        sound.hotkey = None;
                    }
                }
            }
            settings.stop_hotkey = binding;
        }
        self.sync_hotkey_state();
        self.save_config()
    }

    fn sync_hotkey_state(&self) {
        let bindings: Vec<(String, Option<String>)> = self
            .sounds
            .read()
            .unwrap()
            .iter()
            .map(|s| (s.id.clone(), s.hotkey.as_ref().map(|h| h.code.clone())))
            .collect();
        let stop = self
            .settings
            .read()
            .unwrap()
            .stop_hotkey
            .as_ref()
            .map(|h| h.code.clone());
        self.hotkeys.apply(&bindings, stop.as_deref());
    }

    pub fn import_files(&self, paths: &[String]) -> Vec<ImportOutcome> {
        let _library_guard = self.library_op.lock().unwrap();
        let mut outcomes = Vec::with_capacity(paths.len());
        let mut imported: Vec<(String, String, u64)> = Vec::new();
        let _ = fs::create_dir_all(&self.library_dir);
        let lib_canon = fs::canonicalize(&self.library_dir).ok();

        for raw in paths {
            let file = raw.clone();
            match self.import_one(Path::new(raw), lib_canon.as_deref()) {
                Ok((id, name, prepared)) => {
                    let duration_ms = match prepared {
                        decode::PreparedImport::Pcm(decoded) => {
                            let decoded = Arc::new(decoded);
                            let duration_ms = decoded.duration_ms;
                            self.pcm.write().unwrap().insert(id.clone(), decoded);
                            duration_ms
                        }
                        decode::PreparedImport::Stream { duration_ms } => {
                            self.pcm.write().unwrap().remove(&id);
                            duration_ms
                        }
                    };
                    imported.push((id, name, duration_ms));
                    outcomes.push(ImportOutcome {
                        file,
                        ok: true,
                        error: None,
                    });
                }
                Err(error) => outcomes.push(ImportOutcome {
                    file,
                    ok: false,
                    error: Some(error),
                }),
            }
        }

        // Update metadata once for the whole batch (folder import can be hundreds
        // of files): O(n) lookups instead of sort/dedupe after every added file.
        if !imported.is_empty() {
            {
                let mut sounds = self.sounds.write().unwrap();
                for (id, name, duration_ms) in imported {
                    if let Some(existing) = sounds.iter_mut().find(|s| s.id == id) {
                        existing.name = name;
                        existing.duration_ms = duration_ms;
                    } else {
                        sounds.push(SavedSound {
                            id,
                            name,
                            duration_ms,
                            hotkey: None,
                        });
                    }
                }
                sort_sounds(&mut sounds);
                // Re-importing a duplicate from inside the library must not leave
                // two cards with the same display name.
                ensure_unique_names(&mut sounds);
            }
            if let Err(e) = self.save_config() {
                self.notice(format!("imported sounds but could not save config: {e}"));
            }
            let _ = self.app.emit("library-changed", ());
        }
        outcomes
    }

    fn import_one(
        &self,
        src: &Path,
        lib_canon: Option<&Path>,
    ) -> Result<(String, String, decode::PreparedImport), String> {
        let meta = fs::metadata(src).map_err(|e| format!("file not accessible: {e}"))?;
        if !meta.is_file() {
            return Err("not a regular file".into());
        }
        if meta.len() > MAX_IMPORT_BYTES {
            return Err(format!(
                "file is larger than {} MiB",
                MAX_IMPORT_BYTES / (1024 * 1024)
            ));
        }
        let file_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("invalid file name")?
            .to_string();
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !decode::supported_extension(ext) {
            return Err(format!("unsupported file type: .{ext}"));
        }

        // Already inside the library folder: register in place.
        let src_canon = fs::canonicalize(src).ok();
        let already_in_library = match (&src_canon, lib_canon) {
            (Some(s), Some(l)) => s.parent() == Some(l),
            _ => false,
        };

        let (dest, dest_name) = if already_in_library {
            (src.to_path_buf(), file_name)
        } else {
            let (name, dest, mut out) = create_unique_file(&self.library_dir, &file_name)?;
            let copy_result = (|| -> Result<(), String> {
                let mut input = fs::File::open(src)
                    .map_err(|e| format!("open source: {e}"))?
                    .take(MAX_IMPORT_BYTES + 1);
                let copied =
                    std::io::copy(&mut input, &mut out).map_err(|e| format!("copy file: {e}"))?;
                if copied > MAX_IMPORT_BYTES {
                    return Err(format!(
                        "file is larger than {} MiB",
                        MAX_IMPORT_BYTES / (1024 * 1024)
                    ));
                }
                Ok(())
            })();
            drop(out);
            if let Err(e) = copy_result {
                let _ = fs::remove_file(&dest);
                return Err(e);
            }
            (dest, name)
        };

        match decode::prepare_import(&dest) {
            Ok(prepared) => {
                let name = pretty_name(&dest_name);
                Ok((dest_name, name, prepared))
            }
            Err(e) => {
                if !already_in_library {
                    let _ = fs::remove_file(&dest);
                }
                Err(e)
            }
        }
    }

    pub fn remove_sound(&self, id: &str) -> Result<(), String> {
        let _library_guard = self.library_op.lock().unwrap();
        // Hold the playback lock across deletion and state commit so a hotkey
        // cannot restart the sound mid-removal and a failed delete leaves all
        // metadata/config untouched.
        let _play_guard = self.play_op.lock().unwrap();
        if let Some(backend) = self.backend() {
            backend.stop(id);
        }
        self.tracker.stopped(id);
        // Only ever delete a direct, regular child of the library directory:
        // `file_name() == Some(id)` rejects separators and `..`, and
        // symlink_metadata avoids following a symlink out of the folder.
        if Path::new(id).file_name().and_then(|n| n.to_str()) == Some(id) {
            let path = self.sound_path(id);
            if let Ok(meta) = fs::symlink_metadata(&path) {
                if meta.file_type().is_file() {
                    fs::remove_file(&path).map_err(|e| format!("delete file: {e}"))?;
                }
            }
        }
        {
            let mut sounds = self.sounds.write().unwrap();
            sounds.retain(|s| s.id != id);
        }
        self.pcm.write().unwrap().remove(id);
        self.sync_hotkey_state();
        self.save_config()?;
        let _ = self.app.emit("library-changed", ());
        Ok(())
    }

    pub fn list_apps(&self) -> Vec<AppEntry> {
        match self.backend() {
            Some(backend) => backend.list_apps(),
            None => Vec::new(),
        }
    }

    pub fn attach_app(
        &self,
        id: &str,
        kind: AppKind,
        attach: bool,
    ) -> Result<Vec<AppEntry>, String> {
        let Some(backend) = self.backend() else {
            return Err("no audio backend is available".into());
        };
        if attach
            && kind == AppKind::Playback
            && !self.settings.read().unwrap().allow_multiple_output_apps
        {
            for app in backend.list_apps() {
                if app.kind == AppKind::Playback && app.attached && app.id != id {
                    let _ = backend.set_attached(&app.id, AppKind::Playback, false);
                }
            }
        }
        backend.set_attached(id, kind, attach)?;
        Ok(backend.list_apps())
    }

    /// Import all supported audio files from a folder chosen in the native
    /// folder picker. The walk is bounded, skips hidden entries and symlinks,
    /// and delegates copying/decoding/dedupe to `import_files`.
    pub fn import_folder(&self, folder: &str) -> Result<Vec<ImportOutcome>, String> {
        let paths = collect_audio_files(Path::new(folder))?;
        let list: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        Ok(self.import_files(&list))
    }

    /// Rescan the library folder for files added/removed outside the app.
    /// Durations are probed from headers; decoded PCM is loaded lazily when a
    /// new sound is played so a refresh never allocates the whole library.
    pub fn refresh_library(&self) -> Result<LibrarySummary, String> {
        let _library_guard = self.library_op.lock().unwrap();
        let before: HashSet<String> = self
            .sounds
            .read()
            .unwrap()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let changed = {
            let mut sounds = self.sounds.write().unwrap();
            sync_library_metadata(&mut sounds, &self.library_dir)
        };
        // Explicit refresh also invalidates cached PCM so a same-name file
        // replaced externally plays its new contents and re-detects duration.
        self.pcm.write().unwrap().clear();
        let after: Vec<String> = self
            .sounds
            .read()
            .unwrap()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let after_set: HashSet<&str> = after.iter().map(String::as_str).collect();
        let added: Vec<String> = after
            .iter()
            .filter(|id| !before.contains(*id))
            .cloned()
            .collect();
        let removed: Vec<String> = before
            .iter()
            .filter(|id| !after_set.contains(id.as_str()))
            .cloned()
            .collect();

        for id in &removed {
            self.stop_sound(id);
            self.pcm.write().unwrap().remove(id);
        }
        if !removed.is_empty() {
            self.sync_hotkey_state();
        }
        let mut save_result = Ok(());
        if changed {
            if let Err(e) = self.save_config() {
                save_result = Err(e);
            }
        }
        let _ = self.app.emit("library-changed", ());
        save_result.map(|_| LibrarySummary {
            added: added.len(),
            removed: removed.len(),
            total: after.len(),
        })
    }

    /// Remove all imported library files (direct regular files with supported
    /// audio extensions) and reset metadata/bindings for them. Files outside the
    /// library directory are never touched; symlinks and subdirs are skipped.
    pub fn clear_library(&self) -> Result<usize, String> {
        let _library_guard = self.library_op.lock().unwrap();
        self.stop_all();
        let mut removed = 0usize;
        let mut first_error: Option<String> = None;
        match fs::read_dir(&self.library_dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let Ok(file_type) = entry.file_type() else {
                        continue;
                    };
                    if !file_type.is_file() {
                        continue; // skip directories and symlinks (no follow)
                    }
                    let path = entry.path();
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if !decode::supported_extension(ext) {
                        continue;
                    }
                    match fs::remove_file(&path) {
                        Ok(()) => removed += 1,
                        Err(e) => {
                            if first_error.is_none() {
                                first_error = Some(format!("delete {}: {e}", path.display()));
                            }
                        }
                    }
                }
            }
            Err(e) => return Err(format!("read library folder: {e}")),
        }

        // Rebuild metadata from what actually remains, so a partial delete
        // failure never leaves entries pointing at missing files.
        {
            let mut sounds = self.sounds.write().unwrap();
            sync_library_metadata(&mut sounds, &self.library_dir);
        }
        let remaining: HashSet<String> = self
            .sounds
            .read()
            .unwrap()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        self.pcm
            .write()
            .unwrap()
            .retain(|id| remaining.contains(id));
        self.sync_hotkey_state();
        let save_result = self.save_config();
        let _ = self.app.emit("library-changed", ());
        if let Some(e) = first_error {
            return Err(e);
        }
        save_result?;
        Ok(removed)
    }

    pub fn export_debug(&self, path: &str) -> Result<(), String> {
        debug_export_allowed(&self.settings.read().unwrap())?;
        let report = self.build_debug_report();
        write_debug_report(path, &report)
    }

    fn build_debug_report(&self) -> String {
        let dto = self.state_dto();
        let (cache_entries, cache_bytes, cache_budget, cache_map) =
            self.pcm.read().unwrap().snapshot();
        let mut report = String::new();
        report.push_str(&format!(
            "bubu {} debug report\n",
            env!("CARGO_PKG_VERSION")
        ));
        report.push_str(&format!(
            "generated_unix: {}\n",
            diagnostics::unix_time_secs()
        ));
        report.push_str(&format!(
            "build: {} ({})\n",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            env!("CARGO_PKG_NAME")
        ));
        let exe = std::env::current_exe().ok();
        for line in diagnostics::report_metadata_lines(
            std::process::id(),
            self.started_at.elapsed().as_secs(),
            exe.as_deref(),
        ) {
            report.push_str("process: ");
            report.push_str(&line);
            report.push('\n');
        }

        report.push_str("environment:\n");
        for line in diagnostics::environment_lines() {
            report.push_str("  ");
            report.push_str(&line);
            report.push('\n');
        }
        report.push_str("tools:\n");
        for line in diagnostics::tool_versions() {
            report.push_str("  ");
            report.push_str(&line);
            report.push('\n');
        }
        report.push_str("memory:\n");
        for line in diagnostics::process_memory_lines() {
            report.push_str("  ");
            report.push_str(&line);
            report.push('\n');
        }

        let config_state = match fs::symlink_metadata(&self.config_path) {
            Ok(meta) if meta.file_type().is_file() => format!("present ({} bytes)", meta.len()),
            Ok(_) => "not a regular file".into(),
            Err(_) => "missing".into(),
        };
        report.push_str(&format!(
            "config: {:?} | {config_state}\n",
            self.config_path
        ));
        let library_state = match fs::symlink_metadata(&self.library_dir) {
            Ok(meta) if meta.file_type().is_dir() => "directory",
            Ok(_) => "not a directory",
            Err(_) => "missing",
        };
        let disk_bytes: u64 = dto
            .sounds
            .iter()
            .filter_map(|s| fs::symlink_metadata(self.sound_path(&s.id)).ok())
            .filter(|meta| meta.file_type().is_file())
            .map(|meta| meta.len())
            .fold(0u64, u64::saturating_add);
        report.push_str(&format!(
            "library: {:?} | {library_state} | sounds={} | bytes={} | pcm_cache={} files {:.2}/{:.2} MiB \
             | stream_threshold={} ms | import_cap={} MiB\n",
            self.library_dir,
            dto.sounds.len(),
            disk_bytes,
            cache_entries,
            cache_bytes as f64 / (1024.0 * 1024.0),
            cache_budget as f64 / (1024.0 * 1024.0),
            decode::STREAM_THRESHOLD_MS,
            MAX_IMPORT_BYTES / (1024 * 1024)
        ));

        report.push_str("settings:\n");
        for line in serde_json::to_string_pretty(&dto.settings)
            .unwrap_or_default()
            .lines()
        {
            report.push_str("  ");
            report.push_str(line);
            report.push('\n');
        }

        report.push_str(&format!(
            "backend: label={} available={} active_kind={:?} configured_pref={} startup_pref={} \
             virtual_sink={:?} virtual_mic={:?} default_mic={:?} mic_passthrough={}\n",
            dto.backend.label,
            dto.backend.available,
            dto.backend.kind,
            dto.settings.backend,
            dto.backend.preference,
            dto.backend.virtual_sink,
            dto.backend.virtual_mic,
            dto.backend.default_mic,
            dto.backend.mic_passthrough
        ));
        if let Some(err) = &dto.backend.error {
            report.push_str(&format!("  error: {}\n", diagnostics::one_line(err)));
        }
        report.push_str("backend diagnostics:\n");
        if let Some(backend) = self.backend() {
            for line in backend.diagnostics() {
                report.push_str("  ");
                report.push_str(&diagnostics::one_line(&line));
                report.push('\n');
            }
        } else {
            report.push_str("  (backend not running)\n");
        }
        report.push_str("pulse/pactl info:\n");
        for line in diagnostics::pactl_server_info() {
            report.push_str("  ");
            report.push_str(&line);
            report.push('\n');
        }

        let bound_sounds = dto.sounds.iter().filter(|s| s.hotkey.is_some()).count();
        report.push_str(&format!(
            "hotkeys: status={} detail={:?} bound_sounds={} stop_bound={}\n",
            dto.hotkeys.status,
            diagnostics::one_line(&dto.hotkeys.detail),
            bound_sounds,
            dto.settings.stop_hotkey.is_some()
        ));
        report.push_str(&format!("now_playing ({}):\n", dto.now_playing.len()));
        for now in &dto.now_playing {
            report.push_str(&format!("  - id={:?} name={:?}\n", now.sound_id, now.name));
        }
        report.push_str(&format!(
            "sounds ({}, {} bytes on disk):\n",
            dto.sounds.len(),
            disk_bytes
        ));
        for s in &dto.sounds {
            let path = self.sound_path(&s.id);
            let file_state = match fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_file() => format!("{} bytes", meta.len()),
                Ok(meta) if meta.file_type().is_symlink() => "symlink (ignored)".into(),
                Ok(_) => "not a regular file".into(),
                Err(e) => format!("missing ({:?})", e.kind()),
            };
            let hotkey = s
                .hotkey
                .as_ref()
                .map(|h| format!("{} [{}]", h.code, h.label))
                .unwrap_or_else(|| "-".into());
            let cache_state = match cache_map.get(&s.id) {
                Some(bytes) => format!("cached {} KiB", bytes / 1024),
                None if s.duration_ms > decode::STREAM_THRESHOLD_MS => "stream on demand".into(),
                None => "not cached".into(),
            };
            let playing = if dto.now_playing.iter().any(|n| n.sound_id == s.id) {
                " | playing"
            } else {
                ""
            };
            report.push_str(&format!(
                "  - id={:?} | name={:?} | {} ms | hotkey={} | file={} | cache={}{}\n",
                s.id, s.name, s.duration_ms, hotkey, file_state, cache_state, playing
            ));
        }

        let apps = self.list_apps();
        report.push_str(&format!("applications ({}):\n", apps.len()));
        for a in apps {
            report.push_str(&format!(
                "  - [{:?}] name={:?} id={:?} attached={} binary={:?} pid={:?}\n",
                a.kind, a.name, a.id, a.attached, a.binary, a.pid
            ));
        }
        report
    }

    pub fn shutdown(&self) {
        self.tracker.shutdown();
        if let Some(backend) = self.backend() {
            backend.shutdown();
        }
    }
}

/// Export is gated by the explicit Debug setting. Kept pure so the refusal
/// path is unit-testable without a running Tauri app.
fn debug_export_allowed(settings: &Settings) -> Result<(), String> {
    if settings.debug_export {
        Ok(())
    } else {
        Err("debug export is disabled in settings".into())
    }
}

/// Write a debug report without following symlinks. Existing regular files are
/// truncated; symlinks/FIFOs are rejected (O_NOFOLLOW) so a malicious path can
/// never redirect the write outside the user-chosen file.
fn write_debug_report(path: &str, report: &str) -> Result<(), String> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    // Validate the opened descriptor itself (not a prior stat) before truncating
    // or writing, so a symlink/FIFO/device swap cannot redirect the report.
    let mut file = opts
        .open(path)
        .map_err(|e| format!("open debug report: {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("inspect debug report: {e}"))?;
    if !meta.is_file() {
        return Err("debug report path must be a regular file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("secure debug report: {e}"))?;
    }
    file.set_len(0)
        .map_err(|e| format!("truncate debug report: {e}"))?;
    file.write_all(report.as_bytes())
        .map_err(|e| format!("write debug report: {e}"))
}

/// Remove metadata whose file vanished and add supported audio files found
/// directly in the library folder. Symlinks and subdirectories are ignored.
/// Returns true when the sound list changed.
fn sync_library_metadata(sounds: &mut Vec<SavedSound>, library_dir: &Path) -> bool {
    let mut scan_ids: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(library_dir) {
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_file() {
                continue; // no symlink following, no subdirectories
            }
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !decode::supported_extension(ext) {
                continue;
            }
            if let Some(id) = path.file_name().and_then(|n| n.to_str()) {
                scan_ids.push(id.to_string());
            }
        }
    }
    scan_ids.sort();

    let before_len = sounds.len();
    let present: HashSet<&str> = scan_ids.iter().map(String::as_str).collect();
    sounds.retain(|s| present.contains(s.id.as_str()));
    let mut changed = sounds.len() != before_len;

    let mut known: HashSet<String> = sounds.iter().map(|s| s.id.clone()).collect();
    for id in &scan_ids {
        if !known.contains(id.as_str()) {
            sounds.push(SavedSound {
                id: id.clone(),
                name: pretty_name(id),
                duration_ms: 0,
                hotkey: None,
            });
            known.insert(id.clone());
            changed = true;
        }
    }
    // Existing configs predate the cached duration field; fill missing
    // durations from container headers without decoding any PCM.
    // Refresh cached durations from headers for every entry; this catches
    // externally replaced files whose duration changed (and old configs
    // that predate the duration field).
    for sound in sounds.iter_mut() {
        if let Some(ms) =
            decode::probe_duration_ms(&library_dir.join(&sound.id)).filter(|ms| *ms > 0)
        {
            if ms != sound.duration_ms {
                sound.duration_ms = ms;
                changed = true;
            }
        }
    }
    sort_sounds(sounds);
    if ensure_unique_names(sounds) {
        changed = true;
    }
    changed
}

fn sort_sounds(sounds: &mut [SavedSound]) {
    sounds.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Make display names unambiguous (e.g. `tone.mka` + `tone.wav`):
/// later duplicates get their extension appended. Returns true if any name changed.
fn ensure_unique_names(sounds: &mut [SavedSound]) -> bool {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut changed = false;
    for sound in sounds.iter_mut() {
        if used.insert(sound.name.clone()) {
            continue;
        }
        let ext = Path::new(&sound.id)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        let base = sound.name.clone();
        let mut candidate = if ext.is_empty() {
            format!("{base} (2)")
        } else {
            format!("{base} ({ext})")
        };
        let mut n = 2;
        while !used.insert(candidate.clone()) {
            candidate = format!("{base} ({ext}-{n})");
            n += 1;
        }
        sound.name = candidate;
        changed = true;
    }
    changed
}

fn pretty_name(id: &str) -> String {
    let path = Path::new(id);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(id);
    let cleaned = stem.replace('_', " ");
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        id.to_string()
    } else {
        cleaned.to_string()
    }
}

/// Recursively collect supported audio files from a user-selected folder.
/// Hard limits keep a mistaken pick (e.g. `~`) from stalling the UI:
/// depth 8, 1000 directories, 500 audio files. Hidden entries and symlinks
/// are never followed.
fn collect_audio_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    const MAX_DEPTH: usize = 8;
    const MAX_DIRS: usize = 1000;
    const MAX_FILES: usize = 500;

    let meta = fs::metadata(root).map_err(|e| format!("folder not accessible: {e}"))?;
    if !meta.is_dir() {
        return Err("selected path is not a folder".into());
    }

    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut dirs_seen = 0usize;
    let mut files = Vec::new();

    while let Some((dir, depth)) = stack.pop() {
        dirs_seen += 1;
        if dirs_seen > MAX_DIRS {
            return Err(format!(
                "folder has more than {MAX_DIRS} subfolders; pick a smaller folder"
            ));
        }
        let entries =
            fs::read_dir(&dir).map_err(|e| format!("read folder {}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            if file_type.is_dir() {
                if depth < MAX_DEPTH {
                    if dirs_seen.saturating_add(stack.len()) >= MAX_DIRS {
                        return Err(format!(
                            "folder has more than {MAX_DIRS} subfolders; pick a smaller folder"
                        ));
                    }
                    stack.push((entry.path(), depth + 1));
                }
            } else if file_type.is_file() {
                let ext = entry.path();
                let ext = ext.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !decode::supported_extension(ext) {
                    continue;
                }
                if files.len() >= MAX_FILES {
                    return Err(format!(
                        "folder has more than {MAX_FILES} audio files; pick a smaller folder"
                    ));
                }
                files.push(entry.path());
            }
        }
    }

    files.sort();
    Ok(files)
}

/// Atomically reserve a new library filename with `create_new` + `O_NOFOLLOW`,
/// so a concurrent file or a symlink can never be overwritten.
fn create_unique_file(
    library_dir: &Path,
    file_name: &str,
) -> Result<(String, PathBuf, fs::File), String> {
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let ext = path.extension().and_then(|e| e.to_str());
    for n in 1..=9999 {
        let candidate = if n == 1 {
            file_name.to_string()
        } else {
            match ext {
                Some(ext) => format!("{stem}-{n}.{ext}"),
                None => format!("{stem}-{n}"),
            }
        };
        let dest = library_dir.join(&candidate);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        match opts.open(&dest) {
            Ok(file) => return Ok((candidate, dest, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("create library file: {e}")),
        }
    }
    Err("too many files with that name in the library".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_names_clean_underscores() {
        assert_eq!(pretty_name("air_horn.mp3"), "air horn");
        assert_eq!(pretty_name("boom.wav"), "boom");
    }

    #[test]
    fn unique_destination_appends_counter() {
        let dir = std::env::temp_dir().join(format!("bubu-lib-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("clip.mp3"), b"x").unwrap();
        let (name, path, file) = create_unique_file(&dir, "clip.mp3").unwrap();
        drop(file);
        assert_eq!(name, "clip-2.mp3");
        assert_eq!(path, dir.join("clip-2.mp3"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn unique_destination_never_follows_symlinks() {
        let dir = std::env::temp_dir().join(format!("bubu-lib-symlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("outside.mp3");
        std::os::unix::fs::symlink(&target, dir.join("clip.mp3")).unwrap();
        let (name, path, file) = create_unique_file(&dir, "clip.mp3").unwrap();
        drop(file);
        assert_eq!(name, "clip-2.mp3");
        assert_eq!(path, dir.join("clip-2.mp3"));
        assert!(!target.exists(), "symlink target must never be created");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_library_metadata_adds_removes_and_ignores_symlinks() {
        let dir = std::env::temp_dir().join(format!("bubu-sync-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("nested")).unwrap();
        fs::write(dir.join("a.wav"), b"x").unwrap();
        fs::write(dir.join("b.wav"), b"x").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        fs::write(dir.join("nested").join("c.wav"), b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("a.wav"), dir.join("link.wav")).unwrap();

        let mut sounds = vec![SavedSound {
            id: "gone.mp3".into(),
            name: "gone".into(),
            duration_ms: 0,
            hotkey: None,
        }];
        assert!(sync_library_metadata(&mut sounds, &dir));
        let ids: Vec<&str> = sounds.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["a.wav", "b.wav"]);
        assert!(
            !sync_library_metadata(&mut sounds, &dir),
            "second scan must be a no-op"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_audio_files_skips_hidden_symlinks_and_unsupported() {
        let dir = std::env::temp_dir().join(format!("bubu-folder-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("nested")).unwrap();
        fs::write(dir.join("a.wav"), b"x").unwrap();
        fs::write(dir.join("clip.MP3"), b"x").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        fs::write(dir.join(".hidden.wav"), b"x").unwrap();
        fs::write(dir.join("nested").join("b.flac"), b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("a.wav"), dir.join("link.wav")).unwrap();

        let files = collect_audio_files(&dir).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.wav", "clip.MP3", "nested/b.flac"]);
        assert!(collect_audio_files(&dir.join("a.wav")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn debug_export_refuses_when_setting_is_off() {
        let mut settings = Settings::default();
        assert!(!settings.debug_export);
        assert!(debug_export_allowed(&settings).is_err());
        settings.debug_export = true;
        assert!(debug_export_allowed(&settings).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn debug_report_refuses_symlinks_and_writes_regular_files() {
        let dir = std::env::temp_dir().join(format!("bubu-debug-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.txt");
        let link = dir.join("report.txt");
        fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(write_debug_report(link.to_str().unwrap(), "overwrite").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        let normal = dir.join("normal.txt");
        write_debug_report(normal.to_str().unwrap(), "report-body").unwrap();
        assert_eq!(fs::read_to_string(&normal).unwrap(), "report-body");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&normal).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pcm_cache_caps_bytes_and_evicts_least_recently_used() {
        fn clip(samples: usize) -> Arc<Decoded> {
            Arc::new(Decoded {
                pcm: Arc::new(vec![0.0; samples]),
                frames: samples / 2,
                duration_ms: 0,
            })
        }
        let mut cache = PcmCache {
            budget: 32, // two 4-f32 (16-byte) clips
            ..PcmCache::default()
        };
        cache.insert("a".into(), clip(4));
        cache.insert("b".into(), clip(4));
        assert!(cache.contains("a") && cache.contains("b"));
        let _ = cache.get("a"); // make "a" more recent than "b"
        cache.insert("c".into(), clip(4));
        assert!(cache.contains("a") && cache.contains("c"));
        assert!(
            !cache.contains("b"),
            "least recently used clip must be evicted"
        );
        assert!(cache.bytes <= cache.budget);
        cache.insert("oversized".into(), clip(16)); // 64 bytes > budget
        assert!(!cache.contains("oversized"));
        cache.remove("a");
        assert!(!cache.contains("a") && cache.bytes == 16);
    }
}
