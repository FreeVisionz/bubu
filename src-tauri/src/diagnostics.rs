//! Read-only diagnostics for the user-triggered debug export.
//!
//! Only selected fields are collected; full environment dumps are avoided so
//! the report never contains tokens, paths or desktop configuration values.
//! All filesystem/proc reads are best effort and never fail the export.

use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::backend::run_command_timeout;

pub fn unix_time_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

const MAX_LINE_CHARS: usize = 320;

/// Collapse control characters and cap length so user-controlled names cannot
/// break the report into injected lines.
pub fn one_line(value: &str) -> String {
    let mut out: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_LINE_CHARS)
        .collect();
    if value.chars().count() > MAX_LINE_CHARS {
        out.push('…');
    }
    out.trim().to_string()
}

fn set_status(key: &str) -> &'static str {
    if env::var_os(key).is_some() {
        "set"
    } else {
        "unset"
    }
}

fn env_value(key: &str) -> String {
    env::var(key)
        .map(|v| one_line(&v))
        .unwrap_or_else(|_| "unset".into())
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

pub fn environment_lines() -> Vec<String> {
    let runtime = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let pipewire_socket = runtime
        .as_ref()
        .map(|dir| dir.join("pipewire-0").exists())
        .unwrap_or(false);
    let pulse_socket = runtime
        .as_ref()
        .map(|dir| dir.join("pulse/native").exists())
        .unwrap_or(false);
    let nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists()
        || std::path::Path::new("/sys/module/nvidia").exists();

    vec![
        format!("os={} arch={}", env::consts::OS, env::consts::ARCH),
        format!(
            "session_type={} desktop={}",
            env_value("XDG_SESSION_TYPE"),
            env_value("XDG_CURRENT_DESKTOP")
        ),
        format!(
            "wayland_display={} display={} xdg_runtime_dir={}",
            set_status("WAYLAND_DISPLAY"),
            set_status("DISPLAY"),
            set_status("XDG_RUNTIME_DIR")
        ),
        format!(
            "runtime_sockets: pipewire-0={} pulse/native={}",
            yes_no(pipewire_socket),
            yes_no(pulse_socket)
        ),
        format!("nvidia_detected={}", yes_no(nvidia)),
        format!(
            "webkit_env: GTK_OVERLAY_SCROLLING={} WEBKIT_DISABLE_DMABUF_RENDERER={} \
             WEBKIT_DISABLE_COMPOSITING_MODE={} WEBKIT_DISABLE_WEBGL={} JSC_useJIT={}",
            env_value("GTK_OVERLAY_SCROLLING"),
            env_value("WEBKIT_DISABLE_DMABUF_RENDERER"),
            env_value("WEBKIT_DISABLE_COMPOSITING_MODE"),
            env_value("WEBKIT_DISABLE_WEBGL"),
            env_value("JSC_useJIT")
        ),
    ]
}

fn command_version(program: &str, args: &[&str]) -> Option<String> {
    let out = run_command_timeout(program, args, Duration::from_millis(800)).ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = stdout
        .lines()
        .chain(stderr.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(3)
        .collect();
    if lines.is_empty() {
        None
    } else {
        Some(one_line(&lines.join(" | ")))
    }
}

pub fn tool_versions() -> Vec<String> {
    [
        ("pactl", &["--version"][..]),
        ("pipewire", &["--version"][..]),
        ("wireplumber", &["--version"][..]),
    ]
    .into_iter()
    .map(|(program, args)| match command_version(program, args) {
        Some(version) => format!("{program}: {version}"),
        None => format!("{program}: unavailable"),
    })
    .collect()
}

/// Filtered `pactl info` output: server/version/default-device summary only.
pub fn pactl_server_info() -> Vec<String> {
    const PREFIXES: [&str; 8] = [
        "Server String:",
        "Server Name:",
        "Server Version:",
        "Default Sink:",
        "Default Source:",
        "Default Sample Specification:",
        "Default Channel Map:",
        "Default Sample Rate:",
    ];
    match run_command_timeout("pactl", &["info"], Duration::from_millis(1500)) {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut lines: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|line| PREFIXES.iter().any(|prefix| line.starts_with(prefix)))
                .take(PREFIXES.len())
                .map(one_line)
                .collect();
            if lines.is_empty() {
                lines.push("no summary lines returned".into());
            }
            lines
        }
        Ok(out) => vec![format!(
            "pactl info failed (status {:?}): {}",
            out.status.code(),
            one_line(&String::from_utf8_lossy(&out.stderr))
        )],
        Err(e) => vec![format!("pactl info unavailable: {}", one_line(&e))],
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProcInfo {
    pid: u32,
    ppid: u32,
    name: String,
    rss_kb: u64,
    threads: u32,
}

fn parse_status(pid: u32, text: &str) -> Option<ProcInfo> {
    let mut name = format!("pid-{pid}");
    let mut ppid = None;
    let mut rss_kb = 0;
    let mut threads = 0;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key {
            "Name" => name = value.to_string(),
            "PPid" => ppid = value.parse().ok(),
            "VmRSS" => {
                rss_kb = value
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
            }
            "Threads" => threads = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    ppid.map(|ppid| ProcInfo {
        pid,
        ppid,
        name,
        rss_kb,
        threads,
    })
}

fn parse_smaps_rollup(text: &str) -> (Option<u64>, Option<u64>) {
    let mut pss = None;
    let mut private_dirty = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let kb = value
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok());
        match key {
            "Pss" => pss = kb,
            "Private_Dirty" => private_dirty = kb,
            _ => {}
        }
    }
    (pss, private_dirty)
}

fn proc_memory(pid: u32) -> (Option<u64>, Option<u64>) {
    fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
        .map(|text| parse_smaps_rollup(&text))
        .unwrap_or((None, None))
}

fn fmt_kb(kb: Option<u64>) -> String {
    match kb {
        Some(kb) => format!("{:.1}MiB", kb as f64 / 1024.0),
        None => "N/A".into(),
    }
}

fn add_opt(total: &mut Option<u64>, value: Option<u64>) {
    if let Some(value) = value {
        *total = Some(total.unwrap_or(0).saturating_add(value));
    }
}

/// `/proc/<pid>/status` truncates `Name` to 15 chars; prefer the executable
/// basename from cmdline so WebKit helper names stay identifiable.
fn full_process_name(pid: u32, fallback: &str) -> String {
    let Ok(bytes) = fs::read(format!("/proc/{pid}/cmdline")) else {
        return fallback.to_string();
    };
    let Some(first) = bytes.split(|b| *b == 0).next() else {
        return fallback.to_string();
    };
    let text = String::from_utf8_lossy(first);
    let base = text.trim().rsplit('/').next().unwrap_or("").trim();
    if base.is_empty() {
        fallback.to_string()
    } else {
        base.chars().take(80).collect()
    }
}

fn all_processes() -> HashMap<u32, ProcInfo> {
    let mut processes = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return processes;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_string_lossy().parse::<u32>().ok() else {
            continue;
        };
        if let Ok(text) = fs::read_to_string(entry.path().join("status")) {
            if let Some(mut info) = parse_status(pid, &text) {
                info.name = full_process_name(pid, &info.name);
                processes.insert(pid, info);
            }
        }
    }
    processes
}

