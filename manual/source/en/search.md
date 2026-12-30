# Search

## Tables, consoles and files #go-to
menu: Navigate > Go to
key: go-to

{go-to} finds tables, columns, consoles, recent files, commands and settings by part of their name.

![Tables and columns with cust in their name](go-to)

## Commands #command
menu: Help > Find Command
key: commands

The list contains all commands of ripgrip, including commands that have no shortcut or button.

## Text in files #in-files
menu: Edit > Find in Files
key: find-in-files

This searches your consoles and the folders in the **Files** panel. You can use regular expressions. {replace-in-files}
opens the same window for replacing. ripgrip lists all matches first, and you can exclude individual matches.

## Values in tables #in-data
menu: Edit > Find in Data
key: find-in-data

This searches the rows of all tables for a value.

![Three products with the word lamp](find-in-data)

ripgrip runs one query for each table. The time and the number of rows per table are limited, so some matches in very large
tables may be missing.

: This works only for SQL databases. Binary columns are not searched.

## Go back and forward #back
key: back forward

{back} returns to the previous position. {last-edit} goes to the position of the last edit.

## Bookmarks
menu: Navigate > Toggle Bookmark
key: bookmark

You can bookmark a line or a tab. The bookmarks are listed in the **Bookmarks** panel, where you can add notes to them.
