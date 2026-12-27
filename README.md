# Meridian-EasyTier

[English](README.en.md)

Windows x64 插件。Rust 实现 Scaffolding 大厅协议，随包附带 [EasyTier 2.6.4](https://github.com/EasyTier/EasyTier/releases/tag/v2.6.4)。每名玩家使用本地昵称，每次联机生成新的会话标识。

## 安装和使用

在 FlSteamLua 的「工具 → 游戏联机 → 联机插件管理」选择「安装插件 → 从 GitHub 安装」，粘贴本仓库地址 `https://github.com/loydgik001/Meridian-EasyTier`，核对插件信息后安装。也可以从 [Releases](https://github.com/loydgik001/Meridian-EasyTier/releases/latest) 下载 Windows x64 ZIP 用于本地安装。将 ZIP 或含 `plugin.toml` 的插件文件夹拖到管理页即可预览安装。

1. 双方选择「EasyTier 联机」，在「插件设置」中填写玩家名和相同的 EasyTier 公共节点，例如 `tcp://public.easytier.top:11010`。可按网络情况调整 IPv6 和低延迟优先选项。
2. 房主启动游戏服务器，点击「创建房间」，输入游戏端口（默认 `25565`）。建房后把 `U/XXXX-XXXX-XXXX-XXXX` 格式的邀请码私下发给其他玩家。
3. 其他玩家点击「加入房间」并填写邀请码，在游戏中连接大厅显示的 `127.0.0.1:端口`。EasyTier 同时转发该端口的 TCP 和 UDP 流量。游戏期间保持联机会话运行。

加入房间时，若大厅握手中断，插件会在 10 秒内自动重试。若本地 UDP 端口已占用，插件会尝试其他端口，请以大厅显示的地址为准。

联机失败时，提示会指出出错环节。若查找房主超时，请确认房间仍在开放且双方使用相同的公共节点。若 P2P 直连超时，请检查双方网络是否允许直连。

## 使用 Meridian 命令行

将 ZIP 解压到 `%LOCALAPPDATA%\Meridian\plugins`，确认 `easytier\plugin.toml` 位于该目录下。运行 `meridian plugins` 检查插件。房主可运行 `meridian host easytier player=Host port=25565`，访客运行 `meridian join easytier player=Guest` 后按提示输入邀请码。

## 构建

在 Windows x64 上安装 Rust MSVC 工具链和 PowerShell 7。将 [Meridian](https://github.com/loydgik001/Meridian) 的 `v0.1.1` 版本与本项目检出到同一父目录。构建时从 `../Meridian/crates/sdk` 引用公共 SDK。插件使用 SDK 的进程协议和会话管理，自行实现大厅、邀请码和端口转发。

在仓库根目录运行 `pwsh -File ./build.ps1`。脚本下载 EasyTier 官方 ZIP 并校验 SHA-256。已有压缩包时可追加 `-EasyTierZip <文件路径>`。构建生成 `dist/easytier/` 和 `dist/Meridian-EasyTier-windows-x64.zip`。

[GitHub Actions](.github/workflows/windows.yml) 在每次分支推送、拉取请求或手动运行时测试并生成 Windows x64 安装包。发布时将清单和 Cargo 包版本更新为相同值，在[更新日志](CHANGELOG.md)顶部写入对应的 `## vX.Y.Z` 条目，再推送同名标签。工作流会校验版本，并把测试通过的 ZIP 和 SHA-256 校验文件发布到 GitHub Releases。

## 许可证

Meridian-EasyTier 采用 [GPL-3.0-only](LICENSE)。EasyTier 2.6.4 采用 [GNU LGPL 第 3 版](LICENSE-EasyTier.txt)。组件来源和随包许可证文件见[第三方声明](THIRD-PARTY.txt)。
