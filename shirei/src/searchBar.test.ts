import { describe, expect, it } from "vitest"
import type { Entry } from "./bindings/Entry"
import { MOST_RESULTS, nextRow, searchBarEntries } from "./searchBar"
import { UNCONFIGURED } from "./testEntries"

function entry(name: string, changes: Partial<Entry> = {}): Entry {
  return {
    ...UNCONFIGURED,
    key: { root: "root", path: `${name}.cmd`, task: null },
    provider: "batch",
    name,
    project: [],
    subfolders: [],
    summary: "",
    description: "",
    lastRun: null,
    runCount: 0,
    ...changes,
  } as Entry
}

const ranAt = (startedAt: number) => ({ lastRun: { startedAt, outcome: "succeeded", exitCode: 0 } }) as Partial<Entry>
const names = (entries: Entry[]) => entries.map(({ name }) => name)

describe("the search bar's list", () => {
  it("holds the scripts run lately, latest first, until something is typed", () => {
    const entries = [entry("Never"), entry("Old", ranAt(1)), entry("New", ranAt(2))]
    expect(names(searchBarEntries(entries, "  "))).toEqual(["New", "Old"])
  })

  it("finds any script once something is typed, the latest run first among equals", () => {
    const entries = [entry("Check A"), entry("Check B", ranAt(1)), entry("Build")]
    expect(names(searchBarEntries(entries, "check"))).toEqual(["Check B", "Check A"])
  })

  it("leaves out hidden entries and registry files with nothing to apply", () => {
    const entries = [
      entry("Check Hidden", { hidden: true, ...ranAt(1) }),
      entry("Check Empty", { provider: "registry", registryStatus: "nothingToApply", ...ranAt(1) }),
    ]
    expect(searchBarEntries(entries, "")).toEqual([])
    expect(searchBarEntries(entries, "check")).toEqual([])
  })

  it("stops at the most results it lists", () => {
    const entries = Array.from({ length: MOST_RESULTS + 5 }, (_, index) => entry(`Check ${index}`))
    expect(searchBarEntries(entries, "check")).toHaveLength(MOST_RESULTS)
  })
})

describe("moving in the list", () => {
  it("goes round at both ends", () => {
    expect(nextRow(0, 1, 3)).toBe(1)
    expect(nextRow(2, 1, 3)).toBe(0)
    expect(nextRow(0, -1, 3)).toBe(2)
    expect(nextRow(0, 1, 0)).toBe(0)
  })
})
