import type { StartTab } from "../bindings/StartTab"
import { strings } from "../strings"
import { CAN_START_WITH_WINDOWS, useBackground } from "../useBackground"
import { useVirtualFolders } from "../useLibrary"
import { Card } from "./Card"
import { Checkbox, Field, SelectInput } from "./Field"
import { Section } from "./Section"
import { SegmentedControl } from "./SegmentedControl"
import { ShortcutField } from "./ShortcutField"

/** Settings → Background: the window's, the search bar's and a new terminal's shortcuts, Start with Windows and the start tab, each saved the moment it changes. */
export function BackgroundSection() {
  const background = useBackground()
  const options = background.options
  if (!options) return null
  return (
    <Section title={strings.background.title}>
      <Card className="flex flex-col gap-4 p-4">
        <div className="flex flex-col gap-1.5">
          <span className="font-medium">{strings.background.shortcut}</span>
          <ShortcutField
            label={strings.background.shortcut}
            shortcut={options.shortcut}
            onChange={background.setShortcut}
            error={background.error}
          />
          <p className="text-xs text-fg-muted">{strings.background.shortcutHint}</p>
        </div>
        <div className="flex flex-col gap-1.5">
          <span className="font-medium">{strings.background.searchShortcut}</span>
          <ShortcutField
            label={strings.background.searchShortcut}
            shortcut={options.searchShortcut}
            onChange={background.setSearchShortcut}
            error={background.searchError}
          />
          <p className="text-xs text-fg-muted">{strings.background.searchShortcutHint}</p>
        </div>
        <div className="flex flex-col gap-1.5">
          <span className="font-medium">{strings.background.terminalShortcut}</span>
          <ShortcutField
            label={strings.background.terminalShortcut}
            shortcut={options.terminalShortcut}
            onChange={background.setTerminalShortcut}
            error={background.terminalError}
          />
          <p className="text-xs text-fg-muted">{strings.background.terminalShortcutHint}</p>
        </div>
        <div className="flex flex-col gap-1.5">
          <Checkbox
            label={strings.background.startWithWindows}
            checked={options.startWithWindows}
            disabled={!CAN_START_WITH_WINDOWS}
            onChange={(startWithWindows) => void background.save({ startWithWindows })}
          />
          <p className="text-xs text-fg-muted">
            {CAN_START_WITH_WINDOWS ? strings.background.startWithWindowsHint : strings.background.startWithWindowsDevelopment}
          </p>
        </div>
        <StartTabField startTab={options.startTab} onChange={(startTab) => void background.save({ startTab })} />
      </Card>
    </Section>
  )
}

interface StartTabFieldProps {
  startTab: StartTab
  onChange: (startTab: StartTab) => void
}

/** What the list shows when the app starts; Virtual Folder adds the list of folders to pick from. */
function StartTabField({ startTab, onChange }: StartTabFieldProps) {
  const text = strings.background
  const virtualFolders = useVirtualFolders().data ?? []
  const chosenFolder =
    startTab.kind === "virtualFolder" ? virtualFolders.find((folder) => folder.id === startTab.id) : undefined
  const noFolders = virtualFolders.length === 0

  const chooseKind = (kind: StartTab["kind"]) => {
    if (kind !== "virtualFolder") onChange({ kind })
    else if (!noFolders) onChange({ kind, id: virtualFolders[0].id })
  }

  return (
    <Field label={text.startTab} hint={text.startTabHint}>
      <SegmentedControl
        label={text.startTab}
        options={[
          { value: "all", label: text.startTabs.all },
          { value: "favorites", label: text.startTabs.favorites },
          { value: "recent", label: text.startTabs.recent },
          {
            value: "virtualFolder",
            label: text.startTabs.virtualFolder,
            hint: noFolders ? text.noVirtualFolders : undefined,
            disabled: noFolders,
          },
          { value: "lastUsed", label: text.startTabs.lastUsed },
        ]}
        value={startTab.kind}
        onChange={chooseKind}
      />
      {startTab.kind === "virtualFolder" && !noFolders && (
        <SelectInput
          aria-label={text.startFolder}
          className="w-64"
          value={chosenFolder?.id ?? ""}
          onChange={(event) => onChange({ kind: "virtualFolder", id: event.target.value })}
        >
          {!chosenFolder && (
            <option value="" disabled>
              {text.chooseStartFolder}
            </option>
          )}
          {virtualFolders.map((folder) => (
            <option key={folder.id} value={folder.id}>
              {folder.name}
            </option>
          ))}
        </SelectInput>
      )}
    </Field>
  )
}
