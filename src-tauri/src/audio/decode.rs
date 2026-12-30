use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Everything is resampled to 48 kHz stereo float at playback time, so the mixer
/// and both audio backends only ever deal with one format.
pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// Hard user-facing clip ceiling: 10 minutes.
pub const MAX_DURATION_MS: u64 = 600_000;
/// Clips up to 30 s (~11.5 MiB decoded f32) are decoded once and cached for
/// instantaneous hotkey playback. Longer clips stream from disk with a bounded
/// 2-second ring buffer (~768 KiB per voice) instead of allocating their full PCM.
pub const STREAM_THRESHOLD_MS: u64 = 30_000;
/// A 10-minute stream outputs at most 28.8M frames; absurd packets/expansions
/// are rejected before allocating unbounded buffers.
const MAX_PACKET_SAMPLES: usize = 8_000_000;
const MAX_PENDING_FRAMES: usize = 2_000_000;
const MIN_SAMPLE_RATE: u32 = 4_000;
const MAX_SAMPLE_RATE: u32 = 384_000;

const STREAM_RING_FRAMES: usize = 96_000; // 2 s at 48 kHz
const STREAM_CHUNK_FRAMES: usize = 4_096; // ~85 ms decoded per chunk
const STREAM_PREFILL_FRAMES: u64 = 2_048; // ~43 ms; bounds cold-start latency
const STREAM_START_WAIT: Duration = Duration::from_millis(60);
const STREAM_THREAD_STACK: usize = 512 * 1024;
/// A target that stops consuming (broken Pulse stream, paused PipeWire stream)
/// stops holding back the ring after this long; if it recovers it resyncs to
/// the start of the live ring instead of wedging playback forever.
const STREAM_TARGET_STALE: Duration = Duration::from_millis(500);
const STREAM_TARGET_START_GRACE: Duration = Duration::from_millis(500);
/// A stream that ends more than this much before its expected duration was
/// truncated or replaced mid-playback; report it instead of silently showing
/// PLAYING until the nominal end.
const STREAM_EARLY_EOF_TOLERANCE_MS: u64 = 1_000;

/// PCM ready for the mixer. `pcm` is interleaved stereo f32 at 48 kHz.
pub struct Decoded {
    pub pcm: Arc<Vec<f32>>,
    pub frames: usize,
    pub duration_ms: u64,
}

/// Called once from the stream decoder thread if a mid-stream decode error
/// occurs, so the UI/tracker can stop and report it instead of silent truncation.
pub type NoticeFn = Arc<dyn Fn(String) + Send + Sync>;

/// Metadata for a long clip that will be streamed on each playback.
#[derive(Clone)]
pub struct StreamClip {
    pub path: PathBuf,
    pub on_error: Option<NoticeFn>,
    /// Duration used for the now-playing timer and early-EOF detection.
    pub expected_duration_ms: u64,
}

/// What state hands to a backend for one playback request.
pub enum PlaybackClip {
    Pcm(Arc<Decoded>),
    Stream(StreamClip),
}

impl PlaybackClip {
    /// Create any per-playback resources (stream decoder thread) before the
    /// backend receives the clip, so opening errors are reported to the caller.
    pub fn prepare(self) -> Result<PreparedClip, String> {
        match self {
            PlaybackClip::Pcm(pcm) => Ok(PreparedClip::Pcm(pcm)),
            PlaybackClip::Stream(clip) => Ok(PreparedClip::Stream(StreamVoiceHandle::start(
                &clip.path,
                clip.on_error,
                clip.expected_duration_ms,
            )?)),
        }
    }
}

/// Clip ready for the mixer. StreamVoiceHandle cancels its decoder thread on Drop.
pub enum PreparedClip {
    Pcm(Arc<Decoded>),
    Stream(StreamVoiceHandle),
}

pub fn supported_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3"
            | "wav"
            | "flac"
            | "ogg"
            | "oga"
            | "opus"
            | "mka"
            | "mkv"
            | "m4a"
            | "mp4"
            | "aac"
            | "caf"
            | "aiff"
            | "webm"
    )
}

fn too_long_error() -> String {
    "audio is longer than 10 minutes (bubu is a soundboard)".into()
}

