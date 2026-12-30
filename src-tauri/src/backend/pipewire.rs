use super::{AppEntry, AppKind, AudioBackend, BackendInfo, StartConfig};
use crate::audio::decode::{PlaybackClip, PreparedClip, SAMPLE_RATE};
use crate::audio::mixer::{Mixer, Target};

use pipewire as pw;
use pw::spa;
use pw::spa::pod::Pod;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const SINK_NAME: &str = "bubu_sink";
const MIC_NAME: &str = "bubu_mic";
const STREAM_LOCAL: &str = "bubu-playback-local";
const STREAM_REMOTE: &str = "bubu-playback-remote";
const CHANNELS: u16 = 2;
/// Idle timer ticks (250 ms each) before pausing the idle playback streams.
/// Keeping them alive briefly avoids reactivation latency while spamming a key.
const IDLE_TICKS_BEFORE_PAUSE: u8 = 4;
/// Fallback chunk length when the server gives no `requested` frame count.
const FALLBACK_FRAMES: usize = 1024;

pub struct PipeWireBackend {
    tx: pw::channel::Sender<Cmd>,
    apps: Arc<Mutex<Vec<AppEntry>>>,
    info: Arc<Mutex<BackendInfo>>,
}

enum Cmd {
    Play {
        sound_id: String,
        clip: PreparedClip,
    },
    Stop {
        sound_id: String,
    },
    StopAll,
    Volumes {
        local: u8,
        remote: u8,
    },
    Overlap(bool),
    SetMicPassthrough(bool),
    Attach {
        id: String,
        kind: AppKind,
        attached: bool,
        reply: mpsc::Sender<Result<(), String>>,
    },
    Diagnostics(mpsc::Sender<Vec<String>>),
    Shutdown,
}

impl AudioBackend for PipeWireBackend {
    fn info(&self) -> BackendInfo {
        self.info.lock().unwrap().clone()
    }

    fn play(&self, sound_id: &str, clip: PlaybackClip) -> Result<(), String> {
        // Prepare stream decoders on the caller thread, never in the PipeWire loop.
        let clip = clip.prepare()?;
        self.tx
            .send(Cmd::Play {
                sound_id: sound_id.to_string(),
                clip,
            })
            .map_err(|_| "PipeWire engine is not running".to_string())
    }

    fn stop(&self, sound_id: &str) {
        let _ = self.tx.send(Cmd::Stop {
            sound_id: sound_id.to_string(),
        });
    }

    fn stop_all(&self) {
        let _ = self.tx.send(Cmd::StopAll);
    }

    fn set_volumes(&self, local: u8, remote: u8) {
        let _ = self.tx.send(Cmd::Volumes { local, remote });
    }

    fn set_overlap(&self, allow: bool) {
        let _ = self.tx.send(Cmd::Overlap(allow));
    }

    fn set_mic_passthrough(&self, enabled: bool) -> Result<(), String> {
        self.tx
            .send(Cmd::SetMicPassthrough(enabled))
            .map_err(|_| "PipeWire engine is not running".to_string())?;
        self.info.lock().unwrap().mic_passthrough = enabled;
        Ok(())
    }

    fn list_apps(&self) -> Vec<AppEntry> {
        self.apps.lock().unwrap().clone()
    }

    fn set_attached(&self, id: &str, kind: AppKind, attached: bool) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(Cmd::Attach {
                id: id.to_string(),
                kind,
                attached,
                reply,
            })
            .map_err(|_| "PipeWire engine is not running".to_string())?;
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(result) => result,
            Err(_) => Err("PipeWire engine did not answer in time".into()),
        }
    }

    fn shutdown(&self) {
        let _ = self.tx.send(Cmd::Shutdown);
    }

    fn diagnostics(&self) -> Vec<String> {
        let (reply, rx) = mpsc::channel();
        if self.tx.send(Cmd::Diagnostics(reply)).is_err() {
            return vec!["PipeWire engine is not running".into()];
        }
        rx.recv_timeout(Duration::from_secs(1)).unwrap_or_else(|_| {
            vec!["PipeWire diagnostics timed out (engine busy or stopped)".into()]
        })
    }
}

pub fn start(cfg: StartConfig) -> Result<Box<dyn AudioBackend>, String> {
    let (tx, rx) = pw::channel::channel::<Cmd>();
    let apps = Arc::new(Mutex::new(Vec::new()));
    let info = Arc::new(Mutex::new(BackendInfo {
        kind: Some("pipewire".into()),
        label: "PipeWire".into(),
        virtual_sink: Some("bubu Virtual Sink".into()),
        virtual_mic: Some("bubu Virtual Microphone".into()),
        default_mic: None,
        mic_passthrough: cfg.mic_passthrough,
    }));
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

    let thread_apps = apps.clone();
    let thread_info = info.clone();
    thread::Builder::new()
        .name("bubu-pipewire".into())
        .spawn(move || {
            let result = run(rx, ready_tx.clone(), thread_apps, thread_info, cfg);
            if let Err(e) = result {
                if let Err(send_err) = ready_tx.try_send(Err(e.clone())) {
                    eprintln!("bubu: PipeWire engine stopped: {e} ({send_err:?})");
                }
            }
        })
        .map_err(|e| format!("spawn PipeWire thread: {e}"))?;

    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => Ok(Box::new(PipeWireBackend { tx, apps, info })),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("PipeWire backend did not start within 10 seconds".into()),
    }
}

// ── Engine state (owned by the PipeWire thread) ────────────────────────────────

