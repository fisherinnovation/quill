//! End-to-end smoke test: real model, real audio.
//!
//! Ignored by default because it needs a downloaded model. Run it with:
//!
//! ```text
//! cargo run -p quill-cli -- models download tiny
//! cargo run -p quill-cli -- models download vad
//! M="$HOME/Library/Application Support/com.fisherinnovation.Quill/models"
//! QUILL_TEST_MODEL="$M/ggml-tiny.bin" QUILL_TEST_VAD_MODEL="$M/ggml-silero-v6.2.0.bin" \
//!     cargo test -p quill-stt -- --ignored
//! ```
//!
//! `fixtures/jfk.wav` is the 11 s "ask not what your country can do for you"
//! passage from John F. Kennedy's 1961 inaugural address (a US government
//! work, in the public domain), the same sample whisper.cpp uses.

use std::path::{Path, PathBuf};

use quill_stt::{TranscribeOptions, Transcriber, WhisperConfig, WhisperTranscriber};

#[test]
#[ignore = "needs a Whisper model; set QUILL_TEST_MODEL"]
fn transcribes_jfk_sample() {
    let model = PathBuf::from(std::env::var("QUILL_TEST_MODEL").expect("set QUILL_TEST_MODEL"));
    let wav = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jfk.wav");

    let pcm = quill_audio::load_for_stt(&wav).unwrap();
    let transcriber = WhisperTranscriber::load(&model, &WhisperConfig::default()).unwrap();
    let opts = TranscribeOptions {
        language: Some("en".into()),
        ..Default::default()
    };
    let segments = transcriber.transcribe(&pcm, &opts).unwrap();

    let text = segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    // Even the tiny model gets the famous line right.
    assert!(
        text.contains("ask not what your country can do for you"),
        "{text}"
    );
    // Timestamps are ordered and fall within the 11-second clip.
    assert!(segments.windows(2).all(|w| w[0].start_ms <= w[1].start_ms));
    assert!(segments.iter().all(|s| s.end_ms <= 11_500));
}

/// Long stretches of near-silence make Whisper invent text ("Thank you.",
/// repeated phrases) and misplace timestamps. With VAD, only the real speech
/// is transcribed, at its real position.
#[test]
#[ignore = "needs Whisper + VAD models; set QUILL_TEST_MODEL and QUILL_TEST_VAD_MODEL"]
fn vad_prevents_hallucinations_in_silence() {
    let model = PathBuf::from(std::env::var("QUILL_TEST_MODEL").expect("set QUILL_TEST_MODEL"));
    let vad =
        PathBuf::from(std::env::var("QUILL_TEST_VAD_MODEL").expect("set QUILL_TEST_VAD_MODEL"));
    let wav = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jfk.wav");

    // 25 s of faint hiss, the 11 s JFK clip, then 40 s more hiss.
    let mut rng = 0x2545_f491_u32;
    let mut hiss = |secs: usize| -> Vec<f32> {
        (0..secs * 16_000)
            .map(|_| {
                // xorshift: tiny deterministic noise generator, no extra crate.
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                (rng as f32 / u32::MAX as f32 - 0.5) * 0.004
            })
            .collect()
    };
    let mut pcm = hiss(25);
    pcm.extend(quill_audio::load_for_stt(&wav).unwrap());
    pcm.extend(hiss(40));

    let config = WhisperConfig {
        vad_model: Some(vad),
        ..WhisperConfig::default()
    };
    let transcriber = WhisperTranscriber::load(&model, &config).unwrap();
    let opts = TranscribeOptions {
        language: Some("en".into()),
        ..Default::default()
    };
    let segments = transcriber.transcribe(&pcm, &opts).unwrap();

    let text = segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    assert!(text.contains("ask not what your country"), "{text}");
    // Every segment sits inside the speech (25.0–36.0 s), give or take.
    for s in &segments {
        assert!(s.start_ms >= 24_500 && s.end_ms <= 36_500, "{s:?}");
    }
}

