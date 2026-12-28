mod easytier;
mod extras;
mod identity;
mod invite;
mod scaffolding;
mod standard;
mod standard_invite;

use easytier::Tunnel;
use identity::Player;
use invite::Invite;
use multiplayer_sdk::{
    Commands, Request, Result, Role,
    capabilities::Purpose,
    room::{self, Platform, overlay},
    run,
};
use std::{net::Ipv4Addr, rc::Rc};
use tokio::{net::TcpStream, sync::mpsc};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

async fn session(request: Request, commands: Commands) -> Result<()> {
    if request.plugin != "easytier" {
        return Err("protocol");
    }
    let standard = request.value("room_protocol")? == "scaffolding";
    // Standard rooms load images only after the peer negotiates profiles.
    let avatar = request
        .config
        .get("avatar")
        .filter(|p| !standard && !p.is_empty());
    let player = Player::load(request.value("player")?, avatar.map(String::as_str))?;
    if standard {
        return standard::session(request, player, commands).await;
    }
    let request = &request;
    let (invite, listener) = match request.role {
        Role::Host => (
            Invite::generate(player.id(), request.lan)?,
            Some(overlay::sockets().await?),
        ),
        Role::Join => {
            let field = request.purpose(Purpose::InviteCode).ok_or("invite")?;
            let invite = Invite::parse(request.value(field).map_err(|_| "invite")?, request.lan)?;
            if player.id() == invite.host {
                return Err("self");
            }
            (invite, None)
        }
    };
    let host_port = listener.as_ref().map(|(_, _, address)| address.port());
    let hostname = player.hostname(invite, host_port);
    let (tunnel, mut core) = Tunnel::start(
        request,
        easytier::Network {
            name: invite.network_name(),
            secret: invite.secret(),
            host_prefix: invite.host_prefix(),
            hostname,
            control: host_port,
            game: None,
        },
    )
    .await?;
    let tunnel = Rc::new(tunnel);
    let connected = async {
        let server = tunnel.discover(host_port).await?;
        let port = server.port;
        let network = tunnel.clone();
        let node = player.clone();
        let identify =
            async move |socket: &mut TcpStream| node.identify(socket, &network, invite, port).await;
        if let Some((tcp, udp, _)) = listener {
            let (connections, incoming) = mpsc::channel(room::MAX_PEERS);
            let host = room::run(request, commands, "127.0.0.1", async move |controls| {
                room::host(player, invite.code(), incoming, request, controls).await
            });
            tokio::select! {
                result=overlay::host(tcp,udp,invite.key(),request.lan,connections,identify)=>result,
                result=host=>result,
            }
        } else {
            let local = tunnel.forward(server.address, port, true).await?;
            overlay::join(
                local,
                invite.key(),
                request.lan,
                identify,
                async move |host, connection| {
                    room::run(request, commands, "", async move |controls| {
                        room::join(player, host, invite.code(), connection, request, controls).await
                    })
                    .await
                },
            )
            .await
        }
    };
    tokio::select! {
        _=core.wait()=>Err("core_exit"),
        result=tunnel.monitor()=>result,
        result=connected=>result,
    }
}

fn main() {
    run(session);
}
