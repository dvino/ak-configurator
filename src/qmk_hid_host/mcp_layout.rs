//! macOS stdio has a main-thread Tokio runtime but no AppKit event loop.
//! The HID worker asks that runtime to sample the language. A slow or closed
//! service returns no sample, never the previous language or a guessed value.
use std::future::Future;
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc as queue;

// A direct query can wait for Carbon to initialize. Live indicators share
// their worker with playback and retain the shorter sampling budget.
const QUERY_TIMEOUT: Duration = Duration::from_secs(4);
const LIVE_TIMEOUT: Duration = Duration::from_millis(500);

struct Request {
    deadline: Instant,
    reply: mpsc::SyncSender<Option<String>>,
}

impl Request {
    fn answer(self, read: &mut impl FnMut() -> Option<String>) {
        if Instant::now() < self.deadline {
            let code = read();
            if Instant::now() < self.deadline {
                let _ = self.reply.try_send(code);
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) static HEADLESS: OnceLock<LayoutRequests> = OnceLock::new();

pub(super) struct LayoutRequests(queue::Sender<Request>);

impl LayoutRequests {
    pub(super) fn sample(&self) -> Option<String> {
        self.sample_within(LIVE_TIMEOUT)
    }

    pub(super) fn query_language(&self) -> Option<&'static str> {
        let code = self.sample_within(QUERY_TIMEOUT)?;
        let index = super::language_index(&code)?;
        super::DEFAULT_LAYOUT_CODES.get(index as usize).copied()
    }

    fn sample_within(&self, budget: Duration) -> Option<String> {
        let deadline = Instant::now() + budget;
        let (reply, result) = mpsc::sync_channel(1);
        self.0.try_send(Request { deadline, reply }).ok()?;
        let code = result
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()?;
        code.filter(|_| Instant::now() < deadline)
    }
}

#[cfg(target_os = "macos")]
pub(crate) async fn serve<S: Future>(server: S) -> S::Output {
    // serve runs directly inside block_on on the process main thread.
    with_sampler(&HEADLESS, server, super::macos_layout_code_on_main_thread).await
}

async fn with_sampler<S: Future>(
    requests: &OnceLock<LayoutRequests>,
    server: S,
    mut read: impl FnMut() -> Option<String>,
) -> S::Output {
    let (sender, mut inbox) = queue::channel(1);
    assert!(
        requests.set(LayoutRequests(sender)).is_ok(),
        "stdio already started"
    );
    tokio::pin!(server);
    loop {
        tokio::select! {
            // Drop queued reply senders before Backend::shutdown joins the worker.
            biased;
            result = &mut server => return result,
            Some(request) = inbox.recv() => request.answer(&mut read),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, thread};

    #[test]
    fn worker_samples_on_runtime_owner_and_closes_without_an_appkit_loop() {
        let owner = thread::current().id();
        let requests = Arc::new(OnceLock::<LayoutRequests>::new());
        let worker = requests.clone();
        let mut samples = [Some("en".to_string()), None, Some("ru".to_string())].into_iter();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let observed = runtime.block_on(with_sampler(
            &requests,
            async move {
                tokio::task::spawn_blocking(move || {
                    assert_ne!(thread::current().id(), owner);
                    std::array::from_fn::<_, 3, _>(|_| worker.get().unwrap().sample())
                })
                .await
                .unwrap()
            },
            || {
                assert_eq!(thread::current().id(), owner);
                samples.next().unwrap()
            },
        ));
        assert_eq!(observed, [Some("en".into()), None, Some("ru".into())]);
        assert_eq!(requests.get().unwrap().sample(), None);
    }

    #[test]
    fn explicit_query_can_outlast_the_live_budget_without_reusing_a_language() {
        let requests = Arc::new(OnceLock::<LayoutRequests>::new());
        let worker = requests.clone();
        let mut codes = ["en-US", "uk", "ru_RU"].into_iter();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let observed = runtime.block_on(with_sampler(
            &requests,
            async move {
                tokio::task::spawn_blocking(move || {
                    std::array::from_fn::<_, 3, _>(|_| worker.get().unwrap().query_language())
                })
                .await
                .unwrap()
            },
            || {
                let code = codes.next().unwrap();
                if code == "en-US" {
                    thread::sleep(LIVE_TIMEOUT + Duration::from_millis(50));
                }
                Some(code.to_owned())
            },
        ));
        assert_eq!(observed, [Some("en"), None, Some("ru")]);
    }

    #[test]
    fn expired_request_is_skipped_before_a_fresh_sample() {
        let (tx, mut rx) = queue::channel(1);
        let requests = LayoutRequests(tx);
        assert_eq!(requests.sample_within(Duration::ZERO), None);
        rx.try_recv()
            .unwrap()
            .answer(&mut || panic!("expired request sampled"));
        thread::scope(|scope| {
            let query = scope.spawn(|| requests.query_language());
            rx.blocking_recv()
                .unwrap()
                .answer(&mut || Some("ru".into()));
            assert_eq!(query.join().unwrap(), Some("ru"));
        });
    }

    #[test]
    fn eof_drops_waiting_replies_and_a_full_queue_never_blocks_the_server() {
        let requests = OnceLock::<LayoutRequests>::new();
        let (reply, result) = mpsc::sync_channel(1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(with_sampler(
            &requests,
            async {
                let active = requests.get().unwrap();
                active
                    .0
                    .try_send(Request {
                        deadline: Instant::now() + QUERY_TIMEOUT,
                        reply,
                    })
                    .unwrap();
                assert_eq!(active.sample(), None);
            },
            || panic!("a sample outlived the server"),
        ));
        assert_eq!(result.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
