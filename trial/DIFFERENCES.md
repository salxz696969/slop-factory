# Differences between the Rust server and today's app

Found by doing the same steps in the real web app on both servers, on the same made-up data (see `trial/compare/`). Rust server of commit `2be7dd42` on `cloud/rust-app`. This list grows while the comparison runs; the newest state is always on `cloud/rust-compare`.

**Serious** = something the owner does every day does not work or loses data. **Medium** = visibly different or a feature is missing. **Small** = a word, a number or a hidden record.

First quick list, being worked out:

- Serious: `POST /api/activity` and the page "Activity and ideas" are missing (404, "Your activity could not be read").
- Medium: Settings has no "Account" part (sign in and out, change account), shows no binary path, and "Authorized clients" stays on "Loading…".
- Medium: usage limits are missing in the bar at the bottom and on the Usage page.
- Medium: "Browser" is switched off in the right panel.
- Medium: no "Start voice input" button, and "Attach files" instead of "Attach files or a secret".
- Small: in the model picker, "Show more" and the advice to update the program are missing.
