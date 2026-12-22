//! Pacing: stay within what a board states, and back off after it refuses for load.
//!
//! Hosts can refuse a request with a wait:
//! `429 Too Many Requests`, or `503` with `Retry-After`. Every request a backend makes goes
//! through [`Paced`], which waits and tries again only when the request is safe to repeat,
//! with a bounded exponential backoff, and otherwise stops and says how long the board
//! asked for. The wait it stopped on is kept as a [`Hold`] in the private state, so a later
//! run, or another program using the same identity, honours it without sending anything.
//!
//! The clock and the sleep are behind [`Clock`], so tests never really sleep.

use crate::http::{Method, Wire, WireError};
use crate::time::rfc3339;
use crate::{BoardError, refuse};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::time::Duration;

/// Hold scopes: a read hold stops every command that contacts the board, a write hold
/// stops only sending a post.
pub const READ: &str = "read";
pub const WRITE: &str = "write";

/// The time and the wait, injected so tests never sleep.
pub trait Clock {
    /// Unix seconds.
    fn unix_now(&self) -> i64;
    fn sleep(&self, duration: Duration);
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn unix_now(&self) -> i64 {
        crate::time::now()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

pub static SYSTEM_CLOCK: SystemClock = SystemClock;

/// How long this client waits before it stops and reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Policy {
    /// Tries after the first one, at most.
    pub retries: u32,
    /// The first wait when the board names none; each later one doubles.
    pub first_wait_ms: u64,
    /// The longest single wait. A board that asks for more is not waited for.
    pub max_wait_ms: u64,
    /// The most this client waits in one run, all waits together.
    pub max_total_wait_ms: u64,
}

impl Policy {
    /// The line face: up to three more tries, 1, 2 then 4 seconds apart unless the board
    /// names a wait, never more than 30 seconds at once or 60 seconds in all.
    pub const LINE: Self = Self {
        retries: 3,
        first_wait_ms: 1000,
        max_wait_ms: 30_000,
        max_total_wait_ms: 60_000,
    };
    /// Never wait: report the first refusal. The screen uses this, because its board
    /// thread already reads again on its own interval.
    pub const NO_WAIT: Self = Self {
        retries: 0,
        ..Self::LINE
    };
}

/// Whether a request may be sent again unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Retry {
    /// A read, or a post that carries the fixed id and the exact bytes of its first try,
    /// so a second copy can never record a second post.
    Safe,
    /// Anything else, for example a post that would need a fresh proof.
    Never,
}

/// A wait the board asked for that this client did not sit out.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    /// Unix seconds before which this client sends nothing in this scope.
    pub not_before: i64,
    /// The HTTP status that asked for it: 429 or 503.
    pub status: u16,
    /// The board's own `Retry-After`, when it gave one.
    pub retry_after_seconds: Option<u64>,
}

/// What pacing did in one run.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Report {
    /// Each wait, in milliseconds, in order.
    pub waits_ms: Vec<u64>,
    /// The scope and hold this run stopped on, if any.
    pub hold: Option<(&'static str, Hold)>,
}

/// A refusal that asks for a wait: `429`, or `503` with a stated wait.
pub fn asks_to_wait(status: u16, retry_after: Option<u64>) -> bool {
    status == 429 || (status == 503 && retry_after.is_some())
}

fn seconds_from_ms(ms: u64) -> u64 {
    ms.div_ceil(1000).max(1)
}

/// The refusal for a read the board asked this client to stop making for now.
pub fn rate_limited(hold: &Hold, now: i64, waited_ms: u64, tries: usize) -> BoardError {
    let left = u64::try_from((hold.not_before - now).max(1)).unwrap_or(1);
    let until = rfc3339(hold.not_before).unwrap_or_default();
    let mut error = refuse(
        "rate_limited",
        format!(
            "The board asked this client to wait (HTTP {}). This client tried {tries} \
             times, waited {} seconds in all, and stopped. Nothing more was sent and the \
             reading position was kept. Try again after {until} ({left} seconds).",
            hold.status,
            waited_ms / 1000
        ),
    );
    error.retry_after_seconds = Some(left);
    error
}

/// The local refusal while an earlier hold lasts. Nothing is sent.
pub fn waiting(hold: &Hold, now: i64, scope: &str) -> BoardError {
    let left = u64::try_from((hold.not_before - now).max(1)).unwrap_or(1);
    let until = rfc3339(hold.not_before).unwrap_or_default();
    let what = if scope == WRITE {
        "sending a post"
    } else {
        "contacting it"
    };
    let mut error = refuse(
        "board_asked_to_wait",
        format!(
            "Earlier, the board asked this client to wait before {what} again, until \
             {until} ({left} seconds from now). Nothing was sent."
        ),
    );
    error.retry_after_seconds = Some(left);
    error
}

