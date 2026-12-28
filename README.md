# Meridian-EasyTier

[English](README.en.md)

Meridian-EasyTier 是 Windows x64 联机插件，随包附带 [EasyTier 2.6.4](https://github.com/EasyTier/EasyTier/releases/tag/v2.6.4)。使用本地昵称即可联机。默认的 Meridian 房间支持端口共享和虚拟局域网。与其他支持 Scaffolding 的 Minecraft 启动器联机时，选择 Scaffolding 兼容房间。

## 安装和使用

在 FlSteamLua 的「工具 → 游戏联机 → 联机插件管理」中，拖入本地构建的 Windows x64 ZIP 或含 `plugin.toml` 的插件文件夹。安装[正式版本](https://github.com/loydgik001/Meridian-EasyTier/releases)时，也可选择「安装 → 从 GitHub 安装」，粘贴 `https://github.com/loydgik001/Meridian-EasyTier`。在预览中核对版本。以下说明适用于 0.2.0。

选择「EasyTier 联机」，点击右上角的头像打开「玩家资料」。保存玩家名后，创建和加入房间会自动使用该昵称。可选用最大 4 MiB、宽高各不超过 2048 像素的 PNG 作为玩家头像。插件将图片裁剪缩放到 32×32 像素，分享给 Meridian 房间成员和支持资料扩展的 Scaffolding 玩家。

在「插件设置 → EasyTier 网络」中，「公共节点」（`node`）留空时，会使用和 Terracotta 相同的一组公共节点。如果之前填过单个公网地址且连接超时，可清空该项。使用自建节点时，所有玩家填写相同的可达地址，例如 `tcp://host:11010`。可按网络情况调整「启用 IPv6」（`ipv6`）和「低延迟优先」（`latency`）。

「连接方式」默认是「自动（允许中继）」（`route=auto`）。选择「仅允许直连」（`route=direct`）时，房主和加入者之间必须能建立 P2P 直连。若查找房主超时，请核对房间状态和公共节点。若直连超时且双方允许中继，可改用自动模式后重新联机。

房主在「创建房间 → 房间协议」选择协议，建房后把邀请码私下发给其他玩家。加入者在「加入房间」中粘贴完整邀请码，应用按前缀自动选择协议和适用的联机模式。

## Meridian 原生房间（默认）

所有玩家使用相同版本的 EasyTier 插件。房主在「插件设置」或「创建房间」中选择「联机模式」。加入设有密码的房间时按提示输入密码。从「联机历史」再次联机时会恢复该次联机的模式。

### 端口共享（默认，`ET2-`）

房主可手动共享多个 TCP 和 UDP 端口、跟踪游戏进程，或先建空房，等游戏启动后点击「配置端口」。加入者在「本机端口」逐项批准，在游戏中连接显示的地址和本地端口。默认地址为 `127.0.0.1`。端口被占用时可更改本地端口，撤销批准后停止监听。默认在本次会话中记住选择。可在「插件设置」中调整绑定地址、自动批准和记忆选项。

### 虚拟局域网（`ETL2-`）

每台电脑需授权 `lan_adapter.exe` 以管理员权限创建临时 Wintun 网卡。游戏可通过广播或组播发现局域网房间，也可直连房间页「游戏地址」显示的房主虚拟地址 `10.214.x.1`。此模式暂停端口共享和跟踪。请与信任的玩家组网。

在「核心设置 → 虚拟局域网 → 虚拟网卡」调整子网、MTU、游戏发现和入站防护。选择虚拟局域网后，也可从「插件设置 → 虚拟网卡」进入。Steam、EasyTier 和 Tailscale 共用这些本机设置，下次使用虚拟局域网时生效。MTU 留空时，EasyTier 使用 1200 字节。

### 房间管理

每间房可容纳 2–17 人（含房主，默认 8 人）。所有成员都可在「房间聊天」中发言。房主在「房间设置」中修改名称、人数上限和密码后立即生效。密码输错次数和计数时段可在「插件设置」中调整，默认每个身份 60 秒内 5 次。

点击成员卡片查看「成员资料」。房主右键点击成员可将其移出或封禁。被移出的成员可重新加入，封禁持续到房主在「封禁名单」中解除封禁或关闭房间。

## Scaffolding 兼容房间（`U/`）

1. 房主先在 Minecraft 中开放局域网或启动服务器，记下正在监听的 TCP 端口。
2. 选择「Scaffolding」，可填写房间名称和简介。在「选择端口」中只选一个游戏 TCP 端口，点击「创建房间」。插件会尝试连接游戏服务。建房后主端口锁定，游戏端口变化时需重新建房。
3. 将 `U/XXXX-XXXX-XXXX-XXXX` 格式的邀请码发给玩家。加入者可以在支持该格式的启动器中输入。使用 FlSteamLua 加入时，在 Minecraft 的「直接连接」中粘贴房间页显示的完整「游戏地址」，其中已包含本机端口。
4. 语音模组等服务需要其他端口时，房主点击「配置额外端口」添加 TCP 或 UDP 端口。支持该扩展的加入者在「额外端口」中批准、改绑或撤销。额外端口仅在本次联机中生效。

房主可在「房间设置」中修改名称与简介。支持房间资料扩展的成员会立即看到更新。跟踪额外端口时会跳过已锁定的主端口。

持有邀请码的玩家可通过 EasyTier 直接连接游戏端口。需要房间密码、移出或封禁成员时，请创建 Meridian 原生房间。

同一房间可同时容纳标准客户端和支持 Meridian 扩展的客户端。插件按连接自动协商功能。

| 功能 | 标准 Scaffolding | 协商相应扩展后 |
| --- | --- | --- |
| 游戏连接、玩家心跳和名单 | 可用 | 可用 |
| 延迟测试 | 加入标准房间后可用本插件测试房主延迟 | 可对支持测速的成员双向测试 |
| 房间资料 | 玩家名和角色 | 可显示房间名、简介、游戏名、插件版本和头像 |
| 房间聊天和额外端口 | — | 仅对支持对应功能的成员开放 |

## 查看成员和测试延迟

成员卡片和资料显示当前链路，包括「P2P 直连」「中继」「经房主转发」或「链路未知」。在「成员资料」中可查看兼容房间成员是否支持聊天。在「房间成员」标题旁点击「测试与所有成员的延迟」，可测试所有支持测速的成员。要单独测试一人，右键点击成员或打开「成员资料」，选择「测试延迟」。每人的测试独立计时，5 秒超时。端到端往返延迟包含加入者之间经房主转发的时间。「传输层 Ping」反映底层连接的延迟。

## 使用 Meridian 命令行

将 ZIP 解压到 `%LOCALAPPDATA%\Meridian\plugins`，确认该目录下有 `easytier\plugin.toml`。运行 `meridian plugins` 检查插件。

- 使用 `meridian player easytier player=Alex` 保存昵称。`host` 或 `join` 命令中的 `player` 仅用于当次联机。
- 房主运行 `meridian host easytier room_protocol=meridian --mode ports player=Host --port tcp:7777 --port udp:27015` 共享两个端口。使用虚拟局域网时改用 `--mode lan` 并省略端口参数。设置或输入原生房间密码时追加 `--password`。
- 创建兼容房间时，先启动游戏服务，再运行 `meridian host easytier room_protocol=scaffolding player=Host --port tcp:25565`，将 `25565` 换成实际监听端口。在房间中用 `ports udp:24454` 共享一个额外端口。
- 加入者运行 `meridian join easytier player=Guest`，按提示输入邀请码。批准端口时用 `bind tcp:7777`，或用 `bind udp:27015 27016` 将 UDP 端口改绑到本地 27016。兼容房间的 `bind` 仅用于额外端口。
- 在房间中用 `ping [ID]` 测试延迟。省略 ID 可测试全员，指定成员 ID 可单独测试。输入 `members` 查看 ID。

## 传输与 SDK

[EasyTier](src/easytier.rs) 以 `--no-tun` 模式传输房间数据。[原生房间](src/main.rs)通过[本地签名密钥](src/identity.rs)将成员身份与 EasyTier 节点主机名绑定。成员 ID 由公钥生成。Meridian SDK 的 `room` 模块负责成员、聊天和入房验证，`forwarding` 负责端口共享，`lan` 负责虚拟地址分配、Wintun 网卡和防火墙。

[兼容房间](src/standard.rs)从 EasyTier 节点列表读取房主地址和控制端口。标准客户端可先用 `c:server_port` 查询游戏端口，再用 `c:player_ping` 发送心跳、`c:player_profiles_list` 查询名单。`c:ping` 用于回声测试。`c:protocols` 交换能力列表，其中 `c:player_easytier_id` 表示支持在玩家资料中携带节点 ID。

双方均支持 `meridian:hello` 和 `meridian:channel` 时，通过 `meridian:hello` 协商版本 1 和共同支持的功能。版本不匹配时继续使用标准协议。协商成功后可通过 `meridian:room_info` 获取房间资料、`meridian:profile` 交换玩家资料，再通过 `meridian:channel` 将当前控制连接升级为双向通道。房间资料变动时，房主向协商了 `meridian:room_info` 的连接发送同格式的完整资料。该通道还按协商结果传输 `meridian:chat`、`meridian:latency`、`meridian:routes` 和 `meridian:ports`。插件使用 SDK 的 `room::Roster` 管理成员、聊天和测速，另用 SDK [转发额外端口](src/extras.rs)。Minecraft 主端口始终通过 EasyTier 转发。详见[协议定义](src/scaffolding/wire.rs)、[房主](src/scaffolding/server.rs)和[加入者](src/scaffolding/client.rs)实现。

## 构建

在 Windows x64 上安装 Rust MSVC 工具链和 PowerShell 7。将 [Meridian](https://github.com/loydgik001/Meridian) 与本项目检出到同一父目录，选用符合 [Cargo.toml](Cargo.toml) 要求的 SDK 版本。构建时从 `../Meridian/crates/sdk` 引用公共 SDK。

在仓库根目录运行 `pwsh -File ./build.ps1`。[构建脚本](build.ps1)下载 EasyTier 官方 ZIP 并校验 SHA-256，同时编译 `lan_adapter.exe` 并打包 Wintun 组件。已有压缩包时可追加 `-EasyTierZip <文件路径>`。构建生成 `dist/easytier/` 和 `dist/Meridian-EasyTier-windows-x64.zip`。

[GitHub Actions](.github/workflows/windows.yml) 在每次分支推送、拉取请求或手动运行时测试并生成 Windows x64 安装包。发布时将清单和 Cargo 包版本更新为相同值，在[更新日志](CHANGELOG.md)顶部写入对应的 `## vX.Y.Z` 条目，再推送同名标签。工作流会校验版本，并把测试通过的 ZIP 和 SHA-256 校验文件发布到 GitHub Releases。

## 许可证

Meridian-EasyTier 采用 [GPL-3.0-only](LICENSE)。EasyTier 2.6.4 采用 [GNU LGPL 第 3 版](LICENSE-EasyTier.txt)。`wintun.dll` 适用 WireGuard LLC 的预编译二进制文件许可证。组件来源和随包许可证文件见[第三方声明](THIRD-PARTY.txt)。
