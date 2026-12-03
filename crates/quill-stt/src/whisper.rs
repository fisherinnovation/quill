//! `Transcriber` backed by whisper.cpp through the `whisper-rs` bindings.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperVadContext,
};

use crate::{
    GpuChoice, ProgressEvent, Segment, SttError, TranscribeOptions, Transcriber, Word, gpu,
    has_words, vad,
};

/// Load-time settings for a Whisper model.
#[derive(Debug, Clone)]
pub struct WhisperConfig {
    /// Run on the GPU (Metal on macOS, Vulkan on Windows) when the build
    /// includes a GPU backend; see [`gpu_backend`].
    /// Set to `false` to force CPU, e.g. for benchmarking.
    pub use_gpu: bool,
    /// Which graphics card, when there's a choice (see [`gpu`]).
    pub gpu: GpuChoice,
    /// CPU threads for the parts that run on the CPU.
    pub threads: usize,
    /// Silero VAD model (`ggml-silero-*.bin`). When set, voice activity
    /// detection runs first and only the speech is transcribed, which stops
    /// Whisper inventing text during silence and noise.
    pub vad_model: Option<PathBuf>,
}

impl Default for WhisperConfig {
    fn default() -> Self {
        // Use the cores the OS says we have, but cap it: whisper.cpp stops
        // getting faster past ~8 threads and the extra ones just contend.
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        Self {
            use_gpu: true,
            gpu: GpuChoice::Automatic,
            threads: cores.min(8),
            vad_model: None,
        }
    }
}

/// The GPU backend whisper.cpp was built with, if any: Metal on macOS and
/// Vulkan on Windows always; CUDA or Vulkan elsewhere when the feature is on.
pub fn gpu_backend() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("Metal")
    } else if cfg!(feature = "cuda") {
        Some("CUDA")
    } else if cfg!(any(windows, feature = "vulkan")) {
        Some("Vulkan")
    } else {
        None
    }
}

/// A loaded Whisper model. Load once and reuse; loading takes seconds.
pub struct WhisperTranscriber {
    ctx: WhisperContext,
    threads: usize,
    /// Silero VAD, loaded once. Behind a mutex because running it needs
    /// `&mut`; it takes milliseconds, so concurrent callers barely wait.
    vad: Option<Mutex<WhisperVadContext>>,
    /// Size the encoder to short clips (see `transcribe`): only on Metal,
    /// where the full window costs ~0.5 s more per dictation.
    fit_encoder: bool,
}

impl WhisperTranscriber {
    /// Loads a ggml model file (e.g. `ggml-large-v3-turbo.bin`).
    pub fn load(model_path: &Path, config: &WhisperConfig) -> Result<Self, SttError> {
        if !model_path.is_file() {
            return Err(SttError::ModelNotFound(model_path.to_path_buf()));
        }
        // Send whisper.cpp's chatty logging through `tracing` instead of
        // straight to stderr. Safe to call repeatedly.
        whisper_rs::install_logging_hooks();

        let backend = gpu_backend().filter(|_| config.use_gpu);
        // The card, by its position among whisper.cpp's GPUs; none means the
        // CPU (no backend, no usable card, or the user chose the CPU).
        let gpus = if backend.is_some() {
            gpu::gpus()
        } else {
            Vec::new()
        };
        let device = gpu::choose(&gpus, &config.gpu);
        let use_gpu = device.is_some();
        tracing::info!(
            backend = if use_gpu {
                backend.unwrap_or("CPU")
            } else {
                "CPU"
            },
            gpu = device.map_or("none", |i| gpus[i].name.as_str()),
            gpus = gpus.len(),
            "loading whisper model"
        );
        let mut params = WhisperContextParameters::default();
        params.use_gpu(use_gpu);
        if let Some(device) = device {
            params.gpu_device(i32::try_from(device).unwrap_or(0));
        }
        // Flash attention is a faster attention kernel; a clear win on Metal.
        params.flash_attn(use_gpu);
        let ctx = WhisperContext::new_with_params(model_path, params)?;

        let threads = config.threads.max(1);
        let vad = vad::load_shared(config.vad_model.as_ref(), threads)?;

        Ok(Self {
            ctx,
            threads,
            vad,
            fit_encoder: use_gpu && backend == Some("Metal"),
        })
    }

