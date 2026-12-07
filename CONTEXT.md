# twig

A lightweight project tree for the Rex terminal that sits beside the terminal you work in, shows the project's files coloured by git status, and lets you look at a file without leaving Rex.

## Language

**Tree**:
The pane that lists the project root's files, opened and closed beside the followed terminal with one key.
_Avoid_: Sidebar, explorer, file panel

**Project root**:
The directory shown at the top of the tree: the git toplevel of the followed terminal's working directory, or that directory itself when it is not inside a git repository.
_Avoid_: Workspace, base dir

**Followed terminal**:
The Rex terminal whose working directory the tree tracks; when it changes directory, the tree reveals and opens that directory, and re-roots if it left the project root.
_Avoid_: Anchor, source terminal, parent pane

**Reveal**:
Expanding every directory between the project root and a path, then selecting that path, inside the tree.
_Avoid_: Jump, focus, locate, reveal in Finder (that is **Show in file manager**)

**Show in file manager**:
Opening the system file manager (Finder on macOS) at a file's folder with that file selected.
_Avoid_: Reveal in Finder, open folder

**Open with default app**:
Handing a file to the system's default application for its type. On a remote Rex server with no desktop it goes through `rex open`, which sends the file to the Rex app's computer and opens it there.
_Avoid_: Launch, open externally, open in app

**Remote Rex server**:
A Rex server on another machine (for example a Linux box reached over ssh) whose sessions the Rex app shows. twig runs on that machine, beside the session's terminals; the Rex app, the clipboard and the desktop are on the user's own computer.
_Avoid_: Remote host, Rex client (that is the app), devbox

**Line counts**:
The `+N −M` beside a changed file: lines added and removed against the current baseline, with every line of an untracked text file counted as added. Folders never carry them.
_Avoid_: Diff stats, numstat, churn

**Go to File**:
The fuzzy finder over the project's files that opens the chosen file in the viewer and reveals it in the tree.
_Avoid_: Finder (that is the macOS app), quick open, search

**Send path**:
Typing a file's absolute path, shell-quoted and followed by a space, into the followed terminal without pressing Enter.
_Avoid_: Insert path, paste path

### Baseline and filter

The baseline and the changes view are independent: either baseline can be shown as the whole tree or as changes only.

**Baseline**:
What every colour, line count, gutter mark and diff is measured against: either HEAD, or the merge-base with the base branch. The tree's header and the viewer's title always name it.
_Avoid_: Branch compare, branch mode, comparison mode

**Base branch**:
The branch whose merge-base can serve as the baseline: `git config twig.base` if set, else `origin/HEAD`, `main`, then `master`.
_Avoid_: Main branch, target branch, upstream

**Changes view**:
A tree filter that lists only files that differ from the current baseline, untracked files included, with their folders expanded. It never limits Go to File.
_Avoid_: Changed-only mode, dirty files, branch compare

### Viewer

**Viewer**:
A read-only pane that shows a file's contents, its diff, its rendered Markdown, or the image itself; it never edits. At most one per Rex tab, and it outlives the tree.
_Avoid_: Preview, editor

**Viewer tab**:
One open file in the viewer, shown in the strip along its top. A bare "tab" always means a Rex tab.
_Avoid_: Buffer, tab (unqualified)
