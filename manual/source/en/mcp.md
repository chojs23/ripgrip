# MCP server
Lets AI tools such as Claude Code or Cursor look at your databases through ripgrip.

## Turn it on #on
menu: File > MCP Server

1. Tick **Enable MCP server**.
2. Tick the data sources that the tool may use. All others stay invisible to it.
3. Click **Auto-Configure** beside your tool, and restart it.

![The window of the MCP server, with one data source ticked](mcp)

ripgrip knows Claude Code, Codex, Cursor and GitHub Copilot. For another one, **Copy Config** copies the settings for it.

ripgrip has to be running while the tool uses it.

## What a tool can do #tools

It can list data sources and tables, read their structure, run queries and ask for plans. A query returns up to 1,000 rows and stops after 30 seconds.

Your passwords are never sent. What a query reads goes to the service behind the tool, so think twice about data of customers.

## Let it write #write

Choose **Read and write** beside a data source. Before each statement, ripgrip shows it to you and waits. {=enter} doesn't confirm it. If you
don't answer within 40 seconds, it is refused.

: The check goes by the text of a statement and can't see what a function does inside. A database user without write permissions is
the safest choice.
