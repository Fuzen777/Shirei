import type { Entry } from "./bindings/Entry"
import { canRun } from "./providers"
import { searchEntries } from "./search"
import { compareFor, recentEntries } from "./sort"

/** The most results the search bar lists: past that, another word finds it sooner than scrolling. */
export const MOST_RESULTS = 30

/** What the search bar lists: the scripts run lately until something is typed, then the best matches. Never a hidden
 * entry, nor one with nothing to run. */
export function searchBarEntries(entries: readonly Entry[], query: string): Entry[] {
  const runnable = entries.filter((entry) => !entry.hidden && canRun(entry))
  if (query.trim() === "") return recentEntries(runnable)
  return searchEntries(runnable, query, compareFor("recent")).slice(0, MOST_RESULTS)
}

/** The row after (`step` 1) or before (`step` -1) `position`, going round. */
export function nextRow(position: number, step: 1 | -1, count: number): number {
  return count === 0 ? 0 : (position + step + count) % count
}