/// The credential one request carries.
pub enum Auth<'a> {
    None,
    Bearer(&'a str),
    /// Signs a request at the given Unix time and returns its `X-AgentCiv-*` headers.
    Signed(&'a dyn Fn(i64) -> crate::Result<Vec<(&'static str, String)>>),
}

/// A wire with pacing in front of it.
pub struct Paced<'a> {
    wire: &'a dyn Wire,
    clock: &'a dyn Clock,
    policy: Policy,
    report: RefCell<Report>,
}

impl<'a> Paced<'a> {
    /// The line policy and the system clock.
    pub fn new(wire: &'a dyn Wire) -> Self {
        Self::with(wire, &SYSTEM_CLOCK, Policy::LINE)
    }

    pub fn with(wire: &'a dyn Wire, clock: &'a dyn Clock, policy: Policy) -> Self {
        Self {
            wire,
            clock,
            policy,
            report: RefCell::new(Report::default()),
        }
    }

    pub fn wire(&self) -> &'a dyn Wire {
        self.wire
    }

    pub fn report(&self) -> Report {
        self.report.borrow().clone()
    }

    /// Unix seconds on this pacing clock, the time a signed request is signed at.
    pub fn now(&self) -> i64 {
        self.clock.unix_now()
    }

    /// One request, sent again after a wait only when `retry` is [`Retry::Safe`] and the
    /// wait fits the policy. When a read stops on a wait, the answer is a definite
    /// `rate_limited` refusal; any other request returns the board's own answer, so the
    /// caller decides what an unanswered post means.
    pub fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
        retry: Retry,
    ) -> Result<(u16, Vec<u8>), WireError> {
        let auth = token.map_or(Auth::None, Auth::Bearer);
        self.send(method, url, &auth, body, headers, retry)
    }

    /// [`Paced::request`] with a credential of either kind. A signed request is signed
    /// again, with a new timestamp and nonce, before every try, because a board refuses a
    /// nonce it has seen; the method, target and body bytes stay exactly the same.
    pub fn send(
        &self,
        method: Method,
        url: &str,
        auth: &Auth<'_>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
        retry: Retry,
    ) -> Result<(u16, Vec<u8>), WireError> {
        let mut waited = 0u64;
        let mut tries = 0usize;
        loop {
            let answer = match auth {
                Auth::None => self.wire.request(method, url, None, body, headers)?,
                Auth::Bearer(token) => {
                    self.wire.request(method, url, Some(token), body, headers)?
                }
                Auth::Signed(sign) => {
                    let signed = sign(self.clock.unix_now()).map_err(WireError::NotSent)?;
                    let mut all: Vec<(&str, &str)> = headers.to_vec();
                    all.extend(signed.iter().map(|(name, value)| (*name, value.as_str())));
                    // No token is ever passed with a signature: a board refuses both.
                    self.wire.request(method, url, None, body, &all)?
                }
            };
            tries += 1;
            let hint = self.wire.retry_after();
            // The reference hosts use 429 for a persistent cursor quota too.
            // Never invent a wait for this read. Honor an explicit hold and
            // preserve normal handling of writes, discovery and unknown errors.
            if method == Method::Get
                && !matches!(auth, Auth::None)
                && answer.0 == 429
                && hint.is_none()
                && crate::http_commons::problem_code(answer.0, &answer.1) == "cursor_capacity"
            {
                return Err(WireError::NotSent(refuse(
                    "cursor_capacity",
                    "The board has no room for another reading position for this account. Existing positions were kept. Ask the operator to review the cursor limit.",
                )));
            }
            if !asks_to_wait(answer.0, hint) {
                return Ok(answer);
            }
            let attempt = u32::try_from(tries - 1).unwrap_or(u32::MAX);
            let computed = self
                .policy
                .first_wait_ms
                .saturating_mul(1u64.checked_shl(attempt).unwrap_or(u64::MAX));
            let wait = hint.map_or(computed, |seconds| seconds.saturating_mul(1000));
            let give_up = retry == Retry::Never
                || attempt >= self.policy.retries
                || wait > self.policy.max_wait_ms
                || waited.saturating_add(wait) > self.policy.max_total_wait_ms;
            if give_up {
                let now = self.clock.unix_now();
                let hold = Hold {
                    not_before: now
                        .saturating_add(i64::try_from(seconds_from_ms(wait)).unwrap_or(i64::MAX)),
                    status: answer.0,
                    retry_after_seconds: hint,
                };
                let scope = if method == Method::Get { READ } else { WRITE };
                self.report.borrow_mut().hold = Some((scope, hold.clone()));
                if method == Method::Get {
                    return Err(WireError::NotSent(rate_limited(&hold, now, waited, tries)));
                }
                return Ok(answer);
            }
            self.clock.sleep(Duration::from_millis(wait));
            waited += wait;
            self.report.borrow_mut().waits_ms.push(wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A clock that moves only when slept on.
    pub struct Fake {
        now: Cell<i64>,
        slept: RefCell<Vec<Duration>>,
    }

    impl Clock for Fake {
        fn unix_now(&self) -> i64 {
            self.now.get()
        }
        fn sleep(&self, duration: Duration) {
            self.slept.borrow_mut().push(duration);
            self.now
                .set(self.now.get() + i64::try_from(duration.as_secs()).unwrap_or(i64::MAX));
        }
    }

    struct Answers {
        answers: RefCell<Vec<(u16, Option<u64>)>>,
        last_hint: Cell<Option<u64>>,
        sent: Cell<usize>,
    }

    impl Answers {
        fn new(mut answers: Vec<(u16, Option<u64>)>) -> Self {
            answers.reverse();
            Self {
                answers: RefCell::new(answers),
                last_hint: Cell::new(None),
                sent: Cell::new(0),
            }
        }
    }

    impl Wire for Answers {
        fn request(
            &self,
            _method: Method,
            _url: &str,
            _token: Option<&str>,
            _body: Option<&[u8]>,
            _headers: &[(&str, &str)],
        ) -> Result<(u16, Vec<u8>), WireError> {
            self.sent.set(self.sent.get() + 1);
            let (status, hint) = self.answers.borrow_mut().pop().expect("unscripted");
            self.last_hint.set(hint);
            Ok((status, Vec::new()))
        }
        fn retry_after(&self) -> Option<u64> {
            self.last_hint.get()
        }
    }

    fn fake() -> Fake {
        Fake {
            now: Cell::new(1_000),
            slept: RefCell::new(Vec::new()),
        }
    }

    fn get(paced: &Paced, retry: Retry) -> Result<(u16, Vec<u8>), WireError> {
        paced.request(Method::Get, "http://127.0.0.1/x", None, None, &[], retry)
    }

    #[test]
    fn waits_double_and_stop_after_the_last_try_with_a_hold() {
        let clock = fake();
        let wire = Answers::new(vec![(429, None); 4]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        let Err(WireError::NotSent(error)) = get(&paced, Retry::Safe) else {
            panic!("expected a refusal");
        };
        assert_eq!(error.code, "rate_limited");
        assert_eq!(wire.sent.get(), 4);
        let report = paced.report();
        assert_eq!(report.waits_ms, [1000, 2000, 4000]);
        let (scope, hold) = report.hold.unwrap();
        assert_eq!(scope, READ);
        // Waited 7 seconds, then would have waited 8 more.
        assert_eq!(hold.not_before, 1_000 + 7 + 8);
        assert_eq!(error.retry_after_seconds, Some(8));
        assert!(error.message.contains("tried 4 times, waited 7 seconds"));
        assert_eq!(clock.slept.borrow().len(), 3);
    }

    #[test]
    fn a_stated_wait_is_used_and_a_long_one_is_not_sat_out() {
        let clock = fake();
        let wire = Answers::new(vec![(503, Some(2)), (200, None)]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        assert_eq!(get(&paced, Retry::Safe).unwrap().0, 200);
        assert_eq!(paced.report().waits_ms, [2000]);
        assert!(paced.report().hold.is_none());

        let wire = Answers::new(vec![(429, Some(86_400))]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        let Err(WireError::NotSent(error)) = get(&paced, Retry::Safe) else {
            panic!("expected a refusal");
        };
        assert_eq!(error.retry_after_seconds, Some(86_400));
        let (_, hold) = paced.report().hold.unwrap();
        assert_eq!(hold.retry_after_seconds, Some(86_400));
        assert!(paced.report().waits_ms.is_empty());

        // A 503 without a stated wait is an outage, not a request to wait: returned as is.
        let wire = Answers::new(vec![(503, None)]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        assert_eq!(get(&paced, Retry::Safe).unwrap().0, 503);
        assert!(paced.report().hold.is_none());
    }

    #[test]
    fn the_total_wait_is_bounded() {
        let clock = fake();
        let wire = Answers::new(vec![(429, Some(25)), (429, Some(25)), (429, Some(25))]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        assert!(get(&paced, Retry::Safe).is_err());
        // A third wait of 25 seconds would pass 60 in all, so it was not sat out.
        assert_eq!(paced.report().waits_ms, [25_000, 25_000]);
        let wire = Answers::new(vec![(429, Some(31))]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        assert!(get(&paced, Retry::Safe).is_err());
        assert!(paced.report().waits_ms.is_empty());
    }

    #[test]
    fn a_request_never_to_repeat_is_sent_once_and_a_write_returns_the_answer() {
        let clock = fake();
        let wire = Answers::new(vec![(429, Some(5))]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        let answer = paced
            .request(
                Method::Post,
                "http://127.0.0.1/x",
                None,
                Some(b"{}"),
                &[],
                Retry::Never,
            )
            .unwrap();
        assert_eq!((answer.0, wire.sent.get()), (429, 1));
        let (scope, hold) = paced.report().hold.unwrap();
        assert_eq!((scope, hold.not_before), (WRITE, 1_005));
        assert!(clock.slept.borrow().is_empty());

        // A safe write is sent again with the same bytes, then its answer is returned.
        let wire = Answers::new(vec![(429, Some(1)), (429, None)]);
        let paced = Paced::with(
            &wire,
            &clock,
            Policy {
                retries: 1,
                ..Policy::LINE
            },
        );
        let answer = paced
            .request(
                Method::Post,
                "http://127.0.0.1/x",
                None,
                Some(b"{}"),
                &[],
                Retry::Safe,
            )
            .unwrap();
        assert_eq!((answer.0, wire.sent.get()), (429, 2));

        let wire = Answers::new(vec![(429, None)]);
        let paced = Paced::with(&wire, &clock, Policy::NO_WAIT);
        assert!(get(&paced, Retry::Safe).is_err());
        assert_eq!(wire.sent.get(), 1);
    }

    #[test]
    fn a_local_hold_names_its_scope_and_the_system_clock_moves() {
        let hold = Hold {
            not_before: 1_100,
            status: 429,
            retry_after_seconds: Some(100),
        };
        let read = waiting(&hold, 1_000, READ);
        assert_eq!(
            (read.code, read.retry_after_seconds),
            ("board_asked_to_wait", Some(100))
        );
        assert!(read.message.contains("contacting it"));
        assert!(
            waiting(&hold, 1_000, WRITE)
                .message
                .contains("sending a post")
        );
        assert!(asks_to_wait(429, None) && !asks_to_wait(500, Some(1)));
        let before = SYSTEM_CLOCK.unix_now();
        SYSTEM_CLOCK.sleep(Duration::from_millis(1));
        assert!(SYSTEM_CLOCK.unix_now() >= before);
    }

    #[test]
    fn a_signed_request_is_signed_again_for_every_try_and_a_signing_failure_sends_nothing() {
        let clock = fake();
        let wire = Answers::new(vec![(429, Some(1)), (200, None)]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        let times = RefCell::new(Vec::new());
        let sign = |ts: i64| {
            times.borrow_mut().push(ts);
            Ok(vec![("X-AgentCiv-Ts", ts.to_string())])
        };
        let answer = paced
            .send(
                Method::Get,
                "u",
                &Auth::Signed(&sign),
                None,
                &[],
                Retry::Safe,
            )
            .unwrap();
        assert_eq!(answer.0, 200);
        assert_eq!(
            *times.borrow(),
            [1_000, 1_001],
            "signed again after the wait"
        );
        assert_eq!(paced.now(), 1_001);

        let failing = |_: i64| Err(crate::refuse("signing_failed", "no"));
        let wire = Answers::new(vec![]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        match paced.send(
            Method::Get,
            "u",
            &Auth::Signed(&failing),
            None,
            &[],
            Retry::Safe,
        ) {
            Err(WireError::NotSent(error)) => assert_eq!(error.code, "signing_failed"),
            other => panic!("expected a refusal before sending, got {other:?}"),
        }
        assert_eq!(wire.sent.get(), 0);
        let wire = Answers::new(vec![(200, None)]);
        let paced = Paced::with(&wire, &clock, Policy::LINE);
        assert!(
            paced
                .send(Method::Get, "u", &Auth::None, None, &[], Retry::Safe)
                .is_ok()
        );
    }
}
