//! Loopback MCP server through which a command line assistant reaches the open scene.
//!
//! It speaks the JSON form of the streamable HTTP transport: one request, one reply. Calls wait
//! for the editor thread, so tools always see and change the live scene.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

const MAX_HEADER: usize = 32 * 1024;
const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 16;
/// Time for a caller to show the token.
const INTRODUCTION: Duration = Duration::from_secs(5);
/// Longest time of one tool call. It covers the consent of the user, a paid model and its
/// download, see `meshy.rs`. The programs are told the same limit.
pub const PATIENCE: Duration = Duration::from_secs(40 * 60);

/// One tool call. Dropping `reply` tells the assistant that the user stopped it.
pub struct Call {
    pub name: String,
    pub args: Value,
    pub reply: Sender<Reply>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Reply {
    pub text: String,
    pub jpeg: Option<Vec<u8>>,
    pub failed: bool,
}

impl Reply {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    pub fn error(text: impl std::fmt::Display) -> Self {
        Self {
            text: text.to_string(),
            failed: true,
            jpeg: None,
        }
    }

    fn json(&self) -> Value {
        let mut content = vec![json!({"type": "text", "text": self.text})];
        if let Some(jpeg) = &self.jpeg {
            content.push(json!({"type": "image", "data": base64(jpeg), "mimeType": "image/jpeg"}));
        }
        json!({"content": content, "isError": self.failed})
    }
}

pub struct Server {
    port: u16,
    token: String,
    calls: Receiver<Call>,
    stop: Arc<AtomicBool>,
}

impl Server {
    pub fn start(tools: Value) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let token = cairn_tools::agent_presence::random_id()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (send, calls) = channel();
        let (halt, secret) = (stop.clone(), token.clone());
        let tools = Arc::new(tools);
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new()
            .name("Cairn assistant tools".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if halt.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let Some(place) = Place::take(&open) else {
                        continue;
                    };
                    let (send, secret) = (send.clone(), secret.clone());
                    let (tools, halt) = (tools.clone(), halt.clone());
                    std::thread::spawn(move || {
                        let _place = place;
                        if let Err(e) = serve(stream, &secret, &tools, &send, &halt) {
                            log::debug!("Assistant connection: {e:#}");
                        }
                    });
                }
            })?;
        Ok(Self {
            port,
            token,
            calls,
            stop,
        })
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn next_call(&self) -> Option<Call> {
        self.calls.try_recv().ok()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the thread that waits for a connection.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

/// One of the few connections that may be open at a time.
struct Place(Arc<AtomicUsize>);

impl Place {
    fn take(open: &Arc<AtomicUsize>) -> Option<Self> {
        // A place that is one too many gives itself back when it is dropped.
        let place = Self(open.clone());
        (open.fetch_add(1, Ordering::AcqRel) < MAX_CONNECTIONS).then_some(place)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A stream that has to deliver by a certain time, however slowly it drips.
struct Timed {
    stream: TcpStream,
    until: Option<Instant>,
}

impl Read for Timed {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let left = self
            .until
            .map_or(PATIENCE, |t| t.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(out)
    }
}

struct Request {
    method: String,
    authorized: bool,
    close: bool,
    body: Vec<u8>,
}

fn read_request(reader: &mut impl BufRead, token: &str) -> Result<Option<Request>> {
    let mut line = String::new();
    if reader.take(MAX_HEADER as u64).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let method = line.split(' ').next().unwrap_or_default().to_owned();
    let (mut length, mut used) = (0usize, line.len());
    let (mut authorized, mut local, mut close) = (false, false, false);
    loop {
        line.clear();
        let n = reader.take(MAX_HEADER as u64).read_line(&mut line)?;
        used += n;
        ensure!(n > 0 && used <= MAX_HEADER, "oversized or cut off header");
        let Some((name, value)) = line.trim_end().split_once(':') else {
            ensure!(line.trim().is_empty(), "malformed header");
            break;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().context("content length")?,
            "authorization" => {
                authorized = value
                    .strip_prefix("Bearer ")
                    .is_some_and(|given| same_secret(given, token));
            }
            // A web page that reaches this port through another name must not get in.
            "host" => local = value.starts_with("127.0.0.1:") || value.starts_with("localhost:"),
            "origin" => bail!("browsers are not served"),
            "transfer-encoding" => bail!("chunked bodies are not supported"),
            "connection" => close = value.eq_ignore_ascii_case("close"),
            _ => {}
        }
    }
    let authorized = authorized && local;
    let mut body = Vec::new();
    // Strangers do not get to fill any memory.
    if authorized {
        ensure!(length <= MAX_BODY, "oversized body");
        body = vec![0; length];
        reader.read_exact(&mut body)?;
    }
    Ok(Some(Request {
        method,
        authorized,
        close,
        body,
    }))
}

fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn serve(
    stream: TcpStream,
    token: &str,
    tools: &Value,
    calls: &Sender<Call>,
    halt: &AtomicBool,
) -> Result<()> {
    let mut out = stream.try_clone()?;
    let mut reader = BufReader::new(Timed {
        stream,
        until: Some(Instant::now() + INTRODUCTION),
    });
    while let Some(request) = read_request(&mut reader, token)? {
        if halt.load(Ordering::Relaxed) {
            break;
        }
        if !request.authorized {
            respond(&mut out, "401 Unauthorized", None)?;
            break;
        }
        reader.get_mut().until = None;
        if request.method != "POST" {
            // No server events and no sessions to end.
            respond(&mut out, "405 Method Not Allowed", None)?;
        } else if let Ok(message) = serde_json::from_slice::<Value>(&request.body) {
            match answer(&message, tools, calls) {
                Some(reply) => respond(&mut out, "200 OK", Some(&reply))?,
                None => respond(&mut out, "202 Accepted", None)?,
            }
        } else {
            respond(&mut out, "400 Bad Request", None)?;
        }
        if request.close {
            break;
        }
    }
    Ok(())
}

fn respond(out: &mut impl Write, status: &str, body: Option<&Value>) -> Result<()> {
    let body = body.map(Value::to_string).unwrap_or_default();
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    out.flush()?;
    Ok(())
}

/// `None` for notifications, which get no reply.
fn answer(message: &Value, tools: &Value, calls: &Sender<Call>) -> Option<Value> {
    let id = message.get("id")?.clone();
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "cairn-editor", "version": env!("CARGO_PKG_VERSION")},
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools}),
        "tools/call" => {
            let (reply, done) = channel();
            let call = Call {
                name: params["name"].as_str().unwrap_or_default().to_owned(),
                args: params["arguments"].clone(),
                reply,
            };
            let answer = match calls.send(call) {
                Ok(()) => done.recv_timeout(PATIENCE).ok(),
                Err(_) => None,
            };
            answer
                .unwrap_or_else(|| Reply::error("The user stopped this."))
                .json()
        }
        other => {
            return Some(json!({
                "jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("unknown method {other}")},
            }));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = (0..3).fold(0u32, |w, i| {
            w << 8 | u32::from(chunk.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(SIGNS[(word >> (18 - 6 * i)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(port: u16, head: &str, body: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(
            stream,
            "POST /mcp HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n{head}\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        out
    }

    #[test]
    fn calls_reach_the_editor_and_only_with_the_token() {
        let server = Server::start(json!([{"name": "look"}])).unwrap();
        let port = server.port;
        let host = format!("Host: 127.0.0.1:{}\r\n", server.port);
        let auth = format!("{host}Authorization: Bearer {}\r\n", server.token());
        let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        assert!(post(port, &host, list).starts_with("HTTP/1.1 401"));
        let wrong = format!("{host}Authorization: Bearer nope\r\n");
        assert!(post(port, &wrong, list).starts_with("HTTP/1.1 401"));
        let foreign = auth.replace("Host: 127.0.0.1", "Host: evil.example");
        assert!(post(port, &foreign, list).starts_with("HTTP/1.1 401"));
        let page = format!("{auth}Origin: https://evil.example\r\n");
        assert_eq!(post(port, &page, list), "");
        assert!(post(port, &auth, list).contains(r#""name":"look""#));
        let note = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert!(post(port, &auth, note).starts_with("HTTP/1.1 202"));
        let call = r#"{"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"look","arguments":{"x":1}}}"#;
        let answer = std::thread::scope(|scope| {
            let sent = scope.spawn(|| post(port, &auth, call));
            let call = server.calls.recv().unwrap();
            assert_eq!((call.name.as_str(), &call.args), ("look", &json!({"x": 1})));
            let mut reply = Reply::text("seen");
            reply.jpeg = Some(b"Man".to_vec());
            call.reply.send(reply).unwrap();
            sent.join().unwrap()
        });
        assert!(answer.contains(r#""text":"seen""#) && answer.contains(r#""data":"TWFu""#));
        // A dropped call ends the request instead of blocking it.
        let answer = std::thread::scope(|scope| {
            let sent = scope.spawn(|| post(port, &auth, call));
            drop(server.calls.recv().unwrap());
            sent.join().unwrap()
        });
        assert!(answer.contains("stopped") && answer.contains(r#""isError":true"#));
    }

    #[test]
    fn strangers_cannot_hold_the_server() {
        let server = Server::start(json!([])).unwrap();
        let connect = || TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
        // A huge body is refused without being read.
        let mut stream = connect();
        write!(
            stream,
            "POST /mcp HTTP/1.1\r\nContent-Length: 8000000\r\n\r\n"
        )
        .unwrap();
        let mut text = String::new();
        let _ = stream.read_to_string(&mut text);
        assert!(text.starts_with("HTTP/1.1 401"));
        // Further connections are closed while all places are taken, and work again after that.
        let idle: Vec<_> = (0..MAX_CONNECTIONS).map(|_| connect()).collect();
        std::thread::sleep(Duration::from_millis(100));
        let mut late = connect();
        late.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert!(matches!(late.read(&mut [0; 8]), Ok(0) | Err(_)));
        drop(idle);
        std::thread::sleep(Duration::from_millis(200));
        let auth = format!(
            "Host: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n",
            server.port,
            server.token()
        );
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert!(post(server.port, &auth, ping).starts_with("HTTP/1.1 200"));
    }

    #[test]
    fn base64_pads() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"M", "TQ=="),
            (b"Ma", "TWE="),
            (b"Man", "TWFu"),
        ] {
            assert_eq!(base64(bytes), text);
        }
    }
}
