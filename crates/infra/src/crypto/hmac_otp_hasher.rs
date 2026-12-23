//! `HmacOtpHasher`: generates codes with a CSPRNG and hashes them with
//! `HMAC-SHA256` under a server-side pepper. The pepper is derived from
//! `JWT_SECRET` (`HMAC-SHA256(JWT_SECRET, "kudicall/otp-pepper/v1")`,
//! domain-separated), so no new secret is introduced. HMAC (not a plain hash)
//! is what protects the tiny 10^6 code space if the database leaks (§ spec).

use hmac::{Hmac, Mac};
use kudicall_common::SecretString;
use kudicall_domain::identity::{OtpCode, OtpCodeHash, OtpHasher};
use rand::Rng;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Domain-separation label so the OTP pepper is a distinct key from the raw JWT
/// signing key even though both derive from `JWT_SECRET`.
const PEPPER_LABEL: &[u8] = b"kudicall/otp-pepper/v1";

/// HMAC-SHA256 OTP hasher with a `JWT_SECRET`-derived pepper.
pub struct HmacOtpHasher {
    pepper: Vec<u8>,
}

impl HmacOtpHasher {
    /// Derive the pepper from `JWT_SECRET` and build the hasher.
    pub fn from_jwt_secret(jwt_secret: &SecretString) -> Self {
        let mut mac = HmacSha256::new_from_slice(jwt_secret.expose_secret().as_bytes())
            .expect("HMAC accepts a key of any length");
        mac.update(PEPPER_LABEL);
        let pepper = mac.finalize().into_bytes().to_vec();
        Self { pepper }
    }

    fn mac(&self) -> HmacSha256 {
        HmacSha256::new_from_slice(&self.pepper).expect("HMAC accepts a key of any length")
    }
}

impl OtpHasher for HmacOtpHasher {
    fn generate(&self) -> OtpCode {
        let n: u32 = rand::rngs::OsRng.gen_range(0..1_000_000);
        let s = format!("{n:06}");
        // SAFETY: {:06} of a value < 1_000_000 is always exactly six ASCII
        // digits, which `OtpCode::parse` accepts by definition.
        OtpCode::parse(&s).expect("a zero-padded value < 1_000_000 is six digits")
    }

    fn hash(&self, code: &OtpCode) -> OtpCodeHash {
        let mut mac = self.mac();
        mac.update(code.as_str().as_bytes());
        OtpCodeHash::new(mac.finalize().into_bytes().to_vec())
    }

    fn verify(&self, code: &OtpCode, hash: &OtpCodeHash) -> bool {
        let mut mac = self.mac();
        mac.update(code.as_str().as_bytes());
        // Constant-time comparison — never `==` on the digest.
        mac.verify_slice(hash.as_bytes()).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::SecretString;
    use kudicall_domain::identity::OtpCode;

    fn hasher() -> HmacOtpHasher {
        HmacOtpHasher::from_jwt_secret(&SecretString::new("a-sufficiently-long-jwt-secret-1234"))
    }

    #[test]
    fn hash_is_deterministic_and_verifies() {
        let h = hasher();
        let code = OtpCode::parse("424242").unwrap();
        let a = h.hash(&code);
        let b = h.hash(&code);
        assert_eq!(a, b); // same key + code → same digest
        assert!(h.verify(&code, &a));
    }

    #[test]
    fn wrong_code_does_not_verify() {
        let h = hasher();
        let stored = h.hash(&OtpCode::parse("424242").unwrap());
        assert!(!h.verify(&OtpCode::parse("000000").unwrap(), &stored));
    }

    #[test]
    fn different_secret_gives_a_different_pepper() {
        let h1 = hasher();
        let h2 =
            HmacOtpHasher::from_jwt_secret(&SecretString::new("a-totally-different-secret-5678"));
        let code = OtpCode::parse("424242").unwrap();
        assert_ne!(h1.hash(&code), h2.hash(&code));
        // a hash from one hasher does not verify under the other
        assert!(!h2.verify(&code, &h1.hash(&code)));
    }

    #[test]
    fn generate_produces_a_valid_six_digit_code() {
        let h = hasher();
        for _ in 0..100 {
            let code = h.generate();
            // OtpCode only exists if it parsed as six digits; re-parse to be sure
            assert!(OtpCode::parse(code.as_str()).is_ok());
            assert_eq!(code.as_str().len(), 6);
        }
    }
}
