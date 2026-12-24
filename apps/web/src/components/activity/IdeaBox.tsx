import { T, useGT } from "gt-react";
import { useEffect, useState } from "react";

import { requestIdeas } from "../../activity/activityRequest";
import {
  closeIdeaBox,
  openIdeaBox,
  setIdeaDraft,
  useIdeaBoxStore,
} from "../../activity/ideaBoxStore";
import { isIdeaShortcut } from "../../activity/ideaKey";
import { isInsideKeybindingCapture } from "../../shortcuts/dispatcher";
import {
  Dialog,
  DialogDescription,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { toastManager } from "../ui/toast";
import { IdeaInput } from "./IdeaInput";

/** The small box that Alt+N opens from anywhere, to write down an idea for the app. */
export function IdeaBox() {
  const gt = useGT();
  const { open, where, draft } = useIdeaBoxStore();
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- window key listener, ahead of the terminal and the web page, which use every key
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isIdeaShortcut(event) || event.isComposing) return;
      if (isInsideKeybindingCapture(event.target)) return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) openIdeaBox();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, []);

  const save = async () => {
    const text = draft.trim();
    if (text === "" || saving) return;
    setSaving(true);
    const saved = await requestIdeas({ op: "idea.add", text, ...(where ? { where } : {}) }).then(
      () => true,
      () => false,
    );
    setSaving(false);
    setFailed(!saved);
    if (!saved) return;
    setIdeaDraft("");
    closeIdeaBox();
    toastManager.add({ type: "success", title: gt`Idea saved`, timeout: 2_000 });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (next) return;
        setFailed(false);
        closeIdeaBox();
      }}
    >
      <DialogPopup>
        <DialogHeader>
          <DialogTitle>
            <T>Write down an idea</T>
          </DialogTitle>
          <DialogDescription>
            <T>Enter saves it. Shift+Enter makes a new line. Escape closes and keeps the text.</T>
          </DialogDescription>
        </DialogHeader>
        <DialogPanel>
          <IdeaInput
            autoFocus
            value={draft}
            readOnly={saving}
            onChange={(event) => setIdeaDraft(event.currentTarget.value)}
            onSave={() => void save()}
          />
          {failed ? (
            <p role="alert" className="text-sm text-destructive-foreground">
              <T>It could not be saved. Your text is still here, so try again.</T>
            </p>
          ) : null}
        </DialogPanel>
      </DialogPopup>
    </Dialog>
  );
}
