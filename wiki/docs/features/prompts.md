# Prompts and their history

The prompts for commands (++colon++), searches (++slash++, ++question++), grep and `%(prompt)` can be edited
with the keys of readline.

| Key | Action |
|---|---|
| ++left++, ++right++, ++home++, ++end++ | Move |
| ++ctrl+a++, ++ctrl+e++ | Go to the start or the end |
| ++ctrl+left++, ++ctrl+right++, or ++alt+b++, ++alt+f++ | Go back or forward one word |
| ++ctrl+w++ | Cut back to the previous space |
| ++alt+backspace++, ++alt+d++ | Cut the word before or behind the cursor |
| ++ctrl+u++, ++ctrl+k++ | Cut everything before or behind the cursor |
| ++ctrl+y++ | Paste what was cut last |
| ++up++, ++down++, or ++ctrl+p++, ++ctrl+n++ | Previous or next entry of the history |
| ++esc++, ++ctrl+c++, ++ctrl+g++ | Leave the prompt |

The keys cannot be changed, and `~/.inputrc` is not read.

## Long lines

A line that is longer than the window is scrolled instead of cut off:

[![A command that is longer than the window, scrolled to its end](../screens/prompt-long.png){ width="406" }](../screens/prompt-long.png)

## History

++up++ brings back previous commands and, at the search prompts, previous searches. Here after pressing
++colon++, ++up++, ++up++:

[![The command "toggle author" from the history, at the prompt](../screens/prompt-history.png){ width="406" }](../screens/prompt-history.png)

They are kept for the next time in `~/.local/state/tig-rs/history`, or below `$XDG_STATE_HOME` if that is set.
Answers to `%(prompt)` are not saved.

```text title="~/.config/tig-rs/config"
set history-size = 100  # keep fewer commands and searches than 500
```

`set history-size = 0` turns the file off; the history then ends with the program.
