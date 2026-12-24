import type { ActivityRequest, Idea } from "@t3tools/shared/activityLog";
import { T, useGT } from "gt-react";
import { Trash2Icon } from "lucide-react";
import { useEffect, useState } from "react";

import { requestIdeas } from "../../activity/activityRequest";
import { useIdeaBoxStore } from "../../activity/ideaBoxStore";
import { requestConfirmDialog } from "../../confirmDialog";
import { cn } from "../../lib/utils";
import { Button } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { toastManager } from "../ui/toast";
import { IdeaInput } from "./IdeaInput";

type IdeaRequest = Extract<ActivityRequest, { op: `idea${string}` }>;

export function IdeaList() {
  const gt = useGT();
  const [ideas, setIdeas] = useState<ReadonlyArray<Idea> | null>(null);
  const [failed, setFailed] = useState(false);
  const [draft, setDraft] = useState("");
  const boxOpen = useIdeaBoxStore((state) => state.open);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- reads the ideas file from the server when the page opens, and again after the Alt+N box closes over it
  useEffect(() => {
    if (boxOpen) return;
    let closed = false;
    requestIdeas({ op: "ideas" }).then(
      (next) => closed || setIdeas(next),
      () => closed || setFailed(true),
    );
    return () => {
      closed = true;
    };
  }, [boxOpen]);

  const change = async (request: IdeaRequest) => {
    const next = await requestIdeas(request).catch(() => null);
    if (next) setIdeas(next);
    else toastManager.add({ type: "error", title: gt`The ideas file could not be changed` });
    return next !== null;
  };
  const add = async () => {
    const text = draft.trim();
    if (text !== "" && (await change({ op: "idea.add", text }))) setDraft("");
  };
  const remove = async (idea: Idea) => {
    const confirmed = await requestConfirmDialog(gt`Delete this idea?\n${{ text: idea.text }}`, {
      variant: "destructive",
    });
    if (confirmed) await change({ op: "idea.delete", source: idea.source });
  };

  const open = ideas?.filter((idea) => !idea.done).toReversed() ?? [];
  const done = ideas?.filter((idea) => idea.done).toReversed() ?? [];
  const rows = (list: ReadonlyArray<Idea>) => (
    <ul className="flex flex-col divide-y divide-border/60">
      {list.map((idea) => (
        <li key={idea.source} className="flex items-start gap-3 py-3">
          <Checkbox
            className="mt-0.5"
            checked={idea.done}
            aria-label={idea.done ? gt`Mark as not done` : gt`Mark as done`}
            onCheckedChange={(checked) =>
              void change({ op: "idea.done", source: idea.source, done: checked })
            }
          />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <p
              dir="auto"
              className={cn(
                "text-sm whitespace-pre-wrap wrap-anywhere",
                idea.done && "text-muted-foreground line-through",
              )}
            >
              {idea.text}
            </p>
            {idea.written ? <p className="text-xs text-muted-foreground">{idea.written}</p> : null}
          </div>
          <Button
            size="icon-xs"
            variant="ghost-muted"
            aria-label={gt`Delete idea`}
            onClick={() => void remove(idea)}
          >
            <Trash2Icon />
          </Button>
        </li>
      ))}
    </ul>
  );

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-2">
        <IdeaInput
          value={draft}
          onChange={(event) => setDraft(event.currentTarget.value)}
          onSave={() => void add()}
        />
        <p className="text-xs text-muted-foreground">
          <T>Press Enter to add it. Alt+N opens a box for this from anywhere in the app.</T>
        </p>
      </div>
      {failed ? (
        <p role="alert" className="py-8 text-center text-sm text-muted-foreground">
          <T>Your ideas could not be read. Close this page and open it again.</T>
        </p>
      ) : ideas === null ? null : ideas.length === 0 ? (
        <p className="py-8 text-center text-sm text-muted-foreground">
          <T>No ideas yet.</T>
        </p>
      ) : (
        <>
          {rows(open)}
          {done.length > 0 ? (
            <section className="flex flex-col gap-1">
              <h2 className="text-xs font-medium text-muted-foreground">
                <T>Done</T>
              </h2>
              {rows(done)}
            </section>
          ) : null}
        </>
      )}
    </div>
  );
}
