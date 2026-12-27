use crate::LOCAL;
use multiplayer_sdk::{Result, peers};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{self, ErrorKind},
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::{Instant, interval, sleep, timeout},
};

const HEARTBEAT: Duration = Duration::from_secs(5);
const EXPIRY: Duration = Duration::from_secs(10);
const PROTOCOLS: &[u8] =
    b"c:ping\0c:protocols\0c:server_port\0c:player_ping\0c:player_profiles_list";
const MAX_BODY: usize = 65536;

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
enum Kind {
    Host,
    Guest,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Player {
    name: String,
    pub machine_id: String,
    vendor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<Kind>,
}

impl Player {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            machine_id: uuid::Uuid::new_v4().to_string(),
            vendor: concat!("Meridian ", env!("CARGO_PKG_VERSION"), ", EasyTier 2.6.4").into(),
            kind: None,
        }
    }

    pub fn valid_name(value: &str) -> bool {
        !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
    }
}

async fn body(socket: &mut TcpStream) -> io::Result<Vec<u8>> {
    let length = socket.read_u32().await? as usize;
    if length > MAX_BODY {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut buf = vec![0; length];
    socket.read_exact(&mut buf).await?;
    Ok(buf)
}

async fn send(socket: &mut TcpStream, header: &[u8], body: &[u8]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(header.len() + 4 + body.len());
    buf.extend_from_slice(header);
    buf.extend_from_slice(&(body.len() as u32).to_be_bytes());
    buf.extend_from_slice(body);
    socket.write_all(&buf).await
}

struct Guest {
    player: Player,
    connection: SocketAddr,
    seen: Instant,
}

pub struct Server {
    game: u16,
    host: Player,
    guests: Vec<Guest>,
}

impl Server {
    fn ping(&mut self, connection: SocketAddr, data: &[u8]) -> Option<Vec<u8>> {
        let mut player: Player = serde_json::from_slice(data).ok()?;
        if !Player::valid_name(&player.name)
            || !Player::valid_name(&player.machine_id)
            || player.vendor.len() > 256
            || player.machine_id == self.host.machine_id
        {
            return None;
        }
        player.kind = Some(Kind::Guest);
        let guest = Guest {
            player,
            connection,
            seen: Instant::now(),
        };
        if let Some(item) = self
            .guests
            .iter_mut()
            .find(|item| item.player.machine_id == guest.player.machine_id)
        {
            *item = guest;
        } else {
            if self.guests.len() >= 63 {
                return None;
            }
            self.guests.push(guest);
            peers(self.guests.len());
        }
        Some(Vec::new())
    }

    fn cleanup(&mut self, now: Instant, closed: Option<SocketAddr>) {
        let old = self.guests.len();
        self.guests.retain(|guest| {
            Some(guest.connection) != closed && now.duration_since(guest.seen) <= EXPIRY
        });
        if old != self.guests.len() {
            peers(self.guests.len());
        }
    }

    fn handle(&mut self, connection: SocketAddr, method: &[u8], data: Vec<u8>) -> Option<Vec<u8>> {
        match method {
            b"c:ping" => Some(data),
            b"c:protocols" => Some(PROTOCOLS.into()),
            b"c:server_port" => Some(self.game.to_be_bytes().into()),
            b"c:player_ping" => self.ping(connection, &data),
            b"c:player_profiles_list" => {
                let players: Vec<_> = std::iter::once(&self.host)
                    .chain(self.guests.iter().map(|guest| &guest.player))
                    .collect();
                serde_json::to_vec(&players)
                    .ok()
                    .filter(|b| b.len() <= MAX_BODY)
            }
            _ => None,
        }
    }

    async fn exchange(
        room: &Mutex<Self>,
        socket: &mut TcpStream,
        connection: SocketAddr,
    ) -> io::Result<()> {
        let length = socket.read_u8().await? as usize;
        if !(1..=128).contains(&length) {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut method = vec![0; length];
        socket.read_exact(&mut method).await?;
        let data = body(socket).await?;
        let response = room.lock().unwrap().handle(connection, &method, data);
        match response {
            Some(reply) => send(socket, &[0], &reply).await,
            None => send(socket, &[32], &[]).await,
        }
    }

    pub async fn serve(listener: TcpListener, mut host: Player, game: u16) -> io::Result<()> {
        host.kind = Some(Kind::Host);
        let room = Arc::new(Mutex::new(Self {
            game,
            host,
            guests: Vec::new(),
        }));
        let mut sessions = JoinSet::new();
        let mut cleanup = interval(HEARTBEAT);
        loop {
            tokio::select! {
                _ = cleanup.tick() => room.lock().unwrap().cleanup(Instant::now(), None),
                _ = sessions.join_next(), if !sessions.is_empty() => {},
                incoming = listener.accept(), if sessions.len() < 128 => {
                    let (mut socket, connection) = incoming?;
                    let room = room.clone();
                    sessions.spawn(async move {
                        while let Ok(Ok(())) = timeout(
                            EXPIRY * 2,
                            Self::exchange(&room, &mut socket, connection),
                        ).await {}
                        room.lock().unwrap().cleanup(Instant::now(), Some(connection));
                    });
                }
            }
        }
    }
}

pub struct Client {
    socket: TcpStream,
    player: Player,
}

impl Client {
    async fn request(&mut self, method: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
        let mut header = vec![method.len() as u8];
        header.extend_from_slice(method);
        send(&mut self.socket, &header, data).await?;
        if self.socket.read_u8().await? != 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        body(&mut self.socket).await
    }

    async fn heartbeat(&mut self) -> io::Result<usize> {
        let data = serde_json::to_vec(&self.player)?;
        if !self.request(b"c:player_ping", &data).await?.is_empty() {
            return Err(ErrorKind::InvalidData.into());
        }
        let reply = self.request(b"c:player_profiles_list", &[]).await?;
        let list: Vec<Player> =
            serde_json::from_slice(&reply).map_err(|_| ErrorKind::InvalidData)?;
        let mut ids = HashSet::new();
        // A Scaffolding server can omit a guest's kind on its first heartbeat.
        if !list.iter().all(|p| ids.insert(&p.machine_id))
            || list.iter().filter(|p| p.kind == Some(Kind::Host)).count() != 1
            || !list
                .iter()
                .any(|p| p.machine_id == self.player.machine_id && p.kind != Some(Kind::Host))
        {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(list.len() - 1)
    }

    async fn handshake(control: u16, player: Player) -> io::Result<(Self, u16, usize)> {
        let socket = TcpStream::connect((LOCAL, control)).await?;
        let mut client = Client { socket, player };
        let count = client.heartbeat().await?;
        let reply = client.request(b"c:server_port", &[]).await?;
        let game = u16::from_be_bytes(reply.try_into().map_err(|_| ErrorKind::InvalidData)?);
        if game == 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok((client, game, count))
    }

    pub async fn connect(control: u16, player: Player) -> Result<(Self, u16, usize)> {
        // EasyTier can accept the local connection before the remote path is ready.
        timeout(EXPIRY, async {
            loop {
                match Self::handshake(control, player.clone()).await {
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::ConnectionRefused
                                | ErrorKind::ConnectionAborted
                                | ErrorKind::ConnectionReset
                                | ErrorKind::BrokenPipe
                                | ErrorKind::UnexpectedEof
                        ) =>
                    {
                        sleep(Duration::from_millis(250)).await
                    }
                    result => return result.map_err(|_| "handshake"),
                }
            }
        })
        .await
        .map_err(|_| "handshake_timeout")?
    }

    pub async fn monitor(&mut self, mut previous: usize) -> Result<()> {
        loop {
            tokio::select! {
                _ = self.socket.read_u8() => return Err("lobby"),
                _ = sleep(HEARTBEAT) => {}
            }
            let count = timeout(EXPIRY, self.heartbeat())
                .await
                .map_err(|_| "lobby")?
                .map_err(|_| "lobby")?;
            if count != previous {
                peers(count);
                previous = count;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loopback_handshake_and_heartbeat() {
        let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(Server::serve(listener, Player::new("房主"), 25565));
        let (mut client, game, count) = Client::connect(port, Player::new("玩家")).await.unwrap();
        assert_eq!((game, count), (25565, 1));
        assert_eq!(client.request(b"c:ping", b"abc").await.unwrap(), b"abc");
        assert_eq!(client.heartbeat().await.unwrap(), 1);
        assert!(client.request(b"c:player_ping", b"{}").await.is_err());
        server.abort();
    }

    #[tokio::test]
    async fn retries_an_interrupted_handshake_and_detects_host_exit_before_next_ping() {
        let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut first, _) = listener.accept().await.unwrap();
            first.read_u8().await.unwrap();
            drop(first);
            Server::serve(listener, Player::new("host"), 25565).await
        });
        let (mut client, game, count) = Client::connect(port, Player::new("guest")).await.unwrap();
        assert_eq!((game, count), (25565, 1));
        server.abort();
        let exit = timeout(Duration::from_secs(2), client.monitor(count)).await;
        assert_eq!(exit.unwrap(), Err("lobby"));
    }

    #[test]
    fn disconnect_only_removes_the_current_connection_and_idle_guests_expire() {
        let mut host = Player::new("host");
        host.kind = Some(Kind::Host);
        let mut server = Server {
            game: 25565,
            host,
            guests: Vec::new(),
        };
        let profile = serde_json::to_vec(&Player::new("guest")).unwrap();
        let first = SocketAddr::from((LOCAL, 1234));
        let second = SocketAddr::from((LOCAL, 1235));
        server.ping(first, &profile).unwrap();
        server.ping(second, &profile).unwrap();
        server.cleanup(Instant::now(), Some(first));
        assert_eq!(server.guests.len(), 1);
        server.cleanup(Instant::now(), Some(second));
        assert!(server.guests.is_empty());
        server.ping(first, &profile).unwrap();
        server.cleanup(Instant::now() + EXPIRY + HEARTBEAT, None);
        assert!(server.guests.is_empty());
        assert_eq!(server.host.name, "host");
    }
}
