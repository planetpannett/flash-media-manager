# Flash Media Manager

<p align="center"><img src="assets/icon.png" alt="Flash Media Manager logo" width="128"></p>

**Saving Space.** A Windows app that shows what's never been watched on your Plex server, and clears it out through Sonarr and Radarr. Written in Rust, built by Claude.

![Flash Media Manager's main list, half in dark mode and half in light mode](docs/main.png)

<sub>Design picture with made-up titles.</sub>

## What it does

- **Lists every film and TV library on your Plex server**, using the names you gave them. Music and photo libraries are left out.
- **Shows what's never been watched**, by anyone, using Tautulli's history.
- **Columns** for size, video codec, audio codec, channels (5.1, Stereo and so on), plays, the date last watched and whether Sonarr or Radarr looks after it. Click a heading to sort. Right-click it to choose which codecs, years or libraries to show.
- **Deletes properly.** Tick titles and the app removes them from Sonarr or Radarr and deletes the files, after a warning that lists exactly what will go. A progress window shows each one being deleted, and you can stop partway.
- **Settings:** Auto, Dark or Light mode, list, compact or poster view, accent colours, a test for each connection, updates and logs.

## Install

Download `FlashMediaManager-Setup-x.x.x.exe` from [Releases](https://github.com/planetpannett/flash-media-manager/releases) and run it. It needs Windows 10 or 11.

Then open **Settings** in the app and fill in the connections:

| | Address | Where to find the key |
| --- | --- | --- |
| Plex | `http://server:32400` | [Finding your Plex token](https://support.plex.tv/articles/204059436-finding-an-authentication-token-x-plex-token/). Use the server owner's. |
| Tautulli | `http://server:8181` | Settings › Web Interface › API key |
| Sonarr | `http://server:8989` | Settings › General › API Key |
| Radarr | `http://server:7878` | Settings › General › API Key |

Sonarr and Radarr are optional. Without them you can look but not delete.

## Before you delete anything

- **Turn on the Recycling Bin** in Sonarr and Radarr (Settings › Media Management). Without it, deleted files are gone for good.
- **Tautulli only knows what it has seen.** Anything watched before it was installed can look unwatched. The app shows the date your history starts at the bottom left. It also counts titles marked as watched in Plex by the account the token belongs to.
- **Deleting a show removes the whole series**, not single seasons.

## How titles are matched

- **To Sonarr and Radarr:** by TVDB, TMDB or IMDb ID, never by name, and the folder has to match too. If two copies could be mistaken for each other, neither can be deleted from the app. These show as "Not linked". Point at it to see why.
- **To Tautulli:** by Plex's own key, and by name as well, because Plex gives a title a new key when its files are replaced.
- **Just before deleting**, the app checks that the entry in Sonarr or Radarr is still the same title.

## Privacy

Your Plex token and API keys are encrypted with your Windows account and stay on your PC, in `%APPDATA%\FlashMediaManager`. They're only sent to your own servers. Logs are off by default and never contain them. The only other thing the app contacts is GitHub, to check for updates, which you can turn off.

## Build it yourself

With [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools installed:

```
cargo build --release --target x86_64-pc-windows-msvc -p flash-media-manager
cargo build --release --target x86_64-pc-windows-msvc -p flash-media-manager-setup
```

The second command builds the installer, with the app from the first one inside it.

---

Not made by or linked to Plex, Tautulli, Sonarr or Radarr.
