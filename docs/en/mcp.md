# MCP server

With the MCP server, AI tools such as Claude Code and Cursor can query the databases that you have added to ripgrip. The MCP server is turned off by default.

## Turn on the server #on
menu: File > MCP Server

1. Select **Enable MCP server**.
2. Select the data sources that AI tools may use.
3. Click **Auto-Configure** beside your AI tool.
4. Restart the AI tool.

![The window of the MCP server, with one data source ticked](mcp)

**Auto-Configure** is available for Claude Code, Codex, Cursor and GitHub Copilot. To connect another tool, click **Copy Config** and paste the copied text into the settings of the tool.

ripgrip must be running while you use the AI tool.

## Available functions #tools

AI tools can do the following:

- List data sources and tables
- View the structure of tables
- Run queries
- View query plans

Up to 1,000 rows are returned for each query. Queries that take longer than 30 seconds are stopped.

Passwords are not passed to AI tools. The data returned by a query is sent to the provider of the AI tool.

AI tools can also query the other databases on the server of a selected data source, as far as its database user has access to them.

## Allow changes #write

By default, AI tools can only read data. To allow changes as well, select **Read and write** beside the data source.

When an AI tool tries to change data, the statement is displayed in a confirmation window. If you do not respond within 40 seconds, the request is rejected.

: Only the text of a statement is checked, so changes that are made inside a function cannot be detected. To rule out changes completely, connect as a database user without write permission.
