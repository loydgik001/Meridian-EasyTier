use super::{
    Avatar, Chat, Entry, Kind, Local, Player, Profile, RoomInfo, features, link, member_id,
    valid_avatar, wire::*,
};
use multiplayer_sdk::{
    Command, Commands, Event, LinkRoute, MAX_MEMBERS, Result, emit, ready,
    room::{Roster, valid_chat},
    valid_version,
};
use std::{collections::HashSet, net::SocketAddr, time::Duration};
use tokio::{
    io::AsyncReadExt,
    net::TcpStream,
    sync::mpsc,
    task::JoinSet,
    time::{Instant, interval_at, sleep, timeout},
};

async fn ping(socket: &mut TcpStream, player: &Player) -> Result<()> {
    let reply = request(socket, PLAYER_PING, encode(player)).await?;
    if !reply.is_empty() {
        return Err("protocol");
    }
    Ok(())
}

async fn connect(server: SocketAddr, player: &Player) -> Result<TcpStream> {
    // EasyTier can accept the loopback socket before the remote route is ready.
    loop {
        let start = async {
            let mut socket = TcpStream::connect(server).await.map_err(io_error)?;
            let _ = socket.set_nodelay(true);
            ping(&mut socket, player).await?;
            Ok(socket)
        };
        match start.await {
            Err("disconnected") => sleep(Duration::from_millis(250)).await,
            result => return result,
        }
    }
}

async fn players(socket: &mut TcpStream) -> Result<Vec<Entry>> {
    let data = request(socket, PLAYERS, Vec::new()).await?;
    let players: Vec<Player> = decode(&data)?;
    Ok(players.into_iter().map(Entry::standard).collect())
}

// A delayed c:ping must not block player heartbeats or leave a partial reply on
// the roster connection. The engine expires the probe if this echo never arrives.
async fn probe_host(server: SocketAddr, id: String, token: u64) {
    let echo = async {
        let mut socket = TcpStream::connect(server).await.ok()?;
        // EasyTier accepts the loopback connection before dialing the host.
        // Complete that dial before starting the round-trip timer.
        if !request(&mut socket, PING, Vec::new())
            .await
            .ok()?
            .is_empty()
        {
            return None;
        }
        let bytes = token.to_be_bytes();
        let start = Instant::now();
        let reply = request(&mut socket, PING, bytes.to_vec()).await.ok()?;
        (reply == bytes).then(|| start.elapsed().as_millis() as u32)
    };
    if let Ok(Some(ms)) = timeout(HEARTBEAT, echo).await {
        emit(Event::Latency { id, token, ms });
    }
}

struct Welcome {
    socket: TcpStream,
    game: u16,
    methods: Protocols,
    info: Option<RoomInfo>,
    entries: Vec<Entry>,
}

async fn handshake(server: SocketAddr, local: &Local) -> Result<Welcome> {
    let mut socket = connect(server, &local.player(None, false)).await?;
    let remote = request(&mut socket, PROTOCOLS, Protocols::offer()).await?;
    let mut methods = Protocols::parse(&remote)?;
    let port = request(&mut socket, SERVER_PORT, Vec::new()).await?;
    let game = u16::from_be_bytes(port.try_into().map_err(|_| "protocol")?);
    if game == 0 {
        return Err("protocol");
    }
    if methods.has(NODE) {
        ping(&mut socket, &local.player(None, true)).await?;
    }
    if methods.supports_channel() {
        let reply = request(&mut socket, HELLO, methods.hello()).await?;
        methods.negotiate(&reply)?;
    }
    if !methods.supports_channel() {
        let entries = players(&mut socket).await?;
        return Ok(Welcome {
            socket,
            game,
            methods,
            info: None,
            entries,
        });
    }
    let info = if methods.has(ROOM_INFO) {
        let bytes = request(&mut socket, ROOM_INFO, Vec::new()).await?;
        Some(RoomInfo::read(&bytes)?)
    } else {
        None
    };
    if methods.has(PROFILE) {
        let data = encode(&Profile::from_local(local)?);
        let reply = request(&mut socket, PROFILE, data).await?;
        if !reply.is_empty() {
            return Err("protocol");
        }
    }
    let reply = request(&mut socket, CHANNEL, Vec::new()).await?;
    if !reply.is_empty() {
        return Err("protocol");
    }
    let first = Frame::read(&mut socket).await.map_err(io_error)?;
    if first.method != CHANNEL {
        return Err("protocol");
    }
    Ok(Welcome {
        socket,
        game,
        methods,
        info,
        entries: decode(&first.data)?,
    })
}

