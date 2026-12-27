import { runStatus } from "../runStatus"
import { strings } from "../strings"
import { Tooltip } from "./Tooltip"

/** Says a script's run waits for an answer typed in its terminal, in place of its last run on its row or card. */
export function NeedsInputBadge() {
  const { icon: Icon, label } = runStatus("running", null, true)
  return (
    <Tooltip label={strings.runs.needsInputHint}>
      <span className="flex shrink-0 items-center gap-1 rounded bg-warning/15 px-1.5 py-px text-[11px] leading-4 font-medium whitespace-nowrap text-warning">
        <Icon size={12} aria-hidden="true" />
        {label}
      </span>
    </Tooltip>
  )
}
