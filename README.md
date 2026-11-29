<div align="center">

<img src="./.github/readme-icon.svg" alt="" width="60" height="60">

<h1>Sonora with SoundCloud</h1>

A music player for Windows and Linux that plays **SoundCloud**, Spotify, YouTube Music, Apple Music,
Deezer, Tidal and your own files, all in one place.

**[⬇ Download for Windows](https://github.com/lvyrize/sonora-soundcloud-support/releases/latest/download/Sonora-SoundCloud-Setup.exe)**
&nbsp;·&nbsp;
[Linux](#linux)
&nbsp;·&nbsp;
[All downloads](https://github.com/lvyrize/sonora-soundcloud-support/releases/latest)

<img width="1613" alt="Sonora playing a song" src="https://github.com/user-attachments/assets/7952a912-7fbc-4186-b467-a08dd7e71e22" />

</div>

## Install

### Windows

1. Download **[Sonora-SoundCloud-Setup.exe](https://github.com/lvyrize/sonora-soundcloud-support/releases/latest/download/Sonora-SoundCloud-Setup.exe)**.
2. Open it and follow the installer.
3. If Windows says *"Windows protected your PC"*, click **More info**, then **Run anyway**. The app
   isn't signed with a paid certificate, which is all that message means.

Sonora then opens from the Start menu like any other app.

### Linux

Open a terminal and paste:

```sh
curl -fsSL https://raw.githubusercontent.com/lvyrize/sonora-soundcloud-support/feat/soundcloud/scripts/install-soundcloud.sh | sh
```

Sonora then opens from your app launcher. It installs for your user only and needs no password.
It runs on 64-bit Intel or AMD computers (x86_64).

## Updating

Sonora checks for updates when it starts. When there is one, it tells you, and one click installs
it and restarts the app. Your accounts, playlists and settings stay as they are.

You can also update by hand at any time: run the installer (Windows) or the command above (Linux)
again.

## What it adds to Sonora

- **SoundCloud**, as a guest or signed in, with your likes, playlists and followed artists.
- **Two services at once**: sign in to both, then open Settings → Accounts and press **Add to …**
  on the second one. Both libraries and both searches show together.
- **Sonora playlists** that mix songs from every service. Only the list of songs is kept on your
  computer; every song still streams from its service.
- **Listening stats**: minutes listened, streams, and your top songs, artists and albums.
- **Lyrics on the desktop**: when nothing is open over your wallpaper, the playing song's lyrics
  drift across it, and hit harder when the beat drops. Turn it off in Settings → Lyrics.

Everything else is [Sonora](https://github.com/sonorahq/sonora): synced lyrics, gapless playback,
scrobbling, themes, Discord status and more.

## Uninstall

**Windows:** Settings → Apps → Installed apps → Sonora → Uninstall.

**Linux:**

```sh
curl -fsSL https://raw.githubusercontent.com/lvyrize/sonora-soundcloud-support/feat/soundcloud/scripts/install-soundcloud.sh | sh -s -- --uninstall
```

Your accounts and playlists are kept, in case you come back.

## Help

Something not working? [Open an issue](https://github.com/lvyrize/sonora-soundcloud-support/issues/new)
and say what you did and what happened. A screenshot helps.

## Building it yourself

You only need this to change the code. Install [Rust](https://rustup.rs), then:

```sh
git clone https://github.com/lvyrize/sonora-soundcloud-support
cd sonora-soundcloud-support
cargo run --release
```

On Linux you also need a few development packages. On Debian or Ubuntu:

```sh
sudo apt install build-essential pkg-config cmake libasound2-dev libfontconfig1-dev libfreetype-dev \
  libsqlite3-dev libx11-dev libxcb1-dev libxcursor-dev libxi-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libvulkan-dev libdbus-1-dev
```

## Credits and license

Built on [Sonora](https://github.com/sonorahq/sonora) by the Sonora contributors, which this
project follows closely. Like Sonora, it is free software under the
[GNU General Public License version 3 or later](COPYING).

Sonora is not a piracy tool: it can't download or export songs, and a service that needs a
subscription still needs one here. It is an unofficial client, not affiliated with Spotify,
SoundCloud or any other service. [THIRD-PARTY.md](THIRD-PARTY.md) lists the fonts, icons and
libraries it bundles.
