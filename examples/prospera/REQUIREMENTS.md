# Requirements: coaching service backend (experiment)

This is the specification for the first human-kernel experiment. It is a subset of a real product: a web service with an AI coach, a goal tree and a freemium tariff. Only the parts with business decisions are kept. Read `AGENTS.md` before writing code.

## How to read this document

- Every rule has an ID such as `R-TAR-2`. Kernel code cites these IDs (`AGENTS.md`, "Rule IDs"). Do not invent new IDs.
- Rules marked **[A]** are assumptions added for the experiment where the product document was silent or vague. Implement them as written; they are as binding as the others.
- If something is not covered here, do not decide it yourself. Follow "When a rule is missing" in `AGENTS.md`.
- The work is split into three stages. Finish and test a stage before starting the next one.

## Out of scope

Do not build any of the following:

- UI, landing page, SEO, blog, newsletter, Telegram bot, analytics counters.
- A real language model, risk classifier, payment provider, fiscal (receipt) service or email delivery. Use fake adapters (section "Fakes").
- Response streaming: a coach reply is delivered as one message.
- Session search and rename, goal drag-and-drop and archive, promo codes, data export, sign-in via Telegram.
- Hosting, encryption at rest, backups, monitoring, load testing.

## Common rules

- **R-COM-1.** Money is an integer number of kopecks. The subscription price is 24900 kopecks (249.00 RUB). No floating point anywhere.
- **R-COM-2.** All instants are stored in UTC. Business calendar days and times of day use Moscow time, a fixed offset of UTC+03:00 with no daylight saving.
- **R-COM-3.** The current time is an input. Tests control it; no code reads the system clock except the shell's clock adapter.
- **R-COM-4.** Coaching spheres are exactly four: `business`, `career`, `life`, `general`.
- **R-COM-5.** Actors are `user` and `admin`. An admin is an account whose email is in the admin list given in configuration. **[A]**

---

## Stage 1: accounts, tariff and chat

### Accounts

- **R-ACC-1.** Registration takes an email, a password and a consent flag for personal data processing. Without consent the registration is rejected. The consent record stores the consent document version and the acceptance instant. The current consent document version is `2026-11-01`. **[A: version value]** Before registration the user is told that admins can read the messages of their sessions, both theirs and the coach's (R-ADM-3); the consent covers this notice.
- **R-ACC-2.** The email is normalized by trimming whitespace and lowercasing. Two accounts cannot have the same normalized email. **[A]**
- **R-ACC-3.** A password has 8 to 128 characters. **[A]**
- **R-ACC-4.** A new account is `unconfirmed`. A confirmation email with a single-use token is sent. The token is valid for 24 hours. **[A: 24 hours]** Confirming with a valid token makes the account `confirmed`. An expired or used token is rejected.
- **R-ACC-5.** The user can request a new confirmation email no earlier than 60 seconds after the previous one. **[A: 60 seconds]** A new token invalidates all previous confirmation tokens.
- **R-ACC-6.** Login takes an email, a password and a "remember me" flag. A successful login issues an access token that lives 30 days with "remember me" and 24 hours without it. **[A: lifetimes]** Unconfirmed accounts can log in.
- **R-ACC-7.** Brute-force protection: after 5 consecutive failed logins for the same normalized email within 15 minutes, logins for that email are locked for 15 minutes from the fifth failure. During the lock a correct password is rejected too. A successful login resets the failure count. Failures for an email without an account are counted the same way, and the response for an unknown email is the same as for a wrong password. **[A: all values]**
- **R-ACC-8.** Password reset: the user requests a reset by email. The response is the same whether or not the account exists. If it exists, a reset email with a single-use token valid for 60 minutes is sent. A new request invalidates previous reset tokens and is allowed no earlier than 60 seconds after the previous one. A successful reset invalidates all access tokens of the account and clears the brute-force lock. **[A: all values]**
- **R-ACC-9.** Account deletion: the user deletes their account. Subscription auto-renewal stops immediately without a refund. Profile, sessions, messages, plans, goals and feedback are deleted. Payment and receipt records are kept for accounting, linked to the account key but without email or name. A deleted account cannot log in, and its email can be registered again. **[A: retention of payments]**

