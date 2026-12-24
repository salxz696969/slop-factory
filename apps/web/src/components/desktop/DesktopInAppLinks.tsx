import { useRouter } from "@tanstack/react-router";
import { useEffect, useEffectEvent } from "react";
import { useGT } from "gt-react";

import { canOpenLinksInApp } from "../../browser/browserLinkTarget";
import { useOpenLink } from "../../browser/useOpenLink";
import {
  getAppModalReturnThreadTarget,
  isAppModalPage,
  useCloseAppModal,
} from "../sidebar/mainAppLocation";
import { resolveThreadRouteTarget } from "../../threadRoutes";
import { stackedThreadToast, toastManager } from "../ui/toast";
import { threadRefOfRoute } from "./threadRefOfRoute";

/** What DesktopWindow.ts sends instead of opening a clicked link in the system browser. */
const OPEN_LINK_ACTION = "open-link:";

/**
 * Opens the links that no component handles in the in-app browser of the thread on screen.
 * With no thread to open beside, they go to the system browser.
 */
export function DesktopInAppLinks() {
  const gt = useGT();
  const router = useRouter();
  const openLink = useOpenLink(null);
  const closeAppModal = useCloseAppModal();

  const onMenuAction = useEffectEvent((action: string) => {
    if (!action.startsWith(OPEN_LINK_ACTION)) return;
    const url = action.slice(OPEN_LINK_ACTION.length);
    const behindModal = isAppModalPage(router.state.location.pathname);
    const threadRef = threadRefOfRoute(
      behindModal
        ? getAppModalReturnThreadTarget()
        : resolveThreadRouteTarget(router.state.matches.at(-1)?.params ?? {}),
    );
    if (behindModal && canOpenLinksInApp(threadRef)) void closeAppModal();
    void openLink(url, { threadRef: threadRef ?? undefined }).catch((error: unknown) => {
      console.error(error);
      toastManager.add(
        stackedThreadToast({
          type: "error",
          title: gt`Could not open the link`,
          description: url,
        }),
      );
    });
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- subscribes to clicked links that the desktop process sends over the bridge
  useEffect(() => window.desktopBridge?.onMenuAction(onMenuAction), []);

  return null;
}
