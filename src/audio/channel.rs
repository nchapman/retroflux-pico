use std::{cell::OnceCell, sync::LazyLock};

use super::{
    Music, RATE, Sound,
    synth::{Effects, Noise, Voice, blend},
};

pub(super) struct Controls {
    pub dt: f64,
    octave_down: bool,
    forced: [bool; 4],
    distort: u8,
    // Controls live for one render block, during which sound RAM is immutable.
    ends: [OnceCell<u8>; 64],
}

impl Controls {
    pub fn read(ram: &[u8], index: usize) -> Self {
        let bit = 1 << index;
        let high = bit << 4;
        let [rate, echo, clip, damp] = [ram[0x5f40], ram[0x5f41], ram[0x5f42], ram[0x5f43]];
        Self {
            dt: if rate & bit != 0 { 0.5 } else { 1.0 } / RATE,
            octave_down: rate & high != 0,
            forced: [
                echo & high != 0,
                echo & bit != 0,
                damp & high != 0,
                damp & bit != 0,
            ],
            distort: (clip >> index) & 0x11,
            ends: [const { OnceCell::new() }; 64],
        }
    }

    fn audible_end(&self, id: u8, sound: &Sound<'_>) -> u8 {
        *self.ends[usize::from(id & 63)].get_or_init(|| {
            (0..32)
                .rfind(|n| sound.0[n * 2 + 1] & 14 != 0)
                .map_or(0, |n| (n + 1) as u8)
        })
    }

