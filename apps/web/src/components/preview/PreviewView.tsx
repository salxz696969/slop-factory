import { thrownErrorMessage } from "@t3tools/client-runtime/errors";

import { useAtomValue } from "@effect/atom-react";
import { scopedThreadKey } from "@t3tools/client-runtime/environment";
import { previewStreamDownloadUrl } from "@t3tools/client-runtime/preview/server-browser-stream";
import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  DEFAULT_BROWSER_PROFILE_ID,
  INCOGNITO_BROWSER_PROFILE_ID,
  FILL_PREVIEW_VIEWPORT,
  type ScopedThreadRef,
  DEFAULT_PREVIEW_ZOOM_FACTOR,
  PREVIEW_ZOOM_LEVELS,
  type PreviewAdjustInput,
} from "@t3tools/contracts";
import {
  normalizePreviewUrl,
  isPreviewUrlNormalizationError,
  resolveAddressBarInput,
  previewPdfAssetUrl,
  resolveSearchUrlTemplate,
} from "@t3tools/shared/preview";
import { msg, T, useGT, useMessages } from "gt-react";
import { useEffect, useEffectEvent, useRef, useState } from "react";

import {
  BROWSER_HISTORY_MAX_ENTRIES_PER_PROJECT,
  recordVisitForThread,
  removeUrlForThread,
  useThreadRecentHistory,
} from "~/browserHistoryStore";
import { ensureLocalApi } from "~/localApi";
import { getClientSettings } from "~/hooks/useSettings";
import { textDirection } from "~/textDirection";
import {
  previewNavStatus,
  rememberPreviewUrl,
  updatePreviewServerSnapshot,
  useThreadPreviewState,
} from "~/previewStateStore";
import {
  resolveDiscoveredServerUrl,
  resolveExternalServerUrl,
} from "~/browser/browserTargetResolver";
import { environmentCatalog } from "~/connection/catalog";
import { useEnvironmentSupportsServerBrowser } from "~/state/entities";
import { useEnvironmentHttpBaseUrl, usePrimaryEnvironmentId } from "~/state/environments";
import { previewEnvironment } from "~/state/preview";
import { usePreviewStreamAccess } from "~/state/previewStream";
import { useAtomCommand } from "~/state/use-atom-command";
import { useRightPanelStore } from "~/rightPanelStore";

import { shortcutLabelForCommand } from "~/keybindings";
import { primaryServerKeybindingsAtom } from "~/state/server";
import { previewBridge } from "./previewBridge";
import { subscribePreviewAction } from "./previewActionBus";
import { closePreviewSession } from "./closePreviewSession";
import { openPreviewSession } from "./openPreviewSession";
import { showPreviewPopup } from "./showPreviewPopup";
import { PreviewChromeRow } from "./PreviewChromeRow";
import { PreviewEmptyState } from "./PreviewEmptyState";
import { PreviewMoreMenu, type PreviewMoreMenuActions } from "./PreviewMoreMenu";
import { commitBrowserViewportChange } from "~/browser/browserViewportActions";
import { browserResponsiveViewportForToggle, useBrowserDefaults } from "~/browser/browserDefaults";
import { BrowserDeviceToolbar } from "~/browser/BrowserDeviceToolbar";
import { lockedViewportAspectRatio } from "~/browser/browserDeviceToolbarState";
import { BROWSER_DEVICE_TOOLBAR_HEIGHT } from "~/browser/browserViewportLayout";
import { useBrowserLayoutZoomFactor } from "~/browser/useBrowserLayoutZoomFactor";
import { previewRuntimeTabId } from "~/browser/previewRuntimeTabId";
import { isBrowserSettingsReadError } from "~/browser/openFileInPreview";
import { PreviewFileNotShown, PreviewUnreachable } from "./PreviewUnreachable";
import type { MessageResolver } from "~/i18n/messages";
import { Badge } from "~/components/ui/badge";
import { BrowserSurfaceSlot } from "~/browser/BrowserSurfaceSlot";
import { overPage } from "~/browser/pageCovers";
import { attachPageField } from "~/browser/tauriFocus";
import { tauriPreview } from "~/browser/tauriPages";
import {
  alternatePreviewRuntime,
  useDesktopLoadsLoopback,
  useRendersServerTabNatively,
} from "~/browser/previewRuntime";
import { ServerBrowserSurface, type ServerBrowserHandle } from "~/browser/ServerBrowserSurface";
import { cn } from "~/lib/utils";
import { useBrowserSurfaceStore } from "~/browser/browserSurfaceStore";
import { usePreviewSession } from "./usePreviewSession";
import { ZoomIndicator } from "./ZoomIndicator";
import { AgentBrowserCursor } from "./AgentBrowserCursor";
import { PreviewFindBar } from "./PreviewFindBar";
import { toastManager } from "~/components/ui/toast";
import { observeResize } from "~/lib/observeResize";
import { useOwnerWindow } from "~/lib/ownerWindow";
import { requestBrowserPageFocus } from "~/lib/workspaceFocus";
import { SharedTooltipTrigger } from "~/components/ui/shared-tooltip";

