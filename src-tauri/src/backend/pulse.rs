use super::{AppEntry, AppKind, AudioBackend, BackendInfo, StartConfig};
use crate::audio::decode::{PlaybackClip, SAMPLE_RATE};
use crate::audio::mixer::{Mixer, Target};

use libpulse_binding::def::BufferAttr;
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::Direction;
use libpulse_simple_binding::Simple;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

type SharedMixer = Arc<(Mutex<Mixer>, Condvar)>;

const SINK_NAME: &str = "bubu_sink";

#[derive(Default)]
struct ModuleIds {
    null_sink: Option<u32>,
    loopback: Option<u32>,
    remap: Option<u32>,
}

pub struct PulseBackend {
    mixer: SharedMixer,
    stop: Arc<AtomicBool>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    info: Arc<Mutex<BackendInfo>>,
    modules: Mutex<ModuleIds>,
    virtual_source: String,
    default_source: String,
    shutdown_done: AtomicBool,
}

impl Drop for PulseBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl AudioBackend for PulseBackend {
    fn info(&self) -> BackendInfo {
        self.info.lock().unwrap().clone()
    }

    fn play(&self, sound_id: &str, clip: PlaybackClip) -> Result<(), String> {
        // Stream decoder startup happens before taking the mixer lock so the
        // PulseAudio writer thread is never blocked by file I/O.
        let clip = clip.prepare()?;
        {
            let mut mixer = self.mixer.0.lock().unwrap();
            mixer.play(sound_id.to_string(), clip);
        }
        self.mixer.1.notify_all();
        Ok(())
    }

    fn stop(&self, sound_id: &str) {
        self.mixer.0.lock().unwrap().stop_sound(sound_id);
    }

    fn stop_all(&self) {
        self.mixer.0.lock().unwrap().stop_all();
    }

    fn set_volumes(&self, local: u8, remote: u8) {
        self.mixer.0.lock().unwrap().set_volumes(local, remote);
    }

    fn set_overlap(&self, allow: bool) {
        self.mixer.0.lock().unwrap().set_overlap(allow);
    }

    fn set_mic_passthrough(&self, enabled: bool) -> Result<(), String> {
        let currently = self.info.lock().unwrap().mic_passthrough;
        if currently == enabled {
            return Ok(());
        }
        let mut modules = self.modules.lock().unwrap();
        if enabled {
            // Query the live default source instead of trusting the startup
            // snapshot; never loop bubu's own virtual source back into itself.
            let source = self
                .physical_source()
                .ok_or("no physical microphone is available for monitor loopback")?;
            let id = load_loopback(&source)?;
            modules.loopback = Some(id);
            self.info.lock().unwrap().mic_passthrough = true;
        } else {
            if let Some(&id) = modules.loopback.as_ref() {
                // Only clear the id after pactl confirms the module is gone; on
                // failure keep it so shutdown/retry can still unload it.
                unload_module(id)?;
                modules.loopback = None;
            }
            self.info.lock().unwrap().mic_passthrough = false;
        }
        Ok(())
    }

    fn list_apps(&self) -> Vec<AppEntry> {
        match self.list_apps_inner() {
            Ok(list) => list,
            Err(e) => {
                eprintln!("bubu: PulseAudio app scan failed: {e}");
                Vec::new()
            }
        }
    }

    fn set_attached(&self, id: &str, kind: AppKind, attached: bool) -> Result<(), String> {
        let index = id
            .strip_prefix("pa:")
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(|| "unknown PulseAudio application id".to_string())?;
        match kind {
            AppKind::Playback => {
                if attached {
                    pactl(&["move-sink-input", &index.to_string(), SINK_NAME])?;
                } else {
                    let default_sink = pactl(&["get-default-sink"])?;
                    let target = if default_sink == SINK_NAME {
                        first_other_sink().ok_or("no other output device is available")?
                    } else {
                        default_sink
                    };
                    pactl(&["move-sink-input", &index.to_string(), &target])?;
                }
            }
            AppKind::Recording => {
                if attached {
                    pactl(&[
                        "move-source-output",
                        &index.to_string(),
                        &self.virtual_source,
                    ])?;
                } else {
                    let target = self
                        .physical_source()
                        .ok_or("no other microphone is available")?;
                    pactl(&["move-source-output", &index.to_string(), &target])?;
                }
            }
        }
        Ok(())
    }

