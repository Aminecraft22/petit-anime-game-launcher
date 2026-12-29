# Petit Anime Game Launcher

<img src="assets/icons/hicolor/256x256/apps/io.github.aminecraft22.PetitAnimeGameLauncher.png" width="160" alt="">

[English](README.md)

**Giocare a Petit Planet su Linux.** Launcher non ufficiale e open source che installa, aggiorna e avvia *Petit Planet* di HoYoverse con Proton, anche sulle vecchie GPU Intel integrate, dove il gioco di solito si blocca durante il caricamento.

[**Scarica l'AppImage**](https://github.com/Aminecraft22/petit-anime-game-launcher/releases/latest) · [Sito](https://aminecraft22.github.io/petit-anime-game-launcher/it/) · [Installare](#installare) · [Segnala un problema](https://github.com/Aminecraft22/petit-anime-game-launcher/issues)

![Petit Anime Game Launcher, launcher Linux per Petit Planet](docs/petit-planet-linux-launcher.jpg)

Scritto in Rust con GTK4/libadwaita (relm4), si ispira ad an-anime-game-launcher e ad anime-games-launcher.

Cosa fa:
- **installa, aggiorna e ripara** il gioco con un downloader Sophon proprio: chunk zstd con doppia verifica MD5, ripresa dopo un'interruzione, riuso dei pezzi già buoni;
- **avvia** il gioco con Proton (consigliato **dwproton**) tramite `umu-run`, passando da `steam.exe` (`UMU_USE_STEAM=1`). Senza `steam.exe` il gioco si chiude subito con un crash in `mhypbase.dll`;
- **"Fix OLD Intel Integrated Graphics"**: permette di giocare sulle GPU Intel integrate Gen9 (HD/UHD 5xx–6xx: Skylake, Kaby Lake, Coffee Lake, Comet Lake…);
- **diagnosi**: se durante la partita il kernel registra un GPU hang, il launcher lo segnala alla chiusura del gioco;
- **primo avvio guidato**: sceglie la cartella del gioco (con lo spazio richiesto e quello libero), le lingue delle voci, e scarica da solo umu-run, Proton e, sulle GPU Intel Gen9, il driver corretto. Se poi manca qualcosa, il pulsante *Gioca* lo riscarica prima di avviare;
- **più account**: salva il login di ogni account e passa dall'uno all'altro (con un backup del registro prima di ogni modifica; l'ID del dispositivo non viene toccato);
- **opzioni di gioco**: FSR di Wine con intensità regolabile, Gamescope, Wayland nativo, ricerca nelle impostazioni, elenco di Proton limitato alle versioni consigliate;
- **aiuto in caso di problemi**: in *Informazioni* ci sono le novità, il link per segnalare un problema e un rapporto di sistema da copiare (senza nome utente né percorsi personali); i log finiscono in `~/.local/share/petit-anime-game-launcher/logs/`;
- **interfaccia in stile HoYoPlay** (GTK4/libadwaita): sfondo e logo ufficiali scaricati a runtime dalle API di HoYoPlay (non inclusi nel repository), notizie ufficiali in italiano, tempo di gioco, timer della sessione, blocco del doppio avvio, layout adattivo per i compositor a tiling come Hyprland.

Il launcher non modifica i file del gioco né i suoi sistemi di protezione.

## Il problema delle GPU Intel Gen9

Sulle GPU Intel Gen9 il gioco si blocca a fine caricamento (al 50% oppure al 90%) mentre la musica continua. Il kernel registra un `GPU HANG` e DXVK riceve solo `VK_ERROR_DEVICE_LOST`. Lo stato di errore della GPU (`/sys/class/drm/cardN/error`) mostra `SC_INSTDONE = 0xffffffe7`: secondo `src/intel/genxml/gen90.xml` di Mesa i bit a zero sono **HIZ** e **STC** (stencil). Quindi a bloccarsi sono le unità fisse di profondità e stencil, non gli shader.

Non lo risolvono il cambio di Proton, DXVK (3.0, 3.2.1, Sarek), Mesa (26.1.8, 26.2.5, 26.3.2), una finta GPU AMD, `INTEL_DEBUG=nohiz,noccs` né un timeout del kernel più lungo.

Lo risolve un **driver Vulkan Intel (ANV) patchato** (`driver/0001-anv-gen9-stencil-fix.patch`), che aggiunge degli interruttori usati solo su Gen9:

| Variabile | Effetto | Predefinito |
|---|---|---|
| `PP_NO_STENCIL_PMA=1` | non attiva mai la *STC PMA optimization* (`CACHE_MODE_0`) | **attivo: è la correzione** |
| `PP_STENCIL_STALL=1` | flush e stall di profondità prima di ogni disegno con lo stencil attivo | spento |
| `PP_DRAW_STALL=1` | stall prima di ogni disegno (solo per diagnosi, lento) | spento |

Prove del 15/12/2026 su una UHD 630 (Comet Lake), Mesa 26.3.2, dwproton 11.0-19, DXVK 3.2.1:

| Configurazione | Risultato |
|---|---|
| PMA disattivata + stall + DXVK senza graphics pipeline library | entra nel mondo, nessun hang |
| solo PMA disattivata, DXVK senza graphics pipeline library | entra nel mondo, nessun hang |
| solo PMA disattivata, DXVK normale | entra nel mondo, nessun hang |
| driver patchato con la PMA attiva (controllo) | GPU hang `85dffffb` a fine caricamento |

Il launcher passa il driver **solo al gioco**, tramite `VK_DRIVER_FILES`: la Mesa di sistema non cambia.

## Installare

- **AppImage** (Debian 13, Ubuntu 25.04, Fedora 42, Arch o più recenti): scaricala dalle [Release](https://github.com/Aminecraft22/petit-anime-game-launcher/releases), rendila eseguibile e avviala.
- **Arch Linux**: il `PKGBUILD` è in [`packaging/aur`](packaging/aur); dentro quella cartella esegui `makepkg -si`.

Al primo avvio il launcher scarica da solo umu-run, Proton e, se serve, il driver Intel.

## Compilare

```sh
cargo build --release
install -Dm755 target/release/petit-anime-game-launcher ~/.local/bin/
install -Dm755 target/release/ppl ~/.local/bin/
install -Dm644 assets/io.github.aminecraft22.PetitAnimeGameLauncher.desktop ~/.local/share/applications/
cp -r assets/icons/hicolor ~/.local/share/icons/
```

Driver patchato, solo per GPU Intel Gen9. Di solito non serve compilarlo: il launcher scarica quello precompilato dalle Release di GitHub e ne controlla lo SHA-256. Per compilarlo da sé:

```sh
driver/build-driver.sh        # scarica Mesa 26.3.2, applica la patch, compila e installa
driver/package-driver.sh      # crea dist/anv-gen9-fix-x86_64.tar.zst (+ .sha256) per una Release
```

## Riga di comando (`ppl`)

```
ppl status                 # GPU, driver, Proton, versioni
ppl import-agl             # usa il gioco e il prefisso già scaricati da anime-games-launcher
ppl install | repair       # installa/aggiorna | verifica MD5 completa e ripara
ppl verify [--full]
ppl launch [--dry-run]
ppl intel-fix download | install [--from libvulkan_intel.so] | uninstall | mode auto|on|off
ppl runners list [--remote] | install <nome> | remove <nome>
ppl prefix info | reset | winecfg | regedit | explorer
ppl umu status | install    # umu-run gestito dal launcher, se non c'è nel sistema
ppl accounts list | save <nome> | switch <nome> | new <nome> | rename <vecchio> <nuovo> | remove <nome>
ppl diagnostics            # rapporto da allegare a una segnalazione
```

Configurazione: `~/.config/petit-anime-game-launcher/config.toml`. Dati: `~/.local/share/petit-anime-game-launcher/`.

## Licenza

GPL-3.0-or-later. Il driver Intel precompilato deriva da Mesa (licenza MIT); la patch è in `driver/`.

Progetto non ufficiale, non affiliato a HoYoverse. Petit Planet e i suoi personaggi sono di HoYoverse; l'icona è una fan art. L'uso su Linux non è supportato dallo sviluppatore del gioco: usalo a tuo rischio.