### Profile and onboarding

- **R-PRF-1.** Profile fields: name (1 to 50 characters), spheres (any subset of the four, possibly empty), context (free text up to 300 characters). **[A: name length]**
- **R-PRF-2.** Onboarding has three steps in order: name, spheres, context. Each step can be skipped. A skipped field stays empty. The user can change any profile field later.

### Tariff

The user's access to the coach is defined by one of three regimes: trial, subscription, free.

- **R-TAR-1.** Trial: 72 hours of unlimited messages, starting at the moment of email confirmation. **[A: start at confirmation, counted in hours]** Before confirmation there is no access. The remaining trial time is shown to the user.
- **R-TAR-2.** Free regime: after the trial, without an active subscription, the user may send 10 messages per Moscow calendar day. The counter resets at 00:00 Moscow time. The user sees how many messages are used and left, and when the counter resets.
- **R-TAR-3.** Messages sent during the trial do not count toward the daily limit, even on the day the trial ends. **[A]**
- **R-TAR-4.** The daily limit is per user across all their sessions.
- **R-TAR-5.** A message reserves one unit of the daily limit when it is accepted. The unit is released if the message is classified as a crisis (R-CHAT-5) or the coach fails to reply (R-CHAT-6). A released unit goes back to the day it was reserved on. If that day has already ended, the release has no effect on the new day. **[A]**
- **R-TAR-6.** The limit holds under concurrency: if a user has 9 units used and sends two messages at the same time, exactly one is accepted.
- **R-TAR-7.** When the limit is exhausted, a message is rejected with reason `daily_limit_reached` and the next reset instant.
- **R-TAR-8.** When a subscription ends, the free counter starts empty for the rest of that day: neither messages sent under the subscription nor free messages sent before it count.

### Subscription

- **R-SUB-1.** The subscription gives unlimited messages for a monthly period. Its states: `none`, `pending_payment`, `active`, `cancelling`, `past_due`, `expired`. `expired` behaves like `none` for access and for starting a new subscription.
- **R-SUB-2.** Checkout requires a confirmed email; without it the checkout is rejected. From `none` or `expired` the user starts a checkout. The service creates a payment for 24900 kopecks at the payment provider, and the subscription becomes `pending_payment`. Starting a checkout in `pending_payment` returns the existing payment. Starting it in `active`, `cancelling` or `past_due` is rejected.
- **R-SUB-3.** A pending payment expires 30 minutes after creation, and the subscription returns to `none`. **[A]** If a success webhook for that payment arrives after the expiry, the payment is still accepted and the subscription is activated, because the money has been taken. **[A]**
- **R-SUB-4.** On a success webhook for the current payment the subscription becomes `active`. The period starts at the payment instant. Subscribing during the trial ends the trial. **[A]**
- **R-SUB-5.** A period ends on the anchor day of the next month at the same Moscow time of day as the first payment. The anchor day is the Moscow calendar day of the first payment. If the next month has no such day, the period ends on its last day. The anchor stays the same for later periods: first payment January 31 → periods end February 28 (or 29), March 31, April 30. **[A]**
- **R-SUB-6.** Auto-renewal: at the end of a period of an `active` subscription, a renewal payment is charged. On success the next period starts at the old period end. On failure the subscription becomes `past_due`.
- **R-SUB-7.** In `past_due` the user keeps unlimited access. The renewal payment is retried 24, 48 and 72 hours after the period end. On a successful retry the subscription becomes `active`, and the next period starts at the old period end. After the third failed retry the subscription becomes `expired`. **[A]**
- **R-SUB-8.** Cancellation: in `active` the user can cancel auto-renewal. The subscription becomes `cancelling` and keeps access until the period end, then becomes `expired` without charging. In `cancelling`, before the period end, the user can resume, and the subscription becomes `active` again. In `past_due` a cancellation stops the retries and makes the subscription `expired` immediately. **[A: past_due]**
- **R-SUB-9.** Webhooks are idempotent by provider payment ID. A repeated webhook for an already processed payment is ignored. A webhook for an unknown payment ID is ignored and logged.
- **R-SUB-10.** If a success webhook has an amount other than 24900 kopecks or a currency other than RUB, the payment is marked `disputed`, the subscription does not change, and admins are alerted. **[A]**
- **R-SUB-11.** For every accepted successful payment, exactly one receipt is requested from the fiscal service.
- **R-SUB-12.** The user sees their payment history: amount, status (`succeeded`, `failed`, `disputed`), instant.
- **R-SUB-13.** A failed webhook for an initial (not renewal) payment returns the subscription to `none`. The user can start a new checkout.

