import {
  CircleArrowOutUpRight,
  CircleCheck,
  CircleSlash,
  CircleStop,
  CircleX,
  Loader2,
  MessageCircleQuestionMark,
  SquareTerminal,
  type LucideIcon,
} from "lucide-react"
import type { RunOutcome } from "./bindings/RunOutcome"
import type { RunInfo } from "./bindings/RunInfo"
import type { RunState } from "./bindings/RunState"
import { strings } from "./strings"

/** How a run is shown: an icon (never color alone), what it says, and the icon's color. */
export interface RunStatus {
  icon: LucideIcon
  label: string
  className: string
}

/** Whether ending a run now would cut something short, as the app has it (`RunInfo::in_progress`): it runs, and isn't a
 * terminal waiting at its prompt. */
export function inProgress(run: RunInfo): boolean {
  return run.state === "running" && (run.terminal === null || run.terminal.busy)
}

/** Whether a tab closes at once, rather than asking first. */
export function closesWithoutConfirmation(run: RunInfo): boolean {
  return !inProgress(run) || run.ongoing
}

/** A tab's state: its run's, or a terminal at its prompt. */
export function tabStatus(run: RunInfo): RunStatus {
  if (run.state === "running" && !inProgress(run)) {
    return { icon: SquareTerminal, label: strings.terminals.idle, className: "text-fg-muted" }
  }
  return runStatus(run.state, run.exitCode, run.needsInput)
}

/** A tab's hover text: its title and state, and the folder a terminal is in. */
export function tabHint(run: RunInfo): string {
  const lines = [run.title, tabStatus(run).label]
  if (run.terminal) lines.push(run.terminal.folder)
  else if (run.state === "running" && run.ongoing) lines.push(strings.runs.ongoingHint)
  return lines.join("\n")
}

/** A run's state, in progress or as it ended, for its tab, its row and the details. */
export function runStatus(state: RunState | RunOutcome, exitCode: number | null, needsInput = false): RunStatus {
  if (needsInput) return { icon: MessageCircleQuestionMark, label: strings.runs.needsInput, className: "text-warning" }
  switch (state) {
    case "running":
      return { icon: Loader2, label: strings.runs.running, className: "animate-spin text-fg-muted" }
    case "succeeded":
      return { icon: CircleCheck, label: strings.runs.succeeded, className: "text-success" }
    case "failed":
      return { icon: CircleX, label: strings.runs.failed(exitCode), className: "text-danger" }
    case "stopped":
      return { icon: CircleStop, label: strings.runs.stopped, className: "text-fg-muted" }
    case "detached":
      return { icon: CircleArrowOutUpRight, label: strings.runs.started, className: "text-fg-muted" }
    case "cancelled":
      return { icon: CircleSlash, label: strings.runs.cancelled, className: "text-fg-muted" }
  }
}
