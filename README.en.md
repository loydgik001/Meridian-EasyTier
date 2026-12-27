# Meridian-EasyTier

[中文](README.md)

This Windows x64 plugin implements Scaffolding in Rust and bundles [EasyTier 2.6.4](https://github.com/EasyTier/EasyTier/releases/tag/v2.6.4). Players use local nicknames and receive a fresh session ID for each connection.

## Install and play

In FlSteamLua, open **Tools → Multiplayer → Manage multiplayer plugins**, select **Install plugin → Install from GitHub**, paste `https://github.com/loydgik001/Meridian-EasyTier` and review the plugin details. For local installation, download the Windows x64 ZIP from [Releases](https://github.com/loydgik001/Meridian-EasyTier/releases/latest). Drop the ZIP or the extracted folder containing `plugin.toml` onto the same page to install it.

1. Both players select EasyTier. In Plugin settings, enter your player name and the same EasyTier bootstrap node, such as `tcp://public.easytier.top:11010`. Adjust IPv6 and the latency preference for your network.
2. The host starts the game server, clicks Host a room and enters its port (default `25565`). Once the room opens, share the `U/XXXX-XXXX-XXXX-XXXX` invite code privately.
3. Guests click Join a room and enter the code, then connect in the game to the `127.0.0.1:port` address shown in the lobby. EasyTier forwards both TCP and UDP on this port. Keep the session running while playing.

When you join, the plugin retries an interrupted lobby handshake for up to 10 seconds. If the local UDP port is busy, the plugin tries another port. Use the address shown in the lobby.

Connection errors identify the failed step. If host discovery times out, check that the room is open and both players use the same bootstrap node. If the P2P connection times out, check that both networks allow direct connections.

## Meridian CLI

Extract the ZIP into `%LOCALAPPDATA%\Meridian\plugins` so the folder contains `easytier\plugin.toml`. Run `meridian plugins` to check discovery. Host with `meridian host easytier player=Host port=25565`. Guests run `meridian join easytier player=Guest` and enter the invite code at the prompt.

## Build

Install the Rust MSVC toolchain and PowerShell 7 on Windows x64. Check out [Meridian](https://github.com/loydgik001/Meridian) at `v0.1.1` alongside this project. The build uses the SDK at `../Meridian/crates/sdk`. The plugin uses the SDK for the process protocol and session lifecycle and implements its own lobby, invitations and port forwarding.

Run `pwsh -File ./build.ps1` from the repository root. The script downloads the official EasyTier ZIP and verifies its SHA-256 checksum. Append `-EasyTierZip <file>` to supply a local archive. The build produces `dist/easytier/` and `dist/Meridian-EasyTier-windows-x64.zip`.

[GitHub Actions](.github/workflows/windows.yml) tests and packages the plugin for Windows x64 on branch pushes, pull requests and manual runs. To release, match the manifest and Cargo package versions, add the corresponding `## vX.Y.Z` entry at the top of the [changelog](CHANGELOG.md) and push that tag. The workflow checks the versions and publishes the tested ZIP and its SHA-256 checksum to GitHub Releases.

## License

Meridian-EasyTier is licensed under [GPL-3.0-only](LICENSE). EasyTier 2.6.4 is licensed under the [GNU LGPL version 3](LICENSE-EasyTier.txt). See the [third-party notices](THIRD-PARTY.txt) for component sources and license files in the ZIP.