    fn diagnostics(&self) -> Vec<String> {
        let info = self.info.lock().unwrap().clone();
        let modules = self.modules.lock().unwrap();
        let threads = self.threads.lock().unwrap().len();
        let mixer = self.mixer.0.lock().unwrap().diagnostics();
        vec![
            format!(
                "modules: null_sink={:?} remap={:?} loopback={:?}",
                modules.null_sink, modules.remap, modules.loopback
            ),
            format!(
                "virtual_source={:?} startup_default_source={:?} default_mic={:?}",
                self.virtual_source, self.default_source, info.default_mic
            ),
            format!(
                "player_threads={threads} mic_passthrough={}",
                info.mic_passthrough
            ),
            format!("mixer: {mixer}"),
        ]
    }

    fn shutdown(&self) {
        if self.shutdown_done.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop.store(true, Ordering::SeqCst);
        // Wake players parked on the empty-mixer condvar so shutdown joins fast.
        {
            let _mixer = self.mixer.0.lock().unwrap();
            self.mixer.1.notify_all();
        }
        let threads = std::mem::take(&mut *self.threads.lock().unwrap());
        for t in threads {
            let _ = t.join();
        }
        let mut modules = self.modules.lock().unwrap();
        if let Some(id) = modules.loopback.take() {
            let _ = unload_module(id);
        }
        if let Some(id) = modules.remap.take() {
            let _ = unload_module(id);
        }
        if let Some(id) = modules.null_sink.take() {
            let _ = unload_module(id);
        }
    }
}

impl PulseBackend {
    /// Current physical input device: prefers the live default source, falling
    /// back to any non-bubu source when the default is bubu's virtual mic.
    fn physical_source(&self) -> Option<String> {
        let current =
            pactl(&["get-default-source"]).unwrap_or_else(|_| self.default_source.clone());
        if !current.is_empty()
            && current != self.virtual_source
            && !current.starts_with("bubu")
            && current != format!("{SINK_NAME}.monitor")
        {
            Some(current)
        } else {
            first_other_source()
        }
    }

