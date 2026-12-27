import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react"
import { useQueryClient } from "@tanstack/react-query"
import { Search, Star } from "lucide-react"
import { hideSearchBar, onRunChanged, onSearchBarShown, queryKeys, resizeSearchBar, runFromSearchBar } from "../api"
import type { Entry } from "../bindings/Entry"
import { describeEntryError, type ErrorDescription } from "../errors"
import { providerDefaultIcon, resolveEntryVisual } from "../icons"
import { entryId } from "../places"
import { entryTitle } from "../search"
import { nextRow, searchBarEntries } from "../searchBar"
import { strings } from "../strings"
import { useEntries } from "../useLibrary"
import { useNow } from "../useNow"
import { EntryIcon } from "./EntryIcon"
import { EntryText, LastRun } from "./EntryRow"
import { StatusMessage } from "./StatusMessage"
import { classes } from "./styles"

/** How often the rows' "3 min ago" is brought up to date. */
const TIME_AGO_INTERVAL_MS = 30_000

/** The DOM id of the list, and of a row in it. */
const LIST_ID = "search-bar-list"
const rowId = (position: number) => `search-bar-row-${position}`

/**
 * The search bar over any app: a field with the scripts run lately under it, then what matches as it's typed in. The
 * keyboard stays in the field. Enter or a click runs a script without opening Shirei; with Shift, Shirei opens on its
 * tab. One that asks before running wants a second press. Escape, or a click beside the bar, closes it.
 */
export function SearchBar() {
  const queryClient = useQueryClient()
  const index = useEntries().data ?? { entries: [], scanning: [], folderIcons: [] }
  const now = useNow(TIME_AGO_INTERVAL_MS)
  const [query, setQuery] = useState("")
  const [position, setPosition] = useState(0)
  /** The script whose run was asked once and wants to be asked again, by `entryId`. */
  const [armedId, setArmedId] = useState<string | null>(null)
  const [error, setError] = useState<ErrorDescription | null>(null)
  const starting = useRef(false)
  const field = useRef<HTMLInputElement>(null)
  const page = useRef<HTMLDivElement>(null)

  const shown = useMemo(() => searchBarEntries(index.entries, query), [index.entries, query])
  const current = Math.min(position, Math.max(shown.length - 1, 0))
  const searching = query.trim() !== ""

  useEffect(() => {
    // Runs change Recent: followed while the bar is away, so it opens on the current list. Opening reads it again for
    // the runs with no tab, which nothing tells of.
    const refreshEntries = () => void queryClient.invalidateQueries({ queryKey: queryKeys.entries })
    const listeningToRuns = onRunChanged((run) => {
      if (run.entry !== null) refreshEntries()
    })
    const listening = onSearchBarShown((open) => {
      if (open) {
        field.current?.focus()
        refreshEntries()
        return
      }
      // Once it's gone, so it never opens on the last search.
      setQuery("")
      setPosition(0)
      setArmedId(null)
      setError(null)
    })
    return () => {
      for (const unlistening of [listening, listeningToRuns]) void unlistening.then((unlisten) => unlisten())
    }
  }, [queryClient])

  // The window is as tall as the bar, so what is under it can be clicked.
  useEffect(() => {
    const element = page.current
    if (!element) return
    const observer = new ResizeObserver(() => void resizeSearchBar(Math.ceil(element.getBoundingClientRect().height)))
    observer.observe(element)
    return () => observer.disconnect()
  }, [])

  useEffect(() => {
    document.getElementById(rowId(current))?.scrollIntoView({ block: "nearest" })
  }, [current, shown])

  const moveTo = (next: number) => {
    setPosition(next)
    setArmedId(null)
  }

  const run = async (entry: Entry, open: boolean) => {
    if (starting.current) return
    const id = entryId(entry.key)
    if (entry.confirm && armedId !== id) {
      setArmedId(id)
      return
    }
    starting.current = true
    setArmedId(null)
    setError(null)
    try {
      await runFromSearchBar({ entry: entry.key, arguments: null, whenRunning: null, title: entryTitle(entry) }, open)
    } catch (failure) {
      setError(describeEntryError(failure))
    } finally {
      starting.current = false
    }
  }

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return
    switch (event.key) {
      case "ArrowDown":
        moveTo(nextRow(current, 1, shown.length))
        break
      case "ArrowUp":
        moveTo(nextRow(current, -1, shown.length))
        break
      case "Enter":
        // Held down, it would confirm by itself.
        if (!event.repeat && shown[current]) void run(shown[current], event.shiftKey)
        break
      case "Escape":
        void hideSearchBar()
        break
      default:
        return
    }
    event.preventDefault()
  }

  return (
    // The room around the bar holds its shadow.
    <div
      ref={page}
      className="px-6 pt-4 pb-10"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) void hideSearchBar()
      }}
    >
      <div className="overflow-hidden rounded-xl border border-line-strong bg-bg shadow-xl">
        <div className="flex h-12 items-center gap-2.5 px-3.5 text-fg-muted">
          <Search size={17} aria-hidden className="shrink-0" />
          <input
            ref={field}
            autoFocus
            role="combobox"
            aria-expanded={shown.length > 0}
            aria-controls={LIST_ID}
            aria-activedescendant={shown.length > 0 ? rowId(current) : undefined}
            aria-label={strings.searchBar.placeholder}
            placeholder={strings.searchBar.placeholder}
            spellCheck={false}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value)
              setError(null)
              moveTo(0)
            }}
            onKeyDown={onKeyDown}
            className="min-w-0 flex-1 bg-transparent text-[15px] text-fg outline-none placeholder:text-fg-muted"
          />
        </div>
        {error && (
          <div className="border-t border-line px-3.5 py-2.5">
            <StatusMessage tone="danger" message={error.message} detail={error.detail} />
          </div>
        )}
        {shown.length === 0 ? (
          <p className="border-t border-line p-4 text-center text-[13px] text-fg-muted">
            {searching ? strings.searchBar.noMatches : strings.searchBar.nothingRecent}
          </p>
        ) : (
          <>
            {/* A press on a row leaves the keyboard in the field. */}
            <div
              className="max-h-[22rem] overflow-y-auto border-t border-line p-1.5"
              onMouseDown={(event) => event.preventDefault()}
            >
              {!searching && (
                <p className="px-3 pt-1 pb-1 text-xs font-medium text-fg-muted">{strings.searchBar.recent}</p>
              )}
              <ul id={LIST_ID} role="listbox" aria-label={strings.searchBar.results}>
                {shown.map((entry, row) => (
                  <Row
                    key={entryId(entry.key)}
                    id={rowId(row)}
                    entry={entry}
                    visual={resolveEntryVisual(entry, index.folderIcons, false)}
                    selected={row === current}
                    confirming={armedId === entryId(entry.key)}
                    now={now}
                    onRun={(open) => {
                      setPosition(row)
                      void run(entry, open)
                    }}
                  />
                ))}
              </ul>
            </div>
            <div className="flex justify-end gap-3.5 border-t border-line px-3.5 py-1.5 text-xs text-fg-muted">
              <KeyHint keys={[strings.searchBar.keys.enter]}>{strings.searchBar.run}</KeyHint>
              <KeyHint keys={[strings.searchBar.keys.shift, strings.searchBar.keys.enter]}>
                {strings.searchBar.runAndOpen}
              </KeyHint>
              <KeyHint keys={[strings.searchBar.keys.escape]}>{strings.searchBar.close}</KeyHint>
            </div>
          </>
        )}
      </div>
    </div>
  )
}

