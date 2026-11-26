//! Identifiers issued by the driver (D31, D33, D44).
//!
//! None of them can be built from a number outside the framework, so the shell cannot
//! invent a key or give two things one ID. The driver builds them through `__driver`.

use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use serde::de::{self, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::class::Identity;

/// A typed entity key: `Key<Customer>` and `Key<Order>` do not mix. `T` is an empty
/// enum that names the kind of entity (`pub enum Customer {}`).
pub struct Key<T> {
    raw: u128,
    kind: PhantomData<fn() -> T>,
}

/// A typed identifier of something that is not an entity, such as a line inside an
/// order: `Id<OrderLine>`.
pub struct Id<T> {
    raw: u128,
    kind: PhantomData<fn() -> T>,
}

/// The derived traits would require `T` to implement them too, and `T` is an empty
/// enum. So both identifiers implement them by hand, in the same way.
macro_rules! typed_identifier {
    ($name:ident) => {
        impl<T> $name<T> {
            pub(crate) const fn from_raw(raw: u128) -> Self {
                Self { raw, kind: PhantomData }
            }

            pub(crate) const fn raw(self) -> u128 {
                self.raw
            }
        }

        impl<T> Clone for $name<T> {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<T> Copy for $name<T> {}

        impl<T> PartialEq for $name<T> {
            fn eq(&self, other: &Self) -> bool {
                self.raw == other.raw
            }
        }

        impl<T> Eq for $name<T> {}

        impl<T> PartialOrd for $name<T> {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        impl<T> Ord for $name<T> {
            fn cmp(&self, other: &Self) -> Ordering {
                self.raw.cmp(&other.raw)
            }
        }

        impl<T> Hash for $name<T> {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.raw.hash(state);
            }
        }

        impl<T> fmt::Debug for $name<T> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.raw)
            }
        }

        impl<T> Identity for $name<T> {}

        /// Goes out as a decimal string, so that JavaScript clients do not lose digits.
        impl<T> Serialize for $name<T> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(&self.raw)
            }
        }

        /// From the same decimal string, for the driver's storage (D58).
        impl<'de, T> Deserialize<'de> for $name<T> {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                deserializer.deserialize_str(Decimal).map(Self::from_raw)
            }
        }

        /// An identifier a client sent back, such as `123` in `/orders/123` (D58). Only
        /// the driver issues a new one; whose it is, the kernel checks like any input.
        impl<T> TryFrom<&str> for $name<T> {
            type Error = MalformedIdentifier;

            fn try_from(text: &str) -> Result<Self, MalformedIdentifier> {
                parse_decimal(text).map(Self::from_raw).ok_or(MalformedIdentifier)
            }
        }
    };
}

/// Text that is not the decimal form of an identifier.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MalformedIdentifier;

/// Digits only: no sign, no spaces, no empty string.
fn parse_decimal(text: &str) -> Option<u128> {
    match !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        true => text.parse().ok(),
        false => None,
    }
}

struct Decimal;

impl Visitor<'_> for Decimal {
    type Value = u128;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an identifier as a decimal string")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<u128, E> {
        parse_decimal(text).ok_or_else(|| E::invalid_value(Unexpected::Str(text), &self))
    }
}

typed_identifier!(Key);
typed_identifier!(Id);

/// What the key of an entity is: a `Key<T>` the driver issues (D33, D44). Sealed, so
/// that the framework can build a key for a machine generically, as it does for a
/// named entity, while the shell still cannot build one.
pub trait EntityKey: Identity + sealed::FromRaw {}
impl<T> EntityKey for Key<T> {}

pub(crate) mod sealed {
    /// Only the framework builds keys from raw numbers. The module is private, so no
    /// other crate can name this trait or call its method.
    pub trait FromRaw {
        fn from_raw(raw: u128) -> Self;
        fn to_raw(self) -> u128;
    }

    impl<T> FromRaw for super::Key<T> {
        fn from_raw(raw: u128) -> Self {
            super::Key::from_raw(raw)
        }

        fn to_raw(self) -> u128 {
            self.raw()
        }
    }
}

/// The unique ID of an event (D31). The driver drops an event whose UID it has already
/// processed.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct EventUid(u128);

impl EventUid {
    pub(crate) const fn from_raw(raw: u128) -> Self {
        Self(raw)
    }

    pub(crate) const fn raw(self) -> u128 {
        self.0
    }
}
