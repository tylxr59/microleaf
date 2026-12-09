# AGENTS.md

Brief orientation for contributors and coding agents. Keep this file short and durable: put commands, non-obvious invariants, style choices, and release steps here, not file trees or code summaries that drift out of sync.

## Stack

Rust (edition 2024) single binary: no arguments opens the GTK 4 / libadwaita GUI (`src/gui/`, behind the default `gui` feature), any subcommand runs the CLI (`src/cli.rs`). Everything outside `src/gui/` is plain Rust with no GTK dependency. It talks to the Nanoleaf OpenAPI: HTTP on 16021 (`ureq`, no TLS), UDP extControl v2 streaming on 60222.

## Commands

```sh
cargo run                                   # desktop app
cargo run -- --help                         # CLI
cargo run --example mock 16999              # fake Shapes controller (token printed)
cargo fmt && cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo test                                  # unit tests + mock-backed API/CLI tests
sudo packaging/install-build-deps.sh && packaging/build-appimage.sh   # Ubuntu 24.04 only
MICROLEAF_SCREENSHOTS=/tmp/shots:home,effects,paint,editor,settings GDK_BACKEND=broadway BROADWAY_DISPLAY=:5 cargo run  # headless page renders (run gtk4-broadwayd :5 first)
```

## Conventions and pitfalls

- `unsafe` is forbidden crate-wide; CI treats clippy warnings as errors for both feature sets.
- Keep the CLI buildable with `--no-default-features`; don't import GTK outside `src/gui/`.
- All GUI device calls go through `Ui::run` / `Worker`: one background thread owns the `Nanoleaf` client and stream socket, so requests are serialized and the UI never blocks. Set `ui.syncing` while pushing device state into widgets so their change handlers don't echo it back. Widgets capture `Weak<Ui>`; the window holds the only strong reference.
- The controller doesn't report plugin option schemas. Options come from saved effects using that plugin, falling back to `plugins::default_option_names`.
- Panel geometry infers polygon rotation from edge-sharing neighbours (`geometry.rs`) because `o` conventions differ between product lines. Test with real layouts before changing it.
- `devices.json` must stay compatible with the v0.1 (Python) format.
- Don't put real device names, IDs, IPs or tokens in tests, the mock or screenshots; use placeholders like "Shapes 1234".
- The AppImage bundles Ubuntu 24.04's GTK. linuxdeploy only deploys files; `packaging/AppRun` replaces its generated AppRun and GTK hook (which force `GDK_BACKEND=x11` and set `GTK_THEME`, breaking libadwaita) and `appimagetool` packs the image.
- Requires GTK 4.12+ and libadwaita 1.5+ (the `v4_12` / `v1_5` crate features); don't raise them past what Ubuntu 24.04 ships.

## Releases

1. Bump `version` in `Cargo.toml` and run `cargo build` so `Cargo.lock` updates.
2. Push a matching `v<version>` tag.
3. `.github/workflows/release.yml` checks the version, lints, tests, builds the AppImage (plus `.zsync`) and the standalone CLI binary, and publishes the GitHub Release with generated notes.
