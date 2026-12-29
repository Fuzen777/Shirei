import { useState } from "react"
import { useQuery, useQueryClient } from "@tanstack/react-query"
import type { AppInfo } from "./bindings/AppInfo"
import type { BackgroundSettings } from "./bindings/BackgroundSettings"
import type { Shortcut } from "./bindings/Shortcut"
import type { ShortcutTarget } from "./bindings/ShortcutTarget"
import { backgroundOptions, changeShortcut, queryKeys, saveBackgroundOptions } from "./api"
import { describeShortcutError, describeUnexpected, type ErrorDescription } from "./errors"
import { strings } from "./strings"

/** Settings → Background, as the settings and the first run's steps show it, and the ways to change it. A change that
 * fails leaves the settings as they were and says why in `error`. */
export function useBackground() {
  const queryClient = useQueryClient()
  /** Shirei Dev never registers itself among Windows' startup apps (AGENTS.md → Dev and Release Builds). */
  const canStartWithWindows = !queryClient.getQueryData<AppInfo>(queryKeys.appInfo)?.isDev
  const options = useQuery({ queryKey: queryKeys.background, queryFn: backgroundOptions }).data
  const [error, setError] = useState<ErrorDescription | null>(null)
  /** Why the search bar's last keys were refused, which its own field shows. */
  const [searchError, setSearchError] = useState<ErrorDescription | null>(null)

  /** The same, for a new terminal's keys. */
  const [terminalError, setTerminalError] = useState<ErrorDescription | null>(null)

  const saved = (settings: BackgroundSettings) => {
    setError(null)
    setSearchError(null)
    setTerminalError(null)
    queryClient.setQueryData(queryKeys.background, settings)
  }

  const swapShortcut = async (target: ShortcutTarget, shortcut: Shortcut | null): Promise<boolean> => {
    try {
      saved(await changeShortcut(target, shortcut))
      return true
    } catch (failure) {
      const refused = describeShortcutError(failure)
      if (target === "window") setError(refused)
      else if (target === "searchBar") setSearchError(refused)
      else setTerminalError(refused)
      return false
    }
  }
  const setShortcut = (shortcut: Shortcut | null) => swapShortcut("window", shortcut)
  const setSearchShortcut = (shortcut: Shortcut | null) => swapShortcut("searchBar", shortcut)
  const setTerminalShortcut = (shortcut: Shortcut | null) => swapShortcut("terminal", shortcut)

  const save = async (changes: Partial<Pick<BackgroundSettings, "startWithWindows" | "setupDone" | "startTab">>) => {
    if (!options) return
    try {
      saved(await saveBackgroundOptions({ ...options, ...changes }))
    } catch (failure) {
      setError({ message: strings.background.notSaved, detail: describeUnexpected(failure).detail })
    }
  }

  return {
    options,
    canStartWithWindows,
    error,
    searchError,
    terminalError,
    clearError: () => setError(null),
    setShortcut,
    setSearchShortcut,
    setTerminalShortcut,
    save,
  }
}
