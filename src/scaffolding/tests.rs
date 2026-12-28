use super::{wire::*, *};
use multiplayer_sdk::{Command, latency::Probe};
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::{LocalSet, spawn_local},
    time::timeout,
};

fn local(node: &str, routes: watch::Receiver<HashMap<String, LinkRoute>>) -> Local {
    Local {
        name: format!("Player {node}"),
        machine_id: format!("machine:{node}"),
        easytier_id: node.into(),
        avatar_path: None,
        routes,
        extras: ExtraPorts::Host(watch::channel(Vec::new()).0),
    }
}

async fn enhanced(address: SocketAddr, node: &str) -> (TcpStream, Vec<u8>) {
    let mut socket = TcpStream::connect(address).await.unwrap();
    let offer = [NODE, HELLO, CHANNEL, LATENCY, CHAT, ROOM_INFO]
        .join("\0")
        .into_bytes();
    let hello = Protocols::parse(&offer).unwrap().hello();
    request(&mut socket, PROTOCOLS, offer).await.unwrap();
    let ping = encode(&json!({
        "machine_id": format!("guest/{node}"), "easytier_id": node, "name": node, "vendor": "Client"
    }));
    request(&mut socket, PLAYER_PING, ping.clone())
        .await
        .unwrap();
    request(&mut socket, HELLO, hello).await.unwrap();
    let info = request(&mut socket, ROOM_INFO, vec![]).await.unwrap();
    assert_eq!(RoomInfo::read(&info).unwrap().name, "Test room");
    (socket, ping)
}

async fn upgrade(socket: &mut TcpStream) -> Vec<Entry> {
    request(socket, CHANNEL, vec![]).await.unwrap();
    let frame = Frame::read(socket).await.unwrap();
    assert_eq!(frame.method, CHANNEL);
    decode(&frame.data).unwrap()
}

async fn room_update(socket: &mut TcpStream) -> RoomInfo {
    let frame = Frame::read(socket).await.unwrap();
    assert_eq!(frame.method, ROOM_INFO);
    RoomInfo::read(&frame.data).unwrap()
}

#[tokio::test]
async fn terracotta_order_and_meridian_controls_share_one_room() {
    LocalSet::new()
        .run_until(async {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let address = listener.local_addr().unwrap();
            let (_routes, routes) = watch::channel(HashMap::new());
            let (commands, input) = mpsc::channel(8);
            let owner = local("1", routes);
            let config = serde_json::from_value(json!({
                "protocol": 1, "plugin": "easytier", "role": "host",
                "purposes": {"room_name": "roomName"},
                "config": {"roomName": "Test room", "description": "Description"}
            }))
            .unwrap();
            let settings =
                RoomSettings::new(&config, &owner.name, Some("Minecraft".into())).unwrap();
            let task = spawn_local(host(listener, 25565, owner, settings, "code", input));
            timeout(Duration::from_secs(4), async {
                let mut plain = TcpStream::connect(address).await.unwrap();
                plain
                    .write_all(b"\x06c:ping\x00\x00\x00\x03abc")
                    .await
                    .unwrap();
                let mut echo = [0; 8];
                plain.read_exact(&mut echo).await.unwrap();
                assert_eq!(&echo, b"\x00\x00\x00\x00\x03abc");
                assert_eq!(
                    request(&mut plain, SERVER_PORT, vec![]).await.unwrap(),
                    25565u16.to_be_bytes()
                );
                assert!(request(&mut plain, CHANNEL, vec![]).await.is_err());
                let ping = encode(
                    &json!({"name":"玩家", "machine_id":"legacy:玩家", "vendor":"Terracotta"}),
                );
                request(&mut plain, PLAYER_PING, ping).await.unwrap();
                let (mut first, heartbeat) = enhanced(address, "2").await;
                let entries = upgrade(&mut first).await;
                assert_eq!(entries.len(), 3);
                let ordinary = entries.iter().find(|e| e.player.name == "玩家").unwrap();
                assert!(!ordinary.chat && !ordinary.latency);
                assert!(
                    entries
                        .iter()
                        .any(|e| e.chat && e.latency && e.player.name == "2")
                );
                let list = request(&mut plain, PLAYERS, vec![]).await.unwrap();
                let list: Vec<Value> = decode(&list).unwrap();
                assert_eq!(list.len(), 3);
                assert!(
                    list.iter()
                        .all(|p| p.get("easytier_id").is_none() && p.get("chat").is_none())
                );

                // A host push can arrive halfway through a guest's outbound frame.
                let mut bytes = Vec::new();
                Frame::new(PLAYER_PING, heartbeat)
                    .write(&mut bytes)
                    .await
                    .unwrap();
                first.write_all(&bytes[..4]).await.unwrap();
                commands
                    .send(Command::Chat {
                        text: "host push".into(),
                    })
                    .await
                    .unwrap();
                let chat = Frame::read(&mut first).await.unwrap();
                assert_eq!(chat.method, CHAT);
                assert_eq!(decode::<Chat>(&chat.data).unwrap().text, "host push");
                first.write_all(&bytes[4..]).await.unwrap();
                assert_eq!(Frame::read(&mut first).await.unwrap().method, PLAYER_PING);

                let (mut second, _) = enhanced(address, "3").await;
                assert_eq!(Frame::read(&mut first).await.unwrap().method, CHANNEL);
                commands
                    .send(Command::Configure {
                        config: HashMap::from([
                            ("roomName".into(), "Rejected".into()),
                            ("description".into(), "x".repeat(1025)),
                        ]),
                    })
                    .await
                    .unwrap();
                commands
                    .send(Command::Configure {
                        config: HashMap::from([("description".into(), "New description".into())]),
                    })
                    .await
                    .unwrap();
                let updated = room_update(&mut first).await;
                assert_eq!(updated.name, "Test room");
                assert_eq!(updated.description, "New description");
                assert_eq!(updated.game.as_deref(), Some("Minecraft"));
                upgrade(&mut second).await;
                assert!(room_update(&mut second).await == updated);
                assert_eq!(Frame::read(&mut first).await.unwrap().method, CHANNEL);
                commands
                    .send(Command::Configure {
                        config: HashMap::from([("roomName".into(), String::new())]),
                    })
                    .await
                    .unwrap();
                let cleared = room_update(&mut second).await;
                assert_eq!(cleared.name, "Player 1");
                assert_eq!(cleared.description, "New description");
                assert!(room_update(&mut first).await == cleared);
                assert_eq!(
                    request(&mut plain, PING, b"ok".to_vec()).await.unwrap(),
                    b"ok"
                );
                let probe = json!({"peer": member_id("guest/2"), "token": 42, "reply": false});
                Frame::new(LATENCY, encode(&probe))
                    .write(&mut second)
                    .await
                    .unwrap();
                loop {
                    let frame = Frame::read(&mut first).await.unwrap();
                    if frame.method == CHANNEL {
                        continue;
                    }
                    assert_eq!(frame.method, LATENCY);
                    assert_eq!(
                        decode::<Probe>(&frame.data).unwrap().peer,
                        member_id("guest/3")
                    );
                    break;
                }
            })
            .await
            .unwrap();
            drop(commands);
            task.await.unwrap().unwrap();
        })
        .await;
}