struct NodeMeta {
    name: String,
    class: String,
    description: Option<String>,
    app_name: Option<String>,
    binary: Option<String>,
    pid: Option<u32>,
}

#[derive(Clone)]
struct PortMeta {
    node: u32,
    name: String,
    out: bool,
}

struct LinkMeta {
    in_port: u32,
    out_port: u32,
}

#[derive(Default)]
struct OwnedLinks {
    pairs: Vec<(u32, u32)>,
    links: Vec<pw::link::Link>,
}

struct MetadataGuard {
    _metadata: pw::metadata::Metadata,
    _listener: pw::metadata::MetadataListener,
}

struct EngineState {
    sink_id: Option<u32>,
    mic_id: Option<u32>,
    nodes: HashMap<u32, NodeMeta>,
    ports: HashMap<u32, PortMeta>,
    links: HashMap<u32, LinkMeta>,
    default_source: Option<String>,
    default_sink: Option<String>,
    mic_passthrough: bool,
    monitor_links: OwnedLinks,
    mic_links: OwnedLinks,
    playback_attachments: HashMap<u32, OwnedLinks>,
    recording_attachments: HashMap<u32, OwnedLinks>,
    restored_recording: HashMap<u32, OwnedLinks>,
    restored_playback: HashMap<u32, OwnedLinks>,
    /// Outgoing links (app output port -> previous sink input port) removed
    /// when a playback app was attached, used to put it back on detach.
    playback_restore: HashMap<u32, Vec<(u32, u32)>>,
    metadata_guard: Option<MetadataGuard>,
    metadata_id: Option<u32>,
}

struct PlaybackStream {
    stream: pw::stream::StreamRc,
    _listener: pw::stream::StreamListener<()>,
}

struct Shared {
    core: pw::core::CoreRc,
    registry: pw::registry::RegistryRc,
    mixer: Rc<RefCell<Mixer>>,
    streams: RefCell<Vec<PlaybackStream>>,
    active: Cell<bool>,
    idle_ticks: Cell<u8>,
    state: Rc<RefCell<EngineState>>,
    apps: Arc<Mutex<Vec<AppEntry>>>,
    info: Arc<Mutex<BackendInfo>>,
}

fn run(
    cmd_rx: pw::channel::Receiver<Cmd>,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
    apps: Arc<Mutex<Vec<AppEntry>>>,
    info: Arc<Mutex<BackendInfo>>,
    cfg: StartConfig,
) -> Result<(), String> {
    let mainloop =
        pw::main_loop::MainLoopRc::new(None).map_err(|e| format!("PipeWire main loop: {e}"))?;
    let context = pw::context::ContextRc::new(&mainloop, None)
        .map_err(|e| format!("PipeWire context: {e}"))?;
    let core = context
        .connect_rc(None)
        .map_err(|e| format!("connect to PipeWire: {e}"))?;
    let registry = core
        .get_registry_rc()
        .map_err(|e| format!("PipeWire registry: {e}"))?;

    // Null sink receives soundboard audio + microphone; its monitor feeds the virtual mic.
    let sink_props = pw::properties::properties! {
        "factory.name" => "support.null-audio-sink",
        "node.name" => SINK_NAME,
        "node.description" => "bubu Virtual Sink",
        "media.class" => "Audio/Sink/Virtual",
        "audio.position" => "[FL,FR]",
        "node.latency" => "256/48000",
        "object.linger" => "false",
    };
    let _sink_node: pw::node::Node = core
        .create_object("adapter", &sink_props)
        .map_err(|e| format!("create virtual sink: {e}"))?;

    // A real source node so apps can pick "bubu Virtual Microphone" in their mic list.
    let mic_props = pw::properties::properties! {
        "factory.name" => "support.null-audio-sink",
        "node.name" => MIC_NAME,
        "node.description" => "bubu Virtual Microphone",
        "media.class" => "Audio/Source/Virtual",
        "audio.position" => "[FL,FR]",
        "object.linger" => "false",
    };
    let _mic_node: pw::node::Node = core
        .create_object("adapter", &mic_props)
        .map_err(|e| format!("create virtual microphone: {e}"))?;

    let mixer = Rc::new(RefCell::new(Mixer::new(
        cfg.local_volume,
        cfg.remote_volume,
        cfg.allow_overlap,
    )));
    let state = Rc::new(RefCell::new(EngineState {
        sink_id: None,
        mic_id: None,
        nodes: HashMap::new(),
        ports: HashMap::new(),
        links: HashMap::new(),
        default_source: None,
        default_sink: None,
        mic_passthrough: cfg.mic_passthrough,
        monitor_links: OwnedLinks::default(),
        mic_links: OwnedLinks::default(),
        playback_attachments: HashMap::new(),
        recording_attachments: HashMap::new(),
        restored_recording: HashMap::new(),
        restored_playback: HashMap::new(),
        playback_restore: HashMap::new(),
        metadata_guard: None,
        metadata_id: None,
    }));

    let shared = Rc::new(Shared {
        core: core.clone(),
        registry: registry.clone(),
        mixer,
        streams: RefCell::new(Vec::new()),
        active: Cell::new(false),
        idle_ticks: Cell::new(0),
        state: state.clone(),
        apps,
        info,
    });

    // Registry listener: tracks nodes, ports, links and the default-source metadata.
    let reg_shared = shared.clone();
    let _registry_listener = registry
        .add_listener_local()
        .global(move |global| on_global(&reg_shared, global))
        .global_remove({
            let shared = shared.clone();
            move |id| on_global_remove(&shared, id)
        })
        .register();

    // Idle timer: pause the streams after ~1 s of silence so idle CPU stays low
    // without adding stream-reactivation latency between rapid hotkey presses.
    let pw_loop = mainloop.loop_();
    let timer_shared = shared.clone();
    let timer = pw_loop.add_timer(move |_| {
        let empty = timer_shared.mixer.borrow().is_empty();
        if empty && timer_shared.active.get() {
            let ticks = timer_shared.idle_ticks.get().saturating_add(1);
            if ticks >= IDLE_TICKS_BEFORE_PAUSE {
                timer_shared.idle_ticks.set(0);
                set_streams_active(&timer_shared, false);
            } else {
                timer_shared.idle_ticks.set(ticks);
            }
        } else {
            timer_shared.idle_ticks.set(0);
        }
    });
    timer
        .update_timer(
            Some(Duration::from_millis(250)),
            Some(Duration::from_millis(250)),
        )
        .into_result()
        .map_err(|e| format!("arm idle timer: {e}"))?;

    // Command receiver.
    let quit = mainloop.clone();
    let cmd_shared = shared.clone();
    let _cmd_listener = cmd_rx.attach(mainloop.loop_(), move |cmd| {
        handle_cmd(&cmd_shared, cmd, &quit);
    });

    // If the starter timed out and dropped the receiver, exit instead of
    // running a hidden engine that still owns sink/mic nodes.
    if ready_tx.send(Ok(())).is_err() {
        return Ok(());
    }
    mainloop.run();
    Ok(())
}

