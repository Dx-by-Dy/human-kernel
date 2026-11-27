//! Account data: the email address, what registration takes, and what the account
//! keeps and sends for its sessions (R-ACC-1, R-ACC-2, R-CHAT-1, R-ACC-9).

use alloc::string::String;
use alloc::vec::Vec;
use hk::{Instant, Key, Value, Witness, rule};
use serde::{Deserialize, Serialize};

use super::chat::Sphere;
use super::keys::{ChatSession, User};

/// A normalized email address (R-ACC-2). Also the name of its owner entity
/// (`machines/email_owner.rs`): two addresses are one name when they serialize the
/// same, so the normalization here is what makes `Anna@Example.com ` and
/// `anna@example.com` one address.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct Email(String);
impl Value for Email {}

pub enum EmailError {
    /// No `@`, or nothing before or after it.
    Malformed,
}

impl core::fmt::Display for EmailError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            EmailError::Malformed => "a malformed email address",
        })
    }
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

// review: construction. Restoring from storage goes through the decoder (D58).
impl TryFrom<String> for Email {
    type Error = EmailError;

    fn try_from(raw: String) -> Result<Self, EmailError> {
        Self::decode(&raw)
    }
}

/// A password hash. The shell hashes and checks passwords: that is infrastructure,
/// like checking an access token. The kernel only keeps the hash.
#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "String")]
// Read by login (R-ACC-6), which is not in this sketch.
#[allow(dead_code)]
pub struct PasswordHash(String);
impl Value for PasswordHash {}

impl PasswordHash {
    // review: construction
    pub fn decode(raw: String) -> Self {
        Self(raw)
    }
}

// review: construction. Restoring from storage goes through the decoder (D58).
impl From<String> for PasswordHash {
    fn from(raw: String) -> Self {
        Self::decode(raw)
    }
}

/// The version of the consent document the user accepts (R-ACC-1).
const CONSENT_VERSION: &str = "2026-11-01";

/// What the user agreed to and when (R-ACC-1). The account keeps it as the record of
/// consent; nothing in this sketch shows it.
#[derive(Clone, Serialize, Deserialize)]
#[allow(dead_code)]
pub struct Consent {
    version: String,
    accepted_at: Instant,
}
impl Value for Consent {}

/// A registration that passed its checks. A witness: the only way to an account goes
/// through `Registration::decode`, so an account without consent cannot be built.
/// Restoring it from storage checks the consent again: the stored form may come from
/// the network (D59, item 9).
#[derive(Serialize, Deserialize)]
#[serde(try_from = "StoredRegistration")]
pub struct Registration {
    user: Key<User>,
    email: Email,
    password: PasswordHash,
    consent: Consent,
}
impl Witness for Registration {}

/// The stored form of a registration.
#[derive(Deserialize)]
struct StoredRegistration {
    user: Key<User>,
    email: Email,
    password: PasswordHash,
    consent: Consent,
}

// review: construction. Restoring from storage goes through the decoder: a consent to
// a version of the document the service does not know is no consent.
impl TryFrom<StoredRegistration> for Registration {
    type Error = RegistrationError;

    fn try_from(stored: StoredRegistration) -> Result<Self, RegistrationError> {
        let StoredRegistration { user, email, password, consent } = stored;
        let known = consent.version == CONSENT_VERSION;
        Self::decode(user, email, password, known, consent.accepted_at)
    }
}

pub enum RegistrationError {
    NoConsent,
}

impl core::fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            RegistrationError::NoConsent => "a registration without consent",
        })
    }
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
            true => Ok(Self {
                user,
                email,
                password,
                consent: Consent { version: CONSENT_VERSION.into(), accepted_at: at },
            }),
            false => Err(RegistrationError::NoConsent),
        }
    }

    pub(crate) fn user(&self) -> Key<User> {
        self.user
    }

    pub(crate) fn into_parts(self) -> (Email, PasswordHash, Consent) {
        (self.email, self.password, self.consent)
    }
}

/// The account machine reports that an address is free again (R-ACC-9). A witness:
/// the shell cannot free an address on its own.
#[derive(Serialize, Deserialize)]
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

/// The account machine opens a session for its owner (R-CHAT-1). A witness: the shell
/// cannot open a session past the account, so a deleted account opens none (D52).
///
/// The event is routed, so the session's step runs later than the account's. The
/// creation instant is the business time of the account's step and travels here (D43).
#[derive(Serialize, Deserialize)]
pub struct SessionOpened {
    owner: Key<User>,
    sphere: Sphere,
    at: Instant,
}
impl Witness for SessionOpened {}

impl SessionOpened {
    pub(crate) fn new(owner: Key<User>, sphere: Sphere, at: Instant) -> Self {
        Self { owner, sphere, at }
    }

    pub(crate) fn owner(&self) -> Key<User> {
        self.owner
    }

    pub(crate) fn sphere(&self) -> Sphere {
        self.sphere
    }

    pub(crate) fn at(&self) -> Instant {
        self.at
    }
}

/// The keys of the sessions an account has opened, each once (D52). A session the user
/// deleted keeps its key here and ignores the purge later (README, finding 13).
#[derive(Serialize, Deserialize)]
pub struct SessionKeys(Vec<Key<ChatSession>>);
impl Value for SessionKeys {}

impl SessionKeys {
    pub(crate) fn none() -> Self {
        Self(Vec::new())
    }

    #[rule("R-ACC-9")]
    pub(crate) fn with(mut self, session: Key<ChatSession>) -> Self {
        match self.0.contains(&session) {
            true => self,
            false => {
                self.0.push(session);
                self
            }
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = Key<ChatSession>> + '_ {
        self.0.iter().copied()
    }
}

/// The account machine reports to each of its sessions that the account is deleted
/// (R-ACC-9). A witness, so the shell cannot purge a session on its own. It carries the
/// owner: the shell can put a key issued for someone else's session into
/// `CreateSession`, so a key the account holds is not proof the session is its own
/// (README, finding 14). A session never refuses it: a refused routed event is a kernel
/// error (D45, item 4).
#[derive(Serialize, Deserialize)]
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
