use crate::LOCAL;
use multiplayer_sdk::{Result, peers};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, ErrorKind},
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

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
enum Kind {
    Host,
    Guest,
}

#[derive(Deserialize, Serialize)]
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

pub struct Server {
    game: u16,
    players: Vec<(Player, Instant)>,
}

impl Server {
    fn ping(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let mut guest: Player = serde_json::from_slice(data).ok()?;
        if !Player::valid_name(&guest.name)
            || !Player::valid_name(&guest.machine_id)
            || guest.vendor.len() > 256
            || guest.machine_id == self.players[0].0.machine_id
        {
            return None;
        }
        guest.kind = Some(Kind::Guest);
        if let Some(item) = self
            .players
            .iter_mut()
            .find(|(p, _)| p.machine_id == guest.machine_id)
        {
            *item = (guest, Instant::now());
        } else {
            if self.players.len() >= 64 {
                return None;
            }
            self.players.push((guest, Instant::now()));
            peers(self.players.len() - 1);
        }
        Some(Vec::new())
    }

    fn expire(&mut self, now: Instant) {
        let old = self.players.len();
        self.players
            .retain(|(p, seen)| p.kind == Some(Kind::Host) || now.duration_since(*seen) <= EXPIRY);
        if old != self.players.len() {
            peers(self.players.len() - 1);
        }
    }

    fn handle(&mut self, method: &[u8], data: Vec<u8>) -> Option<Vec<u8>> {
        match method {
            b"c:ping" => Some(data),
            b"c:protocols" => Some(PROTOCOLS.into()),
            b"c:server_port" => Some(self.game.to_be_bytes().into()),
            b"c:player_ping" => self.ping(&data),
            b"c:player_profiles_list" => {
                let players: Vec<_> = self.players.iter().map(|(profile, _)| profile).collect();
                serde_json::to_vec(&players)
                    .ok()
                    .filter(|b| b.len() <= MAX_BODY)
            }
            _ => None,
        }
    }

    async fn exchange(room: &Mutex<Self>, socket: &mut TcpStream) -> io::Result<()> {
        let length = socket.read_u8().await? as usize;
        if !(1..=128).contains(&length) {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut method = vec![0; length];
        socket.read_exact(&mut method).await?;
        let data = body(socket).await?;
        let response = room.lock().unwrap().handle(&method, data);
        match response {
            Some(reply) => send(socket, &[0], &reply).await,
            None => send(socket, &[32], &[]).await,
        }
    }

    pub async fn serve(listener: TcpListener, mut host: Player, game: u16) -> io::Result<()> {
        host.kind = Some(Kind::Host);
        let room = Arc::new(Mutex::new(Self {
            game,
            players: vec![(host, Instant::now())],
        }));
        let mut sessions = JoinSet::new();
        let mut cleanup = interval(HEARTBEAT);
        loop {
            tokio::select! {
                _ = cleanup.tick() => room.lock().unwrap().expire(Instant::now()),
                _ = sessions.join_next(), if !sessions.is_empty() => {},
                incoming = listener.accept(), if sessions.len() < 128 => {
                    let (mut socket, _) = incoming?;
                    let room = room.clone();
                    sessions.spawn(async move {
                        while let Ok(Ok(())) = timeout(EXPIRY * 2, Self::exchange(&room, &mut socket)).await {}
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
        let list: Vec<Player> = serde_json::from_slice(&reply)?;
        if !list.iter().any(|p| p.machine_id == self.player.machine_id)
            || !list.iter().any(|p| p.kind == Some(Kind::Host))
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
        timeout(EXPIRY, Self::handshake(control, player))
            .await
            .map_err(|_| "lobby")?
            .map_err(|_| "lobby")
    }

    pub async fn monitor(&mut self, mut previous: usize) -> Result<()> {
        loop {
            sleep(HEARTBEAT).await;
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

    #[test]
    fn guests_expire_without_removing_the_host() {
        let mut host = Player::new("host");
        host.kind = Some(Kind::Host);
        let mut server = Server {
            game: 25565,
            players: vec![(host, Instant::now())],
        };
        let profile = serde_json::to_vec(&Player::new("guest")).unwrap();
        server.ping(&profile).unwrap();
        assert_eq!(server.players.len(), 2);
        server.expire(Instant::now() + EXPIRY + HEARTBEAT);
        assert_eq!(server.players.len(), 1);
        assert_eq!(server.players[0].0.name, "host");
    }
}