struct Guest {
    local: Local,
    host_node: String,
    host: Option<String>,
    methods: Protocols,
    limit: usize,
    entries: Vec<Entry>,
    roster: Roster,
    observed: Option<LinkRoute>,
}

impl Guest {
    fn replace(&mut self, mut entries: Vec<Entry>) -> Result<()> {
        if entries.len() > self.limit {
            return Err("protocol");
        }
        let mut ids = HashSet::new();
        let mut host = None;
        for entry in &mut entries {
            if !self.methods.has(NODE) {
                entry.player.easytier_id = None;
            }
            if !self.methods.has(PROFILE) {
                entry.version = None;
            }
            let player = &entry.player;
            if !player.valid()
                || !ids.insert(&player.machine_id)
                || entry.version.as_deref().is_some_and(|v| !valid_version(v))
            {
                return Err("protocol");
            }
            let owner = player.kind == Some(Kind::Host);
            if owner {
                if host.is_some()
                    || player.machine_id == self.local.machine_id
                    || player
                        .easytier_id
                        .as_deref()
                        .is_some_and(|id| !id.is_empty() && id != self.host_node)
                {
                    return Err("protocol");
                }
                host = Some(member_id(&player.machine_id));
            }
            if self.methods.supports_channel() {
                entry.chat &= self.methods.has(CHAT);
                entry.latency &= self.methods.has(LATENCY);
            } else {
                entry.latency = owner && self.methods.has(PING);
            }
        }
        if host.is_none()
            || (self.host.is_some() && self.host != host)
            || !ids.contains(&self.local.machine_id)
        {
            return Err("protocol");
        }
        self.host = host;
        self.entries = entries;
        Ok(())
    }

    fn publish(&mut self) {
        self.roster.publish(
            self.entries
                .iter()
                .map(|entry| entry.member(&self.local.machine_id))
                .collect(),
        );
        self.routes();
    }

    fn routes(&self) {
        let routes = self.local.routes.borrow();
        for entry in &self.entries {
            let player = &entry.player;
            if player.machine_id == self.local.machine_id {
                continue;
            }
            let route = if player.kind == Some(Kind::Host) {
                routes.get(&self.host_node).copied().or(self.observed)
            } else if entry.latency || entry.chat {
                Some(LinkRoute::ViaHost)
            } else {
                player
                    .easytier_id
                    .as_ref()
                    .and_then(|id| routes.get(id))
                    .copied()
            };
            link(member_id(&player.machine_id), route);
        }
    }

    async fn standard(
        &mut self,
        server: SocketAddr,
        mut socket: TcpStream,
        mut commands: Commands,
    ) -> Result<()> {
        let mut routes = self.local.routes.clone();
        let mut probes = JoinSet::new();
        let player = self.local.player(None, self.methods.has(NODE));
        let mut heartbeat = interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
        loop {
            tokio::select! {
                _ = socket.read_u8() => return Err("disconnected"),
                _ = probes.join_next(), if !probes.is_empty() => (),
                result = routes.changed() => {
                    result.map_err(|_| "core_exit")?;
                    self.routes();
                }
                _ = heartbeat.tick() => {
                    let entries = timeout(EXPIRY, async {
                        ping(&mut socket, &player).await?;
                        players(&mut socket).await
                    }).await.map_err(|_| "timeout")??;
                    self.replace(entries)?;
                    self.publish();
                }
                command = commands.recv() => {
                    let Some(command) = command else { return Ok(()) };
                    if let Command::Probe { id, token } = command && self.roster.can_probe(&id) {
                        probes.spawn(probe_host(server, id, token));
                    }
                }
            }
        }
    }

