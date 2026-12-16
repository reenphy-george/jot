//! Microphone capture: 16 kHz mono float samples, read from `pw-record` (PipeWire)
//! or `arecord` (ALSA) as a fallback, so no audio libraries are needed at build time.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

pub const RATE: usize = 16_000;
/// 50 ms of audio per level update.
const CHUNK: usize = RATE / 20;

pub enum AudioEvent {
    /// Root-mean-square loudness of the last 50 ms.
    Level(f32),
    /// The recorder stopped by itself (no microphone, or it crashed).
    Failed(String),
}

pub struct Recorder {
    child: Child,
    samples: Arc<Mutex<Vec<f32>>>,
    stopped: Arc<Mutex<bool>>,
}

impl Recorder {
    /// Starts recording. `on_event` is called from the reader thread.
    pub fn start(on_event: impl Fn(AudioEvent) + Send + 'static) -> Result<Recorder, String> {
        let mut child = spawn_recorder()?;
        let mut out = child.stdout.take().ok_or("couldn't read from the recorder")?;
        let samples = Arc::new(Mutex::new(Vec::with_capacity(RATE * 30)));
        let stopped = Arc::new(Mutex::new(false));

        let (buf, stop) = (samples.clone(), stopped.clone());
        std::thread::spawn(move || {
            let mut bytes = vec![0u8; CHUNK * 4];
            let mut total = 0usize;
            loop {
                if let Err(e) = out.read_exact(&mut bytes) {
                    if !*stop.lock().unwrap() {
                        on_event(AudioEvent::Failed(if total == 0 {
                            "No microphone found.".into()
                        } else {
                            format!("The microphone stopped: {e}")
                        }));
                    }
                    return;
                }
                total += CHUNK;
                let chunk: Vec<f32> = bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32).sqrt();
                buf.lock().unwrap().extend_from_slice(&chunk);
                on_event(AudioEvent::Level(rms));
            }
        });
        Ok(Recorder { child, samples, stopped })
    }

    /// A copy of everything recorded so far.
    pub fn snapshot(&self) -> Vec<f32> {
        self.samples.lock().unwrap().clone()
    }

    /// Stops recording and returns everything recorded.
    pub fn stop(mut self) -> Vec<f32> {
        *self.stopped.lock().unwrap() = true;
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::mem::take(&mut *self.samples.lock().unwrap())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        *self.stopped.lock().unwrap() = true;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_recorder() -> Result<Child, String> {
    let rate = RATE.to_string();
    let attempts: [(&str, Vec<&str>); 2] = [
        ("pw-record", vec!["--rate", &rate, "--channels", "1", "--format", "f32", "-"]),
        ("arecord", vec!["-q", "-f", "FLOAT_LE", "-r", &rate, "-c", "1", "-t", "raw", "-"]),
    ];
    for (cmd, args) in attempts {
        match Command::new(cmd)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => return Ok(child),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("Couldn't start the microphone: {e}")),
        }
    }
    Err("No recorder found. Install pipewire-bin (pw-record) or alsa-utils (arecord).".into())
}

/// 16-bit PCM WAV, for sending audio to a cloud transcriber.
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data_len as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&(RATE as u32).to_le_bytes());
    w.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    w
}
