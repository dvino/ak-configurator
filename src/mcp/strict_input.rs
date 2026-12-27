//! Bounded, cancellation-safe JSON frame validation before the RMCP transport.
use rmcp::{
    model::{JsonRpcMessage, RequestId},
    service::{RxJsonRpcMessage, TxJsonRpcMessage},
    transport::{async_rw::AsyncRwTransport, Transport},
    ErrorData, RoleServer,
};
use std::future::Future;
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::mpsc,
};

pub(super) const MAX_LINE: usize = 65536;
const CHUNK: usize = 4096;
const BUDGET: usize = 32;

// Match rmcp on unparseable, oversized and unterminated input. A syntactically
// valid request with duplicate arguments is different. If the envelope still
// has one unambiguous method and ID, reject it with a correlated Invalid Request.
// Never reflect the original keys, values or parser diagnostics.
#[derive(serde::Deserialize)]
struct Header {
    jsonrpc: String,
    id: RequestId,
    method: String,
}

fn rejected_request_id(line: &[u8]) -> Option<RequestId> {
    let header: Header = serde_json::from_slice(line).ok()?;
    (header.jsonrpc == "2.0" && !header.method.is_empty()).then_some(header.id)
}

type Sending = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;

struct Checked<T> {
    inner: T,
    rejected: mpsc::Receiver<RequestId>,
    sending: Option<Sending>,
}

pub(super) fn transport<R, W>(input: R, output: W) -> impl Transport<RoleServer, Error = io::Error>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let (tx, rejected) = mpsc::channel(1);
    let mut reader = StrictInput::new(input);
    reader.rejected = Some(tx);
    Checked {
        inner: AsyncRwTransport::<RoleServer, _, _>::new(reader, output)
            .with_max_line_length(MAX_LINE),
        rejected,
        sending: None,
    }
}

impl<T: Transport<RoleServer, Error = io::Error>> Transport<RoleServer> for Checked<T> {
    type Error = io::Error;

    fn send(
        &mut self,
        message: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = io::Result<()>> + Send + 'static {
        self.inner.send(message)
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        loop {
            // The service may cancel and re-poll receive when another response
            // becomes ready. Keep a pending rejection alive across that boundary.
            if let Some(send) = &mut self.sending {
                let sent = send.await;
                self.sending = None;
                sent.ok()?;
            }
            tokio::select! {
                biased;
                Some(id) = self.rejected.recv() => {
                    let reply = JsonRpcMessage::error(
                        ErrorData::invalid_request("Invalid request", None), Some(id));
                    self.sending = Some(Box::pin(self.inner.send(reply)));
                }
                received = self.inner.receive() => return received,
            }
        }
    }

    async fn close(&mut self) -> io::Result<()> {
        self.inner.close().await
    }
}

struct StrictInput<R> {
    rejected: Option<mpsc::Sender<RequestId>>,
    input: R,
    chunk: [u8; CHUNK],
    pos: usize,
    end: usize,
    line: Vec<u8>,
    output_pos: usize,
    ready: bool,
    discarding: bool,
    eof: bool,
}

