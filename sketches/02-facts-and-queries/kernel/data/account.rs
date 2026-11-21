//! Account data: the email address and what registration takes (R-ACC-1, R-ACC-2).

use alloc::string::String;
use hk::{Instant, Key, Value, Witness, rule};
use serde::{Serialize, Serializer};

use super::keys::User;

/// A normalized email address (R-ACC-2). Also the name of its owner entity
/// (`machines/email_owner.rs`): two addresses are one name when they serialize the
/// same, so the normalization here is what makes `Anna@Example.com ` and
/// `anna@example.com` one address.
#[derive(Clone)]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct Email(String);
impl Value for Email {}

pub enum EmailError {
    /// No `@`, or nothing before or after it.
    Malformed,
}

impl Email {
    // review: construction
    #[rule("R-ACC-2")]
    pub fn decode(raw: &str) -> Result<Self, EmailError> {
        let normalized = raw.trim().to_lowercase();
        match normalized.split_once('@') {
            Some((local, domain)) if !local.is_empty() && !domain.is_empty() => Ok(Self(normalized)),
            Some(_) | None => Err(EmailError::Malformed),
        }
    }
}

// review: transport. The bytes of this form are the name of the owner entity.
impl Serialize for Email {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// A password hash. The shell hashes and checks passwords: that is infrastructure,
/// like checking an access token. The kernel only keeps the hash.
#[derive(Clone)]
pub struct PasswordHash(String);
impl Value for PasswordHash {}

impl PasswordHash {
    // review: construction
    pub fn decode(raw: String) -> Self {
        Self(raw)
    }
}

/// The version of the consent document the user accepts (R-ACC-1).
const CONSENT_VERSION: &str = "2026-11-01";

/// What the user agreed to and when (R-ACC-1).
#[derive(Clone)]
pub struct Consent {
    version: &'static str,
    accepted_at: Instant,
}
impl Value for Consent {}

/// A registration that passed its checks. A witness: the only way to an account goes
/// through `Registration::decode`, so an account without consent cannot be built.
pub struct Registration {
    user: Key<User>,
    email: Email,
    password: PasswordHash,
    consent: Consent,
}
impl Witness for Registration {}

pub enum RegistrationError {
    NoConsent,
}

impl Registration {
    /// `user` is a key the driver issued for the new account (D44). If the email is
    /// taken, the key stays unused.
    // review: construction
    #[rule("R-ACC-1")]
    pub fn decode(
        user: Key<User>,
        email: Email,
        password: PasswordHash,
        consented: bool,
        at: Instant,
    ) -> Result<Self, RegistrationError> {
        match consented {
            true => Ok(Self { user, email, password, consent: Consent { version: CONSENT_VERSION, accepted_at: at } }),
            false => Err(RegistrationError::NoConsent),
        }
    }

    pub(crate) fn user(&self) -> Key<User> {
        self.user
    }

    pub(crate) fn email(&self) -> &Email {
        &self.email
    }

    pub(crate) fn into_parts(self) -> (Email, PasswordHash, Consent) {
        (self.email, self.password, self.consent)
    }
}

/// The account machine reports that an address is free again (R-ACC-9). A witness:
/// the shell cannot free an address on its own.
pub struct EmailReleased {
    owner: Key<User>,
}
impl Witness for EmailReleased {}

impl EmailReleased {
    pub(crate) fn new(owner: Key<User>) -> Self {
        Self { owner }
    }

    pub(crate) fn owner(&self) -> Key<User> {
        self.owner
    }
}

/// The account machine reports that the account is deleted, to each of its sessions
/// (R-ACC-9). A witness, so the shell cannot purge a session on its own. A session
/// never refuses it: a refused routed event is a kernel error (D45, item 4).
pub struct AccountDeleted {
    owner: Key<User>,
}
impl Witness for AccountDeleted {}

impl AccountDeleted {
    pub(crate) fn new(owner: Key<User>) -> Self {
        Self { owner }
    }

    pub(crate) fn owner(&self) -> Key<User> {
        self.owner
    }
}
