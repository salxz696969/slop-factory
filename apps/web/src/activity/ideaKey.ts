/** Alt+N writes down an idea. Matched by position, so it works on every keyboard layout. */
export function isIdeaShortcut(
  event: Pick<KeyboardEvent, "code" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
): boolean {
  return (
    event.code === "KeyN" && event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey
  );
}
