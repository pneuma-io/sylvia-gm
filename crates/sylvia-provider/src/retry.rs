//! Retry timing and the one retry policy every provider request uses.

use crate::error::{ErrorKind, ProviderResult};
use crate::provider::ChunkStream;
use crate::types::RetryConfig;
use std::future::Future;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The delay a `Retry-After` header asks for, from now: seconds, or an HTTP date (RFC 9110).
/// Anything else, and a negative or non-finite delay, is `None`, so no delay is invented.
pub fn retry_after_seconds(value: Option<&str>) -> Option<f64> {
    retry_after_seconds_at(value, now_micros())
}

/// [`retry_after_seconds`] with "now" in microseconds since the Unix epoch.
pub fn retry_after_seconds_at(value: Option<&str>, now_micros: i64) -> Option<f64> {
    let value = value?.trim();
    let delay = match value.parse::<f64>() {
        Ok(seconds) => seconds,
        Err(_) => {
            let deadline = httpdate::parse_http_date(value).ok()?.duration_since(UNIX_EPOCH).ok()?;
            (i128::try_from(deadline.as_micros()).ok()? - i128::from(now_micros)) as f64 / 1e6
        }
    };
    (delay.is_finite() && delay >= 0.0).then_some(delay)
}

/// Now, in seconds since the Unix epoch.
pub(crate) fn now_seconds() -> i64 {
    now_micros() / 1_000_000
}

fn now_micros() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_micros()).unwrap_or(i64::MAX)
}

/// `text` as a number the way Python's `float()` reads it, `None` where it raises.
pub fn python_float(text: &str) -> Option<f64> {
    sylvia_base::text::parse_float(text).ok()
}

/// The wait before retry `attempt`: a valid server delay as it is; otherwise exponential backoff
/// capped at `max_delay`, plus up to 25% random jitter.
pub fn build_delay(attempt: u32, config: &RetryConfig, retry_after: Option<f64>) -> f64 {
    build_delay_with(attempt, config, retry_after, random_unit())
}

/// [`build_delay`] with the uniform sample in `[0, 1)` supplied.
pub fn build_delay_with(attempt: u32, config: &RetryConfig, retry_after: Option<f64>, unit: f64) -> f64 {
    if let Some(retry_after) = retry_after {
        if retry_after.is_finite() && retry_after >= 0.0 {
            return retry_after;
        }
    }
    let exponent = f64::from(attempt) - 1.0;
    let delay = (config.base_delay * config.backoff_multiplier.powf(exponent)).min(config.max_delay);
    let jitter = (delay * 0.25) * unit;
    delay + jitter
}

fn random_unit() -> f64 {
    let mut bytes = [0u8; 8];
    if getrandom::getrandom(&mut bytes).is_err() {
        return 0.5;
    }
    // 53 random bits: every value in [0, 1) an f64 can hold evenly.
    (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64
}

/// The most times a timed-out request is retried, within `max_retries`: OpenCode's
/// `MAX_TIMEOUT_RETRIES` (`model-retry.ts`). Each timeout is a long silence already.
pub const MAX_TIMEOUT_RETRIES: u32 = 3;

/// How long an unreachable network or server name is retried, in seconds of waiting, without
/// using `max_retries`: OpenCode's `UNREACHABLE_WINDOW` (one hour), so a dropped Wi-Fi or a
/// sleeping laptop resumes the turn instead of failing it. It is also the most a request waits, all
/// told, because a service's `Retry-After` asks it to.
pub const UNREACHABLE_WINDOW_SECONDS: f64 = 3_600.0;

/// The longest wait between retries while the network is unreachable: OpenCode's
/// `UNREACHABLE_GAP_MAX` (30 s).
pub const UNREACHABLE_GAP_SECONDS: f64 = 30.0;

/// Run `call` under the retry policy.
///
/// Authentication errors and anything not retryable propagate at once. Rate limits and a busy
/// service ([`ProviderError::busy`](crate::error::ProviderError::busy)) use their
/// `retry_after`; timeouts and connection errors use backoff (and a connection error's own
/// `retry_after`). After `max_retries` retries, or [`MAX_TIMEOUT_RETRIES`] timeouts, the last
/// error is returned. An unreachable network is retried for [`UNREACHABLE_WINDOW_SECONDS`]
/// besides.
pub async fn retry_with_backoff<T, F, Fut>(config: &RetryConfig, call: F) -> ProviderResult<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ProviderResult<T>>,
{
    retry_with_backoff_sleeping(config, call, |delay| {
        tokio::time::sleep(Duration::from_secs_f64(delay.max(0.0)))
    })
    .await
}

/// [`retry_with_backoff`] with the wait supplied, so tests can observe each delay.
pub async fn retry_with_backoff_sleeping<T, F, Fut, S, SleepFut>(
    config: &RetryConfig,
    mut call: F,
    mut sleep: S,
) -> ProviderResult<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ProviderResult<T>>,
    S: FnMut(f64) -> SleepFut,
    SleepFut: Future<Output = ()>,
{
    let mut retries = Retries::new(config);
    loop {
        let error = match call().await {
            Ok(value) => {
                retries.recovered();
                return Ok(value);
            }
            Err(error) => error,
        };
        let Some(delay) = retries.wait_after(&error) else {
            retries.recovered();
            return Err(error);
        };
        sleep(delay).await;
    }
}

/// Why Sylvia is waiting to try a request again, as the player is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryReason {
    /// The network or the provider's server cannot be reached.
    Unreachable,
    /// The provider asked Sylvia to slow down, or is too busy to answer.
    RateLimited,
    /// The request failed or timed out in a way that may pass.
    Failed,
}

