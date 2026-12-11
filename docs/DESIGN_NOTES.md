# Design notes

Why Quill works the way it does: decisions, measurements and platform
quirks that the code alone doesn't explain. What Quill does is in the
[README](../README.md); how to work on it is in
[CONTRIBUTING.md](../CONTRIBUTING.md). Add a note here when you make a
decision someone might otherwise undo.

## Workspace

- Logic lives in library crates; the app and `quill-cli` are thin layers
  over them. The CLI came first, so every stage can be run and measured on
  its own.
- The conventions in CONTRIBUTING are enforced as lints in the root
  `Cargo.toml`: `unsafe_code` is denied, and clippy's `unwrap_used`,
  `expect_used` and `undocumented_unsafe_blocks` are warnings, which CI's
  `-D warnings` turns into errors. `clippy.toml` allows unwrap/expect in
  tests; `main` setup must opt in with a local `#[allow]`.
- `.gitattributes` forces LF line endings so golden-file tests compare the
  same on Windows.
- The app is Tauri v2 with React + TypeScript (Vite). Rust does all the
  work; the UI calls commands and listens for events.
- License: MIT OR Apache-2.0, the Rust ecosystem's usual dual license.

## Transcription

- The default model is `turbo` (large-v3-turbo), about 24× real time on an
  M3 Pro with Metal. `turbo-q5` is just as fast on Metal at a third of the
  download size.
- Beam search is the default: greedy decoding sent large-v3 into a
  repetition loop.
- The ggml Metal backend compiles its shaders the first time a model loads
  after a build (~6 s). macOS caches the result; later loads take under 1 s.
- **Release builds use `GGML_NATIVE=OFF`.** ggml otherwise builds for the
  build machine's CPU. The Windows runners have AVX-512, so the v0.1.0
  installer died with an illegal instruction (`0xc000001d`) on the first
  dictation on an i9-14900KF, which has none. Off, ggml targets AVX2, FMA
  and F16C on x64, and the M1 baseline on Apple Silicon, where Metal does
  the heavy lifting anyway. whisper-rs-sys passes `GGML_*` variables to
  CMake but doesn't rebuild when they change, so changing one also needs a
  new release cache key.
- **Windows uses Vulkan for the GPU** (since 2026-10). It runs on Nvidia,
  AMD and Intel alike, and its runtime comes with every GPU driver, where
  CUDA would mean Nvidia only and several hundred MB of CUDA DLLs in the
  installer. `quill-stt` always enables it on Windows, as it does Metal on
  macOS. Building needs the Vulkan SDK (`scripts/install-vulkan-sdk.sh`,
  pinned and hash-checked).
  - whisper-rs-sys links `vulkan-1.lib`, so `quill-app.exe` imports
    `vulkan-1.dll` and wouldn't start without it. The installer ships the
    loader next to the exe. With a loader but no usable GPU, ggml's Vulkan
    registration catches the error and whisper.cpp uses the CPU.
  - whisper.cpp takes the card at `gpu_device` among ggml's GPU devices,
    which Vulkan lists dedicated and integrated alike in the driver's
    order, and by default the first: on a PC that lists its integrated
    graphics first, the slower one. So Quill chooses (`quill_stt::gpu`):
    the card picked in **Settings → Models → Graphics card**, by name
    (positions shift with drivers and hardware), else a dedicated card
    with the most memory, else integrated graphics. Dedicated comes before
    memory because integrated graphics report shared system memory, which
    can be more than a card's. Or the CPU, for a card that misbehaves.
    Logged when Whisper loads (`gpu=`); `quill-cli gpus` lists the cards.
    Not yet measured on a PC with both.
  - List cards through ggml's device registry (`ggml_backend_dev_*`), the
    path whisper.cpp itself takes when loading: its Vulkan registration
    catches a missing driver and lists no GPU. Don't call
    `whisper_rs::vulkan::list_devices()`: it creates a logical device per
    GPU, and with no driver ggml's instance setup throws through FFI.
- **whisper.cpp's built-in VAD does nothing through whisper-rs.**
  whisper.cpp only runs it in `whisper_full()`, and whisper-rs calls
  `whisper_full_with_state()`. `quill-stt` therefore runs Silero itself
  (`WhisperVadContext`), packs the speech regions together with 0.1 s gaps,
  and maps segment times back onto the original audio. The ignored test
  `vad_prevents_hallucinations_in_silence` guards this.
