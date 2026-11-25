//! Paper sketch: a piece of the shell of the prospera example on the driver of `api.rs`,
//! over the kernel of sketch 02. Not compiled. It shows what the shell writes, to judge
//! whether the driver leaves the shell room for business decisions. HTTP is reduced to
//! plain functions: the framework does not care which server the shell uses.

use std::sync::Arc;
use std::thread;

use hk::{Duration, Key};
use hk_driver::{Delivery, Driver, DriverError, Reply, Retry, Sent, SystemClock};

use prospera_sketch_queries::calc::coach::{CoachPrompt, RiskCheck};
use prospera_sketch_queries::contracts::session_list::{SessionList, session_list};
use prospera_sketch_queries::data::account::{Email, PasswordHash, Registration};
use prospera_sketch_queries::data::keys::{ChatSession, User};
use prospera_sketch_queries::data::risk::RiskVerdict;
use prospera_sketch_queries::data::text::{CoachText, MessageText};
use prospera_sketch_queries::machines::access::Access;
use prospera_sketch_queries::machines::account::Account;
use prospera_sketch_queries::machines::email_owner::{EmailOwner, EmailOwnerEvent};
use prospera_sketch_queries::machines::payment::Payment;
use prospera_sketch_queries::machines::profile::Profile;
use prospera_sketch_queries::machines::session::{Session, SessionEvent};
use prospera_sketch_queries::machines::subscription::Subscription;
use prospera_sketch_queries::queries::sessions_of;

use crate::adapters::{Classifier, CoachModel};
use crate::http::{Response, bad_request, conflict, created, ok, retry_later};

// ---- wiring --------------------------------------------------------------------------

/// Everything the driver needs to know. Names are storage names, not business terms:
/// they only have to stay the same while data exists [F7].
pub fn start(classifier: Classifier, coach: CoachModel) -> Result<Arc<Driver>, hk_driver::StartError> {
    let driver = Driver::open("prospera.db", SystemClock)
        .named::<EmailOwner>("email_owner")
        .machine::<Account>("account")
        .machine::<Session>("session")
        .machine::<Access>("access")
        .machine::<Profile>("profile")
        .named::<Payment>("payment")
        .machine::<Subscription>("subscription")
        .indexed::<Session>()
        .indexed::<Profile>()
        .executor::<RiskCheck>("risk_check", move |delivery| assess_risk(&classifier, delivery))
        .executor::<CoachPrompt>("coach_prompt", move |delivery| ask_coach(&coach, delivery))
        .start()?;
    let driver = Arc::new(driver);

    // Background work: one thread for steps, one for commands, so that a slow model
    // call does not hold back timers and routes [F9].
    let steps = driver.clone();
    thread::spawn(move || loop {
        let _ = steps.run_steps();
        thread::sleep(std::time::Duration::from_millis(100));
    });
    let commands = driver.clone();
    thread::spawn(move || loop {
        let _ = commands.run_commands();
        thread::sleep(std::time::Duration::from_millis(100));
    });
    Ok(driver)
}

// ---- handlers ------------------------------------------------------------------------

/// POST /register. Parse, decode through the kernel, build the event, hand it over.
pub fn register(driver: &Driver, body: RegisterBody, idempotency_key: &str) -> Response {
    let Ok(email) = Email::decode(&body.email) else { return bad_request("malformed_email") };
    let user = driver.new_key::<User>();
    let password = PasswordHash::decode(hash_password(&body.password));
    let Ok(registration) = Registration::decode(user, email.clone(), password, body.consent, driver.now()) else {
        return bad_request("consent_required");
    };
    let uid = driver.uid_of("register", idempotency_key);
    match driver.send_named::<EmailOwner>(uid, email, EmailOwnerEvent::Claim(registration)) {
        Ok(Sent::Done) => created(user),
        Ok(Sent::Rejected(reason)) => conflict(reason.code()),
        // A repeated request: the first one is done or still in the outbox [F6].
        Ok(Sent::Duplicate) => ok(()),
        Err(error) => failed(error),
    }
}

/// POST /sessions/{session}/messages. The session key comes back from the client as a
/// string [F6]; whether it is the actor's session is decided by the kernel (D21).
pub fn send_message(driver: &Driver, actor: Key<User>, session: &str, body: MessageBody) -> Response {
    let Ok(session) = session.parse::<Key<ChatSession>>() else { return bad_request("no_such_session") };
    let Ok(text) = MessageText::decode(body.text) else { return bad_request("message_too_long") };
    let message = driver.new_id();
    let event = SessionEvent::SendMessage { actor, message, text };
    match driver.send::<Session>(driver.new_uid(), session, event) {
        Ok(Sent::Done | Sent::Duplicate) => created(message),
        Ok(Sent::Rejected(reason)) => conflict(reason.code()),
        Err(error) => failed(error),
    }
}

/// GET /sessions. The answer comes from stored rows; the contract is a kernel function.
pub fn list_sessions(driver: &Driver, actor: Key<User>) -> Response {
    match driver.answer(sessions_of(actor)) {
        Ok(rows) => ok::<SessionList>(session_list(&rows, driver.now())),
        Err(error) => failed(error),
    }
}

/// A storage error is transient; a kernel error is a bug and goes to the log.
fn failed(error: DriverError) -> Response {
    match error {
        DriverError::Storage(_) => retry_later(),
        DriverError::Kernel(_) | DriverError::Decode { .. } | DriverError::NotRegistered(_) => {
            log_bug(&error);
            retry_later()
        }
    }
}

// ---- executors -----------------------------------------------------------------------

/// The risk classifier. Adapter 1:1: the raw verdict goes to the kernel to decode.
fn assess_risk(classifier: &Classifier, delivery: Delivery<RiskCheck>) -> Result<Reply, Retry> {
    let check = delivery.payload();
    let raw = classifier.classify(check.text()).map_err(|_| Retry { after: Duration::seconds(5) })?;
    let Ok(verdict) = RiskVerdict::decode(&raw) else { return Err(Retry { after: Duration::seconds(5) }) };
    Ok(Reply::to::<Session>(check.session(), SessionEvent::RiskAssessed { message: check.message(), verdict }))
}

/// The coach model. After three failed attempts the adapter gives up and tells the
/// kernel: the budget is infrastructure, what a failure means is the kernel's (D22).
fn ask_coach(coach: &CoachModel, delivery: Delivery<CoachPrompt>) -> Result<Reply, Retry> {
    let prompt = delivery.payload();
    let event = match coach.ask(prompt) {
        Ok(reply) => SessionEvent::CoachReplied { message: prompt.message(), reply: CoachText::decode(reply) },
        Err(_) if delivery.attempt() < 3 => return Err(Retry { after: Duration::seconds(10) }),
        Err(_) => SessionEvent::CoachFailed { message: prompt.message() },
    };
    Ok(Reply::to::<Session>(prompt.session(), event))
}
