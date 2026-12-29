import { useState } from "react"
import { useQuery, useQueryClient } from "@tanstack/react-query"
import { DataLocationRow, WhatsNewAboutCard } from "@fuzen/ui/react"
import { getAppInfo, moveDataLocation, openDataFolder, openExternalUrl, queryKeys, releasePageOf } from "../api"
import { describeUnexpected, type ErrorDescription } from "../errors"
import { useIdentity } from "../identity"
import { strings } from "../strings"
import { useShireiUpdater } from "../UpdaterContext"
import { useWhatsNew } from "../useWhatsNew"
import { Section } from "./Section"
import { StatusMessage } from "./StatusMessage"

const text = strings.about

/** Settings → About: unified version/updates card and data location switcher. */
export function AboutSection({ onOpenWhatsNew }: { onOpenWhatsNew: () => void }) {
  const queryClient = useQueryClient()
  const identity = useIdentity()
  const { data: appInfo } = useQuery({
    queryKey: queryKeys.appInfo,
    queryFn: getAppInfo,
    initialData: () => queryClient.getQueryData(queryKeys.appInfo),
  })
  const whatsNew = useWhatsNew(appInfo?.version)
  const {
    controller: updater,
    openOffer,
    safeApplyUpdate,
    safeRepairInstall,
    safeSwitchToPortable,
    confirmBeforeRestart,
  } = useShireiUpdater()
  const [movingData, setMovingData] = useState(false)
  const [dataLocationError, setDataLocationError] = useState<string | null>(null)
  const [error, setError] = useState<ErrorDescription | null>(null)

  const open = async () => {
    setError(null)
    try {
      await openDataFolder()
    } catch (failure) {
      setError({ ...describeUnexpected(failure), message: text.notOpened })
    }
  }

  const handleMoveData = async (toLocal: boolean) => {
    setDataLocationError(null)
    const confirmed = await confirmBeforeRestart("move")
    if (!confirmed) return
    setMovingData(true)
    try {
      await moveDataLocation(toLocal)
    } catch (failure) {
      setDataLocationError(describeUnexpected(failure).message)
      setMovingData(false)
    }
  }

  return (
    <Section title={text.title}>
      <WhatsNewAboutCard
        appName={identity.name}
        appIcon={identity.icon}
        version={appInfo?.version ?? ""}
        hasUnseen={whatsNew.hasUnseen}
        autoOpen={whatsNew.options?.autoOpen ?? true}
        onOpenWhatsNew={onOpenWhatsNew}
        onToggleAutoOpen={(autoOpen) => void whatsNew.setAutoOpen(autoOpen)}
        updater={
          updater?.snapshot && !identity.isDev
            ? {
                snapshot: updater.snapshot,
                idleActivityDetail: strings.updater.idleActivityDetail,
                onCheckNow: () => void updater.checkNow(),
                onViewUpdate: openOffer,
                onDownloadAndInstall: () => void updater.download(),
                onCancelDownload: () => void updater.cancel(),
                onRestartToUpdate: () => void safeApplyUpdate(),
                onRetry: () => void updater.download(),
                onOpenReleasePage: () => {
                  const target = updater.snapshot?.targetVersion
                  if (target) void openExternalUrl(releasePageOf(target))
                },
                onSwitchToPortable: () => safeSwitchToPortable(),
                onRepairInstallation: () => safeRepairInstall(),
                onChangeMode: (mode) => void updater.setMode(mode),
              }
            : undefined
        }
      />
      {appInfo && (
        <DataLocationRow
          state={{
            dataLocation: appInfo.dataLocation === "local" ? "local" : "appdata",
            canUseLocalData: appInfo.canUseLocalData,
            dataFolder: appInfo.dataFolder,
            otherDataFolder: appInfo.otherDataFolder,
            readOnlyReason: appInfo.readOnlyReason ?? null,
          }}
          busy={movingData}
          error={dataLocationError}
          openFolderLabel={text.openDataFolder}
          onOpenFolder={() => void open()}
          onMoveData={(toLocal) => void handleMoveData(toLocal)}
        />
      )}
      {error && <StatusMessage tone="danger" message={error.message} detail={error.detail} />}
    </Section>
  )
}
