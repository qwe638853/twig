# Read git state by running the git CLI, not a git library

twig gets status, line counts and merge-bases by running `git --no-optional-locks ...` and parsing its `-z` output, instead of linking `gix` or `git2`. The tree usually sits beside a coding agent that is committing in the same repository; `--no-optional-locks` keeps twig from taking `index.lock` and failing the agent's `git commit`. Running the user's own `git` also means twig agrees exactly with what `git status` prints (config, sparse checkouts, worktrees), and keeps several megabytes of library out of the binary.

## Considered Options

- **gix**: pure Rust and fast, but its status/diff support still lags the CLI on edge cases, and it adds several MB to the binary.
- **git2 (libgit2)**: mature, but a C dependency, harder cross-compilation, and its own subtly different view of the index.

## Consequences

- `git` must be on `PATH`; outside a git repository, or without `git`, the tree simply shows no colours.
- Every call passes `-c core.fsmonitor=false`: a repository's own config can name an fsmonitor command, and twig reads repositories it has no reason to trust. Repositories that rely on the built-in fsmonitor daemon lose that speed-up in twig. Later diff commands must likewise pass `--no-ext-diff --no-textconv`.
- What `-c core.fsmonitor=false` can't cover: a repository-local `filter.<name>.clean` command, which `git status` may run for files whose attributes name that filter. There is no generic switch to turn filters off; `--attr-source` with the empty tree would, but it breaks every Git LFS repository (their files would all look modified). This needs a malicious `.git/config` already on disk, which `git clone` never delivers, and git's own `safe.directory` refuses repositories owned by another user, so twig does not try to go further. Directories the followed terminal reports are only followed when they exist locally and, for `pwd_changed`, when the URL names this host.
- Each refresh spawns a process, so refreshes are driven by file-system events and coalesced, never polled.
