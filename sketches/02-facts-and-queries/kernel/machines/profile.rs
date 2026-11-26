//! The profile machine (R-PRF-1, R-PRF-2): the user fills in name, spheres and context,
//! each step can be skipped, and any field can be changed later.
//!
//! ```text
//!   (absent) --Rename | ChooseSpheres | Describe--> Filled --the same--> Filled
//! ```
//!
//! A session reads the profile as a fact for the coach prompt (R-CHAT-7, D56): the
//! profile is not the session's parent, so neither a resource entity nor a cascade
//! fits. Deleting the profile with the account is not in this sketch (README, finding 16).

use hk::{Decision, Dispatch, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, Outgoing, guard};
use hk::{record, reject, rule};
use hk_query::{Column, Columns, Indexed};
use serde::{Deserialize, Serialize};

use crate::data::keys::User;
use crate::data::profile::{CoachProfile, ProfileContext, ProfileName, Spheres};

#[derive(Serialize, Deserialize)]
pub struct Profile(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    /// The owner is kept so that queries can find the profile by user.
    Filled { owner: Key<User>, profile: CoachProfile },
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum ProfileEvent {
    Rename { actor: Key<User>, name: ProfileName },
    ChooseSpheres { actor: Key<User>, spheres: Spheres },
    Describe { actor: Key<User>, context: ProfileContext },
}
use ProfileEvent::*;

pub enum ProfileChange {
    /// The first filled field creates the profile; the others stay empty (R-PRF-2).
    Started {
        owner: Key<User>,
        profile: CoachProfile,
    },
    Renamed(ProfileName),
    SpheresChosen(Spheres),
    Described(ProfileContext),
}
use ProfileChange::*;

pub enum ProfileRejection {
    NotYourProfile,
}
use ProfileRejection::*;

impl Machine for Profile {
    type Key = Key<User>;
    type Event = ProfileEvent;
    type Change = ProfileChange;
    type Command = Never;
    type Timer = Never;
    type Rejection = ProfileRejection;

    fn fired(timer: Never, _due: Instant) -> ProfileEvent {
        match timer {}
    }
}

#[guard]
#[rule("R-PRF-1")]
fn is_self(profile: Key<User>, actor: Key<User>) -> bool {
    profile == actor
}

impl Lifecycle for Profile {
    #[rule("R-PRF-1", "R-PRF-2")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Rename { actor, .. } | ChooseSpheres { actor, .. } | Describe { actor, .. }
                if !is_self(input.key, actor) =>
            {
                reject(NotYourProfile)
            }
            // Any step can come first; the skipped ones stay empty.
            Rename { name, .. } => {
                record(Started { owner: input.key, profile: CoachProfile::empty().with_name(name) }).because("R-PRF-2")
            }
            ChooseSpheres { spheres, .. } => {
                record(Started { owner: input.key, profile: CoachProfile::empty().with_spheres(spheres) })
                    .because("R-PRF-2")
            }
            Describe { context, .. } => {
                record(Started { owner: input.key, profile: CoachProfile::empty().with_context(context) })
                    .because("R-PRF-2")
            }
        }
    }

    #[rule("R-PRF-1", "R-PRF-2")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (Filled { .. }, Rename { actor, .. } | ChooseSpheres { actor, .. } | Describe { actor, .. })
                if !is_self(input.key, actor) =>
            {
                reject(NotYourProfile)
            }
            // The user can change any field later.
            (Filled { .. }, Rename { name, .. }) => record(Renamed(name)).because("R-PRF-2"),
            (Filled { .. }, ChooseSpheres { spheres, .. }) => record(SpheresChosen(spheres)).because("R-PRF-2"),
            (Filled { .. }, Describe { context, .. }) => record(Described(context)).because("R-PRF-2"),
        }
    }

    fn created(change: ProfileChange) -> Result<Self, InconsistentLog> {
        match change {
            Started { owner, profile } => Ok(Profile(Filled { owner, profile })),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: ProfileChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Filled { owner, profile }, Renamed(name)) => Filled { owner, profile: profile.with_name(name) },
            (Filled { owner, profile }, SpheresChosen(spheres)) => {
                Filled { owner, profile: profile.with_spheres(spheres) }
            }
            (Filled { owner, profile }, Described(context)) => Filled { owner, profile: profile.with_context(context) },
            _ => return Err(InconsistentLog),
        };
        Ok(Profile(next))
    }
}

impl Dispatch for Profile {
    fn dispatch(command: Never) -> Outgoing {
        match command {}
    }
}

// ---- the row for queries ----------------------------------------------------------

/// What queries see of a profile: whose it is and what the coach gets.
#[derive(Serialize, Deserialize)]
pub struct ProfileRow {
    owner: Key<User>,
    profile: CoachProfile,
}

impl ProfileRow {
    pub(crate) fn profile(&self) -> &CoachProfile {
        &self.profile
    }
}

impl Indexed for Profile {
    type Row = ProfileRow;

    #[rule("R-CHAT-7")]
    fn row(&self) -> Option<ProfileRow> {
        match &self.0 {
            Filled { owner, profile } => Some(ProfileRow { owner: *owner, profile: profile.clone() }),
        }
    }

    /// The coach prompt looks up the profile by owner (R-CHAT-7).
    fn columns() -> Columns<ProfileRow> {
        Columns::of(PROFILE_OWNER)
    }
}

pub const PROFILE_OWNER: Column<ProfileRow, Key<User>> = Column::new("owner", |row| row.owner);
