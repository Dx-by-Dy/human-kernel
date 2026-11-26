use hk::{Identity, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)] //~ hk::B6 hk::B6
pub struct Amount(u64);
impl Value for Amount {}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct Count(u64);
impl Value for Count {}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct Slot(u32);
impl Identity for Slot {}

#[derive(Clone, Copy, Default, Serialize)] //~ hk::B6
pub struct Total(u64);
impl Value for Total {}

impl Total {
    #[allow(clippy::arithmetic_side_effects)] //~ hk::B6
    pub(crate) fn add(self, other: Total) -> Total {
        Total(self.0 + other.0)
    }

    #[cfg_attr(feature = "fast", allow(clippy::panic))] //~ hk::B6
    pub(crate) fn zero() -> Total {
        Total(0)
    }
}