#[test]
#[ignore = "needs Whisper and VAD models; set QUILL_TEST_MODEL and QUILL_TEST_VAD_MODEL"]
fn finds_where_speech_ends() {
    let model = PathBuf::from(std::env::var("QUILL_TEST_MODEL").expect("set QUILL_TEST_MODEL"));
    let vad =
        PathBuf::from(std::env::var("QUILL_TEST_VAD_MODEL").expect("set QUILL_TEST_VAD_MODEL"));
    let wav = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jfk.wav");
    let speech = quill_audio::load_for_stt(&wav).unwrap();
    let clip_s = speech.len() as f64 / 16_000.0;

    let config = WhisperConfig {
        vad_model: Some(vad),
        ..WhisperConfig::default()
    };
    let transcriber = WhisperTranscriber::load(&model, &config).unwrap();

    // The passage, then 1.5 s of silence after the speaker stops: as if the
    // key were held a moment longer.
    let mut pcm = speech.clone();
    pcm.extend(std::iter::repeat_n(0.0, 24_000));
    let end = transcriber.speech_end(&pcm).unwrap().as_secs_f64();
    assert!(
        end > clip_s - 1.5 && end <= clip_s + 0.3,
        "speech ends at {end:.2} s of {clip_s:.2} s"
    );

    // Silence alone has no end of speech; without a VAD model, nothing is known.
    assert!(transcriber.speech_end(&vec![0.0; 32_000]).is_none());
    let no_vad = WhisperTranscriber::load(&model, &WhisperConfig::default()).unwrap();
    assert!(no_vad.speech_end(&pcm).is_none());
}

/// Issue #101: the user silent for minutes with faint sounds on their
/// mic, then speaking. Packed together, Whisper heard the faint sounds next
/// to the speech and the first words landed on them, minutes early.
///
/// Run with
/// `QUILL_TEST_MODEL=… QUILL_TEST_VAD_MODEL=… cargo test -p quill-stt --test whisper_smoke -- --ignored`.
#[test]
#[ignore = "needs QUILL_TEST_MODEL and QUILL_TEST_VAD_MODEL"]
fn speech_after_a_long_silence_keeps_its_words() {
    let model = PathBuf::from(std::env::var("QUILL_TEST_MODEL").expect("set QUILL_TEST_MODEL"));
    let vad =
        PathBuf::from(std::env::var("QUILL_TEST_VAD_MODEL").expect("set QUILL_TEST_VAD_MODEL"));
    let wav = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jfk.wav");
    let jfk = quill_audio::load_for_stt(&wav).unwrap();

    // 6 minutes of quiet, with faint garbled speech (the clip backwards at
    // a twentieth of its volume) for 0.8 s at 0:03 and 2:30, then the clip
    // at 5:57.
    const RATE: usize = 16_000;
    let mut pcm = vec![0.0_f32; 357 * RATE];
    for at in [3 * RATE, 150 * RATE] {
        let garbled = jfk[RATE..RATE + RATE * 4 / 5].iter().rev();
        for (sample, v) in pcm[at..].iter_mut().zip(garbled) {
            *sample = v * 0.05;
        }
    }
    pcm.extend(&jfk);

    let config = WhisperConfig {
        vad_model: Some(vad),
        ..WhisperConfig::default()
    };
    let transcriber = WhisperTranscriber::load(&model, &config).unwrap();
    let opts = TranscribeOptions {
        language: Some("en".into()),
        ..Default::default()
    };
    let segments = transcriber.transcribe(&pcm, &opts).unwrap();

    // The faint sounds can come out as words of their own (as they did
    // before), but none of the speech's, and the speech starts on time.
    let (speech, early): (Vec<_>, Vec<_>) = segments.iter().partition(|s| s.start_ms >= 356_000);
    let text = |segments: &[&quill_stt::Segment]| {
        segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let heard = text(&speech);
    assert!(heard.starts_with("and so"), "{heard}");
    let early = text(&early);
    for word in ["fellow", "americans", "country"] {
        assert!(!early.contains(word), "{early}");
    }
}
