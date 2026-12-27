mod easytier;
mod invite;
mod lobby;

use easytier::{Tunnel, local_listener};
use invite::Invite;
use lobby::{Client, Player, Server};
use multiplayer_sdk::{Request, Result, Role, peers, ready, run};
use std::{net::Ipv4Addr, num::NonZeroU16};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

async fn session(request: Request) -> Result<()> {
    let name = request.value("player")?;
    if request.plugin != "easytier" || !request.ports.is_empty() || !Player::valid_name(name) {
        return Err("config");
    }
    let player = Player::new(name.trim());
    let (invite, server) = match request.role {
        Role::Host => {
            let game = request
                .value("port")?
                .parse::<NonZeroU16>()
                .map_err(|_| "config")?
                .get();
            let (listener, port) = local_listener(Some(game), false)
                .await
                .map_err(|_| "lobby_listen")?;
            (Invite::generate()?, Some((listener, port, game)))
        }
        Role::Join => {
            let code = request.value("invite").map_err(|_| "invite")?;
            (Invite::parse(code)?, None)
        }
    };
    let host = server.as_ref().map(|(_, port, game)| (*port, *game));
    let (tunnel, mut core) = Tunnel::start(&request, &invite, &player.machine_id, host).await?;
    let connected = async {
        let lobby_port = tunnel.discover(host.map(|(port, _)| port)).await?;
        if let Some((listener, _, game)) = server {
            ready(Some(&invite.0), &format!("{LOCAL}:{game}"));
            peers(0);
            Server::serve(listener, player, game)
                .await
                .map_err(|_| "lobby")
        } else {
            let control = tunnel.forward(lobby_port, false).await?;
            let (mut client, game, count) = Client::connect(control, player).await?;
            let local = tunnel.forward(game, true).await?;
            ready(None, &format!("{LOCAL}:{local}"));
            peers(count);
            client.monitor(count).await
        }
    };
    tokio::select! {
        _ = core.wait() => Err("core_exit"),
        result = connected => result,
    }
}

fn main() {
    run(|request, _| session(request));
}