### Chat

- **R-CHAT-1.** A session belongs to one user and has one sphere chosen at creation. Session states: `open`, `ending`, `closed`.
- **R-CHAT-2.** The session list shows the user's sessions grouped by the Moscow calendar date of creation, newest first. Group labels: `today`, `yesterday`, or the date. **[A]**
- **R-CHAT-3.** The user can delete their own session in any state. Deleting removes its messages and plan. Plan steps linked to the goal tree stay in the tree as standalone steps (R-GOAL-6). A scheduled reminder for the plan is cancelled.
- **R-CHAT-4.** Sending a message requires all of: the account is confirmed; the session is the user's and `open`; the session has no message waiting for a coach reply; the tariff allows it (R-TAR, R-SUB). Message length is 1 to 4000 characters. **[A: length, one message in flight]**
- **R-CHAT-5.** Every accepted message is first checked by the risk classifier. If the result is `crisis`, the coach model is not called. The reply is the fixed help message with crisis service contacts, and the session continues. A crisis message does not use the daily limit (R-TAR-5).
- **R-CHAT-6.** Otherwise the coach model is called with the coach context (R-CHAT-7). If the model fails, the message is marked `failed` and the reserved unit is released. The user can retry a failed message; a retry is a new acceptance and reserves a unit again.
- **R-CHAT-7.** The coach context consists of: the profile (name, spheres, context); the goal tree (titles and progress); summaries of the user's 5 most recently closed sessions, newest first; the messages of the current session. **[A: 5 sessions]** Nothing else is sent to the model. The messages of the current session are the user's text of every message, including crisis, rejected and failed ones, and the coach replies. The fixed crisis help message and status marks are not sent.
- **R-CHAT-8.** The risk classifier and then the coach model each have 300 seconds to answer. A message with no answer in time is marked `failed` as in R-CHAT-6, and its unit is released. A late answer is ignored.

---

## Stage 2: session plans and goal tree

### Session plan

- **R-PLAN-1.** The user ends an `open` session. The session becomes `ending`, and the model is asked for a summary and a plan in a structured format.
- **R-PLAN-2.** A valid plan has 2 or 3 steps. Each step has a title of 1 to 120 characters and a "why" text of 1 to 500 characters. The return date is a Moscow calendar date from tomorrow to 90 days ahead, inclusive. **[A: lengths, date range]**
- **R-PLAN-3.** If the model fails or returns an invalid plan, the session returns to `open` and the user can end it again. On a valid plan the session becomes `closed` with the plan and the summary.
- **R-PLAN-4.** The user can mark plan steps done and undone.
- **R-PLAN-5.** The user can move the return date within the R-PLAN-2 range, counted from the day of the change. The reminder is rescheduled.
- **R-PLAN-6.** Reminder: at 10:00 Moscow time on the return date an email reminder is sent if the plan has at least one undone step. A plan gets at most one reminder. No reminder for a deleted session or a deleted account. **[A: time, conditions]**

### Goal tree

