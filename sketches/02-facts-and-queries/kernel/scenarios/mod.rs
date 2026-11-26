//! Business scenarios. Each one is a story told with events; `world.rs` hides the
//! plumbing. Times are Moscow local time.

mod accounts;
mod driver;
mod world;

use world::{World, failed, limit_reached_until, rejected};

#[test]
fn r_tar_1_trial_messages_are_unlimited_and_not_counted() {
    let mut world = World::confirmed_at("2026-11-17 09:00");
    let session = world.open_session();
    for _ in 0..15 {
        let message = world.send(session, "hello");
        world.answer_safely(session, message);
    }
    assert_eq!(world.access().regime, "trial");

    world.advance_to("2026-11-20 09:00"); // 72 hours after confirmation
    assert_eq!(world.access().regime, "free");
    assert_eq!(world.access().messages_used_today, Some(0));
}

#[test]
fn r_tar_2_r_tar_7_the_eleventh_free_message_of_a_day_is_rejected_until_midnight() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let session = world.open_session();
    world.use_units(session, 10);
    assert_eq!(world.access().messages_left_today, Some(0));

    let message = world.send(session, "one more");
    assert_eq!(world.last_item(session), rejected(message, limit_reached_until("2026-11-21 00:00")));

    world.advance_to("2026-11-21 00:00");
    let message = world.send(session, "next day");
    assert!(world.waits_for_classifier(session, message));
}

#[test]
fn r_tar_5_r_chat_6_a_failed_reply_gives_the_unit_back() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let session = world.open_session();
    let message = world.send(session, "hello");
    world.classifier_says(session, message, "ok");
    assert_eq!(world.access().messages_used_today, Some(1));

    world.coach_fails(session, message);
    assert_eq!(world.access().messages_used_today, Some(0));
    assert_eq!(world.last_item(session), failed(message));
}

#[test]
fn r_chat_8_r_tar_5_no_answer_in_300_seconds_fails_the_message() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let session = world.open_session();
    let message = world.send(session, "hello");
    world.classifier_says(session, message, "ok");
    assert_eq!(world.access().messages_used_today, Some(1));

    world.advance_to("2026-11-20 10:05"); // the coach never answers
    assert_eq!(world.last_item(session), failed(message));
    assert_eq!(world.access().messages_used_today, Some(0));
}

#[test]
fn r_chat_5_a_crisis_message_gets_help_and_is_not_counted() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let session = world.open_session();
    let message = world.send(session, "[crisis]");
    world.classifier_says(session, message, "crisis");

    assert!(world.got_crisis_help(session, message));
    assert!(world.coach_was_not_asked(message));
    assert_eq!(world.access().messages_used_today, Some(0));
}

#[test]
fn r_tar_5_a_unit_returned_after_midnight_does_not_restore_the_new_day() {
    let mut world = World::free_user_at("2026-11-20 23:50");
    let session = world.open_session();
    let message = world.send(session, "late");
    world.classifier_says(session, message, "ok");

    world.advance_to("2026-11-21 00:10");
    let other = world.open_session();
    world.use_units(other, 10);
    world.coach_fails(session, message);
    assert_eq!(world.access().messages_left_today, Some(0));
}

#[test]
fn r_tar_6_two_sessions_cannot_both_take_the_last_unit() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let first = world.open_session();
    let second = world.open_session();
    world.use_units(first, 9);

    let in_first = world.send_without_delivery(first, "mine");
    let in_second = world.send_without_delivery(second, "no, mine");
    world.deliver_all(); // the access machine takes the two requests one at a time

    assert!(world.waits_for_classifier(first, in_first));
    assert_eq!(world.last_item(second), rejected(in_second, limit_reached_until("2026-11-21 00:00")));
}

#[test]
fn r_chat_4_a_second_message_waits_for_the_first() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let session = world.open_session();
    world.send(session, "first");
    assert_eq!(world.try_send(session, "second"), Err("message_in_flight"));
}

#[test]
fn r_chat_4_only_the_owner_writes_to_a_session() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let session = world.open_session();
    let stranger = world.another_user();
    assert_eq!(world.try_send_as(stranger, session, "hi"), Err("not_your_session"));
}

#[test]
fn r_chat_3_r_tar_5_deleting_a_session_that_waits_for_the_coach_gives_the_unit_back() {
    let mut world = World::free_user_at("2026-11-20 10:00");
    let session = world.open_session();
    let message = world.send(session, "hello");
    world.classifier_says(session, message, "ok");
    assert_eq!(world.access().messages_used_today, Some(1));

    world.delete_session(session);
    assert!(world.is_deleted(session));
    assert_eq!(world.access().messages_used_today, Some(0));

    // The late reply is ignored, and the deadline was cancelled with the deletion.
    world.coach_replies(session, message, "Too late.");
    world.advance_to("2026-11-20 10:10");
    assert_eq!(world.access().messages_used_today, Some(0));
}

#[test]
fn r_chat_3_a_deleted_session_takes_no_messages() {
    let mut world = World::confirmed_at("2026-11-20 10:00");
    let session = world.open_session();
    world.delete_session(session);
    assert_eq!(world.try_send(session, "hello"), Err("no_such_session"));
}

#[test]
fn r_chat_7_the_coach_gets_the_profile() {
    let mut world = World::confirmed_at("2026-11-20 10:00");
    world.fill_profile("Anna", &["career", "life", "career"], "Changing jobs this year.");
    let session = world.open_session();
    let message = world.send(session, "hello");
    world.classifier_says(session, message, "ok");

    let prompt = world.last_prompt();
    assert_eq!(prompt.profile_name(), Some("Anna"));
    assert_eq!(prompt.profile_spheres(), ["career", "life"]);
    assert_eq!(prompt.profile_context(), Some("Changing jobs this year."));
}

#[test]
fn r_chat_7_r_prf_2_a_user_who_skipped_onboarding_is_coached_without_a_profile() {
    let mut world = World::confirmed_at("2026-11-20 10:00");
    let session = world.open_session();
    let message = world.send(session, "hello");
    world.classifier_says(session, message, "ok");

    let prompt = world.last_prompt();
    assert_eq!(prompt.profile_name(), None);
    assert!(prompt.profile_spheres().is_empty());
}

#[test]
fn r_chat_7_a_message_takes_the_profile_as_it_was_when_sent() {
    let mut world = World::confirmed_at("2026-11-20 10:00");
    world.rename("Anna");
    let session = world.open_session();
    let message = world.send(session, "hello");
    world.rename("Anya");
    world.classifier_says(session, message, "ok");
    assert_eq!(world.last_prompt().profile_name(), Some("Anna"));

    world.coach_replies(session, message, "Hello, Anna.");
    let next = world.send(session, "again");
    world.classifier_says(session, next, "ok");
    assert_eq!(world.last_prompt().profile_name(), Some("Anya"));
}
