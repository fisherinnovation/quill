import { type CSSProperties, useEffect, useMemo, useRef, useState } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  api,
  clock,
  errorText,
  events,
  fileManager,
  minutes,
  type MeetingDetail,
  type MeetingVoice,
  type Progress,
  type RecordingState,
} from "../api";
import { conversation, type Line, talksDuring } from "../conversation";
import { useElapsed } from "./RecordButton";
import { Icon, type IconName } from "./Icon";
import { WriteUpCard } from "./WriteUp";
import { BackLink, Banner } from "./ui";
import { ActionChecklist } from "./ActionItemsView";
import { useActionItems } from "../actionItems";
import { MeetingStatsView } from "./MeetingStats";

interface Props {
  id: string;
  /** Transcript position to scroll to (from a search hit). */
  jumpTo?: number;
  /** Changes when the meeting's data may have changed; triggers a refetch. */
  version: number;
  /** Set while this meeting is being recorded. */
  recording: RecordingState | null;
  progress?: Progress;
  /** Its write-up just finished: show what came out, and reveal the notes. */
  justWritten?: boolean;
  onDismissWriteUp?: () => void;
  onChanged: () => void;
  onDeleted: () => void;
  /** Back to the Meetings page. */
  onBack: () => void;
}

/**
 * Whether a sticky element is stuck to the top of the page's scroller: the
 * meeting header is frosted only then, while something scrolls under it, so
 * at rest it shows the same wash as the rest of the page.
 */
