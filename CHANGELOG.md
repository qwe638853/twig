# Changelog

## 0.1.0

The first public release.

- A project tree beside the terminal, coloured by git status with `+N −M` line counts, that follows the terminal's directory.
- Compare with HEAD or with the base branch (`b`), and show only changed files (`c`).
- A read-only viewer pane: syntax highlighting that follows Rex's light or dark appearance, changed-line marks, diffs, search, soft wrap, rendered Markdown and images.
- Go to File (`/`, Cmd+Shift+O), sending paths to the terminal, copying paths, and editing in `$EDITOR`.
- Every key can be rebound in `keys.conf`; the tree remembers its width.
- Works on a remote Rex server on Linux as well as on macOS.
