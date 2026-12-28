# Meridian-EasyTier

[中文](README.md)

Meridian-EasyTier is a Windows x64 multiplayer plugin that bundles [EasyTier 2.6.4](https://github.com/EasyTier/EasyTier/releases/tag/v2.6.4). Play using a local nickname. The default Meridian rooms support port sharing and virtual LAN. Choose a Scaffolding room to play Minecraft with other launchers that support Scaffolding.

## Install and play

In FlSteamLua, open **Tools → Multiplayer → Manage multiplayer plugins**. Drop in a locally built Windows x64 ZIP or the plugin folder containing `plugin.toml`. To install a [published release](https://github.com/loydgik001/Meridian-EasyTier/releases), you can also choose **Install → Install from GitHub** and paste `https://github.com/loydgik001/Meridian-EasyTier`. Check the version in the preview. These instructions cover 0.2.0.

Select **EasyTier** and click the avatar in the top right to open **Player profile**. Hosting and joining use your saved name. For an optional avatar, choose a PNG up to 4 MiB and 2048 pixels per side. The plugin crops and scales it to 32×32 pixels for Meridian rooms and Scaffolding players who support the profile extension.

Leaving **Bootstrap node** (`node`) blank under **Plugin settings → EasyTier network** uses the same group of public nodes as Terracotta. Clear a previously configured public address if it times out. For a self-hosted node, all players use the same reachable address, such as `tcp://host:11010`. Adjust **Enable IPv6** (`ipv6`) and **Prefer lower latency** (`latency`) for your network.

**Connection** defaults to **Automatic (allow relays)** (`route=auto`). **Direct only** (`route=direct`) requires a P2P connection between the host and each guest. If host discovery times out, check that the room is open and the bootstrap nodes match. If the direct connection times out and both players accept relays, switch to automatic routing and reconnect.

Hosts choose **Host a room → Room protocol** and privately share the invite code once the room opens. Guests paste the complete code under **Join a room**. The app selects the protocol and applicable network mode from the prefix.

## Native Meridian rooms (default)

Use the same EasyTier plugin version on every PC. The host chooses **Network mode** in **Plugin settings** or **Host a room**. Enter the room password if prompted. Reconnecting from **Session history** restores the previous network mode.

### Port sharing (default, `ET2-`)

Hosts can share multiple TCP and UDP ports, track game processes or start with an empty room and select **Configure ports** after the game starts. Guests approve each port under **Local ports** and connect in the game to the displayed address and local port. The default address is `127.0.0.1`. Change the local port if it is busy. Revoke an approval to close the listener. The plugin remembers your choices for this session by default. Use **Plugin settings** to change the bind address, automatic approval and session memory.

### Virtual LAN (`ETL2-`)

On each PC, grant `lan_adapter.exe` administrator privileges to create a temporary Wintun adapter. Games can discover LAN rooms through broadcast or multicast, or connect directly to the host’s virtual address `10.214.x.1` under **Game address** on the room page. This mode pauses port sharing and tracking. Play with trusted peers.

Open **Core settings → Virtual LAN → Virtual adapter** to configure the subnet, MTU, game discovery and inbound filtering. With virtual LAN selected, **Plugin settings → Virtual adapter** opens the same panel. Steam, EasyTier and Tailscale share these settings on your PC. Changes apply to your next virtual LAN session. Leave the MTU blank to use EasyTier’s default of 1200 bytes.

### Room controls

Rooms support chat and 2–17 players including the host (default 8). Changes to the room name, capacity and password in **Room settings** take effect immediately. Hosts can set the failed password attempt limit and time window in **Plugin settings**. The default is five attempts per identity in 60 seconds.

Click a member card to open **Member details**. Hosts can right-click a member to kick or ban them. Kicked players can rejoin. A ban lasts until the host lifts it under **Banned players** or closes the room.

## Scaffolding rooms (`U/`)

1. As the host, open your Minecraft world to LAN or start a server. Note the listening TCP port.
2. Choose **Scaffolding** and optionally enter a room name and description. In **Choose ports**, select just the game's TCP port and click **Host a room**. The plugin checks that the game service accepts connections. The primary port locks when the room opens. Create a new room if the game port changes.
3. Share the `U/XXXX-XXXX-XXXX-XXXX` invite with players. Guests can enter it in a launcher that supports this format. When joining through FlSteamLua, paste the full **Game address** from the room page into Minecraft’s **Direct Connection** field. It includes the local port.
4. For a voice mod or another service, the host can select **Configure extra ports** to add TCP or UDP ports. Guests supporting the extension can approve, remap or revoke them under **Extra ports**. Extra ports last for this session.

The host can edit the name and description in **Room settings**. Members who support the room information extension see the changes immediately. Tracking extra ports skips the locked primary port.

Anyone with the invite can connect directly to the game port through EasyTier. Choose a native Meridian room if you need a room password or the ability to kick or ban players.

Standard clients and clients with Meridian extensions can share a room. The plugin negotiates features automatically for each connection.

| Feature | Standard Scaffolding | With the corresponding extensions |
| --- | --- | --- |
| Game connection, player heartbeats and roster | Available | Available |
| Latency tests | This plugin can measure the host when joining a standard room | Players can test each other if both support probes |
| Room and player information | Player names and roles | Room name, description, game name, plugin versions and avatars when supplied |
| Room chat and extra ports | — | Available to players supporting each feature |

## Check members and test latency

Member cards and details show **Direct P2P**, **Relay**, **Via host** or **Unknown route**. In Scaffolding rooms, **Member details** also shows chat support. Select **Test latency to all members** beside **Members** to measure all eligible players. To test one player, right-click their card or open **Member details** and select **Test latency**. Each test times out independently after 5 seconds. End-to-end RTT includes the trip through the host between guests. **Transport ping** measures the underlying connection.

## Meridian CLI

Extract the ZIP into `%LOCALAPPDATA%\Meridian\plugins` so that it contains `easytier\plugin.toml`. Run `meridian plugins` to check discovery.

- Save a nickname with `meridian player easytier player=Alex`. A `player` argument on `host` or `join` applies to that session only.
- The host runs `meridian host easytier room_protocol=meridian --mode ports player=Host --port tcp:7777 --port udp:27015` to share two ports. For virtual LAN, use `--mode lan` and omit the port options. Add `--password` to set or enter a native room password.
- For a Scaffolding room, start the game server first. Run `meridian host easytier room_protocol=scaffolding player=Host --port tcp:25565` with the actual listening port in place of `25565`. In the room, use `ports udp:24454` to share an extra port.
- Guests run `meridian join easytier player=Guest` and enter the code at the prompt. Use `bind tcp:7777` to approve a port or `bind udp:27015 27016` to remap UDP to local port 27016. In Scaffolding rooms, `bind` applies only to extra ports.
- In a room, use `ping [ID]` to test latency. Omit the ID to test everyone or specify a member ID to test one player. Enter `members` to list IDs.

## Transport and SDK

[EasyTier](src/easytier.rs) carries room traffic in `--no-tun` mode. [Native rooms](src/main.rs) use a [local signing key](src/identity.rs) to bind each player’s identity to their EasyTier peer hostname. The public key determines the member ID. The Meridian SDK’s `room` module handles membership, chat and admission. The `forwarding` module handles port sharing and `lan` manages address assignment, the Wintun adapter and the firewall.

[Scaffolding rooms](src/standard.rs) discover the host address and control port from the EasyTier peer list. Standard clients can request the game port with `c:server_port` before sending heartbeats with `c:player_ping` and fetching the roster with `c:player_profiles_list`. The `c:ping` method echoes a payload. Peers exchange supported capabilities with `c:protocols`. The `c:player_easytier_id` capability indicates support for node IDs in player profiles.

When both peers support `meridian:hello` and `meridian:channel`, they use `meridian:hello` to negotiate version 1 and the features they share. Peers with incompatible versions continue using standard Scaffolding. After negotiation, clients can fetch room details through `meridian:room_info` and exchange profiles through `meridian:profile`. They then use `meridian:channel` to upgrade the control connection to a bidirectional channel. The host pushes a fresh `meridian:room_info` snapshot to peers that negotiated it whenever room information changes. The channel also carries `meridian:chat`, `meridian:latency`, `meridian:routes` and `meridian:ports` as negotiated. The plugin uses the SDK’s `room::Roster` for membership, chat and probes, and its forwarding module for [extra ports](src/extras.rs). EasyTier always forwards the primary Minecraft port. See the [wire format](src/scaffolding/wire.rs), [host](src/scaffolding/server.rs) and [guest](src/scaffolding/client.rs).

## Build

Install the Rust MSVC toolchain and PowerShell 7 on Windows x64. Check out [Meridian](https://github.com/loydgik001/Meridian) alongside this project and choose an SDK version that meets the requirement in [Cargo.toml](Cargo.toml). The build uses the SDK at `../Meridian/crates/sdk`.

Run `pwsh -File ./build.ps1` from the repository root. The [build script](build.ps1) downloads the official EasyTier ZIP, verifies its SHA-256 checksum, builds `lan_adapter.exe` and bundles Wintun. Append `-EasyTierZip <file>` to supply a local archive. The build produces `dist/easytier/` and `dist/Meridian-EasyTier-windows-x64.zip`.

[GitHub Actions](.github/workflows/windows.yml) tests and packages the plugin for Windows x64 on branch pushes, pull requests and manual runs. To release, match the manifest and Cargo package versions, add the corresponding `## vX.Y.Z` entry at the top of the [changelog](CHANGELOG.md) and push that tag. The workflow checks the versions and publishes the tested ZIP and its SHA-256 checksum to GitHub Releases.

## License

Meridian-EasyTier is licensed under [GPL-3.0-only](LICENSE). EasyTier 2.6.4 is licensed under the [GNU LGPL version 3](LICENSE-EasyTier.txt). WireGuard LLC’s Prebuilt Binaries License covers `wintun.dll`. See the [third-party notices](THIRD-PARTY.txt) for component sources and license files in the ZIP.
