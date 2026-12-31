This directory contains the shell bindings for skim.

Note that the content in this directory is copied from
[fzf](https://github.com/junegunn/fzf/tree/master/shell) and modified to fit
skim.

## Test changes

Run `SKIM_TEST_SHELLS_REQUIRED=1 cargo nextest run --test shell` on Unix with
Bash (with Readline), Zsh, Fish, Nushell, and Zellij 0.44 or later on `PATH`.
The Nix test shell provides these tools. Without `SKIM_TEST_SHELLS_REQUIRED`, a missing shell is
skipped.

The tests load both the checked-in completions and the output of `sk --shell`.
They also load `sk --shell … --shell-bindings` and check widget registration,
picker arguments, and command-line edits. Add cases to `tests/shell/check.*`
when you change a shell integration.

The `*_widgets` tests use a Zellij pane with a clean interactive shell and the
real `sk` binary. They send Ctrl-T, Ctrl-R, and Alt-C in Bash, Zsh, Fish,
and Nushell, then check the picker results and the effect of accepting a selection. They
also test Tab path completion in Bash and Zsh.
