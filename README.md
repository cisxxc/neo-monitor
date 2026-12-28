<p align="center"><img src="docs/icon.png" width="96" alt=""></p>
<h1 align="center">Neo Monitor</h1>
<p align="center">Live PC temperatures, power and usage on a Stream Deck Neo, from one small native Windows program.</p>
<p align="center"><img src="docs/deck.png" width="560" alt="Eight tiles showing CPU, RAM and GPU readings above a clock"></p>

Neo Monitor replaces Elgato's Stream Deck app for people who want their Neo to be a hardware monitor
and nothing else. It is written in Rust with no third-party packages, keeps no logs and never uses the network.

## What it shows

| | | | |
|---|---|---|---|
| CPU usage | CPU temperature | CPU power | RAM |
| GPU usage | GPU temperature | VRAM temperature | GPU power |

The info bar shows the clock and date. Limits and colours follow your own hardware, including BIOS settings.

## What you need

- 64-bit Windows 10 or 11 and a Stream Deck Neo
- **CPU:** AMD Ryzen. Tested on a Ryzen 7 7800X3D; other desktop Zen 2 to Zen 5 chips should work.
- **GPU:** NVIDIA. Tested on an RTX 5090.
- [PawnIO](https://pawnio.eu), a signed driver, for CPU temperature and power

On other hardware, usage and RAM still work, and unsupported tiles show a dash.

## Install

1. Install [PawnIO](https://pawnio.eu).
2. Quit Elgato's Stream Deck app and turn off its automatic start. Only one program can use the deck.
3. Run `neo-monitor-…-setup.exe` from the Releases page.

The installer isn't code-signed yet, so Windows SmartScreen may warn you about it.
To update, run the newer installer; your settings are kept. For unattended use, add `/S`.

## Use

- **Tap a key** to see that tile's peak for 3 seconds. **Hold it** for 1 second to reset the peak.
- **Touch points** switch the info bar between the clock, total power and peak temperatures.
- If a temperature stays in the red for 5 seconds, the info bar shows an alert. Touch either point to dismiss it.
- **Click the tray icon** for settings, automatic start and the program's own memory and CPU use.

The deck turns off while Windows is locked or the monitor is asleep.

## Uninstall

Use **Settings > Apps > Installed apps**. This removes the program, its shortcut, its Task Scheduler
entry and your settings. PawnIO stays, because other hardware tools may use it; you can remove it from the same list.

## Privacy and safety

- While running, it writes nothing to disk. Only the installer and your own menu choices do.
- It needs administrator rights, because PawnIO does. That is why it installs to Program Files,
  where ordinary programs can't replace it.
- It only reads from the CPU and GPU. Every request it can make to the CPU is listed in `Read` in
  [`src/zen.rs`](src/zen.rs). The one that isn't a plain read asks the CPU to refresh its own power table.
- VRAM temperature uses an undocumented NVIDIA call, so a driver update could break that tile.

## Build

Install [Rust](https://rustup.rs) and [NSIS](https://nsis.sourceforge.io), then:

```
cargo test
cargo build --release
makensis installer\neo-monitor.nsi
```

| Path | What's there |
|---|---|
| `src/screen.rs` | What each tile and page shows, and what the buttons do |
| `src/draw.rs`, `src/jpeg.rs` | Drawing and image encoding |
| `src/deck.rs`, `src/hid.rs` | The Neo's USB protocol and the Windows side of it |
| `src/zen.rs`, `src/pawnio.rs`, `src/nvidia.rs` | Sensors |
| `src/tray.rs`, `src/install.rs`, `src/settings.rs` | Tray icon, automatic start and settings |
| `tools/` | Scripts that made the font and icon files |

To release, change the version in `Cargo.toml`, add it to `CHANGELOG.md` and push to `main`.
GitHub builds the installer and puts it in a draft release for you to check and publish.

## Contributing and licence

Changes, forks and pull requests are welcome. Neo Monitor is under the [MIT licence](LICENSE), so you can
use, change and share it freely. The PawnIO modules and Inter font inside it keep their own licences,
which are in [THIRD-PARTY.txt](THIRD-PARTY.txt).

## Credits

Sensor details were checked against
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) and
[ZenStates-Core](https://github.com/irusanov/ZenStates-Core), and the USB protocol against
[Elgato's documentation](https://docs.elgato.com/streamdeck/hid/stream-deck-neo).

This is an independent project, not affiliated with or endorsed by Elgato, Corsair, AMD or NVIDIA.
Stream Deck is a trademark of its owner.
