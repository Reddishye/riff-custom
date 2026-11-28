<p align="center">
  <img src="data/hicolor/scalable/apps/dev.diegovsky.Riff.svg" width="128" height="128" alt="Riff icon">
</p>

<h1 align="center">riff-custom</h1>

<p align="center">
    A Spotify client for Linux that looks like the rest of your <a href="https://github.com/end-4/dots-hyprland">illogical-impulse</a> desktop, with Spicy Lyrics-style synced lyrics.<br>
    An unofficial fork of <a href="https://github.com/Diegovsky/riff">Riff</a>.
</p>

![riff-custom: the library, the now-playing card and the playback bar in the cover's colors](data/screenshots/library.png)

| Lyrics | Search | Now Playing |
| :---: | :---: | :---: |
| ![Synced lyrics, word by word](data/screenshots/lyrics.png) | ![Search: top result, songs and shelves](data/screenshots/search.png) | ![Now Playing and the queue](data/screenshots/nowplaying.png) |

<sub>The screenshots show an invented demo catalog: every artist, album and lyric in them is made up.</sub>

> [!WARNING]
> **About AI.** Riff, the project this is forked from, does not accept AI-generated contributions, in line with the [Flathub](https://docs.flathub.org/docs/for-app-authors/requirements/#generative-ai-policy) and [GNOME Circle](https://gitlab.gnome.org/Teams/Releng/AppOrganization/-/blob/main/AppCriteria.md#circle-app-criteria) policies.
>
> This fork, on the other hand, was written almost entirely by an AI, with a human pointing at things and saying "no, the other one". So: please never send any of this upstream, and don't expect it on Flathub. Riff's maintainers have enough on their plate.

## What's different from Riff

- **Your dotfiles' look**: Material 3 layers, shapes and type (Rubik, Gabarito) from the illogical-impulse Quickshell shell. Its [matugen](https://github.com/InioX/matugen) palette is applied live and follows your wallpaper (read from `~/.local/state/quickshell/user/generated/colors.json`; set `RIFF_MATUGEN_COLORS` to use another file). Without it, Riff's libadwaita colors are used.
- **Synced lyrics** (<kbd>Ctrl</kbd>+<kbd>L</kbd>, or the button in the playback bar): a full-window view in the style of [Spicy Lyrics](https://github.com/Spikerko/spicy-lyrics), with word-by-word fill, background vocals, duets, interludes, click to seek and fullscreen. Lyrics come from, in order:
  1. the [Spicy Lyrics API](https://developers.spicylyrics.org), if you add your own free key (in the view's settings, stored in the keyring, or `RIFF_SPICY_LYRICS_KEY`);
  2. a [Lyrica](https://github.com/Wilooper/Lyrica) instance: the project's public one, your own, or a local container riff-custom starts with podman or docker;
  3. [LRCLIB](https://lrclib.net).

  The source of each lyric is always credited at the end of the view.
- **A now-playing card** in the sidebar, colored by the cover, with a spectrum wave of the audio playing on this device.
- **Spotify-like search**: top result, songs, and shelves of artists, albums and playlists, with filter chips.
- **A playback bar in the cover's colors**, with wavy progress and a play button that changes shape. Animations throughout.
- Spotify's DJ is hidden: third-party clients can't play it.

Everything else is Riff: GTK4 and libadwaita, gapless playback, Spotify Connect, a 10-band equalizer, MPRIS media keys and secure credential storage.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/Reddishye/riff-custom/development/scripts/install.sh | bash
```

The script builds from source into `~/.local` (no root needed), and tells you what to install first if anything is missing. There are no prebuilt packages: no Flatpak, no AUR.

It uses Riff's app id, so if you had Riff, riff-custom keeps your login and settings, and its launcher takes Riff's place. To remove it, run `./scripts/install.sh --uninstall` from the clone in `~/.local/src/riff-custom`.

> [!NOTE]
> You need a Spotify Premium account. Some accounts may not work because of Spotify's PlayPlay DRM, which is proprietary and can't be implemented outside Spotify.

### Building by hand

```sh
./scripts/setup-dev.sh                 # install the build dependencies
./scripts/api/generate-spotify-api.sh  # generate the Spotify API crate (needs Java)
just init && just compile              # a debug build in BUILD/
./scripts/demo.sh                      # run it on the invented demo catalog
```

`scripts/demo.sh` is what the screenshots come from. It doesn't use your account or the network, and it keeps settings in memory. See the [Development Guide](doc/Development.md) for the rest of the build setup.

## Credits

- [Riff](https://github.com/Diegovsky/riff), and [Spot](https://github.com/xou816/spot) before it: the actual Spotify client underneath. MIT licensed; see [LICENSE](LICENSE).
- [illogical-impulse](https://github.com/end-4/dots-hyprland): the design language.
- [Spicy Lyrics](https://github.com/Spikerko/spicy-lyrics): the lyrics view's inspiration, and its API for community syncs.
- [Lyrica](https://github.com/Wilooper/Lyrica) and [LRCLIB](https://lrclib.net): open lyrics sources.

Not affiliated with Riff, Spotify, Spicy Lyrics, Lyrica or LRCLIB.
