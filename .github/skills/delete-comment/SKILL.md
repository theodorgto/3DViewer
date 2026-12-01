---
name: delete-comment
description: Audit every code comment in 3DViewer, classify each as Tautology, Excuse, Stale, or Decision Record, then delete it, file an issue, or move it into an ADR, and tighten the no-comments ratchets. Use when asked to delete comments, run /delete-comment, or clean up comments flagged by the no-comments lint.
---

# Delete comments

3DViewer bans code comments. Two ratchets enforce this, and each can only go down:

| Files | Checker | Baseline | Tighten after deleting |
| --- | --- | --- | --- |
| `.rs`, `.ps1`, `.toml`, `.css`, `.json` | `tests/no_comments.rs` | `comment-baseline.json` | `COMMENT_RATCHET_UPDATE=1` |
| `.ts`, `.js`, `.mjs` in `vscode-extension` | ESLint rule `local/no-comments` | `vscode-extension/eslint-suppressions.json` | `npx eslint . --prune-suppressions` |

`vendor/` is third-party code: never audit it or delete its comments. If a local patch under `vendor/` adds comments, audit only the lines that patch added.

## 1. Inventory

Run both checkers from the repository root and record every comment as `path:line: text`.

```powershell
$env:COMMENT_RATCHET_REPORT = '1'
cmd /c "cargo test --test no_comments -- --nocapture 2>&1"
Remove-Item env:COMMENT_RATCHET_REPORT
Push-Location vscode-extension
Set-Content -Encoding ascii "$env:TEMP\no-suppressions.json" '{}'
npx eslint . --suppressions-location "$env:TEMP\no-suppressions.json"
Remove-Item "$env:TEMP\no-suppressions.json"
Pop-Location
```

Report mode prints every Rust-side comment, including ones the baseline allows. Linting against an empty suppressions file shows every suppressed JS/TS violation. Read each comment in context before classifying it, and do not count attributes (`#[test]`, `#![...]`), CSS `#id` selectors, `#` in strings, or shebangs as comments.

## 2. Classify

Pick exactly one category for each comment:

- **Tautology**: repeats what the code already says, such as names, types, `/* enable strict */` beside `"strict": true`, or a JSDoc type for an obvious object.
- **Stale**: describes code, behavior, or tooling that no longer exists, such as scaffolding instructions, commented-out code or config, or obsolete TODOs.
- **Excuse**: justifies a hack, workaround, shortcut, magic number, disabled check, or known bug ("temporary", "hack", "for now", "TODO fix", "workaround for"). Before choosing Excuse for disabled code or config, check whether re-enabling it actually fails. If it passes cleanly, the comment hides nothing and is Stale.
- **Decision Record**: explains a non-obvious, still-true decision that a reader could not recover from the code, tests, or git history, and that someone would otherwise reverse by mistake (for example, why a cache key includes the executable hash).

## 3. Act

- **Tautology / Stale**: delete the comment. Delete commented-out code too, and remove trailing separators or blank lines it leaves behind.
- **Excuse**: delete the comment and file one issue per underlying hack:
  ```powershell
  gh issue create --repo theodorgto/3DViewer --title "Fix: <hack summary>" --body "<path:line, the original comment verbatim, why it is hacky, and what a proper fix looks like>"
  ```
  Do not fix the hack in the same change unless asked.
- **Decision Record**: delete the comment and move its content into an ADR at `docs/adr/NNNN-kebab-title.md`, numbered sequentially (create `docs/adr/` if it is missing). Group comments that describe the same decision into one ADR. Use this template:
  ```markdown
  # NNNN. Title

  - Status: Accepted
  - Date: YYYY-MM-DD

  ## Context
  ## Decision
  ## Consequences
  ```
  Reference code by path and symbol, not by line number.

When a comment cannot be removed safely this round, leave it. The ratchet tolerates it as long as the baseline is not raised.

## 4. Tighten the ratchets and verify

```powershell
$env:COMMENT_RATCHET_UPDATE = '1'
cmd /c "cargo test --test no_comments 2>&1"
Remove-Item env:COMMENT_RATCHET_UPDATE
cmd /c "cargo test --test no_comments 2>&1"
Push-Location vscode-extension
npx eslint . --prune-suppressions
npm run lint
npm run check-types
Pop-Location
```

Update mode only lowers counts and never raises them. Never add or raise baseline entries just to make new comments pass. Seeding a baseline for legacy code is a deliberate, reviewed change to `comment-baseline.json` or `npx eslint . --suppress-rule local/no-comments`.

## 5. Report

Give the user a table with each comment's location, text, category, and action, plus links to any issues and ADRs you created. Also report lines removed, which is the net deletion from `git diff --numstat` restricted to comment changes, and how many comments remain in each baseline.
