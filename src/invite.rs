use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use multiplayer_sdk::Result;
use ring::{
    digest::{self, SHA256},
    rand::{SecureRandom, SystemRandom},
};

#[derive(Clone, Copy)]
pub struct Invite {
    pub host: u64,
    lan: bool,
    ticket: [u8; 16],
}

impl Invite {
    pub fn generate(host: u64, lan: bool) -> Result<Self> {
        let mut ticket = [0; 16];
        SystemRandom::new()
            .fill(&mut ticket)
            .map_err(|_| "invite_create")?;
        Ok(Self { host, lan, ticket })
    }

    pub fn code(self) -> String {
        let mode = if self.lan { "ETL2" } else { "ET2" };
        let bytes = [self.host.to_be_bytes().as_slice(), &self.ticket].concat();
        format!("{mode}-{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn parse(code: &str, lan: bool) -> Result<Self> {
        let (prefix, payload) = code.trim().split_once('-').ok_or("invite")?;
        if !matches!(prefix, "ET2" | "ETL2") || payload.len() != 32 {
            return Err("invite");
        }
        let mut data = [0; 24];
        URL_SAFE_NO_PAD
            .decode_slice(payload, &mut data)
            .map_err(|_| "invite")?;
        if lan != (prefix == "ETL2") {
            return Err("modeMismatch");
        }
        let (host, ticket) = data.split_at(8);
        Ok(Self {
            host: u64::from_be_bytes(host.try_into().unwrap()),
            ticket: ticket.try_into().unwrap(),
            lan,
        })
    }

    pub fn host_prefix(&self) -> String {
        format!("mdn-host-{:016x}-", self.host)
    }

    // Bootstrap nodes see the network name. Keep discovery, network credentials
    // and the local transport handshake in separate domains.
    fn derive(&self, label: &[u8]) -> [u8; 16] {
        let mut context = digest::Context::new(&SHA256);
        context.update(label);
        context.update(self.code().as_bytes());
        context.finish().as_ref()[..16].try_into().unwrap()
    }
    pub fn network_name(&self) -> String {
        format!(
            "meridian-{}",
            URL_SAFE_NO_PAD.encode(self.derive(b"network"))
        )
    }
    pub fn secret(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.derive(b"secret"))
    }
    pub fn key(&self) -> [u8; 16] {
        self.derive(b"overlay")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitations_pin_the_host_and_mode_and_separate_sessions() {
        for lan in [false, true] {
            let invitation = Invite::generate(u64::MAX, lan).unwrap();
            let code = invitation.code();
            let parsed = Invite::parse(&code, lan).unwrap();
            assert_eq!(parsed.host, u64::MAX);
            assert!(invitation.network_name() == parsed.network_name());
            assert!(invitation.secret() == parsed.secret());
            assert!(invitation.key() == parsed.key());
            assert!(Invite::parse(&code, !lan).err() == Some("modeMismatch"));
            assert!(
                invitation.network_name()
                    != Invite::generate(u64::MAX, lan).unwrap().network_name()
            );
            assert!(Invite::parse(&code[1..], lan).is_err());
        }
    }
}
