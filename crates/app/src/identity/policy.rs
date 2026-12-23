//! [`OtpPolicy`]: the tunable OTP parameters (expiry, attempt cap, resend
//! limits). The server builds this from env (A1d) and injects it; defaults
//! match the slice-A spec.

use chrono::Duration;

/// OTP timing and rate-limit policy for the identity use cases.
#[derive(Debug, Clone, Copy)]
pub struct OtpPolicy {
    /// How long a code is valid.
    pub code_ttl: Duration,
    /// Max failed verify attempts before a challenge locks.
    pub max_attempts: i32,
    /// Minimum time between sends to the same phone.
    pub resend_cooldown: Duration,
    /// Max sends per phone per rolling hour.
    pub resend_cap_per_hour: i64,
}

impl Default for OtpPolicy {
    fn default() -> Self {
        Self {
            code_ttl: Duration::minutes(5),
            max_attempts: 5,
            resend_cooldown: Duration::seconds(60),
            resend_cap_per_hour: 5,
        }
    }
}

/// Session and refresh-token lifetimes for the identity use cases. The server
/// builds this from env (B1d) and injects it; defaults match the slice-B spec.
#[derive(Debug, Clone, Copy)]
pub struct SessionPolicy {
    /// The sliding refresh-token idle window; reset on each rotation.
    pub refresh_ttl: Duration,
    /// The hard absolute cap from login, after which re-auth is forced.
    pub absolute_ttl: Duration,
    /// How long after rotation a replay of the consumed token is treated as a
    /// benign race (two parallel refreshes, or a response lost in transit)
    /// rather than theft. Inside the window the replay gets a fresh token and
    /// the session survives; outside it the whole session is revoked.
    pub reuse_grace: Duration,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            refresh_ttl: Duration::days(30),
            absolute_ttl: Duration::days(90),
            reuse_grace: Duration::seconds(30),
        }
    }
}

/// Admin authentication policy: OTP timing/attempts and password-lockout. The
/// server builds this from env (Adm-d) and injects it; defaults are sensible.
#[derive(Debug, Clone, Copy)]
pub struct AdminAuthPolicy {
    /// How long a second-factor OTP is valid.
    pub code_ttl: Duration,
    /// Max failed OTP verify attempts before the challenge locks.
    pub otp_max_attempts: i32,
    /// Consecutive failed passwords before the admin account locks.
    pub lockout_threshold: i32,
    /// How long the account stays locked after the threshold is hit.
    pub lockout_cooldown: Duration,
}

impl Default for AdminAuthPolicy {
    fn default() -> Self {
        Self {
            code_ttl: Duration::minutes(10),
            otp_max_attempts: 5,
            lockout_threshold: 5,
            lockout_cooldown: Duration::minutes(15),
        }
    }
}

/// Transaction-PIN policy: wrong-guess lockout and the reset window. A six-digit
/// PIN has only a million values, so the lockout is what stops enumeration.
#[derive(Debug, Clone, Copy)]
pub struct PinPolicy {
    /// Consecutive wrong PINs before verification locks.
    pub lockout_threshold: i32,
    /// How long verification stays locked once the threshold is hit.
    pub lockout_cooldown: Duration,
    /// How long a verified reset code lets the user choose a new PIN.
    pub reset_window: Duration,
}

impl Default for PinPolicy {
    fn default() -> Self {
        Self {
            lockout_threshold: 5,
            lockout_cooldown: Duration::minutes(15),
            reset_window: Duration::minutes(5),
        }
    }
}