    /// Transcribes `audio`: the recording itself, or speech cut out of it
    /// as `regions` says. Each of Whisper's segments comes back as the
    /// lines it's split into at long pauses (see
    /// [`vad::split_at_long_pauses`]), on the recording's timeline.
    fn run(
        &self,
        audio: &[f32],
        regions: Option<&[vad::Region]>,
        opts: &TranscribeOptions,
    ) -> Result<Vec<Heard>, SttError> {
        // A state holds the scratch buffers for one transcription. Creating one
        // per call keeps `&self` shareable across threads; if this shows up in
        // dictation latency we can pool states instead.
        let mut state = self.ctx.create_state()?;

        // `FullParams<'a, 'b>` borrows the language and prompt strings rather
        // than copying them, so `opts` must outlive `params`. It does: both
        // live until the end of this function.
        //
        // Beam search rather than greedy decoding: with greedy, large-v3 fell
        // into a repetition loop ("I think that's a good thing." x110) 90 s
        // into the benchmark meeting and lost the rest of it. Beam search fixed
        // that at ~10% speed cost for turbo (see eval/benchmarks.md). Short
        // clips (dictation) use greedy: too short to loop, and faster.
        let mut params = if opts.short_clip {
            FullParams::new(SamplingStrategy::Greedy { best_of: 1 })
        } else {
            FullParams::new(SamplingStrategy::BeamSearch {
                beam_size: 5,
                patience: -1.0, // unused by whisper.cpp; -1 is its default
            })
        };
        params.set_n_threads(i32::try_from(self.threads).unwrap_or(8));
        if opts.no_fallback {
            params.set_temperature_inc(0.0);
        }
        params.set_language(Some(opts.language.as_deref().unwrap_or("auto")));
        if let Some(prompt) = &opts.initial_prompt {
            params.set_initial_prompt(prompt);
        }
        // whisper.cpp prints progress and results to stdout by default; we
        // return segments instead, so keep stdout clean for our own output.
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        // A time for each token, for `Segment::words`. Meetings only: it
        // doesn't change the text, and dictation has no use for it.
        let want_words = !opts.short_clip;
        params.set_token_timestamps(want_words);
        if let Some(progress) = &opts.progress {
            let percent = progress.clone();
            params.set_progress_callback_safe(move |p: i32| {
                (percent.0)(ProgressEvent::Percent(
                    u8::try_from(p.clamp(0, 100)).unwrap_or(0),
                ));
            });
            let line = progress.clone();
            params.set_segment_callback_safe_lossy(
                move |segment: whisper_rs::SegmentCallbackData| {
                    let text = segment.text.trim();
                    if !text.is_empty() {
                        (line.0)(ProgressEvent::Line(text.to_string()));
                    }
                },
            );
        }

        // The encoder processes a 30 s window (1500 frames of 20 ms) unless
        // told otherwise. On Metal that's ~0.6 s for any clip, so for short
        // ones it's sized to the clip plus 3 s of margin: a 3 s dictation
        // takes ~0.15 s. Sized that small, Whisper often hears the clip twice,
        // ending a segment and starting another with the same words ("Can you
        // send it over? Can you send it over?"), which `without_repeats`
        // drops below; with only ~1.3 s of margin it also misheard more short
        // words. Elsewhere the full window costs only ~50 ms (Vulkan), so it's
        // kept. (Not for long audio either: quality drops when it's cut
        // short.) See "Short clips" in docs/DESIGN_NOTES.md.
        let frames = audio.len().div_ceil(320) + FIT_MARGIN_FRAMES;
        let fit = opts.short_clip && self.fit_encoder && frames < 1500;
        if fit {
            if opts.language.is_none() {
                // Language detection on the shortened window picks nonsense
                // ("Tex Tex" for English), so detect it first with the full
                // one, in a separate state: reusing this one left its encoder
                // sized for 30 s and the decode came out garbled.
                let mut detect = self.ctx.create_state()?;
                detect.pcm_to_mel(audio, self.threads)?;
                let (id, _) = detect.lang_detect(0, self.threads)?;
                tracing::debug!(language = ?whisper_rs::get_lang_str(id), "detected language");
                if let Some(language) = whisper_rs::get_lang_str(id) {
                    params.set_language(Some(language));
                }
            }
            params.set_audio_ctx(i32::try_from(frames).unwrap_or(1500));
        }
        state.full(params, audio)?;

        let mut lines = Vec::new();
        let eot = self.ctx.token_eot();
        for segment in state.as_iter() {
            let text = segment.to_str_lossy()?.trim().to_string();
            if !has_words(&text) {
                continue;
            }
            let texts: Vec<f32> = (0..segment.n_tokens())
                .filter_map(|i| segment.get_token(i))
                .filter(|t| t.token_id() < eot)
                .map(|t| t.token_data().plog)
                .collect();
            let logprob = texts.iter().sum::<f32>() / texts.len().max(1) as f32;
            let to_audio = |start: u64, end: u64| match regions {
                Some(regions) => vad::map_segment(start, end, regions),
                None => (start, end),
            };
            // whisper.cpp timestamps are in centiseconds (10 ms units).
            let (start_ms, end_ms) = to_audio(
                centis_to_ms(segment.start_timestamp()),
                centis_to_ms(segment.end_timestamp()),
            );
            let mut words = Vec::new();
            if want_words {
                let tokens = (0..segment.n_tokens()).filter_map(|i| segment.get_token(i));
                let timed = tokens.filter(|t| t.token_id() < eot).filter_map(|t| {
                    let data = t.token_data();
                    Some((t.to_bytes().ok()?.to_vec(), data.t0, data.t1))
                });
                for word in words_of(timed) {
                    let (start, end) = to_audio(word.start_ms, word.end_ms);
                    words.push(Word {
                        start_ms: start.clamp(start_ms, end_ms),
                        end_ms: end.clamp(start_ms, end_ms),
                        ..word
                    });
                }
            }
            let segment = Segment {
                start_ms,
                end_ms,
                text,
                speaker: None,
                words,
            };
            lines.push(Heard {
                lines: match regions {
                    Some(regions) => vad::split_at_long_pauses(segment, regions),
                    None => vec![segment],
                },
                logprob,
            });
        }
        if fit {
            let segments = Heard::all(lines);
            let before = segments.len();
            let segments = without_repeats(segments);
            if segments.len() < before {
                // Counts only: dictated text stays out of the logs.
                tracing::debug!(
                    dropped = before - segments.len(),
                    "dropped repeated segments"
                );
            }
            lines = segments
                .into_iter()
                .map(|s| Heard {
                    lines: vec![s],
                    logprob: 0.0,
                })
                .collect();
        }
        Ok(lines)
    }

