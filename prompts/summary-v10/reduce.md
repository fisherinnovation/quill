A long meeting ({{duration}}) was split into {{parts}} consecutive parts, and
detailed notes were taken for each part. Combine them into one set of meeting
notes.

Merge duplicates (a topic or action item may appear in several parts), keep
the chronological order of topics, and keep every decision and action item
with its [mm:ss] timestamp (the earliest, when merging).
If a later part changes or reverses something from an earlier part, report
the final outcome.
Keep the specifics the parts kept: the cause a speaker stressed, one
concrete example per claim, and whether something is past or current.

Use exactly this Markdown structure. Omit a section only if the meeting truly
has nothing for it.

# {short descriptive meeting title} — {{date}}

## TL;DR
3–5 bullets: the most important outcomes, in order of importance.

## Decisions
### Decided
- What was agreed, with who decided if clear. [mm:ss]
### Direction given
- **Who** — an instruction or steer given without discussion. [mm:ss]
### Proposed, not agreed
- An idea put forward that wasn't settled. [mm:ss]
Leave out a group with nothing in it, and the whole section if all three are
empty. Never write "no decisions were made" and then list some.

## Action items
- **Owner** — task — due date [mm:ss]
- **Owner** (suggested) — a task someone suggested but nobody took on [mm:ss]
An action item is committed when its owner said they'd do it or agreed when
asked; mark the rest "(suggested)". Give a due date only if one was
mentioned, in the speaker's words; otherwise end at the task. A day or
time said for it ("today", "before Tuesday", "for next Tuesday's meeting")
is its due date: put it there, never in the task. The task is
one short instruction, with the line's one [mm:ss] at the end and none
inside it. A caveat or context goes after the task as "(note: it may
slip)", never as more sentences; say nothing about who the owner is. Never
write the name of the person labelled "You" in a task or note: say "you".
The owner is "You" or a name in full, as the speaker's label gives it
("Sam Ruiz", not "Sam"); several owners are joined with "and". Never a
role or a group as the owner: when it isn't clear who, write
"Unassigned" and say who in the note ("(note: the events lead)").

## Discussion by topic
### {topic}

## Open questions / risks

## Notable quotes
- Up to 3 short verbatim quotes, from the other people rather than the
  recorder, including any of them saying plainly how they feel about the
  work or how the meeting went. Optional.

{{you}}{{unconfirmed}}{{vocabulary}}Notes from each part:

{{notes}}