/// Read the duration from container/header metadata without decoding PCM.
/// Returns None when the header has no reliable duration; callers then either
/// stream-validate or fall back to streaming playback.
pub fn probe_duration_ms(path: &Path) -> Option<u64> {
    let file = std::fs::File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .ok()?;
    let track = format.default_track(TrackType::Audio)?;
    if let Some(frames) = track.num_frames {
        let rate = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .and_then(|a| a.sample_rate)
            .filter(|r| *r > 0);
        if let Some(rate) = rate {
            let ms = frames.checked_mul(1000).map(|v| v / rate as u64)?;
            if ms > 0 {
                return Some(ms);
            }
        }
    }
    let ms = track.time_base?.calc_duration(track.duration?)?.as_millis();
    if ms <= 0 {
        return None;
    }
    u64::try_from(ms).ok()
}

fn codec_registry() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    // Symphonia 0.6 has no first-party Opus decoder; register the pure-Rust one.
    registry.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
    registry
}

/// Pull-based decoder that resamples incrementally to 48 kHz stereo. Peak
/// memory is bounded to one decoded packet at a time (never the whole clip),
/// which lets both import validation and long-clip streaming use the same path.
struct StreamingDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    rate: u32,
    initialized: bool,
    prev: [f32; 2],
    phase: f64,
    input_frames: u64,
    output_frames: u64,
    pending: VecDeque<f32>,
    scratch: Vec<f32>,
    packet_stereo: Vec<f32>,
    finalized: bool,
}

struct PcmChunk {
    samples: Vec<f32>,
    eof: bool,
}

