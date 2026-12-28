# Meridian-EasyTier 更新日志 / Changelog

## v0.2.0

### 中文

- 支持先建房，随后按进程或端口共享多个 TCP 和 UDP 服务。
- 加入方可批准、改绑或撤销共享端口。
- 新增虚拟局域网模式，支持游戏内的局域网发现。
- 可选择自动连接或仅允许 P2P 直连。
- 房间新增聊天和成员管理。
- 房主可修改房间名称、人数上限和密码。
- 成员列表显示连接方式，支持全员或单人端到端测速。
- 加入时按 ET2、ETL2 或 U/ 邀请码自动识别房间协议和模式。
- Scaffolding 兼容房间支持 Minecraft 跨启动器联机，建房时锁定游戏端口。
- 增强客户端可以在兼容房间中分享头像、聊天、测速和添加额外端口。
- Scaffolding 房间支持在线修改名称和简介。
- 公共节点留空时自动连接。

### English

- Create a room first, then share multiple TCP and UDP ports manually or by tracking processes.
- Guests can approve, remap or revoke shared ports.
- Virtual LAN mode supports in-game LAN discovery.
- Choose automatic routing or require direct P2P links.
- Rooms now support chat and member management.
- Hosts can edit the room name, player limit and password.
- The member list shows connection paths and supports end-to-end latency tests for one or all peers.
- ET2, ETL2 and U/ invites select the protocol and mode automatically.
- Scaffolding rooms support cross-launcher Minecraft play with a fixed game port.
- Compatible clients can exchange avatars, chat, test latency and share extra ports in Scaffolding rooms.
- Hosts can edit the name and description of an active Scaffolding room.
- Leaving the bootstrap node blank connects automatically.

## v0.1.1

### 中文

- 联机失败时显示具体出错环节和处理建议。
- 建房时大厅和 EasyTier 本地服务会避开游戏端口。
- 加入时若本地 UDP 端口已占用，自动尝试其他端口。
- 大厅握手因网络暂时中断而失败时自动重试。
- 玩家断开连接后，房主端立即更新在线人数。
- 房主关闭房间后，加入者能更快收到断开提示。

### English

- Connection errors now identify the failed step and suggest what to check.
- The lobby and local EasyTier service avoid the host’s game port.
- Guests automatically try another local port if the UDP port is busy.
- Guests retry the lobby handshake after a temporary network interruption.
- The host’s player count updates as soon as a guest disconnects.
- Guests see the disconnect notice sooner when the host closes the room.

## v0.1.0

### 中文

- 通过本地昵称和 `U/` 邀请码创建或加入 Scaffolding 房间。
- 使用随包的 EasyTier 2.6.4 转发游戏端口的 TCP 和 UDP 流量。
- 可设置公共节点、IPv6 和低延迟优先。

### English

- Host or join Scaffolding rooms with a local nickname and a `U/` invite code.
- Forward TCP and UDP traffic for the game port with the bundled EasyTier 2.6.4 runtime.
- Configure the bootstrap node, IPv6 and latency preference.
