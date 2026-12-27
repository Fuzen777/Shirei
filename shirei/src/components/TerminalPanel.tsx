import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react"
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronUp,
  Maximize2,
  Minimize2,
  Plus,
  RotateCw,
  Search,
  Square,
  X,
} from "lucide-react"
import type { RunId } from "../bindings/RunId"
import type { RunInfo } from "../bindings/RunInfo"
import { formatDuration } from "../duration"
import { MINIMUM_HEIGHT, ROOM_KEPT_ABOVE, type PanelLayout } from "../panelLayout"
import { closesWithoutConfirmation, tabHint, tabStatus } from "../runStatus"
import { inTerminal, SHORTCUT_KEYS, windowShortcut } from "../shortcuts"
import { useNow } from "../useNow"
import { strings } from "../strings"
import { endTerminalFind, findInTerminal, fitTerminal, focusTerminal, showTerminal } from "../terminals"
import { Button } from "./Button"
import { TextInput } from "./Field"
import { IconButton } from "./IconButton"
import { Tooltip } from "./Tooltip"
import { classes } from "./styles"

interface TerminalPanelProps {
  runs: RunInfo[]
  activeRun: RunId | null
  onSelect: (run: RunId) => void
  onStop: (run: RunId) => void
  onRerun: (run: RunId) => void
  /** Asks first when closing would cut something short. */
  onClose: (run: RunInfo) => void
  onNewTerminal: () => void
  layout: PanelLayout
  onLayoutChange: (layout: PanelLayout) => void
}

/**
 * The runs' terminals along the bottom of the content layer: a tab per run, the shown run's actions, and the
 * terminal itself. Dragging its top edge resizes it; it collapses to its tabs or fills the content layer. In a
 * terminal, Ctrl+Shift+F finds in its output and Ctrl+Shift+W closes a regular terminal, or a finished or ongoing run.
 * With no tab, its bar stays with New Terminal alone.
 */