fn descendants_of(root: u32, processes: &HashMap<u32, ProcInfo>) -> Vec<ProcInfo> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for info in processes.values() {
        children.entry(info.ppid).or_default().push(info.pid);
    }
    for list in children.values_mut() {
        list.sort_unstable();
    }
    let mut queue = VecDeque::from([root]);
    let mut seen = HashSet::from([root]);
    let mut result = Vec::new();
    while let Some(pid) = queue.pop_front() {
        let Some(kids) = children.get(&pid) else {
            continue;
        };
        for &kid in kids {
            if result.len() >= 64 || !seen.insert(kid) {
                continue;
            }
            if let Some(info) = processes.get(&kid) {
                result.push(info.clone());
                queue.push_back(kid);
            }
        }
    }
    result.sort_by_key(|info| info.pid);
    result
}

/// Process memory summary: bubu plus its WebKit helper descendants. PSS and
/// Private_Dirty come from smaps_rollup (present on Linux kernels) and are the
/// useful numbers for comparing memory across launches.
pub fn process_memory_lines() -> Vec<String> {
    let self_pid = std::process::id();
    let self_info = fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| parse_status(self_pid, &text));
    let Some(self_info) = self_info else {
        return vec!["process memory unavailable (/proc/self/status not readable)".into()];
    };
    let (self_pss, self_pd) = proc_memory(self_pid);
    let processes = all_processes();
    let descendants = descendants_of(self_pid, &processes);
    let child_count = descendants.len();

    let mut total_rss = Some(self_info.rss_kb);
    let mut total_pss = self_pss;
    let mut total_pd = self_pd;
    let mut lines = vec![format!(
        "bubu: pid={} rss={} pss={} private_dirty={} threads={}",
        self_pid,
        fmt_kb(Some(self_info.rss_kb)),
        fmt_kb(self_pss),
        fmt_kb(self_pd),
        self_info.threads
    )];
    lines.push(format!("children ({child_count}):"));
    for child in descendants {
        let (pss, private_dirty) = proc_memory(child.pid);
        add_opt(&mut total_rss, Some(child.rss_kb));
        add_opt(&mut total_pss, pss);
        add_opt(&mut total_pd, private_dirty);
        lines.push(format!(
            "  pid={} name={:?} rss={} pss={} private_dirty={} threads={}",
            child.pid,
            one_line(&child.name),
            fmt_kb(Some(child.rss_kb)),
            fmt_kb(pss),
            fmt_kb(private_dirty),
            child.threads
        ));
    }
    lines.push(format!(
        "tree total ({} processes): rss={} pss={} private_dirty={}",
        1 + child_count,
        fmt_kb(total_rss),
        fmt_kb(total_pss),
        fmt_kb(total_pd)
    ));
    lines
}

