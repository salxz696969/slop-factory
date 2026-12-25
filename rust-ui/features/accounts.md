# Accounts: points 1 and 16 of the feature list

Both are done, and `cloud/rust-features` is merged.

## What works

**Point 1, using a saved reset.** On the usage page (Ctrl+U) the card of an account says how many resets its plan has saved and when they
expire, with a button for each kind. It always asks first. While it runs the button says "Using…" and does nothing, and then the card says what came
of it and shows the new limits. An account without resets has no button. Claude's resets are read only with "Usage access"; without it the card has
a button that allows it.

- Server: `rust/src/core/reset_credits.rs`. Window: `rust-ui/src/resets.rs`.
- One reset at a time for each sign-in: a second click, also in another window, is refused and does not wait for its turn. After an answer
  that is not clear the next try is the same request again, so it is spent once. This memory ends with the program, as in the TypeScript version.
- The token of Claude goes only to Claude. It follows to no other address, and no error repeats what the service said.

**Point 16, the order of the accounts.** The usage page and "Account priority" on the Settings page show the same order: numbered providers
with numbered accounts in them. An account is dragged inside its provider, a whole provider by its head.

- `rust-ui/src/order.rs` has the order and the dragging for both pages; `priority.rs` and `limits.rs` only draw the rows.
- `accountPriority` stays the flat list with the same fields. A mixed list is shown in groups and is written that way at the first change.
- What is dragged is worked out anew in each picture from the present list, so lists that change meanwhile do no harm. It is saved once.

## Keys

No shortcut of the whole app. On an account or a provider that was clicked or reached with Tab: **Alt+Up and Alt+Down** move it. While something
is dragged, **Escape** puts it back.

## Choices

- Point 1 existed twice. This version stays, and took over from the other one: refusing a second click, a request for each credit, an end before
  the window gives up, and "Allow" on the card. The unused draft `ranking.rs` is deleted.
- An account below the line "Not in the order" is not in it. Dragging one over the line puts it in, and under the line takes it out, as "Add" and the
  cross do. A provider with nobody in the order stands at the end and cannot be dragged, because the list has nothing to keep of it.
- With nobody in the order nothing is dimmed, because no account is behind another one.
- The usage page also shows accounts that report no limits, when chats can move to them. Otherwise the two pages would have different orders.
- An account that is not found belongs to the provider its model names, else to that of the one before it.
- The button "Add account" with its list is gone. An account that is added gets its usual model, which can be changed in its row.

## Not seen here

- No real reset was ever used. Codex was clicked through with the stand-in; Claude's service was a stand-in in tests only, so **how Claude's
  resets look in the window was not seen.**
- At 640 x 480 the settings of an account overlap on the Settings page. That was so before and belongs to point 9.

## To try on the laptop

1. The usage page with an account of Claude: press "Allow" and wait a moment. Compare the number and the date with claude.ai. **Using one spends it for real.**
2. Drag accounts and a whole provider on the usage page, also past the edge so that it scrolls, and look at Settings in a second window.
3. Let go outside of the window, and press Escape in the middle of a drag.
4. Click an account and move it with Alt+Up and Alt+Down.
