pub mod pipewire;
pub mod pulse;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::audio::decode::PlaybackClip;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    PipeWire,
    PulseAudio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppKind {
    Playback,
    Recording,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppEntry {
    pub id: String,
    pub kind: AppKind,
    pub name: String,
    pub binary: Option<String>,
    pub pid: Option<u32>,
    pub attached: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackendInfo {
    pub kind: Option<String>,
    pub label: String,
    pub virtual_sink: Option<String>,
    pub virtual_mic: Option<String>,
    pub default_mic: Option<String>,
    pub mic_passthrough: bool,
}

impl BackendInfo {
    pub fn unavailable() -> Self {
        Self {
            kind: None,
            label: "No audio backend".into(),
            virtual_sink: None,
            virtual_mic: None,
            default_mic: None,
            mic_passthrough: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartConfig {
    pub local_volume: u8,
    pub remote_volume: u8,
    pub allow_overlap: bool,
    pub mic_passthrough: bool,
}

pub trait AudioBackend: Send + Sync {
    fn info(&self) -> BackendInfo;
    fn play(&self, sound_id: &str, clip: PlaybackClip) -> Result<(), String>;
    fn stop(&self, sound_id: &str);
    fn stop_all(&self);
    fn set_volumes(&self, local: u8, remote: u8);
    fn set_overlap(&self, allow: bool);
    fn set_mic_passthrough(&self, enabled: bool) -> Result<(), String>;
    fn list_apps(&self) -> Vec<AppEntry>;
    fn set_attached(&self, id: &str, kind: AppKind, attached: bool) -> Result<(), String>;
    fn shutdown(&self);
    /// Plain-text engine state lines for the user-triggered debug report.
    fn diagnostics(&self) -> Vec<String>;
}

fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Every pactl invocation is bounded: a wedged/absent daemon must never hang a
/// UI refresh, app attach, settings save or shutdown. Real calls answer in ms.
pub(crate) const PACTL_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_COMMAND_OUTPUT: u64 = 4 * 1024 * 1024;

/// Run `program args...` with a hard timeout, draining stdout/stderr on reader
/// threads so large output cannot deadlock the pipe. On timeout the whole
/// process group is killed and reaped; this works even when the command spawns
/// helper children. Output is capped at 4 MiB per stream (kept for diagnostics).
pub(crate) fn run_command_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| format!("run {program}: {e}"))?;
    let pid = child.id();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("capture {program} stdout"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| format!("capture {program} stderr"))?;
    let drain = |pipe: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let mut limited = pipe.take(MAX_COMMAND_OUTPUT);
            let _ = limited.read_to_end(&mut buf);
            // Keep draining anything over the cap so the child never blocks.
            let _ = std::io::copy(&mut limited.into_inner(), &mut std::io::sink());
            buf
        })
    };
    let out_thread = drain(Box::new(stdout));
    let err_thread = drain(Box::new(stderr));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    #[cfg(unix)]
                    // SAFETY: negative pid targets only our new process group.
                    unsafe {
                        libc::kill(-(pid as i32), libc::SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(format!(
                        "{program} timed out after {} ms",
                        timeout.as_millis()
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                #[cfg(unix)]
                // SAFETY: negative pid targets only our new process group.
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(format!("wait for {program}: {e}"));
            }
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn pactl_alive() -> bool {
    run_command_timeout("pactl", &["info"], Duration::from_secs(2))
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Flatpak's sandbox has no scoped PipeWire permission: exposing
/// `$XDG_RUNTIME_DIR/pipewire-0` would give the app the entire daemon graph
/// (including other apps' camera/screencast nodes). Flatpak therefore uses the
/// sandboxed PulseAudio socket, which PipeWire hosts provide via pipewire-pulse.
pub fn running_in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

fn pulse_session() -> Result<BackendKind, String> {
    let runtime = runtime_dir();
    let pulse_socket = runtime
        .as_ref()
        .map(|d| d.join("pulse/native").exists())
        .unwrap_or(false);
    if pulse_socket || std::env::var_os("PULSE_SERVER").is_some() || pactl_alive() {
        return Ok(BackendKind::PulseAudio);
    }
    Err("No PipeWire or PulseAudio session was found (looked for pipewire-0 and pulse/native in XDG_RUNTIME_DIR)".into())
}

pub fn detect_backend(pref: &str) -> Result<BackendKind, String> {
    if running_in_flatpak() {
        if pref == "pipewire" {
            return Err(
                "Native PipeWire is disabled in the Flatpak sandbox; use Auto or PulseAudio".into(),
            );
        }
        return pulse_session();
    }
    match pref {
        "pipewire" => Ok(BackendKind::PipeWire),
        "pulseaudio" => Ok(BackendKind::PulseAudio),
        _ => auto_detect(),
    }
}

fn auto_detect() -> Result<BackendKind, String> {
    let runtime = runtime_dir();
    let pipewire_socket = runtime
        .as_ref()
        .map(|d| d.join("pipewire-0").exists())
        .unwrap_or(false);
    if pipewire_socket || std::env::var_os("PIPEWIRE_REMOTE").is_some() {
        return Ok(BackendKind::PipeWire);
    }
    pulse_session()
}

pub fn start_backend(cfg: StartConfig, kind: BackendKind) -> Result<Box<dyn AudioBackend>, String> {
    match kind {
        BackendKind::PipeWire => pipewire::start(cfg),
        BackendKind::PulseAudio => pulse::start(cfg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_kills_hung_command_and_its_children() {
        let start = Instant::now();
        let result = run_command_timeout("sh", &["-c", "sleep 5"], Duration::from_millis(120));
        assert!(result.is_err(), "hung command must fail after timeout");
        assert!(result.unwrap_err().contains("timed out"));
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "timeout must return promptly"
        );
    }

    #[test]
    fn command_timeout_drains_large_output_without_deadlock() {
        let out = run_command_timeout(
            "sh",
            &["-c", "yes padding-line | head -c 300000"],
            Duration::from_secs(2),
        )
        .expect("command finishes");
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 300_000);
    }

    #[test]
    fn command_timeout_caps_captured_output() {
        let out = run_command_timeout(
            "sh",
            &["-c", "yes capped-line | head -c 5000000"],
            Duration::from_secs(2),
        )
        .expect("command finishes");
        assert!(out.status.success());
        assert_eq!(out.stdout.len() as u64, MAX_COMMAND_OUTPUT);
    }
}
