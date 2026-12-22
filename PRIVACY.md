# Aurora Privacy Policy

Aurora is an unofficial, cross-platform Rust + egui client based on Aura. The application has no advertising, analytics, telemetry, or developer-operated server that collects user data.

## Data stored locally

Aurora stores data only on your device:

- `config.json` — interface and playback settings, server addresses and names, usernames, queue, listening history, and integration settings;
- `secrets.json` — server passwords/API keys, Last.fm and Gemini API keys, File Browser (Navidrome) password, and custom server HTTP headers;
- cached covers and lyrics, downloaded tracks, local listening history, and transient stream files.

On Linux these files live under `~/.config/aurora`, `~/.local/share/aurora`, and `~/.cache/aurora`. On Windows they live under `%AppData%\aurora` and `%LocalAppData%\aurora` in your user profile. The application does not send the contents of these files to the developer.

## Network requests

Aurora contacts only the services needed for the features you choose to use:

- **Your Navidrome/Subsonic server.** Connecting, library browsing, search, covers, streams, playlists, favorites, scrobbles, and downloads go directly to the server you configure. Credentials and custom headers are sent only to that server.
- **LRCLIB (`lrclib.net`).** When lyrics are requested, the track title, artist, album, and duration are sent.
- **Deezer public API (`api.deezer.com`).** When Release Radar is enabled, artist names and release identifiers are sent to look up new releases and track lists.
- **GitHub Releases API.** On launch, Windows builds and Linux AppImage builds request the public releases API of `github.com/noanGit/aura-crossplatform` to check for a newer version. The request carries no personal data beyond standard network information and a User-Agent containing the app version.
- **Discord.** Rich Presence is sent locally over IPC to the running Discord client (Unix socket on Linux or named pipe on Windows). Incognito Mode disables it.
- **Last.fm (`ws.audioscrobbler.com`).** If you connect a Last.fm account, the app requests profile statistics by username.
- **Google Gemini.** If you save an API key and translate lyrics, the title, artist, and lyrics are sent to the Google Generative Language API.
- **File Browser / Navidrome.** If saving lyrics to the server is enabled, synchronized lyrics and sign-in details are sent to the File Browser address you configure.
- **Demo server.** `demo.navidrome.org` is used only if you explicitly press the demo server button.
- **External links.** Opening a link or folder hands it to your system browser/file manager.

Third-party services process requests under their own privacy policies. Aurora does not control those policies.

## Sharing with third parties

The developer does not sell, share, or publish your data. The application includes no advertising SDKs, trackers, or analytics libraries.

## Deleting data

- Log out in the settings to remove the stored server data used by the application.
- To remove all local data, delete `~/.config/aurora`, `~/.local/share/aurora`, and `~/.cache/aurora` on Linux, or `%AppData%\aurora` and `%LocalAppData%\aurora` on Windows.
- Copies in system backups depend on your backup configuration.

## Changes

This policy may be updated together with the application; the current version is always in this file in the repository. Questions can be raised via [Issues](https://github.com/noanGit/aura-crossplatform/issues).
