## Slop Factory in Rust 3

One Windows program, `slop-factory.exe`: the window and the server together, without Node or a web page inside.

**New since version 2**

- **The whole window in the color of the project:** the bar with Search and the tabs of the views and the bar at the bottom have the color of the open project too, a little darker than the strip with the project tabs. Home stays gray.
- **The bottom bar shows how busy the computer is:** RAM, CPU with its speed, GPU, Wi-Fi (or LAN) and disk, each with a small upright bar. The bars go from green to yellow at 60 percent, orange at 80 and red at 90. Wi-Fi is always green. Hold the mouse on a part to read more, and click to see which programs use the memory. In a small window the words go first, then disk, Wi-Fi and GPU.
- **Buttons at the top right** open files, browser, changes, terminal and side chat. The window keeps the normal title bar of Windows.
- **A new look for everything that floats:** menus, lists, dialogs and the settings are black, gray and blue.
- **Side chats** (`/btw`) stand right of the main chat. While a page, a file or another view is open, they float beside the main chat.
- **Thread groups that tell the truth:** "Recently done" has only what is really done. What asks something, failed, stopped or is not finished is under "Needs my input" and says why. A small model reads the end of each reply for this, which uses a little of your plan. A done thread goes to Archive after you read it for 10 seconds; Ctrl+Z brings it back.
- **Ctrl+Tab** lights the threads in the list itself, first the one that was open before.
- **Work in color:** a moving star and a changing word while an agent works, and green or red signs for what it did.
- **"Send now"** lets Claude read a message at once while it works. A message counts as read when Claude has really read it.
- **Notifications of Windows** when a thread is finished or needs you, and you are not looking at it.
- **An Update button** at the foot of the thread list when there is a newer version. It waits for threads that work, backs up your threads, and goes back to the old version if the new one does not open.
- **Links in replies** have a color and a sign for where they lead: web, this computer, file, picture, mail or thread.
- **A short command menu (Ctrl+Shift+P):** it opens with a few groups instead of a long list. "This thread...", "Show..." and "Open project..." open lists of their own, and "All shortcuts..." has everything the app can do, with its keys. Typing searches all of it.
- **Your own shortcuts:** Settings, "Shortcuts", has a text box for each action. Type the keys as words, such as `ctrl+shift+s`, and press Enter. An empty box means no keys, and "Put back" gives the usual ones again.
- **New keys:** Alt+1 to 4 open the first thread of Recently done, Needs my input, Working and Archive. Alt+Shift+1 to 4 show the chat, browser, files and changes. New thread is Ctrl+Shift+O, a new thread in Home Ctrl+Shift+N, a new window Ctrl+Alt+N. Zoom in is only Ctrl and the plus key.
- **Pinch to zoom:** two fingers on the touchpad, or Ctrl and the mouse wheel, magnify the window at the mouse. Ctrl and + or - still make everything larger or smaller.
- **Providers are boxes** that can be dragged to the top, and the mouse is a hand over what can be dragged.
- **Tips** are a line above the message box, as wide as the box. All of it can be clicked, and the cross at the right end puts it away.
- The limits in the bottom bar follow the work of Claude, the logos of the agents are back, and the dialogs for folders and files stay in front.

**Update from version 2:** close Slop Factory and open the new file. Your threads, settings and unsent text stay where they are. From this version on, the Update button does it.

**Start:** download `slop-factory.exe` and open it. Windows may warn about it, because the file is not signed. Claude Code and Codex must be installed and signed in on the computer.

**Not tried yet:** GPU, disk, processor speed and Wi-Fi in the bottom bar were only tried with made-up numbers. The new keys inside a real web page, notifications, pinch to zoom on a real touchpad and real web pages were only tested with stand-ins, not on a real Windows.

**Coming from the web version?** Bring your threads along before the first start. The original is only read:

`slop-factory.exe import <folder that holds settings.json> %USERPROFILE%\.slop-factory-rust-full\userdata`

SHA-256: `51d526503caf41bf6b70c28969e952d232ec0a11ae47ac4508efe9fa3165ec7e`
Built from `27269b15` of `cloud/rust-v3-release`.

Unofficial fork of T3 Code. Not affiliated with T3 Tools, Inc.
