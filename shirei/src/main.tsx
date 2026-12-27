import { StrictMode } from "react"
import { createRoot } from "react-dom/client"
import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { attachTooltipHost, registerChangelogIcons } from "@fuzen/ui/core"
import { ToastOverlay } from "@fuzen/ui/tauri/react"
import changelogIcons from "virtual:fuzen-changelog-icons"
import { App } from "./App"
import { SearchBar } from "./components/SearchBar"
import { NotificationProvider } from "./components/NotificationProvider"
import {
  appearanceOptions,
  backgroundOptions,
  getAppInfo,
  notificationOptions,
  onAppearanceChanged,
  onSystemThemeChanged,
  queryKeys,
} from "./api"
import { prefersReducedMotion } from "./motion"
import { limitPageMenu } from "./shortcuts"
import { readLastPlace, startPlace } from "./startPlace"
import { configureTerminals } from "./terminals"
import { applyAppearance, applySystemTheme } from "./theme"
import "./index.css"

/** Which of the app's windows this page is in; none for the main one. */
const windowName = new URLSearchParams(window.location.search).get("window")

/** Gives one of the app's small windows the saved appearance, and keeps it current. */
async function styleSmallWindow(name: string) {
  document.documentElement.dataset.window = name
  const [appInfo, appearance] = await Promise.all([getAppInfo(), appearanceOptions()])
  applySystemTheme(appInfo.systemTheme)
  applyAppearance(appearance, appInfo)
  void onSystemThemeChanged(applySystemTheme)
  void onAppearanceChanged((next) => applyAppearance(next, appInfo))
}

if (windowName === "search-bar") {
  await styleSmallWindow(windowName)
  limitPageMenu()
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <QueryClientProvider client={new QueryClient()}>
        <SearchBar />
      </QueryClientProvider>
    </StrictMode>,
  )
} else if (windowName === "fuzen-toasts") {
  await styleSmallWindow(windowName)
  attachTooltipHost()

  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <ToastOverlay reducedMotion={prefersReducedMotion()} manageTooltips={false} />
    </StrictMode>,
  )
} else {
  const queryClient = new QueryClient()
  registerChangelogIcons(changelogIcons)

  // Read before the first render: the page's colors, backdrop, notification preferences and start tab depend on saved settings.
  const [appInfo, appearance, notifications, background] = await Promise.all([
    getAppInfo(),
    appearanceOptions(),
    notificationOptions(),
    backgroundOptions(),
  ])
  queryClient.setQueryData(queryKeys.appInfo, appInfo)
  queryClient.setQueryData(queryKeys.appearance, appearance)
  queryClient.setQueryData(queryKeys.notifications, notifications)
  queryClient.setQueryData(queryKeys.background, background)
  configureTerminals(appInfo.windowsBuild)
  applySystemTheme(appInfo.systemTheme)
  applyAppearance(appearance, appInfo)
  void onSystemThemeChanged(applySystemTheme)

  limitPageMenu()
  // For the shared title bar's buttons, which carry their tooltip in `data-tooltip`. The app's own use `Tooltip`.
  attachTooltipHost()

  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <NotificationProvider>
          <App initialPlace={startPlace(background.startTab, readLastPlace())} />
        </NotificationProvider>
      </QueryClientProvider>
    </StrictMode>,
  )
}
