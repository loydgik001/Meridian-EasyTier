use crate::{easytier::Tunnel, invite::Invite};
use image::{ImageFormat, ImageReader, Limits, imageops::FilterType};
use multiplayer_sdk::{
    LinkRoute, Result,
    room::{Platform, valid_name},
};
use ring::{
    digest::{self, SHA256},
    rand::{SecureRandom, SystemRandom},
    signature::{self, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use std::{
    env,
    fmt::Write,
    fs,
    io::{self, BufReader, ErrorKind},
    path::{Path, PathBuf},
    rc::Rc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::watch,
};

#[derive(Clone)]
pub struct Player {
    key: Rc<Ed25519KeyPair>,
    id: u64,
    name: String,
    avatar: Option<String>,
}

pub fn avatar(path: &str) -> Result<String> {
    let file = std::fs::File::open(path).map_err(|_| "avatar")?;
    if file.metadata().map_err(|_| "avatar")?.len() > 4 * 1024 * 1024 {
        return Err("avatar");
    }
    let mut source = ImageReader::with_format(BufReader::new(file), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    source.limits(limits);
    let icon = source
        .decode()
        .map_err(|_| "avatar")?
        .resize_to_fill(32, 32, FilterType::Triangle)
        .into_rgba8();
    let mut data = String::with_capacity(8192);
    for byte in icon.as_raw() {
        write!(data, "{byte:02x}").unwrap();
    }
    Ok(data)
}

fn member_id(public: &[u8]) -> u64 {
    let digest = digest::digest(&SHA256, public);
    u64::from_be_bytes(digest.as_ref()[..8].try_into().unwrap())
}

fn signing_key(dir: &Path) -> io::Result<Ed25519KeyPair> {
    fs::create_dir_all(dir)?;
    let path = dir.join("identity.pk8");
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("identity.lock"))?;
    lock.lock()?;
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .map_err(|_| io::Error::other("identity"))?;
            let staged = dir.join("identity.tmp");
            fs::write(&staged, doc.as_ref())?;
            fs::rename(&staged, &path)?;
            doc.as_ref().to_vec()
        }
        Err(error) => return Err(error),
    };
    Ed25519KeyPair::from_pkcs8(&bytes).map_err(|_| ErrorKind::InvalidData.into())
}

impl Platform for Player {
    fn id(&self) -> u64 {
        self.id
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn version(&self) -> Option<&str> {
        Some(env!("CARGO_PKG_VERSION"))
    }
    fn shares_avatars(&self) -> bool {
        true
    }
    fn local_avatar(&self) -> Option<&str> {
        self.avatar.as_deref()
    }
}

fn guest_name(id: u64) -> String {
    format!("meridian-peer-{id:016x}")
}

impl Player {
    pub fn load(name: &str, avatar_path: Option<&str>) -> Result<Self> {
        let name = name.trim();
        if !valid_name(name) {
            return Err("config");
        }
        let dir = PathBuf::from(env::var_os("FLSL_ACCOUNT_DIR").ok_or("identity")?);
        if !dir.is_absolute() {
            return Err("identity");
        }
        let key = signing_key(&dir).map_err(|_| "identity")?;
        let id = member_id(key.public_key().as_ref());
        Ok(Self {
            key: Rc::new(key),
            id,
            name: name.into(),
            avatar: avatar_path.map(avatar).transpose()?,
        })
    }

    pub fn hostname(&self, invite: Invite, port: Option<u16>) -> String {
        match port {
            Some(port) => format!("{}{port}", invite.host_prefix()),
            None => guest_name(self.id),
        }
    }

    // EasyTier terminates the TCP proxy on loopback. Bind the live stream to
    // the key advertised in the peer list, independent of proxy ports or names.
    async fn authenticate(&self, socket: &mut TcpStream, invite: Invite) -> Result<u64> {
        let mut local = [0; 64];
        local[..32].copy_from_slice(self.key.public_key().as_ref());
        SystemRandom::new()
            .fill(&mut local[32..])
            .map_err(|_| "identity")?;
        socket.write_all(&local).await.map_err(|_| "unreachable")?;
        let mut remote = [0; 64];
        socket
            .read_exact(&mut remote)
            .await
            .map_err(|_| "unreachable")?;
        let id = member_id(&remote[..32]);
        if id == self.id || (self.id != invite.host && invite.host != id) {
            return Err("peer_identity");
        }
        let transcript = |signer: &[u8], other: &[u8]| {
            [
                b"Meridian/EasyTier/2".as_slice(),
                invite.code().as_bytes(),
                signer,
                other,
            ]
            .concat()
        };
        let proof = self.key.sign(&transcript(&local, &remote));
        socket
            .write_all(proof.as_ref())
            .await
            .map_err(|_| "unreachable")?;
        let mut reply = [0; 64];
        socket
            .read_exact(&mut reply)
            .await
            .map_err(|_| "unreachable")?;
        let key = UnparsedPublicKey::new(&signature::ED25519, &remote[..32]);
        key.verify(&transcript(&remote, &local), &reply)
            .map_err(|_| "peer_identity")?;
        Ok(id)
    }

    pub async fn identify(
        &self,
        socket: &mut TcpStream,
        tunnel: &Tunnel,
        invite: Invite,
        port: u16,
    ) -> Result<(u64, watch::Receiver<Option<LinkRoute>>)> {
        let id = self.authenticate(socket, invite).await?;
        let name = if id == invite.host {
            format!("{}{port}", invite.host_prefix())
        } else {
            guest_name(id)
        };
        Ok((id, tunnel.identify(&name).await?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn player() -> Player {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap();
        Player {
            id: member_id(key.public_key().as_ref()),
            key: Rc::new(key),
            name: "Player".into(),
            avatar: None,
        }
    }

    #[tokio::test]
    async fn binds_both_directions_to_the_invited_host() {
        let host = player();
        let guest = player();
        let invite = Invite::generate(host.id, false).unwrap();
        let listen = TcpListener::bind((crate::LOCAL, 0)).await.unwrap();
        let mut a = TcpStream::connect(listen.local_addr().unwrap())
            .await
            .unwrap();
        let (mut b, _) = listen.accept().await.unwrap();
        let (x, y) = tokio::join!(
            host.authenticate(&mut a, invite),
            guest.authenticate(&mut b, invite)
        );
        assert_eq!(x, Ok(guest.id));
        assert_eq!(y, Ok(host.id));
        let another = Invite::generate(player().id, false).unwrap();
        let (x, y) = tokio::join!(
            host.authenticate(&mut a, another),
            guest.authenticate(&mut b, another)
        );
        assert_eq!(x, Err("peer_identity"));
        assert_eq!(y, Err("peer_identity"));
    }
}
