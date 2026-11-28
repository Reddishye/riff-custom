<p align="center">
  <img src="data/hicolor/scalable/apps/dev.diegovsky.Riff.svg" width="128" height="128" alt="Riff icon">
</p>

<h1 align="center">Riff</h1>

<p align="center">
    Riff is a Spotify client that puts your music library front and center. It features a clean, minimal design that lets you listen distraction-free.
</p>

![riff-custom: the library, the now-playing card and the playback bar in the cover's colors](data/screenshots/library.png)

<p align="center">
    <a href="https://flathub.org/apps/details/dev.diegovsky.Riff"><img width="130" alt="Download on Flathub" src="https://flathub.org/api/badge?svg&locale=en"/></a>
</p>

---

## riff-custom

An unofficial fork of Riff, restyled after the [illogical-impulse](https://github.com/end-4/dots-hyprland) Hyprland dotfiles and with synced lyrics. Not affiliated with Riff, Spotify or Spicy Lyrics.

- **Dotfiles look**: Material 3 layers, shapes and type (Rubik, Gabarito) from the Quickshell shell, and its matugen palette applied live (read from `~/.local/state/quickshell/user/generated/colors.json`; `RIFF_MATUGEN_COLORS` overrides the path).
- **Lyrics** (<kbd>Ctrl</kbd>+<kbd>L</kbd> or the playback bar): syllable-synced like Spicy Lyrics, from the [Spicy Lyrics API](https://developers.spicylyrics.org) (bring your own free key, stored in the keyring, or `RIFF_SPICY_LYRICS_KEY`), then a [Lyrica](https://github.com/Wilooper/Lyrica) instance (public, custom, or a local container Riff starts), then [LRCLIB](https://lrclib.net). The source is always credited.
- **Now playing card** in the sidebar, with the cover's colors and a spectrum wave of what plays on this device.
- **Spotify-like search**: top result, songs, and shelves of artists, albums and playlists, with filter chips.
- The playback bar takes the cover's colors; wavy progress; animations throughout.

| Lyrics | Search | Now Playing |
| :---: | :---: | :---: |
| ![Synced lyrics, word by word](data/screenshots/lyrics.png) | ![Search: top result, songs and shelves](data/screenshots/search.png) | ![Now Playing and the queue](data/screenshots/nowplaying.png) |

Screenshots show an invented demo catalog (`./scripts/demo.sh` runs a debug build on it: no account, no network).

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/Reddishye/riff-custom/development/scripts/install.sh | bash
```

It builds from source into `~/.local` (no root) and lists the packages to install first if any are missing. It uses Riff's app id, so it keeps an existing Riff login and settings, and its launcher replaces Riff's. Remove it with `./scripts/install.sh --uninstall` from the clone (`~/.local/src/riff-custom`).

---

> [!NOTE]
> Requires a Spotify Premium account. Some accounts may not work due to Spotify's new PlayPlay DRM, which is proprietary and cannot be implemented externally.

> [!WARNING]
> This project does not accept AI-generated contributions, as outlined by [Flathub's Generative AI Policy](https://docs.flathub.org/docs/for-app-authors/requirements/#generative-ai-policy) and [GNOME Circle's AI Policy](https://gitlab.gnome.org/Teams/Releng/AppOrganization/-/blob/main/AppCriteria.md#circle-app-criteria).

## Features

- Modern GTK4 and libadwaita interface with light/dark themes and a responsive layout
- Play, pause, skip, seek, shuffle, and repeat with gapless playback
- Like tracks and follow artists, albums, and playlists
- Browse your saved albums, playlists, liked tracks, and followed artists
- Search for albums, artists, tracks, and playlists
- Share and open Spotify links with your friends using automatic link detection
- Fine-tune your sound with a built-in DSP engine featuring a 10-band equalizer, stereo pan, and pitch shift
- Advance desktop integration: media keys (MPRIS), inhibits session suspend while playing, and secure credential storage

## Installing

**Flathub (recommended)**

```sh
flatpak install flathub dev.diegovsky.Riff
```

**Arch User Repository (AUR)**

```sh
yay -S riff-client
```

_Note: The AUR package is not maintained by us and may be out of date._

**From a GitHub release**

Pre-built bundles are available on the [Releases page](https://github.com/Diegovsky/riff/releases). Download the latest full release or development build Flatpak bundle and install it with:

```sh
flatpak install --user Riff-x86_64.flatpak
```

**Build from source**

```sh
./scripts/setup-dev.sh                 # install dependencies
./scripts/api/generate-spotify-api.sh  # generate Spotify API crate (requires Java)
./scripts/build.sh release --install   # build and install to ~/.local
~/.local/bin/riff                      # run Riff
```

See the [Development Guide](doc/Development.md) for full build instructions, project structure, and troubleshooting.

## Contributing

Contributions are welcome and encouraged! See [Contributing Guide](CONTRIBUTING.md) for PR guidelines and process, and the [Development Guide](doc/Development.md) for build setup, feature flags, and debug tools.

Translation contributions are temporarily paused while we migrate to a new platform.


## Code of Conduct
This project follows the [GNOME Code of Conduct](https://conduct.gnome.org). Please familiarize yourself with it before interacting with this repository.
