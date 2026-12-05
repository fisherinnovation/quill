//! Versioned prompt templates.
//!
//! Templates live as Markdown in the repo's `prompts/` directory and are
//! compiled into the binary with `include_str!`, so a build always carries
//! exactly the prompts it was tested with. Placeholders are `{{name}}`; single
//! braces like `{topic}` are instructions to the model and left alone.
//!
//! To change a prompt, copy the directory to the next version
//! (`summary-v3/`), edit it, add it to [`SUMMARY_VERSIONS`] and point
//! [`SUMMARY`] at it, so summaries made
//! with the old version stay attributable and comparable in evals.

/// One version of the summary prompts.
#[derive(Debug, Clone, Copy)]
pub struct SummaryPrompts {
    /// Recorded with every summary, e.g. `summary-v1`.
    pub version: &'static str,
    pub system: &'static str,
    /// Whole transcript in one request. Vars: date, duration, transcript.
    pub single: &'static str,
    /// One part of a long transcript. Vars: part, parts, range, transcript.
    pub chunk: &'static str,
    /// Combine part notes. Vars: date, duration, parts, notes.
    pub reduce: &'static str,
    /// Whether `single`, `chunk` and `reduce` also take `vocabulary`: the
    /// user's names and terms, as a paragraph ending in a blank line, or
    /// empty. From v4.
    pub vocabulary: bool,
    /// Whether `single` and `chunk` answers end with a `<speakers>` block
    /// naming numbered speakers, for Quill to suggest (not part of the
    /// notes). From v6.
    pub speaker_names: bool,
    /// Whether the transcript labels the recorder "You" (not "Me"), and
    /// `single`, `chunk` and `reduce` take `you`: how to refer to them in
    /// the notes (see [`you_note`]). From v7.
    pub you: bool,
    /// Whether `single`, `chunk` and `reduce` take `unconfirmed`: the names
    /// in the transcript that are Quill's suggestions, which the user hasn't
    /// confirmed (see [`unconfirmed_note`]). From v9.
    pub unconfirmed: bool,
    /// Whether `chunk` also takes `date`, so each part can work out "next
    /// year" or "in Q1" against the meeting's date. From v9.
    pub dated_parts: bool,
}

// `concat!(env!("CARGO_MANIFEST_DIR"), ...)` builds an absolute path at
// compile time, so the include works no matter where cargo is run from.
macro_rules! prompt {
    ($file:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../prompts/",
            $file
        ))
    };
}

pub const SUMMARY_V1: SummaryPrompts = SummaryPrompts {
    version: "summary-v1",
    system: prompt!("summary-v1/system.md"),
    single: prompt!("summary-v1/single.md"),
    chunk: prompt!("summary-v1/chunk.md"),
    reduce: prompt!("summary-v1/reduce.md"),
    vocabulary: false,
    speaker_names: false,
    you: false,
    unconfirmed: false,
    dated_parts: false,
};

/// v2: resolves "I/you/we" relative to each speaker (v1 once reversed who
/// was on the speakers vs. the mic) and calls the recorder "you" rather
/// than "Me". Templates otherwise unchanged.
pub const SUMMARY_V2: SummaryPrompts = SummaryPrompts {
    version: "summary-v2",
    system: prompt!("summary-v2/system.md"),
    single: prompt!("summary-v2/single.md"),
    chunk: prompt!("summary-v2/chunk.md"),
    reduce: prompt!("summary-v2/reduce.md"),
    vocabulary: false,
    speaker_names: false,
    you: false,
    unconfirmed: false,
    dated_parts: false,
};

/// v3: understands voice-separated speakers ("Speaker 1", …) and names the
/// user gave them, as well as "Me" / "Others". Templates otherwise unchanged.
pub const SUMMARY_V3: SummaryPrompts = SummaryPrompts {
    version: "summary-v3",
    system: prompt!("summary-v3/system.md"),
    single: prompt!("summary-v3/single.md"),
    chunk: prompt!("summary-v3/chunk.md"),
    reduce: prompt!("summary-v3/reduce.md"),
    vocabulary: false,
    speaker_names: false,
    you: false,
    unconfirmed: false,
    dated_parts: false,
};