fn handle_cmd(shared: &Rc<Shared>, cmd: Cmd, mainloop: &pw::main_loop::MainLoopRc) {
    match cmd {
        Cmd::Play { sound_id, clip } => {
            let was_empty = shared.mixer.borrow().is_empty();
            shared.mixer.borrow_mut().play(sound_id, clip);
            shared.idle_ticks.set(0);
            // Do not mark the streams active before reconcile has created them:
            // mixing state must stay false until actual streams exist, or the
            // initial INACTIVE connections would never be activated.
            if was_empty && !shared.streams.borrow().is_empty() {
                set_streams_active(shared, true);
            }
        }
        Cmd::Stop { sound_id } => shared.mixer.borrow_mut().stop_sound(&sound_id),
        Cmd::StopAll => shared.mixer.borrow_mut().stop_all(),
        Cmd::Volumes { local, remote } => shared.mixer.borrow_mut().set_volumes(local, remote),
        Cmd::Overlap(allow) => shared.mixer.borrow_mut().set_overlap(allow),
        Cmd::SetMicPassthrough(enabled) => {
            shared.state.borrow_mut().mic_passthrough = enabled;
            reconcile(shared);
        }
        Cmd::Attach {
            id,
            kind,
            attached,
            reply,
        } => {
            let result = attach_command(shared, &id, kind, attached);
            let _ = reply.send(result);
        }
        Cmd::Diagnostics(reply) => {
            let st = shared.state.borrow();
            let streams = shared.streams.borrow().len();
            let lines = vec![
                format!(
                    "engine: streams={} active={} idle_ticks={}",
                    streams,
                    shared.active.get(),
                    shared.idle_ticks.get()
                ),
                format!(
                    "nodes: sink_id={:?} mic_id={:?} default_sink={:?} default_source={:?}",
                    st.sink_id, st.mic_id, st.default_sink, st.default_source
                ),
                format!(
                    "links: monitor={} mic={} playback_attachments={} recording_attachments={} \
                     restored_recording={} restored_playback={} playback_restore={}",
                    st.monitor_links.pairs.len(),
                    st.mic_links.pairs.len(),
                    st.playback_attachments.len(),
                    st.recording_attachments.len(),
                    st.restored_recording.len(),
                    st.restored_playback.len(),
                    st.playback_restore.len()
                ),
                format!(
                    "registry: nodes={} ports={} links={} metadata_id={:?} metadata_guarded={}",
                    st.nodes.len(),
                    st.ports.len(),
                    st.links.len(),
                    st.metadata_id,
                    st.metadata_guard.is_some()
                ),
                format!("mic_passthrough={}", st.mic_passthrough),
                format!("mixer: {}", shared.mixer.borrow().diagnostics()),
            ];
            let _ = reply.send(lines);
        }
        Cmd::Shutdown => mainloop.quit(),
    }
}

fn set_streams_active(shared: &Rc<Shared>, active: bool) {
    if shared.active.get() == active {
        return;
    }
    for stream in shared.streams.borrow().iter() {
        if let Err(e) = stream.stream.set_active(active) {
            eprintln!("bubu: set stream active={active} failed: {e}");
        }
    }
    shared.active.set(active);
    if active {
        shared.idle_ticks.set(0);
    }
}

// ── Registry callbacks ─────────────────────────────────────────────────────────

