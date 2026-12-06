# The viewer is read-only; editing is handed to $EDITOR

twig's viewer shows contents, diffs, rendered Markdown and images, but never edits. frex ships its own editor; twig does not, because a built-in editor is the largest and most resource-hungry part of such a tool and still ends up worse than the editor the user already has. Pressing `e` in the viewer runs `$EDITOR +line file` in place (falling back to `nvim`, then `vi`) and returns to the viewer when the editor exits.

## Consequences

- Feature requests for editing commands (save, undo, multiple carets) in the viewer are out of scope.
- The viewer must reload a file when it changes on disk, since edits always happen in another program.