- **R-GOAL-1.** The tree has three fixed levels: goal → subgoal → step. A goal has a sphere and a title of 1 to 120 characters. **[A: length]**
- **R-GOAL-2.** The user creates their own goals or adds a suggested goal from the catalog for a sphere. Adding copies the catalog goal into the user's tree. The catalog is static data in the kernel; use two placeholder goals per sphere.
- **R-GOAL-3.** Steps are done or not done. Subgoal progress = done steps / all steps of the subgoal. Goal progress = done steps / all steps across its subgoals. Progress is shown as an integer percent rounded down. With no steps, progress is 0%.
- **R-GOAL-4.** A subgoal or goal is completed when it has at least one step and all its steps are done. Adding an undone step or unmarking a step makes it not completed again. Completion is never set by hand.
- **R-GOAL-5.** A coach reply may contain suggested subgoals for an existing goal of the user. A suggestion stays pending until the user accepts it (it becomes a subgoal) or declines it (it is removed). Suggestions for a deleted goal are removed.
- **R-GOAL-6.** The user can link a plan step to a subgoal. A linked step is one step: marking it done in the plan or in the tree marks it done in both. If the session is deleted, the step stays in the tree as a standalone step.
- **R-GOAL-7.** Deleting a goal deletes its subgoals and steps. Plan steps linked to them stay in their plans, unlinked.
- **R-GOAL-8.** The tree can be filtered by sphere.

---

## Stage 3: feedback and admin

### Feedback

- **R-FB-1.** The user can submit feedback at any time: a rating from 1 to 5 and an optional comment up to 2000 characters. **[A: comment length]** Multiple submissions are allowed.
- **R-FB-2.** The user can rate a coach reply in their own sessions as `useful` or `not_useful`. One rating per reply; it can be changed. The fixed crisis help message cannot be rated. **[A]**

### Admin

- **R-ADM-1.** Only admins can use admin functions (R-COM-5).
- **R-ADM-2.** The admin sees the user list (email, registration instant, confirmed or not, subscription state) and all feedback.
- **R-ADM-3.** The admin can read the messages of every session: the user's messages, the coach replies and the crisis help message. The user is told about this at registration (R-ACC-1). The admin cannot read users' plans or goals. **[A: plans and goals]**
- **R-ADM-4.** Metrics for a period of Moscow calendar dates `[from, to)`:
  - registered users: accounts registered in the period;
  - confirmed users: accounts confirmed in the period;
  - sessions: sessions created in the period;
  - new paying users: accounts whose first accepted successful payment is in the period;
  - revenue: sum of accepted successful payments in the period, in kopecks;
  - conversion: new paying users / registered users, in tenths of a percent rounded down. With zero registered users, conversion is `not_available`.

  Deleted accounts and their sessions are excluded from all metrics. **[A]**

---

## Interface and environment

- **HTTP JSON API.** Choose endpoints yourself. An error response is `{"error": {"code": "<snake_case>", "message": "<English text>"}}`. Rejection codes come from the kernel's rejection reasons.
- **Authentication.** A bearer access token from login (R-ACC-6). Token storage and checking are infrastructure.
- **Message IDs.** The service issues the ID of a message when it accepts the message and returns it in the response. Clients never choose message IDs.
- **Storage.** SQLite.
- **Language.** All program output is in English: API messages, logs, emails, the crisis help message.

## Fakes

Each external service is a trait in the shell with a fake implementation used in tests:

- **Coach model:** returns scripted replies, plans and suggested subgoals, or a failure.
- **Risk classifier:** returns `crisis` if the message contains `[crisis]`, otherwise `ok`.
- **Payment provider:** creates payments and returns their IDs. Tests deliver webhooks through a test-only endpoint.
- **Fiscal service:** records receipt requests.
- **Email:** records outgoing emails in a table that tests can read.
- **Clock:** returns the time set by the test.

## Done criteria for each stage

- Every rule of the stage is implemented, and kernel elements cite its ID.
- Every rule has at least one business scenario test (`AGENTS.md`, "Tests").
- Main flows of the stage have HTTP-level tests with fakes and a controlled clock.
- All checks in `AGENTS.md`, "Before you finish", pass.
