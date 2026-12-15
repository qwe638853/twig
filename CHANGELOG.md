# Changelog

## Unreleased

- `w` wraps diffs as well as file contents. A wrapped diff line keeps its red or green background, with the `+`/`-` sign on the first row only.
- A line cut at the pane's edge ends in `›`, and while a file or diff has cut lines the footer says `long lines cut — w to wrap`.
- With wrap on, searching scrolls to a match even when the wrapped lines above it push it below the screen.

## 0.1.1

- `twig setup-rex` from a Homebrew install now records Homebrew's `bin/twig` link instead of the versioned `Cellar` path, which `brew upgrade` deletes. If you installed 0.1.0 with Homebrew, run `twig setup-rex` again after upgrading.

## 0.1.0

The first public release.

- A project tree beside the terminal, coloured by git status with `+N −M` line counts, that follows the terminal's directory.
- Switch the baseline between HEAD and the merge-base with the base branch (`b`), and use the changes view to list only the files that differ from it (`c`).
- A read-only viewer pane: syntax highlighting that follows Rex's light or dark appearance, changed-line marks, diffs, search, soft wrap, rendered Markdown and images.
- Go to File (`/`, Cmd+Shift+O), sending paths to the terminal, copying paths, and editing in `$EDITOR`.
- The viewer scrolls one row per wheel or trackpad step, and redraws as soon as its pane is resized.
- Nerd Font file icons, which can be turned off.
- Every key can be rebound in `keys.conf`; the tree remembers its width.
- Works on a remote Rex server on Linux as well as on macOS; Open with default app reaches your Mac through `rex open`.
- Install with Homebrew (`qwe638853/tap/twig`), the `curl | sh` install script, release archives for macOS and Linux (arm64 and x86_64) with `SHA256SUMS`, or `cargo install --git`. `twig setup-rex` adds twig to Rex.