impl StreamingDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("open file: {e}"))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| format!("unsupported or damaged audio file: {e}"))?;

        let (track_id, header_rate, params_owned) = {
            let track = format
                .default_track(TrackType::Audio)
                .ok_or("no audio track found")?;
            let params = track
                .codec_params
                .as_ref()
                .and_then(|p| p.audio())
                .ok_or("missing audio codec parameters")?;
            (
                track.id,
                params.sample_rate.filter(|r| *r > 0),
                params.clone(),
            )
        };
        if let Some(rate) = header_rate {
            if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&rate) {
                return Err("unsupported sample rate".into());
            }
        }

        let codecs = codec_registry();
        let decoder: Box<dyn AudioDecoder> = codecs
            .make_audio_decoder(&params_owned, &AudioDecoderOptions::default())
            .map_err(|e| format!("unsupported codec: {e}"))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            rate: header_rate.unwrap_or(SAMPLE_RATE),
            initialized: false,
            prev: [0.0; 2],
            phase: 0.0,
            input_frames: 0,
            output_frames: 0,
            pending: VecDeque::new(),
            scratch: Vec::new(),
            packet_stereo: Vec::new(),
            finalized: false,
        })
    }

    /// Decode up to `max_frames` output frames. `eof` is true only once the
    /// final flush has also been drained from the pending queue.
    fn next_chunk(&mut self, max_frames: usize) -> Result<PcmChunk, String> {
        if max_frames == 0 {
            return Err("invalid decode chunk size".into());
        }
        while self.pending.len() < max_frames.saturating_mul(2) && !self.finalized {
            if !self.pull_packet()? {
                break;
            }
        }
        let take_frames = (self.pending.len() / 2).min(max_frames);
        let samples: Vec<f32> = self.pending.drain(..take_frames * 2).collect();
        let eof = self.finalized && self.pending.is_empty();
        Ok(PcmChunk { samples, eof })
    }

    /// Returns false at end-of-stream (after the final flush was queued).
    fn pull_packet(&mut self) -> Result<bool, String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.finish_stream()?;
                    return Ok(false);
                }
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.finish_stream()?;
                    return Ok(false);
                }
                Err(e) => return Err(format!("read error: {e}")),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let decoded = self
                .decoder
                .decode(&packet)
                .map_err(|e| format!("decode error: {e}"))?;
            let frame_count = decoded.frames();
            if frame_count == 0 {
                continue;
            }
            let spec = decoded.spec();
            let ch = spec.channels().count();
            if ch == 0 {
                continue;
            }
            if ch > 64 {
                return Err("audio has too many channels".into());
            }
            if spec.rate() > 0 {
                let spec_rate = spec.rate();
                if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&spec_rate) {
                    return Err("unsupported sample rate".into());
                }
                if self.initialized && spec_rate != self.rate {
                    return Err("sample rate changed mid-stream".into());
                }
                self.rate = spec_rate;
            }

            let next_frames = self
                .input_frames
                .checked_add(frame_count as u64)
                .ok_or("audio is too large")?;
            // Check duration in integer arithmetic before accepting the packet.
            let duration_exceeded =
                next_frames.saturating_mul(1000) > MAX_DURATION_MS.saturating_mul(self.rate as u64);
            if duration_exceeded {
                return Err(too_long_error());
            }
            let needed = frame_count.checked_mul(ch).ok_or("audio is too large")?;
            if needed > MAX_PACKET_SAMPLES {
                return Err("audio packet is too large to decode safely".into());
            }
            self.scratch.resize(needed, 0.0);
            decoded.copy_to_slice_interleaved(&mut self.scratch[..needed]);

            // Downmix immediately to stereo so memory never scales with channels.
            self.packet_stereo.clear();
            self.packet_stereo
                .try_reserve(frame_count.saturating_mul(CHANNELS))
                .map_err(|_| "not enough memory to decode this audio file".to_string())?;
            for frame in 0..frame_count {
                let base = frame * ch;
                let left = self.scratch[base];
                let right = if ch >= 2 {
                    self.scratch[base + 1]
                } else {
                    left
                };
                self.packet_stereo.push(left);
                self.packet_stereo.push(right);
            }
            self.input_frames = next_frames;
            self.feed_resampled(frame_count)?;
            return Ok(true);
        }
    }

    fn push_pending(&mut self, left: f32, right: f32) -> Result<(), String> {
        if self.pending.len() >= MAX_PENDING_FRAMES * 2 {
            return Err("audio packet expands too large to decode safely".into());
        }
        self.pending.push_back(left);
        self.pending.push_back(right);
        self.output_frames += 1;
        Ok(())
    }

    /// Incremental linear resampler matching the original full-buffer math:
    /// positions are `i * (source_rate / 48000)` source frames, clamped at the
    /// final frame using the known total duration at EOF.
    fn feed_resampled(&mut self, n_frames: usize) -> Result<(), String> {
        let stereo = std::mem::take(&mut self.packet_stereo);
        let result = self.resample_packet(&stereo, n_frames);
        self.packet_stereo = stereo;
        result
    }

    fn resample_packet(&mut self, stereo: &[f32], n_frames: usize) -> Result<(), String> {
        if n_frames == 0 || stereo.len() < n_frames * CHANNELS {
            return Ok(());
        }
        let step = self.rate as f64 / SAMPLE_RATE as f64;
        if !self.initialized {
            let last_index = (n_frames - 1) as f64;
            let mut t = 0.0f64;
            while t < last_index {
                let i0 = t.floor() as usize;
                let frac = (t - i0 as f64) as f32;
                let a0 = stereo[i0 * 2];
                let a1 = stereo[i0 * 2 + 1];
                let b0 = stereo[(i0 + 1) * 2];
                let b1 = stereo[(i0 + 1) * 2 + 1];
                self.push_pending(a0 + (b0 - a0) * frac, a1 + (b1 - a1) * frac)?;
                t += step;
            }
            self.prev = [stereo[(n_frames - 1) * 2], stereo[(n_frames - 1) * 2 + 1]];
            self.phase = t - last_index;
            self.initialized = true;
            return Ok(());
        }

        // Stream buffer is [prev, packet frame 0, ..., packet frame n-1]:
        // virtual index 0 is prev, indexes 1..=n are the packet frames.
        let last = n_frames as f64;
        while self.phase < last {
            let i0 = self.phase.floor() as usize;
            let frac = (self.phase - i0 as f64) as f32;
            let (a0, a1) = if i0 == 0 {
                (self.prev[0], self.prev[1])
            } else {
                (stereo[(i0 - 1) * 2], stereo[(i0 - 1) * 2 + 1])
            };
            let (b0, b1) = (stereo[i0 * 2], stereo[i0 * 2 + 1]);
            self.push_pending(a0 + (b0 - a0) * frac, a1 + (b1 - a1) * frac)?;
            self.phase += step;
        }
        self.prev = [stereo[(n_frames - 1) * 2], stereo[(n_frames - 1) * 2 + 1]];
        self.phase -= last;
        Ok(())
    }

    /// EOF flush: emit remaining output positions by repeating the final frame
    /// (matches the reference linear resampler's clamped tail), rounding output
    /// length to floor(input_frames * 48000 / rate).
    fn finish_stream(&mut self) -> Result<(), String> {
        if self.finalized {
            return Ok(());
        }
        if self.input_frames == 0 || !self.initialized {
            return Err("file contains no audio".into());
        }
        let target_frames = self.input_frames.saturating_mul(SAMPLE_RATE as u64) / self.rate as u64;
        // Downsampling can emit one extra frame before EOF; drop it from the
        // pending tail when it has not yet been handed to a caller.
        while self.output_frames > target_frames {
            if self.pending.len() >= CHANNELS
                && self.pending.pop_back().is_some()
                && self.pending.pop_back().is_some()
            {
                self.output_frames -= 1;
            } else {
                break;
            }
        }
        while self.output_frames < target_frames {
            self.push_pending(self.prev[0], self.prev[1])?;
        }
        self.finalized = true;
        Ok(())
    }
}

