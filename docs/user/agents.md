# Agents and accounts

**Settings → Providers** lists your agents. **Add provider** adds one, or a second account of one that you have.

## Which agents there are

Claude Code, Codex, Google Antigravity, GitHub Copilot, Cursor, Gemini CLI, OpenCode, Grok, Qwen, Kimi, Cline, Kilo, Droid, Kiro,
Auggie, Vibe, Junie and Goose. **Other agent** takes any program that speaks
[ACP](https://agentclientprotocol.com): give its name and the arguments that make it speak ACP.

- An agent that is missing on your computer has an **Install** button, which runs the command of its maker. When there is no
  such command for your system, a button opens the page of its maker.
- Claude Code and Codex are built in the most deeply. Of the others you get what they offer over ACP: replies, tools,
  permissions, and mostly models and modes.

## Sign in

Choose the agent in **Settings → Providers**, then **Sign in**. Its page opens in your browser. **Change account** and
**Sign out** are at the same place. In a message, `/login` and `/logout` do it for the chosen agent.

Some agents sign in only in a terminal. Then the app shows you the command.

The sign-in belongs to the agent, not to Slop Factory: signing out here also signs you out in the terminal.

## Several accounts

Give a second Claude account a folder of its own under **CLAUDE_CONFIG_DIR path**, and a second Codex account one under
**Shadow home path**. The account with room left can then take over when another one reaches its limit. **Account priority**
on the same page is their order: drag them.

Each account can have its own name, color, models, start arguments and variables. A variable that is marked as secret is kept
apart and never shown again. It lies in a file that only your user of the
computer can read.

## From a terminal

```sh
slop agents                  # which there are, and which are signed in
slop agents install copilot  # install one
```