    fn list_apps_inner(&self) -> Result<Vec<AppEntry>, String> {
        // One `pactl -f json list` snapshot instead of four subprocesses per
        // poll; the settings panel refreshes this while focused.
        let data = pactl_json(&["list"])?;
        let sinks = data
            .get("sinks")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let sources = data
            .get("sources")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let sink_inputs = data
            .get("sink_inputs")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let source_outputs = data
            .get("source_outputs")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let sink_name = |idx: u64| -> String {
            sinks
                .iter()
                .find(|s| s["index"].as_u64() == Some(idx))
                .and_then(|s| s["name"].as_str())
                .unwrap_or("")
                .to_string()
        };
        let source_name = |idx: u64| -> String {
            sources
                .iter()
                .find(|s| s["index"].as_u64() == Some(idx))
                .and_then(|s| s["name"].as_str())
                .unwrap_or("")
                .to_string()
        };

        let mut out = Vec::new();

        for item in sink_inputs {
            let app_name = item["properties"]["application.name"]
                .as_str()
                .unwrap_or("")
                .trim();
            if app_name.is_empty() || app_name == "bubu" {
                continue;
            }
            let index = item["index"].as_u64().unwrap_or(0);
            let sink = sink_name(item["sink"].as_u64().unwrap_or(0));
            out.push(AppEntry {
                id: format!("pa:{index}"),
                kind: AppKind::Playback,
                name: app_name.to_string(),
                binary: non_empty(item["properties"]["application.process.binary"].as_str()),
                pid: item["properties"]["application.process.id"]
                    .as_str()
                    .and_then(|s| s.parse().ok()),
                attached: sink == SINK_NAME,
            });
        }

        for item in source_outputs {
            // Module-internal capture streams (e.g. loopback / peak detection) have no client.
            if item["client"].is_null() {
                continue;
            }
            let app_name = item["properties"]["application.name"]
                .as_str()
                .unwrap_or("")
                .trim();
            if app_name.is_empty() || app_name == "bubu" {
                continue;
            }
            let index = item["index"].as_u64().unwrap_or(0);
            let source = source_name(item["source"].as_u64().unwrap_or(0));
            out.push(AppEntry {
                id: format!("pa:{index}"),
                kind: AppKind::Recording,
                name: app_name.to_string(),
                binary: non_empty(item["properties"]["application.process.binary"].as_str()),
                pid: item["properties"]["application.process.id"]
                    .as_str()
                    .and_then(|s| s.parse().ok()),
                attached: source == self.virtual_source,
            });
        }

        out.sort_by(|a, b| {
            let order = |k: AppKind| match k {
                AppKind::Playback => 0,
                AppKind::Recording => 1,
            };
            order(a.kind)
                .cmp(&order(b.kind))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.filter(|v| !v.is_empty()).map(str::to_string)
}

fn pactl(args: &[&str]) -> Result<String, String> {
    let cmd = args.first().copied().unwrap_or("");
    let out = crate::backend::run_command_timeout("pactl", args, crate::backend::PACTL_TIMEOUT)
        .map_err(|e| format!("pactl {cmd} failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "pactl {cmd} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn pactl_json(args: &[&str]) -> Result<serde_json::Value, String> {
    let mut full = Vec::with_capacity(args.len() + 2);
    full.push("-f");
    full.push("json");
    full.extend_from_slice(args);
    let text = pactl(&full)?;
    serde_json::from_str(&text).map_err(|e| format!("parse pactl json: {e}"))
}

fn load_module(name: &str, args: &[&str]) -> Result<u32, String> {
    let mut full = vec!["load-module", name];
    full.extend_from_slice(args);
    let out = pactl(&full)?;
    out.trim()
        .parse::<u32>()
        .map_err(|e| format!("unexpected pactl module id '{out}': {e}"))
}

fn unload_module(id: u32) -> Result<(), String> {
    pactl(&["unload-module", &id.to_string()]).map(|_| ())
}

fn load_loopback(default_source: &str) -> Result<u32, String> {
    load_module(
        "module-loopback",
        &[
            &format!("source={default_source}"),
            &format!("sink={SINK_NAME}"),
            "source_dont_move=true",
            "sink_dont_move=true",
        ],
    )
}

fn first_other_sink() -> Option<String> {
    let sinks = pactl_json(&["list", "sinks"]).ok()?;
    sinks
        .as_array()?
        .iter()
        .filter_map(|s| s["name"].as_str())
        .find(|name| *name != SINK_NAME)
        .map(str::to_string)
}

fn first_other_source() -> Option<String> {
    let sources = pactl_json(&["list", "sources"]).ok()?;
    sources
        .as_array()?
        .iter()
        .find(|s| {
            let Some(name) = s["name"].as_str() else {
                return false;
            };
            !name.starts_with("bubu")
                && !name.ends_with(".monitor")
                && s["monitor_of_sink"].is_null()
        })
        .and_then(|s| s["name"].as_str())
        .map(str::to_string)
}

/// Only unload modules bubu itself creates (exact module type + name), so a
/// user's own loopback/remap mentioning bubu_sink isn't destroyed on startup.
fn is_bubu_module(name: &str, args: &str) -> bool {
    let has_arg = |wanted: &str| args.split_whitespace().any(|arg| arg == wanted);
    match name {
        "module-null-sink" => has_arg("sink_name=bubu_sink"),
        "module-remap-source" => has_arg("source_name=bubu_mic"),
        "module-loopback" => has_arg("sink=bubu_sink"),
        _ => false,
    }
}

fn cleanup_stale_modules() {
    let Ok(text) = pactl(&["list", "short", "modules"]) else {
        return;
    };
    for line in text.lines() {
        let mut cols = line.split('\t');
        let (Some(id), Some(name), Some(args)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        if is_bubu_module(name.trim(), args) {
            if let Ok(id) = id.trim().parse::<u32>() {
                let _ = unload_module(id);
            }
        }
    }
}

pub fn start(cfg: StartConfig) -> Result<Box<dyn AudioBackend>, String> {
    // Probe the server first so a missing PulseAudio gives a readable error.
    pactl(&["get-default-sink"]).map_err(|e| format!("PulseAudio is not reachable: {e}"))?;
    let default_source =
        pactl(&["get-default-source"]).map_err(|e| format!("PulseAudio is not reachable: {e}"))?;

    cleanup_stale_modules();

    let null_sink = load_module(
        "module-null-sink",
        &[
            "sink_name=bubu_sink",
            "rate=48000",
            "channels=2",
            r#"sink_properties=device.description="bubu Virtual Sink""#,
        ],
    )
    .map_err(|e| format!("load virtual sink module: {e}"))?;

    // A dedicated remapped source gives apps a clean "bubu Virtual Microphone" input.
    let (virtual_source, remap) = match load_module(
        "module-remap-source",
        &[
            "master=bubu_sink.monitor",
            "source_name=bubu_mic",
            r#"source_properties=device.description="bubu Virtual Microphone""#,
        ],
    ) {
        Ok(id) => ("bubu_mic".to_string(), Some(id)),
        Err(e) => {
            eprintln!("bubu: module-remap-source unavailable ({e}); using bubu_sink.monitor");
            ("bubu_sink.monitor".to_string(), None)
        }
    };

    let mut mic_passthrough = false;
    let loopback = if cfg.mic_passthrough {
        match load_loopback(&default_source) {
            Ok(id) => {
                mic_passthrough = true;
                Some(id)
            }
            Err(e) => {
                eprintln!("bubu: microphone loopback failed: {e}");
                None
            }
        }
    } else {
        None
    };

    let mixer: SharedMixer = Arc::new((
        Mutex::new(Mixer::new(
            cfg.local_volume,
            cfg.remote_volume,
            cfg.allow_overlap,
        )),
        Condvar::new(),
    ));
    let stop = Arc::new(AtomicBool::new(false));

    let mut threads: Vec<thread::JoinHandle<()>> = Vec::new();
    for (device, target, label) in [
        (None, Target::Local, "local"),
        (Some(SINK_NAME.to_string()), Target::Remote, "remote"),
    ] {
        let mixer = mixer.clone();
        let thread_stop = stop.clone();
        let handle = match thread::Builder::new()
            .name(format!("bubu-pulse-{label}"))
            .spawn(move || run_player(device, target, mixer, thread_stop))
        {
            Ok(handle) => handle,
            Err(e) => {
                // Roll back every module created above; never leave stale sinks.
                stop.store(true, Ordering::SeqCst);
                for t in threads {
                    let _ = t.join();
                }
                if let Some(id) = loopback {
                    let _ = unload_module(id);
                }
                if let Some(id) = remap {
                    let _ = unload_module(id);
                }
                let _ = unload_module(null_sink);
                return Err(format!("spawn PulseAudio player: {e}"));
            }
        };
        threads.push(handle);
    }

    let info = BackendInfo {
        kind: Some("pulseaudio".into()),
        label: "PulseAudio".into(),
        virtual_sink: Some("bubu Virtual Sink".into()),
        virtual_mic: Some("bubu Virtual Microphone".into()),
        default_mic: Some(default_source.clone()),
        mic_passthrough,
    };

    Ok(Box::new(PulseBackend {
        mixer,
        stop,
        threads: Mutex::new(threads),
        info: Arc::new(Mutex::new(info)),
        modules: Mutex::new(ModuleIds {
            null_sink: Some(null_sink),
            loopback,
            remap,
        }),
        virtual_source,
        default_source,
        shutdown_done: AtomicBool::new(false),
    }))
}

fn record_error(last: &mut Option<String>, msg: String) {
    if last.as_deref() != Some(msg.as_str()) {
        eprintln!("bubu: {msg}");
        *last = Some(msg);
    }
}

fn run_player(device: Option<String>, target: Target, mixer: SharedMixer, stop: Arc<AtomicBool>) {
    let mut last_error: Option<String> = None;
    let spec = Spec {
        format: Format::F32le,
        channels: 2,
        rate: SAMPLE_RATE,
    };
    // 20 ms target buffer with 5 ms request/write blocks: enough slack for a
    // loaded desktop while keeping hotkey-to-sound latency low.
    let attr = BufferAttr {
        maxlength: 38_400, // 4800 frames = 100 ms safety cap
        tlength: 7_680,    // 960 frames = 20 ms target
        prebuf: 3_840,     // 480 frames = 10 ms prebuffer
        minreq: 1_920,     // 240 frames = 5 ms request granularity
        fragsize: u32::MAX,
    };
    const FRAMES: usize = 256; // 5.3 ms per write at 48 kHz
    let mut buf = vec![0f32; FRAMES * 2];

    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let simple = match Simple::new(
            None,
            "bubu",
            Direction::Playback,
            device.as_deref(),
            "soundboard",
            &spec,
            None,
            Some(&attr),
        ) {
            Ok(simple) => {
                last_error = None;
                simple
            }
            Err(e) => {
                record_error(
                    &mut last_error,
                    format!(
                        "PulseAudio playback stream ({:?}) failed: {e:?}",
                        device.as_deref().unwrap_or("default")
                    ),
                );
                thread::sleep(Duration::from_millis(300));
                continue;
            }
        };

        loop {
            if stop.load(Ordering::SeqCst) {
                let _ = simple.drain();
                return;
            }
            let should_exit = {
                let (lock, wake) = mixer.as_ref();
                let mut m = lock.lock().unwrap();
                // Don't mix/write silence at 375 writes/s while idle; park until
                // a sound is queued (play notifies) or shutdown wakes us.
                while m.is_empty() && !stop.load(Ordering::SeqCst) {
                    let (guard, _) = wake.wait_timeout(m, Duration::from_millis(500)).unwrap();
                    m = guard;
                }
                if stop.load(Ordering::SeqCst) {
                    true
                } else {
                    m.mix(target, &mut buf);
                    false
                }
            };
            if should_exit {
                let _ = simple.drain();
                return;
            }
            // SAFETY: f32 has no padding bytes and the buffer is alive across the call.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    buf.as_ptr() as *const u8,
                    std::mem::size_of_val(&buf[..]),
                )
            };
            if let Err(e) = simple.write(bytes) {
                record_error(&mut last_error, format!("PulseAudio write failed: {e:?}"));
                break;
            }
        }
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_pulse_modules_are_cleaned_up() {
        assert!(is_bubu_module(
            "module-null-sink",
            "sink_name=bubu_sink rate=48000"
        ));
        assert!(is_bubu_module(
            "module-remap-source",
            "master=bubu_sink.monitor source_name=bubu_mic"
        ));
        assert!(is_bubu_module(
            "module-loopback",
            "source=alsa_input.mic sink=bubu_sink source_dont_move=true"
        ));
        assert!(!is_bubu_module(
            "module-loopback",
            "source=alsa_input.mic sink=alsa_output.hdmi"
        ));
        assert!(!is_bubu_module(
            "module-null-sink",
            "sink_name=bubu_sink_other"
        ));
        assert!(!is_bubu_module("module-always-sink", ""));
    }
}