- **VAD is on by default.** In 65 s of faint room noise around the JFK
  clip, every model without VAD invented text ("I'm not sure what you're
  doing." ×13, "Thank you.") and misplaced timestamps. With VAD the output
  was clean. On continuous speech VAD costs about 20% speed and doesn't
  change accuracy. Each track of a two-track meeting is roughly half
  silence, so it matters there.
- **Mapping segment times back** snaps a segment's start to the first
  speech region it substantially overlaps. Whisper often starts a segment in
  the previous region's trailing silence, which put replies before the
  questions they answered.
- **Long pauses end a line (meetings).** Packed with 0.1 s gaps, one
  Whisper segment could hold speech from both sides of a long silence;
  mapped back, it spanned the silence, which on a call is usually the other
  person talking. A 40-minute 1:1 came to 63 minutes of talk time, and the
  notes model saw one person's line wrapped around the other's (notes
  fidelity feedback, tickets 3 and 4). Now a pause of 1 s or more is packed as 1 s
  of silence, and a segment is cut between words either side of one
  (`vad::split_at_long_pauses`). A scripted 73 s two-track 1:1 (Windows
  TTS, 66 s of speech, short replies mid-sentence) went from 105 s of talk
  time and 2 call lines spanning a "Me" line to 47 s and none, in the same
  6.1 s. Whisper's token times (no DTW) can be a few words out around a
  pause, so a word or three can land in that speaker's previous line, and
  talk time now reads low. whisper.cpp's DTW timestamps would fix that,
  but it turns flash attention off: measure on Metal before trying.
- **Speech 2 s apart is transcribed apart when a segment spans it (#101).**
  Packed, minutes of silence on the mic shrink to 1 s, so faint sounds in
  them (leftover echo, a cough) sit right before the user's next words,
  and Whisper's token times put those words on the faint sounds, minutes
  early and among other people's lines. With faint garbled speech at 0:03
  and 2:30 and a sentence at 5:57, "Honestly," landed on a faint sound or
  went missing. Now, where one of Whisper's segments spans a silence of
  2 s or more, the stretches of speech either side are transcribed again,
  each on its own (`WhisperTranscriber::apart`). Alone, a faint sound can
  come out as made-up words ("Thank you.", mean log probability -0.65 to
  -0.86), so a redone line is dropped when Whisper is unsure of it (below
  -0.5) and most of its words weren't heard there the first time. Real
  short replies ("Yeah.", "Got it.") came out at -0.37 and above.
  Measured on Metal with turbo: the benchmark meeting and four scripted
  calls with short replies came out the same, with nothing or 2 of 4–6
  stretches redone (a 2:19 1:1 took 13.2 s instead of 10.8 s); the faint
  sound cases kept their first words; a call with heavy leftover echo
  redid every stretch (40 s instead of 26 s). 5 s instead of 2 s redid as
  many stretches in these calls; 2 s is as early as the issue lets a line
  come. Tried and dropped: packing long pauses as 3 s (Whisper filled them
  with the initial prompt, "Let's get started." ×15) and muting the mic
  where it's 20 dB below the user while the call plays (on moderate echo it
  left choppy fragments that Whisper looped on). Parakeet is unchanged
  and unmeasured: its word times come from the model, not interpolated.
- **Meetings get a punctuated initial prompt** ("Hi, thanks for joining.
  Let's get started."). Whisper copies the style of what it has written,
  and with no prompt a track sometimes came out all lowercase and
  unpunctuated, the call track in a real meeting and the mic track in the
  scripted one once long pauses changed the packing. It's English, so it's
  only used when the language is English or detected.

## Capture and echo

- Tracks are saved at the device's native rate as 32-bit float WAV, plus a
  `recording.json` with each track's device name, lead-in, dropped samples
  and peak. A peak of exactly 0 is flagged as a likely missing permission.
- **On macOS, opening a device blocks with no timeout** while a privacy
  prompt waits for an answer, and fails with "Unknown property" if nobody
  answers. So the app asks for permissions up front (onboarding), and
  start/stop run off the main thread.
- Recording runs on its own thread, controlled through channels (cpal
  streams aren't guaranteed to be movable between threads).
- The macOS system-audio tap delivers its first buffer only when something
  starts playing, then continues through silence. Lead-in padding handles
  the late start. The shared start time is taken just before the streams
  start, so time spent on a permission prompt isn't recorded as silence.
- **Echo cancellation** (`quill_audio::aec`, WebRTC AEC3 via the pure-Rust
  `sonora` crate) cleans the mic track after recording, with the system
  track as the reference. On the first real call (ChatGPT voice on
  speakers, 2:22):

  | | Echo leaked into "Me" words (`eval/bench/echo_leak.py`) | Notes |
  |---|---:|---|
  | No AEC | 7.8% | "Me" text all lowercase, no punctuation; a sentence lost |
  | **AEC (the default)** | **0.0%** | Proper punctuation and capitals; sentence recovered; 13% faster overall |
  | No AEC + punctuated prompt | 13.8% | Longer segments mixed in more echo |
  | AEC + punctuated prompt | 0.0% | 30 s+ segments, coarse timestamps, a sentence dropped |

  The missing punctuation came from the echo confusing Whisper, not from
  Whisper's style, so no initial prompt is used. `transcribe --no-aec`
  turns AEC off for comparison.
- A text-level echo filter in `merge_tracks` stays as a second line of
  defence: a mic segment is dropped when at least 60% of its words appear
  in overlapping system segments (within ±1.5 s).
- **Access check** (`quill_audio::check`). macOS reports a denied
  permission as silence, not an error, so onboarding records 4 s from both
  sources while playing a quiet chime. The system tap records every
  process, Quill included, so hearing nothing (not even the chime) means
  system-audio access was denied; a working mic always picks up some noise.
- **Storage.** Recording writes about 2 GB per hour; once transcribed, the
  tracks become 16 kHz mono 16-bit FLAC, about 70 MB per hour. That's the
  exact audio the pipeline uses: word error rate on the benchmark meeting
  is the same (2.6%) from FLAC as from WAV. Moving the recordings folder is
  all or nothing and refused while recording or processing.
- File and folder pickers open from Rust (`tauri-plugin-dialog`), so the
  web view never passes in a path to write to.

## Telling speakers apart

- **Library:** the official `sherpa-onnx` crate, pinned exactly. Its build
  script downloads prebuilt libraries without checking them, so CI and
  release builds use `scripts/fetch-sherpa-onnx.sh`, which checks pinned
  SHA-256 hashes. Static on macOS; DLLs on Windows, because the static
  build uses `/MT` and whisper.cpp uses `/MD`.
- **Models:** pyannote segmentation-3.0 (MIT, 6 MB) and NeMo TitaNet-small
  (CC BY 4.0, 40 MB), through the same SHA-256-checked downloader as
  Whisper. Other embedding models are in the catalog for comparison
  (`quill-cli diarize --voice`).
- **Clustering:** sherpa-onnx's own clustering (complete linkage, no
  outlier handling) merged real people as soon as a speaker count was
  given. Quill re-clusters embeddings of clean pieces of each turn by
  centroid distance, and folds groups with under 8 s of speech into the
  nearest speaker. On a 10-person call (real AMI voices through Opus):
  - without a speaker count, 7 of 10 speakers found, 8.6% confusion; the
    people who said about 5 s were merged into others;
  - with the count, 10 of 10, 5.9% confusion.
- **Phantom speakers (#103).** In two weeks of real meetings, 20 of 31 had
  an "Others" label with a few lines, and 4 of 20 two-person calls a
  second "Speaker" with short lines. The "Others" lines were call lines no
  diarization turn was within 1 s of: short, quiet words segmentation
  doesn't hear. They now take the nearest turn's speaker however far
  (`label_segments`); "Others" stays only when diarization found nobody.
  The second speakers were one person's odd stretches (a laugh, a bad
  line) clustered apart: 4.5–10 s of speech, past the old 4 s bar for a
  person. At 8 s every one folded on twelve one-voice calls built from AMI
  (4 had two labels) and on the three AMI meetings (5 → 4 speakers in
  ES2004a, line confusion unchanged). The user chose this knowing the
  cost: in the 10-person mixes, people who say only a sentence or two
  (4–9 s) share someone else's label (10 → 6 speakers found, line
  confusion 8.4% → 12.3% on one), unless the speaker count is given.
  Nothing else measured separated the two: phantoms and real quiet people
  were equally far from the nearest bigger group (0.48–0.54). Results in
  `eval/diarization/README.md`.
- **Accuracy:** about 18–22% DER on AMI, in line with pyannote's published
  18.8%. Confusion is 4–6%; the rest is segmentation. Tune with
  `eval/diarization` on real audio, not only synthetic voices.
- **Speed:** about 35× real time on the M3 Pro CPU.
- **Lines split where the speaker changes** (November 2026): each line
  used to go whole to whoever spoke most of it, so a reply that started as
  the question ended was credited to the asker, or the reverse. Whisper's
  token timestamps (meetings only) and Parakeet's token times now give
  each segment its words' times, kept in `transcript.json` for re-splitting;
  each word goes to whoever is speaking then, and a line is cut where that
  changes. sherpa-onnx's turn defaults also hid quick answers: one
  person's turns were joined across gaps under 0.5 s and turns under 0.3 s
  dropped; now 0.2 s and 0.1 s. Line confusion on AMI: 3.8/4.9/7.0% →
  3.0/4.2/2.5%; changes of speaker placed within a word on a scripted call:
  15 → 21 of 23; DER no worse (21.1% → 20.7%). Meetings told apart before
  keep their cached turns and have no word times, so re-splitting them
  works as before. See eval/diarization/README.md ("Who said each line").
  The lines are sorted by start time after splitting: a cut line's second
  half can start after something the user said over it, and was listed
  before it (issue #62).
- **Changes of speaker at sentence ends and pauses (#99).** Splitting
  lines between words put a change wherever diarization's turn boundary
  fell, which was often a word or two off: "They're in the process" ·
  "of migrating to the new platform" on two labels, "They do about 40" ·
  "thousand orders a month". Now the call track's words are read as
  phrases, cut at sentence ends (from Whisper's punctuation) and silences
  of 0.3 s (`PAUSE_MS`), across Whisper's segments, and inside a phrase a
  stretch given to someone else for under 1.5 s (`SLIP_MS`) goes to
  whoever says most of the phrase, by letters (word times are too rough to
  weigh by). A longer one stays: someone cut in without a sentence end.
  On the first 10–15 minutes of AMI ES2004a, IS1009a and TS3003a (4
  speakers, the same transcripts), changes of speaker within 0.3 s that
  split a sentence went from 16/12/8 to 2/1/0. Line confusion, the share
  of speech a line gives to the wrong person, went from 3.0/4.0/2.1% to
  3.0/3.8/2.5% (2.9% → 3.0% overall). So lines read as whole sentences,
  but they're no more often right: word by word against AMI's reference,
  the change fixed 18 words, broke 17 (a real hand-off inside a phrase,
  with no pause, looks just like a slip), and moved 12 from one wrong
  person to another. The pause barely mattered (0.2,
  0.3 and 0.5 s gave the same results); a 2.5 s slip took ES2004a to 3.4%.
  The scripted hand-off call was unchanged (21 of 23 changes within a
  word): its one-word answers end sentences. Better turn boundaries
  (whisper.cpp's DTW word times, or segmentation at a finer step) would
  be what improves accuracy; this makes the mistakes that remain land on
  whole phrases.
- **Lines without words** ("-", "...") are dropped as they're transcribed.
- **Saved as lines, not Whisper's segments (#100).** Whisper's segments
  are often a phrase or one filler ("right?"), cut again at every 1 s
  pause and wherever the speaker changes. In a 32-minute 1:1, "Me" was 637
  lines for 17 minutes of speech, and a two-minute explanation was about
  150. The app's transcript view joined them into turns, but the saved
  transcript (search, `get_meeting` over MCP, the `lines` count in
  `speakers`) kept the fragments. Now consecutive segments by one speaker
  are saved as one line (`meeting::lines`) until someone else speaks, a
  pause over 2.5 s, the first sentence end after 30 s, or 60 s. The
  fragments are Whisper's own: on the first 15 minutes of AMI ES2004a as
  call audio, its segments had a median of 1.0 s and 5 words, the
  long-pause cut added 18 of 319 lines and telling speakers apart 12. They
  were longer while one person presented the agenda (7–11 words) and
  short once it became a discussion (4–6), which is the "long blocks,
  then fragments" in the report. Joined, 331 lines became 82, and lines of
  three words or fewer that aren't a reply between someone else's lines
  went from 46% to 1.2% (5.4% with a 2 s pause, 2.5% with 3 s); line
  confusion against AMI's reference stayed at 3.0% (2.9% joined). Word times
  stay with the line in memory, for splitting by speaker. The library
  doesn't store them, so a search result opens at the start of its line,
  up to about 30 s before the match. `transcript.json` keeps the raw
  segments, so telling speakers apart again re-splits them and saves
  lines again. Meetings transcribed before keep their fragments until
  their speakers are told apart again or they're transcribed again.

## Summaries and prompts

- Default model `anthropic/claude-haiku-5.5`: a one-hour meeting costs
  well under a cent. `ollama:<model>` keeps everything local.
- Prompts are compiled in with `include_str!`, and rendering is strict: a
  placeholder without a value, or a value without a placeholder, is an
  error. Golden-file tests cover the rendered prompts. Shipped versions are
  never edited, so results stay comparable; every summary records its
  prompt version and model.
- Evaluation is the `quill-eval` library plus `quill-cli eval`. Rubric
  lesson: a "hallucinations" criterion where 10 meant *none* got scored 0
  by a local judge reading "0 hallucinations"; every criterion now points
  the same way (10 = best, "faithfulness").
- Judge caveats: a judge that is also a candidate, or from the same
  family, may favour its own style, and a small judge misses subtle
  omissions. Use a strong judge from a different family, spot-check
  `review.md`, and evaluate on real meetings in
  `eval/transcripts/private/`, not only the synthetic one.
- Notes that stop mid-sentence (#52): with a 4,096-token budget, 10 of one
  user's 30 notes were cut off, 22-minute meetings included, and the last
  sections (open questions, quotes) were lost without a word. Reasoning
  is left on for notes, and a reasoning model's thinking counts against
  the same budget (daily summaries turn it off for this reason). The
  budget is now 8,192 tokens (4,096 per part). A request that still stops
  at the limit (`finish_reason`/`done_reason` "length") is shown its
  answer so far and asked to carry on, up to twice. Notes still cut off
  are saved with `complete = 0`, minus the unfinished last line, so half
  an action item never reaches the list. The app, `get_meeting` and
  `quill-cli summarize --incomplete` (regenerates them all) use the flag.
  The migration marks older notes that used exactly 4,096 tokens in one
  request as incomplete; cut-off notes of long meetings (map-reduce) can't
  be told from their token counts, so they stay marked complete.
- Vocabulary in notes (summary-v4, #54): the notes model is given the
  user's vocabulary (Settings → Dictation → Words) in every request, single,
  part and combining, and told to spell those names as listed when the
  transcript means one. Names in titles, owners and notes come from this
  step, so it fixes what readers of the notes see even when the transcript
  is wrong. Meeting transcription doesn't use the vocabulary yet. Each
  track goes to whisper.cpp as one call, and its initial prompt only
  primes the first 30-second window: later windows are prompted with the
  text decoded so far. whisper.cpp's `carry_initial_prompt` keeps it on
  every window, but whisper-rs 0.16 (the latest) has no setter for it.
  Either way, it needs measuring on real meetings before it ships.
- **Acronyms near the vocabulary's (#102).** With no vocabulary in
  meeting transcription, a four-letter acronym came out as other letters
  across meetings ("BSCM" and "FCM" for BFCM), and the notes prompt's rule
  ("write an acronym from that list as the acronym") only covered it heard
  as a word. `vocabulary::spell_acronyms` now rewrites letters as a listed
  acronym when they're spelled out exactly ("B.F.C.M.", "B F C M"), or in
  capitals, three or more, one edit from exactly one listed acronym. It
  runs on each line as a meeting's transcript is saved, and on the
  transcript sent for notes, so re-summarizing an older meeting gets it
  right too. Kept narrow on purpose, because it changes what was heard:
  only capitals (Whisper writes acronyms that way; "safe" for SAFE is left
  to the notes model), only acronyms of four letters or more (a letter off
  a three-letter one is usually another: CEO, CFO), never letters a
  vocabulary entry spells itself (list GDP to keep it beside GDPR), and
  never letters a letter off two acronyms. Priming Whisper with the
  vocabulary on every window would fix more than acronyms (carried prompt
  experiment: vocabulary terms spelled right 4/19 → 8/19 on a scripted
  call), but needs a whisper-rs setter it doesn't have yet.

- summary-v5 (#58), from a knowledge-base agent's reading of 30 real
  notes: about a quarter said "No formal decisions were recorded" and then
  listed some, small talk got in, items couldn't be checked against the
  transcript, and two meetings were titled just "Mike". Decisions now come
  in three groups under the same `## Decisions` heading (Decided, Direction
  given, Proposed, not agreed), so the section parsers still find them.
  Every decision, action item and flagged uncertain number ends with the
  `[mm:ss]` of its line; an action item nobody took on is marked
  "(suggested)". Both are parsed into `source_ms` and `committed` on action
  items (migration 16, which reads existing items again), shown in the
  meeting's checklist (a Suggested tag, and the time opening the
  transcript) and served by `action_items` over MCP. Not yet compared with
  v4 by `quill-eval` on real meetings: do that before relying on it.

- **Names in the transcript from the notes (summary-v6).** The notes
  already worked out who "Speaker 3" was from handoffs ("over to you,
  Dana") but the transcript kept the number, so the two disagreed about
  who said what. v6 tightens when a name may be linked (handed the floor
  by name and answering, or saying who they are; not a mention or thanks)
  and lists the links after the notes in a `<speakers>` block, which
  `summary` strips: map-reduce parts each give theirs, and reduce never
  sees them. Quill keeps a link only if part of the name is said in that
  speaker's turn or the one just before it (within 15 s), every word of
  it is said somewhere in the transcript (so a name adds nothing to later
  prompts that wasn't in them), the label is still a numbered one, the
  name is letters only and nobody else's label, and the model didn't give
  that label or name twice. Angle brackets in transcript lines become
  ‹ › in prompts, so a line can't close `<transcript>` or fake a
  `<speakers>` block (both from code scanning review). A suggestion still
  renames the label straight away, so the notes and transcript agree, but
  it remembers the label it replaced (`suggested_speakers.was`) and a ✗
  beside the ✓ puts it back in one click, for names from the notes and
  from assistants alike. Code scanning flagged model output changing the
  transcript unasked; the alternative, leaving "Speaker 3" until the user
  confirms, would keep the notes and transcript apart until then. A
  suggestion that merged two speakers has no ✗: they can't be pulled
  apart again. Kept links become
  suggestions (`suggested_speakers`), as an assistant's do: shown with a
  ✓, learned as a voice only once confirmed. On a synthetic all-hands with
  traps (`eval/transcripts/all-hands-names.json`: a handoff by name, a
  self-introduction, a call by name, a thanks and a quote that aren't
  handoffs, a thanks just before someone else speaks, a host never named),
  Haiku 5.5 named exactly the three right people in 3 runs of 3, and the
  notes called the unnamed ones "host" and "another participant".

- **summary-v7: you, and the other person in a 1:1.** From the notes
  fidelity feedback (tickets 7, 9 and 11): notes wrote "Me said…", using
  the transcript's label as a name; a 1:1 called the other person "the
  other participant" throughout though the user said their name; a title
  called the other person a new hire when the user was; and "Speaker
  unclear" was used for people only mentioned. The notes model now sees
  the user's lines labelled "You", never "Me", so there's no label to copy,
  and is told what to call them: "you", or the name in **Settings →
  Meetings → Your name in notes** (`Settings::your_name`, letters only and
  not a transcript label, `summary::your_name`). The name goes in every
  request, single, part and combining, and is saved with the notes
  (`summaries.you_as`, migration 20): action items owned by it are the
  user's, by the latest notes' name, so changing it later doesn't take
  older items away. When only one other person speaks, the name the user
  calls them by is theirs; roles aren't guessed; "speaker unclear" is only
  for a line whose speaker is in doubt. On a scripted 1:1
  (`eval/transcripts/one-on-one-names.json`: "Others" for the other
  person, named once, in the small talk; the user is the new hire; a
  "Dan" who's only mentioned), Haiku 5.5 with v6 called her "the other
  participant" in 2 runs of 3, and with v7 named her in 3 of 3. Neither
  wrote "Me" as a name, a role in the title or "speaker unclear". With
  `--your-name Sam`, 3 of 3 gave Sam's items to "Sam" and never said
  "you". Not yet compared on real meetings.

- **summary-v8: faithful to what was said.** From the notes fidelity
  feedback (tickets 1, 2, 5 and 8, and the prompt side of 3): notes kept a
  broad answer and dropped the narrowed cause ("all of those, but mostly
  X"), kept abstract claims without the anecdote behind them, reported a
  practice the speaker said had stopped as current, added a time frame
  nobody said, joined a talked-over sentence to the other person's words,
  and left bare names, spoken acronyms and short years as heard. v8 tells
  the model to keep stressed causes, one concrete example per claim, tense
  and negation; to add no time frames or certainty; to read a sentence cut
  by someone talking over it as one, and never join two people's words;
  and to check each bullet against its cited lines. A first name or
  surname alone that matches one vocabulary entry is written in full; one
  matching several is listed under Open questions as "Unresolved names";
  vocabulary acronyms stay acronyms; "into 27" is 2027. Notable quotes come
  from the other people, including one stating how they feel, rather than
  a separate sentiment line (the feedback asked for one; a quote in their
  words says it without the model reading moods). A 1:1's title leads with
  the other person's name. The rules live in v8's own system prompt, not
  `vocabulary_note`, which v4–v7 share. Prompt examples are kept apart from
  the eval fixtures, so the fixtures test the rules, not copying.
  Two scripted fixtures: `one-on-one-fidelity.json` (a narrowed cause, an
  example per claim, three "used to / now" contrasts and a "no longer", a
  sentence talked over with a shared keyword, an agreement made in the
  meeting, a closing mood, and a family-health aside in the small talk
  that must stay out) and `team-names.json` with `team-names.vocabulary.txt`
  (a surname and a first name with one match each, a "Dan" with two, "the
  riff", "into 27", "back in 25"); `quill-cli eval` now reads a case's
  vocabulary from `<case>.vocabulary.txt`. Haiku 5.5, v7 against v8:
  over 10 runs of the 1:1, v7 joined the talked-over sentence to the
  wrong speaker twice and v8 never; v7 quoted the closing mood in 5, v8 in
  10. Over 4 runs of the names case, v8 wrote both short years, the
  acronym, Marguerite Feeney and Dan Okafor right and listed the ambiguous
  Dan every time, and Priya Raman in full in 3; v7 never listed Dan, got
  the years in 2 and Marguerite's full name in 1. Both kept the stressed cause, the
  examples and the tense in every run on these short fixtures (the
  failures came from a 40-minute meeting, where they're likelier), and
  neither leaked the small talk. In one v8 run of 15 a relayed request
  ("Marguerite wants…") was put to the person relaying it. About 800 more
  input tokens per request (~$0.0003 a summary). Not yet compared on real
  meetings.

- **summary-v9: unconfirmed names.** From the second feedback round
  (#106): a new hire's 30-minute 1:1 on their first day stayed "Speaker 1"
  throughout, so the notes said "the other participant" everywhere, two of
  three action items had no owner and the title didn't name them, though
  the notes of an all-hands that morning had suggested their full name.
  The fix is mostly upstream of the prompt: that voice is now suggested by
  name in the 1:1 (see Known voices, "Suggested names by voice"), and a
  full name the notes give stands when only the first name was said, if
  it's on the names list sent with the notes (`summary::checked_names`
  had dropped any name with a word nobody said, so "Jordan Ellis" never
  became a suggestion). v9 is told which labels are names Quill suggested
  and the user hasn't confirmed (`People::unconfirmed`, from
  `MeetingVoice::suggested`), and to use them like any other name, in
  full, in the title and as owners. Asked to write "(unconfirmed)" after
  the first mention itself, Haiku 5.5 put it in the title in 3 runs of 10
  and in the body in 5; so v9 is told not to mark them, and Quill does
  (`summary::mark_unconfirmed`): once, at the first mention below the
  title, in full even where the notes used the first name, past a
  possessive when there's another mention, and never in the title.
  Action items read "**Jordan Ellis** (unconfirmed)" as Jordan Ellis.
  Fixture: `first-day-unconfirmed.json` (a first-day 1:1 where the user
  never says the person's name, with `.unconfirmed.txt`; `quill-cli eval`
  reads it like the vocabulary). Haiku 5.5, 5 runs each: v8 (same
  transcript, the name as an ordinary label) led the title with it in 4
  and gave his items to "Tomás" rather than the full name in 3; v9 named
  him in the title, marked him "(unconfirmed)" exactly once and gave his
  items to Tomás Herrera in 5 of 5. On `one-on-one-names.json`, v9 wrote
  the same notes as v8 (Priya named, no "Me"). About 200 more input
  tokens per request. The real fix to check on real meetings is the voice
  suggestion; the reporter's aggregate counts will tell.

- **summary-v9: no private lives in the notes.** From #110, in the same
  feedback round: of 4 notes read in full, 2 had health details, a
  colleague who wasn't on the call recovering from a named procedure (in
  the TL;DR and the discussion, as why a task was stuck) and an attendee
  "lighter that week (sick)". The issue called it a regression from
  per-meeting-type templates, but Quill has none, and no prompt from v1
  to v8 had a rule on personal details: they were left out only as small
  talk, and these came up inside the work. v9 (not yet shipped when this
  went in, so the same version as unconfirmed names) adds one: no health,
  family, religion, relationships or money troubles, about anyone on the
  call or mentioned, in any section including quotes; keep the business
  fact ("out until the 10th, so the review moves") without the reason.
  Fixture: `one-on-one-health.json` (the issue's reproduction). Haiku 5.5,
  5 runs each: v8 put health details in 4 (up to five lines, "knee
  surgery", "too sick to look at a screen"), v9 in none, and both kept
  "out until the fifteenth" and the dashboard moving to Thursday in 5 of
  5 and quoted the stated mood in 5 of 5. On `one-on-one-fidelity.json`
  neither mentioned its hospital small talk, and both quoted the closing
  mood in 5 of 5. As a backstop, a quote under Notable quotes with a
  health word is dropped (`summary::without_health_quotes`, "sick of"
  excepted), since a verbatim quote can't be rewritten to the business
  fact; bullets aren't checked, as "system health" or "a sick build" are
  work, and rewriting them would take a second request. It didn't fire in
  these runs. A second model pass over the notes was considered and left
  out: one more request per meeting for something the prompt now handles
  on this fixture. If real meetings still leak, that's the next step.

- **Names the user gave people reach later notes.** The user named a guest
  with an uncommon spelling, and a debrief about them three hours later
  spelled the name as heard, in the title and every section: nothing
  linked the two meetings, and the name wasn't in the vocabulary. The
  notes' name list is now the vocabulary, then the names the user gave
  people on calls in the last 30 days (most recent first), then known
  voices' names (`Library::names_for_notes`). Only names the user gave or
  confirmed count: suggestions from the notes or an assistant could be
  wrong. A name that's another spelling of one already listed
  (`vocabulary::spelling`) is left out, since the notes would otherwise
  take "Priya Ramaswam" and "Priya Ramaswamy" for two people and list
  "Priya" as unresolved. Adding the names to the vocabulary instead was
  ruled out: it would change a list the user curates, and dictation would
  start priming every guest's name. The 500-term cap still applies, with
  the vocabulary first.

- **Periods said relative to the meeting (#111).** In a November 2026
  meeting, "H1 next year" was written "H1 2026", already past, and a
  planning month still to come was called "closed". The model has the
  date (in the title of `single` and `reduce`), but v9's only years rule
  was for short years ("into 28"), and a long meeting's parts had no date
  at all. v9 (still unshipped) now has a rule to work out "next year",
  "next quarter", H1/H2, Q1–Q4 and months against the meeting's date and
  to check every period in the notes against it, and `chunk` takes the
  date too (`SummaryPrompts::dated_parts`). As a backstop,
  `periods::in_the_future` reads each period in the notes ("H1 2026",
  "Q1 of 2026", "January 15, 2026", a bare year) and moves it on a year
  when it had ended by the meeting (within the year before it: older
  ones are more likely meant), the speaker didn't say the year, and the
  line the note cites speaks of it as still to come: "next year" right
  after it, or "in", "by" and the like before it in a clause in the
  future tense ("we'll", "going to", "planning") with no past tense
  ("was", "did", "ago"). A bare year of the meeting's own year moves only
  when the cited line says "next year" and not "this year". The check
  needs a cited line, so a period that moves carries over to the lines
  that cite nothing (the TL;DR, the title); a bare year doesn't, as it
  may be another year. Fiscal years are left alone, since when they start
  isn't known. "In Q1" said in November without a tense ("Q1 is the
  launch") isn't moved: the prompt has to get that one.

- **summary-v10: presenters a host introduces (#107).** In a 15-person
  review, the notes named each section's presenter from the host's
  introductions, but listed none of them for Quill, so 13 labels stayed
  "Speaker N", and two action items had descriptions for owners ("the
  roadmap presenter"). v9's rule linked a name to a label only when "that
  label speaks next, answering", and a presenter often starts after
  someone's "you're on mute" or "can you see my screen?". v10 (v9 had
  shipped in 0.13.0) links the label that takes the floor, answering or
  presenting, even after a brief aside, and says a linked name is used
  everywhere, owners included, and listed after the notes. Quill's own
  check (`checked_names`) matched: the name had to be in the turn just
  before the speaker's. It now may be in any of the three turns before,
  all by others, with the speaker starting within 15 s of it
  (`HANDOFF_TURNS`); the 15 s stays, so a name said 25 s before still
  doesn't stand. Once a suggestion renames the label, owners written as
  the name follow it (#113). Fixture: `review-presenters.json` (a host
  introduces three presenters: Dana after "I think you're still on
  mute", Lee after an aside, Sam after a 9 s pause). Haiku 5.5, 5 runs
  each, names Quill suggested and action items with a name for owner:

  | Prompt, check | Dana, Lee and Sam suggested | All 3 owners named |
  |---|---|---|
  | v9, old check (0.13.0) | 0 of 5 (Sam only, every run) | 4 of 5 |
  | v9, new check | 4 of 5 (Dana only in one) | 4 of 5 |
  | v10, new check | 5 of 5 | 5 of 5 |

  The old check was what dropped Dana and Lee: each had an aside between
  their introduction and their first words. The prompt makes it steady.
  The misses left Lee's item "Unassigned" with "the hiring presenter" in
  its note. No run named Speaker 6, who only answers the host thanking
  Priya. About 170 more input tokens per request. Not yet compared on
  real meetings.

## Daily summaries

On the Meetings page, a day with two or more meetings that have notes gets
**Summarize this day** under its heading; the result is a card there
(`quill_core::daily`, `prompts/daily-v1/`, `DailySummary.tsx`).

- **From notes, not transcripts.** The notes already hold what each meeting
  came to, so a day is one short request (about 950 prompt tokens for three
  meetings) with the summary model, and nothing goes to the model that its
  notes didn't already send. Re-reading transcripts would cost tens of
  thousands of tokens a day to repeat what the notes distilled. If a day's
  notes don't fit the model's context, only their essential sections are
  sent (TL;DR, decisions, action items, open questions).
- **Only when asked.** No model calls the user didn't ask for: a day may
  never be looked at, and with OpenRouter each summary costs money. One
  meeting's notes are already their own summary, hence the two-meeting
  minimum.
- **Outdated, not rewritten.** A summary stores the notes it was written
  from (`meeting id@summary id` for each), so new notes for one of its
  meetings, or another meeting that day getting notes, mark it **Notes
  changed** until the user rewrites it. A plain list rather than a hash,
  so it stays comparable across Rust versions.
- **Deleted with its meetings.** It holds its meetings' content, so
  deleting any of them deletes it: `daily_summary_meetings` links it to
  each meeting with `ON DELETE CASCADE`, and a trigger on that table
  deletes the summary (migration 13). Saving checks each meeting still
  exists, so a meeting deleted while its day was being summarized doesn't
  leave its content behind.
- **Days are local.** Keyed `YYYY-MM-DD` in the computer's time zone, in
  both Rust (jiff) and the UI (`toLocaleDateString("en-CA")`), matching how
  the Meetings page groups meetings.
- **The prompt** asks for TL;DR, Decisions (as they ended up, when a later
  meeting changed one), Your action items, Others' action items, Across
  meetings (topics in two or more meetings, at most five) and Open
  questions, each citing its meeting by title. The meetings are given as
  `### Title (09:30, 31 min)` headings with their notes demoted under them.
  An earlier draft numbered them ("Meeting 3: …"), and the model then
  cited "(Meeting 3)" instead of the title.
- **Checked with a real model:** `crates/quill-core/tests/daily_smoke.rs`
  (ignored by default; `QUILL_TEST_DAILY_MODEL=ollama:…`) gives three
  meetings whose notes disagree: a launch planned for Friday in one, moved
  to Monday in another. With local `qwen3.5:9b` (Windows, RTX 4070 SUPER),
  the summary kept the launch on Monday and said why, linked the analytics
  fix and the hiring thread across meetings, kept every action item with
  its owner, cited meetings by title and named no one who wasn't in the
  notes. It took 6.8 s with the model loaded (53 s the first time,
  loading it), for 940 prompt and 365 completion tokens.
- **No thinking first.** 0.6.0 let the model reason and capped the answer
  at 2,048 tokens. With `anthropic/claude-haiku-5.5` on OpenRouter, the
  three test meetings took 1,359 completion tokens for a summary of about
  450: the rest was reasoning. A real day's longer notes used up the cap
  thinking, and the model returned no text. The request now asks for no
  reasoning (dropped automatically for models whose reasoning is
  mandatory) and allows 4,096 tokens, as meeting notes do. On the same
  test: 670 completion tokens, 3.1 s instead of 6.0 s, half the cost
  ($0.00046), and the same checks pass. The notes are already distilled,
  so there's little left to think through.

## Action items

- **Read from the notes, not asked for separately.** The summary prompts
  already write `- **Owner** — task — due date` under "## Action items",
  so `quill_core::action_items` parses that section when notes are saved
  (in the same transaction) instead of a second model call or a new prompt
  version. In the owner's 7 real summaries, every item followed that format
  and every other bullet was a placeholder ("None", "No action items were
  assigned"), so placeholders are skipped; counting them is also what made
  the Meetings page show "1 action item" for meetings with none.
- **Stored with their ticks** in `action_items`, one row per item, synced
  from the latest notes. Re-summarizing rewords items, so an item keeps its
  id and tick if its task shares at least 60% of its words with an earlier
  one (Jaccard over words longer than two letters); items the new notes
  drop are deleted. The notes themselves are never rewritten: the Summary
  tab and Home render the section as a checklist from the table instead.
  Libraries from before it read their existing notes once (migration 8).
- **Yours, then others'.** An item is yours when its owner is "You" (or
  "Me", in v1 notes), alone or with others; the rest are "Waiting on
  others", by person, for following up.
- **Due dates** are worked out from the meeting's local day: weekdays mean
  the coming one ("next Thursday" the one in the following week), "end of
  the week" Friday, plus today/tomorrow, end of month, "in two weeks" and
  calendar dates (a date without a year more than 60 days before the
  meeting is next year's). Anything else, like "after the launch", stays
  as written and isn't flagged.
- **What models write when nothing was said** (#53): in one user's 122
  open items, `due_text` was sometimes "no due date given", and 30 items
  had a due phrase but no date, such as "end of day Monday" ("end of day"
  was only understood at the end) and "end of day today (Friday)" (the
  brackets broke it). Owners included "Unassigned" and "Other
  participant", the prompts' word for someone unnamed. Now "no due date…",
  "none", "not specified" and the like are no due date; "end of day",
  "EOD" and "COB" can lead or follow a day; brackets are read as the words
  around them, else the words inside; and owners that name no one are
  `None`. Migration 15 reads every meeting's items again from its latest
  notes, keeping ticks, so libraries are fixed without re-summarizing.
- **Hedged and quoted due dates** (notes fidelity feedback, ticket 6):
  "hopefully by the end of this week", written in quotes, had no
  `due_date` over MCP. Hedges ("hopefully", "ideally", "probably",
  "maybe", "around", "roughly", "sometime") and double quotes are now
  dropped before reading the date; migration 19 reads items again.
- **Owners, tasks and notes kept apart** (work usage, ticket 6): of 56
  items over MCP, 6 tasks ended in " —", co-owners and owners written
  without bold stayed in the task (owner "Alex", task "and Sam — link
  up…"; no owner, task "Sam — Send you the deck…"), attribution sat in
  the task ("(per Sam) — …", "(Lee said it; Sam did not respond)"), and
  shared items read "You and Sam" in one meeting and "Sam and you" in
  another. Now co-owners after the first ("and **Sam**", ", Sam and
  Dana") and an owner written as names before the dash join the owner;
  commentary goes to `note`: a bracket before the task, or a bracket or
  dash part at its end that reads like who asked or what happened ("per",
  "said", "didn't respond", "unconfirmed"; "book the room (Friday)" keeps
  its brackets); separators are trimmed off both ends; and the user is
  put first among owners. "In a couple of hours" and "next couple of
  days" leave the task as due phrases. An owner that's the first name of
  a full `you_as` is the user's: v8 writes everyone else's full name.
  Owners stay one string ("You and Sam"), which the MCP owner filter
  already matches by part. Migration 21 adds `note` and reads items again.
- **Due dates said in the task (#112).** Of 127 items one had a
  `due_date`: 5 had a `due_text` (one "today [09:28],") and at least 25
  more had the date only in the task ("today", "by 3 p.m. Eastern today",
  "before the end of this week", "tomorrow morning", "next Tuesday's
  meeting"). With no due date of its own, a task's longest phrase that
  starts with a date word ("by", "before", "on", "next", "today",
  "tomorrow", "in"…) and reads as a date is taken out into `due_text`
  (`action_items::due_in_task`); a weekday alone in the task ("review the
  Monday deck") isn't one. A phrase the task leans on ("prepare for next
  Tuesday's meeting") stays in it, and the due date is the day.
  `due_date` now drops times of day and time zones ("3 p m eastern"),
  reads a possessive as its day, and takes the earlier of a range or a
  choice ("Tuesday or Wednesday"), when both ends are days. Timestamps and
  trailing punctuation were already stripped (#114). v9 asks for the day
  in the due date field. Migration 24 reads items again.
- **Owners as the speakers' names (#113).** Of 127 items, 13 in 5
  meetings had a first name for an owner whose full name was a speaker's
  label in the same meeting; others had descriptions ("Events lead
  (speaker unclear)", "Team", "another participant who flagged it"), two
  1:1s had no owner for the one other person, and two owners were joined
  with a slash. `action_items::resolve_owners` now reads owners against
  the meeting's labels (from `segments`): any joining ("/" too) comes
  apart; a label is written as labelled; a first name or surname alone is
  the one labelled speaker it fits (left alone when two fit); "another
  participant" in a 1:1 is the other label, named or not; and anything
  that doesn't read like a name (lower-case words, or a role or group
  word) goes to `note`, never `owner`. The user stays as written.
  Renaming a speaker reads the meeting's items again, so owners follow
  the label, ticks kept. Owners stay one column, always joined "A, B and
  C", and `ActionItem::owners` gives them as a list (`owner_names`) for
  the UI and MCP, whose owner filter now matches per person; no schema
  change. Migration 23 reads every meeting's items again. v9 asks for
  owners in full as labelled, "and" between several, and "Unassigned"
  with a note rather than a role.
- **Tasks that are only the task (#114).** Of 127 items over MCP, one
  task ran to 384 characters with two `[mm:ss]` in it and "Timing was
  mentioned but is unclear in the transcript…", one ended with a sentence
  saying it was work already under way, and one named the user in the
  third person; `note` held something in 2. The commentary checks only
  looked at a task's end. Now every square-bracket timestamp is taken out
  wherever it is (the first is `source_ms`); a task is its first sentence,
  and later ones go to `note` (not after "Dr." or an initial); a caveat
  after the due date or as a dash part ("it may slip", "unclear",
  "already…", "note: …") goes to `note` and is never read as a due date
  ("may" is a month); a description in brackets after the owner ("Sam
  (support lead)") goes to `note`; and the user's full name (`you_as`) in
  a task or note becomes "you" ("your" for "'s"). Trailing commas, colons,
  dashes and ellipses come off every field. v9 (unreleased) asks for one
  short instruction per task, its one timestamp at the end, a caveat as
  "(note: …)", and "you" for the recorder. Items are read again only when
  notes are written, so older meetings change when re-summarized.

## Dictation

- **Latency:** Whisper `short_clip` mode (greedy decoding, VAD trimming
  only the outer silence, and on Metal an encoder sized to the clip) takes
  about 0.15 s median for a dictation under 4 s on turbo (M3 Pro), 0.2 s
  on an RTX 4070 SUPER. Details in `eval/dictation/README.md`.
- **Short clips on Metal: encoder sized to the clip, repeats dropped.**
  The full 30 s window (below) costs ~0.6 s on an M3 Pro whatever the
  clip's length: 0.13 s → 0.61 s median for dictations under 4 s, which
  broke the ~0.3 s promise. So on Metal the encoder is sized to the clip
  plus 3 s (`FIT_MARGIN_FRAMES`, 150 frames), and `without_repeats` drops
  the segments Whisper didn't hear: one that ends the segment before it
  word for word, one of 3+ words already said (compared on letters and
  digits), and one after the first with more than 8 words a second. The
  repeat is always a separate segment, an exact or near copy, starting
  where the one before ends; in 334 clips the segments Whisper heard came
  at most 4.3 words a second, the copies 86 and up. Measured (2026-10-20,
  `quill-cli dictate --no-polish`): 230 short TTS clips doubled 38 → 0
  (WER 26.6% → 4.2%; full window 3.0%), the user's 104 saved dictations
  11 doubled and 2 with an earlier sentence repeated → 0, Whisper median
  0.15 s under 4 s (full window: 0.61 s). The old 1.3 s margin left more
  misheard short words (TTS WER 8.0% even with the de-dup); 2 s let a
  doubling through, 5 s a repeated sentence, and floors of 500–1000 frames
  cost 0.22–0.40 s. `no_timestamps` made Whisper loop. Vulkan and the CPU
  keep the full window, as measured below. The one long doubled dictation
  (23.7 s) was this bug too, in a single pass: the encoder was sized to
  anything under ~28.7 s. Stitching live-caption passes never repeated
  text (36 dictations over 15 s, `--stream`, all three builds).
- **Short clips keep the full encoder window** on Vulkan and the CPU.
  Sizing the encoder to the clip (`set_audio_ctx`, the length plus ~1.3 s)
  was 4.5× faster for a 4 s clip on Metal, but on Windows half of all
  2–4 s dictations were typed twice ("Can you send it over? Can you send it over?"): 13 of the 26 in
  one user's history, and 10 of 40 TTS clips. Whisper repeats the sentence
  within one decode, so `single_segment` doesn't help, and it happens on the
  CPU and on Vulkan with or without flash attention, so it isn't a GPU bug.
  Its timestamps also ran past the end (0–15 s for a 4 s clip). A floor of
  400–750 frames still doubled 1–3 clips. The full window made 0 of 40 and
  cut WER from 28% to 2.6% (live captions: 10.8% to 2.6%), for ~50 ms more
  on an RTX 4070 SUPER (Vulkan, flash attention). On Metal it costs ~0.5 s,
  hence the entry above.
- **Live captions** (`quill_core::live`, on by default): while listening,
  a pass every 0.6 s re-transcribes the audio not yet locked in (no
  temperature retries: audio ending mid-word makes Whisper unsure, and
  retries took seconds). A segment locks in when two passes agree on it, it
  isn't the last one, there's a real pause after it to cut at (150 ms below
  20% of its speech level, within 0.8 s of Whisper's end time, which runs
  early with the shortened encoder), and its words fit the audio (at most
  4.5 a second: shortened-encoder timestamps can put a long stretch's end
  seconds early, and cutting there transcribed it twice). On release only the rest is
  transcribed, primed with the locked text, minus any words repeating its
  end. If the result has a Whisper loop (8 words repeated), one pass over
  everything is used instead, when that one hasn't.
- **Live captions, measured** (2026-10-17, M3 Pro, turbo; `quill-cli
  dictate --stream` over 54 saved dictations): release to text went from a
  median of 1.9 s to 0.53 s for dictations over 30 s (6.5 s to 0.15 s for
  two minutes; 75% locked in by release), 0.65 s to 0.39 s at 15–30 s, and
  unchanged under 15 s. Passes take ~0.3 s (rarely 2–3 s before anything
  locks). The text matched a single pass but for 68 of 1,633 words: 57 were
  a single pass's Whisper loops (repeated phrases) that live avoided, 11
  one-word differences. The TTS clips match a single pass exactly but one.
- **Clean-up only when needed:** `needs_polish` runs the model only for
  fillers, corrections, lists or stutters; on clean speech the model
  returned Whisper's text unchanged 7 times out of 9. Default
  `google/gemini-3.5-flash-lite`, 0.66 s median.
- **Clean-up safety:** `check_polish` rejects output that's much longer
  (the model answered or embellished), much shorter (it summarized) or
  starts with a preamble, and the raw transcript is typed instead.
- **Language:** dictation defaults to the system language. Auto-detection
  on the shortened encoder window produces nonsense, so on Metal "auto"
  runs a separate full-window detection pass first (~0.5 s); with the full
  window (Vulkan, CPU) Whisper's own detection works in the same pass, ~50
  ms slower than a fixed language (RTX 4070 SUPER, 40 TTS clips, same WER).
- **Shortcut:** hold to talk (released after at least 350 ms) or tap to
  toggle. Esc is bound globally only while listening. Registering a
  shortcut blocks on the main thread, so it's only done from the dictation
  controller's thread. The paste keystroke must run on the main thread on
  macOS 26 (`on_main_thread`), or the app crashes.
- **One key on its own** (Windows): Alt+Space typed a space whenever Space
  landed a moment before Alt, so a key that types nothing is better.
  `RegisterHotKey` takes F1–F24, Insert, Pause and Scroll Lock with no
  modifier, so the recorder accepts those alone. It can't take a modifier
  alone, so right Ctrl is watched with a low-level keyboard hook
  (`quill_insert::right_ctrl`), which feeds the same down / up / combo
  messages and 150 ms grace as fn on macOS: Ctrl+C within the grace never
  starts a dictation. The hook skips simulated keys, so Quill's own Ctrl+V
  can't trigger it. Left Ctrl, Alt and Shift aren't offered: they start
  most shortcuts, and Alt released alone opens apps' menus. While the recorder waits for keys the
  shortcut is unbound (`pause_dictation_shortcut`): otherwise pressing the
  current one started a dictation instead of being recorded, and the
  recorder looked broken.
- **Warm mic:** the mic stays open for 30 s after each dictation, with a
  300 ms pre-roll, so back-to-back dictations start instantly. macOS shows
  the orange mic indicator meanwhile.
- **Insertion:** copy to the clipboard (marked concealed, so clipboard
  managers skip it), simulate ⌘V, then restore the previous text or image.
  Without Accessibility the text is left on the clipboard.
- **The indicator must never take focus** (Windows). It's built unfocusable
  (`WS_EX_NOACTIVATE`), but that only stops clicks from activating it:
  tao's `show()` uses `ShowWindow(SW_SHOW)`, which activates it anyway
  (`focused(false)` only covers a window built visible). The dictation
  shortcut gives Quill the right to take the foreground, so showing the
  indicator, including the switch to "Typing…" just before the paste, could
  take the focus from the text box and the Ctrl+V went to the indicator:
  often enough to notice, and the log still said `inserted=Pasted`. The
  indicator, call prompt and live notes are shown with
  `ShowWindowAsync(SW_SHOWNOACTIVATE)` and hidden with `SW_HIDE`
  (`floating::show_unfocused`); tao then doesn't know they're visible, so
  its own `hide()` would do nothing.
- **Per-app style:** Quill reads only the frontmost app's identity (bundle
  id and name via NSWorkspace; the executable on Windows), never its
  windows or contents. The Casual rule (drop a one-sentence message's final
  period) is applied locally; the other styles go into the clean-up prompt
  and never make clean-up run more often.
- **Searches and one-line boxes:** Whisper punctuates everything as a
  sentence, and short dictations (under 6 words) skip clean-up, so a
  spoken search was typed as "Best pizza in Toronto." The app is the wrong
  signal (a browser holds both searches and emails); the focused text box
  is the right one. When dictation starts, a thread asks for its kind
  (`quill_insert::focused_field`): macOS Accessibility's role
  (`AXTextField`, `AXSearchField`, `AXComboBox` → one line; `AXTextArea` →
  several), Windows UI Automation's control type plus, for web pages,
  Chromium's ARIA properties (`multiline=true|false`: UI Automation alone
  reports `<input>` and `<textarea>` both as Edit) and, for classic Win32
  edits, `ES_MULTILINE`. In a one-line box a single sentence loses its
  final period in any style; unknown, it does when it's at most 4 words
  (`FRAGMENT_MAX_WORDS`), unless the app is Formal. The capital stays:
  searches ignore it, and lowercasing would need to spare names.
  Measured on Windows 11 (2026-10-28), Chrome and Edge, local pages:
  `type=search`, `<input>`, Google-style `<textarea role=combobox>` and the
  address bar → one line; `<textarea>` and `contenteditable` → several;
  Notepad and VS Code → several. 2–15 ms a question. Chromium builds its
  accessibility tree on the first question and answers with the read-only
  page until then, so an unknown answer is asked again after 300 ms; that
  made every first question right. Each question times out at 250 ms (a
  hung app would otherwise hold it for seconds, 6 s on macOS). The thread
  is joined when dictation stops, long after it's answered, so it adds
  nothing to time to insert.
- **Dictating in pieces:** a paragraph dictated a sentence at a time came
  out as "…was done.Then…": Whisper's text ends at the period. Text that
  ends a sentence (`.`, `?`, `!`, `…`, before any closing quote or
  bracket) is typed with a trailing space (`dictation::spaced`), except in
  a one-line box, where it's usually the whole text. A leading space on
  the next dictation would match what's there only if Quill knew the
  character before the cursor, which means reading the box's text, and
  the cursor may have moved to a new line since; a trailing space at the
  end of a paragraph or message is invisible, and chat apps trim it.
  History and samples keep the text without it. Chinese and Japanese full
  stops (。) get none.
- **Learning from corrections:** `quill_core::corrections::learn` aligns
  the typed and corrected words (LCS) and suggests only safe kinds of fix:
  a term spelled differently → vocabulary; several words typed as one term
  → replacement. Homophones, grammar edits, insertions, deletions and
  rewrites are ignored, because as rules they'd be wrong as often as
  right. Nothing is learned until the user accepts it.
- **The volume goes down while listening** (on by default, to 10%;
  `quill_audio::volume`), so what the speakers play isn't typed with what
  the user says. The system output volume, as the volume control shows it:
  Core Audio's `kAudioDevicePropertyVolumeScalar` on the default output
  device (the main element, or each stereo channel when the device has no
  main volume) on macOS, `IAudioEndpointVolume`'s master scalar on Windows;
  both are the perceptual scale the user sees, so "10%" means the same
  as on the slider. It's lowered once the start sound has played (the
  cue's length after it starts), so the cue isn't quietened, and put back
  as listening ends, before the stop sound. A counter of listening turns,
  checked under the same lock as the restore, stops a lowering that comes
  after listening has already ended. The device that was lowered is the
  one put back (by Core Audio object id, or Windows endpoint id), even if
  the default output changed meanwhile; a volume already at or below the
  level is left alone, and if the user changed the volume while it was
  down, theirs stands. Quitting mid-dictation puts it back
  (`RunEvent::Exit`). A crash while listening would leave it down: not
  handled, as it's rare and the user sees and fixes it at once. Not
  per-app ducking: macOS has no public API for other apps' volume, and
  one behaviour on both is simpler to explain.
- **About you** goes to the clean-up model (prompt `dictation-v3`). On the
  10 eval clips it changed one word and never leaked into the output.
- **Hiding swear words** (opt-in, `quill_core::censor`) masks them as the
  first letter and stars ("f***"), the most familiar form and still
  readable, or, as a second switch, leaves them out. Leaving out tidies
  what's around the word, since dictation is typed as written: one space
  between the neighbours, no space before punctuation, a comma or full
  stop left at the start of a sentence dropped, and the next word
  capitalized when the removed one began the sentence ("Shit, it broke."
  → "It broke."). An attached "'s", trailing apostrophe or hyphen goes
  with the word. A dictation of nothing but listed words becomes empty,
  which the app already treats as no speech: nothing typed or kept. The
  setting is one value (`Censor`: off, mask, remove) shown as two
  switches. Dictation only: meetings are a record, and masking them would
  mean doing it everywhere text leaves the library (display, export,
  search, AI assistants). Whole words from a fixed English list, each form
  spelled out: matching stems ("ass", "hell") hits ordinary words, and
  mild words or ones that are also names ("damn", "dick") aren't on it.
  It's the last step, after replacements, so "shit → shoot" still works,
  and it runs on Whisper's text before clean-up (the model never gets the
  word) and again on the model's output. Accuracy samples score masked
  words as wrong when the reference spells them out.
- **Measuring accuracy:** the TTS clips are too clean to judge accuracy on
  real voices, so the app can keep real dictations (opt-in, off by
  default): the 16 kHz audio Whisper heard, the typed text and the app.
  A reference (`clip.txt`) is written by hand, and `quill-cli dictate`
  scores Whisper's text and the typed text by word error rate. Words are
  compared lowercased, without outer punctuation or list markers, so the
  score counts wrong words, not formatting; "10:30" vs "10.30" still
  counts. Where several forms are right ("section 4" or "four"), the
  reference uses the one Quill produces. Samples are FLAC (about 1 MB per
  minute) and outside the database, so deleting them is one folder.
- **Reviewing samples in the app:** writing references by hand in a text
  editor didn't happen, so the app has a review page (Settings →
  Dictation → Testing accuracy → Review…). Each sample plays as it's shown
  beside what was typed, already in an editable box: keeping it (⌘↵) says
  it was right, editing and saving records what was said. Most samples
  are right, so most take one keystroke. It scores what was typed and
  Whisper's own text against the references as it goes (word error rate,
  now in `quill_core::wer` so the app can use it), and lists the
  commonest mistakes, the candidates for vocabulary and replacements.
- **Planned:** opt-in learning by watching the inserted text through
  Accessibility for about a minute. First check which apps expose it
  (`quill_insert::field` already reads the focused element's role).

- **Sounds are synthesized**, not files (`quill_audio::cue`): each cue is a
  few notes with an attack, an exponential decay and a fade to zero at the
  end, so nothing clicks. Sets differ in timbre: overtones (inharmonic for
  wood and glass, the 4th harmonic for marimba, odd harmonics for the
  digital beep) and pitch glides (bubble, chirp). Start rises and stop falls
  in every set; cancel is two low notes. Classic, the default, is the
  original pair of blips, kept sample for sample (a test checks it against
  the old formula). Levels were tuned so each set's peak is within
  0.5–1.6× Classic's; Soft and Chirp sit a little lower on purpose (gentle,
  and 2–3 kHz sounds louder than its peak). The access-check chime doesn't
  follow the setting.
- **Time to insert** is the measure of dictation speed that matches what
  users feel: from the end of speech to the text typed. `latency_ms`
  starts at the key's release, but people keep holding the key a moment
  after their last word, and that's waiting too. The end of speech comes
  from Silero VAD on the whole clip (`WhisperTranscriber::speech_end`: the
  end of its last speech region), run after the paste so measuring adds no
  delay; `wait_ms` = clip length − end of speech + `latency_ms`. Stored
  with each dictation and in `dictation_stats` (migration 9), NULL when
  there's no VAD model. Insights give the median, 90th percentile and its
  split (median hold, median Quill) over the 30-day chart, the last 7 days
  against the 7 before, and per-day medians and 90th percentiles for the
  chart. The 90th percentile is there because the slow tail is what's
  remembered. A tap-to-stop dictation counts the time to the second tap as
  holding.
## Insights and logs

- Dictation numbers come from a `dictation_stats` table (counts only, no
  text), so they survive turning history off or clearing it. Time saved
  is measured against typing at 40 wpm.
- App icons beside dictations, top apps and per-app styles come from the
  installed app, looked up by the id Quill records (`quill_insert::icon`):
  on macOS the bundle id, through NSWorkspace, even when the app isn't
  running; on Windows the shell's icon for the executable. A Windows id is
  only the executable's name, so the full path is remembered in memory
  when the app is seen in front (a path names the user's folders, so it's
  never stored); until then, and for uninstalled apps, the app's letter
  shows. Icons are cached in memory as PNG data URLs, never written to
  disk. `dictations.app_id` (filled for older rows from `dictation_stats`
  by app name) lets the history find them. Microsoft Store apps show as
  their host process, so neither their name nor icon is right yet.
- Logs are daily files kept for two weeks, panics included, and never
  contain transcripts, notes, dictated text or keys.
- Meeting and dictation stats (`quill_core::stats`) are computed from the
  stored transcript or entry each time they're shown; nothing is cached,
  so renaming or re-splitting speakers shows up straight away. A
  "stretch" is one person talking with pauses of at most 5 s and nobody
  else starting; turns, the longest monologue and back-and-forths are
  counted in stretches. Talk time merges each person's overlapping
  segments so nothing is counted twice.
- A line counts as talking for no longer than its text takes to say
  (`stats::talk_ms`: 1 s plus 0.4 s per letter or digit). A stray word the
  mic picks up during someone else's long stretch comes out of Whisper as
  a one-word line timed across the whole quiet stretch around it: in a
  92-minute meeting the user barely spoke in, six such lines ("I",
  "completely") counted 1,056 s, and talk time added up to 105% of the
  meeting (work usage, ticket 5). The allowance is about six times
  English speech (three times Japanese, so text without spaces works by
  letters, not words), so a slow line with pauses for thought keeps its
  own timings. The MCP `speakers` tool and the Stats tab both use it, and
  it applies to past meetings too, since stats are worked out when asked.
  Two people talking at once still both count, so totals can pass the
  meeting's length by that overlap; time anyone was talking can't.
- Interruptions aren't counted: Whisper's segments are coarse (a segment
  can span a pause), so overlap between them doesn't reliably mean anyone
  talked over anyone.
- Stats charts reuse the transcript's speaker colours, so a person keeps
  their colour everywhere, but identity never rests on colour alone: each
  bar and timeline lane is labelled with the name. The palette (built for
  avatars) fails the colour-vision checks for charts; re-stepping it would
  recolour the transcript too, so that's left as a separate change.

## Noticing calls

- **Signal:** which apps are recording from a microphone, from Core Audio's
  process objects (macOS 14.2+: PID, bundle id, `IsRunningInput`). No
  permission needed, and no audio, windows or tabs read. Checked twice a
  second (`calls.rs`), turned into starts and ends by
  `quill_core::calls::Detector`.
- **Measured** with `quill-cli mic-users --watch` (2026-10-17): Zoom shows
  as `us.zoom.xos`; a Google Meet tab as `com.google.Chrome.helper` (so
  call apps match by bundle-id prefix); Quill's dictation as its own id,
  which is excluded. Safari and Firefox not yet checked.
- **Timing:** a call app must hold the mic for 2 s before Quill asks, and
  release it for 15 s before the call counts as over (rejoining or
  switching devices doesn't end it). It was 5 s, polled once a second, and
  in use (Google Meet, 2026-10-18) the prompt felt about 10 s into the
  call: too late, with the start of the meeting already unrecorded. Now
  2 s, polled twice a second, and a gap of up to 3 s keeps an app's start
  time, so a browser letting go of the mic between a preview screen and
  the call doesn't restart the clock. A long voice search can bring the
  prompt up; it goes on its own, which costs less than a missed start.
- **Browsers** show as the browser, not the site: telling Meet from any
  other tab would mean reading tabs or window titles (Screen Recording or
  Accessibility), against the promise to read only app names.
- **Prompt:** its own always-on-top window at the bottom centre (above the
  Dock, where it's hard to miss) that takes clicks but never focus, so it
  doesn't pull you out of the call. It rises and fades in, and fades out
  when answered. It's a floating panel (below). Unanswered,
  it goes after 30 s (60 s for "Stop recording?"). Not shown while
  recording, before onboarding, or with the setting off. Windows support is
  planned (the microphone ConsentStore in the registry).

## After the recording

- **The write-up is followed step by step** (`quill_core::processing`):
  getting the audio ready, transcribing you, transcribing the call,
  telling speakers apart, writing the notes. Whisper reports its progress
  and each line as it's recognised (`quill_stt::Progress`), so the
  transcription steps show a percentage and the lines being heard; the
  others show time so far. The progress event carries the whole report;
  a running job sends at most about seven a second, and step changes at
  once.
- **Time left** starts from typical speeds for the recording's length
  (transcription about 25x real time, speakers about 2 minutes an hour,
  notes 12 s plus 15 s an hour) and switches to the measured pace once a
  transcription step is 8% in. It isn't shown for the first 1.5 s.
- **Done** reports what came out: words and people from the transcript,
  action items and decisions counted from the notes' sections.
- **Where you're told** depends on where you are: on the meeting, the
  card becomes "Your notes are ready" and the notes rise in; elsewhere in
  Quill, a toast and a "New" mark until it's opened; on the live notes
  panel (if it was showing), the panel stays after Stop as a small card
  sized to its content, then offers Open notes and goes after 45 s; in
  another app, a system notification (macOS's User Notifications, asked
  for the first time; a toast on Windows) that opens the meeting when
  clicked. Only one of these says it: no notification while the panel or
  the window is showing it.

## Floating panels

- **The call prompt and live notes** take clicks without bringing Quill
  forward (`app/src-tauri/src/floating.rs`). On macOS a click on any of an
  app's windows activates the app, which raises all its windows: the main
  window jumped over the meeting whenever the live notes were touched.
- **Handing focus back** after the click (noting the app in front and
  reactivating it, `focus.rs`) wasn't enough: AppKit had already raised
  the main window, and the race showed. Tauri windows can't be made
  non-activating panels (tao's window class carries state, so swapping the
  class at runtime would corrupt it).
- **So on macOS** each window's web view moves into an `NSPanel` Quill makes
  itself, styled non-activating, floating, on every desktop and over
  full-screen apps, and placed in points on the screen under the mouse. The
  Tauri window is never shown. Windows shows the window as is: an
  unfocusable window there doesn't activate the app.
- **Dragging the live notes panel** (it sat over the call's camera views):
  the page drags it, not the OS. Tauri's `startDragging()` would move the
  hidden Tauri window on macOS, not the panel, and on Windows a native
  caption drag risks activating an unfocusable window. A press that moves
  4 px on the header, the bar or the wrap-up card becomes a drag: the page
  sends the pointer's offset since the press once a frame and Rust moves
  the window to where it started plus that (`floating::drag_by`), so
  nothing drifts and a lost or reordered message corrects itself on the
  next one. The pointer is captured only then, so the header's buttons
  still click. Where it ends up is saved in `settings.toml`
  (`live_notes_place`), in the desktop's own units (points with y up on
  macOS, pixels on Windows): one spot for the panel, which the wrap-up card
  shares since it takes the panel's place, and one for the bar (`tab` in
  the file: it was a tab). Shown
  again, a saved spot is used if the middle of the window's top edge is on
  a screen, moved in to fit that screen's usable area; otherwise (a screen
  unplugged) it goes to the usual place. The wrap-up card fitting itself to
  its content keeps its top-left corner, so a dragged card stays put.
  Double-clicking the header resets both.
- **Shadows** on these windows are CSS (the windows are transparent, with
  no native shadow), so they must fit in the window's transparent margin
  or its edges cut them off in a hard line. `--shadow-float` (4 px down,
  12 px blur) fits the live notes' margin of 12 px at the sides and 16 px
  below; `--shadow-lg` (12 px down, 32 px blur) didn't, and the collapsed
  tab had almost no margin at all.

## Live notes

- **During a recording** a worker follows `mic.wav` and `system.wav` as
  they're written (`quill_audio::growing`: nothing on the capture path
  changes) and transcribes ~10 s chunks, cut where both tracks pause, as
  You (mic, echo-cancelled per chunk) and Others (call). It's a draft for
  the notes; the real transcript is still made after the recording.
- **Every minute** (or on "update now") the summary model gets the
  notes so far as JSON, the items dismissed, and the last 15 minutes of
  transcript (`prompts/live-v1`), and returns updated notes: gist, ask
  before the end, follow-ups, decisions. The 15-minute window keeps each
  call's cost flat however long the meeting; the notes carry what came
  before. Item ids stay stable; dismissed items are matched by id or text
  so they can't come back renumbered; the model marks items done when the
  conversation deals with them, and the user can tick them too.
- **Panel:** a floating panel (below) at the right edge, content-protected
  (hidden from screen sharing and recording), collapsible to a bar with
  the timer, Pause, Stop and the open questions' count. It was a narrow
  tab with only the count, so pausing or stopping meant opening the panel
  first. On by default (the owner's choice while they're its only user);
  Settings → Meetings turns it off. Notes and transcript live in memory
  only.
- **Cadence:** every two minutes, with 20 s chunks, felt behind the
  conversation in the first real use: by the time a note appeared, the
  moment to act on it had passed. Now every minute with ~10 s chunks, so a
  note reflects what was said within about a minute. A 15-minute window
  per update keeps that affordable (~$0.0004 per update with Haiku).
- **Controls on the panel:** the recording's timer, Pause/Resume and Stop
  (which asks once). Pausing is in the recorder itself: the track writers
  keep draining their buffers but discard what arrives, so both files skip
  the same stretch and stay aligned; paused time is left out of the clock
  and the meeting's length. Also in the menu bar.
- **Measured** (`quill-cli live-notes eval/bench/meeting.wav`, 3.9 min
  synthetic product sync, turbo + claude-haiku-5.5): live transcription
  took 15 s of compute for the whole meeting; each update ~1.5 s and
  together $0.0007. First draft of the prompt repeated owners' names in the
  text, marked a decision "done" and listed one task twice; live-v1 says
  not to, and the merge strips a repeated name and never marks decisions
  done. It raised "make sure pricing and hiring get covered" and ticked it
  off itself once they were.

## App layout

- **A toolbar, not a sidebar.** One 56 px bar along the top of the
  window, in the title bar on macOS (`Toolbar.tsx`): Record at the start,
  the four pages (Home, Meetings, Action items, Dictations) as a centred
  segmented control, then Search, Help and Settings. A sidebar with four
  pages in it was mostly empty and made the app feel like a web page. The
  tabs are deliberately large (34 px, 14 px labels): at first they were
  sized like a Finder toolbar and read as tucked away. Status rides on the
  tabs: a pulsing dot while recording or listening (red) or writing up and
  typing (indigo), else the count of open action items. Narrower windows
  fold Search to an icon (1100 px), stop centring the tabs on the window
  (1020 px), then show icons with tooltips (940 px). On macOS the window
  buttons sit at y 21 (`trafficLightPosition`) to centre on the bar, with
  88 px kept clear for them. Its edge appears only once the page scrolls.
- **Pages, not lists, for meetings and dictations.** The old sidebar
  listed every meeting and dictation, which grew without end and was more
  noise than use: meetings are looked back on, dictations rarely. Each has
  its own page, grouped by day, with a back link from an opened item.
- **Meeting tiles** on the Meetings page each carry the summary's first
  TL;DR point, who was there (dots in the transcript's speaker colours),
  length, action items and your share of the talking, over a faint
  two-lane thread of the conversation: your turns on one lane, the call's
  on the other, so the back and forth reads as a zig-zag. It's clear for
  the left 56% of the tile, where the gist wraps, and fades in towards the
  right edge, so it never runs under text. `quill_core::overview` computes it all in two queries
  (speaker turns without text, latest summaries), cut into 96 slices; a
  bar per slice sized by speech looked like a barcode, because nearly
  every slice of a meeting has speech.
- **The transcript** is lines of text beside a rail like a git graph
  (`app/src/conversation.ts`, `Rail` in `MeetingView.tsx`): a lane per
  person, solid while they talk, a node where each line starts. It used
  to be turns placed at their start time, so when someone cut into a
  15 s line, all of it came first, even the part that answered them: it
  read as if people raised things before anyone had. Now a line someone
  cuts into (starting over 1.5 s inside it and 1.5 s before its end) is
  split there and goes on after them, with a hollow node; the line that
  cut in branches off the other person's lane and is marked "over You".
  Whisper gives no word timings, so the split is placed by time, in
  proportion to the line's characters, at the nearest word; on the
  sample meeting it landed on the sentence boundary. Cutting in with
  three words or fewer ("Makes sense") doesn't split the line: it's
  shown after it, still marked. Only the view changes; transcripts and
  what the notes model reads stay as they were.
- **Tray icon:** the logo's feather and pulse line, drawn by
  `app/scripts/tray_icon.py` from the same paths as the app's `Logo`. On
  macOS it's a template image (black on transparent; macOS tints it), with
  the pulse line kept clear of the feather so they don't merge at 22 pt.
  On Windows it's the full-colour logo, since a black glyph disappears on
  a dark taskbar.
- **Dictations page:** the hero has a waveform behind it (`VoiceWave.tsx`,
  a canvas) shaped by words per day over the last 30 days, mirrored like
  a voice's waveform. It breathes when idle, follows the mic level while
  listening (the level the pill gets is also sent to the main window),
  and a shimmer crosses it while typing. It stops drawing when the window
  is hidden and holds still with reduced motion. Below it, the all-time
  numbers count up once; each day in the history shows its totals, and
  each dictation a badge for its app.
- **Meetings page:** the hero is woven from recent meetings
  (`ConversationWeave.tsx`, a canvas): each a ribbon of its 96-slice
  conversation shape, coloured by speaker as on the tiles, drifting
  sideways, rows in alternate directions; faster and brighter while
  recording or writing up. With fewer than three meetings it weaves made-up
  ones. Below, this week's numbers count up (the same tiles as Dictations),
  and filters pick meetings with action items, new ones, ones needing
  attention, or with one of the up to three people met at least twice.
  This week's numbers used to be four stat tiles under the hero, repeating
  the headline; they're now one frosted line along the hero's foot ("This
  week", a bar per day, meetings, your share of the talking, action
  items), and search sits beside the page title.
- **Dictation colours** say what happened to each one, one colour per
  outcome so they don't compete: not typed (left on the clipboard,
  the indigo accent, the one to act on) before corrected (grape) before tidied up
  (sky); typed as spoken, the usual case, stays plain. The filter chips
  are the legend. App badges are neutral, so colour means only this.
  Questions, lists and dictations over 20 s get grey tags.
- **Help** is a page in the app (the toolbar, and Help → Quill Help on macOS),
  not a website: it works offline and can say "Settings → Dictation" for
  the settings the user actually has. Articles live in
  `app/src/help/content.ts` as Markdown, with platform wording swapped in
  and Mac-only sections left out on Windows. Search runs over titles,
  extra keywords and text: every word must match unless no section has
  them all, words like "how do I" are ignored, and a title match ranks
  highest. A table of contents follows the reading.
- **Insights are part of Home**, not a page of their own, beside or under
  the meetings. Two pages of numbers about the same use were one too many.
- **No art on Home.** A large, faint outline of the logo's feather sat in
  Home's top right; it replaced a wordmark that looked dated. It went in
  the theme refresh: decoration behind the page competed with the glass
  and the wash. Home's title is the day's sentence.
- **Two columns on Home** once the main area is 900 px wide (the default
  window is): meetings on the left, usage on the right. Narrower, or with
  no usage yet, one column.
- **Background wash:** the whole window, toolbar included, has a faint
  wash of the palette (`--bg-wash`: indigo from the top left, sky from the
  top right, grape and a little fuchsia at the foot), the one exception
  to flat colours: a plain sheet looked flat in both themes. It stays put
  while pages scroll. The meeting page's sticky header spans the
  whole content area (container units) and is see-through, so it doesn't
  sit on the wash as a box.
- **See-through boxes:** cards, the latest notes and meeting tiles have a
  translucent background (`--bg-panel`), a soft border and a faint light
  top edge, so the wash carries under them instead of stopping at opaque
  sheets. Floating windows (the call prompt, live notes) stay solid: they
  sit over other apps.
- **Home leads with content, not chrome.** A generated-dashboard look
  (greeting, equal cards, a row of KPI tiles, explanatory copy) read as
  robotic. Home now opens with a plain sentence about the day, then the
  latest meeting's TL;DR and action items (read from the summary's
  `## TL;DR` and `## Action items`) as the page's only card, then the
  meetings before it as a plain list, then usage as one line of facts and
  unboxed details. Record lives in the toolbar, not in a second button on
  Home. Keep it that way: hierarchy from type and space, not more boxes.
- **Settings has tabs** (General, Meetings, Dictation, Models, Storage), so
  dictation's settings could move there from the Dictations page without
  making one endless page. The Dictations page keeps what isn't a setting:
  whether dictation is ready, the history, and fixes waiting for an OK.
- **Colour has jobs.** Indigo (`--accent`) is for anything you act on:
  buttons, links, focus, the selected tab, amounts in charts. Fuchsia-red
  (`--red`) means only recording, live or listening, and stays the logo's
  colour. Before, fuchsia was both the brand and every button, so a
  recording didn't stand out. Destructive buttons are red words on an
  ordinary button, as on macOS, not a red fill.
- **Glass and soft edges.** The window is one wash of colour; cards are
  faint frosted glass (`--bg-panel` is 28% white in light), with a light
  rim and almost no shadow. They were "hard hitting" at 60–70% and were
  softened twice. Buttons are push buttons: a raised face with a 0.5 px
  edge and soft shadow (`--btn-bg`, `--btn-edge`) instead of an outline;
  the primary one is indigo lit from above. Only plain buttons and
  `.primary`, `.danger` and `.icon-btn` take this (`button:where(...)`),
  so tabs, chips and rows built from `<button>` keep their own look.
- **Due dates are a calendar leaf, not a pill.** Rows of amber and red
  pills ("Tomorrow", "Overdue · Dec 9") read as generated UI. A due date
  is now a 15 px calendar leaf with the day of the month, then the day in
  words, in the meta line's type: a solid red leaf when overdue, solid
  indigo today, dark text within three days, grey after. The leaf adds
  the date that "Sunday" alone leaves out. Words with no date show with a
  clock; "Suggested" is quiet italics.
- **One chart language.** Charts had drifted into different colours and
  shapes. Now amounts are one softened indigo (`--chart`), with the
  latest bar in full accent (`--chart-now`); tracks are `--chart-track`;
  horizontal bars are 6 px with round ends; segments have 2 px gaps.
  People keep one colour everywhere: you in sky (`--me`), then
  `--spk-1..8` (green, violet, amber, teal, orchid, coral, blue, rose).
  Home's talking bar is the exception: it's a share among Home's other
  amounts, so "you" is `--chart` there, beside the other bars, not sky.
  That order was searched in OKLCH and checked with the dataviz palette
  validator: every adjacent pair passes the colour-blind check (ΔE ≥ 8)
  in light and dark, each theme with its own steps, and the first four
  pass against each other too. Parts of a whole (storage) use an indigo
  ramp (`--ramp-1..5`) stepped in lightness, dark to light in light mode
  and light to dark in dark mode.
- **Theme:** System (the default: follows the OS, live), Light or Dark,
  under Settings → General. Each window's page sets `data-theme` from the
  setting before its first render, so there's no flash of the OS theme,
  and follows the `theme` event; the CSS holds the dark tokens twice (the
  OS media query, and `[data-theme="dark"]`). Rust sets the native window
  theme too (`theme.rs`), so the title bar, scrollbars and menus match.
- Dictation settings are saved on their own (`save_dictation_settings`
  rebinds the shortcut, and `save_settings` ignores them), so the Settings
  page keeps them in separate state with their own autosave.

## macOS signing and the keychain

- TCC and the keychain remember apps by designated requirement.
  `app/scripts/bundle.sh` and `package-macos.sh` sign ad hoc with
  `identifier "com.fisherinnovation.quill"` as the requirement, instead of
  the default per-build hash, so permissions and keychain "Always Allow"
  survive rebuilds and updates. That's weaker than a Developer ID
  certificate (anything signed with that identifier matches), which
  distribution will need.
- Unsigned dev builds (`npm run app`) look like a new app on every
  rebuild, so `app/scripts/dev.sh` reads the key once with Apple's signed
  `security` tool and passes it in `QUILL_OPENROUTER_API_KEY`.
- On macOS even reading a keychain item's attributes can prompt for the
  password, so Settings never touches the keychain just to show the key's
  status: it's "unknown" until the key is read or saved. Windows Credential
  Manager never prompts, so there Settings checks for the key and says
  plainly when it's missing. The key is read only when it's needed, once
  per launch.

## Updates

- Tauri's updater plugin, driven from Rust (`app/src-tauri/src/updates.rs`)
  so the web view gets no updater permissions. It reads `latest.json` from
  `releases/latest/download/`, which GitHub serves only for published
  releases: a draft is invisible to installed copies until it's published.
- Check daily (a 1-hour tick compared with the wall clock, since a long
  `sleep` stops counting while the computer sleeps); install only when the
  user clicks, and never while recording, processing, dictating, moving
  recordings or downloading a model, since installing restarts the app.
  Nothing is downloaded until the click: keeping a ~50 MB update in memory
  in a menu-bar app all day wasn't worth the instant restart.
- Update files are signed with a minisign key separate from OS code
  signing, so updates work with ad hoc and unsigned builds. The private key
  and its password are the `TAURI_SIGNING_PRIVATE_KEY` and
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` Actions secrets; losing them means
  installed copies can never update again, so the maintainer keeps a
  backup. `requireSignedVersion` is on: each signature carries the version
  (`tauri signer sign --app-version`), so a tampered `latest.json` can't
  pair a new version number with an older, validly signed release.
- macOS: the update is a `.app.tar.gz` that `package-macos.sh` packs *after*
  re-signing with the stable designated requirement. Tauri's own
  `createUpdaterArtifacts` would archive the app before that, and every
  update would then lose the microphone and Accessibility permissions.
  The updater downloads with its own HTTP client, so the new app should get
  no quarantine flag and Gatekeeper shouldn't ask again (to confirm with the
  first real update).
- Windows: both installers are update files. `latest.json` lists
  `windows-x86_64-nsis` and `windows-x86_64-msi` (the plugin looks for
  `{os}-{arch}-{installer}` first), so an MSI install updates with the MSI;
  plain `windows-x86_64` falls back to NSIS. NSIS installs per user, so
  updating needs no UAC prompt. The installer runs in passive mode (a
  progress bar) and reopens Quill.
- **Updater 2.14.1 ahead of the two-week rule** (2026-11-02). Five `zip`
  advisories (one critical: GHSA-m665-v7pm-7grj; fixed in 9.0.5) covered
  the 2.x, 4.x and 7.x `zip` that `sherpa-onnx-sys` (build script),
  `tauri-plugin-updater` and `candle-core` pull in, and only releases days
  old move to `zip` 9. The updater is the one place Quill unpacks something
  downloaded, so 2.14.1 went in at 5 days old, with `zip` held at 9.0.5
  (16 days) rather than that week's 9.2.2. It also adds a check that a
  signature's `version:` matches the version `latest.json` announces;
  releases are signed with `--app-version`, and v0.9.0's signatures all
  carry `version:0.9.0`. Its `minisign-verify` 0.3.0 verified v0.9.0's
  Windows installer with the key in `tauri.conf.json` and rejected a copy
  with one byte changed. `candle-core` (0.11.1) and `sherpa-onnx` (2.0)
  wait for two weeks: Quill never reaches their `zip` code (it loads
  `.safetensors`, and CI and releases bypass the build script's download
  with `SHERPA_ONNX_LIB_DIR`).
- **Release notes** come from `scripts/release-notes.sh`: the `feat` and
  `fix` subjects since the previous tag, as New and Fixes (without the
  website's), then the downloads by file name and where to start. GitHub's
  `--generate-notes` lists merged pull requests, and with changes landing
  on main directly that's only a changelog link; 0.1.0's were written by
  hand. The release is a draft, so they're edited before publishing (an
  opening line, refinements of one feature folded together). First-launch
  steps link to the README rather than being copied, so they can't go stale.

## Website

- `site/` is plain HTML, CSS and JavaScript with system fonts: no web
  fonts, analytics or other third-party requests, to match what the app
  promises about privacy.
- `build.mjs` fills the template at build time. Download buttons appear
  only when there's a published release *and* the repository is public
  (a private repository's release files only download for its members);
  source links appear once it's public. So the site catches up on its own
  when either changes, at the next CI run on `main`.
- The header video is recorded from the app's browser preview, not drawn
  or generated, so it can only show what the app really does, and it can
  be re-rendered whenever the app changes (`site/video/render.mjs`, planned
  by the `site-video` skill). It drives headless Chrome over the DevTools
  protocol with Node's built-in WebSocket and assembles with ffmpeg, so it
  adds no npm packages. The screencast only records at the device scale
  Chrome itself runs at, hence `--force-device-scale-factor`.
- **The hero video on wide screens** (over 960 px) is a pane beside the
  copy: 70% as tall as it, turned 50° in 3D to face it, so the far,
  inner edge is the smaller one, and that edge fades in from transparent.
  As tall as the copy, it overpowered the headline. The angle is what let
  a 16:10 pane that tall fit beside it inside the page's width: at 40° it
  ran under the headline. Between about
  960 and 1100 px, where the headline wraps less, the pane is capped by its
  column's width (container units) and sits centred. The video is out of
  the layout's flow, so the copy alone sets the row's height. Phones and
  narrow windows keep the flat, stacked video.
- Captions sit on a scrim in the app's background colour, present from a
  scene's first frame so crossfades don't flash text through it. Light and
  dark videos are separate files (about 1.2 MB each); `main.js` picks one
  by `prefers-color-scheme` and leaves the poster with controls under
  `prefers-reduced-motion`.
- **Quill's cost** in Compare is a year at 10 hours of meetings a week on
  the default models: about 1 cent an hour for notes and dictation
  clean-up, plus live notes (on by default) at about 2 cents an hour (60
  updates of ~$0.0004 with a full 15-minute window; less while the window
  fills), so about 3 cents an hour and ~$17 a year. Redo it when defaults,
  prices or live notes' cadence change.
- CI builds the site on every run, but only deploys when the repository
  variable `SITE_DEPLOY` is `true`, so CI stays green before Pages is
  enabled.
- **Being found.** "Quill" is a crowded name, so the `<title>` and
  description use the words people search for (private, AI meeting notes,
  dictation, Mac, Windows), with the description under the ~155 characters
  results show. The page carries a link preview card (`og:image`,
  `twitter:card`), a canonical URL and schema.org `SoftwareApplication`
  data built from the release (version, systems, free, download links).
  Google only shows the rich, starred result for apps with ratings or
  reviews, which Quill doesn't have, but the data still tells search
  engines what the page is. All of these need absolute URLs, so they're
  only built with `QUILL_SITE_URL` set, as are `sitemap.xml` and
  `robots.txt`.
- **The site's address** is `quill.fisherinnovation.com`: a CNAME to
  `fisherinnovation.github.io` at Namecheap, with the custom domain set in
  the repository's Pages settings (a `CNAME` file does nothing for a site
  deployed by Actions) and `fisherinnovation.com` verified on the GitHub
  account, so no one else can claim its subdomains. A domain of its own
  keeps what it earns in search if hosting moves, and puts `robots.txt` at
  a root, the only place crawlers read it. The old
  `fisherinnovation.github.io/quill/` redirects there. `QUILL_SITE_URL` in
  CI must match it.
- The preview card (`site/media/card.jpg`, 1200×630) is
  `site/card/index.html` captured by headless Chrome
  (`node site/card/render.mjs`). It shows the light header video's poster,
  so it's re-rendered with the video. It's a JPEG because, with a
  screenshot in it, a PNG is twice the size.
- **The overview video** (`site/media/overview.mp4`, 47 s) is the narrated
  rundown behind the hero's "Watch the overview" button, made by
  `node site/overview/make.mjs` from `site/overview/script.json` (the
  `site-overview` skill). The header video shows the app; this one is
  meant to feel human, so it adds a voice, people and music:
  - **Voice:** ElevenLabs (`elevenlabs/eleven-v4`, voice "jessica") through
    OpenRouter, one request per line, so a line can be redone alone and its
    length sets its scene's.
  - **People:** Veo 3.1 at 1080p without sound, 8 s clips at $0.20 a
    second. Laptop screens are kept turned away in the prompts, because
    generated screens show nonsense. `cuts` jump-cut a clip when its best
    moment comes late. Two prompts for the same person give two different
    people.
  - **Music:** Lyria 3 Pro ($0.08 a track), about 10 dB under the voice
    and dipped under each line.
  - **App shots:** recorded by `site/video/render.mjs` (`--clips`) from the
    header video's scenes, each held as long as its line (`minSeconds`).
  - **The edit** is Remotion (`site/overview/remotion`, its own
    dependencies, so nothing new reaches the app or the site). Remotion's
    licence is free for individuals and companies of up to three people.
    Its packages pin `zod` 4.5.4, which has a memory-exhaustion advisory
    (fixed in 4.6.6), and every Remotion release up to 4.0.538 still pins
    it, so `package.json` overrides `zod` to 4.6.6. Drop the override once
    Remotion pins a fixed version itself. The render is levelled to -16 LUFS with peaks under -1.5 dB, two-pass
    `loudnorm` with linear gain, so the voice and music keep their
    balance. Straight out of the edit it was -23.6 LUFS.
  - **Cost:** everything generated is cached by what made it, and
    `make.mjs` refuses to spend more than `--budget` ($10). The first
    version cost $4.94, nearly all of it footage.
  - **On the site:** the MP4 is served as rendered (about 35 MB at CRF 18).
    The page doesn't load it until the dialog opens, and without
    JavaScript the button links to the file.

## Known voices

- **What:** once the user names a speaker, Quill remembers that voice and
  names a matching speaker in later meetings (`quill_diarize::voices` for
  matching, `quill_core::voices` for storage and learning).
- **A voice** is the duration-weighted average of a speaker's clean-piece
  embeddings in one meeting (the centroid clustering already works with).
  A known voice keeps one sample per meeting the user named or confirmed
  them in, and is matched by the speech-weighted average of its samples.
  Samples record the voice model; embeddings from different models are
  never compared.
- **Only the user teaches it.** Naming, merging (typing an existing name)
  and confirming an automatic name (✓) add that meeting's sample. An
  automatic match adds nothing, so a wrong match can't reinforce itself;
  renaming it removes that meeting's sample from the wrong person (and
  forgets them if it was their only one). "Me"/"You", "Others" and
  "Speaker N" are never remembered; the mic track never has a voice.
- **Matching:** greedy by similarity, each known voice to at most one
  speaker, only above **0.70** cosine similarity and only with at least
  **30 s** of speech behind the speaker's voice (the same minimum applies to
  learning). Tuned with `quill-cli voices eval` on 28 AMI meetings (28
  people), clean and through Opus 24 kbit/s:
  - 92% of known people named correctly (89% through Opus), 1.8% named as
    someone else;
  - no stranger named in 2,424 trials (1,416 through Opus); 1% at 0.60,
    24% at 0.50;
  - every remaining wrong name was on a speaker diarization had merged from
    two people, which no threshold separates;
  - with a 15 s minimum, small mixed clusters (overlap, crosstalk) matched
    each other across meetings.

  Details and the full sweep: eval/diarization/README.md. AMI sessions of
  one group share a room and headsets, so real calls will match less often,
  which is the safe direction.
- **Short turns in big calls (#105).** A colleague recognized in five
  1:1s went unnamed at an all-hands. In a big call, someone who speaks in
  short turns has 10–30 s of clean speech behind their voice, under the
  30 s minimum. That minimum is kept for learning a voice (the 15 s
  problem above came from voices learned from small clusters), but a
  speaker with 10–30 s is now matched too, at **0.75**. Measured with
  `voices eval --learn-min-speech 30` on calls of 6 and 10 AMI people
  (learned from the first half of each meeting, heard in calls built from
  the second halves, with long turns and with turns cut to 3 s): such
  speakers were 0.73–0.90 alike to their own voice and at most 0.46 to
  anyone else's; matching down to 10 s named 92% of known people who
  appeared (75% at 30 s alone), with no wrong names. On the 28-meeting
  AMI set (27: one didn't download), with strangers and diarization's
  merged speakers, it added no wrong name (14 either way, all on merged
  speakers) and no stranger, and about 2 points of people named: there,
  speakers with 10–30 s are mostly merged scraps (median 0.39 to their own
  voice, at most 0.56 to anyone else's), which 0.75 leaves alone.
- **Full names (#105).** A name the notes suggest for a speaker
  ("over to you, Dana") is a first name, and two 1:1 titles led with one.
  When exactly one name in the vocabulary or among the people named
  (`names_for_notes`) has that first name or surname
  (`vocabulary::full_name`), the suggestion and a title that leads with
  it use the full name.
- **Adding a named speaker to the vocabulary (#115).** A guest the user
  named still wasn't in the vocabulary, so their name could be misheard
  later. Renaming a speaker now returns the name when it's worth adding
  (`vocabulary::to_offer`), and the Transcript tab offers it in one click
  (`add_to_vocabulary`, which saves under the settings lock and sends the
  `vocabulary` event, as an assistant's edit does). It isn't offered for
  labels, names the vocabulary has in another case or a letter off, or a
  first name or surname of a full name listed (adding "Dana" beside Dana
  Ruiz would only make "Dana" ambiguous for the notes). Confirming a
  suggested name doesn't offer: the offer follows the user's own typing,
  and a declined name isn't remembered, so it may be offered again the
  next time that person is renamed.
- **Misheard surnames (#109).** Listed surnames came out misheard the
  same way in several meetings ("Kessler" as "Kestrel", "Holt" as
  "Halt"), in notes and action items, even when that person was a label
  in the meeting. Before the notes are written, the transcript they're
  written from has such words spelled as listed
  (`vocabulary::spell_names`, on surnames of four letters or more of
  people listed in full; the saved transcript is left as heard). A
  phonetic key alone wouldn't do: Double Metaphone gives KSLR for Kessler
  and KSTRL for Kestrel. Instead a word must start with the same letter
  and be a vowel off (same length, same consonants: Halt, Holt) or close
  by Jaro–Winkler, and how close depends on what else says it's that
  person:
  - right after their first name ("Dana Kestrel"): 0.80, or a vowel off;
  - possessive ("Halt's"): 0.88, or a vowel off;
  - them on the call, mid-sentence: 0.88 or a vowel off, at most a
    letter longer or shorter;
  - otherwise, capitalized mid-sentence: 0.92, at most a letter longer or
    shorter.

  Never when one word starts the other ("Turn", "Turner"), when two
  listed surnames fit, or for a word that's listed or a label. Checked
  for false hits on the repository's docs and eval transcripts (3,595
  lines, 42,813 words) with 70 common surnames listed: first with the
  call-only rules at 0.86 and no length limit, 27 changes, 25 wrong
  ("While" → White, "Turn" → Turner); as above, none, and 10 with all 70
  people on the call (product names in lists, "Word" → Ward, "Warp" →
  Ward, and "While" → White). So "Kestrel" alone, with Dana Kessler
  neither on the call nor named, stays. After the notes come back, the
  first surname given alone is written in full when one listed person has
  it and the notes never name them in full (`summary::full_surnames`):
  the prompt asks for it, but models don't always.
- **Two people with one first name (#104).** "Unresolved names: Jamie
  (Jamie Ortiz or Jamie Lin?)" came up when the meeting had settled it:
  Jamie Lin was recognized by voice, so the other speaker called Jamie was
  Jamie Ortiz; or the user was Jamie Ortiz and was being addressed.
  - **Ruled out in code.** `vocabulary::full_name` takes who the meeting
    accounts for already: for a suggested speaker name, every label in the
    transcript, every other suggestion and the user's name; for a 1:1
    title, the user, and of several left, the one with a label wins.
  - **Never the user.** After the notes come back, the user's name is taken
    out of every "Unresolved names" tie; a tie left with one person or none
    goes, as does the bullet and an Open questions section left empty
    (`without_settled_ties`). Done in code because the prompt already
    names the user and the model still listed them.
  - **Notes on vocabulary lines.** A line may end with a note after a dash
    with spaces round it ("Jamie Ortiz — COO", " - " or " – "; "Mary-Kate"
    stays one name). The notes' prompt lists it as "Jamie Ortiz (COO)" and
    v9 says the note settles which person is meant. Everything else uses
    the name alone (`vocabulary::spelled`): Whisper's prompt, Parakeet's
    hotwords, the clean-up, spelling fixes, acronyms, known voices,
    duplicates, and removing a term. Adding a name with a note to one
    without replaces it, so an assistant can annotate an entry.
  - **Prompt.** v9 (unreleased) also tells the model to rule out a label
    already taken and the user before listing a tie.
- **Spelling:** a known voice's name is what the user typed, and a typo
  in it showed up as the label in every meeting it was recognized in, while
  the notes, written with the vocabulary, spelled it right. Before matching,
  each known voice is renamed to the vocabulary's spelling when exactly one
  term fits (`vocabulary::spelling`): the same words in another case, or
  the same first word with later words a letter off (two from seven
  letters up), never words under four letters ("Dan Ruiz" isn't "Dana
  Ruiz"). The voice itself is renamed, not just the label: confirming a
  speaker saves the sample under the label's name, so relabelling alone
  would have started a second voice for the same person. A voice whose
  spelling is already another's name joins it. Past transcripts keep their
  labels.
- **Suggested names by voice.** A name the notes or an assistant
  suggested is only a suggestion, so it never became a known voice, and
  the same person on a 1:1 an hour later stayed "Speaker 1" (#106). Now,
  after speakers are told apart, each numbered speaker is matched against
  the voices of names suggested in other meetings in the last 30 days
  (`NAMED_RECENTLY`, as for names reaching notes) and not confirmed
  (`Library::suggest_by_voice`). Same matcher and thresholds as known
  voices: 0.70 and 30 s of speech, on both sides, since 15 s let small
  mixed clusters match each other. A match is a suggestion too, nothing is
  learned from it, and it's marked (`suggested_speakers.by_voice`,
  migration 22) so it's never matched in turn: a wrong match can't spread
  from meeting to meeting, and rejecting the original stops it. A name
  that's a known voice is left to recognition; one already in the meeting
  is skipped. In any meeting, not only 1:1s: the match doesn't depend on
  who else is on the call. Off with **Recognize voices**. Checked with
  unit tests only; how often it fires on real calls is for the reporter's
  counts. The issue's other source, the 1:1's calendar attendee, is left
  to an assistant that can read the calendar (`rename_speaker`, whose
  description now says so): Quill has no calendar integration (#60).
- **Calendar guests in group calls (#108).** On a customer call both
  external guests stayed "Speaker 1" and "Speaker 2". Still no calendar
  code in Quill (#60, decided again for #106): `rename_speaker`'s
  description, and the server's instructions, now tell an assistant that
  can read the calendar how to use the meeting's event in any meeting:
  a speaker shown by first name (an introduction, being handed the floor)
  who matches exactly one attendee gets that attendee's full name, with
  guests from another domain the likeliest to be unnamed; by elimination,
  the last unnamed speaker with more than a few lines is the last
  attendee not otherwise accounted for (the user, named, recognized or
  suggested speakers), the 1:1 rule generalized; two or more left on
  both sides are never paired up by guessing; and a suggested first name
  can be given in full. Quill's own notes already suggest a first name
  from an introduction in the speaker's own turn (`checked_names`), which
  the assistant can then complete. The names are suggestions until the
  user confirms them, as before.
- **Storage:** `known_voices`, `voice_samples` and `meeting_voices` in
  SQLite. `meeting_voices` holds each meeting's people on the call by
  transcript label, kept in step with renames and replaced when speakers are
  split again; samples are copied from it. A known voice outlives the
  meetings it was learned from, until deleted in Settings → Meetings.
  Meetings told apart before this existed have no `meeting_voices`, so
  naming people there teaches nothing until they're split again.
- **Privacy:** embeddings are biometric-like. They stay in the local
  library, are never logged (only counts: `known_voices`, `recognized`), and
  can be deleted one by one or all at once. **Recognize voices** turns off
  both matching and learning.

## Search by meaning

Search finds moments by meaning as well as by words: "when did we talk
about hiring" finds "we're bringing on two engineers". It adds to the FTS5
keyword search rather than replacing it (`quill_core::semantic`).

- **Model: multilingual-e5-small** (Microsoft, MIT): a 12-layer BERT with
  384 dimensions, trained for retrieval in about 100 languages. Whisper
  transcribes ~100 languages, so an English-only model (all-MiniLM, bge-small)
  was ruled out, though they're 3–4× smaller: e5-small's 250k-token
  vocabulary is ~80% of its weights. The download is 488 MB (fp32
  safetensors and tokenizer, from `intfloat/multilingual-e5-small`,
  SHA-256 checked, catalogued as `search` and `search-tokenizer`).
  `config.json` is compiled in. E5 wants `query: ` / `passage: ` prefixes
  and mean pooling; vectors are normalised, so cosine is a dot product.
- **Runtime: candle, pure Rust, CPU only** (`quill-embed`, behind an
  `Embedder` trait). Not `ort`: sherpa-onnx already links onnxruntime
  (statically on macOS), and a second copy risks clashing symbols.
  sherpa-onnx 1.13.8 can't run a text-embedding model: its API covers
  speech recognition, TTS, VAD, keyword spotting, punctuation, audio
  tagging, diarization and speaker embeddings, nothing for text. Not Ollama by default:
  it isn't installed for most users, and the index would depend on a
  server being up; an Ollama `Embedder` would fit behind the same trait
  later. candle is pinned to 0.9.2 because 0.10 and later make
  candle-core depend on `tokenizers` with Oniguruma (C). `tokenizers` is
  built without default features (`unstable_wasm` is what picks the
  pure-Rust regex engine), so there's no new C or C++ in the build. The
  model is small enough that the CPU suffices; no Metal or Vulkan for it.
- **Never downloads by itself.** The setting (Settings → Meetings → Search
  by meaning) is on by default, but until the user asks for the model
  (the line at the foot of the search window, or Settings → Models), search
  is by words alone. It isn't in the onboarding download either:
  `models::required` doesn't list it.
- **Chunks, not segments.** Single segments are often a few words ("Sounds
  good."), too little to carry meaning, so consecutive segments are
  grouped until ~80 words (never past 140; a pause over a minute starts a
  new chunk): ~100 chunks per hour of meeting, each about half a minute.
  A result found by meaning opens at the line in its chunk that shares
  most words with the query (ignoring filler words like "about", and
  counting "crash" for "crashes"), or else its first line. Notes, action
  items and dictations are embedded too, as their own kinds of result:
  see [Search everything](#search-everything).
- **Storage:** migration 11 (after known voices' 10), `semantic_chunks` (segment range, times,
  model, the vector as a little-endian f32 BLOB) and `semantic_index`
  (which meetings are indexed, by which model). `save_transcript` deletes
  a meeting's rows in the same transaction, so a new transcript is
  indexed again; vectors from another model id are ignored, so changing
  the model rebuilds everything. Indexing reads, embeds without holding
  the library lock, then writes only if the transcript is unchanged.
- **Indexing in the background** (`app/src-tauri/src/semantic.rs`): a
  worker indexes one meeting at a time, newest first, woken when a
  transcript is saved, the model arrives or the setting changes. It waits
  while recording, transcribing, moving recordings or dictating, and
  stops between batches of 16 chunks when one starts. The model loads on
  first use (~0.7 s; opening the search window loads it ahead), and is
  unloaded after 10 minutes unused: resident it's ~0.5 GB, and loading
  peaks at ~0.9 GB because the weights are read into memory, then copied
  into tensors. (Memory-mapping would avoid the copy but needs `unsafe`
  and holds the file open, so Windows couldn't delete it.)
- **Threads:** half the cores, at most 4. On a 32-thread Windows PC, 4
  threads indexed at 7.3 s per hour of transcript and 16 at 10.3 s: the
  model is too small to keep more busy.
- **Ranking: weighted reciprocal rank fusion.** Each result scores
  weight / (60 + rank) per list it's in. Keyword hits stay one per
  matching line, as before. A chunk found by meaning that contains a
  keyword hit lifts it (`both`); one without becomes a result of its own
  (`meaning`, shown as **Related**). Meaning has weight 0.5, so a result
  found only by meaning always ranks after every line with the words:
  for a query like "Thursday" the nearest chunks by meaning are only
  loosely related, while exact words are the surer sign.
- **Cut-offs.** E5's similarities are bunched: unrelated chunks score
  0.75–0.82, good matches 0.82–0.87. A chunk counts if it scores at least
  0.80 *and* is within 0.04 of the query's best; at most 10, and none for
  queries under 3 characters (while typing). Chosen by sweeping
  `quill-cli search --eval --min-score --spread`: 0.78 let in noise for
  nonsense queries, 0.82 lost true matches, and the spread changed
  little between 0.03 and 0.06.
- **Brute force is enough.** Each query reads every vector from SQLite
  and takes dot products. Measured on Windows (32 threads, 4 for the
  model), `quill-cli search --eval eval/search/queries.json`:

  | | |
  |---|---|
  | Indexing | 6–10 s per hour of transcript (machine shared with other builds) |
  | Index size | 1.5 KB per chunk, ~100 chunks per hour: the database grows ~200 KB per hour |
  | Query, the 16-minute eval library | 7 ms median (embedding the query is most of it) |
  | Query, padded to 100 hours (9,906 chunks, 15 MB of vectors) | 38 ms median (words alone 0.6 ms) |
  | Query, padded to 500 hours (49,426 chunks, 76 MB) | 145 ms median |

  A personal library of a few hundred hours stays well under the 150 ms
  the search box waited before searching (the search window waits 120 ms).
  Past that, keep the vectors in memory (or as f16/int8) instead of
  reading them from SQLite each time.
- **Quality** on 24 labelled queries over five synthetic meetings
  (`eval/search/`: four English, one Spanish), counting a result that
  opens the meeting at most 15 s before the right stretch:

  | | Right result first | In the top 3 |
  |---|---:|---:|
  | Words only (before) | 2 / 22 | 2 / 22 |
  | Words + meaning | 13 / 22 | 18 / 22 |

  (Two of the 24 are nonsense queries with no answer; both return
  nothing.) Paraphrases work well ("app crashes when you turn the phone
  sideways" finds "a crash on older Android phones when you rotate the
  screen"), as do Spanish queries over the Spanish meeting and a Spanish
  query over an English one. English queries over the Spanish meeting
  mostly failed ("trade show budget" didn't reach "el presupuesto para la
  feria"), as did the single word "vacation" for "two weeks off": a lone
  word gives the model little to go on.

## Search everything

One search window (Ctrl+K / ⌘K, the toolbar's Search, or the Meetings
page's search box, which opens it narrowed to meetings) looks through
meeting titles, transcripts, each meeting's latest notes, action items and
dictation history (`quill_core::search`, `SearchPalette.tsx`). It replaced
the transcript-only search box on the Meetings page.

- **One table for everything but transcripts.** Migration 12 adds
  `search_items` (kind: title, notes, action or dictation; the row it came
  from; for notes, the heading; the text; and the embedding with its
  model) and an external-content FTS5 index over it, `search_fts`, kept in
  step by the table's own triggers. Transcripts keep their own
  `segments_fts` and `semantic_chunks`: a moment needs its time, and
  there are ~100 chunks per meeting-hour against a few dozen notes points.
- **The database keeps it in step.** Triggers on `meetings` (title),
  `action_items` (owner and task) and `dictations` (text and correction)
  insert and update the rows; a change of text clears the embedding, so
  the worker embeds it again. They fire only when the text actually
  changes: re-saving notes updates every action item, and an unchanged one
  keeps its vector. Deletes cascade through foreign keys, and FTS5 is told
  by `search_items`' delete trigger (cascades fire triggers), so deleting
  a meeting or a dictation, or clearing the history, leaves nothing
  behind; tests check the FTS index is empty afterwards. Notes are the one
  kind written from Rust (`sync_notes`, in `save_summary`'s transaction),
  because they have to be parsed; a point unchanged word for word keeps
  its row and vector. Existing libraries are read in once after the
  migration, like action items were.
- **Dictations as corrected**, and only while the history is kept: the
  index follows `dictations`, so turning history off adds nothing new and
  clearing it removes everything. Titles are searched by words only (a few
  words embed poorly, and the meeting's notes cover what it was about).
- **Notes by line, not by section.** Each bullet (or paragraph, for the
  TL;DR) is its own item, under its heading; the "Action items" section is
  left out because each item is its own row. Sections were tried first:
  a section holds unrelated points ("Hire one backend engineer", "Move the
  pricing page redesign"), and embedded together it came out close to
  every query, an unwanted Related hit for 8 of the 12 test queries.
- **Cut-offs against the best match anywhere.** Each kind is ranked and
  fused like transcripts (words, then meaning at half weight), but "within
  0.04 of the best" is measured from the best match across everything the
  search covers: with the spread measured per kind, every kind showed its
  own best, however loosely related, and a clear answer elsewhere didn't
  stop it. Narrowed to one kind, the best is that kind's. The query is
  embedded once, and every vector in scope is scored once.
- **Cut-offs measured on short texts.** The transcript cut-offs (0.80,
  within 0.04) were tuned on half-minute chunks; notes points, action
  items and dictations are a sentence or two. `crates/quill-core/tests/
  search_smoke.rs` (ignored by default; needs the model) has 12 queries over
  sample notes, action items and dictations: 10 paraphrases with a known
  answer ("presentation for the directors" for "send me the slides before
  the board meeting") and 2 nonsense queries. With the defaults, 8 of the
  10 paraphrases put the right answer first, both nonsense queries find
  nothing, and 9 other results come back as Related, about half of them
  fair ("Hire one backend engineer" for "recruiting a designer"). E5's
  similarities are bunched even tighter on short texts (right answers
  0.805–0.836, wrong ones up to 0.82): 0.81 removes the noise but loses 2
  of the 8. The same defaults stay, since meaning-only results always rank
  after every match by words and are marked Related. Misses: "exponential
  backoff" for "the retry loop never caps its delay" (0.767, below
  unrelated items) and "reserve a location for the team retreat" for
  "book the venue for the offsite" (0.772).
- **The window.** A few of each kind (5) across everything, 50 of one
  kind when narrowed, with "Show all" when there are more. Groups keep a
  fixed order (meetings, then notes, action items, dictations), since
  ranks from different lists don't compare. Typing waits 120 ms, and an
  answer to an older query never replaces a newer one. The model loads
  when the window opens.
- **Speed**, Windows (32 threads, 4 for the model), `quill-cli search
  --eval eval/search/queries.json` with `--scale-hours` and
  `--scale-dictations` (padded dictations share one vector; scoring cost
  doesn't depend on the values):

  | Library | Searching everything (median) |
  |---|---|
  | 16-minute eval library | 7 ms |
  | 100 hours of meetings (9,906 chunks) + 20,000 dictations | 49 ms |
  | 500 hours (49,426 chunks) + 50,000 dictations | 145 ms |

  20,000 dictations is about two years of heavy use. Each query still
  reads every vector from SQLite; the next step, if libraries grow past
  this, is keeping them in memory (or as f16/int8).

## Parakeet

- **A second engine.** NVIDIA's Parakeet TDT 0.6B (CC BY 4.0) runs through
  sherpa-onnx 1.13.8's offline recognizer, already linked for diarization
  (`model_type = "nemo_transducer"`). Two models: **v2**, English only, and
  **v3**, 25 European languages, detected (it takes no language). Both as
  sherpa-onnx's int8 exports (`csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-*-int8`,
  about 660 MB each: encoder, decoder, joiner and `tokens.txt`, downloaded
  and hash-checked like any model). int8 was good enough not to try fp32
  (2.4 GB): on these clips its words were within a point or two of Whisper
  turbo's. Unmeasured: fp32.
- **Settings.** The engine follows the model: `stt_model` takes a Whisper
  size or `parakeet-v2`/`-v3`, and `dictation.stt_model` (new, `None` by
  default) gives dictation its own. The app keeps both loaded when they
  differ (`AppState::transcriber` holds up to two), so a meeting never
  reloads dictation's model. Defaults are unchanged: Whisper turbo for both.
- **CPU only.** sherpa-onnx's prebuilt libraries bring ONNX Runtime's CPU
  provider, so Parakeet ignores the graphics card. 4 threads: on an
  i9-14900KF, 4 and 8 were equally fast (short clips 174–187 ms median),
  16 four to five times slower (862–871 ms; the efficiency cores and
  hyperthreads hold the rest up).
- **What it doesn't take.** No prompt and no language. The vocabulary goes
  in as sherpa-onnx **hotwords**, which needs beam search
  (`modified_beam_search`; greedy gave the same text on 108 clips, a few
  percent faster) and a SentencePiece `.vocab` the export lacks: Quill
  writes one from `tokens.txt` (score = −id, BPE's merge order) to a temp
  file while loading. Learned the hard way:
  - with no `modeling_unit` (or anything but `bpe`/`cjkchar`), sherpa-onnx
    `exit()`s the process on the first per-stream hotword;
  - a hotword word starting with `:` (or `#`/`@` once encoded) reaches
    `std::stof` and throws across FFI; `/` is read as a line break.
  So terms with those, or with letters the model can't write, are left
  out (`usable_hotword`). On the eval clips with `fetchUser, loadUser,
  standup` as vocabulary, WER went 10.4% → 7.1% (Whisper's prompt: 9.4% →
  7.8%).
- **Segments.** Parakeet gives a time per token, not segments. Quill
  splits at sentence ends, and for meetings at pauses between VAD regions
  when the text so far ends in punctuation or the pause was a second or
  more. The punctuation that ends a turn often comes with the next turn's
  first token, so the pause is looked for after the last *word*. Packed
  with Whisper's 0.1 s gaps, Parakeet ran sentences and different
  speakers' turns together with commas (one 32 s segment had three
  speakers); 0.5 s gaps made a full stop at every pause ("Before we dive
  in."); 0.25 s (`PACK_GAP_SAMPLES`) punctuates like Whisper. Long
  recordings are decoded in windows of at most 30 s, cut at pauses: its
  encoder attends over the whole input.
- **Windows 11 has its own `onnxruntime.dll`** in System32, older, and
  found before `PATH`: a test binary without the sherpa-onnx DLLs beside
  it crashes (`STATUS_ACCESS_VIOLATION`). The app and the CLI have theirs
  beside the executable, which wins. CI copies them beside each test
  binary, where `cargo test --no-run --message-format=json` says it is:
  Rust 1.100 moved test binaries out of `target/debug/deps` (Cargo's new
  build-dir layout), and a fixed path broke the Windows job.
- **Measured** (2026-10-25, Windows 11, i9-14900KF, RTX 4070 SUPER;
  `quill-cli dictate --no-polish -l en`, medians of two runs on a quiet
  machine). Clips: the 20 eval clips (10 utterances × the two SAPI voices,
  `eval/dictation/make_clips.ps1`), 80 short ones (40 sentences under 4 s ×
  2 voices) and 8 long ones (four 25 s paragraphs × 2 voices), synthetic,
  not in the repo but for the script:

  | | Whisper turbo, Vulkan | turbo, CPU | Parakeet v2 | Parakeet v3 |
  |---|---:|---:|---:|---:|
  | 72 clips under 4 s | 209–215 ms | 7.1 s | **180–184 ms** | 187–188 ms |
  | 20 eval clips (4–15 s) | **277–297 ms** | 7.3 s | 386–391 ms | 407 ms |
  | 8 long clips (25 s) | **634–650 ms** | 7.9 s | 1.33–1.36 s | 1.33–1.36 s |
  | Long, live captions: wait after release | 389 ms | – | **340 ms** | – |
  | WER, 80 short clips (428 words) | **0.7%** | 0.7% | 1.2% | 1.9% |
  | WER, 20 eval clips (308 words) | **9.4%** | 9.4% | 10.4% | 12.7% |
  | WER, 8 long clips (514 words) | 0% | 0% | 0% | 0.2% |
  | Meeting (272 s, `eval/bench`), WER / × real time | **1.9%** / 20× | – | 2.4% / 22× | 2.2% / 22× |

  The eval clips' errors are mostly the same in both engines (fillers,
  the self-correction and the spoken list, which clean-up removes);
  Parakeet's extra ones on short clips were single words ("poll" for
  "pull", "merch" for "merge"). Live captions work unchanged: same text as
  a single pass on 6 of 8 long clips for both engines (the others differ
  only in commas), passes while speaking 251 ms median. The meeting is
  `meeting_script.txt` read by the two SAPI voices; turbo made 50
  segments, Parakeet v2 75, none over 15 s.
- **Decision: Whisper stays the default.** With a graphics card, Parakeet
  is no faster for short dictations (30 ms quicker under 4 s, 0.1–0.7 s
  slower on longer ones, live captions hiding most of that), a little less
  accurate, and switching would download 660 MB for everyone. It wins
  where there's no usable GPU: Whisper turbo on the CPU takes over 7 s
  for any dictation (the full 30 s encoder window), Parakeet 0.2–0.4 s, at
  the same accuracy. So it's offered for dictation (Settings → Models →
  Speech recognition for dictation), and suggested there for computers
  without a graphics card. Not measured: macOS (Parakeet on Apple Silicon's
  CPU, against Whisper on Metal), real voices, v3 in other languages, a PC
  with no GPU at all. Worth deciding with those numbers: defaulting
  dictation to Parakeet when no GPU is found.

## AI assistants (MCP)

Quill lets an AI assistant (Claude Code, any MCP client) read the meeting
library, so it can answer questions from meeting notes. What it sees is
decided in `quill_core::assistants`. `quill-mcp` maps that onto MCP tools
with the official Rust SDK, `rmcp`, and serves them two ways: Streamable
HTTP on localhost, run by the app, and stdio, for `quill-cli mcp`. Each host
gives it the library, the search model and the setting through
`quill_mcp::Context`, so the app shares its own.

- **A localhost URL, served by the app.** 0.7.0 shipped stdio only, through
  `quill-cli mcp`. The installers don't include the CLI, so nobody but
  developers could use it, and even they had to find the binary's path. Now
  the app serves `http://127.0.0.1:<port>/mcp` while the setting is on, and
  Settings shows the address, the token and the `claude mcp add` command.
  It starts and stops with the switch, with no restart. A restart was
  considered, to make turning it on feel deliberate, but it would cut off a
  recording or dictation in progress; a confirmation does that job instead.
- **Claude Desktop can't use the URL directly.** Its custom connectors are
  reached from Anthropic's cloud, not from the user's computer, and its
  config file takes only stdio servers. The docs point to the `mcp-remote`
  bridge. Starting the app's own binary as a stdio server (`quill-app mcp`,
  at a fixed path in the bundle) would serve Desktop without Node, if that
  proves to be needed.
- **Securing a localhost port.** Anything on the computer can reach it, web
  pages included, so:
  - It binds IPv4 loopback only.
  - Every request needs a bearer token: 256 random bits in the keychain
    (`assistant-token`, read once per launch), compared in constant time.
    Settings can renew it; the running server picks up the new one without
    restarting.
  - rmcp rejects any `Origin` (only browsers send one) and any `Host` that
    isn't a loopback name, which blocks DNS rebinding. Only `/mcp` is
    served.
  - It's stateless with JSON responses (`NeverSessionManager`): no sessions
    to keep, expire or hijack.
  - It's served with `hyper` directly rather than axum. hyper was already in
    the tree through reqwest, and one route needs no router.
- **Off unless the user turns it on, in the app.** `assistant_access` is
  switched in Settings → AI assistants, never by the CLI. The app keeps settings
  in memory and writes the whole file when anything changes, so a flag set
  from the CLI would be undone by the app's next save. Each request
  re-checks the setting as well as the server stopping, so nothing is
  served after it's off.
- **Their own Settings tab** (November 2026). The switches started under
  Settings → Meetings, but grew to four switches, the address, token and
  port: buried at the bottom of Meetings. Now Settings → AI assistants:
  Access, What they can change, Connecting; only Access shows until it's
  on. Messages that point assistants to a setting name the new place.
- **Read-only, meetings only.** Tools: `search`, `list_meetings`,
  `get_meeting`, `action_items`, `daily_summary`. Dictations are left out,
  even from search (`assistants::search` drops them from
  `search_everything`'s results): they're often private messages typed into
  other apps, not meeting content. Writes, such as ticking off an action
  item, would need consent of their own.
- **Notes first, transcripts in pages.** `get_meeting` returns the notes
  and a line count. The transcript comes only when asked for, 300 lines at
  a time (about 10k tokens), with where the next page starts. An hour's
  transcript is 30–40k tokens, and the notes answer most questions.
  Results are Markdown or JSON text rather than MCP structured content:
  the library's types don't derive JSON Schema, and models read text well.
- **Search by meaning, if it's ready.** In the app, assistants' searches
  use the app's search model (`semantic::embedder`), loaded and unloaded as
  for its own search. The CLI loads one on its first search. Neither
  downloads the model or indexes.
- **Sharing the database (CLI).** rusqlite sets a 5 s busy timeout on every
  connection, and Quill's queries are short, so `quill-cli mcp` and the app
  share `quill.sqlite` in its rollback-journal mode without WAL.
- **Logs.** The tool name, time taken and whether it worked are logged, as
  is a request turned away for its token. What was asked or returned never
  is.
- **Narrowing action items (#56).** `action_items` returned every open
  item, 55 KB for one user's 122, most of which an assistant didn't need.
  It now takes `meeting_id`, `since`/`until` (the local day the meeting
  was on), `mine`, `owner` (part of the name, ignoring case) and `limit`
  (newest meeting first). Without them it returns what it always did. No
  cursor: with a limit and days to narrow by, a library's items fit.
- **Times and syncing (#57).** `list_meetings` gave local
  `YYYY-MM-DD HH:MM` and `search` UTC RFC 3339. Rather than change either,
  `list_meetings` adds `started_at` (RFC 3339 with the local offset, which
  carries the local day and the moment), `notes_updated_at` and
  `notes_version` (how many times the notes were written), and takes
  `updated_since`, so a consumer can fetch only meetings recorded or
  summarized again since its last sync. `get_meeting` says the same in its
  header. `action_items` keeps `meeting_started_at`, already RFC 3339.
- **Vocabulary (#54).** Assistants can read the vocabulary (`vocabulary`)
  and, with a second setting on (off by default), add terms and take them
  out (`add_vocabulary`, `remove_vocabulary`): an agent that reads the notes
  sees which names keep coming out wrong. It's the only thing they can
  change. Terms go into the notes prompt, so each must be one line of at
  most 6 words and 60 characters, and the list stops at 500. Changes go
  only through the app, which saves its in-memory settings and tells an
  open Settings page (`vocabulary` event) so its next autosave doesn't put
  the old list back. `quill-cli mcp` only reads: the app never reloads
  `settings.toml`, so a change the CLI saved would be lost the next time
  the app saved its settings.
- **Ticking action items (#59).** A to-do list kept elsewhere never told
  Quill what was done, so items stayed open forever. `complete_action_item`
  and `reopen_action_item` set `done_at` by id, behind their own setting
  (off by default). Unlike the vocabulary, `quill-cli mcp` may do this too:
  items live in SQLite, which both share safely, not in the app's
  in-memory settings. The app emits `action-items-changed` so its lists
  reload; a tick from the CLI shows the next time they load.
- **Naming speakers (rename_speaker).** An assistant reading a transcript
  often knows who "Speaker 3" is ("over to you, Dana" and Dana answers),
  but couldn't say so, and the notes and transcript disagreed. Behind its
  own setting (off by default), `rename_speaker` renames a label in one
  meeting, merging into a name already there; `speakers` lists who speaks
  and how each was named. Its names are suggestions, kept in
  `suggested_speakers` by label rather than in `meeting_voices`, since
  many speakers (older meetings, people who said little) have no voice
  row. The Transcript tab shows them with a ✓ as it does voice matches,
  and confirming teaches Quill the voice; an assistant's name never does,
  so a wrong guess can't spread to later meetings. It can't rename "Me",
  "Others" or anyone the user named, so it can't undo what the user said;
  merging into someone the user named keeps their name as given. A label
  goes into the notes prompt on every line the person said, so names are
  held to letters, spaces, hyphens, apostrophes and periods (a code
  scanning review pointed out that the vocabulary's one-line limit still
  let through colons, brackets and markdown that could fake a transcript
  line). The
  notes aren't rewritten: summarizing again spends the user's model
  credit, so that stays the user's call, and the app flags the notes as
  older than the names.
