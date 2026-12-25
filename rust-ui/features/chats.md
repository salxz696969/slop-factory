# Group Chats: points 11 and 6

This file says what is done, so that another session can go on.

- [x] Point 11: one key that always puts the keyboard into the message box of the main chat
- [x] Point 6: a floating chat that can be put aside and brought back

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

## Point 6: Alt+F and the floating chat

A side chat in a small panel over the window (`src/floating.rs`), in the gray of the side chats. **Alt+F**, the command `floatingChat.toggle`,
starts one from the open thread, brings it back, goes into it, and from there puts it aside. It can be changed in `keybindings.json`,
works in pages and terminals, and is in the command palette.

- It stays while the person goes to other threads, projects and the page of a new thread. Its head moves it, its edges and corners
  resize it, and it never leaves the window: in a small one it gets smaller and is as large as before afterwards.
- Put aside with Alt+F or the line in its head, it is a small button at the right edge, which can be dragged up and down. A dot there
  says that it works (blue), needs an answer (yellow), has a new reply (green) or failed (red). A click brings it back.
- Its reply goes on meanwhile, and its draft, place and size are there after a restart, also after the program was ended by force.
- A side chat beside the thread has a button that lets it float, and the panel has one that puts it beside the chat.
- Its layers move like menus (`loose` in `motion.rs`), and pages of the browser get holes for them.

Choices:

- One for each window. When another side chat is made to float, the one before stands beside the chat.
- It begins with what the open thread knows, as side chats do, so without an open thread it says that one is needed.
- The cross closes it. Ctrl+Shift+T opens it again beside the chat, and one in which nothing was written is deleted.
- Alt+C puts it aside only when it lies over the message box of the main chat. At first it lies above it.
- Escape in a side chat, floating or not, stopped the reply of the main chat. Now it stops only the reply of that side chat.
- After a restart the keyboard is in the main chat. A window that closes leaves its floating chat to the first one, put aside, unless
  there is one already.
- When the program ends right after it came to the screen, it is put aside at the next start, as threads stay closed then.

Tried in the window on Linux with stand-ins: a long reply while put aside, a restart by force with a draft, moving and resizing over a page
and a terminal, its model list, and windows of 640x480 and 480x320. In Wine the program was started, and Alt+C pressed out of the command
palette and the idea box with letters right after it; Alt alone opened nothing.

To try on the laptop:

1. Alt+F over a real page, moving the panel over it quickly, and typing in it while the page is in front.
2. Alt+F in a page and in a terminal, and back. The Alt key must not switch the keyboard layout or open a menu.
3. With the text size of Windows, and on a second screen with another scaling.
