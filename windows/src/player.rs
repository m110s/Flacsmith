//! Playing a track from the list (Linux: window/player.rs with gtk::MediaFile) — to
//! check "which one is which" and whether a tag took, not a music player. FFmpeg
//! decodes to PCM (any format, CUE tracks cut by start / length), rodio (WASAPI)
//! plays it. Seeking starts FFmpeg again at the new position.

use crate::AppView;
use flacsmith_core::models::AudioFile;
use flacsmith_core::settings::AppSettings;
use gpui_kit::*;
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use std::cell::Cell;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

const RATE: u32 = 44_100;
const CHANNELS: u16 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Default)]
pub struct Player {
    /// Audio output, opened on the first Play (not Send — lives on the UI thread)
    output: Option<(OutputStream, OutputStreamHandle)>,
    current: Option<Current>,
    /// Bounds of the progress bar of the playing row (click / drag → position)
    pub bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Knob held at this fraction: the player does not move it, seek on release
    pub drag: Option<f32>,
}

struct Current {
    id: u64,
    path: PathBuf,
    len_ms: u64,
    /// Position in the track where this FFmpeg run started
    offset_ms: u64,
    sink: Sink,
    child: Option<Child>,
    paused: bool,
}

impl Drop for Current {
    fn drop(&mut self) {
        self.sink.stop();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Player {
    pub fn is_active(&self) -> bool {
        self.current.is_some()
    }

    pub fn state_of(&self, id: u64) -> PlayState {
        match &self.current {
            Some(c) if c.id == id && c.paused => PlayState::Paused,
            Some(c) if c.id == id => PlayState::Playing,
            _ => PlayState::Stopped,
        }
    }

    pub fn position_ms(&self) -> u64 {
        let Some(c) = &self.current else { return 0 };
        if let Some(f) = self.drag {
            return (f as f64 * c.len_ms as f64) as u64;
        }
        (c.offset_ms + c.sink.get_pos().as_millis() as u64).min(c.len_ms)
    }

    pub fn length_ms(&self) -> u64 {
        self.current.as_ref().map(|c| c.len_ms).unwrap_or(0)
    }

    /// Fraction shown by the progress bar (the held knob wins)
    pub fn display_fraction(&self) -> f32 {
        if let Some(f) = self.drag {
            return f;
        }
        let len = self.length_ms();
        if len == 0 { 0. } else { (self.position_ms() as f32 / len as f32).clamp(0., 1.) }
    }

    /// Fraction of the bar under the mouse
    pub fn fraction_at(&self, position: Point<Pixels>) -> Option<f32> {
        let b = self.bar_bounds.get()?;
        let w = f32::from(b.size.width);
        (w > 0.).then(|| (f32::from(position.x - b.origin.x) / w).clamp(0., 1.))
    }

    fn start(&mut self, file: &AudioFile, offset_ms: u64, paused: bool) -> Result<(), String> {
        self.current = None;
        if self.output.is_none() {
            self.output = Some(OutputStream::try_default().map_err(|e| format!("No audio output: {e}"))?);
        }
        let handle = &self.output.as_ref().expect("output").1;
        let (start_ms, len_ms) = match &file.cue_track {
            Some(t) => (t.start_ms, file.duration_ms()),
            None => (0, file.duration_ms()),
        };
        let offset_ms = offset_ms.min(len_ms.saturating_sub(100));
        let mut cmd = flacsmith_core::tools::command("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .arg("-ss")
            .arg(format!("{:.3}", (start_ms + offset_ms) as f64 / 1000.))
            .arg("-i")
            .arg(&file.path);
        if file.cue_track.is_some() {
            cmd.arg("-t").arg(format!("{:.3}", (len_ms - offset_ms) as f64 / 1000.));
        }
        cmd.args(["-vn", "-f", "f32le", "-ac", "2", "-ar", "44100", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| format!("Could not start FFmpeg: {e}"))?;
        let stdout = child.stdout.take().ok_or("FFmpeg has no output")?;
        let (tx, rx) = sync_channel::<Vec<f32>>(16);
        std::thread::spawn(move || read_pcm(stdout, tx));
        let sink = Sink::try_new(handle).map_err(|e| format!("No audio output: {e}"))?;
        sink.append(PcmSource { rx, buf: Vec::new(), pos: 0 });
        if paused {
            sink.pause();
        }
        self.current = Some(Current {
            id: file.id,
            path: file.path.clone(),
            len_ms,
            offset_ms,
            sink,
            child: Some(child),
            paused,
        });
        Ok(())
    }

    fn ended(&self) -> bool {
        self.current.as_ref().is_some_and(|c| !c.paused && c.sink.empty())
    }
}

/// FFmpeg stdout → blocks of f32 samples (a sample may be split between reads)
fn read_pcm(mut stdout: impl std::io::Read, tx: SyncSender<Vec<f32>>) {
    let mut bytes = vec![0u8; 64 * 1024];
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let n = match stdout.read(&mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        carry.extend_from_slice(&bytes[..n]);
        let whole = carry.len() / 4 * 4;
        let samples: Vec<f32> =
            carry[..whole].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        carry.drain(..whole);
        if tx.send(samples).is_err() {
            break;
        }
    }
}

struct PcmSource {
    rx: Receiver<Vec<f32>>,
    buf: Vec<f32>,
    pos: usize,
}

impl Iterator for PcmSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        while self.pos >= self.buf.len() {
            self.buf = self.rx.recv().ok()?;
            self.pos = 0;
        }
        let s = self.buf[self.pos];
        self.pos += 1;
        Some(s)
    }
}

impl Source for PcmSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        CHANNELS
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl AppView {
    /// ▶ / ⏸ / Space: same track → pause / resume, another → play it from the start
    pub fn player_toggle(&mut self, id: u64, cx: &mut Context<Self>) {
        match self.player.current.as_mut() {
            Some(c) if c.id == id => {
                c.paused = !c.paused;
                if c.paused { c.sink.pause() } else { c.sink.play() }
                cx.notify();
            }
            _ => self.player_play(id, 0, false, cx),
        }
    }

    fn player_play(&mut self, id: u64, offset_ms: u64, paused: bool, cx: &mut Context<Self>) {
        let Some(file) = self.album.files().iter().find(|f| f.id == id).cloned() else { return };
        self.player.drag = None;
        if let Err(e) = self.player.start(&file, offset_ms, paused) {
            eprintln!("Playback: {e}");
            self.player.current = None;
        }
        cx.notify();
    }

    pub fn player_stop(&mut self, cx: &mut Context<Self>) {
        if self.player.current.take().is_some() {
            self.player.drag = None;
            cx.notify();
        }
    }

    /// ← / →: ±5 s
    pub fn player_seek_relative(&mut self, delta_ms: i64, cx: &mut Context<Self>) {
        let Some(c) = &self.player.current else { return };
        let (id, paused, len) = (c.id, c.paused, c.len_ms);
        let pos = (self.player.position_ms() as i64 + delta_ms).clamp(0, len as i64) as u64;
        self.player_play(id, pos, paused, cx);
    }

    /// Released knob / click on the bar
    pub fn player_seek_fraction(&mut self, fraction: f32, cx: &mut Context<Self>) {
        let Some(c) = &self.player.current else { return };
        let (id, paused, len) = (c.id, c.paused, c.len_ms);
        self.player_play(id, (fraction as f64 * len as f64) as u64, paused, cx);
    }

    /// Every 250 ms: position; at the end stop or play the next track (Preferences ›
    /// Playback › At End of Track)
    pub fn player_tick(&mut self, cx: &mut Context<Self>) {
        if self.player.ended() {
            let id = self.player.current.as_ref().map(|c| c.id);
            self.player.current = None;
            let next = id.and_then(|id| {
                let files = self.album.files();
                let i = files.iter().position(|f| f.id == id)?;
                files.get(i + 1).map(|f| f.id)
            });
            match next.filter(|_| AppSettings::load().play_next_track) {
                Some(n) => {
                    self.selected_track = Some(n);
                    self.player_play(n, 0, false, cx);
                }
                None => cx.notify(),
            }
            return;
        }
        cx.notify();
    }

    /// The playing track left the list or its file moved (Rename, conversion) → stop
    pub fn player_check_files(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &self.player.current else { return };
        let still = self.album.files().iter().any(|f| f.id == c.id && f.path == c.path);
        if !still {
            self.player_stop(cx);
        }
    }
}