#[tokio::test]
async fn standard_room_keeps_heartbeats_during_a_stalled_host_probe() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let (_routes, routes) = watch::channel(HashMap::new());
    let (commands, input) = mpsc::channel(8);
    let mut me = local("2", routes);
    me.avatar_path = Some("deleted-image.png".into());
    let client = join(address, "1".into(), me, input, async |port| {
        assert_eq!(port, 25565);
        Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
    });
    let server = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let ping = Frame::read(&mut socket).await.unwrap();
        assert_eq!(ping.method, PLAYER_PING);
        let mut guest: Player = decode(&ping.data).unwrap();
        assert!(guest.easytier_id.is_none());
        guest.kind = Some(Kind::Guest);
        respond(&mut socket, Ok(vec![])).await.unwrap();
        let mut list = vec![
            json!({"name":"Owner", "kind":"HOST", "machine_id":"other", "vendor":"Terracotta"}),
            json!(guest),
        ];
        for index in 0..16 {
            list.push(json!({"name":"Player", "kind":"GUEST", "machine_id":index.to_string(), "vendor":"Terracotta"}));
        }
        for (method, response) in [
            (
                PROTOCOLS,
                b"c:ping\0c:protocols\0c:player_ping\0c:player_profiles_list\0c:server_port"
                    .to_vec(),
            ),
            (SERVER_PORT, 25565u16.to_be_bytes().to_vec()),
            (PLAYERS, encode(&list)),
        ] {
            assert_eq!(Frame::read(&mut socket).await.unwrap().method, method);
            respond(&mut socket, Ok(response)).await.unwrap();
        }
        // Ignore the first echo. The roster connection must keep its normal heartbeat.
        for token in [7u64, 8] {
            commands
                .send(Command::Probe {
                    id: member_id("other"),
                    token,
                })
                .await
                .unwrap();
            let (mut probe, _) = listener.accept().await.unwrap();
            let warmup = Frame::read(&mut probe).await.unwrap();
            assert_eq!(warmup.method, PING);
            assert!(warmup.data.is_empty());
            respond(&mut probe, Ok(Vec::new())).await.unwrap();
            let frame = Frame::read(&mut probe).await.unwrap();
            assert_eq!(frame.method, PING);
            assert_eq!(frame.data, token.to_be_bytes());
            if token == 7 {
                assert_eq!(Frame::read(&mut socket).await.unwrap().method, PLAYER_PING);
                respond(&mut socket, Ok(Vec::new())).await.unwrap();
                assert_eq!(Frame::read(&mut socket).await.unwrap().method, PLAYERS);
                respond(&mut socket, Ok(encode(&list))).await.unwrap();
                assert_eq!(probe.read(&mut [0]).await.unwrap(), 0);
            } else {
                respond(&mut probe, Ok(frame.data)).await.unwrap();
                assert_eq!(probe.read(&mut [0]).await.unwrap(), 0);
            }
        }
    };
    let (result, ()) = timeout(HEARTBEAT + Duration::from_secs(4), async {
        tokio::join!(client, server)
    })
    .await
    .unwrap();
    assert_eq!(result, Err("disconnected"));
}
