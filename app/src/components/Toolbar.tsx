import { type ReactNode } from "react";
import { type DictationPhase, isMac } from "../api";
import { Icon, type IconName } from "./Icon";
import { SEARCH_SHORTCUT } from "./SearchPalette";

/** The pages the toolbar leads to. */
export type Section = "home" | "meetings" | "actions" | "dictation" | "help" | "settings";

/** What a page is busy with, shown as a dot on its tab and named in its label. */
interface Status {
  text: string;
  tone: "red" | "accent";
}

interface Props {
  /** The page showing (or the list the open item belongs to), to highlight it. */
  current: Section | null;
  onNavigate: (section: Section) => void;
  /** A meeting is being recorded. */
  recording: boolean;
  /** Meetings being transcribed or summarized. */
  working: number;
  dictation: DictationPhase;
  /** Your open action items, counted on the Action items tab. */
  openActions: number;
  /** Opens search across everything. */
  onSearch: () => void;
  /** At the start of the bar (the record button). */
  start: ReactNode;
}

/**
 * The window's one toolbar, in the title bar: Record at the start (after the
 * macOS window buttons), the four pages as a segmented control in the
 * middle, and search, Help and Settings at the end. Its empty space drags
 * the window.
 */
export function Toolbar({ current, onNavigate, recording, working, dictation, openActions, onSearch, start }: Props) {
  const tab = (section: Section, icon: IconName, label: string, status?: Status, count?: number) => {
    const name = status ? `${label} · ${status.text}` : count ? `${label} · ${count} open` : label;
    return (
      <button
        className={`toolbar-tab${current === section ? " selected" : ""}`}
        aria-current={current === section ? "page" : undefined}
        aria-label={name}
        data-tooltip={name}
        onClick={() => onNavigate(section)}
      >
        <Icon name={icon} size={17} />
        <span className="toolbar-label">{label}</span>
        {status ? (
          <span className={`toolbar-dot ${status.tone}`} aria-hidden />
        ) : count ? (
          <span className="toolbar-count" aria-hidden>
            {count}
          </span>
        ) : null}
      </button>
    );
  };
  const tool = (section: Section, icon: IconName, label: string) => (
    <button
      className={`toolbar-icon${current === section ? " selected" : ""}`}
      aria-current={current === section ? "page" : undefined}
      aria-label={label}
      data-tooltip={label}
      onClick={() => onNavigate(section)}
    >
      <Icon name={icon} size={17} />
    </button>
  );

  return (
    <header className="toolbar" data-tauri-drag-region>
      <div className="toolbar-start" data-tauri-drag-region>
        {start}
      </div>

      <nav className="toolbar-tabs" aria-label="Pages">
        {tab("home", "home", "Home")}
        {tab(
          "meetings",
          "users",
          "Meetings",
          recording
            ? { text: "Recording", tone: "red" }
            : working > 0
              ? { text: "Writing up", tone: "accent" }
              : undefined,
        )}
        {tab("actions", "checklist", "Action items", undefined, openActions)}
        {tab(
          "dictation",
          "mic",
          "Dictations",
          dictation === "listening"
            ? { text: "Listening", tone: "red" }
            : dictation === "processing"
              ? { text: "Typing", tone: "accent" }
              : undefined,
        )}
      </nav>

      <div className="toolbar-end" data-tauri-drag-region>
        {/* Search opens over whatever page is showing, so it sits apart from the pages. */}
        <button
          className="toolbar-search"
          aria-label={`Search (${SEARCH_SHORTCUT})`}
          aria-keyshortcuts={isMac ? "Meta+K" : "Control+K"}
          data-tooltip={`Search (${SEARCH_SHORTCUT})`}
          onClick={onSearch}
        >
          <Icon name="search" size={15} />
          <span className="toolbar-label">Search</span>
          <kbd>{SEARCH_SHORTCUT}</kbd>
        </button>
        {tool("help", "help", "Help")}
        {tool("settings", "settings", "Settings")}
      </div>
    </header>
  );
}
