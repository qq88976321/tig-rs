# Choosing the tags in Refs

The `Refs:` line of the diff view names the closest tag, as `git describe --tags` finds it. With tags for
nightly builds or the like, that is not always the interesting one. `--describe` passes arguments to
`git describe`:

```sh
tig-rs show --describe="--exclude 'nightly-*'"
```

=== "with --exclude"

    [![The Refs line names v1.0](../screens/describe-option.png){ width="536" }](../screens/describe-option.png)

=== "default"

    [![The Refs line names nightly-7](../screens/describe-default.png){ width="536" }](../screens/describe-default.png)

Some other examples:

```sh
tig-rs show --describe="--match 'v*'"      # only tags for versions
tig-rs show --describe="--abbrev=4 --long" # another format
```

Write the option behind the subcommand.

!!! note
    With a commit on the command line, as in `tig-rs show HEAD~3`, the line names the closest tag of `HEAD` instead
    of that commit's, like in tig. It is right for the commit that is checked out and for those that you open
    from the main view.
