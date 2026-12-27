import { useCallback, useEffect, useRef, useState } from "react"
import { useQueryClient } from "@tanstack/react-query"
import {
  closeRun,
  insertIntoTerminal,
  listRuns,
  onElevatedRunEnded,
  onRegistryChanged,
  onRunChanged,
  onRunClosed,
  onSearchBarRan,
  openTerminal,
  queryKeys,
  restartRun,
  runCommandLine,
  runEntry,
  stopRun,
  undoRegistry,
} from "./api"
import type { EntryKey } from "./bindings/EntryKey"
import type { RunId } from "./bindings/RunId"
import type { RunInfo } from "./bindings/RunInfo"
import type { RunRequest } from "./bindings/RunRequest"
import type { RunStart } from "./bindings/RunStart"
import type { TerminalPlace } from "./bindings/TerminalPlace"
import { disposeTerminal, reattachTerminal, setNeedsInput } from "./terminals"

/** The runs list with `run` in it, in place of its earlier state, or at the end when it's new. */
export function withRun(runs: RunInfo[], run: RunInfo): RunInfo[] {
  const index = runs.findIndex(({ id }) => id === run.id)
  if (index === -1) return [...runs, run]
  return runs.map((current, position) => (position === index ? run : current))
}

/** The active tab after closing `closed`: keeps the current one if another tab closed, else picks the neighbor. */
export function nextActiveRunAfterClose(
  runs: readonly RunInfo[],
  activeRun: RunId | null,
  closed: RunId,
): RunId | null {
  if (activeRun !== closed) return activeRun
  const index = runs.findIndex(({ id }) => id === closed)
  const remaining = runs.filter(({ id }) => id !== closed)
  if (remaining.length === 0) return null
  return remaining[Math.min(Math.max(index, 0), remaining.length - 1)]?.id ?? null
}

/** The app's runs as the terminal panel shows them, the tab shown, and what can be done to them. */
export function useRuns() {
  const queryClient = useQueryClient()
  const [runs, setRuns] = useState<RunInfo[]>([])
  const [activeRun, setActiveRun] = useState<RunId | null>(null)
  // Each terminal lights the question its run waits on.
  useEffect(() => {
    for (const { id, needsInput } of runs) setNeedsInput(id, needsInput)
  }, [runs])
  const closedIds = useRef(new Set<RunId>())
  const runsRef = useRef(runs)
  useEffect(() => {
    runsRef.current = runs
  }, [runs])

  /** Drops a closed run's tab and terminal, showing the tab beside it if it was the one shown. */
  const forget = useCallback((run: RunId) => {
    closedIds.current.add(run)
    disposeTerminal(run)
    const snapshot = runsRef.current
    setRuns((list) => list.filter(({ id }) => id !== run))
    setActiveRun((active) => nextActiveRunAfterClose(snapshot, active, run))
  }, [])

  useEffect(() => {
    let current = true
    // Runs outlive the page (a reload in development): they come back as tabs.
    void listRuns().then((list) => {
      if (!current) return
      setRuns(list)
      setActiveRun((active) => active ?? list.at(-1)?.id ?? null)
    })
    const refreshEntries = () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.entries })
      void queryClient.invalidateQueries({ queryKey: queryKeys.entryDetails })
    }
    const listening = onRunChanged((run) => {
      if (!closedIds.current.has(run.id)) setRuns((list) => withRun(list, run))
      // The app records an entry's run before it tells of it: its row, Recent, Most Used and its details read it again.
      if (run.entry !== null) refreshEntries()
    })
    const listeningToClosed = onRunClosed((run) => {
      forget(run.id)
      if (run.entry !== null) refreshEntries()
    })
    // A registry file's status and Undo Last Apply change once its import or undo ended; a run in an administrator's
    // window ends with no `run-changed`.
    const listeningToRegistry = onRegistryChanged(refreshEntries)
    const listeningToWindows = onElevatedRunEnded(refreshEntries)
    // The search bar runs entries without this window: a tab it used again needs its terminal attached again, and a run
    // with no tab ends with no `run-changed`.
    const listeningToSearchBar = onSearchBarRan((reusedRun) => {
      if (reusedRun !== null) reattachTerminal(reusedRun)
      refreshEntries()
    })
    return () => {
      current = false
      for (const unlistening of [
        listening,
        listeningToClosed,
        listeningToRegistry,
        listeningToWindows,
        listeningToSearchBar,
      ]) {
        void unlistening.then((unlisten) => unlisten())
      }
    }
  }, [queryClient, forget])

  /** Shows what a start did: a tab becomes the one shown. With no tab (Detached, an administrator's window, a declined
   * prompt), the rows and details read the history again, since no `run-changed` follows. */
  const show = useCallback(
    (started: RunStart): RunStart => {
      if (started.kind !== "tab") {
        void queryClient.invalidateQueries({ queryKey: queryKeys.entries })
        void queryClient.invalidateQueries({ queryKey: queryKeys.entryDetails })
        return started
      }
      const { run, reused } = started
      setRuns((list) => withRun(list, run))
      setActiveRun(run.id)
      if (reused) reattachTerminal(run.id)
      return started
    },
    [queryClient],
  )

  /** Runs an entry, or shows its run in progress. Gives what the run did. */
  const startEntry = useCallback(async (request: RunRequest) => show(await runEntry(request)), [show])

  /** Undoes a registry file's latest import, in a tab named `title`. */
  const startUndo = useCallback(
    async (entry: EntryKey, title: string) => show(await undoRegistry(entry, title)),
    [show],
  )

  const startCommandLine = useCallback(async (text: string) => {
    const run = await runCommandLine(text)
    setRuns((list) => withRun(list, run))
    setActiveRun(run.id)
  }, [])

  const stop = useCallback((run: RunId) => void stopRun(run), [])

  const rerun = useCallback(async (run: RunId) => {
    const restarted = await restartRun(run)
    setRuns((list) => withRun(list, restarted))
    reattachTerminal(run)
  }, [])

  const close = useCallback(
    async (run: RunId) => {
      closedIds.current.add(run)
      await closeRun(run)
      forget(run)
    },
    [forget],
  )

  /** Shows a regular terminal's tab, new or not. */
  const showTerminalTab = useCallback((run: RunInfo) => {
    // What the app said of it since is newer than what opening it answered.
    setRuns((list) => (list.some(({ id }) => id === run.id) ? list : [...list, run]))
    setActiveRun(run.id)
  }, [])

  /** Opens a regular terminal at `place`. */
  const startTerminal = useCallback(
    async (place: TerminalPlace) => showTerminalTab(await openTerminal(place)),
    [showTerminalTab],
  )

  /** Types an entry's command in the terminal `run`, or in a new one when it's null or busy. Gives the one used. */
  const insertCommand = useCallback(
    async (entry: EntryKey, typedArguments: string | null, run: RunId | null) => {
      const used = await insertIntoTerminal(entry, typedArguments, run)
      showTerminalTab(used)
      return used.id
    },
    [showTerminalTab],
  )

  return {
    runs,
    activeRun,
    setActiveRun,
    startEntry,
    startUndo,
    startCommandLine,
    startTerminal,
    insertCommand,
    stop,
    rerun,
    close,
  }
}
