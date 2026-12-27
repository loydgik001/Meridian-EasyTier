use crate::{LOCAL, invite::Invite};
use multiplayer_sdk::{Request, Result};
use serde::Deserialize;
use std::{
    env,
    net::{SocketAddr, TcpListener, UdpSocket},
    num::NonZeroU16,
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    time::{sleep, timeout},
};

const HOST: &str = "10.114.51.41";
const PREFIX: &str = "scaffolding-mc-server-";

#[derive(Deserialize)]
struct Peer {
    hostname: String,
    ipv4: String,
    cost: String,
}

#[derive(Deserialize)]
struct Connector {
    status: u8,
}

pub struct Tunnel {
    runtime: PathBuf,
    rpc: String,
    direct_only: bool,
}

fn local_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind((LOCAL, 0))?;
    Ok(listener.local_addr()?.port())
}

fn node_is_local(node: &str) -> Result<bool> {
    let endpoint = node
        .strip_prefix("tcp://")
        .or_else(|| node.strip_prefix("udp://"))
        .ok_or("config")?;
    if let Ok(address) = endpoint.parse::<SocketAddr>() {
        if address.port() == 0 || address.ip().is_unspecified() {
            return Err("config");
        }
        return Ok(address.ip().is_loopback());
    }
    let (host, port) = endpoint.rsplit_once(':').ok_or("config")?;
    port.parse::<NonZeroU16>().map_err(|_| "config")?;
    if host.len() > 253
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err("config");
    }
    Ok(host.eq_ignore_ascii_case("localhost"))
}

impl Tunnel {
    fn command(&self, file: &str) -> Command {
        let mut command = Command::new(self.runtime.join(file));
        // Do not inherit ET_* options, other network instances or log destinations.
        command.env_clear();
        for key in ["SystemRoot", "WINDIR", "TEMP", "TMP"] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
        command
            .current_dir(&self.runtime)
            .creation_flags(0x08000000)
            .args(["--rpc-portal", &self.rpc])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    pub fn start(
        request: &Request,
        invite: &Invite,
        id: &str,
        host: Option<(u16, u16)>,
    ) -> Result<(Self, Child)> {
        let node = request.value("node")?;
        let local = node_is_local(node)?;
        let latency = request.value("latency")?;
        let ipv6 = request.value("ipv6")?;
        if !matches!(latency, "true" | "false") || !matches!(ipv6, "true" | "false") {
            return Err("config");
        }
        let runtime = env::current_exe()
            .map_err(|_| "dependency")?
            .with_file_name("easytier");
        for file in ["easytier-core.exe", "easytier-cli.exe", "Packet.dll"] {
            if !runtime.join(file).is_file() {
                return Err("dependency");
            }
        }
        let rpc = format!("{LOCAL}:{}", local_port().map_err(|_| "tunnel")?);
        let tunnel = Tunnel {
            runtime,
            rpc,
            direct_only: !local,
        };
        let mut command = tunnel.command("easytier-core.exe");
        command
            .env("ET_NETWORK_NAME", invite.network_name())
            .env("ET_NETWORK_SECRET", invite.secret())
            .args([
                "--no-tun",
                "--disable-upnp",
                "--multi-thread",
                "--enable-kcp-proxy",
                "--enable-quic-proxy",
                "--encryption-algorithm",
                "aes-gcm",
                "--compression",
                "zstd",
                "--machine-id",
                id,
                "--private-mode",
                "true",
                "--latency-first",
                latency,
                "-p",
                node,
            ]);
        if ipv6 == "false" {
            command.arg("--disable-ipv6");
        }
        if tunnel.direct_only {
            command.args(["--p2p-only", "-l", "tcp://0.0.0.0:0", "udp://0.0.0.0:0"]);
        } else {
            // A loopback bootstrap is a local relay. Keep discovery on this machine.
            command.args([
                "--bind-device",
                "false",
                "--stun-servers",
                "--stun-servers-v6",
                "--disable-p2p",
                "-l",
                "tcp://127.0.0.1:0",
                "udp://127.0.0.1:0",
            ]);
        }
        if let Some((lobby, game)) = host {
            command.args([
                "-i",
                HOST,
                "--hostname",
                &format!("{PREFIX}{lobby}"),
                "--tcp-whitelist",
                &lobby.to_string(),
                &game.to_string(),
                "--udp-whitelist",
                &game.to_string(),
            ]);
        } else {
            command.args([
                "-d",
                "--hostname",
                id,
                "--tcp-whitelist",
                "0",
                "--udp-whitelist",
                "0",
            ]);
        }
        let child = command.spawn().map_err(|_| "dependency")?;
        Ok((tunnel, child))
    }

    async fn cli(&self, args: &[&str]) -> Result<Vec<u8>> {
        let mut command = self.command("easytier-cli.exe");
        command
            .args(["-o", "json"])
            .args(args)
            .stdout(Stdio::piped());
        let output = timeout(Duration::from_secs(4), command.output())
            .await
            .map_err(|_| "tunnel")?
            .map_err(|_| "dependency")?;
        if !output.status.success() {
            return Err("tunnel");
        }
        Ok(output.stdout)
    }

    pub async fn discover(&self, local_port: Option<u16>) -> Result<u16> {
        loop {
            sleep(Duration::from_millis(500)).await;
            if let Ok(bytes) = self.cli(&["connector"]).await {
                let connections: Vec<Connector> =
                    serde_json::from_slice(&bytes).map_err(|_| "tunnel")?;
                if connections.iter().any(|c| c.status == 0) {
                    break;
                }
            }
        }
        loop {
            let bytes = self.cli(&["peer"]).await?;
            let peers: Vec<Peer> = serde_json::from_slice(&bytes).map_err(|_| "tunnel")?;
            let mut hosts = peers.iter().filter(|p| p.hostname.starts_with(PREFIX));
            if let Some(server) = hosts.next() {
                let port = server.hostname[PREFIX.len()..]
                    .parse::<NonZeroU16>()
                    .map_err(|_| "lobby")?
                    .get();
                if hosts.next().is_some()
                    || server.ipv4 != HOST
                    || (server.cost == "Local") != local_port.is_some()
                    || local_port.is_some_and(|own| own != port)
                {
                    return Err("lobby");
                }
                // Routes can appear before DHCP completes and before a direct path exists.
                let assigned = peers
                    .iter()
                    .any(|p| p.cost == "Local" && !p.ipv4.is_empty());
                if local_port.is_some()
                    || (assigned && (!self.direct_only || server.cost.eq_ignore_ascii_case("p2p")))
                {
                    return Ok(port);
                }
            }
            sleep(Duration::from_millis(500)).await;
        }
    }

    pub async fn forward(&self, target: u16, udp: bool) -> Result<u16> {
        let port = local_port().map_err(|_| "forward")?;
        let bind = format!("{LOCAL}:{port}");
        if udp {
            UdpSocket::bind(&bind).map_err(|_| "forward")?;
        }
        let dest = format!("{HOST}:{target}");
        let protocols: &[&str] = if udp { &["tcp", "udp"] } else { &["tcp"] };
        for protocol in protocols {
            self.cli(&["port-forward", "add", protocol, &bind, &dest])
                .await
                .map_err(|_| "forward")?;
        }
        Ok(port)
    }
}
