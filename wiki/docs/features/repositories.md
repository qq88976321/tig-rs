# SHA-256 and empty repositories

## SHA-256

Repositories with the longer ids work in all views:

```sh
git init --object-format=sha256
```

[![The main view with an id of 64 characters in its title](../screens/sha256.png){ width="731" }](../screens/sha256.png)

Your own commands can ask for the format with `%(repo:object-format)`, which is `sha1` or `sha256`:

```text title="~/.config/tig-rs/config"
bind generic F +echo %(repo:object-format)      # Show the object format
```

`id-width` and `core.abbrev` can be up to 64. `core.abbrev=no` shows whole ids.

## Repositories without commits

tig ends with an error there. tig-rs opens an empty main view, from which ++"s"++ goes to the status view for the first
commit:

[![An empty main view with the message "No commits yet"](../screens/no-commits.png){ width="536" }](../screens/no-commits.png)

## Ambiguous ids

If the beginning of an id matches several objects, the message says so:

```console
$ tig-rs 6bb2
tig-rs: No revisions match the given arguments: short object ID 6bb2 is ambiguous.
```