    /// A meeting's `heard` (from [`Self::run`] over all its speech), with
    /// the speech either side of every silence of [`APART_MS`] or more
    /// transcribed apart where one of Whisper's segments spanned it.
    ///
    /// The speech is packed with the silences cut short, so a Whisper
    /// segment can hold words said minutes apart, and its word times (no
    /// DTW) aren't good enough to put each word on the right side. A
    /// meeting with one sentence from the user at 5:57, after faint sounds
    /// at 0:03 and 2:30, had its first words at 0:03 and 2:30, among the
    /// other people's lines. Transcribed on its own, each stretch keeps its
    /// own words. Only stretches a segment spans are redone: in scripted
    /// calls, none to a third of them, or all of them with heavy echo left
    /// on the mic.
    ///
    /// On its own, a faint sound can come out as words ("Thank you."). A
    /// line from a redone stretch is dropped when Whisper was unsure of it
    /// ([`UNSURE_LOGPROB`]) and most of its words weren't in what the first
    /// pass heard there.
    fn apart(
        &self,
        pcm: &[f32],
        ranges: &[(usize, usize)],
        heard: Vec<Heard>,
        opts: &TranscribeOptions,
    ) -> Result<Vec<Segment>, SttError> {
        let islands = vad::islands(ranges, APART_MS * vad::SAMPLES_PER_MS);
        let island = |ms: u64| vad::island_at(ms, ranges, &islands);
        // Each segment's first and last stretch.
        let spans: Vec<(usize, usize)> = heard
            .iter()
            .map(|h| match (h.lines.first(), h.lines.last()) {
                (Some(first), Some(last)) => {
                    let from = island(first.start_ms);
                    (from, island(last.end_ms.saturating_sub(1)).max(from))
                }
                _ => (0, 0),
            })
            .collect();
        let mut redo = vec![false; islands.len()];
        for &(from, to) in &spans {
            if from != to {
                redo[from..=to].fill(true);
            }
        }
        if !redo.contains(&true) {
            return Ok(Heard::all(heard));
        }
        // What the first pass heard in each stretch that's redone.
        let mut first_pass: Vec<Vec<String>> = vec![Vec::new(); islands.len()];
        let mut segments: Vec<Segment> = Vec::new();
        for (h, &(from, to)) in heard.into_iter().zip(&spans) {
            if redo[from] {
                for words in &mut first_pass[from..=to] {
                    words.extend(h.words());
                }
            } else {
                segments.extend(h.lines);
            }
        }
        // Progress was reported for the whole track already.
        let quiet = TranscribeOptions {
            progress: None,
            ..opts.clone()
        };
        let (mut redone, mut dropped) = (0, 0);
        for (i, &(first, last)) in islands.iter().enumerate() {
            if !redo[i] {
                continue;
            }
            let (audio, regions) = vad::pack(pcm, &ranges[first..=last]);
            for h in self.run(&audio, Some(&regions), &quiet)? {
                if h.made_up(&first_pass[i]) {
                    dropped += 1;
                } else {
                    segments.extend(h.lines);
                }
            }
            redone += 1;
        }
        // Counts only.
        tracing::info!(
            redone,
            of = islands.len(),
            dropped,
            "transcribed stretches apart"
        );
        segments.sort_by_key(|s| s.start_ms);
        Ok(segments)
    }
}