interface RowProps {
  id: string
  entry: Entry
  visual: ReturnType<typeof resolveEntryVisual>
  selected: boolean
  confirming: boolean
  now: number
  /** Runs it; with `open`, Shirei then opens on it. */
  onRun: (open: boolean) => void
}

function Row({ id, entry, visual, selected, confirming, now, onRun }: RowProps) {
  return (
    <li
      id={id}
      role="option"
      aria-selected={selected}
      onClick={(event) => onRun(event.shiftKey)}
      className={classes(
        "flex cursor-default items-center gap-3 rounded-md px-3 py-1.5",
        selected ? "bg-input-hover" : "hover:bg-input",
      )}
    >
      <EntryIcon
        icon={visual.primary}
        subBadge={visual.subBadge}
        fallbackIcon={providerDefaultIcon(entry.provider)}
        provider={entry.provider}
        size="sm"
      />
      <EntryText entry={entry} />
      {entry.favorite && (
        <Star size={13} fill="currentColor" aria-label={strings.places.favorites} className="shrink-0 text-accent" />
      )}
      {confirming ? (
        <span role="status" className="shrink-0 text-xs font-medium text-danger">
          {strings.searchBar.confirm}
        </span>
      ) : (
        <LastRun entry={entry} now={now} />
      )}
    </li>
  )
}

function KeyHint({ keys, children }: { keys: string[]; children: ReactNode }) {
  return (
    <span className="flex items-center gap-1">
      {keys.map((key) => (
        <kbd key={key} className="rounded bg-input px-1.5 font-sans text-[11px] text-fg-secondary">
          {key}
        </kbd>
      ))}
      {children}
    </span>
  )
}