impl RetryReason {
    /// The reason's stable name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::RateLimited => "rate_limited",
            Self::Failed => "failed",
        }
    }
}

/// A wait that a player is told the end of: one a service asked for, of this many seconds or more.
pub const TOLD_WAIT_SECONDS: f64 = 60.0;

/// One wait before a request is tried again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryWait {
    pub reason: RetryReason,
    /// When the request is tried again, in seconds since the Unix epoch, for a service that asked for
    /// [`TOLD_WAIT_SECONDS`] or more.
    pub again_at: Option<i64>,
}

impl RetryWait {
    /// A wait for `reason` that takes `seconds`.
    pub fn new(reason: RetryReason, seconds: f64) -> Self {
        let told = reason == RetryReason::RateLimited && seconds >= TOLD_WAIT_SECONDS;
        Self { reason, again_at: told.then(|| now_seconds().saturating_add(seconds.ceil() as i64)) }
    }
}

/// What a request's caller is told about its retries: `Some` before each wait, `None` once the
/// request goes on or gives up.
pub type RetryNotice = std::sync::Arc<dyn Fn(Option<RetryWait>) + Send + Sync>;

tokio::task_local! {
    static RETRY_NOTICE: RetryNotice;
}

/// Run `future` with `notice` told of every retry wait inside it, so the player sees that
/// Sylvia is retrying instead of a silent wait.
pub async fn with_retry_notice<F: Future>(notice: RetryNotice, future: F) -> F::Output {
    RETRY_NOTICE.scope(notice, future).await
}

fn notify(wait: Option<RetryWait>) {
    let _ = RETRY_NOTICE.try_with(|notice| notice(wait));
}

/// The wait before a retry, given in seconds; tests supply one that returns at once.
pub type RetrySleep = std::sync::Arc<dyn Fn(f64) -> crate::provider::BoxFuture<'static, ()> + Send + Sync>;

/// A runtime's own retry wait inside one attempt (Claude Code retries a request itself before it
/// reports a failure), shown to the player as Sylvia's waits are. The notice ends when the
/// runtime goes on, and when the attempt ends however it ends, a failure or a Stop included, so
/// no "retrying" is left behind.
#[derive(Default)]
pub struct RuntimeRetries {
    shown: bool,
}

impl RuntimeRetries {
    /// The runtime is waiting to retry, for `reason` and as many `seconds`.
    pub fn waiting(&mut self, reason: RetryReason, seconds: f64) {
        self.shown = true;
        notify(Some(RetryWait::new(reason, seconds)));
    }

    /// The runtime went on: any wait shown ends.
    pub fn went_on(&mut self) {
        if std::mem::take(&mut self.shown) {
            notify(None);
        }
    }
}

impl Drop for RuntimeRetries {
    fn drop(&mut self) {
        self.went_on();
    }
}

