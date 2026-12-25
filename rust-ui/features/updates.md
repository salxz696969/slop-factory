# Updates: news from T3 Code, and a list of what to rewrite

Group Updates, point 13. Done on 25 December 2026. How it works and the formats of the files: "T3 Code updates" in
[NOTES.md](../NOTES.md).

## What is there

- A page "T3 Code updates", from the command palette (Ctrl+Shift+P) and from a line at the end of the settings. Releases with the newest
  first, their items by advice, the size of each job and links to the changes. "Not needed" is closed at first.
- "Rewrite in Rust" and "Not for me", both with "Take back". The choice is kept at once and sent to GitHub about two seconds later.
- Each item says whether it is in the queue, being rewritten, ready to try, did not work, or is in this app.
- A small blue dot at the gear of the settings when a release was reviewed that was not seen yet.

## Choices

- No new shortcut. Alt+C closes the page like the others.
- **Only the first window chooses**, as the job says. Others show the page and point to the first one. Taking out the two checks of
  `is_guest` in `src/upstream.rs` changes that.
- What was chosen from "Not needed" moves up to "Maybe", so that it stays in sight.
- An item on which work has begun can no longer be changed, also after it did not work.
- A damaged queue on GitHub is made again from the copy on the laptop, but only with the next click. One of a newer format is left alone.

## Tested

Choosing, taking back, no internet, a refused push, a push that was overtaken, two clicks at once, damaged and newer files, an unknown id,
work that began before the click, small windows. The whole program was tried on Linux with a bare repo in place of GitHub.

## Missing

- The review file does not exist before 28 December 2026. Until then the page says that nothing was reviewed yet.
- The task that rewrites the items is not set up. Without it a choice stays "In the queue".
- Not tried on Windows, and never against the real GitHub.

## To try on the laptop

1. Open the page before the review exists, and again after 28 December.
2. The first "Rewrite in Rust": "Sending your choices…" goes away, and `cloud/upstream-queue` has one commit with the usual no-reply email.
   No window of Git may come up. If it says that Git may not write, sign in with any push first.
3. A choice without internet, then a new start with internet.
