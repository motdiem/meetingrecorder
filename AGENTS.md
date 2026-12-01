## Agent skills

### Issue tracker

Issues and specs live in GitHub Issues on `motdiem/meetingrecorder`, managed with the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root, created when first needed. See `docs/agents/domain.md`.

## Documentation

Update the docs in the same commit or PR as the change they describe. This covers the README and everything in `docs/`. Docs describe only what exists: no plans, and nothing the code does not do yet. Record a decision that is hard to reverse as an ADR in `docs/adr/`. ADRs may record decisions the code does not carry out yet.

## Testing

The engine's tests run only on Windows, so on a Mac `cargo test` runs `capture-test`'s alone. Type-check with `cargo clippy --target x86_64-pc-windows-msvc --all-targets` and run the tests through CI.

## Workflow

Create a work branch before the first commit. `main` changes only through a pull request.

When review findings change code, review those commits once, with one reviewer, starting from the last reviewed commit. Then stop: test the fixes for what that pass finds, and say they are unreviewed.