interface Props {
  threadRef: ScopedThreadRef;
  tabId?: string | null;
  configuredUrls?: ReadonlyArray<string> | undefined;
  visible: boolean;
}

function previewProfileName(
  profiles: ReadonlyArray<{ readonly id: string; readonly name: string }>,
  profileId: string,
  resolve: MessageResolver,
): string {
  return (
    profiles.find((profile) => profile.id === profileId)?.name ?? resolve(msg("Removed profile"))
  );
}

const localApi = typeof window === "undefined" ? null : ensureLocalApi();

function ServerTabFileNotShown(props: {
  readonly threadRef: ScopedThreadRef;
  readonly tabId: string;
  readonly url: string;
  readonly download: { readonly id: string; readonly fileName: string };
}) {
  const access = usePreviewStreamAccess(props.threadRef.environmentId);
  return (
    <PreviewFileNotShown
      url={props.url}
      fileName={props.download.fileName}
      downloadUrl={
        // The Tauri version has put it in the downloads.
        access && !tauriPreview
          ? previewStreamDownloadUrl(
              { access, threadId: props.threadRef.threadId, tabId: props.tabId },
              props.download.id,
            )
          : null
      }
      onOpen={() => void localApi?.shell.openExternal(props.url).catch(() => undefined)}
    />
  );
}

function focusPreviewWebview(runtimeTabId: string) {
  const page = tauriPreview
    ? `textarea[data-tauri-page-field="${CSS.escape(runtimeTabId)}"]`
    : `[data-preview-viewport="${CSS.escape(runtimeTabId)}"] webview`;
  document.querySelector<HTMLElement>(page)?.focus();
}

/** Stands for a real page of the Tauri version wherever the app looks for the focus. */
function TauriPageField({ tabId, label }: { readonly tabId: string; readonly label: string }) {
  const attach = (field: HTMLTextAreaElement) => attachPageField(tabId, field);
  return (
    <textarea
      ref={attach}
      data-browser-focus=""
      data-tauri-page-field={tabId}
      aria-label={label}
      className="sr-only"
      readOnly
    />
  );
}

function focusPreviewPage(runtimeTabId: string) {
  const active = document.activeElement;
  if (
    active &&
    active !== document.body &&
    !active.closest("[data-preview-panel-mode], [data-browser-surface-overlay]")
  ) {
    return;
  }
  focusPreviewWebview(runtimeTabId);
}