pub fn report_metadata_lines(
    pid: u32,
    uptime_secs: u64,
    exe: Option<&std::path::Path>,
) -> Vec<String> {
    vec![
        format!("pid={pid} uptime={uptime_secs}s"),
        format!(
            "exe={}",
            exe.map(|p| format!("{p:?}"))
                .unwrap_or_else(|| "unavailable".into())
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_escapes_controls_and_caps_length() {
        assert_eq!(one_line("a\nb\tc\rd"), "a b c d");
        assert_eq!(
            one_line(&"x".repeat(MAX_LINE_CHARS + 50)).chars().count(),
            MAX_LINE_CHARS + 1
        );
    }

    #[test]
    fn parses_proc_status_fields() {
        let text = "Name:\tWebKitWebProcess\nState:\tS (sleeping)\nPPid:\t1234\nVmRSS:\t  20480 kB\nThreads:\t7\n";
        let info = parse_status(99, text).unwrap();
        assert_eq!(info.pid, 99);
        assert_eq!(info.ppid, 1234);
        assert_eq!(info.name, "WebKitWebProcess");
        assert_eq!(info.rss_kb, 20480);
        assert_eq!(info.threads, 7);
        assert!(parse_status(99, "Name:\tno-parent\n").is_none());
    }

    #[test]
    fn parses_smaps_rollup_fields() {
        let text =
            "Rss:               1000 kB\nPss:                800 kB\nPrivate_Dirty:      420 kB\n";
        assert_eq!(parse_smaps_rollup(text), (Some(800), Some(420)));
        assert_eq!(parse_smaps_rollup("Pss: nope kB\n"), (None, None));
    }

    #[test]
    fn finds_descendants_without_cycles() {
        let mk = |pid, ppid| ProcInfo {
            pid,
            ppid,
            name: format!("p{pid}"),
            rss_kb: 1,
            threads: 1,
        };
        let map = HashMap::from([
            (10, mk(10, 1)),
            (11, mk(11, 10)),
            (12, mk(12, 10)),
            (13, mk(13, 11)),
            (14, mk(14, 13)),
            (20, mk(20, 20)),
        ]);
        let kids = descendants_of(10, &map);
        assert_eq!(
            kids.iter().map(|p| p.pid).collect::<Vec<_>>(),
            vec![11, 12, 13, 14]
        );
        assert!(descendants_of(99, &map).is_empty());
        // A self-parented process (kernel thread) must never loop forever.
        assert!(descendants_of(20, &map).is_empty());
    }
}
