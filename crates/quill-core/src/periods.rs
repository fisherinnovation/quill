//! Years, halves, quarters and months in meeting notes, checked against the
//! meeting's date (#111).
//!
//! Told "H1 next year" in a November meeting, a model can still write this
//! year's H1, which had ended by then. [`in_the_future`] moves such a period
//! on a year when the transcript line the note cites says it of the future
//! ("next year", or "we'll … in Q1"). It leaves the period alone when the
//! speaker said the year, spoke of the past, or the note cites no line.

use std::ops::Range;

use jiff::ToSpan;
use jiff::civil::Date;
use quill_stt::Segment;

/// Which part of a year a period covers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Year,
    Half(i8),
    Quarter(i8),
    Month(i8),
}

impl Part {
    /// The period's last day in `year`.
    fn end(self, year: i16) -> Option<Date> {
        let month = match self {
            Part::Year => 12,
            Part::Half(n) => 6 * n,
            Part::Quarter(n) => 3 * n,
            Part::Month(m) => m,
        };
        Some(Date::new(year, month, 1).ok()?.last_of_month())
    }
}

/// A period named in a line of notes ("H1 2026"): what it covers, its year,
/// and where the phrase and the year's digits are.
#[derive(Debug)]
struct Mention {
    part: Part,
    year: i16,
    phrase: Range<usize>,
    digits: Range<usize>,
}

/// `notes` with each period that a cited line speaks of as still to come,
/// but that had ended by the meeting's date `on`, moved on a year ("H1 2026"
/// to "H1 2027" in a November 2026 meeting), and a bare year that the cited
/// line calls "next year" made the next year. A half, quarter or month moved
/// this way moves in lines that cite nothing too (the TL;DR and the title),
/// which can't be checked themselves. Returns how many periods were moved.
///
/// Only a period that ended within the year before the meeting moves: one
/// longer ago is more likely meant. `turns` are the transcript turns the
/// notes were written from, whose `[mm:ss]` the notes cite.
pub fn in_the_future(notes: &str, on: Date, turns: &[Segment]) -> (String, usize) {
    let mut lines: Vec<String> = notes.split_inclusive('\n').map(String::from).collect();
    let mut moved = 0;
    // Phrases moved on in lines that cite the transcript, to move in the
    // lines that don't.
    let mut fixed: Vec<(String, String)> = Vec::new();
    for line in &mut lines {
        let stamps = stamps(line);
        if stamps.is_empty() {
            continue;
        }
        let said: Vec<&str> = turns
            .iter()
            .filter(|t| stamps.contains(&(t.start_ms / 1000)))
            .map(|t| t.text.as_str())
            .collect();
        let said = said.join(" ").to_lowercase();
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        for m in mentions(line) {
            let Some(end) = m.part.end(m.year) else {
                continue;
            };
            let ended_lately = end < on && end.checked_add(1.year()).is_ok_and(|e| e >= on);
            let this_year = m.part == Part::Year && m.year == on.year();
            if !(ended_lately || this_year) || said_year(&said, m.year) {
                continue;
            }
            if this_year && has_words(&said, &["this", "year"]) {
                continue;
            }
            if !said_of_the_future(&said, m.part) {
                continue;
            }
            let next = (m.year + 1).to_string();
            let old = line[m.phrase.clone()].to_string();
            let new = format!("{}{next}", &line[m.phrase.start..m.digits.start],);
            if m.part == Part::Year && line.contains(&next) {
                // Already names next year; the bare year must be something else.
                continue;
            }
            changes.push((m.digits, next));
            // A bare year elsewhere may be meant: only periods carry over.
            if m.part != Part::Year && !fixed.iter().any(|(o, _)| *o == old) {
                fixed.push((old, new));
            }
        }
        // Last first, so earlier ranges stay put.
        for (range, year) in changes.into_iter().rev() {
            line.replace_range(range, &year);
            moved += 1;
        }
    }
    for line in lines.iter_mut().filter(|l| stamps(l).is_empty()) {
        for (old, new) in &fixed {
            let at: Vec<usize> = mentions(line)
                .into_iter()
                .filter(|m| line[m.phrase.clone()] == *old)
                .map(|m| m.phrase.start)
                .collect();
            for start in at.into_iter().rev() {
                line.replace_range(start..start + old.len(), new);
                moved += 1;
            }
        }
    }
    (lines.concat(), moved)
}

