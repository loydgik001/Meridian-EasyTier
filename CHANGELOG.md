# Meridian-EasyTier 更新日志 / Changelog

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
