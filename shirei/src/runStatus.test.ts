import { describe, expect, it } from "vitest"
import type { RunInfo } from "./bindings/RunInfo"
import type { TerminalInfo } from "./bindings/TerminalInfo"
import { closesWithoutConfirmation, inProgress, tabHint, tabStatus } from "./runStatus"

function makeRun(terminal: TerminalInfo | null, changes: Partial<RunInfo> = {}): RunInfo {
  return {
    id: 1,
    title: "Shirei",
    entry: null,
    arguments: "",
    state: "running",
    startedAt: 0,
    endedAt: null,
    exitCode: null,
    elevated: false,
    ongoing: false,
    needsInput: false,
    terminal,
    ...changes,
  }
}

const idle: TerminalInfo = { folder: "C:\\Apps\\Shirei", command: null, busy: false }
const busy: TerminalInfo = { ...idle, command: "npm run dev", busy: true }

describe("a tab", () => {
  it("closes at once for a terminal at its prompt, not for one running something", () => {
    expect(inProgress(makeRun(idle))).toBe(false)
    expect(closesWithoutConfirmation(makeRun(idle))).toBe(true)
    expect(inProgress(makeRun(busy))).toBe(true)
    expect(closesWithoutConfirmation(makeRun(busy))).toBe(false)
  })

  it("closes at once for a finished or ongoing script, not for another in progress", () => {
    expect(closesWithoutConfirmation(makeRun(null))).toBe(false)
    expect(closesWithoutConfirmation(makeRun(null, { ongoing: true }))).toBe(true)
    expect(closesWithoutConfirmation(makeRun(null, { state: "succeeded" }))).toBe(true)
  })

  it("says a terminal is ready, running or asking, and where it is", () => {
    expect(tabStatus(makeRun(idle)).label).toBe("Ready")
    expect(tabStatus(makeRun(busy)).label).toBe("Running")
    expect(tabStatus(makeRun(busy, { needsInput: true })).label).toBe("Needs Input")
    expect(tabHint(makeRun(idle))).toBe("Shirei\nReady\nC:\\Apps\\Shirei")
  })
})
