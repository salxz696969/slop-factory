import { create } from "zustand";

import { describePlace } from "./activityLog";

const DRAFT_KEY = "slop-factory:idea-draft";

interface IdeaBoxState {
  readonly open: boolean;
  /** Where in the app the owner was when the box opened. */
  readonly where: string | undefined;
  readonly draft: string;
}

function readDraft(): string {
  try {
    return localStorage.getItem(DRAFT_KEY) ?? "";
  } catch {
    return "";
  }
}

export const useIdeaBoxStore = create<IdeaBoxState>(() => ({
  open: false,
  where: undefined,
  draft: readDraft(),
}));

export function openIdeaBox(): void {
  if (useIdeaBoxStore.getState().open) return;
  // Another window may have saved or changed the draft since.
  useIdeaBoxStore.setState({ open: true, where: describePlace(), draft: readDraft() });
}

export const closeIdeaBox = () => useIdeaBoxStore.setState({ open: false });

export function setIdeaDraft(draft: string): void {
  useIdeaBoxStore.setState({ draft });
  try {
    if (draft === "") localStorage.removeItem(DRAFT_KEY);
    else localStorage.setItem(DRAFT_KEY, draft);
  } catch {
    // The box still holds it while the app is open.
  }
}
