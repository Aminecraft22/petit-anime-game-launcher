# Petit Anime Game Launcher

<img src="assets/icons/hicolor/256x256/apps/io.github.aminecraft22.PetitAnimeGameLauncher.png" width="160" alt="">

[Italiano](README.it.md)

**Play Petit Planet on Linux.** An unofficial, open-source launcher that installs, updates and runs HoYoverse's *Petit Planet* with Proton, including on old Intel integrated graphics where the game normally freezes while loading.

[**Download the AppImage**](https://github.com/Aminecraft22/petit-anime-game-launcher/releases/latest) · [Website](https://aminecraft22.github.io/petit-anime-game-launcher/) · [Install](#install) · [FAQ](#faq) · [Report a problem](https://github.com/Aminecraft22/petit-anime-game-launcher/issues)

![Petit Anime Game Launcher, a Linux launcher for Petit Planet, ready to play](docs/petit-planet-linux-launcher.jpg)

## Features

- **Installs, updates and repairs** the game from the official servers, with MD5 checks and resumable downloads.
- **Runs** the game with Proton (dwproton recommended) through `umu-run`.
- **"Fix OLD Intel Integrated Graphics"**: makes the game playable on Intel Gen9 iGPUs (HD/UHD 5xx–6xx: Skylake, Kaby Lake, Coffee Lake, Comet Lake…).
- **First-run setup** that downloads umu-run, Proton and, when needed, the patched Intel driver.
- **Multiple accounts**, Proton and Wine prefix management, Wine FSR, Gamescope, GameMode, MangoHud.
- **Help when something breaks**: GPU hang detection, logs and a system report without your user name.
- English and Italian interface.

The launcher does not modify the game files or its protection systems. Written in Rust with GTK4/libadwaita, inspired by an-anime-game-launcher and anime-games-launcher.

## Install

- **AppImage** (Debian 13, Ubuntu 25.04, Fedora 42, Arch, or newer): download it from [Releases](https://github.com/Aminecraft22/petit-anime-game-launcher/releases), make it executable and run it.
- **Arch Linux**: the `PKGBUILD` is in [`packaging/aur`](packaging/aur); run `makepkg -si` in that folder.

The first-run setup downloads everything else (umu-run, Proton and the Intel driver if you need it).

## FAQ

### Can I play Petit Planet on Linux?

Yes. There is no official Linux version, but the Windows version runs on Linux through Proton. This launcher downloads the global version from the official servers and starts it with the right settings.

### Petit Planet freezes while loading (at 50% or 90%) on Intel graphics

This is the Intel Gen9 GPU hang (HD/UHD 5xx–6xx: Skylake, Kaby Lake, Coffee Lake, Comet Lake). The music keeps playing, the kernel logs a `GPU HANG` and DXVK reports `VK_ERROR_DEVICE_LOST`. Changing Proton, DXVK or Mesa version did not help in our tests.

What helps is a patched Mesa Vulkan driver ([`driver/0001-anv-gen9-stencil-fix.patch`](driver/0001-anv-gen9-stencil-fix.patch)) that never enables the *STC PMA optimization* on Gen9. The launcher installs it for you and passes it **only to the game** through `VK_DRIVER_FILES`; your system Mesa is untouched. Tested on a UHD 630 (Comet Lake); reports from other Gen9 GPUs are welcome. Test details are in the [Italian README](README.it.md#il-problema-delle-gpu-intel-gen9).

### Petit Planet closes right after starting, with a crash in `mhypbase.dll`

The game has to be started through Proton's `steam.exe`. The launcher does it for you; if you use `umu-run` by hand, set `UMU_USE_STEAM=1`.

### There are black bars around the game

The game may change resolution by itself when Wine FSR is turned on or off. Set the resolution again in the game, under Settings → Graphics.

### Does it work on Steam Deck, or on AMD and NVIDIA GPUs?

Not tested yet: so far the game has only been tested on an Intel UHD 630. If you try it, please [open an issue](https://github.com/Aminecraft22/petit-anime-game-launcher/issues) and tell us how it went.

### Can I be banned for playing on Linux?

We don't know of any official statement. HoYoverse does not support Linux for this game, so play at your own risk.

## Build

Needs Rust, GTK 4.16+ and libadwaita 1.6+.

```sh
cargo build --release
```

Binaries: `target/release/petit-anime-game-launcher` (GUI) and `target/release/ppl` (command line, see `ppl --help`). To build the Intel driver yourself: `driver/build-driver.sh`.

Configuration: `~/.config/petit-anime-game-launcher/config.toml`. Data: `~/.local/share/petit-anime-game-launcher/`.

## License

GPL-3.0-or-later. The prebuilt Intel driver is based on Mesa (MIT license); the patch is in `driver/`.

Unofficial project, not affiliated with HoYoverse. Petit Planet and its characters belong to HoYoverse; the icon is fan art. The game developer does not support running it on Linux: use at your own risk.
