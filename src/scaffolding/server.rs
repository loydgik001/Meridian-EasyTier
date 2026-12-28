use super::{
    Avatar, Chat, Entry, Kind, Local, Player, Profile, RoomInfo, RoomSettings, features, link,
    member_id, wire::*,
};
use multiplayer_sdk::{
    Command, Commands, Event, Result, emit,
    latency::Probe,
    ready,
    room::{MAX_PEERS, Roster},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::JoinSet,
    time::{Instant, timeout_at},
};

struct Peer {
    entry: Entry,
    avatar: Option<String>,
    methods: Protocols,
    outgoing: Option<mpsc::Sender<Frame>>,
}

impl Peer {
    fn send(&mut self, method: &str, data: Vec<u8>) {
        if let Some(sender) = &self.outgoing
            && (method == PLAYER_PING || self.methods.has(method))
            && sender.try_send(Frame::new(method, data)).is_err()
        {
            // Never carry on with a missing roster update on a slow connection.
            self.outgoing = None;
        }
    }
}

struct Host {
    local: Local,
    settings: RoomSettings,
    profile: Profile,
    game: u16,
    id: String,
    peers: BTreeMap<String, Peer>,
    roster: Roster,
}

impl Host {
    fn entries(&self) -> Vec<Entry> {
        let host = Entry {
            player: self.local.player(Some(Kind::Host), true),
            chat: true,
            latency: true,
            version: Some(self.profile.version.clone()),
        };
        std::iter::once(host)
            .chain(self.peers.values().map(|p| p.entry.clone()))
            .collect()
    }

    fn players(&self, with_node: bool) -> Vec<u8> {
        let mut players = Vec::new();
        for entry in self.entries() {
            let mut player = entry.player;
            player.easytier_id = with_node.then(|| player.easytier_id.unwrap_or_default());
            players.push(player);
        }
        encode(&players)
    }

    fn publish(&mut self) {
        let entries = self.entries();
        self.roster.publish(
            entries
                .iter()
                .map(|entry| entry.member(&self.local.machine_id))
                .collect(),
        );
        for peer in self.peers.values_mut().filter(|p| p.outgoing.is_some()) {
            let mut visible = entries.clone();
            for entry in &mut visible {
                if !peer.methods.has(PROFILE) {
                    entry.version = None;
                }
                if !peer.methods.has(NODE) {
                    entry.player.easytier_id = None;
                }
            }
            peer.send(CHANNEL, encode(&visible));
        }
        self.routes();
    }

    fn routes(&mut self) {
        let routes = self.local.routes.borrow();
        for (id, peer) in &mut self.peers {
            let route = peer
                .entry
                .player
                .easytier_id
                .as_ref()
                .and_then(|node| routes.get(node))
                .copied();
            link(id.clone(), route);
            peer.send(ROUTES, encode(&route));
        }
    }

    fn heartbeat(&mut self, session: &mut Session, data: &[u8]) -> Result<()> {
        let mut player: Player = decode(data)?;
        if !player.valid() || player.machine_id == self.local.machine_id || player.kind.is_some() {
            return Err("protocol");
        }
        if session.methods.has(NODE) {
            let node = player.easytier_id.as_deref().ok_or("protocol")?;
            if node.is_empty() || node == self.local.easytier_id {
                return Err("protocol");
            }
        } else {
            player.easytier_id = None;
        }
        player.kind = Some(Kind::Guest);
        if let Some(id) = &session.id {
            let peer = self.peers.get_mut(id).unwrap();
            if player.machine_id != peer.entry.player.machine_id {
                return Err("protocol");
            }
            if player == peer.entry.player {
                return Ok(());
            }
            peer.entry.player = player;
        } else {
            let id = member_id(&player.machine_id);
            if self.peers.contains_key(&id) {
                return Err("duplicate");
            }
            if self.peers.len() >= MAX_PEERS {
                return Err("full");
            }
            session.id = Some(id.clone());
            self.peers.insert(
                id,
                Peer {
                    entry: Entry::standard(player),
                    avatar: None,
                    methods: Protocols::default(),
                    outgoing: None,
                },
            );
        }
        self.publish();
        Ok(())
    }