    #[inline]
    fn pcm(distort: u8, signal: f32) -> i32 {
        let x = (signal.clamp(-0.99, 0.99) * 32768.0) as i32;
        let quantized = match distort {
            0 => return x,
            0x10 if x < 0 => x - 4096,
            _ => x,
        };
        i32::from((quantized / 4096 * 0x1249) as i16)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct Cursor {
    pub id: Option<u8>,
    #[serde(with = "super::clock")]
    pub position: f64,
    #[serde(with = "super::clock")]
    elapsed: f64,
    prev_key: u8,
    prev_volume: f32,
}

#[inline]
fn hz(key: u8) -> f32 {
    // A restored cursor's previous key can span the full byte range.
    static HZ: LazyLock<[f32; 256]> =
        LazyLock::new(|| std::array::from_fn(|key| 440.0 * ((key as f32 - 33.0) / 12.0).exp2()));
    HZ[usize::from(key)]
}

// Single-note saw sweeps and slides place interpolation *before* the
// phase-step truncation and octave shift. The final entry bridges B to C.
fn console_pitch(note: f32) -> f32 {
    const OCTAVE: [u16; 13] = [
        523, 554, 587, 622, 659, 698, 740, 784, 831, 880, 932, 984, 1046,
    ];
    // Custom instruments add the parent key relative to C-2 before
    // truncation, extending the note range down by two octaves.
    let key = note.floor() as i32;
    let i = key.rem_euclid(12) as usize;
    let hz = blend(
        f32::from(OCTAVE[i]),
        f32::from(OCTAVE[i + 1]),
        note - key as f32,
    );
    let step = (f64::from(hz) * 65536.0 / RATE) as u32;
    let delta = (step << ((key + 24) / 12)) >> 5;
    delta as f32 * (RATE as f32 / 65536.0)
}

// A custom note transposes its child's semitones before pitch lookup.
// Vibrato and drop multiply the resulting frequency instead.
struct ParentPitch {
    filters: u8,
    transpose: f32,
    bend: f32,
    hz_ratio: f32,
}

struct Playback {
    parent: Option<ParentPitch>,
    length: f64,
    music: bool,
    release: bool,
}

impl Playback {
    fn has_echo(&self, sound: &Sound<'_>) -> bool {
        let filters = self
            .parent
            .as_ref()
            .map_or(sound.0[64], |parent| parent.filters);
        !(filters / 24).is_multiple_of(3)
    }

    fn plain_pitch(&self, note: f32) -> f32 {
        match &self.parent {
            Some(parent) => console_pitch(note + parent.transpose) * parent.bend,
            None => console_pitch(note),
        }
    }

    fn pitch(&self, key: u8, plain: bool) -> f32 {
        if plain && self.parent.is_none() {
            // Ordinary notes and arpeggios only select six-bit keys. Slides
            // and transposed children still need fractional interpolation.
            static PITCH: LazyLock<[f32; 64]> =
                LazyLock::new(|| std::array::from_fn(|key| console_pitch(key as f32)));
            PITCH[usize::from(key)]
        } else if plain {
            self.plain_pitch(f32::from(key))
        } else {
            hz(key) * self.parent.as_ref().map_or(1.0, |parent| parent.hz_ratio)
        }
    }
}

impl Cursor {
    fn note(
        &mut self,
        sound: &Sound<'_>,
        voice: &mut Voice,
        control: &Controls,
        play: &Playback,
        pos: f64,
        rate: f64,
    ) -> f32 {
        let speed = sound.speed().max(1);
        let n = pos as usize;
        let lo = sound.0[n * 2];
        let hi = sound.0[n * 2 + 1];
        let key = lo & 63;
        let mut semitone = f32::from(key);
        let volume = f32::from(hi >> 1 & 7) / 7.0;
        let effect = hi >> 4 & 7;
        // Header bit 0 is inaudible on all eight unfiltered instruments.
        let filters = sound.0[64] & !1;
        let slide_out = effect == 1 && self.prev_volume > 0.0 && filters == 0;
        let echo = play.has_echo(sound);
        if volume > 0.0 || slide_out || hi & 128 != 0 || echo {
            voice.key = key;
            voice.volume = volume;
            voice.instrument = lo >> 6 | (hi & 1) << 2;
            voice.custom = hi & 128 != 0;
            voice.filters = match &play.parent {
                Some(parent) => {
                    // Buzz belongs to the oscillator. A parent detune
                    // overrides the child's; echo and damping are sends.
                    let detune = if parent.filters / 8 % 3 == 0 {
                        filters / 8 % 3
                    } else {
                        0
                    };
                    (((parent.filters % 216) & !7) + detune * 8) | (filters & 7)
                }
                None => filters,
            };
            voice.music = play.music;
            voice.console_noise = voice.instrument == 6
                && !voice.custom
                && voice.filters == 0
                && play.parent.is_none();
            let plain = voice.plain();
            voice.frequency = play.pitch(key, plain);
            let ticks = (pos * f64::from(speed) + 1e-7) as usize;
            let discrete = plain || voice.custom;
            let t = if discrete {
                (ticks % usize::from(speed)) as f32 / f32::from(speed)
            } else {
                pos.fract() as f32
            };
            match effect {
                1 if discrete => {
                    // Interpolate semitones first, then adjacent table entries.
                    // On later child slides the last tick already uses the
                    // target. Opening slides use the outer cursor timing.
                    let t = if play.parent.is_some()
                        && n != 0
                        && (ticks + 1).is_multiple_of(usize::from(speed))
                    {
                        1.0
                    } else {
                        t
                    };
                    let from = if n == 0 { 24 } else { self.prev_key & 63 };
                    semitone = blend(f32::from(from), semitone, t);
                    if plain {
                        voice.frequency = play.plain_pitch(semitone);
                    }
                    // Note zero starts at C-2 and target volume even on a loop.
                    // Later slides blend levels, including after a rest.
                    if n != 0 {
                        voice.volume = blend(self.prev_volume, volume, t);
                    }
                }
                1 => {
                    voice.frequency = blend(hz(self.prev_key), voice.frequency, t);
                    if self.prev_volume > 0.0 {
                        voice.volume = blend(self.prev_volume, volume, t);
                    }
                }
                2 if discrete => {
                    let depth = [0, 1, 2, 1, 0, -1, -2, -1][ticks / 2 % 8];
                    voice.frequency *= 1.0 + depth as f32 / 128.0;
                }
                2 => {
                    let wobble = ((7.5 * pos / rate).fract() - 0.5).abs() - 0.25;
                    voice.frequency =
                        blend(voice.frequency, voice.frequency * 1.0594631, wobble as f32);
                }
                3 => voice.frequency *= 1.0 - t,
                4 => voice.volume *= t,
                5 => voice.volume *= 1.0 - t,
                fx @ (6 | 7) => {
                    let multiplier = (if speed <= 8 { 8 } else { 4 }) >> (fx - 6);
                    let sub = if discrete {
                        (ticks / (16 / multiplier)) & 3
                    } else {
                        (f64::from(multiplier as u8) * 7.5 * pos / rate) as usize & 3
                    };
                    let key = sound.0[((n & !3) + sub) * 2] & 63;
                    if voice.custom {
                        semitone = f32::from(key);
                    } else {
                        voice.frequency = play.pitch(key, plain);
                    }
                }
                _ => {}
            }
            if control.octave_down && !voice.custom {
                voice.frequency *= 0.5;
            }
            if voice.console_noise {
                let tick = pos * f64::from(speed);
                if (tick - tick.round()).abs() < 1e-7 {
                    voice.noise_tick();
                }
            }
            // Echo clocks the pitch of rests and muted fade-in ticks alike.
            // Retriggering the channel inherits that oscillator phase.
            if plain && voice.volume == 0.0 && !echo {
                *voice = voice.silent();
            } else if !voice.custom {
                voice.advance(control.dt);
            }
        }
        // A single-note loop still crosses a note boundary when it wraps.
        if n != self.position as usize || self.position < pos {
            self.prev_key = key;
            self.prev_volume = volume;
        }
        semitone
    }

    #[inline(always)]
    fn advance(
        &mut self,
        ram: &[u8],
        voice: &mut Voice,
        control: &Controls,
        play: Playback,
    ) -> f32 {
        let Some(id) = self.id else {
            return 0.0;
        };
        let sound = Sound::read(ram, id);
        let speed = sound.speed().max(1);
        // The speed byte has only 255 effective rates, even with live RAM edits.
        const RATES: [f64; 256] = {
            let mut rates = [0.0; 256];
            let mut n = 1;
            while n < rates.len() {
                rates[n] = RATE / (183.0 * n as f64);
                n += 1;
            }
            rates
        };
        let rate = RATES[usize::from(speed)];
        let step = rate * control.dt;
        let pos = self.position;
        self.position += step;
        self.elapsed += step;
        // Integer sample counts per note can land just below a boundary
        // after repeated additions (e.g. 3 notes at speed 8 = 4392 samples).
        for n in [&mut self.position, &mut self.elapsed] {
            if (*n - n.round()).abs() < 1e-9 {
                *n = n.round();
            }
        }
        if !play.release {
            self.position = sound.wrap(self.position);
        }
        let semitone = if pos < 32.0 {
            self.note(&sound, voice, control, &play, pos, rate)
        } else {
            0.0
        };
        // Length counts elapsed notes, not the absolute position after
        // an offset or wrap. Music does not trim trailing silent notes.
        let mut end = if play.length > 0.0 { play.length } else { 32.0 };
        let mut bounded = play.length > 0.0 || !sound.looping();
        if !play.music {
            if let Some(stop) = sound.cutoff() {
                end = end.min(f64::from(stop));
                bounded = true;
            }
            if !sound.looping() && !play.has_echo(&sound) {
                end = end.min(f64::from(control.audible_end(id, &sound)));
            }
        }
        if bounded && self.elapsed >= end {
            self.id = None;
        }
        semitone
    }
}

// A desktop tick's first sample belongs to the next output interval.
// Defer the preview and random draws until then: a new SFX can replace
// the next tick between callbacks, before the old voice releases.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct PendingNoise {
    gain: f32,
    forced: [bool; 4],
    distort: u8,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct Channel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_noise: Option<PendingNoise>,
    pub main: Cursor,
    pub music: bool,
    // Only pre-split checkpoints can have a suspended music track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<u8>,
    pub release: bool,
    length: f64,
    custom: Cursor,
    previous: (u8, u8),
    voice: Voice,
    tail: Voice,
    fade: f32,
    effects: Effects,
    #[serde(default)]
    noise_buffer: super::noise::Buffer,
    #[serde(default)]
    idle_phase: Option<u16>,
    // Desktop audio_rec starts at zero attack gain. Carry the last PCM
    // sample across callbacks so a newly masked track cuts on the boundary.
    #[serde(default)]
    pub delay: Option<i16>,
}

impl Channel {
    pub fn start_at(&mut self, phase: u16) {
        self.idle_phase = Some(phase);
        self.voice.secondary = phase;
    }