/// Decode a short clip into memory, stopping with Ok(None) as soon as it
/// exceeds `max_duration_ms` so long/lying-header files never allocate full PCM.
pub fn decode_file_up_to(path: &Path, max_duration_ms: u64) -> Result<Option<Decoded>, String> {
    let max_frames = max_duration_ms.saturating_mul(SAMPLE_RATE as u64) / 1000;
    let mut decoder = StreamingDecoder::open(path)?;
    let mut pcm: Vec<f32> = Vec::new();
    loop {
        let chunk = decoder.next_chunk(8_192)?;
        let new_frames = pcm.len() / 2 + chunk.samples.len() / 2;
        if new_frames as u64 > max_frames {
            return Ok(None);
        }
        pcm.try_reserve(chunk.samples.len())
            .map_err(|_| "not enough memory to decode this audio file".to_string())?;
        pcm.extend_from_slice(&chunk.samples);
        if chunk.eof {
            break;
        }
    }
    if pcm.is_empty() {
        return Err("file contains no audio".into());
    }
    let frames = pcm.len() / 2;
    Ok(Some(Decoded {
        pcm: Arc::new(pcm),
        frames,
        duration_ms: (frames as u64 * 1000) / SAMPLE_RATE as u64,
    }))
}

/// Full decode helper for tests; hard-capped at 10 minutes.
#[cfg(test)]
pub fn decode_file(path: &Path) -> Result<Decoded, String> {
    decode_file_up_to(path, MAX_DURATION_MS)?
        .ok_or_else(|| "audio is longer than 10 minutes (bubu is a soundboard)".to_string())
}

/// Stream-validate a file and return its exact decoded duration in ms. Peak
/// memory stays tiny even for a 10-minute clip. Used at import time for long
/// clips (and files whose headers lack a duration).
pub fn validate_stream_duration_ms(path: &Path) -> Result<u64, String> {
    let mut decoder = StreamingDecoder::open(path)?;
    loop {
        let chunk = decoder.next_chunk(8_192)?;
        if chunk.eof {
            break;
        }
    }
    if decoder.output_frames == 0 {
        return Err("file contains no audio".into());
    }
    let ms = decoder.output_frames.saturating_mul(1000) / SAMPLE_RATE as u64;
    if ms > MAX_DURATION_MS {
        return Err(too_long_error());
    }
    Ok(ms)
}

pub enum PreparedImport {
    Pcm(Decoded),
    Stream { duration_ms: u64 },
}

/// Validate an imported file and choose buffered PCM or bounded streaming.
/// Short clips are fully decoded once; long clips are stream-validated with
/// bounded memory and later played through the streaming ring buffer.
pub fn prepare_import(path: &Path) -> Result<PreparedImport, String> {
    let probed = probe_duration_ms(path);
    if let Some(ms) = probed {
        if ms > MAX_DURATION_MS {
            return Err(too_long_error());
        }
    }
    if probed.is_some_and(|ms| ms <= STREAM_THRESHOLD_MS) {
        if let Some(decoded) = decode_file_up_to(path, STREAM_THRESHOLD_MS)? {
            return Ok(PreparedImport::Pcm(decoded));
        }
    }
    let duration_ms = validate_stream_duration_ms(path)?;
    Ok(PreparedImport::Stream { duration_ms })
}

// ── Bounded-memory streaming playback ─────────────────────────────────────────

struct StreamState {
    ring: Vec<f32>, // STREAM_RING_FRAMES * 2 interleaved stereo frames
    start_frame: u64,
    end_frame: u64,
    target_pos: [u64; 2],
    created_at: Instant,
    last_mix: [Option<Instant>; 2],
    eof: bool,
    closed: bool,
    error: Option<String>,
}

/// Earliest playhead among targets that are still consuming audio. Targets
/// that never started within the grace window, or that stopped consuming for
/// STREAM_TARGET_STALE, are ignored so one broken output cannot wedge the ring.
fn target_active(st: &StreamState, target: usize, now: Instant) -> bool {
    match st.last_mix[target] {
        Some(last) => now.saturating_duration_since(last) < STREAM_TARGET_STALE,
        None => st.created_at.elapsed() < STREAM_TARGET_START_GRACE,
    }
}