    fn handle(&mut self, session: &mut Session, method: &str, data: &[u8]) -> Result<Vec<u8>> {
        // Server discovery and the game port are independent of registration.
        match method {
            PING if data.len() < 32 => Ok(data.to_vec()),
            PROTOCOLS => {
                session.methods = Protocols::parse(data)?;
                session.enhanced = false;
                session.profile = None;
                session.info = None;
                Ok(Protocols::offer())
            }
            SERVER_PORT if data.is_empty() && self.game == 0 => Err("not_started"),
            SERVER_PORT if data.is_empty() => Ok(self.game.to_be_bytes().to_vec()),
            PLAYER_PING => {
                self.heartbeat(session, data)?;
                Ok(Vec::new())
            }
            PLAYERS if data.is_empty() => Ok(self.players(session.methods.has(NODE))),
            HELLO
                if !session.enhanced
                    && session.methods.supports_channel()
                    && session.id.is_some() =>
            {
                session.methods.negotiate(data)?;
                session.enhanced = session.methods.supports_channel();
                Ok(session.methods.hello())
            }
            _ if !session.enhanced || !session.methods.has(method) => Err("protocol"),
            ROOM_INFO if data.is_empty() => {
                session.info = Some(self.settings.info.clone());
                Ok(encode(&self.settings.info))
            }
            PROFILE => {
                session.profile = Some(Profile::read(data)?);
                Ok(Vec::new())
            }
            CHANNEL if data.is_empty() => Ok(Vec::new()),
            _ => Err("protocol"),
        }
    }

    fn upgrade(&mut self, session: &mut Session) -> mpsc::Receiver<Frame> {
        let id = session.id.as_deref().unwrap();
        let (sender, receiver) = mpsc::channel(64);
        let peer = self.peers.get_mut(id).unwrap();
        peer.outgoing = Some(sender);
        peer.methods = session.methods.clone();
        peer.entry.chat = peer.methods.has(CHAT);
        peer.entry.latency = peer.methods.has(LATENCY);
        if let Some(profile) = session.profile.take() {
            peer.entry.version = Some(profile.version);
            peer.avatar = profile.avatar;
        }
        self.publish();
        // Room settings can change between the snapshot request and channel activation.
        if session.methods.has(ROOM_INFO)
            && session.info.take().as_ref() != Some(&self.settings.info)
        {
            self.peers
                .get_mut(id)
                .unwrap()
                .send(ROOM_INFO, encode(&self.settings.info));
        }
        if session.methods.has(PROFILE) {
            self.avatars(id);
        }
        receiver
    }

    fn avatars(&mut self, newcomer: &str) {
        let mut existing = Vec::new();
        if let Some(rgba) = &self.profile.avatar {
            existing.push(encode(&Avatar {
                id: self.id.clone(),
                rgba: rgba.clone(),
            }));
        }
        for (id, peer) in &self.peers {
            if let Some(rgba) = &peer.avatar {
                existing.push(encode(&Avatar {
                    id: id.clone(),
                    rgba: rgba.clone(),
                }));
            }
        }
        let peer = self.peers.get_mut(newcomer).unwrap();
        for data in existing {
            peer.send(PROFILE, data);
        }
        if let Some(rgba) = peer.avatar.clone() {
            let avatar = Avatar {
                id: newcomer.into(),
                rgba,
            };
            let data = encode(&avatar);
            emit(Event::Avatar {
                id: avatar.id,
                rgba: avatar.rgba,
            });
            for (id, peer) in &mut self.peers {
                if id != newcomer {
                    peer.send(PROFILE, data.clone());
                }
            }
        }
    }

    fn chat(&mut self, id: &str, text: &str) -> Result<()> {
        let event = self.roster.chat(id, text).ok_or("protocol")?;
        let data = encode(&Chat {
            id: id.into(),
            text: text.into(),
        });
        for peer in self.peers.values_mut() {
            peer.send(CHAT, data.clone());
        }
        emit(event);
        Ok(())
    }

    fn probe(&mut self, sender: &str, probe: Probe) {
        if let Some((target, packet)) = self.roster.route_probe(&self.id, sender, probe) {
            self.peers
                .get_mut(&target)
                .unwrap()
                .send(LATENCY, encode(&packet));
        }
    }

    fn control(&mut self, session: &mut Session, frame: Frame) -> Result<()> {
        if frame.method == PLAYER_PING {
            self.heartbeat(session, &frame.data)?;
            let sender = session.id.as_ref().unwrap();
            self.peers
                .get_mut(sender)
                .unwrap()
                .send(PLAYER_PING, Vec::new());
            return Ok(());
        }
        let sender = session.id.as_deref().unwrap();
        if !session.methods.has(&frame.method) {
            return Err("protocol");
        }
        match frame.method.as_str() {
            CHAT => self.chat(
                sender,
                std::str::from_utf8(&frame.data).map_err(|_| "protocol")?,
            ),
            LATENCY => {
                self.probe(sender, decode(&frame.data)?);
                Ok(())
            }
            _ => Err("protocol"),
        }
    }