/// v4: given the user's vocabulary (names and terms speech recognition
/// mishears), to spell them as listed. Templates otherwise unchanged.
pub const SUMMARY_V4: SummaryPrompts = SummaryPrompts {
    version: "summary-v4",
    system: prompt!("summary-v4/system.md"),
    single: prompt!("summary-v4/single.md"),
    chunk: prompt!("summary-v4/chunk.md"),
    reduce: prompt!("summary-v4/reduce.md"),
    vocabulary: true,
    speaker_names: false,
    you: false,
    unconfirmed: false,
    dated_parts: false,
};

/// v5: decisions split into decided, direction given and proposed; action
/// items marked "(suggested)" unless someone took them on; a [mm:ss]
/// timestamp on every decision, action item and flagged uncertainty; no
/// small talk; titles that say what the meeting was about.
pub const SUMMARY_V5: SummaryPrompts = SummaryPrompts {
    version: "summary-v5",
    system: prompt!("summary-v5/system.md"),
    single: prompt!("summary-v5/single.md"),
    chunk: prompt!("summary-v5/chunk.md"),
    reduce: prompt!("summary-v5/reduce.md"),
    vocabulary: true,
    speaker_names: false,
    you: false,
    unconfirmed: false,
    dated_parts: false,
};

/// v6: links a name to a numbered speaker only when they're handed the
/// floor by name and answer, or say who they are (not on a mention), and
/// lists those links after the notes in a `<speakers>` block, so the
/// transcript can show the names the notes use. Reduce is unchanged.
pub const SUMMARY_V6: SummaryPrompts = SummaryPrompts {
    version: "summary-v6",
    system: prompt!("summary-v6/system.md"),
    single: prompt!("summary-v6/single.md"),
    chunk: prompt!("summary-v6/chunk.md"),
    reduce: prompt!("summary-v6/reduce.md"),
    vocabulary: true,
    speaker_names: true,
    you: false,
    unconfirmed: false,
    dated_parts: false,
};

/// v7: the recorder is labelled "You", so the notes have no "Me" to copy
/// as a name, and called "you" or by the name the user gives. In a 1:1 the
/// other person is the one the recorder calls by name. No guessed roles,
/// and "speaker unclear" only for lines whose speaker is in doubt.
pub const SUMMARY_V7: SummaryPrompts = SummaryPrompts {
    version: "summary-v7",
    system: prompt!("summary-v7/system.md"),
    single: prompt!("summary-v7/single.md"),
    chunk: prompt!("summary-v7/chunk.md"),
    reduce: prompt!("summary-v7/reduce.md"),
    vocabulary: true,
    speaker_names: true,
    you: true,
    unconfirmed: false,
    dated_parts: false,
};

/// v8: faithful to what was said: keeps the cause a speaker stressed, one
/// concrete example per claim, tense and negation; adds no time frames;
/// never joins two speakers' words into one claim. Resolves bare names
/// against the vocabulary (listing ambiguous ones), acronyms and short
/// years. Quotes lean to the other people and keep a stated mood.
pub const SUMMARY_V8: SummaryPrompts = SummaryPrompts {
    version: "summary-v8",
    system: prompt!("summary-v8/system.md"),
    single: prompt!("summary-v8/single.md"),
    chunk: prompt!("summary-v8/chunk.md"),
    reduce: prompt!("summary-v8/reduce.md"),
    vocabulary: true,
    speaker_names: true,
    you: true,
    unconfirmed: false,
    dated_parts: false,
};

/// v9: names Quill suggested (matched by voice, or an assistant's) are used
/// in the notes, the title and as owners, from the `unconfirmed` list
/// (Quill marks them "(unconfirmed)"). People's private lives (health,
/// family, religion…) stay out, about anyone: only the business fact.
pub const SUMMARY_V9: SummaryPrompts = SummaryPrompts {
    version: "summary-v9",
    system: prompt!("summary-v9/system.md"),
    single: prompt!("summary-v9/single.md"),
    chunk: prompt!("summary-v9/chunk.md"),
    reduce: prompt!("summary-v9/reduce.md"),
    vocabulary: true,
    speaker_names: true,
    you: true,
    unconfirmed: true,
    dated_parts: true,
};

/// v10: a presenter a host hands the floor to by name is linked to their
/// label even after a brief aside from someone else, and a linked name is
/// used everywhere, owners included, never a description (#107).
pub const SUMMARY_V10: SummaryPrompts = SummaryPrompts {
    version: "summary-v10",
    system: prompt!("summary-v10/system.md"),
    single: prompt!("summary-v10/single.md"),
    chunk: prompt!("summary-v10/chunk.md"),
    reduce: prompt!("summary-v10/reduce.md"),
    vocabulary: true,
    speaker_names: true,
    you: true,
    unconfirmed: true,
    dated_parts: true,
};

