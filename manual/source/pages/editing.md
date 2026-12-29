# Editing data
Changes stay in the window until you submit them. Then all of them are written, or none.

![A changed, a deleted and a new row](edit-pending)

Blue cells are changed, gray rows will be deleted, and green ones are new.

## Change cells #cells

Double-click a cell, or press {=enter} and type. {=tab} goes on to the next cell. To put one value into many cells,
select them first.

| | |
| --- | --- |
| {data.null} | Set to NULL |
| {data.default} | Set to the default of the column |
| {data.choose} | Choose from a list, for foreign keys, enums and booleans |
| {data.sql} | Enter SQL instead of a value, such as `now()` |
| {data.clone} | Add a copy of the row |
| {data.delete} | Delete the selected rows |
| {=secondary-z} | Undo the last change |

The context menu can also generate a UUID, and load a cell from a file or save it to one.

## Paste from a spreadsheet #paste

Copy cells in Excel or another table and press {=secondary-v}. They fill the table from the selected cell on, and missing rows are added.

## Submit
key: run

**Preview Pending Changes** shows the SQL. The green arrow, or {run}, submits it in one transaction.

![The statements for the changes above](edit-preview)

If somebody else has changed one of your cells in the meantime, ripgrip asks which value should win:

![A cell with two new values](edit-newer)

**Revert Changes** throws away what is not submitted.

## What can't be edited #limits

- Views, and results that read from several tables
- Results without the primary key of their table
- Computed columns

Tables without a primary key work, as long as ripgrip can tell their rows apart.