    fn configure(&mut self, config: &HashMap<String, String>) -> Result<()> {
        if config.is_empty()
            || config
                .keys()
                .any(|key| key != &self.settings.name_field && key != "description")
        {
            return Err("config");
        }
        self.settings.apply(&self.local.name, config)?;
        self.settings.info.publish();
        let data = encode(&self.settings.info);
        for peer in self.peers.values_mut() {
            peer.send(ROOM_INFO, data.clone());
        }
        Ok(())
    }

    fn command(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Chat { text } => self.chat(&self.id.clone(), &text)?,
            Command::Probe { id, token } => {
                if let Some(mut probe) = self.roster.start_probe(id.clone(), token) {
                    probe.peer.clone_from(&self.id);
                    self.peers
                        .get_mut(&id)
                        .unwrap()
                        .send(LATENCY, encode(&probe));
                }
            }
            Command::Ports { ports } => self.local.extras.update(ports),
            Command::Configure { config } => emit(Event::Configured {
                error: self.configure(&config).err().map(String::from),
            }),
            _ => (),
        }
        Ok(())
    }
}

#[derive(Default)]
struct Session {
    id: Option<String>,
    methods: Protocols,
    enhanced: bool,
    profile: Option<Profile>,
    info: Option<RoomInfo>,
}

impl Session {
    async fn serve(&mut self, room: &RefCell<Host>, mut socket: TcpStream) -> Result<()> {
        let _ = socket.set_nodelay(true);
        let opened = Instant::now();
        let mut deadline = opened + EXPIRY * 2;
        loop {
            let frame = timeout_at(deadline, Frame::read(&mut socket))
                .await
                .map_err(|_| "timeout")?
                .map_err(|_| "disconnected")?;
            let response = room.borrow_mut().handle(self, &frame.method, &frame.data);
            if response.is_ok() && frame.method == PLAYER_PING {
                deadline = Instant::now() + EXPIRY;
            } else if response.is_ok() && frame.method == SERVER_PORT && self.id.is_none() {
                // Terracotta can make eight 64 s Minecraft status checks before its first heartbeat.
                deadline = opened + Duration::from_secs(600);
            }
            let upgrade = response.is_ok() && frame.method == CHANNEL;
            timeout_at(deadline, respond(&mut socket, response))
                .await
                .map_err(|_| "timeout")?
                .map_err(|_| "disconnected")?;
            if upgrade {
                break;
            }
        }
        let outgoing = room.borrow_mut().upgrade(self);
        let ports = self
            .methods
            .has(PORTS)
            .then(|| room.borrow().local.extras.connect());
        channel(socket, outgoing, ports, |frame| {
            room.borrow_mut().control(self, frame)
        })
        .await
    }
}

pub async fn host(
    listener: TcpListener,
    game: u16,
    local: Local,
    settings: RoomSettings,
    code: &str,
    mut commands: Commands,
) -> Result<()> {
    let mut routes = local.routes.clone();
    let mut room = Host {
        id: member_id(&local.machine_id),
        profile: Profile::from_local(&local)?,
        local,
        settings,
        game,
        peers: BTreeMap::new(),
        roster: Roster::default(),
    };
    ready(Some(code), "127.0.0.1");
    features(true, true, true);
    room.settings.info.publish();
    room.publish();
    if let Some(rgba) = &room.profile.avatar {
        emit(Event::Avatar {
            id: room.id.clone(),
            rgba: rgba.clone(),
        });
    }
    let room = Rc::new(RefCell::new(room));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            result = routes.changed() => {
                result.map_err(|_| "core_exit")?;
                room.borrow_mut().routes();
            }
            _ = tasks.join_next(), if !tasks.is_empty() => (),
            command = commands.recv() => {
                let Some(command) = command else { return Ok(()) };
                room.borrow_mut().command(command)?;
            }
            incoming = listener.accept(), if tasks.len() < MAX_PEERS * 2 => {
                let (socket, _) = incoming.map_err(|_| "transport")?;
                let room = room.clone();
                tasks.spawn_local(async move {
                    let mut session = Session::default();
                    let _ = session.serve(&room, socket).await;
                    if let Some(id) = session.id {
                        let mut host = room.borrow_mut();
                        host.peers.remove(&id);
                        host.publish();
                    }
                });
            }
        }
    }
}