/// One request's retries under the policy: which failures wait, for how long, and when to stop.
/// A provider that runs its own attempts (the ChatGPT and Claude runtimes) keeps one for the
/// request and asks it after each failed attempt. Dropped mid-wait (a Stop), it ends the wait
/// shown to the player.
pub struct Retries<'a> {
    config: &'a RetryConfig,
    attempt: u32,
    timeouts: u32,
    unreachable_tries: u32,
    unreachable_waited: f64,
    /// The waits a service asked for so far, in seconds.
    asked_waited: f64,
    waiting: bool,
    /// Whether the whole request is held to [`UNREACHABLE_WINDOW_SECONDS`].
    bounded: bool,
    /// The request's attempts ([`Self::spent`]) and waits so far, in seconds.
    spent: f64,
}

impl<'a> Retries<'a> {
    /// No retries yet, under `config`.
    pub fn new(config: &'a RetryConfig) -> Self {
        Self {
            config,
            attempt: 1,
            timeouts: 0,
            unreachable_tries: 0,
            unreachable_waited: 0.0,
            asked_waited: 0.0,
            waiting: false,
            bounded: false,
            spent: 0.0,
        }
    }

    /// Retries for a runtime that already retries inside each attempt (Claude Code): the time
    /// each failed attempt took ([`Self::spent`]) and every wait count toward one limit of
    /// [`UNREACHABLE_WINDOW_SECONDS`] for the whole request, whatever the failure, so the
    /// runtime's own retries come first and Sylvia's sit on top within the hour. The
    /// `max_retries` and [`MAX_TIMEOUT_RETRIES`] limits still apply within it, and no wait runs
    /// past it, so no attempt starts after it.
    pub fn bounded(config: &'a RetryConfig) -> Self {
        Self { bounded: true, ..Self::new(config) }
    }

    /// Count `seconds` that an attempt took toward the request's time.
    pub fn spent(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 {
            self.spent += seconds;
        }
    }

    /// The wait before trying again after `error`, or `None` to give up with it.
    ///
    /// Authentication errors, a refused request and anything not retryable give up at once. Rate limits and a busy
    /// service ([`ProviderError::busy`](crate::error::ProviderError::busy)) use their
    /// `retry_after`; timeouts and connection errors use backoff (and a connection error's own
    /// `retry_after`). After `max_retries` retries, or [`MAX_TIMEOUT_RETRIES`] timeouts, the
    /// request gives up. An unreachable network is retried for [`UNREACHABLE_WINDOW_SECONDS`]
    /// besides. One whose service asks for more waiting than that gives up at once, so the player reads
    /// why and can go on another way. A runtime on this machine that could not be found or started
    /// ([`ProviderError::local_runtime`](crate::error::ProviderError::local_runtime)) is not
    /// waited for: waiting does not install or start it.
    ///
    /// A wait is reported to the request's [`RetryNotice`]; [`Self::recovered`] ends it.
    pub fn wait_after(&mut self, error: &crate::error::ProviderError) -> Option<f64> {
        if error.is(ErrorKind::Authentication) || error.request_refused.is_some() || error.local_runtime {
            return None;
        }
        let rate_limited = error.busy || error.is(ErrorKind::RateLimit);
        if !rate_limited && !error.is(ErrorKind::Timeout) && !error.is(ErrorKind::Connection) {
            return None;
        }
        // A bounded request starts no attempt after its hour.
        let (bounded, spent) = (self.bounded, self.spent);
        let past_the_hour = move |delay: f64| {
            let past = bounded && spent + delay >= UNREACHABLE_WINDOW_SECONDS;
            if past {
                crate::log::warning("The request has been retried for an hour; giving up");
            }
            past
        };
        if error.unreachable && self.unreachable_waited < UNREACHABLE_WINDOW_SECONDS {
            self.unreachable_tries += 1;
            let gaps = RetryConfig { max_delay: UNREACHABLE_GAP_SECONDS, ..self.config.clone() };
            let delay = build_delay(self.unreachable_tries, &gaps, None).min(UNREACHABLE_GAP_SECONDS);
            if past_the_hour(delay) {
                return None;
            }
            self.unreachable_waited += delay;
            crate::log::warning(&format!("The network is unreachable, retrying in {delay:.1}s"));
            return Some(self.waits(RetryReason::Unreachable, delay));
        }
        if error.is(ErrorKind::Timeout) {
            self.timeouts += 1;
        }
        if self.attempt > self.config.max_retries || self.timeouts > MAX_TIMEOUT_RETRIES {
            return None;
        }
        let attempt = self.attempt;
        let attempts = self.config.max_retries + 1;
        let delay = build_delay(attempt, self.config, error.retry_after);
        if past_the_hour(delay) {
            return None;
        }
        if error.retry_after.is_some() {
            if self.asked_waited + delay > UNREACHABLE_WINDOW_SECONDS {
                crate::log::warning("The service asks for a wait of more than an hour; giving up");
                return None;
            }
            self.asked_waited += delay;
        }
        let reason = if rate_limited {
            let cause = if error.busy { "The service is busy" } else { "Rate limit hit" };
            crate::log::warning(&format!("{cause} (attempt {attempt}/{attempts}), retrying in {delay:.1}s"));
            RetryReason::RateLimited
        } else {
            crate::log::warning(&format!(
                "{} (attempt {attempt}/{attempts}), retrying in {delay:.1}s",
                error.kind.class_name()
            ));
            if error.unreachable {
                RetryReason::Unreachable
            } else {
                RetryReason::Failed
            }
        };
        self.attempt += 1;
        Some(self.waits(reason, delay))
    }

