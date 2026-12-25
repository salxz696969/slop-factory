# Group Motion: points 17 and 18

Branch `cloud/rust-feat-motion`, started from `98dafe1d` of `cloud/rust-look`.

## State

- 17, replies that are written out: done.
- 18, nothing in a chat snaps: done, except for what stands under "Not done".

No new shortcuts and no new settings. "Animation effects" of Windows switched off means no motion here too.

## What works now

- **A reply is always seen growing**, also one that comes as a whole after a tool call, and in a side chat too. The last words are
  pale and get full within 120 ms. Code comes line by line and a table row by row. Half signs of Markdown do not show.
- **All of it is there at once** when the person sends, looks for words, presses the mouse in the reply, copies, scrolls up or
  changes the thread. "Copy reply" always takes the whole reply. The state of the thread, Stop and the queue never wait for it.
- **Rows move together** when one comes, goes, opens or changes its height, and the page glides when it follows the end. A click
  in the middle turns back from there. A turn that ends folds in one motion.
- **Going to a place** glides when it is at most a screen away. Farther away it is there at once and fades in. The wheel stops it.
- **Another thread** fades in while the old one goes, without an empty picture between. "Loading…" comes after a quarter of a second.
- **The message box** grows and shrinks softly. The strip for a reply, the bar of a limit and a question come out from behind it. Files and
  messages that wait fade and move up. Send, stop and go on share one circle in which the sign changes.
- **Colors under the mouse** go over in 150 ms, also for all small buttons with an icon.

## How it works

See "Motion" in [NOTES.md](../NOTES.md). For whoever adds something to the chat:

- Draw it inside `motion::passing` and it comes and goes by itself. Use `App::settles` for what a thread brings along.
- Use `motion::ahead` for a size or a place, and `motion::near` for a color under the mouse.
- A new kind of row needs nothing: `flow.rs` moves all rows by their names.

## Choices

- A usual reply takes 1.5 seconds, a short one less (300 letters in a second), and one of 20,000 letters 3 seconds. While text
  comes in pieces, what waits is written until about the next piece.
- The fade of 600 ms for new parts of a reply is gone, because both together looked slow.
- The buttons below a reply come when its last words are written, because the text is still growing where they stand.
- When the page for a new thread becomes that thread, the box glides down. Its words fade.
- The width of the chat still changes at once when a view opens beside it. Its text goes over into the shorter lines.

## Tried

With stand-ins, filmed at 60 pictures a second: a reply in one lump ("lump 1600"), in small pieces ("drip 900") and in paragraphs
("stream 300 20"), also in a side chat; a turn with tools that ends; folds, also clicked twice; a question that opens, folds and is
answered; a reached limit; a message that waits; the box with more lines; "Scroll to end"; finding words; another thread; a new one.
Not filmed: the approval card, files in the box, an error, the note about an account and the bar of a broken agent. They use the same parts.
The numbers are in [LOOK.md](../LOOK.md).

## To try on the laptop

1. Ask for something that needs a tool: the answer after it should be written out, not appear.
2. Open and close "Worked for …" quickly, also twice in a row.
3. Scroll up, or select words, while a reply is written.
4. Change between two long threads, and open a side chat with `/btw`.
5. Type five lines and send them.
6. Switch "Animation effects" of Windows off: everything is there at once.

## Not done

- Text of a line that changes in place, such as "Ran 2 commands" into "Ran 3 commands", changes at once.
