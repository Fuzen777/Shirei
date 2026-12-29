import { useIdentity } from "../identity"
import { strings } from "../strings"

/** The app's name, top left. */
export function AppTitle() {
  const { isDev } = useIdentity()
  return (
    <div className="flex items-baseline gap-2 px-5 py-4">
      <span className="truncate text-base font-semibold">{strings.appName}</span>
      {isDev && <span className="fui-dev-pill">Dev</span>}
    </div>
  )
}
