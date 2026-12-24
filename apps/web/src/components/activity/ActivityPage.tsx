import type { Dialog as DialogPrimitive } from "@base-ui/react/dialog";
import { T, useGT } from "gt-react";
import { useRef, useState } from "react";

import { AppRouteModal, AppRouteModalClose } from "../AppRouteModal";
import { ScrollArea } from "../ui/scroll-area";
import { Toggle, ToggleGroup } from "../ui/toggle-group";
import { WorkspacePageContainer } from "../WorkspacePageContainer";
import { ActivityOverview } from "./ActivityOverview";
import { IdeaList } from "./IdeaList";

/** What the owner did in the app, and their ideas for it. Both stay on this computer. */
export function ActivityPage() {
  const gt = useGT();
  const [tab, setTab] = useState<"activity" | "ideas">("activity");
  const modalActionsRef = useRef<DialogPrimitive.Root.Actions | null>(null);
  return (
    <AppRouteModal label={gt`Activity and ideas`} actionsRef={modalActionsRef}>
      <header className="flex min-h-12 shrink-0 items-center gap-2 border-b ps-5 pe-2">
        <h1 className="me-auto text-sm font-medium">
          {tab === "activity" ? <T>Activity</T> : <T>Ideas</T>}
        </h1>
        <ToggleGroup
          aria-label={gt`Activity or ideas`}
          variant="segmented"
          value={[tab]}
          onValueChange={([next]) => {
            if (next === "activity" || next === "ideas") setTab(next);
          }}
        >
          <Toggle value="activity">
            <T>Activity</T>
          </Toggle>
          <Toggle value="ideas">
            <T>Ideas</T>
          </Toggle>
        </ToggleGroup>
        <AppRouteModalClose />
      </header>
      <ScrollArea className="min-h-0 flex-1" observeContent>
        <WorkspacePageContainer className="max-w-3xl">
          {tab === "activity" ? <ActivityOverview /> : <IdeaList />}
        </WorkspacePageContainer>
      </ScrollArea>
    </AppRouteModal>
  );
}
