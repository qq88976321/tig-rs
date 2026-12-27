# Fixed bugs

Bugs of tig that you do not have to work around any more. The numbers are those of
[jonas/tig](https://github.com/jonas/tig/issues); [NEWS-rs.md](https://github.com/qq88976321/tig-rs/blob/master/NEWS-rs.md) has the full list with all details.

## Diffs and log

- ++enter++ on a file in the diffstat of a merge goes to the diff of that file (#524).
- ++"e"++ on a file in the diffstat of the log view opens that file (#946).
- The diffstat is laid out again when the window gets another width (#335).
- Text behind a tab is in the right column in highlighted lines and next to wide characters.
- Diffs show their `+` and `-` signs with an old `/etc/tigrc`.

## Views

- `tig-rs --follow <file>` works after the file filter is turned off with ++percent++ (#1283).
- The refs view keeps the order that you chose when it is reloaded (#408).
- The messages of ++comma++ and ++"b"++ in the blame view say which commit they are about (#1315).
- The old graph, `v1`, does not mark branch points as the first commit any more (#984).

## Colors

- `color cursor default default reverse` covers the whole line (#1279).
- `color.branch.plain` of the Git configuration does not replace `color.branch.local` (#862).

## Terminal

- tig-rs ends when its terminal is gone, instead of using all of a CPU (#1466).
