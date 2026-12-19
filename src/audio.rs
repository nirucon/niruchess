//! SID-style chip sounds, synthesized at run time: pulse, triangle, saw and
//! noise voices with ADSR envelopes and pitch slides, a gentle low-pass and
//! soft clipping, played through cpal. Nothing is loaded from files.
//!
//! When there is no audio device the game simply stays silent.
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sfx {
    Move,
    Capture,
    Castle,
    Check,
    Mate,
    Illegal,
    Jingle,
    Blip,
    Select,
    Win,
    Lose,
    Draw,
    Promote,
    Connect,
}

impl Sfx {
    pub const ALL: [Sfx; 14] = [
        Sfx::Move,
        Sfx::Capture,
        Sfx::Castle,
        Sfx::Check,
        Sfx::Mate,
        Sfx::Illegal,
        Sfx::Jingle,
        Sfx::Blip,
        Sfx::Select,
        Sfx::Win,
        Sfx::Lose,
        Sfx::Draw,
        Sfx::Promote,
        Sfx::Connect,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Sfx::Move => "move",
            Sfx::Capture => "capture",
            Sfx::Castle => "castle",
            Sfx::Check => "check",
            Sfx::Mate => "mate",
            Sfx::Illegal => "illegal",
            Sfx::Jingle => "jingle",
            Sfx::Blip => "blip",
            Sfx::Select => "select",
            Sfx::Win => "win",
            Sfx::Lose => "lose",
            Sfx::Draw => "draw",
            Sfx::Promote => "promote",
            Sfx::Connect => "connect",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Wave {
    Pulse(f32),
    Triangle,
    Saw,
    Noise,
}

#[derive(Clone, Copy, Debug)]
struct Note {
    start: f32,
    dur: f32,
    wave: Wave,
    f0: f32,
    f1: f32,
    vol: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

fn midi(n: f32) -> f32 {
    440.0 * 2f32.powf((n - 69.0) / 12.0)
}

fn note(start: f32, dur: f32, wave: Wave, f: f32, vol: f32) -> Note {
    Note {
        start,
        dur,
        wave,
        f0: f,
        f1: f,
        vol,
        attack: 0.002,
        decay: dur * 0.6,
        sustain: 0.6,
        release: 0.03,
    }
}

impl Note {
    fn slide(mut self, to: f32) -> Self {
        self.f1 = to;
        self
    }
    fn env(mut self, a: f32, d: f32, s: f32, r: f32) -> Self {
        self.attack = a;
        self.decay = d;
        self.sustain = s;
        self.release = r;
        self
    }
}

fn notes(s: Sfx) -> Vec<Note> {
    use Wave::*;
    match s {
        Sfx::Move => vec![
            note(0.0, 0.05, Triangle, 520.0, 0.9)
                .slide(260.0)
                .env(0.001, 0.04, 0.2, 0.03),
            note(0.0, 0.012, Noise, 4000.0, 0.25).env(0.0005, 0.01, 0.0, 0.005),
        ],
        Sfx::Capture => vec![
            note(0.0, 0.09, Noise, 2500.0, 0.55)
                .slide(600.0)
                .env(0.001, 0.08, 0.1, 0.04),
            note(0.0, 0.12, Pulse(0.3), 330.0, 0.5)
                .slide(70.0)
                .env(0.001, 0.1, 0.2, 0.04),
        ],
        Sfx::Castle => vec![
            note(0.0, 0.05, Triangle, 440.0, 0.8)
                .slide(240.0)
                .env(0.001, 0.04, 0.2, 0.03),
            note(0.0, 0.01, Noise, 4000.0, 0.2).env(0.0005, 0.01, 0.0, 0.005),
            note(0.09, 0.05, Triangle, 600.0, 0.8)
                .slide(320.0)
                .env(0.001, 0.04, 0.2, 0.03),
            note(0.09, 0.01, Noise, 4000.0, 0.2).env(0.0005, 0.01, 0.0, 0.005),
        ],
        Sfx::Check => vec![
            note(0.0, 0.07, Pulse(0.25), midi(81.0), 0.45).env(0.002, 0.05, 0.6, 0.02),
            note(0.08, 0.07, Pulse(0.25), midi(76.0), 0.45).env(0.002, 0.05, 0.6, 0.02),
            note(0.16, 0.10, Pulse(0.25), midi(81.0), 0.45).env(0.002, 0.08, 0.5, 0.05),
        ],
        Sfx::Mate => {
            let mut v = Vec::new();
            let seq = [69.0, 72.0, 76.0, 81.0, 84.0, 88.0];
            for (i, n) in seq.iter().enumerate() {
                v.push(
                    note(i as f32 * 0.07, 0.07, Pulse(0.25), midi(*n), 0.4)
                        .env(0.002, 0.05, 0.7, 0.02),
                );
            }
            v.push(note(0.42, 0.7, Pulse(0.5), midi(81.0), 0.4).env(0.005, 0.3, 0.5, 0.3));
            v.push(note(0.42, 0.7, Triangle, midi(45.0), 0.8).env(0.005, 0.3, 0.6, 0.3));
            v.push(note(0.42, 0.7, Pulse(0.125), midi(88.0), 0.18).env(0.005, 0.3, 0.5, 0.3));
            v
        }
        Sfx::Illegal => vec![
            note(0.0, 0.14, Pulse(0.5), 98.0, 0.5)
                .slide(82.0)
                .env(0.002, 0.1, 0.5, 0.03),
            note(0.0, 0.14, Saw, 99.5, 0.25)
                .slide(83.0)
                .env(0.002, 0.1, 0.5, 0.03),
        ],
        Sfx::Blip => vec![note(0.0, 0.025, Pulse(0.5), 1250.0, 0.25).env(0.001, 0.02, 0.0, 0.01)],
        Sfx::Select => vec![
            note(0.0, 0.03, Pulse(0.25), 990.0, 0.3).env(0.001, 0.02, 0.4, 0.01),
            note(0.035, 0.05, Pulse(0.25), 1480.0, 0.3).env(0.001, 0.04, 0.3, 0.02),
        ],
        Sfx::Promote => {
            let mut v = Vec::new();
            for (i, n) in [72.0, 76.0, 79.0, 84.0].iter().enumerate() {
                v.push(
                    note(i as f32 * 0.045, 0.05, Pulse(0.25), midi(*n), 0.35)
                        .env(0.001, 0.04, 0.5, 0.02),
                );
            }
            v
        }
        Sfx::Connect => vec![
            note(0.0, 0.06, Triangle, midi(76.0), 0.7),
            note(0.07, 0.09, Triangle, midi(83.0), 0.7),
        ],
        Sfx::Win => {
            let mut v = Vec::new();
            for (i, n) in [72.0, 76.0, 79.0, 84.0, 79.0, 84.0].iter().enumerate() {
                v.push(
                    note(i as f32 * 0.1, 0.1, Pulse(0.25), midi(*n), 0.4)
                        .env(0.002, 0.07, 0.6, 0.03),
                );
            }
            v.push(note(0.6, 0.5, Pulse(0.25), midi(88.0), 0.4).env(0.004, 0.3, 0.5, 0.25));
            v.push(note(0.0, 1.1, Triangle, midi(48.0), 0.7).env(0.004, 0.6, 0.5, 0.3));
            v
        }
        Sfx::Lose => {
            let mut v = Vec::new();
            for (i, n) in [76.0, 72.0, 69.0, 64.0].iter().enumerate() {
                v.push(
                    note(i as f32 * 0.16, 0.16, Pulse(0.4), midi(*n), 0.35)
                        .slide(midi(*n - 0.4))
                        .env(0.004, 0.12, 0.5, 0.05),
                );
            }
            v.push(
                note(0.64, 0.6, Triangle, midi(40.0), 0.8)
                    .slide(midi(38.0))
                    .env(0.004, 0.4, 0.4, 0.3),
            );
            v
        }
        Sfx::Draw => vec![
            note(0.0, 0.16, Pulse(0.25), midi(76.0), 0.35),
            note(0.18, 0.3, Pulse(0.25), midi(74.0), 0.35).env(0.003, 0.2, 0.5, 0.15),
            note(0.0, 0.5, Triangle, midi(50.0), 0.6),
        ],
        Sfx::Jingle => jingle(),
    }
}

/// The title jingle: a short tune in A minor with a triangle bass and a
/// fast arpeggio, about two and a half seconds.
fn jingle() -> Vec<Note> {
    use Wave::*;
    let step = 0.105;
    let mut v = Vec::new();
    // Lead: (midi, sixteenths).
    let lead: [(f32, u32); 12] = [
        (69.0, 1),
        (72.0, 1),
        (76.0, 1),
        (81.0, 2),
        (79.0, 1),
        (76.0, 1),
        (77.0, 1),
        (76.0, 1),
        (74.0, 2),
        (71.0, 1),
        (72.0, 1),
        (69.0, 6),
    ];
    let mut t = 0.0;
    for (n, len) in lead {
        let d = len as f32 * step;
        v.push(note(t, d * 0.92, Pulse(0.25), midi(n), 0.32).env(0.003, 0.08, 0.65, 0.05));
        t += d;
    }
    // Bass, one note per four sixteenths: A F G E then A.
    let bass = [45.0, 41.0, 43.0, 40.0, 45.0];
    for (i, n) in bass.iter().enumerate() {
        let len = if i == 4 { 6.0 } else { 4.0 };
        v.push(
            note(
                i as f32 * 4.0 * step,
                len * step * 0.95,
                Triangle,
                midi(*n),
                0.75,
            )
            .env(0.003, 0.1, 0.7, 0.05),
        );
    }
    // Arpeggio chords, 35 ms per step, quiet.
    let chords: [[f32; 3]; 5] = [
        [69.0, 72.0, 76.0],
        [65.0, 69.0, 72.0],
        [67.0, 71.0, 74.0],
        [64.0, 68.0, 71.0],
        [69.0, 72.0, 76.0],
    ];
    for (i, ch) in chords.iter().enumerate() {
        let start = i as f32 * 4.0 * step;
        let len = if i == 4 { 6.0 } else { 4.0 } * step;
        let mut tt = start;
        let mut k = 0;
        while tt < start + len - 0.01 {
            v.push(
                note(tt, 0.034, Pulse(0.125), midi(ch[k % 3] + 12.0), 0.12)
                    .env(0.001, 0.02, 0.5, 0.005),
            );
            tt += 0.035;
            k += 1;
        }
    }
    // A drum tick on each beat.
    for b in 0..5 {
        v.push(
            note(b as f32 * 4.0 * step, 0.03, Noise, 6000.0, 0.18).env(0.0005, 0.025, 0.0, 0.01),
        );
    }
    v
}

struct Voice {
    n: Note,
    t: f32,
    phase: f32,
    lfsr: u32,
    noise: f32,
}

/// The mixer: plays any number of notes at `rate`.
pub struct Synth {
    rate: f32,
    voices: Vec<Voice>,
    lp: f32,
    pub volume: f32,
    seed: u32,
}

impl Synth {
    pub fn new(rate: u32) -> Self {
        Synth {
            rate: rate as f32,
            voices: Vec::new(),
            lp: 0.0,
            volume: 0.7,
            seed: 0x1234_5678,
        }
    }

    pub fn trigger(&mut self, s: Sfx) {
        for n in notes(s) {
            if self.voices.len() >= 64 {
                break;
            }
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            self.voices.push(Voice {
                n,
                t: -n.start,
                phase: 0.0,
                lfsr: self.seed | 1,
                noise: 0.0,
            });
        }
    }

    pub fn idle(&self) -> bool {
        self.voices.is_empty()
    }

    /// Mono samples into `out`.
    pub fn render(&mut self, out: &mut [f32]) {
        let dt = 1.0 / self.rate;
        let cutoff = 1.0 - (-2.0 * std::f32::consts::PI * 7000.0 / self.rate).exp();
        for s in out.iter_mut() {
            let mut mix = 0.0f32;
            for v in self.voices.iter_mut() {
                v.t += dt;
                if v.t < 0.0 {
                    continue;
                }
                let n = &v.n;
                let p = (v.t / n.dur.max(1e-4)).min(1.0);
                // Exponential slide.
                let f = n.f0 * (n.f1 / n.f0).powf(p);
                let env = envelope(n, v.t);
                let old = v.phase;
                v.phase = (v.phase + f * dt).fract();
                let x = match n.wave {
                    Wave::Pulse(w) => {
                        if v.phase < w {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    Wave::Triangle => 1.0 - 4.0 * (v.phase - 0.5).abs(),
                    Wave::Saw => 2.0 * v.phase - 1.0,
                    Wave::Noise => {
                        if v.phase < old {
                            // 23-bit LFSR like the SID's noise generator.
                            let bit = ((v.lfsr >> 22) ^ (v.lfsr >> 17)) & 1;
                            v.lfsr = ((v.lfsr << 1) | bit) & 0x7f_ffff;
                            v.noise = (v.lfsr & 0xff) as f32 / 127.5 - 1.0;
                        }
                        v.noise
                    }
                };
                mix += x * env * n.vol;
            }
            self.voices.retain(|v| v.t < v.n.dur + v.n.release);
            self.lp += (mix - self.lp) * cutoff;
            let y = (self.lp * 0.45 * self.volume).tanh();
            *s = y;
        }
    }
}

fn envelope(n: &Note, t: f32) -> f32 {
    if t < n.attack {
        return t / n.attack.max(1e-5);
    }
    if t < n.dur {
        let td = t - n.attack;
        if td < n.decay {
            1.0 - (1.0 - n.sustain) * (td / n.decay.max(1e-5))
        } else {
            n.sustain
        }
    } else {
        let td = n.dur - n.attack;
        let held = if td < n.decay {
            1.0 - (1.0 - n.sustain) * (td / n.decay.max(1e-5))
        } else {
            n.sustain
        };
        let r = (t - n.dur) / n.release.max(1e-5);
        held * (1.0 - r).max(0.0)
    }
}

enum Cmd {
    Play(Sfx),
    Volume(f32),
}

/// The audio output. Silent when no device could be opened.
pub struct Audio {
    tx: Option<Sender<Cmd>>,
    _stream: Option<cpal::Stream>,
    pub muted: bool,
    /// An output device was asked for (false for screenshots and tests).
    pub tried: bool,
}

impl Audio {
    pub fn silent() -> Self {
        Audio {
            tx: None,
            _stream: None,
            muted: true,
            tried: false,
        }
    }

    pub fn open(volume: u8, muted: bool) -> Self {
        match open_stream(volume) {
            Some((tx, stream)) => Audio {
                tx: Some(tx),
                _stream: Some(stream),
                muted,
                tried: true,
            },
            None => Audio {
                tx: None,
                _stream: None,
                muted,
                tried: true,
            },
        }
    }

    pub fn available(&self) -> bool {
        self.tx.is_some()
    }

    pub fn play(&self, s: Sfx) {
        if self.muted {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Play(s));
        }
    }

    pub fn set_volume(&self, volume: u8) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Volume(volume as f32 / 10.0));
        }
    }
}

fn open_stream(volume: u8) -> Option<(Sender<Cmd>, cpal::Stream)> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    let (tx, rx) = channel::<Cmd>();
    let mut synth = Synth::new(rate);
    synth.volume = volume as f32 / 10.0;
    let err = |e| eprintln!("niruchess: audio: {e}");
    let mut mono: Vec<f32> = Vec::new();
    macro_rules! build {
        ($t:ty, $conv:expr) => {{
            let rx: Receiver<Cmd> = rx;
            device
                .build_output_stream(
                    &config,
                    move |data: &mut [$t], _| {
                        while let Ok(c) = rx.try_recv() {
                            match c {
                                Cmd::Play(s) => synth.trigger(s),
                                Cmd::Volume(v) => synth.volume = v,
                            }
                        }
                        let frames = data.len() / channels.max(1);
                        mono.resize(frames, 0.0);
                        if synth.idle() {
                            mono.fill(0.0);
                        } else {
                            synth.render(&mut mono);
                        }
                        for (i, frame) in data.chunks_mut(channels.max(1)).enumerate() {
                            let v: $t = $conv(mono[i]);
                            frame.fill(v);
                        }
                    },
                    err,
                    None,
                )
                .ok()?
        }};
    }
    let stream = match format {
        cpal::SampleFormat::F32 => build!(f32, |x: f32| x),
        cpal::SampleFormat::I16 => build!(i16, |x: f32| (x * 32767.0) as i16),
        cpal::SampleFormat::U16 => build!(u16, |x: f32| ((x * 0.5 + 0.5) * 65535.0) as u16),
        cpal::SampleFormat::I32 => build!(i32, |x: f32| (x as f64 * 2147483647.0) as i32),
        _ => return None,
    };
    stream.play().ok()?;
    Some((tx, stream))
}

/// Render a sound to a 16-bit mono WAV (for tests and listening).
pub fn render_wav(s: Sfx, rate: u32, secs: f32) -> Vec<u8> {
    let mut synth = Synth::new(rate);
    synth.volume = 0.8;
    synth.trigger(s);
    let mut buf = vec![0f32; (rate as f32 * secs) as usize];
    synth.render(&mut buf);
    let mut out = Vec::with_capacity(44 + buf.len() * 2);
    let data_len = (buf.len() * 2) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for x in buf {
        out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_audible_bounded_and_ends() {
        for s in Sfx::ALL {
            let mut synth = Synth::new(48000);
            synth.trigger(s);
            let mut buf = vec![0f32; 48000 * 4];
            synth.render(&mut buf);
            let peak = buf.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.02, "{s:?} is silent");
            assert!(peak <= 1.0, "{s:?} clips");
            assert!(buf.iter().all(|x| x.is_finite()));
            assert!(synth.idle(), "{s:?} does not end within 4 s");
        }
    }

    #[test]
    fn wav_header() {
        let w = render_wav(Sfx::Move, 22050, 0.2);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(w.len(), 44 + (22050.0f32 * 0.2) as usize * 2);
    }
}