/// The version used by default.
pub const SUMMARY: SummaryPrompts = SUMMARY_V10;

/// Every summary prompt version this build knows, oldest first. Add new
/// versions here (keep old ones so evals can compare against them).
pub const SUMMARY_VERSIONS: &[SummaryPrompts] = &[
    SUMMARY_V1,
    SUMMARY_V2,
    SUMMARY_V3,
    SUMMARY_V4,
    SUMMARY_V5,
    SUMMARY_V6,
    SUMMARY_V7,
    SUMMARY_V8,
    SUMMARY_V9,
    SUMMARY_V10,
];

/// The `you` value for summary prompts that take one: how the notes refer
/// to the recorder, "you" or `name`, as a paragraph ending in a blank line.
pub fn you_note(name: Option<&str>) -> String {
    match name {
        None => "In the notes, refer to the person labelled \"You\" as \"you\" \
                 (\"You proposed…\", \"**You** — send the draft\").\n\n"
            .to_string(),
        Some(name) => format!(
            "The person labelled \"You\" is {name}. In the notes, refer to them \
             as {name}, never as \"you\" (\"{name} proposed…\", \"**{name}** — \
             send the draft\").\n\n"
        ),
    }
}

/// The `unconfirmed` value for summary prompts that take one: the speaker
/// names in the transcript that Quill suggested and the user hasn't
/// confirmed, as a paragraph ending in a blank line, or empty if there are
/// none.
pub fn unconfirmed_note(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!(
        "Unconfirmed names: Quill suggested these for people on the call, and \
         the recorder hasn't confirmed them yet: {}.\n\n",
        names.join(", ")
    )
}

/// The `vocabulary` value for summary prompts that take one: the user's
/// names and terms as a paragraph, ready to sit above the transcript, or
/// empty if there are none.
pub fn vocabulary_note(terms: &[String]) -> String {
    if terms.is_empty() {
        return String::new();
    }
    format!(
        "These names and terms come up in the user's meetings. Speech \
         recognition often mishears them, so when the transcript means one of \
         them, spell it exactly as listed: {}.\n\n",
        terms.join(", ")
    )
}

/// Looks up a summary prompt version by name, e.g. `summary-v1`.
pub fn find_summary(version: &str) -> Option<&'static SummaryPrompts> {
    SUMMARY_VERSIONS.iter().find(|p| p.version == version)
}

/// Prompts for the LLM judge that scores summaries in evals.
#[derive(Debug, Clone, Copy)]
pub struct JudgePrompts {
    pub version: &'static str,
    pub system: &'static str,
    /// Vars: labels, transcript, candidates.
    pub user: &'static str,
}

pub const JUDGE: JudgePrompts = JudgePrompts {
    version: "judge-v1",
    system: prompt!("judge-v1/system.md"),
    user: prompt!("judge-v1/user.md"),
};

/// Prompts that clean up dictated text before it's typed.
#[derive(Debug, Clone, Copy)]
pub struct DictationPrompts {
    pub version: &'static str,
    /// Vars: vocabulary, destination (where the text is going and how it
    /// should read there; may be empty), and from v3 about (what the user
    /// wrote about themselves; may be empty).
    pub system: &'static str,
    /// Vars: transcript.
    pub user: &'static str,
}

/// v2: adds the destination app and its style (v1, in prompts/dictation-v1,
/// had no destination).
pub const DICTATION_V2: DictationPrompts = DictationPrompts {
    version: "dictation-v2",
    system: prompt!("dictation-v2/system.md"),
    user: prompt!("dictation-v2/user.md"),
};

/// v3: adds what the user wrote about themselves (Dictation → About you):
/// role, names, spelling preferences. Otherwise unchanged.
pub const DICTATION: DictationPrompts = DictationPrompts {
    version: "dictation-v3",
    system: prompt!("dictation-v3/system.md"),
    user: prompt!("dictation-v3/user.md"),
};

