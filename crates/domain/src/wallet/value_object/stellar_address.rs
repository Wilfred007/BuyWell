//! [`StellarAddress`]: a Stellar account id — the `G…` public key strkey.

use std::fmt;

use crate::error::DomainError;

/// A Stellar account public key in strkey form: `G` followed by 55 base32
/// characters, 56 in all.
///
/// # What this does and does not check
///
/// The **shape**: length, the `G` version letter, and the base32 alphabet. That
/// is exactly what the `stellar_watcher_cursors.account` CHECK enforces, so a
/// value that parses here can always be stored.
///
/// It does **not** verify the strkey's CRC16 checksum. That needs a decoder, and
/// `domain` takes no encoding dependency for it. The one place an address
/// arrives from outside — Horizon's JSON, in `infra` — decodes it with
/// `stellar-strkey`, which does check; by the time a value is a
/// `StellarAddress` here, it came either from that decoder or from our own
/// configuration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StellarAddress(String);

impl StellarAddress {
    /// Length of a public-key strkey.
    const LEN: usize = 56;

    /// Accept a well-shaped account id.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStellarAddress`] for anything else — including a
    /// lowercase address, a muxed (`M…`) address, or a secret seed (`S…`).
    /// Refusing the last is deliberate: a seed pasted into an address field must
    /// not be accepted, stored, and logged.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let well_shaped = raw.len() == Self::LEN
            && raw.starts_with('G')
            && raw
                .bytes()
                .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b));

        if well_shaped {
            Ok(Self(raw.to_string()))
        } else {
            Err(DomainError::InvalidStellarAddress)
        }
    }

    /// Accept a well-shaped account id **whose checksum is correct**.
    ///
    /// [`parse`](Self::parse) checks shape only. This also decodes the strkey and
    /// verifies its CRC16, which is what catches a mistyped or truncated address that
    /// still *looks* like one. It exists for input a person typed: without it, a typo
    /// passes validation, the withdrawal reserves the user's money, and the address is
    /// found to be wrong only when the network refuses it.
    ///
    /// Done here, with no dependency, because the HTTP layer cannot reach the
    /// `stellar-strkey` crate `infra` uses and an address must be checked at the edge.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStellarAddress`] for a bad shape, a bad checksum, or a key
    /// version that is not an ed25519 account id.
    pub fn parse_verified(raw: &str) -> Result<Self, DomainError> {
        let address = Self::parse(raw)?;

        // 56 base32 characters are exactly 35 bytes: 1 version, 32 key, 2 checksum.
        let bytes = base32_decode(raw).ok_or(DomainError::InvalidStellarAddress)?;
        let (payload, checksum) = bytes.split_at(33);

        // 6 << 3: the version byte for an ed25519 public key, which is what makes the
        // text start with `G`.
        let expected = crc16_xmodem(payload).to_le_bytes();
        if payload[0] == 6 << 3 && checksum == expected {
            Ok(address)
        } else {
            Err(DomainError::InvalidStellarAddress)
        }
    }

    /// The strkey text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// RFC 4648 base32, upper-case, unpadded. `None` for a character outside the alphabet.
fn base32_decode(raw: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len() * 5 / 8);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in raw.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// CRC16-XModem (polynomial 0x1021, initial value 0): Stellar's strkey checksum.
fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

impl fmt::Display for StellarAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";

    #[test]
    fn a_well_shaped_account_id_is_accepted() {
        assert_eq!(StellarAddress::parse(VALID).unwrap().as_str(), VALID);
    }

    #[test]
    fn the_wrong_length_is_refused() {
        assert!(StellarAddress::parse(&VALID[..55]).is_err());
        assert!(StellarAddress::parse(&format!("{VALID}A")).is_err());
        assert!(StellarAddress::parse("").is_err());
    }

    #[test]
    fn only_account_ids_are_accepted_not_seeds_or_muxed_addresses() {
        let seed = format!("S{}", &VALID[1..]);
        let muxed = format!("M{}", &VALID[1..]);
        assert!(StellarAddress::parse(&seed).is_err());
        assert!(StellarAddress::parse(&muxed).is_err());
    }

    #[test]
    fn characters_outside_base32_are_refused() {
        // 0, 1, 8 and 9 are not in the RFC 4648 base32 alphabet; nor is lowercase.
        for bad in ["0", "1", "8", "9", "a"] {
            let candidate = format!("{}{bad}", &VALID[..55]);
            assert!(StellarAddress::parse(&candidate).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_real_address_passes_verification() {
        // Checksum-valid accounts, each confirmed independently by `stellar-strkey` in
        // `infra`'s tests, so this proves the two implementations agree.
        for real in [
            "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7",
            "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H",
            "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN",
            "GAMX62ZD4FWIKMWGVPEDR6WNL2TYTPQMO2ZJEAZUAON7VCZ5G2GWDF7W",
        ] {
            assert!(StellarAddress::parse_verified(real).is_ok(), "{real}");
        }
    }

    #[test]
    fn a_single_mistyped_character_is_caught_wherever_it_falls() {
        // The case the check exists for: still 56 valid base32 characters starting with
        // G, so it passes `parse`, and only the checksum can say it is wrong.
        let real = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
        let mut caught = 0;
        for position in 1..real.len() {
            let mut chars: Vec<char> = real.chars().collect();
            chars[position] = if chars[position] == 'A' { 'B' } else { 'A' };
            let typo: String = chars.into_iter().collect();

            assert!(
                StellarAddress::parse(&typo).is_ok(),
                "shape alone accepts it"
            );
            if StellarAddress::parse_verified(&typo).is_err() {
                caught += 1;
            }
        }
        assert_eq!(
            caught,
            real.len() - 1,
            "every single-character typo must be caught"
        );
    }

    #[test]
    fn a_swap_of_two_adjacent_characters_is_caught() {
        let real = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
        let mut chars: Vec<char> = real.chars().collect();
        chars.swap(10, 11); // 'Y' and '5'
        let swapped: String = chars.into_iter().collect();

        assert!(StellarAddress::parse_verified(&swapped).is_err());
    }

    #[test]
    fn verification_still_refuses_what_parse_refuses() {
        assert!(StellarAddress::parse_verified("").is_err());
        assert!(StellarAddress::parse_verified("not-an-address").is_err());
        assert!(StellarAddress::parse_verified(&"G".repeat(56)).is_err());
    }
}
