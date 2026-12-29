# Petit Anime Game Launcher

<img src="assets/icons/hicolor/256x256/apps/io.github.aminecraft22.PetitAnimeGameLauncher.png" width="160" alt="">

[Italiano](README.it.md)

Unofficial Linux launcher for **Petit Planet** (HoYoverse), written in Rust with GTK4/libadwaita. Inspired by an-anime-game-launcher and anime-games-launcher.

- **Installs, updates and repairs** the game from the official servers, with MD5 checks and resumable downloads.
- **Runs** the game with Proton (dwproton recommended) through `umu-run`.
- **"Fix OLD Intel Integrated Graphics"**: makes the game playable on Intel Gen9 iGPUs (HD/UHD 5xx–6xx: Skylake, Kaby Lake, Coffee Lake, Comet Lake…).
- **First-run setup** that downloads umu-run, Proton and, when needed, the patched Intel driver.
- **Multiple accounts**, Proton and Wine prefix management, Wine FSR, Gamescope, GameMode, MangoHud.
- **Help when something breaks**: GPU hang detection, logs and a system report without your user name.
- English and Italian interface.

The launcher does not modify the game files or its protection systems.

## Install

- **AppImage** (Debian 13, Ubuntu 25.04, Fedora 42, Arch, or newer): download it from [Releases](https://github.com/Aminecraft22/petit-anime-game-launcher/releases), make it executable and run it.
- **Arch Linux**: the `PKGBUILD` is in [`packaging/aur`](packaging/aur); run `makepkg -si` in that folder.

## The Intel Gen9 problem

On Intel Gen9 GPUs the game freezes at the end of loading: the kernel logs a `GPU HANG` and DXVK gets `VK_ERROR_DEVICE_LOST`. The GPU error state points to the fixed depth/stencil units, not to shaders. Changing Proton, DXVK or Mesa version does not help.

What helps is a patched Mesa Vulkan driver ([`driver/0001-anv-gen9-stencil-fix.patch`](driver/0001-anv-gen9-stencil-fix.patch)) that never enables the *STC PMA optimization* on Gen9. The launcher passes it **only to the game** through `VK_DRIVER_FILES`; your system Mesa is untouched. Tested on a UHD 630 (Comet Lake); reports from other Gen9 GPUs are welcome. Test details are in the [Italian README](README.it.md).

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
