import { createContext, useContext } from "react"
import type { FuzenUpdaterController } from "@fuzen/ui/tauri/react"

export type RestartAction = "update" | "repair" | "move"

export interface ShireiUpdaterContextValue {
  controller: FuzenUpdaterController | null
  openOffer: () => void
  safeApplyUpdate: () => Promise<void>
  safeRepairInstall: () => Promise<void>
  safeSwitchToPortable: () => Promise<void>
  confirmBeforeRestart: (action: RestartAction) => Promise<boolean>
}

export const UpdaterContext = createContext<ShireiUpdaterContextValue>({
  controller: null,
  openOffer: () => {},
  safeApplyUpdate: async () => {},
  safeRepairInstall: async () => {},
  safeSwitchToPortable: async () => {},
  confirmBeforeRestart: async () => true,
})

export function useShireiUpdater(): ShireiUpdaterContextValue {
  return useContext(UpdaterContext)
}
