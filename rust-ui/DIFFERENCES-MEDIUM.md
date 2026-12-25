# What was done about the medium and small differences

The list is `trial/DIFFERENCES-rust-only.md` on `cloud/rust-compare`, with the steps for each point. Every point here was
seen in both apps side by side before and after, unless it says something else.

## Medium

- **M1. A clicked answer to a question waits for Submit. State:** done. One click or Alt with its number answers; a
  question with several answers still has Submit.
- **M2. The cross of a question gives an error. State:** done. An arrow makes the question one line and opens it again.
  The cross is only there when the agent can go on without an answer, as in today's app.
- **M3. The answered question is hidden. State:** done. The same answer also comes as a message, which is not shown twice.
- **M4. A new thread does not take the model of the open one. State:** done, unless the settings name a model for new
  threads or something is typed on the page for the new thread.
- **M5. A new thread keeps the access of the last new one. State:** done, by a test. The folder starts over too.
- **M7. Moving a thread to the Archive goes to another thread. State:** done, with "Done, Ctrl+Z to undo" for five seconds.
  Another key ends the claim on Ctrl+Z, which then undoes typing again.
- **M8. Renaming breaks the list. State:** done.