    pub fn launch(&mut self, id: u8, position: f64, length: f64, music: bool) {
        self.main = Cursor {
            id: Some(id),
            position: position.max(0.0),
            // An offset starts without a previous key, not at C-2.
            prev_key: if position == 0.0 { 24 } else { 0 },
            ..Cursor::default()
        };
        self.length = length;
        self.music = music;
        self.release = false;
        // At a nonzero SFX offset, play() compares the incoming key and
        // instrument to the last audible pair before restarting the child.
        if position == 0.0 || music {
            self.previous = (255, 255);
        }
    }

    fn resume(&mut self, ram: &[u8], tick: f64) {
        let Some(id) = self.pending.take() else {
            return;
        };
        let sound = Sound::read(ram, id);
        let mut pos = tick / f64::from(sound.speed().max(1));
        if sound.looping() && !self.release {
            pos = sound.wrap(pos);
        } else if pos > 32.0 {
            return;
        }
        self.launch(id, f64::from(pos as f32), 0.0, true);
    }

    #[inline]
    fn play(&mut self, ram: &[u8], control: &Controls, voice: &mut Voice) -> bool {
        if self.main.id.is_some()
            && let Some(phase) = self.idle_phase.take()
        {
            voice.phase = f32::from(phase) / 65536.0;
        }
        let before = self.main.position;
        let play = Playback {
            parent: None,
            length: self.length,
            music: self.music,
            release: self.release,
        };
        let semitone = self.main.advance(ram, voice, control, play);
        let note = (voice.instrument, voice.key);
        let changed = self.previous != note;
        self.previous = note;
        if !voice.custom {
            return voice.volume > 0.0;
        }
        let after = self.main.position;
        if changed
            || after < before
            || (self.custom.id.is_none() && before.floor() != after.floor())
        {
            self.custom.id = Some(voice.instrument);
            self.custom.position = 0.0;
            self.custom.elapsed = 0.0;
        }
        // Only the child owns an oscillator. A rest or exhausted child
        // must not leak the outer instrument number as a waveform.
        let gain = voice.volume_256() as f32 / 1792.0;
        let echo = !(voice.filters / 24).is_multiple_of(3);
        let bend = voice.frequency / hz(voice.key);
        // Filtered children use a frequency ratio, but must follow the same
        // moving parent key as unfiltered children during slides and arpeggios.
        let parent_hz = if semitone == f32::from(voice.key) {
            voice.frequency
        } else {
            let low = semitone.floor() as u8;
            blend(hz(low), hz(semitone.ceil() as u8), semitone.fract()) * bend
        };
        let child = Playback {
            parent: Some(ParentPitch {
                filters: voice.filters,
                transpose: semitone - 24.0,
                bend,
                hz_ratio: parent_hz / hz(24),
            }),
            length: 0.0,
            music: false,
            release: false,
        };
        *voice = voice.silent();
        self.custom.advance(ram, voice, control, child);
        if gain == 0.0 && !echo {
            // Echo keeps the oscillator running even through a muted attack.
            *voice = self.voice.silent();
            return false;
        }
        voice.volume *= gain;
        voice.music = self.music;
        // A silent child can still clock the noise generator.
        true
    }

