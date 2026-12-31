# MCP servers

An MCP server gives agents more tools, such as a database, your notes or a test browser. Add it once in **Settings → MCP servers**, and
every agent gets it in its next chat. **Restart agent** in the command menu brings it into the open one.

## Add one

Choose **Add server**. There are two kinds:

- **Command**: a program on your computer, such as `npx -y @playwright/mcp@latest`
- **Address**: a server on the internet, such as `https://example.com/mcp`

Most servers show a piece of JSON on their page. Paste it under **From the page of the server** and the fields fill themselves.

A key goes into a variable, or into a header for an address. It is stored apart from your settings and never shown again. It lies
in a file that only your user of the computer can read.

**Try** starts the server and lists its tools. The switch beside a server turns it off without removing it.

An agent that cannot use servers at an address gets only those that are commands. Servers that you set up in the agent itself stay as they
are.

## From a terminal

```sh
slop mcp                                          # the list
slop mcp add tests npx -y @playwright/mcp@latest  # a program
slop mcp add notes https://example.com/mcp        # an address
slop mcp check tests                              # ask it for its tools
slop mcp off tests                                # or on, or remove
```