export function TerminalPanel({
  runs,
  activeRun,
  onSelect,
  onStop,
  onRerun,
  onClose,
  onNewTerminal,
  layout,
  onLayoutChange,
}: TerminalPanelProps) {
  const host = useRef<HTMLDivElement>(null)
  const panel = useRef<HTMLElement>(null)
  const now = useNow(
    1000,
    runs.some(({ state, terminal }) => state === "running" && terminal === null),
  )
  const shown = runs.find(({ id }) => id === activeRun)
  const open = !layout.collapsed
  const [finding, setFinding] = useState(false)
  const showFind = finding && open && shown !== undefined

  useEffect(() => {
    if (activeRun === null || !open || !host.current) return
    showTerminal(activeRun, host.current)
  }, [activeRun, open])

  useEffect(() => {
    const container = host.current
    if (activeRun === null || !open || !container) return
    const observer = new ResizeObserver(() => fitTerminal(activeRun))
    observer.observe(container)
    return () => observer.disconnect()
  }, [activeRun, open])

  const startResizing = (event: PointerEvent<HTMLDivElement>) => {
    const element = panel.current
    const content = element?.parentElement
    if (!element || !content || layout.collapsed || layout.maximized) return
    const handle = event.currentTarget
    handle.setPointerCapture(event.pointerId)
    const startY = event.clientY
    const startHeight = element.offsetHeight
    const tallest = Math.max(MINIMUM_HEIGHT, content.clientHeight - ROOM_KEPT_ABOVE)
    const move = (moved: globalThis.PointerEvent) => {
      const height = Math.min(tallest, Math.max(MINIMUM_HEIGHT, startHeight + startY - moved.clientY))
      onLayoutChange({ ...layout, height })
    }
    const end = () => {
      handle.removeEventListener("pointermove", move)
      handle.removeEventListener("pointerup", end)
      handle.removeEventListener("pointercancel", end)
    }
    handle.addEventListener("pointermove", move)
    handle.addEventListener("pointerup", end)
    handle.addEventListener("pointercancel", end)
  }

  // The terminal's own shortcuts, from its keys that xterm.js leaves to the app (`belongsToApp`).
  const onTerminalKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (!inTerminal(event.target)) return
    const shortcut = windowShortcut(event.nativeEvent, true)
    if (shortcut === "findInTerminal") setFinding(true)
    else if (shortcut === "closeRun" && shown && canClose(shown)) onClose(shown)
    else return
    event.preventDefault()
    event.stopPropagation()
  }

  const endFind = () => {
    setFinding(false)
    if (shown) {
      endTerminalFind(shown.id)
      focusTerminal(shown.id)
    }
  }

  if (runs.length === 0) {
    return (
      <section aria-label={strings.runs.panel} className="flex h-10 shrink-0 items-center border-t border-line px-2">
        <Button variant="ghost" size="sm" onClick={onNewTerminal}>
          <Plus size={14} />
          {strings.terminals.new}
        </Button>
      </section>
    )
  }

  return (
    <section
      ref={panel}
      aria-label={strings.runs.panel}
      onKeyDown={onTerminalKeyDown}
      // Open at its height, it gives way down to its least when the details below need the room.
      style={layout.maximized || layout.collapsed ? undefined : { height: layout.height, minHeight: MINIMUM_HEIGHT }}
      className={classes(
        "relative flex flex-col border-t border-line",
        layout.maximized ? "min-h-0 flex-1" : layout.collapsed ? "shrink-0" : "shrink",
      )}
    >
      {open && !layout.maximized && (
        <div
          role="separator"
          aria-orientation="horizontal"
          aria-label={strings.runs.resize}
          onPointerDown={startResizing}
          className="absolute inset-x-0 -top-1 z-10 h-2 cursor-row-resize"
        />
      )}
      <div className="flex h-10 shrink-0 items-center gap-1 px-2">
        <div role="tablist" className="flex min-w-0 items-center gap-1 overflow-x-auto">
          {runs.map((run) => (
            <RunTab
              key={run.id}
              run={run}
              now={now}
              selected={run.id === activeRun}
              onSelect={onSelect}
              onMiddleClick={onClose}
            />
          ))}
        </div>
        {/* Beside the tabs rather than among them, so it's still there when they scroll. */}
        <IconButton label={strings.terminals.new} icon={Plus} onClick={onNewTerminal} />
        <div className="flex-1" />
        {showFind ? (
          <TerminalFind run={shown.id} onEnd={endFind} />
        ) : (
          shown &&
          open && (
            <IconButton
              label={strings.runs.find}
              keys={SHORTCUT_KEYS.findInTerminal}
              icon={Search}
              onClick={() => setFinding(true)}
            />
          )
        )}
        {shown?.state === "running" && !shown.terminal && (
          <IconButton
            label={strings.runs.stop}
            icon={Square}
            filled
            className="text-danger! hover:text-danger!"
            onClick={() => onStop(shown.id)}
          />
        )}
        {shown && shown.state !== "running" && !shown.terminal && (
          <IconButton label={strings.runs.rerun} icon={RotateCw} onClick={() => onRerun(shown.id)} />
        )}
        {shown && canClose(shown) && (
          <IconButton label={strings.runs.close} keys={SHORTCUT_KEYS.closeRun} icon={X} onClick={() => onClose(shown)} />
        )}
        <IconButton
          label={layout.collapsed ? strings.runs.expand : strings.runs.collapse}
          keys={SHORTCUT_KEYS.togglePanel}
          icon={layout.collapsed ? ChevronUp : ChevronDown}
          onClick={() => onLayoutChange({ ...layout, collapsed: !layout.collapsed, maximized: false })}
        />
        <IconButton
          label={layout.maximized ? strings.runs.restore : strings.runs.maximize}
          icon={layout.maximized ? Minimize2 : Maximize2}
          aria-pressed={layout.maximized}
          onClick={() => onLayoutChange({ ...layout, maximized: !layout.maximized, collapsed: false })}
        />
      </div>
      <div ref={host} hidden={!open} className="min-h-0 flex-1 pb-2 pl-3" />
    </section>
  )
}

