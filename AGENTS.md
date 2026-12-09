# AGENTS.md

Brief orientation for contributors and coding agents. Keep this file short and durable: put commands, non-obvious invariants, style choices, and release steps here, not file trees or code summaries that drift out of sync.

## Stack

One or two sentences on the runtime, language, and key architectural boundaries.

## Commands

```sh
# dev server / local run
# tests
# lint / typecheck
# production build
```

## Conventions and pitfalls

- Non-obvious constraints, invariants, or generated files that must stay in sync.
- Stylistic preferences worth preserving across changes.
- Things that look safe to change but aren't.

## Releases

1. Bump the version in `<version-file>` (if applicable).
2. Push a matching `v<version>` tag.
3. `.github/workflows/release.yml` builds artifacts and publishes the GitHub Release with generated notes.