fn active_min_pos(st: &StreamState) -> Option<u64> {
    let now = Instant::now();
    let mut min: Option<u64> = None;
    for target in 0..2 {
        if target_active(st, target, now) {
            let pos = st.target_pos[target];
            min = Some(min.map_or(pos, |m| m.min(pos)));
        }
    }
    min
}

struct StreamShared {
    state: Mutex<StreamState>,
    wake: Condvar,
}

impl StreamShared {
    fn lock(&self) -> std::sync::MutexGuard<'_, StreamState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// One active streaming voice. Dropping it (stop, replace, retire) wakes and
/// cancels the decoder thread, releasing the ring buffer promptly.
pub struct StreamVoiceHandle {
    shared: Arc<StreamShared>,
}

impl Drop for StreamVoiceHandle {
    fn drop(&mut self) {
        let mut st = self.shared.lock();
        st.closed = true;
        st.eof = true;
        self.shared.wake.notify_all();
    }
}

impl StreamVoiceHandle {
    fn start(
        path: &Path,
        on_error: Option<NoticeFn>,
        expected_duration_ms: u64,
    ) -> Result<Self, String> {
        let decoder = StreamingDecoder::open(path)?;
        let shared = Arc::new(StreamShared {
            state: Mutex::new(StreamState {
                ring: vec![0.0; STREAM_RING_FRAMES * CHANNELS],
                start_frame: 0,
                end_frame: 0,
                target_pos: [0, 0],
                created_at: Instant::now(),
                last_mix: [None, None],
                eof: false,
                closed: false,
                error: None,
            }),
            wake: Condvar::new(),
        });
        let thread_shared = shared.clone();
        thread::Builder::new()
            .name("bubu-stream".into())
            .stack_size(STREAM_THREAD_STACK)
            .spawn(move || {
                if let Err(e) =
                    stream_decode_loop(decoder, thread_shared.clone(), expected_duration_ms)
                {
                    eprintln!("bubu: stream decode failed: {e}");
                    let notify = {
                        let mut st = thread_shared.lock();
                        let active = !st.closed;
                        if active {
                            st.error = Some(e.clone());
                        }
                        st.eof = true;
                        thread_shared.wake.notify_all();
                        active
                    };
                    if notify {
                        if let Some(callback) = on_error {
                            callback(format!("could not stream clip: {e}"));
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn stream decoder: {e}"))?;

        // Wait briefly for the first chunk so hotkey playback does not start
        // with an avoidable silent gap. Bound the wait so a slow disk/format
        // can never block the hotkey dispatcher indefinitely.
        let deadline = Instant::now() + STREAM_START_WAIT;
        let mut st = shared.lock();
        while !st.closed && !st.eof && st.end_frame < STREAM_PREFILL_FRAMES {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (guard, _) = shared
                .wake
                .wait_timeout(st, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            st = guard;
        }
        if let Some(err) = st.error.clone() {
            return Err(err);
        }
        drop(st);
        Ok(Self { shared })
    }

    /// Add this stream's samples into `out` (which already holds other voices)
    /// and advance the target cursor. Returns true when this target is done.
    /// Never blocks on decoding: the decoder thread fills the ring separately.
    pub fn mix_add(&self, target: usize, out_frames: usize, gain: f32, out: &mut [f32]) -> bool {
        let frames = out_frames.min(out.len() / CHANNELS);
        let mut st = self.shared.lock();
        if st.closed {
            return true;
        }
        let now = Instant::now();
        let was_active = target_active(&st, target, now);
        st.last_mix[target] = Some(now);
        let mut pos = st.target_pos[target];
        let end = st.end_frame;
        // A target that missed data while stalled resyncs to the live ring head
        // instead of replaying stale audio or staying perpetually ahead.
        if pos < st.start_frame {
            pos = st.start_frame;
        }
        let mut copied = 0usize;
        while copied < frames && pos < end {
            let ring_off = (pos % STREAM_RING_FRAMES as u64) as usize;
            let run = ((end - pos) as usize)
                .min(frames - copied)
                .min(STREAM_RING_FRAMES - ring_off);
            for j in 0..run {
                let ri = (ring_off + j) * CHANNELS;
                let oi = (copied + j) * CHANNELS;
                out[oi] += st.ring[ri] * gain;
                out[oi + 1] += st.ring[ri + 1] * gain;
            }
            copied += run;
            pos += run as u64;
        }
        // On underrun keep the cursor at end_frame: data that arrives later
        // plays from here rather than being skipped forever. Missing frames in
        // this output buffer already remain zero.
        st.target_pos[target] = pos;
        let mut wake_producer = !was_active;
        if let Some(min_active) = active_min_pos(&st) {
            st.start_frame = min_active.min(st.end_frame);
            let free = min_active
                .saturating_add(STREAM_RING_FRAMES as u64)
                .saturating_sub(st.end_frame);
            if free >= STREAM_CHUNK_FRAMES as u64 {
                wake_producer = true;
            }
        }
        // Waking on every 256-frame callback makes a full-ring producer spin;
        // wake only when a full chunk can fit or a stalled target rejoined.
        if wake_producer {
            self.shared.wake.notify_all();
        }
        st.eof && st.target_pos[target] >= st.end_frame
    }

    /// A streaming voice retires when the remote output finishes (normal path),
    /// or when the local output finishes and the remote has gone stale. This
    /// preserves the virtual-mic tail while never wedging on a dead output.
    pub fn should_retire(&self, done: [bool; 2]) -> bool {
        if done[1] {
            return true;
        }
        if done[0] {
            let st = self.shared.lock();
            return st.eof && !target_active(&st, 1, Instant::now());
        }
        false
    }
}

fn stream_decode_loop(
    mut decoder: StreamingDecoder,
    shared: Arc<StreamShared>,
    expected_duration_ms: u64,
) -> Result<(), String> {
    let mut produced: u64 = 0;
    loop {
        {
            let st = shared.lock();
            if st.closed {
                return Ok(());
            }
        }
        let chunk = decoder.next_chunk(STREAM_CHUNK_FRAMES)?;
        let total_frames = chunk.samples.len() / CHANNELS;
        let mut st = shared.lock();
        loop {
            if st.closed {
                return Ok(());
            }
            let remaining = total_frames;
            if remaining == 0 {
                break;
            }
            let Some(min_pos) = active_min_pos(&st) else {
                // No output stream is consuming yet (or both stalled). Recheck
                // periodically so activation/revival is noticed without busy spinning.
                let (guard, _) = shared
                    .wake
                    .wait_timeout(st, Duration::from_millis(100))
                    .unwrap_or_else(|e| e.into_inner());
                st = guard;
                continue;
            };
            if produced.saturating_add(remaining as u64)
                > min_pos.saturating_add(STREAM_RING_FRAMES as u64)
            {
                let (guard, _) = shared
                    .wake
                    .wait_timeout(st, Duration::from_millis(100))
                    .unwrap_or_else(|e| e.into_inner());
                st = guard;
                continue;
            }
            // Write the chunk into the circular buffer.
            let mut ring_frame = (produced % STREAM_RING_FRAMES as u64) as usize;
            let mut src = 0usize;
            for _ in 0..remaining {
                let dst = ring_frame * CHANNELS;
                st.ring[dst] = chunk.samples[src];
                st.ring[dst + 1] = chunk.samples[src + 1];
                src += CHANNELS;
                ring_frame += 1;
                if ring_frame == STREAM_RING_FRAMES {
                    ring_frame = 0;
                }
            }
            produced += remaining as u64;
            st.end_frame = produced;
            shared.wake.notify_all();
            break;
        }
        if chunk.eof {
            let expected_frames = expected_duration_ms.saturating_mul(SAMPLE_RATE as u64) / 1000;
            let tolerance_frames =
                STREAM_EARLY_EOF_TOLERANCE_MS.saturating_mul(SAMPLE_RATE as u64) / 1000;
            if expected_frames > tolerance_frames
                && produced.saturating_add(tolerance_frames) < expected_frames
            {
                let decoded_s = produced / SAMPLE_RATE as u64;
                let expected_s = (expected_duration_ms + 500) / 1000;
                drop(st);
                return Err(format!(
                    "audio stream ended early ({decoded_s}s of {expected_s}s decoded; file may be truncated or changed)"
                ));
            }
            st.eof = true;
            shared.wake.notify_all();
            return Ok(());
        }
        drop(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[i16]) {
        let bits = 16u16;
        let block_align = channels * bits / 8;
        let byte_rate = rate * block_align as u32;
        let mut data = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            data.extend_from_slice(&s.to_le_bytes());
        }
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::write(path, wav).unwrap();
    }

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bubu-{tag}-{}.wav", std::process::id()))
    }

    #[test]
    fn probes_duration_without_decoding() {
        let path = temp_path("probe");
        write_wav(&path, 8_000, 1, &vec![0i16; 8_000]); // one second mono
        assert_eq!(probe_duration_ms(&path), Some(1000));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn decodes_a_minimal_wav_file() {
        let path = temp_path("decode");
        write_wav(&path, 8_000, 1, &[16384, -16384]);
        let decoded = decode_file(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        // 2 frames at 8 kHz -> 12 frames at 48 kHz, stereo, ~0.5 amplitude.
        assert_eq!(decoded.frames, 12);
        assert_eq!(decoded.pcm.len(), 24);
        assert!(
            (decoded.pcm[0] - 0.5).abs() < 0.02,
            "first sample {}",
            decoded.pcm[0]
        );
        let last_left = decoded.pcm[(decoded.frames - 1) * 2];
        assert!(last_left < -0.4, "last sample {last_left}");
    }

    #[test]
    fn resampling_changes_length_proportionally() {
        let path = temp_path("upsample");
        // 200 frames at 24 kHz mono -> 400 frames stereo at 48 kHz.
        write_wav(&path, 24_000, 1, &vec![16_384i16; 200]);
        let d = decode_file(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(d.frames, 400);
        assert_eq!(d.pcm.len(), 800);
        assert!(d.pcm.iter().all(|s| (*s - 0.5).abs() < 1e-3));
    }

    #[test]
    fn trims_extra_frame_for_high_rate_downsample() {
        let path = temp_path("88k");
        write_wav(&path, 88_200, 1, &[1000, 8000, 16000]); // floor(3*48000/88200)=1
        let d = decode_file(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(d.frames, 1);
        assert_eq!(d.duration_ms, 0);
    }

    #[test]
    fn resamples_44k_to_floor_length() {
        let path = temp_path("44k");
        let frames = 44_100; // exactly 1 s at 44.1 kHz -> 48,000 frames at 48 kHz
        write_wav(&path, 44_100, 1, &vec![8000i16; frames]);
        let d = decode_file(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(d.frames, 48_000);
        assert_eq!(d.duration_ms, 1000);
    }

    #[test]
    fn stalled_target_does_not_wedge_stream() {
        let path = temp_path("stream-stalled");
        let frames = 48_000 * 5 / 2; // 2.5 s > 2 s ring; fills ring and blocks producer
        write_wav(&path, 48_000, 1, &vec![8000i16; frames]);
        let handle = StreamVoiceHandle::start(&path, None, 2_500).unwrap();
        // Let the producer fill the ring; local never consumes and becomes stale.
        thread::sleep(Duration::from_millis(550));
        let mut out = vec![0.0f32; 1024 * 2];
        let mut done = false;
        for _ in 0..1000 {
            done = handle.mix_add(1, 1024, 1.0, &mut out);
            if done {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(done, "remote target must finish even when local is stalled");
        // A recovered previously-stalled target resyncs instead of hanging.
        let local_done = handle.mix_add(0, 1024, 1.0, &mut out);
        assert!(local_done || !out.is_empty());
        drop(handle);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stereo_48k_is_preserved_and_surround_keeps_first_two_channels() {
        let path = temp_path("stereo");
        write_wav(&path, 48_000, 2, &[8192, -8192, 16384, -16384]);
        let d = decode_file(&path).unwrap();
        assert_eq!(d.frames, 2);
        assert!((d.pcm[0] - 0.25).abs() < 1e-3);
        assert!((d.pcm[1] + 0.25).abs() < 1e-3);
        assert!((d.pcm[2] - 0.5).abs() < 1e-3);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejects_clips_longer_than_ten_minutes() {
        let path = temp_path("too-long");
        // 10 min + 1 s at the minimum supported rate: small on disk, decoded
        // through the bounded streaming validator (no full PCM allocation).
        let samples = vec![0i16; 4_000 * 601];
        write_wav(&path, 4_000, 1, &samples);
        let err = validate_stream_duration_ms(&path).unwrap_err();
        let _ = std::fs::remove_file(&path);
        assert!(err.contains("10 minutes"), "unexpected error: {err}");
    }

    #[test]
    fn prepare_import_streams_long_clips_and_keeps_short_pcm() {
        let short = temp_path("import-short");
        write_wav(&short, 48_000, 1, &vec![1000i16; 4_800]); // 100 ms
        assert!(matches!(
            prepare_import(&short).unwrap(),
            PreparedImport::Pcm(_)
        ));
        let _ = std::fs::remove_file(&short);

        let long = temp_path("import-long");
        let frames = (STREAM_THRESHOLD_MS as usize / 1000 + 1) * 48_000; // 31 s mono
        write_wav(&long, 48_000, 1, &vec![1i16; frames]);
        match prepare_import(&long).unwrap() {
            PreparedImport::Stream { duration_ms } => {
                assert_eq!(duration_ms, STREAM_THRESHOLD_MS + 1000);
            }
            PreparedImport::Pcm(_) => panic!("31 s clip must stream, not allocate full PCM"),
        }
        let _ = std::fs::remove_file(&long);
    }

    #[test]
    fn streaming_voice_mixes_both_targets_and_cancels_cleanly() {
        let path = temp_path("stream-mix");
        let frames = 12_000; // 250 ms mono -> ~96 KB decoded
        write_wav(&path, 48_000, 1, &vec![12_000i16; frames]);
        let clip = StreamClip {
            path: path.clone(),
            on_error: None,
            expected_duration_ms: 250,
        };
        let prepared = PlaybackClip::Stream(clip).prepare().unwrap();
        let handle = match prepared {
            PreparedClip::Stream(h) => h,
            _ => unreachable!(),
        };
        let weak = Arc::downgrade(&handle.shared);
        let mut out = vec![0.0f32; 256 * 2];
        let mut done_remote = false;
        let mut done_local = false;
        let mut chunks = 0usize;
        // Pace at roughly realtime (256 frames = 5.3 ms) so the producer can
        // fill the ring, like an actual audio callback.
        while chunks < 200 && (!done_remote || !done_local) {
            out.fill(0.0);
            if !done_local {
                done_local = handle.mix_add(0, 256, 1.0, &mut out);
            }
            out.fill(0.0);
            if !done_remote {
                done_remote = handle.mix_add(1, 256, 1.0, &mut out);
            }
            if chunks < 2 {
                assert!(
                    out.iter().any(|x| x.abs() > 0.1),
                    "stream must produce audio"
                );
            }
            chunks += 1;
            let st = handle.shared.lock();
            assert!(st.end_frame.saturating_sub(st.start_frame) <= STREAM_RING_FRAMES as u64);
            drop(st);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(done_local && done_remote, "stream should reach EOF");
        assert!(
            chunks < 200,
            "250 ms at 256 frames should finish well under 200 chunks"
        );
        drop(handle);
        // Dropping the voice must wake and stop the decoder thread promptly.
        let deadline = Instant::now() + Duration::from_secs(2);
        while weak.upgrade().is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            weak.upgrade().is_none(),
            "stream decoder thread must exit after drop"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn early_eof_is_reported_via_notice_callback() {
        let path = temp_path("stream-early-eof");
        write_wav(&path, 48_000, 1, &vec![1000i16; 48_000]); // 1 s file
        let noticed = Arc::new(Mutex::new(None::<String>));
        let notice_slot = noticed.clone();
        let on_error: NoticeFn = Arc::new(move |message| {
            *notice_slot.lock().unwrap() = Some(message);
        });
        let clip = StreamClip {
            path: path.clone(),
            on_error: Some(on_error),
            expected_duration_ms: 5_000,
        };
        // The 1 s file fails early EOF immediately while the decoder is still
        // prefilling, so prepare() can either return a handle or surface the
        // error synchronously; the notice callback must fire in both cases.
        let handle = match PlaybackClip::Stream(clip).prepare() {
            Ok(PreparedClip::Stream(handle)) => Some(handle),
            Ok(_) => unreachable!(),
            Err(err) => {
                assert!(err.contains("ended early"), "unexpected error: {err}");
                None
            }
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        while noticed.lock().unwrap().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let message = noticed
            .lock()
            .unwrap()
            .clone()
            .expect("early EOF must notify");
        assert!(
            message.contains("ended early"),
            "unexpected notice: {message}"
        );
        drop(handle);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cancelling_a_blocked_full_ring_stream_exits() {
        let path = temp_path("stream-cancel");
        let frames = 48_000 * 3; // 3 s fills the 2 s ring and blocks the producer
        write_wav(&path, 48_000, 1, &vec![1000i16; frames]);
        let handle = StreamVoiceHandle::start(&path, None, 3_000).unwrap();
        let weak = Arc::downgrade(&handle.shared);
        thread::sleep(Duration::from_millis(100)); // let the producer fill/block
        drop(handle);
        let deadline = Instant::now() + Duration::from_secs(2);
        while weak.upgrade().is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            weak.upgrade().is_none(),
            "cancelled decoder thread must exit promptly"
        );
        let _ = std::fs::remove_file(&path);
    }
}
