<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/logo-dark.svg">
    <img alt="twig" src="docs/img/logo-light.svg" width="240">
  </picture>
</h1>

<p align="center">A lightweight project tree and read-only file viewer for the <a href="https://www.superlogical.com/rex">Rex</a> terminal.</p>

![twig in a Rex tab: the file tree with changed files and line counts, comparing the branch with main, a diff in the viewer, rendered Markdown, an image, and Go to File](docs/img/demo.gif)

twig sits beside the terminal you work in, usually the one running your coding agent. It shows the project's files coloured by git status with `+N −M` line counts, follows the terminal's working directory, and opens files, diffs, rendered Markdown and images in a viewer pane without leaving Rex. It is one small Rust binary, driven by file-system events rather than polling: the idle tree uses about 8 MB and no CPU. It is inspired by [frex](https://github.com/antonarhipov/frex) by Anton Arhipov (see [Credits](#credits)).

## Install

twig needs [Rex](https://www.superlogical.com/rex) and git. Pick one of these, then run `twig setup-rex` to add twig to Rex.

**Homebrew** (macOS and Linux):

```sh
brew install qwe638853/tap/twig
twig setup-rex
```

**Install script**: downloads the latest release for your OS and CPU, checks it against `SHA256SUMS`, and puts `twig` in `~/.local/bin` without sudo. It never runs `twig setup-rex` for you.

```sh
curl -fsSL https://raw.githubusercontent.com/qwe638853/twig/main/install.sh | sh
twig setup-rex
```

Set `TWIG_VERSION=0.1.0` to pin a version, or `TWIG_INSTALL_DIR` to install somewhere else.

**Release archives**: each [release](https://github.com/qwe638853/twig/releases) has `twig-VERSION-TARGET.tar.gz` for `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-musl` and `x86_64-unknown-linux-musl`, plus `SHA256SUMS`. An archive holds one folder, `twig-VERSION-TARGET/`, with `twig`, `README.md` and `LICENSE` inside. The Linux binaries are statically linked.

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing      # sha256sum on Linux
tar -xzf twig-0.1.0-aarch64-apple-darwin.tar.gz
mv twig-0.1.0-aarch64-apple-darwin/twig ~/.local/bin/
twig setup-rex
```

**From source** (needs a Rust toolchain):

```sh
cargo install --git https://github.com/qwe638853/twig      # or, from a checkout: cargo install --path .
twig setup-rex
```

`twig setup-rex` writes twig's Lua module (`twig.lua`) next to your Rex config. It adds a marked `require("twig").setup{...}` block to `init.lua`, backing the file up first, and reloads Rex. Run it again after upgrading twig, so the Lua side always comes from the binary you just installed. `twig setup-rex --remove` takes out exactly that block and module.

twig runs on the Rex server that owns the session, so it also works for projects on a remote Rex server. It refuses to start outside Rex.

## Platforms

| Platform | Status |
|---|---|
| macOS, Apple silicon | Used every day. |
| macOS, Intel | Built and started under Rosetta; not used day to day. |
| Linux, arm64 and x86_64 | As a **remote Rex server**, opened from the Rex app on a Mac. Tested on Ubuntu 24.04 arm64: the checks and benchmark pass, and the tree, following, viewer, diffs, Go to File and images were tried by hand. The x86_64 binary was only started under emulation. |
| Windows | Not supported. |

On a remote Linux Rex server, install twig on that server and run `twig setup-rex` there too. Some things work differently there:

- **Open with default app** (`O`) on a server with no desktop sends the file to your Mac through `rex open`, which needs **Settings → General → Remote Control** turned on in the Rex app.
- **Show in file manager** (`R`) has no file manager to open on a server with no desktop, and says so.
- Images other than PNG need ImageMagick on Linux.

**The binaries are not signed or notarised by Apple.** That matters only for a release archive downloaded in a web browser: macOS then refuses to open `twig`. Remove the quarantine flag with `xattr -d com.apple.quarantine twig`. Homebrew, the install script and `cargo install` don't hit this.

## Rex shortcuts

| Shortcut | Action |
|---|---|
| Cmd+Shift+E | Open the tree on the left of this Rex tab; focus it if it's open; close it if it's focused |
| Cmd+Shift+O | Go to File: focus the tree and open the finder, opening a tree first if there is none |
| Ctrl+Cmd+Right / Left | Widen / narrow the tree in 5% steps (10%–60%) |

There is at most one tree and one viewer per Rex tab. The tree spans the tab's full height. The viewer opens above the followed terminal, at 60% of its height, the first time you open a file, and stays open when the tree closes.

## The tree

| Key | Action |
|---|---|
| `j` `k` ↓ ↑, `g` `G`, Ctrl+D / Ctrl+U | move, first / last row, half a page |
| `l` → / `h` ← | open a folder or move into it / close it or move to its parent |
| Enter | open a folder, or open a file in the viewer and focus it |
| Space, `o` | open in the viewer, keeping focus in the tree |
| `d` | open the file's diff against the baseline |
| `e` | edit the file in `$EDITOR`, in the viewer's pane |
| `/`, Ctrl+P | Go to File: fuzzy-find any file (changed files first; `name:42` opens at line 42) |
| `c` | changes view: only files that differ from the baseline, untracked included |
| `b` | baseline: HEAD, or the merge-base with the base branch (the whole pull request) |
| `n` / `i` | show or hide line counts / gitignored files |
| `a` | type the file's path, shell-quoted, into the followed terminal (no Enter), e.g. to hand it to the agent |
| `y` / `Y` | copy the relative / absolute path (also through OSC 52, for remote sessions) |
| `R` / `O` | show in the file manager / open with the default app |
| `f` | pause or resume following the terminal's directory |
| `u` / `C` | move the root one level up / root the tree at the selected folder |
| `r`, `?`, `q` | refresh, show every key, close the tree |

The mouse works too: a click selects, a second click opens, and the wheel scrolls.

**Colours** follow VS Code's explorer. `M` (yellow) means modified, `U` / `A` / `R` (green) untracked, added or renamed, `D` (red, struck through) deleted, and `!` (bright red) a conflict. A folder holding changes gets a `●` in the colour of its most important change. Deleted files stay in place, greyed out.

**Baseline and changes view** are independent: either baseline can be shown as the whole tree or as changes only. The header always says which, for example `TWIG · feature · vs main @ 1a2b3c4 · changed only (5)`. The base branch is `git config twig.base` if set, else `origin/HEAD`, `main`, then `master`. Both reset when the tree opens.

**Following**: when the followed terminal `cd`s inside the project, the tree reveals and opens that folder. When it leaves for another repository, the tree re-roots there.

## The viewer

![The tree comparing a feature branch with main, line counts beside changed files, and the viewer showing the diff with added lines highlighted](docs/img/tree-and-diff.png)

| Key | Action |
|---|---|
| `j` `k`, Space / `b`, Ctrl+D / Ctrl+U, `g` / `G` | scroll |
| `]` `[`, Tab / Shift+Tab, `1`–`9`, `x` / `q` | switch viewer tabs, close one (or click the strip) |
| `d` | contents ⇄ diff against the baseline |
| `m` | rendered Markdown ⇄ source |
| `w` | soft wrap, in contents and diffs (a cut line ends in `›`) |
| `/`, `n` / `N` | search; next / previous match |
| `e` | edit in `$EDITOR +line` (else `nvim`, else `vi`), then come back |
| `O` | open with the default app |
| Esc / `Q` | back to the tree / close the viewer |

Code is syntax-highlighted, and the theme follows Rex's light or dark appearance live. The gutter marks lines added, changed or deleted against the baseline, and follows `b` in the tree. Markdown opens rendered: headings, lists, task boxes, quotes, tables, highlighted code blocks and links. Images are drawn with the kitty graphics protocol; formats other than PNG are converted with `sips` on macOS or ImageMagick elsewhere. Binary files and text over 2 MB are explained rather than dumped. Files reload when they change on disk.

The viewer never edits: `e` hands the file to your editor ([ADR-0002](docs/adr/0002-read-only-viewer.md)).

| Rendered Markdown | An image |
|---|---|
| ![The viewer showing a Markdown file rendered with headings, a list, a table and code](docs/img/markdown.png) | ![The viewer showing a PNG image inline](docs/img/image.png) |

## Configuration

### `setup{}` options (in Rex's `init.lua`)

```lua
require("twig").setup{
  bin          = "/path/to/twig",     -- written by twig setup-rex
  key          = "cmd+shift+e",       -- toggle the tree; false unbinds
  find_key     = "cmd+shift+o",       -- Go to File; false unbinds
  wider_key    = "ctrl+cmd+right",    -- false unbinds
  narrower_key = "ctrl+cmd+left",     -- false unbinds
  width        = 0.25,                -- the tree's share of the tab when first opened
  step = 0.05, min_width = 0.10, max_width = 0.60,
  icons        = true,                -- Nerd Font file icons (or TWIG_ICONS=0)
  theme        = nil,                 -- a bundled syntect theme, e.g. "Solarized (dark)"
}
```

### `keys.conf`

Every key inside the tree and the viewer can be rebound in `$XDG_CONFIG_HOME/twig/keys.conf` (else `~/.config/twig/keys.conf`). It uses [frex](https://github.com/antonarhipov/frex)'s format and action names, so a frex file mostly carries over:

```ini
[tree]
down  = j down ctrl+n   # several keys, separated by spaces
quit  = none            # unbound

[viewer]
close = x cmd+w
```

A line replaces that action's default keys. A key given to one action is taken from any other. `none` unbinds. Keys are single characters (case matters), `space enter tab shift+tab esc backspace delete up down left right home end pgup pgdn f1`–`f12`, with `ctrl+`, `alt+` or `cmd+` in front. Changes apply within a couple of seconds, and mistakes show in the pane's status line. `twig keys > ~/.config/twig/keys.conf` writes a complete, commented starting file. twig turns on the kitty keyboard protocol, so Esc is instant and `cmd+` / `alt+` keys reach it.

### Remembered state

The tree's width (however you resized it), line-count visibility and ignored-file visibility are kept in `$XDG_STATE_HOME/twig/state.json` (else `~/.local/state/twig/`).

## How it stays light

- **No polling.** A file watcher (FSEvents / inotify) drives refreshes. Changes inside `.git` matter only for the index and HEAD, and changes in ignored paths don't re-run git.
- **git via its CLI** ([ADR-0003](docs/adr/0003-shell-out-to-git.md)): always with `--no-optional-locks`, so twig never takes the index lock from an agent's `git commit`. Repository-configured commands (fsmonitor, external diff, textconv) are switched off.
- **Two processes.** The tree never loads the highlighter, Markdown or image code; they live in the viewer.

`bench/bench.py` checks the targets on a generated 2,000-file repository, without Rex:

| Target | macOS (Apple M5 Mac) | Linux (Ubuntu 24.04 arm64, OrbStack VM) |
|---|---|---|
| tree draws within 100 ms | ~9 ms | 3 ms |
| idle tree under 10 MB | ~8 MB | 6.0 MB |
| idle tree CPU | 0% | 0% |
| viewer with a highlighted file under 30 MB | 13–19 MB | 13.4 MB |

## Known limitations

- **Rex only.** twig talks to Rex for its panes and shortcuts and doesn't run in other terminals ([ADR-0001](docs/adr/0001-rex-only.md)).
- **Light and dark follow Rex, not macOS.** The viewer switches theme when Rex reports a change of appearance. If your Rex theme stays dark when macOS turns light, the viewer stays dark too. `theme` in `setup{}` fixes one theme.
- **Trackpad overscroll.** Scrolling past the end of a file with a trackpad can flash once. twig draws the same screen each time, so this looks like Rex's elastic scrolling.
- **No Linux desktop app.** On Linux twig runs only as part of a remote Rex server, opened from the Rex app on a Mac.

## Development

`scripts/check.sh` runs every check: `cargo fmt --check`, clippy with warnings as errors, the tests, and the benchmark on a release build. `scripts/check.sh --linux` runs the same inside an [OrbStack](https://orbstack.dev) Ubuntu machine called `twig-test`, creating it on first use; `scripts/check.sh --remove-vm` deletes it.

GitHub Actions runs the same checks on macOS and Ubuntu for every push and pull request. Pushing a `v*` tag builds the four release archives, publishes the release with notes from `CHANGELOG.md`, and updates the Homebrew formula.

## Roadmap

- **Name on crates.io.** `twig` is very likely taken there; publishing needs another package name (the binary can stay `twig`). Until then, install with `cargo install --git`.
- **Agent integration**: mark files the agent has read or edited in the tree, and send paths in the format your agent expects (such as `@path` for Claude Code).
- Side-by-side diffs.

## Credits

twig is inspired by [frex](https://github.com/antonarhipov/frex) by Anton Arhipov (MIT): its design, key layout and `keys.conf` format. No code is shared.

## Licence

MIT. See [LICENSE](LICENSE).
