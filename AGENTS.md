# AGENTS.md

Brief orientation for contributors and coding agents. Keep this file short and durable: put commands, non-obvious invariants, style choices, and release steps here, not file trees or code summaries that drift out of sync.

## Stack

Python 3.11+ with only the standard library for the API client, discovery and CLI (`microleaf/`), and PyGObject (GTK 4 + libadwaita) for the GUI (`microleaf/gui/`). It talks to the Nanoleaf OpenAPI: HTTP on 16021, UDP extControl v2 streaming on 60222.

## Commands

```sh
python3 -m microleaf gui                  # run the desktop app
python3 -m microleaf --help               # CLI
python3 tests/mock_nanoleaf.py 16021      # fake Shapes controller (token in the file)
python3 -m unittest discover -v tests     # tests (no pytest)
sudo packaging/install-build-deps.sh && packaging/build-appimage.sh   # AppImage, Ubuntu 24.04 only
```

## Conventions and pitfalls

- Keep `microleaf/` (minus `gui/`) free of third-party imports; the CLI must work without GTK.
- All device calls from the GUI go through `MainWindow.run` / `Worker`, a single background thread, so requests are serialized and the UI never blocks. Set `win.syncing` while pushing device state into widgets so their change handlers don't echo it back.
- The controller doesn't report plugin option schemas. Options come from saved effects using that plugin, falling back to `plugins.DEFAULT_OPTIONS`.
- Panel geometry infers polygon rotation from edge-sharing neighbours (`geometry.py`) because `o` conventions differ between product lines. Test with real layouts before changing it.
- Don't put real device names, IDs, IPs or tokens in tests, the mock or screenshots; use placeholders like "Shapes 1234".
- The AppImage bundles Ubuntu 24.04's Python and GTK. linuxdeploy only deploys files; `packaging/AppRun` replaces its generated AppRun and GTK hook (which force `GDK_BACKEND=x11` and set `GTK_THEME`, breaking libadwaita) and `appimagetool` packs the image.
- GUI pages require libadwaita 1.5+ (`Adw.AlertDialog`, `Adw.Dialog`) and GTK 4.12+.

## Releases

1. Bump the version in `pyproject.toml` and `microleaf/__init__.py` (they must match).
2. Push a matching `v<version>` tag.
3. `.github/workflows/release.yml` checks the versions, runs tests, builds the AppImage (plus `.zsync`) and publishes the GitHub Release with generated notes.
