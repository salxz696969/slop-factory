# MCP

An MCP gives agents more tools, such as a database, your notes or a test browser. Add it once in **Settings → MCP**, and
every agent gets it in its next chat. **Restart agent** in the command menu brings it into the open one.

## Add one

Choose **Add MCP**. There are two kinds:

- **Command**: a program on your computer, such as `npx -y @playwright/mcp@latest`
- **Address**: a server on the internet, such as `https://example.com/mcp`

Most of them show a piece of JSON on their page. Paste it under **From its page** and the fields fill themselves.

A key goes into a variable, or into a header for an address. It is stored apart from your settings and never shown again. It lies
in a file that only your user of the computer can read.

**Try** starts it and lists its tools. The switch beside it turns it off without removing it.

An agent that cannot use an MCP at an address gets only those that are commands.

## What Claude brings

**From Claude** lists the connectors of your claude.ai account and the MCPs that you added in Claude Code. Chats with Claude have them
already, and other agents do not. **Sign in** opens the page of one that asks for it, and **Connectors** opens the list on claude.ai.

One that is marked **From the project** stands in the project's `.mcp.json`. The page shows its name and does not start it.

## From a terminal

```sh
slop mcp                                          # the list
slop mcp add tests npx -y @playwright/mcp@latest  # a program
slop mcp add notes https://example.com/mcp        # an address
slop mcp check tests                              # ask it for its tools
slop mcp off tests                                # or on, or remove
```
