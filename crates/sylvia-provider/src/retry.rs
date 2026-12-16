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
/// sleeping laptop resumes the turn instead of failing it.
pub const UNREACHABLE_WINDOW_SECONDS: f64 = 3_600.0;

/// The longest wait between retries while the network is unreachable: OpenCode's
/// `UNREACHABLE_GAP_MAX` (30 s).
pub const UNREACHABLE_GAP_SECONDS: f64 = 30.0;

/// Run `call` under the retry policy.
///
/// Authentication errors and anything not retryable propagate at once. Rate limits use their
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
    /// The provider asked Sylvia to slow down.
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

/// What a request's caller is told about its retries: `Some` before each wait, `None` once the
/// request goes on or gives up.
pub type RetryNotice = std::sync::Arc<dyn Fn(Option<RetryReason>) + Send + Sync>;

tokio::task_local! {
    static RETRY_NOTICE: RetryNotice;
}

/// Run `future` with `notice` told of every retry wait inside it, so the player sees that
/// Sylvia is retrying instead of a silent wait.
pub async fn with_retry_notice<F: Future>(notice: RetryNotice, future: F) -> F::Output {
    RETRY_NOTICE.scope(notice, future).await
}

fn notify(reason: Option<RetryReason>) {
    let _ = RETRY_NOTICE.try_with(|notice| notice(reason));
}

/// One request's retries under the policy: which failures wait, for how long, and when to stop.
/// A provider that runs its own attempts (the ChatGPT runtime) keeps one for the request and
/// asks it after each failed attempt.
pub struct Retries<'a> {
    config: &'a RetryConfig,
    attempt: u32,
    timeouts: u32,
    unreachable_tries: u32,
    unreachable_waited: f64,
    waiting: bool,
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
            waiting: false,
        }
    }

    /// The wait before trying again after `error`, or `None` to give up with it.
    ///
    /// Authentication errors and anything not retryable give up at once. Rate limits use their
    /// `retry_after`; timeouts and connection errors use backoff (and a connection error's own
    /// `retry_after`). After `max_retries` retries, or [`MAX_TIMEOUT_RETRIES`] timeouts, the
    /// request gives up. An unreachable network is retried for [`UNREACHABLE_WINDOW_SECONDS`]
    /// besides. A runtime on this machine that could not be found or started
    /// ([`ProviderError::local_runtime`](crate::error::ProviderError::local_runtime)) is not
    /// waited for: waiting does not install or start it.
    ///
    /// A wait is reported to the request's [`RetryNotice`]; [`Self::recovered`] ends it.
    pub fn wait_after(&mut self, error: &crate::error::ProviderError) -> Option<f64> {
        if error.is(ErrorKind::Authentication) || error.local_runtime {
            return None;
        }
        let rate_limited = error.is(ErrorKind::RateLimit);
        if !rate_limited && !error.is(ErrorKind::Timeout) && !error.is(ErrorKind::Connection) {
            return None;
        }
        if error.unreachable && self.unreachable_waited < UNREACHABLE_WINDOW_SECONDS {
            self.unreachable_tries += 1;
            let gaps = RetryConfig { max_delay: UNREACHABLE_GAP_SECONDS, ..self.config.clone() };
            let delay = build_delay(self.unreachable_tries, &gaps, None).min(UNREACHABLE_GAP_SECONDS);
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
        let reason = if rate_limited {
            crate::log::warning(&format!(
                "Rate limit hit (attempt {attempt}/{attempts}), retrying in {delay:.1}s"
            ));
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
        self.waiting = true;
        notify(Some(reason));
        delay
    }

    /// The request goes on or gives up: any wait shown to the player ends.
    pub fn recovered(&mut self) {
        if std::mem::take(&mut self.waiting) {
            notify(None);
        }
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
            Arc::new(move |reason| notices.lock().unwrap().push(reason))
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