    fn control(&mut self, frame: Frame) -> Result<Option<Frame>> {
        if frame.method == PLAYER_PING && frame.data.is_empty() {
            return Ok(None);
        }
        if !self.methods.has(&frame.method) {
            return Err("protocol");
        }
        match frame.method.as_str() {
            CHANNEL => {
                self.replace(decode(&frame.data)?)?;
                self.publish();
            }
            ROOM_INFO => {
                let info = RoomInfo::read(&frame.data)?;
                let limit = usize::from(info.limit);
                if self.entries.len() > limit {
                    return Err("protocol");
                }
                self.limit = limit;
                info.publish();
            }
            CHAT => {
                let chat: Chat = decode(&frame.data)?;
                emit(self.roster.chat(&chat.id, &chat.text).ok_or("protocol")?);
            }
            LATENCY => {
                if let Some(reply) = self.roster.receive_probe(decode(&frame.data)?) {
                    return Ok(Some(Frame::new(LATENCY, encode(&reply))));
                }
            }
            PROFILE => {
                let Avatar { id, rgba } = decode(&frame.data)?;
                if !valid_avatar(&rgba)
                    || !self.entries.iter().any(|entry| {
                        entry.version.is_some() && member_id(&entry.player.machine_id) == id
                    })
                {
                    return Err("protocol");
                }
                emit(Event::Avatar { id, rgba });
            }
            ROUTES => {
                let route = decode(&frame.data)?;
                if route == Some(LinkRoute::ViaHost) {
                    return Err("protocol");
                }
                self.observed = route;
                self.routes();
            }
            _ => return Err("protocol"),
        }
        Ok(None)
    }

    fn command(&mut self, command: Command) -> Result<Option<Frame>> {
        match command {
            Command::Probe { id, token } => {
                if let Some(probe) = self.roster.start_probe(id, token) {
                    return Ok(Some(Frame::new(LATENCY, encode(&probe))));
                }
            }
            Command::Chat { text } if self.methods.has(CHAT) && valid_chat(&text) => {
                return Ok(Some(Frame::new(CHAT, text.into_bytes())));
            }
            Command::Bind { .. } if self.methods.has(PORTS) => self.local.extras.bind(command)?,
            Command::Configure { .. } => emit(Event::Configured {
                error: Some("config".into()),
            }),
            _ => (),
        }
        Ok(None)
    }

    async fn upgraded(&mut self, socket: TcpStream, mut commands: Commands) -> Result<()> {
        let mut routes = self.local.routes.clone();
        let ports = self.methods.has(PORTS).then(|| self.local.extras.connect());
        let player = encode(&self.local.player(None, self.methods.has(NODE)));
        let mut heartbeat = interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
        let (sender, mut inbox) = mpsc::channel(64);
        let (outgoing, receiver) = mpsc::channel(64);
        let stream = channel(socket, receiver, ports, |frame| {
            sender.try_send(frame).map_err(|_| "disconnected")
        });
        let controls = async {
            loop {
                let response = tokio::select! {
                    _ = heartbeat.tick() => Some(Frame::new(PLAYER_PING, player.clone())),
                    result = routes.changed() => {
                        result.map_err(|_| "core_exit")?;
                        self.routes();
                        None
                    }
                    Some(frame) = inbox.recv() => self.control(frame)?,
                    command = commands.recv() => {
                        let Some(command) = command else { return Ok(()) };
                        self.command(command)?
                    }
                };
                if let Some(frame) = response {
                    outgoing.send(frame).await.map_err(|_| "disconnected")?;
                }
            }
        };
        tokio::select! {
            result = stream => result,
            result = controls => result,
        }
    }
}

pub async fn join(
    server: SocketAddr,
    host_id: String,
    local: Local,
    commands: Commands,
    forward: impl AsyncFnOnce(u16) -> Result<SocketAddr>,
) -> Result<()> {
    let Welcome {
        socket,
        game,
        methods,
        info,
        entries,
    } = timeout(EXPIRY, handshake(server, &local))
        .await
        .map_err(|_| "timeout")??;
    let limit = info
        .as_ref()
        .map_or(MAX_MEMBERS, |room| usize::from(room.limit));
    let mut guest = Guest {
        local,
        host_node: host_id,
        host: None,
        methods,
        limit,
        entries: Vec::new(),
        roster: Roster::default(),
        observed: None,
    };
    guest.replace(entries)?;
    let address = forward(game).await?;
    ready(None, &address.to_string());
    let enhanced = guest.methods.supports_channel();
    features(
        enhanced && guest.methods.has(CHAT),
        guest.methods.has(if enhanced { LATENCY } else { PING }),
        enhanced && guest.methods.has(PORTS),
    );
    if let Some(info) = info {
        info.publish();
    }
    guest.publish();
    if enhanced {
        guest.upgraded(socket, commands).await
    } else {
        guest.standard(server, socket, commands).await
    }
}
