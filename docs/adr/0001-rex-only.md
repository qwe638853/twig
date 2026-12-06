# twig runs only inside Rex

twig deliberately supports only the Rex terminal. Following a terminal's working directory, placing the tree and viewer panes, and sending files between them all rely on Rex's API (`rex events`, `session.new_split`, block labels), and a terminal-agnostic fallback would double the surface for a feature set that only makes sense next to a followed terminal. When `REX_BLOCK` is not set, twig exits with an explanation instead of degrading.

## Considered Options

- **Rex first, standalone fallback** (run in any terminal, opening the editor in place): rejected because every Rex-specific feature would need a second code path, and without a followed terminal twig is just a slower `ls`.
- **tmux / WezTerm / kitty backends**: out of scope. Pull requests adding another multiplexer backend will be declined unless this ADR is superseded.
