# Group Chats: points 11 and 6

This file says what is done, so that another session can go on.

- [x] Point 11: one key that always puts the keyboard into the message box of the main chat
- [ ] Point 6: a floating chat that can be put aside and brought back

## Point 11: Alt+C goes to the message box

**Alt+C**, the command `chat.focus`, is in `src/to_box.rs`. It was free, can be changed in `keybindings.json`, and is "Write
in the main chat" in the command palette.

- It works from a page, the fields around a page, terminals, files, changes and comments, side chats, the thread list, the
  pages over the window, menus and dialogs. What lies over the box closes, as with Escape; views, terminals and pages stay.
- What is typed after the key waits in `ToBox::late` until the box has the keyboard, so no letter is lost and none goes elsewhere.
  Enter in it sends what was typed before it, and not what came after.
- In a page the key is caught by `AcceleratorKeyPressed`. WebView2 waits during that, so the window only gets a message there
  (`leave_page`) and calls `SetFocus` with it, before the next letter is read and not only with the next picture.
- After the key no page gets the keyboard by itself (`ToBox::holds`), until the person clicks or goes to the page with a key.
- What was marked in the box is marked again: egui forgets it in a field without the keyboard.
- A question with yes and no stays and hears nothing of the key.

Choices:

- It is for the window of the app, and nothing listens to the key while another program is in front.
- A new tab that asks for its project closes, as with Escape.
- In a dialog that forgets its text when it is closed, such as "Add project", the text is gone as after Escape.

Merged: `cloud/rust-features` had a version of its own, made at the same time. This one stayed. Taken over from there: its name `chat.focus`, that
Alt alone opens no menu of the window, that every key of the app that leaves a page takes the keyboard at once, the order of keys out
of pages, and its tests. For the last merge: the notes about two versions of point 11 in `FEATURES.md` can go.

Tests: `to_box.rs` has one for every place, `webview2.rs` one with real windows. That one and the others there ran in Wine.

To try on the laptop, because the cloud has no WebView2:

1. Click into a field of a page, such as a search, type, press Alt+C and at once a word, fast. The whole word is in the message box.
2. The same with a page that takes the keyboard by itself, a page in full width (Alt+0), and with the search in a page (Ctrl+F).
3. A finger on a touch screen into a page after Alt+C: Windows may not say that this was a click, and then the page does not get the
   keyboard. A click with the mouse does it.
