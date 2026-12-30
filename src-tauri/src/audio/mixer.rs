use std::sync::Arc;

use super::decode::{Decoded, PreparedClip, StreamVoiceHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Local = 0,
    Remote = 1,
}

const MAX_VOICES: usize = 16;
/// Long clips stream with a fixed 2-second ring (~768 KiB) each; cap concurrent
/// stream voices so overlap spam cannot spawn unbounded decoder threads/buffers.
const MAX_STREAM_VOICES: usize = 4;
/// Cap active in-memory voice PCM. Short clips are <= 11.5 MiB each, so this
/// allows several overlapping sounds while preventing high-memory spikes.
const MAX_ACTIVE_PCM_BYTES: usize = 64 * 1024 * 1024;

enum VoiceAudio {
    Pcm {
        pcm: Arc<Decoded>,
        positions: [usize; 2],
    },
    Stream(StreamVoiceHandle),
}

struct Voice {
    sound_id: String,
    audio: VoiceAudio,
    done: [bool; 2],
}

/// Real-time mixer. Every output stream has its own cursor per voice so the local
/// monitor and the virtual mic sink can run independently without drift or locking.
pub struct Mixer {
    voices: Vec<Voice>,
    allow_overlap: bool,
    local_gain: f32,
    remote_gain: f32,
}

impl Mixer {
    pub fn new(local_volume: u8, remote_volume: u8, allow_overlap: bool) -> Self {
        Self {
            voices: Vec::with_capacity(MAX_VOICES),
            allow_overlap,
            local_gain: local_volume.min(100) as f32 / 100.0,
            remote_gain: remote_volume.min(100) as f32 / 100.0,
        }
    }

    pub fn set_volumes(&mut self, local_volume: u8, remote_volume: u8) {
        self.local_gain = local_volume.min(100) as f32 / 100.0;
        self.remote_gain = remote_volume.min(100) as f32 / 100.0;
    }

    pub fn set_overlap(&mut self, allow: bool) {
        self.allow_overlap = allow;
    }

    pub fn is_empty(&self) -> bool {
        self.voices.is_empty()
    }

    /// One-line engine summary for debug exports (no allocation per frame).
    pub fn diagnostics(&self) -> String {
        let streams = self
            .voices
            .iter()
            .filter(|voice| matches!(voice.audio, VoiceAudio::Stream(_)))
            .count();
        let pcm_bytes = self
            .voices
            .iter()
            .filter_map(|voice| match &voice.audio {
                VoiceAudio::Pcm { pcm, .. } => {
                    Some(pcm.pcm.len().saturating_mul(std::mem::size_of::<f32>()))
                }
                VoiceAudio::Stream(_) => None,
            })
            .fold(0usize, usize::saturating_add);
        format!(
            "voices={} streams={} pcm={:.1}MiB overlap={} local={}% remote={}%",
            self.voices.len(),
            streams,
            pcm_bytes as f64 / (1024.0 * 1024.0),
            self.allow_overlap,
            (self.local_gain * 100.0).round() as u8,
            (self.remote_gain * 100.0).round() as u8
        )
    }

