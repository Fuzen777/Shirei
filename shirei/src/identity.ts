import { useQueryClient } from "@tanstack/react-query"
import devIconSvg from "../src-tauri/icons/dev/icon-dev.svg?raw"
import appIconSvg from "../src-tauri/icons/source.svg?raw"
import { queryKeys } from "./api"
import type { AppInfo } from "./bindings/AppInfo"
import { strings } from "./strings"

/** The running app's name and icon: Shirei's, or Shirei Dev's. */
export function useIdentity() {
  const isDev = useQueryClient().getQueryData<AppInfo>(queryKeys.appInfo)?.isDev ?? false
  return { isDev, name: isDev ? strings.devAppName : strings.appName, icon: isDev ? devIconSvg : appIconSvg }
}