impl<R> StrictInput<R> {
    pub(super) fn new(input: R) -> Self {
        Self {
            input,
            rejected: None,
            chunk: [0; CHUNK],
            pos: 0,
            end: 0,
            line: Vec::new(),
            output_pos: 0,
            ready: false,
            discarding: false,
            eof: false,
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for StrictInput<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if out.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        for _ in 0..BUDGET {
            if this.ready {
                let n = out.remaining().min(this.line.len() - this.output_pos);
                out.put_slice(&this.line[this.output_pos..this.output_pos + n]);
                this.output_pos += n;
                if this.output_pos == this.line.len() {
                    this.line.clear();
                    this.output_pos = 0;
                    this.ready = false;
                }
                return Poll::Ready(Ok(()));
            }
            if this.pos == this.end {
                if this.eof {
                    return Poll::Ready(Ok(()));
                }
                let mut buf = ReadBuf::new(&mut this.chunk);
                match Pin::new(&mut this.input).poll_read(cx, &mut buf) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                    Poll::Ready(Ok(())) => {
                        this.end = buf.filled().len();
                        this.pos = 0;
                        if this.end == 0 {
                            this.line.clear(); // An unterminated frame is never forwarded.
                            this.eof = true;
                            return Poll::Ready(Ok(()));
                        }
                    }
                }
            }
            let remaining = &this.chunk[this.pos..this.end];
            let newline = remaining.iter().position(|&b| b == b'\n');
            let take = newline.map_or(remaining.len(), |i| i + 1);
            if !this.discarding {
                if this.line.len() + take > MAX_LINE {
                    this.line.clear();
                    this.discarding = true;
                } else {
                    this.line.extend_from_slice(&remaining[..take]);
                }
            }
            this.pos += take;
            if newline.is_some() {
                if this.discarding {
                    this.discarding = false;
                } else if crate::ak820_settings_backup::parse_json(&this.line).is_ok() {
                    this.ready = true;
                } else {
                    let id = rejected_request_id(&this.line);
                    this.line.clear();
                    if let (Some(tx), Some(id)) = (&this.rejected, id) {
                        // The biased receiver above drains this one slot before
                        // it ever polls us again. Bound buffering to one ID.
                        if tx.try_send(id).is_err() {
                            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
                        }
                        return Poll::Pending;
                    }
                }
            }
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::Waker;

    #[test]
    fn only_a_valid_envelope_can_receive_a_correlated_rejection() {
        for raw in [
            r#"{"jsonrpc":"2.0","id":1,"id":2,"method":"tools/call"}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":"#,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#,
            r#"{"jsonrpc":"2.0","id":9,"error":{}}"#,
            r#"{"jsonrpc":"2.0","id":null,"method":"tools/call"}"#,
        ] {
            assert!(rejected_request_id(raw.as_bytes()).is_none());
        }
        let raw = br#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"x":1,"\u0078":2}}"#;
        assert!(crate::ak820_settings_backup::parse_json(raw).is_err());
        assert_eq!(rejected_request_id(raw), Some(RequestId::Number(4)));
    }

    struct Source {
        data: Vec<u8>,
        pos: usize,
        fragment: usize,
        pending: bool,
        error: bool,
    }
    impl AsyncRead for Source {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            out: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if self.pending {
                self.pending = false;
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            if self.pos == self.data.len() && self.error {
                return Poll::Ready(Err(io::ErrorKind::Other.into()));
            }
            let n = self
                .fragment
                .min(out.remaining())
                .min(self.data.len() - self.pos);
            out.put_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            self.pending = true;
            Poll::Ready(Ok(()))
        }
    }
    fn source(data: &[u8], fragment: usize) -> Source {
        Source {
            data: data.to_vec(),
            pos: 0,
            fragment,
            pending: false,
            error: false,
        }
    }
    fn collect<R: AsyncRead + Unpin>(
        reader: &mut StrictInput<R>,
        size: usize,
    ) -> io::Result<Vec<u8>> {
        let mut cx = Context::from_waker(Waker::noop());
        let mut result = Vec::new();
        loop {
            let mut bytes = vec![0; size];
            let mut out = ReadBuf::new(&mut bytes);
            match Pin::new(&mut *reader).poll_read(&mut cx, &mut out) {
                Poll::Pending => continue,
                Poll::Ready(Err(e)) => return Err(e),
                Poll::Ready(Ok(())) if out.filled().is_empty() => return Ok(result),
                Poll::Ready(Ok(())) => result.extend_from_slice(out.filled()),
            }
        }
    }
    #[test]
    fn fragmented_frames_and_recovery() {
        let input = "\r\n{\"x\":1,\"x\":2}\n{\"a\":{\"é\":1,\"\\u00e9\":2}}\n{bad}\n{\"v\":\"é\",\"n\":1.5}\r\n[]\npartial".as_bytes();
        let expected = "{\"v\":\"é\",\"n\":1.5}\r\n[]\n".as_bytes();
        for fragment in 1..=input.len() {
            let mut reader = StrictInput::new(source(input, fragment));
            assert_eq!(
                collect(&mut reader, 1).unwrap(),
                expected,
                "fragment {fragment}"
            );
        }
    }
    #[test]
    fn inclusive_limit_and_overlong_resynchronization() {
        let mut valid = vec![b' '; MAX_LINE - 3];
        valid.extend_from_slice(b"{}\n");
        let mut input = valid.clone();
        input.extend_from_slice(&vec![b'x'; MAX_LINE * 3]);
        input.push(b'\n');
        input.extend_from_slice(&vec![b' '; MAX_LINE - 2]);
        input.extend_from_slice(b"{}\n");
        input.extend_from_slice(b"true\n");
        valid.extend_from_slice(b"true\n");
        assert_eq!(
            collect(&mut StrictInput::new(source(&input, 3073)), 7).unwrap(),
            valid
        );
    }
    #[test]
    fn pending_preserves_state_zero_read_and_errors() {
        let mut reader = StrictInput::new(source(b"{\"v\":1}\n", 2));
        let mut cx = Context::from_waker(Waker::noop());
        let mut zero = [];
        assert!(matches!(
            Pin::new(&mut reader).poll_read(&mut cx, &mut ReadBuf::new(&mut zero)),
            Poll::Ready(Ok(()))
        ));
        let mut buffer = [0; 8];
        assert!(matches!(
            Pin::new(&mut reader).poll_read(&mut cx, &mut ReadBuf::new(&mut buffer)),
            Poll::Pending
        ));
        assert_eq!(collect(&mut reader, 2).unwrap(), b"{\"v\":1}\n");
        let mut failing = source(b"bad", 3);
        failing.error = true;
        assert_eq!(
            collect(&mut StrictInput::new(failing), 4)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Other
        );
    }
    #[test]
    fn invalid_utf8_and_cooperative_budget() {
        let mut input = vec![b'\n'; BUDGET * 2];
        input.extend_from_slice(b"{\"x\":\"\xff\"}\n{}\n");
        let mut reader = StrictInput::new(source(&input, CHUNK));
        let mut cx = Context::from_waker(Waker::noop());
        let mut buffer = [0; 8];
        assert!(matches!(
            Pin::new(&mut reader).poll_read(&mut cx, &mut ReadBuf::new(&mut buffer)),
            Poll::Pending
        ));
        assert_eq!(collect(&mut reader, 8).unwrap(), b"{}\n");
    }
}
