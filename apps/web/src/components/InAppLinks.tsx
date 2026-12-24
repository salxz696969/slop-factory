import { useRouter } from "@tanstack/react-router";
import { useEffect, useEffectEvent } from "react";
import { useGT } from "gt-react";

import { canOpenLinksInApp, isWebUrl } from "../browser/browserLinkTarget";
import { useOpenLink } from "../browser/useOpenLink";
import { resolveThreadRouteTarget } from "../threadRoutes";
import { threadRefOfRoute } from "./desktop/threadRefOfRoute";
import {
  getAppModalReturnThreadTarget,
  isAppModalPage,
  useCloseAppModal,
} from "./sidebar/mainAppLocation";
import { stackedThreadToast, toastManager } from "./ui/toast";

/**
 * Opens a plainly clicked web link that no component handled in the browser panel of the thread on
 * screen. Ctrl, Shift and middle clicks, and links with no thread to open beside, stay with the
 * browser around the app.
 */
export function InAppLinks() {
  const gt = useGT();
  const router = useRouter();
  const openLink = useOpenLink(null);
  const closeAppModal = useCloseAppModal();

  const onClick = useEffectEvent((event: MouseEvent) => {
    if (event.defaultPrevented || !event.isTrusted || event.button !== 0) return;
    if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    const link = event.composedPath().find((node) => node instanceof HTMLAnchorElement);
    if (!link || link.hasAttribute("download") || !isWebUrl(link.href)) return;
    if (link.origin === window.location.origin) return;
    const behindModal = isAppModalPage(router.state.location.pathname);
    const threadRef = threadRefOfRoute(
      behindModal
        ? getAppModalReturnThreadTarget()
        : resolveThreadRouteTarget(router.state.matches.at(-1)?.params ?? {}),
    );
    if (threadRef === null || !canOpenLinksInApp(threadRef)) return;
    event.preventDefault();
    if (behindModal) void closeAppModal();
    void openLink(link.href, { threadRef }).catch((error: unknown) => {
      console.error(error);
      toastManager.add(
        stackedThreadToast({
          type: "error",
          title: gt`Could not open the link`,
          description: link.href,
        }),
      );
    });
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- listens on the window, after every component's own click handler
  useEffect(() => {
    window.addEventListener("click", onClick);
    return () => window.removeEventListener("click", onClick);
  }, []);

  return null;
}