fn on_global(shared: &Rc<Shared>, global: &pw::registry::GlobalObject<&spa::utils::dict::DictRef>) {
    let Some(props) = global.props else { return };
    let id = global.id;
    match global.type_ {
        pw::types::ObjectType::Node => {
            let name = props.get("node.name").unwrap_or("").to_string();
            let class = props.get("media.class").unwrap_or("").to_string();
            let meta = NodeMeta {
                name: name.clone(),
                class,
                description: props.get("node.description").map(str::to_string),
                app_name: props.get("application.name").map(str::to_string),
                binary: props.get("application.process.binary").map(str::to_string),
                pid: props
                    .get("application.process.id")
                    .and_then(|v| v.parse::<u32>().ok()),
            };
            let mut st = shared.state.borrow_mut();
            st.nodes.insert(id, meta);
            if name == SINK_NAME {
                st.sink_id = Some(id);
            } else if name == MIC_NAME {
                st.mic_id = Some(id);
            }
        }
        pw::types::ObjectType::Port => {
            let Some(node) = props.get("node.id").and_then(|v| v.parse::<u32>().ok()) else {
                return;
            };
            let out = props.get("port.direction") == Some("out");
            let name = props.get("port.name").unwrap_or("").to_string();
            shared
                .state
                .borrow_mut()
                .ports
                .insert(id, PortMeta { node, name, out });
        }
        pw::types::ObjectType::Link => {
            let Some(in_port) = props
                .get("link.input.port")
                .and_then(|v| v.parse::<u32>().ok())
            else {
                return;
            };
            let Some(out_port) = props
                .get("link.output.port")
                .and_then(|v| v.parse::<u32>().ok())
            else {
                return;
            };
            shared
                .state
                .borrow_mut()
                .links
                .insert(id, LinkMeta { in_port, out_port });
        }
        pw::types::ObjectType::Metadata => {
            if props.get("metadata.name") != Some("default") {
                return;
            }
            let needs_bind = shared.state.borrow().metadata_guard.is_none();
            if !needs_bind {
                return;
            }
            let Ok(metadata) = shared.registry.bind::<pw::metadata::Metadata, _>(global) else {
                return;
            };
            let meta_shared = shared.clone();
            let listener = metadata
                .add_listener_local()
                .property(move |_subject, key, _type, value| {
                    if key == Some("default.audio.source") {
                        if let Some(name) = value.and_then(parse_default_name) {
                            let changed = {
                                let mut st = meta_shared.state.borrow_mut();
                                if st.default_source.as_deref() == Some(name.as_str()) {
                                    false
                                } else {
                                    st.default_source = Some(name);
                                    true
                                }
                            };
                            if changed {
                                reconcile(&meta_shared);
                            }
                        }
                    } else if key == Some("default.audio.sink") {
                        if let Some(name) = value.and_then(parse_default_name) {
                            meta_shared.state.borrow_mut().default_sink = Some(name);
                        }
                    }
                    0
                })
                .register();
            {
                let mut st = shared.state.borrow_mut();
                st.metadata_guard.replace(MetadataGuard {
                    _metadata: metadata,
                    _listener: listener,
                });
                st.metadata_id = Some(global.id);
            }
            // Binding metadata can replay properties after the loop runs; reconcile once
            // immediately so a fresh engine picks up default.audio.source quickly.
        }
        _ => {
            return;
        }
    }
    reconcile(shared);
}

fn on_global_remove(shared: &Rc<Shared>, id: u32) {
    {
        let mut st = shared.state.borrow_mut();
        st.nodes.remove(&id);
        st.ports.remove(&id);
        st.links.remove(&id);
        if st.sink_id == Some(id) {
            st.sink_id = None;
        }
        if st.mic_id == Some(id) {
            st.mic_id = None;
        }
        // WirePlumber can recreate the default metadata object; drop the guard
        // and id so the next Metadata global rebinds and replays default devices.
        if st.metadata_id == Some(id) {
            st.metadata_id = None;
            st.metadata_guard = None;
        }
        st.playback_attachments.remove(&id);
        st.recording_attachments.remove(&id);
        st.restored_recording.remove(&id);
        st.restored_playback.remove(&id);
        st.playback_restore.remove(&id);
    }
    reconcile(shared);
}

fn parse_default_name(value: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(value)
        .ok()?
        .get("name")?
        .as_str()
        .map(str::to_string)
}

// ── Routing / link reconciliation ──────────────────────────────────────────────

fn ports_of(st: &EngineState, node: u32, out: bool) -> Vec<(u32, &PortMeta)> {
    let mut ports: Vec<(u32, &PortMeta)> = st
        .ports
        .iter()
        .filter(|(_, p)| p.node == node && p.out == out)
        .map(|(id, p)| (*id, p))
        .collect();
    ports.sort_by_key(|(id, _)| *id);
    ports
}

fn sorted_ports_of(st: &EngineState, node: u32, out: bool) -> Vec<(u32, PortMeta)> {
    ports_of(st, node, out)
        .into_iter()
        .map(|(id, p)| (id, p.clone()))
        .collect()
}

fn channel_of(name: &str) -> Option<u8> {
    let n = name.to_ascii_lowercase();
    if n.ends_with("fl") || n.ends_with("_l") || n.ends_with("left") || n == "l" {
        Some(0)
    } else if n.ends_with("fr") || n.ends_with("_r") || n.ends_with("right") || n == "r" {
        Some(1)
    } else if n.ends_with("mono") {
        Some(0)
    } else {
        None
    }
}

