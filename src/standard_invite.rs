use multiplayer_sdk::Result;

const ALPHABET: &[u8; 34] = b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";

pub struct Invite(pub String);

impl Invite {
    pub fn generate() -> Result<Self> {
        let mut bytes = [0; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
            .map_err(|_| "invite_create")?;
        let value = u128::from_le_bytes(bytes) % 34u128.pow(16);
        Ok(Self::encode(value - value % 7))
    }

    fn encode(mut value: u128) -> Self {
        let mut code = String::from("U/");
        for i in 0..16 {
            if i > 0 && i % 4 == 0 {
                code.push('-');
            }
            code.push(ALPHABET[(value % 34) as usize] as char);
            value /= 34;
        }
        Self(code)
    }

    pub fn parse(code: &str) -> Result<Self> {
        let payload = code.trim().strip_prefix("U/").ok_or("invite")?;
        if payload.len() != 19 {
            return Err("invite");
        }
        // Scaffolding transmits the least significant base-34 digit first.
        let mut value = 0u128;
        for (position, ch) in payload.bytes().enumerate().rev() {
            if matches!(position, 4 | 9 | 14) {
                if ch != b'-' {
                    return Err("invite");
                }
                continue;
            }
            let digit = match ch.to_ascii_uppercase() {
                b'I' => 1,
                b'O' => 0,
                c => ALPHABET.iter().position(|&d| d == c).ok_or("invite")?,
            };
            value = value * 34 + digit as u128;
        }
        if !value.is_multiple_of(7) {
            return Err("invite");
        }
        Ok(Self::encode(value))
    }

    pub fn network_name(&self) -> String {
        format!("scaffolding-mc-{}", &self.0[2..11])
    }

    pub fn secret(&self) -> &str {
        &self.0[12..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn least_significant_digit_first_and_ambiguous_letters() {
        let invite = Invite::parse("U/iIOO-OOOO-0000-0000").unwrap();
        assert_eq!(invite.network_name(), "scaffolding-mc-1100-0000");
        assert_eq!(invite.secret(), "0000-0000");
        assert!(Invite::parse("U/1000-0000-0000-0000").is_err());
        assert!(Invite::parse("U/000-00000-0000-0000").is_err());
        let generated = Invite::generate().unwrap();
        assert!(Invite::parse(&generated.0).unwrap().0 == generated.0);
    }
}