    fn waits(&mut self, reason: RetryReason, delay: f64) -> f64 {
        self.spent += delay;
        self.waiting = true;
        notify(Some(RetryWait::new(reason, delay)));
        delay
    }

    /// The request goes on or gives up: any wait shown to the player ends.
    pub fn recovered(&mut self) {
        if std::mem::take(&mut self.waiting) {
            notify(None);
        }
    }
}

impl Drop for Retries<'_> {
    fn drop(&mut self) {
        self.recovered();
    }
}

/// A stream opened again under the retry policy while it fails before its first chunk: the
/// connection and the response headers, before anything has been shown or saved. Once a chunk
/// has arrived a failure ends the stream as before, and the turn offers Retry. Codex retries a
/// stream 5 times (`DEFAULT_STREAM_MAX_RETRIES`) and OpenCode's retry loop covers the stream
/// (`model-retry.ts`); this follows them with the one policy.
pub fn retry_stream_opening<'a, O>(config: RetryConfig, open: O) -> ChunkStream<'a>
where
    O: FnMut() -> ChunkStream<'a> + Send + 'a,
{
    retry_stream_opening_sleeping(config, open, |delay| {
        Box::pin(tokio::time::sleep(Duration::from_secs_f64(delay.max(0.0))))
            as crate::provider::BoxFuture<'static, ()>
    })
}

