# tig-rs news

## 0.2.0

Issue and pull request numbers are those of [jonas/tig](https://github.com/jonas/tig).

- With `wrap-lines` enabled, the continuation lines of the first line of a view are marked with `+` and count as part of that line, like those of all other lines.
- `wrap-lines` works together with line numbers: the text is split for the space next to them instead of the whole view width, which used to cut off the end of every full line. Wrapped lines are split again, keeping the cursor on the same text, when line numbers are toggled or need another digit and when the view is resized (which used to leave them split for the old width).
- The parts of a wrapped line share one line number, which is also what `:<number>` goes to. When every line is numbered (`line-number:yes,interval=1`) the other parts have an empty number and no `+` in front.
- New option `diff-file-line-number` (bool, default no): the line number column of the diff and stage views shows the line numbers of the files, the old one for removed lines and the new one for all others, instead of those of the view.
- With `wrap-lines` enabled, opening the editor or a file from a diff, blob or grep view goes to the right line. The parts of a wrapped line used to be counted as lines of their own.
- Tab stops are counted from the start of the line in display columns. They used to start over behind highlighted text and to count bytes, which misplaced text after a tab in highlighted lines and in lines with multibyte characters, and cut it off with `wrap-lines`.
- `diff-highlight = yes` uses a built-in highlighter and no longer needs Git's `diff-highlight` script and Perl. It marks the same parts, except that it never splits a multibyte character and also compares lines at the end of files without a final newline. To keep using the script set `diff-highlight = diff-highlight` (or its path); its `color.diff-highlight.*` Git settings only apply then.
- `wrap-lines` also applies to the lines of a word diff (`word-diff = yes`).
- Diffs show their `+` and `-` signs when `/etc/tigrc` comes from a tig package that is older than the `diff-indicator` option. The file replaces the built-in configuration, so the option was off instead of on as documented.
- #779, #1238: with `wrap-lines` enabled, the stage view can stage, unstage and revert single lines, partial chunks, whole chunks and split chunks that contain wrapped lines (the patch is rebuilt from the unwrapped text); the "Staging is not supported for wrapped lines" refusal is gone.
- #1233: in a stage view showing several files, `status-update` on a file whose diff has no chunks (empty new or deleted file, pure rename or copy, mode change) now updates that file by applying its diff header; updating all files from a stage view opened from the main view includes such files instead of failing with "Failed to update files".
- #1017: the stage view of an untracked symbolic link shows `symbolic link to <target>` instead of the content of the file the link points to (dangling links and links to directories can be shown too).
- #1176: files added with `git add --intent-to-add` are listed only under "Changes not staged for commit" (status `A`) and no longer also as staged (`git diff-index` is now run with `--ita-invisible-in-index`, which needs git 2.11); reverting such a file in the status view takes back the intent-to-add (the file becomes untracked again) instead of running `git checkout`, which emptied the file.
- #1311: the stage view of staged and unstaged changes honours `diff.orderFile` from the Git configuration (passed as `-O<file>` to `git diff-index`/`git diff-files`; `~` is expanded, a relative path is relative to the top of the working tree); the status view keeps the order of `git status`.
- #1461: `e` (edit) on a commit header or message in the diff and log views rewords the commit with `git history reword` (git 2.54 or newer; older git gets a message instead of "Nothing to edit").
- #1436 (issue #1435): new command-line option `--describe=<args>` (after the subcommand, e.g. `tig show --describe="--exclude 'next-*' --contains"`): the space-separated words are added to the `git describe --tags` call behind the diff view's `Refs:` line; `tig -h` lists it.
- #946: `e` (edit) on a diff stat line of the log view opens that file (the new name for renames) instead of reporting "Nothing to edit" or opening a file left over from another view; names git truncated to `.../x` still cannot be edited.
- #524: Enter on a diff stat line of a merge commit jumps to the combined diff of that file (looked up by name, no longer by position, which picked the wrong file or failed); for a file without combined diff the message is now "The merge has no combined diff for this file" and `%(file)` (edit, blame) still names the selected file.
- #353: jumping to a chunk with `@` (the `:/^@@` search) scrolls so that the whole chunk is shown, or puts the chunk header on the first line when the chunk is higher than the view; other searches scroll as before.
- #1149: with `wrap-lines` and `diff-highlight` both on, diff lines marked up by diff-highlight are wrapped like all other lines (the highlight is carried over to the continuation lines).
- #1479 (fixes #1283): `tig --follow <file>` no longer fails after the file filter is toggled off with `%`; --follow is left out of the git command while the filter is disabled.
- #1466: tig exits with "Lost connection to the terminal" instead of spinning at 100% CPU when the terminal has gone away without a SIGHUP reaching tig.
- #1477: after moving focus with view-next (Tab) in a split view, next/previous (Up/Down) move the cursor in the focused view instead of always driving the parent view; opening or maximizing a view restores the old behaviour.
- #1378: the `?` (confirm) flag of a user-defined command now also applies to internal commands: `bind generic x ?:toggle date` asks "Run `toggle date`?" first instead of silently ignoring the flag.
- #1445: new option `show-loading` (bool, default yes = old behaviour); when off, a loading view keeps its previous contents until the first output arrives and its title shows no elapsed-time counter.
- #1431 (issue #1430): new option `terminal-title` (bool, default no); when on, the terminal window title is set to `tig (<repo>): <view>` with OSC 0 and the previous title is saved/restored with the xterm title stack.
- #271: the options menu (`o`) also accepts `j`/`k` to move and `q` to leave, next to the arrow keys and Escape; item hotkeys keep precedence.
- #1296: rev-list flags in `main-options` that do not work with the revision graph (`--follow`, `--no-merges`, `--author=`, `--grep=`, `-S`, `-G`, `-L`) now disable the graph like they do on the command line, instead of drawing a broken graph.
- #335: when a terminal resize changes the width of a displayed diff, stage or log view that shows (or is still loading) a diffstat, the view is reloaded so that the diffstat is laid out for the new width.
- #445: `tig` no longer exits with "No revisions match the given arguments." in a repository without commits; it opens an empty main view with the message "No commits yet" (exit code 0), from which e.g. the status view can be used.
- #1174: `tig <id>` with an ambiguous abbreviated object ID now dies with "No revisions match the given arguments: short object ID <id> is ambiguous." instead of only the generic message.
- #926: a trailing `# comment` on a tigrc `bind` line for a user-defined command (`!...`, `:...`) is kept as its help text: the help view shows it in an aligned column after the command and help search matches it (upstream issue #809).
- #1302: SHA-256 repositories (`git init --object-format=sha256`) are supported: the id length follows `extensions.objectformat` (64 hex digits instead of 40) in all views; new `%(repo:object-format)` variable (`sha1` or `sha256`); `id-width` and `core.abbrev` accept up to 64 and are limited to the id length of the repository; `core.abbrev=no` (full ids) and `core.abbrev=auto` are understood.
- #408: refs view keeps the sort field chosen with `:toggle sort-field` across reloads (it used to fall back to the ref name while keeping the sort order).
- #984: graph v1 (`commit-title-graph = v1`) no longer draws branch points with the initial-commit symbol; only commits without parents get it, as in graph v2.
- #862: `color.branch.plain` from the git configuration no longer overrides the colour set by `color.branch.local` (both map to `main-ref` in the default `git-colors`); it still applies when `color.branch.local` is not set.
- #1279: a cursor colour defined by an attribute instead of a background colour (`color cursor default default reverse`, also `underline`/`standout`) now covers the whole line, not only the drawn text.
- #1260: `%(remote)` of a local branch is now its tracking remote (`branch.<name>.remote`, taken from the `git config --list` output tig already reads) instead of always the default `origin`; branches without a tracking remote still give `origin`, and in views where several refs share a commit a remote ref of that commit keeps deciding.
- #1315: blame navigation is documented (new "Blame and diff navigation" section in doc/manual.adoc, upstream PR #1373), and the blame status messages for `,` (`:parent`) and `b` name the commit: "Commit 1234abcd (blamed for the selected line) has no parents with this file", "Commit 1234abcd is already being displayed".
- PR #985: in the default line-graphics mode the commit graph draws ordinary commits as a bullet (ACS_BULLET), merges as a diamond (ACS_DIAMOND) and the initial commit as `@` instead of `o`, `M` and `I`; `o` is now used for boundary commits only. `line-graphics = ascii` and `utf-8` are unchanged. (In `:save-display` output the bullet and diamond read `~` and `` ` ``.)
- PR #945 (issue #631): new value `v2-horizontal-crossover` for `commit-title-graph` (e.g. `set main-view-commit-title-graph = v2-horizontal-crossover`): where graph lines cross, the horizontal line is drawn over the vertical one and coloured like the line it belongs to. The default `v2` is unchanged; `:toggle commit-title-graph` now cycles no, v2, v2-horizontal-crossover, v1. Unlike the upstream patch, turn-left and horizontal symbols are never replaced by a turn-down, and each crossing takes the colour of its own horizontal line (also when that is the first palette colour, or when a row has several horizontal lines).

## 0.1.0

First release: a port of upstream tig 2.6.1-27-gfb7835f to Rust. It behaves the same, with less
time and memory, except for:

- The program is called `tig-rs` instead of `tig`, also in its version, help and error messages, so that it can be installed next to upstream's tig. Configuration files and environment variables keep their names.
- tig-rs has a configuration file of its own, `$XDG_CONFIG_HOME/tig-rs/config` or `~/.config/tig-rs/config`. It is read after the system and user configuration that it shares with tig, so it can hold what should differ between the two.
- #970: new environment variable `TIGRC_EXTRA`: path of a configuration file to load instead of `~/.config/tig-rs/config`; if it is empty, none is loaded.