    pub fn play(&mut self, sound_id: String, clip: PreparedClip) {
        match clip {
            PreparedClip::Pcm(pcm) => {
                if pcm.frames == 0 {
                    return;
                }
                let bytes = pcm.pcm.len().saturating_mul(std::mem::size_of::<f32>());
                if !self.allow_overlap {
                    self.voices.clear();
                } else {
                    loop {
                        let active_bytes: usize = self
                            .voices
                            .iter()
                            .filter_map(|voice| match &voice.audio {
                                VoiceAudio::Pcm { pcm, .. } => {
                                    Some(pcm.pcm.len().saturating_mul(std::mem::size_of::<f32>()))
                                }
                                VoiceAudio::Stream(_) => None,
                            })
                            .fold(0usize, usize::saturating_add);
                        if self.voices.len() < MAX_VOICES
                            && (self.voices.is_empty()
                                || active_bytes.saturating_add(bytes) <= MAX_ACTIVE_PCM_BYTES)
                        {
                            break;
                        }
                        if self.voices.is_empty() {
                            break;
                        }
                        self.voices.remove(0);
                    }
                }
                self.voices.push(Voice {
                    sound_id,
                    audio: VoiceAudio::Pcm {
                        pcm,
                        positions: [0, 0],
                    },
                    done: [false, false],
                });
            }
            PreparedClip::Stream(handle) => {
                if !self.allow_overlap {
                    self.voices.clear();
                } else {
                    loop {
                        let stream_count = self
                            .voices
                            .iter()
                            .filter(|voice| matches!(&voice.audio, VoiceAudio::Stream(_)))
                            .count();
                        if self.voices.len() < MAX_VOICES && stream_count < MAX_STREAM_VOICES {
                            break;
                        }
                        if self.voices.is_empty() {
                            break;
                        }
                        let victim = if stream_count >= MAX_STREAM_VOICES {
                            self.voices
                                .iter()
                                .position(|voice| matches!(&voice.audio, VoiceAudio::Stream(_)))
                                .unwrap_or(0)
                        } else {
                            0
                        };
                        self.voices.remove(victim);
                    }
                }
                self.voices.push(Voice {
                    sound_id,
                    audio: VoiceAudio::Stream(handle),
                    done: [false, false],
                });
            }
        }
    }

    pub fn stop_sound(&mut self, sound_id: &str) {
        self.voices.retain(|v| v.sound_id != sound_id);
    }

    pub fn stop_all(&mut self) {
        self.voices.clear();
    }

    /// Mix all active voices into `out` (interleaved stereo, arbitrary frame count).
    /// A voice is retired as soon as its remote render cursor completes, which is
    /// the virtual-mic path and is always present; the local monitor may be a few
    /// milliseconds behind and is simply cut at that point.
    pub fn mix(&mut self, target: Target, out: &mut [f32]) {
        out.fill(0.0);
        let t = target as usize;
        let gain = match target {
            Target::Local => self.local_gain,
            Target::Remote => self.remote_gain,
        };
        let out_frames = out.len() / 2;

        for voice in &mut self.voices {
            if voice.done[t] {
                continue;
            }
            let finished = match &mut voice.audio {
                VoiceAudio::Pcm { pcm, positions } => {
                    let pos = positions[t];
                    let available = pcm.frames.saturating_sub(pos);
                    let n = available.min(out_frames);
                    if n > 0 {
                        let src = &pcm.pcm[pos * 2..(pos + n) * 2];
                        let dst = &mut out[..n * 2];
                        for (d, s) in dst.iter_mut().zip(src.iter()) {
                            *d += *s * gain;
                        }
                        positions[t] += n;
                    }
                    positions[t] >= pcm.frames
                }
                VoiceAudio::Stream(handle) => handle.mix_add(t, out_frames, gain, out),
            };
            if finished {
                voice.done[t] = true;
            }
        }

        for s in out.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }

