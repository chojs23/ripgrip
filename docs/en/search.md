# Search

## Tables, consoles and files #go-to
menu: Navigate > Go to
key: go-to

You can find tables, columns, consoles, recent files, commands and settings by name. Press {go-to}, type part of the name and select an item from the list.

![Tables and columns with cust in their name](go-to)

## Commands #command
menu: Help > Find Command
key: commands

You can find any command of ripgrip by name and run it.

## Text in files #in-files
menu: Edit > Find in Files
key: find-in-files

You can search for text in all consoles and in the folders of the **Files** panel. Regular expressions are supported.

To replace text, press {replace-in-files}. All matches are displayed before anything is replaced, and you can exclude individual matches.

With **SQL Pattern**, you can search for SQL by its structure. Names between `$` signs stand for any SQL, and line breaks and comments are ignored. For example, `nvl($a$, $b$)` finds all calls of `nvl` with two arguments, and you can replace them with `coalesce($a$, $b$)`.

## Values in tables #in-data
menu: Edit > Find in Data
key: find-in-data

If you do not know which table contains a value, you can search the data of all tables for it.

![Three products with the word lamp](find-in-data)

The search runs one query for each table. The time and the number of rows are limited for each table, so some matches in large tables might not be displayed.

: This feature is only available for SQL databases. Binary columns are not searched.

## Go back and forward #back
key: back forward

To return to the previous position, press {back}. To go forward again, press {forward}. To go to the position of your last edit, press {last-edit}.

## Bookmarks
menu: Navigate > Toggle Bookmark
key: bookmark

You can add bookmarks to lines and tabs. Your bookmarks are listed in the **Bookmarks** panel, where you can also add a note to each bookmark.
