# Group Motion: points 17 and 18

Branch `cloud/rust-feat-motion`, started from `98dafe1d` of `cloud/rust-look`.

## State

- 17, replies that are written out: works, seen in the window with stand-ins ("lump 1600", "drip 1600"). Still to do: the numbers for a reply of 20,000 characters.
- 18, nothing snaps: the rows of the conversation are done (`flow.rs`). Still to do: the message box and what stands
  above it, what lies over the chat, colors under the mouse, films and numbers.

## How it works

- `writing.rs`: the pace of a reply and which part of a growing text can be shown. `Document::cut` in `markdown.rs` draws a
  text that is laid out once and cut off, with the last words still pale.
- `flow.rs`: a row has its last place at once, and is drawn from its old place on its way there. So sizes, scrolling
  and clicks know nothing of the motion. What is gone is drawn from its last shapes.
