import { type CSSProperties, useEffect, useEffectEvent, useLayoutEffect, useRef } from "react";

import { observeResize } from "~/lib/observeResize";

import { withDesktopTab } from "./desktopTabLifetime";
import { createPagePlacer, onScreenScale, type PagePlacer } from "./pagePlacer";
import { watchPageCovers } from "./pageCovers";
import { pageTookFocus } from "./tauriFocus";
import { onPageFocus, openPage, setPageProfile } from "./tauriPages";

interface Props {
  readonly runtimeTabId: string;
  readonly initialUrl: string;
  readonly profile: string;
  readonly active: boolean;
  /** How wide the page takes itself to be, or null when it is as wide as the panel. */
  readonly width: number | null;
  readonly className: string;
  readonly style: CSSProperties;
}

/** Where a real page of the Tauri version belongs, and the picture that stands in for it. */
export function TauriPage(props: Props) {
  const { runtimeTabId, initialUrl, profile, active, width, className, style } = props;
  const boxRef = useRef<HTMLDivElement | null>(null);
  const pictureRef = useRef<HTMLImageElement | null>(null);
  const placerRef = useRef<PagePlacer | null>(null);
  const update = useEffectEvent(() => placerRef.current?.update(active, width));

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- ties the real page to the element it covers, for as long as that element is there
  useLayoutEffect(() => {
    if (!boxRef.current || !pictureRef.current) return;
    const placer = createPagePlacer(runtimeTabId, boxRef.current, pictureRef.current);
    placerRef.current = placer;
    return () => {
      placerRef.current = null;
      placer.dispose();
    };
  }, [runtimeTabId]);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a real page is outside the DOM, so every new layout has to be sent to it
  useLayoutEffect(() => update());

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- makes the WebView2 page when its tab is first shown, after the tab itself
  useEffect(() => {
    withDesktopTab(runtimeTabId, async () => setPageProfile(runtimeTabId, profile));
    if (!active) return;
    withDesktopTab(runtimeTabId, async () => {
      await openPage(runtimeTabId, initialUrl);
      placerRef.current?.again();
    });
  }, [active, initialUrl, profile, runtimeTabId]);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- sends the place of the real page when something other than this component moves or covers it
  useEffect(() => {
    const box = boxRef.current;
    if (!active || !box) return;
    const moved = () => update();
    const stops = [observeResize([box], moved), watchPageCovers(moved), onScreenScale(moved)];
    window.addEventListener("resize", moved);
    window.addEventListener("scroll", moved, true);
    return () => {
      for (const stop of stops) stop();
      window.removeEventListener("resize", moved);
      window.removeEventListener("scroll", moved, true);
    };
  }, [active]);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- a press in the real page never reaches this document, so it is repeated here to close open menus
  useEffect(
    () =>
      onPageFocus((tabId) => {
        if (tabId !== runtimeTabId) return;
        const press = { bubbles: true, cancelable: true, pointerType: "mouse" };
        for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) {
          boxRef.current?.dispatchEvent(new PointerEvent(type, press));
        }
        pageTookFocus(tabId);
      }),
    [runtimeTabId],
  );

  return (
    <div
      ref={boxRef}
      className={className}
      style={style}
      data-tauri-page={runtimeTabId}
      aria-hidden={active ? undefined : true}
    >
      <img ref={pictureRef} alt="" hidden className="h-full w-full" draggable={false} />
    </div>
  );
}
