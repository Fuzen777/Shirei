import { describe, expect, it } from "vitest"
import type { Place } from "./places"
import { readLastPlace, saveLastPlace, startPlace } from "./startPlace"

function memoryStorage(initial?: string) {
  let stored = initial ?? null
  return {
    getItem: () => stored,
    setItem: (_key: string, value: string) => {
      stored = value
    },
  }
}

const project: Place = { kind: "folder", root: "a", folders: ["Apps", "Tsundoku"] }

describe("startPlace", () => {
  it("opens the chosen tab whatever was used last", () => {
    expect(startPlace({ kind: "all" }, project)).toEqual({ kind: "all" })
    expect(startPlace({ kind: "favorites" }, project)).toEqual({ kind: "favorites" })
    expect(startPlace({ kind: "recent" }, null)).toEqual({ kind: "recent" })
    expect(startPlace({ kind: "virtualFolder", id: "vf000001" }, project)).toEqual({ kind: "virtualFolder", id: "vf000001" })
  })

  it("opens the last used place, or every entry after Running or with none remembered", () => {
    expect(startPlace({ kind: "lastUsed" }, project)).toEqual(project)
    expect(startPlace({ kind: "lastUsed" }, { kind: "running" })).toEqual({ kind: "all" })
    expect(startPlace({ kind: "lastUsed" }, null)).toEqual({ kind: "all" })
  })
})

describe("the last used place", () => {
  it("comes back as saved", () => {
    const places: Place[] = [{ kind: "all" }, { kind: "recent" }, { kind: "virtualFolder", id: "vf000001" }, project]
    for (const place of places) {
      const storage = memoryStorage()
      saveLastPlace(place, storage)
      expect(readLastPlace(storage)).toEqual(place)
    }
  })

  it("is none when nothing or something unreadable is stored", () => {
    for (const stored of [undefined, "{", "null", '{"kind":"other"}', '{"kind":"virtualFolder"}', '{"kind":"folder","root":"a","folders":[1]}']) {
      expect(readLastPlace(memoryStorage(stored))).toBeNull()
    }
  })
})
