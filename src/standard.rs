use crate::{
    LOCAL,
    easytier::{Network, STANDARD_HOST, Tunnel},
    extras::ExtraPorts,
    identity::Player,
    scaffolding::{self, Local, RoomSettings},
    standard_invite::Invite,
};
use multiplayer_sdk::{
    Backend, Commands, Request, Result, Role, Transport,
    capabilities::Purpose,
    room::{Platform, valid_name},
};
use std::{env, net::SocketAddr, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
    time::timeout,
};

struct Service {
    control: TcpListener,
    tcp: Option<TcpListener>,
    target: SocketAddr,
    port: u16,
    settings: RoomSettings,
}

impl Service {
    async fn open(ports: &[Backend], settings: RoomSettings) -> Result<Self> {
        let [primary] = ports else {
            return Err("ports");
        };
        if primary.protocol != Transport::Tcp {
            return Err("ports");
        }
        let target = SocketAddr::new(
            primary.address.parse().map_err(|_| "ports")?,
            primary.port.get(),
        );
        timeout(Duration::from_secs(3), TcpStream::connect(target))
            .await
            .map_err(|_| "game_offline")?
            .map_err(|_| "game_offline")?;
        let port = primary.exposed.get();
        let tcp = if target == SocketAddr::from((LOCAL, port)) {
            None
        } else {
            Some(TcpListener::bind((LOCAL, port)).await.map_err(|_| "bind")?)
        };
        let control = TcpListener::bind((LOCAL, 0)).await.map_err(|_| "bind")?;
        Ok(Self {
            control,
            tcp,
            target,
            port,
            settings,
        })
    }
}

async fn proxy(listener: Option<TcpListener>, target: SocketAddr) -> Result<()> {
    let Some(listener) = listener else {
        return std::future::pending().await;
    };
    let mut sockets = JoinSet::new();
    loop {
        tokio::select! {
            _=sockets.join_next(),if !sockets.is_empty()=>(),
            client=listener.accept(),if sockets.len()<128=>{
                let (mut client,_)=client.map_err(|_|"transport")?;
                sockets.spawn(async move {
                    if let Ok(mut game)=TcpStream::connect(target).await {
                        let _=tokio::io::copy_bidirectional(&mut client,&mut game).await;
                    }
                });
            }
        }
    }
}

pub async fn session(mut request: Request, player: Player, commands: Commands) -> Result<()> {
    let (invite, service) = match request.role {
        Role::Host => {
            let game = env::var("MERIDIAN_GAME_NAME")
                .ok()
                .filter(|name| valid_name(name));
            let settings = RoomSettings::new(&request, player.name(), game)?;
            (
                Invite::generate()?,
                Some(Service::open(&request.ports, settings).await?),
            )
        }
        Role::Join => {
            let field = request.purpose(Purpose::InviteCode).ok_or("invite")?;
            (
                Invite::parse(request.value(field).map_err(|_| "invite")?)?,
                None,
            )
        }
    };
    let control = service
        .as_ref()
        .map(|s| s.control.local_addr().map(|a| a.port()).map_err(|_| "bind"))
        .transpose()?;
    let machine_id = format!("meridian-{:016x}", player.id());
    let hostname = control.map_or_else(
        || machine_id.clone(),
        |port| format!("{STANDARD_HOST}{port}"),
    );
    let network = Network {
        name: invite.network_name(),
        secret: invite.secret().into(),
        hostname,
        host_prefix: STANDARD_HOST.into(),
        control,
        game: service.as_ref().map(|s| s.port),
    };
    let (updates, routes) = watch::channel(Default::default());
    let extras = ExtraPorts::new(&mut request)?;
    let (tunnel, mut core) = Tunnel::start(&request, network).await?;
    let room = async {
        let server = tunnel.discover(control).await?;
        let local = Local {
            name: player.name().into(),
            machine_id,
            easytier_id: server.local_id,
            avatar_path: request
                .config
                .remove("avatar")
                .filter(|path| !path.is_empty()),
            routes,
            extras,
        };
        if let Some(s) = service {
            tokio::select! {
                result=proxy(s.tcp,s.target)=>result,
                result=scaffolding::host(s.control,s.port,local,s.settings,&invite.0,commands)=>result,
            }
        } else {
            let addr = tunnel.forward(server.address, server.port, false).await?;
            scaffolding::join(addr, server.host_id, local, commands, async |port| {
                if port == server.port {
                    return Err("protocol");
                }
                tunnel.forward(server.address, port, false).await
            })
            .await
        }
    };
    tokio::select! {
        _=core.wait()=>Err("core_exit"),
        result=room=>result,
        result=tunnel.routes(updates)=>result,
    }
}