/** Whether a tab has Close. A script in progress has Stop instead; a terminal, closed while busy, asks first. */
function canClose(run: RunInfo): boolean {
  return run.terminal !== null || closesWithoutConfirmation(run)
}

interface RunTabProps {
  run: RunInfo
  now: number
  selected: boolean
  onSelect: (run: RunId) => void
  onMiddleClick: (run: RunInfo) => void
}

/** A run's tab: how it is (an icon, never color alone), its title and how long it ran. */
function RunTab({ run, now, selected, onSelect, onMiddleClick }: RunTabProps) {
  const state = tabStatus(run)
  const StateIcon = state.icon
  const showsCommand = run.entry === null && (run.terminal === null || run.terminal.command !== null)
  const tab = useRef<HTMLButtonElement>(null)
  // A tab shown from elsewhere (a new terminal, the sidebar) may be scrolled out of the bar.
  useEffect(() => {
    if (selected) tab.current?.scrollIntoView({ block: "nearest", inline: "nearest" })
  }, [selected])
  const duration = (run.endedAt ?? now) - run.startedAt
  return (
    <Tooltip label={tabHint(run)}>
      <button
        ref={tab}
        type="button"
        role="tab"
        aria-selected={selected}
        onClick={() => onSelect(run.id)}
        // Prevent Windows' middle-click autoscroll from taking the press.
        onMouseDown={(event) => {
          if (event.button === 1) event.preventDefault()
        }}
        onAuxClick={(event) => {
          if (event.button !== 1) return
          event.preventDefault()
          onMiddleClick(run)
        }}
        className={classes(
          "flex h-8 max-w-64 shrink-0 items-center gap-2 rounded-md px-2.5 text-sm transition-colors focus-visible:outline-2 focus-visible:outline-accent",
          selected ? "bg-input text-fg" : "text-fg-secondary hover:bg-input hover:text-fg",
        )}
      >
        <StateIcon size={14} aria-label={state.label} className={classes("shrink-0", state.className)} />
        {/* A command is code; a folder, or an entry's name line, isn't. */}
        <span className={classes("truncate text-xs", showsCommand && "font-mono")}>{run.title}</span>
        {!run.terminal && (
          <span className="shrink-0 text-xs text-fg-muted tabular-nums">{formatDuration(duration)}</span>
        )}
      </button>
    </Tooltip>
  )
}

interface TerminalFindProps {
  run: RunId
  /** Escape or Close: the terminal takes the keyboard back. */
  onEnd: () => void
}

/** Find in the shown run's output: Enter selects the next match, Shift+Enter the one before, going round. */
function TerminalFind({ run, onEnd }: TerminalFindProps) {
  const [text, setText] = useState("")
  const [noMatch, setNoMatch] = useState(false)

  const find = (forward: boolean, searched = text, incremental = false) => {
    setNoMatch(searched !== "" && !findInTerminal(run, searched, forward, incremental))
  }

  return (
    <div className="mr-1 flex items-center gap-1 border-r border-line pr-1">
      {noMatch && <span className="px-1 text-xs text-fg-muted">{strings.runs.noMatches}</span>}
      <TextInput
        autoFocus
        aria-label={strings.runs.find}
        aria-invalid={noMatch}
        placeholder={strings.runs.findPlaceholder}
        value={text}
        onChange={(event) => {
          setText(event.target.value)
          find(true, event.target.value, true)
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") find(!event.shiftKey)
          else if (event.key === "Escape") onEnd()
          else return
          // Escape goes no further: it would hide the window.
          event.preventDefault()
          event.stopPropagation()
        }}
        className="h-7 w-48 text-xs"
      />
      <IconButton
        label={strings.runs.previousMatch}
        icon={ArrowUp}
        disabled={text === ""}
        onClick={() => find(false)}
      />
      <IconButton label={strings.runs.nextMatch} icon={ArrowDown} disabled={text === ""} onClick={() => find(true)} />
      <IconButton label={strings.runs.closeFind} icon={X} onClick={onEnd} />
    </div>
  )
}