/// Pair output ports with input ports by channel name, falling back to port order.
/// Handles mono sources (fanned out to both stereo inputs), mono sinks (both
/// channels summed into the single input) and plain stereo.
fn stereo_pairs(from: &[(u32, PortMeta)], to: &[(u32, PortMeta)]) -> Vec<(u32, u32)> {
    if from.is_empty() || to.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if from.len() == 1 && to.len() >= 2 {
        for (tid, _) in to.iter().take(2) {
            out.push((from[0].0, *tid));
        }
        return out;
    }
    if to.len() == 1 && from.len() >= 2 {
        for (fid, _) in from.iter().take(2) {
            out.push((*fid, to[0].0));
        }
        return out;
    }
    for (fid, fm) in from.iter().take(2) {
        if let Some(ch) = channel_of(&fm.name) {
            if let Some((tid, _)) = to.iter().find(|(_, tm)| channel_of(&tm.name) == Some(ch)) {
                out.push((*fid, *tid));
            }
        }
    }
    if out.is_empty() {
        for i in 0..from.len().min(2).min(to.len()) {
            out.push((from[i].0, to[i].0));
        }
    }
    // If only one channel matched, pair the remaining port with the next free one.
    if out.len() == 1 && from.len() >= 2 && to.len() >= 2 {
        let used: HashSet<u32> = out.iter().map(|(_, t)| *t).collect();
        let next_from = from
            .iter()
            .find(|(f, _)| out.iter().all(|(used_f, _)| used_f != f));
        let next_to = to.iter().find(|(t, _)| !used.contains(t));
        if let (Some((f, _)), Some((t, _))) = (next_from, next_to) {
            out.push((*f, *t));
        }
    }
    out
}

fn create_link(core: &pw::core::CoreRc, from: u32, to: u32) -> Result<pw::link::Link, pw::Error> {
    let props = pw::properties::properties! {
        "link.output.port" => from.to_string(),
        "link.input.port" => to.to_string(),
        "object.linger" => "false",
    };
    core.create_object::<pw::link::Link>("link-factory", &props)
}

fn sync_links(core: &pw::core::CoreRc, owned: &mut OwnedLinks, desired: Vec<(u32, u32)>) {
    let desired_set: HashSet<(u32, u32)> = desired.iter().copied().collect();
    let current_set: HashSet<(u32, u32)> = owned.pairs.iter().copied().collect();
    if desired_set == current_set {
        return;
    }
    // Drop proxies first: destroying the last reference destroys the PipeWire link.
    owned.links.clear();
    owned.pairs.clear();
    for (from, to) in desired {
        match create_link(core, from, to) {
            Ok(link) => {
                owned.pairs.push((from, to));
                owned.links.push(link);
            }
            Err(e) => eprintln!("bubu: could not link port {from} -> {to}: {e}"),
        }
    }
}

fn default_sink_node(st: &EngineState) -> Option<u32> {
    if let Some(name) = &st.default_sink {
        let found = st
            .nodes
            .iter()
            .find(|(id, n)| {
                n.name == *name && n.class.starts_with("Audio/Sink") && Some(**id) != st.sink_id
            })
            .map(|(id, _)| *id);
        if found.is_some() {
            return found;
        }
    }
    st.nodes
        .iter()
        .filter(|(id, n)| n.class.starts_with("Audio/Sink") && Some(**id) != st.sink_id)
        .map(|(id, _)| *id)
        .min()
}

fn default_source_node(st: &EngineState) -> Option<u32> {
    if let Some(name) = &st.default_source {
        let found = st
            .nodes
            .iter()
            .find(|(id, n)| n.name == *name && n.class == "Audio/Source" && Some(**id) != st.mic_id)
            .map(|(id, _)| *id);
        if found.is_some() {
            return found;
        }
    }
    // Fallback: first real (non-virtual, non-monitor) capture device.
    st.nodes
        .iter()
        .filter(|(id, n)| {
            n.class == "Audio/Source" && Some(**id) != st.mic_id && Some(**id) != st.sink_id
        })
        .map(|(id, _)| *id)
        .min()
}