/// One of Whisper's segments: the lines it's split into, and how sure
/// Whisper was of its words (their mean log probability).
struct Heard {
    lines: Vec<Segment>,
    logprob: f32,
}

impl Heard {
    fn all(heard: Vec<Heard>) -> Vec<Segment> {
        heard.into_iter().flat_map(|h| h.lines).collect()
    }

    fn words(&self) -> impl Iterator<Item = String> + '_ {
        self.lines.iter().flat_map(|l| plain_words(&l.text))
    }

    /// Whether Whisper made this up, hearing a stretch on its own that it
    /// found no words in before (`first_pass`, the words it heard there
    /// with the rest of the speech around it): it's unsure of it, and most
    /// of its words are new.
    fn made_up(&self, first_pass: &[String]) -> bool {
        let words: Vec<String> = self.words().collect();
        let known = words.iter().filter(|w| first_pass.contains(w)).count();
        self.logprob < UNSURE_LOGPROB && known * 2 < words.len()
    }
}

/// Speech this far apart (ms) is never left in one Whisper segment (see
/// [`WhisperTranscriber::apart`]). As much as the issue allows a line to
/// come early; 5 s redid as many stretches in the scripted calls.
const APART_MS: usize = 2_000;

/// Below this mean log probability, Whisper wasn't sure of a segment's
/// words. On faint sounds heard on their own, the words it made up ("Thank
/// you.", "He didn't have that.") came out at -0.65 to -0.86; real short
/// replies ("Yeah.", "Got it.") at -0.37 and above.
const UNSURE_LOGPROB: f32 = -0.5;

impl Transcriber for WhisperTranscriber {
    fn transcribe(
        &self,
        pcm_16k_mono: &[f32],
        opts: &TranscribeOptions,
    ) -> Result<Vec<Segment>, SttError> {
        // With VAD, transcribe only the speech, packed together; the regions
        // remember where each piece came from.
        let Some(vad) = &self.vad else {
            return Ok(Heard::all(self.run(pcm_16k_mono, None, opts)?));
        };
        let ranges = vad::detect_shared(vad, pcm_16k_mono)?;
        if ranges.is_empty() {
            return Ok(Vec::new());
        }
        if opts.short_clip {
            // Dictation keeps its pauses (see `vad::trim`).
            let (audio, regions) = vad::trim(pcm_16k_mono, &ranges);
            return Ok(Heard::all(self.run(&audio, Some(&regions), opts)?));
        }
        // Meetings drop long silences outright.
        let (audio, regions) = vad::pack(pcm_16k_mono, &ranges);
        let heard = self.run(&audio, Some(&regions), opts)?;
        self.apart(pcm_16k_mono, &ranges, heard, opts)
    }

