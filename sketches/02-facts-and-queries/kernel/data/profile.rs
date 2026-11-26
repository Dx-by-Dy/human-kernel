//! The profile (R-PRF-1): name, spheres and context. The coach gets it with every
//! prompt (R-CHAT-7).

use alloc::string::String;
use alloc::vec::Vec;
use hk::{Value, rule};
use serde::{Deserialize, Serialize};

use super::chat::Sphere;

pub enum ProfileError {
    NameLength,
    ContextTooLong,
    UnknownSphere,
}

impl core::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            ProfileError::NameLength => "the name is not 1 to 50 characters",
            ProfileError::ContextTooLong => "the context is longer than 300 characters",
            ProfileError::UnknownSphere => "unknown sphere",
        })
    }
}

/// 1 to 50 characters (R-PRF-1).
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ProfileName(String);
impl Value for ProfileName {}

impl ProfileName {
    // review: construction
    #[rule("R-PRF-1")]
    pub fn decode(raw: String) -> Result<Self, ProfileError> {
        match raw.chars().count() {
            1..=50 => Ok(Self(raw)),
            _ => Err(ProfileError::NameLength),
        }
    }
}

// review: construction. Restoring from storage goes through the decoder (D58).
impl TryFrom<String> for ProfileName {
    type Error = ProfileError;

    fn try_from(raw: String) -> Result<Self, ProfileError> {
        Self::decode(raw)
    }
}

/// Free text up to 300 characters (R-PRF-1).
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ProfileContext(String);
impl Value for ProfileContext {}

impl ProfileContext {
    // review: construction
    #[rule("R-PRF-1")]
    pub fn decode(raw: String) -> Result<Self, ProfileError> {
        match raw.chars().count() {
            0..=300 => Ok(Self(raw)),
            _ => Err(ProfileError::ContextTooLong),
        }
    }
}

// review: construction. Restoring from storage goes through the decoder (D58).
impl TryFrom<String> for ProfileContext {
    type Error = ProfileError;

    fn try_from(raw: String) -> Result<Self, ProfileError> {
        Self::decode(raw)
    }
}

/// Any subset of the four spheres, possibly empty, each at most once (R-PRF-1).
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>")]
pub struct Spheres(Vec<Sphere>);
impl Value for Spheres {}

impl Spheres {
    pub(crate) fn none() -> Self {
        Self(Vec::new())
    }

    // review: construction
    #[rule("R-PRF-1", "R-COM-4")]
    pub fn decode(raw: &[&str]) -> Result<Self, ProfileError> {
        let mut spheres: Vec<Sphere> = Vec::new();
        for name in raw {
            let sphere = Sphere::decode(name).map_err(|_| ProfileError::UnknownSphere)?;
            if !spheres.iter().any(|chosen| chosen.name() == sphere.name()) {
                spheres.push(sphere);
            }
        }
        Ok(Self(spheres))
    }

    pub(crate) fn names(&self) -> Vec<&'static str> {
        self.0.iter().map(|sphere| sphere.name()).collect()
    }
}

// review: construction. Restoring from storage goes through the decoder (D58).
impl TryFrom<Vec<String>> for Spheres {
    type Error = ProfileError;

    fn try_from(raw: Vec<String>) -> Result<Self, ProfileError> {
        Self::decode(&raw.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

/// The profile as the coach gets it (R-CHAT-7). A skipped step leaves its field empty
/// (R-PRF-2).
#[derive(Clone, Serialize, Deserialize)]
pub struct CoachProfile {
    name: Option<ProfileName>,
    spheres: Spheres,
    context: Option<ProfileContext>,
}
impl Value for CoachProfile {}

impl CoachProfile {
    pub(crate) fn empty() -> Self {
        Self { name: None, spheres: Spheres::none(), context: None }
    }

    pub(crate) fn with_name(self, name: ProfileName) -> Self {
        Self { name: Some(name), ..self }
    }

    pub(crate) fn with_spheres(self, spheres: Spheres) -> Self {
        Self { spheres, ..self }
    }

    pub(crate) fn with_context(self, context: ProfileContext) -> Self {
        Self { context: Some(context), ..self }
    }

    pub(crate) fn name(&self) -> Option<&str> {
        self.name.as_ref().map(|name| name.0.as_str())
    }

    pub(crate) fn spheres(&self) -> Vec<&'static str> {
        self.spheres.names()
    }

    pub(crate) fn context(&self) -> Option<&str> {
        self.context.as_ref().map(|context| context.0.as_str())
    }
}
