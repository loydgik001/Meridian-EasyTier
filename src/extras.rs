//! SDK forwarding on the negotiated binary subchannel. The Minecraft port is
//! always handled by EasyTier and never enters this set of endpoints.
use multiplayer_sdk::{
    Backend, Command, Link, Packet, Request, Result, Role,
    forwarding::{self, Guest},
};
use std::{cell::RefCell, rc::Rc};
use tokio::sync::{mpsc, watch};

pub struct Channel {
    pub incoming: mpsc::Sender<Vec<u8>>,
    pub outgoing: Frames,
}

pub struct Frames(mpsc::Receiver<Packet>);
impl Frames {
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        match self.0.recv().await? {
            Packet::Reliable(bytes) | Packet::Datagram(bytes) => Some(bytes),
        }
    }
}

#[derive(Clone)]
pub enum ExtraPorts {
    Host(watch::Sender<Vec<Backend>>),
    Guest(mpsc::Sender<Command>, Rc<RefCell<Option<Guest>>>),
}

impl ExtraPorts {
    pub fn new(request: &mut Request) -> Result<Self> {
        match request.role {
            Role::Host => Ok(Self::Host(watch::channel(Vec::new()).0)),
            Role::Join => {
                let (commands, rx) = mpsc::channel(16);
                request.forwarding = Some(request.forwarding.ok_or("config")?.editable());
                let guest = Guest::new(request, rx)?;
                Ok(Self::Guest(commands, Rc::new(RefCell::new(Some(guest)))))
            }
        }
    }

    pub fn update(&self, ports: Vec<Backend>) {
        if let Self::Host(current) = self {
            current.send_replace(ports);
        }
    }

    pub fn bind(&self, command: Command) -> Result<()> {
        let Self::Guest(commands, _) = self else {
            return Err("protocol");
        };
        commands.try_send(command).map_err(|_| "disconnected")
    }

    pub fn connect(&self) -> Channel {
        let (link, incoming, outgoing) = Link::channel(32);
        match self {
            Self::Host(ports) => {
                tokio::task::spawn_local(forwarding::host(link, ports.subscribe()));
            }
            Self::Guest(_, guest) => {
                let guest = guest
                    .borrow_mut()
                    .take()
                    .expect("one channel per guest session");
                tokio::task::spawn_local(guest.attach(link));
            }
        }
        Channel {
            incoming,
            outgoing: Frames(outgoing),
        }
    }
}