export function PreviewView({ threadRef, tabId: requestedTabId, configuredUrls, visible }: Props) {
  const gt = useGT();
  const messages = useMessages();
  const urlInputRef = useRef<HTMLInputElement | null>(null);
  const [find, setFind] = useState<{ tabId: string; requestId: number } | null>(null);
  const keybindings = useAtomValue(primaryServerKeybindingsAtom);
  const previewState = useThreadPreviewState(threadRef);
  const recentHistoryEntries = useThreadRecentHistory(
    threadRef,
    BROWSER_HISTORY_MAX_ENTRIES_PER_PROJECT,
  );
  const environmentHttpBaseUrl = useEnvironmentHttpBaseUrl(threadRef.environmentId);
  const open = useAtomCommand(previewEnvironment.open);
  const closePreview = useAtomCommand(previewEnvironment.close, "preview close");
  const environmentLabel = useAtomValue(
    environmentCatalog.catalogValueAtom,
    (catalog) => catalog.entries.get(threadRef.environmentId)?.target.label ?? null,
  );
  const primaryEnvironmentId = usePrimaryEnvironmentId();
  const serverBrowser = useEnvironmentSupportsServerBrowser(threadRef.environmentId);
  const desktopLoadsLoopback = useDesktopLoadsLoopback(threadRef.environmentId);
  const adjust = useAtomCommand(previewEnvironment.adjust, "preview appearance or zoom");

  usePreviewSession(threadRef);

  const tabId = requestedTabId ?? previewState.activeTabId;
  const runtimeTabId = tabId
    ? previewRuntimeTabId(threadRef, previewState.serverEpoch, tabId)
    : null;
  if (find !== null && find.tabId !== runtimeTabId) setFind(null);
  const snapshot = tabId ? (previewState.sessions[tabId] ?? null) : null;
  const nativeServerTab = useRendersServerTabNatively(threadRef.environmentId, snapshot);
  const isServerTab = snapshot?.runtime === "server" && !nativeServerTab;
  const serverOwnsRendering = snapshot?.runtime === "server";
  const serverSurfaceRef = useRef<ServerBrowserHandle | null>(null);
  const serverSurfaceBoxRef = useRef<HTMLDivElement | null>(null);
  const [serverAspectRatio, setServerAspectRatio] = useState<number | null>(null);
  const [serverToolbarWidth, setServerToolbarWidth] = useState(0);
  const serverToolbarShown =
    snapshot?.runtime === "server" && (snapshot.viewport ?? FILL_PREVIEW_VIEWPORT)._tag !== "fill";
  const serverBodyRef = useRef<HTMLDivElement | null>(null);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- ResizeObserver on the server preview body sizes the viewport toolbar
  useEffect(() => {
    const element = serverBodyRef.current;
    if (!element || !serverToolbarShown) return;
    return observeResize(element, ([entry]) =>
      setServerToolbarWidth(Math.max(1, Math.round(entry?.contentRect.width ?? 0))),
    );
  }, [serverToolbarShown]);
  const [serverControlledTabId, setServerControlledTabId] = useState<string | null>(null);
  const serverInputDisabled = isServerTab && serverControlledTabId !== runtimeTabId;
  const [serverStreamSettledTabId, setServerStreamSettledTabId] = useState<string | null>(null);
  // A desktop page that mounted before its tab went headless leaves its stale state here.
  const desktopOverlay =
    tabId && !isServerTab ? (previewState.desktopByTabId[tabId] ?? null) : null;
  const layoutZoomFactor = useBrowserLayoutZoomFactor(desktopOverlay?.zoomFactor ?? 1);
  const navStatus = previewNavStatus(snapshot, desktopOverlay);
  const url = navStatus._tag === "Idle" ? "" : navStatus.url;
  const loading = desktopOverlay?.loading ?? navStatus._tag === "Loading";
  const canGoBack = desktopOverlay?.canGoBack ?? snapshot?.canGoBack ?? false;
  const canGoForward = desktopOverlay?.canGoForward ?? snapshot?.canGoForward ?? false;
  const refreshDisabled = navStatus._tag === "Idle";
  const pdfUrl =
    navStatus._tag === "Success" ? previewPdfAssetUrl(url, environmentHttpBaseUrl) : null;
  const isUnreachable = navStatus._tag === "LoadFailed";
  const showEmptyState = navStatus._tag === "Idle";
  const serverStreamPending =
    isServerTab && !showEmptyState && !isUnreachable && serverStreamSettledTabId !== runtimeTabId;
  const controller = desktopOverlay?.controller ?? "none";
  const viewport = snapshot?.viewport ?? FILL_PREVIEW_VIEWPORT;
  const serverLockedAspectRatio = lockedViewportAspectRatio(serverAspectRatio, viewport);
  if (viewport._tag !== "fill" && serverLockedAspectRatio !== serverAspectRatio) {
    setServerAspectRatio(serverLockedAspectRatio);
  }
  const browserDefaults = useBrowserDefaults();
  // IPC interprets undefined profile ids as all profiles.
  const activeProfileId = snapshot?.profileId ?? DEFAULT_BROWSER_PROFILE_ID;
  const activeProfileName = previewProfileName(browserDefaults.profiles, activeProfileId, messages);
  const panelRect = useBrowserSurfaceStore((state) =>
    runtimeTabId ? (state.byTabId[runtimeTabId]?.rect ?? null) : null,
  );

  /** Resolves to the profile of the tab that loaded the URL, or null when nothing opened. */
  const navigateToResolvedUrl = async (resolvedUrl: string) => {
    if (isServerTab && serverSurfaceRef.current) {
      if (serverInputDisabled) return null;
      serverSurfaceRef.current.navigate(resolvedUrl);
      rememberPreviewUrl(threadRef, resolvedUrl);
      return activeProfileId;
    }
    if (runtimeTabId && previewBridge) {
      await previewBridge.navigate(runtimeTabId, resolvedUrl);
      rememberPreviewUrl(threadRef, resolvedUrl);
      focusPreviewPage(runtimeTabId);
      return activeProfileId;
    }
    const result = await openPreviewSession({ openPreview: open, threadRef, url: resolvedUrl });
    if (result._tag === "Success") {
      useRightPanelStore.getState().openBrowser(threadRef, result.value.tabId);
    } else if (!isAtomCommandInterrupted(result)) {
      const error = squashAtomCommandFailure(result);
      if (isBrowserSettingsReadError(error)) {
        toastManager.add({
          type: "error",
          title: gt`Unable to open browser`,
          description: error.message,
        });
      }
    }
    return result._tag === "Success"
      ? (result.value.profileId ?? DEFAULT_BROWSER_PROFILE_ID)
      : null;
  };

  // Incognito visits stay out of the project's persisted history.
  const isHistoryProfile = (profileId: string | null) =>
    profileId !== null && profileId !== INCOGNITO_BROWSER_PROFILE_ID;

  const handleSubmitUrl = async (next: string) => {
    try {
      const resolved = resolveAddressBarInput(next, resolveSearchUrlTemplate(getClientSettings()));
      if (isHistoryProfile(await navigateToResolvedUrl(resolved))) {
        recordVisitForThread(threadRef, resolved);
      }
    } catch (error) {
      toastManager.add({
        type: "error",
        title: gt`Could not open this address`,
        description: isPreviewUrlNormalizationError(error)
          ? gt`Enter an http or https URL.`
          : (thrownErrorMessage(error, messages) ?? gt`An error occurred.`),
      });
    }
  };

  const handleOpenServerUrl = async (next: string) => {
    try {
      const resolved =
        isServerTab || !previewBridge
          ? normalizePreviewUrl(next)
          : resolveDiscoveredServerUrl(threadRef.environmentId, next);
      if (isHistoryProfile(await navigateToResolvedUrl(resolved))) {
        recordVisitForThread(threadRef, next);
      }
    } catch (error) {
      toastManager.add({
        type: "error",
        title: gt`Could not open this address`,
        description: isPreviewUrlNormalizationError(error)
          ? gt`Enter an http or https URL.`
          : (thrownErrorMessage(error, messages) ?? gt`An error occurred.`),
      });
    }
  };

  const handleRefresh = () => {
    if (isServerTab) serverSurfaceRef.current?.reload();
    else if (previewBridge && runtimeTabId) void previewBridge.refresh(runtimeTabId);
  };

  const handleStopLoading = () => {
    if (isServerTab) serverSurfaceRef.current?.stopLoading();
    else if (previewBridge && runtimeTabId) void previewBridge.stopLoading(runtimeTabId);
  };

  const adjustServerTab = async (change: Omit<PreviewAdjustInput, "threadId" | "tabId">) => {
    if (!tabId) return;
    const result = await adjust({
      environmentId: threadRef.environmentId,
      input: { threadId: threadRef.threadId, tabId, ...change },
    });
    if (result._tag === "Failure") {
      const error = squashAtomCommandFailure(result);
      toastManager.add({
        type: "error",
        title: gt`Unable to change the browser tab`,
        description: thrownErrorMessage(error, messages) ?? gt`An error occurred.`,
      });
      return;
    }
    updatePreviewServerSnapshot(threadRef, result.value);
  };

  const serverZoomFactor = snapshot?.zoomFactor ?? DEFAULT_PREVIEW_ZOOM_FACTOR;
  const stepServerZoom = (direction: -1 | 0 | 1) => {
    const index = PREVIEW_ZOOM_LEVELS.indexOf(serverZoomFactor);
    const next =
      direction === 0
        ? DEFAULT_PREVIEW_ZOOM_FACTOR
        : PREVIEW_ZOOM_LEVELS[
            Math.min(
              Math.max((index < 0 ? 7 : index) + direction, 0),
              PREVIEW_ZOOM_LEVELS.length - 1,
            )
          ]!;
    if (next !== serverZoomFactor) void adjustServerTab({ zoomFactor: next });
  };

  const canFindInPage =
    previewBridge !== null &&
    runtimeTabId !== null &&
    desktopOverlay !== null &&
    !isServerTab &&
    !showEmptyState &&
    !isUnreachable;
  const handleFind = () => {
    if (!canFindInPage) {
      toastManager.add({ type: "info", title: gt`Find on page isn't available for this page` });
      return;
    }
    setFind((previous) => ({ tabId: runtimeTabId, requestId: (previous?.requestId ?? 0) + 1 }));
  };

  // Otherwise focus falls to the body and the next find shortcut misses the preview.
  const closeFind = () => {
    setFind(null);
    if (runtimeTabId) focusPreviewPage(runtimeTabId);
  };

  const handleZoomIn = () => {
    if (serverOwnsRendering) stepServerZoom(1);
    else if (previewBridge && runtimeTabId) void previewBridge.zoomIn(runtimeTabId);
  };

  const handleZoomOut = () => {
    if (serverOwnsRendering) stepServerZoom(-1);
    else if (previewBridge && runtimeTabId) void previewBridge.zoomOut(runtimeTabId);
  };

  const handleResetZoom = () => {
    if (serverOwnsRendering) stepServerZoom(0);
    else if (previewBridge && runtimeTabId) void previewBridge.resetZoom(runtimeTabId);
  };

  const handleToggleDeviceToolbar = () => {
    if (!runtimeTabId || !tabId) return;
    const target = { threadRef, tabId, runtimeTabId };
    if (viewport._tag !== "fill") {
      void commitBrowserViewportChange(target, FILL_PREVIEW_VIEWPORT).catch(() => undefined);
      return;
    }

    void commitBrowserViewportChange(
      target,
      browserResponsiveViewportForToggle({
        defaults: browserDefaults,
        // Only BrowserSurfaceSlot publishes a store rect; streamed tabs measure their own box.
        panelRect: isServerTab
          ? (serverSurfaceBoxRef.current?.getBoundingClientRect() ?? null)
          : panelRect,
        zoomFactor: isServerTab ? serverZoomFactor : layoutZoomFactor,
      }),
    ).catch(() => undefined);
  };

  const handleBack = () => {
    if (isServerTab) serverSurfaceRef.current?.history(-1);
    else if (previewBridge && runtimeTabId) void previewBridge.goBack(runtimeTabId);
  };

  const handleForward = () => {
    if (isServerTab) serverSurfaceRef.current?.history(1);
    else if (previewBridge && runtimeTabId) void previewBridge.goForward(runtimeTabId);
  };

  const handleOpenInBrowser = () => {
    if (!localApi || !url) return;
    // A desktop tab's localhost is the environment's; the system browser needs its own route there.
    const externalUrl = isServerTab ? url : resolveExternalServerUrl(threadRef.environmentId, url);
    void localApi.shell.openExternal(externalUrl).catch(() => undefined);
  };

  const moveTarget = alternatePreviewRuntime(
    threadRef.environmentId,
    primaryEnvironmentId,
    serverBrowser,
    desktopLoadsLoopback,
    snapshot,
  );
  const moveLabel =
    moveTarget === "server"
      ? environmentLabel === null
        ? gt`Open in the environment's browser`
        : gt`Open in ${{ environment: environmentLabel }}'s browser`
      : gt`Open on this computer`;
  const handleMoveTab = async () => {
    if (!moveTarget || !tabId || !snapshot) return;
    const result = await openPreviewSession({
      openPreview: open,
      threadRef,
      ...(url
        ? {
            url:
              moveTarget === "desktop"
                ? resolveDiscoveredServerUrl(threadRef.environmentId, url)
                : url,
          }
        : {}),
      viewport,
      ...(snapshot.profileId === undefined ? {} : { profileId: snapshot.profileId }),
      runtime: moveTarget,
    });
    if (result._tag === "Failure") {
      if (isAtomCommandInterrupted(result)) return;
      const error = squashAtomCommandFailure(result);
      toastManager.add({
        type: "error",
        title: gt`Unable to move the browser tab`,
        description: thrownErrorMessage(error, messages) ?? gt`An error occurred.`,
      });
      return;
    }
    useRightPanelStore.getState().openBrowser(threadRef, result.value.tabId);
    await closePreviewSession({ closePreview, snapshot, tabId, threadRef });
  };

  const desktopCall = (op: ((tabId: string) => Promise<void>) | undefined) => () => {
    if (op && runtimeTabId) void op(runtimeTabId).catch(() => undefined);
  };
  const moreMenuActions: PreviewMoreMenuActions | null = serverOwnsRendering
    ? {
        // The desktop asks before leaving a page that blocks unload; the server asks only viewers.
        hardReload:
          nativeServerTab && previewBridge
            ? desktopCall(previewBridge.hardReload)
            : () => void adjustServerTab({ hardReload: true }),
        zoomIn: handleZoomIn,
        zoomOut: handleZoomOut,
        resetZoom: handleResetZoom,
        clearCookies: () => void adjustServerTab({ clear: "cookies" }),
        clearCache: () => void adjustServerTab({ clear: "cache" }),
        ...(nativeServerTab && previewBridge
          ? {
              openDevTools: desktopCall(previewBridge.openDevTools),
              ...(canFindInPage ? { find: handleFind } : {}),
            }
          : {}),
      }
    : previewBridge
      ? {
          hardReload: desktopCall(previewBridge.hardReload),
          zoomIn: handleZoomIn,
          zoomOut: handleZoomOut,
          resetZoom: handleResetZoom,
          clearCookies: () =>
            void previewBridge
              ?.clearCookies(threadRef.environmentId, activeProfileId)
              .catch(() => undefined),
          clearCache: () =>
            void previewBridge
              ?.clearCache(threadRef.environmentId, activeProfileId)
              .catch(() => undefined),
          ...(tauriPreview ? {} : { openDevTools: desktopCall(previewBridge.openDevTools) }),
          ...(canFindInPage ? { find: handleFind } : {}),
        }
      : null;

  // Subscribe only while visible; ChatView always owns URL-aware toggle-panel handling.
  const view = useOwnerWindow();
  const onPreviewAction = useEffectEvent(
    (action: Parameters<Parameters<typeof subscribePreviewAction>[0]>[0]) => {
      switch (action) {
        case "refresh":
          handleRefresh();
          return;
        case "back":
          handleBack();
          return;
        case "forward":
          handleForward();
          return;
        case "focus-url":
          urlInputRef.current?.focus();
          return;
        case "zoom-in":
          handleZoomIn();
          return;
        case "zoom-out":
          handleZoomOut();
          return;
        case "reset-zoom":
          handleResetZoom();
          return;
        case "find":
          handleFind();
          return;
        case "toggle-panel":
          return;
      }
    },
  );
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- subscribes to preview and desktop menu actions while the view is visible
  useEffect(() => {
    if (!visible) return;
    const unsubscribeAction = subscribePreviewAction((action) => onPreviewAction(action), view);
    // A focused page swallows its own keydowns, so the desktop forwards these
    // shortcuts from the guest as menu actions instead. The guest is in the main window.
    const unsubscribeMenu = (view === window ? window.desktopBridge : undefined)?.onMenuAction(
      (action) => {
        if (action === "preview.focusUrl") onPreviewAction("focus-url");
        if (action === "preview.zoomIn") onPreviewAction("zoom-in");
        if (action === "preview.zoomOut") onPreviewAction("zoom-out");
        if (action === "preview.resetZoom") onPreviewAction("reset-zoom");
        if (action === "preview.find") onPreviewAction("find");
      },
    );
    return () => {
      unsubscribeAction();
      unsubscribeMenu?.();
    };
  }, [visible, view]);

  const desktopSlotShown = Boolean(
    runtimeTabId && snapshot && !isServerTab && !showEmptyState && previewBridge,
  );
  const pageOverlays = (
    <>
      {runtimeTabId && desktopOverlay && !showEmptyState && !isUnreachable ? (
        <AgentBrowserCursor
          tabId={runtimeTabId}
          zoomFactor={layoutZoomFactor}
          controller={controller}
        />
      ) : null}
      {find && canFindInPage && find.tabId === runtimeTabId ? (
        <div ref={overPage} className="contents">
          <PreviewFindBar
            key={find.tabId}
            tabId={find.tabId}
            focusRequestId={find.requestId}
            onClose={closeFind}
          />
        </div>
      ) : null}
      {tauriPreview && runtimeTabId && !showEmptyState && !isUnreachable ? (
        <TauriPageField key={runtimeTabId} tabId={runtimeTabId} label={gt`Web page`} />
      ) : null}
    </>
  );

  return (
    <div
      className="flex min-h-0 flex-1 flex-col bg-background"
      data-thread-key={scopedThreadKey(threadRef)}
      data-preview-view
    >
      <PreviewChromeRow
        url={url}
        loading={loading || serverStreamPending}
        canGoBack={canGoBack && !serverInputDisabled}
        canGoForward={canGoForward && !serverInputDisabled}
        refreshDisabled={refreshDisabled || serverInputDisabled}
        inputDisabled={serverInputDisabled}
        addressTakesFocus={
          showEmptyState ||
          isUnreachable ||
          (tauriPreview === null && (pdfUrl !== null || !isServerTab))
        }
        urlInputRef={urlInputRef}
        onBack={handleBack}
        onForward={handleForward}
        onRefresh={handleRefresh}
        onStopLoading={handleStopLoading}
        onSubmit={(next) => {
          void handleSubmitUrl(next);
          requestBrowserPageFocus(view.document);
        }}
        onOpenInBrowser={tabId ? handleOpenInBrowser : undefined}
        leadingActions={
          activeProfileId !== browserDefaults.profileId ? (
            <SharedTooltipTrigger
              render={<Badge variant="outline" className="max-w-28 shrink-0" />}
              label={activeProfileName}
            >
              <span className="truncate" dir={textDirection(activeProfileName)}>
                {activeProfileName}
              </span>
            </SharedTooltipTrigger>
          ) : null
        }
        trailingActions={
          moreMenuActions ? (
            <PreviewMoreMenu
              enabled={
                runtimeTabId !== null &&
                (serverOwnsRendering || (desktopOverlay?.hasWebContents ?? false))
              }
              actions={moreMenuActions}
              profileName={activeProfileName}
              findShortcutLabel={shortcutLabelForCommand(keybindings, "preview.find", {
                context: { previewFocus: true },
              })}
              zoomFactor={
                serverOwnsRendering ? serverZoomFactor : (desktopOverlay?.zoomFactor ?? 1)
              }
              deviceToolbarVisible={viewport._tag !== "fill"}
              onToggleDeviceToolbar={handleToggleDeviceToolbar}
            />
          ) : null
        }
      />

      <div ref={serverBodyRef} className="relative min-h-0 flex-1 overflow-hidden">
        {runtimeTabId && snapshot && isServerTab ? (
          <>
            {viewport._tag !== "fill" && !showEmptyState && !isUnreachable ? (
              <div className="absolute inset-x-0 top-0 z-10">
                <BrowserDeviceToolbar
                  setting={viewport}
                  width={serverToolbarWidth}
                  aspectRatio={serverLockedAspectRatio}
                  onAspectRatioChange={setServerAspectRatio}
                  onChange={(setting) =>
                    commitBrowserViewportChange(
                      { threadRef, tabId: snapshot.tabId, runtimeTabId },
                      setting,
                    )
                  }
                />
              </div>
            ) : null}
            <div
              ref={serverSurfaceBoxRef}
              className={cn(
                "absolute inset-x-0 bottom-0",
                (showEmptyState || isUnreachable) && "invisible",
              )}
              style={{ top: viewport._tag !== "fill" ? BROWSER_DEVICE_TOOLBAR_HEIGHT : 0 }}
            >
              <ServerBrowserSurface
                key={runtimeTabId}
                ref={serverSurfaceRef}
                environmentId={threadRef.environmentId}
                threadId={threadRef.threadId}
                tabId={snapshot.tabId}
                pdfUrl={pdfUrl}
                visible={visible}
                onFirstFrame={() => setServerStreamSettledTabId(runtimeTabId)}
                onNoFrames={() => setServerStreamSettledTabId(runtimeTabId)}
                onControl={(control) =>
                  setServerControlledTabId(control?.controller === "you" ? runtimeTabId : null)
                }
                onPopup={(popupTabId) => showPreviewPopup(threadRef, popupTabId, "panel")}
                // Stays connected under the empty state so a URL picked there reaches the page.
                className="absolute inset-0 h-full w-full"
              />
            </div>
          </>
        ) : runtimeTabId && snapshot && !showEmptyState ? (
          previewBridge ? (
            <BrowserSurfaceSlot
              key={runtimeTabId}
              tabId={runtimeTabId}
              visible={visible && !isUnreachable}
              className="absolute inset-0 h-full w-full"
            >
              {pageOverlays}
            </BrowserSurfaceSlot>
          ) : (
            <div className="flex h-full items-center justify-center p-8 text-center">
              <p className="max-w-sm text-sm text-muted-foreground">
                <T>This tab is open in the Slop Factory desktop app.</T>
              </p>
            </div>
          )
        ) : null}
        {showEmptyState ? (
          <PreviewEmptyState
            threadRef={threadRef}
            environmentId={threadRef.environmentId}
            configuredUrls={configuredUrls}
            recentEntries={recentHistoryEntries}
            onRemoveRecent={(url) => removeUrlForThread(threadRef, url)}
            onOpenUrl={(next) => void handleOpenServerUrl(next)}
          />
        ) : null}
        {snapshot && desktopOverlay ? (
          <ZoomIndicator zoomFactor={desktopOverlay.zoomFactor} />
        ) : null}
        {desktopSlotShown ? null : pageOverlays}
        {navStatus._tag === "LoadFailed" && navStatus.download ? (
          <div className="absolute inset-0 z-10 bg-background">
            <ServerTabFileNotShown
              threadRef={threadRef}
              tabId={snapshot?.tabId ?? ""}
              url={navStatus.url}
              download={navStatus.download}
            />
          </div>
        ) : navStatus._tag === "LoadFailed" ? (
          <div className="absolute inset-0 z-10 bg-background">
            <PreviewUnreachable
              url={navStatus.url}
              code={navStatus.code}
              description={navStatus.description}
              onReload={handleRefresh}
              {...(moveTarget === "server"
                ? { move: { label: moveLabel, onMove: () => void handleMoveTab() } }
                : {})}
            />
          </div>
        ) : null}
      </div>
    </div>
  );
}