    fn speech_end(&self, pcm: &[f32]) -> Option<Duration> {
        vad::speech_end(self.vad.as_ref()?, pcm)
    }
}

/// `segments` without the ones Whisper didn't hear. With the encoder sized
/// to a short clip, it often ends a segment and then transcribes the same
/// audio again as the next: all of it ("Can you send it over? Can you send
/// it over?"), its last sentence ("That makes sense. Thanks. Thanks."), or
/// an earlier sentence; and once, at the end of a long pass, it added a
/// sentence of its own in half a second. Dropped: a segment that ends the
/// one before it word for word, one of 3 or more words found in what came
/// before (compared on letters and digits only, so "follow-up" and "follow
/// up" match), and one after the first with more words than its time
/// allows.
fn without_repeats(segments: Vec<Segment>) -> Vec<Segment> {
    let mut kept: Vec<Segment> = Vec::with_capacity(segments.len());
    // What's kept so far, as one run of letters and digits.
    let mut before = String::new();
    let mut previous: Vec<String> = Vec::new();
    for segment in segments {
        let these = plain_words(&segment.text);
        let letters = these.concat();
        let repeat = !these.is_empty()
            && (previous.ends_with(&these) || (these.len() >= 3 && before.contains(&letters)));
        let secs = segment.end_ms.saturating_sub(segment.start_ms) as f32 / 1000.0;
        let too_fast = !kept.is_empty() && these.len() as f32 > 1.0 + MAX_WORDS_PER_SEC * secs;
        if !repeat && !too_fast {
            before.push_str(&letters);
            previous = these;
            kept.push(segment);
        }
    }
    kept
}

/// `text`'s words in lowercase, letters and digits only ("Friday," is
/// "friday").
fn plain_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Far faster than anyone speaks. In 334 clips, segments Whisper heard came
/// at most 4.3 words a second (not counting the first, whose end time is
/// often seconds out); the ones it invented, 13 and up.
const MAX_WORDS_PER_SEC: f32 = 8.0;

/// The margin after a short clip when the encoder is sized to it: 3 s. With
/// 1.3 s (64 frames), 230 short TTS clips had a WER of 8.0%, against 4.2%
/// with this and 3.0% with the full window.
const FIT_MARGIN_FRAMES: usize = 150;

/// Whisper's tokens (their bytes, and start and end in centiseconds) as
/// words: a token starting with a space starts a word, and others (the
/// rest of a word, punctuation) join the one before. Bytes, not text, since
/// a token can end partway through a character.
fn words_of(tokens: impl Iterator<Item = (Vec<u8>, i64, i64)>) -> Vec<Word> {
    let mut words = Vec::new();
    let mut current: Option<(Vec<u8>, i64, i64)> = None;
    let mut finish = |word: Option<(Vec<u8>, i64, i64)>| {
        if let Some((bytes, start, end)) = word {
            let text = String::from_utf8_lossy(&bytes).trim().to_string();
            if !text.is_empty() {
                words.push(Word {
                    text,
                    start_ms: centis_to_ms(start),
                    end_ms: centis_to_ms(end.max(start)),
                });
            }
        }
    };
    for (bytes, start, end) in tokens {
        match &mut current {
            Some((text, _, last)) if !bytes.starts_with(b" ") => {
                text.extend_from_slice(&bytes);
                *last = end;
            }
            _ => finish(current.replace((bytes, start, end))),
        }
    }
    finish(current);
    words
}