/// Recompute every link we own. Cheap: owned link objects are only recreated when
/// the desired port pairs actually change.
fn reconcile(shared: &Rc<Shared>) {
    // Lazily create playback streams once the virtual sink exists in the graph.
    if shared.streams.borrow().is_empty() && shared.state.borrow().sink_id.is_some() {
        match create_playback_streams(&shared.core, &shared.mixer) {
            Ok(streams) => *shared.streams.borrow_mut() = streams,
            Err(e) => eprintln!("bubu: could not create playback streams: {e}"),
        }
    }

    // Compute every desired pair set with an immutable borrow first.
    let (monitor_desired, mic_desired, playback_desired, recording_desired) = {
        let st = shared.state.borrow();

        let monitor_desired = match (st.sink_id, st.mic_id) {
            (Some(sink), Some(mic)) => {
                let from = sorted_ports_of(&st, sink, true);
                let to = sorted_ports_of(&st, mic, false);
                stereo_pairs(&from, &to)
            }
            _ => Vec::new(),
        };

        let mic_desired = if st.mic_passthrough {
            match (default_source_node(&st), st.sink_id) {
                (Some(src), Some(sink)) => {
                    let from = sorted_ports_of(&st, src, true);
                    let to = sorted_ports_of(&st, sink, false);
                    stereo_pairs(&from, &to)
                }
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };

        let mut playback_desired = Vec::with_capacity(st.playback_attachments.len());
        for &node in st.playback_attachments.keys() {
            let desired = if st.nodes.contains_key(&node) {
                if let Some(sink) = st.sink_id {
                    let from = sorted_ports_of(&st, node, true);
                    let to = sorted_ports_of(&st, sink, false);
                    stereo_pairs(&from, &to)
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            playback_desired.push((node, desired));
        }

        let mut recording_desired = Vec::with_capacity(st.recording_attachments.len());
        for &node in st.recording_attachments.keys() {
            let desired = if st.nodes.contains_key(&node) {
                if let Some(mic) = st.mic_id {
                    let from = sorted_ports_of(&st, mic, true);
                    let to = sorted_ports_of(&st, node, false);
                    stereo_pairs(&from, &to)
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            recording_desired.push((node, desired));
        }

        (
            monitor_desired,
            mic_desired,
            playback_desired,
            recording_desired,
        )
    };

    {
        let mut st = shared.state.borrow_mut();
        let existing: HashSet<u32> = st.nodes.keys().copied().collect();
        st.playback_attachments
            .retain(|id, _| existing.contains(id));
        st.recording_attachments
            .retain(|id, _| existing.contains(id));
        st.restored_recording.retain(|id, _| existing.contains(id));

        let monitor_wanted = monitor_desired;
        let mic_wanted = mic_desired;
        sync_links(&shared.core, &mut st.monitor_links, monitor_wanted);
        sync_links(&shared.core, &mut st.mic_links, mic_wanted);

        for (node, desired) in playback_desired {
            if let Some(owned) = st.playback_attachments.get_mut(&node) {
                sync_links(&shared.core, owned, desired);
            }
        }
        for (node, desired) in recording_desired {
            if let Some(owned) = st.recording_attachments.get_mut(&node) {
                sync_links(&shared.core, owned, desired);
            }
        }

        publish_apps(&st, shared);
    }

    if !shared.mixer.borrow().is_empty() && !shared.active.get() {
        set_streams_active(shared, true);
    }
}

fn publish_apps(st: &EngineState, shared: &Rc<Shared>) {
    let mut list: Vec<AppEntry> = Vec::new();
    for (&id, node) in &st.nodes {
        if Some(id) == st.sink_id || Some(id) == st.mic_id {
            continue;
        }
        let kind = match node.class.as_str() {
            "Stream/Output/Audio" => AppKind::Playback,
            "Stream/Input/Audio" => AppKind::Recording,
            _ => continue,
        };
        if node.name.starts_with("bubu-") || node.app_name.as_deref() == Some("bubu") {
            continue;
        }
        let name = node
            .app_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| node.description.clone().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| node.name.clone());
        if name.is_empty() {
            continue;
        }
        let attached = match kind {
            AppKind::Playback => st.playback_attachments.contains_key(&id),
            AppKind::Recording => st.recording_attachments.contains_key(&id),
        };
        list.push(AppEntry {
            id: format!("pw:{id}"),
            kind,
            name,
            binary: node.binary.clone(),
            pid: node.pid,
            attached,
        });
    }
    list.sort_by(|a, b| {
        let order = |k: AppKind| match k {
            AppKind::Playback => 0,
            AppKind::Recording => 1,
        };
        order(a.kind)
            .cmp(&order(b.kind))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });

    {
        let mut snapshot = shared.apps.lock().unwrap();
        if *snapshot != list {
            *snapshot = list;
        }
    }

    let default_mic = default_source_node(st)
        .and_then(|id| st.nodes.get(&id))
        .map(|n| {
            n.description
                .clone()
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| n.name.clone())
        });
    let mut info = shared.info.lock().unwrap();
    info.default_mic = default_mic;
    info.mic_passthrough = st.mic_passthrough;
}

fn attach_command(
    shared: &Rc<Shared>,
    id: &str,
    kind: AppKind,
    attached: bool,
) -> Result<(), String> {
    let node = id
        .strip_prefix("pw:")
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or_else(|| "unknown PipeWire application id".to_string())?;

    {
        let mut st = shared.state.borrow_mut();
        if !st.nodes.contains_key(&node) {
            return Err("that application is no longer available".into());
        }
        match kind {
            AppKind::Playback => {
                if attached {
                    if !st.playback_attachments.contains_key(&node) {
                        // Rewire exclusively: remember where the app was playing so
                        // detach can restore it, then drop its current outgoing links.
                        let output_ports: HashSet<u32> = sorted_ports_of(&st, node, true)
                            .iter()
                            .map(|(pid, _)| *pid)
                            .collect();
                        let mut saved: Vec<(u32, u32)> = Vec::new();
                        let mut outgoing: Vec<(u32, (u32, u32))> = Vec::new();
                        for (link_id, link) in &st.links {
                            if output_ports.contains(&link.out_port) {
                                saved.push((link.out_port, link.in_port));
                                outgoing.push((*link_id, (link.out_port, link.in_port)));
                            }
                        }
                        let mut destroyed: Vec<(u32, u32)> = Vec::new();
                        for (link_id, pair) in outgoing {
                            if shared
                                .registry
                                .destroy_global(link_id)
                                .into_result()
                                .is_err()
                            {
                                // Roll back any links already destroyed so a
                                // partial failure cannot leave the app silent.
                                let mut held = OwnedLinks::default();
                                for (out_port, in_port) in destroyed {
                                    if let Ok(link) = create_link(&shared.core, out_port, in_port) {
                                        held.pairs.push((out_port, in_port));
                                        held.links.push(link);
                                    }
                                }
                                if !held.pairs.is_empty() {
                                    let entry = st.restored_playback.entry(node).or_default();
                                    entry.pairs.extend(held.pairs);
                                    entry.links.extend(held.links);
                                }
                                return Err("PipeWire refused to rewire this application".into());
                            }
                            destroyed.push(pair);
                        }
                        st.playback_restore.insert(node, saved);
                        st.restored_playback.remove(&node);
                        // An empty owned link set makes reconcile build bubu_sink links.
                        st.playback_attachments.entry(node).or_default();
                    }
                } else if st.playback_attachments.remove(&node).is_some() {
                    let mut pairs: Vec<(u32, u32)> = st
                        .playback_restore
                        .remove(&node)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|(out, inp)| {
                            st.ports.contains_key(out) && st.ports.contains_key(inp)
                        })
                        .collect();
                    if pairs.is_empty() {
                        // No remembered destination (or it disappeared): use the default sink.
                        if let Some(sink) = default_sink_node(&st) {
                            let from = sorted_ports_of(&st, node, true);
                            let to = sorted_ports_of(&st, sink, false);
                            pairs = stereo_pairs(&from, &to);
                        }
                    }
                    st.restored_playback.remove(&node);
                    let mut restored = OwnedLinks::default();
                    for (from, to) in pairs {
                        if let Ok(link) = create_link(&shared.core, from, to) {
                            restored.pairs.push((from, to));
                            restored.links.push(link);
                        }
                    }
                    if !restored.pairs.is_empty() {
                        st.restored_playback.insert(node, restored);
                    }
                }
            }
            AppKind::Recording => {
                if attached {
                    if !st.recording_attachments.contains_key(&node) {
                        // Remove what the app currently records from (usually the real mic),
                        // then feed it the virtual mic only: virtual mic already carries the
                        // real microphone through the sink loopback, so leaving the old links
                        // in place would double the voice.
                        let input_ports: HashSet<u32> = sorted_ports_of(&st, node, false)
                            .iter()
                            .map(|(pid, _)| *pid)
                            .collect();
                        let incoming: Vec<(u32, (u32, u32))> = st
                            .links
                            .iter()
                            .filter(|(_, l)| input_ports.contains(&l.in_port))
                            .map(|(link_id, l)| (*link_id, (l.out_port, l.in_port)))
                            .collect();
                        let mut destroyed: Vec<(u32, u32)> = Vec::new();
                        for (link_id, pair) in incoming {
                            if shared
                                .registry
                                .destroy_global(link_id)
                                .into_result()
                                .is_err()
                            {
                                let mut held = OwnedLinks::default();
                                for (out_port, in_port) in destroyed {
                                    if let Ok(link) = create_link(&shared.core, out_port, in_port) {
                                        held.pairs.push((out_port, in_port));
                                        held.links.push(link);
                                    }
                                }
                                if !held.pairs.is_empty() {
                                    let entry = st.restored_recording.entry(node).or_default();
                                    entry.pairs.extend(held.pairs);
                                    entry.links.extend(held.links);
                                }
                                return Err("PipeWire refused to rewire this application".into());
                            }
                            destroyed.push(pair);
                        }
                        st.restored_recording.remove(&node);
                        st.recording_attachments.entry(node).or_default();
                    }
                } else if st.recording_attachments.remove(&node).is_some() {
                    // Give the app its real microphone back so it never goes silent.
                    let desired = match (default_source_node(&st), st.nodes.contains_key(&node)) {
                        (Some(mic), true) => {
                            let from = sorted_ports_of(&st, mic, true);
                            let to = sorted_ports_of(&st, node, false);
                            stereo_pairs(&from, &to)
                        }
                        _ => Vec::new(),
                    };
                    st.restored_recording.remove(&node);
                    let mut restored = OwnedLinks::default();
                    for (from, to) in desired {
                        if let Ok(link) = create_link(&shared.core, from, to) {
                            restored.pairs.push((from, to));
                            restored.links.push(link);
                        }
                    }
                    if !restored.pairs.is_empty() {
                        st.restored_recording.insert(node, restored);
                    }
                }
            }
        }
    }

    reconcile(shared);
    Ok(())
}

// ── Playback streams ───────────────────────────────────────────────────────────

fn create_playback_streams(
    core: &pw::core::CoreRc,
    mixer: &Rc<RefCell<Mixer>>,
) -> Result<Vec<PlaybackStream>, String> {
    let remote = create_stream(
        core,
        mixer.clone(),
        Target::Remote,
        STREAM_REMOTE,
        Some(SINK_NAME),
    )?;
    let local = create_stream(core, mixer.clone(), Target::Local, STREAM_LOCAL, None)?;
    Ok(vec![remote, local])
}

fn create_stream(
    core: &pw::core::CoreRc,
    mixer: Rc<RefCell<Mixer>>,
    target: Target,
    node_name: &str,
    target_node: Option<&str>,
) -> Result<PlaybackStream, String> {
    let mut props = pw::properties::properties! {
        "media.type" => "Audio",
        "media.category" => "Playback",
        "media.role" => "Music",
        "node.name" => node_name.to_string(),
        "node.description" => format!("bubu ({node_name})"),
        "application.name" => "bubu",
        // 256 frames (~5.3 ms) keeps hotkey-to-sound latency low; idle streams
        // are paused after ~1 s so this does not cost wakeups at rest.
        "node.latency" => "256/48000",
    };
    if let Some(target_node) = target_node {
        props.insert("target.object", target_node.to_string());
        props.insert("node.dont-reconnect", "true".to_string());
    }

    let stream = pw::stream::StreamRc::new(core.clone(), node_name, props)
        .map_err(|e| format!("create stream {node_name}: {e}"))?;

    let listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            // `requested` is the number of frames PipeWire needs for this graph
            // cycle (e.g. 1024 at 48 kHz). Filling the whole mapped buffer instead
            // queues hundreds of milliseconds of audio at once, which makes rapid
            // hotkey presses bunch up on cycle boundaries.
            let requested = buffer.requested() as usize;
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let stride = std::mem::size_of::<f32>() * CHANNELS as usize;
            let total_bytes = if let Some(slice) = data.data() {
                let max_frames = slice.len() / stride;
                let frames = frames_to_mix(requested, max_frames);
                let len = frames * stride;
                if len > 0 {
                    let floats = cast_bytes_to_f32_mut(&mut slice[..len]);
                    mixer.borrow_mut().mix(target, floats);
                }
                len
            } else {
                0
            };
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = stride as i32;
            *chunk.size_mut() = total_bytes as u32;
        })
        .register()
        .map_err(|e| format!("register stream {node_name}: {e}"))?;

    let params_bytes = build_audio_params(SAMPLE_RATE, CHANNELS as u32)?;
    let pod =
        Pod::from_bytes(&params_bytes).ok_or_else(|| "invalid audio format pod".to_string())?;
    let mut params = [pod];

    stream
        .connect(
            spa::utils::Direction::Output,
            None,
            pw::stream::StreamFlags::AUTOCONNECT
                | pw::stream::StreamFlags::MAP_BUFFERS
                | pw::stream::StreamFlags::INACTIVE,
            &mut params,
        )
        .map_err(|e| format!("connect stream {node_name}: {e}"))?;

    Ok(PlaybackStream {
        stream,
        _listener: listener,
    })
}

