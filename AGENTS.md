# twig

A lightweight project tree and read-only viewer for the Rex terminal, written in Rust. Read `CONTEXT.md` for the project's vocabulary.

## Agent skills

### Issue tracker

Issues and specs live as local markdown files under `.scratch/` (gitignored, local only). See `docs/agents/issue-tracker.md`.

### Triage labels

Default five-role vocabulary (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`), recorded as a `Status:` line in each issue file. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `CONTEXT.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