fn centis_to_ms(centis: i64) -> u64 {
    u64::try_from(centis).unwrap_or(0) * 10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(start_ms: u64, end_ms: u64, text: &str) -> Segment {
        Segment {
            start_ms,
            end_ms,
            text: text.into(),
            speaker: None,
            words: Vec::new(),
        }
    }

    #[test]
    fn a_clip_heard_twice_is_typed_once() {
        // As Whisper produced it with the encoder sized to a 2.7 s clip.
        let kept = without_repeats(vec![
            segment(0, 1_600, "I'll be there in five minutes."),
            segment(1_600, 14_600, "I'll be there in five minutes."),
        ]);
        assert_eq!(
            kept,
            vec![segment(0, 1_600, "I'll be there in five minutes.")]
        );
        // Several times over, with case and punctuation differing.
        let kept = without_repeats(vec![
            segment(0, 1_300, "The build is green again."),
            segment(1_300, 1_300, "The build is green again."),
            segment(1_300, 1_300, "the build is green again"),
            segment(1_300, 14_300, "The build is green again!"),
        ]);
        assert_eq!(kept.len(), 1);
        // A repeat of the last of several segments.
        let kept = without_repeats(vec![
            segment(0, 6_900, "First we ship it."),
            segment(6_900, 19_300, "Then we fix the events."),
            segment(19_300, 23_300, "Then we fix the events."),
        ]);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn a_repeated_last_sentence_or_earlier_sentence_is_dropped() {
        // The end of the segment before, however short.
        let kept = without_repeats(vec![
            segment(0, 1_700, "That makes sense. Thanks."),
            segment(1_700, 14_000, "Thanks."),
        ]);
        assert_eq!(kept.len(), 1);
        // An earlier sentence, spelled a little differently.
        let kept = without_repeats(vec![
            segment(0, 5_700, "Can we move the launch to next week?"),
            segment(5_700, 11_900, "The copy still needs a review."),
            segment(11_900, 18_800, "Can we move the launch to next week?"),
        ]);
        assert_eq!(kept.len(), 2);
        let kept = without_repeats(vec![
            segment(0, 2_000, "We set up the follow-up call."),
            segment(2_000, 9_000, "We set up the follow up call."),
        ]);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn words_faster_than_speech_are_dropped() {
        // Seven words in half a second at the end of a 17 s pass.
        let kept = without_repeats(vec![
            segment(
                0,
                16_040,
                "Then we fix the events, and after that the pricing tests.",
            ),
            segment(16_040, 16_560, "And then the door was open again."),
        ]);
        assert_eq!(kept.len(), 1);
        // The first segment's end time is often far off, so it's never judged.
        let first = vec![segment(0, 500, "Okay, I just gave it a run and it works.")];
        assert_eq!(without_repeats(first.clone()), first);
    }

    #[test]
    fn unsure_new_words_on_their_own_are_made_up() {
        let heard = |text: &str, logprob| Heard {
            lines: vec![segment(0, 1_000, text)],
            logprob,
        };
        let first_pass: Vec<String> = plain_words("Yeah. Right, that makes sense.");
        // Sure of it, or heard before: kept.
        assert!(!heard("Got it.", -0.04).made_up(&first_pass));
        assert!(!heard("Yeah.", -0.37).made_up(&first_pass));
        assert!(!heard("Right, that makes sense.", -0.9).made_up(&first_pass));
        // Unsure, and words the first pass didn't hear there: dropped.
        assert!(heard("Thank you.", -0.77).made_up(&first_pass));
        assert!(heard("He didn't have that.", -0.86).made_up(&[]));
    }

    #[test]
    fn new_words_are_kept() {
        let segments = vec![
            segment(0, 1_000, "Yes."),
            segment(1_000, 2_000, "I think so."),
            // Short, and not the end of the one before.
            segment(2_000, 3_000, "Yes."),
            segment(3_000, 4_000, "Yes, I'll be there."),
            // Its words are all earlier, but not in this order.
            segment(4_000, 5_000, "There I'll be."),
        ];
        assert_eq!(without_repeats(segments.clone()), segments);
    }

    #[test]
    fn tokens_are_grouped_into_words() {
        let token = |text: &[u8], t0, t1| (text.to_vec(), t0, t1);
        // "é" split across two tokens, as byte-level BPE does.
        let tokens = [
            token(b" Mon", 10, 30),
            token(b"day", 30, 50),
            token(b",", 50, 52),
            token(b" caf", 60, 80),
            token(&[0xC3], 80, 85),
            token(&[0xA9, b'?'], 85, 90),
            token(b" Yes", 120, 140),
        ];
        let words: Vec<_> = words_of(tokens.into_iter())
            .into_iter()
            .map(|w| (w.text, w.start_ms, w.end_ms))
            .collect();
        assert_eq!(
            words,
            [
                ("Monday,".to_string(), 100, 520),
                ("café?".to_string(), 600, 900),
                ("Yes".to_string(), 1200, 1400),
            ]
        );
    }
}
