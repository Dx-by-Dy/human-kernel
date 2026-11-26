//! The kernel on the real driver (D58): every stored type survives SQLite, and one
//! story gives the same session feed in the driver as in the simulator. Not a business
//! scenario: it checks that the kernel can be stored, not a rule.

extern crate std;

use alloc::string::String;
use alloc::vec::Vec;
use hk::testing::{Sim, local};
use hk::{EventUid, Instant, Key};
use hk_driver::{Driver, ManualClock, Reply, Sent};

use crate::calc::coach::{CoachPrompt, RiskCheck};
use crate::data::account::{Email, PasswordHash, Registration};
use crate::data::chat::{FeedItem, Sphere};
use crate::data::keys::{ChatSession, Message, MessageId, User};
use crate::data::notices::Confirmation;
use crate::data::profile::ProfileName;
use crate::data::risk::RiskVerdict;
use crate::data::text::{CoachText, MessageText};
use crate::machines::access::{Access, AccessEvent};
use crate::machines::account::{Account, AccountEvent};
use crate::machines::email_owner::{EmailOwner, EmailOwnerEvent};
use crate::machines::payment::Payment;
use crate::machines::profile::{Profile, ProfileEvent};
use crate::machines::session::{Session, SessionEvent};
use crate::machines::subscription::Subscription;
use crate::queries::sessions_of;

const REPLY: &str = "Let us start with what matters most.";

fn driver(now: Instant) -> Driver {
    let path = std::env::temp_dir().join(alloc::format!("prospera-sketch-{}.db", std::process::id()));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(alloc::format!("{}{suffix}", path.display()));
    }
    Driver::open(path, ManualClock::starting_at(now))
        .named::<EmailOwner>("email_owner")
        .machine::<Account>("account")
        .machine::<Session>("session")
        .machine::<Access>("access")
        .machine::<Profile>("profile")
        .named::<Payment>("payment")
        .machine::<Subscription>("subscription")
        .indexed::<Session>()
        .indexed::<Profile>()
        .executor::<RiskCheck>("risk_check", |delivery| {
            let check = delivery.payload();
            let verdict = RiskVerdict::decode("ok").ok().unwrap();
            Ok(Reply::to::<Session>(check.session(), SessionEvent::RiskAssessed { message: check.message(), verdict }))
        })
        .executor::<CoachPrompt>("coach_prompt", |delivery| {
            let prompt = delivery.payload();
            let reply = CoachText::decode(String::from(REPLY));
            Ok(Reply::to::<Session>(prompt.session(), SessionEvent::CoachReplied { message: prompt.message(), reply }))
        })
        .start()
        .unwrap()
}

/// The events of the story, built once so that the driver and the simulator get the
/// same keys and IDs.
struct Story {
    user: Key<User>,
    session: Key<ChatSession>,
    message: MessageId,
}

fn registration_of(story: &Story, now: Instant) -> (Email, Registration) {
    let email = Email::decode("anna@example.com").ok().unwrap();
    let password = PasswordHash::decode(String::from("hash"));
    (email.clone(), Registration::decode(story.user, email, password, true, now).ok().unwrap())
}

fn sphere() -> Sphere {
    Sphere::decode("general").ok().unwrap()
}

fn text() -> MessageText {
    MessageText::decode(String::from("hello")).ok().unwrap()
}

fn name() -> ProfileName {
    ProfileName::decode(String::from("Anna")).ok().unwrap()
}

fn done<M: hk::Machine>(sent: Sent<M>) {
    assert!(matches!(sent, Sent::Done));
}

#[test]
fn a_message_gets_the_same_answer_in_the_driver_as_in_the_simulator() {
    let now = local("2026-11-20 10:00", 3);
    let driver = driver(now);
    let uid = || -> EventUid { driver.new_uid() };
    let story = Story { user: driver.new_key(), session: driver.new_key(), message: driver.new_id::<Message>() };
    let Story { user, session, message } = story;

    // The driver: each event once, the background work in between.
    let (email, registration) = registration_of(&story, now);
    done(driver.send_named::<EmailOwner>(uid(), email, EmailOwnerEvent::Claim(registration)).unwrap());
    driver.run_until_idle().unwrap();
    done(driver.send::<Access>(uid(), user, AccessEvent::EmailConfirmed(Confirmation::new(user, now))).unwrap());
    done(driver.send::<Profile>(uid(), user, ProfileEvent::Rename { actor: user, name: name() }).unwrap());
    let create = AccountEvent::CreateSession { actor: user, session, sphere: sphere() };
    done(driver.send::<Account>(uid(), user, create).unwrap());
    driver.run_until_idle().unwrap();
    let send = SessionEvent::SendMessage { actor: user, message, text: text() };
    done(driver.send::<Session>(uid(), session, send).unwrap());
    driver.run_until_idle().unwrap();
    assert!(driver.stuck().unwrap().is_empty());

    // The simulator: the same events, the executors' replies by hand.
    let mut sim = Sim::starting_at(now);
    let (email, registration) = registration_of(&story, now);
    sim.accept_named::<EmailOwner>(email, EmailOwnerEvent::Claim(registration));
    sim.deliver_all();
    sim.accept::<Access>(user, AccessEvent::EmailConfirmed(Confirmation::new(user, now)));
    sim.accept::<Profile>(user, ProfileEvent::Rename { actor: user, name: name() });
    sim.accept::<Account>(user, AccountEvent::CreateSession { actor: user, session, sphere: sphere() });
    sim.deliver_all();
    sim.accept::<Session>(session, SessionEvent::SendMessage { actor: user, message, text: text() });
    sim.deliver_all();
    let verdict = RiskVerdict::decode("ok").ok().unwrap();
    sim.accept::<Session>(session, SessionEvent::RiskAssessed { message, verdict });
    sim.deliver_all();
    let reply = CoachText::decode(String::from(REPLY));
    sim.accept::<Session>(session, SessionEvent::CoachReplied { message, reply });
    sim.deliver_all();

    let feed = |session: &Session| -> Vec<FeedItem> { session.0.chat().unwrap().feed().to_vec() };
    let in_driver = feed(&driver.state::<Session>(session).unwrap().unwrap());
    let in_sim = feed(sim.state::<Session>(session).unwrap());
    assert_eq!(in_driver, in_sim);
    assert!(matches!(in_driver.last(), Some(FeedItem::Reply { .. })));
    assert_eq!(driver.answer(sessions_of(user)).unwrap().len(), 1);
}