    pub fn begin_idle(&mut self, paused: bool) -> bool {
        if !paused && (self.main.id.is_some() || self.pending.is_some()) {
            return false;
        }
        let silent = self.voice.silent();
        if self.pending_noise.is_some()
            || self.delay.unwrap_or_default() != 0
            || self.fade > 0.0
            || silent.changed(&self.voice)
            || !self.effects.settled()
        {
            return false;
        }
        // The first silent sample clears note metadata but retains oscillator
        // and noise phase. Pausing bypasses play(), including its note update.
        self.voice = silent;
        if !paused {
            self.previous = (0, 0);
        }
        true
    }

    pub fn skip_idle(&mut self, samples: usize) {
        self.effects.skip(samples);
    }

    fn preview_tick(&self, ram: &[u8], control: &Controls, voice: &Voice) -> Voice {
        let mut following = voice.silent();
        self.main.clone().advance(
            ram,
            &mut following,
            control,
            Playback {
                parent: None,
                length: self.length,
                music: self.music,
                release: self.release,
            },
        );
        following
    }

    fn noise_sample(
        &mut self,
        ram: &[u8],
        control: &Controls,
        noise: &mut Noise,
        voice: &Voice,
        music: &Music,
    ) -> f32 {
        let gain = music.gain;
        if !self.voice.console_noise {
            let phase = ((voice.phase * 65536.0) as u16).wrapping_sub(voice.delta());
            self.noise_buffer.start(&mut noise.1, voice, phase);
        } else if self.noise_buffer.empty() {
            // A tick starts one sample before its first nonzero attack gain.
            // Preview the next note without advancing the visible cursor.
            if self.delay.is_some() && self.fade <= 0.0 {
                self.pending_noise = Some(PendingNoise {
                    gain,
                    forced: control.forced,
                    distort: control.distort,
                });
                return 0.0;
            }
            let mut following = self.preview_tick(ram, control, voice);
            following.latch_music_gain(music);
            self.noise_buffer
                .boundary(&mut noise.1, voice, &following, self.main.id.is_none());
        }
        self.noise_buffer.output(voice.music, gain)
    }

