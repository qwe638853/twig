# Read git state by running the git CLI, not a git library

twig gets status, line counts and merge-bases by running `git --no-optional-locks ...` and parsing its `-z` output, instead of linking `gix` or `git2`. The tree usually sits beside a coding agent that is committing in the same repository; `--no-optional-locks` keeps twig from taking `index.lock` and failing the agent's `git commit`. Running the user's own `git` also means twig agrees exactly with what `git status` prints (config, fsmonitor, sparse checkouts, worktrees), and keeps several megabytes of library out of the binary.

## Considered Options

- **gix**: pure Rust and fast, but its status/diff support still lags the CLI on edge cases, and it adds several MB to the binary.
- **git2 (libgit2)**: mature, but a C dependency, harder cross-compilation, and its own subtly different view of the index.

## Consequences

- `git` must be on `PATH`; outside a git repository, or without `git`, the tree simply shows no colours.
- Each refresh spawns a process, so refreshes are driven by file-system events and coalesced, never polled.