/// The seconds of every `[mm:ss]` or `[h:mm:ss]` in `line`, including each
/// end of a range ("[01:02–01:30]") or list ("[01:02, 03:04]").
fn stamps(line: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']') else {
            break;
        };
        let inside = &rest[open + 1..open + close];
        for piece in inside.split(|c: char| !(c.is_ascii_digit() || c == ':')) {
            let parts: Vec<&str> = piece.split(':').collect();
            if parts.len() < 2 || parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
                continue;
            }
            let secs = parts
                .iter()
                .try_fold(0u64, |acc, p| p.parse::<u64>().ok().map(|n| acc * 60 + n));
            out.extend(secs);
        }
        rest = &rest[open + close + 1..];
    }
    out
}

/// The words of `text`, with their byte ranges: runs of letters and digits,
/// with an apostrophe inside a word kept ("we'll").
fn words(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next_alnum = chars.peek().is_some_and(|&(_, n)| n.is_alphanumeric());
        let inside = c.is_alphanumeric() || (start.is_some() && is_apostrophe(c) && next_alnum);
        match (inside, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push(s..i);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push(s..text.len());
    }
    out
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

/// The periods named in a line of notes: a year (2000–2099), alone or after
/// a half ("H1 2026", "first half of 2026"), a quarter ("Q1 2026") or a
/// month ("January 2026", "January 15, 2026"). Fiscal years ("FY 2026") are
/// left out: when they start isn't known.
fn mentions(line: &str) -> Vec<Mention> {
    let spans = words(line);
    let word = |i: usize| &line[spans[i].clone()];
    let mut out = Vec::new();
    for k in 0..spans.len() {
        let Some(year) = as_year(word(k)) else {
            continue;
        };
        // A date written out ("2026-11-18") isn't a period.
        let after = &line[spans[k].end..];
        if after.starts_with('-') && after[1..].starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let lower = |i: usize| word(i).to_lowercase();
        let named = |i: usize| -> Option<Part> {
            let w = word(i);
            half(&w.to_lowercase())
                .map(Part::Half)
                .or_else(|| quarter(&w.to_lowercase()).map(Part::Quarter))
                .or_else(|| {
                    // A month in notes is capitalized ("May", not "may").
                    w.starts_with(char::is_uppercase)
                        .then(|| month(&w.to_lowercase()))
                        .flatten()
                        .map(Part::Month)
                })
        };
        let (part, from) = match k.checked_sub(1) {
            None => (Part::Year, k),
            Some(p) if lower(p) == "fy" => continue,
            Some(p) => {
                if let Some(part) = named(p) {
                    (part, p)
                } else if is_day(&lower(p)) && p > 0 && matches!(named(p - 1), Some(Part::Month(_)))
                {
                    (named(p - 1).unwrap_or(Part::Year), p - 1)
                } else if lower(p) == "of" && p > 0 {
                    let q = p - 1;
                    match (named(q), lower(q).as_str()) {
                        (Some(part), _) => (part, q),
                        (None, "half" | "quarter") if q > 0 => {
                            match (lower(q - 1).as_str(), lower(q).as_str()) {
                                (o, "half") if ordinal(o).is_some_and(|n| n <= 2) => {
                                    (Part::Half(ordinal(o).unwrap_or(1)), q - 1)
                                }
                                (o, "quarter") if ordinal(o).is_some() => {
                                    (Part::Quarter(ordinal(o).unwrap_or(1)), q - 1)
                                }
                                _ => (Part::Year, k),
                            }
                        }
                        _ => (Part::Year, k),
                    }
                } else {
                    (Part::Year, k)
                }
            }
        };
        out.push(Mention {
            part,
            year,
            phrase: spans[from].start..spans[k].end,
            digits: spans[k].clone(),
        });
    }
    out
}

fn as_year(word: &str) -> Option<i16> {
    let year: i16 = word.parse().ok().filter(|_| word.len() == 4)?;
    (2000..2100).contains(&year).then_some(year)
}

fn half(word: &str) -> Option<i8> {
    match word {
        "h1" | "1h" => Some(1),
        "h2" | "2h" => Some(2),
        _ => None,
    }
}

fn quarter(word: &str) -> Option<i8> {
    match word {
        "q1" | "1q" => Some(1),
        "q2" | "2q" => Some(2),
        "q3" | "3q" => Some(3),
        "q4" | "4q" => Some(4),
        _ => None,
    }
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// A month's number from its name or its usual short form ("Sept").
fn month(word: &str) -> Option<i8> {
    let short =
        |m: &str| word.len() >= 3 && m.starts_with(word) && (word.len() == 3 || word == "sept");
    MONTHS
        .iter()
        .position(|m| *m == word || short(m))
        .map(|i| i as i8 + 1)
}

fn ordinal(word: &str) -> Option<i8> {
    match word {
        "first" | "1st" | "one" => Some(1),
        "second" | "2nd" | "two" => Some(2),
        "third" | "3rd" | "three" => Some(3),
        "fourth" | "4th" | "four" => Some(4),
        _ => None,
    }
}

/// A day of the month: "15", "15th".
fn is_day(word: &str) -> bool {
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &word[digits.len()..];
    matches!(suffix, "" | "st" | "nd" | "rd" | "th")
        && digits.parse::<u8>().is_ok_and(|d| (1..=31).contains(&d))
}

/// Whether the speaker said `year` themselves: "2026", "'26".
fn said_year(said: &str, year: i16) -> bool {
    let short = format!("{:02}", year % 100);
    said.contains(&year.to_string())
        || said.contains(&format!("'{short}"))
        || said.contains(&format!("\u{2019}{short}"))
}

/// Whether `said` has `phrase` as consecutive whole words.
fn has_words(said: &str, phrase: &[&str]) -> bool {
    let w: Vec<&str> = words(said).into_iter().map(|r| &said[r]).collect();
    w.windows(phrase.len()).any(|win| win == phrase)
}

/// Words that put a clause in the future.
const FUTURE: &[&str] = &[
    "will",
    "gonna",
    "plan",
    "plans",
    "planning",
    "aim",
    "aiming",
    "target",
    "targeting",
    "hope",
    "hoping",
    "expect",
    "expecting",
    "upcoming",
    "coming",
    "should",
];

/// Words that put a clause in the past.
const PAST: &[&str] = &["was", "were", "did", "had", "ago", "already"];

/// Words that put a period in time ("in Q1", "by January").
const WHEN: &[&str] = &[
    "in",
    "by",
    "for",
    "until",
    "till",
    "before",
    "from",
    "starting",
    "through",
    "during",
    "early",
    "mid",
    "late",
    "end",
    "start",
    "beginning",
];

/// Whether a speaker, in `said` (lowercase), speaks of `part` as still to
/// come: "H1 next year", "next year", "next quarter", or the period after
/// "in", "by" and the like in a clause in the future tense ("we'll hire in
/// Q1") with nothing in it of the past. A year is only "next year".
fn said_of_the_future(said: &str, part: Part) -> bool {
    // Clauses: "we shipped in Q1 and we'll grow" is two.
    let clauses = said
        .split(['.', '!', '?', ';'])
        .flat_map(|s| s.split(" and ").flat_map(|s| s.split(" but ")));
    for clause in clauses {
        let w: Vec<&str> = words(clause).into_iter().map(|r| &clause[r]).collect();
        let future = w
            .iter()
            .any(|x| FUTURE.contains(x) || x.ends_with("'ll") || x.ends_with("\u{2019}ll"))
            || has_words(clause, &["going", "to"]);
        let past = w.iter().any(|x| PAST.contains(x));
        for at in said_at(&w, part) {
            let before = &w[..at.start];
            let after = &w[at.end..];
            let next = after.starts_with(&["next", "year"]) || before.last() == Some(&"next");
            if part == Part::Year {
                // `said_at` finds "next year" itself.
                return true;
            }
            if next || after.starts_with(&["next", "quarter"]) {
                return true;
            }
            let this_or_last = before.last().is_some_and(|b| ["this", "last"].contains(b))
                || after.starts_with(&["this", "year"])
                || after.starts_with(&["last", "year"]);
            let placed = before.iter().rev().take(2).any(|b| WHEN.contains(b));
            if !this_or_last && placed && future && !past {
                return true;
            }
        }
    }
    false
}

/// Where `part` is said among the words `w`: "q1", "q one", "first quarter",
/// "h1", "first half", a month's name; for a year, "next year".
fn said_at(w: &[&str], part: Part) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for i in 0..w.len() {
        let pair = w.get(i + 1).copied();
        let found = match part {
            Part::Year => (w[i] == "next" && pair == Some("year")).then_some(2),
            Part::Quarter(n) => {
                if quarter(w[i]) == Some(n) {
                    Some(1)
                } else if (w[i] == "q" && pair.and_then(ordinal_or_digit) == Some(n))
                    || (ordinal(w[i]) == Some(n) && pair == Some("quarter"))
                {
                    Some(2)
                } else {
                    None
                }
            }
            Part::Half(n) => {
                if half(w[i]) == Some(n) {
                    Some(1)
                } else if (w[i] == "h" && pair.and_then(ordinal_or_digit) == Some(n))
                    || (ordinal(w[i]) == Some(n) && pair == Some("half"))
                {
                    Some(2)
                } else {
                    None
                }
            }
            Part::Month(m) => (month(w[i]) == Some(m)).then_some(1),
        };
        if let Some(len) = found {
            out.push(i..i + len);
        }
    }
    out
}

fn ordinal_or_digit(word: &str) -> Option<i8> {
    ordinal(word).or_else(|| word.parse().ok().filter(|n| (1..=4).contains(n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(secs: u64, text: &str) -> Segment {
        Segment {
            start_ms: secs * 1000,
            end_ms: secs * 1000 + 4_000,
            text: text.into(),
            speaker: Some("Speaker 1".into()),
            words: Vec::new(),
        }
    }

    fn november() -> Date {
        jiff::civil::date(2026, 11, 18)
    }

    #[test]
    fn next_year_in_a_november_call_is_the_following_year() {
        let turns = [
            turn(5, "We'll hire two engineers in H1 next year."),
            turn(20, "We're going to launch in Q1."),
            turn(40, "The budget is frozen until next year."),
            turn(60, "And we'll pick a vendor by January."),
        ];
        let notes = "# Planning — 2026-11-18\n\n## TL;DR\n- Two hires in H1 2026; launch in Q1 2026\n\n## Decisions\n- Hire two engineers in H1 2026. [00:05]\n- Launch in Q1 2026. [00:20]\n- Budget frozen until 2026. [00:40]\n- Pick a vendor by January 2026 [01:00]\n";
        let (fixed, moved) = in_the_future(notes, november(), &turns);
        assert_eq!(
            fixed,
            "# Planning — 2026-11-18\n\n## TL;DR\n- Two hires in H1 2027; launch in Q1 2027\n\n## Decisions\n- Hire two engineers in H1 2027. [00:05]\n- Launch in Q1 2027. [00:20]\n- Budget frozen until 2027. [00:40]\n- Pick a vendor by January 2027 [01:00]\n"
        );
        assert_eq!(moved, 6);
    }

    #[test]
    fn spoken_forms_of_a_period_count() {
        let turns = [
            turn(5, "we'll do it in the first half next year"),
            turn(9, "Planning to ship in q one."),
            turn(12, "it should land early in the second quarter"),
        ];
        let notes = "- In the first half of 2026 [00:05]\n- Ship in Q1 2026 [00:09]\n- Lands in Q2 2026 [00:12]\n";
        let (fixed, _) = in_the_future(notes, november(), &turns);
        assert_eq!(
            fixed,
            "- In the first half of 2027 [00:05]\n- Ship in Q1 2027 [00:09]\n- Lands in Q2 2027 [00:12]\n"
        );
    }

    #[test]
    fn past_periods_and_years_said_are_left_alone() {
        let turns = [
            turn(5, "We shipped it in Q1, and it went well."),
            turn(10, "We'll go over the Q3 numbers on Friday."),
            turn(15, "We'll revisit what happened in H1 2026."),
            turn(20, "Q2 was rough. We'll do better."),
            turn(
                25,
                "Last year we said next year, and here we are this year.",
            ),
            turn(30, "In Q1 we'll launch."),
        ];
        let notes = "- Shipped in Q1 2026 [00:05]\n- Review Q3 2026 numbers [00:10]\n- Revisit H1 2026 [00:15]\n- Q2 2026 was rough [00:20]\n- Plans for 2026 [00:25]\n- Launch in Q1 2025 [00:30]\n- Hire in H1 2026\n";
        let (fixed, moved) = in_the_future(notes, november(), &turns);
        // Q1 2025 ended over a year before the meeting; the last line
        // cites nothing and nothing cited moved H1 2026.
        assert_eq!(fixed, notes);
        assert_eq!(moved, 0);
    }

    #[test]
    fn periods_still_to_come_are_left_alone() {
        let turns = [turn(5, "We'll launch in Q1.")];
        let notes = "- Launch in Q1 2026 [00:05]\n";
        let march = jiff::civil::date(2026, 3, 2);
        assert_eq!(in_the_future(notes, march, &turns).0, notes);
    }

    #[test]
    fn mentions_find_halves_quarters_months_and_years() {
        let line = "Hire in H1 2026, Q3 of 2025, January 15, 2027, May 2026, 2028, FY 2026";
        let found: Vec<(Part, i16, &str)> = mentions(line)
            .into_iter()
            .map(|m| (m.part, m.year, &line[m.phrase]))
            .collect();
        assert_eq!(
            found,
            [
                (Part::Half(1), 2026, "H1 2026"),
                (Part::Quarter(3), 2025, "Q3 of 2025"),
                (Part::Month(1), 2027, "January 15, 2027"),
                (Part::Month(5), 2026, "May 2026"),
                (Part::Year, 2028, "2028"),
            ]
        );
    }

    #[test]
    fn stamps_read_ranges_and_lists() {
        assert_eq!(stamps("- a [01:02] b [1:00:05]"), [62, 3605]);
        assert_eq!(stamps("- a [01:02–01:30, 02:00]"), [62, 90, 120]);
        assert!(stamps("- [link](x) [no]").is_empty());
    }
}