/// Frames to render into a dequeued buffer: the server's requested frame count,
/// clamped to the mapped buffer; a conservative fallback when no hint is given.
fn frames_to_mix(requested: usize, max_frames: usize) -> usize {
    if max_frames == 0 {
        return 0;
    }
    if requested > 0 {
        requested.min(max_frames)
    } else {
        max_frames.min(FALLBACK_FRAMES)
    }
}

fn build_audio_params(rate: u32, channels: u32) -> Result<Vec<u8>, String> {
    let mut audio_info = spa::param::audio::AudioInfoRaw::new();
    audio_info.set_format(spa::param::audio::AudioFormat::F32LE);
    audio_info.set_rate(rate);
    audio_info.set_channels(channels);

    const SPA_AUDIO_CHANNEL_FL: u32 = 3;
    const SPA_AUDIO_CHANNEL_FR: u32 = 4;
    let mut position = [0u32; spa::param::audio::MAX_CHANNELS];
    if channels >= 1 {
        position[0] = SPA_AUDIO_CHANNEL_FL;
    }
    if channels >= 2 {
        position[1] = SPA_AUDIO_CHANNEL_FR;
    }
    audio_info.set_position(position);

    pw::spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &pw::spa::pod::Value::Object(pw::spa::pod::Object {
            type_: pw::spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
            id: pw::spa::param::ParamType::EnumFormat.as_raw(),
            properties: audio_info.into(),
        }),
    )
    .map(|v| v.0.into_inner())
    .map_err(|e| format!("serialize audio format: {e:?}"))
}

