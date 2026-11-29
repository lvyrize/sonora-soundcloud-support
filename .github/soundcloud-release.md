Sonora with SoundCloud, for Windows and Linux (64-bit). It installs on a computer that never had Sonora, and takes the place of a normal Sonora where there is one.

**New in this release**

- **Lyrics on the desktop**, now on Windows too. When nothing is open over your wallpaper, the playing song's lyrics drift across it and hit harder when the beat drops. On Windows that is when no window covers much of the main screen; on Hyprland, an empty workspace. Turn it off in Settings → Lyrics.
- Japanese, Chinese and Korean lyrics show properly on the desktop.
- Copies installed with the Linux command now update themselves, like the Windows installer does. Run the install command once more to get this release; after that, Sonora offers each update when it starts.
- Uses less memory once its windows are closed.

**What it adds to Sonora**

- **SoundCloud**, as a guest or signed in, with your likes, playlists and followed artists.
- **Two services at once**: sign in to both, then open Settings → Accounts and press **Add to …** on the second one.
- **Sonora playlists** that mix songs from every service.
- **Listening stats**: minutes listened, streams, and your top songs, artists and albums.

It updates itself from this repository only, never from upstream Sonora.

### Windows

Download **Sonora-SoundCloud-Setup.exe** below and run it. If Windows says *"Windows protected your PC"*, click **More info**, then **Run anyway**.

### Linux

```sh
curl -fsSL https://raw.githubusercontent.com/lvyrize/sonora-soundcloud-support/feat/soundcloud/scripts/install-soundcloud.sh | sh
```

To remove it again:

```sh
curl -fsSL https://raw.githubusercontent.com/lvyrize/sonora-soundcloud-support/feat/soundcloud/scripts/install-soundcloud.sh | sh -s -- --uninstall
```
