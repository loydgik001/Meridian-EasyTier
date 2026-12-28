use crate::LOCAL;
use multiplayer_sdk::{LinkRoute, Request, Result};
use serde::Deserialize;
use std::{
    collections::HashMap,
    env,
    net::{Ipv4Addr, SocketAddr},
    num::NonZeroU16,
    path::PathBuf,
    process::Stdio,
    sync::Mutex,
    time::Duration,
};
use tokio::{
    net::TcpListener,
    process::{Child, Command},
    sync::{Notify, watch},
    time::{sleep, timeout},
};

pub const HOST: &str = "10.118.1.1";
pub const STANDARD_HOST: &str = "scaffolding-mc-server-";
const HOST_MARKER: &str = "mdn-host-";
// Share discovery nodes with Terracotta even when a particular TCP node is offline.
const PUBLIC_NODES: &[&str] = &[
    "tcp://public.easytier.top:11010",
    "tcp://public2.easytier.cn:54321",
    "https://etnode.zkitefly.eu.org/node1",
    "https://etnode.zkitefly.eu.org/node2",
];

#[derive(Deserialize)]
struct Peer {
    id: String,
    hostname: String,
    ipv4: String,
    cost: String,
}

impl Peer {
    fn local(&self) -> bool {
        self.cost.eq_ignore_ascii_case("local")
    }

    fn has_address(&self) -> bool {
        self.ipv4
            .parse::<Ipv4Addr>()
            .is_ok_and(|ip| !ip.is_unspecified())
    }

    fn unique<'a>(peers: &'a [Self], hostname: &str) -> Option<&'a Self> {
        let mut candidates = peers.iter().filter(|peer| peer.hostname == hostname);
        let peer = candidates.next()?;
        if candidates.next().is_some()
            || !peer.has_address()
            || peer.id.is_empty()
            || !peer.id.bytes().all(|b| b.is_ascii_digit())
            || peers
                .iter()
                .filter(|p| p.id == peer.id || p.ipv4 == peer.ipv4)
                .count()
                != 1
        {
            return None;
        }
        Some(peer)
    }

    fn route(&self) -> Option<LinkRoute> {
        let cost = self.cost.to_ascii_lowercase();
        match cost.as_str() {
            "p2p" => Some(LinkRoute::Direct),
            "relay" => Some(LinkRoute::Relay),
            _ => {
                cost.strip_prefix("relay(")?
                    .strip_suffix(')')?
                    .parse::<NonZeroU16>()
                    .ok()?;
                Some(LinkRoute::Relay)
            }
        }
    }
}

struct Tracker {
    hostname: String,
    id: Option<String>,
    route: watch::Sender<Option<LinkRoute>>,
}

impl Tracker {
    fn refresh(&mut self, peers: &[Peer]) -> bool {
        if self.route.is_closed() {
            return false;
        }
        let peer = Peer::unique(peers, &self.hostname)
            .filter(|p| !p.local() && (self.hostname.starts_with(HOST_MARKER) == (p.ipv4 == HOST)));
        let Some(id) = &self.id else {
            let Some(peer) = peer else { return false };
            self.id = Some(peer.id.clone());
            // The first notification confirms identity even when cost is unknown.
            self.route.send_replace(peer.route());
            return true;
        };
        let route = peer.filter(|p| p.id == *id).and_then(Peer::route);
        self.route.send_if_modified(|current| {
            if *current == route {
                return false;
            }
            *current = route;
            true
        });
        true
    }
}

#[derive(Deserialize)]
struct Connector {
    status: u8,
}

