import { IDEA_MAX_CHARS } from "@t3tools/shared/activityLog";
import { useGT } from "gt-react";
import type { ComponentProps } from "react";

import { Textarea } from "../ui/textarea";

/** Enter saves and Shift+Enter makes a new line. */
export function IdeaInput({
  onSave,
  ...props
}: Omit<ComponentProps<typeof Textarea>, "onKeyDown"> & { readonly onSave: () => void }) {
  const gt = useGT();
  return (
    <Textarea
      aria-label={gt`Your idea`}
      placeholder={gt`What should the app do better?`}
      maxLength={IDEA_MAX_CHARS}
      {...props}
      onKeyDown={(event) => {
        if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
        event.preventDefault();
        if (!event.repeat) onSave();
      }}
    />
  );
}
