use crate::{LOCAL, invite::Invite};
use multiplayer_sdk::{Request, Result};
use serde::Deserialize;
use std::{
    env,
    io::{self, ErrorKind},
    net::{SocketAddr, UdpSocket},
    num::NonZeroU16,
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{
    net::TcpListener,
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

enum Discovery {
    Waiting(&'static str),
    Ready(u16),
}

pub struct Tunnel {
    runtime: PathBuf,
    rpc: String,
    direct_only: bool,
}

pub async fn local_listener(game: Option<u16>, udp: bool) -> io::Result<(TcpListener, u16)> {
    for _ in 0..8 {
        let listener = TcpListener::bind((LOCAL, 0)).await?;
        let port = listener.local_addr()?.port();
        // The game may only listen on UDP or may start after the room opens.
        if game == Some(port) {
            continue;
        }
        if udp && let Err(error) = UdpSocket::bind((LOCAL, port)) {
            if error.kind() == ErrorKind::AddrInUse {
                continue;
            }
            return Err(error);
        }
        return Ok((listener, port));
    }
    Err(ErrorKind::AddrInUse.into())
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

    pub async fn start(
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
        let (_, port) = local_listener(host.map(|(_, game)| game), false)
            .await
            .map_err(|_| "rpc_bind")?;
        let tunnel = Tunnel {
            runtime,
            rpc: format!("{LOCAL}:{port}"),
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
        let child = command.spawn().map_err(|_| "core_start")?;
        Ok((tunnel, child))
    }

    async fn cli(&self, args: &[&str], failure: &'static str) -> Result<Vec<u8>> {
        let mut command = self.command("easytier-cli.exe");
        command
            .args(["-o", "json"])
            .args(args)
            .stdout(Stdio::piped());
        let child = command.spawn().map_err(|_| "cli_start")?;
        let output = timeout(Duration::from_secs(4), child.wait_with_output())
            .await
            .map_err(|_| failure)?
            .map_err(|_| failure)?;
        if !output.status.success() {
            return Err(failure);
        }
        Ok(output.stdout)
    }

    fn check_peers(&self, peers: &[Peer], local_port: Option<u16>) -> Result<Discovery> {
        let mut hosts = peers.iter().filter(|p| p.hostname.starts_with(PREFIX));
        let Some(server) = hosts.next() else {
            return Ok(Discovery::Waiting(if local_port.is_some() {
                "host_register"
            } else {
                "host_timeout"
            }));
        };
        let port = server.hostname[PREFIX.len()..]
            .parse::<NonZeroU16>()
            .map_err(|_| "host_conflict")?
            .get();
        if hosts.next().is_some()
            || server.ipv4 != HOST
            || (server.cost == "Local") != local_port.is_some()
            || local_port.is_some_and(|own| own != port)
        {
            return Err("host_conflict");
        }
        // Routes can appear before DHCP completes and before a direct path exists.
        if local_port.is_none() {
            if !peers
                .iter()
                .any(|p| p.cost == "Local" && !p.ipv4.is_empty())
            {
                return Ok(Discovery::Waiting("address_timeout"));
            }
            if self.direct_only && !server.cost.eq_ignore_ascii_case("p2p") {
                return Ok(Discovery::Waiting("p2p_timeout"));
            }
        }
        Ok(Discovery::Ready(port))
    }

    pub async fn discover(&self, local_port: Option<u16>) -> Result<u16> {
        let mut waiting = "rpc_timeout";
        let discovery = async {
            loop {
                sleep(Duration::from_millis(500)).await;
                let bytes = match self.cli(&["connector"], "rpc_timeout").await {
                    Err("rpc_timeout") => {
                        waiting = "rpc_timeout";
                        continue;
                    }
                    result => result?,
                };
                let connections: Vec<Connector> =
                    serde_json::from_slice(&bytes).map_err(|_| "rpc_response")?;
                if connections.iter().any(|c| c.status == 0) {
                    break;
                }
                waiting = "node_timeout";
            }
            waiting = "peer_query";
            loop {
                let bytes = self.cli(&["peer"], "peer_query").await?;
                let peers: Vec<Peer> =
                    serde_json::from_slice(&bytes).map_err(|_| "rpc_response")?;
                match self.check_peers(&peers, local_port)? {
                    Discovery::Ready(port) => return Ok(port),
                    Discovery::Waiting(reason) => waiting = reason,
                }
                sleep(Duration::from_millis(500)).await;
            }
        };
        let result = timeout(Duration::from_secs(45), discovery).await;
        result.map_err(|_| waiting)?
    }

    pub async fn forward(&self, target: u16, udp: bool) -> Result<u16> {
        let (_, port) = local_listener(None, udp)
            .await
            .map_err(|_| if udp { "forward" } else { "lobby_forward" })?;
        let bind = format!("{LOCAL}:{port}");
        let dest = format!("{HOST}:{target}");
        let tcp_error = if udp { "game_tcp" } else { "lobby_forward" };
        self.cli(&["port-forward", "add", "tcp", &bind, &dest], tcp_error)
            .await?;
        if udp {
            self.cli(&["port-forward", "add", "udp", &bind, &dest], "game_udp")
                .await?;
        }
        Ok(port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_reports_the_next_missing_step_before_forwarding() {
        let tunnel = Tunnel {
            runtime: PathBuf::new(),
            rpc: String::new(),
            direct_only: true,
        };
        let mut peers = vec![Peer {
            hostname: "guest".into(),
            ipv4: String::new(),
            cost: "Local".into(),
        }];
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Waiting("host_timeout"))
        ));
        peers.push(Peer {
            hostname: format!("{PREFIX}1234"),
            ipv4: HOST.into(),
            cost: "Relay".into(),
        });
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Waiting("address_timeout"))
        ));
        peers[0].ipv4 = LOCAL.to_string();
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Waiting("p2p_timeout"))
        ));
        peers[1].cost = "P2P".into();
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Ready(1234))
        ));
    }
}