enum Discovery {
    Waiting(&'static str),
    Ready(u16),
}

pub struct Network {
    pub name: String,
    pub secret: String,
    pub host_prefix: String,
    pub hostname: String,
    pub control: Option<u16>,
    pub game: Option<u16>,
}

pub struct Server {
    pub address: Ipv4Addr,
    pub port: u16,
    pub host_id: String,
    pub local_id: String,
}

pub struct Tunnel {
    runtime: PathBuf,
    rpc: String,
    host_prefix: String,
    direct_only: bool,
    pending: Mutex<Vec<Tracker>>,
    refresh: Notify,
}

async fn local_bind(udp: bool) -> Result<SocketAddr> {
    if udp {
        return Ok(multiplayer_sdk::forwarding::loopback_sockets().await?.2);
    }
    let tcp = TcpListener::bind((LOCAL, 0)).await.map_err(|_| "bind")?;
    tcp.local_addr().map_err(|_| "bind")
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

    pub async fn start(request: &Request, network: Network) -> Result<(Self, Child)> {
        let node = request
            .config
            .get("node")
            .map(String::as_str)
            .unwrap_or("")
            .trim();
        let local = !node.is_empty() && node_is_local(node)?;
        let direct_only = match request.config.get("route").map(String::as_str) {
            None | Some("auto") => false,
            Some("direct") => true,
            _ => return Err("config"),
        };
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
        let tunnel = Tunnel {
            runtime,
            rpc: local_bind(false).await.map_err(|_| "rpc_bind")?.to_string(),
            host_prefix: network.host_prefix,
            direct_only,
            pending: Mutex::default(),
            refresh: Notify::new(),
        };
        let machine_id = uuid::Uuid::new_v4();
        let mut command = tunnel.command("easytier-core.exe");
        command
            .env("ET_NETWORK_NAME", network.name)
            .env("ET_NETWORK_SECRET", network.secret)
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
                &machine_id.to_string(),
                "--hostname",
                &network.hostname,
                "--private-mode",
                "true",
                "--latency-first",
                latency,
                "-p",
            ]);
        if node.is_empty() {
            command.args(PUBLIC_NODES);
        } else {
            command.arg(node);
        }
        if ipv6 == "false" {
            command.arg("--disable-ipv6");
        }
        if local {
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
        } else {
            if direct_only {
                command.arg("--p2p-only");
            }
            command.args(["-l", "tcp://0.0.0.0:0", "udp://0.0.0.0:0"]);
        }
        if let Some(port) = network.control {
            command.args(["-i", HOST, "--tcp-whitelist", &port.to_string()]);
            if let Some(game) = network.game {
                command.arg(game.to_string()).args(["--udp-whitelist", "0"]);
            } else {
                command.args(["--udp-whitelist", &port.to_string()]);
            }
        } else {
            // Simultaneous DHCP requests can all advertise the same address before
            // the first peer update. These addresses live only inside --no-tun.
            let bytes = machine_id.as_bytes();
            let address = Ipv4Addr::new(10, bytes[0], bytes[1], 2 + bytes[2] % 253);
            command.args([
                "-i",
                &address.to_string(),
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
        let standard = self.host_prefix == STANDARD_HOST;
        let marker = if standard { STANDARD_HOST } else { HOST_MARKER };
        let mut hosts = peers.iter().filter(|p| p.hostname.starts_with(marker));
        let Some(server) = hosts.next() else {
            return Ok(Discovery::Waiting(if local_port.is_some() {
                "host_register"
            } else {
                "host_timeout"
            }));
        };
        let port = server
            .hostname
            .strip_prefix(&self.host_prefix)
            .ok_or("host_conflict")?
            .parse::<NonZeroU16>()
            .map_err(|_| "host_conflict")?
            .get();
        if hosts.next().is_some()
            || server.hostname != format!("{}{port}", self.host_prefix)
            || (!standard && server.ipv4 != HOST)
            || (standard && port <= 1024)
            || server.local() != local_port.is_some()
            || Peer::unique(peers, &server.hostname).is_none()
            || local_port.is_some_and(|own| own != port)
        {
            return Err("host_conflict");
        }
        // Routes can appear before DHCP completes and before a direct path exists.
        if local_port.is_none() {
            if !peers.iter().any(|p| p.local() && p.has_address()) {
                return Ok(Discovery::Waiting("address_timeout"));
            }
            if self.direct_only && server.route() != Some(LinkRoute::Direct) {
                return Ok(Discovery::Waiting("p2p_timeout"));
            }
        }
        Ok(Discovery::Ready(port))
    }

    async fn peers(&self) -> Result<Vec<Peer>> {
        let bytes = self.cli(&["peer"], "peer_query").await?;
        serde_json::from_slice(&bytes).map_err(|_| "rpc_response")
    }

    pub async fn discover(&self, local_port: Option<u16>) -> Result<Server> {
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
                let peers = self.peers().await?;
                match self.check_peers(&peers, local_port)? {
                    Discovery::Ready(port) => {
                        let host = peers
                            .iter()
                            .find(|p| p.hostname.starts_with(&self.host_prefix))
                            .unwrap();
                        let local = peers.iter().find(|p| p.local()).ok_or("peer_query")?;
                        return Ok(Server {
                            address: host.ipv4.parse().map_err(|_| "rpc_response")?,
                            port,
                            host_id: host.id.clone(),
                            local_id: local.id.clone(),
                        });
                    }
                    Discovery::Waiting(reason) => waiting = reason,
                }
                sleep(Duration::from_millis(500)).await;
            }
        };
        let result = timeout(Duration::from_secs(45), discovery).await;
        result.map_err(|_| waiting)?
    }

    pub async fn identify(&self, hostname: &str) -> Result<watch::Receiver<Option<LinkRoute>>> {
        let (route, mut receiver) = watch::channel(None);
        self.pending.lock().unwrap().push(Tracker {
            hostname: hostname.into(),
            id: None,
            route,
        });
        self.refresh.notify_one();
        receiver.changed().await.map_err(|_| "peer_identity")?;
        if self.direct_only && *receiver.borrow() != Some(LinkRoute::Direct) {
            return Err("p2p_timeout");
        }
        Ok(receiver)
    }

    pub async fn monitor(&self) -> Result<()> {
        let mut trackers = Vec::new();
        loop {
            tokio::select! {
                _ = self.refresh.notified() => {}
                _ = sleep(Duration::from_secs(5)), if !trackers.is_empty() => {}
            }
            trackers.append(&mut self.pending.lock().unwrap());
            trackers.retain(|tracker| !tracker.route.is_closed());
            if trackers.is_empty() {
                continue;
            }
            // Every signed connection shares one poll. A failed poll clears stale routes.
            let peers = self.peers().await.unwrap_or_default();
            trackers.retain_mut(|tracker| tracker.refresh(&peers));
        }
    }