    pub fn sample(
        &mut self,
        ram: &[u8],
        control: &Controls,
        music: &Music,
        noise: &mut Noise,
        paused: bool,
    ) -> i32 {
        if let Some(pending) = self.pending_noise.take() {
            let mut following = self.preview_tick(ram, control, &self.voice);
            following.latch_music_gain(music);
            self.noise_buffer.boundary(
                &mut noise.1,
                &self.voice,
                &following,
                self.main.id.is_none(),
            );
            let signal = self.noise_buffer.output(self.voice.music, pending.gain);
            let sends = pending.forced.map(f32::from);
            let signal = self.effects.echo(signal, sends);
            let filtered = self.effects.damp(signal, sends);
            self.delay = Some(if pending.distort == 0 {
                (filtered * 32768.0) as i16
            } else {
                Controls::pcm(pending.distort, filtered) as i16
            });
        }
        let mut next = self.voice.silent();
        let mut signal = 0.0;
        if !paused {
            if self.main.id.is_none() {
                self.resume(ram, music.tick);
            }
            let playing = self.play(ram, control, &mut next);
            if playing && next.music && music.slope > 0.0 && music.gain == 0.0 {
                // The note cursor advances during a silent fade-in callback,
                // but its oscillator hasn't attacked yet.
                next = self.voice.silent();
            } else if playing {
                next.latch_music_gain(music);
                signal = if next.console_noise {
                    self.noise_sample(ram, control, noise, &next, music)
                } else {
                    next.output(noise, music.gain)
                };
            }
        }
        if next.changed(&self.voice) {
            if self.fade <= 0.0 {
                self.tail = self.voice.clone();
                // A completed noise burst clocks one last tick at the start
                // of release. A direct switch to a phaser instead retains
                // the previous tick's phase on the incoming voice.
                if self.tail.console_noise && self.main.id.is_none() {
                    self.tail.noise_tick();
                }
            }
            self.fade = 1.0;
            next.phase = next.phase.fract();
        }
        self.voice = next;
        if self.pending_noise.is_some() {
            return i32::from(self.delay.unwrap_or_default());
        }
        let mut sends = self.voice.sends();
        for (send, forced) in sends.iter_mut().zip(control.forced) {
            if forced {
                *send = 1.0;
            }
        }
        signal = self.effects.echo(signal, sends);
        if self.fade > 0.0 {
            let plain = self.voice.plain() && self.tail.plain();
            if plain {
                self.fade -= 1.0 / 64.0;
            }
            self.tail.advance(control.dt);
            if plain && self.fade == 0.0 && self.main.id.is_none() {
                // A stopped voice leaves the oscillator at the end of
                // its release. A rest inside an active sound does not.
                self.idle_phase = Some((self.tail.phase * 65536.0) as u16);
                self.voice.secondary = self.tail.secondary;
            }
            let outgoing = if self.tail.console_noise {
                self.noise_buffer.output(self.tail.music, music.gain)
            } else {
                self.tail.output(noise, music.gain)
            };
            // Each voice adds and truncates feedback before the crossfade.
            signal = blend(signal, self.effects.echo(outgoing, sends), self.fade);
            if !plain {
                self.fade -= (130.0 * control.dt) as f32;
            }
        }
        let filtered = self.effects.damp(signal, sends);
        let pcm = if control.distort == 0
            && (self.voice.console_noise || (self.fade > 0.0 && self.tail.console_noise))
        {
            // The noise voice has already narrowed to signed PCM. Leave
            // its full range intact for the pair compressor.
            (filtered * 32768.0) as i16 as i32
        } else {
            Controls::pcm(control.distort, filtered)
        };
        match &mut self.delay {
            Some(last) => i32::from(std::mem::replace(last, pcm as i16)),
            None => pcm,
        }
    }
}

#[test]
fn six_bit_pitch_matches_interpolation_without_bypassing_custom_bends() {
    let mut play = Playback {
        parent: None,
        length: 0.0,
        music: false,
        release: false,
    };
    for key in 0..64 {
        assert_eq!(play.pitch(key, true), console_pitch(f32::from(key)));
        assert_eq!(play.pitch(key, false), hz(key));
    }
    play.parent = Some(ParentPitch {
        filters: 0,
        transpose: -0.5,
        bend: 0.75,
        hz_ratio: 1.25,
    });
    for key in 0..64 {
        assert_eq!(
            play.pitch(key, true),
            console_pitch(f32::from(key) - 0.5) * 0.75
        );
        assert_eq!(play.pitch(key, false), hz(key) * 1.25);
    }
}
