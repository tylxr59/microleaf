<p align="center">
  <img src="assets/logo.png" alt="microleaf logo" width="96" height="96">
</p>

<h1 align="center">microleaf</h1>

<p align="center">
  A small Linux desktop app and CLI for controlling Nanoleaf panels on your own network, with no cloud account.
</p>

<p align="center">
  <a href="https://github.com/tylxr59/microleaf/releases/latest">Latest release</a> ·
  <a href="LICENSE">MIT License</a>
</p>

---

Nanoleaf's official app only runs on phones, and it needs the phone and the panels to see each other over Wi-Fi. microleaf talks to the controller's documented local API (HTTP on port 16021, UDP streaming on port 60222) from a Linux desktop instead. It's a GTK 4 / libadwaita app plus a CLI for scripting. I built it because my panels were set up on a network my phone couldn't reach.

<p align="center">
  <img src="assets/screenshot.png" alt="microleaf painting individual panels" width="720">
</p>

## Highlights

- **Paint panels.** Click or drag to color individual panels, see it live on the wall, and save it as an effect.
- **Design motion effects.** Pick any motion the controller supports (Flow, Wheel, Burst, Fade, Random, Highlight, and the music-reactive ones), then build a palette and tune its options.
- **Manage what's on the controller.** Play, rename and delete effects, set a solid color or white temperature, adjust brightness, and rotate layouts.
- **Scriptable.** Every basic action is a CLI command, including backing up and restoring all effects as JSON.

## Quick start

Download the AppImage from the [latest release](https://github.com/tylxr59/microleaf/releases/latest), then:

```sh
chmod +x microleaf-*-x86_64.AppImage
./microleaf-*-x86_64.AppImage
```

Click **Pair a device**, enter the controller's IP address (or pick it from the scan), and hold the controller's power button for 5–7 seconds until the lights flash.

The AppImage is built on Ubuntu 24.04 and needs glibc 2.39 or newer.

## Usage

The same AppImage runs the CLI when the first argument is `cli`:

```sh
./microleaf.AppImage cli pair 192.168.1.50   # hold the power button while this waits
./microleaf.AppImage cli effects               # list effects; * marks the active one
./microleaf.AppImage cli effects set Prism
./microleaf.AppImage cli color ff8800
./microleaf.AppImage cli paint --all 000000 101=ff0000 102=0000ff --save "Red and blue"
./microleaf.AppImage cli effects export > effects.json
```

Run `cli --help` for the full list. Paired devices and their auth tokens are stored in `~/.config/microleaf/devices.json` (readable only by you).

### Running from source

Needs Python 3.11+ and, for the GUI, PyGObject with GTK 4.12+ and libadwaita 1.5+ (Arch: `python-gobject gtk4 libadwaita`; Debian/Ubuntu: `python3-gi gir1.2-gtk-4.0 gir1.2-adw-1`).

```sh
python3 -m microleaf gui   # desktop app
python3 -m microleaf info  # CLI
./install.sh               # optional: launchers in ~/.local/bin and a menu entry
```

## Troubleshooting

- **The app can't reach the controller.** The computer needs TCP 16021 to the controller, and UDP 60222 for live painting. If the panels are on a separate VLAN, allow that traffic in your firewall.
- **Discovery finds nothing.** mDNS doesn't cross VLANs unless your router reflects it. Enter the IP address instead.
- **Pairing times out.** The pairing window only stays open for about 30 seconds after the lights flash. Start pairing first, then hold the button.
- **Not included.** Schedules, multi-device scenes, Matter/Thread setup and screen mirroring go through Nanoleaf's cloud and app, not the local API.

microleaf isn't affiliated with or endorsed by Nanoleaf.

## License

MIT. See [LICENSE](LICENSE).
