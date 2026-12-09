<p align="center">
  <img src="assets/logo.png" alt="microleaf logo" width="96" height="96">
</p>

<h1 align="center">microleaf</h1>

<p align="center">
  A lightweight Linux desktop app and CLI for controlling Nanoleaf panels locally—no cloud account required.
</p>

<p align="center">
  <a href="https://github.com/tylxr59/microleaf/releases/latest">Latest release</a> ·
  <a href="LICENSE">MIT License</a>
</p>

---

Nanoleaf's official app is phone-only and expects your phone and panels to live on the same Wi-Fi network. **microleaf** lets you control your panels straight from a Linux desktop over Nanoleaf's documented local OpenAPI (HTTP on port 16021, UDP streaming on port 60222). Written in Rust with a GTK 4 / libadwaita interface and a built-in CLI, it started as a way to manage panels sitting on a network my phone couldn't reach.

<p align="center">
  <img src="assets/screenshot.png" alt="microleaf Home page: a live preview of the panel layout beside effect and color controls" width="720">
</p>

## What it does

- **Everyday control.** The Home page shows a live preview of your panel layout and what's playing on it. From there you can toggle power, adjust brightness, switch effects, or set a solid color or white color temperature.
- **Paint individual panels.** Click or drag across your layout to color panels one by one, stream changes live to the wall over UDP, and save the result as a static effect.
- **Manage and build effects.** Browse, play, rename, and delete saved effects, or create custom motion effects using the controller's built-in plugins (Flow, Wheel, Burst, Fade, Random, Highlight, and music-reactive rhythm plugins) with your own palettes and options.
- **Multi-device & layout settings.** Pair and switch between controllers, identify panels by flashing them, and adjust global orientation to match how they're mounted.
- **Scriptable CLI.** Run any common action from the terminal—including backing up and restoring all effects as JSON—with a single binary.

## Getting started

Download the AppImage from the [latest release](https://github.com/tylxr59/microleaf/releases/latest) and run it:

```sh
chmod +x microleaf-*-x86_64.AppImage
./microleaf-*-x86_64.AppImage
```

To pair your panels, click **Pair a device**, pick a controller from the mDNS scan (or enter its IP address manually), click **Pair**, and hold the controller's power button for 5–7 seconds until the lights flash.

The AppImage is built on Ubuntu 24.04 and requires glibc 2.39 or newer. If you only want the terminal tool, each release also includes `microleaf-cli-<version>-x86_64-linux`, a standalone CLI binary with no GTK dependency.

## CLI usage

Launching `microleaf` with no arguments opens the desktop app; passing a subcommand runs the CLI instead:

```sh
microleaf discover                           # find controllers on the local network
microleaf pair 192.168.1.50                  # waits while you hold the power button
microleaf info                               # print power, brightness, color, and active effect
microleaf effects                            # list saved effects (* marks the active one)
microleaf effects set Prism
microleaf color ff8800
microleaf ct 3500
microleaf paint --all 000000 101=ff0000 102=0000ff --save "Red and blue"
microleaf effects export > effects.json
microleaf effects import effects.json
```

The AppImage accepts the same subcommands (`./microleaf-*.AppImage effects`). Use `-d <name-or-ip>` to target a specific controller when more than one is paired, or run `microleaf --help` for the full command list.

Paired devices and auth tokens are saved in `~/.config/microleaf/devices.json` (respecting `XDG_CONFIG_HOME`) with `0600` permissions.

## Building from source

Building requires Rust 1.92+ (via [rustup](https://rustup.rs)). For the desktop app, you'll also need GTK 4.12+ and libadwaita 1.5+ development files:

- **Debian / Ubuntu:** `libgtk-4-dev libadwaita-1-dev`
- **Arch Linux:** `gtk4 libadwaita`
- **Fedora:** `gtk4-devel libadwaita-devel`

```sh
cargo run --release                          # build and launch the desktop app
cargo build --release --no-default-features  # CLI-only binary (no GTK required)
./install.sh                                 # install to ~/.local/bin/microleaf + desktop entry
```

## Troubleshooting

- **Can't reach the controller.** microleaf needs TCP `16021` to talk to the controller, plus UDP `60222` for live panel painting. If your panels are on a separate VLAN, allow those ports in your firewall.
- **Discovery finds nothing.** mDNS (`_nanoleafapi._tcp`) stays on the local broadcast domain unless your router reflects it across VLANs. Enter the controller's IP address directly instead.
- **Pairing times out.** The pairing window stays open for roughly 30 seconds after the controller's LEDs flash. Start pairing in microleaf first, then hold the power button.
- **Out of scope.** Schedules, multi-device scenes, Matter/Thread onboarding, and screen mirroring rely on Nanoleaf's cloud or mobile app rather than the local OpenAPI, so microleaf doesn't implement them.

*microleaf is an independent project and is not affiliated with or endorsed by Nanoleaf.*

## License

MIT — see [LICENSE](LICENSE).
