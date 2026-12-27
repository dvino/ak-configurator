//! macOS stdio has a main-thread Tokio runtime but no AppKit event loop.
//! The HID worker asks that runtime to sample the language. A slow or closed
//! service returns no sample, never the previous language or a guessed value.
use std::future::Future;
use std::sync::{mpsc, OnceLock};
use std::time::Duration;
use tokio::sync::mpsc as queue;

type Reply = mpsc::SyncSender<Option<String>>;

#[cfg(target_os = "macos")]
pub(super) static HEADLESS: OnceLock<LayoutRequests> = OnceLock::new();

pub(super) struct LayoutRequests(queue::Sender<Reply>);

impl LayoutRequests {
    pub(super) fn sample(&self) -> Option<String> {
        let (reply, result) = mpsc::sync_channel(1);
        self.0.try_send(reply).ok()?;
        result
            .recv_timeout(Duration::from_millis(500))
            .ok()
            .flatten()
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
            Some(reply) = inbox.recv() => { let _ = reply.try_send(read()); }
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
                active.0.try_send(reply).unwrap();
                assert_eq!(active.sample(), None);
            },
            || panic!("a sample outlived the server"),
        ));
        assert_eq!(result.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
