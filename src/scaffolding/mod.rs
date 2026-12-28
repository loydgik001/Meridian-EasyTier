//! Scaffolding clients can use the five standard requests without negotiation.
//! An agreed Meridian channel upgrades just that connection to named frames.
mod client;
mod server;
mod wire;

#[cfg(test)]
mod tests;

pub use client::join;
pub use server::host;

use crate::{extras::ExtraPorts, identity::avatar};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use multiplayer_sdk::{
    Event, LinkInfo, LinkRoute, Member, Request, Result,
    capabilities::Purpose,
    emit,
    room::{MAX_PEERS, valid_limit, valid_name},
    valid_rgba as valid_avatar, valid_version,
};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::sync::watch;

pub struct Local {
    pub name: String,
    pub machine_id: String,
    pub easytier_id: String,
    pub avatar_path: Option<String>,
    pub routes: watch::Receiver<HashMap<String, LinkRoute>>,
    pub extras: ExtraPorts,
}

impl Local {
    fn player(&self, kind: Option<Kind>, with_node: bool) -> Player {
        Player {
            name: self.name.clone(),
            machine_id: self.machine_id.clone(),
            vendor: concat!("Meridian ", env!("CARGO_PKG_VERSION")).into(),
            kind,
            easytier_id: with_node.then(|| self.easytier_id.clone()),
        }
    }
}

pub struct RoomSettings {
    name_field: String,
    info: RoomInfo,
}

impl RoomSettings {
    pub fn new(request: &Request, host: &str, game: Option<String>) -> Result<Self> {
        let mut settings = Self {
            name_field: request.purpose(Purpose::RoomName).ok_or("config")?.into(),
            info: RoomInfo {
                name: host.into(),
                limit: (MAX_PEERS + 1) as u16,
                description: String::new(),
                game,
            },
        };
        settings.apply(host, &request.config)?;
        Ok(settings)
    }

    fn apply(&mut self, host: &str, config: &HashMap<String, String>) -> Result<()> {
        let mut next = self.info.clone();
        if let Some(value) = config.get(&self.name_field) {
            let name = value.trim();
            next.name = if name.is_empty() { host } else { name }.into();
        }
        if let Some(description) = config.get("description") {
            next.description.clone_from(description);
        }
        if !next.valid() {
            return Err("room_info");
        }
        self.info = next;
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RoomInfo {
    name: String,
    limit: u16,
    description: String,
    game: Option<String>,
}

impl RoomInfo {
    fn read(data: &[u8]) -> Result<Self> {
        let info: Self = wire::decode(data)?;
        if !info.valid() {
            return Err("protocol");
        }
        Ok(info)
    }

    fn valid(&self) -> bool {
        valid_name(&self.name)
            && valid_limit(self.limit)
            && self.description.len() <= 1024
            && !self.description.chars().any(char::is_control)
            && self.game.as_deref().is_none_or(valid_name)
    }

    fn publish(&self) {
        emit(Event::Room {
            name: self.name.clone(),
            limit: self.limit,
        });
        emit(Event::Details {
            description: self.description.clone(),
            game: self.game.clone(),
        });
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
enum Kind {
    Host,
    Guest,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Player {
    name: String,
    machine_id: String,
    vendor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    easytier_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<Kind>,
}

// Scaffolding machine IDs are opaque strings; the SDK accepts short ASCII IDs.
fn member_id(machine_id: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, machine_id.as_bytes()))
}

impl Player {
    fn valid(&self) -> bool {
        valid_name(&self.name)
            && valid_name(&self.machine_id)
            && self.vendor.len() <= 256
            && !self.vendor.chars().any(char::is_control)
            && self
                .easytier_id
                .as_deref()
                .is_none_or(|id| id.len() <= 64 && id.bytes().all(|c| c.is_ascii_digit()))
    }
}

// Membership changes travel separately from the large avatar payloads.
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Entry {
    #[serde(flatten)]
    player: Player,
    chat: bool,
    latency: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
}

impl Entry {
    fn standard(player: Player) -> Self {
        Self {
            player,
            chat: false,
            latency: false,
            version: None,
        }
    }

    fn member(&self, me: &str) -> Member {
        let is_self = self.player.machine_id == me;
        Member {
            id: member_id(&self.player.machine_id),
            name: self.player.name.clone(),
            host: self.player.kind == Some(Kind::Host),
            is_self,
            can_probe: self.latency && !is_self,
            can_chat: Some(self.chat),
            version: self.version.clone(),
            ..Default::default()
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Profile {
    version: String,
    avatar: Option<String>,
}

impl Profile {
    fn from_local(local: &Local) -> Result<Self> {
        Ok(Self {
            version: env!("CARGO_PKG_VERSION").into(),
            avatar: local.avatar_path.as_deref().map(avatar).transpose()?,
        })
    }

    fn read(data: &[u8]) -> Result<Self> {
        let profile: Self = wire::decode(data)?;
        if !valid_version(&profile.version)
            || profile
                .avatar
                .as_deref()
                .is_some_and(|value| !valid_avatar(value))
        {
            return Err("protocol");
        }
        Ok(profile)
    }
}

#[derive(Serialize, Deserialize)]
struct Avatar {
    id: String,
    rgba: String,
}

#[derive(Serialize, Deserialize)]
struct Chat {
    id: String,
    text: String,
}

fn features(chat: bool, latency: bool, extra_ports: bool) {
    emit(Event::Features {
        extra_ports,
        chat,
        latency,
        moderation: false,
    });
}

fn link(id: String, route: Option<LinkRoute>) {
    emit(Event::Link(LinkInfo {
        id,
        route,
        ..Default::default()
    }));
}
