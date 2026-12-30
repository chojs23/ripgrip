# MCP server

AI tools such as Claude Code and Cursor can access your databases through the MCP server of ripgrip.

## Turn on the server #on
menu: File > MCP Server

1. Tick **Enable MCP server**.
2. Tick the data sources that the tools may use. The tools cannot see the other data sources.
3. Click **Auto-Configure** beside your tool and restart the tool.

![The window of the MCP server, with one data source ticked](mcp)

**Auto-Configure** works with Claude Code, Codex, Cursor and GitHub Copilot. For other tools, click **Copy Config** and paste the
text into the settings of the tool.

ripgrip must be running while you use the tool.

## Available functions #tools

The tools can list data sources and tables, read the structure of tables, run queries and show query plans. A query returns up to 1,000 rows. ripgrip stops queries that take longer than 30 seconds.

ripgrip does not send passwords. The AI tool sends the rows of a query to its provider.

## Allow changes #write

Choose **Read and write** beside the data source. ripgrip shows each statement and runs it after you confirm. Pressing
{=enter} does not run it. If you do not answer within 40 seconds, ripgrip rejects the statement.

: ripgrip checks the text of the statement, so it cannot detect changes that a function makes. To block all changes, use a
database user without write permission.