        // PCM voices retire on the remote cursor as before; streaming voices
        // wait for the remote cursor unless the local cursor finished and the
        // remote output has gone stale (see StreamVoiceHandle::should_retire).
        self.voices.retain(|voice| match &voice.audio {
            VoiceAudio::Pcm { .. } => !voice.done[Target::Remote as usize],
            VoiceAudio::Stream(handle) => !handle.should_retire(voice.done),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decode::Decoded;

    fn decoded(samples: Vec<f32>) -> PreparedClip {
        let frames = samples.len() / 2;
        PreparedClip::Pcm(Arc::new(Decoded {
            pcm: Arc::new(samples),
            frames,
            duration_ms: (frames as u64 * 1000) / 48_000,
        }))
    }

    #[test]
    fn mixes_two_voices_with_gain_and_clips() {
        let mut mixer = Mixer::new(50, 100, true);
        mixer.play("a".into(), decoded(vec![0.6, 0.6, 0.6, 0.6]));
        mixer.play("b".into(), decoded(vec![0.6, 0.6, 0.6, 0.6]));
        let mut local = vec![0.0; 4];
        mixer.mix(Target::Local, &mut local);
        assert!(
            (local[0] - 0.6).abs() < 1e-6,
            "two 0.6 voices at 50% gain = 0.6, got {}",
            local[0]
        );
        let mut out = vec![0.0; 4];
        mixer.mix(Target::Remote, &mut out);
        assert!(
            (out[0] - 1.0).abs() < 1e-6,
            "clipped to 1.0, got {}",
            out[0]
        );
    }

    #[test]
    fn multiple_voices_accumulate_without_overlap_blocking_when_enabled() {
        let mut mixer = Mixer::new(100, 100, true);
        mixer.play("a".into(), decoded(vec![0.25, 0.25]));
        mixer.play("b".into(), decoded(vec![0.25, 0.25]));
        let mut out = vec![0.0; 2];
        mixer.mix(Target::Remote, &mut out);
        assert!((out[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn non_overlap_replaces_previous_sound() {
        let mut mixer = Mixer::new(100, 100, false);
        mixer.play("a".into(), decoded(vec![0.25, 0.25]));
        mixer.play("b".into(), decoded(vec![0.75, 0.75]));
        let mut out = vec![0.0; 2];
        mixer.mix(Target::Remote, &mut out);
        assert!((out[0] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn voice_progresses_across_blocks_and_retires() {
        let mut mixer = Mixer::new(100, 100, true);
        mixer.play("a".into(), decoded(vec![1.0, 1.0, 0.5, 0.5, 0.25, 0.25]));
        let mut out = vec![0.0; 4]; // 2 frames
        mixer.mix(Target::Remote, &mut out);
        assert_eq!(out, vec![1.0, 1.0, 0.5, 0.5]);
        assert!(!mixer.is_empty());
        mixer.mix(Target::Remote, &mut out);
        assert_eq!(out, vec![0.25, 0.25, 0.0, 0.0]);
        assert!(mixer.is_empty());
    }

    #[test]
    fn local_and_remote_cursors_are_independent() {
        let mut mixer = Mixer::new(100, 100, true);
        mixer.play("a".into(), decoded(vec![1.0, 1.0, 0.5, 0.5]));
        let mut local = vec![0.0; 2]; // only local consumes first frame
        mixer.mix(Target::Local, &mut local);
        assert_eq!(local, vec![1.0, 1.0]);
        let mut remote = vec![0.0; 4];
        mixer.mix(Target::Remote, &mut remote);
        assert_eq!(remote, vec![1.0, 1.0, 0.5, 0.5]);
        // Local already finished its frame 0 but has frame 1 left; voice retires when remote done.
        assert!(mixer.is_empty());
    }

    #[test]
    fn stop_sound_removes_matching_voices() {
        let mut mixer = Mixer::new(100, 100, true);
        mixer.play("a".into(), decoded(vec![1.0, 1.0]));
        mixer.play("b".into(), decoded(vec![0.5, 0.5]));
        mixer.stop_sound("a");
        let mut out = vec![0.0; 2];
        mixer.mix(Target::Remote, &mut out);
        assert_eq!(out, vec![0.5, 0.5]);
        mixer.stop_all();
        mixer.mix(Target::Remote, &mut out);
        assert_eq!(out, vec![0.0, 0.0]);
    }

    #[test]
    fn diagnostics_summarizes_active_voices() {
        let mut mixer = Mixer::new(60, 100, true);
        assert!(mixer.diagnostics().contains("voices=0"));
        mixer.play("a".into(), decoded(vec![0.5, 0.5, 0.5, 0.5]));
        let line = mixer.diagnostics();
        assert!(line.contains("voices=1"), "{line}");
        assert!(line.contains("streams=0"), "{line}");
        assert!(line.contains("overlap=true"), "{line}");
        assert!(line.contains("local=60%"), "{line}");
    }

    #[test]
    fn odd_buffer_lengths_do_not_panic() {
        let mut mixer = Mixer::new(100, 100, true);
        mixer.play("a".into(), decoded(vec![1.0, 1.0, 1.0, 1.0]));
        let mut out = vec![0.0; 3];
        mixer.mix(Target::Remote, &mut out);
        assert_eq!(out[0], 1.0);
    }
}
