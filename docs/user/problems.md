# When something is wrong

**An agent is "Not found".** Install it with the button in **Settings → Providers**, then choose **Check again**. If it is there but in an
unusual place, write that place under **Binary path** or **Program**.

**The sign-in page does not open.** Choose **Copy sign-in link** and open it yourself. If the last page does not load, copy its whole
address into the field below.

**The agent says that it is signed out, but it works in my terminal.** The account may use another folder. Compare
**CLAUDE_CONFIG_DIR path** or **CODEX_HOME path** with the one in your terminal.

**A limit is reached.** Choose another account or model below the message, or wait. See [Limits and cost](./usage.md).

**The agent does not know a new skill or MCP server.** Choose **Restart agent** in the command menu. The chat stays.

**A project is gone after I moved its folder.** Choose **Change folder…** in its menu, or run `slop moved <old folder> <new folder>`.

**The microphone hears nothing on a Mac.** Look in **System Settings → Privacy & Security** under **Microphone** and **Speech
Recognition**, and turn Slop Factory on in both.

**The app does not start.** Run it from a terminal; it says there why. Only one app can use the same data at a time.

**Something else.** Write it on the [issues page](https://github.com/salxz696969/slop-factory/issues) with your system and the version, which
`slop --version` prints. Leave out keys and private code.
