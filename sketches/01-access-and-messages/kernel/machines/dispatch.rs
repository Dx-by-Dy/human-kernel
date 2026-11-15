//! Where commands go: routes to other entities and data for shell executors.
//! Routes compute the key of the receiving entity (D33).

use hk::{Dispatch, Outgoing};

use super::access::{Access, AccessCommand, AccessEvent};
use super::session::{Session, SessionCommand, SessionEvent};

impl Dispatch for Session {
    fn dispatch(command: SessionCommand) -> Outgoing {
        match command {
            // The access machine of the session owner counts the unit.
            SessionCommand::RequestUnit(request) => {
                Outgoing::route::<Access>(request.user(), AccessEvent::UnitRequested(request))
            }
            SessionCommand::ReleaseUnit(release) => {
                Outgoing::route::<Access>(release.user(), AccessEvent::UnitReleased(release))
            }
            SessionCommand::AssessRisk(check) => Outgoing::execute(check),
            SessionCommand::AskCoach(prompt) => Outgoing::execute(prompt),
        }
    }
}

impl Dispatch for Access {
    fn dispatch(command: AccessCommand) -> Outgoing {
        match command {
            // The answer goes back to the session that asked.
            AccessCommand::GrantUnit(grant) => {
                Outgoing::route::<Session>(grant.session(), SessionEvent::UnitGranted(grant))
            }
            AccessCommand::DenyUnit(denial) => {
                Outgoing::route::<Session>(denial.session(), SessionEvent::UnitDenied(denial))
            }
        }
    }
}
