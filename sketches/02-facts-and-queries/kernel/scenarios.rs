//! Scenarios of this sketch, against the imagined additions to `Sim` (api.rs).
//! R-SUB-9 needs the subscription machine to see where a webhook goes; it is not in
//! this sketch, so only the unknown payment ID is shown.

use alloc::string::String;
use alloc::vec::Vec;
use hk::testing::{Sim, local};
use hk::{Instant, Key};

use crate::contracts::session_list::session_list;
use crate::data::account::{Email, PasswordHash, Registration, RegistrationError};
use crate::data::chat::Sphere;
use crate::data::keys::{ChatSession, User};
use crate::data::payment::{PaymentReport, ProviderPaymentId};
use crate::machines::account::{Account, AccountEvent};
use crate::machines::email_owner::{EmailOwner, EmailOwnerEvent};
use crate::machines::payment::{Payment, PaymentEvent};
use crate::machines::session::{Session, SessionEvent};
use crate::queries::sessions_of;

fn msk(time: &str) -> Instant {
    local(time, 3)
}

fn email(raw: &str) -> Email {
    Email::decode(raw).ok().unwrap()
}

/// Registers through the owner of the address, as the shell does. The key of the new
/// account is issued first and stays unused if the address is taken.
fn register(sim: &mut Sim, address: &str) -> Result<Key<User>, &'static str> {
    let user = sim.new_key::<User>();
    let password = PasswordHash::decode(String::from("hash"));
    let registration = Registration::decode(user, email(address), password, true, sim.now()).ok().unwrap();
    sim.send_named::<EmailOwner>(email(address), EmailOwnerEvent::Claim(registration)).map_err(|refused| refused.code())?;
    sim.deliver_all();
    Ok(user)
}

fn open_session(sim: &mut Sim, user: Key<User>) -> Key<ChatSession> {
    let session = sim.new_key::<ChatSession>();
    let sphere = Sphere::decode("general").ok().unwrap();
    sim.accept::<Session>(session, SessionEvent::Create { actor: user, sphere });
    session
}

/// The session list as the client gets it: labels and, per group, the sessions.
fn listed(sim: &Sim, user: Key<User>) -> Vec<(String, Vec<Key<ChatSession>>)> {
    let list = session_list(&sim.answer(sessions_of(user)), sim.now());
    list.groups.into_iter().map(|group| (group.label, group.sessions.iter().map(|s| s.session).collect())).collect()
}

// ---- accounts ---------------------------------------------------------------------

#[test]
fn r_acc_2_an_email_that_differs_only_in_case_and_spaces_is_taken() {
    let mut sim = Sim::starting_at(msk("2026-11-20 10:00"));
    assert!(register(&mut sim, " Anna@Example.com").is_ok());
    assert_eq!(register(&mut sim, "anna@example.com"), Err("email_taken"));
}

#[test]
fn r_acc_1_registration_without_consent_is_refused() {
    let mut sim = Sim::starting_at(msk("2026-11-20 10:00"));
    let user = sim.new_key::<User>();
    let password = PasswordHash::decode(String::from("hash"));
    let registration = Registration::decode(user, email("anna@example.com"), password, false, sim.now());
    assert!(matches!(registration, Err(RegistrationError::NoConsent)));
}

#[test]
fn r_acc_9_deleting_an_account_deletes_its_sessions_and_frees_its_email() {
    let mut sim = Sim::starting_at(msk("2026-11-20 10:00"));
    let anna = register(&mut sim, "anna@example.com").ok().unwrap();
    let boris = register(&mut sim, "boris@example.com").ok().unwrap();
    open_session(&mut sim, anna);
    open_session(&mut sim, anna);
    let kept = open_session(&mut sim, boris);

    sim.accept::<Account>(anna, AccountEvent::Delete { actor: anna });
    sim.deliver_all();

    assert!(listed(&sim, anna).is_empty());
    assert_eq!(listed(&sim, boris), [(String::from("today"), alloc::vec![kept])]);
    assert!(register(&mut sim, "Anna@example.com").is_ok());
}

#[test]
fn r_acc_9_only_the_user_deletes_their_account() {
    let mut sim = Sim::starting_at(msk("2026-11-20 10:00"));
    let anna = register(&mut sim, "anna@example.com").ok().unwrap();
    let boris = register(&mut sim, "boris@example.com").ok().unwrap();
    assert!(sim.send::<Account>(anna, AccountEvent::Delete { actor: boris }).is_err());
    assert_eq!(register(&mut sim, "anna@example.com"), Err("email_taken"));
}

// ---- session list -----------------------------------------------------------------

#[test]
fn r_chat_2_sessions_are_grouped_by_moscow_day_newest_first() {
    let mut sim = Sim::starting_at(msk("2026-11-18 23:30"));
    let anna = register(&mut sim, "anna@example.com").ok().unwrap();
    let late_evening = open_session(&mut sim, anna);
    // 00:10 Moscow time is still the same UTC day, but a new Moscow day (R-COM-2).
    sim.advance_to(msk("2026-11-19 00:10"));
    let after_midnight = open_session(&mut sim, anna);
    sim.advance_to(msk("2026-11-20 09:00"));
    let morning = open_session(&mut sim, anna);
    sim.advance_to(msk("2026-11-20 10:00"));
    let latest = open_session(&mut sim, anna);

    sim.advance_to(msk("2026-11-20 12:00"));
    assert_eq!(
        listed(&sim, anna),
        [
            (String::from("today"), alloc::vec![latest, morning]),
            (String::from("yesterday"), alloc::vec![after_midnight]),
            (String::from("2026-11-18"), alloc::vec![late_evening]),
        ]
    );
}

// ---- payments ---------------------------------------------------------------------

#[test]
fn r_sub_9_a_webhook_for_an_unknown_payment_id_is_ignored() {
    let mut sim = Sim::starting_at(msk("2026-11-20 10:00"));
    let unknown = ProviderPaymentId::decode(String::from("pay_unknown"));
    let report = PaymentReport::succeeded(unknown.clone(), 24_900);
    sim.accept_named::<Payment>(unknown.clone(), PaymentEvent::Reported(report));
    assert!(sim.state_named::<Payment>(&unknown).is_none());
}
