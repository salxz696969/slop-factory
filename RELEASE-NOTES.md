## Slop Factory in Rust 3

One Windows program, `slop-factory.exe`: the window and the server together, without Node or a web page inside.

**New since version 2**

- **One bar at the top:** the bar with the tabs is the title bar too, with larger buttons to minimize, maximize and close. Beside them are buttons for files, browser, changes, terminal and side chat.
- **A new look for everything that floats:** menus, lists, dialogs and the settings are black, gray and blue.
- **Side chats** (`/btw`) stand right of the main chat. While a page, a file or another view is open, they float beside the main chat.
- **Thread groups that tell the truth:** "Recently done" has only what is really done. What asks something, failed, stopped or is not finished is under "Needs my input" and says why. A small model reads the end of each reply for this, which uses a little of your plan. A done thread goes to Archive after you read it for 10 seconds; Ctrl+Z brings it back.
- **Ctrl+Tab** lights the threads in the list itself, first the one that was open before.
- **Work in color:** a moving star and a changing word while an agent works, and green or red signs for what it did.
- **"Send now"** lets Claude read a message at once while it works. A message counts as read when Claude has really read it.
- **Notifications of Windows** when a thread is finished or needs you, and you are not looking at it.
- **An Update button** at the foot of the thread list when there is a newer version. It waits for threads that work, backs up your threads, and goes back to the old version if the new one does not open.
- **Links in replies** have a color and a sign for where they lead: web, this computer, file, picture, mail or thread.
- **Pinch to zoom:** two fingers on the touchpad, or Ctrl and the mouse wheel, magnify the window at the mouse. Ctrl and + or - still make everything larger or smaller.
- **Providers are boxes** that can be dragged to the top, and the mouse is a hand over what can be dragged.
- **Tips** are a pill above the message box.
- The limits in the bottom bar follow the work of Claude, the logos of the agents are back, and the dialogs for folders and files stay in front.

**Update from version 2:** close Slop Factory and open the new file. Your threads, settings and unsent text stay where they are. From this version on, the Update button does it.

**Start:** download `slop-factory.exe` and open it. Windows may warn about it, because the file is not signed. Claude Code and Codex must be installed and signed in on the computer.

**Not tried yet:** notifications, pinch to zoom on a real touchpad and real web pages were only tested with stand-ins, not on a real Windows.

**Coming from the web version?** Bring your threads along before the first start. The original is only read:

`slop-factory.exe import <folder that holds settings.json> %USERPROFILE%\.slop-factory-rust-full\userdata`

SHA-256: `d32fb30ad2130ac498c3ee8f8e607a09ff9be46db2322d5a01ceb9f9b85f79eb`
Built from `087a17b2` of `cloud/rust-v3`.

Unofficial fork of T3 Code. Not affiliated with T3 Tools, Inc.
