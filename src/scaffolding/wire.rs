use crate::extras::Channel;
use multiplayer_sdk::Result;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    io::{self, ErrorKind},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::mpsc,
    time::{Instant, timeout, timeout_at},
};

pub const HEARTBEAT: Duration = Duration::from_secs(5);
pub const EXPIRY: Duration = Duration::from_secs(15);
const MAX_BODY: usize = 65536;
const MAX_PORT_PACKET: usize = 65514;

pub const PING: &str = "c:ping";
pub const PROTOCOLS: &str = "c:protocols";
pub const SERVER_PORT: &str = "c:server_port";
pub const PLAYER_PING: &str = "c:player_ping";
pub const PLAYERS: &str = "c:player_profiles_list";
pub const NODE: &str = "c:player_easytier_id";
pub const HELLO: &str = "meridian:hello";
pub const ROOM_INFO: &str = "meridian:room_info";
pub const PROFILE: &str = "meridian:profile";
pub const CHAT: &str = "meridian:chat";
pub const LATENCY: &str = "meridian:latency";
pub const ROUTES: &str = "meridian:routes";
pub const PORTS: &str = "meridian:ports";
pub const CHANNEL: &str = "meridian:channel";
const METHODS: &[&str] = &[
    PING,
    PROTOCOLS,
    SERVER_PORT,
    PLAYER_PING,
    PLAYERS,
    NODE,
    HELLO,
    ROOM_INFO,
    PROFILE,
    CHAT,
    LATENCY,
    ROUTES,
    PORTS,
    CHANNEL,
];

fn valid_method(method: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    };
    method.len() <= u8::MAX as usize
        && method
            .split_once(':')
            .is_some_and(|(ns, key)| part(ns) && part(key))
}

#[derive(Serialize, Deserialize)]
struct Hello {
    version: u16,
    capabilities: Vec<String>,
}