/// Prompts that keep live notes during a meeting (quill_core::live_meeting).
#[derive(Debug, Clone, Copy)]
pub struct LivePrompts {
    pub version: &'static str,
    pub system: &'static str,
    /// Vars: minutes, notes (JSON), dismissed (item ids), transcript.
    pub user: &'static str,
}

pub const LIVE: LivePrompts = LivePrompts {
    version: "live-v1",
    system: prompt!("live-v1/system.md"),
    user: prompt!("live-v1/user.md"),
};

/// Prompts that summarize a day of meetings from their notes
/// (quill_core::daily).
#[derive(Debug, Clone, Copy)]
pub struct DailyPrompts {
    /// Recorded with every daily summary, e.g. `daily-v1`.
    pub version: &'static str,
    pub system: &'static str,
    /// Vars: count, date, meetings (each meeting's heading and notes).
    pub user: &'static str,
}

pub const DAILY: DailyPrompts = DailyPrompts {
    version: "daily-v1",
    system: prompt!("daily-v1/system.md"),
    user: prompt!("daily-v1/user.md"),
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RenderError {
    #[error("template uses {{{{{0}}}}} but no value was given")]
    Missing(String),
    #[error("value given for {{{{{0}}}}} but the template doesn't use it")]
    Unused(String),
}

/// Fills `{{name}}` placeholders. Strict both ways: a placeholder without a
/// value or a value without a placeholder is an error, so a typo in a
/// template or a caller can't silently send a broken prompt.
pub fn render(template: &str, vars: &[(&str, &str)]) -> Result<String, RenderError> {
    let mut out =
        String::with_capacity(template.len() + vars.iter().map(|(_, v)| v.len()).sum::<usize>());
    let mut used = vec![false; vars.len()];
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else {
            // An unmatched `{{` is just text.
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let name = after[..close].trim();
        let index = vars
            .iter()
            .position(|(k, _)| *k == name)
            .ok_or_else(|| RenderError::Missing(name.to_string()))?;
        used[index] = true;
        out.push_str(vars[index].1);
        rest = &after[close + 2..];
    }
    out.push_str(rest);

    if let Some(index) = used.iter().position(|u| !u) {
        return Err(RenderError::Unused(vars[index].0.to_string()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_placeholders_and_leaves_single_braces() {
        let out = render(
            "# {title} — {{date}}\n{{ body }}",
            &[("date", "2026-10-11"), ("body", "x")],
        );
        assert_eq!(out.unwrap(), "# {title} — 2026-10-11\nx");
    }

    #[test]
    fn values_are_not_re_expanded() {
        // A transcript that happens to contain "{{date}}" stays literal.
        let out = render("{{transcript}}", &[("transcript", "said {{date}}")]);
        assert_eq!(out.unwrap(), "said {{date}}");
    }

    #[test]
    fn rejects_missing_and_unused_values() {
        assert_eq!(render("{{a}}", &[]), Err(RenderError::Missing("a".into())));
        assert_eq!(
            render("{{a}}", &[("a", "1"), ("b", "2")]),
            Err(RenderError::Unused("b".into()))
        );
    }

    /// Every shipped template renders with exactly the variables its doc
    /// comment promises (catches template typos at test time).
    #[test]
    fn shipped_templates_render() {
        for p in SUMMARY_VERSIONS {
            check_summary_templates(p);
        }
        render(JUDGE.system, &[]).unwrap();
        render(
            JUDGE.user,
            &[("labels", "A, B"), ("transcript", "t"), ("candidates", "c")],
        )
        .unwrap();
        render(
            DICTATION.system,
            &[
                ("vocabulary", "Quill"),
                ("destination", "It's going into Slack."),
                ("about", "I build Quill."),
            ],
        )
        .unwrap();
        render(DICTATION.user, &[("transcript", "t")]).unwrap();
        render(DAILY.system, &[]).unwrap();
        render(
            DAILY.user,
            &[("count", "2"), ("date", "2026-10-26"), ("meetings", "m")],
        )
        .unwrap();
    }

    /// Golden file for the daily summary prompt; regenerate like the others.
    #[test]
    fn daily_prompt_golden() {
        let rendered = render(
            DAILY.user,
            &[
                ("count", "2"),
                ("date", "Monday, 2026-10-26"),
                (
                    "meetings",
                    "### Product sync (09:30, 31 min)\n\n#### TL;DR\nShip Friday.\n\n\
                     ### 1:1 with Priya (14:00, 24 min)\n\n#### TL;DR\nFriday still holds.",
                ),
            ],
        )
        .unwrap();
        let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/{}-user.md", DAILY.version));
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&golden, &rendered).unwrap();
        }
        assert_eq!(rendered, std::fs::read_to_string(&golden).unwrap());
    }

    fn check_summary_templates(p: &SummaryPrompts) {
        // `vocabulary` and `you` too, for the versions that take them.
        let with = |vars: &[(&'static str, &'static str)]| {
            let mut vars = vars.to_vec();
            if p.vocabulary {
                vars.push(("vocabulary", "v"));
            }
            if p.you {
                vars.push(("you", "y"));
            }
            if p.unconfirmed {
                vars.push(("unconfirmed", "u"));
            }
            vars
        };
        let mut part = with(&[
            ("part", "1"),
            ("parts", "2"),
            ("range", "00:00–30:00"),
            ("transcript", "t"),
        ]);
        if p.dated_parts {
            part.push(("date", "d"));
        }
        render(p.system, &[]).unwrap();
        render(
            p.single,
            &with(&[("date", "d"), ("duration", "1 min"), ("transcript", "t")]),
        )
        .unwrap();
        render(p.chunk, &part).unwrap();
        render(
            p.reduce,
            &with(&[
                ("date", "d"),
                ("duration", "2 h"),
                ("parts", "2"),
                ("notes", "n"),
            ]),
        )
        .unwrap();
    }

    #[test]
    fn vocabulary_note_lists_terms_or_is_empty() {
        assert_eq!(vocabulary_note(&[]), "");
        let note = vocabulary_note(&["Prall".into(), "Shrivastava".into()]);
        assert!(note.ends_with(": Prall, Shrivastava.\n\n"), "{note}");
    }

    #[test]
    fn unconfirmed_note_lists_names_or_is_empty() {
        assert_eq!(unconfirmed_note(&[]), "");
        let note = unconfirmed_note(&["Jordan Ellis".into(), "Dana".into()]);
        assert!(note.ends_with(": Jordan Ellis, Dana.\n\n"), "{note}");
    }

    #[test]
    fn you_note_says_you_or_the_name() {
        assert!(you_note(None).contains("as \"you\""));
        let named = you_note(Some("Sam Lee"));
        assert!(named.contains("is Sam Lee") && named.contains("**Sam Lee**"));
        assert!(named.ends_with("\n\n"));
    }

    /// Golden file for the live-notes prompt; regenerate like the others.
    #[test]
    fn live_prompt_golden() {
        let rendered = render(
            LIVE.user,
            &[
                ("minutes", "12"),
                (
                    "notes",
                    r#"{"gist": "Planning the launch.", "items": [{"id": "a1", "kind": "ask", "text": "Ask who owns the rollout plan", "who": null, "done": false}]}"#,
                ),
                ("dismissed", "f2"),
                (
                    "transcript",
                    "[11:02] Me: Priya, can you take the rollout plan?\n[11:05] Others: Sure, by Wednesday.",
                ),
            ],
        )
        .unwrap();
        let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/{}-user.md", LIVE.version));
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&golden, &rendered).unwrap();
        }
        assert_eq!(rendered, std::fs::read_to_string(&golden).unwrap());
    }

    /// Golden file: the fully rendered single-pass prompt for a tiny
    /// transcript. If a template change is intended, regenerate with
    /// `UPDATE_GOLDEN=1 cargo test -p quill-llm`, then review the diff.
    #[test]
    fn single_prompt_golden() {
        let vocabulary = vocabulary_note(&["Quill".into(), "OpenRouter".into()]);
        let you = you_note(Some("Sam"));
        let unconfirmed = unconfirmed_note(&["Jordan Ellis".into()]);
        let rendered = render(
            SUMMARY.single,
            &[
                ("date", "2026-10-11"),
                ("duration", "2 min"),
                (
                    "transcript",
                    "[00:00] You: Shall we ship Friday?\n[00:04] Jordan Ellis: Yes, Friday works.",
                ),
                ("vocabulary", &vocabulary),
                ("you", &you),
                ("unconfirmed", &unconfirmed),
            ],
        )
        .unwrap();
        let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/{}-single.md", SUMMARY.version));
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
            std::fs::write(&golden, &rendered).unwrap();
        }
        assert_eq!(rendered, std::fs::read_to_string(&golden).unwrap());
    }
}