/// Reinterpret a mutable byte slice as a mutable f32 slice.
///
/// # Safety
/// PipeWire `MAP_BUFFERS` guarantees at least 4-byte alignment and f32 has no
/// invalid bit patterns, so any aligned byte buffer of length multiple of 4 is
/// valid.
fn cast_bytes_to_f32_mut(bytes: &mut [u8]) -> &mut [f32] {
    let len = bytes.len() / std::mem::size_of::<f32>();
    let ptr = bytes.as_mut_ptr() as *mut f32;
    unsafe { std::slice::from_raw_parts_mut(ptr, len) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pm(id: u32, name: &str) -> (u32, PortMeta) {
        (
            id,
            PortMeta {
                node: 1,
                name: name.into(),
                out: true,
            },
        )
    }

    #[test]
    fn stereo_pairs_by_channel() {
        let from = vec![pm(1, "playback_FR"), pm(2, "playback_FL")];
        let to = vec![pm(10, "input_FL"), pm(11, "input_FR")];
        let pairs = stereo_pairs(&from, &to);
        assert_eq!(pairs, vec![(1, 11), (2, 10)]);
    }

    #[test]
    fn mono_source_fans_out_to_both_inputs() {
        let from = vec![pm(1, "capture_MONO")];
        let to = vec![pm(10, "playback_FL"), pm(11, "playback_FR")];
        let pairs = stereo_pairs(&from, &to);
        assert_eq!(pairs, vec![(1, 10), (1, 11)]);
    }

    #[test]
    fn mono_input_receives_both_channels() {
        let from = vec![pm(1, "capture_FL"), pm(2, "capture_FR")];
        let to = vec![pm(10, "playback_MONO")];
        let pairs = stereo_pairs(&from, &to);
        assert_eq!(pairs, vec![(1, 10), (2, 10)]);
    }

    #[test]
    fn unnamed_ports_fall_back_to_order() {
        let from = vec![pm(1, "out_a"), pm(2, "out_b")];
        let to = vec![pm(10, "in_a"), pm(11, "in_b")];
        let pairs = stereo_pairs(&from, &to);
        assert_eq!(pairs, vec![(1, 10), (2, 11)]);
    }

    #[test]
    fn metadata_default_name_is_parsed() {
        assert_eq!(
            parse_default_name(r#"{"name":"alsa_input.mic"}"#).as_deref(),
            Some("alsa_input.mic")
        );
        assert_eq!(parse_default_name("not-json"), None);
        assert_eq!(parse_default_name(r#"{"other":1}"#), None);
    }

    #[test]
    fn frames_to_mix_respects_requested_count() {
        assert_eq!(frames_to_mix(1024, 12288), 1024);
        assert_eq!(frames_to_mix(2048, 1024), 1024);
        assert_eq!(frames_to_mix(0, 12288), FALLBACK_FRAMES);
        assert_eq!(frames_to_mix(0, 0), 0);
    }
}
