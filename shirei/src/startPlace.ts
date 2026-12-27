import type { StartTab } from "./bindings/StartTab"
import { ALL_ENTRIES, type Place } from "./places"

const LAST_PLACE_KEY = "shirei.lastPlace"

/** Where the list opens when the app starts (Settings → Background → Start Tab). Nothing runs yet at that point, so
 * Running opens every entry, as does Last Used with nothing remembered. */
export function startPlace(startTab: StartTab, lastPlace: Place | null): Place {
  if (startTab.kind !== "lastUsed") return startTab
  return lastPlace === null || lastPlace.kind === "running" ? ALL_ENTRIES : lastPlace
}

/** The place picked last in the sidebar, or null when none is remembered. */
export function readLastPlace(storage?: Pick<Storage, "getItem">): Place | null {
  try {
    const stored = (storage ?? localStorage).getItem(LAST_PLACE_KEY)
    return stored === null ? null : parsePlace(JSON.parse(stored))
  } catch {
    return null
  }
}

export function saveLastPlace(place: Place, storage?: Pick<Storage, "setItem">): void {
  try {
    ;(storage ?? localStorage).setItem(LAST_PLACE_KEY, JSON.stringify(place))
  } catch {
    // Not remembered: the next start opens the place remembered before, or every entry.
  }
}

function parsePlace(stored: unknown): Place | null {
  if (typeof stored !== "object" || stored === null || !("kind" in stored)) return null
  switch (stored.kind) {
    case "all":
    case "favorites":
    case "running":
    case "recent":
      return { kind: stored.kind }
    case "virtualFolder":
      return "id" in stored && typeof stored.id === "string" ? { kind: "virtualFolder", id: stored.id } : null
    case "folder": {
      if (!("root" in stored) || typeof stored.root !== "string") return null
      if (!("folders" in stored) || !Array.isArray(stored.folders)) return null
      const folders: unknown[] = stored.folders
      return folders.every((folder) => typeof folder === "string") ? { kind: "folder", root: stored.root, folders } : null
    }
    default:
      return null
  }
}