function useStuck(ref: React.RefObject<HTMLElement | null>, ready: boolean) {
  const [stuck, setStuck] = useState(false);
  useEffect(() => {
    const el = ref.current;
    const scroller = el?.closest(".main-scroll");
    if (!el || !scroller) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      setStuck(el.getBoundingClientRect().top <= scroller.getBoundingClientRect().top + 1);
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(update);
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    update();
    return () => {
      scroller.removeEventListener("scroll", onScroll);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [ref, ready]);
  return stuck;
}

/**
 * A meeting's notes, laid out rather than printed: the TL;DR as the lede
 * under the title, then each section on its own card. Short sections
 * (decisions, action items, open questions, quotes) sit two to a row when
 * there's room; the discussion, and any section Quill doesn't know, take
 * the full width. The Action items card is a checklist, ticked here and on
 * the Action items page alike, when its items could be read; otherwise it
 * shows as written.
 */
function Notes({
  markdown,
  meetingId,
  onJump,
}: {
  markdown: string;
  meetingId: string;
  /** Shows the transcript at a moment an action item points to. */
  onJump?: (ms: number) => void;
}) {
  const items = useActionItems()?.filter((i) => i.meeting_id === meetingId) ?? [];
  const { lede, cards } = noteSections(markdown);
  return (
    <>
      {lede && (
        <div className="notes-lede">
          <Markdown remarkPlugins={[remarkGfm]}>{lede}</Markdown>
        </div>
      )}
      {cards.length > 0 && (
        <div className="notes-grid">
          {cards.map((c, i) => (
            <section key={i} className={`notes-card ${c.kind}${c.wide ? " wide" : ""}`}>
              <h2 className="notes-label">
                <Icon name={c.icon} size={14} />
                {c.label}
              </h2>
              {c.kind === "actions" && items.length > 0 ? (
                <ActionChecklist items={items} onJump={onJump} />
              ) : (
                <Markdown remarkPlugins={[remarkGfm]}>{c.body}</Markdown>
              )}
            </section>
          ))}
        </div>
      )}
    </>
  );
}

type NoteKind = "decisions" | "actions" | "discussion" | "questions" | "quotes" | "other";

interface NoteCard {
  kind: NoteKind;
  label: string;
  icon: IconName;
  body: string;
  /** Takes the whole row. */
  wide: boolean;
}

/** What each section of the notes is, by its heading, with its icon and
 *  whether it's short enough to share a row. */
const KINDS: { kind: NoteKind; test: RegExp; icon: IconName; half: boolean }[] = [
  { kind: "decisions", test: /^decisions?\b/i, icon: "check", half: true },
  { kind: "actions", test: /^action items\b/i, icon: "checklist", half: true },
  { kind: "discussion", test: /^discussion\b/i, icon: "users", half: false },
  { kind: "questions", test: /^(open questions|risks)\b/i, icon: "help", half: true },
  { kind: "quotes", test: /quotes?\b/i, icon: "speaker", half: true },
];

/**
 * The notes split at their "## " headings: the TL;DR (or, without one, what
 * comes before the first heading) as the lede, and the rest as cards in
 * order. A short card with no short neighbour to pair with takes the whole
 * row, so no card sits alone in half of one.
 */
function noteSections(markdown: string): { lede: string; cards: NoteCard[] } {
  const lines = markdown.split("\n");
  const preamble: string[] = [];
  const sections: { heading: string; body: string[] }[] = [];
  for (const line of lines) {
    const h2 = /^##\s+(.*)$/.exec(line);
    if (h2) sections.push({ heading: h2[1].trim(), body: [] });
    // The header already shows the title.
    else if (sections.length === 0 && !/^#\s/.test(line)) preamble.push(line);
    else if (sections.length > 0) sections[sections.length - 1].body.push(line);
  }

  let lede = preamble.join("\n").trim();
  const tldr = sections.findIndex((s) => /^tl;?dr\b/i.test(s.heading));
  if (tldr >= 0) {
    lede = [lede, sections[tldr].body.join("\n").trim()].filter(Boolean).join("\n\n");
    sections.splice(tldr, 1);
  }

  const cards: NoteCard[] = sections
    .map((s) => {
      const known = KINDS.find((k) => k.test.test(s.heading));
      return {
        kind: known?.kind ?? "other",
        label: s.heading.replace(/\s+by topic$/i, "").replace(/\s*\/\s*/g, " & "),
        icon: known?.icon ?? "sparkle",
        body: s.body.join("\n").trim(),
        wide: !known?.half,
      };
    })
    .filter((c) => c.body.length > 0);

  // Pair short cards in order; one left over takes the row.
  for (let i = 0; i < cards.length; i++) {
    if (cards[i].wide) continue;
    if (i + 1 < cards.length && !cards[i + 1].wide) i++;
    else cards[i].wide = true;
  }
  return { lede, cards };
}

export function MeetingView({
  id,
  jumpTo,
  version,
  recording,
  progress,
  justWritten,
  onDismissWriteUp,
  onChanged,
  onDeleted,
  onBack,
}: Props) {
  const [detail, setDetail] = useState<MeetingDetail | null>(null);
  // Who on the call Quill has voices for (recognized automatically or not).
  const [voices, setVoices] = useState<MeetingVoice[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<"summary" | "transcript" | "stats">(jumpTo !== undefined ? "transcript" : "summary");
  // A moment picked on the Stats tab, to show in the transcript.
  const [statsJump, setStatsJump] = useState<number | undefined>(undefined);
  const [copied, setCopied] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [exported, setExported] = useState<{ path: string } | { error: string } | null>(null);
  // When speakers were last renamed or re-split here, to flag older notes.
  const [speakersEditedAt, setSpeakersEditedAt] = useState<number | null>(null);
  // After naming a speaker: the name, offered to the vocabulary when it isn't in it (#115).
  const [wordOffer, setWordOffer] = useState<{ name: string; state: "offer" | "added" | { error: string } } | null>(
    null,
  );
  const header = useRef<HTMLElement>(null);
  const stuck = useStuck(header, detail !== null);

  useEffect(() => {
    api
      .getMeeting(id)
      .then(setDetail)
      .catch((e) => setError(errorText(e)));
    api
      .meetingVoices(id)
      .then(setVoices)
      .catch(() => setVoices([]));
  }, [id, version]);

  // An AI assistant named someone here: show it, and that the notes are older.
  useEffect(() => {
    const unlisten = events.onSpeakersChanged((changed) => {
      if (changed !== id) return;
      setSpeakersEditedAt(Date.now());
      void api.getMeeting(id).then(setDetail, () => undefined);
      void api.meetingVoices(id).then(setVoices, () => undefined);
    });
    return () => void unlisten.then((f) => f());
  }, [id]);

  if (error) {
    return (
      <div className="page">
        <Banner kind="error" icon="alert">
          {error}
        </Banner>
      </div>
    );
  }
  if (!detail) return null;

  const { meeting, segments, summaries } = detail;
  const summary = summaries[0];
  const busy = progress !== undefined && progress.stage !== "done" && progress.stage !== "failed";
  const process = (transcribe: boolean) => void api.processMeeting(id, transcribe).catch((e) => setError(errorText(e)));
  const people = callSpeakers(segments);
  const notesOutdated =
    summary !== undefined && speakersEditedAt !== null && Date.parse(summary.created_at) < speakersEditedAt;

  async function renameSpeaker(from: string, to: string) {
    const offer = await api.renameSpeaker(id, from, to);
    setWordOffer(offer ? { name: offer, state: "offer" } : null);
    setDetail((d) => d && { ...d, segments: d.segments.map((s) => (s.speaker === from ? { ...s, speaker: to } : s)) });
    setSpeakersEditedAt(Date.now());
    setVoices(await api.meetingVoices(id).catch(() => voices));
  }

  async function confirmSpeaker(label: string) {
    await api.confirmSpeaker(id, label);
    setVoices(await api.meetingVoices(id).catch(() => voices));
  }

  async function rejectSpeaker(label: string) {
    const was = await api.rejectSpeaker(id, label);
    setDetail((d) => d && { ...d, segments: d.segments.map((s) => (s.speaker === label ? { ...s, speaker: was } : s)) });
    setSpeakersEditedAt(Date.now());
    setVoices(await api.meetingVoices(id).catch(() => voices));
  }

  async function addWord(name: string) {
    try {
      await api.addToVocabulary(name);
      setWordOffer({ name, state: "added" });
    } catch (e) {
      setWordOffer({ name, state: { error: errorText(e) } });
    }
  }

  function splitSpeakers(count: number | null) {
    setSpeakersEditedAt(Date.now());
    void api.splitSpeakers(id, count).catch((e) => setError(errorText(e)));
  }

  async function copySummary() {
    if (!summary) return;
    await navigator.clipboard.writeText(summary.markdown);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  async function exportSummary() {
    try {
      const path = await api.exportSummary(id);
      if (path) setExported({ path });
    } catch (e) {
      setExported({ error: errorText(e) });
    }
  }

  return (
    <article className="page meeting">
      <header ref={header} className={`meeting-header${stuck ? " stuck" : ""}`}>
        {/* In the header, so the way back stays in view as the page scrolls. */}
        <BackLink label="Meetings" onClick={onBack} />
        <div className="meeting-title-row">
          <Title
            value={meeting.title}
            onSave={async (title) => {
              await api.renameMeeting(id, title);
              setDetail({ ...detail, meeting: { ...meeting, title } });
              onChanged();
            }}
          />
          <div className="meeting-actions">
            {confirmDelete ? (
              <div className="confirm">
                Delete meeting and audio?
                <button
                  className="danger"
                  onClick={async () => {
                    await api.deleteMeeting(id);
                    onDeleted();
                  }}
                >
                  Delete
                </button>
                <button onClick={() => setConfirmDelete(false)}>Cancel</button>
              </div>
            ) : (
              <>
                {!recording && !busy && segments.length === 0 && (
                  <button className={meeting.empty ? undefined : "primary"} onClick={() => process(true)}>
                    <Icon name="text" size={14} /> {meeting.empty ? "Transcribe again" : "Transcribe"}
                  </button>
                )}
                {!recording && !busy && segments.length > 0 && (
                  <button onClick={() => process(false)} title="Write the summary again">
                    <Icon name={summary ? "refresh" : "sparkle"} size={14} />
                    {summary ? "Re-summarize" : "Summarize"}
                  </button>
                )}
                {summary && (
                  <>
                    <button className="icon-btn" title="Copy summary as Markdown" onClick={copySummary}>
                      <Icon name={copied ? "check" : "copy"} size={15} />
                    </button>
                    <button className="icon-btn" title="Export summary…" onClick={exportSummary}>
                      <Icon name="download" size={15} />
                    </button>
                  </>
                )}
                {!recording && (
                  <button className="icon-btn ghost" title="Delete meeting" onClick={() => setConfirmDelete(true)}>
                    <Icon name="trash" size={15} />
                  </button>
                )}
              </>
            )}
          </div>
        </div>
        <div className="meeting-meta">
          <span>{longDate(meeting.started_at)}</span>
          {meeting.duration_ms > 0 && <span className="dot-sep">{minutes(meeting.duration_ms)}</span>}
          {people.length > 0 && <span className="dot-sep">{peopleText(people)}</span>}
        </div>
        <div className="tabs" role="tablist">
          <button role="tab" aria-selected={tab === "summary"} onClick={() => setTab("summary")}>
            <Icon name="sparkle" size={14} /> Summary
          </button>
          <button role="tab" aria-selected={tab === "transcript"} onClick={() => setTab("transcript")}>
            <Icon name="text" size={14} /> Transcript
            {segments.length > 0 && <span className="tab-count">{conversation(segments).length}</span>}
          </button>
          <button role="tab" aria-selected={tab === "stats"} onClick={() => setTab("stats")}>
            <Icon name="chart" size={14} /> Stats
          </button>
        </div>
      </header>

      {exported &&
        ("path" in exported ? (
          <Banner
            kind="info"
            icon="check"
            action={
              <>
                <button onClick={() => void api.revealFile(exported.path)}>Show in {fileManager}</button>
                <button className="ghost icon-btn" aria-label="Dismiss" onClick={() => setExported(null)}>
                  <Icon name="x" size={14} />
                </button>
              </>
            }
          >
            Saved <strong>{exported.path.split(/[\\/]/).pop()}</strong>
          </Banner>
        ) : (
          <Banner
            kind="error"
            icon="alert"
            action={
              <button className="ghost" onClick={() => setExported(null)}>
                Dismiss
              </button>
            }
          >
            Export failed: {exported.error}
          </Banner>
        ))}
      {recording && <RecordingBanner state={recording} />}
      {meeting.empty && !recording && !busy && (
        <Banner
          kind="info"
          icon="info"
          action={
            <>
              <button
                onClick={async () => {
                  await api.keepEmptyRecording(id);
                  setDetail({ ...detail, meeting: { ...meeting, empty: false } });
                  onChanged();
                }}
              >
                Keep
              </button>
              <button
                className="danger"
                onClick={async () => {
                  await api.deleteMeeting(id);
                  onDeleted();
                }}
              >
                Delete recording
              </button>
            </>
          }
        >
          Nothing was said in this recording, so there's nothing to transcribe or summarize.
        </Banner>
      )}
      {progress?.report && (progress.stage !== "done" || justWritten) ? (
        <WriteUpCard
          progress={progress}
          durationMs={meeting.duration_ms}
          onRetry={() => process(segments.length === 0)}
          onDismiss={() => onDismissWriteUp?.()}
        />
      ) : (
        progress &&
        progress.stage !== "done" && <ProgressBanner progress={progress} onRetry={() => process(segments.length === 0)} />
      )}

      {tab === "summary" && notesOutdated && !busy && (
        <Banner kind="info" icon="sparkle" action={<button onClick={() => process(false)}>Re-summarize</button>}>
          Speakers have changed since these notes were written.
        </Banner>
      )}
      {tab === "summary" && summary && !summary.complete && !busy && (
        <Banner kind="warning" icon="alert" action={<button onClick={() => process(false)}>Re-summarize</button>}>
          These notes were cut off: the model stopped at its length limit, so later sections may be missing.
        </Banner>
      )}
      {tab === "summary" &&
        (summary ? (
          <section className={`summary${justWritten ? " revealing" : ""}`}>
            <Notes
              markdown={summary.markdown}
              meetingId={id}
              onJump={(ms) => {
                setStatsJump(ms);
                setTab("transcript");
              }}
            />
            <footer className="summary-footer">
              <span>Written by {summary.model.split("/").pop()}</span>
              <span className="dot-sep">{summary.prompt_version}</span>
              {summary.cost_usd != null && <span className="dot-sep">${summary.cost_usd.toFixed(4)}</span>}
              <span className="dot-sep">{(summary.latency_ms / 1000).toFixed(1)} s</span>
            </footer>
          </section>
        ) : busy && progress?.report ? null : (
          <Placeholder
            icon="sparkle"
            title={
              recording
                ? "Notes come after the call"
                : busy
                  ? "Working on it…"
                  : meeting.empty
                    ? "Nothing was said"
                    : "No summary yet"
            }
            text={
              recording
                ? "When you stop recording, Quill transcribes the call on this Mac and writes the summary."
                : meeting.empty
                  ? "Quill didn't hear any speech in this recording."
                  : segments.length > 0
                  ? "Summarize the transcript to get decisions, action items and key points."
                  : "Transcribe this recording first."
            }
          />
        ))}

      {tab === "transcript" && wordOffer && (
        <WordOffer
          name={wordOffer.name}
          state={wordOffer.state}
          onAdd={() => void addWord(wordOffer.name)}
          onDismiss={() => setWordOffer(null)}
        />
      )}
      {tab === "transcript" && segments.length > 0 && !recording && (
        <SpeakerBar
          segments={segments}
          voices={voices}
          busy={busy}
          onRename={renameSpeaker}
          onConfirm={confirmSpeaker}
          onReject={rejectSpeaker}
          onSplit={splitSpeakers}
        />
      )}
      {tab === "transcript" && (
        <Transcript
          segments={segments}
          jumpTo={statsJump ?? jumpTo}
          recording={!!recording}
          empty={meeting.empty}
        />
      )}
      {tab === "stats" && (
        <MeetingStatsView
          id={id}
          version={version}
          onJump={(ms) => {
            setStatsJump(ms);
            setTab("transcript");
          }}
        />
      )}
    </article>
  );
}

function Placeholder({ icon, title, text }: { icon: "sparkle" | "text"; title: string; text: string }) {
  return (
    <div className="placeholder">
      <div className="placeholder-icon">
        <Icon name={icon} size={20} />
      </div>
      <strong>{title}</strong>
      <p className="muted" style={{ maxWidth: 380 }}>
        {text}
      </p>
    </div>
  );
}

/** After naming a speaker with a name the vocabulary hasn't got: one click adds it (#115). */
function WordOffer({
  name,
  state,
  onAdd,
  onDismiss,
}: {
  name: string;
  state: "offer" | "added" | { error: string };
  onAdd: () => void;
  onDismiss: () => void;
}) {
  const dismiss = (
    <button className="ghost icon-btn" aria-label="Dismiss" onClick={onDismiss}>
      <Icon name="x" size={14} />
    </button>
  );
  if (state === "added") {
    return (
      <Banner kind="info" icon="check" action={dismiss}>
        Added <strong>{name}</strong> to your vocabulary.
      </Banner>
    );
  }
  if (state !== "offer") {
    return (
      <Banner kind="error" icon="alert" action={dismiss}>
        Couldn't add {name} to your vocabulary: {state.error}
      </Banner>
    );
  }
  return (
    <Banner
      kind="info"
      icon="text"
      action={
        <>
          <button onClick={onAdd}>Add to vocabulary</button>
          <button className="ghost" onClick={onDismiss}>
            Not now
          </button>
        </>
      }
    >
      <strong>{name}</strong> isn't in your vocabulary. Add it so later meetings and dictation spell it right?
    </Banner>
  );
}

function RecordingBanner({ state }: { state: RecordingState }) {
  const elapsed = useElapsed(state);
  return (
    <Banner kind="recording">
      <span className="row-gap">
        <span className="rec-dot pulsing" /> Recording · {clock(elapsed)}
      </span>
    </Banner>
  );
}

const STAGE_TEXT: Record<Progress["stage"], string> = {
  downloading: "Downloading the speech model",
  transcribing: "Transcribing on this Mac",
  identifying: "Telling the speakers apart",
  summarizing: "Writing the summary",
  done: "Done",
  failed: "Failed",
};

function ProgressBanner({ progress, onRetry }: { progress: Progress; onRetry: () => void }) {
  if (progress.stage === "failed") {
    return (
      <Banner kind="error" icon="alert" action={<button onClick={onRetry}>Retry</button>}>
        Processing failed: {progress.message}
      </Banner>
    );
  }
  return (
    <div className="banner info">
      <span className="spinner" style={{ color: "var(--grape-text)" }} />
      <div className="banner-text">
        {progress.message ?? STAGE_TEXT[progress.stage]}
        {progress.fraction != null && ` · ${Math.round(progress.fraction * 100)}%`}…
        {progress.fraction != null && (
          <div className="progress">
            <div style={{ width: `${progress.fraction * 100}%` }} />
          </div>
        )}
      </div>
    </div>
  );
}

function Transcript({
  segments,
  jumpTo,
  recording,
  empty,
}: {
  segments: MeetingDetail["segments"];
  jumpTo?: number;
  recording: boolean;
  /** Transcribed, and nothing was said. */
  empty: boolean;
}) {
  const target = useRef<HTMLDivElement>(null);
  const lines = useMemo(() => conversation(segments), [segments]);
  const colors = useMemo(() => speakerColors(segments), [segments]);
  // A lane per person: you first, then by first appearance.
  const lanes = useMemo(() => {
    const names = new Set(segments.map((s) => s.speaker ?? null));
    return [...(names.has(ME) ? [ME] : []), ...callSpeakers(segments).map((p) => p.name), ...(names.has(null) ? [null] : [])];
  }, [segments]);
  // Who's talking during each line.
  const talking = useMemo(
    () => lines.map((line) => new Set(lanes.filter((lane) => talksDuring(line, lane, segments)))),
    [lines, lanes, segments],
  );
  // The line containing the search hit, if any.
  const targetIndex =
    jumpTo === undefined
      ? -1
      : // The line containing that moment, or (in a pause) the next one.
        ((i) => (i >= 0 ? i : lines.findIndex((t) => t.start_ms >= jumpTo)))(
          lines.findIndex((t) => t.start_ms <= jumpTo && jumpTo <= t.end_ms),
        );

  useEffect(() => {
    target.current?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [targetIndex]);

  if (segments.length === 0) {
    return (
      <Placeholder
        icon="text"
        title={recording ? "Listening…" : empty ? "Nothing was said" : "Not transcribed yet"}
        text={
          recording
            ? "The transcript appears here after you stop recording."
            : empty
              ? "Quill didn't hear any speech in this recording."
              : "Transcription runs on this Mac; the audio never leaves it."
        }
      />
    );
  }
  return (
    <section className="transcript">
      {lines.map((t, i) => (
        <div key={i} ref={i === targetIndex ? target : undefined} className={`line${i === targetIndex ? " highlight" : ""}`}>
          <Rail
            line={t}
            lanes={lanes}
            colors={colors}
            talking={talking[i]}
            before={talking[i - 1]}
            after={talking[i + 1]}
          />
          <div className="line-body">
            <div className="turn-head">
              <span className="turn-speaker">{speakerName(t.speaker)}</span>
              <span className="turn-time">{clock(t.start_ms)}</span>
              {t.over.length > 0 && (
                <span className="cut-in" title="Started while they were still talking">
                  over {t.over.map(speakerName).join(", ")}
                </span>
              )}
            </div>
            <p className="turn-text">{lineText(t)}</p>
          </div>
        </div>
      ))}
    </section>
  );
}

/** Lane spacing and where a line's node sits, in px (matches `.rail` in styles.css). */
const LANE = 14;
const NODE_Y = 19;

/**
 * The left of a line, like a git graph: a lane per person, solid while
 * they talk, a node where the line starts (hollow where it picks up after
 * someone cut in), and a branch off whoever was talking when it started.
 */
function Rail({
  line,
  lanes,
  colors,
  talking,
  before,
  after,
}: {
  line: Line;
  lanes: (string | null)[];
  colors: Map<string, number>;
  talking: Set<string | null>;
  before?: Set<string | null>;
  after?: Set<string | null>;
}) {
  const x = (lane: string | null | undefined) => lanes.indexOf(lane ?? null) * LANE + LANE / 2;
  const own = x(line.speaker);
  return (
    <div className="rail" style={{ width: lanes.length * LANE }} aria-hidden>
      {lanes.map((lane) => {
        const on = talking.has(lane);
        // The speaker's bar starts at their node unless they were already talking.
        const from = on && !before?.has(lane) ? (lane === (line.speaker ?? null) ? "from-node" : "from-top") : "";
        return (
          <span
            key={lane ?? ""}
            className={`lane${on ? " on" : ""} ${from}${on && !after?.has(lane) ? " end" : ""}`}
            style={{ left: x(lane), ...laneColor(colors, lane) }}
          />
        );
      })}
      <svg width={lanes.length * LANE} height={NODE_Y + 6} style={laneColor(colors, line.speaker)}>
        {line.over.map((name) => (
          <path
            key={name}
            className="branch"
            d={`M ${x(name)} 0 C ${x(name)} ${NODE_Y}, ${own} 0, ${own} ${NODE_Y}`}
          />
        ))}
        <circle className={`node${line.resumed ? " resumed" : ""}`} cx={own} cy={NODE_Y} r={line.resumed ? 3.5 : 4.5} />
      </svg>
    </div>
  );
}

function laneColor(colors: Map<string, number>, speaker: string | null | undefined): CSSProperties {
  if (speaker === ME) return { "--c": "var(--me)" } as CSSProperties;
  if (!speaker) return { "--c": "var(--text-3)" } as CSSProperties;
  const slot = colors.get(speaker);
  return { "--c": slot === undefined ? "var(--others)" : `var(--spk-${(slot % 8) + 1})` } as CSSProperties;
}

/** The line's words, with "…" where someone cut in mid-sentence. */
function lineText(line: Line): string {
  let text = line.text;
  if (line.cut && !/[.?!]$/.test(text)) text = text.replace(/[,;:\s—-]+$/, "") + "…";
  if (line.resumed && /^\p{Ll}/u.test(text)) text = "…" + text;
  return text;
}

function speakerName(speaker: string | null | undefined): string {
  return speaker === ME ? "You" : (speaker ?? "Speaker");
}

const ME = "Me";
const OTHERS = "Others";

export interface CallSpeaker {
  name: string;
  talkMs: number;
}

/** Everyone but "Me", in order of first appearance, with how long they talk. */
export function callSpeakers(segments: MeetingDetail["segments"]): CallSpeaker[] {
  const byName = new Map<string, CallSpeaker>();
  for (const s of segments) {
    if (!s.speaker || s.speaker === ME) continue;
    const entry = byName.get(s.speaker) ?? { name: s.speaker, talkMs: 0 };
    entry.talkMs += s.end_ms - s.start_ms;
    byName.set(s.speaker, entry);
  }
  return [...byName.values()];
}

/** "You and 3 others", or "You and others" when they weren't told apart. */
export function peopleText(people: CallSpeaker[]): string {
  if (people.length === 1 && people[0].name === OTHERS) return "You and others";
  if (people.length === 1) return `You and ${people[0].name.startsWith("Speaker ") ? "1 other" : people[0].name}`;
  return `You and ${people.length} others`;
}

/** Each call speaker's colour slot, by first appearance. */
function speakerColors(segments: MeetingDetail["segments"]): Map<string, number> {
  return new Map(callSpeakers(segments).map((p, i) => [p.name, i]));
}

function colorStyle(colors: Map<string, number>, speaker: string | null | undefined) {
  const slot = speaker ? colors.get(speaker) : undefined;
  return slot === undefined ? undefined : ({ "--spk": `var(--spk-${(slot % 8) + 1})` } as CSSProperties);
}

/** "3" for "Speaker 3", else the first letter of the name. */
function initial(name: string | null | undefined): string {
  if (!name) return "?";
  const numbered = /^Speaker (\d+)$/.exec(name);
  return numbered ? numbered[1] : name.slice(0, 1).toUpperCase();
}

function talkTime(ms: number): string {
  const s = Math.round(ms / 1000);
  return s < 60 ? `${s}s` : `${Math.round(s / 60)}m`;
}

/**
 * The people on the call above the transcript: click one to rename them
 * (typing another speaker's name merges the two), or say how many people
 * there were to split the voices again. People Quill named by voice are
 * marked, with a button to confirm the name.
 */
function SpeakerBar({
  segments,
  voices,
  busy,
  onRename,
  onConfirm,
  onReject,
  onSplit,
}: {
  segments: MeetingDetail["segments"];
  voices: MeetingVoice[];
  busy: boolean;
  onRename: (from: string, to: string) => Promise<void>;
  onConfirm: (label: string) => Promise<void>;
  onReject: (label: string) => Promise<void>;
  onSplit: (count: number | null) => void;
}) {
  const people = callSpeakers(segments);
  const colors = speakerColors(segments);
  const recognized = new Set(voices.filter((v) => v.recognized).map((v) => v.label));
  const suggested = new Set(voices.filter((v) => v.suggested).map((v) => v.label));
  // What a suggestion can go back to ("Speaker 3"), if it didn't merge two people.
  const undo = new Map(voices.filter((v) => v.suggested && v.undo).map((v) => [v.label, v.undo as string]));
  const [editing, setEditing] = useState<string | null>(null);
  const [pending, setPending] = useState<number | null | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  if (people.length === 0) return null;

  const together = people.length === 1 && people[0].name === OTHERS;
  // Names the user gave would be replaced by a re-split.
  const named = people.some((p) => p.name !== OTHERS && !/^Speaker \d+$/.test(p.name));
  const split = (count: number | null) => {
    if (named) setPending(count);
    else onSplit(count);
  };
  const max = Math.max(12, people.length);

  return (
    <div className="speaker-bar">
      {people.map((p) =>
        editing === p.name ? (
          <RenameSpeaker
            key={p.name}
            name={p.name}
            others={people.map((o) => o.name).filter((n) => n !== p.name)}
            onDone={async (to) => {
              setEditing(null);
              if (to && to !== p.name) {
                try {
                  await onRename(p.name, to);
                  setError(null);
                } catch (e) {
                  setError(errorText(e));
                }
              }
            }}
          />
        ) : recognized.has(p.name) || suggested.has(p.name) ? (
          <span key={p.name} className="speaker-chip-pair">
            <button
              className="speaker-chip recognized"
              title={
                recognized.has(p.name)
                  ? `Recognized by voice. Click to rename if it's someone else.`
                  : `Suggested from what was said on the call. Click to rename if it's someone else.`
              }
              disabled={busy}
              onClick={() => setEditing(p.name)}
            >
              <span className="dot" style={colorStyle(colors, p.name)}>
                {initial(p.name)}
              </span>
              {p.name}
              <Icon name={recognized.has(p.name) ? "sparkle" : "bolt"} size={11} />
              <span className="talk">{talkTime(p.talkMs)}</span>
            </button>
            <button
              className="speaker-confirm"
              title={`Yes, this is ${p.name}`}
              aria-label={`Confirm ${p.name}`}
              disabled={busy}
              onClick={() => {
                onConfirm(p.name).then(
                  () => setError(null),
                  (e) => setError(errorText(e)),
                );
              }}
            >
              <Icon name="check" size={12} />
            </button>
            {undo.has(p.name) && (
              <button
                className="speaker-confirm"
                title={`Not ${p.name}: back to ${undo.get(p.name)}`}
                aria-label={`Not ${p.name}`}
                disabled={busy}
                onClick={() => {
                  onReject(p.name).then(
                    () => setError(null),
                    (e) => setError(errorText(e)),
                  );
                }}
              >
                <Icon name="x" size={12} />
              </button>
            )}
          </span>
        ) : (
          <button
            key={p.name}
            className={`speaker-chip${together ? " static" : ""}`}
            title={together ? undefined : "Rename"}
            disabled={busy}
            onClick={() => !together && setEditing(p.name)}
          >
            <span className="dot" style={colorStyle(colors, p.name)}>
              {initial(p.name)}
            </span>
            {p.name}
            <span className="talk">{talkTime(p.talkMs)}</span>
          </button>
        ),
      )}
      {recognized.size > 0 && editing === null && (
        <span className="muted speaker-note">
          <Icon name="sparkle" size={11} /> Recognized by voice
        </span>
      )}
      {suggested.size > 0 && editing === null && (
        <span className="muted speaker-note">
          <Icon name="bolt" size={11} /> Suggested name
        </span>
      )}
      {error && <span className="muted">{error}</span>}
      <span className="speaker-count">
        {pending !== undefined ? (
          <>
            This replaces the names you've given.
            <button
              className="primary"
              onClick={() => {
                onSplit(pending);
                setPending(undefined);
              }}
            >
              Split again
            </button>
            <button onClick={() => setPending(undefined)}>Cancel</button>
          </>
        ) : together ? (
          <button disabled={busy} onClick={() => split(null)}>
            Tell speakers apart
          </button>
        ) : (
          <>
            People on the call
            <select
              disabled={busy}
              value=""
              onChange={(e) => split(e.target.value === "auto" ? null : Number(e.target.value))}
              aria-label="People on the call"
            >
              <option value="" disabled hidden>
                {people.length}
              </option>
              <option value="auto">Let Quill decide</option>
              {Array.from({ length: max }, (_, i) => i + 1).map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
          </>
        )}
      </span>
    </div>
  );
}

function RenameSpeaker({
  name,
  others,
  onDone,
}: {
  name: string;
  others: string[];
  onDone: (to: string | null) => void;
}) {
  const [draft, setDraft] = useState(/^Speaker \d+$/.test(name) || name === OTHERS ? "" : name);
  const merging = others.find((o) => o.toLowerCase() === draft.trim().toLowerCase());
  const listId = `speakers-${name.replace(/\W/g, "")}`;
  // Enter or Escape unmounts the input, which can also fire a blur.
  const finished = useRef(false);
  const finish = (save: boolean) => {
    if (finished.current) return;
    finished.current = true;
    onDone(save && draft.trim() ? (merging ?? draft.trim()) : null);
  };
  return (
    <span className="speaker-rename">
      <input
        autoFocus
        list={listId}
        placeholder={`Name for ${name}`}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => finish(true)}
        onKeyDown={(e) => {
          if (e.key === "Enter") finish(true);
          if (e.key === "Escape") finish(false);
        }}
      />
      <datalist id={listId}>
        {others.map((o) => (
          <option key={o} value={o} />
        ))}
      </datalist>
      <span className="hint">{merging ? `Merges with ${merging}` : "Enter to save, Esc to cancel"}</span>
    </span>
  );
}

/** "Saturday, October 11 at 2:15 PM" in the user's locale. */
function longDate(rfc3339: string): string {
  const date = new Date(rfc3339);
  const day = date.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" });
  const time = date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  return `${day} at ${time}`;
}

/** Click-to-edit title. Enter saves, Escape cancels. */
function Title({ value, onSave }: { value: string; onSave: (title: string) => Promise<void> }) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(value);

  if (!editing) {
    return (
      <h1 className="title" title="Click to rename" onClick={() => setEditing(true)}>
        {value}
      </h1>
    );
  }
  const finish = async (save: boolean) => {
    if (save && draft.trim() && draft !== value) await onSave(draft.trim());
    setEditing(false);
  };
  return (
    <input
      className="title-input"
      autoFocus
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => void finish(true)}
      onKeyDown={(e) => {
        if (e.key === "Enter") void finish(true);
        if (e.key === "Escape") {
          setDraft(value);
          void finish(false);
        }
      }}
    />
  );
}