/// [`retry_stream_opening`] with the wait supplied, so tests can observe each delay.
pub fn retry_stream_opening_sleeping<'a, O, S>(config: RetryConfig, open: O, sleep: S) -> ChunkStream<'a>
where
    O: FnMut() -> ChunkStream<'a> + Send + 'a,
    S: FnMut(f64) -> crate::provider::BoxFuture<'static, ()> + Send + 'a,
{
    use futures_util::StreamExt;
    enum State<'a, O, S> {
        Opening { config: RetryConfig, open: O, sleep: S },
        Open(ChunkStream<'a>),
        Done,
    }
    Box::pin(futures_util::stream::unfold(State::Opening { config, open, sleep }, |state| async move {
        match state {
            State::Opening { config, mut open, mut sleep } => {
                let mut retries = Retries::new(&config);
                loop {
                    let mut stream = open();
                    match stream.next().await {
                        Some(Err(error)) => match retries.wait_after(&error) {
                            Some(delay) => sleep(delay).await,
                            None => {
                                retries.recovered();
                                return Some((Err(error), State::Done));
                            }
                        },
                        Some(Ok(chunk)) => {
                            retries.recovered();
                            return Some((Ok(chunk), State::Open(stream)));
                        }
                        None => {
                            retries.recovered();
                            return None;
                        }
                    }
                }
            }
            State::Open(mut stream) => stream.next().await.map(|item| (item, State::Open(stream))),
            State::Done => None,
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ProviderError;
    use std::cell::RefCell;

    /// Runs the retry loop over `failures` (then success), returning the outcome and each wait.
    async fn run(failures: Vec<ProviderError>) -> (ProviderResult<&'static str>, Vec<f64>) {
        let calls = RefCell::new(failures.into_iter());
        let waits = RefCell::new(Vec::new());
        let outcome = retry_with_backoff_sleeping(
            &RetryConfig::default(),
            || {
                let next = calls.borrow_mut().next();
                async move { next.map_or(Ok("ok"), Err) }
            },
            |delay| {
                waits.borrow_mut().push(delay);
                async {}
            },
        )
        .await;
        (outcome, waits.into_inner())
    }

    fn connection() -> ProviderError {
        ProviderError::connection("refused", None)
    }

    fn unreachable() -> ProviderError {
        ProviderError { unreachable: true, ..connection() }
    }

    #[tokio::test]
    async fn every_provider_gets_ten_retries_from_two_seconds_up_to_ten() {
        let (outcome, waits) = run(vec![connection(); 10]).await;
        assert_eq!(outcome.unwrap(), "ok");
        // Each wait is its backoff plus up to a quarter more.
        for (wait, backoff) in waits.iter().zip([2.0, 4.0, 8.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0]) {
            assert!((backoff..backoff * 1.25).contains(wait), "{waits:?}");
        }
        let (outcome, waits) = run(vec![connection(); 11]).await;
        assert_eq!(outcome.unwrap_err().message, "refused");
        assert_eq!(waits.len(), 10);
    }

    #[tokio::test]
    async fn a_runtime_on_this_machine_that_cannot_start_is_not_waited_for() {
        let missing = ProviderError::connection("Install the Codex runtime.", None).at_local_runtime();
        let (outcome, waits) = run(vec![missing.clone()]).await;
        assert_eq!(outcome.unwrap_err(), missing);
        assert!(waits.is_empty());
        // Even when the network is unreachable too.
        let (_, waits) = run(vec![ProviderError { unreachable: true, ..missing }]).await;
        assert!(waits.is_empty());
    }

    #[tokio::test]
    async fn a_timeout_is_retried_three_times() {
        let timeout = ProviderError::new(ErrorKind::Timeout, "silent");
        let (outcome, waits) = run(vec![timeout.clone(); 3]).await;
        assert_eq!(outcome.unwrap(), "ok");
        assert_eq!(waits.len(), 3);
        let (outcome, waits) = run(vec![timeout; 4]).await;
        assert_eq!(outcome.unwrap_err().message, "silent");
        assert_eq!(waits.len(), 3);
    }

    #[tokio::test]
    async fn an_unreachable_network_is_retried_for_an_hour_without_using_the_retries() {
        // 110 failures, most of them 30 s apart, are within the hour; the ten retries are still
        // there after.
        let mut failures = vec![unreachable(); 110];
        failures.extend(vec![connection(); 10]);
        let (outcome, waits) = run(failures).await;
        assert_eq!(outcome.unwrap(), "ok");
        assert!(waits[..110].iter().all(|wait| *wait <= UNREACHABLE_GAP_SECONDS), "{waits:?}");
        assert_eq!(waits[109], UNREACHABLE_GAP_SECONDS);
        // Past the hour, an unreachable network counts as an ordinary connection failure.
        let (outcome, waits) = run(vec![unreachable(); 200]).await;
        assert!(outcome.unwrap_err().unreachable);
        let waited: f64 = waits.iter().sum();
        assert!(waited >= UNREACHABLE_WINDOW_SECONDS, "{waited}");
        assert!(waited < UNREACHABLE_WINDOW_SECONDS + UNREACHABLE_GAP_SECONDS + 10.0 * 12.5, "{waited}");
    }

    /// The waits of a bounded request whose every attempt fails with `error` after `attempt`
    /// seconds, until it gives up; and the seconds by which its last attempt started.
    fn bounded_waits(error: &ProviderError, attempt: f64) -> (Vec<f64>, f64) {
        let config = RetryConfig::default();
        let mut retries = Retries::bounded(&config);
        let (mut waits, mut clock) = (Vec::new(), 0.0);
        loop {
            let started = clock;
            clock += attempt;
            retries.spent(attempt);
            let Some(wait) = retries.wait_after(error) else { return (waits, started) };
            clock += wait;
            waits.push(wait);
        }
    }

    #[test]
    fn a_bounded_request_starts_no_attempt_after_the_hour_whatever_the_failure() {
        // Ordinary failures whose attempts take 400 s each (a runtime retrying inside them): the
        // hour ends the request before its ten retries do.
        let (waits, started) = bounded_waits(&connection(), 400.0);
        assert_eq!(waits.len(), 8, "{waits:?}");
        assert!(started < UNREACHABLE_WINDOW_SECONDS, "{started}");
        // Timeouts keep their own limit of three within it.
        let (waits, _) = bounded_waits(&ProviderError::new(ErrorKind::Timeout, "silent"), 400.0);
        assert_eq!(waits.len(), 3);
        // An unreachable network is retried within the same hour, attempts included.
        let (waits, started) = bounded_waits(&unreachable(), 60.0);
        assert!(waits.len() > 10 && waits.len() < 60, "{}", waits.len());
        assert!(started < UNREACHABLE_WINDOW_SECONDS, "{started}");
        // Quick attempts leave the ordinary limits as they are.
        let (waits, _) = bounded_waits(&connection(), 1.0);
        assert_eq!(waits.len(), 10);
    }

    #[test]
    fn a_bounded_request_waits_no_further_than_the_hour() {
        let config = RetryConfig::default();
        let mut retries = Retries::bounded(&config);
        retries.spent(UNREACHABLE_WINDOW_SECONDS - 3.0);
        // The first backoff is 2 s to 2.5 s: within the hour.
        assert!(retries.wait_after(&connection()).is_some_and(|wait| wait < 3.0));
        // The next is 4 s or more: past it.
        assert_eq!(retries.wait_after(&connection()), None);
        // An unbounded request does not count attempt time.
        let mut retries = Retries::new(&config);
        retries.spent(UNREACHABLE_WINDOW_SECONDS * 2.0);
        assert!(retries.wait_after(&connection()).is_some_and(|wait| wait >= 2.0));
    }

    #[test]
    fn the_waits_a_service_asks_for_are_an_hour_at_most_all_told() {
        let asks = |seconds: f64| ProviderError::rate_limit("slow down", Some(seconds));
        let config = RetryConfig::default();
        let mut retries = Retries::new(&config);
        assert_eq!(retries.wait_after(&asks(300.0)), Some(300.0));
        assert_eq!(retries.wait_after(&asks(3_300.0)), Some(3_300.0));
        assert_eq!(retries.wait_after(&asks(1.0)), None, "the hour is used up");
        for longer in [3_601.0, 86_400.0, f64::MAX] {
            assert_eq!(Retries::new(&config).wait_after(&asks(longer)), None, "{longer}");
        }
    }

    /// Only a wait that a service asked for, and that is long enough to plan by, says until when.
    #[test]
    fn a_wait_of_a_minute_or_more_says_until_when() {
        for (seconds, told) in [(59.0, false), (60.0, true), (3_660.0, true), (86_400.0, true)] {
            let before = now_seconds();
            let again_at = RetryWait::new(RetryReason::RateLimited, seconds).again_at;
            assert_eq!(again_at.is_some(), told, "{seconds}");
            if let Some(again_at) = again_at {
                let waits = again_at - before;
                assert!((seconds as i64..=seconds as i64 + 5).contains(&waits), "{seconds}: {waits}");
            }
            for reason in [RetryReason::Unreachable, RetryReason::Failed] {
                assert_eq!(RetryWait::new(reason, seconds), RetryWait { reason, again_at: None });
            }
        }
    }

    #[tokio::test]
    async fn a_wait_shown_to_the_player_ends_when_the_request_is_dropped() {
        let notices = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&notices);
        with_retry_notice(
            Arc::new(move |wait| seen.lock().unwrap().push(wait.map(|wait| wait.reason))),
            async {
                let config = RetryConfig::default();
                let mut retries = Retries::new(&config);
                assert!(retries.wait_after(&unreachable()).is_some());
                drop(retries);
                let mut runtime = RuntimeRetries::default();
                runtime.waiting(RetryReason::RateLimited, 0.5);
                runtime.waiting(RetryReason::Failed, 0.5);
                drop(runtime);
                // Nothing shown, nothing to end.
                drop(RuntimeRetries::default());
            },
        )
        .await;
        assert_eq!(
            *notices.lock().unwrap(),
            [
                Some(RetryReason::Unreachable),
                None,
                Some(RetryReason::RateLimited),
                Some(RetryReason::Failed),
                None
            ]
        );
    }

    use crate::types::ProviderStreamChunk;
    use futures_util::StreamExt;
    use std::sync::{Arc, Mutex};

    fn chunk(text: &str) -> ProviderResult<ProviderStreamChunk> {
        Ok(ProviderStreamChunk { content: text.to_owned(), ..Default::default() })
    }

    /// A stream retried over `openings` (each the items one opening yields), with every opening,
    /// wait and notice recorded.
    struct Openings {
        opened: Arc<Mutex<usize>>,
        waits: Arc<Mutex<Vec<f64>>>,
        notices: Arc<Mutex<Vec<Option<RetryReason>>>>,
    }

    impl Openings {
        fn stream(openings: Vec<Vec<ProviderResult<ProviderStreamChunk>>>) -> (Self, ChunkStream<'static>) {
            let opened = Arc::new(Mutex::new(0));
            let waits = Arc::new(Mutex::new(Vec::new()));
            let mut openings = openings.into_iter();
            let (count, record) = (opened.clone(), waits.clone());
            let stream = retry_stream_opening_sleeping(
                RetryConfig::default(),
                move || {
                    *count.lock().unwrap() += 1;
                    Box::pin(futures_util::stream::iter(openings.next().unwrap_or_default())) as ChunkStream
                },
                move |delay| {
                    record.lock().unwrap().push(delay);
                    Box::pin(tokio::time::sleep(Duration::from_secs_f64(delay)))
                        as crate::provider::BoxFuture<'static, ()>
                },
            );
            (Self { opened, waits, notices: Arc::new(Mutex::new(Vec::new())) }, stream)
        }

        fn notice(&self) -> RetryNotice {
            let notices = self.notices.clone();
            Arc::new(move |wait| notices.lock().unwrap().push(wait.map(|wait| wait.reason)))
        }
    }

    async fn texts(stream: ChunkStream<'static>) -> Vec<Result<String, String>> {
        stream.map(|item| item.map(|chunk| chunk.content).map_err(|error| error.message)).collect().await
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_that_fails_before_its_first_chunk_is_opened_again_and_the_wait_is_told() {
        let (run, stream) = Openings::stream(vec![
            vec![Err(unreachable())],
            vec![Err(ProviderError::new(ErrorKind::RateLimit, "slow down"))],
            vec![chunk("Hello"), chunk(" there")],
        ]);
        let items = with_retry_notice(run.notice(), texts(stream)).await;
        assert_eq!(items, [Ok("Hello".to_owned()), Ok(" there".to_owned())]);
        assert_eq!(*run.opened.lock().unwrap(), 3);
        assert_eq!(run.waits.lock().unwrap().len(), 2);
        assert_eq!(
            *run.notices.lock().unwrap(),
            [Some(RetryReason::Unreachable), Some(RetryReason::RateLimited), None]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_that_fails_after_its_first_chunk_is_not_retried() {
        let (run, stream) =
            Openings::stream(vec![vec![chunk("Hello"), Err(connection())], vec![chunk("never opened")]]);
        let items = with_retry_notice(run.notice(), texts(stream)).await;
        assert_eq!(items, [Ok("Hello".to_owned()), Err("refused".to_owned())]);
        assert_eq!(*run.opened.lock().unwrap(), 1);
        assert!(run.waits.lock().unwrap().is_empty());
        assert!(run.notices.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_that_never_recovers_ends_with_its_last_error_and_the_wait_is_cleared() {
        let (run, stream) = Openings::stream(vec![vec![Err(connection())]; 11]);
        let items = with_retry_notice(run.notice(), texts(stream)).await;
        assert_eq!(items, [Err("refused".to_owned())]);
        assert_eq!(*run.opened.lock().unwrap(), 11);
        let notices = run.notices.lock().unwrap();
        assert_eq!(notices.len(), 11);
        assert_eq!(notices.last(), Some(&None));
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_dropped_during_its_wait_opens_nothing_more() {
        let (run, mut stream) = Openings::stream(vec![vec![Err(unreachable())], vec![chunk("never opened")]]);
        let waiting = tokio::time::timeout(Duration::from_millis(100), stream.next()).await;
        assert!(waiting.is_err(), "still waiting to retry");
        drop(stream);
        tokio::time::sleep(Duration::from_secs_f64(UNREACHABLE_GAP_SECONDS * 2.0)).await;
        assert_eq!(*run.opened.lock().unwrap(), 1);
        assert_eq!(run.waits.lock().unwrap().len(), 1);
    }
}