    pub async fn routes(&self, tx: watch::Sender<HashMap<String, LinkRoute>>) -> Result<()> {
        loop {
            let mut routes = HashMap::new();
            for peer in self.peers().await.unwrap_or_default() {
                if let Some(route) = peer.route() {
                    routes.insert(peer.id, route);
                }
            }
            tx.send_if_modified(|current| {
                if *current == routes {
                    return false;
                }
                *current = routes;
                true
            });
            sleep(Duration::from_secs(5)).await;
        }
    }

    pub async fn forward(&self, host: Ipv4Addr, target: u16, udp: bool) -> Result<SocketAddr> {
        let addr = local_bind(udp).await.map_err(|_| "forward")?;
        let bind = addr.to_string();
        let dest = format!("{host}:{target}");
        for protocol in std::iter::once("tcp").chain(udp.then_some("udp")) {
            self.cli(&["port-forward", "add", protocol, &bind, &dest], "forward")
                .await?;
        }
        Ok(addr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST_PREFIX: &str = "mdn-host-0011223344556677-";
    const GUEST: &str = "meridian-peer-0011223344556678";

    fn tunnel() -> Tunnel {
        Tunnel {
            runtime: PathBuf::new(),
            rpc: String::new(),
            direct_only: false,
            host_prefix: HOST_PREFIX.into(),
            pending: Mutex::default(),
            refresh: Notify::new(),
        }
    }

    fn guest() -> Peer {
        Peer {
            id: "1234".into(),
            hostname: GUEST.into(),
            ipv4: "10.118.1.2".into(),
            cost: "p2p".into(),
        }
    }

    fn host() -> Peer {
        Peer {
            id: "1235".into(),
            hostname: format!("{HOST_PREFIX}2345"),
            ipv4: HOST.into(),
            cost: "relay(2)".into(),
        }
    }

    #[test]
    fn discovery_checks_the_invited_host_and_dhcp_before_applying_route_policy() {
        let mut tunnel = tunnel();
        let mut peers = vec![guest()];
        peers[0].cost = "Local".into();
        peers[0].ipv4.clear();
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Waiting("host_timeout"))
        ));
        peers.push(host());
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Waiting("address_timeout"))
        ));
        peers[0].ipv4 = "10.118.1.2".into();
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Ready(2345))
        ));
        tunnel.direct_only = true;
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Waiting("p2p_timeout"))
        ));
        peers[1].cost = "P2P".into();
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Ok(Discovery::Ready(2345))
        ));
        peers[1].hostname = "mdn-host-abcdef0123456789-2345".into();
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Err("host_conflict")
        ));
        peers.push(host());
        assert!(matches!(
            tunnel.check_peers(&peers, None),
            Err("host_conflict")
        ));
    }

    #[test]
    fn host_registration_requires_its_own_announcement_on_the_bound_port() {
        let tunnel = tunnel();
        let mut peers = [host()];
        assert!(matches!(
            tunnel.check_peers(&peers, Some(2345)),
            Err("host_conflict")
        ));
        peers[0].cost = "Local".into();
        assert!(matches!(
            tunnel.check_peers(&peers, Some(2345)),
            Ok(Discovery::Ready(2345))
        ));
        assert!(matches!(
            tunnel.check_peers(&peers, Some(2346)),
            Err("host_conflict")
        ));
        peers[0].ipv4 = "10.118.1.3".into();
        assert!(matches!(
            tunnel.check_peers(&peers, Some(2345)),
            Err("host_conflict")
        ));
    }

    #[test]
    fn one_signed_connection_tracks_only_the_initial_peer_id_until_drop() {
        let (route, receiver) = watch::channel(None);
        let mut tracker = Tracker {
            hostname: GUEST.into(),
            id: None,
            route,
        };
        let mut peers = [guest(), host()];
        peers[0].cost = "Local".into();
        assert!(!tracker.refresh(&peers));
        peers[0] = guest();
        peers[0].ipv4.clear();
        assert!(!tracker.refresh(&peers));
        peers[0] = guest();
        peers[1].id = peers[0].id.clone();
        assert!(!tracker.refresh(&peers));
        peers[1] = host();
        peers[1].hostname = GUEST.into();
        assert!(!tracker.refresh(&peers));
        peers[1] = host();
        assert!(tracker.refresh(&peers));
        assert_eq!(*receiver.borrow(), Some(LinkRoute::Direct));
        peers[0].cost = "relay(2)".into();
        assert!(tracker.refresh(&peers));
        assert_eq!(*receiver.borrow(), Some(LinkRoute::Relay));
        assert!(tracker.refresh(&[]));
        assert_eq!(*receiver.borrow(), None);
        assert!(tracker.refresh(&peers));
        assert_eq!(*receiver.borrow(), Some(LinkRoute::Relay));
        peers[0].id = "6789".into();
        assert!(tracker.refresh(&peers));
        assert_eq!(*receiver.borrow(), None);
        drop(receiver);
        assert!(!tracker.refresh(&peers));
    }
}