#[derive(Default, Clone)]
pub struct Protocols(BTreeSet<&'static str>);

impl Protocols {
    pub fn offer() -> Vec<u8> {
        METHODS.join("\0").into_bytes()
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut methods = Self::default();
        if !bytes.is_empty() {
            for name in std::str::from_utf8(bytes)
                .map_err(|_| "protocol")?
                .split('\0')
            {
                if !valid_method(name) {
                    return Err("protocol");
                }
                if let Some(&known) = METHODS.iter().find(|&&method| method == name) {
                    methods.0.insert(known);
                }
            }
        }
        Ok(methods)
    }

    pub fn has(&self, method: &str) -> bool {
        self.0.contains(method)
    }

    pub fn supports_channel(&self) -> bool {
        self.has(HELLO) && self.has(CHANNEL)
    }

    pub fn hello(&self) -> Vec<u8> {
        encode(&Hello {
            version: 1,
            capabilities: self
                .0
                .iter()
                .filter(|name| name.starts_with("meridian:"))
                .map(|name| name.to_string())
                .collect(),
        })
    }

    // A different extension version still leaves all standard methods usable.
    pub fn negotiate(&mut self, data: &[u8]) -> Result<()> {
        let hello: Hello = decode(data)?;
        self.0.retain(|&name| {
            !name.starts_with("meridian:")
                || (hello.version == 1 && hello.capabilities.iter().any(|item| item == name))
        });
        Ok(())
    }
}

pub fn encode(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

pub fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    serde_json::from_slice(data).map_err(|_| "protocol")
}

async fn read_body(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let length = stream.read_u32().await? as usize;
    if length > MAX_BODY {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; length];
    stream.read_exact(&mut data).await?;
    Ok(data)
}

async fn write_packet(
    stream: &mut (impl AsyncWrite + Unpin),
    header: &[u8],
    data: &[u8],
) -> io::Result<()> {
    if data.len() > MAX_BODY {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut packet = Vec::with_capacity(header.len() + 4 + data.len());
    packet.extend_from_slice(header);
    packet.extend_from_slice(&(data.len() as u32).to_be_bytes());
    packet.extend_from_slice(data);
    stream.write_all(&packet).await
}

pub struct Frame {
    pub method: String,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(method: &str, data: Vec<u8>) -> Self {
        Self {
            method: method.into(),
            data,
        }
    }

    pub async fn read(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Self> {
        let len = stream.read_u8().await?;
        let mut name = vec![0; len as usize];
        stream.read_exact(&mut name).await?;
        let method = String::from_utf8(name).map_err(|_| ErrorKind::InvalidData)?;
        if !valid_method(&method) {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(Self {
            method,
            data: read_body(stream).await?,
        })
    }

    pub async fn write(&self, stream: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
        let mut header = vec![self.method.len() as u8];
        header.extend_from_slice(self.method.as_bytes());
        write_packet(stream, &header, &self.data).await
    }
}

pub fn io_error(error: io::Error) -> &'static str {
    match error.kind() {
        ErrorKind::ConnectionRefused
        | ErrorKind::ConnectionAborted
        | ErrorKind::ConnectionReset
        | ErrorKind::BrokenPipe
        | ErrorKind::UnexpectedEof => "disconnected",
        ErrorKind::InvalidData => "protocol",
        _ => "transport",
    }
}

pub async fn request(stream: &mut TcpStream, method: &str, data: Vec<u8>) -> Result<Vec<u8>> {
    Frame::new(method, data)
        .write(stream)
        .await
        .map_err(io_error)?;
    let status = stream.read_u8().await.map_err(io_error)?;
    let data = read_body(stream).await.map_err(io_error)?;
    match (method, status) {
        (_, 0) => Ok(data),
        (SERVER_PORT, 32) => Err("not_started"),
        (PLAYER_PING, 255) if data == b"full" => Err("full"),
        _ => Err("protocol"),
    }
}

pub async fn respond(stream: &mut TcpStream, response: Result<Vec<u8>>) -> io::Result<()> {
    match response {
        Ok(data) => write_packet(stream, &[0], &data).await,
        Err("not_started") => write_packet(stream, &[32], &[]).await,
        Err(code) => write_packet(stream, &[255], code.as_bytes()).await,
    }
}

// After the upgrade, both halves use named request framing. Keep the reader
// alive across writes, including fragmented TCP reads.
pub async fn channel(
    stream: TcpStream,
    mut outgoing: mpsc::Receiver<Frame>,
    mut ports: Option<Channel>,
    mut receive: impl FnMut(Frame) -> Result<()>,
) -> Result<()> {
    let (mut reader, mut writer) = stream.into_split();
    let incoming = ports.as_ref().map(|channel| channel.incoming.clone());
    let read = async {
        let mut deadline = Instant::now() + EXPIRY;
        loop {
            let frame = timeout_at(deadline, Frame::read(&mut reader))
                .await
                .map_err(|_| "timeout")?
                .map_err(io_error)?;
            if frame.method == PORTS {
                if frame.data.len() > MAX_PORT_PACKET {
                    return Err("protocol");
                }
                let sender = incoming.as_ref().ok_or("protocol")?;
                timeout_at(deadline, sender.send(frame.data))
                    .await
                    .map_err(|_| "timeout")?
                    .map_err(|_| "disconnected")?;
            } else {
                if frame.method == PLAYER_PING {
                    deadline = Instant::now() + EXPIRY;
                }
                receive(frame)?;
            }
        }
    };
    let write = async {
        loop {
            let frame = tokio::select! {
                // Deliver the initial roster before any port offers.
                biased;
                frame = outgoing.recv() => frame.ok_or("disconnected")?,
                data = async { ports.as_mut().unwrap().outgoing.recv().await }, if ports.is_some() => {
                    Frame::new(PORTS, data.ok_or("disconnected")?)
                }
            };
            timeout(EXPIRY, frame.write(&mut writer))
                .await
                .map_err(|_| "timeout")?
                .map_err(|_| "disconnected")?;
        }
    };
    tokio::select! {
        result = read => result,
        result = write => result,
    }
}
