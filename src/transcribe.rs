//! Speech to text: Whisper on this computer (whisper.cpp), or Groq's hosted Whisper.

use regex::Regex;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, TryLockError};
use std::time::Duration;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::audio::{self, RATE};
use crate::paths;

static ENGINE: Mutex<Option<(String, WhisperContext)>> = Mutex::new(None);

/// Locks the engine even if an earlier transcription panicked while holding it, so one
/// failure can't make every later transcription fail too.
fn engine() -> std::sync::MutexGuard<'static, Option<(String, WhisperContext)>> {
    ENGINE.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn model_path(name: &str) -> PathBuf {
    paths::models_dir().join(format!("ggml-{name}.bin"))
}

pub fn model_ready(name: &str) -> bool {
    model_path(name).exists()
}

/// Downloads the model if it isn't there yet, reporting progress (0-100).
pub fn ensure_model(name: &str, progress: impl Fn(u32)) -> Result<PathBuf, String> {
    // One download at a time, so switching models quickly can't write the same file twice.
    static DOWNLOADING: Mutex<()> = Mutex::new(());
    let _one_at_a_time = DOWNLOADING.lock().unwrap_or_else(|p| p.into_inner());
    let path = model_path(name);
    if path.exists() {
        return Ok(path);
    }
    let url = format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{name}.bin");
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .build(),
    );
    let mut resp = agent.get(&url).call().map_err(|e| format!("Couldn't download the speech model: {e}"))?;
    let total = resp.body().content_length().unwrap_or(0);
    let part = path.with_extension("bin.part");
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut buf = vec![0u8; 1 << 16];
    let (mut got, mut last) = (0u64, u32::MAX);
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        if total > 0 {
            let pct = (got * 100 / total) as u32;
            if pct != last {
                last = pct;
                progress(pct);
            }
        }
    }
    if total > 0 && got != total {
        let _ = std::fs::remove_file(&part);
        return Err("Download incomplete. Try again.".into());
    }
    std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Loads the model into memory (once). Slow the first time: call from a worker thread.
pub fn load(name: &str) -> Result<(), String> {
    let mut engine = engine();
    if engine.as_ref().is_some_and(|(n, _)| n == name) {
        return Ok(());
    }
    *engine = None;
    let path = model_path(name);
    if !path.exists() {
        return Err("The speech model hasn't been downloaded yet.".into());
    }
    let ctx = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
        .map_err(|e| format!("Couldn't load the speech model: {e}"))?;
    *engine = Some((name.to_string(), ctx));
    Ok(())
}

pub fn is_loaded(name: &str) -> bool {
    match ENGINE.try_lock() {
        Ok(e) => e.as_ref().is_some_and(|(n, _)| n == name),
        Err(TryLockError::Poisoned(p)) => p.into_inner().as_ref().is_some_and(|(n, _)| n == name),
        Err(TryLockError::WouldBlock) => true, // busy transcribing, so loaded
    }
}

/// Transcribes with local Whisper. A `partial` pass is quicker and returns None if Whisper is busy.
pub fn local(samples: &[f32], model: &str, partial: bool) -> Result<Option<String>, String> {
    let guard = if partial {
        match ENGINE.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
        }
    } else {
        load(model)?;
        engine()
    };
    let Some((_, ctx)) = guard.as_ref() else {
        return Ok(None);
    };

    // Whisper needs at least a second of audio.
    let mut audio = samples.to_vec();
    if audio.len() < RATE + RATE / 4 {
        audio.resize(RATE + RATE / 4, 0.0);
    }

    let mut params = if partial {
        FullParams::new(SamplingStrategy::Greedy { best_of: 1 })
    } else {
        FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 })
    };
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    params.set_n_threads(threads as i32);
    params.set_language(Some(if model.contains(".en") { "en" } else { "auto" }));
    params.set_translate(false);
    params.set_no_context(true);
    params.set_no_timestamps(true);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    // Whisper always encodes a 30 s window; sizing it to the clip makes short dictation 2-5x faster.
    let secs = audio.len() as f32 / RATE as f32;
    params.set_audio_ctx(((secs / 30.0 * 1500.0) as i32 + 128).min(1500));

    let mut state = ctx.create_state().map_err(|e| e.to_string())?;
    state.full(params, &audio).map_err(|e| format!("Transcription failed: {e}"))?;
    let text: String = state
        .as_iter()
        .filter_map(|seg| seg.to_str_lossy().ok().map(|s| s.into_owned()))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Some(clean(&text)))
}

/// Transcribes with Groq's hosted Whisper.
pub fn groq(samples: &[f32], key: &str) -> Result<String, String> {
    if key.trim().is_empty() {
        return Err("Add a Groq API key in Settings to use Groq for speech.".into());
    }
    let boundary = format!("jot-{}", uuid::Uuid::new_v4().simple());
    let mut body = Vec::new();
    for (name, value) in [("model", "whisper-large-v3-turbo"), ("response_format", "json"), ("language", "en")] {
        write!(body, "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").unwrap();
    }
    write!(
        body,
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    )
    .unwrap();
    body.extend_from_slice(&audio::wav_bytes(samples));
    write!(body, "\r\n--{boundary}--\r\n").unwrap();

    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .build(),
    );
    let mut resp = agent
        .post("https://api.groq.com/openai/v1/audio/transcriptions")
        .header("Authorization", format!("Bearer {}", key.trim()))
        .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
        .send(&body[..])
        .map_err(|e| format!("Couldn't reach Groq: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("Groq transcription failed (HTTP {status})"));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(clean(v["text"].as_str().unwrap_or("")))
}

static NOISE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)|\*[^*]*\*|♪").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Drops Whisper's non-speech markers such as "[BLANK_AUDIO]" or "(music)".
fn clean(text: &str) -> String {
    let t = NOISE.replace_all(text, " ");
    SPACES.replace_all(t.trim(), " ").into_owned()
}

#[cfg(test)]
mod tests {
    /// Run with: JOT_TEST_WAV=clip.wav (16 kHz mono 16-bit) cargo test --release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn transcribes_a_wav_file() {
        let path = std::env::var("JOT_TEST_WAV").expect("set JOT_TEST_WAV");
        let bytes = std::fs::read(path).unwrap();
        let samples: Vec<f32> = bytes[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let model = std::env::var("JOT_TEST_MODEL").unwrap_or_else(|_| "small.en-q5_1".into());
        let t = std::time::Instant::now();
        super::load(&model).unwrap();
        println!("load: {:?}", t.elapsed());
        for partial in [true, false] {
            let t = std::time::Instant::now();
            let text = super::local(&samples, &model, partial).unwrap().unwrap();
            println!("{} ({:?}): {text}", if partial { "partial" } else { "final" }, t.elapsed());
        }
        for partial in [true, false] {
            let t = std::time::Instant::now();
            let text = super::local(&samples[..samples.len() * 4 / 11], &model, partial).unwrap().unwrap();
            println!("first 4 s, {} ({:?}): {text}", if partial { "partial" } else { "final" }, t.elapsed());
        }
    }
}
